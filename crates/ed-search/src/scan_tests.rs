use std::sync::atomic::AtomicBool;

use ed_core::{AddBuffer, Text};
use proptest::prelude::*;
use regex::bytes::RegexBuilder;

use super::*;

const SMALL: Window = Window { size: 40, overlap: 16 };
const WHOLE: Window = Window { size: usize::MAX / 2, overlap: 0 };

fn text(s: &str) -> Text {
    Text::from_str(s, &mut AddBuffer::new())
}

fn regex(pattern: &str) -> Regex {
    RegexBuilder::new(pattern).multi_line(true).crlf(true).build().unwrap()
}

fn matches(text: &Text, range: Range<usize>, pattern: &str, window: Window) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let completed = scan(text, range, &regex(pattern), window, &AtomicBool::new(false), &mut |hit| {
        out.push(hit.range.clone());
        true
    });
    assert!(completed);
    out
}

#[test]
fn skips_empty_matches_and_keeps_going() {
    let t = text("ab\nb");
    assert_eq!(matches(&t, 0..t.len(), "a*", WHOLE), vec![0..1]);
    assert_eq!(matches(&t, 0..t.len(), "^", WHOLE), Vec::<Range<usize>>::new());
}

#[test]
fn line_anchors_see_the_character_before_the_window() {
    let t = text("xa\na");
    assert_eq!(matches(&t, 1..t.len(), "^a", WHOLE), vec![3..4]);
    assert_eq!(matches(&t, 1..t.len(), r"\ba", WHOLE), vec![3..4]);
}

#[test]
fn a_longer_alternative_past_the_window_end_is_not_cut_short() {
    let line = format!("{}abc", "x".repeat(SMALL.size - 2));
    let t = text(&line);
    assert_eq!(matches(&t, 0..t.len(), "abc|a", SMALL), vec![SMALL.size - 2..SMALL.size + 1]);
}

#[test]
fn a_cancelled_scan_reports_it() {
    let t = text("aaaa");
    let cancel = AtomicBool::new(true);
    assert!(!scan(&t, 0..4, &regex("a"), SMALL, &cancel, &mut |_| true));
}

#[test]
fn char_start_before_steps_over_a_multibyte_character() {
    let t = text("aあb");
    assert_eq!(char_start_before(&t, 4), 1);
    assert_eq!(char_start_before(&t, 1), 0);
    assert_eq!(char_start_before(&t, 0), 0);
}

/// 一致が `SMALL.overlap` より短いパターン。
const PATTERNS: &[&str] =
    &["a", "ab", "あ", "a\nb", "^a", "b$", "a{1,3}", r"\bab\b", "[^b]{1,5}", "a|ab|abc", "(?i)A", r"\r\n", "あ?b"];

proptest! {
    #[test]
    fn windowed_scan_matches_a_scan_of_the_whole_text(
        chars in proptest::collection::vec(prop_oneof![Just("a"), Just("b"), Just("\n"), Just("あ"), Just(" "), Just("\r\n")], 0..200),
        pattern in proptest::sample::select(PATTERNS),
        from in 0usize..400,
    ) {
        let s = chars.concat();
        let t = text(&s);
        let start = s.char_indices().map(|(i, _)| i).find(|&i| i >= from.min(s.len())).unwrap_or(s.len());
        prop_assert_eq!(matches(&t, start..t.len(), pattern, SMALL), matches(&t, start..t.len(), pattern, WHOLE));
    }
}
