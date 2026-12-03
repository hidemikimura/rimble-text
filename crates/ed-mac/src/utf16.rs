//! UTF-8 文字列上の UTF-16 オフセット変換。
//!
//! AppKit（NSTextInputClient）は位置を UTF-16 単位で渡してくる。
//! M1 以降はピースツリーの集計値で O(log n) に置き換える。

/// 文字列全体の UTF-16 単位数。
pub fn len_utf16(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// UTF-16 オフセットを UTF-8 バイトオフセットへ変換する。
///
/// サロゲートペアの途中や末尾を超える値は、直前の文字境界・末尾へ丸める。
pub fn utf16_to_byte(s: &str, utf16_offset: usize) -> usize {
    let mut units = 0;
    for (byte, ch) in s.char_indices() {
        let next = units + ch.len_utf16();
        if next > utf16_offset {
            return byte;
        }
        units = next;
    }
    s.len()
}

/// UTF-8 バイトオフセットを UTF-16 オフセットへ変換する。
///
/// `byte` は文字境界であること（境界でなければ直前の境界として扱う）。
pub fn byte_to_utf16(s: &str, byte: usize) -> usize {
    s.char_indices().take_while(|(i, _)| *i < byte).map(|(_, ch)| ch.len_utf16()).sum()
}

/// 直前の文字境界（`byte` が 0 なら 0）。
pub fn prev_char_boundary(s: &str, byte: usize) -> usize {
    s[..byte].char_indices().next_back().map_or(0, |(i, _)| i)
}

/// 直後の文字境界（末尾なら末尾）。
pub fn next_char_boundary(s: &str, byte: usize) -> usize {
    s[byte..].chars().next().map_or(s.len(), |ch| byte + ch.len_utf8())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIXED: &str = "aあ😀b";

    #[test]
    fn counts_surrogate_pairs_as_two_units() {
        assert_eq!(len_utf16(MIXED), 1 + 1 + 2 + 1);
    }

    #[test]
    fn converts_utf16_offsets_to_bytes() {
        assert_eq!(utf16_to_byte(MIXED, 0), 0);
        assert_eq!(utf16_to_byte(MIXED, 1), 1);
        assert_eq!(utf16_to_byte(MIXED, 2), 4);
        assert_eq!(utf16_to_byte(MIXED, 4), 8);
        assert_eq!(utf16_to_byte(MIXED, 5), 9);
    }

    #[test]
    fn clamps_inside_surrogate_pair_and_past_end() {
        assert_eq!(utf16_to_byte(MIXED, 3), 4);
        assert_eq!(utf16_to_byte(MIXED, 99), MIXED.len());
    }

    #[test]
    fn converts_bytes_to_utf16_offsets() {
        assert_eq!(byte_to_utf16(MIXED, 0), 0);
        assert_eq!(byte_to_utf16(MIXED, 4), 2);
        assert_eq!(byte_to_utf16(MIXED, 8), 4);
        assert_eq!(byte_to_utf16(MIXED, MIXED.len()), 5);
    }

    #[test]
    fn round_trips_every_char_boundary() {
        for (byte, _) in MIXED.char_indices() {
            assert_eq!(utf16_to_byte(MIXED, byte_to_utf16(MIXED, byte)), byte);
        }
    }

    #[test]
    fn finds_neighbouring_char_boundaries() {
        assert_eq!(prev_char_boundary(MIXED, 0), 0);
        assert_eq!(prev_char_boundary(MIXED, 4), 1);
        assert_eq!(next_char_boundary(MIXED, 4), 8);
        assert_eq!(next_char_boundary(MIXED, MIXED.len()), MIXED.len());
    }
}
