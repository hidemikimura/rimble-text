//! ファイルを開く。内容は読み込まず、APFS クローンを mmap してピースツリーから参照する。
//! UTF-8 以外は、クローンの場所へ UTF-8 に変換したファイルを書いて、それを mmap する（DESIGN.md 7章）。

use std::ffi::CString;
use std::fs::{self, File};
use std::io;
use std::ops::Range;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ed_core::{AddBuffer, Buffer, ByteSource, Text};
use memmap2::Mmap;

use crate::encoding::{DETECT_PREFIX, Encoding, decode_to_file, detect, fallback_for_broken_utf8};
use crate::error::IoError;
use crate::index::index_file;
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

/// mmap したファイル。全体を読む処理（保存・変換）は `pread` で読む（mmap のページを常駐させない。index.rs の冒頭を参照）。
pub(crate) struct MappedFile {
    map: Mmap,
    file: File,
}

impl MappedFile {
    fn new(map: Mmap, file: File) -> Self {
        Self { map, file }
    }
}

impl ByteSource for MappedFile {
    fn bytes(&self) -> &[u8] {
        &self.map
    }

    fn read_range(&self, range: Range<usize>, visit: &mut dyn FnMut(&[u8])) {
        let mut buf = vec![0u8; range.len()];
        match self.file.read_exact_at(&mut buf, range.start as u64) {
            Ok(()) => visit(&buf),
            // 読めなければ mmap から渡す（内容は同じ。常駐メモリが増えるだけ）。
            Err(_) => visit(&self.map[range]),
        }
    }
}

/// 開いている途中の知らせ（I/O スレッドで呼ばれる）。
pub trait OpenObserver {
    /// 大きなファイルの先頭（行の区切りまで）。集計が終わる前に読み取り専用で表示するため。
    /// 渡す内容は、最後に返す文書の先頭と同じ（位置もそのまま使える）。
    fn preview(&mut self, _preview: Preview) {}
    /// 集計・変換の進み具合（済んだバイト数, 全体のバイト数）。
    fn progress(&mut self, _done: u64, _total: u64) {}
}

/// 知らせを受けない。
impl OpenObserver for () {}

pub struct Preview {
    pub text: Text,
    pub has_bom: bool,
    pub encoding: &'static Encoding,
}

/// これより大きいファイルは、集計の前に先頭を知らせる。
const PREVIEW_MIN: usize = 16 * 1024 * 1024;
/// 先に知らせる先頭の長さ（の上限。行の区切りで切る）。
const PREVIEW_BYTES: usize = 4 * 1024 * 1024;

/// ファイルを開く。`forced` がなければ文字コードを判定する。ワーカースレッドから呼ぶこと（判定・変換・集計で O(n)）。
///
/// `clone_to` に元ファイルの APFS クローン（UTF-8 以外は変換結果）を作って、それを mmap する（セッション復元のため残す）。
pub fn open_text(path: &Path, clone_to: &Path, forced: Option<&'static Encoding>) -> Result<OpenedFile, IoError> {
    open_text_observed(path, clone_to, forced, &mut ())
}

/// `open_text` と同じ。大きなファイルでは、集計の前に先頭を、集計中に進み具合を `observer` へ知らせる。
pub fn open_text_observed(
    path: &Path,
    clone_to: &Path,
    forced: Option<&'static Encoding>,
    observer: &mut dyn OpenObserver,
) -> Result<OpenedFile, IoError> {
    let path = fs::canonicalize(path).map_err(|e| IoError::io(path, e))?;
    let meta = fs::metadata(&path).map_err(|e| IoError::io(&path, e))?;
    if meta.is_dir() {
        return Err(IoError::IsDirectory(path));
    }
    let fingerprint = Fingerprint::of(&path);
    let decoded = load_decoded(&path, meta.len(), clone_to, forced, observer)?;
    let mut buffer = Buffer::new(decoded.text, AddBuffer::new());
    buffer.has_bom = decoded.has_bom;
    let Decoded { cloned, encoding, lossy, .. } = decoded;
    Ok(OpenedFile { path, buffer, fingerprint, cloned, encoding, lossy })
}

