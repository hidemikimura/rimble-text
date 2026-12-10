//! ファイル・タブ・クリップボード・Undo の操作と、I/O スレッドからの応答の処理。

use std::cell::OnceCell;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::time::Instant;

use ed_io::{IoError, OpenedFile};
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly};

use crate::dialogs;
use crate::editing;
use crate::editor_view::EditorView;
use crate::io_worker::{IoRequest, IoResponse, IoWorker};
use crate::pasteboard;
use crate::save_actions::SaveOutcome;
use crate::workspace::{Loaded, TabId};

thread_local! {
    /// I/O の結果を届ける先（メインスレッド専用）。
    static IO_TARGET: OnceCell<Retained<EditorView>> = const { OnceCell::new() };
}

/// 登録済みのビューで `work` を実行する（メインキューから呼ばれる I/O の応答やタイマー用）。
pub(crate) fn with_view(work: impl FnOnce(&EditorView)) {
    IO_TARGET.with(|target| {
        if let Some(view) = target.get() {
            work(view);
        }
    });
}

/// I/O スレッドの応答を受け取る（メインキューから呼ばれる）。
fn deliver(response: IoResponse) {
    with_view(|view| view.handle_io(response));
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

    /// 変換中の未確定文字列をそのまま確定する（終了時。捨てずに未保存の内容として残す）。
    pub fn commit_composition(&self) {
        let had_marked = self.ivars().state.borrow().has_marked_text();
        if !had_marked {
            return;
        }
        self.ivars().state.borrow_mut().unmark_text(Instant::now());
        if let Some(context) = self.inputContext() {
            context.discardMarkedText();
        }
    }

    pub(crate) fn io(&self) -> &IoWorker {
        self.ivars().io.get_or_init(|| IoWorker::spawn(deliver))
    }

    /// ファイルを開く（読み込みは I/O スレッド）。既に開いているタブはそれを選ぶ。
    pub fn open_paths(&self, paths: Vec<PathBuf>) {
        self.cancel_composition();
        for path in paths {
            let path = std::path::absolute(&path).unwrap_or(path);
            let request = {
                let mut state = self.ivars().state.borrow_mut();
                let (tab, needs_load) = state.workspace.open_path(path.clone());
                let buffer_id = state.workspace.tab_mut(tab).map(|t| t.document.persist.id.clone());
                let open = |buffer_id| IoRequest::Open { tab, path, buffer_id, encoding: None, keep_view: false };
                buffer_id.filter(|_| needs_load).map(open)
            };
            if let Some(request) = request {
                self.io().send(request);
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

    /// タブを閉じる。未保存なら保存するか尋ねる。
    pub(crate) fn close_tab(&self, index: usize) {
        self.cancel_composition();
        let (id, dirty, loading, title) = {
            let state = self.ivars().state.borrow();
            let Some(tab) = state.workspace.tabs().get(index) else { return };
            (tab.id, tab.is_dirty(), tab.document.loading, tab.title())
        };
        if dirty && loading {
            // まだ読み込んでいない復元タブは保存できないので、破棄するかだけを尋ねる。
            let message = format!("「{title}」の未保存の変更を破棄しますか？");
            let buttons = ["破棄して閉じる", "キャンセル"];
            if dialogs::alert(self.mtm(), &message, "タブを選ぶと内容を確認できます。", &buttons, true) != 0
            {
                return;
            }
        } else if dirty {
            let message = format!("「{title}」への変更を保存しますか？");
            let buttons = ["保存", "保存しない", "キャンセル"];
            // アラートの間も I/O の応答でタブが閉じることがあるので、以降は TabId で引き直す。
            let choice = dialogs::alert(self.mtm(), &message, "保存しないと変更は失われます。", &buttons, true);
            match choice {
                0 => {
                    let index = self.ivars().state.borrow().workspace.index_of(id);
                    if let Some(index) = index
                        && self.save_tab(index, false, None)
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
        self.close_tab_now(id);
        // タブを閉じた時は、残りのタブの未保存の編集もすぐに書き出す（DESIGN.md 6章）。
        self.flush_all(false);
    }

    /// 確認なしでタブを閉じ、そのタブのクローン・追記ファイル・ジャーナルを消す。
    pub(crate) fn close_tab_now(&self, id: TabId) {
        let closed = {
            let mut state = self.ivars().state.borrow_mut();
            let index = state.workspace.index_of(id);
            index.and_then(|index| state.workspace.close(index))
        };
        if let Some(buffer_id) = closed {
            self.io().send(IoRequest::DeleteBuffer { id: buffer_id });
            if let Some(syntax) = self.ivars().syntax.get() {
                syntax.close(id);
            }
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

    /// そのタブへ移る（タブ一覧で選んだ時）。もう閉じていれば何もしない。
    pub(crate) fn select_tab_id(&self, id: TabId) {
        {
            let mut state = self.ivars().state.borrow_mut();
            let Some(index) = state.workspace.index_of(id) else { return };
            state.workspace.select(index);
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
        // 検索バーの入力欄にいる時は、その入力欄の Undo（ウィンドウの undoManager）に任せる。
        if !self.has_focus() {
            if let Some(manager) = self.window().and_then(|w| w.undoManager()) {
                if undo { manager.undo() } else { manager.redo() }
            }
            return;
        }
        self.cancel_composition();
        let changed = {
            let mut state = self.ivars().state.borrow_mut();
            let Some(tab) = state.writable_tab() else { return };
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
            let Some(tab) = state.writable_tab() else { return };
            editing::cut(tab, Instant::now())
        };
        pasteboard::write_string(&copied);
        self.after_change(true);
    }

    pub(crate) fn paste_clipboard(&self) {
        let Some(text) = pasteboard::read_string() else { return };
        {
            let mut state = self.ivars().state.borrow_mut();
            let Some(tab) = state.writable_tab() else { return };
            tab.view.marked = None;
            editing::paste(tab, &text, Instant::now());
        }
        self.after_change(true);
    }

    fn handle_io(&self, response: IoResponse) {
        match response {
            IoResponse::Opened { tab, result, clone_bytes, keep_view } => {
                let loaded = result.map(|opened: OpenedFile| Loaded {
                    buffer: opened.buffer,
                    fingerprint: opened.fingerprint,
                    disk_fingerprint: opened.fingerprint,
                    cloned: opened.cloned,
                    encoding: opened.encoding,
                    lossy: opened.lossy,
                });
                // 先頭を先に表示していたら、その間に動かした選択範囲とスクロールを保つ。
                let previewed = self
                    .ivars()
                    .state
                    .borrow_mut()
                    .workspace
                    .tab_mut(tab)
                    .is_some_and(|t| t.document.progress.is_some_and(|p| p.preview));
                self.finish_load(tab, loaded, keep_view || previewed);
                #[cfg(debug_assertions)]
                if !keep_view {
                    self.type_debug_text(tab);
                }
                self.enforce_clone_cap(clone_bytes, tab);
            }
            IoResponse::Preview { tab, preview } => {
                {
                    let workspace = &mut self.ivars().state.borrow_mut().workspace;
                    workspace.show_preview(tab, preview.text, preview.has_bom, preview.encoding);
                }
                self.after_change(false);
            }
            IoResponse::Progress { tab, done, total } => {
                self.ivars().state.borrow_mut().workspace.set_progress(tab, done, total);
                // 進み具合は表示だけ（セッションの書き出しは予約しない）。
                self.request_redraw();
            }
            IoResponse::Restored { tab, result, clone_bytes } => {
                self.finish_restore(tab, result);
                self.enforce_clone_cap(clone_bytes, tab);
            }
            IoResponse::Saved { tab, path, snapshot, format, fingerprint, result } => {
                self.finish_save(SaveOutcome { tab, path, snapshot, format, fingerprint }, result);
            }
            IoResponse::LineEndingsConverted(converted) => self.finish_line_endings(converted),
            IoResponse::SessionLoaded => self.apply_late_session(),
            IoResponse::ConfigLoaded => self.receive_config(),
            IoResponse::ConfigPrepared(result) => self.open_config_files(result),
        }
    }

    /// 読み込み（開く・復元・開き直し）の完了。存在しないファイルは空の新規ファイルとして開き、
    /// 他のエラーはタブを閉じて知らせる。`keep_view` なら今の選択範囲とスクロールを保つ。
    pub(crate) fn finish_load(&self, tab: TabId, result: Result<Loaded, IoError>, keep_view: bool) {
        let loaded = match result {
            Ok(loaded) => loaded,
            // 存在しないファイルは新規ファイルとして空で開く（保存すると作られる）。
            Err(IoError::Io { source, .. }) if source.kind() == ErrorKind::NotFound => Loaded::empty(),
            Err(error) => {
                self.close_tab_now(tab);
                dialogs::show_error(self.mtm(), "ファイルを開けませんでした", &error.to_string());
                return;
            }
        };
        {
            let mut state = self.ivars().state.borrow_mut();
            state.workspace.finish_loading(tab, loaded, keep_view);
        }
        self.after_change(false);
    }

    /// 開いたファイルに `RIMBLE_DEBUG_TYPE` の文字列を入力する（先頭を先に表示したタブも、読み終えてから）。
    #[cfg(debug_assertions)]
    fn type_debug_text(&self, tab: TabId) {
        {
            let mut state = self.ivars().state.borrow_mut();
            let Some(tab) = state.workspace.tab_mut(tab) else { return };
            crate::frame_dump::type_debug_text(tab);
        }
        self.after_change(true);
    }
}
