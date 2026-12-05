use std::time::Instant;

use proptest::prelude::*;

use super::*;
use crate::buffer::Buffer;
use crate::piece::AddBuffer;
use crate::selection::Selection;

fn buffer(s: &str) -> Buffer {
    let mut add = AddBuffer::new();
    let text = Text::from_str(s, &mut add);
    Buffer::new(text, add)
}

fn content(b: &Buffer) -> String {
    b.text().slice_to_string(0..b.text().len())
}

fn indent(b: &mut Buffer, sels: &Selections, unit: &str) -> Selections {
    let lines = selected_lines(b.text(), sels, MAX_INDENT_LINES).unwrap();
    let edits = indent_edits(&lines, unit);
    b.apply_edits(&edits, sels, Instant::now())
}

fn unindent(b: &mut Buffer, sels: &Selections, tab_size: usize) -> Selections {
    let lines = selected_lines(b.text(), sels, MAX_INDENT_LINES).unwrap();
    let edits = unindent_edits(b.text(), &lines, tab_size);
    b.apply_edits(&edits, sels, Instant::now())
}

fn ranges(sels: &Selections) -> Vec<(usize, usize)> {
    sels.iter().map(|s| (s.anchor, s.head)).collect()
}

#[test]
fn indents_every_selected_line_and_keeps_whole_line_selection() {
    let mut b = buffer("ab\ncd\nef\n");
    // 1行目の頭から3行目の頭まで（3行目は含めない）。
    let sels = indent(&mut b, &Selections::single(Selection::new(0, 6)), "\t");
    assert_eq!(content(&b), "\tab\n\tcd\nef\n");
    assert_eq!(ranges(&sels), vec![(0, 8)], "the selection still covers both whole lines");
}

#[test]
fn skips_empty_lines_and_moves_carets_inside_lines() {
    let mut b = buffer("ab\n\r\ncd");
    let sels = Selections::single(Selection::new(1, 7));
    let sels = indent(&mut b, &sels, "  ");
    assert_eq!(content(&b), "  ab\n\r\n  cd");
    assert_eq!(ranges(&sels), vec![(3, 11)]);
}

#[test]
fn backward_selection_keeps_its_direction() {
    let mut b = buffer("ab\ncd");
    let sels = indent(&mut b, &Selections::single(Selection::new(5, 0)), "\t");
    assert_eq!(content(&b), "\tab\n\tcd");
    assert_eq!(ranges(&sels), vec![(7, 0)]);
}

#[test]
fn unindents_a_tab_or_up_to_tab_size_spaces() {
    let mut b = buffer("\t\tab\n      cd\n  ef\ngh\n \tij");
    let all = Selections::single(Selection::new(0, b.text().len()));
    let sels = unindent(&mut b, &all, 4);
    assert_eq!(content(&b), "\tab\n  cd\nef\ngh\n\tij");
    assert_eq!(ranges(&sels), vec![(0, b.text().len())]);
}

#[test]
fn unindent_moves_a_caret_inside_the_removed_indent_to_the_line_start() {
    let mut b = buffer("    ab");
    let sels = unindent(&mut b, &Selections::caret(2), 4);
    assert_eq!(content(&b), "ab");
    assert_eq!(ranges(&sels), vec![(0, 0)]);
}

#[test]
fn one_undo_restores_text_and_selection() {
    let mut b = buffer("ab\ncd");
    let before = Selections::single(Selection::new(0, 5));
    let after = indent(&mut b, &before, "\t");
    assert_eq!(b.undo(&after).unwrap(), before);
    assert_eq!(content(&b), "ab\ncd");
}

#[test]
fn nothing_to_unindent_is_not_an_undo_step() {
    let mut b = buffer("ab");
    unindent(&mut b, &Selections::caret(0), 4);
    assert!(b.undo(&Selections::caret(0)).is_none());
    assert!(!b.is_dirty());
}

#[test]
fn carets_on_the_same_line_indent_it_once() {
    let mut b = buffer("abcd\nef");
    let sels = Selections::from_vec(vec![Selection::new(0, 1), Selection::new(2, 3)], 0);
    assert_eq!(selected_lines(b.text(), &sels, MAX_INDENT_LINES).unwrap().len(), 1);
    indent(&mut b, &sels, "\t");
    assert_eq!(content(&b), "\tabcd\nef");
}

/// 文字列で同じ規則を計算する（行は '\n' 区切り）。
fn model_lines(s: &str, sels: &[(usize, usize)]) -> Vec<bool> {
    let starts: Vec<usize> = std::iter::once(0).chain(s.match_indices('\n').map(|(i, _)| i + 1)).collect();
    let line_of = |offset: usize| starts.iter().rposition(|&start| start <= offset).unwrap();
    let mut chosen = vec![false; starts.len()];
    for &(a, h) in sels {
        let (start, end) = (a.min(h), a.max(h));
        let first = line_of(start);
        let mut last = line_of(end);
        if start != end && last > first && end == starts[last] {
            last -= 1;
        }
        chosen[first..=last].iter_mut().for_each(|c| *c = true);
    }
    chosen
}

