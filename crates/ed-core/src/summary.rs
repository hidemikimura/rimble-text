//! テキスト片の集計値（バイト数・UTF-16 単位数・文字数・全角とみなす文字数・改行数）。
//!
//! 改行は LF / CRLF / CR をそれぞれ 1 つと数える。CRLF が2つのテキスト片にまたがる場合に
//! 備えて、先頭が LF か・末尾が CR かを持ち、結合時に二重計上を差し引く（結合は結合律を満たす）。

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextSummary {
    pub bytes: usize,
    pub utf16: usize,
    /// 文字（Unicode スカラー値）の数。CRLF は1文字と数える（ステータスバーの選択文字数）。
    pub chars: usize,
    /// UTF-8 で3バイト以上の文字の数（全角とみなす。長大行の横位置の概算に使う）。
    pub wide_chars: usize,
    pub breaks: usize,
    first_is_lf: bool,
    last_is_cr: bool,
}

impl TextSummary {
    /// UTF-8 のバイト列を集計する。O(n)。分岐のない数え上げにしてベクトル化させる（数 GB/s）。
    pub fn of(bytes: &[u8]) -> Self {
        let mut counts = Counts::default();
        for block in bytes.chunks(COUNT_BLOCK) {
            counts.add_block(block);
        }
        // CRLF は LF の直前が CR の組。塊の境目にまたがる組も数えるため、1バイトずらした列と突き合わせる。
        let crlf = match bytes.len() {
            0 | 1 => 0,
            n => count_pairs(&bytes[..n - 1], &bytes[1..]),
        };
        Self {
            bytes: bytes.len(),
            // 継続バイト（0b10xx_xxxx）以外が文字の先頭。4バイト文字はサロゲートペアで2単位。
            utf16: counts.leads + counts.fours,
            chars: counts.leads - crlf,
            wide_chars: counts.wide,
            breaks: counts.lf + counts.cr - crlf,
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
            wide_chars: self.wide_chars + other.wide_chars,
            breaks: self.breaks + other.breaks - joined_crlf,
            first_is_lf: self.first_is_lf,
            last_is_cr: other.last_is_cr,
        }
    }

    pub fn ends_with_cr(&self) -> bool {
        self.last_is_cr
    }
}

/// 1つの塊の数を u8 で数える（255 を超えないので桁あふれしない）。u8 の加算はベクトル化しやすい。
const COUNT_BLOCK: usize = 255;

#[derive(Default)]
struct Counts {
    leads: usize,
    fours: usize,
    wide: usize,
    lf: usize,
    cr: usize,
}

impl Counts {
    fn add_block(&mut self, block: &[u8]) {
        let (mut leads, mut fours, mut wide, mut lf, mut cr) = (0u8, 0u8, 0u8, 0u8, 0u8);
        for &b in block {
            leads += u8::from((b as i8) >= -0x40);
            fours += u8::from(b >= 0xF0);
            wide += u8::from(b >= 0xE0);
            lf += u8::from(b == b'\n');
            cr += u8::from(b == b'\r');
        }
        self.leads += usize::from(leads);
        self.fours += usize::from(fours);
        self.wide += usize::from(wide);
        self.lf += usize::from(lf);
        self.cr += usize::from(cr);
    }
}

/// `first[i]` が CR で `second[i]` が LF の位置の数。
fn count_pairs(first: &[u8], second: &[u8]) -> usize {
    first
        .chunks(COUNT_BLOCK)
        .zip(second.chunks(COUNT_BLOCK))
        .map(|(a, b)| {
            let pairs: u8 = a.iter().zip(b).map(|(&x, &y)| u8::from((x == b'\r') & (y == b'\n'))).sum();
            usize::from(pairs)
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// 1バイトずつ数える素直な実装（高速版の突き合わせ用）。
    fn reference(bytes: &[u8]) -> TextSummary {
        let (mut utf16, mut chars, mut wide_chars, mut breaks, mut prev_cr) = (0, 0, 0, 0, false);
        for &b in bytes {
            let starts_char = (b as i8) >= -0x40;
            utf16 += usize::from(starts_char) + usize::from(b >= 0xF0);
            chars += usize::from(starts_char);
            wide_chars += usize::from(b >= 0xE0);
            match b {
                b'\n' if prev_cr => chars -= 1,
                b'\n' | b'\r' => breaks += 1,
                _ => {}
            }
            prev_cr = b == b'\r';
        }
        TextSummary {
            bytes: bytes.len(),
            utf16,
            chars,
            wide_chars,
            breaks,
            first_is_lf: bytes.first() == Some(&b'\n'),
            last_is_cr: bytes.last() == Some(&b'\r'),
        }
    }

    proptest! {
        /// 任意のバイト列（不正な UTF-8 を含む）で、素直な実装と同じ集計値になる。
        #[test]
        fn fast_counting_matches_the_reference(bytes in proptest::collection::vec(
            prop_oneof![Just(b'\r'), Just(b'\n'), Just(b'a'), Just(0xE3u8), Just(0x81u8), Just(0xF0u8), any::<u8>()],
            0..300,
        )) {
            prop_assert_eq!(TextSummary::of(&bytes), reference(&bytes));
        }
    }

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
