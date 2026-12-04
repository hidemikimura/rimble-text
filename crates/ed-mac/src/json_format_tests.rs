use ed_core::{AddBuffer, Selection, Selections, Text};
use ed_json::{ErrorKind, Indent, Style};

use super::*;

fn text(s: &str) -> (Text, u64) {
    let mut add = AddBuffer::new();
    let text = Text::from_str(s, &mut add);
    (text, add.total_len())
}

fn all(text: &Text) -> String {
    text.slice_to_string(0..text.len())
}

#[test]
fn jsonc_only_for_the_jsonc_extension_and_newline_follows_the_document() {
    let jsonc = options_for(Style::Pretty, Some(Path::new("/a/settings.JSONC")), LineEnding::CrLf, Indent::Tab);
    assert!(jsonc.jsonc);
    assert_eq!(jsonc.newline, "\r\n");
    assert!(!options_for(Style::Pretty, Some(Path::new("a.json")), LineEnding::Lf, Indent::Tab).jsonc);
    assert!(!options_for(Style::Pretty, None, LineEnding::Lf, Indent::Tab).jsonc);
}

#[test]
fn without_a_selection_the_whole_document_is_formatted() {
    assert_eq!(target_ranges(&Selections::caret(3), 10), vec![0..10]);
    let two = Selections::from_vec(vec![Selection::new(0, 2), Selection::caret(4), Selection::new(6, 9)], 0);
    assert_eq!(target_ranges(&two, 10), vec![0..2, 6..9]);
}

#[test]
fn formats_the_whole_document_into_one_segment() {
    let (t, base) = text("{\"a\":[1,2]}\n");
    let formatted = format_ranges(
        &t,
        std::slice::from_ref(&(0..t.len())),
        options_for(Style::Pretty, None, LineEnding::Lf, Indent::Tab),
        base,
    )
    .unwrap();
    assert_eq!(all(&formatted.text), "{\n\t\"a\": [\n\t\t1,\n\t\t2\n\t]\n}\n");
    assert_eq!(formatted.ranges, vec![0..formatted.text.len()]);
    assert_eq!(&*formatted.segment, all(&formatted.text).as_bytes());
}

#[test]
fn formats_each_selection_and_reports_where_they_moved() {
    let (t, base) = text("x {\"a\": 1} y [1, 2] z");
    let formatted =
        format_ranges(&t, &[2..10, 13..19], options_for(Style::Minify, None, LineEnding::Lf, Indent::Tab), base)
            .unwrap();
    assert_eq!(all(&formatted.text), "x {\"a\":1} y [1,2] z");
    assert_eq!(formatted.ranges, vec![2..9, 12..17]);
}

#[test]
fn an_error_points_into_the_document() {
    let (t, base) = text("ok [1,,2]");
    let error = format_ranges(
        &t,
        std::slice::from_ref(&(3..9)),
        options_for(Style::Pretty, None, LineEnding::Lf, Indent::Tab),
        base,
    )
    .unwrap_err();
    assert_eq!(error.offset, 6);
    assert_eq!(error.kind, ErrorKind::ExpectedValue);
}
