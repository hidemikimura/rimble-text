//! 構文の解析と色分けの時間（std のみ、`cargo bench -p ed-syntax`）。DESIGN.md 11章「シンタックスハイライト」。
//!
//! - 初回の解析: 10MB の Rust・JSON・Markdown。
//! - 差分の再解析: 文書の中ほどの文字列の中に1文字足した後と、行頭に1文字足して構文が崩れた後。
//!   目標: 1文字の入力から色の付いたフレームまで 16ms 以内（間に合わない間は前の色をずらして描く）。
//! - 色分け: 見えている範囲（上下1画面分を足して約 12KB）。

use std::hint::black_box;
use std::time::{Duration, Instant};

use ed_core::{AddBuffer, Text};
use ed_syntax::{Language, SyntaxDocument};

/// 文書の大きさ（MB）。`SYNTAX_BENCH_MB` で変えられる。
fn document_bytes() -> usize {
    std::env::var("SYNTAX_BENCH_MB").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(10) * 1024 * 1024
}
const VIEW_BYTES: usize = 12 * 1024;
const EDITS: usize = 20;

fn repeated(unit: &str) -> String {
    let size = document_bytes();
    let mut doc = String::with_capacity(size + unit.len());
    while doc.len() < size {
        doc.push_str(unit);
    }
    doc
}

fn rust() -> String {
    repeated(
        "/// 説明\n#[derive(Debug)]\npub struct Point { x: f64, y: f64 }\n\nfn area(p: &Point) -> f64 {\n    let s = \"吾輩は猫である\";\n    p.x * p.y + s.len() as f64 // 計算\n}\n\n",
    )
}

fn json() -> String {
    let mut doc = String::from("[\n");
    doc.push_str(&repeated(
        "\t{\"id\": 12345, \"name\": \"吾輩は猫である\", \"tags\": [\"a\", \"b\\n\"], \"price\": -1.25e3, \"ok\": true, \"n\": null},\n",
    ));
    doc.push_str("\t{}\n]\n");
    doc
}

fn markdown() -> String {
    repeated(
        "## 見出し\n\n段落の吾輩は猫である **強調** と `コード` と [リンク](https://example.com)。\n\n- 項目\n\n```rust\nfn f() {}\n```\n\n",
    )
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

fn bench(name: &str, language: Language, source: &str) {
    let mut add = AddBuffer::new();
    let mut text = Text::from_str(source, &mut add);
    let mut doc = SyntaxDocument::new(language).expect("grammar");

    let start = Instant::now();
    doc.update(&text, &mut || false);
    let initial = start.elapsed();

    let middle = text.line_start(text.line_count() / 2);
    let view = middle..(middle + VIEW_BYTES).min(text.len());
    // 文字列の中（構文は崩れない）。
    let in_string = middle + source[middle..].find("吾輩").expect("string");
    let mut reparse = Duration::ZERO;
    let mut highlight = Duration::ZERO;
    for i in 0..EDITS {
        text = text.insert(in_string + i, "x", &mut add);
        let start = Instant::now();
        doc.update(&text, &mut || false);
        reparse += start.elapsed();
        let start = Instant::now();
        black_box(doc.highlight(view.clone()));
        highlight += start.elapsed();
    }
    // 行頭（構文が崩れて、誤りからの立ち直りが要る）。
    text = text.insert(middle, "x", &mut add);
    let start = Instant::now();
    doc.update(&text, &mut || false);
    let broken = start.elapsed();
    let n = EDITS as u32;
    println!(
        "{name:<9} {:>4.0} MB  初回 {:>7.1} ms  再解析（文字列の中） {:>7.2} ms  再解析（構文が崩れる） {:>7.1} ms  色分け {:>5.2} ms",
        source.len() as f64 / 1024.0 / 1024.0,
        ms(initial),
        ms(reparse / n),
        ms(broken),
        ms(highlight / n),
    );
}

fn main() {
    bench("Rust", Language::Rust, &rust());
    bench("JSON", Language::Json, &json());
    bench("Markdown", Language::Markdown, &markdown());
}
