//! 大容量ファイルの開く・編集・保存の時間とメモリを測る（M4 の完了条件の確認用）。
//!
//! `cargo run --release -p ed-io --example large_file -- <ファイル> [保存先]`
//! 保存先を省くと保存は測らない。ファイルは `scripts/make-large-file.sh` で作れる。

use std::path::PathBuf;
use std::time::Instant;

use ed_core::{EditKind, Selections};
use ed_io::{OpenObserver, Preview, SaveFormat, SessionDir, open_text_observed, save_text};

fn main() {
    let mut args = std::env::args().skip(1).map(PathBuf::from);
    let Some(path) = args.next() else {
        eprintln!("usage: large_file <file> [save-to]");
        std::process::exit(2);
    };
    let save_to = args.next();
    let session = SessionDir::at(std::env::temp_dir().join(format!("rimble-large-{}", std::process::id())));
    let started = Instant::now();
    let mut observer = Timing { started, preview: None };
    let mut opened = match open_text_observed(&path, &session.clone_path("large"), None, &mut observer) {
        Ok(opened) => opened,
        Err(error) => {
            eprintln!("open failed: {error}");
            std::process::exit(1);
        }
    };
    let text = opened.buffer.text().clone();
    println!(
        "open      {:>9.1} ms  {} bytes, {} lines, {}",
        ms(started),
        text.len(),
        text.line_count(),
        opened.encoding.name()
    );
    if let Some(preview) = observer.preview {
        println!("preview   {preview:>9.1} ms  (先頭を表示できるまで)");
    }
    println!("rss       {:>9.1} MB", rss_mb());

    let middle = text.line_start(text.line_count() / 2);
    let started = Instant::now();
    opened.buffer.insert(&Selections::caret(middle), "挿入した行\n", EditKind::Other, Instant::now());
    println!("insert    {:>9.3} ms  at line {}", ms(started), text.line_count() / 2 + 1);

    if let Some(target) = save_to {
        let format =
            SaveFormat { encoding: opened.encoding, with_bom: opened.buffer.has_bom, replace_unmappable: false };
        let started = Instant::now();
        if let Err(error) = save_text(&target, opened.buffer.text(), format) {
            eprintln!("save failed: {error}");
        }
        println!("save      {:>9.1} ms", ms(started));
        println!("rss       {:>9.1} MB", rss_mb());
    }
    let _ = std::fs::remove_dir_all(session.root());
}

struct Timing {
    started: Instant,
    preview: Option<f64>,
}

impl OpenObserver for Timing {
    fn preview(&mut self, _preview: Preview) {
        self.preview = Some(ms(self.started));
    }
}

fn ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

/// 常駐メモリ（mmap したファイルのうち触ったページを含む）。
fn rss_mb() -> f64 {
    let pid = std::process::id().to_string();
    let output = std::process::Command::new("ps").args(["-o", "rss=", "-p", &pid]).output();
    output.ok().and_then(|o| String::from_utf8(o.stdout).ok()).and_then(|s| s.trim().parse::<f64>().ok()).unwrap_or(0.0)
        / 1024.0
}
