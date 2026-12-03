//! 100MB の文書での検索・すべて置換の時間（std のみ、`cargo bench -p ed-search`）。
//! 目標: 10GB でも UI を止めない（ワーカーで実行）。ここでは処理速度（MB/s）を見る。

use std::hint::black_box;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use ed_core::{AddBuffer, Text};
use ed_search::{Matcher, Query, find_all, replace_all};

const DOCUMENT_BYTES: usize = 100 * 1024 * 1024;
const LIMIT: usize = 1_000_000;

fn document() -> Text {
    let line = "2026-12-04 12:34:56 INFO 吾輩は猫である。名前はまだ無い。 request_id=abcdef status=200\n";
    let mut doc = String::with_capacity(DOCUMENT_BYTES + line.len());
    while doc.len() < DOCUMENT_BYTES {
        doc.push_str(line);
    }
    doc.push_str("needle ERROR at the end\n");
    Text::from_str(&doc, &mut AddBuffer::new())
}

fn timed<T>(name: &str, bytes: usize, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = f();
    let elapsed = start.elapsed();
    let mb = bytes as f64 / 1024.0 / 1024.0;
    println!("{name:<24} {:>7.1} ms ({:.0} MB/s)", elapsed.as_secs_f64() * 1e3, mb / elapsed.as_secs_f64());
    out
}

fn find(text: &Text, name: &str, query: Query) {
    let matcher = Matcher::new(&query).expect("valid").expect("not empty");
    let found = timed(name, text.len(), || find_all(text, 0..text.len(), &matcher, LIMIT, &AtomicBool::new(false)));
    println!(
        "  {} matches{}",
        found.as_ref().map_or(0, |f| f.matches.len()),
        if found.is_some_and(|f| f.truncated) { " (truncated)" } else { "" }
    );
}

fn main() {
    let text = document();
    let q =
        |pattern: &str, regex: bool| Query { pattern: pattern.into(), regex, case_sensitive: true, whole_word: false };
    find(&text, "literal, 1 match", q("needle", false));
    find(&text, "literal, many", q("status=200", false));
    find(&text, "case-insensitive", Query { case_sensitive: false, ..q("ERROR", false) });
    find(&text, "regex", q(r"status=\d{3}$", true));
    find(&text, "whole word", Query { whole_word: true, ..q("INFO", false) });
    let matcher = Matcher::new(&q("INFO", false)).expect("valid").expect("not empty");
    let replaced = timed("replace all (1.1M)", text.len(), || {
        replace_all(&text, 0..text.len(), &matcher, "WARN", 0, &AtomicBool::new(false))
    });
    println!("  {} replaced", black_box(replaced.map_or(0, |r| r.count)));
}
