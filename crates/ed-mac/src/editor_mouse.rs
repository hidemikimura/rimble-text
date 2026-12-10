//! マウス操作: テキストのクリック・ドラッグ選択、タブバーのクリック・並べ替え・ウィンドウ移動。

use std::time::{Duration, Instant};

use dispatch2::{DispatchQueue, DispatchTime};

use std::ops::Range;

use ed_core::{Selection, Selections, Text};
use objc2::DefinedClass;
use objc2_app_kit::{NSEvent, NSEventModifierFlags};
use objc2_foundation::NSPoint;

use crate::editor_actions::with_view;
use crate::editor_view::EditorView;
use crate::multi_cursor::word_range;
use crate::tab_bar::{self, TAB_BAR_HEIGHT, TabHit};

/// タブをドラッグしたまま端にいる時、タブを1つ送る間隔。
const TAB_AUTOSCROLL_INTERVAL: Duration = Duration::from_millis(150);

/// ドラッグ中の対象。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drag {
    /// タブを並べ替え中（今の位置と、最後のポインタの x。端での自動スクロールに使う）。
    Tab { index: usize, x: f64 },
    /// テキストを選択中（選択の起点）。
    Text { anchor: usize },
    /// 矩形選択中（⌥ドラッグ。起点の行と行頭からの x）。
    Column { line: usize, x: f64 },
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
        if flags.contains(NSEventModifierFlags::Option) {
            self.begin_column_selection(point);
            return;
        }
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
                (add_or_remove(&tab.view.selections, unit.clone(), clicks), unit.start)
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
            Some(Drag::Tab { index, .. }) => {
                let to = self.ivars().state.borrow_mut().drag_tab_to(index, point.x);
                self.ivars().drag.set(Some(Drag::Tab { index: to, x: point.x }));
                self.after_change(false);
                self.schedule_tab_autoscroll();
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
            Some(Drag::Column { line, x }) => self.update_column_selection((line, x), point),
            None => {}
        }
    }

    /// タブをドラッグしたまま端にいる間、`TAB_AUTOSCROLL_INTERVAL` ごとにタブを1つずつ端の向きへ動かす
    /// （ポインタを止めていても送り続ける）。ドラッグを終えるか端から離れたら止まる。
    fn schedule_tab_autoscroll(&self) {
        if self.ivars().tab_autoscroll_pending.replace(true) {
            return;
        }
        let when = DispatchTime::try_from(TAB_AUTOSCROLL_INTERVAL).unwrap_or(DispatchTime::NOW);
        let _ = DispatchQueue::main().after(when, || with_view(|view| view.tab_autoscroll_tick()));
    }

    fn tab_autoscroll_tick(&self) {
        self.ivars().tab_autoscroll_pending.set(false);
        let Some(Drag::Tab { index, x }) = self.ivars().drag.get() else { return };
        let Some(to) = self.ivars().state.borrow_mut().autoscroll_dragged_tab(index, x) else { return };
        self.ivars().drag.set(Some(Drag::Tab { index: to, x }));
        self.after_change(false);
        self.schedule_tab_autoscroll();
    }

    fn tab_bar_mouse_down(&self, event: &NSEvent, point: NSPoint) {
        let width = self.bounds().size.width;
        let hit = {
            let state = self.ivars().state.borrow();
            let strip = state.tab_strip();
            let slots = strip.layout(state.workspace.tabs().len(), width);
            tab_bar::hit_test(&slots, width, &strip, point.x, point.y)
        };
        match hit {
            TabHit::Tab(index) => {
                self.cancel_composition();
                self.ivars().state.borrow_mut().workspace.select(index);
                self.ivars().drag.set(Some(Drag::Tab { index, x: point.x }));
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

/// ⌘クリック: カーソルを足す。複数あるうちの1つをクリックしたらそれを外す（Sublime と同じ）。
fn add_or_remove(selections: &Selections, unit: Range<usize>, clicks: isize) -> Selections {
    let hit = selections.iter().position(|s| s.range() == unit || (!s.is_empty() && s.range().contains(&unit.start)));
    if let (Some(index), true) = (hit, clicks == 1 && selections.len() > 1) {
        let rest: Vec<Selection> =
            selections.iter().enumerate().filter(|(i, _)| *i != index).map(|(_, s)| *s).collect();
        let primary = rest.len() - 1;
        return Selections::from_vec(rest, primary);
    }
    let mut items: Vec<Selection> = selections.iter().copied().collect();
    items.push(Selection::new(unit.start, unit.end));
    let primary = items.len() - 1;
    Selections::from_vec(items, primary)
}

/// トリプルクリックで選ぶ行（改行を含む）。
fn line_range_with_break(text: &Text, offset: usize) -> Range<usize> {
    let line = text.line_of_offset(offset);
    text.line_start(line)..text.line_start(line + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_core::AddBuffer;

    #[test]
    fn triple_click_ranges() {
        let text = Text::from_str("foo bar\nbaz", &mut AddBuffer::new());
        assert_eq!(line_range_with_break(&text, 2), 0..8);
        assert_eq!(line_range_with_break(&text, 9), 8..11);
    }
}

#[cfg(test)]
mod add_tests {
    use super::*;

    #[test]
    fn command_click_adds_a_caret_or_removes_the_clicked_one() {
        let one = Selections::caret(2);
        let two = add_or_remove(&one, 5..5, 1);
        assert_eq!(two.len(), 2);
        assert_eq!(two.primary().head, 5);
        let back = add_or_remove(&two, 5..5, 1);
        assert_eq!(back, Selections::caret(2));
        // 1つしかなければ外さない。
        assert_eq!(add_or_remove(&one, 2..2, 1), one);
    }
}
