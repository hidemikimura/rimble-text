//! シンタックスハイライトの結果の持ち方と、頼む範囲の決め方（AppKit 非依存）。
//!
//! 構文スレッド（`syntax_worker`）の結果は、色分けした時の内容（`Highlights::text`）と範囲ごと持つ。
//! 編集して内容が変わったら、届くまでは変わった範囲でずらして使う（入力のたびに色が消えないように）。
//! ずらす時の差分は同じソースの区間を比べないので速いが、違うソースのバイトを比べる量には上限を付ける。

use std::ops::Range;

use ed_core::{Text, TextChange};
use ed_syntax::{Language, Span, Style};

use crate::long_line::CHUNK_BYTES;

/// メインスレッドで差分を求める時に比べてよいバイト数（超えたら前の色を捨てる）。
const SHIFT_COMPARE_LIMIT: usize = 64 * 1024;
/// 1回に頼む範囲の合計の目安。見えている行の上下1画面分がこれを超えたら、見えている部分の近くだけ頼む。
pub const MAX_REQUEST_BYTES: usize = 256 * 1024;
/// 長大行で、見えている塊の左右に足す量（少し横に送っても頼み直さないように）。
const LONG_LINE_MARGIN: usize = 2 * CHUNK_BYTES;

/// あるタブの色分けの結果。
#[derive(Clone, Debug, Default)]
pub struct Highlights {
    /// 色分けした内容（今の内容と違えば、ずらして使っている）。
    pub text: Text,
    /// 色分けした範囲（昇順で重ならない）。
    pub ranges: Vec<Range<usize>>,
    /// 昇順で重ならない。
    pub spans: Vec<Span>,
}

impl Highlights {
    /// `offset` の色分け。
    pub fn style_at(&self, offset: usize) -> Style {
        let index = self.spans.partition_point(|s| s.range.end <= offset);
        self.spans.get(index).filter(|s| s.range.start <= offset).map_or(Style::NONE, |s| s.style)
    }

    /// `text` の `wanted` の範囲がすべて色分け済みか。
    pub fn covers(&self, text: &Text, wanted: &[Range<usize>]) -> bool {
        self.text.ptr_eq(text)
            && wanted.iter().all(|w| self.ranges.iter().any(|r| r.start <= w.start && w.end <= r.end))
    }

    /// 内容 `text` に合わせてずらす。差分を安く求められなければ `None`（色を捨てる）。
    pub fn shifted_to(self, text: &Text) -> Option<Highlights> {
        let change = match self.text.changed_range(text, SHIFT_COMPARE_LIMIT).ok()? {
            None => return Some(Highlights { text: text.clone(), ..self }),
            Some(change) => change,
        };
        let map = |r: &Range<usize>| change.map_offset(r.start)..change.map_offset(r.end);
        let spans = self
            .spans
            .iter()
            .map(|s| Span { range: map_span(&change, &s.range), style: s.style })
            .filter(|s| !s.range.is_empty())
            .collect();
        // 変わった所から後ろは（コメントや文字列が閉じなくなるなど）色が変わりうるので、色分け済みの範囲から外す
        // （次に頼み直す）。消しただけの編集や、見えている範囲より前の編集でも頼み直すように、変わった位置で切る。
        let ranges =
            self.ranges.iter().map(map).map(|r| r.start..r.end.min(change.start)).filter(|r| !r.is_empty()).collect();
        Some(Highlights { text: text.clone(), ranges, spans })
    }
}

/// 区間をずらす。変わった範囲の直前で終わる区間は、そこに足した文字まで伸ばす（打っている語の色を続ける）。
fn map_span(change: &TextChange, range: &Range<usize>) -> Range<usize> {
    let start = change.map_offset(range.start);
    let end = if range.end == change.start && change.old_end == change.start {
        change.new_end
    } else {
        change.map_offset(range.end)
    };
    start..end.max(start)
}

/// 頼む範囲。`core` は見えている部分（これが色分け済みでなければ頼む）、`request` は実際に頼む範囲。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub core: Vec<Range<usize>>,
    pub request: Vec<Range<usize>>,
}

