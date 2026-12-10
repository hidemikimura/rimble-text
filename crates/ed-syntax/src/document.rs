//! 1つの文書の構文木。編集前後のスナップショットの差分で `Tree::edit` してから再解析する。

use std::ops::ControlFlow;
use std::ops::Range;

use ed_core::{Text, TextChange};
use tree_sitter::{InputEdit, ParseOptions, ParseState, Parser, Point, Tree};

use crate::config::config;
use crate::highlight::{self, Span};
use crate::language::Language;

/// tree-sitter に一度に渡すバイト数の上限（ピースの途中で切ってもよい）。
const READ_CHUNK: usize = 64 * 1024;

/// `update` の結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseOutcome {
    /// 構文木が `text` の内容になった。
    Parsed,
    /// 途中で止めた（新しい版が来た）。構文木は編集の位置だけ合わせてあり、色分けには使える。
    Cancelled,
}

pub struct SyntaxDocument {
    language: Language,
    parser: Parser,
    /// `tree` が表している（または表すよう編集した）内容。
    text: Text,
    tree: Option<Tree>,
    parsed: bool,
}

impl SyntaxDocument {
    /// 言語の文法を読めなければ `None`。
    pub fn new(language: Language) -> Option<SyntaxDocument> {
        let config = config(language)?;
        let mut parser = Parser::new();
        parser.set_language(&config.language).ok()?;
        Some(SyntaxDocument { language, parser, text: Text::new(), tree: None, parsed: false })
    }

    pub fn language(&self) -> Language {
        self.language
    }

    /// 構文木が表している内容（`update` で止めた時も、渡した内容になる）。
    pub fn text(&self) -> &Text {
        &self.text
    }

    /// 構文木を `text` に合わせる。前の内容との差分だけ解析し直す。`cancelled` が true を返したら止める。
    pub fn update(&mut self, text: &Text, cancelled: &mut dyn FnMut() -> bool) -> ParseOutcome {
        if self.parsed && self.text.ptr_eq(text) {
            return ParseOutcome::Parsed;
        }
        if let Some(tree) = &mut self.tree
            && let Ok(Some(change)) = self.text.changed_range(text, usize::MAX)
        {
            tree.edit(&input_edit(&self.text, text, change));
        }
        self.text = text.clone();
        self.parsed = false;
        match parse(&mut self.parser, text, self.tree.as_ref(), cancelled) {
            Some(tree) => {
                self.tree = Some(tree);
                self.parsed = true;
                ParseOutcome::Parsed
            }
            None => {
                // 止めた解析の続きを別の内容で始めないよう、途中の状態を捨てる。
                self.parser.reset();
                ParseOutcome::Cancelled
            }
        }
    }

    /// `range`（`text()` の位置）の色分け。まだ一度も解析していなければ空。
    pub fn highlight(&self, range: Range<usize>) -> Vec<Span> {
        let Some(tree) = &self.tree else { return Vec::new() };
        let range = range.start.min(self.text.len())..range.end.min(self.text.len());
        highlight::highlight(tree, self.language, &self.text, range)
    }
}

/// `text` を塊ごとに読ませて解析する（全文を連続したメモリに写さない）。
pub(crate) fn parse(
    parser: &mut Parser,
    text: &Text,
    old: Option<&Tree>,
    cancelled: &mut dyn FnMut() -> bool,
) -> Option<Tree> {
    let mut read = |offset: usize, _: Point| chunk_at(text, offset);
    let mut progress = |_: &ParseState| if cancelled() { ControlFlow::Break(()) } else { ControlFlow::Continue(()) };
    let options = ParseOptions::new().progress_callback(&mut progress);
    parser.parse_with_options(&mut read, old, Some(options))
}

/// `offset` から始まる最初の断片（文書の終わりなら空）。
fn chunk_at(text: &Text, offset: usize) -> &[u8] {
    let mut first: &[u8] = &[];
    text.for_each_chunk(offset..offset.saturating_add(READ_CHUNK).min(text.len()), |chunk| {
        if first.is_empty() {
            first = chunk;
        }
    });
    first
}

fn input_edit(old: &Text, new: &Text, change: TextChange) -> InputEdit {
    InputEdit {
        start_byte: change.start,
        old_end_byte: change.old_end,
        new_end_byte: change.new_end,
        start_position: point(old, change.start),
        old_end_position: point(old, change.old_end),
        new_end_position: point(new, change.new_end),
    }
}

/// 行と行内のバイト位置（行は ed-core と同じく LF・CRLF・CR で区切る）。
pub(crate) fn point(text: &Text, offset: usize) -> Point {
    let row = text.line_of_offset(offset);
    Point { row, column: offset - text.line_start(row) }
}
