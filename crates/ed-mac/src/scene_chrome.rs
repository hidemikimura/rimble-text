//! 行番号の溝・タブバー・ステータスバーの描画。

use crate::glyph_atlas::AtlasError;
use crate::palette::{MAX_ROWS, PaletteLayout, PaletteState};
use crate::scene::{Painter, TEXT_COLOR, TEXT_TOP};
use crate::status_bar::{self, LOSSY_LABEL, STATUS_BAR_HEIGHT, StatusItem};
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
const STATUS_BAR_COLOR: [f32; 4] = [0.09, 0.10, 0.11, 1.0];
const LOSSY_COLOR: [f32; 4] = [0.96, 0.55, 0.35, 1.0];
/// 未保存の印（閉じるボタンの位置に出す）と閉じるボタン。
const DIRTY_MARK: &str = "●";
const CLOSE_MARK: &str = "×";
const NEW_TAB_MARK: &str = "+";
/// ステータスバー左端の文言の左余白。
const STATUS_LEFT: f64 = 12.0;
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

/// ステータスバーの上のパネル（検索バー）の背景。部品は AppKit のビューが上に重なる。
pub fn panel(p: &mut Painter<'_>) {
    if p.geometry.panel_height <= 0.0 {
        return;
    }
    let top = p.geometry.panel_top();
    p.rect(0.0, top, p.geometry.width, p.geometry.panel_height, STATUS_BAR_COLOR);
    p.rect(0.0, top, p.geometry.width, 1.0, SEPARATOR_COLOR);
}

/// ステータスバー（不透明）。左端にカーソル位置か選択の文字数、右詰めの項目は各枠の中央に文字列を置く。
pub fn status_bar(p: &mut Painter<'_>, tab: &Tab) -> Result<(), AtlasError> {
    let top = status_bar::top(p.geometry.height);
    p.rect(0.0, top, p.geometry.width, STATUS_BAR_HEIGHT, STATUS_BAR_COLOR);
    p.rect(0.0, top, p.geometry.width, 1.0, SEPARATOR_COLOR);
    let document = &tab.document;
    let text_top = top + (STATUS_BAR_HEIGHT - p.shaper.line_height) / 2.0;
    let slots = status_bar::layout(document.lossy, document.path.is_some(), p.geometry.width);
    // 左端: カーソル位置または選択している文字数。右の項目に重ならない幅で切る。
    let label = status_bar::left_label(document, &tab.view.selections);
    let layout = p.shaper.layout(&label);
    let room = slots.last().map_or(p.geometry.width, |s| s.x) - STATUS_LEFT;
    p.glyphs(&layout, STATUS_LEFT, text_top, INACTIVE_TITLE_COLOR, room.max(0.0))?;
    for slot in slots {
        let (label, color) = match slot.item {
            StatusItem::Lossy => (LOSSY_LABEL.to_owned(), LOSSY_COLOR),
            StatusItem::Encoding => (status_bar::encoding_label(document), INACTIVE_TITLE_COLOR),
            StatusItem::LineEnding => {
                (status_bar::line_ending_label(document.buffer.line_ending).to_owned(), INACTIVE_TITLE_COLOR)
            }
            StatusItem::CopyPath => {
                let label = status_bar::copy_path_label(tab.view.path_copied_at, std::time::Instant::now());
                (label.to_owned(), INACTIVE_TITLE_COLOR)
            }
        };
        let layout = p.shaper.layout(&label);
        let width = layout.x_for_byte(label.len()).min(slot.width);
        p.glyphs(&layout, slot.x + (slot.width - width) / 2.0, text_top, color, slot.width)?;
    }
    Ok(())
}

const PALETTE_COLOR: [f32; 4] = [0.17, 0.18, 0.21, 1.0];
const PALETTE_BORDER_COLOR: [f32; 4] = [0.0, 0.0, 0.0, 0.7];
const PALETTE_SELECTED_COLOR: [f32; 4] = [0.30, 0.42, 0.62, 0.75];
/// 候補の文字の左右の余白と、名前とキーの間隔。
const ROW_TEXT_PAD: f64 = 12.0;
const SHORTCUT_GAP: f64 = 16.0;

/// コマンドパレットの背景と候補の一覧（入力欄は AppKit の部品が上に重なる）。いちばん上に積む。
pub fn palette(p: &mut Painter<'_>, state: &PaletteState) -> Result<(), AtlasError> {
    let layout = PaletteLayout::new(p.geometry.width, TEXT_TOP, p.shaper.line_height);
    let items = state.visible();
    let first = state.first_row();
    let shown = &items[first.min(items.len())..(first + MAX_ROWS).min(items.len())];
    let height = layout.height(shown.len());
    p.rect(layout.x - 1.0, layout.top - 1.0, layout.width + 2.0, height + 2.0, PALETTE_BORDER_COLOR);
    p.rect(layout.x, layout.top, layout.width, height, PALETTE_COLOR);
    let selected = state.selected();
    for (row, item) in shown.iter().enumerate() {
        let top = layout.rows_top() + row as f64 * layout.row_height;
        if selected == Some(first + row) {
            p.rect(layout.x, top, layout.width, layout.row_height, PALETTE_SELECTED_COLOR);
        }
        let text_top = top + (layout.row_height - p.shaper.line_height) / 2.0;
        let shortcut = p.shaper.layout(&item.shortcut);
        let shortcut_width = shortcut.x_for_byte(item.shortcut.len());
        let right = layout.x + layout.width - ROW_TEXT_PAD;
        p.glyphs(&shortcut, right - shortcut_width, text_top, INACTIVE_TITLE_COLOR, f64::INFINITY)?;
        let title = p.shaper.layout(&item.title);
        let room = (right - shortcut_width - SHORTCUT_GAP - (layout.x + ROW_TEXT_PAD)).max(0.0);
        p.glyphs(&title, layout.x + ROW_TEXT_PAD, text_top, TEXT_COLOR, room)?;
    }
    Ok(())
}