/// 見えている行 `lines` と、各行の見えている部分 `visible_in_line(行)`（長大行は塊、短い行は行全体）から決める。
/// 上下に1画面分（`page` 行）を足した範囲が大きすぎる時は、見えている部分の左右に少し足すだけにする。
pub fn wanted_ranges(
    text: &Text,
    lines: Range<usize>,
    page: usize,
    mut visible_in_line: impl FnMut(usize) -> Option<Range<usize>>,
) -> Wanted {
    let core = merge(lines.clone().filter_map(&mut visible_in_line).collect());
    let first = lines.start.saturating_sub(page);
    let last = (lines.end + page).min(text.line_count());
    let extended = text.line_start(first)..text.line_range(last.saturating_sub(1).max(first)).end;
    let request = if extended.len() <= MAX_REQUEST_BYTES {
        vec![extended]
    } else {
        let len = text.len();
        merge(
            core.iter()
                .map(|r| r.start.saturating_sub(LONG_LINE_MARGIN)..(r.end + LONG_LINE_MARGIN).min(len))
                .collect(),
        )
    };
    Wanted { core, request }
}

/// 間の改行（CRLF まで）は色分けに関係しないので、それだけ離れた区間もまとめる。
const JOIN_GAP: usize = 2;

/// 昇順に並べ、重なる・接する区間（改行だけ離れたものも）をまとめる。
fn merge(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_by_key(|r| r.start);
    let mut out: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match out.last_mut() {
            Some(last) if range.start <= last.end + JOIN_GAP => last.end = last.end.max(range.end),
            _ => out.push(range),
        }
    }
    out
}

/// タブごとの状態（`View` に持つ）。
#[derive(Default)]
pub struct SyntaxView {
    /// 色分けした言語（名前を付けて保存で拡張子が変わったら、前の色を捨てて頼み直す）。
    language: Option<Language>,
    pub highlights: Option<Highlights>,
    /// 最後に頼んだ内容と範囲（同じものを二重に頼まない）。
    requested: Option<(Text, Vec<Range<usize>>)>,
}

impl SyntaxView {
    /// 色を捨てる（言語がない・大きすぎる・読み込み中）。
    pub fn clear(&mut self) {
        self.language = None;
        self.highlights = None;
        self.requested = None;
    }

    /// 色分けする言語を合わせる（変わったら前の色を捨てる）。
    pub fn set_language(&mut self, language: Language) {
        if self.language != Some(language) {
            self.clear();
            self.language = Some(language);
        }
    }

    /// 内容が変わっていたら色をずらす。
    pub fn follow(&mut self, text: &Text) {
        if let Some(highlights) = self.highlights.take_if(|h| !h.text.ptr_eq(text)) {
            self.highlights = highlights.shifted_to(text);
        }
        if let Some(h) = &self.highlights {
            debug_assert!(h.text.ptr_eq(text));
        }
    }

    /// 頼む必要があれば、頼んだことを覚えて範囲を返す。
    pub fn needs_request(&mut self, text: &Text, wanted: &Wanted) -> Option<Vec<Range<usize>>> {
        if self.highlights.as_ref().is_some_and(|h| h.covers(text, &wanted.core)) {
            return None;
        }
        let pending = self.requested.as_ref().is_some_and(|(t, ranges)| {
            t.ptr_eq(text) && wanted.core.iter().all(|w| ranges.iter().any(|r| r.start <= w.start && w.end <= r.end))
        });
        if pending {
            return None;
        }
        self.requested = Some((text.clone(), wanted.request.clone()));
        Some(wanted.request.clone())
    }

    /// 構文スレッドの結果を受け取る。古い内容の結果なら今の内容へずらす。
    pub fn receive(&mut self, result: Highlights, current: &Text) {
        // 同じ内容でスクロールして頼み直した範囲がまだ届いていなければ、頼み済みのままにする。
        let answered = self.requested.as_ref().is_some_and(|(t, ranges)| {
            t.ptr_eq(&result.text)
                && ranges.iter().all(|w| result.ranges.iter().any(|r| r.start <= w.start && w.end <= r.end))
        });
        if answered {
            self.requested = None;
        }
        self.highlights = if result.text.ptr_eq(current) { Some(result) } else { result.shifted_to(current) };
    }
}

#[cfg(test)]
#[path = "syntax_tests.rs"]
mod tests;
