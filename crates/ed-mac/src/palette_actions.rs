//! コマンドパレット（⇧⌘P）: メインメニューの使える項目を候補にし、入力で絞り込んで実行する。
//! 入力欄は AppKit の NSTextField、背景と候補の一覧は Metal で描く（scene_chrome::palette）。

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadOnly, sel};
use objc2_app_kit::{NSApplication, NSControl, NSEventModifierFlags, NSFont, NSMenu, NSMenuItem, NSTextField};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use crate::editor_view::EditorView;
use crate::palette::{MAX_ROWS, PaletteItem, PaletteLayout, PaletteState, shortcut_label};
use crate::scene::TEXT_TOP;

const FIELD_FONT_SIZE: f64 = 14.0;
/// メニューの階層の区切り。
const PATH_SEPARATOR: &str = " › ";

impl EditorView {
    fn palette_field(&self) -> &NSTextField {
        self.ivars().palette_field.get_or_init(|| {
            let field = NSTextField::textFieldWithString(&NSString::new(), self.mtm());
            field.setPlaceholderString(Some(&NSString::from_str("コマンドを入力")));
            field.setUsesSingleLineMode(true);
            field.setFont(Some(&NSFont::systemFontOfSize(FIELD_FONT_SIZE)));
            // SAFETY: デリゲート（このビュー）は入力欄より長く生きる（入力欄はこのビューの子）。
            unsafe { field.setDelegate(Some(ProtocolObject::from_ref(self))) };
            field.setHidden(true);
            self.addSubview(&field);
            field
        })
    }

    /// パレットを開く。候補は今使えるメニュー項目。
    pub(crate) fn show_command_palette(&self) {
        self.cancel_composition();
        let app = NSApplication::sharedApplication(self.mtm());
        let (items, entries) = collect_menu_items(&app, &|item: &NSMenuItem| self.palette_can_run(item));
        *self.ivars().palette_items.borrow_mut() = items;
        self.ivars().state.borrow_mut().palette = Some(PaletteState::new(entries));
        // プレビューの WebView を隠す（パレットの一覧は Metal で描くので、WebView の下になる）。
        self.sync_preview();
        let field = self.palette_field();
        field.setStringValue(&NSString::new());
        self.place_palette();
        field.setHidden(false);
        if let Some(window) = self.window() {
            window.makeFirstResponder(Some(field));
        }
        self.request_redraw();
    }

    /// 候補に入れるか。このビューのアクションはビュー自身の判定（validateMenuItem:）で、
    /// それ以外（アプリ・ウィンドウのもの）はメニューの有効・無効で決める。
    fn palette_can_run(&self, item: &NSMenuItem) -> bool {
        let Some(action) = item.action() else { return false };
        if action == sel!(showCommandPalette:) {
            return false;
        }
        if self.respondsToSelector(action) { self.validate_menu_item(item) } else { item.isEnabled() }
    }

    /// パレットを閉じる。`focus_editor` ならエディタへ戻る。
    pub(crate) fn close_palette(&self, focus_editor: bool) {
        if self.ivars().state.borrow_mut().palette.take().is_none() {
            return;
        }
        self.ivars().palette_items.borrow_mut().clear();
        if let Some(field) = self.ivars().palette_field.get() {
            field.setHidden(true);
        }
        if focus_editor && let Some(window) = self.window() {
            window.makeFirstResponder(Some(self));
        }
        self.sync_preview();
        self.request_redraw();
    }

