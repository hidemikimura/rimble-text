//! JSON の整形・圧縮を文書へ当てる形にする（計算用スレッドで呼ぶ。AppKit に依存しない）。
//!
//! 選択範囲があればそれぞれを、なければ文書全体を1つの JSON として扱う。結果は1つの追記セグメントに
//! まとめ、`Text::replace_ranges` で新しいテキストを作る（メインスレッドは `Buffer::replace_all` で差し替えるだけ）。

use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use ed_core::{LineEnding, Selections, Text};
use ed_json::{Formatter, Indent, JsonError, Options, Style};

/// 整形した結果。`ranges` は整形した範囲の、新しいテキストでの位置。
#[derive(Debug)]
pub struct Formatted {
    pub text: Text,
    pub segment: Arc<[u8]>,
    pub ranges: Vec<Range<usize>>,
}

/// 文書に合わせた設定: JSONC は拡張子 `.jsonc` の時だけ（DESIGN.md 8章「M5 着手時の決定」）、改行は文書の改行コード。
pub fn options_for(style: Style, path: Option<&Path>, ending: LineEnding, indent: Indent) -> Options {
    let jsonc = path.and_then(Path::extension).is_some_and(|ext| ext.eq_ignore_ascii_case("jsonc"));
    Options { style, jsonc, newline: ending.as_str(), indent }
}

/// 整形する範囲: 空でない選択範囲（昇順で重ならない）、なければ文書全体。
pub fn target_ranges(selections: &Selections, len: usize) -> Vec<Range<usize>> {
    let ranges: Vec<_> = selections.iter().map(|s| s.range()).filter(|r| !r.is_empty()).collect();
    if ranges.is_empty() { std::iter::once(0..len).collect() } else { ranges }
}

/// `ranges` をそれぞれ整形する。誤りがあれば、文書の先頭からの位置に直した誤りを返す。
pub fn format_ranges(
    text: &Text,
    ranges: &[Range<usize>],
    options: Options,
    base: u64,
) -> Result<Formatted, JsonError> {
    let mut segment = Vec::new();
    let mut replacements = Vec::with_capacity(ranges.len());
    for range in ranges {
        let from = segment.len();
        format_range(text, range.clone(), options, &mut segment)
            .map_err(|e| JsonError { offset: range.start + e.offset, kind: e.kind })?;
        replacements.push((range.clone(), from..segment.len()));
    }
    let ranges = new_positions(&replacements);
    let segment: Arc<[u8]> = segment.into();
    let text = text.replace_ranges(&replacements, Arc::clone(&segment), base);
    Ok(Formatted { text, segment, ranges })
}

fn format_range(text: &Text, range: Range<usize>, options: Options, out: &mut Vec<u8>) -> Result<(), JsonError> {
    let mut formatter = Formatter::new(options);
    let mut result = Ok(());
    text.read_chunks(range, &mut |chunk| {
        if result.is_ok() {
            result = formatter.feed(chunk, out);
        }
    });
    result?;
    formatter.finish(out)
}

/// 置き換えた後の各範囲の位置（前の置き換えで伸び縮みした分だけずらす）。
fn new_positions(replacements: &[(Range<usize>, Range<usize>)]) -> Vec<Range<usize>> {
    let mut shift = 0isize;
    replacements
        .iter()
        .map(|(old, inserted)| {
            let start = old.start.saturating_add_signed(shift);
            shift += inserted.len() as isize - old.len() as isize;
            start..start + inserted.len()
        })
        .collect()
}

#[cfg(test)]
#[path = "json_format_tests.rs"]
mod tests;
