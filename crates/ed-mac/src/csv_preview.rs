//! CSV・TSV のプレビューの HTML を作る（AppKit 非依存。O(n) なので計算用スレッドで呼ぶ）。
//!
//! 区切りは拡張子で決める（`.csv` はカンマ、`.tsv`・`.tab` はタブ）。引用符（`"`）で囲んだ欄の中の区切り・改行・
//! 二重の引用符（`""`）は RFC 4180 と同じに読む。1行目を見出しにし、左端に行番号を付ける。WebKit が重くならない
//! よう、表にするのは先頭の `MAX_ROWS` 行（読むのは先頭の `MAX_READ_BYTES` まで）だけ。

use std::fmt::Write as _;

use ed_core::Text;

use crate::markdown::{CONTENT_SECURITY_POLICY, PreviewStyle, css_color};

/// 表にする行の上限（見出しを除く）。
pub const MAX_ROWS: usize = 10_000;
/// 表にする列の上限（行番号を除く）。足りない欄を空のマスで埋めるので、これがないと
/// 1行だけ極端に欄の多い行がある時に HTML が行数×列数で膨らむ。
pub const MAX_COLUMNS: usize = 500;
/// 読む先頭の大きさの上限。
pub const MAX_READ_BYTES: usize = 16 * 1024 * 1024;
const CSV_EXTENSIONS: [&str; 1] = ["csv"];
const TSV_EXTENSIONS: [&str; 2] = ["tsv", "tab"];

/// 拡張子から区切りの文字を決める（CSV・TSV でなければ `None`）。
pub fn delimiter_for(extension: &str) -> Option<u8> {
    let matches = |list: &[&str]| list.iter().any(|known| extension.eq_ignore_ascii_case(known));
    if matches(&CSV_EXTENSIONS) {
        Some(b',')
    } else if matches(&TSV_EXTENSIONS) {
        Some(b'\t')
    } else {
        None
    }
}

/// 文書の先頭を表の HTML にする。
pub fn text_to_html(text: &Text, delimiter: u8, style: &PreviewStyle) -> String {
    let read = text.len().min(MAX_READ_BYTES);
    let source = text.slice_to_string(0..read);
    to_html(&source, delimiter, read < text.len(), style)
}

/// `source`（`truncated` なら文書の先頭だけ）を表の HTML の文書にする。
pub fn to_html(source: &str, delimiter: u8, truncated: bool, style: &PreviewStyle) -> String {
    let parsed = parse(source, delimiter, MAX_ROWS + 1, truncated);
    let widest = parsed.rows.iter().map(Vec::len).max().unwrap_or(0);
    let columns = widest.min(MAX_COLUMNS);
    let mut out = String::with_capacity(source.len() + source.len() / 2 + 4096);
    out.push_str("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\">\n");
    let _ = writeln!(out, "<meta http-equiv=\"Content-Security-Policy\" content=\"{CONTENT_SECURITY_POLICY}\">");
    out.push_str("<style>\n");
    out.push_str(&css(style));
    out.push_str("</style></head><body>\n");
    let mut rows = parsed.rows.iter();
    if let Some(header) = rows.next() {
        out.push_str("<table>\n<thead><tr><th class=\"num\"></th>");
        push_cells(&mut out, "th", header, columns);
        out.push_str("</tr></thead>\n<tbody>\n");
        for (index, row) in rows.enumerate() {
            let _ = write!(out, "<tr><td class=\"num\">{}</td>", index + 1);
            push_cells(&mut out, "td", row, columns);
            out.push_str("</tr>\n");
        }
        out.push_str("</tbody></table>\n");
    } else {
        out.push_str("<p class=\"note\">空のファイルです。</p>\n");
    }
    if parsed.more {
        let shown = parsed.rows.len().saturating_sub(1);
        let _ = writeln!(out, "<p class=\"note\">先頭の {shown} 行だけを表示しています。</p>");
    }
    if widest > columns {
        let _ = writeln!(out, "<p class=\"note\">先頭の {MAX_COLUMNS} 列だけを表示しています。</p>");
    }
    out.push_str("</body></html>\n");
    out
}

/// 欄を並べる。足りない欄は空で埋めて、どの行も `columns` 個にする。
fn push_cells(out: &mut String, tag: &str, row: &[String], columns: usize) {
    for index in 0..columns {
        let cell = row.get(index).map_or("", String::as_str);
        let class = if tag == "td" && looks_numeric(cell) { " class=\"r\"" } else { "" };
        let _ = write!(out, "<{tag}{class}>");
        push_escaped(out, cell);
        let _ = write!(out, "</{tag}>");
    }
}

