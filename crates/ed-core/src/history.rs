//! Undo / Redo。編集前の（テキスト, 選択範囲）を保存する。テキストは不変なので保存は O(1)。
//!
//! 連続した同種の編集（文字入力の連打、削除の連打）は、間隔が `GROUP_INTERVAL` 以内なら
//! 1つの Undo 単位にまとめる。

use std::time::{Duration, Instant};

use crate::selection::Selections;
use crate::text::Text;

/// これ以上間が空いたら別の Undo 単位にする。
pub const GROUP_INTERVAL: Duration = Duration::from_millis(1000);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    /// 文字入力（連続入力はまとめる）
    Insert,
    /// 後退・前方削除（連続削除はまとめる）
    Delete,
    /// 貼り付け・改行・整形など、常に単独の Undo 単位にするもの
    Other,
}

#[derive(Clone, Debug)]
pub struct Revision {
    pub text: Text,
    pub selections: Selections,
}

#[derive(Debug, Default)]
pub struct History {
    undo: Vec<Revision>,
    redo: Vec<Revision>,
    last_edit: Option<(EditKind, Instant)>,
}

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    /// 編集の直前に呼ぶ。新しい Undo 単位を始めるべきなら `before` を積む。
    pub fn record(&mut self, before: Revision, kind: EditKind, now: Instant) {
        let continues = matches!(
            self.last_edit,
            Some((last, at)) if last == kind && kind != EditKind::Other && now.duration_since(at) <= GROUP_INTERVAL
        );
        if !continues {
            self.undo.push(before);
        }
        self.redo.clear();
        self.last_edit = Some((kind, now));
    }

    /// カーソル移動などで、次の編集を別の Undo 単位にする。
    pub fn break_group(&mut self) {
        self.last_edit = None;
    }

    pub fn undo(&mut self, current: Revision) -> Option<Revision> {
        let previous = self.undo.pop()?;
        self.redo.push(current);
        self.last_edit = None;
        Some(previous)
    }

    pub fn redo(&mut self, current: Revision) -> Option<Revision> {
        let next = self.redo.pop()?;
        self.undo.push(current);
        self.last_edit = None;
        Some(next)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::piece::AddBuffer;

    fn rev(s: &str) -> Revision {
        Revision { text: Text::from_str(s, &mut AddBuffer::new()), selections: Selections::caret(s.len()) }
    }

    fn content(r: &Revision) -> String {
        r.text.slice_to_string(0..r.text.len())
    }

    #[test]
    fn groups_rapid_typing_into_one_undo_step() {
        let t0 = Instant::now();
        let mut h = History::new();
        h.record(rev(""), EditKind::Insert, t0);
        h.record(rev("a"), EditKind::Insert, t0 + Duration::from_millis(100));
        h.record(rev("ab"), EditKind::Insert, t0 + Duration::from_millis(200));
        let undone = h.undo(rev("abc")).unwrap();
        assert_eq!(content(&undone), "");
        assert!(!h.can_undo());
    }

    #[test]
    fn splits_groups_on_pause_kind_change_and_break() {
        let t0 = Instant::now();
        let mut h = History::new();
        h.record(rev(""), EditKind::Insert, t0);
        h.record(rev("a"), EditKind::Insert, t0 + GROUP_INTERVAL * 2);
        h.record(rev("ab"), EditKind::Delete, t0 + GROUP_INTERVAL * 2);
        h.break_group();
        h.record(rev("a"), EditKind::Delete, t0 + GROUP_INTERVAL * 2);
        let mut steps = 0;
        let mut current = rev("");
        while let Some(prev) = h.undo(current) {
            current = prev;
            steps += 1;
        }
        assert_eq!(steps, 4);
    }

    #[test]
    fn redo_restores_and_new_edit_clears_redo() {
        let t0 = Instant::now();
        let mut h = History::new();
        h.record(rev(""), EditKind::Other, t0);
        let undone = h.undo(rev("x")).unwrap();
        let redone = h.redo(undone).unwrap();
        assert_eq!(content(&redone), "x");
        h.undo(redone).unwrap();
        h.record(rev(""), EditKind::Other, t0);
        assert!(!h.can_redo());
    }
}
