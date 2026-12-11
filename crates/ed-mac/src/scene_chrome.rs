//! 行番号の溝・タブバー・ステータスバーの描画。

use crate::glyph_atlas::AtlasError;
use crate::palette::{MAX_ROWS, PaletteLayout, PaletteState};
use crate::scene::{Painter, TEXT_TOP};
use crate::status_bar::{self, LOSSY_LABEL, STATUS_BAR_HEIGHT, StatusItem, StatusSlot};
use crate::tab_bar::{self, CLOSE_SIZE, NEW_TAB_WIDTH, TAB_BAR_HEIGHT, TAB_INSET_Y, TITLE_LEFT, TabSlot};
use crate::workspace::{Tab, Workspace};

/// 未保存の印（閉じるボタンの位置に出す）と閉じるボタン。
const DIRTY_MARK: &str = "●";
const CLOSE_MARK: &str = "×";
const NEW_TAB_MARK: &str = "+";
/// ステータスバー左端の文言の左余白。
const STATUS_LEFT: f64 = 12.0;
/// タブ同士の隙間。
const TAB_GAP: f64 = 1.0;
/// 編集／プレビューの切り替えの、今の側を塗る矩形の内側の余白。
const SWITCH_INSET: f64 = 3.0;

/// 行番号の溝（不透明）。主カーソルの行は明るくする。
pub fn gutter(p: &mut Painter<'_>, tab: &Tab) -> Result<(), AtlasError> {
    let height = p.geometry.height - TEXT_TOP;
    p.rect(0.0, TEXT_TOP, p.geometry.gutter_width, height, p.colors.gutter);
    let text = tab.document.buffer.text();
    let viewport = &tab.view.viewport;
    let current = text.line_of_offset(tab.view.selections.primary().head);
    let right = p.geometry.gutter_number_right();
    for line in viewport.visible_lines(text.line_count()) {
        let number = (line + 1).to_string();
        let layout = p.shaper.layout(&number);
        let width = layout.x_for_byte(number.len());
        let color = if line == current { p.colors.gutter_foreground_highlight } else { p.colors.gutter_foreground };
        p.glyphs(&layout, right - width, TEXT_TOP + viewport.line_top(line), color, f64::INFINITY)?;
    }
    Ok(())
}

/// タブバー（不透明）。
pub fn tab_bar(p: &mut Painter<'_>, workspace: &Workspace) -> Result<(), AtlasError> {
    p.rect(0.0, 0.0, p.geometry.width, TAB_BAR_HEIGHT, p.colors.bar);
    let strip = p.geometry.tabs;
    let slots = strip.layout(workspace.tabs().len(), p.geometry.width);
    let right = strip.visible_right(p.geometry.width);
    for (index, (tab, slot)) in workspace.tabs().iter().zip(&slots).enumerate() {
        if slot.x + slot.width > strip.left && slot.x < right {
            tab_item(p, tab, slot, index == workspace.active_index())?;
        }
    }
    // 見える範囲からはみ出したタブの端を、バーの色で覆って隠す（後に積んだものが上）。
    // 幅 0 でも矩形は 1 ピクセル描かれるので、覆う所がなければ積まない（フルスクリーンの左端など）。
    if strip.left > 0.0 {
        p.rect(0.0, 0.0, strip.left, TAB_BAR_HEIGHT, p.colors.bar);
    }
    if p.geometry.width > right {
        p.rect(right, 0.0, p.geometry.width - right, TAB_BAR_HEIGHT, p.colors.bar);
    }
    new_tab_button(p, &slots)
}

fn tab_item(p: &mut Painter<'_>, tab: &Tab, slot: &TabSlot, active: bool) -> Result<(), AtlasError> {
    let background = if active { p.colors.active_tab } else { p.colors.inactive_tab };
    let height = TAB_BAR_HEIGHT - TAB_INSET_Y;
    p.rect(slot.x, TAB_INSET_Y, slot.width - TAB_GAP, height, background);
    p.rect(slot.x + slot.width - TAB_GAP, TAB_INSET_Y, TAB_GAP, height, p.colors.separator);
    let top = TAB_INSET_Y + (height - p.shaper.line_height) / 2.0;
    let title_color = if active && !tab.document.loading { p.colors.foreground } else { p.colors.muted_text };
    let title = p.shaper.layout(&tab.title());
    p.glyphs(&title, slot.x + TITLE_LEFT, top, title_color, slot.title_width())?;
    let (mark, color) = if tab.is_dirty() { (DIRTY_MARK, p.colors.accent) } else { (CLOSE_MARK, p.colors.muted_text) };
    let mark_layout = p.shaper.layout(mark);
    let mark_width = mark_layout.x_for_byte(mark.len());
    let x = slot.close_x() + (CLOSE_SIZE - mark_width) / 2.0;
    p.glyphs(&mark_layout, x, top, color, f64::INFINITY)
}

/// タブ列の右の「＋」（新規タブ）。
fn new_tab_button(p: &mut Painter<'_>, slots: &[TabSlot]) -> Result<(), AtlasError> {
    let x = tab_bar::new_tab_button_x(slots, p.geometry.width, p.geometry.tabs.left);
    let height = TAB_BAR_HEIGHT - TAB_INSET_Y;
    let top = TAB_INSET_Y + (height - p.shaper.line_height) / 2.0;
    let layout = p.shaper.layout(NEW_TAB_MARK);
    let width = layout.x_for_byte(NEW_TAB_MARK.len());
    p.glyphs(&layout, x + (NEW_TAB_WIDTH - width) / 2.0, top, p.colors.muted_text, f64::INFINITY)
}

