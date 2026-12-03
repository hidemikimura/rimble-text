//! 1フレーム分の描画命令（矩形インスタンス列）を組み立てる。可視行だけを触る。

use crate::glyph_atlas::{AtlasError, GlyphAtlas, GlyphKey};
use crate::renderer::{Instance, KIND_COLOR_GLYPH, KIND_MASK_GLYPH, KIND_SOLID};
use crate::scratch_buffer::{DisplayLine, ScratchBuffer};
use crate::text_layout::{LineLayout, Shaper};
use crate::viewport::Viewport;

/// テキスト領域左端の余白（ポイント）。
pub const TEXT_LEFT: f64 = 8.0;
/// キャレットの幅（ポイント）。
const CARET_WIDTH: f64 = 1.5;
/// 未確定文字列の下線の太さ（ポイント）。変換中の文節は太くする。
const UNDERLINE_THIN: f64 = 1.0;
const UNDERLINE_THICK: f64 = 2.0;
/// ベースラインから下線までの距離（ポイント）。
const UNDERLINE_OFFSET: f64 = 3.0;

pub const BACKGROUND: [f64; 4] = [0.13, 0.14, 0.16, 1.0];
const TEXT_COLOR: [f32; 4] = [0.86, 0.87, 0.89, 1.0];
const CARET_COLOR: [f32; 4] = [0.98, 0.80, 0.30, 1.0];
const CURRENT_LINE_COLOR: [f32; 4] = [1.0, 1.0, 1.0, 0.05];
const UNDERLINE_COLOR: [f32; 4] = [0.86, 0.87, 0.89, 0.9];

pub struct SceneInput<'a> {
    pub buffer: &'a ScratchBuffer,
    pub viewport: &'a Viewport,
    pub scale: f64,
    pub view_width: f64,
}

/// 可視行のグリフ・キャレット・未確定文字列の下線を並べる。
///
/// アトラスが満杯なら `Err` を返す。呼び出し側はアトラスを作り直してから再試行する。
pub fn build(shaper: &mut Shaper, atlas: &mut GlyphAtlas, input: &SceneInput<'_>) -> Result<Vec<Instance>, AtlasError> {
    let mut out = Vec::new();
    let buffer = input.buffer;
    let cursor = buffer.cursor();
    for line in input.viewport.visible_lines(buffer.line_count()) {
        let Some(display) = buffer.display_line(line) else { continue };
        let top = input.viewport.line_top(line);
        let layout = shaper.layout(&display.text);
        if line == cursor.line {
            out.push(rect(input.scale, 0.0, top, input.view_width, shaper.line_height, CURRENT_LINE_COLOR));
        }
        push_glyphs(&mut out, shaper, atlas, &layout, top, input.scale)?;
        push_underlines(&mut out, &layout, &display, top + shaper.baseline, input.scale);
        if line == cursor.line {
            let x = TEXT_LEFT + layout.x_for_byte(buffer.caret_display_byte());
            out.push(rect(input.scale, x, top, CARET_WIDTH, shaper.line_height, CARET_COLOR));
        }
    }
    Ok(out)
}

fn push_glyphs(
    out: &mut Vec<Instance>,
    shaper: &Shaper,
    atlas: &mut GlyphAtlas,
    layout: &LineLayout,
    top: f64,
    scale: f64,
) -> Result<(), AtlasError> {
    let baseline = top + shaper.baseline;
    for glyph in &layout.glyphs {
        let font = shaper.font(glyph.font);
        let key = GlyphKey { font: glyph.font, glyph: glyph.glyph };
        let Some(entry) = atlas.get_or_insert(key, &font.font, font.is_color)? else { continue };
        let pen_x = ((TEXT_LEFT + glyph.x) * scale).round();
        let pen_y = ((baseline - glyph.y) * scale).round();
        out.push(Instance {
            pos: [(pen_x + f64::from(entry.left)) as f32, (pen_y - f64::from(entry.top)) as f32],
            size: [entry.width as f32, entry.height as f32],
            uv_pos: [entry.x as f32, entry.y as f32],
            uv_size: [entry.width as f32, entry.height as f32],
            color: TEXT_COLOR,
            kind: if entry.is_color { KIND_COLOR_GLYPH } else { KIND_MASK_GLYPH },
            _pad: [0; 3],
        });
    }
    Ok(())
}

fn push_underlines(out: &mut Vec<Instance>, layout: &LineLayout, display: &DisplayLine, baseline: f64, scale: f64) {
    let y = baseline + UNDERLINE_OFFSET;
    if let Some(marked) = &display.marked {
        let x0 = layout.x_for_byte(marked.start);
        let x1 = layout.x_for_byte(marked.end);
        out.push(rect(scale, TEXT_LEFT + x0, y, x1 - x0, UNDERLINE_THIN, UNDERLINE_COLOR));
    }
    if let Some(selected) = &display.marked_selected {
        let x0 = layout.x_for_byte(selected.start);
        let x1 = layout.x_for_byte(selected.end);
        out.push(rect(scale, TEXT_LEFT + x0, y, x1 - x0, UNDERLINE_THICK, UNDERLINE_COLOR));
    }
}

/// ポイント座標の矩形を、ピクセル境界に合わせた単色インスタンスにする。
fn rect(scale: f64, x: f64, y: f64, width: f64, height: f64, color: [f32; 4]) -> Instance {
    let x0 = (x * scale).round();
    let y0 = (y * scale).round();
    let x1 = ((x + width) * scale).round().max(x0 + 1.0);
    let y1 = ((y + height) * scale).round().max(y0 + 1.0);
    Instance {
        pos: [x0 as f32, y0 as f32],
        size: [(x1 - x0) as f32, (y1 - y0) as f32],
        color,
        kind: KIND_SOLID,
        ..Instance::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_snaps_to_pixels_and_keeps_minimum_size() {
        let r = rect(2.0, 1.2, 3.0, 0.1, 0.1, CARET_COLOR);
        assert_eq!(r.pos, [2.0, 6.0]);
        assert_eq!(r.size, [1.0, 1.0]);
        assert_eq!(r.kind, KIND_SOLID);
    }
}
