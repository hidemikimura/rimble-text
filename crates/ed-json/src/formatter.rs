//! 構造（括弧・カンマ・コロン）を追い、字句を書き直す。
//!
//! カンマはすぐには書かず、次の要素の手前で書く（JSONC の末尾カンマを取り除けるように、
//! また要素ごとの改行とインデントをカンマの後ろに置くため）。空の `{}`・`[]` は1行のまま。

use crate::token::{Escape, Step, Token};
use crate::{ErrorKind, Indent, JsonError, Options, Style};

/// 次に来るべきもの。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Expect {
    /// 値（最上位、またはコロンの後）。
    Value,
    /// `{` の直後: キーか `}`。
    KeyOrClose,
    /// カンマの後のキー（`}` なら末尾カンマ）。
    Key,
    Colon,
    /// `[` の直後: 値か `]`。
    ItemOrClose,
    /// カンマの後の配列の要素（`]` なら末尾カンマ）。
    Item,
    CommaOrClose,
    /// 最上位の値を読み終えた。
    Done,
}

#[derive(Clone, Copy, Debug)]
struct Container {
    object: bool,
    empty: bool,
}

pub struct Formatter {
    options: Options,
    expect: Expect,
    stack: Vec<Container>,
    token: Option<Token>,
    /// 読み終えたカンマ（まだ書いていない）。
    pending_comma: bool,
    /// 直前の字句の後に改行があった（コメントを前の行に続けるか、新しい行に置くかの判断）。
    newline_seen: bool,
    /// 行コメントを書いた後で、次に何か書く前に改行が要る。
    need_newline: bool,
    /// 何か書いたか（先頭のコメントの前に改行を入れないため）。
    written: bool,
    /// 入力の先頭から読んだバイト数（エラーの位置）。
    offset: usize,
}

impl Formatter {
    pub fn new(options: Options) -> Self {
        Self {
            options,
            expect: Expect::Value,
            stack: Vec::new(),
            token: None,
            pending_comma: false,
            newline_seen: false,
            need_newline: false,
            written: false,
            offset: 0,
        }
    }

    /// 入力の続きを読み、書けた分を `out` に足す。
    pub fn feed(&mut self, input: &[u8], out: &mut Vec<u8>) -> Result<(), JsonError> {
        for &b in input {
            self.byte(b, out).map_err(|kind| JsonError { offset: self.offset, kind })?;
            self.offset += 1;
        }
        Ok(())
    }

    /// 入力の終わり。値やコメントの途中、括弧の途中なら誤り。
    pub fn finish(mut self, out: &mut Vec<u8>) -> Result<(), JsonError> {
        let offset = self.offset;
        let end = |kind| JsonError { offset, kind };
        if let Some(token) = self.token.take() {
            if !token.may_end() {
                return Err(end(ErrorKind::UnexpectedEnd));
            }
            self.token_done(token);
        }
        if self.expect != Expect::Done {
            return Err(end(ErrorKind::UnexpectedEnd));
        }
        if self.newline_seen {
            out.extend_from_slice(self.options.newline.as_bytes());
        }
        Ok(())
    }

    fn byte(&mut self, b: u8, out: &mut Vec<u8>) -> Result<(), ErrorKind> {
        let Some(mut token) = self.token.take() else { return self.structure(b, out) };
        match token.step(b) {
            Step::Continue => {
                self.copy(&token, b, out);
                self.token = Some(token);
            }
            Step::Done => {
                self.copy(&token, b, out);
                self.token_done(token);
            }
            Step::DoneBefore => {
                self.token_done(token);
                self.structure(b, out)?;
            }
            Step::Invalid(kind) => return Err(kind),
        }
        Ok(())
    }

    /// 字句のバイトを書き写す。コメントは整形の時だけ（行コメントの CR は落とす）。
    fn copy(&self, token: &Token, b: u8, out: &mut Vec<u8>) {
        let keep = !token.is_comment() || (self.options.style == Style::Pretty && b != b'\r');
        if keep {
            out.push(b);
        }
    }

    fn token_done(&mut self, token: Token) {
        self.newline_seen = false;
        match token {
            Token::Str { key: true, .. } => self.expect = Expect::Colon,
            Token::LineComment => self.need_newline = self.options.style == Style::Pretty,
            Token::Slash | Token::BlockComment { .. } => {}
            Token::Str { .. } | Token::Number(_) | Token::Literal(_) => self.value_done(),
        }
    }

    fn structure(&mut self, b: u8, out: &mut Vec<u8>) -> Result<(), ErrorKind> {
        match b {
            b' ' | b'\t' | b'\r' => return Ok(()),
            b'\n' => {
                self.newline_seen = true;
                return Ok(());
            }
            b'/' if self.options.jsonc => {
                self.start_comment(out);
                self.token = Some(Token::Slash);
                return Ok(());
            }
            b'/' => return Err(ErrorKind::Unexpected(b'/')),
            _ => {}
        }
        self.newline_seen = false;
        match self.expect {
            Expect::Value => self.start_value(b, false, out),
            Expect::KeyOrClose | Expect::Key if b == b'}' => self.close(true, out),
            Expect::KeyOrClose | Expect::Key if b == b'"' => {
                self.start_item(out);
                out.push(b'"');
                self.token = Some(Token::Str { escape: Escape::None, key: true });
                Ok(())
            }
            Expect::KeyOrClose | Expect::Key => Err(ErrorKind::Expected(b'"')),
            Expect::Colon if b == b':' => {
                out.extend_from_slice(if self.pretty() { b": " } else { b":" });
                self.expect = Expect::Value;
                Ok(())
            }
            Expect::Colon => Err(ErrorKind::Expected(b':')),
            Expect::ItemOrClose | Expect::Item if b == b']' => self.close(false, out),
            Expect::ItemOrClose | Expect::Item => self.start_value(b, true, out),
            Expect::CommaOrClose => self.after_value(b, out),
            Expect::Done => Err(ErrorKind::TrailingData),
        }
    }

