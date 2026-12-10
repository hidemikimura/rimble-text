//! 1フレーム分の描画命令（矩形インスタンス列）を組み立てる。可視行だけを触る。
//!
//! 重ね順（後に積んだものが上）: テキスト領域（現在行・選択・文字・キャレット）→ 行番号の溝 → タブバー
//! → ステータスバー。溝とタブバー・ステータスバーは不透明なので、横・縦にスクロールしたテキストを覆い隠す。

use std::ops::Range;

use ed_core::{Selection, Text};

use crate::color_scheme::Colors;
use crate::glyph_atlas::{AtlasError, GlyphAtlas, GlyphKey};
use crate::ime::{DisplayLine, ImeDocument};
use crate::long_line;
use crate::palette::PaletteState;
use crate::renderer::{Instance, KIND_COLOR_GLYPH, KIND_MASK_GLYPH, KIND_SOLID};
use crate::scene_chrome;
use crate::status_bar::STATUS_BAR_HEIGHT;
use crate::tab_bar::TAB_BAR_HEIGHT;
use crate::text_layout::{LineLayout, Shaper};
use crate::utf16::utf16_to_byte;
use crate::workspace::{Tab, Workspace};

/// テキスト領域の上端（タブバーの下）。
pub const TEXT_TOP: f64 = TAB_BAR_HEIGHT;
/// 行番号の溝の左右の余白と、溝とテキストの間隔（ポイント）。
const GUTTER_PAD_LEFT: f64 = 12.0;
const GUTTER_PAD_RIGHT: f64 = 10.0;
const TEXT_PAD_LEFT: f64 = 6.0;
/// 行番号の最小桁数。
const MIN_GUTTER_DIGITS: usize = 3;
const CARET_WIDTH: f64 = 1.5;
const UNDERLINE_THIN: f64 = 1.0;
const UNDERLINE_THICK: f64 = 2.0;
/// ベースラインから下線までの距離。
const UNDERLINE_OFFSET: f64 = 3.0;

/// ビュー全体の配置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub width: f64,
    pub height: f64,
    pub gutter_width: f64,
    /// ステータスバーの上に開いているパネル（検索バー）の高さ。0 なら閉じている。
    pub panel_height: f64,
    /// タブ列（左端・タブの幅・横スクロール量）。
    pub tabs: crate::tab_bar::TabStrip,
}

impl Geometry {
    pub fn new(width: f64, height: f64, line_count: usize, digit_width: f64) -> Self {
        let digits = line_count.max(1).ilog10() as usize + 1;
        let gutter_width =
            (digits.max(MIN_GUTTER_DIGITS) as f64 * digit_width + GUTTER_PAD_LEFT + GUTTER_PAD_RIGHT).ceil();
        Self {
            width,
            height,
            gutter_width,
            panel_height: 0.0,
            tabs: crate::tab_bar::TabStrip::new(crate::tab_bar::TABS_LEFT, crate::tab_bar::DEFAULT_TAB_WIDTH),
        }
    }

    pub fn with_panel(self, panel_height: f64) -> Self {
        Self { panel_height, ..self }
    }

    pub fn with_tabs(self, tabs: crate::tab_bar::TabStrip) -> Self {
        Self { tabs, ..self }
    }

    /// パネルの上端（ビュー座標）。
    pub fn panel_top(&self) -> f64 {
        (self.height - STATUS_BAR_HEIGHT - self.panel_height).max(0.0)
    }

    /// 行内 x = 0（横スクロールなし）のビュー座標。
    pub fn text_left(&self) -> f64 {
        self.gutter_width + TEXT_PAD_LEFT
    }

    /// テキスト領域の大きさ（Viewport に渡す）。
    pub fn text_area_size(&self) -> (f64, f64) {
        ((self.width - self.text_left()).max(0.0), (self.panel_top() - TEXT_TOP).max(0.0))
    }

