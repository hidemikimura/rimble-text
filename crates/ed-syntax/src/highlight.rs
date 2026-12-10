//! 構文木の範囲を問い合わせて色分けの列にする。注入（Markdown の段落の中・コードブロック、Rust のマクロの中）は
//! その範囲だけ別の文法で解析して上から塗る。
//!
//! 重なりの扱いは tree-sitter-highlight と同じ考え: 同じノードに複数の規則が当たれば問い合わせで後の規則
//! （JSON だけは先の規則。`config.rs`）、入れ子なら内側のノードの色。

use std::ops::Range;

use ed_core::Text;
use tree_sitter::{Node, Parser, QueryCursor, StreamingIterator, Tree};

use crate::config::{LanguageConfig, config};
use crate::document;
use crate::language::Language;
use crate::scope::{Style, is_plain};

/// 色分けの1区間（文書の位置）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub style: Style,
}

/// 注入の入れ子の深さの上限（Markdown → コードブロックの Rust → マクロの中）。
const MAX_INJECTION_DEPTH: usize = 3;
/// これより長い注入の中身は解析しない（大きなコードブロックで問い合わせのたびに時間がかからないように）。
const MAX_INJECTION_BYTES: usize = 1024 * 1024;

pub(crate) fn highlight(tree: &Tree, language: Language, text: &Text, range: Range<usize>) -> Vec<Span> {
    if range.is_empty() {
        return Vec::new();
    }
    let mut canvas = Canvas { base: range.start, styles: vec![Style::NONE; range.len()] };
    let mut parser = None;
    paint_layer(&mut canvas, tree, language, text, &range, &mut parser, 0);
    canvas.into_spans()
}

struct Canvas {
    base: usize,
    styles: Vec<Style>,
}

impl Canvas {
    fn paint(&mut self, range: Range<usize>, style: Style) {
        let start = range.start.max(self.base) - self.base;
        let end = (range.end.min(self.base + self.styles.len())).saturating_sub(self.base);
        if start < end {
            self.styles[start..end].fill(style);
        }
    }

    fn into_spans(self) -> Vec<Span> {
        let mut spans: Vec<Span> = Vec::new();
        for (i, style) in self.styles.iter().enumerate() {
            let at = self.base + i;
            match spans.last_mut() {
                Some(last) if last.style == *style && last.range.end == at => last.range.end = at + 1,
                _ if *style == Style::NONE => {}
                _ => spans.push(Span { range: at..at + 1, style: *style }),
            }
        }
        spans
    }
}

fn paint_layer(
    canvas: &mut Canvas,
    tree: &Tree,
    language: Language,
    text: &Text,
    range: &Range<usize>,
    parser: &mut Option<Parser>,
    depth: usize,
) {
    let Some(config) = config(language) else { return };
    let root = tree.root_node();
    let mut captures = collect_captures(config, root, text, range);
    // 同じノードの規則は勝つ方が先に来るよう並べ、2つ目以降を捨てる。外側から内側の順に塗る。
    let rank = |pattern: usize| if config.later_wins { usize::MAX - pattern } else { pattern };
    captures.sort_by_key(|c| (c.range.start, std::cmp::Reverse(c.range.end), rank(c.pattern)));
    captures.dedup_by(|later, earlier| later.range == earlier.range);
    for capture in captures {
        let style = if is_plain(capture.scope) { Style::NONE } else { Style::new(language, capture.scope) };
        canvas.paint(capture.range, style);
    }
    if depth >= MAX_INJECTION_DEPTH {
        return;
    }
    for injection in collect_injections(config, root, text, range) {
        let Some(injected) = config_and_parse(&injection, text, parser) else { continue };
        paint_layer(canvas, &injected, injection.language, text, range, parser, depth + 1);
    }
}

struct Capture {
    range: Range<usize>,
    pattern: usize,
    scope: usize,
}

fn node_text(text: &Text) -> impl FnMut(Node) -> std::iter::Once<Vec<u8>> + '_ {
    move |node: Node| std::iter::once(text.slice_to_string(node.byte_range()).into_bytes())
}

fn collect_captures(config: &LanguageConfig, root: Node, text: &Text, range: &Range<usize>) -> Vec<Capture> {
    let mut cursor = QueryCursor::new();
    cursor.set_byte_range(range.clone());
    let mut matches = cursor.matches(&config.highlights, root, node_text(text));
    let mut out = Vec::new();
    while let Some(m) = matches.next() {
        for capture in m.captures() {
            if let Some(scope) = config.capture_scopes[capture.index as usize] {
                out.push(Capture { range: capture.node.byte_range(), pattern: m.pattern_index, scope });
            }
        }
    }
    out
}

struct Injection {
    language: Language,
    ranges: Vec<tree_sitter::Range>,
}

fn collect_injections(config: &LanguageConfig, root: Node, text: &Text, range: &Range<usize>) -> Vec<Injection> {
    let Some(injections) = &config.injections else { return Vec::new() };
    let mut cursor = QueryCursor::new();
    cursor.set_byte_range(range.clone());
    let mut matches = cursor.matches(&injections.query, root, node_text(text));
    let mut out = Vec::new();
    while let Some(m) = matches.next() {
        let settings = injections.query.property_settings(m.pattern_index);
        let setting = |key: &str| settings.iter().find(|p| &*p.key == key);
        let named = m
            .captures()
            .iter()
            .find(|c| Some(c.index) == injections.language)
            .map(|c| text.slice_to_string(c.node.byte_range()));
        let name = named.or_else(|| setting("injection.language").and_then(|p| p.value.as_deref().map(str::to_owned)));
        let Some(language) = name.as_deref().and_then(Language::from_name) else { continue };
        let include_children = setting("injection.include-children").is_some();
        for capture in m.captures().iter().filter(|c| c.index == injections.content) {
            let node = capture.node;
            if node.byte_range().len() > MAX_INJECTION_BYTES {
                continue;
            }
            let ranges = included_ranges(node, include_children, text);
            if !ranges.is_empty() {
                out.push(Injection { language, ranges });
            }
        }
    }
    out
}

/// 注入する範囲（名前のある子ノードを除く。`include_children` なら丸ごと）。
/// 名前のない子（Markdown の `inline` の中の `*` などの記号）は中身の一部なので除かない。
fn included_ranges(node: Node, include_children: bool, text: &Text) -> Vec<tree_sitter::Range> {
    if include_children {
        return vec![node.range()];
    }
    let mut out = Vec::new();
    let mut start = node.start_byte();
    let mut walker = node.walk();
    for child in node.named_children(&mut walker) {
        if child.start_byte() > start {
            out.push(make_range(text, start..child.start_byte()));
        }
        start = start.max(child.end_byte());
    }
    if node.end_byte() > start {
        out.push(make_range(text, start..node.end_byte()));
    }
    out
}

fn make_range(text: &Text, range: Range<usize>) -> tree_sitter::Range {
    tree_sitter::Range {
        start_byte: range.start,
        end_byte: range.end,
        start_point: document::point(text, range.start),
        end_point: document::point(text, range.end),
    }
}

fn config_and_parse(injection: &Injection, text: &Text, parser: &mut Option<Parser>) -> Option<Tree> {
    let config = config(injection.language)?;
    let parser = parser.get_or_insert_with(Parser::new);
    parser.set_language(&config.language).ok()?;
    parser.set_included_ranges(&injection.ranges).ok()?;
    let tree = document::parse(parser, text, None, &mut || false);
    // 次の注入・層のために範囲を戻す（失敗しても次の set_included_ranges で上書きする）。
    let _ = parser.set_included_ranges(&[]);
    tree
}
