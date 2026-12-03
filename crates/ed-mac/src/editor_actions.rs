//! ファイル・タブ・クリップボード・Undo の操作と、I/O スレッドからの応答の処理。

use std::cell::OnceCell;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::time::Instant;

use ed_core::Buffer;
use ed_io::IoError;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly};

use crate::dialogs;
use crate::editing;
use crate::editor_view::EditorView;
use crate::io_worker::{IoRequest, IoResponse, IoWorker};
use crate::pasteboard;
use crate::workspace::TabId;

thread_local! {
    /// I/O の結果を届ける先（メインスレッド専用）。
    static IO_TARGET: OnceCell<Retained<EditorView>> = const { OnceCell::new() };
}

/// I/O スレッドの応答を受け取る（メインキューから呼ばれる）。
fn deliver(response: IoResponse) {
    IO_TARGET.with(|target| {
        if let Some(view) = target.get() {
            view.handle_io(response);
        }
    });
}

impl EditorView {
    /// I/O の応答をこのビューへ届けるよう登録する。
    pub fn register_io_target(view: &Retained<Self>) {
        IO_TARGET.with(|target| {
            let _ = target.set(view.clone());
        });
    }

    /// 変換中の未確定文字列を捨てる。タブの切り替え・開閉・Undo の前に呼ぶ
    /// （残すと別のタブへ確定されたり、戻った時に二重に入ったりする）。
    pub(crate) fn cancel_composition(&self) {
        let had_marked = self.ivars().state.borrow_mut().workspace.active_mut().view.marked.take().is_some();
        if had_marked && let Some(context) = self.inputContext() {
            context.discardMarkedText();
        }
    }

    fn io(&self) -> &IoWorker {
        self.ivars().io.get_or_init(|| IoWorker::spawn(deliver))
    }

    /// 前回のプロセスが残したクローンを I/O スレッドで掃除する。
    pub fn clean_cache(&self) {
        self.io().send(IoRequest::CleanCache);
    }

    /// ファイルを開く（読み込みは I/O スレッド）。既に開いているタブはそれを選ぶ。
    pub fn open_paths(&self, paths: Vec<PathBuf>) {
        self.cancel_composition();
        for path in paths {
            let path = std::path::absolute(&path).unwrap_or(path);
            let (tab, needs_load) = self.ivars().state.borrow_mut().workspace.open_path(path.clone());
            if needs_load {
                self.io().send(IoRequest::Open { tab, path });
            }
        }
        self.after_change(false);
    }

    pub(crate) fn open_with_panel(&self) {
        let paths = dialogs::choose_files(self.mtm());
        if !paths.is_empty() {
            self.open_paths(paths);
        }
    }

    pub(crate) fn new_tab(&self) {
        self.cancel_composition();
        self.ivars().state.borrow_mut().workspace.new_untitled();
        self.after_change(false);
    }

    /// アクティブなタブを保存する。パスがない（無題）か `ask_path` なら保存先を尋ねる。
    pub(crate) fn save_active(&self, ask_path: bool) {
        let index = self.ivars().state.borrow().workspace.active_index();
        self.save_tab(index, ask_path);
    }

    /// 保存を I/O スレッドへ依頼する。依頼したら true。
    fn save_tab(&self, index: usize, ask_path: bool) -> bool {
        let (id, current_path, title) = {
            let state = self.ivars().state.borrow();
            let Some(tab) = state.workspace.tabs().get(index) else { return false };
            if tab.document.loading || tab.document.saving {
                return false;
            }
            (tab.id, tab.document.path.clone(), tab.title())
        };
        let path = match current_path {
            Some(path) if !ask_path => path,
            _ => {
                let directory = current_path.as_deref().and_then(std::path::Path::parent);
                match dialogs::choose_save_path(self.mtm(), &title, directory) {
                    Some(path) => path,
                    None => return false,
                }
            }
        };
        let request = {
            let mut state = self.ivars().state.borrow_mut();
            let Some(tab) = state.workspace.tab_mut(id) else { return false };
            tab.document.saving = true;
            let buffer = &tab.document.buffer;
            IoRequest::Save { tab: id, path, text: buffer.text().clone(), with_bom: buffer.has_bom }
        };
        self.io().send(request);
        true
    }

    /// タブを閉じる。未保存なら保存するか尋ねる。
    pub(crate) fn close_tab(&self, index: usize) {
        self.cancel_composition();
        let (id, dirty, title) = {
            let state = self.ivars().state.borrow();
            let Some(tab) = state.workspace.tabs().get(index) else { return };
            (tab.id, tab.is_dirty(), tab.title())
        };
        if dirty {
            let message = format!("「{title}」への変更を保存しますか？");
            let buttons = ["保存", "保存しない", "キャンセル"];
            // アラートの間も I/O の応答でタブが閉じることがあるので、以降は TabId で引き直す。
            let choice = dialogs::alert(self.mtm(), &message, "保存しないと変更は失われます。", &buttons, true);
            match choice {
                0 => {
                    let index = self.ivars().state.borrow().workspace.index_of(id);
                    if let Some(index) = index
                        && self.save_tab(index, false)
                        && let Some(tab) = self.ivars().state.borrow_mut().workspace.tab_mut(id)
                    {
                        tab.document.close_after_save = true;
                    }
                    return;
                }
                1 => {}
                _ => return,
            }
        }
        let index = self.ivars().state.borrow().workspace.index_of(id);
        if let Some(index) = index {
            self.ivars().state.borrow_mut().workspace.close(index);
        }
        self.after_change(false);
    }

