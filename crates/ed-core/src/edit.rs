//! 複数の選択範囲への一括編集。後方から適用し、1つのトランザクションにまとめる。

use std::ops::Range;

use crate::piece::AddBuffer;
use crate::selection::{Selection, Selections};
use crate::text::Text;

/// 1つの置換。`range` を `text` に置き換える。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

/// 各選択範囲について `make_edit` が返す置換を適用し、新しいテキストと選択範囲を返す。
///
/// 置換後のカーソルは挿入文字列の末尾。範囲が前の置換と重なる場合は前の終わりまで詰める。
pub fn edit_selections(
    text: &Text,
    selections: &Selections,
    add: &mut AddBuffer,
    mut make_edit: impl FnMut(&Text, &Selection) -> Edit,
) -> (Text, Selections) {
    let mut edits: Vec<Edit> = Vec::with_capacity(selections.len());
    for sel in selections.iter() {
        let mut edit = make_edit(text, sel);
        let floor = edits.last().map_or(0, |e| e.range.end);
        edit.range = edit.range.start.max(floor)..edit.range.end.max(floor).min(text.len());
        edits.push(edit);
    }
    let new_text = edits.iter().rev().fold(text.clone(), |t, e| t.replace(e.range.clone(), &e.text, add));

    let mut delta: isize = 0;
    let carets = edits
        .iter()
        .map(|e| {
            let caret = (e.range.start as isize + delta) as usize + e.text.len();
            delta += e.text.len() as isize - e.range.len() as isize;
            Selection::caret(caret)
        })
        .collect();
    (new_text, Selections::from_vec(carets, selections.primary_index()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserts_at_every_caret_and_moves_carets_after_text() {
        let mut add = AddBuffer::new();
        let text = Text::from_str("ab\ncd", &mut add);
        let sels = Selections::from_vec(vec![Selection::caret(1), Selection::caret(4)], 0);
        let (t, s) = edit_selections(&text, &sels, &mut add, |_, sel| Edit { range: sel.range(), text: "XY".into() });
        assert_eq!(t.slice_to_string(0..t.len()), "aXYb\ncXYd");
        assert_eq!(s.iter().map(|s| s.head).collect::<Vec<_>>(), vec![3, 8]);
    }

    #[test]
    fn replaces_ranges_and_clamps_overlaps() {
        let mut add = AddBuffer::new();
        let text = Text::from_str("abcdef", &mut add);
        let sels = Selections::from_vec(vec![Selection::new(0, 2), Selection::caret(3)], 0);
        // 2つ目は後退削除（2..3）で、1つ目（0..2）と接するが重ならない。
        let (t, s) = edit_selections(&text, &sels, &mut add, |_, sel| {
            let range = if sel.is_empty() { sel.head - 1..sel.head } else { sel.range() };
            Edit { range, text: String::new() }
        });
        assert_eq!(t.slice_to_string(0..t.len()), "def");
        assert_eq!(s.len(), 1);
        assert_eq!(s.primary().head, 0);
    }
}
