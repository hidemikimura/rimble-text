//! 編集操作の遅延ベンチマーク（std のみ、`cargo bench -p ed-core`）。
//!
//! 100MB の元ファイル（mmap 相当）に対して、ランダム位置への1文字挿入・削除と
//! 行番号の問い合わせを繰り返し、1操作あたりの中央値と p99 を出す。
//! 目標: 文書サイズによらず1操作が数十 µs 以内（1フレーム 8ms に対して十分小さい）。

use std::hint::black_box;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ed_core::{AddBuffer, Text};

const DOCUMENT_BYTES: usize = 100 * 1024 * 1024;
const OPERATIONS: usize = 20_000;

/// 再現性のある疑似乱数（線形合同法）。
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % bound.max(1)
    }
}

fn document() -> Text {
    let line = "The quick brown fox jumps over the lazy dog. 吾輩は猫である。\n";
    let source = line.repeat(DOCUMENT_BYTES / line.len()).into_bytes();
    let len = source.len();
    Text::from_source(Arc::new(source), 0..len)
}

fn report(name: &str, mut samples: Vec<Duration>) {
    samples.sort();
    let median = samples[samples.len() / 2];
    let p99 = samples[samples.len() * 99 / 100];
    println!("{name:<28} median {:>8.2} µs   p99 {:>8.2} µs", micros(median), micros(p99));
}

fn micros(d: Duration) -> f64 {
    d.as_secs_f64() * 1e6
}

fn time(mut op: impl FnMut()) -> Duration {
    let start = Instant::now();
    op();
    start.elapsed()
}

fn main() {
    let start = Instant::now();
    let mut text = document();
    println!("build {} MB document: {:.1} ms", DOCUMENT_BYTES >> 20, start.elapsed().as_secs_f64() * 1e3);

    let mut add = AddBuffer::new();
    let mut rng = Lcg(42);
    let mut inserts = Vec::with_capacity(OPERATIONS);
    let mut deletes = Vec::with_capacity(OPERATIONS);
    let mut lookups = Vec::with_capacity(OPERATIONS);
    for _ in 0..OPERATIONS {
        let at = text.clamp_offset(rng.next(text.len()));
        inserts.push(time(|| text = text.insert(at, "x", &mut add)));
        let at = text.clamp_offset(rng.next(text.len()));
        let end = text.next_char_offset(at);
        deletes.push(time(|| text = text.delete(at..end)));
        let offset = rng.next(text.len());
        lookups.push(time(|| {
            let line = text.line_of_offset(offset);
            black_box(text.line_start(line));
            black_box(text.offset_to_utf16(offset));
        }));
    }
    report("insert 1 char", inserts);
    report("delete 1 char", deletes);
    report("line/utf16 lookup", lookups);
    println!("tree depth after edits: {}", text.depth());
}
