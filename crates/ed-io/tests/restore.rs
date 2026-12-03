//! 異常終了からの復元: 開く → 編集 → ジャーナルへ書き出す → （プロセスが落ちる）→ 復元。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use ed_core::{Buffer, EditKind, Selections};
use ed_io::{
    BufferRecord, LineEndingRecord, RestoreNotice, SessionDir, append_add, append_checkpoint, open_text, restore_buffer,
};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ed-io-restore-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn content(buffer: &Buffer) -> String {
    buffer.text().slice_to_string(0..buffer.text().len())
}

/// エディタが30秒ごとにする書き出しと同じことをする。
fn flush(session: &SessionDir, id: &str, buffer: &mut Buffer) {
    append_add(&session.add_path(id), &buffer.take_unflushed_add()).unwrap();
    append_checkpoint(&session.journal_path(id), &buffer.text().piece_refs()).unwrap();
}

fn type_text(buffer: &mut Buffer, at: usize, text: &str) {
    buffer.insert(&Selections::caret(at), text, EditKind::Other, Instant::now());
}

fn record(id: &str, path: Option<&Path>, buffer: &Buffer, fingerprint: Option<ed_io::Fingerprint>) -> BufferRecord {
    BufferRecord {
        id: id.into(),
        path: path.map(Path::to_path_buf),
        dirty: buffer.is_dirty(),
        has_bom: buffer.has_bom,
        line_ending: buffer.line_ending.into(),
        fingerprint,
        disk_fingerprint: fingerprint,
        encoding: None,
        lossy: false,
    }
}

#[test]
fn restores_unsaved_edits_of_a_file_even_if_it_changed_on_disk() {
    let dir = temp_dir("file");
    let session = SessionDir::at(dir.join("session"));
    session.create_dirs().unwrap();
    let path = dir.join("a.txt");
    fs::write(&path, "\u{FEFF}one\r\ntwo\r\n").unwrap();
    let mut opened = open_text(&path, &session.clone_path("a"), None).unwrap();
    type_text(&mut opened.buffer, 3, " 一");
    flush(&session, "a", &mut opened.buffer);
    type_text(&mut opened.buffer, 0, ">");
    flush(&session, "a", &mut opened.buffer);
    let rec = record("a", Some(&opened.path), &opened.buffer, opened.fingerprint);
    let expected = content(&opened.buffer);
    drop(opened); // 異常終了

    fs::write(&path, "rewritten by another app").unwrap();
    let restored = restore_buffer(&session, &rec).unwrap();
    assert_eq!(content(&restored.buffer), expected);
    assert!(restored.buffer.is_dirty());
    assert!(restored.buffer.has_bom);
    assert_eq!(rec.line_ending, LineEndingRecord::CrLf);
    assert_eq!(restored.notice, Some(RestoreNotice::ChangedOnDisk));

    // 復元後に続けて編集・書き出し・復元できる（追記ファイルの通し位置が続く）。
    let mut buffer = restored.buffer;
    type_text(&mut buffer, 0, "続き");
    flush(&session, "a", &mut buffer);
    let again = restore_buffer(&session, &BufferRecord { dirty: true, ..rec }).unwrap();
    assert_eq!(content(&again.buffer), format!("続き{expected}"));
}

#[test]
fn restores_untitled_tabs_and_reports_lost_edits() {
    let dir = temp_dir("untitled");
    let session = SessionDir::at(dir.join("session"));
    session.create_dirs().unwrap();
    let mut buffer = Buffer::empty();
    type_text(&mut buffer, 0, "メモ\n");
    flush(&session, "u", &mut buffer);
    let rec = record("u", None, &buffer, None);
    let restored = restore_buffer(&session, &rec).unwrap();
    assert_eq!(content(&restored.buffer), "メモ\n");
    assert!(restored.buffer.is_dirty());

    // 書き出す前に落ちた未保存タブは空で戻し、失われたことを知らせる。
    let never_flushed = BufferRecord { id: "v".into(), ..rec };
    let restored = restore_buffer(&session, &never_flushed).unwrap();
    assert_eq!(content(&restored.buffer), "");
    assert_eq!(restored.notice, Some(RestoreNotice::EditsLost));
}

