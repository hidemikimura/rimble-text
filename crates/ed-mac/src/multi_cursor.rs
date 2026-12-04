//! 複数カーソルの操作（Sublime と同じ）: ⌘D・⌘K ⌘D・⌃⇧↑↓・⌘⇧L・⌥ドラッグ。AppKit 非依存。
//!
//! ⌘D の「次の出現」を探すのは O(n) なので計算用スレッドで行う。ここでは探す条件を作り、
//! 見つかった範囲を選択に足すところまでを受け持つ。

use std::collections::VecDeque;
use std::ops::Range;

use ed_core::{Selection, Selections, Text, next_word_end, prev_word_start};
use ed_search::Query;

use crate::find::MAX_SEED_BYTES;
use crate::long_line;
use crate::motion::{LineMetrics, MoveContext};

/// ⌘⇧L・矩形選択で作るカーソルの上限（「すべての一致を選択」と同じ）。
pub const MAX_CARETS: usize = crate::compute_worker::MATCH_LIMIT;

/// 行ごとに字形を組む操作（⌥ドラッグ・⌃⇧↑↓）で扱う行・カーソルの上限。メインスレッドで動くので、
/// 行のレイアウトのキャッシュ（4096 行）に収まる数に抑える。
pub const MAX_SHAPED_CARETS: usize = 4000;

/// `offset` の単語の範囲。単語の外なら空の範囲。長大行でも前後の窓だけを読む。
pub fn word_range(text: &Text, offset: usize) -> Range<usize> {
    let line = text.line_range(text.line_of_offset(offset));
    let window = long_line::window(text, &line, offset, offset);
    let content = text.slice_to_string(window.clone());
    let column = (offset - window.start).min(content.len());
    let end = next_word_end(&content, column);
    let start = prev_word_start(&content, end);
    if start <= column && column < end {
        return window.start + start..window.start + end;
    }
    // 単語の直後（行末など）にいるなら、その単語。
    let before = prev_word_start(&content, column);
    if before < column && next_word_end(&content, before) == column {
        return window.start + before..window.start + column;
    }
    offset..offset
}

/// ⌘D で次にすること。
#[derive(Clone, Debug, PartialEq)]
pub enum Occurrence {
    /// 主カーソルが空だった: 空のカーソルをそれぞれ単語に広げた（以後の ⌘D は単語単位で探す）。
    Expanded(Selections),
    /// 主選択の文字列を `after` から後ろへ探す（末尾まで行ったら先頭へ回る）。
    Find { query: Query, after: usize },
}

/// ⌘D: 主カーソルが空なら単語に広げ、選択していれば次の出現を探す条件を返す。
/// `whole_word` は、今の選択が前の ⌘D で単語に広げた結果のままか。何もできなければ `None`。
pub fn next_occurrence(text: &Text, selections: &Selections, whole_word: bool) -> Option<Occurrence> {
    let primary = selections.primary();
    if primary.is_empty() {
        if word_range(text, primary.head).is_empty() {
            return None;
        }
        let expanded = selections.map(|sel| {
            let word = if sel.is_empty() { word_range(text, sel.head) } else { sel.range() };
            Selection::new(word.start, word.end)
        });
        return Some(Occurrence::Expanded(expanded));
    }
    let range = primary.range();
    if range.len() > MAX_SEED_BYTES {
        return None;
    }
    let pattern = text.slice_to_string(range.clone());
    let query = Query { pattern, regex: false, case_sensitive: true, whole_word };
    Some(Occurrence::Find { query, after: range.end })
}

/// 結果を待つ間に押してよい ⌘D の数（それ以上は捨てる）。
const MAX_QUEUED: usize = 64;

/// ⌘D の検索は計算用スレッドで行うので、結果を待つ間に押された ⌘D（⌘K ⌘D なら `true`）を順に覚える。
#[derive(Debug, Default)]
pub struct OccurrenceQueue {
    pending: bool,
    queued: VecDeque<bool>,
}

impl OccurrenceQueue {
    /// 結果を待っているなら覚えて `true`（今は依頼しない）。
    pub fn defer(&mut self, skip: bool) -> bool {
        if self.pending && self.queued.len() < MAX_QUEUED {
            self.queued.push_back(skip);
        }
        self.pending
    }

    pub fn start(&mut self) {
        self.pending = true;
    }

    /// 結果を受け取った。待っていた次の ⌘D があれば返す。
    pub fn finish(&mut self) -> Option<bool> {
        self.pending = false;
        self.queued.pop_front()
    }

    /// 結果を使わなかった（編集・タブの切り替え・見つからない）。待っていた ⌘D も捨てる。
    pub fn clear(&mut self) {
        self.pending = false;
        self.queued.clear();
    }
}

