//! タブの集合。各タブは文書（Buffer とファイルパス）とビュー（選択・スクロール・未確定文字列）を持つ。
//!
//! 画面分割（同じ文書を複数のビューで表示）は M1 の範囲外なので、文書はタブが所有する。
//! セッションから戻したタブは、選択されるまで中身を読まない（`pending_restore`）。

use std::path::{Path, PathBuf};

use ed_core::{AddBuffer, Buffer, Selection, Selections, Text};
use ed_io::{BufferRecord, Encoding, Fingerprint, SessionData, TabRecord, UTF_8};

use crate::ime::MarkedText;
use crate::session::new_buffer_id;
use crate::viewport::Viewport;

/// 無題タブの表示名。
const UNTITLED: &str = "無題";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TabId(u64);

#[cfg(test)]
impl TabId {
    pub fn for_tests(id: u64) -> Self {
        Self(id)
    }
}

pub struct Document {
    pub buffer: Buffer,
    pub path: Option<PathBuf>,
    /// ファイルを読み込み中（I/O スレッドの応答待ち）。
    pub loading: bool,
    /// 保存が終わったらタブを閉じる（閉じる時の「保存」）。
    pub close_after_save: bool,
    /// 保存を I/O スレッドへ依頼中（完了までは次の保存を受け付けない。保存先が食い違わないように）。
    pub saving: bool,
    pub persist: Persist,
    /// ファイルの文字コード（内部は常に UTF-8。保存時にこれへ変換する）。
    pub encoding: &'static Encoding,
    /// 読み込み時に不正なバイト列を U+FFFD に置き換えた（上書き保存の前に警告する）。
    pub lossy: bool,
    /// 読み込み中の進み具合（大きなファイルの集計・変換。ステータスバーに出す）。
    pub progress: Option<LoadProgress>,
    /// セッションから戻すタブで、まだ中身を読んでいない（選択された時に I/O スレッドで復元する）。
    /// 読み終わるまで残し、その間の session.json にはこの記録を書く（復元中の終了で編集を失わないように）。
    pub pending_restore: Option<BufferRecord>,
    /// `pending_restore` の復元を I/O スレッドへ依頼済み（失敗した時も、再起動まで依頼し直さない）。
    pub restore_requested: bool,
}

/// 読み込みの進み具合。`preview` なら先頭だけを読み取り専用で表示している。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoadProgress {
    pub done: u64,
    pub total: u64,
    pub preview: bool,
}

impl LoadProgress {
    pub fn percent(&self) -> u64 {
        (self.done.min(self.total) * 100).checked_div(self.total).unwrap_or(0)
    }
}

/// 未保存復元のための状態（セッションのバッファ ID と、ジャーナルへの書き出し状況）。
#[derive(Clone, Debug, Default)]
pub struct Persist {
    /// クローン・追記ファイル・ジャーナルのファイル名。
    pub id: String,
    /// ピースが参照している元ファイル（開いた時点）。
    pub fingerprint: Option<Fingerprint>,
    /// ディスク上のファイルを最後に確認した時（開いた時か保存した時）。
    pub disk_fingerprint: Option<Fingerprint>,
    /// セッションディレクトリにクローンを残している。
    pub cloned: bool,
    /// ジャーナルに書き出し済みの版（`Buffer::version`）。
    pub flushed_version: Option<u64>,
}

/// I/O スレッドで読み込んだ（または復元した）文書。
pub struct Loaded {
    pub buffer: Buffer,
    pub fingerprint: Option<Fingerprint>,
    pub disk_fingerprint: Option<Fingerprint>,
    pub cloned: bool,
    pub encoding: &'static Encoding,
    pub lossy: bool,
}

impl Loaded {
    /// 空の新規ファイル（存在しないパスを開いた時）。
    pub fn empty() -> Self {
        Self {
            buffer: Buffer::empty(),
            fingerprint: None,
            disk_fingerprint: None,
            cloned: false,
            encoding: UTF_8,
            lossy: false,
        }
    }
}

