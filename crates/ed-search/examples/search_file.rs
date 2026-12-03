//! 大きなファイルの検索・すべて置換の時間とメモリを測る（M5 の確認用。エディタの計算用スレッドと同じ処理）。
//!
//! `cargo run --release -p ed-search --example search_file -- <ファイル> <検索文字列> [置換文字列]`
//! 先頭に `re:` を付けると正規表現。ファイルは `scripts/make-large-file.sh` で作れる。

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use ed_io::{SessionDir, open_text};
use ed_search::{Matcher, Query, find_all, replace_all};

/// エディタと同じ一致の上限（ed-mac の compute_worker::MATCH_LIMIT）。
const MATCH_LIMIT: usize = 1_000_000;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(path), Some(pattern)) = (args.first(), args.get(1)) else {
        eprintln!("usage: search_file <file> <pattern|re:pattern> [replacement]");
        std::process::exit(2);
    };
    let session = SessionDir::at(std::env::temp_dir().join(format!("rimble-search-{}", std::process::id())));
    let started = Instant::now();
    let opened = open_text(&PathBuf::from(path), &session.clone_path("search"), None).unwrap_or_else(|error| {
        eprintln!("open failed: {error}");
        std::process::exit(1);
    });
    let text = opened.buffer.text().clone();
    println!("open      {:>9.1} ms  {} bytes", ms(started), text.len());

    let (regex, pattern) = match pattern.strip_prefix("re:") {
        Some(rest) => (true, rest),
        None => (false, pattern.as_str()),
    };
    let query = Query { pattern: pattern.to_owned(), regex, case_sensitive: true, whole_word: false };
    let matcher = match Matcher::new(&query) {
        Ok(Some(matcher)) => matcher,
        Ok(None) => return,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    };
    let cancel = AtomicBool::new(false);
    let started = Instant::now();
    let found = find_all(&text, 0..text.len(), &matcher, MATCH_LIMIT, &cancel).unwrap_or_default();
    let truncated = if found.truncated { "（上限で打ち切り）" } else { "" };
    println!("find      {:>9.1} ms  {} matches{truncated}", ms(started), found.matches.len());
    println!("rss       {:>9.1} MB", rss_mb());

    if let Some(replacement) = args.get(2) {
        let started = Instant::now();
        let base = opened.buffer.next_add_offset();
        if let Some(replaced) = replace_all(&text, 0..text.len(), &matcher, replacement, base, &cancel) {
            println!(
                "replace   {:>9.1} ms  {} replaced, {} bytes added",
                ms(started),
                replaced.count,
                replaced.segment.len()
            );
        }
        println!("rss       {:>9.1} MB", rss_mb());
    }
    let _ = std::fs::remove_dir_all(session.root());
}

fn ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

/// 常駐メモリ。
fn rss_mb() -> f64 {
    let pid = std::process::id().to_string();
    let output = std::process::Command::new("ps").args(["-o", "rss=", "-p", &pid]).output();
    output.ok().and_then(|o| String::from_utf8(o.stdout).ok()).and_then(|s| s.trim().parse::<f64>().ok()).unwrap_or(0.0)
        / 1024.0
}
