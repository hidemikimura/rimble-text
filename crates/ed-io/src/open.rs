//! UTF-8 ファイルを開く。内容は読み込まず、APFS クローンを mmap してピースツリーから参照する。

use std::ffi::CString;
use std::fs::{self, File};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ed_core::{AddBuffer, Buffer, ByteSource, Text};
use memmap2::Mmap;

use crate::error::IoError;
use crate::session_file::Fingerprint;

pub(crate) const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";
/// クローンできないボリューム（exFAT・ネットワーク等）で、これ以下ならコピーを残す（超えたら元ファイルを直接参照）。
const COPY_FALLBACK_LIMIT: u64 = 64 * 1024 * 1024;

pub struct OpenedFile {
    pub path: PathBuf,
    pub buffer: Buffer,
    pub fingerprint: Option<Fingerprint>,
    /// 元ファイルの複製（APFS クローン、またはコピー）を `clone_to` に残した。
    /// 残せなかった時は、元ファイルを直接参照している（未保存の編集の復元は元ファイルが変わらない場合だけ）。
    pub cloned: bool,
}

pub(crate) struct MappedFile(Mmap);

impl ByteSource for MappedFile {
    fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// UTF-8 のファイルを開く。ワーカースレッドから呼ぶこと（全体の UTF-8 検証と集計で O(n)）。
///
/// `clone_to` に元ファイルの APFS クローンを作って、それを mmap する（セッション復元のため残す）。
pub fn open_utf8(path: &Path, clone_to: &Path) -> Result<OpenedFile, IoError> {
    let path = fs::canonicalize(path).map_err(|e| IoError::io(path, e))?;
    let meta = fs::metadata(&path).map_err(|e| IoError::io(&path, e))?;
    if meta.is_dir() {
        return Err(IoError::IsDirectory(path));
    }
    let fingerprint = Fingerprint::of(&path);
    let (source, cloned) = load_source(&path, meta.len(), clone_to)?;
    let bytes = source.bytes();
    if let Err(e) = std::str::from_utf8(bytes) {
        let _ = fs::remove_file(clone_to);
        return Err(IoError::NotUtf8 { path, byte_offset: e.valid_up_to() });
    }
    let has_bom = bytes.starts_with(UTF8_BOM);
    let text = Text::from_source(Arc::clone(&source), content_range(bytes, has_bom));
    let mut buffer = Buffer::new(text, AddBuffer::new());
    buffer.has_bom = has_bom;
    Ok(OpenedFile { path, buffer, fingerprint, cloned })
}

/// BOM を除いた本文の範囲。
pub(crate) fn content_range(bytes: &[u8], has_bom: bool) -> std::ops::Range<usize> {
    let start = if has_bom && bytes.starts_with(UTF8_BOM) { UTF8_BOM.len() } else { 0 };
    start..bytes.len()
}

/// 元ファイルの内容を参照するソースを作る。戻り値の bool は「`clone_to` に複製を残した」。
pub(crate) fn load_source(path: &Path, len: u64, clone_to: &Path) -> Result<(Arc<dyn ByteSource>, bool), IoError> {
    let _ = fs::remove_file(clone_to);
    if len == 0 {
        return Ok((Arc::new(Vec::new()), false));
    }
    if let Some(parent) = clone_to.parent() {
        let _ = fs::create_dir_all(parent);
    }
    // APFS ならクローン（容量を使わない）、それ以外のボリュームでも小さければコピーを残す。
    let copied = clonefile(path, clone_to).is_ok() || (len <= COPY_FALLBACK_LIMIT && fs::copy(path, clone_to).is_ok());
    if copied && let Ok(mapped) = map_file(clone_to) {
        return Ok((Arc::new(mapped), true));
    }
    let _ = fs::remove_file(clone_to);
    original_source(path, len).map(|source| (source, false))
}

/// 元ファイルを直接参照する（小さければ読み込み、大きければ mmap）。
pub(crate) fn original_source(path: &Path, len: u64) -> Result<Arc<dyn ByteSource>, IoError> {
    if len <= COPY_FALLBACK_LIMIT {
        let bytes = fs::read(path).map_err(|e| IoError::io(path, e))?;
        return Ok(Arc::new(bytes));
    }
    let file = File::open(path).map_err(|e| IoError::io(path, e))?;
    // SAFETY: 元ファイルを直接マップする。外部で切り詰められると SIGBUS になり得るが、
    // 複製を残せないボリュームの巨大ファイルに限った設計上の妥協（DESIGN.md 5章）。
    let map = unsafe { Mmap::map(&file) }.map_err(|e| IoError::io(path, e))?;
    Ok(Arc::new(MappedFile(map)))
}

/// セッションのクローン（このアプリだけが書き換える複製）を mmap する。
pub(crate) fn map_file(path: &Path) -> io::Result<MappedFile> {
    let file = File::open(path)?;
    if file.metadata()?.len() == 0 {
        return Err(io::Error::other("empty file cannot be mapped"));
    }
    // SAFETY: マップ対象はセッションディレクトリにある APFS クローン（コピーオンライト）か複製で、
    // 元ファイルが外部で書き換え・切り詰めされても内容は変わらない。
    unsafe { Mmap::map(&file) }.map(MappedFile)
}

fn clonefile(src: &Path, dst: &Path) -> io::Result<()> {
    let src = CString::new(src.as_os_str().as_bytes())?;
    let dst = CString::new(dst.as_os_str().as_bytes())?;
    // SAFETY: どちらも NUL 終端された有効なパス文字列。
    let rc = unsafe { libc::clonefile(src.as_ptr(), dst.as_ptr(), 0) };
    if rc == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}
