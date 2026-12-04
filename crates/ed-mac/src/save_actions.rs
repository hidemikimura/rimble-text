//! 保存: 保存先と形式（文字コード・BOM）を決めて I/O スレッドへ依頼し、結果を反映する。
//!
//! 読み込み時に損失があった文書の上書きは確認する。表現できない文字で止まった時は、
//! UTF-8 で保存するか `?` に置き換えて保存するかを尋ねる（DESIGN.md 7章）。

use std::path::PathBuf;

use ed_core::Text;
use ed_io::{Fingerprint, IoError, SaveFormat, UTF_8};
use objc2::{DefinedClass, MainThreadOnly};

use crate::dialogs;
use crate::editor_view::EditorView;
use crate::io_worker::IoRequest;
use crate::workspace::TabId;

/// 保存の応答のうち、結果以外。
pub struct SaveOutcome {
    pub tab: TabId,
    pub path: PathBuf,
    /// 保存した内容。保存中に編集が続いても、保存済みの印はこの版に付ける。
    pub snapshot: Text,
    pub format: SaveFormat,
    pub fingerprint: Option<Fingerprint>,
}

/// 表現できない文字の位置（1始まりの行と文字）。
fn position_of(text: &Text, offset: usize) -> (usize, usize) {
    let line = text.line_of_offset(offset);
    let start = text.line_start(line);
    let column = text.char_count(start..offset.max(start));
    (line + 1, column + 1)
}

impl EditorView {
    /// アクティブなタブを今の文字コードで保存する。パスがない（無題）か `ask_path` なら保存先を尋ねる。
    pub(crate) fn save_active(&self, ask_path: bool) {
        let index = self.ivars().state.borrow().workspace.active_index();
        self.save_tab(index, ask_path, None);
    }

    /// 保存を I/O スレッドへ依頼する。`format` がなければ文書の今の文字コードと BOM。依頼したら true。
    pub(crate) fn save_tab(&self, index: usize, ask_path: bool, format: Option<SaveFormat>) -> bool {
        let (id, current_path, title, current_format, lossy) = {
            let state = self.ivars().state.borrow();
            let Some(tab) = state.workspace.tabs().get(index) else { return false };
            let document = &tab.document;
            if document.loading || document.saving {
                return false;
            }
            let format = SaveFormat {
                encoding: document.encoding,
                with_bom: document.buffer.has_bom,
                replace_unmappable: false,
            };
            (tab.id, document.path.clone(), tab.title(), format, document.lossy)
        };
        let path = match &current_path {
            Some(path) if !ask_path => path.clone(),
            _ => {
                let directory = current_path.as_deref().and_then(std::path::Path::parent);
                match dialogs::choose_save_path(self.mtm(), &title, directory) {
                    Some(path) => path,
                    None => return false,
                }
            }
        };
        if lossy && current_path.as_ref() == Some(&path) && !self.confirm_lossy_overwrite(&title) {
            return false;
        }
        self.send_save(id, path, format.unwrap_or(current_format))
    }

    fn confirm_lossy_overwrite(&self, title: &str) -> bool {
        let message = format!("「{title}」を上書きしますか？");
        let info = "読み込んだ時に文字コードとして正しくないバイト列があり、「\u{FFFD}」に置き換えています。\
                    上書きすると元のバイト列は失われます。";
        dialogs::alert(self.mtm(), &message, info, &["保存", "キャンセル"], true) == 0
    }

    fn send_save(&self, id: TabId, path: PathBuf, format: SaveFormat) -> bool {
        let request = {
            let mut state = self.ivars().state.borrow_mut();
            let Some(tab) = state.workspace.tab_mut(id) else { return false };
            if tab.document.loading || tab.document.saving {
                return false;
            }
            tab.document.saving = true;
            IoRequest::Save { tab: id, path, text: tab.document.buffer.text().clone(), format }
        };
        self.io().send(request);
        true
    }

    pub(crate) fn finish_save(&self, outcome: SaveOutcome, result: Result<(), IoError>) {
        let tab = outcome.tab;
        if let Some(t) = self.ivars().state.borrow_mut().workspace.tab_mut(tab) {
            t.document.saving = false;
        }
        match result {
            Ok(()) => {}
            Err(IoError::Unmappable { offset, ch, .. }) => return self.retry_unmappable(outcome, offset, ch),
            Err(error) => {
                self.cancel_close_after_save(tab);
                dialogs::show_error(self.mtm(), "保存できませんでした", &error.to_string());
                return;
            }
        }
        let reload = crate::config_files::reload_kind(&outcome.path);
        let (close, buffer_id) = {
            let mut state = self.ivars().state.borrow_mut();
            let Some(t) = state.workspace.tab_mut(tab) else { return };
            let document = &mut t.document;
            document.buffer.mark_saved(outcome.snapshot);
            document.buffer.has_bom = outcome.format.with_bom;
            document.encoding = outcome.format.encoding;
            document.lossy = false;
            document.path = Some(outcome.path);
            // ピースは開いた時のクローンを指したままなので、`fingerprint`（元ファイル）は変えない。
            document.persist.disk_fingerprint = outcome.fingerprint;
            // 保存前のジャーナルは消し、保存後の編集は次の flush でチェックポイントから書き直す。
            document.persist.flushed_version = None;
            let close_after_save = std::mem::take(&mut document.close_after_save);
            let buffer_id = document.persist.id.clone();
            (close_after_save && !t.is_dirty(), buffer_id)
        };
        self.io().send(IoRequest::ClearJournal { id: buffer_id });
        // 利用者の設定・キーバインドは保存したら読み直して反映する。
        if let Some(kind) = reload {
            self.load_config(kind);
        }
        if close {
            self.close_tab_now(tab);
        } else {
            self.after_change(false);
        }
    }

    /// 表現できない文字で保存が止まった。UTF-8 で保存するか、置き換えて保存するか、やめるかを尋ねる。
    fn retry_unmappable(&self, outcome: SaveOutcome, offset: usize, ch: char) {
        let (line, column) = position_of(&outcome.snapshot, offset);
        let name = outcome.format.encoding.name();
        let message = format!("「{ch}」（{line} 行目、{column} 文字目）は {name} で表現できません");
        let info = "UTF-8 で保存するか、表現できない文字をすべて「?」に置き換えて保存できます。";
        let buttons = ["UTF-8で保存", "置換して保存", "キャンセル"];
        let format = match dialogs::alert(self.mtm(), &message, info, &buttons, true) {
            0 => SaveFormat { encoding: UTF_8, with_bom: false, replace_unmappable: false },
            1 => SaveFormat { replace_unmappable: true, ..outcome.format },
            _ => return self.cancel_close_after_save(outcome.tab),
        };
        if !self.send_save(outcome.tab, outcome.path, format) {
            self.cancel_close_after_save(outcome.tab);
        }
    }

    fn cancel_close_after_save(&self, tab: TabId) {
        if let Some(t) = self.ivars().state.borrow_mut().workspace.tab_mut(tab) {
            t.document.close_after_save = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_core::AddBuffer;

    #[test]
    fn unmappable_positions_count_characters_from_one() {
        let text = Text::from_str("ab\r\nあい😀", &mut AddBuffer::new());
        assert_eq!(position_of(&text, 0), (1, 1));
        assert_eq!(position_of(&text, "ab\r\nあい".len()), (2, 3));
    }
}
