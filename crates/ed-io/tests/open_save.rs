use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use ed_core::{EditKind, LineEnding, Selections};
use ed_io::{CacheDir, IoError, open_utf8, save_utf8};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ed-io-test-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn content(text: &ed_core::Text) -> String {
    text.slice_to_string(0..text.len())
}

#[test]
fn opens_edits_and_saves_round_trip() {
    let dir = temp_dir("roundtrip");
    let cache = CacheDir::at(dir.join("cache"));
    let path = dir.join("a.txt");
    fs::write(&path, "line1\r\nline2\r\n日本語").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();

    let mut opened = open_utf8(&path, &cache).unwrap();
    assert_eq!(opened.buffer.line_ending, LineEnding::CrLf);
    assert_eq!(opened.buffer.text().line_count(), 3);
    assert!(!opened.mapped_original);

    let now = std::time::Instant::now();
    opened.buffer.insert(&Selections::caret(0), "X", EditKind::Other, now);
    // 編集中に元ファイルが外部で書き換えられても、開いた内容は変わらない（クローンを参照）。
    fs::write(&path, "changed outside").unwrap();
    assert_eq!(content(opened.buffer.text()), "Xline1\r\nline2\r\n日本語");

    save_utf8(&path, opened.buffer.text(), false).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "Xline1\r\nline2\r\n日本語");
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o640);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2, "no temp files left (a.txt + cache)");
}

#[test]
fn keeps_bom_and_handles_empty_files() {
    let dir = temp_dir("bom");
    let cache = CacheDir::at(dir.join("cache"));
    let bom = dir.join("bom.txt");
    fs::write(&bom, b"\xEF\xBB\xBFabc").unwrap();
    let opened = open_utf8(&bom, &cache).unwrap();
    assert!(opened.buffer.has_bom);
    assert_eq!(content(opened.buffer.text()), "abc");
    save_utf8(&bom, opened.buffer.text(), true).unwrap();
    assert_eq!(fs::read(&bom).unwrap(), b"\xEF\xBB\xBFabc");

    let empty = dir.join("empty.txt");
    fs::write(&empty, b"").unwrap();
    assert_eq!(open_utf8(&empty, &cache).unwrap().buffer.text().len(), 0);
}

#[test]
fn rejects_invalid_utf8_and_directories() {
    let dir = temp_dir("invalid");
    let cache = CacheDir::at(dir.join("cache"));
    let sjis = dir.join("sjis.txt");
    fs::write(&sjis, b"ab\x82\xa0").unwrap();
    assert!(matches!(open_utf8(&sjis, &cache), Err(IoError::NotUtf8 { byte_offset: 2, .. })));
    assert!(matches!(open_utf8(&dir, &cache), Err(IoError::IsDirectory(_))));
}

#[test]
fn removes_clones_left_by_other_processes() {
    let dir = temp_dir("stale");
    let cache = CacheDir::at(dir.join("cache"));
    fs::create_dir_all(cache.clones_dir()).unwrap();
    fs::write(cache.clones_dir().join("1-0"), b"x").unwrap();
    assert_eq!(cache.remove_stale_clones().unwrap(), 1);
}
