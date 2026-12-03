//! 行番号の溝とタブバーの描画。

use crate::glyph_atlas::AtlasError;
use crate::scene::{Painter, TEXT_COLOR, TEXT_TOP};
use crate::tab_bar::{self, CLOSE_SIZE, NEW_TAB_WIDTH, TAB_BAR_HEIGHT, TAB_INSET_Y, TITLE_LEFT, TabSlot};
use crate::workspace::{Tab, Workspace};

const GUTTER_COLOR: [f32; 4] = [0.13, 0.14, 0.16, 1.0];
const LINE_NUMBER_COLOR: [f32; 4] = [0.45, 0.47, 0.52, 1.0];
const CURRENT_LINE_NUMBER_COLOR: [f32; 4] = [0.80, 0.82, 0.86, 1.0];
const TAB_BAR_COLOR: [f32; 4] = [0.09, 0.10, 0.11, 1.0];
const ACTIVE_TAB_COLOR: [f32; 4] = [0.13, 0.14, 0.16, 1.0];
const INACTIVE_TAB_COLOR: [f32; 4] = [0.11, 0.12, 0.13, 1.0];
const INACTIVE_TITLE_COLOR: [f32; 4] = [0.58, 0.60, 0.64, 1.0];
const SEPARATOR_COLOR: [f32; 4] = [0.0, 0.0, 0.0, 0.6];
const DIRTY_COLOR: [f32; 4] = [0.98, 0.80, 0.30, 1.0];
/// 未保存の印（閉じるボタンの位置に出す）と閉じるボタン。
const DIRTY_MARK: &str = "●";
const CLOSE_MARK: &str = "×";
const NEW_TAB_MARK: &str = "+";
/// タブ同士の隙間。
const TAB_GAP: f64 = 1.0;

/// 行番号の溝（不透明）。主カーソルの行は明るくする。
pub fn gutter(p: &mut Painter<'_>, tab: &Tab) -> Result<(), AtlasError> {
    let height = p.geometry.height - TEXT_TOP;
    p.rect(0.0, TEXT_TOP, p.geometry.gutter_width, height, GUTTER_COLOR);
    let text = tab.document.buffer.text();
    let viewport = &tab.view.viewport;
    let current = text.line_of_offset(tab.view.selections.primary().head);
    let right = p.geometry.gutter_number_right();
    for line in viewport.visible_lines(text.line_count()) {
        let number = (line + 1).to_string();
        let layout = p.shaper.layout(&number);
        let width = layout.x_for_byte(number.len());
        let color = if line == current { CURRENT_LINE_NUMBER_COLOR } else { LINE_NUMBER_COLOR };
        p.glyphs(&layout, right - width, TEXT_TOP + viewport.line_top(line), color, f64::INFINITY)?;
    }
    Ok(())
}

/// タブバー（不透明）。
pub fn tab_bar(p: &mut Painter<'_>, workspace: &Workspace) -> Result<(), AtlasError> {
    p.rect(0.0, 0.0, p.geometry.width, TAB_BAR_HEIGHT, TAB_BAR_COLOR);
    let slots = tab_bar::layout(workspace.tabs().len(), p.geometry.width);
    for (index, (tab, slot)) in workspace.tabs().iter().zip(&slots).enumerate() {
        tab_item(p, tab, slot, index == workspace.active_index())?;
    }
    new_tab_button(p, &slots)
}

fn tab_item(p: &mut Painter<'_>, tab: &Tab, slot: &TabSlot, active: bool) -> Result<(), AtlasError> {
    let background = if active { ACTIVE_TAB_COLOR } else { INACTIVE_TAB_COLOR };
    let height = TAB_BAR_HEIGHT - TAB_INSET_Y;
    p.rect(slot.x, TAB_INSET_Y, slot.width - TAB_GAP, height, background);
    p.rect(slot.x + slot.width - TAB_GAP, TAB_INSET_Y, TAB_GAP, height, SEPARATOR_COLOR);
    let top = TAB_INSET_Y + (height - p.shaper.line_height) / 2.0;
    let title_color = if active && !tab.document.loading { TEXT_COLOR } else { INACTIVE_TITLE_COLOR };
    let title = p.shaper.layout(&tab.title());
    p.glyphs(&title, slot.x + TITLE_LEFT, top, title_color, slot.title_width())?;
    let (mark, color) = if tab.is_dirty() { (DIRTY_MARK, DIRTY_COLOR) } else { (CLOSE_MARK, INACTIVE_TITLE_COLOR) };
    let mark_layout = p.shaper.layout(mark);
    let mark_width = mark_layout.x_for_byte(mark.len());
    let x = slot.close_x() + (CLOSE_SIZE - mark_width) / 2.0;
    p.glyphs(&mark_layout, x, top, color, f64::INFINITY)
}

/// タブ列の右の「＋」（新規タブ）。
fn new_tab_button(p: &mut Painter<'_>, slots: &[TabSlot]) -> Result<(), AtlasError> {
    let x = tab_bar::new_tab_button_x(slots, p.geometry.width);
    let height = TAB_BAR_HEIGHT - TAB_INSET_Y;
    let top = TAB_INSET_Y + (height - p.shaper.line_height) / 2.0;
    let layout = p.shaper.layout(NEW_TAB_MARK);
    let width = layout.x_for_byte(NEW_TAB_MARK.len());
    p.glyphs(&layout, x + (NEW_TAB_WIDTH - width) / 2.0, top, INACTIVE_TITLE_COLOR, f64::INFINITY)
}
