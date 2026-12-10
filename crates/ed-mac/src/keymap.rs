//! キーバインド（Sublime と同じ形の JSONC）。既定の割り当てに利用者の Keymap.jsonc を重ねる。AppKit 非依存。
//!
//! 1打のキーはメニュー項目のキーとして登録し（AppKit がメニューから実行する）、続けて押すキー（⌘K ⌘D）と
//! メニューにないコマンドはエディタビューが `Keymap::lookup` で引いて実行する。

use serde_json::{Map, Value};

use crate::settings::parse_jsonc;

/// 既定のキーバインドの中身（読み取り専用のタブで開く）。
pub const DEFAULT_KEYMAP: &str = include_str!("default_keymap.jsonc");

/// 利用者のキーバインドがない時に作る中身。
pub const USER_KEYMAP_TEMPLATE: &str =
    "// 既定のキーバインド（左のタブ）と同じ形で、変えたいものだけをここに書く。保存すると反映される。\n[\n\t\n]\n";

/// 割り当てを外すコマンド名。
const NOOP: &str = "noop";

/// 名前で書くキーと、AppKit のキー文字（メニューのキーと、修飾キーを除いたイベントの文字）。
const NAMED_KEYS: &[(&str, &str)] = &[
    ("up", "\u{F700}"),
    ("down", "\u{F701}"),
    ("left", "\u{F702}"),
    ("right", "\u{F703}"),
    ("f1", "\u{F704}"),
    ("f2", "\u{F705}"),
    ("f3", "\u{F706}"),
    ("f4", "\u{F707}"),
    ("f5", "\u{F708}"),
    ("f6", "\u{F709}"),
    ("f7", "\u{F70A}"),
    ("f8", "\u{F70B}"),
    ("f9", "\u{F70C}"),
    ("f10", "\u{F70D}"),
    ("f11", "\u{F70E}"),
    ("f12", "\u{F70F}"),
    ("delete", "\u{F728}"),
    ("home", "\u{F729}"),
    ("end", "\u{F72B}"),
    ("pageup", "\u{F72C}"),
    ("pagedown", "\u{F72D}"),
    ("enter", "\r"),
    ("tab", "\t"),
    ("escape", "\u{1B}"),
    ("backspace", "\u{7F}"),
    ("space", " "),
    ("plus", "+"),
];

/// 1打のキー。`key` は AppKit のキー文字（英字は小文字）。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Stroke {
    pub key: String,
    pub command: bool,
    pub control: bool,
    pub option: bool,
    pub shift: bool,
}

impl Stroke {
    /// メニュー項目に付けるキー文字と、Shift を修飾キーとして付けるか。Shift 付きの英字は大文字にして
    /// Shift を付けない（小文字＋Shift だと AppKit が Shift なしの押下にも当てるため、⌘P が先にある ⇧⌘P の項目に取られた）。
    pub fn menu_equivalent(&self) -> (String, bool) {
        let mut chars = self.key.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) if self.shift && c.is_ascii_lowercase() => (c.to_ascii_uppercase().to_string(), false),
            _ => (self.key.clone(), self.shift),
        }
    }

    /// "super+shift+l" の形を読む。
    pub fn parse(text: &str) -> Result<Stroke, String> {
        let text = text.trim();
        let (mods, key) = match text.strip_suffix("++") {
            Some(rest) => (rest, "+"),
            None => text.rsplit_once('+').unwrap_or(("", text)),
        };
        let key = key_char(key).ok_or_else(|| format!("「{text}」のキーが分かりません"))?;
        let mut stroke = Stroke { key, command: false, control: false, option: false, shift: false };
        for modifier in mods.split('+').filter(|m| !m.is_empty()) {
            let flag = match modifier.to_ascii_lowercase().as_str() {
                "super" | "cmd" | "command" => &mut stroke.command,
                "ctrl" | "control" => &mut stroke.control,
                "alt" | "option" => &mut stroke.option,
                "shift" => &mut stroke.shift,
                _ => return Err(format!("「{text}」の修飾キー「{modifier}」が分かりません")),
            };
            *flag = true;
        }
        Ok(stroke)
    }

    /// キーイベントの1打。`chars` は修飾キーを除いた文字（`charactersByApplyingModifiers:` に空を渡した結果）。
    pub fn from_event(chars: &str, command: bool, control: bool, option: bool, shift: bool) -> Option<Stroke> {
        let mut letters = chars.chars();
        let first = letters.next()?;
        if letters.next().is_some() {
            return None;
        }
        // 削除キー（Backspace）は 0x7F と 0x08 のどちらでも届く。
        // Shift+Tab は BackTab（0x19）で届くことがある。
        let key = match first {
            '\u{8}' => "\u{7F}".to_owned(),
            '\u{19}' => "\t".to_owned(),
            _ => first.to_lowercase().collect(),
        };
        Some(Stroke { key, command, control, option, shift })
    }
}

