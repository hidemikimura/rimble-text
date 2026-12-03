//! 100MB の JSON の整形・圧縮の時間（std のみ、`cargo bench -p ed-json`）。
//! 目標: 数秒以内（DESIGN.md 1章）。入力は 1MB ずつ区切って渡す（エディタのワーカーと同じ）。

use std::hint::black_box;
use std::time::Instant;

use ed_json::{Formatter, Options, Style};

const DOCUMENT_BYTES: usize = 100 * 1024 * 1024;
const CHUNK: usize = 1024 * 1024;

fn document() -> Vec<u8> {
    let item = r#"{"id":12345,"name":"吾輩は猫である","tags":["a","b\n\"c\""],"price":-1.25e3,"ok":true,"n":null},"#;
    let mut doc = Vec::with_capacity(DOCUMENT_BYTES + item.len());
    doc.push(b'[');
    while doc.len() < DOCUMENT_BYTES {
        doc.extend_from_slice(item.as_bytes());
    }
    doc.pop();
    doc.push(b']');
    doc
}

fn run(name: &str, input: &[u8], style: Style) -> usize {
    let start = Instant::now();
    let mut formatter = Formatter::new(Options::new(style));
    let mut out = Vec::with_capacity(input.len() * 2);
    for chunk in input.chunks(CHUNK) {
        formatter.feed(chunk, &mut out).expect("valid JSON");
    }
    formatter.finish(&mut out).expect("valid JSON");
    let elapsed = start.elapsed();
    let mb = input.len() as f64 / 1024.0 / 1024.0;
    println!(
        "{name:<8} {mb:>6.0} MB in {:>7.1} ms ({:.0} MB/s)",
        elapsed.as_secs_f64() * 1e3,
        mb / elapsed.as_secs_f64()
    );
    black_box(out.len())
}

fn main() {
    let input = document();
    let pretty_len = run("pretty", &input, Style::Pretty);
    let mut formatter = Formatter::new(Options::new(Style::Pretty));
    let mut pretty = Vec::with_capacity(pretty_len);
    formatter.feed(&input, &mut pretty).expect("valid JSON");
    formatter.finish(&mut pretty).expect("valid JSON");
    run("minify", &pretty, Style::Minify);
}
