//! 自前描画のエディタビュー（NSView サブクラス）と NSTextInputClient の実装。
//!
//! ウィンドウの内容全体（タブバー・行番号・テキスト）をこの1枚で描く。
//! IME のコールバックは `keyDown:` の中から再入するので、RefCell の借用は
//! `handleEvent` やモーダルダイアログを呼ぶ前に必ず解放すること。

use std::cell::{Cell, OnceCell, RefCell};
use std::time::Instant;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSControl, NSControlTextEditingDelegate, NSDragOperation, NSDraggingDestination, NSDraggingInfo, NSEvent,
    NSMenuItem, NSResponder, NSTextFieldDelegate, NSTextInputClient, NSTextView, NSView,
    NSViewLayerContentsRedrawPolicy,
};
use objc2_foundation::{
    NSArray, NSAttributedString, NSAttributedStringKey, NSNotFound, NSNotification, NSPoint, NSRange, NSRangePointer,
    NSRect, NSSize, NSString,
};
use objc2_quartz_core::{CALayer, CAMetalLayer};

use crate::commands;
use crate::compute_worker::ComputeWorker;
use crate::config_files::ConfigKind;
use crate::editor_mouse::Drag;
use crate::editor_state::EditorState;
use crate::file_drop;
use crate::find::FindAction;
use crate::find_bar::FindBar;
use crate::io_worker::IoWorker;
use crate::key_bindings::KeySource;
use crate::startup::StartupClock;

pub struct EditorIvars {
    pub(crate) state: RefCell<EditorState>,
    metal_layer: OnceCell<Retained<CAMetalLayer>>,
    /// 描画を予約済みか（同じランループ周回内の複数の変更を1フレームにまとめる）。
    redraw_pending: Cell<bool>,
    /// I/O スレッド（最初に使う時に起こす）。
    pub(crate) io: OnceCell<IoWorker>,
    /// 計算用スレッド（JSON・検索。最初に使う時に起こす）。
    pub(crate) compute: OnceCell<ComputeWorker>,
    /// 構文スレッド（シンタックスハイライト。最初に色を付ける時に起こす）。
    pub(crate) syntax: OnceCell<crate::syntax_worker::SyntaxWorker>,
    /// 検索バー（最初に開く時に作る）。
    pub(crate) find_bar: OnceCell<FindBar>,
    /// Markdown のプレビューの WebView（最初にプレビューの HTML が届いた時に作る）。
    pub(crate) preview_view: OnceCell<crate::preview_view::PreviewView>,
    /// コマンドパレット・タブ一覧の入力欄（最初に開く時に作る）と、開いている間の候補の行き先。
    pub(crate) palette_field: OnceCell<Retained<objc2_app_kit::NSTextField>>,
    pub(crate) palette_targets: RefCell<crate::palette_actions::PaletteTargets>,
    pub(crate) drag: Cell<Option<Drag>>,
    /// タブのドラッグ中の端での自動スクロールを予約済み。
    pub(crate) tab_autoscroll_pending: Cell<bool>,
    /// ウィンドウに最後に設定したタイトルと未保存の印（変わった時だけ設定し直す）。
    window_title: RefCell<(String, bool)>,
    /// session.json の書き出しを予約済み。
    pub(crate) session_write_pending: Cell<bool>,
    /// 未保存の編集の flush を予約済み。
    pub(crate) flush_pending: Cell<bool>,
    /// 起動時の待ち時間に間に合わなかったセッション（届いたら足す）。
    pub(crate) late_session: RefCell<Option<crossbeam_channel::Receiver<crate::io_worker::SessionLoad>>>,
    /// 読み込みを頼んだ設定・キーバインドの返事（`receive_config` で受け取る）。
    pub(crate) config_replies: RefCell<Vec<crossbeam_channel::Receiver<crate::config_io::ConfigLoad>>>,
    /// 有効なキーバインド。
    pub(crate) keymap: RefCell<crate::keymap::Keymap>,
    /// 続けて押すキーの、押し終えた分（⌘K ⌘D の ⌘K）。
    pub(crate) pending_keys: RefCell<Vec<crate::keymap::Stroke>>,
}