    /// 値の最初のバイト。`item` なら配列の要素（手前にカンマと改行を書く）。
    fn start_value(&mut self, b: u8, item: bool, out: &mut Vec<u8>) -> Result<(), ErrorKind> {
        let open = matches!(b, b'{' | b'[');
        let token = Token::value_start(b);
        if !open && token.is_none() {
            return Err(if b == b'}' || b == b']' || b == b',' {
                ErrorKind::ExpectedValue
            } else {
                ErrorKind::Unexpected(b)
            });
        }
        if item {
            self.start_item(out);
        } else {
            self.break_line_if_needed(out);
        }
        out.push(b);
        self.written = true;
        match (b, token) {
            (b'{', _) => self.open(true),
            (b'[', _) => self.open(false),
            (_, token) => self.token = token,
        }
        Ok(())
    }

    fn after_value(&mut self, b: u8, out: &mut Vec<u8>) -> Result<(), ErrorKind> {
        let object = self.stack.last().is_some_and(|c| c.object);
        match b {
            b',' => {
                self.pending_comma = true;
                self.expect = if object { Expect::Key } else { Expect::Item };
                Ok(())
            }
            b'}' if object => self.close(true, out),
            b']' if !object => self.close(false, out),
            _ => Err(ErrorKind::Expected(if object { b'}' } else { b']' })),
        }
        .map_err(|kind| match (kind, b) {
            (ErrorKind::Expected(_), b'}' | b']') => kind,
            (ErrorKind::Expected(_), _) => ErrorKind::Expected(b','),
            _ => kind,
        })
    }

    fn open(&mut self, object: bool) {
        self.stack.push(Container { object, empty: true });
        self.expect = if object { Expect::KeyOrClose } else { Expect::ItemOrClose };
    }

    fn close(&mut self, object: bool, out: &mut Vec<u8>) -> Result<(), ErrorKind> {
        if self.pending_comma {
            if !self.options.jsonc {
                return Err(ErrorKind::TrailingComma);
            }
            self.pending_comma = false; // JSONC の末尾カンマは書かない
        }
        let Some(container) = self.stack.pop() else { return Err(ErrorKind::Unexpected(out_of_place(object))) };
        if (!container.empty || self.need_newline) && self.pretty() {
            self.newline(out);
        }
        out.push(if object { b'}' } else { b']' });
        self.value_done();
        Ok(())
    }

    fn value_done(&mut self) {
        match self.stack.last_mut() {
            Some(container) => {
                container.empty = false;
                self.expect = Expect::CommaOrClose;
            }
            None => self.expect = Expect::Done,
        }
    }

    /// 要素（キーまたは配列の値）の手前: 残っているカンマ、整形なら改行とインデント。
    fn start_item(&mut self, out: &mut Vec<u8>) {
        self.flush_comma(out);
        if self.pretty() {
            self.newline(out);
        }
    }

    fn flush_comma(&mut self, out: &mut Vec<u8>) {
        if std::mem::take(&mut self.pending_comma) {
            out.push(b',');
        }
    }

    /// 行コメントの後に書く時は、まず改行する。
    fn break_line_if_needed(&mut self, out: &mut Vec<u8>) {
        if self.need_newline {
            self.newline(out);
        }
    }

    /// コメントの始まり（`/`）。整形なら、改行の後なら新しい行に、そうでなければ前の字句の後ろに置く。
    fn start_comment(&mut self, out: &mut Vec<u8>) {
        if !self.pretty() {
            return;
        }
        self.flush_comma(out);
        if self.newline_seen || self.need_newline {
            if self.written {
                self.newline(out);
            }
        } else if out.last().is_some_and(|&b| b != b' ') {
            out.push(b' ');
        }
        out.push(b'/');
        self.written = true;
    }

    fn newline(&mut self, out: &mut Vec<u8>) {
        out.extend_from_slice(self.options.newline.as_bytes());
        // 要素の手前ではその要素の深さ、閉じ括弧の手前では（取り出し済みなので）外側の深さ。
        let depth = self.stack.len();
        match self.options.indent {
            Indent::Tab => out.extend(std::iter::repeat_n(b'\t', depth)),
            Indent::Spaces(n) => out.extend(std::iter::repeat_n(b' ', depth * usize::from(n))),
        }
        self.need_newline = false;
    }

    fn pretty(&self) -> bool {
        self.options.style == Style::Pretty
    }
}

fn out_of_place(object: bool) -> u8 {
    if object { b'}' } else { b']' }
}
