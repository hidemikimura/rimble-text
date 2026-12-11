use std::path::Path;

use ed_core::{AddBuffer, Text};
use proptest::prelude::*;

use crate::scope::Style;
use crate::{Language, ParseOutcome, Span, SyntaxDocument};

fn text(s: &str) -> (Text, AddBuffer) {
    let mut add = AddBuffer::new();
    (Text::from_str(s, &mut add), add)
}

fn parsed(language: Language, source: &str) -> SyntaxDocument {
    let mut doc = SyntaxDocument::new(language).expect("grammar");
    assert_eq!(doc.update(&text(source).0, &mut || false), ParseOutcome::Parsed);
    doc
}

/// `needle` の位置の色分けのスコープ（言語のスコープを除いて空白で連結）。
fn scope_at(doc: &SyntaxDocument, needle: &str) -> Option<String> {
    let content = doc.text().slice_to_string(0..doc.text().len());
    let at = content.find(needle).expect("needle");
    let spans = doc.highlight(0..doc.text().len());
    let span = spans.iter().find(|s| s.range.contains(&at))?;
    Some(scope_name(span.style))
}

fn scope_name(style: Style) -> String {
    Style::all().find(|(s, _)| *s == style).map(|(_, stack)| stack[1..].join(" ")).unwrap_or_default()
}

#[test]
fn every_language_query_compiles() {
    for language in Language::ALL {
        crate::config::build_for_tests(language).unwrap_or_else(|e| panic!("{language:?}: {e}"));
        assert!(SyntaxDocument::new(language).is_some(), "{language:?}");
    }
}

#[test]
fn language_from_path_and_name() {
    assert_eq!(Language::from_path(Path::new("a/b.RS")), Some(Language::Rust));
    assert_eq!(Language::from_path(Path::new("x.jsonc")), Some(Language::Json));
    assert_eq!(Language::from_path(Path::new("x.tsx")), Some(Language::Tsx));
    assert_eq!(Language::from_path(Path::new("x.txt")), None);
    assert_eq!(Language::from_path(Path::new("Makefile")), None);
    assert_eq!(Language::from_name(" Python "), Some(Language::Python));
    assert_eq!(Language::from_path(Path::new("style.CSS")), Some(Language::Css));
    assert_eq!(Language::from_path(Path::new("index.htm")), Some(Language::Html));
    assert_eq!(Language::from_name("html"), Some(Language::Html));
    assert_eq!(Language::from_name("css"), Some(Language::Css));
    assert_eq!(Language::from_name("scss"), None);
}

#[test]
fn rust_keywords_strings_and_comments() {
    let doc = parsed(Language::Rust, "// note\nfn main() { let s = \"hi\"; }\n");
    assert_eq!(scope_at(&doc, "note").as_deref(), Some("comment"));
    assert_eq!(scope_at(&doc, "fn").as_deref(), Some("keyword"));
    assert_eq!(scope_at(&doc, "\"hi\"").as_deref(), Some("string.quoted"));
    assert_eq!(scope_at(&doc, "main").as_deref(), Some("entity.name.function"));
}

#[test]
fn json_keys_are_distinct_from_values() {
    let doc = parsed(Language::Json, "{\"key\": \"value\", \"n\": 1, // c\n \"t\": true}");
    assert_eq!(scope_at(&doc, "\"key\"").as_deref(), Some("meta.mapping.key string.quoted"));
    assert_eq!(scope_at(&doc, "\"value\"").as_deref(), Some("string.quoted"));
    assert_eq!(scope_at(&doc, "1").as_deref(), Some("constant.numeric"));
    assert_eq!(scope_at(&doc, "true").as_deref(), Some("constant.language"));
    assert_eq!(scope_at(&doc, "// c").as_deref(), Some("comment"));
}

#[test]
fn markdown_inline_and_fenced_code_are_injected() {
    let doc = parsed(Language::Markdown, "# Title *em*\n\nSome `code` here.\n\n```rust\nfn f() {}\n```\n");
    assert_eq!(scope_at(&doc, "Title").as_deref(), Some("markup.heading"));
    assert_eq!(scope_at(&doc, "em*").as_deref(), Some("markup.italic"));
    assert_eq!(scope_at(&doc, "code`").as_deref(), Some("markup.raw"));
    assert_eq!(scope_at(&doc, "fn f").as_deref(), Some("keyword"));
}

