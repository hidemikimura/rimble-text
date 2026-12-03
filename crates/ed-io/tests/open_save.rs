use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use ed_core::{EditKind, LineEnding, Selections};
use ed_io::{IoError, SessionDir, open_utf8, save_utf8};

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
    let session = SessionDir::at(dir.join("session"));
    let path = dir.join("a.txt");
    fs::write(&path, "line1\r\nline2\r\n日本語").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();

    let mut opened = open_utf8(&path, &session.clone_path("a")).unwrap();
    assert_eq!(opened.buffer.line_ending, LineEnding::CrLf);
    assert_eq!(opened.buffer.text().line_count(), 3);
    assert!(opened.cloned);
    assert!(session.clone_path("a").exists(), "clone is kept for session restore");

    let now = std::time::Instant::now();
    opened.buffer.insert(&Selections::caret(0), "X", EditKind::Other, now);
    // 編集中に元ファイルが外部で書き換えられても、開いた内容は変わらない（クローンを参照）。
    fs::write(&path, "changed outside").unwrap();
    assert_eq!(content(opened.buffer.text()), "Xline1\r\nline2\r\n日本語");

    save_utf8(&path, opened.buffer.text(), false).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "Xline1\r\nline2\r\n日本語");
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o640);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2, "no temp files left (a.txt + session)");
}

#[test]
fn keeps_bom_and_handles_empty_files() {
    let dir = temp_dir("bom");
    let session = SessionDir::at(dir.join("session"));
    let bom = dir.join("bom.txt");
    fs::write(&bom, b"\xEF\xBB\xBFabc").unwrap();
    let opened = open_utf8(&bom, &session.clone_path("bom")).unwrap();
    assert!(opened.buffer.has_bom);
    assert_eq!(content(opened.buffer.text()), "abc");
    save_utf8(&bom, opened.buffer.text(), true).unwrap();
    assert_eq!(fs::read(&bom).unwrap(), b"\xEF\xBB\xBFabc");

    let empty = dir.join("empty.txt");
    fs::write(&empty, b"").unwrap();
    assert_eq!(open_utf8(&empty, &session.clone_path("empty")).unwrap().buffer.text().len(), 0);
}

#[test]
fn rejects_invalid_utf8_and_directories() {
    let dir = temp_dir("invalid");
    let session = SessionDir::at(dir.join("session"));
    let sjis = dir.join("sjis.txt");
    fs::write(&sjis, b"ab\x82\xa0").unwrap();
    assert!(matches!(open_utf8(&sjis, &session.clone_path("sjis")), Err(IoError::NotUtf8 { byte_offset: 2, .. })));
    assert!(matches!(open_utf8(&dir, &session.clone_path("dir")), Err(IoError::IsDirectory(_))));
    assert!(!session.clone_path("sjis").exists(), "clone of a rejected file is removed");
}