define_class!(
    // SAFETY:
    // - NSView のサブクラス化に特別な要件はない。
    // - EditorView は Drop を実装しない。
    #[unsafe(super(NSView, NSResponder, objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = EditorIvars]
    pub struct EditorView;

    // SAFETY: NSObjectProtocol に安全性の要件はない。
    unsafe impl NSObjectProtocol for EditorView {}

    /// NSView / NSResponder のオーバーライド。
    impl EditorView {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(isOpaque))]
        fn is_opaque(&self) -> bool {
            true
        }

        /// タブバー（タイトルバー領域）のクリックを AppKit のウィンドウ移動に取られないようにする。
        #[unsafe(method(mouseDownCanMoveWindow))]
        fn mouse_down_can_move_window(&self) -> bool {
            false
        }

        #[unsafe(method(wantsUpdateLayer))]
        fn wants_update_layer(&self) -> bool {
            true
        }

        #[unsafe(method_id(makeBackingLayer))]
        fn make_backing_layer(&self) -> Retained<CALayer> {
            let layer = CAMetalLayer::new();
            let _ = self.ivars().metal_layer.set(layer.clone());
            Retained::into_super(layer)
        }

        /// AppKit の表示サイクルから呼ばれた場合（ライブリサイズなど）。
        #[unsafe(method(updateLayer))]
        fn update_layer(&self) {
            self.render_now();
        }

        /// `request_redraw` が予約した描画。
        #[unsafe(method(renderScheduledFrame))]
        fn render_scheduled_frame(&self) {
            self.ivars().redraw_pending.set(false);
            self.render_now();
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            // SAFETY: スーパークラスの同名メソッドを同じ引数で呼ぶ。
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.ivars().state.borrow_mut().set_view_size(size);
            self.place_find_bar();
            self.place_palette();
            self.place_preview();
            self.request_redraw();
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn view_did_change_backing_properties(&self) {
            self.sync_geometry();
            self.request_redraw();
        }

        /// 続けて押すキー（⌘K ⌘D）とメニューにない割り当て。それ以外はメニューへ回す。
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            let handled = self.handle_key_binding(event, KeySource::KeyEquivalent);
            // SAFETY: NSView の performKeyEquivalent: をそのまま呼ぶ（子のビューへ渡す）。
            handled || unsafe { msg_send![super(self), performKeyEquivalent: event] }
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            if self.handle_key_binding(event, KeySource::KeyDown) {
                return;
            }
            self.ivars().state.borrow_mut().begin_input();
            // 借用を持たずに IME へ渡す（insertText: などが再入するため）。
            let handled = self.inputContext().is_some_and(|context| context.handleEvent(event));
            if !handled {
                let events = NSArray::from_retained_slice(&[event.retain()]);
                self.interpretKeyEvents(&events);
            }
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            {
                let mut state = self.ivars().state.borrow_mut();
                let (mut dx, mut dy) = (event.scrollingDeltaX(), event.scrollingDeltaY());
                if !event.hasPreciseScrollingDeltas() {
                    dx *= state.line_height();
                    dy *= state.line_height();
                }
                let point = self.convertPoint_fromView(event.locationInWindow(), None);
                // タブバーの上では縦のホイールも横に使う（マウスのホイールでもタブ列を送れるように）。
                // タブが収まっていて送れなければ、従来どおりテキストをスクロールする。
                let delta = if dx.abs() > dy.abs() { dx } else { dy };
                let on_tabs = point.y < crate::tab_bar::TAB_BAR_HEIGHT && state.scroll_tabs_by(-delta);
                if !on_tabs {
                    state.scroll_by(-dx, -dy);
                }
            }
            self.after_change(false);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            self.handle_mouse_down(event);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.handle_mouse_dragged(event);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            self.ivars().drag.set(None);
        }
    }

    /// メニューから（ファーストレスポンダ経由で）呼ばれるアクション。
    impl EditorView {
        #[unsafe(method(undo:))]
        fn undo_action(&self, _sender: Option<&AnyObject>) {
            self.undo_redo(true);
        }

        #[unsafe(method(redo:))]
        fn redo_action(&self, _sender: Option<&AnyObject>) {
            self.undo_redo(false);
        }

        #[unsafe(method(copy:))]
        fn copy_action(&self, _sender: Option<&AnyObject>) {
            self.copy_selection();
        }

        #[unsafe(method(cut:))]
        fn cut_action(&self, _sender: Option<&AnyObject>) {
            self.cut_selection();
        }

        #[unsafe(method(paste:))]
        fn paste_action(&self, _sender: Option<&AnyObject>) {
            self.paste_clipboard();
        }

        #[unsafe(method(selectAll:))]
        fn select_all_action(&self, _sender: Option<&AnyObject>) {
            self.run_command(commands::EditCommand::SelectAll);
        }

        #[unsafe(method(newDocument:))]
        fn new_document_action(&self, _sender: Option<&AnyObject>) {
            self.new_tab();
        }

        #[unsafe(method(openDocument:))]
        fn open_document_action(&self, _sender: Option<&AnyObject>) {
            self.open_with_panel();
        }

        #[unsafe(method(saveDocument:))]
        fn save_document_action(&self, _sender: Option<&AnyObject>) {
            self.save_active(false);
        }

        #[unsafe(method(saveDocumentAs:))]
        fn save_document_as_action(&self, _sender: Option<&AnyObject>) {
            self.save_active(true);
        }

        #[unsafe(method(closeTab:))]
        fn close_tab_action(&self, _sender: Option<&AnyObject>) {
            let index = self.ivars().state.borrow().workspace.active_index();
            self.close_tab(index);
        }

        #[unsafe(method(selectNextTab:))]
        fn select_next_tab_action(&self, _sender: Option<&AnyObject>) {
            self.select_tab_relative(1);
        }

        #[unsafe(method(selectPreviousTab:))]
        fn select_previous_tab_action(&self, _sender: Option<&AnyObject>) {
            self.select_tab_relative(-1);
        }

        #[unsafe(method(reopenWithEncoding:))]
        fn reopen_with_encoding_action(&self, sender: Option<&AnyObject>) {
            if let Some(tag) = menu_tag(sender) {
                self.reopen_with_encoding(tag);
            }
        }

        #[unsafe(method(saveWithEncoding:))]
        fn save_with_encoding_action(&self, sender: Option<&AnyObject>) {
            if let Some(tag) = menu_tag(sender) {
                self.save_with_encoding(tag);
            }
        }

        #[unsafe(method(convertLineEndings:))]
        fn convert_line_endings_action(&self, sender: Option<&AnyObject>) {
            if let Some(tag) = menu_tag(sender) {
                self.convert_line_endings(tag);
            }
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item_action(&self, item: &NSMenuItem) -> bool {
            self.validate_menu_item(item)
        }

        #[unsafe(method(showFindBar:))]
        fn show_find_bar_action(&self, _sender: Option<&AnyObject>) {
            self.show_find_bar(false);
        }

        #[unsafe(method(showReplaceBar:))]
        fn show_replace_bar_action(&self, _sender: Option<&AnyObject>) {
            self.show_find_bar(true);
        }

        #[unsafe(method(closeFindBar:))]
        fn close_find_bar_action(&self, _sender: Option<&AnyObject>) {
            self.close_find_bar();
        }

        #[unsafe(method(findNext:))]
        fn find_next_action(&self, _sender: Option<&AnyObject>) {
            self.find_step(FindAction::Next);
        }

        #[unsafe(method(findPrevious:))]
        fn find_previous_action(&self, _sender: Option<&AnyObject>) {
            self.find_step(FindAction::Previous);
        }

        #[unsafe(method(selectAllMatches:))]
        fn select_all_matches_action(&self, _sender: Option<&AnyObject>) {
            self.find_step(FindAction::SelectAll);
        }

        #[unsafe(method(useSelectionForFind:))]
        fn use_selection_for_find_action(&self, _sender: Option<&AnyObject>) {
            self.use_selection_for_find();
        }

        #[unsafe(method(replaceNext:))]
        fn replace_next_action(&self, _sender: Option<&AnyObject>) {
            self.replace_next();
        }

        #[unsafe(method(replaceAllMatches:))]
        fn replace_all_matches_action(&self, _sender: Option<&AnyObject>) {
            self.replace_all_matches();
        }

        #[unsafe(method(findOptionChanged:))]
        fn find_option_changed_action(&self, _sender: Option<&AnyObject>) {
            self.find_query_changed();
        }

        #[unsafe(method(showCommandPalette:))]
        fn show_command_palette_action(&self, _sender: Option<&AnyObject>) {
            self.show_command_palette();
        }

        #[unsafe(method(showTabList:))]
        fn show_tab_list_action(&self, _sender: Option<&AnyObject>) {
            self.show_tab_list();
        }

        #[unsafe(method(toggleMarkdownPreview:))]
        fn toggle_markdown_preview_action(&self, _sender: Option<&AnyObject>) {
            self.toggle_markdown_preview();
        }

        #[unsafe(method(formatJson:))]
        fn format_json_action(&self, _sender: Option<&AnyObject>) {
            self.format_json(ed_json::Style::Pretty);
        }

        #[unsafe(method(minifyJson:))]
        fn minify_json_action(&self, _sender: Option<&AnyObject>) {
            self.format_json(ed_json::Style::Minify);
        }

        #[unsafe(method(selectNextOccurrence:))]
        fn select_next_occurrence_action(&self, _sender: Option<&AnyObject>) {
            self.select_next_occurrence(false);
        }

        #[unsafe(method(skipOccurrence:))]
        fn skip_occurrence_action(&self, _sender: Option<&AnyObject>) {
            self.select_next_occurrence(true);
        }

        #[unsafe(method(addCaretAbove:))]
        fn add_caret_above_action(&self, _sender: Option<&AnyObject>) {
            self.add_caret_vertically(true);
        }

        #[unsafe(method(addCaretBelow:))]
        fn add_caret_below_action(&self, _sender: Option<&AnyObject>) {
            self.add_caret_vertically(false);
        }

        #[unsafe(method(splitSelectionIntoLines:))]
        fn split_selection_into_lines_action(&self, _sender: Option<&AnyObject>) {
            self.split_selection_into_lines();
        }

        #[unsafe(method(openSettings:))]
        fn open_settings_action(&self, _sender: Option<&AnyObject>) {
            self.open_config(ConfigKind::Settings);
        }

        #[unsafe(method(checkForUpdates:))]
        fn check_for_updates_action(&self, _sender: Option<&AnyObject>) {
            self.check_for_updates(true);
        }

        #[unsafe(method(openKeymap:))]
        fn open_keymap_action(&self, _sender: Option<&AnyObject>) {
            self.open_config(ConfigKind::Keymap);
        }

        #[unsafe(method(customizeColorScheme:))]
        fn customize_color_scheme_action(&self, _sender: Option<&AnyObject>) {
            self.customize_color_scheme();
        }

        /// Cmd+1〜9。メニュー項目の tag が番号（9 は最後のタブ）。
        #[unsafe(method(selectTabByNumber:))]
        fn select_tab_by_number_action(&self, sender: Option<&AnyObject>) {
            self.select_tab_number(menu_tag(sender).unwrap_or(1));
        }
    }

    // SAFETY: 各メソッドのシグネチャはプロトコル定義と一致する。
    // SAFETY: 各メソッドのシグネチャはプロトコル定義と一致する。
    unsafe impl NSControlTextEditingDelegate for EditorView {
        /// 検索バーの入力欄の文字が変わった。
        #[unsafe(method(controlTextDidChange:))]
        fn control_text_did_change(&self, notification: &NSNotification) {
            if self.palette_sent(notification) {
                self.palette_query_changed();
            } else {
                self.find_query_changed();
            }
        }

        /// パレットの入力欄から離れたら（他の入力欄をクリックした時など）閉じる。
        #[unsafe(method(controlTextDidEndEditing:))]
        fn control_text_did_end_editing(&self, notification: &NSNotification) {
            if self.palette_sent(notification) {
                self.palette_field_left();
            }
        }

        /// 検索バーの入力欄での Enter・Esc。
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn control_do_command(&self, control: &NSControl, _text_view: &NSTextView, command: Sel) -> bool {
            if self.is_palette_field(control) {
                self.palette_command(command)
            } else {
                self.find_field_command(control, command)
            }
        }
    }

    // SAFETY: NSControlTextEditingDelegate の他に要るメソッドはない（すべて任意）。
    unsafe impl NSTextFieldDelegate for EditorView {}

    /// Finder などからドロップされたファイルを新しいタブで開く（`file_drop.rs`）。
    // SAFETY: 各メソッドのシグネチャはプロトコル定義と一致する。
    unsafe impl NSDraggingDestination for EditorView {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            file_drop::operation(sender)
        }

        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            file_drop::operation(sender)
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag_operation(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            let paths = file_drop::dropped_paths(sender);
            let accepted = !paths.is_empty();
            if accepted {
                self.open_paths(paths);
            }
            accepted
        }
    }

    // SAFETY: 各メソッドのシグネチャはプロトコル定義と一致する。
    unsafe impl NSTextInputClient for EditorView {
        #[unsafe(method(insertText:replacementRange:))]
        fn insert_text(&self, string: &AnyObject, replacement: NSRange) {
            let text = string_from_input(string);
            self.ivars().state.borrow_mut().insert_text(&text, range_option(replacement), Instant::now());
            self.after_change(true);
        }

        #[unsafe(method(doCommandBySelector:))]
        fn do_command_by_selector(&self, selector: Sel) {
            let name = selector.name().to_str().unwrap_or_default();
            if let Some(command) = commands::from_selector(name) {
                self.run_command(command);
            }
        }

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn set_marked_text(&self, string: &AnyObject, selected: NSRange, replacement: NSRange) {
            let text = string_from_input(string);
            let selected = selected.location..selected.location + selected.length;
            let now = Instant::now();
            self.ivars().state.borrow_mut().set_marked_text(&text, selected, range_option(replacement), now);
            self.after_change(true);
        }

        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            self.ivars().state.borrow_mut().unmark_text(Instant::now());
            self.after_change(true);
        }

        #[unsafe(method(selectedRange))]
        fn selected_range(&self) -> NSRange {
            let range = self.ivars().state.borrow().selected_range_utf16();
            NSRange::new(range.start, range.end - range.start)
        }

        #[unsafe(method(markedRange))]
        fn marked_range(&self) -> NSRange {
            match self.ivars().state.borrow().marked_range_utf16() {
                Some(range) => NSRange::new(range.start, range.end - range.start),
                None => NSRange::new(NSNotFound as usize, 0),
            }
        }

        #[unsafe(method(hasMarkedText))]
        fn has_marked_text(&self) -> bool {
            self.ivars().state.borrow().has_marked_text()
        }

        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        fn attributed_substring(&self, range: NSRange, actual: NSRangePointer) -> Option<Retained<NSAttributedString>> {
            let requested = range.location..range.location.saturating_add(range.length);
            let (text, actual_range) = self.ivars().state.borrow().substring_utf16(requested);
            write_range(actual, actual_range.start, actual_range.end);
            Some(NSAttributedString::from_nsstring(&NSString::from_str(&text)))
        }

        #[unsafe(method_id(validAttributesForMarkedText))]
        fn valid_attributes_for_marked_text(&self) -> Retained<NSArray<NSAttributedStringKey>> {
            NSArray::new()
        }

        #[unsafe(method(firstRectForCharacterRange:actualRange:))]
        fn first_rect_for_character_range(&self, range: NSRange, actual: NSRangePointer) -> NSRect {
            let start = range.location;
            let end = range.location.saturating_add(range.length);
            write_range(actual, start, end);
            let rect = self.ivars().state.borrow_mut().rect_for_utf16_range(start, end);
            let in_window = self.convertRect_toView(rect, None);
            match self.window() {
                Some(window) => window.convertRectToScreen(in_window),
                None => in_window,
            }
        }

        #[unsafe(method(characterIndexForPoint:))]
        fn character_index_for_point(&self, point: NSPoint) -> usize {
            let Some(window) = self.window() else { return NSNotFound as usize };
            let in_view = self.convertPoint_fromView(window.convertPointFromScreen(point), None);
            self.ivars().state.borrow_mut().utf16_at_point(in_view)
        }
    }
);

