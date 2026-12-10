//! 検索バーの操作: 開閉、条件の変更、次・前、すべて選択、置換、すべて置換。検索は計算用スレッドで行い、
//! 結果（`FindResults`）はタブごとに持つ。編集やタブの切り替えで内容が変わったら探し直す。

use std::time::Instant;

use ed_core::{Selection, Selections};
use objc2::runtime::Sel;
use objc2::{DefinedClass, MainThreadOnly, sel};
use objc2_app_kit::{NSApplication, NSControl, NSEventModifierFlags, NSResponder};

use crate::compute_worker::ComputeRequest;
use crate::editing;
use crate::editor_view::EditorView;
use crate::find::{self, FindAction, FindResults};
use crate::find_bar::{FIND_BAR_HEIGHT, FindBar};
use crate::workspace::TabId;

impl EditorView {
    fn find_bar(&self) -> &FindBar {
        self.ivars().find_bar.get_or_init(|| {
            let dark = self.ivars().state.borrow().colors.dark;
            let bar = FindBar::new(self.mtm(), self, self.bounds().size.width, dark);
            bar.container.setHidden(true);
            self.addSubview(&bar.container);
            bar
        })
    }

    /// 検索バーを開き、検索（`replace` なら置換）の入力欄へ移る。1行の選択があれば検索文字列にする。
    pub(crate) fn show_find_bar(&self, replace: bool) {
        let seed = self.selected_seed();
        let bar = self.find_bar();
        if let Some(seed) = &seed {
            bar.set_pattern(seed);
        }
        bar.container.setHidden(false);
        {
            let mut state = self.ivars().state.borrow_mut();
            state.find.visible = true;
            state.set_panel_height(FIND_BAR_HEIGHT);
            bar.set_options(&state.find.query);
        }
        self.place_find_bar();
        let field = if replace { &bar.replace_field } else { &bar.find_field };
        if let Some(window) = self.window() {
            window.makeFirstResponder(Some(field));
        }
        self.find_query_changed();
    }

    /// 検索バーを閉じ、ハイライトを消してエディタへ戻る。
    pub(crate) fn close_find_bar(&self) {
        let Some(bar) = self.ivars().find_bar.get() else { return };
        bar.container.setHidden(true);
        {
            let mut state = self.ivars().state.borrow_mut();
            state.find.visible = false;
            state.find.cancel_search();
            state.find.pending = None;
            state.set_panel_height(0.0);
            for tab in state.workspace.tabs_mut() {
                tab.view.find = None;
            }
        }
        if let Some(window) = self.window() {
            window.makeFirstResponder(Some(self));
        }
        self.after_change(false);
    }

    pub(crate) fn find_bar_visible(&self) -> bool {
        self.ivars().state.borrow().find.visible
    }

    /// ビューの大きさが変わった時。
    pub(crate) fn place_find_bar(&self) {
        let Some(bar) = self.ivars().find_bar.get() else { return };
        let geometry = self.ivars().state.borrow().geometry();
        bar.place(geometry.panel_top(), geometry.width);
    }

    /// 入力欄の文字・トグルが変わった時。結果を捨てて探し直す。
    pub(crate) fn find_query_changed(&self) {
        let Some(bar) = self.ivars().find_bar.get() else { return };
        let query = bar.query();
        {
            let mut state = self.ivars().state.borrow_mut();
            if state.find.set_query(query) {
                for tab in state.workspace.tabs_mut() {
                    tab.view.find = None;
                }
            }
        }
        self.refresh_search();
        self.request_redraw();
    }

    /// 検索バーが開いていて、アクティブなタブの結果が今の内容のものでなければ探し直す（`after_change` から）。
    /// 件数の表示も合わせる。
    pub(crate) fn refresh_search(&self) {
        let request = {
            let mut state = self.ivars().state.borrow_mut();
            if !state.find.visible {
                return;
            }
            let tab = state.workspace.active();
            let text = tab.document.buffer.text().clone();
            let fresh = tab.view.find.as_ref().is_some_and(|r| r.is_fresh(&text));
            let (id, loading) = (tab.id, tab.document.loading);
            if fresh || loading {
                None
            } else {
                state.find.begin_search(id, &text).map(|job| ComputeRequest::Search {
                    tab: id,
                    generation: job.generation,
                    range: 0..text.len(),
                    text,
                    matcher: job.matcher,
                    cancel: job.cancel,
                })
            }
        };
        if let Some(request) = request {
            self.compute().send(request);
        }
        self.update_find_label();
    }

