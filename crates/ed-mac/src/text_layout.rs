//! CoreText による1行のシェイピングと、行レイアウトのキャッシュ。
//!
//! フォントフォールバック（日本語・絵文字）は CTLine に任せ、各 CTRun の実フォントを
//! `FontId` として登録する。座標はポイント単位、原点は行のベースライン左端。

use std::collections::HashMap;
use std::ptr::{self, NonNull};
use std::rc::Rc;

use objc2_core_foundation::{
    CFArray, CFAttributedString, CFDictionary, CFRange, CFRetained, CFString, CFType, CGPoint,
};
use objc2_core_graphics::CGGlyph;
use objc2_core_text::{
    CTFont, CTFontSymbolicTraits, CTFontUIFontType, CTLine, CTParagraphStyle, CTParagraphStyleSetting,
    CTParagraphStyleSpecifier, CTRun, kCTFontAttributeName, kCTParagraphStyleAttributeName,
};

use crate::long_line::CharWidths;
use crate::utf16::byte_to_utf16;

/// エディタのフォントサイズ（ポイント）。
pub const FONT_SIZE: f64 = 14.0;
/// 行の高さ = (ascent + descent + leading) × この係数。
const LINE_HEIGHT_FACTOR: f64 = 1.25;
/// タブ1つの幅（空白の数）。設定は M5。
const TAB_WIDTH: usize = 4;
/// 行レイアウトキャッシュの上限。超えたら全破棄する（M0 の簡易方式）。
const LAYOUT_CACHE_LIMIT: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FontId(pub u32);

pub struct FontEntry {
    pub font: CFRetained<CTFont>,
    pub is_color: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapedGlyph {
    pub font: FontId,
    pub glyph: CGGlyph,
    /// ベースライン左端からの位置（ポイント、x右・y上）。
    pub x: f64,
    pub y: f64,
}

pub struct LineLayout {
    line: CFRetained<CTLine>,
    text: String,
    pub glyphs: Vec<ShapedGlyph>,
}

impl LineLayout {
    /// 行内 UTF-8 バイト位置のキャレット x 座標（ポイント）。
    pub fn x_for_byte(&self, byte: usize) -> f64 {
        let index = byte_to_utf16(&self.text, byte) as isize;
        // SAFETY: CTLine は有効。secondary_offset に null を渡すのは許可されている。
        unsafe { self.line.offset_for_string_index(index, ptr::null_mut()) }
    }

    /// x 座標（ポイント）に最も近い文字境界の UTF-8 バイト位置。
    pub fn byte_for_x(&self, x: f64) -> usize {
        // SAFETY: CTLine は有効。
        let index = unsafe { self.line.string_index_for_position(CGPoint::new(x, 0.0)) };
        let index = usize::try_from(index).unwrap_or(0);
        crate::utf16::utf16_to_byte(&self.text, index)
    }
}

pub struct Shaper {
    attributes: CFRetained<CFDictionary<CFString, CFType>>,
    fonts: Vec<FontEntry>,
    cache: HashMap<String, Rc<LineLayout>>,
    pub line_height: f64,
    /// 行上端からベースラインまでの距離（ポイント）。
    pub baseline: f64,
    /// 半角1文字の幅（ポイント）。行番号の溝の幅と、長大行の塊の横位置の概算に使う。
    pub cell_width: f64,
    /// 全角1文字（CJK のフォールバックフォント）の幅（ポイント）。
    pub wide_width: f64,
}

impl Shaper {
    pub fn new() -> Self {
        // SAFETY: 引数はすべて有効な値。言語 None はシステム言語を意味する。
        let font = unsafe { CTFont::new_ui_font_for_language(CTFontUIFontType::UserFixedPitch, FONT_SIZE, None) }
            .expect("system fixed-pitch font must exist");
        // SAFETY: CTFont は有効。
        let (ascent, descent, leading) = unsafe { (font.ascent(), font.descent(), font.leading()) };
        // SAFETY: kCTFontAttributeName は CoreText が提供する静的な CFString。
        let key: &CFString = unsafe { kCTFontAttributeName };
        let attributes = CFDictionary::<CFString, CFType>::from_slices(&[key], &[font.as_ref()]);
        let natural_height = ascent + descent + leading;
        let line_height = (natural_height * LINE_HEIGHT_FACTOR).ceil();
        let mut shaper = Self {
            attributes,
            fonts: Vec::new(),
            cache: HashMap::new(),
            line_height,
            baseline: ((line_height - natural_height) / 2.0 + ascent).round(),
            cell_width: 0.0,
            wide_width: 0.0,
        };
        shaper.font_id(&font);
        // タブ幅は空白 TAB_WIDTH 文字分にする（CoreText の既定は 28pt 間隔）。
        let interval = shaper.shape(&" ".repeat(TAB_WIDTH)).x_for_byte(TAB_WIDTH);
        shaper.cell_width = interval / TAB_WIDTH as f64;
        shaper.wide_width = shaper.shape("あ").x_for_byte("あ".len());
        let style = tab_paragraph_style(interval);
        // SAFETY: 両キーとも CoreText が提供する静的な CFString。
        let keys: [&CFString; 2] = unsafe { [kCTFontAttributeName, kCTParagraphStyleAttributeName] };
        shaper.attributes = CFDictionary::from_slices(&keys, &[font.as_ref(), style.as_ref()]);
        shaper
    }

