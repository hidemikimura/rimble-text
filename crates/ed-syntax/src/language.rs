//! 言語の種類と、拡張子・注入の名前からの決め方。

use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    Rust,
    Json,
    Markdown,
    /// Markdown の段落・見出しの中（強調・リンクなど）。`Markdown` の中に注入して使う。
    MarkdownInline,
    JavaScript,
    TypeScript,
    Tsx,
    Python,
    Css,
    Html,
}

impl Language {
    pub const ALL: [Language; 10] = [
        Language::Rust,
        Language::Json,
        Language::Markdown,
        Language::MarkdownInline,
        Language::JavaScript,
        Language::TypeScript,
        Language::Tsx,
        Language::Python,
        Language::Css,
        Language::Html,
    ];

    /// 拡張子（大文字小文字は区別しない）から決める。対象外なら `None`。
    pub fn from_path(path: &Path) -> Option<Language> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match ext.as_str() {
            "rs" => Language::Rust,
            "json" | "jsonc" => Language::Json,
            "md" | "markdown" => Language::Markdown,
            "js" | "mjs" | "cjs" | "jsx" => Language::JavaScript,
            "ts" | "mts" | "cts" => Language::TypeScript,
            "tsx" => Language::Tsx,
            "py" | "pyi" => Language::Python,
            "css" => Language::Css,
            "html" | "htm" | "xhtml" => Language::Html,
            _ => return None,
        })
    }

    /// 注入の言語名（Markdown のコードブロックの情報文字列など）から決める。
    pub fn from_name(name: &str) -> Option<Language> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "rust" | "rs" => Language::Rust,
            "json" | "jsonc" | "json5" => Language::Json,
            "markdown" | "md" => Language::Markdown,
            "markdown_inline" => Language::MarkdownInline,
            "javascript" | "js" | "jsx" | "mjs" | "cjs" => Language::JavaScript,
            "typescript" | "ts" => Language::TypeScript,
            "tsx" => Language::Tsx,
            "python" | "py" | "python3" => Language::Python,
            "css" => Language::Css,
            "html" | "htm" | "xhtml" => Language::Html,
            _ => return None,
        })
    }

    /// 文書全体のスコープ（配色の選択子で `source.rust string` のように使う）。
    pub fn base_scope(self) -> &'static str {
        match self {
            Language::Rust => "source.rust",
            Language::Json => "source.json",
            Language::Markdown | Language::MarkdownInline => "text.html.markdown",
            Language::JavaScript => "source.js",
            Language::TypeScript => "source.ts",
            Language::Tsx => "source.tsx",
            Language::Python => "source.python",
            Language::Css => "source.css",
            Language::Html => "text.html.basic",
        }
    }

    pub(crate) fn index(self) -> usize {
        Language::ALL.iter().position(|l| *l == self).unwrap_or(0)
    }
}
