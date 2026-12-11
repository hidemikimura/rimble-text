//! プレビュー（Markdown・CSV・TSV）の切り替えと、WebView の出し入れ・配置。
//!
//! 切り替えたタブの内容を計算用スレッドで HTML にし、届いたら WebView に読ませ、読み終えたら出す。
//! WebView はテキスト領域（タブバーの下からステータスバー・検索バーの上まで）に重ね、プレビュー中は
//! Metal の描画はテキストと行番号を描かない。

use objc2::runtime::Sel;
use objc2::{DefinedClass, MainThreadOnly, sel};
use objc2_app_kit::{NSControlStateValueOff, NSControlStateValueOn, NSMenuItem, NSResponder, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use crate::compute_worker::ComputeRequest;
use crate::dialogs;
use crate::editor_view::EditorView;
use crate::markdown::MAX_PREVIEW_BYTES;
use crate::preview::{self, PreviewStep, Wanted};
use crate::preview_view::PreviewView;
use crate::scene::TEXT_TOP;

/// 待ってから撮る時間（デバッグ用のスナップショット。読み終えてから描き終えるまでの余裕）。
#[cfg(debug_assertions)]
const SNAPSHOT_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

/// プレビュー中は無効にするメニューの操作（検索・選択・改行コードの変換。編集は `writable_tab` が断る）。
fn editor_only() -> [Sel; 13] {
    [
        sel!(showFindBar:),
        sel!(showReplaceBar:),
        sel!(findNext:),
        sel!(findPrevious:),
        sel!(selectAllMatches:),
        sel!(useSelectionForFind:),
        sel!(replaceNext:),
        sel!(replaceAllMatches:),
        sel!(selectNextOccurrence:),
        sel!(skipOccurrence:),
        sel!(addCaretAbove:),
        sel!(addCaretBelow:),
        sel!(convertLineEndings:),
    ]
}

impl EditorView {
    /// メニュー・キー（⌘⇧V）: アクティブなタブのエディタとプレビューを切り替える。
    pub(crate) fn toggle_markdown_preview(&self) {
        let on = !self.ivars().state.borrow().workspace.active().view.preview;
        self.set_markdown_preview(on);
    }

    /// アクティブなタブをプレビュー（`on`）かエディタにする。プレビューできるファイルでなければ何もしない。
    pub(crate) fn set_markdown_preview(&self, on: bool) {
        self.cancel_composition();
        let too_large = {
            let mut state = self.ivars().state.borrow_mut();
            let tab = state.workspace.active_mut();
            if preview::kind_for(tab.document.path.as_deref()).is_none()
                || tab.document.loading
                || tab.view.preview == on
            {
                return;
            }
            let too_large = on && !preview::can_preview(tab);
            if !too_large {
                tab.view.preview = on;
            }
            too_large
        };
        if on && self.find_bar_visible() {
            // 検索バーは隠れたテキストを探すので閉じる（プレビュー中は開けない）。
            self.close_find_bar();
        }
        if too_large {
            let detail = format!("{} MB より大きい文書はプレビューできません。", MAX_PREVIEW_BYTES / 1024 / 1024);
            dialogs::show_error(self.mtm(), "この文書はプレビューできません", &detail);
            return;
        }
        self.after_change(false);
    }

    /// アクティブなタブに合わせて WebView を出す・隠す・作り直しを頼む（`after_change` から）。
    pub(crate) fn sync_preview(&self) {
        let (step, request) = {
            let mut state = self.ivars().state.borrow_mut();
            let step = state.preview_step();
            let request = state.preview.current().filter(|_| step == PreviewStep::Render).cloned();
            (step, request)
        };
        if let Some(wanted) = request {
            self.compute().send(ComputeRequest::Markdown(wanted));
        }
        if step == PreviewStep::Show {
            self.show_preview_view();
        } else {
            self.hide_preview_view();
        }
    }

    /// 計算用スレッドから HTML の一時ファイルが届いた。今出したいものなら WebView に読ませる。
    pub(crate) fn finish_preview(&self, wanted: &Wanted, file: std::io::Result<std::path::PathBuf>) {
        let background = {
            let state = self.ivars().state.borrow();
            if !state.preview.is_current(wanted) {
                return;
            }
            state.colors.background
        };
        let path = match file {
            Ok(path) => path,
            Err(error) => {
                // 隠したまま待たないように、エディタに戻す。
                if let Some(tab) = self.ivars().state.borrow_mut().workspace.tab_mut(wanted.tab) {
                    tab.view.preview = false;
                }
                dialogs::show_error(self.mtm(), "プレビューを作れませんでした", &error.to_string());
                self.after_change(false);
                return;
            }
        };
        let view = self.preview_view();
        view.set_background(background);
        view.load_file(&path);
    }

    /// WebView が読み終えた（ナビゲーションのデリゲートから）。
    pub(crate) fn preview_loaded(&self) {
        self.ivars().state.borrow_mut().preview.finish_loading();
        self.sync_preview();
        #[cfg(debug_assertions)]
        self.schedule_preview_snapshot();
    }

    /// ビューの大きさ・検索バーの開け閉めの後に WebView の位置を合わせる。
    pub(crate) fn place_preview(&self) {
        let Some(preview) = self.ivars().preview_view.get() else { return };
        let frame = self.preview_frame();
        if preview.web.frame() != frame {
            preview.web.setFrame(frame);
        }
    }

    /// プレビューの切り替えのメニュー項目にチェックを付け、プレビュー中はエディタだけの操作を無効にする。
    /// ほかの項目（とプレビュー中でない時のエディタの操作）なら `None`。
    pub(crate) fn validate_preview_item(&self, item: &NSMenuItem) -> Option<bool> {
        let action = item.action()?;
        let state = self.ivars().state.try_borrow().ok()?;
        let tab = state.workspace.active();
        if action == sel!(toggleMarkdownPreview:) {
            item.setState(if tab.view.preview { NSControlStateValueOn } else { NSControlStateValueOff });
            return Some(preview::kind_for(tab.document.path.as_deref()).is_some() && !tab.document.loading);
        }
        (editor_only().contains(&action) && preview::shows_preview(tab)).then_some(false)
    }

    fn preview_view(&self) -> &PreviewView {
        self.ivars().preview_view.get_or_init(|| {
            let preview = PreviewView::new(self.mtm(), self.preview_frame());
            self.addSubview(&preview.web);
            preview
        })
    }

    /// テキスト領域（タブバーの下から、ステータスバー・検索バーの上まで）。ビューは y 下向き。
    fn preview_frame(&self) -> NSRect {
        let geometry = self.ivars().state.borrow().geometry();
        let height = (geometry.panel_top() - TEXT_TOP).max(0.0);
        NSRect::new(NSPoint::new(0.0, TEXT_TOP), NSSize::new(geometry.width, height))
    }

    fn show_preview_view(&self) {
        let Some(preview) = self.ivars().preview_view.get() else { return };
        self.place_preview();
        if !preview.web.isHidden() {
            return;
        }
        preview.web.setHidden(false);
        // エディタにフォーカスがあった時だけ WebView へ移す（検索バーの入力欄などからは奪わない）。
        if let Some(window) = self.window()
            && self.is_first_responder()
        {
            window.makeFirstResponder(Some(&preview.web));
        }
    }

    fn hide_preview_view(&self) {
        let Some(preview) = self.ivars().preview_view.get() else { return };
        if preview.web.isHidden() {
            return;
        }
        let focused = self.window().and_then(|w| w.firstResponder()).is_some_and(|responder| {
            responder.downcast_ref::<NSView>().is_some_and(|view| view.isDescendantOf(&preview.web))
        });
        preview.web.setHidden(true);
        if focused && let Some(window) = self.window() {
            window.makeFirstResponder(Some(self));
        }
    }

    fn is_first_responder(&self) -> bool {
        let first = self.window().and_then(|w| w.firstResponder());
        let this: &NSResponder = self;
        first.is_some_and(|responder| std::ptr::eq::<NSResponder>(&*responder, this))
    }

    /// デバッグビルド専用: `RIMBLE_DUMP_PREVIEW=/path/x` なら、読み終えた後のプレビューを `x.tiff` に撮る。
    #[cfg(debug_assertions)]
    fn schedule_preview_snapshot(&self) {
        let Some(path) = std::env::var_os(crate::frame_dump::DUMP_PREVIEW_ENV).map(std::path::PathBuf::from) else {
            return;
        };
        let when = dispatch2::DispatchTime::try_from(SNAPSHOT_DELAY).unwrap_or(dispatch2::DispatchTime::NOW);
        let _ = dispatch2::DispatchQueue::main().after(when, move || {
            crate::editor_actions::with_view(|view| {
                if let Some(preview) = view.ivars().preview_view.get() {
                    preview.dump_snapshot(path.with_extension("tiff"));
                }
            });
        });
    }
}
