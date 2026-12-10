//! 配色（Sublime Text の `.sublime-color-scheme` と同じ形）。AppKit 非依存。
//!
//! 設定の `color_scheme` にファイル名を書く。組み込みの配色（`BUILTIN`）と、設定ファイルの置き場所に置いた
//! 同じ名前のファイルを Sublime と同じく重ねる（`variables`・`globals` は利用者の値で上書き、`rules` は後ろに足す）。
//! `globals` は画面の色に、`rules` はシンタックスハイライトの色（`syntax_colors`）に使う。
//! タブバー・ステータスバー・パレットの色は、Sublime の Adaptive テーマと同じく背景と文字の色から作る。

use serde_json::{Map, Value};

use crate::color::{Rgba, parse_color};
use crate::settings::parse_object;
use crate::syntax_colors::{self, SyntaxColors};

pub const EXTENSION: &str = "sublime-color-scheme";
pub const DEFAULT_SCHEME: &str = "Rimble Dark.sublime-color-scheme";

/// 組み込みの配色（ファイル名, 中身）。
pub const BUILTIN: [(&str, &str); 2] = [
    (DEFAULT_SCHEME, include_str!("Rimble Dark.sublime-color-scheme")),
    ("Rimble Light.sublime-color-scheme", include_str!("Rimble Light.sublime-color-scheme")),
];

/// 「配色をカスタマイズ…」で利用者のファイルがない時に作る中身。
pub const USER_SCHEME_TEMPLATE: &str = "// 左の配色から、変えたい色だけを書く。保存すると反映される。\n\
// variables と globals は同じ名前の値を上書きし、rules は後ろに足す（Sublime Text と同じ）。\n\
{\n\t\"variables\": {\n\t},\n\t\"globals\": {\n\t},\n\t\"rules\": [\n\t],\n}\n";

/// 変数が変数を参照する深さの上限（循環を止める）。
const MAX_VAR_DEPTH: usize = 16;

/// 設定の値をファイル名にする（`Packages/…/X.sublime-color-scheme` や拡張子なしも受け付ける）。
pub fn file_name(setting: &str) -> String {
    let base = setting.trim().rsplit(['/', '\\']).next().unwrap_or_default();
    let name = if base.ends_with(&format!(".{EXTENSION}")) { base.to_owned() } else { format!("{base}.{EXTENSION}") };
    // 組み込みの名前は大文字小文字を問わない（macOS のファイル名と同じ）。
    BUILTIN.iter().find(|(file, _)| file.eq_ignore_ascii_case(&name)).map_or(name, |(file, _)| (*file).to_owned())
}

pub fn builtin(name: &str) -> Option<&'static str> {
    BUILTIN.iter().find(|(file, _)| *file == name).map(|(_, text)| *text)
}

/// 画面を描く色（すべて解決済み）。
#[derive(Clone, Debug, PartialEq)]
pub struct Colors {
    pub background: [f32; 4],
    pub foreground: [f32; 4],
    pub caret: [f32; 4],
    pub line_highlight: [f32; 4],
    pub selection: [f32; 4],
    pub find_highlight: [f32; 4],
    pub gutter: [f32; 4],
    pub gutter_foreground: [f32; 4],
    pub gutter_foreground_highlight: [f32; 4],
    /// 未保存の印など（globals の `accent`）。
    pub accent: [f32; 4],
    /// 日本語入力の変換中の下線。
    pub underline: [f32; 4],
    // ---- 画面の部品（背景と文字の色から作る） ----
    pub bar: [f32; 4],
    pub active_tab: [f32; 4],
    pub inactive_tab: [f32; 4],
    pub muted_text: [f32; 4],
    pub separator: [f32; 4],
    pub palette: [f32; 4],
    pub palette_border: [f32; 4],
    pub palette_selected: [f32; 4],
    pub warning: [f32; 4],
    /// 背景が暗いか（検索バーの入力欄とウィンドウの外観を合わせる）。
    pub dark: bool,
    /// シンタックスハイライトの色（`ed_syntax::Style` の番号で引く）。
    pub syntax: SyntaxColors,
}

