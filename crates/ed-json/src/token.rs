//! 値やコメントの字句を1バイトずつ読む状態機械。構造（括弧・カンマ・コロン）は formatter が扱う。

use crate::ErrorKind;

/// 1バイト読んだ結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// このバイトは字句の一部で、字句はまだ続く。
    Continue,
    /// このバイトで字句が終わった（このバイトも字句の一部）。
    Done,
    /// 字句はこのバイトの手前で終わった（このバイトは構造として読み直す）。
    DoneBefore,
    Invalid(ErrorKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Escape {
    None,
    Backslash,
    /// `\u` の後に残っている16進の桁数。
    Hex(u8),
}

/// 数値の文法（-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?）の位置。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Number {
    Minus,
    Zero,
    Int,
    Dot,
    Frac,
    Exp,
    ExpSign,
    ExpDigits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Token {
    /// 文字列（開きの `"` は読み済み）。`key` ならオブジェクトのキー。
    Str {
        escape: Escape,
        key: bool,
    },
    Number(Number),
    /// true / false / null の残りの綴り。
    Literal(&'static [u8]),
    /// `/` を読んだところ（JSONC のみ）。
    Slash,
    LineComment,
    BlockComment {
        star: bool,
    },
}

impl Token {
    /// 値の最初のバイトから始まる字句。値を始められないバイトなら `None`。
    pub(crate) fn value_start(b: u8) -> Option<Token> {
        Some(match b {
            b'"' => Token::Str { escape: Escape::None, key: false },
            b'-' => Token::Number(Number::Minus),
            b'0' => Token::Number(Number::Zero),
            b'1'..=b'9' => Token::Number(Number::Int),
            b't' => Token::Literal(b"rue"),
            b'f' => Token::Literal(b"alse"),
            b'n' => Token::Literal(b"ull"),
            _ => return None,
        })
    }

    /// 入力がここで終わってもよいか（数値の最後の桁・行コメント）。
    pub(crate) fn may_end(&self) -> bool {
        match self {
            Token::Number(n) => n.is_complete(),
            Token::LineComment => true,
            _ => false,
        }
    }

    pub(crate) fn is_comment(&self) -> bool {
        matches!(self, Token::Slash | Token::LineComment | Token::BlockComment { .. })
    }

    pub(crate) fn step(&mut self, b: u8) -> Step {
        match self {
            Token::Str { escape, .. } => step_string(escape, b),
            Token::Number(n) => step_number(n, b),
            Token::Literal(rest) => match rest.split_first() {
                Some((&expected, tail)) if expected == b => {
                    *rest = tail;
                    if tail.is_empty() { Step::Done } else { Step::Continue }
                }
                _ => Step::Invalid(ErrorKind::InvalidLiteral),
            },
            Token::Slash => match b {
                b'/' => replace(self, Token::LineComment),
                b'*' => replace(self, Token::BlockComment { star: false }),
                _ => Step::Invalid(ErrorKind::Unexpected(b'/')),
            },
            Token::LineComment if b == b'\n' => Step::DoneBefore,
            Token::LineComment => Step::Continue,
            Token::BlockComment { star } => {
                if *star && b == b'/' {
                    return Step::Done;
                }
                *star = b == b'*';
                Step::Continue
            }
        }
    }
}

fn replace(token: &mut Token, next: Token) -> Step {
    *token = next;
    Step::Continue
}

fn step_string(escape: &mut Escape, b: u8) -> Step {
    match *escape {
        Escape::None => match b {
            b'"' => return Step::Done,
            b'\\' => *escape = Escape::Backslash,
            0x00..=0x1F => return Step::Invalid(ErrorKind::InvalidString),
            _ => {}
        },
        Escape::Backslash => match b {
            b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => *escape = Escape::None,
            b'u' => *escape = Escape::Hex(4),
            _ => return Step::Invalid(ErrorKind::InvalidString),
        },
        Escape::Hex(left) if b.is_ascii_hexdigit() => {
            *escape = if left == 1 { Escape::None } else { Escape::Hex(left - 1) };
        }
        Escape::Hex(_) => return Step::Invalid(ErrorKind::InvalidString),
    }
    Step::Continue
}

impl Number {
    fn is_complete(self) -> bool {
        matches!(self, Number::Zero | Number::Int | Number::Frac | Number::ExpDigits)
    }
}

fn step_number(n: &mut Number, b: u8) -> Step {
    use Number::*;
    let next = match (*n, b) {
        (Minus, b'0') => Zero,
        (Minus, b'1'..=b'9') => Int,
        (Int, b'0'..=b'9') => Int,
        (Zero | Int, b'.') => Dot,
        (Dot | Frac, b'0'..=b'9') => Frac,
        (Zero | Int | Frac, b'e' | b'E') => Exp,
        (Exp, b'+' | b'-') => ExpSign,
        (Exp | ExpSign | ExpDigits, b'0'..=b'9') => ExpDigits,
        // 数の後ろに続けて書けない文字（`01`・`1.`・`1e` など）は数の誤り。それ以外は数の終わり。
        (Zero, b'0'..=b'9') => return Step::Invalid(ErrorKind::InvalidNumber),
        (state, b) if state.is_complete() && !b.is_ascii_alphanumeric() && b != b'.' => return Step::DoneBefore,
        _ => return Step::Invalid(ErrorKind::InvalidNumber),
    };
    *n = next;
    Step::Continue
}
