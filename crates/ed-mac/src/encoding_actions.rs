//! 文字コードと改行コードの操作: 指定して開き直す・指定して保存・改行コードの変換、
//! ステータスバーのクリックで出すメニューと、メニュー項目の状態（チェック・有効）。

use std::time::Instant;

use ed_io::{SaveFormat, encoding_choices};
use objc2::{DefinedClass, MainThreadOnly, sel};
use objc2_app_kit::{NSControlStateValueOff, NSControlStateValueOn, NSMenuItem};
use objc2_foundation::NSPoint;

use crate::dialogs;
use crate::editing;
use crate::editor_actions::with_view;
use crate::editor_view::EditorView;
use crate::io_worker::{ConvertedText, IoRequest};
use crate::menu;
use crate::pasteboard;
use crate::status_bar::{self, LINE_ENDINGS, StatusItem};
use crate::workspace::TabId;

impl EditorView {
    /// アクティブなタブを、`choice`（`encoding_choices` の添字）の文字コードで読み直す。未保存の変更は確認して捨てる。
    pub(crate) fn reopen_with_encoding(&self, choice: usize) {
        let Some(choice) = encoding_choices().get(choice).copied() else { return };
        self.cancel_composition();
        let (id, dirty, title) = {
            let state = self.ivars().state.borrow();
            let tab = state.workspace.active();
            if tab.document.path.is_none() {
                return;
            }
            (tab.id, tab.is_dirty(), tab.title())
        };
        if dirty {
            let message = format!("「{title}」を {} で開き直しますか？", choice.label);
            let buttons = ["開き直す", "キャンセル"];
            if dialogs::alert(self.mtm(), &message, "未保存の変更は失われます。", &buttons, true) != 0 {
                return;
            }
        }
        let reopen = self.ivars().state.borrow_mut().workspace.begin_reopen(id);
        let Some((path, old_id, buffer_id)) = reopen else { return };
        let encoding = Some(choice.encoding);
        self.io().send(IoRequest::Open { tab: id, path, buffer_id, encoding, keep_view: true });
        self.io().send(IoRequest::DeleteBuffer { id: old_id });
        self.after_change(false);
    }

    /// アクティブなタブを `choice` の文字コードで保存する（無題なら保存先を尋ねる）。
    pub(crate) fn save_with_encoding(&self, choice: usize) {
        let (index, format) = {
            let state = self.ivars().state.borrow();
            let document = &state.workspace.active().document;
            let Some((encoding, with_bom)) =
                status_bar::bom_for_choice(choice, document.encoding, document.buffer.has_bom)
            else {
                return;
            };
            (state.workspace.active_index(), SaveFormat { encoding, with_bom, replace_unmappable: false })
        };
        self.save_tab(index, false, Some(format));
    }

    /// アクティブなタブの改行コードを `LINE_ENDINGS[index]` にそろえる（変換は I/O スレッド、1回の Undo で戻る）。
    pub(crate) fn convert_line_endings(&self, index: usize) {
        let Some(&ending) = LINE_ENDINGS.get(index) else { return };
        self.cancel_composition();
        let request = {
            let mut state = self.ivars().state.borrow_mut();
            let Some(tab) = state.writable_tab() else { return };
            converting_request(tab.id, &tab.document.buffer, ending)
        };
        self.io().send(request);
    }

    /// 変換結果を反映する。依頼した後に編集・開き直しされていたら、今の内容で依頼し直す。
    pub(crate) fn finish_line_endings(&self, converted: ConvertedText) {
        let retry = {
            let mut state = self.ivars().state.borrow_mut();
            let Some(tab) = state.workspace.tab_mut(converted.tab) else { return };
            if tab.document.loading {
                return;
            }
            let buffer = &mut tab.document.buffer;
            let ConvertedText { tab: id, segment, base, original, text, ending } = converted;
            let current = buffer.text().clone();
            let selections = editing::map_selections_by_line(&current, &text, &tab.view.selections);
            if buffer.text().ptr_eq(&original)
                && buffer.replace_all(segment, base, text, &tab.view.selections, Instant::now())
            {
                buffer.line_ending = ending;
                tab.view.selections = selections;
                None
            } else {
                Some(converting_request(id, buffer, ending))
            }
        };
        match retry {
            Some(request) => self.io().send(request),
            None => self.after_change(false),
        }
    }

