//! 設定（Sublime と同じ形）: 既定の設定（読み取り専用）に、利用者の Settings.jsonc を重ねる。AppKit 非依存。
//!
//! ファイルは JSONC（コメント・末尾のカンマを書ける）。ed-json の圧縮でコメントを落としてから serde_json で読む。
//! 読むのは I/O スレッド（`load`）。誤った項目は既定の値のまま使い、まとめて知らせる。

use ed_json::{Indent, Options, Style};
use serde_json::{Map, Value};

/// 既定の設定ファイルの中身（⌘, で読み取り専用のタブとして開く）。
pub const DEFAULT_SETTINGS: &str = include_str!("default_settings.jsonc");

/// 利用者の設定ファイルがない時に作る中身。
pub const USER_SETTINGS_TEMPLATE: &str =
    "// 既定の設定（左のタブ）から、変えたい項目だけをここに書く。保存すると反映される。\n{\n\t\n}\n";

const FONT_SIZE_RANGE: (f64, f64) = (6.0, 72.0);
const TAB_SIZE_RANGE: (u64, u64) = (1, 16);
const JSON_SPACES_RANGE: (u64, u64) = (1, 8);
const FLUSH_SECONDS_RANGE: (f64, f64) = (1.0, 3600.0);
const TAB_BAR_TAB_WIDTH_RANGE: (f64, f64) = (60.0, 600.0);
/// 構文木は文書の約50倍のメモリを使うので、大きすぎる値は受け付けない（32MB で約1.6GB）。
const SYNTAX_MAX_FILE_MB_RANGE: (f64, f64) = (0.0, 32.0);

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// 空ならシステムの等幅フォント。
    pub font_face: String,
    pub font_size: f64,
    pub tab_size: usize,
    pub translate_tabs_to_spaces: bool,
    pub json_indent: Indent,
    pub session_flush_seconds: f64,
    pub check_for_updates: bool,
    /// 配色のファイル名（`color_scheme::file_name` で整えたもの）。
    pub color_scheme: String,
    /// タブバーのタブ1つの幅（ポイント）。収まらない分はタブバーを横にスクロールして見る。
    pub tab_bar_tab_width: f64,
    /// これより大きい文書（MB）にはシンタックスハイライトを付けない。0 なら付けない。
    pub syntax_max_file_mb: f64,
}

impl Default for Settings {
    /// 既定の設定ファイルと同じ値（テストで突き合わせる）。
    fn default() -> Self {
        Self {
            font_face: String::new(),
            font_size: 14.0,
            tab_size: 4,
            translate_tabs_to_spaces: true,
            json_indent: Indent::Tab,
            session_flush_seconds: 30.0,
            check_for_updates: true,
            color_scheme: crate::color_scheme::DEFAULT_SCHEME.to_owned(),
            tab_bar_tab_width: crate::tab_bar::DEFAULT_TAB_WIDTH,
            syntax_max_file_mb: 2.0,
        }
    }
}

impl Settings {
    /// シンタックスハイライトを付ける文書の大きさの上限（バイト）。0 なら付けない。
    pub fn syntax_max_bytes(&self) -> usize {
        (self.syntax_max_file_mb * 1024.0 * 1024.0) as usize
    }

    /// Tab キーで入れる文字列。
    pub fn indent_unit(&self) -> String {
        if self.translate_tabs_to_spaces { " ".repeat(self.tab_size) } else { "\t".to_owned() }
    }
}

/// 読んだ設定と、使えなかった項目の説明（日本語）。
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    pub settings: Settings,
    pub problems: Vec<String>,
}

/// 既定の設定に利用者の設定 `user`（ファイルの中身。なければ `None`）を重ねる。
/// 利用者のファイルが JSONC として読めなければ、既定の設定と、その誤りを返す。
pub fn load(user: Option<&str>) -> Loaded {
    let mut settings = Settings::default();
    let mut problems = Vec::new();
    let user = match user.map(parse_object) {
        None => Map::new(),
        Some(Ok(map)) => map,
        Some(Err(error)) => {
            problems.push(error);
            Map::new()
        }
    };
    for (key, value) in &user {
        if let Err(problem) = apply(&mut settings, key, value) {
            problems.push(problem);
        }
    }
    Loaded { settings, problems }
}

