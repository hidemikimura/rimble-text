//! ファイルを開く。内容は読み込まず、APFS クローンを mmap してピースツリーから参照する。
//! UTF-8 以外は、クローンの場所へ UTF-8 に変換したファイルを書いて、それを mmap する（DESIGN.md 7章）。

use std::ffi::CString;
use std::fs::{self, File};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ed_core::{AddBuffer, Buffer, ByteSource, Text};
use memmap2::Mmap;

use crate::encoding::{Encoding, decode_to_file, detect, is_utf8, is_valid_utf8};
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
    /// UTF-8 以外は変換したファイルを残す（常に true。空のファイルを除く）。
    pub cloned: bool,
    pub encoding: &'static Encoding,
    /// 不正なバイト列を U+FFFD に置き換えて読んだ（そのまま上書き保存すると元のバイト列は失われる）。
    pub lossy: bool,
}

pub(crate) struct MappedFile(Mmap);

impl ByteSource for MappedFile {
    fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// ファイルを開く。`forced` がなければ文字コードを判定する。ワーカースレッドから呼ぶこと（判定・変換・集計で O(n)）。
///
/// `clone_to` に元ファイルの APFS クローン（UTF-8 以外は変換結果）を作って、それを mmap する（セッション復元のため残す）。
pub fn open_text(path: &Path, clone_to: &Path, forced: Option<&'static Encoding>) -> Result<OpenedFile, IoError> {
    let path = fs::canonicalize(path).map_err(|e| IoError::io(path, e))?;
    let meta = fs::metadata(&path).map_err(|e| IoError::io(&path, e))?;
    if meta.is_dir() {
        return Err(IoError::IsDirectory(path));
    }
    let fingerprint = Fingerprint::of(&path);
    let decoded = load_decoded(&path, meta.len(), clone_to, forced)?;
    let text = Text::from_source(Arc::clone(&decoded.source), decoded.content.clone());
    let mut buffer = Buffer::new(text, AddBuffer::new());
    buffer.has_bom = decoded.has_bom;
    let Decoded { cloned, encoding, lossy, .. } = decoded;
    Ok(OpenedFile { path, buffer, fingerprint, cloned, encoding, lossy })
}

/// UTF-8 にした内容。`content` は `source` のうち本文の範囲（UTF-8 の BOM を除く）。
pub(crate) struct Decoded {
    pub source: Arc<dyn ByteSource>,
    pub content: std::ops::Range<usize>,
    pub cloned: bool,
    pub encoding: &'static Encoding,
    pub has_bom: bool,
    pub lossy: bool,
}

/// 元ファイルを読み、UTF-8 の内容を返す。UTF-8 ならクローンをそのまま、それ以外は `clone_to` へ変換して使う。
pub(crate) fn load_decoded(
    path: &Path,
    len: u64,
    clone_to: &Path,
    forced: Option<&'static Encoding>,
) -> Result<Decoded, IoError> {
    let (source, cloned) = load_source(path, len, clone_to)?;
    let bytes = source.bytes();
    let detected = detect(bytes, forced);
    let has_bom = detected.bom_len > 0;
    let body = &bytes[detected.bom_len..];
    if is_utf8(detected.encoding) && (detected.valid_utf8 || is_valid_utf8(body)) {
        let content = content_range(bytes, has_bom);
        return Ok(Decoded { source, content, cloned, encoding: detected.encoding, has_bom, lossy: false });
    }
    // UTF-8 以外（または不正なバイト列を含む UTF-8）は、クローンの場所へ UTF-8 で書き直す。
    let lossy = decode_to_file(body, detected.encoding, clone_to).map_err(|e| IoError::io(clone_to, e))?;
    drop(source);
    let (source, cloned): (Arc<dyn ByteSource>, bool) = match map_file(clone_to) {
        Ok(mapped) => (Arc::new(mapped), true),
        Err(_) => {
            let _ = fs::remove_file(clone_to);
            (Arc::new(Vec::new()), false)
        }
    };
    let content = 0..source.bytes().len();
    Ok(Decoded { source, content, cloned, encoding: detected.encoding, has_bom, lossy })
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