impl EditorView {
    pub fn new(mtm: objc2_foundation::MainThreadMarker, frame: NSRect, startup: StartupClock) -> Retained<Self> {
        let ivars = EditorIvars {
            state: RefCell::new(EditorState::new(startup)),
            metal_layer: OnceCell::new(),
            redraw_pending: Cell::new(false),
            io: OnceCell::new(),
            compute: OnceCell::new(),
            syntax: OnceCell::new(),
            find_bar: OnceCell::new(),
            preview_view: OnceCell::new(),
            palette_field: OnceCell::new(),
            palette_targets: RefCell::new(crate::palette_actions::PaletteTargets::None),
            drag: Cell::new(None),
            tab_autoscroll_pending: Cell::new(false),
            window_title: RefCell::new((String::new(), false)),
            session_write_pending: Cell::new(false),
            flush_pending: Cell::new(false),
            late_session: RefCell::new(None),
            config_replies: RefCell::new(Vec::new()),
            keymap: RefCell::new(crate::keymap::Keymap::default()),
            pending_keys: RefCell::new(Vec::new()),
        };
        let this = Self::alloc(mtm).set_ivars(ivars);
        // SAFETY: NSView の指定イニシャライザ。
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        this.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::OnSetNeedsDisplay);
        this.setWantsLayer(true);
        file_drop::register(&this);
        this.ivars().state.borrow_mut().set_view_size(frame.size);
        this
    }

    /// 起動直後、ランループ開始前に最初のフレームを描く。
    pub fn render_first_frame(&self) {
        self.render_now();
    }

    /// 次のランループ周回で1回だけ描画する。アイドル時は何もしない（CPU 0%）。
    ///
    /// AppKit の `setNeedsDisplay` だけに頼らないのは、表示サイクルを待たずに描けば
    /// 入力から表示までが短くなり、ウィンドウが非アクティブな Space にあっても描けるため。
    pub(crate) fn request_redraw(&self) {
        if self.ivars().redraw_pending.replace(true) {
            return;
        }
        // SAFETY: renderScheduledFrame は引数を取らない（withObject は無視される）。
        // performSelectorOnMainThread はコモンモードで実行されるのでライブリサイズ中も描ける。
        let _: () = unsafe {
            msg_send![
                self,
                performSelectorOnMainThread: sel!(renderScheduledFrame),
                withObject: None::<&AnyObject>,
                waitUntilDone: false
            ]
        };
    }

    fn render_now(&self) {
        let Some(layer) = self.ivars().metal_layer.get() else { return };
        self.sync_geometry();
        self.request_syntax();
        self.ivars().state.borrow_mut().render(layer);
    }

    /// 倍率とビューの大きさを状態へ反映する。
    fn sync_geometry(&self) {
        let scale = self.window().map_or(1.0, |w| w.backingScaleFactor());
        let mut state = self.ivars().state.borrow_mut();
        state.set_scale(scale);
        state.set_view_size(self.bounds().size);
    }

    /// フルスクリーンに入る・出る時（ウィンドウのデリゲートから）。タブ列の左端が変わる。
    pub(crate) fn set_full_screen(&self, full_screen: bool) {
        self.ivars().state.borrow_mut().full_screen = full_screen;
        self.request_redraw();
    }

    /// 状態が変わった後に呼ぶ。`reveal_cursor` ならキャレットが見えるようスクロールする。
    pub(crate) fn after_change(&self, reveal_cursor: bool) {
        if reveal_cursor {
            self.ivars().state.borrow_mut().reveal_cursor();
        }
        if let Some(context) = self.inputContext() {
            context.invalidateCharacterCoordinates();
        }
        self.restore_active_if_pending();
        self.refresh_search();
        self.sync_preview();
        self.sync_window_title();
        self.request_redraw();
        self.schedule_persistence();
    }

    /// ウィンドウのタイトル（Mission Control やウィンドウメニューに出る）と未保存の印を合わせる。
    fn sync_window_title(&self) {
        let (title, dirty) = {
            let state = self.ivars().state.borrow();
            let tab = state.workspace.active();
            (tab.title(), tab.is_dirty())
        };
        let mut cached = self.ivars().window_title.borrow_mut();
        if cached.0 == title && cached.1 == dirty {
            return;
        }
        if let Some(window) = self.window() {
            window.setTitle(&NSString::from_str(&title));
            window.setDocumentEdited(dirty);
        }
        *cached = (title, dirty);
    }

    pub(crate) fn run_command(&self, command: commands::EditCommand) {
        let reveal = {
            let mut state = self.ivars().state.borrow_mut();
            if state.editable_tab().is_none() {
                return;
            }
            let reveal = state.apply(command, Instant::now());
            if state.take_refused() {
                objc2_app_kit::NSBeep();
            }
            reveal
        };
        if command == commands::EditCommand::SingleCaret && self.find_bar_visible() {
            self.close_find_bar();
        }
        self.after_change(reveal);
    }
}