    pub fn gutter_number_right(&self) -> f64 {
        self.gutter_width - GUTTER_PAD_RIGHT
    }
}

/// インスタンス列を積む道具。座標はポイントで受け取り、ピクセルに丸めて積む。
pub struct Painter<'a> {
    pub out: Vec<Instance>,
    pub shaper: &'a mut Shaper,
    pub atlas: &'a mut GlyphAtlas,
    pub scale: f64,
    pub geometry: Geometry,
    pub colors: &'a Colors,
}

impl Painter<'_> {
    pub fn rect(&mut self, x: f64, y: f64, width: f64, height: f64, color: [f32; 4]) {
        self.out.push(rect(self.scale, x, y, width, height, color));
    }

    /// 1行分のグリフを積む。`x` は行頭、`top` は行の上端。`max_width` を超えるグリフは省く。
    pub fn glyphs(
        &mut self,
        layout: &LineLayout,
        x: f64,
        top: f64,
        color: [f32; 4],
        max_width: f64,
    ) -> Result<(), AtlasError> {
        self.colored_glyphs(layout, x, top, max_width, |_| color)
    }

    /// `glyphs` と同じだが、文字の色をグリフの文字の位置（行の文字列のバイト位置）から決める。
    pub fn colored_glyphs(
        &mut self,
        layout: &LineLayout,
        x: f64,
        top: f64,
        max_width: f64,
        mut color_at: impl FnMut(usize) -> [f32; 4],
    ) -> Result<(), AtlasError> {
        let baseline = top + self.shaper.baseline;
        // 左へ見えなくなったグリフは積まない（長大行の塊は数千文字ある）。幅の広いグリフの分だけ余裕を見る。
        let min_x = -self.shaper.line_height * 2.0;
        for glyph in &layout.glyphs {
            if glyph.x >= max_width || x + glyph.x > self.geometry.width {
                break;
            }
            if x + glyph.x < min_x {
                continue;
            }
            let font = self.shaper.font(glyph.font);
            let key = GlyphKey { font: glyph.font, glyph: glyph.glyph };
            let Some(entry) = self.atlas.get_or_insert(key, &font.font, font.is_color)? else { continue };
            let pen_x = ((x + glyph.x) * self.scale).round();
            let pen_y = ((baseline - glyph.y) * self.scale).round();
            self.out.push(Instance {
                pos: [(pen_x + f64::from(entry.left)) as f32, (pen_y - f64::from(entry.top)) as f32],
                size: [entry.width as f32, entry.height as f32],
                uv_pos: [entry.x as f32, entry.y as f32],
                uv_size: [entry.width as f32, entry.height as f32],
                color: color_at(glyph.byte),
                kind: if entry.is_color { KIND_COLOR_GLYPH } else { KIND_MASK_GLYPH },
                _pad: [0; 3],
            });
        }
        Ok(())
    }
}

/// フレームを組み立てる。戻り値の2つ目は可視行の最大幅（横スクロールの上限に使う）。
pub fn build(
    painter: &mut Painter<'_>,
    workspace: &Workspace,
    palette: Option<&PaletteState>,
) -> Result<f64, AtlasError> {
    let tab = workspace.active();
    // Markdown のプレビュー中は WebView が上に重なるので、テキストと行番号を描かない（背景だけ）。
    let previewing = crate::preview::shows_preview(tab);
    let content_width = if previewing { 0.0 } else { text_area(painter, tab)? };
    if !previewing {
        scene_chrome::gutter(painter, tab)?;
    }
    scene_chrome::tab_bar(painter, workspace)?;
    scene_chrome::panel(painter);
    scene_chrome::status_bar(painter, tab)?;
    if let Some(palette) = palette {
        scene_chrome::palette(painter, palette)?;
    }
    Ok(content_width)
}