pub struct View {
    pub selections: Selections,
    pub viewport: Viewport,
    pub marked: Option<MarkedText>,
    /// ステータスバーの「パスをコピー」を押した時刻（しばらく「コピーしました」と出す）。
    pub path_copied_at: Option<std::time::Instant>,
    /// 検索バーを開いている間の、このタブの検索結果。
    pub find: Option<crate::find::FindResults>,
    /// 直前の ⌘D で単語に広げた（単語単位で探した）結果の選択。今の選択と同じ間は ⌘D も単語単位で探す。
    pub word_occurrences: Option<Selections>,
    /// プレビュー（Markdown・CSV・TSV）を出している（エディタの代わりに WebView を出し、編集はしない）。
    pub preview: bool,
    /// シンタックスハイライトの結果。
    pub syntax: crate::syntax::SyntaxView,
}

pub struct Tab {
    pub id: TabId,
    pub document: Document,
    pub view: View,
}

impl Tab {
    pub fn title(&self) -> String {
        self.document
            .path
            .as_deref()
            .and_then(Path::file_name)
            .map_or_else(|| UNTITLED.to_owned(), |name| name.to_string_lossy().into_owned())
    }

    /// 未保存の変更があるか。まだ読んでいない復元タブはセッションの記録に従う。
    pub fn is_dirty(&self) -> bool {
        // 読み込み中（開き直し中）の文書は、表示している古い内容を捨てる前提なので未保存にしない。
        let loaded_dirty = || !self.document.loading && self.document.buffer.is_dirty();
        self.document.pending_restore.as_ref().map_or_else(loaded_dirty, |record| record.dirty)
    }

    /// 無題・未編集・空で、ファイルを開いたら置き換えてよいタブか。
    fn is_pristine(&self) -> bool {
        self.document.path.is_none()
            && !self.document.loading
            && self.document.buffer.text().is_empty()
            && !self.is_dirty()
    }
}

pub struct Workspace {
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    line_height: f64,
    view_size: (f64, f64),
}

impl Workspace {
    /// 無題タブ1つで始める。
    pub fn new(line_height: f64) -> Self {
        let mut ws = Self { tabs: Vec::new(), active: 0, next_id: 0, line_height, view_size: (0.0, 0.0) };
        ws.new_untitled();
        ws
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    pub fn active(&self) -> &Tab {
        &self.tabs[self.active]
    }

    pub fn active_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    pub fn tabs_mut(&mut self) -> impl Iterator<Item = &mut Tab> {
        self.tabs.iter_mut()
    }

    pub fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    /// 全タブの行の高さを変える（フォントの設定を変えた時）。
    pub fn set_line_height(&mut self, line_height: f64) {
        self.line_height = line_height;
        for tab in &mut self.tabs {
            tab.view.viewport = tab.view.viewport.with_line_height(line_height);
        }
    }

    /// 全タブのビューの大きさを揃える。
    pub fn set_view_size(&mut self, width: f64, height: f64) {
        self.view_size = (width, height);
        for tab in &mut self.tabs {
            tab.view.viewport = tab.view.viewport.with_view_size(width, height);
        }
    }

    pub fn select(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.active = index;
        }
    }

    /// 無題タブを末尾に追加して選択する。
    pub fn new_untitled(&mut self) -> TabId {
        let tab = self.make_tab(Buffer::empty(), None, false);
        let id = tab.id;
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        id
    }

    /// ファイルを開くタブを用意する（読み込み中の状態）。既に開いていればそのタブを選ぶだけ。
    /// 戻り値の2つ目は、読み込みを始める必要があるか。
    pub fn open_path(&mut self, path: PathBuf) -> (TabId, bool) {
        if let Some(index) = self.tabs.iter().position(|t| t.document.path.as_deref() == Some(path.as_path())) {
            self.active = index;
            return (self.tabs[index].id, false);
        }
        let tab = self.make_tab(Buffer::empty(), Some(path), true);
        let id = tab.id;
        if self.active().is_pristine() {
            self.tabs[self.active] = tab;
        } else {
            self.tabs.insert(self.active + 1, tab);
            self.active += 1;
        }
        (id, true)
    }