impl Colors {
    /// 色分けの番号の文字の色（規則がなければ文字の既定の色）。
    pub fn syntax_color(&self, style: ed_syntax::Style) -> [f32; 4] {
        self.syntax.get(usize::from(style.0)).copied().flatten().unwrap_or(self.foreground)
    }
}

impl Default for Colors {
    /// 組み込みの暗い配色。
    fn default() -> Self {
        resolve(&parse_file(BUILTIN[0].1).unwrap_or_default(), &mut Vec::new())
    }
}

/// 設定の `color_scheme` の配色を作る。`read_user(ファイル名)` は利用者のファイルの中身（なければ `None`）。
/// 使えなかった色や読めなかったファイルは説明（日本語）を返し、その分は既定の色にする。
pub fn load(setting: &str, read_user: impl FnOnce(&str) -> Option<Result<String, String>>) -> (Colors, Vec<String>) {
    let name = file_name(setting);
    let mut problems = Vec::new();
    let base = builtin(&name).map(|text| parse_file(text).unwrap_or_default());
    let user = match read_user(&name) {
        None => None,
        Some(Ok(text)) => parse_file(&text).map_err(|e| problems.push(format!("{name}: {e}"))).ok(),
        Some(Err(error)) => {
            problems.push(format!("{name} を読めませんでした: {error}"));
            None
        }
    };
    let scheme = match (base, user) {
        (Some(base), Some(user)) => base.merged(user),
        (Some(only), None) | (None, Some(only)) => only,
        (None, None) => {
            if problems.is_empty() {
                problems.push(format!("配色「{name}」が見つからないので、{DEFAULT_SCHEME} を使います"));
            }
            parse_file(BUILTIN[0].1).unwrap_or_default()
        }
    };
    let mut color_problems = Vec::new();
    let colors = resolve(&scheme, &mut color_problems);
    problems.extend(color_problems.into_iter().map(|p| format!("{name}: {p}")));
    (colors, problems)
}

/// 配色ファイルのうち使う部分。
#[derive(Clone, Debug, Default, PartialEq)]
struct SchemeFile {
    variables: Map<String, Value>,
    globals: Map<String, Value>,
    rules: Vec<Value>,
}

impl SchemeFile {
    /// Sublime と同じく、`user` の variables・globals で上書きする。
    fn merged(mut self, user: SchemeFile) -> SchemeFile {
        self.variables.extend(user.variables);
        self.globals.extend(user.globals);
        self.rules.extend(user.rules);
        self
    }
}

fn parse_file(text: &str) -> Result<SchemeFile, String> {
    let mut object = parse_object(text)?;
    let rules = match object.remove("rules") {
        None => Vec::new(),
        Some(Value::Array(rules)) => rules,
        Some(_) => return Err("\"rules\" は [ ] で囲んだ配列にしてください".to_owned()),
    };
    let mut take = |key: &str| match object.remove(key) {
        None => Ok(Map::new()),
        Some(Value::Object(map)) => Ok(map),
        Some(_) => Err(format!("\"{key}\" は {{ }} で囲んだオブジェクトにしてください")),
    };
    Ok(SchemeFile { variables: take("variables")?, globals: take("globals")?, rules })
}

