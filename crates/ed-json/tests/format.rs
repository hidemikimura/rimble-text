//! 整形・圧縮の振る舞い。意味の同一性は serde_json で読み直して確かめる（本体は serde_json を使わない）。

use ed_json::{ErrorKind, Formatter, Indent, Options, Style, format};
use proptest::prelude::*;

fn pretty(input: &str) -> Result<String, ed_json::JsonError> {
    format(input.as_bytes(), Options::new(Style::Pretty)).map(|out| String::from_utf8(out).unwrap())
}

fn minify(input: &str) -> Result<String, ed_json::JsonError> {
    format(input.as_bytes(), Options::new(Style::Minify)).map(|out| String::from_utf8(out).unwrap())
}

fn jsonc(style: Style, input: &str) -> Result<String, ed_json::JsonError> {
    let options = Options { jsonc: true, ..Options::new(style) };
    format(input.as_bytes(), options).map(|out| String::from_utf8(out).unwrap())
}

#[test]
fn pretty_indents_with_tabs_and_keeps_original_tokens() {
    let input = r#"{"b":[1,2.50,{"x":null}],"a":{},"c":[],"n":-1.0e+10,"s":"\u00e9\n"}"#;
    let expected = "{\n\t\"b\": [\n\t\t1,\n\t\t2.50,\n\t\t{\n\t\t\t\"x\": null\n\t\t}\n\t],\n\t\"a\": {},\n\t\"c\": [],\n\t\"n\": -1.0e+10,\n\t\"s\": \"\\u00e9\\n\"\n}";
    assert_eq!(pretty(input).unwrap(), expected, "key order, number and string spelling are kept");
}

#[test]
fn minify_removes_all_whitespace_outside_strings() {
    let input = "{\n  \"a b\" : [ 1 , true , false ] ,\r\n  \"c\":\"x  y\"\n}";
    assert_eq!(minify(input).unwrap(), r#"{"a b":[1,true,false],"c":"x  y"}"#);
}

#[test]
fn a_trailing_newline_is_kept_and_the_newline_style_is_configurable() {
    assert_eq!(minify("[1]\n").unwrap(), "[1]\n");
    let options = Options { newline: "\r\n", ..Options::new(Style::Pretty) };
    let out = format(b"[1,2]\r\n", options).unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), "[\r\n\t1,\r\n\t2\r\n]\r\n");
}

#[test]
fn errors_report_the_byte_offset_and_kind() {
    let cases = [
        ("{\"a\" 1}", 5, ErrorKind::Expected(b':')),
        ("[1,]", 3, ErrorKind::TrailingComma),
        ("[1 2]", 3, ErrorKind::Expected(b',')),
        ("[\"a\nb\"]", 3, ErrorKind::InvalidString),
        ("[01]", 2, ErrorKind::InvalidNumber),
        ("[tru]", 4, ErrorKind::InvalidLiteral),
        ("{\"a\":1", 6, ErrorKind::UnexpectedEnd),
        ("[1]]", 3, ErrorKind::TrailingData),
        ("  ", 2, ErrorKind::UnexpectedEnd),
        ("[1] // c", 4, ErrorKind::Unexpected(b'/')),
        ("[1}", 2, ErrorKind::Expected(b']')),
        ("[\"\\x\"]", 3, ErrorKind::InvalidString),
    ];
    for (input, offset, kind) in cases {
        let error = pretty(input).unwrap_err();
        assert_eq!((error.offset, error.kind), (offset, kind), "input {input:?}");
    }
}

#[test]
fn jsonc_keeps_comments_when_pretty_and_drops_them_and_trailing_commas() {
    let input = "// head\n{\n  \"a\": 1, // one\n  /* two */ \"b\": [2,],\n}\n";
    let expected = "// head\n{\n\t\"a\": 1, // one\n\t/* two */\n\t\"b\": [\n\t\t2\n\t]\n}\n";
    assert_eq!(jsonc(Style::Pretty, input).unwrap(), expected);
    assert_eq!(jsonc(Style::Minify, input).unwrap(), "{\"a\":1,\"b\":[2]}\n");
    assert_eq!(jsonc(Style::Pretty, "{\"a\": // c\n 1}").unwrap(), "{\n\t\"a\": // c\n\t1\n}");
}