/// 数値らしい欄は右に揃える（`-1,234.5`・`3e5`・`12%` など）。
fn looks_numeric(cell: &str) -> bool {
    let trimmed = cell.trim();
    let body = trimmed.strip_suffix('%').unwrap_or(trimmed);
    let body = body.strip_prefix(['-', '+']).unwrap_or(body);
    body.starts_with(|c: char| c.is_ascii_digit()) && body.replace(',', "").parse::<f64>().is_ok()
}

fn push_escaped(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

/// 読み取った行。
#[derive(Debug, PartialEq)]
struct Parsed {
    rows: Vec<Vec<String>>,
    /// `limit` 行より多い（か、先頭だけ読んだので続きがある）。
    more: bool,
}

/// `source` を最大 `limit` 行読む。`truncated` なら最後の行は途中で切れているかもしれないので捨てる。
fn parse(source: &str, delimiter: u8, limit: usize, truncated: bool) -> Parsed {
    let delimiter = char::from(delimiter);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut chars = source.chars().peekable();
    let mut quoted = false;
    let mut at_field_start = true;
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => quoted = false,
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' if at_field_start => {
                quoted = true;
                at_field_start = false;
            }
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                at_field_start = true;
                if rows.len() > limit {
                    // 上限を超えた分が末尾の空行だけなら、続きはない。
                    let rest_blank = rows[limit..].iter().all(|r| is_blank(r)) && chars.all(|c| c == '\r' || c == '\n');
                    rows.truncate(limit);
                    return Parsed { rows, more: truncated || !rest_blank };
                }
            }
            _ if c == delimiter => {
                row.push(std::mem::take(&mut field));
                at_field_start = true;
            }
            _ => {
                field.push(c);
                at_field_start = false;
            }
        }
    }
    // 改行で終わっていない最後の行。先頭だけ読んだ時は途中で切れている見込みがあるので捨てるが、
    // 1行も読めていない（先頭の範囲に改行がない）時は切れたままでも出す。
    let ended_mid_row = !row.is_empty() || !field.is_empty() || quoted;
    if ended_mid_row && (!truncated || rows.is_empty()) {
        row.push(field);
        rows.push(row);
    }
    // 末尾の空行は行にしない。
    while rows.last().is_some_and(|r| is_blank(r)) && !truncated {
        rows.pop();
    }
    let more = truncated || rows.len() > limit;
    rows.truncate(limit);
    Parsed { rows, more }
}

/// 空行（欄が空の1つだけ）。
fn is_blank(row: &[String]) -> bool {
    matches!(row, [only] if only.is_empty())
}

