use super::*;
use ed_core::AddBuffer;

/// テスト用: 1文字 = 10pt、書記素 = Unicode スカラー値。
pub(crate) struct Mono;

impl LineMetrics for Mono {
    fn x_for_byte(&mut self, line: &str, byte: usize) -> f64 {
        line[..byte].chars().count() as f64 * 10.0
    }
    fn byte_for_x(&mut self, line: &str, x: f64) -> usize {
        let n = (x / 10.0).round() as usize;
        line.char_indices().nth(n).map_or(line.len(), |(i, _)| i)
    }
    fn char_widths(&self) -> crate::long_line::CharWidths {
        crate::long_line::CharWidths { half: 10.0, wide: 10.0 }
    }
    fn next_grapheme(&self, s: &str, byte: usize) -> usize {
        byte + s[byte..].chars().next().map_or(0, char::len_utf8)
    }
    fn prev_grapheme(&self, s: &str, byte: usize) -> usize {
        byte - s[..byte].chars().next_back().map_or(0, char::len_utf8)
    }
}

fn text(s: &str) -> Text {
    Text::from_str(s, &mut AddBuffer::new())
}

fn run(t: &Text, at: usize, motion: Motion) -> Selection {
    let mut metrics = Mono;
    let mut ctx = MoveContext { text: t, metrics: &mut metrics, page_lines: 2 };
    ctx.move_all(&Selections::caret(at), motion, false).primary()
}

#[test]
fn left_right_cross_line_breaks_including_crlf() {
    let t = text("aあ\r\nb");
    assert_eq!(run(&t, 1, Motion::Right).head, 4);
    assert_eq!(run(&t, 4, Motion::Right).head, 6);
    assert_eq!(run(&t, 6, Motion::Left).head, 4);
    assert_eq!(run(&t, 4, Motion::Left).head, 1);
    assert_eq!(run(&t, 0, Motion::Left).head, 0);
}

#[test]
fn collapsing_a_selection_goes_to_its_edge() {
    let t = text("abcdef");
    let mut metrics = Mono;
    let mut ctx = MoveContext { text: &t, metrics: &mut metrics, page_lines: 2 };
    let sel = Selections::single(Selection::new(1, 4));
    assert_eq!(ctx.move_all(&sel, Motion::Left, false).primary(), Selection::caret(1));
    assert_eq!(ctx.move_all(&sel, Motion::Right, false).primary(), Selection::caret(4));
    assert_eq!(ctx.move_all(&sel, Motion::Right, true).primary().range(), 1..5);
}

#[test]
fn vertical_motion_keeps_goal_column() {
    let t = text("abcdef\nab\nabcdef");
    let mut metrics = Mono;
    let mut ctx = MoveContext { text: &t, metrics: &mut metrics, page_lines: 2 };
    let down = ctx.move_all(&Selections::caret(5), Motion::Down, false);
    assert_eq!(down.primary().head, 9);
    let down = ctx.move_all(&down, Motion::Down, false);
    assert_eq!(down.primary().head, 15, "goal x survives the short line");
    assert_eq!(ctx.move_all(&down, Motion::Down, false).primary().head, t.len());
    assert_eq!(ctx.move_all(&Selections::caret(3), Motion::Up, false).primary().head, 0);
    assert_eq!(ctx.move_all(&Selections::caret(3), Motion::PageDown, false).primary().head, 13);
}

#[test]
fn word_and_line_motions() {
    let t = text("  foo bar\nbaz");
    assert_eq!(run(&t, 2, Motion::WordRight).head, 5);
    assert_eq!(run(&t, 9, Motion::WordLeft).head, 6);
    assert_eq!(run(&t, 9, Motion::WordRight).head, 10);
    assert_eq!(run(&t, 7, Motion::LineStart).head, 2);
    assert_eq!(run(&t, 2, Motion::LineStart).head, 0);
    assert_eq!(run(&t, 3, Motion::LineEnd).head, 9);
    assert_eq!(run(&t, 3, Motion::DocEnd).head, t.len());
    assert_eq!(select_all(&t).primary().range(), 0..t.len());
}

#[test]
fn motions_on_a_long_line_read_only_nearby_chunks_and_keep_the_column() {
    use crate::long_line::{CHUNK_BYTES, LONG_LINE_BYTES};
    let long = format!("  {}", "ab ".repeat(LONG_LINE_BYTES / 3 + 10));
    let t = text(&format!("{long}\n{long}"));
    let second = long.len() + 1;
    let far = 3 * CHUNK_BYTES + 7;
    assert_eq!(run(&t, far, Motion::Down).head, second + far);
    assert_eq!(run(&t, second + far, Motion::Up).head, far);
    let at = 2 + 3 * 5000 + 1;
    assert_eq!(run(&t, at, Motion::WordRight).head, at + 1);
    assert_eq!(run(&t, at, Motion::WordLeft).head, at - 1);
    assert_eq!(run(&t, at, Motion::LineStart).head, 2);
    assert_eq!(run(&t, 2, Motion::LineStart).head, 0);
}