    /// 読み込み完了。タブが閉じられていたら何もしない。
    /// 新しく開いた文書はキャレットを先頭に、`keep_view`（復元・開き直し）なら今の選択範囲とスクロールを
    /// （範囲内に収めて）使う。
    pub fn finish_loading(&mut self, id: TabId, loaded: Loaded, keep_view: bool) {
        let Some(tab) = self.tab_mut(id) else { return };
        let Loaded { buffer, fingerprint, disk_fingerprint, cloned, encoding, lossy } = loaded;
        tab.document.encoding = encoding;
        tab.document.lossy = lossy;
        tab.document.progress = None;
        tab.document.pending_restore = None;
        tab.document.restore_requested = false;
        let flushed_version = (keep_view && buffer.is_dirty()).then(|| buffer.version());
        let persist = Persist {
            id: std::mem::take(&mut tab.document.persist.id),
            fingerprint,
            disk_fingerprint,
            cloned,
            flushed_version,
        };
        tab.document.persist = persist;
        tab.document.buffer = buffer;
        tab.document.loading = false;
        let text = tab.document.buffer.text();
        tab.view.selections = if keep_view {
            tab.view.selections.map(|s| Selection::new(text.clamp_offset(s.anchor), text.clamp_offset(s.head)))
        } else {
            Selections::caret(0)
        };
        tab.view.viewport = tab.view.viewport.scrolled_by(0.0, text.line_count());
    }

    /// 大きなファイルの先頭を、集計が終わるまで読み取り専用で表示する（読み込み中のまま）。
    /// 先頭は最後に読み込む文書の先頭と同じなので、読み込みの完了時に今の選択範囲とスクロールを保てる。
    pub fn show_preview(&mut self, id: TabId, text: Text, has_bom: bool, encoding: &'static Encoding) {
        let Some(tab) = self.tab_mut(id).filter(|t| t.document.loading) else { return };
        let mut buffer = Buffer::new(text, AddBuffer::new());
        buffer.has_bom = has_bom;
        tab.document.buffer = buffer;
        tab.document.encoding = encoding;
        tab.document.progress = Some(LoadProgress { done: 0, total: 0, preview: true });
        tab.view.selections = Selections::caret(0);
    }

    /// 読み込みの進み具合を更新する。読み込み中のタブだけ。
    pub fn set_progress(&mut self, id: TabId, done: u64, total: u64) {
        let Some(tab) = self.tab_mut(id).filter(|t| t.document.loading) else { return };
        let preview = tab.document.progress.is_some_and(|p| p.preview);
        tab.document.progress = Some(LoadProgress { done, total, preview });
    }

    /// 文字コードを指定して開き直すため、タブを読み込み中に戻す（読み終わるまで古い内容を表示し、編集は受け付けない）。
    /// 新しいバッファ ID を振り、（開き直すパス, 古いバッファ ID, 新しいバッファ ID）を返す。
    /// 無題・読み込み中・保存中なら `None`。
    pub fn begin_reopen(&mut self, id: TabId) -> Option<(PathBuf, String, String)> {
        let tab = self.tab_mut(id)?;
        let document = &mut tab.document;
        let path = document.path.clone().filter(|_| !document.loading && !document.saving)?;
        let new_id = new_buffer_id();
        let old_id = std::mem::replace(&mut document.persist, Persist { id: new_id.clone(), ..Persist::default() }).id;
        document.loading = true;
        tab.view.marked = None;
        Some((path, old_id, new_id))
    }

