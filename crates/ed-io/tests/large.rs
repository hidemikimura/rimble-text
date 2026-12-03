//! 大きなファイル: 集計の前に先頭を知らせること、進み具合、途中で UTF-8 でなくなるファイル。

use std::fs;
use std::path::PathBuf;

use ed_io::{OpenObserver, Preview, SessionDir, UTF_8, open_text_observed};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ed-io-large-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[derive(Default)]
struct Recorder {
    previews: Vec<Preview>,
    progress: Vec<(u64, u64)>,
}

impl OpenObserver for Recorder {
    fn preview(&mut self, preview: Preview) {
        self.previews.push(preview);
    }
    fn progress(&mut self, done: u64, total: u64) {
        self.progress.push((done, total));
    }
}

/// 17MB 以上（先頭を先に知らせる大きさ）の UTF-8。
fn large_content() -> Vec<u8> {
    "2026-12-04 ログの行です。status=200\n".repeat(17 * 1024 * 1024 / 40 + 1).into_bytes()
}

#[test]
fn large_files_send_a_preview_of_whole_lines_then_progress_up_to_the_end() {
    let dir = temp_dir("preview");
    let path = dir.join("big.log");
    let content = large_content();
    fs::write(&path, &content).unwrap();
    let mut recorder = Recorder::default();
    let session = SessionDir::at(dir.join("session"));
    let opened = open_text_observed(&path, &session.clone_path("p"), None, &mut recorder).unwrap();
    let text = opened.buffer.text();
    assert_eq!(text.len(), content.len());
    assert_eq!(text.line_count(), content.iter().filter(|&&b| b == b'\n').count() + 1);
    let [preview] = &recorder.previews[..] else { panic!("one preview") };
    let head = preview.text.slice_to_string(0..preview.text.len());
    assert!(head.ends_with('\n') && content.starts_with(head.as_bytes()), "the preview is whole lines of the start");
    assert_eq!(preview.encoding, UTF_8);
    let total = content.len() as u64;
    assert_eq!(recorder.progress.last(), Some(&(total, total)));
}

#[test]
fn a_broken_byte_after_the_detected_prefix_falls_back_to_lossy_utf8() {
    let dir = temp_dir("broken");
    let path = dir.join("broken.log");
    let mut content = large_content();
    let at = content.len() - 100;
    content[at] = 0xFF;
    fs::write(&path, &content).unwrap();
    let session = SessionDir::at(dir.join("session"));
    let opened = open_text_observed(&path, &session.clone_path("b"), None, &mut ()).unwrap();
    assert_eq!(opened.encoding, UTF_8, "mostly UTF-8 stays UTF-8");
    assert!(opened.lossy);
    let text = opened.buffer.text();
    assert!(text.slice_to_string(text.len() - 110..text.len()).contains('\u{FFFD}'));
}
