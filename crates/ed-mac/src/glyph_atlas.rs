//! グリフアトラス: CoreGraphics でグリフを1つずつラスタライズし、Metal テクスチャへ詰める。
//!
//! 形式は BGRA8（乗算済みアルファ）。マスクグリフは白で描いてアルファだけ使い、
//! カラーグリフ（絵文字）は色ごと使う。詰め方は棚（shelf）方式。

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{self, NonNull};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_core_foundation::{CFRetained, CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextGetBytesPerRow, CGBitmapContextGetData, CGColorSpace, CGContext, CGGlyph,
    CGImageAlphaInfo, CGImageByteOrderInfo,
};
use objc2_core_text::{CTFont, CTFontOrientation};
use objc2_metal::{MTLDevice, MTLOrigin, MTLPixelFormat, MTLRegion, MTLSize, MTLTexture, MTLTextureDescriptor};

use crate::text_layout::FontId;

/// アトラスの一辺（テクセル）。M0 は固定サイズで、満杯になったら作り直す。
pub const ATLAS_SIZE: usize = 2048;
/// グリフ周囲の余白（ピクセル）。アンチエイリアスのにじみ用。
const GLYPH_PADDING: f64 = 1.0;
const BYTES_PER_PIXEL: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlyphKey {
    pub font: FontId,
    pub glyph: CGGlyph,
}

/// アトラス内のグリフ。座標はデバイスピクセル。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtlasGlyph {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// ペン位置からビットマップ左端までの距離。
    pub left: i32,
    /// ベースラインからビットマップ上端までの距離（上向き正）。
    pub top: i32,
    pub is_color: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AtlasError {
    /// 空きがない。呼び出し側は `reset` してフレームを組み直す。
    Full,
}

pub struct GlyphAtlas {
    texture: Retained<ProtocolObject<dyn MTLTexture>>,
    color_space: CFRetained<CGColorSpace>,
    /// `None` は空白など描画不要なグリフ。
    entries: HashMap<GlyphKey, Option<AtlasGlyph>>,
    scale: f64,
    shelf_x: usize,
    shelf_y: usize,
    shelf_height: usize,
}

