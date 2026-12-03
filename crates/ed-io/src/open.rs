//! UTF-8 ファイルを開く。内容は読み込まず、APFS クローンを mmap してピースツリーから参照する。

use std::ffi::CString;
use std::fs::{self, File};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use ed_core::{AddBuffer, Buffer, ByteSource, Text};
use memmap2::Mmap;

use crate::cache::CacheDir;
use crate::error::IoError;

const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";
/// クローンできないボリューム（exFAT・ネットワーク等）で、これ以下ならメモリへ読み込む。
const COPY_FALLBACK_LIMIT: u64 = 64 * 1024 * 1024;

pub struct OpenedFile {
    pub path: PathBuf,
    pub buffer: Buffer,
    pub modified: Option<SystemTime>,
    /// クローンを使えず、元ファイルを直接 mmap している（外部で書き換えられると危険）。
    pub mapped_original: bool,
}

struct MappedFile(Mmap);

impl ByteSource for MappedFile {
    fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// UTF-8 のファイルを開く。ワーカースレッドから呼ぶこと（全体の UTF-8 検証と集計で O(n)）。
pub fn open_utf8(path: &Path, cache: &CacheDir) -> Result<OpenedFile, IoError> {
    let path = fs::canonicalize(path).map_err(|e| IoError::io(path, e))?;
    let meta = fs::metadata(&path).map_err(|e| IoError::io(&path, e))?;
    if meta.is_dir() {
        return Err(IoError::IsDirectory(path));
    }
    let (source, mapped_original) = load_source(&path, meta.len(), cache)?;
    let bytes = source.bytes();
    if let Err(e) = std::str::from_utf8(bytes) {
        return Err(IoError::NotUtf8 { path, byte_offset: e.valid_up_to() });
    }
    let has_bom = bytes.starts_with(UTF8_BOM);
    let start = if has_bom { UTF8_BOM.len() } else { 0 };
    let len = bytes.len();
    let text = Text::from_source(source, start..len);
    let mut buffer = Buffer::new(text, AddBuffer::new());
    buffer.has_bom = has_bom;
    Ok(OpenedFile { path, buffer, modified: meta.modified().ok(), mapped_original })
}

/// 元ファイルの内容を参照するソースを作る。戻り値の bool は「元ファイルを直接 mmap した」。
fn load_source(path: &Path, len: u64, cache: &CacheDir) -> Result<(Arc<dyn ByteSource>, bool), IoError> {
    if len == 0 {
        return Ok((Arc::new(Vec::new()), false));
    }
    match clone_and_map(path, cache) {
        Ok(mapped) => Ok((Arc::new(mapped), false)),
        Err(_) if len <= COPY_FALLBACK_LIMIT => {
            let bytes = fs::read(path).map_err(|e| IoError::io(path, e))?;
            Ok((Arc::new(bytes), false))
        }
        Err(_) => {
            let file = File::open(path).map_err(|e| IoError::io(path, e))?;
            // SAFETY: 元ファイルを直接マップする。外部で切り詰められると SIGBUS になり得るが、
            // クローンできないボリュームの巨大ファイルに限った設計上の妥協（DESIGN.md 5章）。
            let map = unsafe { Mmap::map(&file) }.map_err(|e| IoError::io(path, e))?;
            Ok((Arc::new(MappedFile(map)), true))
        }
    }
}

/// `clonefile(2)` でキャッシュへクローンし、クローン側を mmap する。
///
/// マップ後にクローンのディレクトリエントリは消す（マップが inode を保持する）。
/// M2 のセッション復元ではクローンを残す形に変える。
fn clone_and_map(path: &Path, cache: &CacheDir) -> io::Result<MappedFile> {
    let clone_path = cache.new_clone_path()?;
    clonefile(path, &clone_path)?;
    let result = File::open(&clone_path).and_then(|file| {
        // SAFETY: マップ対象はこのプロセスだけが知る APFS クローン（コピーオンライト）なので、
        // 元ファイルが外部で書き換え・切り詰めされても内容は変わらない。
        unsafe { Mmap::map(&file) }
    });
    let _ = fs::remove_file(&clone_path);
    result.map(MappedFile)
}

fn clonefile(src: &Path, dst: &Path) -> io::Result<()> {
    let src = CString::new(src.as_os_str().as_bytes())?;
    let dst = CString::new(dst.as_os_str().as_bytes())?;
    // SAFETY: どちらも NUL 終端された有効なパス文字列。
    let rc = unsafe { libc::clonefile(src.as_ptr(), dst.as_ptr(), 0) };
    if rc == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}
