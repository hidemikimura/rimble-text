use ed_core::{AddBuffer, Text};

use std::sync::atomic::Ordering;

use super::*;

fn results(matches: Vec<Range<usize>>, truncated: bool) -> FindResults {
    let text = Text::from_str("0123456789abcdefghij", &mut AddBuffer::new());
    FindResults { text, matches, truncated }
}

#[test]
fn next_goes_past_the_selection_and_wraps_around() {
    let r = results(vec![2..4, 8..10, 15..16], false);
    assert_eq!(r.next(&(0..0), true), Some(2..4));
    assert_eq!(r.next(&(2..4), true), Some(8..10));
    assert_eq!(r.next(&(3..3), true), Some(8..10));
    assert_eq!(r.next(&(15..16), true), Some(2..4));
}

#[test]
fn previous_goes_before_the_selection_and_wraps_around() {
    let r = results(vec![2..4, 8..10, 15..16], false);
    assert_eq!(r.next(&(8..10), false), Some(2..4));
    assert_eq!(r.next(&(9..9), false), Some(2..4));
    assert_eq!(r.next(&(2..4), false), Some(15..16));
    assert_eq!(r.next(&(0..0), false), Some(15..16));
}

#[test]
fn no_matches_means_nothing_to_move_to() {
    let r = results(Vec::new(), false);
    assert_eq!(r.next(&(0..0), true), None);
    assert_eq!(r.next(&(0..0), false), None);
}

#[test]
fn visible_matches_are_those_touching_the_range() {
    let r = results(vec![0..2, 4..6, 9..12, 15..16], false);
    assert_eq!(r.overlapping(5..10), &[4..6, 9..12]);
    assert_eq!(r.overlapping(6..9), &[] as &[Range<usize>]);
    assert_eq!(r.overlapping(0..100).len(), 4);
}

#[test]
fn the_label_counts_matches_and_shows_the_current_one() {
    let r = results(vec![2..4, 8..10], false);
    assert_eq!(r.label(&(8..10)), "2 / 2 件");
    assert_eq!(r.label(&(0..0)), "2 件");
    assert_eq!(results(Vec::new(), false).label(&(0..0)), "見つかりません");
    assert_eq!(results(vec![1..2; 1], true).label(&(0..0)), "1 件以上");
}

#[test]
fn results_are_fresh_only_for_the_text_they_searched() {
    let r = results(Vec::new(), false);
    assert!(r.is_fresh(&r.text.clone()));
    assert!(!r.is_fresh(&Text::new()));
}

#[test]
fn a_short_single_line_selection_can_seed_the_query() {
    assert_eq!(seed_pattern("foo"), Some("foo"));
    assert_eq!(seed_pattern(""), None);
    assert_eq!(seed_pattern("a\nb"), None);
    assert_eq!(seed_pattern(&"x".repeat(MAX_SEED_BYTES + 1)), None);
}

fn query(pattern: &str) -> Query {
    Query { pattern: pattern.into(), ..Query::default() }
}

#[test]
fn a_new_query_compiles_and_reports_regex_errors() {
    let mut session = FindSession::default();
    assert!(session.set_query(query("a")));
    assert!(session.matcher().is_some());
    assert!(!session.set_query(query("a")));
    assert!(session.set_query(Query { regex: true, ..query("(") }));
    assert!(session.matcher().is_none());
    let text = Text::new();
    assert!(session.label(None, &text, &(0..0)).starts_with("正規表現が正しくありません"));
}

#[test]
fn the_same_text_is_not_searched_twice_and_stale_results_are_rejected() {
    let mut session = FindSession::default();
    session.set_query(query("a"));
    let text = Text::from_str("aa", &mut AddBuffer::new());
    let tab = TabId::for_tests(1);
    let first = session.begin_search(tab, &text).unwrap();
    assert!(session.begin_search(tab, &text).is_none());
    let edited = text.insert(0, "b", &mut AddBuffer::new());
    let second = session.begin_search(tab, &edited).unwrap();
    assert!(first.cancel.load(Ordering::Relaxed));
    assert!(!session.accepts(first.generation));
    assert!(session.accepts(second.generation));
}

#[test]
fn an_empty_pattern_searches_nothing_and_shows_no_label() {
    let mut session = FindSession::default();
    session.set_query(query(""));
    let text = Text::new();
    assert!(session.begin_search(TabId::for_tests(1), &text).is_none());
    assert_eq!(session.label(None, &text, &(0..0)), "");
}

#[test]
fn the_label_says_searching_until_fresh_results_arrive() {
    let mut session = FindSession::default();
    session.set_query(query("a"));
    let r = results(std::iter::once(1..2).collect(), false);
    assert_eq!(session.label(None, &r.text, &(0..0)), "検索中…");
    assert_eq!(session.label(Some(&r), &r.text, &(0..0)), "1 件");
    session.notice = Some("2 件を置換しました".into());
    assert_eq!(session.label(Some(&r), &r.text, &(0..0)), "2 件を置換しました");
}