    /// 長大行の塊の横位置の見積もりに使う幅。
    pub fn char_widths(&self) -> CharWidths {
        CharWidths { half: self.cell_width, wide: self.wide_width }
    }

    pub fn font(&self, id: FontId) -> &FontEntry {
        &self.fonts[id.0 as usize]
    }

    /// 1行をシェイピングする（同じ内容ならキャッシュを返す）。
    pub fn layout(&mut self, text: &str) -> Rc<LineLayout> {
        if let Some(hit) = self.cache.get(text) {
            return Rc::clone(hit);
        }
        if self.cache.len() >= LAYOUT_CACHE_LIMIT {
            self.cache.clear();
        }
        let layout = Rc::new(self.shape(text));
        self.cache.insert(text.to_owned(), Rc::clone(&layout));
        layout
    }

    fn shape(&mut self, text: &str) -> LineLayout {
        let string = CFString::from_str(text);
        // SAFETY: string と attributes は有効な CF オブジェクト。
        let attributed = unsafe { CFAttributedString::new(None, Some(&string), Some(self.attributes.as_opaque())) }
            .expect("CFAttributedStringCreate must succeed for valid input");
        // SAFETY: attributed は有効。
        let line = unsafe { CTLine::with_attributed_string(&attributed) };
        // SAFETY: line は有効な CTLine。
        let runs = unsafe { line.glyph_runs() };
        // SAFETY: CTLineGetGlyphRuns の配列要素は CTRun である（CoreText の仕様）。
        let runs = unsafe { runs.cast_unchecked::<CTRun>() };
        let mut glyphs = Vec::new();
        for run in runs.iter() {
            self.collect_run(&run, &mut glyphs);
        }
        LineLayout { line, text: text.to_owned(), glyphs }
    }

    fn collect_run(&mut self, run: &CTRun, out: &mut Vec<ShapedGlyph>) {
        // SAFETY: run は有効な CTRun。
        let count = usize::try_from(unsafe { run.glyph_count() }).unwrap_or(0);
        if count == 0 {
            return;
        }
        let font = self.run_font(run);
        let mut ids: Vec<CGGlyph> = vec![0; count];
        let mut positions = vec![CGPoint::new(0.0, 0.0); count];
        let all = CFRange { location: 0, length: 0 };
        // SAFETY: バッファは count 要素分確保済みで、range.length=0 は全体を意味する。
        unsafe {
            run.glyphs(all, NonNull::new_unchecked(ids.as_mut_ptr()));
            run.positions(all, NonNull::new_unchecked(positions.as_mut_ptr()));
        }
        out.extend(ids.iter().zip(&positions).map(|(&glyph, pos)| ShapedGlyph { font, glyph, x: pos.x, y: pos.y }));
    }

    fn run_font(&mut self, run: &CTRun) -> FontId {
        // SAFETY: run は有効な CTRun。
        let attributes = unsafe { run.attributes() };
        // SAFETY: CTRun の属性辞書のキーは CFString、値は CFType。
        let attributes = unsafe { attributes.cast_unchecked::<CFString, CFType>() };
        // SAFETY: kCTFontAttributeName は CoreText が提供する静的な CFString。
        let key: &CFString = unsafe { kCTFontAttributeName };
        let font = attributes
            .get(key)
            .and_then(|value| value.downcast::<CTFont>().ok())
            .unwrap_or_else(|| self.fonts[0].font.clone());
        self.font_id(&font)
    }

    fn font_id(&mut self, font: &CFRetained<CTFont>) -> FontId {
        if let Some(index) = self.fonts.iter().position(|entry| entry.font == *font) {
            return FontId(index as u32);
        }
        // SAFETY: CTFont は有効。
        let traits = unsafe { font.symbolic_traits() };
        self.fonts
            .push(FontEntry { font: font.clone(), is_color: traits.contains(CTFontSymbolicTraits::TraitColorGlyphs) });
        FontId((self.fonts.len() - 1) as u32)
    }
}

/// 既定のタブ位置をなくし、`interval` ごとにタブを止める段落スタイル。
fn tab_paragraph_style(interval: f64) -> CFRetained<CTParagraphStyle> {
    let no_stops: CFRetained<CFArray<CFType>> = CFArray::empty();
    let stops_ptr: *const CFArray<CFType> = &*no_stops;
    let settings = [
        CTParagraphStyleSetting {
            spec: CTParagraphStyleSpecifier::TabStops,
            valueSize: size_of::<*const CFArray<CFType>>(),
            value: NonNull::from(&stops_ptr).cast(),
        },
        CTParagraphStyleSetting {
            spec: CTParagraphStyleSpecifier::DefaultTabInterval,
            valueSize: size_of::<f64>(),
            value: NonNull::from(&interval).cast(),
        },
    ];
    // SAFETY: 各設定の値は指定した型・大きさで、この呼び出しの間生きている（CoreText が複製する）。
    unsafe { CTParagraphStyle::new(settings.as_ptr(), settings.len()) }
}