/// ステータスバーの上のパネル（検索バー）の背景。部品は AppKit のビューが上に重なる。
pub fn panel(p: &mut Painter<'_>) {
    if p.geometry.panel_height <= 0.0 {
        return;
    }
    let top = p.geometry.panel_top();
    p.rect(0.0, top, p.geometry.width, p.geometry.panel_height, p.colors.bar);
    p.rect(0.0, top, p.geometry.width, 1.0, p.colors.separator);
}

/// ステータスバー（不透明）。左端にカーソル位置か選択の文字数、右詰めの項目は各枠の中央に文字列を置く。
pub fn status_bar(p: &mut Painter<'_>, tab: &Tab) -> Result<(), AtlasError> {
    let top = status_bar::top(p.geometry.height);
    p.rect(0.0, top, p.geometry.width, STATUS_BAR_HEIGHT, p.colors.bar);
    p.rect(0.0, top, p.geometry.width, 1.0, p.colors.separator);
    let document = &tab.document;
    let text_top = top + (STATUS_BAR_HEIGHT - p.shaper.line_height) / 2.0;
    let slots = status_bar::slots(document, p.geometry.width);
    let previewing = crate::preview::shows_preview(tab);
    // 左端: カーソル位置または選択している文字数（プレビュー中はその旨）。右の項目に重ならない幅で切る。
    let previewing_kind = crate::preview::kind_for(document.path.as_deref()).filter(|_| previewing);
    let label = if let Some(kind) = previewing_kind.filter(|_| !document.loading) {
        kind.previewing_label().to_owned()
    } else {
        status_bar::left_label(document, &tab.view.selections)
    };
    let layout = p.shaper.layout(&label);
    let room = slots.last().map_or(p.geometry.width, |s| s.x) - STATUS_LEFT;
    p.glyphs(&layout, STATUS_LEFT, text_top, p.colors.muted_text, room.max(0.0))?;
    for slot in slots {
        if slot.item == StatusItem::Preview {
            preview_switch(p, &slot, top, previewing)?;
            continue;
        }
        let (label, color) = match slot.item {
            StatusItem::Lossy => (LOSSY_LABEL.to_owned(), p.colors.warning),
            StatusItem::Encoding => (status_bar::encoding_label(document), p.colors.muted_text),
            StatusItem::LineEnding => {
                (status_bar::line_ending_label(document.buffer.line_ending).to_owned(), p.colors.muted_text)
            }
            StatusItem::CopyPath => {
                let label = status_bar::copy_path_label(tab.view.path_copied_at, std::time::Instant::now());
                (label.to_owned(), p.colors.muted_text)
            }
            StatusItem::Preview => continue,
        };
        centered_label(p, &label, slot.x, slot.width, text_top, color)?;
    }
    Ok(())
}

/// 編集／プレビューの切り替え。今の側の半分を選択の色で塗り、文字を明るくする。
fn preview_switch(p: &mut Painter<'_>, slot: &StatusSlot, top: f64, previewing: bool) -> Result<(), AtlasError> {
    let half = status_bar::preview_half_width();
    let text_top = top + (STATUS_BAR_HEIGHT - p.shaper.line_height) / 2.0;
    let inset = SWITCH_INSET;
    let active_x = if previewing { slot.x + half } else { slot.x };
    p.rect(active_x + inset, top + inset, half - 2.0 * inset, STATUS_BAR_HEIGHT - 2.0 * inset, p.colors.selection);
    let halves =
        [(status_bar::EDIT_LABEL, slot.x, !previewing), (status_bar::PREVIEW_LABEL, slot.x + half, previewing)];
    for (label, x, active) in halves {
        let color = if active { p.colors.foreground } else { p.colors.muted_text };
        centered_label(p, label, x, half, text_top, color)?;
    }
    Ok(())
}

/// `x` から幅 `width` の枠の中央に1行の文字列を置く。
fn centered_label(
    p: &mut Painter<'_>,
    label: &str,
    x: f64,
    width: f64,
    top: f64,
    color: [f32; 4],
) -> Result<(), AtlasError> {
    let layout = p.shaper.layout(label);
    let label_width = layout.x_for_byte(label.len()).min(width);
    p.glyphs(&layout, x + (width - label_width) / 2.0, top, color, width)
}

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
    p.rect(layout.x - 1.0, layout.top - 1.0, layout.width + 2.0, height + 2.0, p.colors.palette_border);
    p.rect(layout.x, layout.top, layout.width, height, p.colors.palette);
    let selected = state.selected();
    for (row, item) in shown.iter().enumerate() {
        let top = layout.rows_top() + row as f64 * layout.row_height;
        if selected == Some(first + row) {
            p.rect(layout.x, top, layout.width, layout.row_height, p.colors.palette_selected);
        }
        let text_top = top + (layout.row_height - p.shaper.line_height) / 2.0;
        let shortcut = p.shaper.layout(&item.shortcut);
        let shortcut_width = shortcut.x_for_byte(item.shortcut.len());
        let right = layout.x + layout.width - ROW_TEXT_PAD;
        p.glyphs(&shortcut, right - shortcut_width, text_top, p.colors.muted_text, f64::INFINITY)?;
        let title = p.shaper.layout(&item.title);
        let room = (right - shortcut_width - SHORTCUT_GAP - (layout.x + ROW_TEXT_PAD)).max(0.0);
        p.glyphs(&title, layout.x + ROW_TEXT_PAD, text_top, p.colors.foreground, room)?;
    }
    Ok(())
}