fn text_area(p: &mut Painter<'_>, tab: &Tab) -> Result<f64, AtlasError> {
    let text = tab.document.buffer.text();
    let lines = tab.view.viewport.visible_lines(text.line_count());
    let selections = selections_in(tab, text, &lines);
    let visible = text.line_start(lines.start)..text.line_start(lines.end);
    let matches = tab.view.find.as_ref().filter(|r| r.is_fresh(text)).map_or(&[][..], |r| r.overlapping(visible));
    let marks = Marks { selections: &selections, matches };
    let mut content_width: f64 = 0.0;
    for line in lines {
        content_width = content_width.max(text_line(p, tab, &marks, line)?);
    }
    Ok(content_width)
}

/// 可視行にかかる選択範囲と検索の一致。
struct Marks<'a> {
    selections: &'a [Selection],
    matches: &'a [Range<usize>],
}

/// 1行を描く（長大行は見えている塊だけ）。戻り値は行の幅（長大行は概算）。
fn text_line(p: &mut Painter<'_>, tab: &Tab, marks: &Marks<'_>, line: usize) -> Result<f64, AtlasError> {
    let selections = marks.selections;
    let text = tab.document.buffer.text();
    let viewport = &tab.view.viewport;
    let range = text.line_range(line);
    let top = TEXT_TOP + viewport.line_top(line);
    if selections.iter().any(|s| range.contains(&s.head) || s.head == range.end) {
        p.rect(0.0, top, p.geometry.width, p.shaper.line_height, p.colors.line_highlight);
    }
    let widths = p.shaper.char_widths();
    let visible = viewport.scroll_x..viewport.scroll_x + p.geometry.text_area_size().0;
    let doc = ImeDocument { text, caret: tab.view.selections.primary().head, marked: tab.view.marked.as_ref() };
    let mut width = 0.0;
    for span in long_line::chunks_in(text, &range, visible, widths) {
        let x = long_line::span_x(text, range.start, span.start, widths);
        let display = doc.display_span(&range, span.clone());
        let layout = p.shaper.layout(&display.text);
        width = x + layout.x_for_byte(display.text.len());
        let origin_x = p.geometry.text_left() - viewport.scroll_x + x;
        let view = SpanView { display: &display, layout: &layout, span, line: &range, origin_x, top };
        draw_span(p, tab, marks, &view)?;
    }
    Ok(long_line::estimated_width(text, &range, widths).unwrap_or(width))
}

/// 描く1つの塊（短い行は行全体）。
struct SpanView<'a> {
    display: &'a DisplayLine,
    layout: &'a LineLayout,
    /// 塊のバッファ上の範囲と、それを含む行の範囲。
    span: Range<usize>,
    line: &'a Range<usize>,
    /// 塊の先頭のビュー座標と、行の上端。
    origin_x: f64,
    top: f64,
}

fn draw_span(p: &mut Painter<'_>, tab: &Tab, marks: &Marks<'_>, v: &SpanView<'_>) -> Result<(), AtlasError> {
    let selections = marks.selections;
    range_rects(p, marks.matches.iter().cloned(), p.colors.find_highlight, v);
    range_rects(p, selections.iter().filter(|s| !s.is_empty()).map(Selection::range), p.colors.selection, v);
    let highlights = tab.view.syntax.highlights.as_ref();
    let (colors, display) = (p.colors, v.display);
    p.colored_glyphs(v.layout, v.origin_x, v.top, f64::INFINITY, |byte| {
        let in_marked = display.marked.as_ref().is_some_and(|m| m.contains(&byte));
        match highlights {
            Some(h) if !in_marked => colors.syntax_color(h.style_at(display.buffer_offset(byte))),
            _ => colors.foreground,
        }
    })?;
    underlines(p, v.layout, v.display, v.origin_x, v.top);
    let primary_head = tab.view.selections.primary().head;
    for sel in selections.iter().filter(|s| long_line::caret_in(&v.span, v.line, s.head)) {
        let byte = caret_display_byte(tab, v.display, sel, primary_head);
        p.rect(v.origin_x + v.layout.x_for_byte(byte), v.top, CARET_WIDTH, p.shaper.line_height, p.colors.caret);
    }
    Ok(())
}

