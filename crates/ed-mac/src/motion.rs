//! カーソル移動。文字単位の移動は書記素クラスタ（絵文字の結合など）を1つとして扱う。
//!
//! 書記素境界と x 座標は表示系（CoreText）に依存するので `LineMetrics` 越しに受け取る。
//! 行が長くても計算量が一定になるよう、書記素境界・単語・インデントはカーソル周辺の窓だけで、
//! x 座標は長大行の塊（`long_line`）だけで求める。

use std::ops::Range;

use ed_core::{Selection, Selections, Text, next_word_end, prev_word_start};

use crate::long_line::{self, CharWidths};

/// 書記素境界を探すときに切り出す窓の大きさ（バイト）。
const GRAPHEME_WINDOW: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    DocStart,
    DocEnd,
    PageUp,
    PageDown,
}

/// 表示系から得る行の幾何と書記素境界。
pub trait LineMetrics {
    /// 行内バイト位置のキャレット x 座標。
    fn x_for_byte(&mut self, line: &str, byte: usize) -> f64;
    /// x 座標に最も近い文字境界。
    fn byte_for_x(&mut self, line: &str, x: f64) -> usize;
    /// `byte` の次の書記素境界（`byte < s.len()`）。
    fn next_grapheme(&self, s: &str, byte: usize) -> usize;
    /// `byte` の前の書記素境界（`byte > 0`）。
    fn prev_grapheme(&self, s: &str, byte: usize) -> usize;
    /// 半角・全角1文字の幅（長大行の塊の横位置の概算に使う）。
    fn char_widths(&self) -> CharWidths;
}

pub struct MoveContext<'a, M: LineMetrics> {
    pub text: &'a Text,
    pub metrics: &'a mut M,
    pub page_lines: usize,
}

impl<M: LineMetrics> MoveContext<'_, M> {
    /// 全ての選択範囲を動かす。`extend` なら anchor を残して選択を広げる。
    pub fn move_all(&mut self, selections: &Selections, motion: Motion, extend: bool) -> Selections {
        selections.map(|sel| self.move_one(sel, motion, extend))
    }

    fn move_one(&mut self, sel: &Selection, motion: Motion, extend: bool) -> Selection {
        if !extend && !sel.is_empty() {
            match motion {
                Motion::Left => return Selection::caret(sel.range().start),
                Motion::Right => return Selection::caret(sel.range().end),
                _ => {}
            }
        }
        match motion {
            Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown => self.vertical(sel, motion, extend),
            _ => sel.moved_to(self.target(sel.head, motion), extend),
        }
    }

    /// 移動先のオフセット（上下移動以外）。削除コマンドの範囲計算にも使う。
    pub fn target(&mut self, head: usize, motion: Motion) -> usize {
        let text = self.text;
        let line = text.line_of_offset(head);
        let range = text.line_range(line);
        match motion {
            Motion::Left if head <= range.start => text.prev_char_offset(head),
            Motion::Right if head >= range.end => text.next_char_offset(head),
            Motion::Left => self.prev_grapheme_in_line(head, range.start),
            Motion::Right => self.next_grapheme_in_line(head, range.end),
            Motion::WordLeft if head <= range.start => text.prev_char_offset(head),
            Motion::WordRight if head >= range.end => text.next_char_offset(head),
            Motion::WordLeft => {
                let start = long_line::window(text, &range, head, head).start;
                start + prev_word_start(&text.slice_to_string(start..head), head - start)
            }
            Motion::WordRight => {
                let end = long_line::window(text, &range, head, head).end;
                head + next_word_end(&text.slice_to_string(head..end), 0)
            }
            Motion::LineStart => {
                let indent_window = range.start..long_line::window(text, &range, range.start, range.start).end;
                smart_line_start(&text.slice_to_string(indent_window), head - range.start) + range.start
            }
            Motion::LineEnd => range.end,
            Motion::DocStart => 0,
            Motion::DocEnd => text.len(),
            Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown => head,
        }
    }

    fn prev_grapheme_in_line(&self, head: usize, line_start: usize) -> usize {
        let start = self.text.clamp_offset(head.saturating_sub(GRAPHEME_WINDOW).max(line_start));
        let window = self.text.slice_to_string(start..head);
        start + self.metrics.prev_grapheme(&window, window.len())
    }

    fn next_grapheme_in_line(&self, head: usize, line_end: usize) -> usize {
        let end = self.text.clamp_offset((head + GRAPHEME_WINDOW).min(line_end));
        let end = if end <= head { self.text.next_char_offset(head).min(line_end) } else { end };
        let window = self.text.slice_to_string(head..end);
        head + self.metrics.next_grapheme(&window, 0)
    }

    fn vertical(&mut self, sel: &Selection, motion: Motion, extend: bool) -> Selection {
        let text = self.text;
        let line = text.line_of_offset(sel.head);
        let goal_x = match sel.goal_x {
            Some(x) => x,
            None => self.x_in_line(&text.line_range(line), sel.head),
        };
        let last = text.line_count() - 1;
        let (target_line, edge) = match motion {
            Motion::Up => (line.checked_sub(1), 0),
            Motion::Down => ((line < last).then_some(line + 1), text.len()),
            Motion::PageUp => ((line > 0).then(|| line.saturating_sub(self.page_lines)), 0),
            _ => ((line < last).then(|| (line + self.page_lines).min(last)), text.len()),
        };
        let head = match target_line {
            Some(target) => self.offset_at_x(&text.line_range(target), goal_x),
            None => edge,
        };
        Selection { goal_x: target_line.map(|_| goal_x), ..sel.moved_to(head, extend) }
    }
}

