//! 言語ごとの文法と問い合わせ（最初に使う時に作り、以後は使い回す）。

use std::sync::OnceLock;

use tree_sitter::Query;

use crate::language::Language;
use crate::scope::scope_for_capture;

pub(crate) struct LanguageConfig {
    pub language: tree_sitter::Language,
    pub highlights: Query,
    /// キャプチャの番号 → スコープの表の行（色を変えないキャプチャは `None`）。
    pub capture_scopes: Vec<Option<usize>>,
    pub injections: Option<Injections>,
    /// 同じノードに複数の規則が当たった時に、問い合わせで後の規則を使う。false なら先の規則。
    pub later_wins: bool,
}

pub(crate) struct Injections {
    pub query: Query,
    pub content: u32,
    pub language: Option<u32>,
}

/// tree-sitter-css 0.25.0 の問い合わせの後ろに足す規則（後の規則が勝つ扱いで、想定と違う色になる所を直す）。
/// - カスタムプロパティ（`--x`）の @variable が一般の `(property_name) @property` より先にあり、@property になる。
/// - `(pseudo_element_selector (tag_name) @attribute)` が `p::before` の `p`（`::` の前のセレクタ）にも当たる。
const CSS_EXTRA_HIGHLIGHTS: &str = "
((property_name) @variable (#match? @variable \"^--\"))
(pseudo_element_selector (tag_name) @tag \"::\")
";

struct Source {
    language: tree_sitter::Language,
    highlights: Vec<&'static str>,
    injections: Option<&'static str>,
}

fn source(language: Language) -> Source {
    use Language as L;
    let (grammar, highlights, injections): (tree_sitter::Language, Vec<&'static str>, Option<&'static str>) =
        match language {
            L::Rust => (
                tree_sitter_rust::LANGUAGE.into(),
                vec![tree_sitter_rust::HIGHLIGHTS_QUERY],
                Some(tree_sitter_rust::INJECTIONS_QUERY),
            ),
            L::Json => (tree_sitter_json::LANGUAGE.into(), vec![tree_sitter_json::HIGHLIGHTS_QUERY], None),
            L::Markdown => (
                tree_sitter_md::LANGUAGE.into(),
                vec![tree_sitter_md::HIGHLIGHT_QUERY_BLOCK],
                Some(tree_sitter_md::INJECTION_QUERY_BLOCK),
            ),
            L::MarkdownInline => {
                (tree_sitter_md::INLINE_LANGUAGE.into(), vec![tree_sitter_md::HIGHLIGHT_QUERY_INLINE], None)
            }
            // JavaScript の注入（正規表現・JSDoc・タグ付きテンプレート）は対象の言語がないので使わない。
            L::JavaScript => (
                tree_sitter_javascript::LANGUAGE.into(),
                vec![tree_sitter_javascript::HIGHLIGHT_QUERY, tree_sitter_javascript::JSX_HIGHLIGHT_QUERY],
                None,
            ),
            // TypeScript の問い合わせは TS 固有の分だけなので、JavaScript の分の後ろに足す（後の規則が勝つので TS が優先）。
            L::TypeScript => (
                tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
                vec![tree_sitter_javascript::HIGHLIGHT_QUERY, tree_sitter_typescript::HIGHLIGHTS_QUERY],
                None,
            ),
            L::Tsx => (
                tree_sitter_typescript::LANGUAGE_TSX.into(),
                vec![
                    tree_sitter_javascript::HIGHLIGHT_QUERY,
                    tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
                    tree_sitter_typescript::HIGHLIGHTS_QUERY,
                ],
                None,
            ),
            L::Python => (tree_sitter_python::LANGUAGE.into(), vec![tree_sitter_python::HIGHLIGHTS_QUERY], None),
            L::Css => {
                (tree_sitter_css::LANGUAGE.into(), vec![tree_sitter_css::HIGHLIGHTS_QUERY, CSS_EXTRA_HIGHLIGHTS], None)
            }
            // 注入は <script> → JavaScript、<style> → CSS。
            L::Html => (
                tree_sitter_html::LANGUAGE.into(),
                vec![tree_sitter_html::HIGHLIGHTS_QUERY],
                Some(tree_sitter_html::INJECTIONS_QUERY),
            ),
        };
    Source { language: grammar, highlights, injections }
}

/// 言語の設定。問い合わせが読めなければ `None`（文法クレートと tree-sitter の版の食い違い。テストで検出する）。
pub(crate) fn config(language: Language) -> Option<&'static LanguageConfig> {
    static CONFIGS: [OnceLock<Option<LanguageConfig>>; Language::ALL.len()] =
        [const { OnceLock::new() }; Language::ALL.len()];
    CONFIGS[language.index()].get_or_init(|| build(language).ok()).as_ref()
}

fn build(language: Language) -> Result<LanguageConfig, tree_sitter::QueryError> {
    let source = source(language);
    let highlights = Query::new(&source.language, &source.highlights.concat())?;
    let capture_scopes = highlights.capture_names().iter().map(|name| scope_for_capture(name)).collect();
    let injections = match source.injections {
        Some(text) => {
            let query = Query::new(&source.language, text)?;
            query.capture_index_for_name("injection.content").map(|content| Injections {
                content,
                language: query.capture_index_for_name("injection.language"),
                query,
            })
        }
        None => None,
    };
    // 同じノードに複数の規則が当たったら後の規則を使う（tree-sitter-highlight 0.27 と同じ）。各文法の問い合わせは
    // 一般的な規則（`(identifier) @variable` など）を先に、詳しい規則を後に書いてある。
    // JSON だけは先の規則を使う（キーの @string.special.key が @string より先にあり、後の規則ではキーと値が同じ色になる）。
    let later_wins = language != Language::Json;
    Ok(LanguageConfig { language: source.language, highlights, capture_scopes, injections, later_wins })
}

#[cfg(test)]
pub(crate) fn build_for_tests(language: Language) -> Result<(), tree_sitter::QueryError> {
    build(language).map(|_| ())
}