fn json_value() -> impl Strategy<Value = serde_json::Value> {
    use serde_json::Value;
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::from),
        (-1.0e6f64..1.0e6).prop_map(Value::from),
        "[a-zあ\"\\\\\\n\\t😀 ]{0,8}".prop_map(Value::from),
    ];
    leaf.prop_recursive(4, 40, 6, |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 0..6).prop_map(serde_json::Value::Array),
            proptest::collection::vec(("[a-z\"]{0,4}", inner), 0..6)
                .prop_map(|entries| serde_json::Value::Object(entries.into_iter().collect())),
        ]
    })
}

fn format_in_chunks(input: &[u8], options: Options, cuts: &[usize]) -> Vec<u8> {
    let mut formatter = Formatter::new(options);
    let mut out = Vec::new();
    let mut start = 0;
    for &cut in cuts {
        let end = (start + cut).min(input.len());
        formatter.feed(&input[start..end], &mut out).unwrap();
        start = end;
    }
    formatter.feed(&input[start..], &mut out).unwrap();
    formatter.finish(&mut out).unwrap();
    out
}

trait OutOfRange {
    fn is_ok_or_out_of_range(&self) -> bool;
}

impl<T> OutOfRange for Result<&T, &serde_json::Error> {
    fn is_ok_or_out_of_range(&self) -> bool {
        self.as_ref().map_or_else(|e| e.to_string().contains("out of range"), |_| true)
    }
}

proptest! {
    /// 整形・圧縮しても意味は変わらず、2回目は同じ結果になり、入力の区切り方にもよらない。
    #[test]
    fn formatting_keeps_meaning_is_idempotent_and_ignores_chunking(
        value in json_value(),
        cuts in proptest::collection::vec(0usize..7, 0..40),
    ) {
        let compact = serde_json::to_string(&value).unwrap();
        let spaced = serde_json::to_string_pretty(&value).unwrap();
        let p = pretty(&spaced).unwrap();
        let m = minify(&p).unwrap();
        // serde_json の浮動小数点の読み取りは往復で最後の桁がずれることがあるので、元の文字列も同じ読み方で比べる。
        let reread = |s: &str| serde_json::from_str::<serde_json::Value>(s).unwrap();
        prop_assert_eq!(reread(&p), reread(&spaced));
        prop_assert_eq!(&m, &compact, "minify gives serde_json's compact form");
        prop_assert_eq!(pretty(&p).unwrap(), p.clone());
        prop_assert_eq!(pretty(&compact).unwrap(), p.clone());
        let chunked = format_in_chunks(spaced.as_bytes(), Options::new(Style::Pretty), &cuts);
        prop_assert_eq!(String::from_utf8(chunked).unwrap(), p);
    }

    /// どんなバイト列でも panic せず、成功するならその出力は JSON として読める。
    #[test]
    fn arbitrary_input_never_panics(input in "[\\[\\]{}\":,0-9.eE+\\-tfrunals \\n/*]{0,40}") {
        if let Ok(out) = pretty(&input) {
            // serde_json は範囲外の数（1e999 など）を読めないが、JSON の文法としては正しい。
            let reread = serde_json::from_str::<serde_json::Value>(&out);
            prop_assert!(reread.as_ref().is_ok_or_out_of_range(), "{out:?}: {reread:?}");
        }
    }
}

#[test]
fn indent_can_be_spaces() {
    let options = Options { indent: Indent::Spaces(2), ..Options::new(Style::Pretty) };
    let out = format(br#"{"a":[1]}"#, options).unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), "{\n  \"a\": [\n    1\n  ]\n}");
}