#[test]
fn clean_tabs_reopen_from_disk_and_missing_clone_falls_back_to_unchanged_original() {
    let dir = temp_dir("clean");
    let session = SessionDir::at(dir.join("session"));
    session.create_dirs().unwrap();
    let path = dir.join("b.txt");
    fs::write(&path, "abc").unwrap();
    let mut opened = open_text(&path, &session.clone_path("b"), None).unwrap();
    let clean = record("b", Some(&opened.path), &opened.buffer, opened.fingerprint);
    type_text(&mut opened.buffer, 3, "d");
    flush(&session, "b", &mut opened.buffer);
    let dirty = record("b", Some(&opened.path), &opened.buffer, opened.fingerprint);

    fs::remove_file(session.clone_path("b")).unwrap(); // 容量の上限でクローンを手放した
    let restored = restore_buffer(&session, &dirty).unwrap();
    assert_eq!(content(&restored.buffer), "abcd");
    assert_eq!(restored.notice, None);

    fs::write(&path, "xyz!").unwrap();
    fs::remove_file(session.clone_path("b")).unwrap();
    let lost = restore_buffer(&session, &dirty).unwrap();
    assert_eq!((content(&lost.buffer).as_str(), lost.notice), ("xyz!", Some(RestoreNotice::EditsLost)));
    let reopened = restore_buffer(&session, &clean).unwrap();
    assert_eq!(content(&reopened.buffer), "xyz!");
    assert!(!reopened.buffer.is_dirty());
}

#[test]
fn saving_updates_the_disk_fingerprint_and_clean_reopen_starts_a_fresh_journal() {
    let dir = temp_dir("saved");
    let session = SessionDir::at(dir.join("session"));
    session.create_dirs().unwrap();
    let path = dir.join("c.txt");
    fs::write(&path, "one").unwrap();
    let mut opened = open_text(&path, &session.clone_path("c"), None).unwrap();
    type_text(&mut opened.buffer, 3, " two");
    flush(&session, "c", &mut opened.buffer);
    // このアプリで保存した後にさらに編集した。ピースは引き続きクローンを指す。
    ed_io::save_text(&path, opened.buffer.text(), utf8(false)).unwrap();
    type_text(&mut opened.buffer, 0, "0 ");
    flush(&session, "c", &mut opened.buffer);
    let rec = BufferRecord {
        disk_fingerprint: ed_io::Fingerprint::of(&path),
        ..record("c", Some(&opened.path), &opened.buffer, opened.fingerprint)
    };
    let restored = restore_buffer(&session, &rec).unwrap();
    assert_eq!((content(&restored.buffer).as_str(), restored.notice), ("0 one two", None));

    // 未編集として開き直すと古い追記ファイルは消え、その後の編集も正しく戻る。
    let reopened = restore_buffer(&session, &BufferRecord { dirty: false, ..rec.clone() }).unwrap();
    let mut buffer = reopened.buffer;
    type_text(&mut buffer, 0, "!");
    flush(&session, "c", &mut buffer);
    let again = restore_buffer(&session, &BufferRecord { dirty: true, ..rec }).unwrap();
    assert_eq!(content(&again.buffer), "!one two");
}

#[test]
fn deleted_file_reopens_empty_and_keeps_the_lost_edits_notice() {
    let dir = temp_dir("deleted");
    let session = SessionDir::at(dir.join("session"));
    session.create_dirs().unwrap();
    let path = dir.join("d.txt");
    fs::write(&path, "data").unwrap();
    let opened = open_text(&path, &session.clone_path("d"), None).unwrap();
    let rec = BufferRecord { dirty: true, ..record("d", Some(&opened.path), &opened.buffer, opened.fingerprint) };
    fs::remove_file(&path).unwrap();
    fs::remove_file(session.clone_path("d")).unwrap();
    let restored = restore_buffer(&session, &rec).unwrap();
    assert_eq!((content(&restored.buffer).as_str(), restored.notice), ("", Some(RestoreNotice::EditsLost)));
    assert_eq!(restored.path, Some(opened.path));
}

fn utf8(with_bom: bool) -> ed_io::SaveFormat {
    ed_io::SaveFormat { encoding: ed_io::encoding_for_name("UTF-8").unwrap(), with_bom, replace_unmappable: false }
}
