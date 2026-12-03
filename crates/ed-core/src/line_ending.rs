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

/// 全ての改行（LF・CRLF・CR）を `ending` に揃えた内容。O(n) なのでワーカーで呼ぶ。
pub fn convert_line_endings(text: &Text, ending: LineEnding) -> Vec<u8> {
    let target = ending.as_str().as_bytes();
    let mut out = Vec::with_capacity(text.len() + text.line_count() * target.len());
    // チャンクの境界で CR と LF が分かれていても1つの改行として扱う。
    let mut after_cr = false;
    text.read_chunks(0..text.len(), &mut |chunk| {
        for &byte in chunk {
            match byte {
                b'\n' if after_cr => after_cr = false,
                b'\r' | b'\n' => {
                    out.extend_from_slice(target);
                    after_cr = byte == b'\r';
                }
                _ => {
                    out.push(byte);
                    after_cr = false;
                }
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::piece::AddBuffer;
    use proptest::prelude::*;

    proptest! {
        /// 変換結果は文字列上の置換と一致し、行数は変わらない。
        #[test]
        fn conversion_matches_string_model(s in "[ab\r\n]{0,80}", which in 0usize..3) {
            let ending = [LineEnding::Lf, LineEnding::CrLf, LineEnding::Cr][which];
            let mut add = AddBuffer::new();
            // 小さなピースに分けて、改行がピースの境界をまたぐ場合も試す。
            let mut text = Text::new();
            for ch in s.chars() {
                text = text.insert(text.len(), &ch.to_string(), &mut add);
            }
            let expected = s.replace("\r\n", "\n").replace('\r', "\n").replace('\n', ending.as_str());
            let converted = convert_line_endings(&text, ending);
            prop_assert_eq!(String::from_utf8(converted.clone()).unwrap(), expected);
            let rebuilt = Text::from_added(std::sync::Arc::from(converted), 0);
            prop_assert_eq!(rebuilt.line_count(), text.line_count());
        }
    }

    #[test]
    fn detects_first_line_ending() {
        let detect = |s: &str| LineEnding::detect(&Text::from_str(s, &mut AddBuffer::new()));
        assert_eq!(detect("a\r\nb\n"), LineEnding::CrLf);
        assert_eq!(detect("a\rb"), LineEnding::Cr);
        assert_eq!(detect("a\nb\r\n"), LineEnding::Lf);
        assert_eq!(detect("abc"), LineEnding::Lf);
    }
}
