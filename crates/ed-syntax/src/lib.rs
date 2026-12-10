//! ed-syntax: tree-sitter による構文の解析と色分け（AppKit 非依存）。設計は docs/DESIGN.md 11章「シンタックスハイライト」。
//!
//! - `Language`: 拡張子から言語を決める。
//! - `SyntaxDocument`: 1つの文書の構文木。編集前後のスナップショットの差分で再解析する（`update`）。
//! - `SyntaxDocument::highlight`: 指定した範囲の色分け（`Span` の列）。注入（Markdown の中のコードなど）も含む。
//! - `scope`: tree-sitter のキャプチャ名を Sublime のスコープ名にする表。`Style` はその番号。
//! - `selector`: 配色の `rules` の `scope`（Sublime の選択子）の当てはめと点数。

mod config;
mod document;
mod highlight;
mod language;
pub mod scope;
pub mod selector;

pub use document::{ParseOutcome, SyntaxDocument};
pub use highlight::Span;
pub use language::Language;
pub use scope::Style;

#[cfg(test)]
mod tests;