/// キーの書き方からキー文字へ。
fn key_char(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    if let Some((_, key)) = NAMED_KEYS.iter().find(|(n, _)| *n == lower) {
        return Some((*key).to_owned());
    }
    let mut chars = name.chars();
    let first = chars.next()?;
    (chars.next().is_none() && !first.is_whitespace()).then(|| first.to_lowercase().collect())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    pub keys: Vec<Stroke>,
    pub command: String,
    pub tag: Option<isize>,
}

/// 引いた結果。
#[derive(Clone, Debug, PartialEq)]
pub enum Lookup<'a> {
    None,
    /// 続けて押すキーの途中。
    Prefix,
    Command(&'a Binding),
}

/// 有効な割り当て（同じキーの並びは後に書いたものだけが残る）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keymap {
    bindings: Vec<Binding>,
}

impl Keymap {
    fn from_bindings(all: Vec<Binding>) -> Self {
        let mut bindings: Vec<Binding> = Vec::with_capacity(all.len());
        for binding in all {
            bindings.retain(|b| b.keys != binding.keys);
            if binding.command != NOOP {
                bindings.push(binding);
            }
        }
        Self { bindings }
    }

    /// 押したキーの並び `pressed` に当たるもの。より長い並びの途中なら `Prefix`（その方を待つ）。
    pub fn lookup(&self, pressed: &[Stroke]) -> Lookup<'_> {
        let longer = |b: &&Binding| b.keys.len() > pressed.len() && b.keys.starts_with(pressed);
        if self.bindings.iter().any(|b| longer(&b)) {
            return Lookup::Prefix;
        }
        self.bindings.iter().find(|b| b.keys == pressed).map_or(Lookup::None, Lookup::Command)
    }

    /// メニュー項目（コマンドと tag）に付ける1打のキー（複数あれば後に書いたもの）。
    pub fn menu_key(&self, command: &str, tag: isize) -> Option<&Stroke> {
        let matches = |b: &&Binding| b.command == command && b.tag.is_none_or(|t| t == tag) && b.keys.len() == 1;
        self.bindings.iter().rev().find(matches).map(|b| &b.keys[0])
    }

    /// 有効な割り当て（書いた順）。
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }
}

/// 読んだキーバインドと、使えなかった項目の説明。
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    pub keymap: Keymap,
    pub problems: Vec<String>,
}

/// 既定のキーバインド（起動時、利用者のファイルを読む前にメニューへ付ける）。
pub fn defaults() -> Keymap {
    let mut problems = Vec::new();
    let bindings = parse_list(DEFAULT_KEYMAP, &mut problems);
    debug_assert!(problems.is_empty(), "{problems:?}");
    Keymap::from_bindings(bindings)
}

/// 既定のキーバインドに利用者の `user`（ファイルの中身。なければ `None`）を重ねる。
pub fn load(user: Option<&str>) -> Loaded {
    let mut problems = Vec::new();
    let mut bindings = parse_list(DEFAULT_KEYMAP, &mut problems);
    if let Some(user) = user {
        bindings.extend(parse_list(user, &mut problems));
    }
    Loaded { keymap: Keymap::from_bindings(bindings), problems }
}

fn parse_list(text: &str, problems: &mut Vec<String>) -> Vec<Binding> {
    let items = match parse_jsonc(text) {
        Ok(None) => return Vec::new(),
        Ok(Some(Value::Array(items))) => items,
        Ok(Some(_)) => {
            problems.push("最上位は [ ] で囲んだ配列にしてください".to_owned());
            return Vec::new();
        }
        Err(error) => {
            problems.push(error);
            return Vec::new();
        }
    };
    let mut bindings = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        match item.as_object().ok_or_else(|| "{ } で書いてください".to_owned()).and_then(parse_binding) {
            Ok(binding) => bindings.push(binding),
            Err(problem) => problems.push(format!("{} 番目の割り当て: {problem}", index + 1)),
        }
    }
    bindings
}

fn parse_binding(item: &Map<String, Value>) -> Result<Binding, String> {
    let keys = item.get("keys").and_then(Value::as_array).ok_or("\"keys\" にキーの配列を書いてください")?;
    if keys.is_empty() {
        return Err("\"keys\" が空です".to_owned());
    }
    let keys = keys
        .iter()
        .map(|key| key.as_str().ok_or_else(|| "キーは文字列で書いてください".to_owned()).and_then(Stroke::parse))
        .collect::<Result<Vec<_>, _>>()?;
    let command = item.get("command").and_then(Value::as_str).ok_or("\"command\" にコマンド名を書いてください")?;
    let valid = command == NOOP
        || (command.ends_with(':') && command.trim_end_matches(':').chars().all(|c| c.is_ascii_alphanumeric()));
    if !valid {
        return Err(format!("コマンド「{command}」はセレクタ名（例: \"selectAll:\"）で書いてください"));
    }
    let tag = match item.get("tag") {
        None => None,
        Some(value) => {
            Some(value.as_i64().and_then(|t| isize::try_from(t).ok()).ok_or("\"tag\" は整数で書いてください")?)
        }
    };
    Ok(Binding { keys, command: command.to_owned(), tag })
}

#[cfg(test)]
#[path = "keymap_tests.rs"]
mod tests;