    fn update_find_label(&self) {
        let Some(bar) = self.ivars().find_bar.get() else { return };
        let label = {
            let state = self.ivars().state.borrow();
            let tab = state.workspace.active();
            let selection = tab.view.selections.primary().range();
            state.find.label(tab.view.find.as_ref(), tab.document.buffer.text(), &selection)
        };
        bar.set_label(&label);
    }

    /// 計算用スレッドからの検索結果。
    pub(crate) fn finish_search(&self, tab: TabId, generation: u64, results: FindResults) {
        let pending = {
            let mut state = self.ivars().state.borrow_mut();
            if !state.find.accepts(generation) || !state.find.visible {
                return;
            }
            let Some(target) = state.workspace.tab_mut(tab) else { return };
            target.view.find = Some(results);
            let active = state.workspace.active().id == tab;
            if active { state.find.pending.take() } else { None }
        };
        match pending {
            Some(action) => self.perform_find(action),
            None => {
                self.update_find_label();
                self.request_redraw();
            }
        }
    }

    /// 次・前・すべて選択。結果がまだなら、届いた時に行う。検索バーが閉じていれば開く。
    pub(crate) fn find_step(&self, action: FindAction) {
        if crate::preview::shows_preview(self.ivars().state.borrow().workspace.active()) {
            return;
        }
        if !self.find_bar_visible() {
            self.show_find_bar(false);
        }
        let ready = {
            let mut state = self.ivars().state.borrow_mut();
            let tab = state.workspace.active();
            let fresh = tab.view.find.as_ref().is_some_and(|r| r.is_fresh(tab.document.buffer.text()));
            if !fresh {
                state.find.pending = Some(action);
            }
            fresh
        };
        if ready {
            self.perform_find(action);
        } else {
            self.refresh_search();
        }
    }

    fn perform_find(&self, action: FindAction) {
        let moved = {
            let mut state = self.ivars().state.borrow_mut();
            let tab = state.workspace.active_mut();
            let Some(results) = &tab.view.find else { return };
            let selection = tab.view.selections.primary().range();
            let selections = match action {
                FindAction::Next | FindAction::Previous => results
                    .next(&selection, action == FindAction::Next)
                    .map(|m| Selections::single(Selection::new(m.start, m.end))),
                FindAction::SelectAll if results.matches.is_empty() => None,
                FindAction::SelectAll => {
                    let all = results.matches.iter().map(|m| Selection::new(m.start, m.end)).collect();
                    Some(Selections::from_vec(all, 0))
                }
            };
            selections.map(|s| tab.view.selections = s).is_some()
        };
        if moved && action == FindAction::SelectAll {
            self.focus_editor();
        }
        self.after_change(moved);
    }

    /// 選択範囲が今の一致なら置き換え、次の一致へ進む（一致でなければ次の一致を選ぶだけ）。
    pub(crate) fn replace_next(&self) {
        let replacement = self.find_bar().replacement();
        let replaced = {
            let mut state = self.ivars().state.borrow_mut();
            let Some(matcher) = state.find.matcher().cloned() else { return };
            let Some(tab) = state.writable_tab() else { return };
            let selection = tab.view.selections.primary().range();
            let current = tab.view.find.as_ref().filter(|r| r.is_fresh(tab.document.buffer.text()));
            let is_match = current.is_some_and(|r| {
                r.matches.binary_search_by(|m| m.start.cmp(&selection.start)).is_ok_and(|i| r.matches[i] == selection)
            });
            let expanded = is_match
                .then(|| ed_search::expand_one(tab.document.buffer.text(), selection.clone(), &matcher, &replacement))
                .flatten();
            match expanded {
                Some(bytes) => {
                    tab.view.selections = Selections::single(Selection::new(selection.start, selection.end));
                    editing::type_text(tab, &String::from_utf8_lossy(&bytes), Instant::now());
                    true
                }
                None => false,
            }
        };
        if replaced {
            self.after_change(true);
        }
        self.find_step(FindAction::Next);
    }

    /// すべて置換（計算用スレッド）。1回の Undo で戻る。
    pub(crate) fn replace_all_matches(&self) {
        let replacement = self.find_bar().replacement();
        let request = {
            let mut state = self.ivars().state.borrow_mut();
            let Some(matcher) = state.find.matcher().cloned() else { return };
            let Some(tab) = state.writable_tab() else { return };
            let buffer = &tab.document.buffer;
            let text = buffer.text().clone();
            ComputeRequest::ReplaceAll {
                tab: tab.id,
                range: 0..text.len(),
                text,
                matcher,
                replacement,
                base: buffer.next_add_offset(),
                cancel: Default::default(),
            }
        };
        self.compute().send(request);
    }

