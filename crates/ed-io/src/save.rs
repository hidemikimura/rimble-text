//! 保存: 同じディレクトリの一時ファイルへ書き出し → fsync → rename（途中で落ちても元ファイルは壊れない）。

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ed_core::Text;

use crate::error::IoError;

const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";
const WRITE_BUFFER: usize = 1024 * 1024;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// `text` を UTF-8 で `path` へ保存する。シンボリックリンクはリンク先を更新する。
pub fn save_utf8(path: &Path, text: &Text, with_bom: bool) -> Result<(), IoError> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let temp = temp_path(dir, &target);
    let result = write_temp(&temp, &target, text, with_bom).and_then(|()| {
        fs::rename(&temp, &target)?;
        File::open(dir).and_then(|d| d.sync_all()) // rename をディスクへ確定させる
    });
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(|e| IoError::io(&target, e))
}

fn temp_path(dir: &Path, target: &Path) -> PathBuf {
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let n = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".{name}.rimble-{}-{n}.tmp", std::process::id()))
}

fn write_temp(temp: &Path, target: &Path, text: &Text, with_bom: bool) -> io::Result<()> {
    let file = OpenOptions::new().write(true).create_new(true).open(temp)?;
    if let Ok(meta) = fs::metadata(target) {
        file.set_permissions(meta.permissions())?;
    }
    let mut writer = BufWriter::with_capacity(WRITE_BUFFER, file);
    if with_bom {
        writer.write_all(UTF8_BOM)?;
    }
    let mut result = Ok(());
    text.for_each_chunk(0..text.len(), |chunk| {
        if result.is_ok() {
            result = writer.write_all(chunk);
        }
    });
    result?;
    let file = writer.into_inner().map_err(io::IntoInnerError::into_error)?;
    file.sync_all()
}
