//! Markdown プレビューの HTML を置く一時ファイル（計算用スレッドで書く）。
//!
//! HTML を文字列で WebView に渡すと、メインスレッドで全体を NSString にコピーすることになる（O(n)）。
//! ファイルに書いて URL だけを渡せば、メインスレッドの仕事は文書の大きさによらない。
//! 置き場所は `$TMPDIR/rimble-text-preview-<pid>/`。読み込み中かもしれない直前の1つを残して古いものは消し、
//! 最初に書く時に、終わったプロセスのフォルダも消す。

use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

const DIR_PREFIX: &str = "rimble-text-preview-";
/// 自分だけが読み書きできる（ほかの利用者に文書の中身を見せない）。
const PRIVATE_DIR_MODE: u32 = 0o700;
const PRIVATE_FILE_MODE: u32 = 0o600;

pub struct PreviewFiles {
    dir: PathBuf,
    next: u64,
    prepared: bool,
}

impl PreviewFiles {
    /// このプロセスの置き場所（まだ作らない）。
    pub fn in_temp_dir() -> Self {
        Self::new(std::env::temp_dir().join(format!("{DIR_PREFIX}{}", std::process::id())))
    }

    fn new(dir: PathBuf) -> Self {
        Self { dir, next: 0, prepared: false }
    }

    /// HTML を新しいファイルに書き、そのパスを返す。2つ前のファイルは消す。
    pub fn write(&mut self, html: &str) -> io::Result<PathBuf> {
        if !self.prepared {
            self.prepare()?;
        }
        let path = self.path(self.next);
        fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(PRIVATE_FILE_MODE)
            .open(&path)
            .and_then(|mut file| io::Write::write_all(&mut file, html.as_bytes()))?;
        if let Some(old) = self.next.checked_sub(2) {
            let _ = fs::remove_file(self.path(old));
        }
        self.next += 1;
        Ok(path)
    }

    fn path(&self, index: u64) -> PathBuf {
        self.dir.join(format!("{index}.html"))
    }

    fn prepare(&mut self) -> io::Result<()> {
        if let Some(parent) = self.dir.parent() {
            remove_stale_dirs(parent);
        }
        fs::DirBuilder::new().recursive(true).mode(PRIVATE_DIR_MODE).create(&self.dir)?;
        self.prepared = true;
        Ok(())
    }
}

/// 終わったプロセスが残した置き場所を消す（強制終了の後など）。
fn remove_stale_dirs(parent: &Path) {
    let Ok(entries) = fs::read_dir(parent) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let pid = name.to_str().and_then(|n| n.strip_prefix(DIR_PREFIX)).and_then(|p| p.parse::<i32>().ok());
        if pid.is_some_and(|pid| !process_alive(pid)) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn process_alive(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    // SAFETY: シグナル 0 は送らずに存在だけを確かめる。引数はどんな値でも未定義動作にならない。
    let result = unsafe { libc::kill(pid, 0) };
    result == 0 || io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_private_files_and_keeps_only_the_last_two() {
        let parent = std::env::temp_dir().join(format!("ed-mac-preview-files-{}", std::process::id()));
        let _ = fs::remove_dir_all(&parent);
        let mut files = PreviewFiles::new(parent.join("mine"));
        let paths: Vec<PathBuf> = (0..3).map(|i| files.write(&format!("<p>{i}</p>")).unwrap()).collect();
        assert!(!paths[0].exists(), "the oldest file is removed");
        assert_eq!(fs::read_to_string(&paths[1]).unwrap(), "<p>1</p>");
        assert_eq!(fs::read_to_string(&paths[2]).unwrap(), "<p>2</p>");
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(fs::metadata(&paths[2]).unwrap().permissions().mode() & 0o777, PRIVATE_FILE_MODE);
        assert_eq!(fs::metadata(parent.join("mine")).unwrap().permissions().mode() & 0o777, PRIVATE_DIR_MODE);
        fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn folders_of_finished_processes_are_removed() {
        let parent = std::env::temp_dir().join(format!("ed-mac-preview-stale-{}", std::process::id()));
        let _ = fs::remove_dir_all(&parent);
        // pid の上限（99999）を超える番号のプロセスはない。自分のプロセスは生きている。
        let stale = parent.join(format!("{DIR_PREFIX}999999"));
        let alive = parent.join(format!("{DIR_PREFIX}{}", std::process::id()));
        let other = parent.join("unrelated");
        for dir in [&stale, &alive, &other] {
            fs::create_dir_all(dir).unwrap();
        }
        PreviewFiles::new(parent.join("mine")).write("x").unwrap();
        assert!(!stale.exists());
        assert!(alive.exists() && other.exists());
        fs::remove_dir_all(&parent).unwrap();
    }
}