    /// すべて置換の結果。依頼した後に編集されていたら捨てる（件数の欄で知らせる）。
    pub(crate) fn finish_replace_all(
        &self,
        tab: TabId,
        original: ed_core::Text,
        base: u64,
        replaced: ed_search::Replaced,
    ) {
        {
            let mut state = self.ivars().state.borrow_mut();
            let Some(target) = state.workspace.tab_mut(tab) else { return };
            let buffer = &mut target.document.buffer;
            let notice = if replaced.count == 0 {
                "置換するものがありません".to_owned()
            } else if buffer.text().ptr_eq(&original) {
                let selections = editing::map_selections_by_line(&original, &replaced.text, &target.view.selections);
                let count = replaced.count;
                if buffer.replace_all(replaced.segment, base, replaced.text, &target.view.selections, Instant::now()) {
                    target.view.selections = selections;
                    format!("{count} 件を置換しました")
                } else {
                    "編集されたので置換しませんでした".to_owned()
                }
            } else {
                "編集されたので置換しませんでした".to_owned()
            };
            state.find.notice = Some(notice);
        }
        self.after_change(false);
    }

    /// 選択文字列を検索文字列にする（⌘E）。検索バーは開かない。
    pub(crate) fn use_selection_for_find(&self) {
        let Some(seed) = self.selected_seed() else { return };
        self.find_bar().set_pattern(&seed);
        self.find_query_changed();
    }

    /// デバッグ用: 検索バーの入力欄に文字列を入れる（`RIMBLE_DEBUG_ACTIONS`）。
    /// `field` は 0 = 検索、1 = 検索（正規表現モードにする）、2 = 置換。
    #[cfg(debug_assertions)]
    pub(crate) fn debug_set_find_field(&self, field: u8, value: &str) {
        let bar = self.find_bar();
        match field {
            2 => bar.replace_field.setStringValue(&objc2_foundation::NSString::from_str(value)),
            _ => {
                bar.set_pattern(value);
                let query = bar.query();
                bar.set_options(&ed_search::Query { regex: field == 1, ..query });
            }
        }
        self.find_query_changed();
    }

    fn selected_seed(&self) -> Option<String> {
        let state = self.ivars().state.borrow();
        let tab = state.workspace.active();
        let range = tab.view.selections.primary().range();
        if range.is_empty() || range.len() > find::MAX_SEED_BYTES {
            return None;
        }
        let selected = tab.document.buffer.text().slice_to_string(range);
        find::seed_pattern(&selected).map(str::to_owned)
    }

    fn focus_editor(&self) {
        if let Some(window) = self.window() {
            window.makeFirstResponder(Some(self));
        }
    }

    /// 検索バーの入力欄でのコマンド。Enter で次（⇧ で前、⌥ ですべて選択）、置換欄の Enter で置換、Esc で閉じる。
    pub(crate) fn find_field_command(&self, control: &NSControl, command: Sel) -> bool {
        let is_replace = self.ivars().find_bar.get().is_some_and(|bar| {
            let field: &NSControl = &bar.replace_field;
            std::ptr::eq(field, control)
        });
        let modifiers = NSApplication::sharedApplication(self.mtm())
            .currentEvent()
            .map_or(NSEventModifierFlags::empty(), |event| event.modifierFlags());
        if command == sel!(cancelOperation:) {
            self.close_find_bar();
        } else if command == sel!(insertNewline:) || command == sel!(insertNewlineIgnoringFieldEditor:) {
            if is_replace {
                self.replace_next();
            } else if modifiers.contains(NSEventModifierFlags::Option) {
                self.find_step(FindAction::SelectAll);
            } else {
                let forward = !modifiers.contains(NSEventModifierFlags::Shift);
                self.find_step(if forward { FindAction::Next } else { FindAction::Previous });
            }
        } else {
            return false;
        }
        true
    }

    /// エディタ自身がキー入力を受けているか（検索バーの入力欄にいる時は Undo などを横取りしない）。
    pub(crate) fn has_focus(&self) -> bool {
        let Some(responder) = self.window().and_then(|w| w.firstResponder()) else { return true };
        let me: &NSResponder = self;
        std::ptr::eq(&*responder, me)
    }
}
