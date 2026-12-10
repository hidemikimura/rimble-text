//! 複数カーソルのコマンド（選択メニュー）と、⌘D の検索結果の受け取り。ロジックは `multi_cursor`。

use ed_core::{Selection, Text};
use ed_search::Matcher;
use objc2::{DefinedClass, MainThreadOnly};
use objc2_core_foundation::CGPoint;

use crate::compute_worker::{ComputeRequest, OccurrenceRequest};
use crate::dialogs;
use crate::editor_mouse::Drag;
use crate::editor_view::EditorView;
use crate::multi_cursor::{self, MAX_CARETS, Occurrence};
use crate::workspace::TabId;

impl EditorView {
    /// ⌘D（`skip` なら ⌘K ⌘D: 今の主選択を外して次へ）。
    pub(crate) fn select_next_occurrence(&self, skip: bool) {
        self.cancel_composition();
        let request = {
            let mut state = self.ivars().state.borrow_mut();
            if state.occurrence.defer(skip) {
                return;
            }
            let Some(tab) = state.editable_tab() else { return };
            let view = &mut tab.view;
            let whole_word = view.word_occurrences.as_ref() == Some(&view.selections);
            let text = tab.document.buffer.text().clone();
            match multi_cursor::next_occurrence(&text, &view.selections, whole_word) {
                None => return,
                Some(Occurrence::Expanded(expanded)) => {
                    view.selections = expanded.clone();
                    view.word_occurrences = Some(expanded);
                    None
                }
                Some(Occurrence::Find { query, after }) => {
                    let Ok(Some(matcher)) = Matcher::new(&query) else { return };
                    let taken = view.selections.iter().map(Selection::range).collect();
                    let skip = skip.then(|| view.selections.primary().range());
                    let request = OccurrenceRequest { skip, whole_word };
                    Some(ComputeRequest::Occurrence { tab: tab.id, text, matcher, after, taken, request })
                }
            }
        };
        match request {
            Some(request) => {
                self.ivars().state.borrow_mut().occurrence.start();
                self.compute().send(request);
            }
            None => self.after_change(true),
        }
    }

    /// ⌘D の結果。依頼した後に編集・タブの切り替えがあれば捨てる。待っていた ⌘D があれば続ける。
    pub(crate) fn finish_occurrence(
        &self,
        tab: TabId,
        text: &Text,
        found: Option<std::ops::Range<usize>>,
        request: OccurrenceRequest,
    ) {
        let next = {
            let mut state = self.ivars().state.borrow_mut();
            let next = state.occurrence.finish();
            let active = state.workspace.active().id == tab;
            let target = state
                .workspace
                .tab_mut(tab)
                .filter(|target| active && !target.document.loading && target.document.buffer.text().ptr_eq(text))
                .filter(|target| !crate::preview::shows_preview(target));
            let (Some(target), Some(found)) = (target, found) else {
                // 使えない結果なら、待っていた ⌘D も捨てる（後の ⌘D で古い分が動かないように）。
                state.occurrence.clear();
                return;
            };
            let view = &mut target.view;
            view.selections = multi_cursor::add_occurrence(&view.selections, found, request.skip);
            view.word_occurrences = request.whole_word.then(|| view.selections.clone());
            next
        };
        self.after_change(true);
        if let Some(skip) = next {
            self.select_next_occurrence(skip);
        }
    }

    /// ⌃⇧↑・⌃⇧↓。
    pub(crate) fn add_caret_vertically(&self, up: bool) {
        self.cancel_composition();
        let changed = self.ivars().state.borrow_mut().with_motion(|view, ctx| {
            view.selections = multi_cursor::add_carets_vertically(ctx, &view.selections, up);
        });
        if changed.is_some() {
            self.after_change(true);
        }
    }

    /// ⌘⇧L。カーソルが多くなりすぎるなら知らせて何もしない。
    pub(crate) fn split_selection_into_lines(&self) {
        self.cancel_composition();
        let split = {
            let mut state = self.ivars().state.borrow_mut();
            let Some(tab) = state.editable_tab() else { return };
            let split = multi_cursor::split_into_lines(tab.document.buffer.text(), &tab.view.selections, MAX_CARETS);
            if let Some(selections) = &split {
                tab.view.selections = selections.clone();
            }
            split.is_some()
        };
        if !split {
            let detail = format!("{MAX_CARETS} 行までにしてください。");
            dialogs::show_error(self.mtm(), "選択範囲の行が多すぎます", &detail);
            return;
        }
        self.after_change(true);
    }

    /// ⌥クリック: 矩形選択を始める。
    pub(crate) fn begin_column_selection(&self, point: CGPoint) {
        let origin = self.ivars().state.borrow_mut().line_and_x_at_point(point);
        self.ivars().drag.set(Some(Drag::Column { line: origin.0, x: origin.1 }));
        self.update_column_selection(origin, point);
    }

    /// ⌥ドラッグ中: 起点から今の位置までの矩形を選ぶ。
    pub(crate) fn update_column_selection(&self, origin: (usize, f64), point: CGPoint) {
        {
            let mut state = self.ivars().state.borrow_mut();
            let head = state.line_and_x_at_point(point);
            state.with_motion(|view, ctx| view.selections = multi_cursor::column_selections(ctx, origin, head));
        }
        self.after_change(true);
    }
}
