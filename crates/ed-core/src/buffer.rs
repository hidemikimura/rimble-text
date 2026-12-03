//! 文書の内容（Buffer）。テキストのスナップショット・追記バッファ・Undo 履歴・保存状態を持つ。
//!
//! カーソルやスクロールは View 側（ed-mac）が持つ。1つの Buffer を複数の View で表示できる。

use std::time::Instant;

use crate::edit::{Edit, edit_selections};
use crate::history::{EditKind, History, Revision};
use crate::line_ending::LineEnding;
use crate::piece::AddBuffer;
use crate::selection::{Selection, Selections};
use crate::text::Text;

#[derive(Debug)]
pub struct Buffer {
    text: Text,
    add: AddBuffer,
    history: History,
    /// 最後に保存した（または開いた）時のスナップショット。
    saved: Text,
    /// 編集ごとに増える。ワーカーの結果が古いかの照合に使う。
    version: u64,
    pub line_ending: LineEnding,
    /// UTF-8 の BOM 付きで保存するか。
    pub has_bom: bool,
}

impl Buffer {
    pub fn new(text: Text, add: AddBuffer) -> Self {
        let line_ending = LineEnding::detect(&text);
        Self { saved: text.clone(), text, add, history: History::new(), version: 0, line_ending, has_bom: false }
    }

    /// セッション復元: 未保存の `text` と、保存済みの内容 `saved`（元ファイル）から作る。
    pub fn restored(text: Text, add: AddBuffer, saved: Text) -> Self {
        Self { saved, ..Self::new(text, add) }
    }

    /// 前回呼んでから追記バッファに足された内容（ジャーナル用）。
    pub fn take_unflushed_add(&mut self) -> Vec<std::sync::Arc<[u8]>> {
        self.add.take_unflushed()
    }

    pub fn empty() -> Self {
        Self::new(Text::new(), AddBuffer::new())
    }

    /// 現在のスナップショット（O(1)）。ワーカーへはこれを渡す。
    pub fn text(&self) -> &Text {
        &self.text
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn is_dirty(&self) -> bool {
        !self.text.ptr_eq(&self.saved)
    }

    /// `snapshot` を保存し終えた時に呼ぶ。その後に編集があれば未保存のまま。
    pub fn mark_saved(&mut self, snapshot: Text) {
        self.saved = snapshot;
    }

    /// 各選択範囲を `make_edit` の置換で編集し、新しい選択範囲を返す。
    pub fn edit(
        &mut self,
        selections: &Selections,
        kind: EditKind,
        now: Instant,
        make_edit: impl FnMut(&Text, &Selection) -> Edit,
    ) -> Selections {
        let before = Revision { text: self.text.clone(), selections: selections.clone() };
        let (text, after) = edit_selections(&self.text, selections, &mut self.add, make_edit);
        if text.ptr_eq(&self.text) || (text.is_empty() && self.text.is_empty()) {
            return selections.clone();
        }
        self.history.record(before, kind, now);
        self.text = text;
        self.version += 1;
        after
    }

    /// 全選択範囲に同じ文字列を入れる（文字入力・貼り付け）。
    pub fn insert(&mut self, selections: &Selections, text: &str, kind: EditKind, now: Instant) -> Selections {
        self.edit(selections, kind, now, |_, sel| Edit { range: sel.range(), text: text.to_owned() })
    }

    pub fn break_undo_group(&mut self) {
        self.history.break_group();
    }

    pub fn undo(&mut self, selections: &Selections) -> Option<Selections> {
        let current = Revision { text: self.text.clone(), selections: selections.clone() };
        let previous = self.history.undo(current)?;
        Some(self.restore(previous))
    }

    pub fn redo(&mut self, selections: &Selections) -> Option<Selections> {
        let current = Revision { text: self.text.clone(), selections: selections.clone() };
        let next = self.history.redo(current)?;
        Some(self.restore(next))
    }

    fn restore(&mut self, revision: Revision) -> Selections {
        self.text = revision.text;
        self.version += 1;
        revision.selections.clamped(self.text.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content(b: &Buffer) -> String {
        b.text().slice_to_string(0..b.text().len())
    }

    #[test]
    fn edit_undo_redo_and_dirty_tracking() {
        let mut b = Buffer::empty();
        let now = Instant::now();
        let sels = b.insert(&Selections::caret(0), "hello", EditKind::Other, now);
        assert!(b.is_dirty());
        assert_eq!(sels.primary().head, 5);
        let saved = b.text().clone();
        b.mark_saved(saved);
        assert!(!b.is_dirty());

        let sels = b.insert(&sels, "!", EditKind::Other, now);
        assert_eq!(content(&b), "hello!");
        let sels = b.undo(&sels).unwrap();
        assert_eq!(content(&b), "hello");
        assert!(!b.is_dirty(), "undo back to the saved snapshot is clean");
        assert_eq!(sels.primary().head, 5);
        b.redo(&sels).unwrap();
        assert_eq!(content(&b), "hello!");
        assert!(b.version() >= 3);
    }

    #[test]
    fn no_op_edit_does_not_create_undo_step() {
        let mut b = Buffer::empty();
        b.edit(&Selections::caret(0), EditKind::Delete, Instant::now(), |_, _| Edit {
            range: 0..0,
            text: String::new(),
        });
        assert!(b.undo(&Selections::caret(0)).is_none());
    }
}