    /// ビューの大きさが変わった時。
    pub(crate) fn place_palette(&self) {
        let Some(field) = self.ivars().palette_field.get() else { return };
        let (width, line_height) = {
            let state = self.ivars().state.borrow();
            (state.geometry().width, state.line_height())
        };
        let (x, y, w, h) = PaletteLayout::new(width, TEXT_TOP, line_height).field();
        field.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)));
    }

    pub(crate) fn is_palette_field(&self, control: &NSControl) -> bool {
        self.ivars().palette_field.get().is_some_and(|field| {
            let field: &NSControl = field;
            std::ptr::eq(field, control)
        })
    }

    /// 入力が変わった。
    pub(crate) fn palette_query_changed(&self) {
        let Some(field) = self.ivars().palette_field.get() else { return };
        let query = field.stringValue().to_string();
        if let Some(palette) = &mut self.ivars().state.borrow_mut().palette {
            palette.set_query(&query);
        }
        self.request_redraw();
    }

    /// デバッグ用: パレットの入力欄に文字列を入れる（`None` なら Enter）。
    #[cfg(debug_assertions)]
    pub(crate) fn debug_palette(&self, query: Option<&str>) {
        match query {
            Some(query) => {
                self.palette_field().setStringValue(&NSString::from_str(query));
                self.palette_query_changed();
            }
            None => {
                self.palette_command(sel!(insertNewline:));
            }
        }
    }

    /// 入力欄でのキー: ↑↓ で選択、Enter で実行、Esc で閉じる。
    pub(crate) fn palette_command(&self, command: Sel) -> bool {
        let delta = if command == sel!(moveUp:) {
            -1
        } else if command == sel!(moveDown:) {
            1
        } else if command == sel!(insertNewline:) {
            self.run_palette_choice();
            return true;
        } else if command == sel!(cancelOperation:) {
            self.close_palette(true);
            return true;
        } else {
            return false;
        };
        if let Some(palette) = &mut self.ivars().state.borrow_mut().palette {
            palette.move_selection(delta);
        }
        self.request_redraw();
        true
    }

    /// 選んでいる項目を実行する。パレットを閉じてエディタへ戻ってから、メニューから選んだ時と同じように送る。
    fn run_palette_choice(&self) {
        let chosen = self.ivars().state.borrow().palette.as_ref().and_then(PaletteState::chosen);
        let item = chosen.and_then(|i| self.ivars().palette_items.borrow().get(i).cloned());
        self.close_palette(true);
        let Some(item) = item else { return };
        let Some(action) = item.action() else { return };
        let app = NSApplication::sharedApplication(self.mtm());
        // このビューのアクションはビューへ直接送る（キーウィンドウがない時もレスポンダチェーンを辿らずに届く）。
        let me: &AnyObject = self;
        let target = self.respondsToSelector(action).then_some(me);
        // SAFETY: メニュー項目自身のアクションを、メニューから選んだ時と同じく送り手をその項目にして送る。
        unsafe { app.sendAction_to_from(action, target, Some(&item)) };
    }

    /// パレットを開いている時のクリック。一覧の行なら実行、パレットの外なら閉じる。処理したら true。
    pub(crate) fn palette_mouse_down(&self, point: NSPoint) -> bool {
        let hit = {
            let mut state = self.ivars().state.borrow_mut();
            let width = state.geometry().width;
            let line_height = state.line_height();
            let Some(palette) = &mut state.palette else { return false };
            let layout = PaletteLayout::new(width, TEXT_TOP, line_height);
            let first = palette.first_row();
            let rows = palette.visible().len().saturating_sub(first).min(MAX_ROWS);
            match layout.row_at(point.x, point.y, rows) {
                Some(row) => {
                    palette.select(first + row);
                    Some(true)
                }
                None => (!layout.contains(point.x, point.y, rows)).then_some(false),
            }
        };
        match hit {
            Some(true) => self.run_palette_choice(),
            Some(false) => self.close_palette(true),
            None => {}
        }
        true
    }
}

/// メニューの使える項目（区切り・隠れた項目・代替項目と、`usable` が false の項目は除く）と、その候補。
fn collect_menu_items(
    app: &NSApplication,
    usable: &dyn Fn(&NSMenuItem) -> bool,
) -> (Vec<Retained<NSMenuItem>>, Vec<PaletteItem>) {
    let mut items = Vec::new();
    let mut entries = Vec::new();
    if let Some(main) = app.mainMenu() {
        for holder in main.itemArray() {
            if let Some(menu) = holder.submenu() {
                collect(&menu, &menu.title().to_string(), usable, &mut items, &mut entries);
            }
        }
    }
    (items, entries)
}

fn collect(
    menu: &NSMenu,
    path: &str,
    usable: &dyn Fn(&NSMenuItem) -> bool,
    items: &mut Vec<Retained<NSMenuItem>>,
    entries: &mut Vec<PaletteItem>,
) {
    menu.update();
    for item in menu.itemArray() {
        if item.isSeparatorItem() || item.isHidden() || item.isAlternate() {
            continue;
        }
        let title = format!("{path}{PATH_SEPARATOR}{}", item.title());
        if let Some(submenu) = item.submenu() {
            collect(&submenu, &title, usable, items, entries);
            continue;
        }
        if !usable(&item) {
            continue;
        }
        let mods = item.keyEquivalentModifierMask();
        let has = |flag| mods.contains(flag);
        let shortcut = shortcut_label(
            &item.keyEquivalent().to_string(),
            has(NSEventModifierFlags::Control),
            has(NSEventModifierFlags::Option),
            has(NSEventModifierFlags::Shift),
            has(NSEventModifierFlags::Command),
        );
        entries.push(PaletteItem { title, shortcut });
        items.push(item);
    }
}
