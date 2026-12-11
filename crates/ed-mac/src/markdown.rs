//! Markdown プレビューの HTML を作る（AppKit 非依存。O(n) なので計算用スレッドで呼ぶ）。
//!
//! 解析は pulldown-cmark（CommonMark＋表・チェックボックス・取り消し線・脚注・GFM の注記・先頭の YAML）。
//! 見た目は配色（globals）から CSS を作る。ローカルの画像は `markdown_refs` が data: の URL にして埋め込み、
//! Content-Security-Policy でスクリプト・外部の画像・外部のスタイルを読まない（data: の画像だけ）。

use std::fmt::Write as _;
use std::path::Path;

use pulldown_cmark::{CowStr, Event, LinkType, Options, Parser, Tag, html};

use crate::color_scheme::Colors;
use crate::markdown_refs;

/// プレビューできる大きさの上限（これより大きい文書は WebKit に渡しても重すぎる）。
pub const MAX_PREVIEW_BYTES: usize = 32 * 1024 * 1024;
/// Markdown として扱う拡張子（大文字小文字は区別しない）。
const EXTENSIONS: [&str; 2] = ["md", "markdown"];
/// 読み込みを許すものの決まり。スクリプト・外部への通信・埋め込みは許さない。
pub(crate) const CONTENT_SECURITY_POLICY: &str = "default-src 'none'; img-src data:; style-src 'unsafe-inline'";

/// プレビューの切り替えができるファイルか（拡張子が `.md`・`.markdown`）。
pub fn is_markdown(path: Option<&Path>) -> bool {
    let extension = path.and_then(Path::extension).and_then(|e| e.to_str());
    extension.is_some_and(|e| EXTENSIONS.iter().any(|known| e.eq_ignore_ascii_case(known)))
}

/// プレビューの色（配色から作る）。
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewStyle {
    pub background: [f32; 4],
    pub foreground: [f32; 4],
    pub muted: [f32; 4],
    pub link: [f32; 4],
    pub code_background: [f32; 4],
    pub border: [f32; 4],
    pub selection: [f32; 4],
    pub dark: bool,
}

impl PreviewStyle {
    pub fn from_colors(colors: &Colors) -> Self {
        Self {
            background: colors.background,
            foreground: colors.foreground,
            muted: colors.muted_text,
            link: colors.accent,
            code_background: colors.bar,
            border: colors.separator,
            selection: colors.selection,
            dark: colors.dark,
        }
    }
}

/// Markdown の文書全体を、そのまま WebKit に渡せる HTML の文書にする。相対パスの画像は `base_dir`
/// （文書のフォルダ）から読んで埋め込み、相対パスのリンクはそこからの file URL にする
/// （ファイルを読むので計算用スレッドで呼ぶ）。
pub fn to_html(source: &str, style: &PreviewStyle, base_dir: Option<&Path>) -> String {
    let mut images = markdown_refs::ImageEmbedder::new(base_dir);
    let mut rewrite =
        Rewrite { image: &mut |dest| images.embed(dest), link: &mut |dest| markdown_refs::link_url(dest, base_dir) };
    to_html_with(source, style, &mut rewrite)
}

/// 参照先の書き換え。`None` ならそのまま。
struct Rewrite<'a> {
    image: &'a mut dyn FnMut(&str) -> Option<String>,
    link: &'a mut dyn FnMut(&str) -> Option<String>,
}

/// `to_html` の本体。画像とリンク（メールアドレスの自動リンクは除く）の参照先を `rewrite` で替える。
fn to_html_with(source: &str, style: &PreviewStyle, rewrite: &mut Rewrite<'_>) -> String {
    let mut out = String::with_capacity(source.len() + source.len() / 2 + 4096);
    out.push_str("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\">\n");
    let _ = writeln!(out, "<meta http-equiv=\"Content-Security-Policy\" content=\"{CONTENT_SECURITY_POLICY}\">");
    out.push_str("<style>\n");
    out.push_str(&css(style));
    out.push_str("</style></head><body>\n");
    let events = Parser::new_ext(source, options()).map(|event| match event {
        Event::Start(Tag::Image { link_type, dest_url, title, id }) => {
            let dest_url = (rewrite.image)(&dest_url).map_or(dest_url, CowStr::from);
            Event::Start(Tag::Image { link_type, dest_url, title, id })
        }
        Event::Start(Tag::Link { link_type, dest_url, title, id }) if link_type != LinkType::Email => {
            let dest_url = (rewrite.link)(&dest_url).map_or(dest_url, CowStr::from);
            Event::Start(Tag::Link { link_type, dest_url, title, id })
        }
        other => other,
    });
    html::push_html(&mut out, events);
    out.push_str("</body></html>\n");
    out
}

fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
}

