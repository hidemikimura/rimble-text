//! 保存: 同じディレクトリの一時ファイルへ書き出し → fsync → rename（途中で落ちても元ファイルは壊れない）。
//! 文字コードの変換は書き出しの途中で行う（DESIGN.md 7章）。

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ed_core::Text;

use crate::encoding::{EncodeError, Encoding, encode_text};
use crate::error::IoError;

const WRITE_BUFFER: usize = 1024 * 1024;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// 保存の形式。
#[derive(Clone, Copy, Debug)]
pub struct SaveFormat {
    pub encoding: &'static Encoding,
    /// BOM を付ける（UTF-8・UTF-16 のみ）。
    pub with_bom: bool,
    /// 表現できない文字を `?` に置き換える。false なら `IoError::Unmappable` で止める（ファイルは変えない）。
    pub replace_unmappable: bool,
}

/// `text` を `format` で `path` へ保存する。シンボリックリンクはリンク先を更新する。ワーカースレッドから呼ぶこと。
pub fn save_text(path: &Path, text: &Text, format: SaveFormat) -> Result<(), IoError> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let temp = temp_path(dir, &target);
    let result = write_temp(&temp, &target, text, format).and_then(|()| {
        fs::rename(&temp, &target)?;
        File::open(dir).and_then(|d| d.sync_all()).map_err(EncodeError::Io) // rename をディスクへ確定させる
    });
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(|e| match e {
        EncodeError::Io(e) => IoError::io(&target, e),
        EncodeError::Unmappable(u) => {
            IoError::Unmappable { path: target, encoding: format.encoding.name(), offset: u.offset, ch: u.ch }
        }
    })
}

fn temp_path(dir: &Path, target: &Path) -> PathBuf {
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let n = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".{name}.rimble-{}-{n}.tmp", std::process::id()))
}

fn write_temp(temp: &Path, target: &Path, text: &Text, format: SaveFormat) -> Result<(), EncodeError> {
    let file = OpenOptions::new().write(true).create_new(true).open(temp)?;
    if let Ok(meta) = fs::metadata(target) {
        file.set_permissions(meta.permissions())?;
    }
    let mut writer = BufWriter::with_capacity(WRITE_BUFFER, file);
    encode_text(text, format.encoding, format.with_bom, format.replace_unmappable, &mut writer)?;
    writer.flush()?;
    let file = writer.into_inner().map_err(io::IntoInnerError::into_error)?;
    file.sync_all()?;
    Ok(())
}