    /// アクティブなタブが復元待ちで未依頼なら、その記録を返して依頼済みにする（呼んだ側が I/O スレッドへ依頼する）。
    pub fn take_pending_restore(&mut self) -> Option<(TabId, BufferRecord)> {
        let tab = self.active_mut();
        if tab.document.restore_requested {
            return None;
        }
        let record = tab.document.pending_restore.clone()?;
        tab.document.restore_requested = true;
        Some((tab.id, record))
    }

    /// セッションのタブを末尾に足す（未編集の無題タブ1つだけなら置き換える）。中身は選択された時に読む。
    pub fn restore_session(&mut self, data: &SessionData) {
        let replace = self.tabs.len() == 1 && self.tabs[0].is_pristine();
        let active_id = data.tabs.get(data.active).map(|t| t.buffer.id.clone());
        // 起動が遅れて先に開いたファイルと同じパスのタブは足さない（同じファイルを2つのタブで開かない）。
        let already_open = |record: &&TabRecord| {
            let path = record.buffer.path.as_deref();
            path.is_some() && self.tabs.iter().any(|t| t.document.path.as_deref() == path)
        };
        let records: Vec<TabRecord> = data.tabs.iter().filter(|r| !already_open(r)).cloned().collect();
        if records.is_empty() {
            return;
        }
        let restored: Vec<Tab> = records.iter().map(|record| self.restored_tab(record)).collect();
        if replace {
            self.tabs.clear();
        }
        let offset = self.tabs.len();
        self.tabs.extend(restored);
        let active = records.iter().position(|r| Some(&r.buffer.id) == active_id.as_ref()).unwrap_or(0);
        self.active = offset + active;
    }

    fn restored_tab(&mut self, record: &TabRecord) -> Tab {
        let mut tab = self.make_tab(Buffer::empty(), record.buffer.path.clone(), true);
        tab.document.persist.id = record.buffer.id.clone();
        tab.document.pending_restore = Some(record.buffer.clone());
        let selections = record.selections.iter().map(|&(anchor, head)| Selection::new(anchor, head)).collect();
        tab.view.selections = Selections::from_vec(selections, record.primary);
        tab.view.viewport.scroll_x = record.scroll_x.max(0.0);
        tab.view.viewport.scroll_y = record.scroll_y.max(0.0);
        tab.view.preview = record.preview && crate::preview::kind_for(record.buffer.path.as_deref()).is_some();
        tab
    }

