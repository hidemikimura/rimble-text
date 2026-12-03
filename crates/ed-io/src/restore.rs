//! セッションからのバッファ復元。
//!
//! 未保存の編集がなければ元ファイルを開き直す。あれば、クローン（なければ変わっていない元ファイル）と
//! 追記ファイルとジャーナルの最新レコードからピースツリーを組み直す。

use std::path::PathBuf;
use std::sync::Arc;

use ed_core::{AddBuffer, Buffer, ByteSource, Text};

use crate::encoding::{Encoding, encoding_for_name};
use crate::error::IoError;
use crate::journal::{read_add, read_latest};
use crate::open::{content_range, index_text, load_decoded, map_file, open_text};
use crate::session_dir::SessionDir;
use crate::session_file::{BufferRecord, Fingerprint};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestoreNotice {
    /// 未保存の編集は戻したが、ディスク上のファイルがその後変更されている。
    ChangedOnDisk,
    /// 未保存の編集を戻せなかった（最後の書き出し前に終了した、または元ファイルが変わりクローンもない）。
    EditsLost,
}

pub struct RestoredBuffer {
    pub buffer: Buffer,
    pub path: Option<PathBuf>,
    /// ピースが参照している元ファイル。
    pub fingerprint: Option<Fingerprint>,
    /// ディスク上のファイルを最後に確認した時。
    pub disk_fingerprint: Option<Fingerprint>,
    pub cloned: bool,
    pub encoding: &'static Encoding,
    pub lossy: bool,
    pub notice: Option<RestoreNotice>,
}

/// 記録した文字コード（なければ `None` で判定し直す）。
fn recorded_encoding(record: &BufferRecord) -> Option<&'static Encoding> {
    record.encoding.as_deref().and_then(encoding_for_name)
}

/// ワーカースレッドから呼ぶこと。
pub fn restore_buffer(dir: &SessionDir, record: &BufferRecord) -> Result<RestoredBuffer, IoError> {
    if record.dirty
        && let Some(restored) = restore_edits(dir, record)?
    {
        return Ok(restored);
    }
    let notice = record.dirty.then_some(RestoreNotice::EditsLost);
    reopen(dir, record, notice)
}

/// 元ファイルを開き直す（無題なら空）。追記バッファは0から始め直すので、古い追記ファイルとジャーナルは消す。
fn reopen(dir: &SessionDir, record: &BufferRecord, notice: Option<RestoreNotice>) -> Result<RestoredBuffer, IoError> {
    for path in [dir.add_path(&record.id), dir.journal_path(&record.id)] {
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(IoError::io(path, e)),
            _ => {}
        }
    }
    let empty = |path: Option<PathBuf>| RestoredBuffer {
        buffer: Buffer::empty(),
        path,
        fingerprint: None,
        disk_fingerprint: None,
        cloned: false,
        encoding: recorded_encoding(record).unwrap_or(encoding_rs::UTF_8),
        lossy: false,
        notice,
    };
    let Some(path) = &record.path else { return Ok(empty(None)) };
    let opened = match open_text(path, &dir.clone_path(&record.id), recorded_encoding(record)) {
        Ok(opened) => opened,
        // 消された（または外部ボリュームが外れた）ファイルは、新規ファイルとして空で開く。通知は残す。
        Err(IoError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(empty(Some(path.clone())));
        }
        Err(error) => return Err(error),
    };
    Ok(RestoredBuffer {
        buffer: opened.buffer,
        path: Some(opened.path),
        fingerprint: opened.fingerprint,
        disk_fingerprint: opened.fingerprint,
        cloned: opened.cloned,
        encoding: opened.encoding,
        lossy: opened.lossy,
        notice,
    })
}

/// ジャーナルから未保存の編集を戻す。戻せなければ `None`。
fn restore_edits(dir: &SessionDir, record: &BufferRecord) -> Result<Option<RestoredBuffer>, IoError> {
    let clone_path = dir.clone_path(&record.id);
    let current = record.path.as_deref().and_then(Fingerprint::of);
    let (original, cloned): (Option<Arc<dyn ByteSource>>, bool) = match map_file(&clone_path) {
        Ok(mapped) => (Some(Arc::new(mapped)), true),
        Err(_) => match (&record.path, current) {
            // 元ファイルが開いた時のままなら、それを使ってクローンを作り直す（UTF-8 以外は同じ文字コードで変換し直す）。
            (Some(path), Some(now)) if Some(now) == record.fingerprint => {
                let encoding = recorded_encoding(record).or(Some(encoding_rs::UTF_8));
                let decoded = load_decoded(path, now.len, &clone_path, encoding, &mut ())?;
                (Some(decoded.source), decoded.cloned)
            }
            _ => (None, false),
        },
    };
    let add_path = dir.add_path(&record.id);
    let added = read_add(&add_path).map_err(|e| IoError::io(&add_path, e))?;
    let journal_path = dir.journal_path(&record.id);
    let Some(refs) = read_latest(&journal_path).map_err(|e| IoError::io(&journal_path, e))? else { return Ok(None) };
    // 保存済みの内容（未編集かの判定用）。クローンは mmap で読まず、pread で並列に集計する。
    // 編集後の内容はそのピースを使い回して組む（元ファイルを読み通さない）。
    let saved = match &original {
        Some(source) if cloned => {
            let range = content_range(source.bytes(), record.has_bom);
            Some(index_text(source, &clone_path, range)?)
        }
        Some(source) => Some(Text::from_source(Arc::clone(source), content_range(source.bytes(), record.has_bom))),
        None => None,
    };
    let text = match &saved {
        Some(saved) => Text::from_piece_refs_indexed(&refs, saved, Arc::clone(&added)),
        None => Text::from_piece_refs(&refs, None, Arc::clone(&added)),
    };
    let Some(text) = text else { return Ok(None) };
    let saved = saved.unwrap_or_default();
    let mut buffer = Buffer::restored(text, AddBuffer::restored(added.len() as u64), saved);
    buffer.has_bom = record.has_bom;
    buffer.line_ending = record.line_ending.into();
    let disk = record.disk_fingerprint.or(record.fingerprint);
    let changed = record.path.is_some() && current != disk;
    Ok(Some(RestoredBuffer {
        buffer,
        path: record.path.clone(),
        fingerprint: record.fingerprint,
        disk_fingerprint: disk,
        cloned,
        encoding: recorded_encoding(record).unwrap_or(encoding_rs::UTF_8),
        lossy: record.lossy,
        notice: changed.then_some(RestoreNotice::ChangedOnDisk),
    }))
}