/// globals の色を解決し、足りない色と画面の部品の色を作る。
fn resolve(scheme: &SchemeFile, problems: &mut Vec<String>) -> Colors {
    let mut global = |key: &str| -> Option<Rgba> {
        let value = scheme.globals.get(key)?;
        let Some(text) = value.as_str() else {
            problems.push(format!("globals の \"{key}\" は文字列で書いてください"));
            return None;
        };
        let mut vars = |name: &str| variable(scheme, name, 0);
        parse_color(text, &mut vars).map_err(|e| problems.push(format!("globals の \"{key}\": {e}"))).ok()
    };
    let background = global("background").unwrap_or(Rgba::rgb(0.13, 0.14, 0.16)).with_alpha(1.0);
    let dark = background.luminance() < 0.18;
    let default_fg = if dark { Rgba::rgb(0.86, 0.87, 0.89) } else { Rgba::rgb(0.14, 0.16, 0.18) };
    let foreground = global("foreground").unwrap_or(default_fg);
    let caret = global("caret").unwrap_or(foreground);
    let line_highlight = global("line_highlight").unwrap_or(foreground.with_alpha(0.05));
    let selection = global("selection").unwrap_or(foreground.with_alpha(0.2));
    let find_highlight = global("find_highlight").unwrap_or(Rgba::rgb(0.85, 0.65, 0.2).with_alpha(0.35));
    // 半透明の gutter は背景に重ねた色にする。
    let gutter = global("gutter").map_or(background, |g| g.with_alpha(1.0).mix(background, g.a));
    let gutter_foreground = global("gutter_foreground").unwrap_or(foreground.mix(background, 0.5));
    let gutter_highlight = global("gutter_foreground_highlight").unwrap_or(foreground);
    let accent = global("accent").unwrap_or(caret);
    let syntax = syntax_colors::resolve(&scheme.rules, &mut |name| variable(scheme, name, 0), problems);
    adaptive(Editor {
        background,
        foreground,
        caret,
        line_highlight,
        selection,
        find_highlight,
        gutter,
        gutter_foreground,
        gutter_highlight,
        accent,
        dark,
        syntax,
    })
}

/// 変数の値（変数を参照してよい）。
fn variable(scheme: &SchemeFile, name: &str, depth: usize) -> Result<Rgba, String> {
    if depth > MAX_VAR_DEPTH {
        return Err(format!("変数「{name}」の参照が深すぎます（循環していませんか）"));
    }
    let value = scheme.variables.get(name).ok_or_else(|| format!("変数「{name}」がありません"))?;
    let text = value.as_str().ok_or_else(|| format!("変数「{name}」は文字列で書いてください"))?;
    let mut vars = |inner: &str| variable(scheme, inner, depth + 1);
    parse_color(text, &mut vars).map_err(|e| format!("変数「{name}」: {e}"))
}

/// エディタ部分の色（globals から）。
struct Editor {
    background: Rgba,
    foreground: Rgba,
    caret: Rgba,
    line_highlight: Rgba,
    selection: Rgba,
    find_highlight: Rgba,
    gutter: Rgba,
    gutter_foreground: Rgba,
    gutter_highlight: Rgba,
    accent: Rgba,
    dark: bool,
    syntax: SyntaxColors,
}

/// 画面の部品の色を背景と文字の色から作る（Sublime の Adaptive テーマと同じ考え）。
fn adaptive(e: Editor) -> Colors {
    let (shade, separator, border, warning) = if e.dark {
        (e.background.mix(Rgba::BLACK, 0.7), 0.6, 0.7, Rgba::rgb(0.96, 0.55, 0.35))
    } else {
        (e.background.mix(Rgba::BLACK, 0.93), 0.15, 0.25, Rgba::rgb(0.78, 0.33, 0.08))
    };
    let palette = if e.dark { e.background.mix(Rgba::WHITE, 0.96) } else { e.background.mix(Rgba::BLACK, 0.98) };
    Colors {
        background: e.background.to_array(),
        foreground: e.foreground.to_array(),
        caret: e.caret.to_array(),
        line_highlight: e.line_highlight.to_array(),
        selection: e.selection.to_array(),
        find_highlight: e.find_highlight.to_array(),
        gutter: e.gutter.to_array(),
        gutter_foreground: e.gutter_foreground.to_array(),
        gutter_foreground_highlight: e.gutter_highlight.to_array(),
        accent: e.accent.to_array(),
        underline: e.foreground.with_alpha(0.9).to_array(),
        bar: shade.to_array(),
        active_tab: e.background.to_array(),
        inactive_tab: shade.mix(e.background, 0.5).to_array(),
        muted_text: e.foreground.mix(e.background, 0.65).to_array(),
        separator: Rgba::BLACK.with_alpha(separator).to_array(),
        palette: palette.to_array(),
        palette_border: Rgba::BLACK.with_alpha(border).to_array(),
        palette_selected: e.selection.with_alpha((e.selection.a + 0.2).min(1.0)).to_array(),
        warning: warning.to_array(),
        dark: e.dark,
        syntax: e.syntax,
    }
}

#[cfg(test)]
#[path = "color_scheme_tests.rs"]
mod tests;