#[test]
fn javascript_typescript_and_python() {
    let js = parsed(Language::JavaScript, "const x = 'a'; // c\n");
    assert_eq!(scope_at(&js, "const").as_deref(), Some("keyword"));
    assert_eq!(scope_at(&js, "'a'").as_deref(), Some("string.quoted"));
    let ts = parsed(Language::TypeScript, "interface A { b: number }\n");
    assert_eq!(scope_at(&ts, "interface").as_deref(), Some("keyword"));
    assert_eq!(scope_at(&ts, "number").as_deref(), Some("storage.type"));
    let tsx = parsed(Language::Tsx, "const e = <div className=\"a\" />;\n");
    assert_eq!(scope_at(&tsx, "div").as_deref(), Some("entity.name.tag"));
    let py = parsed(Language::Python, "def f(x):\n    return None  # c\n");
    assert_eq!(scope_at(&py, "def").as_deref(), Some("keyword"));
    assert_eq!(scope_at(&py, "# c").as_deref(), Some("comment"));
}

#[test]
fn css_selectors_properties_and_values() {
    let doc = parsed(
        Language::Css,
        "/* c */\n@media screen {\n  a.btn:hover, #main > p {\n    color: #fff;\n    --gap: 4px;\n    \
         margin: calc(1em + 2px) !important;\n    font-family: \"Hiragino\";\n  }\n}\n",
    );
    assert_eq!(scope_at(&doc, "/* c").as_deref(), Some("comment"));
    assert_eq!(scope_at(&doc, "@media").as_deref(), Some("keyword"));
    assert_eq!(scope_at(&doc, "a.btn").as_deref(), Some("entity.name.tag"));
    assert_eq!(scope_at(&doc, "btn").as_deref(), Some("variable.other.member"));
    assert_eq!(scope_at(&doc, "hover").as_deref(), Some("entity.other.attribute-name"), "後の規則（疑似クラス）が勝つ");
    assert_eq!(scope_at(&doc, "color").as_deref(), Some("variable.other.member"));
    assert_eq!(scope_at(&doc, "--gap").as_deref(), Some("variable.other"), "カスタムプロパティは変数");
    assert_eq!(scope_at(&doc, "fff").as_deref(), Some("string.regexp"));
    assert_eq!(scope_at(&doc, "4px").as_deref(), Some("constant.numeric"));
    assert_eq!(scope_at(&doc, "px;").as_deref(), Some("entity.name.type"));
    assert_eq!(scope_at(&doc, "calc").as_deref(), Some("entity.name.function"));
    assert_eq!(scope_at(&doc, "!important").as_deref(), Some("keyword"));
    assert_eq!(scope_at(&doc, "\"Hiragino\"").as_deref(), Some("string.quoted"));
    let pseudo = parsed(Language::Css, "p::before { }\n");
    assert_eq!(scope_at(&pseudo, "p::").as_deref(), Some("entity.name.tag"), "疑似要素の前のタグ名はタグ");
    assert_eq!(scope_at(&pseudo, "before").as_deref(), Some("entity.other.attribute-name"));
}

#[test]
fn html_tags_attributes_and_injected_script_and_style() {
    let doc = parsed(
        Language::Html,
        "<!DOCTYPE html>\n<!-- c -->\n<p class=\"x\">hi</p>\n<style>body { margin: 0; }</style>\n\
         <script>const n = 1;</script>\n",
    );
    assert_eq!(scope_at(&doc, "DOCTYPE").as_deref(), Some("constant.other"));
    assert_eq!(scope_at(&doc, "<!-- c").as_deref(), Some("comment"));
    assert_eq!(scope_at(&doc, "p class").as_deref(), Some("entity.name.tag"));
    assert_eq!(scope_at(&doc, "class").as_deref(), Some("entity.other.attribute-name"));
    assert_eq!(scope_at(&doc, "x\"").as_deref(), Some("string.quoted"));
    assert_eq!(scope_at(&doc, "hi"), None);
    assert_eq!(scope_at(&doc, "body").as_deref(), Some("entity.name.tag"), "<style> の中は CSS");
    assert_eq!(scope_at(&doc, "margin").as_deref(), Some("variable.other.member"));
    assert_eq!(scope_at(&doc, "const").as_deref(), Some("keyword"), "<script> の中は JavaScript");
}

