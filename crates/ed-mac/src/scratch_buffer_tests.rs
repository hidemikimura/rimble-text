use super::*;

fn buffer(lines: &[&str]) -> ScratchBuffer {
    ScratchBuffer::new(lines.iter().map(|s| (*s).to_owned()).collect())
}

fn text(b: &ScratchBuffer) -> String {
    (0..b.line_count()).map(|i| b.display_line(i).unwrap().text).collect::<Vec<_>>().join("\n")
}

#[test]
fn inserts_text_with_newlines_and_moves_cursor_to_end() {
    let mut b = buffer(&["ab"]);
    b.set_cursor(Cursor { line: 0, byte: 1 });
    b.insert_text("X\nY", None);
    assert_eq!(text(&b), "aX\nYb");
    assert_eq!(b.cursor(), Cursor { line: 1, byte: 1 });
}

#[test]
fn shows_marked_text_at_cursor_without_changing_buffer() {
    let mut b = buffer(&["ab"]);
    b.set_cursor(Cursor { line: 0, byte: 1 });
    b.set_marked_text("にほん", 0..3, None);
    let line = b.display_line(0).unwrap();
    assert_eq!(line.text, "aにほんb");
    assert_eq!(line.marked, Some(1..10));
    assert_eq!(line.marked_selected, Some(1..10));
    assert_eq!(b.marked_range_utf16(), Some(1..4));
    assert_eq!(b.selected_range_utf16(), 1..4);
    assert_eq!(b.caret_display_byte(), 10);
}

#[test]
fn insert_text_replaces_marked_text() {
    let mut b = buffer(&["ab"]);
    b.set_cursor(Cursor { line: 0, byte: 1 });
    b.set_marked_text("にほん", 3..3, None);
    b.insert_text("日本", None);
    assert_eq!(text(&b), "a日本b");
    assert!(b.marked().is_none());
    assert_eq!(b.cursor_utf16(), 3);
}

#[test]
fn empty_marked_text_cancels_composition() {
    let mut b = buffer(&["ab"]);
    b.set_marked_text("x", 1..1, None);
    b.set_marked_text("", 0..0, None);
    assert!(b.marked().is_none());
    assert_eq!(text(&b), "ab");
}

#[test]
fn unmark_commits_marked_text() {
    let mut b = buffer(&[""]);
    b.set_marked_text("かな", 2..2, None);
    b.unmark_text();
    assert_eq!(text(&b), "かな");
    assert_eq!(b.cursor_utf16(), 2);
}

#[test]
fn replacement_range_deletes_existing_text_for_reconversion() {
    let mut b = buffer(&["日本語"]);
    b.set_marked_text("にほん", 0..3, Some(0..2));
    assert_eq!(b.display_line(0).unwrap().text, "にほん語");
    b.insert_text("二本", None);
    assert_eq!(text(&b), "二本語");
}

#[test]
fn converts_document_utf16_offsets_across_lines() {
    let b = buffer(&["a😀", "あい"]);
    assert_eq!(b.line_start_utf16(1), 4);
    assert_eq!(b.cursor_from_utf16(4), Cursor { line: 1, byte: 0 });
    assert_eq!(b.cursor_from_utf16(5), Cursor { line: 1, byte: 3 });
    assert_eq!(b.cursor_from_utf16(99), Cursor { line: 1, byte: 6 });
}

#[test]
fn substring_spans_lines_and_reports_actual_range() {
    let b = buffer(&["ab", "cd"]);
    assert_eq!(b.substring_utf16(1..4), ("b\nc".to_owned(), 1..4));
    assert_eq!(b.substring_utf16(3..99), ("cd".to_owned(), 3..5));
}

#[test]
fn delete_backward_joins_lines_and_removes_whole_chars() {
    let mut b = buffer(&["a", "😀"]);
    b.set_cursor(Cursor { line: 1, byte: 4 });
    b.delete_backward();
    assert_eq!(text(&b), "a\n");
    b.delete_backward();
    assert_eq!(text(&b), "a");
    assert_eq!(b.cursor(), Cursor { line: 0, byte: 1 });
}

#[test]
fn delete_forward_joins_next_line() {
    let mut b = buffer(&["a", "b"]);
    b.set_cursor(Cursor { line: 0, byte: 1 });
    b.delete_forward();
    assert_eq!(text(&b), "ab");
}

#[test]
fn cursor_moves_across_line_boundaries() {
    let mut b = buffer(&["aあ", "b"]);
    b.set_cursor(Cursor { line: 0, byte: 4 });
    b.move_right();
    assert_eq!(b.cursor(), Cursor { line: 1, byte: 0 });
    b.move_left();
    b.move_left();
    assert_eq!(b.cursor(), Cursor { line: 0, byte: 1 });
    b.move_vertical(1);
    assert_eq!(b.cursor(), Cursor { line: 1, byte: 1 });
    b.move_vertical(-5);
    assert_eq!(b.cursor(), Cursor { line: 0, byte: 1 });
}

#[test]
fn maps_display_utf16_positions_through_marked_text() {
    let mut b = buffer(&["ab", "cd"]);
    b.set_cursor(Cursor { line: 0, byte: 1 });
    b.set_marked_text("かな", 0..2, None);
    // 表示上の文書: "aかなb\ncd"
    assert_eq!(b.display_position_from_utf16(0), Cursor { line: 0, byte: 0 });
    assert_eq!(b.display_position_from_utf16(2), Cursor { line: 0, byte: 4 });
    assert_eq!(b.display_position_from_utf16(4), Cursor { line: 0, byte: 8 });
    assert_eq!(b.display_position_from_utf16(5), Cursor { line: 1, byte: 0 });
    assert_eq!(b.utf16_from_display_position(0, 4), 2);
    assert_eq!(b.utf16_from_display_position(1, 1), 6);
}
