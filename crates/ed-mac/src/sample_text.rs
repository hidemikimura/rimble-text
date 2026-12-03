//! M0 の描画検証用の固定テキスト（ASCII・日本語・絵文字を含む数百行）。

/// 生成する行数。
pub const SAMPLE_LINE_COUNT: usize = 600;

const PATTERNS: &[&str] = &[
    "fn main() { println!(\"Hello, world!\"); } // ASCII",
    "日本語の表示確認：吾輩は猫である。名前はまだ無い。",
    "絵文字: 😀 🎉 👍🏽 👨‍👩‍👧‍👦 🇯🇵 ❤️",
    "Mixed: Rustで書いたエディタ 🦀 + CoreText シェイピング",
    "    let width = glyphs.iter().map(|g| g.advance).sum::<f32>();",
    "半角ｶﾀｶﾅ・全角ＡＢＣ・記号「」『』【】〜…",
    "Ligatures? != => -> <= >= === ;; ::",
    "",
    "The quick brown fox jumps over the lazy dog. 0123456789",
    "漢字かな交じり文の行。改行コードはLFで保持する。",
];

pub fn sample_lines() -> Vec<String> {
    (0..SAMPLE_LINE_COUNT)
        .map(|i| {
            let pattern = PATTERNS[i % PATTERNS.len()];
            format!("{:>4}  {pattern}", i + 1)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_ascii_japanese_and_emoji() {
        let lines = sample_lines();
        assert_eq!(lines.len(), SAMPLE_LINE_COUNT);
        let all = lines.concat();
        assert!(all.contains("Hello"));
        assert!(all.contains("日本語"));
        assert!(all.contains('😀'));
    }
}