    /// ステータスバーのクリック。項目に合ったメニューをその上に出す。
    pub(crate) fn status_bar_mouse_down(&self, point: NSPoint) -> bool {
        let size = self.bounds().size;
        let (item, slot_x) = {
            let state = self.ivars().state.borrow();
            let document = &state.workspace.active().document;
            let slots = status_bar::slots(document, size.width);
            let Some(item) = status_bar::hit_test(&slots, size.height, point.x, point.y) else {
                return point.y >= status_bar::top(size.height);
            };
            (item, slots.iter().find(|s| s.item == item).map_or(point.x, |s| s.x))
        };
        match item {
            StatusItem::CopyPath => {
                self.copy_active_path();
                return true;
            }
            StatusItem::Preview => {
                self.set_markdown_preview(status_bar::is_preview_half(slot_x, point.x));
                return true;
            }
            _ => {}
        }
        self.cancel_composition();
        let menu = match item {
            StatusItem::Lossy | StatusItem::Encoding => menu::encoding_actions_menu(self.mtm()),
            StatusItem::LineEnding => menu::line_ending_menu(self.mtm()),
            StatusItem::CopyPath | StatusItem::Preview => return true,
        };
        let location = NSPoint::new(slot_x, status_bar::top(size.height));
        menu.popUpMenuPositioningItem_atLocation_inView(None, location, Some(self));
        true
    }

    /// アクティブなタブのファイルの絶対パスをクリップボードへコピーし、ボタンをしばらく「コピーしました」にする。
    fn copy_active_path(&self) {
        let path = {
            let mut state = self.ivars().state.borrow_mut();
            let tab = state.workspace.active_mut();
            let Some(path) = tab.document.path.clone() else { return };
            tab.view.path_copied_at = Some(Instant::now());
            path
        };
        pasteboard::write_string(&path.to_string_lossy());
        self.request_redraw();
        // 文言を元に戻すための再描画（描画は変更があった時だけなので、時間切れを自分で知らせる）。
        let when =
            dispatch2::DispatchTime::try_from(status_bar::COPIED_FEEDBACK).unwrap_or(dispatch2::DispatchTime::NOW);
        let _ = dispatch2::DispatchQueue::main().after(when, || with_view(|view| view.request_redraw()));
    }

    /// 文字コード・改行コードのメニュー項目に、今のタブの状態のチェックを付け、使えない時は無効にする。
    /// それ以外の項目は常に有効。
    pub(crate) fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
        if let Some(enabled) = self.validate_preview_item(item) {
            return enabled;
        }
        let Ok(state) = self.ivars().state.try_borrow() else { return true };
        let document = &state.workspace.active().document;
        let tag = usize::try_from(item.tag()).ok();
        let current_encoding = status_bar::choice_index(document.encoding, document.buffer.has_bom);
        let idle = !document.loading && !document.saving;
        let action = item.action();
        let (checked, enabled) = if action == Some(sel!(reopenWithEncoding:)) {
            (tag == current_encoding, idle && document.path.is_some())
        } else if action == Some(sel!(saveWithEncoding:)) {
            (tag == current_encoding, idle)
        } else if action == Some(sel!(convertLineEndings:)) {
            (tag.and_then(|t| LINE_ENDINGS.get(t)) == Some(&document.buffer.line_ending), !document.loading)
        } else {
            return true;
        };
        item.setState(if checked { NSControlStateValueOn } else { NSControlStateValueOff });
        enabled
    }
}

fn converting_request(tab: TabId, buffer: &ed_core::Buffer, ending: ed_core::LineEnding) -> IoRequest {
    IoRequest::ConvertLineEndings { tab, text: buffer.text().clone(), base: buffer.next_add_offset(), ending }
}