#[test]
fn markdown_injects_css_and_html() {
    let doc = parsed(Language::Markdown, "```css\nh1 { color: red; }\n```\n\n<div class=\"note\">\n\nText\n");
    assert_eq!(scope_at(&doc, "h1").as_deref(), Some("entity.name.tag"));
    assert_eq!(scope_at(&doc, "color").as_deref(), Some("variable.other.member"));
    assert_eq!(scope_at(&doc, "div").as_deref(), Some("entity.name.tag"));
    assert_eq!(scope_at(&doc, "class").as_deref(), Some("entity.other.attribute-name"));
}

#[test]
fn highlight_is_limited_to_the_range() {
    let doc = parsed(Language::Rust, "fn a() {}\nfn b() {}\n");
    let spans = doc.highlight(10..20);
    assert!(!spans.is_empty());
    assert!(spans.iter().all(|s| s.range.start >= 10 && s.range.end <= 20));
}

#[test]
fn cancelled_parse_keeps_the_text_and_can_resume() {
    let (base, mut add) = text(&"fn a() {}\n".repeat(2000));
    let mut doc = SyntaxDocument::new(Language::Rust).unwrap();
    assert_eq!(doc.update(&base, &mut || true), ParseOutcome::Cancelled);
    let edited = base.insert(0, "// x\n", &mut add);
    assert_eq!(doc.update(&edited, &mut || false), ParseOutcome::Parsed);
    assert_eq!(full(&doc), full(&parsed(Language::Rust, &content(&edited))));
}

fn content(t: &Text) -> String {
    t.slice_to_string(0..t.len())
}

fn full(doc: &SyntaxDocument) -> Vec<Span> {
    doc.highlight(0..doc.text().len())
}

fn edits() -> impl Strategy<Value = Vec<(usize, usize, String)>> {
    let insert = proptest::string::string_regex("(fn|let|\"|//|\\{|\\}|\n| |x|1|;){0,3}").unwrap();
    proptest::collection::vec((0usize..200, 0usize..6, insert), 1..6)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// 差分で解析し直した結果が、全文を初めから解析した結果と同じになる。
    #[test]
    fn incremental_parse_matches_full_parse(edits in edits()) {
        let (mut current, mut add) = text("fn main() {\n    let s = \"a\"; // c\n}\nstruct A { b: u8 }\n");
        let mut doc = SyntaxDocument::new(Language::Rust).unwrap();
        doc.update(&current, &mut || false);
        for (at, len, insert) in edits {
            let start = at.min(current.len());
            let end = (start + len).min(current.len());
            current = current.replace(start..end, &insert, &mut add);
            prop_assert_eq!(doc.update(&current, &mut || false), ParseOutcome::Parsed);
        }
        prop_assert_eq!(full(&doc), full(&parsed(Language::Rust, &content(&current))));
    }
}

#[test]
fn rule_precedence_follows_each_query_convention() {
    // tree-sitter-rust 0.24.2 の全て大文字の @constant の正規表現は末尾に `'` があって当たらないので、ここでは確かめない。
    let rust = parsed(Language::Rust, "let v = Some; m.insert(1);\n");
    assert_eq!(scope_at(&rust, "Some").as_deref(), Some("entity.name.type"));
    assert_eq!(
        scope_at(&rust, "insert").as_deref(),
        Some("entity.name.function"),
        "後の規則（メソッド呼び出し）が勝つ"
    );
    let json = parsed(Language::Json, "{\"k\": 1}");
    assert_eq!(scope_at(&json, "\"k\"").as_deref(), Some("meta.mapping.key string.quoted"));
    let py = parsed(Language::Python, "LIMIT = Point(1)\n");
    assert_eq!(scope_at(&py, "LIMIT").as_deref(), Some("constant.other"));
    assert_eq!(scope_at(&py, "Point").as_deref(), Some("entity.name.function"));
    let py_class = parsed(Language::Python, "x = Point\n");
    assert_eq!(scope_at(&py_class, "Point").as_deref(), Some("entity.name.type"));
    let js = parsed(Language::JavaScript, "function go() {}\n");
    assert_eq!(scope_at(&js, "go").as_deref(), Some("entity.name.function"));
}
