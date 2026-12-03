use super::*;
use ed_core::AddBuffer;

fn text(s: &str) -> Text {
    Text::from_str(s, &mut AddBuffer::new())
}

#[test]
fn display_line_splices_marked_text_at_caret() {
    let t = text("ab\ncd");
    let marked = MarkedText::new("かな".into(), 0..1);
    let doc = ImeDocument { text: &t, caret: 4, marked: Some(&marked) };
    let line = doc.display_line(1);
    assert_eq!(line.text, "cかなd");
    assert_eq!(line.marked, Some(1..7));
    assert_eq!(line.marked_selected, Some(1..4));
    assert_eq!(doc.display_line(0).text, "ab");
    assert_eq!(line.display_byte(5), 8);
    assert_eq!(line.buffer_offset(8), 5);
    assert_eq!(line.buffer_offset(4), 4);
}

#[test]
fn ranges_without_marked_text_follow_selection() {
    let t = text("aあb");
    let doc = ImeDocument { text: &t, caret: 1, marked: None };
    assert_eq!(doc.selected_range(1..4), 1..2);
    assert_eq!(doc.marked_range(), None);
}

#[test]
fn maps_positions_through_marked_text() {
    let t = text("ab\ncd");
    let marked = MarkedText::new("かな".into(), 0..2);
    let doc = ImeDocument { text: &t, caret: 1, marked: Some(&marked) };
    // 表示上の文書: "aかなb\ncd"（UTF-16: a=0, か=1, な=2, b=3, \n=4, c=5）
    assert_eq!(doc.marked_range(), Some(1..3));
    assert_eq!(doc.selected_range(0..0), 1..3);
    assert_eq!(doc.display_position(0), (0, 0));
    assert_eq!(doc.display_position(2), (0, 4));
    assert_eq!(doc.display_position(3), (0, 7));
    assert_eq!(doc.display_position(4), (0, 8));
    assert_eq!(doc.display_position(5), (1, 0));
    assert_eq!(doc.display_utf16(0, 0), 0);
    assert_eq!(doc.display_utf16(0, 4), 2);
    assert_eq!(doc.display_utf16(0, 7), 3);
    assert_eq!(doc.display_utf16(1, 1), 6);
}

#[test]
fn substring_spans_buffer_and_marked_text() {
    let t = text("ab\ncd");
    let marked = MarkedText::new("かな".into(), 0..2);
    let doc = ImeDocument { text: &t, caret: 1, marked: Some(&marked) };
    assert_eq!(doc.substring(0..4), ("aかなb".to_owned(), 0..4));
    assert_eq!(doc.substring(2..6), ("なb\nc".to_owned(), 2..6));
    assert_eq!(doc.substring(5..99), ("cd".to_owned(), 5..7));
    let plain = ImeDocument { text: &t, caret: 1, marked: None };
    assert_eq!(plain.substring(1..4), ("b\nc".to_owned(), 1..4));
}
