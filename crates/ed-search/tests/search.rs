use std::sync::atomic::AtomicBool;

use ed_core::{AddBuffer, Text};
use ed_search::{Matcher, Query, expand_one, find_all, find_first, replace_all};

fn text(s: &str) -> Text {
    Text::from_str(s, &mut AddBuffer::new())
}

fn query(pattern: &str) -> Query {
    Query { pattern: pattern.into(), case_sensitive: true, ..Query::default() }
}

fn matcher(q: &Query) -> Matcher {
    Matcher::new(q).unwrap().unwrap()
}

fn find(s: &str, q: &Query) -> Vec<std::ops::Range<usize>> {
    let t = text(s);
    find_all(&t, 0..t.len(), &matcher(q), usize::MAX, &AtomicBool::new(false)).unwrap().matches
}

#[test]
fn literal_search_escapes_regex_syntax() {
    assert_eq!(find("a.b axb a.b", &query("a.b")), vec![0..3, 8..11]);
}

#[test]
fn case_toggle_controls_case_folding() {
    let q = Query { case_sensitive: false, ..query("abc") };
    assert_eq!(find("ABC abc", &q), vec![0..3, 4..7]);
    assert_eq!(find("ABC abc", &query("abc")), vec![4..7]);
}

#[test]
fn whole_word_needs_word_boundaries_on_both_sides() {
    let q = Query { whole_word: true, ..query("cat") };
    assert_eq!(find("cat concat cats cat", &q), vec![0..3, 16..19]);
}

#[test]
fn regex_mode_uses_the_pattern_and_reports_bad_ones() {
    let q = Query { regex: true, ..query(r"\d+") };
    assert_eq!(find("a1 b22", &q), vec![1..2, 4..6]);
    let bad = Query { regex: true, ..query("(") };
    assert!(Matcher::new(&bad).is_err());
}

#[test]
fn an_empty_pattern_searches_nothing() {
    assert!(Matcher::new(&query("")).unwrap().is_none());
}

#[test]
fn the_limit_truncates_and_says_so() {
    let t = text("aaaa");
    let found = find_all(&t, 0..4, &matcher(&query("a")), 2, &AtomicBool::new(false)).unwrap();
    assert_eq!(found.matches, vec![0..1, 1..2]);
    assert!(found.truncated);
    let exact = find_all(&t, 0..4, &matcher(&query("a")), 4, &AtomicBool::new(false)).unwrap();
    assert!(!exact.truncated);
}

#[test]
fn searching_a_range_only_finds_matches_inside_it() {
    let t = text("ab ab ab");
    let found = find_all(&t, 2..6, &matcher(&query("ab")), usize::MAX, &AtomicBool::new(false)).unwrap();
    assert_eq!(found.matches, vec![3..5]);
}

#[test]
fn replace_all_builds_the_new_text_with_one_segment() {
    let mut add = AddBuffer::new();
    let t = Text::from_str("x=1, y=22", &mut add);
    let q = Query { regex: true, ..query(r"(\w)=(\d+)") };
    let base = add.total_len();
    let replaced = replace_all(&t, 0..t.len(), &matcher(&q), "$2:$1", base, &AtomicBool::new(false)).unwrap();
    assert_eq!(replaced.count, 2);
    assert_eq!(replaced.text.slice_to_string(0..replaced.text.len()), "1:x, 22:y");
    assert_eq!(&*replaced.segment, b"1:x22:y");
}

#[test]
fn literal_mode_does_not_expand_dollar_signs() {
    let t = text("a b");
    let replaced = replace_all(&t, 0..3, &matcher(&query("a")), "$0", 0, &AtomicBool::new(false)).unwrap();
    assert_eq!(replaced.text.slice_to_string(0..replaced.text.len()), "$0 b");
}

#[test]
fn replace_all_without_matches_keeps_the_text() {
    let t = text("abc");
    let replaced = replace_all(&t, 0..3, &matcher(&query("z")), "y", 0, &AtomicBool::new(false)).unwrap();
    assert_eq!(replaced.count, 0);
    assert!(replaced.segment.is_empty());
    assert_eq!(replaced.text.slice_to_string(0..3), "abc");
}

#[test]
fn a_cancelled_replace_returns_nothing() {
    let t = text("abc");
    assert!(replace_all(&t, 0..3, &matcher(&query("a")), "y", 0, &AtomicBool::new(true)).is_none());
}

#[test]
fn expand_one_expands_groups_and_rejects_stale_matches() {
    let t = text("key=value");
    let q = Query { regex: true, ..query(r"(\w+)=(\w+)") };
    let m = matcher(&q);
    assert_eq!(expand_one(&t, 0..9, &m, "$2=$1").as_deref(), Some(&b"value=key"[..]));
    assert_eq!(expand_one(&t, 0..5, &m, "$1"), None);
    assert_eq!(expand_one(&t, 0..1, &matcher(&query("k")), "$1").as_deref(), Some(&b"$1"[..]));
}

#[test]
fn replacements_may_be_longer_than_the_matches() {
    let t = text("aa");
    let replaced = replace_all(&t, 0..2, &matcher(&query("a")), "bb", 0, &AtomicBool::new(false)).unwrap();
    assert_eq!(replaced.text.slice_to_string(0..4), "bbbb");
}

#[test]
fn find_first_skips_rejected_matches() {
    let t = text("ab ab ab");
    let m = matcher(&query("ab"));
    let cancel = AtomicBool::new(false);
    assert_eq!(find_first(&t, 0..8, &m, &cancel, &mut |r| r.start > 0), Some(Some(3..5)));
    assert_eq!(find_first(&t, 4..8, &m, &cancel, &mut |_| true), Some(Some(6..8)));
    assert_eq!(find_first(&t, 0..8, &m, &cancel, &mut |_| false), Some(None));
    assert_eq!(find_first(&t, 0..8, &m, &AtomicBool::new(true), &mut |_| true), None);
}
