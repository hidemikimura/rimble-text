//! ed-json: JSON のストリーミング整形・圧縮（docs/DESIGN.md 8章）。
//!
//! DOM を作らず、字句を1バイトずつ読んで書き直す。メモリはネストの深さに比例し、入力の大きさによらない。
//! キーの順序と、数値・文字列の元の表記はそのまま残す。入力は任意の位置で区切って `Formatter::feed` に渡せる。
//! 入力は UTF-8 として正しいこと（エディタのバッファは常に正しい）。

mod formatter;
mod token;

use std::fmt;

pub use formatter::Formatter;

/// 出力の形。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// 1要素1行。字下げは既定でタブ1つ（DESIGN.md 8章「M5 着手時の決定」）。
    Pretty,
    /// 空白をすべて取り除く。
    Minify,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub style: Style,
    /// コメントと末尾のカンマを受け付ける（JSONC）。整形ではコメントを残し、圧縮では取り除く。末尾のカンマは取り除く。
    pub jsonc: bool,
    /// 整形で使う改行（文書の改行コードに合わせる）。
    pub newline: &'static str,
    /// 整形の字下げ1段。
    pub indent: Indent,
}

/// 整形の字下げ1段（設定 `json_indent`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Indent {
    Tab,
    Spaces(u8),
}

impl Options {
    pub fn new(style: Style) -> Self {
        Self { style, jsonc: false, newline: "\n", indent: Indent::Tab }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// その位置にこの文字が必要。
    Expected(u8),
    /// その位置にこの文字は来られない。
    Unexpected(u8),
    /// 値が来るべき位置に値がない。
    ExpectedValue,
    /// 閉じ括弧の直前のカンマ（JSONC 以外）。
    TrailingComma,
    /// 文字列の中の制御文字・不正なエスケープ。
    InvalidString,
    InvalidNumber,
    /// true / false / null の綴り違い。
    InvalidLiteral,
    /// 値の途中・括弧の途中で入力が終わった（空の入力を含む）。
    UnexpectedEnd,
    /// 最上位の値の後ろに余計なものがある。
    TrailingData,
}

/// 整形できなかった位置（入力の先頭からのバイト数）と理由。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JsonError {
    pub offset: usize,
    pub kind: ErrorKind,
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let show = |b: u8| if b.is_ascii_graphic() { (b as char).to_string() } else { format!("0x{b:02X}") };
        match self.kind {
            ErrorKind::Expected(b) => write!(f, "「{}」が必要です", show(b)),
            ErrorKind::Unexpected(b) => write!(f, "ここに「{}」は書けません", show(b)),
            ErrorKind::ExpectedValue => f.write_str("値が必要です"),
            ErrorKind::TrailingComma => f.write_str("閉じ括弧の前にカンマがあります"),
            ErrorKind::InvalidString => f.write_str("文字列に使えない文字かエスケープがあります"),
            ErrorKind::InvalidNumber => f.write_str("数値の書き方が正しくありません"),
            ErrorKind::InvalidLiteral => f.write_str("true / false / null の綴りが正しくありません"),
            ErrorKind::UnexpectedEnd => f.write_str("JSON が途中で終わっています"),
            ErrorKind::TrailingData => f.write_str("JSON の値の後ろに余計な文字があります"),
        }
    }
}

impl std::error::Error for JsonError {}

/// `input` 全体を整形する（テストや小さな入力用。大きな入力は `Formatter` に区切って渡す）。
pub fn format(input: &[u8], options: Options) -> Result<Vec<u8>, JsonError> {
    let mut formatter = Formatter::new(options);
    let mut out = Vec::with_capacity(input.len() + input.len() / 4);
    formatter.feed(input, &mut out)?;
    formatter.finish(&mut out)?;
    Ok(out)
}
