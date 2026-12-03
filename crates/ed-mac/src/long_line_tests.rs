use super::*;
use ed_core::AddBuffer;

const CELL: f64 = 8.0;
const WIDE: f64 = 14.0;
const WIDTHS: CharWidths = CharWidths { half: CELL, wide: WIDE };

fn text(s: &str) -> Text {
    Text::from_str(s, &mut AddBuffer::new())
}

#[test]
fn a_short_line_is_one_span_at_x_zero() {
    let t = text("ab\nあいう\n");
    let line = t.line_range(1);
    assert_eq!(chunk_range(&t, &line, line.start + 3), line);
    assert_eq!(chunk_at_x(&t, &line, 1000.0, WIDTHS), line);
    assert_eq!(chunks_in(&t, &line, 0.0..10.0, WIDTHS), vec![line.clone()]);
    assert_eq!(span_x(&t, line.start, line.start, WIDTHS), 0.0);
    assert_eq!(estimated_width(&t, &line, WIDTHS), None);
}

#[test]
fn a_long_line_is_split_into_fixed_chunks() {
    let content = "a".repeat(LONG_LINE_BYTES + 10);
    let t = text(&format!("x\n{content}\nend"));
    let line = t.line_range(1);
    let base = line.start;
    assert_eq!(chunk_range(&t, &line, base + 5000), base + CHUNK_BYTES..base + 2 * CHUNK_BYTES);
    assert_eq!(chunk_range(&t, &line, base), base..base + CHUNK_BYTES);
    let last = chunk_range(&t, &line, line.end);
    assert_eq!(last.end, line.end);
    assert!(last.start < line.end);
    assert_eq!(span_x(&t, base, base + CHUNK_BYTES, WIDTHS), CHUNK_BYTES as f64 * CELL);
    assert_eq!(estimated_width(&t, &line, WIDTHS), Some(content.len() as f64 * CELL));
}

#[test]
fn chunks_are_found_from_x() {
    let t = text(&"a".repeat(LONG_LINE_BYTES * 2));
    let line = t.line_range(0);
    let chunk = CHUNK_BYTES as f64 * CELL;
    assert_eq!(chunk_at_x(&t, &line, chunk * 2.5, WIDTHS), 2 * CHUNK_BYTES..3 * CHUNK_BYTES);
    assert_eq!(chunk_at_x(&t, &line, -5.0, WIDTHS), 0..CHUNK_BYTES);
    assert_eq!(chunk_at_x(&t, &line, f64::MAX, WIDTHS), chunk_range(&t, &line, line.end));
    let visible = chunks_in(&t, &line, chunk * 0.9..chunk * 2.1, WIDTHS);
    assert_eq!(visible, vec![0..CHUNK_BYTES, CHUNK_BYTES..2 * CHUNK_BYTES, 2 * CHUNK_BYTES..3 * CHUNK_BYTES]);
}

#[test]
fn chunks_start_on_char_boundaries_and_wide_chars_use_the_wide_width() {
    let content = "あ".repeat(LONG_LINE_BYTES / 3 + 100);
    let t = text(&format!("x\n{content}"));
    let line = t.line_range(1);
    let mut at = line.start;
    while at < line.end {
        let chunk = chunk_range(&t, &line, at);
        assert_eq!(chunk.start, at, "chunks are contiguous");
        assert_eq!((chunk.start - line.start) % 3, 0, "chunk starts on a char boundary");
        let chars = (chunk.start - line.start) / 3;
        assert_eq!(span_x(&t, line.start, chunk.start, WIDTHS), chars as f64 * WIDE);
        at = chunk.end;
    }
    assert_eq!(at, line.end);
}

#[test]
fn windows_stay_inside_the_line_on_char_boundaries() {
    let content = "あ".repeat(LONG_LINE_BYTES);
    let t = text(&format!("x\n{content}\ny"));
    let line = t.line_range(1);
    let w = window(&t, &line, line.start + 3000, line.start + 3000);
    assert!(w.start >= line.start && w.end <= line.end);
    assert_eq!((w.start - line.start) % 3, 0);
    assert_eq!((w.end - line.start) % 3, 0);
    assert!(w.end - w.start <= 2 * WINDOW_BYTES);
    assert_eq!(window(&t, &line, line.start, line.start).start, line.start);
}

#[test]
fn the_caret_at_a_chunk_boundary_belongs_to_the_later_chunk() {
    let line = 0..10;
    assert!(caret_in(&(0..5), &line, 0));
    assert!(!caret_in(&(0..5), &line, 5));
    assert!(caret_in(&(5..10), &line, 5));
    assert!(caret_in(&(5..10), &line, 10), "the line end belongs to the last chunk");
}
