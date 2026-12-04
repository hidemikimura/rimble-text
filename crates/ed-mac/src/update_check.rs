//! 自動更新の判断と入れ替えの準備（AppKit・ネットワーク非依存。ネットワークは `update_net`）。
//!
//! 流れ: latest.json を取る → 署名を確かめ、今の版より新しいか比べる → zip を取る → SHA-256 を確かめて
//! 一時ディレクトリへ展開する → アプリを終了した後に入れ替えて起動し直す小さなシェルスクリプトを動かす。

use std::path::{Path, PathBuf};
use std::process::Command;

use ed_update::{Manifest, UpdateError, Version};

/// Info.plist のキー（scripts/bundle.sh が書く）。
pub const FEED_KEY: &str = "RimbleUpdateFeedURL";
pub const PUBLIC_KEY_KEY: &str = "RimbleUpdatePublicKey";
pub const VERSION_KEY: &str = "CFBundleShortVersionString";

/// 更新に要る、このアプリの情報。
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateConfig {
    pub feed: String,
    pub public_key: String,
    pub current: Version,
    /// 入れ替える .app のパス。
    pub app: PathBuf,
}

/// Info.plist の値（`info(key)`）とバンドルのパスから。更新できないなら理由（日本語）。
pub fn config_from(info: impl Fn(&str) -> Option<String>, bundle: &Path) -> Result<UpdateConfig, String> {
    if bundle.extension().is_none_or(|ext| ext != "app") {
        return Err("開発用のビルド（.app ではない）は自動更新できません".to_owned());
    }
    let present = |key: &str| info(key).filter(|value| !value.trim().is_empty());
    let feed = present(FEED_KEY).filter(|f| f.starts_with("https://"));
    let feed = feed.ok_or("このビルドには更新情報の場所が設定されていません")?;
    let public_key = present(PUBLIC_KEY_KEY).ok_or("このビルドには更新の署名を確かめる鍵が設定されていません")?;
    let current = present(VERSION_KEY).and_then(|v| Version::parse(&v)).ok_or("このアプリの版を読めません")?;
    Ok(UpdateConfig { feed, public_key, current, app: bundle.to_path_buf() })
}

/// latest.json を調べた結果。
#[derive(Clone, Debug, PartialEq)]
pub enum CheckResult {
    UpToDate,
    Available(Manifest),
}

/// 取った latest.json の署名を確かめ、今の版と比べる。
pub fn evaluate(json: &[u8], config: &UpdateConfig) -> Result<CheckResult, UpdateError> {
    let manifest = Manifest::parse(json)?;
    manifest.verify(&config.public_key)?;
    if manifest.version.compare(&config.current).is_gt() {
        Ok(CheckResult::Available(manifest))
    } else {
        Ok(CheckResult::UpToDate)
    }
}

/// ダウンロードした zip を確かめて `work` に展開し、中の .app のパスを返す。
pub fn unpack(zip: &Path, manifest: &Manifest, work: &Path) -> Result<PathBuf, String> {
    manifest.check_archive(zip).map_err(|e| e.to_string())?;
    let unpacked = work.join("unpacked");
    let _ = std::fs::remove_dir_all(&unpacked);
    let status = Command::new("/usr/bin/ditto").arg("-x").arg("-k").arg(zip).arg(&unpacked).status();
    if !status.is_ok_and(|s| s.success()) {
        return Err("ダウンロードしたファイルを展開できませんでした".to_owned());
    }
    let apps: Vec<PathBuf> = std::fs::read_dir(&unpacked)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "app"))
        .collect();
    match apps.as_slice() {
        [app] if app.join("Contents/MacOS").is_dir() => Ok(app.clone()),
        _ => Err("ダウンロードしたファイルにアプリが入っていません".to_owned()),
    }
}

/// 入れ替えるフォルダに書き込めるか（/Applications に管理者でない利用者が置いた時などは書けない）。
pub fn can_replace(app: &Path) -> bool {
    let Some(parent) = app.parent() else { return false };
    let probe = parent.join(format!(".rimble-update-{}", std::process::id()));
    let writable = std::fs::File::create(&probe).is_ok();
    let _ = std::fs::remove_file(&probe);
    writable
}

/// アプリ（`pid`）の終了を待ってから `old` を `new` に入れ替えて起動し直すスクリプト。
/// 入れ替えに失敗したら元に戻して元の版を起動する。
pub fn install_script(old: &Path, new: &Path, pid: u32) -> String {
    let old = shell_quote(old);
    let new = shell_quote(new);
    format!(
        "#!/bin/sh\n\
         while kill -0 {pid} 2>/dev/null; do sleep 0.2; done\n\
         backup={old}.rimble-old\n\
         rm -rf \"$backup\"\n\
         if mv {old} \"$backup\" && mv {new} {old}; then\n\
         \trm -rf \"$backup\"\n\
         else\n\
         \t[ -e {old} ] || mv \"$backup\" {old}\n\
         fi\n\
         open {old}\n"
    )
}

fn shell_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

#[cfg(test)]
#[path = "update_check_tests.rs"]
mod tests;
