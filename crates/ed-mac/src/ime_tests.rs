use super::*;
use ed_core::AddBuffer;

fn text(s: &str) -> Text {
    Text::from_str(s, &mut AddBuffer::new())
}

#[test]
fn display_at_splices_marked_text_at_caret() {
    let t = text("ab\ncd");
    let marked = MarkedText::new("かな".into(), 0..1);
    let doc = ImeDocument { text: &t, caret: 4, marked: Some(&marked) };
    let line = doc.display_at(1, 3);
    assert_eq!(line.text, "cかなd");
    assert_eq!(line.marked, Some(1..7));
    assert_eq!(line.marked_selected, Some(1..4));
    assert_eq!(doc.display_at(0, 0).text, "ab");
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
    let position = |utf16| {
        let (line, display, byte) = doc.display_position(utf16);
        (line, display.buffer_start, byte)
    };
    assert_eq!(position(0), (0, 0, 0));
    assert_eq!(position(2), (0, 0, 4));
    assert_eq!(position(3), (0, 0, 7));
    assert_eq!(position(4), (0, 0, 8));
    assert_eq!(position(5), (1, 3, 0));
    let first = doc.display_at(0, 0);
    assert_eq!(doc.display_utf16(&first, 0), 0);
    assert_eq!(doc.display_utf16(&first, 4), 2);
    assert_eq!(doc.display_utf16(&first, 7), 3);
    assert_eq!(doc.display_utf16(&doc.display_at(1, 3), 1), 6);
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

#[test]
fn a_long_line_is_cut_into_chunks_and_marked_text_goes_into_the_caret_chunk() {
    use crate::long_line::{CHUNK_BYTES, LONG_LINE_BYTES};
    let t = text(&format!("x\n{}", "a".repeat(LONG_LINE_BYTES * 2)));
    let caret = 2 + CHUNK_BYTES + 10;
    let marked = MarkedText::new("かな".into(), 0..2);
    let doc = ImeDocument { text: &t, caret, marked: Some(&marked) };
    let chunk = doc.display_at(1, caret);
    assert_eq!(chunk.buffer_start, 2 + CHUNK_BYTES);
    assert_eq!(chunk.text.len(), CHUNK_BYTES + "かな".len());
    assert_eq!(chunk.marked, Some(10..16));
    assert!(doc.display_at(1, 2).marked.is_none(), "other chunks have no marked text");
    let caret_utf16 = t.offset_to_utf16(caret);
    let (line, display, byte) = doc.display_position(caret_utf16 + 1);
    assert_eq!((line, display.buffer_start, byte), (1, 2 + CHUNK_BYTES, 13));
    assert_eq!(doc.display_utf16(&display, byte), caret_utf16 + 1);
    let (_, after, byte) = doc.display_position(caret_utf16 + 3);
    assert_eq!(after.buffer_offset(byte), caret + 1);
}
