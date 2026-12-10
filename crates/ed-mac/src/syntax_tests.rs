// 範囲の列を1要素で書くのは意図どおり（色分けの範囲は複数ありうる）。
#![allow(clippy::single_range_in_vec_init)]

use super::*;
use ed_core::AddBuffer;
use ed_syntax::Language;

fn text(s: &str) -> (Text, AddBuffer) {
    let mut add = AddBuffer::new();
    (Text::from_str(s, &mut add), add)
}

fn style(n: u16) -> Style {
    Style(n)
}

fn highlights(t: &Text, spans: &[(Range<usize>, u16)]) -> Highlights {
    Highlights {
        text: t.clone(),
        ranges: vec![0..t.len()],
        spans: spans.iter().map(|(r, s)| Span { range: r.clone(), style: style(*s) }).collect(),
    }
}

#[test]
fn style_at_finds_the_span() {
    let (t, _) = text("let s = \"ab\";");
    let h = highlights(&t, &[(0..3, 1), (8..12, 2)]);
    assert_eq!(h.style_at(0), style(1));
    assert_eq!(h.style_at(3), Style::NONE);
    assert_eq!(h.style_at(9), style(2));
    assert_eq!(h.style_at(12), Style::NONE);
}

#[test]
fn shifting_moves_later_spans_and_extends_the_typed_word() {
    let (t, mut add) = text("let s = 1;");
    let h = highlights(&t, &[(0..3, 1), (8..9, 2)]);
    let edited = t.insert(3, "x", &mut add);
    let shifted = h.shifted_to(&edited).unwrap();
    assert_eq!(shifted.style_at(3), style(1), "打った文字は直前の語の色を続ける");
    assert_eq!(shifted.style_at(9), style(2));
    assert!(!shifted.covers(&edited, &[3..edited.len()]), "変わった所から後ろは頼み直す");
    assert!(shifted.covers(&edited, &[0..3]));
}

#[test]
fn shifting_drops_spans_inside_deleted_text() {
    let (t, _) = text("ab cd ef");
    let h = highlights(&t, &[(3..5, 1), (6..8, 2)]);
    let edited = t.delete(2..5);
    let shifted = h.shifted_to(&edited).unwrap();
    assert_eq!(shifted.spans.len(), 1);
    assert_eq!(shifted.style_at(3), style(2));
    assert!(!shifted.covers(&edited, &[2..edited.len()]), "消しただけでも頼み直す");
}

#[test]
fn edits_before_the_highlighted_range_invalidate_it() {
    let (t, mut add) = text(&"x\n".repeat(100));
    let mut h = highlights(&t, &[(150..151, 1)]);
    h.ranges = vec![100..200];
    let edited = t.insert(10, "/*", &mut add);
    let shifted = h.shifted_to(&edited).unwrap();
    assert!(!shifted.covers(&edited, &[150..160]));
    assert_eq!(shifted.style_at(152), style(1), "届くまではずらした色を使う");
}

#[test]
fn changing_the_language_drops_the_colors() {
    let (t, _) = text("a");
    let mut view = SyntaxView::default();
    view.set_language(Language::JavaScript);
    view.receive(highlights(&t, &[(0..1, 1)]), &t);
    view.set_language(Language::JavaScript);
    assert!(view.highlights.is_some());
    view.set_language(Language::TypeScript);
    assert!(view.highlights.is_none());
}

#[test]
fn an_older_result_does_not_cancel_a_pending_request() {
    let (t, _) = text(&"line\n".repeat(100));
    let mut view = SyntaxView::default();
    let first = Wanted { core: vec![0..10], request: vec![0..20] };
    let second = Wanted { core: vec![300..310], request: vec![280..400] };
    assert!(view.needs_request(&t, &first).is_some());
    assert!(view.needs_request(&t, &second).is_some());
    let mut old = highlights(&t, &[]);
    old.ranges = vec![0..20];
    view.receive(old, &t);
    assert_eq!(view.needs_request(&t, &second), None, "頼んだ範囲はまだ届いていない");
}

#[test]
fn shifting_gives_up_when_the_whole_text_was_replaced() {
    let big = "x".repeat(200_000);
    let (t, _) = text(&big);
    let (other, _) = text(&format!("{big}y"));
    assert!(highlights(&t, &[(0..1, 1)]).shifted_to(&other).is_none());
}

#[test]
fn wanted_ranges_cover_the_screen_and_one_page_around() {
    let (t, _) = text(&"line\n".repeat(100));
    let wanted = wanted_ranges(&t, 10..20, 10, |line| Some(t.line_range(line)));
    assert_eq!(wanted.core, vec![t.line_start(10)..t.line_range(19).end]);
    assert_eq!(wanted.request, vec![t.line_start(0)..t.line_range(29).end]);
}

#[test]
fn wanted_ranges_stay_near_visible_chunks_of_long_lines() {
    let (t, _) = text(&format!("{}\nshort\n", "a".repeat(1_000_000)));
    let chunk = 500_000..504_096;
    let wanted = wanted_ranges(&t, 0..2, 30, |line| Some(if line == 0 { chunk.clone() } else { t.line_range(1) }));
    assert_eq!(wanted.core.len(), 2);
    assert!(wanted.request.iter().map(|r| r.len()).sum::<usize>() < MAX_REQUEST_BYTES);
    assert!(wanted.request[0].start < chunk.start && wanted.request[0].end > chunk.end);
}

#[test]
fn requests_are_not_repeated_while_pending() {
    let (t, mut add) = text("fn a() {}\n");
    let wanted = Wanted { core: vec![0..5], request: vec![0..t.len()] };
    let mut view = SyntaxView::default();
    assert_eq!(view.needs_request(&t, &wanted), Some(vec![0..t.len()]));
    assert_eq!(view.needs_request(&t, &wanted), None);
    let edited = t.insert(0, "x", &mut add);
    assert!(view.needs_request(&edited, &wanted).is_some(), "内容が変われば頼み直す");
}

#[test]
fn received_old_results_are_shifted_to_the_current_text() {
    let (t, mut add) = text("let a;");
    let edited = t.insert(0, "  ", &mut add);
    let mut view = SyntaxView::default();
    view.receive(highlights(&t, &[(0..3, 1)]), &edited);
    let h = view.highlights.as_ref().unwrap();
    assert!(h.text.ptr_eq(&edited));
    assert_eq!(h.style_at(2), style(1));
}
