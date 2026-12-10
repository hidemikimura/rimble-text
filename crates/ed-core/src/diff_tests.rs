use super::*;
use crate::piece::AddBuffer;
use proptest::prelude::*;

fn text(s: &str, add: &mut AddBuffer) -> Text {
    Text::from_str(s, add)
}

/// 参照実装: 文字列で先頭と末尾の共通部分を除く。
fn reference(old: &[u8], new: &[u8]) -> Option<TextChange> {
    if old == new {
        return None;
    }
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let limit = old.len().min(new.len()) - prefix;
    let suffix = old.iter().rev().zip(new.iter().rev()).take(limit).take_while(|(a, b)| a == b).count();
    Some(TextChange { start: prefix, old_end: old.len() - suffix, new_end: new.len() - suffix })
}

#[test]
fn returns_none_for_same_text() {
    let mut add = AddBuffer::new();
    let t = text("hello", &mut add);
    assert_eq!(changed_range(&t, &t.clone(), 0).unwrap(), None);
}

#[test]
fn finds_inserted_range() {
    let mut add = AddBuffer::new();
    let t = text("hello world", &mut add);
    let edited = t.insert(5, ",", &mut add);
    assert_eq!(changed_range(&t, &edited, 1024).unwrap(), Some(TextChange { start: 5, old_end: 5, new_end: 6 }));
}

#[test]
fn compares_bytes_when_sources_differ() {
    let mut add = AddBuffer::new();
    let a = text("abcXdef", &mut add);
    let mut other = AddBuffer::new();
    let b = text("abcYYdef", &mut other);
    assert_eq!(changed_range(&a, &b, usize::MAX).unwrap(), Some(TextChange { start: 3, old_end: 4, new_end: 5 }));
}

#[test]
fn gives_up_when_compare_limit_is_exceeded() {
    let mut add = AddBuffer::new();
    let a = text("abcXdef", &mut add);
    let mut other = AddBuffer::new();
    let b = text("abcYdef", &mut other);
    assert_eq!(changed_range(&a, &b, 2), Err(CompareLimitExceeded));
}

#[test]
fn skips_shared_original_pieces_without_comparing() {
    let source: std::sync::Arc<dyn crate::ByteSource> = std::sync::Arc::new(b"0123456789".repeat(100_000));
    let mut add = AddBuffer::new();
    let a = Text::from_source(source, 0..1_000_000);
    let b = a.insert(500_000, "x", &mut add);
    assert_eq!(
        changed_range(&a, &b, 64).unwrap(),
        Some(TextChange { start: 500_000, old_end: 500_000, new_end: 500_001 })
    );
}

#[test]
fn suffix_does_not_overlap_prefix() {
    let mut add = AddBuffer::new();
    let a = text("aaa", &mut add);
    let b = a.insert(1, "a", &mut add);
    let change = changed_range(&a, &b, 1024).unwrap().unwrap();
    assert_eq!(change.new_end - change.start, 1 + (change.old_end - change.start));
}

#[test]
fn map_offset_shifts_after_change() {
    let change = TextChange { start: 5, old_end: 7, new_end: 10 };
    assert_eq!(change.map_offset(3), 3);
    assert_eq!(change.map_offset(8), 11);
    assert_eq!(change.map_offset(6), 6);
}

fn edit_strategy() -> impl Strategy<Value = Vec<(usize, usize, String)>> {
    let piece = proptest::string::string_regex("[ab\n]{0,4}").unwrap();
    proptest::collection::vec((0usize..64, 0usize..4, piece), 1..8)
}

proptest! {
    #[test]
    fn matches_reference_after_random_edits(base in "[ab\n]{0,40}", edits in edit_strategy()) {
        let mut add = AddBuffer::new();
        let old = Text::from_str(&base, &mut add);
        let mut new = old.clone();
        for (at, len, insert) in edits {
            let start = at.min(new.len());
            let end = (start + len).min(new.len());
            new = new.replace(start..end, &insert, &mut add);
        }
        let old_bytes = old.slice_to_string(0..old.len()).into_bytes();
        let new_bytes = new.slice_to_string(0..new.len()).into_bytes();
        prop_assert_eq!(changed_range(&old, &new, usize::MAX).unwrap(), reference(&old_bytes, &new_bytes));
    }
}