    /// タブを閉じ、閉じたタブのバッファ ID を返す。最後の1つを閉じたら無題タブを残す。
    pub fn close(&mut self, index: usize) -> Option<String> {
        if index >= self.tabs.len() {
            return None;
        }
        let closed = self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.new_untitled();
        } else if self.active > index || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        Some(closed.document.persist.id)
    }

    /// タブを `from` から `to` の位置へ動かす（ドラッグでの並べ替え）。
    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return;
        }
        let active_id = self.active().id;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active = self.index_of(active_id).unwrap_or(0);
    }

    fn make_tab(&mut self, buffer: Buffer, path: Option<PathBuf>, loading: bool) -> Tab {
        self.next_id += 1;
        let viewport = Viewport::new(self.line_height).with_view_size(self.view_size.0, self.view_size.1);
        Tab {
            id: TabId(self.next_id),
            document: Document {
                buffer,
                path,
                loading,
                close_after_save: false,
                saving: false,
                persist: Persist { id: new_buffer_id(), ..Persist::default() },
                encoding: UTF_8,
                lossy: false,
                progress: None,
                pending_restore: None,
                restore_requested: false,
            },
            view: View {
                selections: Selections::caret(0),
                viewport,
                marked: None,
                path_copied_at: None,
                find: None,
                word_occurrences: None,
                preview: false,
                syntax: crate::syntax::SyntaxView::default(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    use ed_core::EditKind;

    fn ws() -> Workspace {
        Workspace::new(20.0)
    }

    fn loaded(buffer: Buffer) -> Loaded {
        Loaded { buffer, ..Loaded::empty() }
    }

    fn record(id: &str, path: &str, selections: Vec<(usize, usize)>) -> TabRecord {
        TabRecord {
            buffer: BufferRecord {
                id: id.into(),
                path: Some(path.into()),
                dirty: false,
                has_bom: false,
                line_ending: Default::default(),
                fingerprint: None,
                disk_fingerprint: None,
                encoding: Some("Shift_JIS".into()),
                lossy: false,
            },
            selections,
            primary: 0,
            scroll_x: 0.0,
            scroll_y: 1e9,
            preview: false,
        }
    }

    #[test]
    fn restored_tabs_load_lazily_and_keep_clamped_selections_and_scroll() {
        let mut ws = ws();
        let data = SessionData {
            version: ed_io::SESSION_VERSION,
            window: None,
            active: 1,
            tabs: vec![record("a", "/a", vec![(0, 0)]), record("b", "/b", vec![(2, 99)])],
        };
        ws.restore_session(&data);
        assert_eq!(ws.tabs().len(), 2, "the pristine untitled tab is replaced");
        assert_eq!(ws.active_index(), 1);
        let (id, rec) = ws.take_pending_restore().unwrap();
        assert_eq!(rec.id, "b");
        assert!(ws.take_pending_restore().is_none(), "requested only once");
        assert!(ws.active().document.pending_restore.is_some(), "the record is kept while the restore is in flight");
        let mut add = ed_core::AddBuffer::new();
        let text = ed_core::Text::from_str("aあ\nb", &mut add);
        ws.finish_loading(id, loaded(Buffer::new(text, add)), true);
        let tab = ws.active();
        assert!(!tab.document.loading);
        assert_eq!(tab.document.persist.id, "b");
        assert_eq!(tab.view.selections.primary(), Selection::new(1, 6), "inside あ snaps back; end clamps to len");
        assert_eq!(tab.view.viewport.scroll_y, 20.0, "scroll clamps to the last line");
        assert!(tab.document.pending_restore.is_none());
        ws.select(0);
        assert_eq!(ws.take_pending_restore().map(|(_, r)| r.id), Some("a".into()));
        assert_eq!(ws.close(0), Some("a".into()));
    }

    #[test]
    fn a_late_session_skips_files_that_are_already_open() {
        let mut ws = ws();
        ws.open_path(PathBuf::from("/b"));
        let data = SessionData {
            version: ed_io::SESSION_VERSION,
            window: None,
            active: 1,
            tabs: vec![record("a", "/a", vec![]), record("b", "/b", vec![])],
        };
        ws.restore_session(&data);
        let titles: Vec<String> = ws.tabs().iter().map(Tab::title).collect();
        assert_eq!(titles, ["b", "a"]);
        assert_eq!(ws.active_index(), 1, "the active record was skipped, so the first restored tab is active");
    }

    #[test]
    fn opening_a_file_replaces_pristine_untitled_tab() {
        let mut ws = ws();
        let (id, load) = ws.open_path(PathBuf::from("/tmp/a.txt"));
        assert!(load);
        assert_eq!(ws.tabs().len(), 1);
        assert_eq!(ws.active().id, id);
        assert_eq!(ws.active().title(), "a.txt");
        let (again, load) = ws.open_path(PathBuf::from("/tmp/a.txt"));
        assert_eq!((again, load), (id, false));
    }

    #[test]
    fn opening_next_to_edited_tab_inserts_after_active() {
        let mut ws = ws();
        let tab = ws.active_mut();
        tab.view.selections = tab.document.buffer.insert(&tab.view.selections, "x", EditKind::Insert, Instant::now());
        ws.new_untitled();
        ws.select(0);
        ws.open_path(PathBuf::from("/b"));
        assert_eq!(ws.tabs().len(), 3);
        assert_eq!(ws.active_index(), 1);
        assert!(ws.tabs()[0].is_dirty());
    }

    #[test]
    fn closing_keeps_a_valid_active_tab() {
        let mut ws = ws();
        ws.new_untitled();
        ws.new_untitled();
        ws.select(2);
        ws.close(0);
        assert_eq!(ws.active_index(), 1);
        ws.close(1);
        assert_eq!(ws.active_index(), 0);
        ws.close(0);
        assert_eq!(ws.tabs().len(), 1, "an untitled tab remains");
        assert_eq!(ws.active().title(), UNTITLED);
    }

    #[test]
    fn finish_loading_ignores_closed_tabs_and_move_keeps_active() {
        let mut ws = ws();
        ws.new_untitled();
        let (id, _) = ws.open_path(PathBuf::from("/c"));
        ws.close(ws.index_of(id).unwrap());
        ws.finish_loading(id, loaded(Buffer::empty()), false);
        assert_eq!(ws.tabs().len(), 1, "the pristine tab was replaced, then closed");
        ws.new_untitled();
        ws.select(0);
        let active = ws.active().id;
        ws.move_tab(0, 1);
        assert_eq!(ws.active().id, active);
        assert_eq!(ws.active_index(), 1);
    }

    #[test]
    fn reopening_keeps_the_view_switches_buffer_ids_and_takes_the_new_encoding() {
        let mut ws = ws();
        let (id, _) = ws.open_path(PathBuf::from("/r"));
        let mut add = ed_core::AddBuffer::new();
        let text = ed_core::Text::from_str("abc\ndef", &mut add);
        ws.finish_loading(id, loaded(Buffer::new(text, add)), false);
        let tab = ws.active_mut();
        tab.view.selections = tab.document.buffer.insert(&Selections::caret(7), "X", EditKind::Insert, Instant::now());
        let before = ws.active().document.persist.id.clone();
        let (path, old, new) = ws.begin_reopen(id).unwrap();
        assert_eq!((path, old.as_str()), (PathBuf::from("/r"), before.as_str()));
        assert_ne!(new, old);
        assert!(ws.active().document.loading);
        assert!(!ws.active().is_dirty(), "the edits being discarded no longer count as unsaved");
        assert!(ws.begin_reopen(id).is_none(), "not twice while loading");
        let mut add = ed_core::AddBuffer::new();
        let text = ed_core::Text::from_str("abc", &mut add);
        let sjis = ed_io::encoding_for_name("Shift_JIS").unwrap();
        ws.finish_loading(id, Loaded { encoding: sjis, ..loaded(Buffer::new(text, add)) }, true);
        let tab = ws.active();
        assert_eq!(tab.document.persist.id, new);
        assert_eq!(tab.document.encoding, sjis);
        assert_eq!(tab.view.selections.primary(), Selection::caret(3), "the caret clamps into the reopened text");
    }

    #[test]
    fn a_preview_is_read_only_until_loading_finishes_and_keeps_the_view() {
        let mut ws = ws();
        let (id, _) = ws.open_path(PathBuf::from("/big"));
        let mut add = AddBuffer::new();
        ws.show_preview(id, Text::from_str("head\nline\n", &mut add), false, UTF_8);
        ws.set_progress(id, 50, 200);
        let tab = ws.active();
        assert!(tab.document.loading, "still loading, so not editable");
        assert_eq!(tab.document.progress, Some(LoadProgress { done: 50, total: 200, preview: true }));
        assert_eq!(tab.document.progress.map(|p| p.percent()), Some(25));
        assert_eq!(tab.document.buffer.text().line_count(), 3);
        ws.active_mut().view.selections = Selections::caret(5);
        let mut add = AddBuffer::new();
        ws.finish_loading(id, loaded(Buffer::new(Text::from_str("head\nline\nmore\n", &mut add), add)), true);
        let tab = ws.active();
        assert_eq!((tab.document.loading, tab.document.progress), (false, None));
        assert_eq!(tab.view.selections.primary(), Selection::caret(5));
        ws.set_progress(id, 1, 2);
        assert_eq!(ws.active().document.progress, None, "ignored once loaded");
    }
}