fn css(style: &PreviewStyle) -> String {
    let scheme = if style.dark { "dark" } else { "light" };
    let [background, foreground, muted, header, border, selection] =
        [style.background, style.foreground, style.muted, style.code_background, style.border, style.selection]
            .map(css_color);
    format!(
        ":root {{ color-scheme: {scheme}; }}
html {{ background: {background}; }}
body {{ color: {foreground}; background: {background}; font: 13px/1.45 -apple-system, BlinkMacSystemFont, sans-serif;
  margin: 0; padding: 0 0 32px; }}
::selection {{ background: {selection}; }}
table {{ border-collapse: separate; border-spacing: 0; }}
th, td {{ border-right: 1px solid {border}; border-bottom: 1px solid {border}; padding: 4px 10px;
  white-space: pre-wrap; max-width: 32em; vertical-align: top; text-align: left; }}
th {{ background: {header}; position: sticky; top: 0; font-weight: 600; }}
td.r {{ text-align: right; font-variant-numeric: tabular-nums; }}
.num {{ color: {muted}; text-align: right; font-variant-numeric: tabular-nums; background: {header};
  position: sticky; left: 0; }}
th.num {{ z-index: 1; }}
.note {{ color: {muted}; padding: 8px 12px; margin: 0; }}
"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color_scheme::Colors;

    fn style() -> PreviewStyle {
        PreviewStyle::from_colors(&Colors::default())
    }

    fn rows(source: &str, delimiter: u8) -> Vec<Vec<String>> {
        parse(source, delimiter, 100, false).rows
    }

    #[test]
    fn delimiters_come_from_the_extension() {
        assert_eq!(delimiter_for("csv"), Some(b','));
        assert_eq!(delimiter_for("CSV"), Some(b','));
        assert_eq!(delimiter_for("tsv"), Some(b'\t'));
        assert_eq!(delimiter_for("Tab"), Some(b'\t'));
        assert_eq!(delimiter_for("txt"), None);
    }

    #[test]
    fn quoted_fields_keep_delimiters_newlines_and_quotes() {
        let source = "a,b,c\r\n\"x, y\",\"line1\nline2\",\"say \"\"hi\"\"\"\n";
        assert_eq!(rows(source, b','), [vec!["a", "b", "c"], vec!["x, y", "line1\nline2", "say \"hi\""]]);
    }

    #[test]
    fn tabs_split_tsv_and_a_last_line_without_newline_counts() {
        assert_eq!(rows("a\tb\n1\t2", b'\t'), [vec!["a", "b"], vec!["1", "2"]]);
        assert_eq!(rows("a,b\n\n1,2\n", b','), [vec!["a", "b"], vec![""], vec!["1", "2"]], "blank lines stay rows");
        assert_eq!(rows("a\n1\n\n\r\n", b','), [vec!["a"], vec!["1"]], "trailing blank lines are not rows");
        assert_eq!(rows("a,\n", b','), [vec!["a", ""]], "a trailing delimiter is an empty field");
        assert!(rows("", b',').is_empty());
    }

    #[test]
    fn rows_beyond_the_limit_and_a_cut_last_row_are_dropped() {
        let parsed = parse("h\n1\n2\n3\n", b',', 2, false);
        assert_eq!(parsed, Parsed { rows: vec![vec!["h".to_owned()], vec!["1".to_owned()]], more: true });
        let parsed = parse("h\n1\n2\n", b',', 3, false);
        assert!(!parsed.more, "exactly the limit");
        let cut = parse("h\n1\n\"partial", b',', 10, true);
        assert_eq!(cut.rows.len(), 2, "the half-read last row is dropped: {cut:?}");
        assert!(cut.more);
        let one_line = parse("a,b,c", b',', 10, true);
        assert_eq!(one_line.rows, [vec!["a", "b", "c"]], "a head without any newline still shows something");
        assert!(one_line.more);
        let blank_tail = parse("h\n1\n2\n\n", b',', 3, false);
        assert!(!blank_tail.more, "only a blank line past the limit: {blank_tail:?}");
        assert_eq!(blank_tail.rows.len(), 3);
    }

    #[test]
    fn the_table_has_a_header_row_numbers_padding_and_escaping() {
        let html = to_html("name,qty\n<b>&,\"1,234\"\nonly\n", b',', false, &style());
        assert!(html.contains("<thead><tr><th class=\"num\"></th><th>name</th><th>qty</th></tr></thead>"), "{html}");
        assert!(html.contains("<td class=\"num\">1</td><td>&lt;b&gt;&amp;</td><td class=\"r\">1,234</td>"), "{html}");
        assert!(html.contains("<td class=\"num\">2</td><td>only</td><td></td>"), "short rows are padded: {html}");
        assert!(html.contains("default-src 'none'"));
        assert!(!html.contains("先頭の"));
    }

    #[test]
    fn a_long_file_says_only_the_head_is_shown() {
        let source: String = (0..MAX_ROWS + 5).map(|i| format!("{i}\n")).collect();
        let html = to_html(&source, b',', false, &style());
        assert!(html.contains(&format!("先頭の {MAX_ROWS} 行だけ")), "note missing");
        assert!(html.contains(&format!("<td class=\"num\">{}</td>", MAX_ROWS)));
        assert!(!html.contains(&format!("<td class=\"num\">{}</td>", MAX_ROWS + 1)));
        assert!(to_html("", b',', false, &style()).contains("空のファイル"));
        let cut = to_html("h\n1\n2\npart", b',', true, &style());
        assert!(cut.contains("先頭の 2 行だけ"), "the note counts the rows shown: {cut}");
    }

    #[test]
    fn very_wide_rows_are_cut_to_the_column_limit() {
        let wide = ",".repeat(MAX_COLUMNS * 3);
        let source = format!("h\n{wide}\n1\n");
        let html = to_html(&source, b',', false, &style());
        assert_eq!(html.matches("<td></td>").count(), (MAX_COLUMNS - 1) + MAX_COLUMNS, "two rows padded to the limit");
        assert!(html.contains(&format!("先頭の {MAX_COLUMNS} 列だけ")));
    }

    #[test]
    fn numbers_are_recognised() {
        for yes in ["1", "-2.5", "1,234", "3e5", "12%", " 7 "] {
            assert!(looks_numeric(yes), "{yes}");
        }
        for no in ["", "abc", "1a", "-", "e5", "NaN", "inf"] {
            assert!(!looks_numeric(no), "{no}");
        }
    }
}