/// 見つかった出現 `found` を主選択として足す。`skip` は ⌘K ⌘D で外す選択（依頼した時の主選択）。
pub fn add_occurrence(selections: &Selections, found: Range<usize>, skip: Option<Range<usize>>) -> Selections {
    let mut items: Vec<Selection> =
        selections.iter().copied().filter(|sel| skip.as_ref() != Some(&sel.range())).collect();
    items.push(Selection::new(found.start, found.end));
    let primary = items.len() - 1;
    Selections::from_vec(items, primary)
}

/// `range` が昇順で重ならない `taken` のどれかと重なるか（⌘D で選択済みの出現を飛ばす）。
pub fn overlaps_any(taken: &[Range<usize>], range: &Range<usize>) -> bool {
    let index = taken.partition_point(|t| t.end <= range.start);
    taken.get(index).is_some_and(|t| t.start < range.end)
}

/// ⌃⇧↑↓: 各カーソルの上（`up`）または下の行の同じ x にカーソルを足す。足した端のものが主カーソル。
pub fn add_carets_vertically<M: LineMetrics>(
    ctx: &mut MoveContext<'_, M>,
    selections: &Selections,
    up: bool,
) -> Selections {
    if selections.len() >= MAX_SHAPED_CARETS {
        return selections.clone();
    }
    let added: Vec<Selection> = selections.iter().filter_map(|sel| ctx.caret_on_adjacent_line(sel, up)).collect();
    let Some(edge) = (if up { added.first() } else { added.last() }).copied() else { return selections.clone() };
    let mut items: Vec<Selection> = selections.iter().copied().collect();
    items.extend(added);
    let primary = items.iter().position(|s| *s == edge).unwrap_or(items.len() - 1);
    Selections::from_vec(items, primary)
}

/// ⌘⇧L: 複数行にわたる選択を行ごとの選択に分ける（改行は含めない）。空のカーソルはそのまま。
/// 行末ちょうどで終わる選択の最後の空の断片は作らない。カーソルが `limit` を超えるなら `None`。
pub fn split_into_lines(text: &Text, selections: &Selections, limit: usize) -> Option<Selections> {
    let spans: Vec<(Range<usize>, usize, usize)> = selections
        .iter()
        .map(|sel| {
            let range = sel.range();
            let first = text.line_of_offset(range.start);
            let mut last = text.line_of_offset(range.end);
            if last > first && text.line_start(last) == range.end {
                last -= 1;
            }
            (range, first, last)
        })
        .collect();
    let count: usize =
        spans.iter().map(|(range, first, last)| if range.is_empty() { 1 } else { last - first + 1 }).sum();
    if count > limit {
        return None;
    }
    let primary_head = selections.primary().head;
    let mut items = Vec::with_capacity(count);
    for (range, first, last) in spans {
        if range.is_empty() {
            items.push(Selection::caret(range.start));
            continue;
        }
        for line in first..=last {
            let line_range = text.line_range(line);
            items.push(Selection::new(line_range.start.max(range.start), line_range.end.min(range.end)));
        }
    }
    let primary = items.iter().position(|s| s.range().contains(&primary_head) || s.head == primary_head);
    Some(Selections::from_vec(items, primary.unwrap_or(0)))
}

/// 矩形選択（⌥ドラッグ）: 行 `anchor_line`〜`head_line` の各行で、x が `anchor_x`〜`head_x` の部分を選ぶ。
/// 左端より短い行は飛ばす（どの行も届かなければ起点の行の行末にカーソル）。主選択はドラッグ中の行。
/// 行数は起点から `MAX_SHAPED_CARETS` 行まで（それより先へドラッグしても広げない）。
pub fn column_selections<M: LineMetrics>(
    ctx: &mut MoveContext<'_, M>,
    (anchor_line, anchor_x): (usize, f64),
    (head_line, head_x): (usize, f64),
) -> Selections {
    let reach = MAX_SHAPED_CARETS - 1;
    let head_line = head_line.clamp(anchor_line.saturating_sub(reach), anchor_line + reach);
    let lines = anchor_line.min(head_line)..=anchor_line.max(head_line);
    let left = anchor_x.min(head_x);
    let mut items = Vec::new();
    let mut primary = 0;
    for line in lines {
        let (anchor, end_x) = ctx.offset_and_end_x(line, anchor_x);
        if end_x < left && line != anchor_line {
            continue;
        }
        let (head, _) = ctx.offset_and_end_x(line, head_x);
        if line == head_line {
            primary = items.len();
        }
        items.push(Selection::new(anchor, head));
    }
    Selections::from_vec(items, primary)
}

#[cfg(test)]
#[path = "multi_cursor_tests.rs"]
mod tests;
