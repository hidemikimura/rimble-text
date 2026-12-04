//! 設定ファイルの読み書き（I/O スレッドで呼ぶ）。
//!
//! - `prepare`: ⌘, などで開く前に、既定のファイルを今の中身で書き出し、利用者のファイルがなければ雛形を作る。
//! - `load`: 利用者のファイルを読み、既定の値に重ねる（読み方の誤りは `problems` に入れて返す）。

use std::io::ErrorKind;
use std::path::PathBuf;

use crate::config_files::{self, ConfigKind};
use crate::keymap;
use crate::settings;

/// 読んだ設定（どちらも誤りの説明を含む）。
pub enum ConfigLoad {
    Settings(settings::Loaded),
    Keymap(keymap::Loaded),
}

/// (既定のファイル名, 既定の中身, 利用者のファイル名, 利用者のファイルの雛形)。
fn files(kind: ConfigKind) -> (&'static str, &'static str, &'static str, &'static str) {
    match kind {
        ConfigKind::Settings => (
            config_files::DEFAULT_SETTINGS_FILE,
            settings::DEFAULT_SETTINGS,
            config_files::USER_SETTINGS_FILE,
            settings::USER_SETTINGS_TEMPLATE,
        ),
        ConfigKind::Keymap => (
            config_files::DEFAULT_KEYMAP_FILE,
            keymap::DEFAULT_KEYMAP,
            config_files::USER_KEYMAP_FILE,
            keymap::USER_KEYMAP_TEMPLATE,
        ),
    }
}

/// 既定のファイルを書き出し、利用者のファイルを（なければ）作る。開くパス（既定, 利用者）を返す。
pub fn prepare(kind: ConfigKind) -> Result<(PathBuf, PathBuf), String> {
    let (default_file, default_content, user_file, template) = files(kind);
    let describe = |error: std::io::Error| format!("{}: {error}", config_files::config_dir().display());
    std::fs::create_dir_all(config_files::config_dir()).map_err(describe)?;
    let default_path = config_files::path(default_file);
    let current = std::fs::read(&default_path).ok();
    if current.as_deref() != Some(default_content.as_bytes()) {
        std::fs::write(&default_path, default_content).map_err(describe)?;
    }
    let user_path = config_files::path(user_file);
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&user_path) {
        Ok(mut file) => std::io::Write::write_all(&mut file, template.as_bytes()).map_err(describe)?,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => return Err(describe(error)),
    }
    Ok((default_path, user_path))
}

/// 利用者のファイルを読んで既定の値に重ねる。ファイルがなければ既定の値のまま。
pub fn load(kind: ConfigKind) -> ConfigLoad {
    let (_, _, user_file, _) = files(kind);
    let path = config_files::path(user_file);
    let (text, read_problem) = match std::fs::read_to_string(&path) {
        Ok(text) => (Some(text), None),
        Err(error) if error.kind() == ErrorKind::NotFound => (None, None),
        Err(error) => (None, Some(format!("{user_file} を読めませんでした: {error}"))),
    };
    match kind {
        ConfigKind::Settings => {
            let mut loaded = settings::load(text.as_deref());
            loaded.problems.extend(read_problem);
            ConfigLoad::Settings(loaded)
        }
        ConfigKind::Keymap => {
            let mut loaded = keymap::load(text.as_deref());
            loaded.problems.extend(read_problem);
            ConfigLoad::Keymap(loaded)
        }
    }
}
