//! 設定ファイルの読み書き（I/O スレッドで呼ぶ）。
//!
//! - `prepare`: ⌘, などで開く前に、既定のファイルを今の中身で書き出し、利用者のファイルがなければ雛形を作る。
//! - `load`: 利用者のファイルを読み、既定の値に重ねる（読み方の誤りは `problems` に入れて返す）。
//!   設定では、`color_scheme` の配色も読んで色を作る。
//! - `prepare_color_scheme`: 「配色をカスタマイズ…」で、組み込みの配色の写しと利用者のファイルを用意する。

use std::io::ErrorKind;
use std::path::PathBuf;

use crate::color_scheme::{self, Colors};
use crate::config_files::{self, ConfigKind};
use crate::keymap;
use crate::settings;

/// 読んだ設定（どちらも誤りの説明を含む）。
pub enum ConfigLoad {
    /// 設定と、その `color_scheme` の色（配色の誤りも `problems` に入る）。
    Settings(settings::Loaded, Box<Colors>),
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
pub fn prepare(kind: ConfigKind) -> Result<Vec<PathBuf>, String> {
    let (default_file, default_content, user_file, template) = files(kind);
    let default_path = config_files::path(default_file);
    write_default(&default_path, default_content)?;
    let user_path = config_files::path(user_file);
    create_user_file(&user_path, template)?;
    Ok(vec![default_path, user_path])
}

/// 「配色をカスタマイズ…」: 組み込みの配色なら写し（読み取り専用）と同じ名前の利用者のファイルを、
/// 自分の配色ならそのファイルだけを開く。`setting` は設定の `color_scheme`。
pub fn prepare_color_scheme(setting: &str) -> Result<Vec<PathBuf>, String> {
    let name = color_scheme::file_name(setting);
    let user_path = config_files::path(&name);
    let Some(builtin) = color_scheme::builtin(&name) else {
        if user_path.exists() {
            return Ok(vec![user_path]);
        }
        return Err(format!("配色のファイル {} がありません", user_path.display()));
    };
    let default_path = config_files::config_dir().join(config_files::DEFAULT_SCHEME_DIR).join(&name);
    write_default(&default_path, builtin)?;
    create_user_file(&user_path, color_scheme::USER_SCHEME_TEMPLATE)?;
    Ok(vec![default_path, user_path])
}

fn describe(path: &std::path::Path, error: std::io::Error) -> String {
    format!("{}: {error}", path.display())
}

/// 既定（読み取り専用）のファイルを今の中身で書き出す（同じなら書かない）。
fn write_default(path: &std::path::Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| describe(parent, e))?;
    }
    if std::fs::read(path).ok().as_deref() != Some(content.as_bytes()) {
        std::fs::write(path, content).map_err(|e| describe(path, e))?;
    }
    Ok(())
}

/// 利用者のファイルがなければ雛形で作る（あれば触らない）。
fn create_user_file(path: &std::path::Path, template: &str) -> Result<(), String> {
    match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => std::io::Write::write_all(&mut file, template.as_bytes()).map_err(|e| describe(path, e)),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(describe(path, error)),
    }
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
            let (colors, problems) = color_scheme::load(&loaded.settings.color_scheme, read_scheme);
            loaded.problems.extend(problems);
            ConfigLoad::Settings(loaded, Box::new(colors))
        }
        ConfigKind::Keymap => {
            let mut loaded = keymap::load(text.as_deref());
            loaded.problems.extend(read_problem);
            ConfigLoad::Keymap(loaded)
        }
    }
}

/// 利用者の配色ファイル（設定ファイルと同じ場所）を読む。なければ `None`。
fn read_scheme(name: &str) -> Option<Result<String, String>> {
    match std::fs::read_to_string(config_files::path(name)) {
        Ok(text) => Some(Ok(text)),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => Some(Err(error.to_string())),
    }
}