/// UTF-8 にした内容。`source` は `text` が参照するソース。
pub(crate) struct Decoded {
    pub text: Text,
    pub source: Arc<dyn ByteSource>,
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
    observer: &mut dyn OpenObserver,
) -> Result<Decoded, IoError> {
    let (source, cloned) = load_source(path, len, clone_to)?;
    // 集計・変換で読むファイル（クローンがあればクローン。元ファイルが外で書き換えられても内容が変わらない）。
    let read_path = if cloned { clone_to } else { path };
    let bytes = source.bytes();
    let prefix = &bytes[..bytes.len().min(DETECT_PREFIX)];
    let whole = prefix.len() == bytes.len();
    let detected = detect(prefix, whole, forced);
    let has_bom = detected.bom_len > 0;
    let mut encoding = detected.encoding;
    if detected.check_utf8 {
        let content = content_range(bytes, has_bom);
        if content.len() > PREVIEW_MIN {
            observer.preview(Preview { text: preview_text(&source, content.clone()), has_bom, encoding });
        }
        let total = content.len() as u64;
        let file = File::open(read_path).map_err(|e| IoError::io(read_path, e))?;
        let indexed = index_file(&file, content.clone(), true, &mut |done| observer.progress(done, total))
            .map_err(|e| IoError::io(read_path, e))?;
        if indexed.valid_utf8 {
            let text = Text::from_indexed(Arc::clone(&source), indexed.pieces);
            return Ok(Decoded { text, source, cloned, encoding, has_bom, lossy: false });
        }
        // 先頭は UTF-8 らしかったが、途中に不正なバイト列があった。
        if forced.is_none() && !has_bom {
            encoding = fallback_for_broken_utf8(prefix, whole);
        }
    }
    // UTF-8 以外（または不正なバイト列を含む UTF-8）は、クローンの場所へ UTF-8 で書き直す。
    let body = detected.bom_len..bytes.len();
    drop(source);
    let total = body.len() as u64;
    let file = File::open(read_path).map_err(|e| IoError::io(read_path, e))?;
    let lossy = decode_to_file(&file, body, encoding, clone_to, &mut |done| observer.progress(done, total))
        .map_err(|e| IoError::io(clone_to, e))?;
    drop(file);
    let (source, cloned): (Arc<dyn ByteSource>, bool) = match map_file(clone_to) {
        Ok(mapped) => (Arc::new(mapped), true),
        Err(_) => {
            let _ = fs::remove_file(clone_to);
            (Arc::new(Vec::new()), false)
        }
    };
    let content = 0..source.bytes().len();
    let text = if cloned { index_text(&source, clone_to, content)? } else { Text::new() };
    Ok(Decoded { text, source, cloned, encoding, has_bom, lossy })
}

/// `source`（`path` のファイルを mmap したもの）の `content` を集計して文書にする（UTF-8 であること）。
pub(crate) fn index_text(source: &Arc<dyn ByteSource>, path: &Path, content: Range<usize>) -> Result<Text, IoError> {
    let file = File::open(path).map_err(|e| IoError::io(path, e))?;
    let indexed = index_file(&file, content, false, &mut |_| {}).map_err(|e| IoError::io(path, e))?;
    Ok(Text::from_indexed(Arc::clone(source), indexed.pieces))
}

/// 先頭の `PREVIEW_BYTES` までを、最後の改行の直後で切った文書。読むのは先頭だけ。
fn preview_text(source: &Arc<dyn ByteSource>, content: Range<usize>) -> Text {
    let limit = (content.start + PREVIEW_BYTES).min(content.end);
    let head = &source.bytes()[content.start..limit];
    let cut = head.iter().rposition(|&b| b == b'\n').map_or(limit, |i| content.start + i + 1);
    Text::from_source(Arc::clone(source), content.start..cut)
}

/// BOM を除いた本文の範囲。
pub(crate) fn content_range(bytes: &[u8], has_bom: bool) -> Range<usize> {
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
    Ok(Arc::new(MappedFile::new(map, file)))
}

/// セッションのクローン（このアプリだけが書き換える複製）を mmap する。
pub(crate) fn map_file(path: &Path) -> io::Result<MappedFile> {
    let file = File::open(path)?;
    if file.metadata()?.len() == 0 {
        return Err(io::Error::other("empty file cannot be mapped"));
    }
    // SAFETY: マップ対象はセッションディレクトリにある APFS クローン（コピーオンライト）か複製で、
    // 元ファイルが外部で書き換え・切り詰めされても内容は変わらない。
    let map = unsafe { Mmap::map(&file) }?;
    Ok(MappedFile::new(map, file))
}

fn clonefile(src: &Path, dst: &Path) -> io::Result<()> {
    let src = CString::new(src.as_os_str().as_bytes())?;
    let dst = CString::new(dst.as_os_str().as_bytes())?;
    // SAFETY: どちらも NUL 終端された有効なパス文字列。
    let rc = unsafe { libc::clonefile(src.as_ptr(), dst.as_ptr(), 0) };
    if rc == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}
