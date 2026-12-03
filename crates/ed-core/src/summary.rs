//! テキスト片の集計値（バイト数・UTF-16 単位数・文字数・改行数）。
//!
//! 改行は LF / CRLF / CR をそれぞれ 1 つと数える。CRLF が2つのテキスト片にまたがる場合に
//! 備えて、先頭が LF か・末尾が CR かを持ち、結合時に二重計上を差し引く（結合は結合律を満たす）。

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextSummary {
    pub bytes: usize,
    pub utf16: usize,
    /// 文字（Unicode スカラー値）の数。CRLF は1文字と数える（ステータスバーの選択文字数）。
    pub chars: usize,
    pub breaks: usize,
    first_is_lf: bool,
    last_is_cr: bool,
}

impl TextSummary {
    /// UTF-8 のバイト列を集計する。O(n)。
    pub fn of(bytes: &[u8]) -> Self {
        let mut utf16 = 0;
        let mut chars = 0;
        let mut breaks = 0;
        let mut prev_cr = false;
        for &b in bytes {
            // 継続バイト（0b10xx_xxxx）以外が文字の先頭。4バイト文字はサロゲートペアで2単位。
            let starts_char = (b as i8) >= -0x40;
            utf16 += usize::from(starts_char) + usize::from(b >= 0xF0);
            chars += usize::from(starts_char);
            match b {
                b'\n' if prev_cr => chars -= 1,
                b'\n' | b'\r' => breaks += 1,
                _ => {}
            }
            prev_cr = b == b'\r';
        }
        Self {
            bytes: bytes.len(),
            utf16,
            chars,
            breaks,
            first_is_lf: bytes.first() == Some(&b'\n'),
            last_is_cr: bytes.last() == Some(&b'\r'),
        }
    }

    /// `self` の直後に `other` を連結した時の集計値。
    pub fn combine(self, other: Self) -> Self {
        if self.bytes == 0 {
            return other;
        }
        if other.bytes == 0 {
            return self;
        }
        let joined_crlf = usize::from(self.last_is_cr && other.first_is_lf);
        Self {
            bytes: self.bytes + other.bytes,
            utf16: self.utf16 + other.utf16,
            chars: self.chars + other.chars - joined_crlf,
            breaks: self.breaks + other.breaks - joined_crlf,
            first_is_lf: self.first_is_lf,
            last_is_cr: other.last_is_cr,
        }
    }

    pub fn ends_with_cr(&self) -> bool {
        self.last_is_cr
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_bytes_utf16_and_breaks() {
        let s = TextSummary::of("a\nあ\r\n😀\rb".as_bytes());
        assert_eq!(s.bytes, "a\nあ\r\n😀\rb".len());
        assert_eq!(s.utf16, 1 + 1 + 1 + 2 + 2 + 1 + 1);
        assert_eq!(s.breaks, 3);
        assert_eq!(s.chars, 7, "CRLF counts as one character");
    }

    #[test]
    fn crlf_split_across_pieces_counts_once() {
        let a = TextSummary::of(b"x\r");
        let b = TextSummary::of(b"\ny");
        assert_eq!(a.combine(b), TextSummary::of(b"x\r\ny"));
        assert_eq!(a.combine(b).breaks, 1);
        assert_eq!(a.combine(b).chars, 3);
    }

    #[test]
    fn empty_is_identity() {
        let a = TextSummary::of(b"\r");
        assert_eq!(TextSummary::default().combine(a), a);
        assert_eq!(a.combine(TextSummary::default()), a);
    }
}
