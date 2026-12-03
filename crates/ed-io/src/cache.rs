//! キャッシュディレクトリ（~/Library/Caches/<バンドルID>/）。APFS クローンを置く。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const BUNDLE_ID: &str = "io.rimble-text";

#[derive(Clone, Debug)]
pub struct CacheDir {
    root: PathBuf,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

impl CacheDir {
    /// 既定の場所（`$HOME/Library/Caches/io.rimble-text`）。
    pub fn default_location() -> Option<Self> {
        let home = std::env::var_os("HOME")?;
        Some(Self::at(Path::new(&home).join("Library/Caches").join(BUNDLE_ID)))
    }

    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn clones_dir(&self) -> PathBuf {
        self.root.join("clones")
    }

    /// 新しいクローンの置き場所（まだ存在しないパス）を作る。
    pub fn new_clone_path(&self) -> io::Result<PathBuf> {
        let dir = self.clones_dir();
        fs::create_dir_all(&dir)?;
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        Ok(dir.join(format!("{}-{id}", std::process::id())))
    }

    /// 前回までのプロセスが残したクローンを削除する（起動後にワーカーで呼ぶ）。
    pub fn remove_stale_clones(&self) -> io::Result<usize> {
        let prefix = format!("{}-", std::process::id());
        let entries = match fs::read_dir(self.clones_dir()) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e),
        };
        let mut removed = 0;
        for entry in entries.flatten() {
            if !entry.file_name().to_string_lossy().starts_with(&prefix) && fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
        Ok(removed)
    }
}
