use ed_core::AddBuffer;

use super::*;
use crate::motion::tests::Mono;

fn text(s: &str) -> Text {
    Text::from_str(s, &mut AddBuffer::new())
}

fn ranges(selections: &Selections) -> Vec<Range<usize>> {
    selections.iter().map(Selection::range).collect()
}

fn many(items: &[Range<usize>], primary: usize) -> Selections {
    Selections::from_vec(items.iter().map(|r| Selection::new(r.start, r.end)).collect(), primary)
}

#[test]
fn word_range_finds_the_word_under_the_offset() {
    let t = text("foo bar\nbaz");
    assert_eq!(word_range(&t, 5), 4..7);
    assert_eq!(word_range(&t, 1), 0..3);
    assert_eq!(word_range(&t, 3), 0..3);
    assert_eq!(word_range(&t, 11), 8..11);
    assert_eq!(word_range(&t, 7), 4..7);
}

#[test]
fn cmd_d_on_carets_expands_every_caret_to_its_word() {
    let t = text("foo bar foo");
    let carets = many(&[1..1, 5..5], 1);
    let Some(Occurrence::Expanded(expanded)) = next_occurrence(&t, &carets, false) else { panic!() };
    assert_eq!(ranges(&expanded), vec![0..3, 4..7]);
    assert_eq!(expanded.primary().range(), 4..7);
}

#[test]
fn cmd_d_outside_a_word_does_nothing() {
    let t = text("foo  bar");
    assert_eq!(next_occurrence(&t, &Selections::caret(4), false), None);
}

#[test]
fn cmd_d_on_a_selection_searches_its_text_after_it() {
    let t = text("foo bar foo");
    let sel = Selections::single(Selection::new(0, 3));
    let Some(Occurrence::Find { query, after }) = next_occurrence(&t, &sel, true) else { panic!() };
    assert_eq!(after, 3);
    assert_eq!(query, Query { pattern: "foo".into(), regex: false, case_sensitive: true, whole_word: true });
}

#[test]
fn adding_and_skipping_occurrences() {
    let sel = Selections::single(Selection::new(0, 3));
    let added = add_occurrence(&sel, 8..11, None);
    assert_eq!(ranges(&added), vec![0..3, 8..11]);
    assert_eq!(added.primary().range(), 8..11);
    let skipped = add_occurrence(&added, 12..15, Some(8..11));
    assert_eq!(ranges(&skipped), vec![0..3, 12..15]);
    assert_eq!(skipped.primary().range(), 12..15);
}

#[test]
fn overlaps_any_uses_sorted_ranges() {
    let taken = [0..3, 8..11];
    assert!(overlaps_any(&taken, &(0..3)));
    assert!(overlaps_any(&taken, &(10..12)));
    assert!(!overlaps_any(&taken, &(3..8)));
    assert!(!overlaps_any(&taken, &(11..14)));
}

#[test]
fn carets_are_added_on_adjacent_lines_at_the_same_x() {
    let t = text("abcdef\nab\nabcdef");
    let mut metrics = Mono;
    let mut ctx = MoveContext { text: &t, metrics: &mut metrics, page_lines: 2 };
    let one = add_carets_vertically(&mut ctx, &Selections::caret(4), false);
    assert_eq!(ranges(&one), vec![4..4, 9..9]);
    assert_eq!(one.primary().head, 9);
    // 短い行を越えても元の x を保つ。
    let two = add_carets_vertically(&mut ctx, &one, false);
    assert_eq!(ranges(&two), vec![4..4, 9..9, 14..14]);
    assert_eq!(two.primary().head, 14);
    // 先頭の行より上には足さない。
    assert_eq!(add_carets_vertically(&mut ctx, &Selections::caret(2), true), Selections::caret(2));
}

#[test]
fn split_into_lines_makes_one_selection_per_line() {
    let t = text("ab\ncd\nef\n");
    let sel = Selections::from_vec(vec![Selection::new(1, 9), Selection::caret(0)], 0);
    let split = split_into_lines(&t, &sel, 10).unwrap();
    assert_eq!(ranges(&split), vec![0..0, 1..2, 3..5, 6..8]);
    assert_eq!(split_into_lines(&t, &sel, 3), None);
}

#[test]
fn column_selection_skips_lines_shorter_than_the_left_edge() {
    let t = text("abcdef\nab\nabcdef");
    let mut metrics = Mono;
    let mut ctx = MoveContext { text: &t, metrics: &mut metrics, page_lines: 2 };
    let cols = column_selections(&mut ctx, (0, 30.0), (2, 50.0));
    assert_eq!(ranges(&cols), vec![3..5, 13..15]);
    assert_eq!(cols.primary().range(), 13..15);
    // 上へドラッグしても同じ範囲。主選択はドラッグ中の行。
    let up = column_selections(&mut ctx, (2, 30.0), (0, 50.0));
    assert_eq!(ranges(&up), vec![3..5, 13..15]);
    assert_eq!(up.primary().range(), 3..5);
}

#[test]
fn presses_while_waiting_are_replayed_in_order() {
    let mut queue = OccurrenceQueue::default();
    assert!(!queue.defer(false));
    queue.start();
    assert!(queue.defer(true));
    assert!(queue.defer(false));
    assert_eq!(queue.finish(), Some(true));
    assert_eq!(queue.finish(), Some(false));
    assert_eq!(queue.finish(), None);
}

#[test]
fn clearing_drops_presses_queued_for_an_unused_result() {
    let mut queue = OccurrenceQueue::default();
    queue.start();
    assert!(queue.defer(false));
    assert!(queue.defer(false));
    queue.clear();
    assert!(!queue.defer(false));
    assert_eq!(queue.finish(), None);
}

#[test]
fn column_selection_stops_at_the_shaped_line_limit() {
    let t = text(&"ab\n".repeat(MAX_SHAPED_CARETS + 10));
    let mut metrics = Mono;
    let mut ctx = MoveContext { text: &t, metrics: &mut metrics, page_lines: 2 };
    let cols = column_selections(&mut ctx, (0, 0.0), (MAX_SHAPED_CARETS + 5, 10.0));
    assert_eq!(cols.len(), MAX_SHAPED_CARETS);
    assert_eq!(cols.primary().range(), (MAX_SHAPED_CARETS - 1) * 3..(MAX_SHAPED_CARETS - 1) * 3 + 1);
}
