//! Markdown プレビューの参照先（画像とリンク）の書き換え（計算用スレッドで呼ぶ。画像のファイルを読む）。
//!
//! WebKit の描画プロセスはサンドボックスの中にあり、ローカルのファイルを読めない。読み取りの許可を
//! フォルダ全体に広げる代わりに、文書が参照する画像だけをここで読み、`data:` の URL にして埋め込む。
//! http(s) などスキームのある画像はそのまま残す（プレビューの Content-Security-Policy が読ませない）。
//! プレビューの HTML は一時ファイルとして読ませるので、相対パスのリンクは文書のフォルダからの file URL にする。

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// 埋め込む画像1つの大きさの上限（超えたら埋め込まず、壊れた画像として出す）。
pub const MAX_IMAGE_BYTES: u64 = 16 * 1024 * 1024;
/// 1つの文書に埋め込む画像の合計（base64 にした後、同じ画像を何度使ってもその都度数える）の上限。
pub const MAX_TOTAL_IMAGE_BYTES: usize = 64 * 1024 * 1024;

/// 1つの文書の画像を埋め込む。同じ参照先は1回だけ読む。
pub struct ImageEmbedder<'a> {
    base_dir: Option<&'a Path>,
    cache: HashMap<String, Option<String>>,
    total: usize,
    limit: usize,
}

impl<'a> ImageEmbedder<'a> {
    pub fn new(base_dir: Option<&'a Path>) -> Self {
        Self::with_limit(base_dir, MAX_TOTAL_IMAGE_BYTES)
    }

    fn with_limit(base_dir: Option<&'a Path>, limit: usize) -> Self {
        Self { base_dir, cache: HashMap::new(), total: 0, limit }
    }

    /// 画像の参照先 `dest` を `data:` の URL にする。ローカルの画像でない・読めない・大きすぎる・
    /// 合計が上限を超える時は `None`。
    pub fn embed(&mut self, dest: &str) -> Option<String> {
        let base_dir = self.base_dir;
        let url = self.cache.entry(dest.to_owned()).or_insert_with(|| read_data_url(dest, base_dir)).as_ref()?;
        let total = self.total + url.len();
        (total <= self.limit).then(|| {
            self.total = total;
            url.clone()
        })
    }
}

fn read_data_url(dest: &str, base_dir: Option<&Path>) -> Option<String> {
    let path = resolve(dest, base_dir)?;
    let mime = mime_type(&path)?;
    // 普通のファイルだけを開く（名前付きパイプなどを開くと止まるため）。
    let metadata = fs::metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(&path).ok()?.take(MAX_IMAGE_BYTES).read_to_end(&mut bytes).ok()?;
    Some(format!("data:{mime};base64,{}", base64(&bytes)))
}

/// リンクの参照先 `dest` が相対パス・絶対パスなら、文書のフォルダから解決した file URL（`#…` は残す）。
/// ページ内（`#…` だけ）とスキームのある URL は `None`（そのまま使う）。
pub fn link_url(dest: &str, base_dir: Option<&Path>) -> Option<String> {
    if dest.starts_with('#') {
        return None;
    }
    let path = resolve(dest, base_dir)?;
    let fragment = dest.find('#').map_or("", |at| &dest[at..]);
    Some(format!("file://{}{fragment}", percent_encode_path(&path.to_string_lossy())))
}

/// パスを URL の中に書ける形にする（英数字と `/-._~` 以外を `%XX` に）。
fn percent_encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// 参照先をファイルのパスにする。`file://` と絶対パスはそのまま、相対パスは `base_dir` から。
/// `%XX` は戻し、`?`・`#` から後ろは捨てる。ほかのスキームは `None`。
pub fn resolve(dest: &str, base_dir: Option<&Path>) -> Option<PathBuf> {
    let dest = dest.split(['?', '#']).next().unwrap_or_default();
    let (dest, from_file_url) = match dest.get(..7) {
        Some(prefix) if prefix.eq_ignore_ascii_case("file://") => (&dest[7..], true),
        _ => (dest, false),
    };
    if dest.is_empty() || (!from_file_url && has_scheme(dest)) {
        return None;
    }
    let path = PathBuf::from(percent_decode(dest)?);
    if path.is_absolute() { Some(path) } else { base_dir.map(|dir| dir.join(path)) }
}