    pub(crate) fn select_tab_relative(&self, delta: isize) {
        self.cancel_composition();
        {
            let mut state = self.ivars().state.borrow_mut();
            let count = state.workspace.tabs().len() as isize;
            let next = (state.workspace.active_index() as isize + delta).rem_euclid(count);
            state.workspace.select(next as usize);
        }
        self.after_change(false);
    }

    /// Cmd+1〜8 はその番号のタブ、Cmd+9 は最後のタブ（Sublime・ブラウザと同じ）。
    pub(crate) fn select_tab_number(&self, number: usize) {
        self.cancel_composition();
        {
            let mut state = self.ivars().state.borrow_mut();
            let count = state.workspace.tabs().len();
            let index = if number >= 9 { count - 1 } else { number.saturating_sub(1) };
            state.workspace.select(index);
        }
        self.after_change(false);
    }

    pub(crate) fn undo_redo(&self, undo: bool) {
        self.cancel_composition();
        let changed = {
            let mut state = self.ivars().state.borrow_mut();
            let Some(tab) = state.editable_tab() else { return };
            if undo { editing::undo(tab) } else { editing::redo(tab) }
        };
        if changed {
            self.after_change(true);
        }
    }

    pub(crate) fn copy_selection(&self) {
        let text = editing::copied_text(self.ivars().state.borrow().workspace.active());
        pasteboard::write_string(&text);
    }

    pub(crate) fn cut_selection(&self) {
        let copied = {
            let mut state = self.ivars().state.borrow_mut();
            let Some(tab) = state.editable_tab() else { return };
            editing::cut(tab, Instant::now())
        };
        pasteboard::write_string(&copied);
        self.after_change(true);
    }

    pub(crate) fn paste_clipboard(&self) {
        let Some(text) = pasteboard::read_string() else { return };
        {
            let mut state = self.ivars().state.borrow_mut();
            let Some(tab) = state.editable_tab() else { return };
            tab.view.marked = None;
            editing::paste(tab, &text, Instant::now());
        }
        self.after_change(true);
    }

    /// 終了してよいか。未保存のタブがあれば確認する（M2 の未保存復元が入るまでの措置）。
    pub fn confirm_quit(&self) -> bool {
        let dirty = self.ivars().state.borrow().workspace.tabs().iter().filter(|t| t.is_dirty()).count();
        if dirty == 0 {
            return true;
        }
        let message = format!("未保存のタブが {dirty} 個あります");
        let buttons = ["変更を破棄して終了", "キャンセル"];
        dialogs::alert(self.mtm(), &message, "終了すると未保存の変更は失われます。", &buttons, true) == 0
    }

    fn handle_io(&self, response: IoResponse) {
        match response {
            IoResponse::Opened { tab, result } => self.finish_open(tab, result),
            IoResponse::Saved { tab, path, snapshot, result } => {
                if let Some(t) = self.ivars().state.borrow_mut().workspace.tab_mut(tab) {
                    t.document.saving = false;
                }
                if let Err(error) = result {
                    if let Some(t) = self.ivars().state.borrow_mut().workspace.tab_mut(tab) {
                        t.document.close_after_save = false;
                    }
                    dialogs::show_error(self.mtm(), "保存できませんでした", &error.to_string());
                    return;
                }
                let close_index = {
                    let mut state = self.ivars().state.borrow_mut();
                    let Some(t) = state.workspace.tab_mut(tab) else { return };
                    t.document.buffer.mark_saved(snapshot);
                    t.document.path = Some(path);
                    let close = std::mem::take(&mut t.document.close_after_save) && !t.is_dirty();
                    close.then(|| state.workspace.index_of(tab)).flatten()
                };
                if let Some(index) = close_index {
                    self.ivars().state.borrow_mut().workspace.close(index);
                }
                self.after_change(false);
            }
        }
    }

    fn finish_open(&self, tab: TabId, result: Result<ed_io::OpenedFile, IoError>) {
        let error = match result {
            Ok(opened) => {
                self.ivars().state.borrow_mut().workspace.finish_loading(tab, opened.buffer);
                None
            }
            // 存在しないファイルは新規ファイルとして空で開く（保存すると作られる）。
            Err(IoError::Io { source, .. }) if source.kind() == ErrorKind::NotFound => {
                self.ivars().state.borrow_mut().workspace.finish_loading(tab, Buffer::empty());
                None
            }
            Err(error) => Some(error),
        };
        if let Some(error) = error {
            let index = self.ivars().state.borrow().workspace.index_of(tab);
            if let Some(index) = index {
                self.ivars().state.borrow_mut().workspace.close(index);
            }
            self.after_change(false);
            dialogs::show_error(self.mtm(), "ファイルを開けませんでした", &error.to_string());
            return;
        }
        self.after_change(false);
    }
}