/// 塊にかかる範囲（選択・検索の一致）を塗る。行末を越える範囲は改行の分だけ右へ伸ばす。
fn range_rects(p: &mut Painter<'_>, ranges: impl Iterator<Item = Range<usize>>, color: [f32; 4], v: &SpanView<'_>) {
    let span_width = v.layout.x_for_byte(v.display.text.len());
    let newline_width = if v.span.end == v.line.end { p.shaper.line_height / 3.0 } else { 0.0 };
    for r in ranges {
        if r.start > v.span.end || r.end <= v.span.start {
            continue;
        }
        let x0 = v.layout.x_for_byte(v.display.display_byte(r.start.max(v.span.start)));
        let x1 = if r.end > v.span.end {
            span_width + newline_width
        } else {
            v.layout.x_for_byte(v.display.display_byte(r.end))
        };
        p.rect(v.origin_x + x0, v.top, x1 - x0, p.shaper.line_height, color);
    }
}

/// 可視行に関わる選択範囲だけを集める。
fn selections_in(tab: &Tab, text: &Text, lines: &Range<usize>) -> Vec<Selection> {
    let start = text.line_start(lines.start);
    let end = text.line_start(lines.end);
    tab.view.selections.iter().filter(|s| s.range().end >= start && s.range().start <= end).copied().collect()
}

/// キャレットを描く表示行内の位置。未確定中の主カーソルは変換中の文節の末尾。
fn caret_display_byte(tab: &Tab, display: &DisplayLine, sel: &Selection, primary_head: usize) -> usize {
    match (&tab.view.marked, &display.marked) {
        (Some(m), Some(range)) if sel.head == primary_head => {
            range.start + utf16_to_byte(&m.text, m.selected_utf16.end)
        }
        _ => display.display_byte(sel.head),
    }
}

fn underlines(p: &mut Painter<'_>, layout: &LineLayout, display: &DisplayLine, origin_x: f64, top: f64) {
    let y = top + p.shaper.baseline + UNDERLINE_OFFSET;
    for (range, thickness) in [(&display.marked, UNDERLINE_THIN), (&display.marked_selected, UNDERLINE_THICK)] {
        if let Some(range) = range {
            let x0 = layout.x_for_byte(range.start);
            let x1 = layout.x_for_byte(range.end);
            p.rect(origin_x + x0, y, x1 - x0, thickness, p.colors.underline);
        }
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
        let r = rect(2.0, 1.2, 3.0, 0.1, 0.1, [1.0, 0.8, 0.3, 1.0]);
        assert_eq!(r.pos, [2.0, 6.0]);
        assert_eq!(r.size, [1.0, 1.0]);
        assert_eq!(r.kind, KIND_SOLID);
    }

    #[test]
    fn gutter_grows_with_line_count_digits() {
        let small = Geometry::new(800.0, 600.0, 10, 8.0);
        let large = Geometry::new(800.0, 600.0, 123_456, 8.0);
        assert_eq!(small.gutter_width, (3.0 * 8.0 + GUTTER_PAD_LEFT + GUTTER_PAD_RIGHT));
        assert_eq!(large.gutter_width, (6.0 * 8.0 + GUTTER_PAD_LEFT + GUTTER_PAD_RIGHT));
        assert_eq!(small.text_area_size(), (800.0 - small.text_left(), 600.0 - TEXT_TOP - STATUS_BAR_HEIGHT));
        let with_panel = small.with_panel(60.0);
        assert_eq!(with_panel.text_area_size().1, 600.0 - TEXT_TOP - STATUS_BAR_HEIGHT - 60.0);
        assert_eq!(with_panel.panel_top(), 600.0 - STATUS_BAR_HEIGHT - 60.0);
    }
}
