//! 長大行の行内仮想化（DESIGN.md 5章「M4 着手時の決定」）。
//!
//! `LONG_LINE_BYTES` を超える行は、`CHUNK_BYTES` ごとの塊（先頭は文字の先頭に合わせる）に分け、
//! 見えている塊だけを切り出してシェイピングする。塊の横位置は行頭からの文字数から見積もり
//! （UTF-8 で3バイト以上の文字を全角とみなし、半角幅・全角幅を掛ける。`Text::char_counts` で O(log n)）、
//! 塊の中は CoreText で正確に配置する。
//! 短い行は行全体を1つの塊（横位置0）として返すので、呼び出し側は行の長さで分岐しなくてよい。

use std::ops::Range;

use ed_core::Text;

/// これを超える長さ（バイト）の行を塊に分ける。
pub const LONG_LINE_BYTES: usize = 64 * 1024;
/// 長大行の塊の大きさ（バイト。数千文字）。
pub const CHUNK_BYTES: usize = 4 * 1024;
/// 長大行で、カーソル周辺だけを見る処理（単語・インデント）が切り出す片側の大きさ（バイト）。
pub const WINDOW_BYTES: usize = CHUNK_BYTES;

/// 横位置の見積もりに使う1文字の幅（ポイント）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharWidths {
    pub half: f64,
    /// 全角（CJK のフォールバックフォント）の幅。半角2文字分より狭いことが多いので実測値を使う。
    pub wide: f64,
}

fn is_long(line: &Range<usize>) -> bool {
    line.len() > LONG_LINE_BYTES
}

/// `offset` を含む塊。短い行なら行全体。行末は最後の塊に含める。
pub fn chunk_range(text: &Text, line: &Range<usize>, offset: usize) -> Range<usize> {
    if !is_long(line) {
        return line.clone();
    }
    let local = offset.clamp(line.start, line.end) - line.start;
    chunk(text, line, (local / CHUNK_BYTES).min(chunk_count(line) - 1))
}

/// 行頭から `x`（ポイント）の位置にある塊。短い行なら行全体。
pub fn chunk_at_x(text: &Text, line: &Range<usize>, x: f64, widths: CharWidths) -> Range<usize> {
    if !is_long(line) {
        return line.clone();
    }
    chunk(text, line, chunk_index_at_x(text, line, x, widths))
}

/// 横の区間 `xs`（行頭からのポイント）に重なる塊を左から順に。短い行なら行全体の1つ。
pub fn chunks_in(text: &Text, line: &Range<usize>, xs: Range<f64>, widths: CharWidths) -> Vec<Range<usize>> {
    if !is_long(line) {
        return vec![line.clone()];
    }
    let count = chunk_count(line);
    let mut out = Vec::new();
    let mut index = chunk_index_at_x(text, line, xs.start, widths);
    while index < count {
        let range = chunk(text, line, index);
        if !out.is_empty() && span_x(text, line.start, range.start, widths) >= xs.end {
            break;
        }
        out.push(range);
        index += 1;
    }
    out
}

/// 塊の先頭の、行頭からの x（概算）。行頭から始まる塊（短い行）は0。
pub fn span_x(text: &Text, line_start: usize, span_start: usize, widths: CharWidths) -> f64 {
    let (chars, wide) = text.char_counts(line_start..span_start);
    (chars - wide) as f64 * widths.half + wide as f64 * widths.wide
}

/// 長大行の幅の概算。短い行は `None`（レイアウトした幅を使う）。
pub fn estimated_width(text: &Text, line: &Range<usize>, widths: CharWidths) -> Option<f64> {
    is_long(line).then(|| span_x(text, line.start, line.end, widths))
}

/// `from..to` の前後に `WINDOW_BYTES` ずつ広げ、行の中・文字の境界に収めた範囲。
pub fn window(text: &Text, line: &Range<usize>, from: usize, to: usize) -> Range<usize> {
    let start = text.clamp_offset(from.saturating_sub(WINDOW_BYTES).max(line.start));
    let end = text.clamp_offset(to.saturating_add(WINDOW_BYTES).min(line.end));
    start.max(line.start)..end.max(start)
}

/// キャレット `head` をこの塊に描くか。塊の境目は後ろの塊、行末は最後の塊に属する。
pub fn caret_in(span: &Range<usize>, line: &Range<usize>, head: usize) -> bool {
    span.contains(&head) || (head == span.end && span.end == line.end)
}

fn chunk_count(line: &Range<usize>) -> usize {
    line.len().div_ceil(CHUNK_BYTES).max(1)
}

fn chunk(text: &Text, line: &Range<usize>, index: usize) -> Range<usize> {
    chunk_start(text, line, index)..chunk_start(text, line, index + 1)
}

/// `index` 番目の塊の先頭: 行頭から `index * CHUNK_BYTES` 以降で最初の文字の先頭。
fn chunk_start(text: &Text, line: &Range<usize>, index: usize) -> usize {
    let mut at = line.start.saturating_add(index.saturating_mul(CHUNK_BYTES));
    while at < line.end && text.byte_at(at).is_some_and(is_continuation) {
        at += 1;
    }
    at.min(line.end)
}

/// 先頭の x が `x` 以下の最後の塊（二分探索。各回 O(log n)）。
fn chunk_index_at_x(text: &Text, line: &Range<usize>, x: f64, widths: CharWidths) -> usize {
    let (mut low, mut high) = (0, chunk_count(line));
    while high - low > 1 {
        let mid = low + (high - low) / 2;
        if span_x(text, line.start, chunk_start(text, line, mid), widths) <= x {
            low = mid;
        } else {
            high = mid;
        }
    }
    low
}

fn is_continuation(byte: u8) -> bool {
    (byte as i8) < -0x40
}

#[cfg(test)]
#[path = "long_line_tests.rs"]
mod tests;
