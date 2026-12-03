//! 単語境界（Option+矢印・Option+Delete 用）。行の文字列上で判定する。
//!
//! 文字種が変わる所を境界とする。日本語はひらがな・カタカナ・漢字を別の文字種として扱い、
//! 「日本語を入力」なら「日本語|を|入力」で止まる。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CharClass {
    Space,
    Word,
    Hiragana,
    Katakana,
    Han,
    Punct,
}

fn class_of(c: char) -> CharClass {
    match c {
        _ if c.is_whitespace() => CharClass::Space,
        '\u{3040}'..='\u{309F}' => CharClass::Hiragana,
        '\u{30A0}'..='\u{30FF}' | '\u{FF66}'..='\u{FF9F}' => CharClass::Katakana,
        '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' => CharClass::Han,
        _ if c.is_alphanumeric() || c == '_' => CharClass::Word,
        _ => CharClass::Punct,
    }
}

/// `byte` より後ろの次の単語末尾（空白を飛ばしてから同じ文字種の連続を進む）。
pub fn next_word_end(line: &str, byte: usize) -> usize {
    let mut chars = line[byte..].char_indices().peekable();
    while chars.next_if(|(_, c)| class_of(*c) == CharClass::Space).is_some() {}
    let Some(&(_, first)) = chars.peek() else { return line.len() };
    let class = class_of(first);
    while chars.next_if(|(_, c)| class_of(*c) == class).is_some() {}
    chars.peek().map_or(line.len(), |(i, _)| byte + i)
}

/// `byte` より前の単語の先頭。
pub fn prev_word_start(line: &str, byte: usize) -> usize {
    let mut chars = line[..byte].char_indices().rev().peekable();
    while chars.next_if(|(_, c)| class_of(*c) == CharClass::Space).is_some() {}
    let Some(&(_, first)) = chars.peek() else { return 0 };
    let class = class_of(first);
    let mut start = byte;
    while let Some((i, _)) = chars.next_if(|(_, c)| class_of(*c) == class) {
        start = i;
    }
    start
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_over_ascii_words_and_punctuation() {
        let s = "let foo_bar = 1;";
        assert_eq!(next_word_end(s, 0), 3);
        assert_eq!(next_word_end(s, 3), 11);
        assert_eq!(next_word_end(s, 11), 13);
        assert_eq!(prev_word_start(s, 11), 4);
        assert_eq!(prev_word_start(s, 4), 0);
        assert_eq!(next_word_end(s, s.len()), s.len());
        assert_eq!(prev_word_start(s, 0), 0);
    }

    #[test]
    fn stops_between_japanese_script_changes() {
        let s = "日本語を入力";
        assert_eq!(next_word_end(s, 0), "日本語".len());
        assert_eq!(next_word_end(s, "日本語".len()), "日本語を".len());
        assert_eq!(prev_word_start(s, s.len()), "日本語を".len());
    }
}