/// 1項目を当てはめる。型や範囲が合わなければ説明を返す（値は変えない）。
fn apply(settings: &mut Settings, key: &str, value: &Value) -> Result<(), String> {
    let wrong = |expected: &str| format!("「{key}」には{expected}を書いてください");
    match key {
        "font_face" => settings.font_face = value.as_str().ok_or_else(|| wrong("文字列"))?.trim().to_owned(),
        "font_size" => settings.font_size = number_in(value, FONT_SIZE_RANGE).ok_or_else(|| wrong("6〜72 の数"))?,
        "tab_size" => {
            let size = integer_in(value, TAB_SIZE_RANGE).ok_or_else(|| wrong("1〜16 の整数"))?;
            settings.tab_size = usize::try_from(size).map_err(|_| wrong("1〜16 の整数"))?;
        }
        "translate_tabs_to_spaces" => {
            settings.translate_tabs_to_spaces = value.as_bool().ok_or_else(|| wrong("true か false"))?;
        }
        "json_indent" => settings.json_indent = json_indent(value).ok_or_else(|| wrong("\"tab\" か 1〜8 の整数"))?,
        "session_flush_seconds" => {
            settings.session_flush_seconds =
                number_in(value, FLUSH_SECONDS_RANGE).ok_or_else(|| wrong("1〜3600 の数"))?;
        }
        "tab_bar_tab_width" => {
            settings.tab_bar_tab_width =
                number_in(value, TAB_BAR_TAB_WIDTH_RANGE).ok_or_else(|| wrong("60〜600 の数"))?.round();
        }
        "syntax_max_file_mb" => {
            settings.syntax_max_file_mb =
                number_in(value, SYNTAX_MAX_FILE_MB_RANGE).ok_or_else(|| wrong("0〜32 の数"))?;
        }
        "check_for_updates" => settings.check_for_updates = value.as_bool().ok_or_else(|| wrong("true か false"))?,
        "color_scheme" => {
            let name = value.as_str().filter(|s| !s.trim().is_empty()).ok_or_else(|| wrong("配色のファイル名"))?;
            settings.color_scheme = crate::color_scheme::file_name(name);
        }
        _ => return Err(format!("「{key}」という設定はありません")),
    }
    Ok(())
}

fn number_in(value: &Value, (min, max): (f64, f64)) -> Option<f64> {
    value.as_f64().filter(|n| (min..=max).contains(n))
}

fn integer_in(value: &Value, (min, max): (u64, u64)) -> Option<u64> {
    value.as_u64().filter(|n| (min..=max).contains(n))
}

fn json_indent(value: &Value) -> Option<Indent> {
    if value.as_str() == Some("tab") {
        return Some(Indent::Tab);
    }
    let spaces = integer_in(value, JSON_SPACES_RANGE)?;
    u8::try_from(spaces).ok().map(Indent::Spaces)
}

/// JSONC の最上位のオブジェクトを読む。空（空白とコメントだけ）なら空のオブジェクト。
/// 誤りは「N 行 M 列: 説明」。
pub fn parse_object(text: &str) -> Result<Map<String, Value>, String> {
    match parse_jsonc(text)? {
        Some(Value::Object(map)) => Ok(map),
        None => Ok(Map::new()),
        Some(_) => Err("最上位は { } で囲んだオブジェクトにしてください".to_owned()),
    }
}

/// JSONC を読む。空白とコメントしかなければ `None`。
pub fn parse_jsonc(text: &str) -> Result<Option<Value>, String> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let options = Options { jsonc: true, ..Options::new(Style::Minify) };
    let plain = match ed_json::format(text.as_bytes(), options) {
        Ok(plain) => plain,
        Err(error) if error.kind == ed_json::ErrorKind::UnexpectedEnd && only_comments(text) => return Ok(None),
        Err(error) => return Err(format!("{}: {error}", position(text, error.offset))),
    };
    // 圧縮できた JSON は serde_json でも読める（数値の範囲外などは値として読み、項目の検査で弾く）。
    serde_json::from_slice(&plain).map(Some).map_err(|error| error.to_string())
}

/// 空白とコメントだけか（空の設定ファイル）。
fn only_comments(text: &str) -> bool {
    let options = Options { jsonc: true, ..Options::new(Style::Minify) };
    let mut formatter = ed_json::Formatter::new(options);
    let mut out = Vec::new();
    formatter.feed(text.as_bytes(), &mut out).is_ok() && out.is_empty()
}

/// バイト位置を「N 行 M 列」にする（列は文字数、1始まり）。
fn position(text: &str, offset: usize) -> String {
    let before = &text[..text.floor_char_boundary(offset.min(text.len()))];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().map_or(0, |s| s.chars().count()) + 1;
    format!("{line} 行 {column} 列")
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
