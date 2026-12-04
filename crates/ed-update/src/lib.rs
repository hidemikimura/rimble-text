//! ed-update: 自動更新の情報（latest.json）の読み書きと、Ed25519 の署名の検証（docs/DESIGN.md「M6 着手時の決定」）。
//!
//! 公開する GitHub Releases に、アプリの zip と latest.json を置く。latest.json には版・zip の URL・
//! zip の SHA-256・署名を書く。署名するのは版・SHA-256・メモをつないだ文（`signed_message`）なので、
//! 古い版の zip を新しい版と偽って配ることはできない。鍵と署名は16進で書く。

use std::cmp::Ordering;
use std::fmt;
use std::io::Read;
use std::path::Path;

use ed25519_dalek::ed25519::signature::Signer;
use ed25519_dalek::{Signature, SigningKey, VerifyingKey};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// 署名する文の先頭（他の用途の署名と取り違えないため）。
const MESSAGE_PREFIX: &str = "rimble-text-update-v1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateError {
    /// latest.json の形が違う。
    Manifest(String),
    /// 鍵・署名の書き方が違う。
    Key(String),
    /// 署名が合わない。
    Signature,
    /// zip の SHA-256 が latest.json と合わない。
    Digest,
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UpdateError::Manifest(detail) => write!(f, "更新情報を読めませんでした: {detail}"),
            UpdateError::Key(detail) => write!(f, "鍵または署名の形式が正しくありません: {detail}"),
            UpdateError::Signature => f.write_str("更新情報の署名が正しくありません"),
            UpdateError::Digest => f.write_str("ダウンロードしたファイルが更新情報と一致しません"),
        }
    }
}

impl std::error::Error for UpdateError {}

/// 版（"1.2.3"。各部は数）。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(Vec<u64>);

impl Version {
    pub fn parse(text: &str) -> Option<Version> {
        let text = text.trim().trim_start_matches('v');
        let parts: Option<Vec<u64>> = text.split('.').map(|part| part.parse().ok()).collect();
        parts.filter(|p| !p.is_empty() && p.len() <= 4).map(Version)
    }

    /// 末尾の 0 を無視して比べる（1.2 と 1.2.0 は同じ）。
    pub fn compare(&self, other: &Version) -> Ordering {
        let len = self.0.len().max(other.0.len());
        let at = |v: &Version, i: usize| v.0.get(i).copied().unwrap_or(0);
        (0..len).map(|i| at(self, i).cmp(&at(other, i))).find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parts: Vec<String> = self.0.iter().map(u64::to_string).collect();
        f.write_str(&parts.join("."))
    }
}

/// latest.json の中身。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub version: Version,
    /// zip の URL（https のみ）。
    pub url: String,
    pub sha256: [u8; 32],
    pub signature: [u8; 64],
    pub notes: String,
}

impl Manifest {
    pub fn parse(json: &[u8]) -> Result<Manifest, UpdateError> {
        let value: Value = serde_json::from_slice(json).map_err(|e| UpdateError::Manifest(e.to_string()))?;
        let field = |name: &str| {
            value
                .get(name)
                .and_then(Value::as_str)
                .ok_or_else(|| UpdateError::Manifest(format!("\"{name}\" がありません")))
        };
        let version = Version::parse(field("version")?)
            .ok_or_else(|| UpdateError::Manifest("\"version\" は 1.2.3 の形で書いてください".to_owned()))?;
        let url = field("url")?.to_owned();
        if !url.starts_with("https://") {
            return Err(UpdateError::Manifest("\"url\" は https で始めてください".to_owned()));
        }
        let sha256 = from_hex(field("sha256")?)?;
        let signature = from_hex(field("signature")?)?;
        let notes = value.get("notes").and_then(Value::as_str).unwrap_or_default().to_owned();
        Ok(Manifest { version, url, sha256, signature, notes })
    }

    pub fn to_json(&self) -> String {
        let value = json!({
            "version": self.version.to_string(),
            "url": self.url,
            "sha256": to_hex(&self.sha256),
            "signature": to_hex(&self.signature),
            "notes": self.notes,
        });
        serde_json::to_string_pretty(&value).unwrap_or_default()
    }

    /// 署名が `public_key`（16進）で検証できるか。
    pub fn verify(&self, public_key: &str) -> Result<(), UpdateError> {
        let key = VerifyingKey::from_bytes(&from_hex(public_key)?).map_err(|e| UpdateError::Key(e.to_string()))?;
        let signature = Signature::from_bytes(&self.signature);
        key.verify_strict(&signed_message(&self.version, &self.sha256, &self.notes), &signature)
            .map_err(|_| UpdateError::Signature)
    }

    /// ダウンロードした zip が latest.json の SHA-256 と合うか。
    pub fn check_archive(&self, path: &Path) -> Result<(), UpdateError> {
        let digest = sha256_file(path).map_err(|e| UpdateError::Manifest(e.to_string()))?;
        if digest == self.sha256 { Ok(()) } else { Err(UpdateError::Digest) }
    }
}

/// 署名する文: 接頭辞・版・SHA-256（16進）・メモを改行でつなぐ（メモも確認の画面に出るので署名に含める）。
pub fn signed_message(version: &Version, sha256: &[u8; 32], notes: &str) -> Vec<u8> {
    format!("{MESSAGE_PREFIX}\n{version}\n{}\n{notes}", to_hex(sha256)).into_bytes()
}

/// 秘密鍵（16進32バイト）で latest.json を作る（リリースの道具が使う）。
pub fn sign_manifest(
    secret_key: &str,
    version: Version,
    url: String,
    sha256: [u8; 32],
    notes: String,
) -> Result<Manifest, UpdateError> {
    let key = SigningKey::from_bytes(&from_hex(secret_key)?);
    let signature = key.sign(&signed_message(&version, &sha256, &notes)).to_bytes();
    Ok(Manifest { version, url, sha256, signature, notes })
}

/// 秘密鍵（16進）に対応する公開鍵（16進）。
pub fn public_key_of(secret_key: &str) -> Result<String, UpdateError> {
    Ok(to_hex(SigningKey::from_bytes(&from_hex(secret_key)?).verifying_key().as_bytes()))
}

/// ファイルの SHA-256（1MB ずつ読む）。
pub fn sha256_file(path: &Path) -> std::io::Result<[u8; 32]> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().into())
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn from_hex<const N: usize>(text: &str) -> Result<[u8; N], UpdateError> {
    let text = text.trim();
    let wrong = || UpdateError::Key(format!("{N} バイトの16進が必要です"));
    if text.len() != N * 2 || !text.is_ascii() {
        return Err(wrong());
    }
    let mut out = [0; N];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).map_err(|_| wrong())?;
    }
    Ok(out)
}
