//! CoreText による1行のシェイピングと、行レイアウトのキャッシュ。
//!
//! フォントフォールバック（日本語・絵文字）は CTLine に任せ、各 CTRun の実フォントを
//! `FontId` として登録する。座標はポイント単位、原点は行のベースライン左端。

use std::collections::HashMap;
use std::ptr::{self, NonNull};
use std::rc::Rc;

use objc2_core_foundation::{
    CFArray, CFAttributedString, CFDictionary, CFIndex, CFRange, CFRetained, CFString, CFType, CGPoint,
};
use objc2_core_graphics::CGGlyph;
use objc2_core_text::{
    CTFont, CTFontSymbolicTraits, CTFontUIFontType, CTLine, CTParagraphStyle, CTParagraphStyleSetting,
    CTParagraphStyleSpecifier, CTRun, kCTFontAttributeName, kCTParagraphStyleAttributeName,
};

use crate::long_line::CharWidths;
use crate::utf16::byte_to_utf16;

/// エディタのフォント（設定の `font_face`・`font_size`・`tab_size`）。
#[derive(Clone, Debug, PartialEq)]
pub struct FontSpec {
    /// 空ならシステムの等幅フォント。
    pub face: String,
    pub size: f64,
    /// タブ1つの幅（空白の数）。
    pub tab_size: usize,
}

impl Default for FontSpec {
    fn default() -> Self {
        let settings = crate::settings::Settings::default();
        Self { face: settings.font_face, size: settings.font_size, tab_size: settings.tab_size }
    }
}
/// 行の高さ = (ascent + descent + leading) × この係数。
const LINE_HEIGHT_FACTOR: f64 = 1.25;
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
    /// このグリフになった文字の、行の文字列での UTF-8 バイト位置（色分けを引く）。
    pub byte: usize,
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
    /// 指定のフォントが見つからず、システムの等幅フォントにした。
    pub missing_face: bool,
}

fn system_fixed_pitch(size: f64) -> CFRetained<CTFont> {
    // SAFETY: 引数はすべて有効な値。言語 None はシステム言語を意味する。
    unsafe { CTFont::new_ui_font_for_language(CTFontUIFontType::UserFixedPitch, size, None) }
        .expect("system fixed-pitch font must exist")
}

/// 名前（ファミリー名・フルネーム・PostScript 名）で指定したフォント。CoreText は見つからない名前にも
/// 代わりのフォントを返すので、返ったフォントの名前が指定と合う時だけ使う。
fn named_font(face: &str, size: f64) -> Option<CFRetained<CTFont>> {
    let name = CFString::from_str(face);
    // SAFETY: 名前は有効な CFString。matrix は null（単位行列）。
    let font = unsafe { CTFont::with_name(&name, size, ptr::null()) };
    // SAFETY: CTFont は有効。
    let names = unsafe { [font.family_name(), font.full_name(), font.post_script_name()] };
    names.iter().any(|n| n.to_string().eq_ignore_ascii_case(face)).then_some(font)
}

impl Shaper {
    pub fn new(spec: &FontSpec) -> Self {
        let named = (!spec.face.is_empty()).then(|| named_font(&spec.face, spec.size)).flatten();
        let missing_face = !spec.face.is_empty() && named.is_none();
        let font = named.unwrap_or_else(|| system_fixed_pitch(spec.size));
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
            missing_face,
        };
        shaper.font_id(&font);
        // タブ幅は空白 tab_size 文字分にする（CoreText の既定は 28pt 間隔）。
        let tab_size = spec.tab_size.max(1);
        let interval = shaper.shape(&" ".repeat(tab_size)).x_for_byte(tab_size);
        shaper.cell_width = interval / tab_size as f64;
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
        let bytes = utf16_byte_table(text);
        for run in runs.iter() {
            self.collect_run(&run, &bytes, &mut glyphs);
        }
        LineLayout { line, text: text.to_owned(), glyphs }
    }

    fn collect_run(&mut self, run: &CTRun, bytes: &[usize], out: &mut Vec<ShapedGlyph>) {
        // SAFETY: run は有効な CTRun。
        let count = usize::try_from(unsafe { run.glyph_count() }).unwrap_or(0);
        if count == 0 {
            return;
        }
        let font = self.run_font(run);
        let mut ids: Vec<CGGlyph> = vec![0; count];
        let mut positions = vec![CGPoint::new(0.0, 0.0); count];
        let mut indices: Vec<CFIndex> = vec![0; count];
        let all = CFRange { location: 0, length: 0 };
        // SAFETY: バッファは count 要素分確保済みで、range.length=0 は全体を意味する。
        unsafe {
            run.glyphs(all, NonNull::new_unchecked(ids.as_mut_ptr()));
            run.positions(all, NonNull::new_unchecked(positions.as_mut_ptr()));
            run.string_indices(all, NonNull::new_unchecked(indices.as_mut_ptr()));
        }
        let byte_of = |index: CFIndex| usize::try_from(index).ok().and_then(|i| bytes.get(i).copied()).unwrap_or(0);
        out.extend(ids.iter().zip(&positions).zip(&indices).map(|((&glyph, pos), &index)| ShapedGlyph {
            font,
            glyph,
            x: pos.x,
            y: pos.y,
            byte: byte_of(index),
        }));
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

/// UTF-16 の位置 → UTF-8 のバイト位置の表（サロゲートの後半は前半と同じ文字の位置）。
fn utf16_byte_table(text: &str) -> Vec<usize> {
    let mut table = Vec::with_capacity(text.len() + 1);
    for (byte, c) in text.char_indices() {
        table.extend(std::iter::repeat_n(byte, c.len_utf16()));
    }
    table.push(text.len());
    table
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