/// `https:`・`data:` のようにスキームで始まるか（`C:` のような1文字は Mac では来ないので区別しない）。
fn has_scheme(dest: &str) -> bool {
    let Some((scheme, _)) = dest.split_once(':') else { return false };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| char::from(b).to_digit(16);
        match (bytes[i], bytes.get(i + 1).copied().and_then(hex), bytes.get(i + 2).copied().and_then(hex)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                i += 3;
            }
            (byte, ..) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// 拡張子から画像の MIME 型。画像でなければ `None`（画像以外のファイルは埋め込まない）。
fn mime_type(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "heic" => "image/heic",
        "avif" => "image/avif",
        "tif" | "tiff" => "image/tiff",
        _ => return None,
    })
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            let sextet = (n >> (18 - 6 * i)) & 0x3f;
            out.push(if i <= chunk.len() { char::from(ALPHABET[sextet as usize]) } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard_padding() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xff, 0xfe, 0xfd]), "//79");
    }

    #[test]
    fn relative_absolute_and_file_urls_become_paths() {
        let base = Some(Path::new("/docs"));
        assert_eq!(resolve("img/a.png", base), Some(PathBuf::from("/docs/img/a.png")));
        assert_eq!(resolve("./a%20b.png?x=1#y", base), Some(PathBuf::from("/docs/./a b.png")));
        assert_eq!(resolve("/abs/a.png", None), Some(PathBuf::from("/abs/a.png")));
        assert_eq!(resolve("file:///abs/%E7%94%BB.png", None), Some(PathBuf::from("/abs/画.png")));
        assert_eq!(resolve("img/a.png", None), None, "an untitled document has no folder");
        assert_eq!(resolve("https://example.com/a.png", base), None);
        assert_eq!(resolve("data:image/png;base64,AA", base), None);
        assert_eq!(resolve("", base), None);
    }

    #[test]
    fn local_images_are_embedded_and_other_files_are_not() {
        let dir = std::env::temp_dir().join(format!("ed-mac-md-images-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("dir.png")).unwrap();
        std::fs::write(dir.join("a.png"), b"foo").unwrap();
        std::fs::write(dir.join("a.txt"), b"foo").unwrap();
        let mut embedder = ImageEmbedder::new(Some(&dir));
        assert_eq!(embedder.embed("a.png").as_deref(), Some("data:image/png;base64,Zm9v"));
        assert_eq!(embedder.embed("a.txt"), None, "not an image");
        assert_eq!(embedder.embed("missing.png"), None);
        assert_eq!(embedder.embed("dir.png"), None, "not a regular file");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_total_of_embedded_images_is_capped_and_repeats_are_counted() {
        let dir = std::env::temp_dir().join(format!("ed-mac-md-cap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.png"), b"foo").unwrap();
        let one = "data:image/png;base64,Zm9v".len();
        let mut embedder = ImageEmbedder::with_limit(Some(&dir), 2 * one);
        assert!(embedder.embed("a.png").is_some());
        std::fs::remove_file(dir.join("a.png")).unwrap();
        assert!(embedder.embed("a.png").is_some(), "the second use comes from the cache");
        assert_eq!(embedder.embed("a.png"), None, "the third would exceed the total");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn relative_links_become_file_urls_and_others_stay() {
        let base = Some(Path::new("/my docs"));
        assert_eq!(link_url("other.md#part", base).as_deref(), Some("file:///my%20docs/other.md#part"));
        assert_eq!(link_url("a%20b.md", base).as_deref(), Some("file:///my%20docs/a%20b.md"));
        assert_eq!(link_url("#part", base), None, "in-page links stay relative to the page");
        assert_eq!(link_url("https://example.com", base), None);
        assert_eq!(link_url("mailto:a@example.com", base), None);
    }
}
