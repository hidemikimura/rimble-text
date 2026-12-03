//! セッションの保存先（`~/Library/Application Support/Rimble Text/session/`）。
//!
//! - `session.json`: タブ・カーソル・ウィンドウ位置
//! - `buffers/<id>.add`, `buffers/<id>.journal`: 追記ファイルとジャーナル
//! - `clones/<id>`: 開いた元ファイルの APFS クローン

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const APP_DIR: &str = "Rimble Text";
/// M1 までクローンを置いていた場所（起動時に掃除する）。
const LEGACY_CACHE: &str = "Library/Caches/io.rimble-text";

#[derive(Clone, Debug)]
pub struct SessionDir {
    root: PathBuf,
}

impl SessionDir {
    /// 既定の場所。`$HOME` がなければ一時ディレクトリの下。
    pub fn default_location() -> Self {
        match std::env::var_os("HOME") {
            Some(home) => Self::at(Path::new(&home).join("Library/Application Support").join(APP_DIR).join("session")),
            None => Self::at(std::env::temp_dir().join("io.rimble-text").join("session")),
        }
    }

    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn session_file(&self) -> PathBuf {
        self.root.join("session.json")
    }

    pub fn clones_dir(&self) -> PathBuf {
        self.root.join("clones")
    }

    pub fn buffers_dir(&self) -> PathBuf {
        self.root.join("buffers")
    }

    pub fn clone_path(&self, id: &str) -> PathBuf {
        self.clones_dir().join(id)
    }

    pub fn add_path(&self, id: &str) -> PathBuf {
        self.buffers_dir().join(format!("{id}.add"))
    }

    pub fn journal_path(&self, id: &str) -> PathBuf {
        self.buffers_dir().join(format!("{id}.journal"))
    }

    pub fn create_dirs(&self) -> io::Result<()> {
        fs::create_dir_all(self.clones_dir())?;
        fs::create_dir_all(self.buffers_dir())
    }

    /// バッファ1つ分のファイル（クローン・追記ファイル・ジャーナル）を消す。
    pub fn remove_buffer(&self, id: &str) {
        for path in [self.clone_path(id), self.add_path(id), self.journal_path(id)] {
            let _ = fs::remove_file(path);
        }
    }

    /// `keep` に含まれないバッファのファイルを全て消す（起動時。前回のタブを閉じた残りや異常終了の残り）。
    pub fn remove_unreferenced(&self, keep: &HashSet<String>) -> usize {
        let mut removed = 0;
        for dir in [self.clones_dir(), self.buffers_dir()] {
            let Ok(entries) = fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let id = name.split('.').next().unwrap_or_default();
                if !keep.contains(id) && fs::remove_file(entry.path()).is_ok() {
                    removed += 1;
                }
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            let _ = fs::remove_dir_all(Path::new(&home).join(LEGACY_CACHE));
        }
        removed
    }

    /// クローンの合計（見かけの）サイズ。APFS のクローンは書き換えられるまで実際の容量を使わないので、上限判定には安全側。
    pub fn clone_bytes(&self) -> u64 {
        let Ok(entries) = fs::read_dir(self.clones_dir()) else { return 0 };
        entries.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_only_unreferenced_buffers() {
        let dir = SessionDir::at(std::env::temp_dir().join(format!("ed-io-session-dir-{}", std::process::id())));
        dir.create_dirs().unwrap();
        for id in ["keep", "drop"] {
            fs::write(dir.clone_path(id), b"x").unwrap();
            fs::write(dir.add_path(id), b"y").unwrap();
            fs::write(dir.journal_path(id), b"z").unwrap();
        }
        let keep: HashSet<String> = ["keep".to_owned()].into();
        assert_eq!(dir.remove_unreferenced(&keep), 3);
        assert!(dir.add_path("keep").exists() && dir.clone_path("keep").exists());
        assert!(!dir.journal_path("drop").exists());
        assert_eq!(dir.clone_bytes(), 1);
        let _ = fs::remove_dir_all(dir.root());
    }
}
