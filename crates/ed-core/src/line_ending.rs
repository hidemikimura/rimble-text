//! 改行コード。新規入力の改行はバッファの改行スタイルに従う。

use crate::text::Text;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineEnding {
    #[default]
    Lf,
    CrLf,
    Cr,
}

impl LineEnding {
    pub fn as_str(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
            LineEnding::Cr => "\r",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LineEnding::Lf => "LF",
            LineEnding::CrLf => "CRLF",
            LineEnding::Cr => "CR",
        }
    }

    /// 最初の改行で判定する（改行がなければ LF）。
    pub fn detect(text: &Text) -> Self {
        if text.line_count() < 2 {
            return LineEnding::Lf;
        }
        let end = text.line_range(0).end;
        match (text.byte_at(end), text.byte_at(end + 1)) {
            (Some(b'\r'), Some(b'\n')) => LineEnding::CrLf,
            (Some(b'\r'), _) => LineEnding::Cr,
            _ => LineEnding::Lf,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::piece::AddBuffer;

    #[test]
    fn detects_first_line_ending() {
        let detect = |s: &str| LineEnding::detect(&Text::from_str(s, &mut AddBuffer::new()));
        assert_eq!(detect("a\r\nb\n"), LineEnding::CrLf);
        assert_eq!(detect("a\rb"), LineEnding::Cr);
        assert_eq!(detect("a\nb\r\n"), LineEnding::Lf);
        assert_eq!(detect("abc"), LineEnding::Lf);
    }
}