fn css(style: &PreviewStyle) -> String {
    let scheme = if style.dark { "dark" } else { "light" };
    let [background, foreground, muted, link, code, border, selection] = [
        style.background,
        style.foreground,
        style.muted,
        style.link,
        style.code_background,
        style.border,
        style.selection,
    ]
    .map(css_color);
    format!(
        ":root {{ color-scheme: {scheme}; }}
html {{ background: {background}; }}
body {{ color: {foreground}; background: {background}; font: 15px/1.6 -apple-system, BlinkMacSystemFont, sans-serif;
  max-width: 860px; margin: 0 auto; padding: 24px 32px 48px; word-wrap: break-word; }}
::selection {{ background: {selection}; }}
a {{ color: {link}; }}
h1, h2 {{ border-bottom: 1px solid {border}; padding-bottom: 0.3em; }}
h1, h2, h3, h4, h5, h6 {{ margin: 1.4em 0 0.6em; line-height: 1.25; }}
code, pre {{ font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 0.9em; }}
code {{ background: {code}; padding: 0.15em 0.35em; border-radius: 4px; }}
pre {{ background: {code}; padding: 12px 16px; border-radius: 6px; overflow: auto; line-height: 1.45; }}
pre code {{ background: none; padding: 0; }}
blockquote {{ margin: 0 0 1em; padding: 0 1em; color: {muted}; border-left: 4px solid {border}; }}
blockquote[class^=\"markdown-alert-\"] {{ border-left-color: {link}; }}
table {{ border-collapse: collapse; margin: 0 0 1em; display: block; overflow: auto; }}
th, td {{ border: 1px solid {border}; padding: 6px 13px; }}
th {{ background: {code}; }}
hr {{ border: 0; border-top: 1px solid {border}; margin: 1.5em 0; }}
img {{ max-width: 100%; }}
li > input[type=checkbox] {{ margin: 0 0.4em 0 -1.3em; }}
li:has(> input[type=checkbox]) {{ list-style: none; }}
.footnote-definition {{ color: {muted}; font-size: 0.9em; }}
"
    )
}

/// `[r, g, b, a]`（0〜1）を CSS の `rgba()` にする。
pub(crate) fn css_color([r, g, b, a]: [f32; 4]) -> String {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("rgba({}, {}, {}, {:.3})", byte(r), byte(g), byte(b), a.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style() -> PreviewStyle {
        PreviewStyle::from_colors(&Colors::default())
    }

    fn body(source: &str) -> String {
        let html = to_html(source, &style(), None);
        let start = html.find("<body>").expect("body") + "<body>".len();
        html[start..].to_owned()
    }

    #[test]
    fn markdown_files_are_recognised_by_extension() {
        assert!(is_markdown(Some(Path::new("/a/README.md"))));
        assert!(is_markdown(Some(Path::new("notes.MARKDOWN"))));
        assert!(!is_markdown(Some(Path::new("a.txt"))));
        assert!(!is_markdown(Some(Path::new("md"))));
        assert!(!is_markdown(None), "untitled tabs have no preview");
    }

    #[test]
    fn github_extensions_are_rendered() {
        let html =
            body("| a | b |\n|---|---|\n| 1 | 2 |\n\n- [x] done\n- [ ] todo\n\n~~old~~ text[^1]\n\n[^1]: note\n");
        assert!(html.contains("<table>") && html.contains("<td>2</td>"), "{html}");
        assert!(html.contains("checked=\"\"") && html.contains("type=\"checkbox\""), "{html}");
        assert!(html.contains("<del>old</del>"), "{html}");
        assert!(html.contains("footnote-definition"), "{html}");
    }

    #[test]
    fn images_and_links_are_replaced_by_what_the_rewriter_returns() {
        let (mut images, mut links) = (Vec::new(), Vec::new());
        let mut rewrite = Rewrite {
            image: &mut |dest| {
                images.push(dest.to_owned());
                (dest == "img/a.png").then(|| "data:image/png;base64,Zm9v".to_owned())
            },
            link: &mut |dest| {
                links.push(dest.to_owned());
                (dest == "b.md").then(|| "file:///d/b.md".to_owned())
            },
        };
        let source = "![a](img/a.png) ![b](https://x/b.png) [b](b.md) [c](#c) <a@example.com>";
        let html = to_html_with(source, &style(), &mut rewrite);
        assert_eq!(images, ["img/a.png", "https://x/b.png"]);
        assert_eq!(links, ["b.md", "#c"], "e-mail autolinks are not rewritten");
        assert!(html.contains("src=\"data:image/png;base64,Zm9v\""), "{html}");
        assert!(html.contains("src=\"https://x/b.png\""), "left for the policy to block: {html}");
        assert!(html.contains("href=\"file:///d/b.md\"") && html.contains("href=\"#c\""), "{html}");
        assert!(html.contains("href=\"mailto:a@example.com\""), "{html}");
    }

    #[test]
    fn front_matter_is_not_shown() {
        let html = body("---\ntitle: Hello\n---\n\n# Body\n");
        assert!(!html.contains("title: Hello"), "{html}");
        assert!(html.contains("<h1>Body</h1>"), "{html}");
    }

    #[test]
    fn scripts_and_remote_content_are_blocked_by_the_policy() {
        let html = to_html("<script>alert(1)</script>\n", &style(), None);
        assert!(html.contains("default-src 'none'"));
        assert!(html.contains("img-src data:;"), "only embedded images");
        assert!(!CONTENT_SECURITY_POLICY.contains("script-src"), "scripts fall back to default-src 'none'");
    }

    #[test]
    fn colours_come_from_the_scheme() {
        let mut style = style();
        style.background = [1.0, 0.5, 0.0, 1.0];
        style.dark = false;
        let html = to_html("text", &style, None);
        assert!(html.contains("background: rgba(255, 128, 0, 1.000)"), "{html}");
        assert!(html.contains("color-scheme: light"));
        assert_eq!(css_color([2.0, -1.0, 0.0, 0.25]), "rgba(255, 0, 0, 0.250)");
    }
}
