//! 設定ファイルの場所（`~/Library/Application Support/Rimble Text/`）。パスを組み立てるだけで、読み書きはしない。
//!
//! 既定の設定・既定のキーバインドは、開くたびに I/O スレッドが最新の中身で書き出し、読み取り専用のタブで開く。

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// 設定ファイルの置き場所を変える（テスト・手動確認用）。
pub const CONFIG_DIR_ENV: &str = "RIMBLE_CONFIG_DIR";

pub const DEFAULT_SETTINGS_FILE: &str = "Default Settings.jsonc";
pub const USER_SETTINGS_FILE: &str = "Settings.jsonc";
pub const DEFAULT_KEYMAP_FILE: &str = "Default Keymap.jsonc";
pub const USER_KEYMAP_FILE: &str = "Keymap.jsonc";

/// 設定ファイルを置くディレクトリ（環境変数がなければ Application Support の下）。
pub fn config_dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        if let Some(dir) = std::env::var_os(CONFIG_DIR_ENV) {
            return PathBuf::from(dir);
        }
        match std::env::var_os("HOME") {
            Some(home) => Path::new(&home).join("Library/Application Support").join(crate::app::APP_NAME),
            None => std::env::temp_dir().join("io.rimble-text"),
        }
    })
}

pub fn path(file: &str) -> PathBuf {
    config_dir().join(file)
}

/// 既定の設定・既定のキーバインドのファイル（読み取り専用のタブで開く）か。
pub fn is_read_only(path: &Path) -> bool {
    path.parent() == Some(config_dir())
        && path.file_name().is_some_and(|name| name == DEFAULT_SETTINGS_FILE || name == DEFAULT_KEYMAP_FILE)
}

/// 保存すると読み直すファイルか（利用者の設定・キーバインド）。
pub fn reload_kind(path: &Path) -> Option<ConfigKind> {
    if path.parent() != Some(config_dir()) {
        return None;
    }
    match path.file_name()?.to_str()? {
        USER_SETTINGS_FILE => Some(ConfigKind::Settings),
        USER_KEYMAP_FILE => Some(ConfigKind::Keymap),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigKind {
    Settings,
    Keymap,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_default_files_are_read_only() {
        assert!(is_read_only(&path(DEFAULT_SETTINGS_FILE)));
        assert!(is_read_only(&path(DEFAULT_KEYMAP_FILE)));
        assert!(!is_read_only(&path(USER_SETTINGS_FILE)));
        assert!(!is_read_only(Path::new("/tmp/Default Settings.jsonc")));
        assert_eq!(reload_kind(&path(USER_SETTINGS_FILE)), Some(ConfigKind::Settings));
        assert_eq!(reload_kind(&path(USER_KEYMAP_FILE)), Some(ConfigKind::Keymap));
        assert_eq!(reload_kind(&path(DEFAULT_SETTINGS_FILE)), None);
    }
}
