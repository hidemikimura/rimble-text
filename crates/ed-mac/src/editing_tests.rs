use std::time::{Duration, Instant};

use ed_core::{AddBuffer, Buffer};

use super::*;
use crate::workspace::Workspace;

struct Mono;

impl LineMetrics for Mono {
    fn x_for_byte(&mut self, line: &str, byte: usize) -> f64 {
        line[..byte].chars().count() as f64
    }
    fn byte_for_x(&mut self, line: &str, x: f64) -> usize {
        line.char_indices().nth(x as usize).map_or(line.len(), |(i, _)| i)
    }
    fn next_grapheme(&self, s: &str, byte: usize) -> usize {
        byte + s[byte..].chars().next().map_or(0, char::len_utf8)
    }
    fn prev_grapheme(&self, s: &str, byte: usize) -> usize {
        byte - s[..byte].chars().next_back().map_or(0, char::len_utf8)
    }
}

fn workspace_with(content: &str) -> Workspace {
    let mut ws = Workspace::new(10.0);
    let mut add = AddBuffer::new();
    let text = Text::from_str(content, &mut add);
    ws.active_mut().document.buffer = Buffer::new(text, add);
    ws
}

fn content(tab: &Tab) -> String {
    let t = tab.document.buffer.text();
    t.slice_to_string(0..t.len())
}

#[test]
fn typing_groups_into_one_undo_step() {
    let mut ws = workspace_with("");
    let tab = ws.active_mut();
    let now = Instant::now();
    type_text(tab, "a", now);
    type_text(tab, "b", now + Duration::from_millis(100));
    assert_eq!(content(tab), "ab");
    assert!(undo(tab));
    assert_eq!(content(tab), "");
    assert!(redo(tab));
    assert_eq!(content(tab), "ab");
}

#[test]
fn newline_keeps_indent_and_uses_document_line_ending() {
    let mut ws = workspace_with("  foo\r\nbar");
    let tab = ws.active_mut();
    tab.view.selections = Selections::caret(5);
    insert_newline(tab, Instant::now());
    assert_eq!(content(tab), "  foo\r\n  \r\nbar");
    assert_eq!(tab.view.selections.primary().head, 9);
    type_text(tab, "x\ny", Instant::now());
    assert_eq!(content(tab), "  foo\r\n  x\r\ny\r\nbar");
}

#[test]
fn delete_backward_and_word() {
    let mut ws = workspace_with("foo bar");
    let tab = ws.active_mut();
    tab.view.selections = Selections::caret(7);
    delete(tab, Motion::Left, &mut Mono, Instant::now());
    assert_eq!(content(tab), "foo ba");
    delete(tab, Motion::WordLeft, &mut Mono, Instant::now());
    assert_eq!(content(tab), "foo ");
    delete_to_line_start(tab, Instant::now());
    assert_eq!(content(tab), "");
}

#[test]
fn copy_and_cut_whole_line_when_nothing_selected() {
    let mut ws = workspace_with("one\ntwo\nthree");
    let tab = ws.active_mut();
    tab.view.selections = Selections::caret(5);
    assert_eq!(copied_text(tab), "two\n");
    assert_eq!(cut(tab, Instant::now()), "two\n");
    assert_eq!(content(tab), "one\nthree");
    tab.view.selections = Selections::single(Selection::new(0, 3));
    assert_eq!(copied_text(tab), "one");
}

#[test]
fn paste_distributes_lines_over_multiple_carets() {
    let mut ws = workspace_with("a\nb");
    let tab = ws.active_mut();
    tab.view.selections = Selections::from_vec(vec![Selection::caret(1), Selection::caret(3)], 0);
    paste(tab, "X\r\nY", Instant::now());
    assert_eq!(content(tab), "aX\nbY");
    tab.view.selections = Selections::caret(0);
    paste(tab, "P\nQ", Instant::now());
    assert_eq!(content(tab), "P\nQaX\nbY");
}
