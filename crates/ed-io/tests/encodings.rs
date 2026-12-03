//! 文字コード: 判定して開き、同じ文字コードで保存するとバイト単位で一致すること（M3 の完了条件）。

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use ed_core::{Buffer, EditKind, Selections};
use ed_io::{
    BufferRecord, Encoding, IoError, SaveFormat, SessionDir, append_add, append_checkpoint, encoding_for_name,
    open_text, restore_buffer, save_text,
};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ed-io-enc-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn enc(name: &str) -> &'static Encoding {
    encoding_for_name(name).unwrap()
}

fn content(buffer: &Buffer) -> String {
    buffer.text().slice_to_string(0..buffer.text().len())
}

const JAPANESE: &str = "日本語のテキストです。\r\n半角ｶﾀｶﾅ、全角英数ＡＢＣ、記号〒※①。\r\n二行目もあります。\r\n";
/// ISO-2022-JP は半角カタカナを表せない（encoding_rs は全角にして書く）ので、それを除いた文。
const JAPANESE_JIS: &str = "日本語のテキストです。\r\n全角英数ＡＢＣ、記号〒※①。\r\n二行目もあります。\r\n";

/// 開いて判定された文字コード・BOM のまま保存し直すと、元のバイト列と一致する。
fn assert_round_trip(name: &str, original: &[u8], expected: &'static Encoding, forced: Option<&'static Encoding>) {
    let text = if expected == enc("ISO-2022-JP") { JAPANESE_JIS } else { JAPANESE };
    let dir = temp_dir(name);
    let session = SessionDir::at(dir.join("session"));
    let path = dir.join("file.txt");
    fs::write(&path, original).unwrap();
    let opened = open_text(&path, &session.clone_path("x"), forced).unwrap();
    assert_eq!(opened.encoding, expected, "{name}: detected encoding");
    assert!(!opened.lossy, "{name}: no malformed bytes");
    assert_eq!(content(&opened.buffer), text, "{name}: decoded content");
    let format = SaveFormat { encoding: opened.encoding, with_bom: opened.buffer.has_bom, replace_unmappable: false };
    let saved = dir.join("saved.txt");
    save_text(&saved, opened.buffer.text(), format).unwrap();
    assert_eq!(fs::read(&saved).unwrap(), original, "{name}: bytes after round trip");
}

#[test]
fn shift_jis_euc_jp_and_iso_2022_jp_round_trip_byte_for_byte() {
    for name in ["Shift_JIS", "EUC-JP", "ISO-2022-JP"] {
        let text = if name == "ISO-2022-JP" { JAPANESE_JIS } else { JAPANESE };
        let bytes = enc(name).encode(text).0.into_owned();
        assert_round_trip(name, &bytes, enc(name), None);
    }
}

#[test]
fn utf16_with_and_without_bom_round_trip_byte_for_byte() {
    let le: Vec<u8> = JAPANESE.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let be: Vec<u8> = JAPANESE.encode_utf16().flat_map(u16::to_be_bytes).collect();
    assert_round_trip("utf16le-bom", &[&[0xFF, 0xFE][..], &le].concat(), enc("UTF-16LE"), None);
    assert_round_trip("utf16be-bom", &[&[0xFE, 0xFF][..], &be].concat(), enc("UTF-16BE"), None);
    // BOM のない UTF-16 は判定できないので、文字コードを指定して開く。
    assert_round_trip("utf16le-forced", &le, enc("UTF-16LE"), Some(enc("UTF-16LE")));
}

#[test]
fn forcing_the_wrong_encoding_marks_the_buffer_lossy() {
    let dir = temp_dir("lossy");
    let session = SessionDir::at(dir.join("session"));
    let path = dir.join("sjis.txt");
    fs::write(&path, enc("Shift_JIS").encode(JAPANESE).0).unwrap();
    let opened = open_text(&path, &session.clone_path("l"), Some(enc("UTF-8"))).unwrap();
    assert!(opened.lossy);
    assert!(content(&opened.buffer).starts_with('\u{FFFD}'));
    let reopened = open_text(&path, &session.clone_path("l"), None).unwrap();
    assert_eq!((content(&reopened.buffer).as_str(), reopened.lossy), (JAPANESE, false));
}

#[test]
fn unmappable_characters_stop_the_save_or_are_replaced() {
    let dir = temp_dir("unmappable");
    let session = SessionDir::at(dir.join("session"));
    let path = dir.join("a.txt");
    fs::write(&path, "abc😀").unwrap();
    let opened = open_text(&path, &session.clone_path("u"), None).unwrap();
    let mut format = SaveFormat { encoding: enc("Shift_JIS"), with_bom: false, replace_unmappable: false };
    let error = save_text(&path, opened.buffer.text(), format).unwrap_err();
    assert!(matches!(error, IoError::Unmappable { offset: 3, ch: '😀', .. }), "{error}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "abc😀", "the file is left untouched");
    format.replace_unmappable = true;
    save_text(&path, opened.buffer.text(), format).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"abc?");
}

#[test]
fn unsaved_edits_of_a_converted_file_restore_even_without_the_converted_copy() {
    let dir = temp_dir("restore");
    let session = SessionDir::at(dir.join("session"));
    session.create_dirs().unwrap();
    let path = dir.join("euc.txt");
    fs::write(&path, enc("EUC-JP").encode("一行目\n二行目\n").0).unwrap();
    let mut opened = open_text(&path, &session.clone_path("r"), None).unwrap();
    let at = "一行目\n".len();
    opened.buffer.insert(&Selections::caret(at), "追加", EditKind::Other, Instant::now());
    append_add(&session.add_path("r"), &opened.buffer.take_unflushed_add()).unwrap();
    append_checkpoint(&session.journal_path("r"), &opened.buffer.text().piece_refs()).unwrap();
    let record = BufferRecord {
        id: "r".into(),
        path: Some(opened.path.clone()),
        dirty: true,
        has_bom: false,
        line_ending: opened.buffer.line_ending.into(),
        fingerprint: opened.fingerprint,
        disk_fingerprint: opened.fingerprint,
        encoding: Some(opened.encoding.name().into()),
        lossy: false,
    };
    // 変換結果（クローンの場所）が消えても、元ファイルが同じなら変換し直して戻せる。
    fs::remove_file(session.clone_path("r")).unwrap();
    let restored = restore_buffer(&session, &record).unwrap();
    assert_eq!(content(&restored.buffer), "一行目\n追加二行目\n");
    assert_eq!(restored.encoding, enc("EUC-JP"));
    assert!(restored.buffer.is_dirty());
}
