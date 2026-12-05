//! 選択した行のインデントを増やす・減らす（Tab / Shift+Tab）。
//!
//! 置換の列（行頭への挿入・行頭の空白の削除）を作るだけで、適用は `Buffer::apply_edits`。
//! 行は行番号から木を引かずに、行頭・行末の区切りを前後に探して求める（木を引くと、1回ごとに
//! ピース（最大 64KB）の頭から数え直すので、行やカーソルが多いと遅い）。費用は選んだ行の長さの合計。

use std::ops::Range;

use crate::edit::Edit;
use crate::selection::Selections;
use crate::text::Text;

/// 一度にインデントを変える行数の上限（メインスレッドで行数に比例する処理を長引かせない）。
pub const MAX_INDENT_LINES: usize = 100_000;

/// 区切りを探す窓（小さい順に広げる）。最後の窓にもなければ木から引く（長大行を端まで読まない）。
const SCAN_WINDOWS: [usize; 3] = [256, 4096, 64 * 1024];

/// 選択範囲が掛かる行の内容の範囲（改行を含まない。昇順で重複なし）。行数が `limit` を超えたら `None`。
///
/// 空でない選択の終わりが行頭ちょうどなら、その行は含めない（行全体を選んだ時に次の行まで動かさない）。
pub fn selected_lines(text: &Text, selections: &Selections, limit: usize) -> Option<Vec<Range<usize>>> {
    let mut lines = Vec::new();
    // まだ見ていない最初の行頭（最後の行まで見たら `None`）。
    let mut unvisited = Some(0);
    for sel in selections.iter() {
        let range = sel.range();
        let first = line_start_at(text, range.start);
        let Some(mut start) = unvisited.map(|u| first.max(u)) else { break };
        while start == first || start < range.end {
            if lines.len() == limit {
                return None;
            }
            let (end, next) = line_end_at(text, start);
            lines.push(start..end);
            unvisited = next;
            match next {
                Some(next) => start = next,
                None => break,
            }
        }
    }
    Some(lines)
}

/// 各行の頭に `unit` を入れる置換。空の行には入れない（行末の空白を作らない）。
pub fn indent_edits(lines: &[Range<usize>], unit: &str) -> Vec<Edit> {
    lines
        .iter()
        .filter(|line| !line.is_empty())
        .map(|line| Edit { range: line.start..line.start, text: unit.to_owned() })
        .collect()
}

/// 各行の頭からインデントを1段消す置換。タブ1つか、`tab_size` 個までの空白を消す。
pub fn unindent_edits(text: &Text, lines: &[Range<usize>], tab_size: usize) -> Vec<Edit> {
    let tab_size = tab_size.max(1);
    lines
        .iter()
        .filter_map(|line| {
            let width = leading_indent(text, line.start..line.end.min(line.start + tab_size));
            (width > 0).then(|| Edit { range: line.start..line.start + width, text: String::new() })
        })
        .collect()
}

/// `offset` を含む行の頭。
fn line_start_at(text: &Text, offset: usize) -> usize {
    let offset = text.clamp_offset(offset);
    for window in SCAN_WINDOWS {
        let from = offset.saturating_sub(window);
        let mut last_break = None;
        let mut at = from;
        text.for_each_chunk(from..offset, |chunk| {
            if let Some(i) = chunk.iter().rposition(|b| *b == b'\n' || *b == b'\r') {
                last_break = Some(at + i);
            }
            at += chunk.len();
        });
        match last_break {
            Some(i) => return i + 1,
            None if from == 0 => return 0,
            None => {}
        }
    }
    text.line_start(text.line_of_offset(offset))
}

/// `start`（行頭）から始まる行の内容の終わりと、次の行の頭（最後の行なら `None`）。
fn line_end_at(text: &Text, start: usize) -> (usize, Option<usize>) {
    for window in SCAN_WINDOWS {
        let end = text.len().min(start + window);
        let mut found = None;
        let mut at = start;
        text.for_each_chunk(start..end, |chunk| {
            if found.is_none() {
                found = chunk.iter().position(|b| *b == b'\n' || *b == b'\r').map(|i| (at + i, chunk[i]));
                at += chunk.len();
            }
        });
        match found {
            Some((i, b'\r')) if text.byte_at(i + 1) == Some(b'\n') => return (i, Some(i + 2)),
            Some((i, _)) => return (i, Some(i + 1)),
            None if end == text.len() => return (end, None),
            None => {}
        }
    }
    let line = text.line_of_offset(start);
    let next = (line + 1 < text.line_count()).then(|| text.line_start(line + 1));
    (text.line_range(line).end, next)
}

/// `head`（行頭から最大 `tab_size` バイト）のうち、消すインデントの長さ。
fn leading_indent(text: &Text, head: Range<usize>) -> usize {
    let mut bytes = Vec::with_capacity(head.len());
    text.for_each_chunk(head, |chunk| bytes.extend_from_slice(chunk));
    if bytes.first() == Some(&b'\t') {
        return 1;
    }
    bytes.iter().take_while(|b| **b == b' ').count()
}

/// 置換の後の位置を求める（`edits` は昇順で重ならない）。
pub(crate) struct OffsetMap<'a> {
    edits: &'a [Edit],
    /// `shifts[k]` は `edits[..k]` による長さの増減の合計。
    shifts: Vec<isize>,
}

impl<'a> OffsetMap<'a> {
    pub fn new(edits: &'a [Edit]) -> Self {
        let mut shifts = Vec::with_capacity(edits.len() + 1);
        let mut total = 0isize;
        shifts.push(total);
        for edit in edits {
            total += edit.text.len() as isize - edit.range.len() as isize;
            shifts.push(total);
        }
        Self { edits, shifts }
    }

    /// `offset` の置換後の位置。`stick` なら、ちょうどその位置への挿入の前に留まる。
    /// 消される範囲の中の位置は、置換した文字列の頭へ寄せる。
    pub fn map(&self, offset: usize, stick: bool) -> usize {
        let k = self
            .edits
            .partition_point(|e| e.range.start < offset || (e.range.start == offset && !(e.range.is_empty() && stick)));
        if let Some(edit) = k.checked_sub(1).map(|i| &self.edits[i])
            && offset < edit.range.end
        {
            return (edit.range.start as isize + self.shifts[k - 1]) as usize;
        }
        (offset as isize + self.shifts[k]) as usize
    }
}

#[cfg(test)]
#[path = "indent_tests.rs"]
mod tests;