impl EditorView {
    /// 通知を送ったのがパレットの入力欄か。
    fn palette_sent(&self, notification: &NSNotification) -> bool {
        let sender = notification.object();
        let sender = sender.as_deref().and_then(|object| object.downcast_ref::<NSControl>());
        sender.is_some_and(|control| self.is_palette_field(control))
    }
}

/// メニュー項目から呼ばれたアクションの tag。
fn menu_tag(sender: Option<&AnyObject>) -> Option<usize> {
    let item = sender?.downcast_ref::<NSMenuItem>()?;
    usize::try_from(item.tag()).ok()
}

/// insertText: / setMarkedText: の引数は NSString か NSAttributedString。
fn string_from_input(object: &AnyObject) -> String {
    if let Some(attributed) = object.downcast_ref::<NSAttributedString>() {
        return attributed.string().to_string();
    }
    object.downcast_ref::<NSString>().map(NSString::to_string).unwrap_or_default()
}

fn range_option(range: NSRange) -> Option<std::ops::Range<usize>> {
    (range.location != NSNotFound as usize).then(|| range.location..range.location + range.length)
}

fn write_range(pointer: NSRangePointer, start: usize, end: usize) {
    if pointer.is_null() {
        return;
    }
    // SAFETY: AppKit から渡された非 null の NSRange へのポインタ。
    unsafe { pointer.write(NSRange::new(start, end.saturating_sub(start))) };
}