proptest! {
    /// インデントは選んだ空でない行の頭に単位を足した文字列と一致し、同じ単位の解除で元に戻る。
    #[test]
    fn indent_matches_string_model_and_unindent_reverts_it(
        s in "[a \t\n]{0,60}",
        raw in prop::collection::vec((0usize..61, 0usize..61), 1..4),
        use_tab in any::<bool>(),
    ) {
        let sels: Vec<(usize, usize)> = raw.iter().map(|&(a, h)| (a.min(s.len()), h.min(s.len()))).collect();
        let selections = Selections::from_vec(sels.iter().map(|&(a, h)| Selection::new(a, h)).collect(), 0);
        let merged: Vec<(usize, usize)> = selections.iter().map(|s| (s.anchor, s.head)).collect();
        let unit = if use_tab { "\t" } else { "   " };
        let chosen = model_lines(&s, &merged);
        let expected: Vec<String> = s
            .split('\n')
            .zip(&chosen)
            .map(|(line, &on)| if on && !line.is_empty() { format!("{unit}{line}") } else { line.to_owned() })
            .collect();

        let mut b = buffer(&s);
        let after = indent(&mut b, &selections, unit);
        prop_assert_eq!(content(&b), expected.join("\n"));
        for sel in after.iter() {
            prop_assert!(sel.anchor <= b.text().len() && sel.head <= b.text().len());
        }
        // 解除は選択範囲の掛かる行を見るので、インデントした行と同じ行に掛かる元の選択範囲で戻す。
        let lines = selected_lines(b.text(), &after, MAX_INDENT_LINES).unwrap();
        let edits = unindent_edits(b.text(), &lines, 3);
        b.apply_edits(&edits, &after, Instant::now());
        prop_assert_eq!(content(&b), s);
    }
}

fn walked_lines(text: &Text) -> Vec<std::ops::Range<usize>> {
    let all = Selections::single(Selection::new(0, text.len()));
    let mut lines = selected_lines(text, &all, usize::MAX).unwrap();
    // 末尾の行頭ちょうどで終わる選択は、その（空の）行を含めない。木から引いた側と揃える。
    if text.line_count() > lines.len() {
        lines.push(text.len()..text.len());
    }
    lines
}

#[test]
fn walks_lines_longer_than_the_scan_window() {
    let long = "x".repeat(SCAN_WINDOWS[2] + 10);
    let s = format!("a\r\n{long}\r\nb\n{long}");
    let mut add = AddBuffer::new();
    let text = Text::from_str(&s, &mut add);
    let expected: Vec<_> = (0..text.line_count()).map(|line| text.line_range(line)).collect();
    assert_eq!(walked_lines(&text), expected);
}

proptest! {
    /// 前から区切りを探した行の範囲は、木から引いた行の範囲と一致する（CRLF・CR を含む）。
    #[test]
    fn walking_lines_matches_line_ranges(s in "[a\r\n]{0,60}") {
        let mut add = AddBuffer::new();
        let mut text = Text::new();
        for ch in s.chars() {
            text = text.insert(text.len(), &ch.to_string(), &mut add);
        }
        let expected: Vec<_> = (0..text.line_count()).map(|line| text.line_range(line)).collect();
        prop_assert_eq!(walked_lines(&text), expected);
    }
}

#[test]
fn adjacent_selections_do_not_grow_into_the_next_line() {
    let mut b = buffer("ab\ncd\n");
    let sels = Selections::from_vec(vec![Selection::new(0, 3), Selection::new(3, 5)], 0);
    let after = indent(&mut b, &sels, "\t");
    assert_eq!(content(&b), "\tab\n\tcd\n");
    assert_eq!(ranges(&after), vec![(0, 4), (4, 7)]);

    let mut b = buffer("ab\ncd\n");
    let sels = Selections::from_vec(vec![Selection::new(0, 3), Selection::caret(4)], 0);
    let after = indent(&mut b, &sels, "\t");
    assert_eq!(ranges(&after), vec![(0, 4), (6, 6)]);
}

#[test]
fn stops_at_the_line_limit() {
    let b = buffer("a\nb\nc");
    let all = Selections::single(Selection::new(0, b.text().len()));
    assert!(selected_lines(b.text(), &all, 2).is_none());
    assert_eq!(selected_lines(b.text(), &all, 3).unwrap().len(), 3);
}

#[test]
fn offset_map_moves_positions_through_inserts_and_deletes() {
    let edits = vec![Edit { range: 2..2, text: "xx".into() }, Edit { range: 5..8, text: String::new() }];
    let map = OffsetMap::new(&edits);
    assert_eq!(map.map(2, false), 4);
    assert_eq!(map.map(2, true), 2);
    assert_eq!(map.map(6, false), 7, "inside a deletion moves to its start");
    assert_eq!(map.map(9, false), 8);
}