impl GlyphAtlas {
    pub fn new(device: &ProtocolObject<dyn MTLDevice>, scale: f64) -> Self {
        // SAFETY: 有効なピクセル形式とサイズ。
        let descriptor = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                MTLPixelFormat::BGRA8Unorm,
                ATLAS_SIZE,
                ATLAS_SIZE,
                false,
            )
        };
        let texture = device.newTextureWithDescriptor(&descriptor).expect("failed to allocate glyph atlas texture");
        let color_space = CGColorSpace::new_device_rgb().expect("device RGB color space must exist");
        Self { texture, color_space, entries: HashMap::new(), scale, shelf_x: 0, shelf_y: 0, shelf_height: 0 }
    }

    pub fn texture(&self) -> &ProtocolObject<dyn MTLTexture> {
        &self.texture
    }

    /// 内容を捨てて空にする。倍率が変わった時やアトラスが満杯の時に使う。
    pub fn reset(&mut self, scale: f64) {
        self.entries.clear();
        self.scale = scale;
        self.shelf_x = 0;
        self.shelf_y = 0;
        self.shelf_height = 0;
    }

    pub fn get_or_insert(
        &mut self,
        key: GlyphKey,
        font: &CTFont,
        is_color: bool,
    ) -> Result<Option<AtlasGlyph>, AtlasError> {
        if let Some(entry) = self.entries.get(&key) {
            return Ok(*entry);
        }
        let entry = self.rasterize(key.glyph, font, is_color)?;
        self.entries.insert(key, entry);
        Ok(entry)
    }

    fn rasterize(&mut self, glyph: CGGlyph, font: &CTFont, is_color: bool) -> Result<Option<AtlasGlyph>, AtlasError> {
        let mut glyph_id = glyph;
        // SAFETY: glyph_id は1要素の有効なポインタ。個別矩形は不要なので null。
        let bounds = unsafe {
            font.bounding_rects_for_glyphs(CTFontOrientation::Default, NonNull::from(&mut glyph_id), ptr::null_mut(), 1)
        };
        if bounds.size.width <= 0.0 || bounds.size.height <= 0.0 {
            return Ok(None);
        }
        let s = self.scale;
        let left = (bounds.origin.x * s - GLYPH_PADDING).floor();
        let bottom = (bounds.origin.y * s - GLYPH_PADDING).floor();
        let right = ((bounds.origin.x + bounds.size.width) * s + GLYPH_PADDING).ceil();
        let top = ((bounds.origin.y + bounds.size.height) * s + GLYPH_PADDING).ceil();
        let width = (right - left) as usize;
        let height = (top - bottom) as usize;
        let (x, y) = self.allocate(width, height)?;

        let context = self.bitmap_context(width, height);
        CGContext::scale_ctm(Some(&context), s, s);
        let mut position = CGPoint::new(-left / s, -bottom / s);
        // SAFETY: glyph_id と position は1要素の有効なポインタ、context は有効。
        unsafe {
            font.draw_glyphs(NonNull::from(&mut glyph_id), NonNull::from(&mut position), 1, &context);
        }
        self.upload(&context, x, y, width, height);

        Ok(Some(AtlasGlyph {
            x: x as u32,
            y: y as u32,
            width: width as u32,
            height: height as u32,
            left: left as i32,
            top: top as i32,
            is_color,
        }))
    }

    /// 棚方式で領域を確保する。
    fn allocate(&mut self, width: usize, height: usize) -> Result<(usize, usize), AtlasError> {
        if width > ATLAS_SIZE || height > ATLAS_SIZE {
            return Err(AtlasError::Full);
        }
        if self.shelf_x + width > ATLAS_SIZE {
            self.shelf_y += self.shelf_height;
            self.shelf_x = 0;
            self.shelf_height = 0;
        }
        if self.shelf_y + height > ATLAS_SIZE {
            return Err(AtlasError::Full);
        }
        let origin = (self.shelf_x, self.shelf_y);
        self.shelf_x += width;
        self.shelf_height = self.shelf_height.max(height);
        Ok(origin)
    }

    fn bitmap_context(&self, width: usize, height: usize) -> CFRetained<CGContext> {
        let info = CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;
        // SAFETY: data に null を渡すと CoreGraphics がゼロ初期化済みのバッファを確保する。
        let context = unsafe {
            CGBitmapContextCreate(
                ptr::null_mut(),
                width,
                height,
                8,
                width * BYTES_PER_PIXEL,
                Some(&self.color_space),
                info,
            )
        }
        .expect("CGBitmapContextCreate failed for glyph bitmap");
        let full = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(width as CGFloat, height as CGFloat));
        CGContext::clear_rect(Some(&context), full);
        CGContext::set_rgb_fill_color(Some(&context), 1.0, 1.0, 1.0, 1.0);
        CGContext::set_should_antialias(Some(&context), true);
        CGContext::set_should_smooth_fonts(Some(&context), false);
        context
    }

    fn upload(&self, context: &CGContext, x: usize, y: usize, width: usize, height: usize) {
        let data = CGBitmapContextGetData(Some(context));
        let Some(data) = NonNull::new(data.cast::<c_void>()) else {
            return;
        };
        let region = MTLRegion { origin: MTLOrigin { x, y, z: 0 }, size: MTLSize { width, height, depth: 1 } };
        let bytes_per_row = CGBitmapContextGetBytesPerRow(Some(context));
        // SAFETY: data は width×height の BGRA ビットマップで、region はテクスチャ内に収まる。
        unsafe {
            self.texture.replaceRegion_mipmapLevel_withBytes_bytesPerRow(region, 0, data, bytes_per_row);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelf_allocator_wraps_rows_and_reports_full() {
        let Some(device) = objc2_metal::MTLCreateSystemDefaultDevice() else {
            return; // GPU のない CI 環境ではスキップ
        };
        let mut atlas = GlyphAtlas::new(&device, 2.0);
        assert_eq!(atlas.allocate(1000, 10), Ok((0, 0)));
        assert_eq!(atlas.allocate(1000, 20), Ok((1000, 0)));
        assert_eq!(atlas.allocate(100, 5), Ok((0, 20)));
        assert_eq!(atlas.allocate(10, ATLAS_SIZE), Err(AtlasError::Full));
        atlas.reset(1.0);
        assert_eq!(atlas.allocate(10, 10), Ok((0, 0)));
    }
}
