//! タブの集合。各タブは文書（Buffer とファイルパス）とビュー（選択・スクロール・未確定文字列）を持つ。
//!
//! 画面分割（同じ文書を複数のビューで表示）は M1 の範囲外なので、文書はタブが所有する。

use std::path::{Path, PathBuf};

use ed_core::{Buffer, Selections};

use crate::ime::MarkedText;
use crate::viewport::Viewport;

/// 無題タブの表示名。
const UNTITLED: &str = "無題";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TabId(u64);

pub struct Document {
    pub buffer: Buffer,
    pub path: Option<PathBuf>,
    /// ファイルを読み込み中（I/O スレッドの応答待ち）。
    pub loading: bool,
    /// 保存が終わったらタブを閉じる（閉じる時の「保存」）。
    pub close_after_save: bool,
    /// 保存を I/O スレッドへ依頼中（完了までは次の保存を受け付けない。保存先が食い違わないように）。
    pub saving: bool,
}

pub struct View {
    pub selections: Selections,
    pub viewport: Viewport,
    pub marked: Option<MarkedText>,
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

    pub fn is_dirty(&self) -> bool {
        self.document.buffer.is_dirty()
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

    pub fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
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
    pub fn finish_loading(&mut self, id: TabId, buffer: Buffer) {
        if let Some(tab) = self.tab_mut(id) {
            tab.document.buffer = buffer;
            tab.document.loading = false;
            tab.view.selections = Selections::caret(0);
        }
    }

    /// タブを閉じる。最後の1つを閉じたら無題タブを残す。
    pub fn close(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.new_untitled();
            return;
        }
        if self.active > index || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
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
            document: Document { buffer, path, loading, close_after_save: false, saving: false },
            view: View { selections: Selections::caret(0), viewport, marked: None },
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
        ws.finish_loading(id, Buffer::empty());
        assert_eq!(ws.tabs().len(), 1, "the pristine tab was replaced, then closed");
        ws.new_untitled();
        ws.select(0);
        let active = ws.active().id;
        ws.move_tab(0, 1);
        assert_eq!(ws.active().id, active);
        assert_eq!(ws.active_index(), 1);
    }
}