impl<M: LineMetrics> MoveContext<'_, M> {
    /// 上（`up`）または下の行の、`sel` のキャレットと同じ x にあるキャレット（⌃⇧↑↓）。端の行なら `None`。
    pub fn caret_on_adjacent_line(&mut self, sel: &Selection, up: bool) -> Option<Selection> {
        let text = self.text;
        let line = text.line_of_offset(sel.head);
        let target = if up { line.checked_sub(1)? } else { Some(line + 1).filter(|&l| l < text.line_count())? };
        let goal_x = match sel.goal_x {
            Some(x) => x,
            None => self.x_in_line(&text.line_range(line), sel.head),
        };
        let head = self.offset_at_x(&text.line_range(target), goal_x);
        Some(Selection { goal_x: Some(goal_x), ..Selection::caret(head) })
    }

    /// 行 `line` の、行頭から `x` の位置に最も近いオフセットと、行末の x（矩形選択）。
    pub fn offset_and_end_x(&mut self, line: usize, x: f64) -> (usize, f64) {
        let range = self.text.line_range(line);
        let end_x = self.x_in_line(&range, range.end);
        (self.offset_at_x(&range, x), end_x)
    }
}

impl<M: LineMetrics> MoveContext<'_, M> {
    /// 行内のオフセットの、行頭からの x（長大行はその塊だけを切り出す。塊の位置は概算）。
    fn x_in_line(&mut self, line: &Range<usize>, offset: usize) -> f64 {
        let span = long_line::chunk_range(self.text, line, offset);
        let span_x = long_line::span_x(self.text, line.start, span.start, self.metrics.char_widths());
        span_x + self.metrics.x_for_byte(&self.text.slice_to_string(span.clone()), offset - span.start)
    }

    /// 行頭から `x` の位置に最も近い行内のオフセット。
    fn offset_at_x(&mut self, line: &Range<usize>, x: f64) -> usize {
        let widths = self.metrics.char_widths();
        let span = long_line::chunk_at_x(self.text, line, x, widths);
        let span_x = long_line::span_x(self.text, line.start, span.start, widths);
        let content = self.text.slice_to_string(span.clone());
        span.start + self.metrics.byte_for_x(&content, x - span_x).min(content.len())
    }
}

/// 行頭移動: 最初の非空白文字へ。既にそこにいれば行頭へ（Sublime と同じ）。
fn smart_line_start(line: &str, byte: usize) -> usize {
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    if byte == indent { 0 } else { indent }
}

/// 全選択。
pub fn select_all(text: &Text) -> Selections {
    Selections::single(Selection::new(0, text.len()))
}

#[cfg(test)]
#[path = "motion_tests.rs"]
pub(crate) mod tests;
