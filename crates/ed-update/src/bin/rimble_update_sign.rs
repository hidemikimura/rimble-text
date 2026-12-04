//! リリース用の道具: 更新の署名鍵を作る・latest.json を作る。
//!
//! ```text
//! rimble-update-sign keygen <秘密鍵ファイル>            # 鍵を作り、公開鍵（16進）を表示する
//! rimble-update-sign public-key <秘密鍵ファイル>        # 公開鍵を表示する
//! rimble-update-sign manifest <秘密鍵ファイル> <版> <zip の URL> <zip> [メモ]   # latest.json を標準出力へ
//! ```
//! 秘密鍵ファイルは16進64文字。リポジトリに入れないこと（scripts/release.sh は環境変数でパスを受け取る）。

use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::ExitCode;

use ed_update::{Version, public_key_of, sha256_file, sign_manifest, to_hex};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["keygen", path] => keygen(Path::new(path)),
        ["public-key", path] => read_secret(Path::new(path)).and_then(|s| public_key_of(&s).map_err(|e| e.to_string())),
        ["manifest", path, version, url, zip, rest @ ..] => {
            manifest(Path::new(path), version, url, Path::new(zip), rest)
        }
        _ => Err("使い方: keygen <鍵> | public-key <鍵> | manifest <鍵> <版> <URL> <zip> [メモ]".to_owned()),
    };
    match result {
        Ok(output) => {
            println!("{output}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("rimble-update-sign: {error}");
            ExitCode::FAILURE
        }
    }
}

/// /dev/urandom から32バイト読んで秘密鍵にする。既にあるファイルは上書きしない。
fn keygen(path: &Path) -> Result<String, String> {
    let mut secret = [0u8; 32];
    fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut secret)).map_err(|e| e.to_string())?;
    let hex = to_hex(&secret);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    file.write_all(hex.as_bytes()).map_err(|e| e.to_string())?;
    public_key_of(&hex).map_err(|e| e.to_string())
}

fn read_secret(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map(|s| s.trim().to_owned()).map_err(|e| format!("{}: {e}", path.display()))
}

fn manifest(key: &Path, version: &str, url: &str, zip: &Path, notes: &[&str]) -> Result<String, String> {
    let version = Version::parse(version).ok_or_else(|| format!("版「{version}」を読めません"))?;
    let digest = sha256_file(zip).map_err(|e| format!("{}: {e}", zip.display()))?;
    let manifest = sign_manifest(&read_secret(key)?, version, url.to_owned(), digest, notes.join(" "))
        .map_err(|e| e.to_string())?;
    Ok(manifest.to_json())
}
