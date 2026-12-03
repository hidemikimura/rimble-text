//! 窓に区切って探す。
//!
//! 窓は `size` バイト（文字の途中では切らない）。直前の1文字も読んで `^`・`\b` の判断に使う。
//! 窓の終わりの近くでは、より長い候補を見落とす（`abc|a` が `a` だけに当たる）ことと、`$`・`\b` が
//! 窓の終わりに誤って当たることがある。そこで次の2つを守る。
//! - 一致は、始まりが窓の終わりから `overlap` より手前のものだけ受け取る（残りは次の窓で探す）。
//! - 一致の終わりの後ろに1文字分の余裕がなければ、その一致の始まりから窓を取り直す。
//!
//! これで `overlap` より短い一致は、テキスト全体を1度に探した結果と一致する。

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

use ed_core::Text;
use regex::bytes::Regex;

/// UTF-8 の1文字の最大バイト数。
const MAX_CHAR_LEN: usize = 4;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Window {
    pub size: usize,
    pub overlap: usize,
}

/// 本番の窓。一致は 64KB まで正確（それより長い一致は窓の終わりで切れることがある）。
pub(crate) const WINDOW: Window = Window { size: 4 << 20, overlap: 64 << 10 };

/// 見つけた一致。`haystack[start..]` から `regex.captures_at` で取り直せる。
pub(crate) struct Hit<'a> {
    pub range: Range<usize>,
    pub haystack: &'a [u8],
    pub start: usize,
}

/// `range` の中の空でない一致を順に `visit` へ渡す。`visit` が false を返したらやめる。
/// `cancel` が立って途中でやめた時だけ false を返す。
pub(crate) fn scan(
    text: &Text,
    range: Range<usize>,
    regex: &Regex,
    window: Window,
    cancel: &AtomicBool,
    visit: &mut dyn FnMut(&Hit) -> bool,
) -> bool {
    debug_assert!(window.size > window.overlap + MAX_CHAR_LEN);
    let end = range.end.min(text.len());
    let mut pos = range.start.min(end);
    let mut last_end = pos;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        let context = char_start_before(text, pos);
        let (haystack, is_last) = read_window(text, context, pos, end, window.size);
        let cut = if is_last { haystack.len() } else { haystack.len() - window.overlap };
        let first = pos - context;
        let mut next = context + cut;
        let mut at = first;
        while at <= haystack.len() {
            let Some(m) = regex.find_at(&haystack, at) else { break };
            if m.start() >= cut {
                next = context + m.start();
                break;
            }
            let near_end = !is_last && m.end() + MAX_CHAR_LEN > haystack.len();
            if near_end && m.start() > first {
                next = context + m.start();
                break;
            }
            if m.is_empty() {
                at = m.end() + char_len_at(&haystack, m.end());
                continue;
            }
            let hit = Hit { range: context + m.start()..context + m.end(), haystack: &haystack, start: m.start() };
            if !visit(&hit) {
                return true;
            }
            last_end = hit.range.end;
            at = m.end();
        }
        if is_last {
            return true;
        }
        pos = next.max(last_end);
    }
}

/// `context..` から最大 `size` バイト（文字の境目で切る）。テキストの終わりまで読んだら true。
fn read_window(text: &Text, context: usize, pos: usize, end: usize, size: usize) -> (Vec<u8>, bool) {
    let want = (pos + size).min(end);
    let read_end = (want + MAX_CHAR_LEN - 1).min(end);
    let mut haystack = Vec::with_capacity(read_end - context);
    text.read_chunks(context..read_end, &mut |chunk| haystack.extend_from_slice(chunk));
    if want == end {
        return (haystack, true);
    }
    let mut boundary = want - context;
    while boundary > pos - context && is_continuation(haystack[boundary]) {
        boundary -= 1;
    }
    haystack.truncate(boundary);
    (haystack, false)
}

/// `pos` の直前の文字の始まり（`pos` が 0 なら 0）。
pub(crate) fn char_start_before(text: &Text, pos: usize) -> usize {
    let from = pos.saturating_sub(MAX_CHAR_LEN);
    let mut bytes = Vec::with_capacity(MAX_CHAR_LEN);
    text.read_chunks(from..pos, &mut |chunk| bytes.extend_from_slice(chunk));
    bytes.iter().rposition(|&b| !is_continuation(b)).map_or(from, |i| from + i)
}

fn char_len_at(haystack: &[u8], at: usize) -> usize {
    let tail = haystack.get(at + 1..).unwrap_or_default();
    1 + tail.iter().take_while(|&&b| is_continuation(b)).count()
}

fn is_continuation(b: u8) -> bool {
    b & 0xC0 == 0x80
}

#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
