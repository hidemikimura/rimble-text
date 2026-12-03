//! マウス操作: テキストのクリック・ドラッグ選択、タブバーのクリック・並べ替え・ウィンドウ移動。

use std::time::Instant;

use ed_core::{Selection, Selections, Text, next_word_end, prev_word_start};
use objc2::DefinedClass;
use objc2_app_kit::{NSEvent, NSEventModifierFlags};
use objc2_foundation::NSPoint;

use crate::editor_view::EditorView;
use crate::long_line;
use crate::tab_bar::{self, TAB_BAR_HEIGHT, TabHit};

/// ドラッグ中の対象。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drag {
    /// タブを並べ替え中（今の位置）。
    Tab(usize),
    /// テキストを選択中（選択の起点）。
    Text { anchor: usize },
}

impl EditorView {
    pub(crate) fn handle_mouse_down(&self, event: &NSEvent) {
        if let Some(context) = self.inputContext() {
            context.discardMarkedText();
        }
        self.ivars().state.borrow_mut().unmark_text(Instant::now());
        let point = self.convertPoint_fromView(event.locationInWindow(), None);
        if self.palette_mouse_down(point) {
            return;
        }
        if self.status_bar_mouse_down(point) {
            return;
        }
        if point.y < TAB_BAR_HEIGHT {
            self.tab_bar_mouse_down(event, point);
            return;
        }
        let flags = event.modifierFlags();
        let extend = flags.contains(NSEventModifierFlags::Shift);
        let add = flags.contains(NSEventModifierFlags::Command);
        let clicks = event.clickCount();
        {
            let mut state = self.ivars().state.borrow_mut();
            let offset = state.offset_at_point(point);
            let Some(tab) = state.editable_tab() else { return };
            tab.document.buffer.break_undo_group();
            let text = tab.document.buffer.text();
            let unit = match clicks {
                2 => word_range(text, offset),
                n if n >= 3 => line_range_with_break(text, offset),
                _ => offset..offset,
            };
            let primary = tab.view.selections.primary();
            let (selections, anchor) = if extend {
                (Selections::single(Selection::new(primary.anchor, offset)), primary.anchor)
            } else if add {
                let mut items: Vec<Selection> = tab.view.selections.iter().copied().collect();
                items.push(Selection::new(unit.start, unit.end));
                let primary = items.len() - 1;
                (Selections::from_vec(items, primary), unit.start)
            } else {
                (Selections::single(Selection::new(unit.start, unit.end)), unit.start)
            };
            tab.view.selections = selections;
            self.ivars().drag.set(Some(Drag::Text { anchor }));
        }
        self.after_change(false);
    }

    pub(crate) fn handle_mouse_dragged(&self, event: &NSEvent) {
        let point = self.convertPoint_fromView(event.locationInWindow(), None);
        match self.ivars().drag.get() {
            Some(Drag::Tab(from)) => {
                let to = {
                    let mut state = self.ivars().state.borrow_mut();
                    let slots = tab_bar::layout(state.workspace.tabs().len(), self.bounds().size.width);
                    let to = tab_bar::drop_index(&slots, point.x);
                    state.workspace.move_tab(from, to);
                    to
                };
                self.ivars().drag.set(Some(Drag::Tab(to)));
                self.after_change(false);
            }
            Some(Drag::Text { anchor }) => {
                {
                    let mut state = self.ivars().state.borrow_mut();
                    let offset = state.offset_at_point(point);
                    let Some(tab) = state.editable_tab() else { return };
                    let others: Vec<Selection> = tab
                        .view
                        .selections
                        .iter()
                        .copied()
                        .filter(|s| s.range().end < anchor.min(offset) || s.range().start > anchor.max(offset))
                        .collect();
                    let mut items = others;
                    items.push(Selection::new(anchor, offset));
                    let primary = items.len() - 1;
                    tab.view.selections = Selections::from_vec(items, primary);
                }
                self.after_change(true);
            }
            None => {}
        }
    }

    fn tab_bar_mouse_down(&self, event: &NSEvent, point: NSPoint) {
        let width = self.bounds().size.width;
        let hit = {
            let state = self.ivars().state.borrow();
            tab_bar::hit_test(&tab_bar::layout(state.workspace.tabs().len(), width), width, point.x, point.y)
        };
        match hit {
            TabHit::Tab(index) => {
                self.cancel_composition();
                self.ivars().state.borrow_mut().workspace.select(index);
                self.ivars().drag.set(Some(Drag::Tab(index)));
                self.after_change(false);
            }
            TabHit::Close(index) => self.close_tab(index),
            TabHit::NewTab => self.new_tab(),
            TabHit::Empty => {
                let Some(window) = self.window() else { return };
                if event.clickCount() == 2 {
                    window.performZoom(None);
                } else {
                    window.performWindowDragWithEvent(event);
                }
            }
        }
    }
}

/// ダブルクリックで選ぶ単語の範囲。単語の外なら空の範囲。
fn word_range(text: &Text, offset: usize) -> std::ops::Range<usize> {
    let line = text.line_range(text.line_of_offset(offset));
    // 長大行でも行全体は読まず、クリック位置の前後だけを見る。
    let window = long_line::window(text, &line, offset, offset);
    let content = text.slice_to_string(window.clone());
    let column = (offset - window.start).min(content.len());
    let end = next_word_end(&content, column);
    let start = prev_word_start(&content, end);
    if start <= column { window.start + start..window.start + end } else { offset..offset }
}

/// トリプルクリックで選ぶ行（改行を含む）。
fn line_range_with_break(text: &Text, offset: usize) -> std::ops::Range<usize> {
    let line = text.line_of_offset(offset);
    text.line_start(line)..text.line_start(line + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_core::AddBuffer;

    #[test]
    fn double_and_triple_click_ranges() {
        let text = Text::from_str("foo bar\nbaz", &mut AddBuffer::new());
        assert_eq!(word_range(&text, 5), 4..7);
        assert_eq!(word_range(&text, 1), 0..3);
        assert_eq!(line_range_with_break(&text, 2), 0..8);
        assert_eq!(line_range_with_break(&text, 9), 8..11);
    }
}
