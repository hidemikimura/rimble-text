//! tree-sitter のキャプチャ名 → Sublime のスコープ名の表と、色分けの番号 `Style`。
//!
//! キャプチャ名は各文法の `highlights.scm` が使うもの。最も長く一致する名前の行を使う
//! （`function.method` は表になければ `function` の行）。表にないキャプチャは色を変えない。

use crate::language::Language;

/// キャプチャ名 → スコープ（空白区切りで外側から。配色の選択子はこの並びに当てる）。
/// `none` は「何も付けない」（外側の色を消す。Markdown のコードブロックの中身など）。
const CAPTURE_SCOPES: &[(&str, &str)] = &[
    ("none", ""),
    ("attribute", "entity.other.attribute-name"),
    ("comment", "comment"),
    ("comment.documentation", "comment.block.documentation"),
    ("constant", "constant.other"),
    ("constant.builtin", "constant.language"),
    ("constructor", "entity.name.type"),
    ("embedded", "meta.embedded"),
    ("escape", "constant.character.escape"),
    ("function", "entity.name.function"),
    ("function.builtin", "support.function"),
    ("function.macro", "support.macro"),
    ("keyword", "keyword"),
    ("label", "entity.name.label"),
    ("number", "constant.numeric"),
    ("operator", "keyword.operator"),
    ("property", "variable.other.member"),
    ("punctuation", "punctuation"),
    ("punctuation.bracket", "punctuation.section"),
    ("punctuation.delimiter", "punctuation.separator"),
    ("punctuation.special", "punctuation.definition"),
    ("string", "string.quoted"),
    ("string.escape", "constant.character.escape"),
    ("string.special", "string.regexp"),
    ("string.special.key", "meta.mapping.key string.quoted"),
    ("tag", "entity.name.tag"),
    ("text.emphasis", "markup.italic"),
    ("text.literal", "markup.raw"),
    ("text.reference", "string.other.link"),
    ("text.strong", "markup.bold"),
    ("text.title", "markup.heading"),
    ("text.uri", "markup.underline.link"),
    ("type", "entity.name.type"),
    ("type.builtin", "storage.type"),
    ("variable", "variable.other"),
    ("variable.builtin", "variable.language"),
    ("variable.parameter", "variable.parameter"),
];

/// 言語の数 × スコープの数の番号。0 は「色分けなし」。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style(pub u16);

impl Style {
    pub const NONE: Style = Style(0);

    pub(crate) fn new(language: Language, scope: usize) -> Style {
        Style((language.index() * CAPTURE_SCOPES.len() + scope + 1) as u16)
    }

    /// 番号の総数（0 を含む）。配色の色の表の大きさ。
    pub fn count() -> usize {
        Language::ALL.len() * CAPTURE_SCOPES.len() + 1
    }

    /// 全ての番号と、そのスコープの並び（外側から。先頭は言語のスコープ）。
    pub fn all() -> impl Iterator<Item = (Style, Vec<&'static str>)> {
        Language::ALL.into_iter().flat_map(|language| {
            CAPTURE_SCOPES.iter().enumerate().map(move |(index, (_, scope))| {
                let mut stack = vec![language.base_scope()];
                stack.extend(scope.split_whitespace());
                (Style::new(language, index), stack)
            })
        })
    }
}

/// キャプチャ名に当たる表の行。`_` で始まる名前（述語用）と表にない名前は `None`。
pub(crate) fn scope_for_capture(name: &str) -> Option<usize> {
    if name.starts_with('_') || name.starts_with("injection.") {
        return None;
    }
    let mut candidate = name;
    loop {
        if let Some(index) = CAPTURE_SCOPES.iter().position(|(capture, _)| *capture == candidate) {
            return Some(index);
        }
        candidate = &candidate[..candidate.rfind('.')?];
    }
}

/// `none`（外側の色を消すだけ）の行か。
pub(crate) fn is_plain(scope: usize) -> bool {
    CAPTURE_SCOPES[scope].1.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_to_shorter_capture_name() {
        let method = scope_for_capture("function.method").unwrap();
        assert_eq!(CAPTURE_SCOPES[method].0, "function");
        assert_eq!(CAPTURE_SCOPES[scope_for_capture("string.special.key").unwrap()].0, "string.special.key");
    }

    #[test]
    fn ignores_private_and_unknown_captures() {
        assert_eq!(scope_for_capture("_name"), None);
        assert_eq!(scope_for_capture("injection.content"), None);
        assert_eq!(scope_for_capture("glimmer"), None);
    }

    #[test]
    fn styles_are_unique_and_include_language_scope() {
        let all: Vec<_> = Style::all().collect();
        assert_eq!(all.len() + 1, Style::count());
        let rust_string = all
            .iter()
            .find(|(_, stack)| stack == &vec!["source.rust", "string.quoted"])
            .expect("source.rust string.quoted");
        assert_ne!(rust_string.0, Style::NONE);
        let mut ids: Vec<u16> = all.iter().map(|(s, _)| s.0).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), all.len());
    }
}
