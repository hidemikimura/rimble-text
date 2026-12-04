//! `LineMetrics` の CoreText 実装（x 座標は行レイアウト、書記素境界は CFString）。

use objc2_core_foundation::CFString;

use crate::long_line::CharWidths;
use crate::motion::LineMetrics;
use crate::text_layout::Shaper;
use crate::utf16::{byte_to_utf16, len_utf16, utf16_to_byte};

pub struct CoreTextMetrics<'a> {
    pub shaper: &'a mut Shaper,
}

impl LineMetrics for CoreTextMetrics<'_> {
    fn x_for_byte(&mut self, line: &str, byte: usize) -> f64 {
        self.shaper.layout(line).x_for_byte(byte)
    }

    fn byte_for_x(&mut self, line: &str, x: f64) -> usize {
        self.shaper.layout(line).byte_for_x(x)
    }

    fn next_grapheme(&self, s: &str, byte: usize) -> usize {
        let index = byte_to_utf16(s, byte);
        if index >= len_utf16(s) {
            return s.len();
        }
        let range = composed_range(s, index);
        utf16_to_byte(s, range.end).max(byte + 1).min(s.len())
    }

    fn char_widths(&self) -> CharWidths {
        self.shaper.char_widths()
    }

    fn prev_grapheme(&self, s: &str, byte: usize) -> usize {
        let index = byte_to_utf16(s, byte);
        if index == 0 {
            return 0;
        }
        utf16_to_byte(s, composed_range(s, index - 1).start)
    }
}

/// `index`（UTF-16）を含む書記素クラスタの範囲（UTF-16）。
fn composed_range(s: &str, index: usize) -> std::ops::Range<usize> {
    let string = CFString::from_str(s);
    // SAFETY: index は 0..文字列長 の範囲内（呼び出し側で確認済み）。
    let range = unsafe { string.range_of_composed_characters_at_index(index as isize) };
    let start = usize::try_from(range.location).unwrap_or(0);
    start..start + usize::try_from(range.length).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics_test(f: impl FnOnce(&mut CoreTextMetrics<'_>)) {
        let mut shaper = Shaper::new(&crate::text_layout::FontSpec::default());
        f(&mut CoreTextMetrics { shaper: &mut shaper });
    }

    #[test]
    fn grapheme_clusters_are_single_steps() {
        metrics_test(|m| {
            let family = "a👨‍👩‍👧b"; // ZWJ で結合した家族の絵文字
            let after_family = family.len() - 1;
            assert_eq!(m.next_grapheme(family, 1), after_family);
            assert_eq!(m.prev_grapheme(family, after_family), 1);
            let flag = "🇯🇵x";
            assert_eq!(m.next_grapheme(flag, 0), 8);
            let combining = "e\u{301}x";
            assert_eq!(m.next_grapheme(combining, 0), 3);
            assert_eq!(m.prev_grapheme(combining, 3), 0);
        });
    }
}
