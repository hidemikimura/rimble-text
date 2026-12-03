//! 選択範囲。最初から配列で持つ（マルチカーソル前提）。位置は UTF-8 バイトオフセット。

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Selection {
    /// 選択を始めた位置（Shift+移動で動かない側）。
    pub anchor: usize,
    /// カーソルのある側。
    pub head: usize,
    /// 上下移動で保つ横位置（UI 側の単位。上下以外の操作で `None` に戻す）。
    pub goal_x: Option<f64>,
}

impl Selection {
    pub fn caret(offset: usize) -> Self {
        Self { anchor: offset, head: offset, goal_x: None }
    }

    pub fn new(anchor: usize, head: usize) -> Self {
        Self { anchor, head, goal_x: None }
    }

    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// `head` を動かした選択。`extend` なら anchor を保ち、そうでなければ範囲を畳む。
    pub fn moved_to(&self, head: usize, extend: bool) -> Self {
        let anchor = if extend { self.anchor } else { head };
        Self { anchor, head, goal_x: None }
    }
}

/// 位置順に並び、重ならない選択範囲の列。
#[derive(Clone, Debug, PartialEq)]
pub struct Selections {
    items: Vec<Selection>,
    primary: usize,
}

impl Selections {
    pub fn single(selection: Selection) -> Self {
        Self { items: vec![selection], primary: 0 }
    }

    pub fn caret(offset: usize) -> Self {
        Self::single(Selection::caret(offset))
    }

    /// 並べ替え、重なり・接する非空の範囲をまとめる。空なら位置 0 のキャレット。
    pub fn from_vec(mut items: Vec<Selection>, primary: usize) -> Self {
        if items.is_empty() {
            return Self::caret(0);
        }
        let primary_sel = items[primary.min(items.len() - 1)];
        items.sort_by_key(|s| (s.range().start, s.range().end));
        let mut merged: Vec<Selection> = Vec::with_capacity(items.len());
        for sel in items {
            match merged.last_mut() {
                Some(last) if sel.range().start < last.range().end || sel.range() == last.range() => {
                    let range = last.range().start..last.range().end.max(sel.range().end);
                    let forward = last.head >= last.anchor;
                    *last = if forward {
                        Selection::new(range.start, range.end)
                    } else {
                        Selection::new(range.end, range.start)
                    };
                }
                _ => merged.push(sel),
            }
        }
        let primary = merged.iter().position(|s| s.range().contains(&primary_sel.head) || *s == primary_sel);
        Self { primary: primary.unwrap_or(merged.len() - 1), items: merged }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Selection> {
        self.items.iter()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn primary(&self) -> Selection {
        self.items[self.primary]
    }

    pub fn primary_index(&self) -> usize {
        self.primary
    }

    /// 各選択範囲を変換した新しい列（並べ替え・併合し直す）。
    pub fn map(&self, f: impl FnMut(&Selection) -> Selection) -> Self {
        Self::from_vec(self.items.iter().map(f).collect(), self.primary)
    }

    /// すべての位置を `max` 以下に収める。
    pub fn clamped(&self, max: usize) -> Self {
        self.map(|s| Selection { anchor: s.anchor.min(max), head: s.head.min(max), goal_x: s.goal_x })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_overlapping_ranges_and_keeps_primary() {
        let sels = Selections::from_vec(vec![Selection::new(5, 8), Selection::new(0, 2), Selection::new(7, 10)], 0);
        assert_eq!(sels.len(), 2);
        assert_eq!(sels.iter().map(Selection::range).collect::<Vec<_>>(), vec![0..2, 5..10]);
        assert_eq!(sels.primary().range(), 5..10);
    }

    #[test]
    fn duplicate_carets_collapse() {
        let sels = Selections::from_vec(vec![Selection::caret(3), Selection::caret(3)], 1);
        assert_eq!(sels.len(), 1);
    }

    #[test]
    fn moved_to_extends_or_collapses() {
        let s = Selection::new(2, 4);
        assert_eq!(s.moved_to(6, true).range(), 2..6);
        assert_eq!(s.moved_to(6, false), Selection::caret(6));
    }
}
