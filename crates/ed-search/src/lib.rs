//! ed-search: 検索・置換（docs/DESIGN.md 5章「検索」、8章「M5 着手時の決定」）。
//!
//! テキスト全体を読み込まず、数MBずつの窓に区切って `regex::bytes` で探す。リテラル検索も
//! エスケープした正規表現として同じ経路を通す。どちらもワーカースレッドで呼び、`cancel` で止められる。
//! 1つの一致は窓（`scan::WINDOW`）に収まる長さまで。それより長い一致は窓の終わりで切れる。

mod replace;
mod scan;

use std::fmt;
use std::ops::Range;
use std::sync::atomic::AtomicBool;

use ed_core::Text;
use regex::bytes::{Regex, RegexBuilder};

pub use replace::{Replaced, replace_all};

/// 検索条件（検索バーのトグル）。
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Query {
    pub pattern: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
}

/// 正規表現として誤っている（メッセージは regex クレートのもの）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchError(pub String);

impl fmt::Display for SearchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "正規表現が正しくありません: {}", self.0)
    }
}

impl std::error::Error for SearchError {}

/// 組み立て済みの検索条件。
#[derive(Clone, Debug)]
pub struct Matcher {
    regex: Regex,
    /// 置換文字列の `$1` などを展開する（正規表現モードのみ）。
    expand: bool,
}

impl Matcher {
    /// 空のパターンは `Ok(None)`（何も探さない）。
    pub fn new(query: &Query) -> Result<Option<Matcher>, SearchError> {
        if query.pattern.is_empty() {
            return Ok(None);
        }
        let body = if query.regex { query.pattern.clone() } else { regex::escape(&query.pattern) };
        let pattern = if query.whole_word { format!(r"\b(?:{body})\b") } else { body };
        let regex = RegexBuilder::new(&pattern)
            .case_insensitive(!query.case_sensitive)
            .multi_line(true)
            .crlf(true)
            .build()
            .map_err(|e| SearchError(e.to_string()))?;
        Ok(Some(Matcher { regex, expand: query.regex }))
    }
}

/// 見つかった一致（バイト範囲、昇順で重ならない）。
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Found {
    pub matches: Vec<Range<usize>>,
    /// `limit` に達して途中でやめた。
    pub truncated: bool,
}

/// `range` の中の一致を最大 `limit` 個探す。空の一致は数えない。`cancel` が立ったら `None`。
pub fn find_all(
    text: &Text,
    range: Range<usize>,
    matcher: &Matcher,
    limit: usize,
    cancel: &AtomicBool,
) -> Option<Found> {
    let mut found = Found::default();
    let completed = scan::scan(text, range, &matcher.regex, scan::WINDOW, cancel, &mut |hit| {
        if found.matches.len() >= limit {
            found.truncated = true;
            return false;
        }
        found.matches.push(hit.range.clone());
        true
    });
    completed.then_some(found)
}

/// `range` の中で最初の、`accept` が受け入れる一致（⌘D の「次の出現」用）。空の一致は数えない。
/// 見つからなければ `Some(None)`、`cancel` が立ったら `None`。
pub fn find_first(
    text: &Text,
    range: Range<usize>,
    matcher: &Matcher,
    cancel: &AtomicBool,
    accept: &mut dyn FnMut(&Range<usize>) -> bool,
) -> Option<Option<Range<usize>>> {
    let mut first = None;
    let completed = scan::scan(text, range, &matcher.regex, scan::WINDOW, cancel, &mut |hit| {
        if accept(&hit.range) {
            first = Some(hit.range.clone());
            return false;
        }
        true
    });
    completed.then_some(first)
}

/// 1つの一致 `range` を置き換える文字列（「置換」ボタン用）。正規表現モードでは `$1` などを展開する。
/// 一致が文書と食い違っていれば `None`。読むのは一致と前後の数十KB だけ。
pub fn expand_one(text: &Text, range: Range<usize>, matcher: &Matcher, replacement: &str) -> Option<Vec<u8>> {
    if !matcher.expand {
        return Some(replacement.as_bytes().to_vec());
    }
    let context = scan::char_start_before(text, range.start);
    let read_end = (range.end + scan::WINDOW.overlap).min(text.len());
    let mut haystack = Vec::with_capacity(read_end.saturating_sub(context));
    text.read_chunks(context..read_end, &mut |chunk| haystack.extend_from_slice(chunk));
    let start = range.start - context;
    let caps = matcher.regex.captures_at(&haystack, start)?;
    let whole = caps.get(0)?;
    if whole.start() != start || whole.end() != range.end - context {
        return None;
    }
    let mut out = Vec::new();
    caps.expand(replacement.as_bytes(), &mut out);
    Some(out)
}
