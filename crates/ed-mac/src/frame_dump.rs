//! デバッグビルド専用: 描画結果を BMP に書き出す（画面を見ずに描画を検証するため）。
//!
//! `RIMBLE_DUMP_FRAME=/path/to/frame.bmp` で描いたフレームを毎回そのファイルに上書きする。
//! `RIMBLE_DEMO_MARKED=1` で未確定文字列（IME 変換中）を模擬した状態から始める。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;

use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLOrigin, MTLRegion, MTLSize, MTLTexture};

pub const DUMP_FRAME_ENV: &str = "RIMBLE_DUMP_FRAME";
pub const DEMO_MARKED_ENV: &str = "RIMBLE_DEMO_MARKED";

const BMP_HEADER_SIZE: u32 = 14 + 40;
const BYTES_PER_PIXEL: usize = 4;

pub fn dump_path() -> Option<PathBuf> {
    std::env::var_os(DUMP_FRAME_ENV).map(PathBuf::from)
}

/// BGRA8 テクスチャを読み戻して BMP（32bit, トップダウン）で保存する。
pub fn write_texture(texture: &ProtocolObject<dyn MTLTexture>, path: &Path) -> io::Result<()> {
    let width = texture.width();
    let height = texture.height();
    let row = width * BYTES_PER_PIXEL;
    let mut pixels = vec![0u8; row * height];
    let region = MTLRegion { origin: MTLOrigin { x: 0, y: 0, z: 0 }, size: MTLSize { width, height, depth: 1 } };
    // SAFETY: pixels は row×height バイトで、region はテクスチャ全体。GPU 完了後に呼ぶこと。
    unsafe {
        texture.getBytes_bytesPerRow_fromRegion_mipmapLevel(
            NonNull::new_unchecked(pixels.as_mut_ptr().cast()),
            row,
            region,
            0,
        );
    }
    fs::write(path, encode_bmp(width as u32, height as u32, &pixels))
}

fn encode_bmp(width: u32, height: u32, bgra: &[u8]) -> Vec<u8> {
    let image_size = bgra.len() as u32;
    let mut out = Vec::with_capacity(BMP_HEADER_SIZE as usize + bgra.len());
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(BMP_HEADER_SIZE + image_size).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&BMP_HEADER_SIZE.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(-(height as i32)).to_le_bytes()); // 負 = トップダウン
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&image_size.to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(bgra);
    out
}

/// 描画確認用の状態: サンプル文書、選択範囲、2つ目のカーソル、変換中の未確定文字列。
pub fn fill_demo(tab: &mut crate::workspace::Tab) {
    use ed_core::{AddBuffer, Buffer, Selection, Selections, Text};

    let content = crate::sample_text::sample_lines().join("\n");
    let mut add = AddBuffer::new();
    let text = Text::from_str(&content, &mut add);
    let caret = text.line_start(1) + 6;
    let selected = text.line_start(3)..text.line_start(3) + 11;
    let second = text.line_start(4) + 4;
    tab.document.buffer = Buffer::new(text, add);
    tab.view.selections = Selections::from_vec(
        vec![Selection::caret(caret), Selection::new(selected.start, selected.end), Selection::caret(second)],
        0,
    );
    tab.view.marked = Some(crate::ime::MarkedText::new("にほんごにゅうりょく".into(), 0..4));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bmp_header_describes_top_down_32bit_image() {
        let bmp = encode_bmp(2, 1, &[0; 8]);
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(bmp.len(), 54 + 8);
        assert_eq!(i32::from_le_bytes(bmp[22..26].try_into().unwrap()), -1);
        assert_eq!(u16::from_le_bytes(bmp[28..30].try_into().unwrap()), 32);
    }
}
