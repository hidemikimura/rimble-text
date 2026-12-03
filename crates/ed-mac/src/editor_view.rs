//! 自前描画のエディタビュー（NSView サブクラス）と NSTextInputClient の実装。
//!
//! 描画は layer-backed（CAMetalLayer）で、`setNeedsDisplay` → `updateLayer` の時だけ行う。
//! IME のコールバックは `keyDown:` の中から再入するので、RefCell の借用は
//! `handleEvent` を呼ぶ前に必ず解放すること。

use std::cell::{Cell, OnceCell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, Sel};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{NSEvent, NSResponder, NSTextInputClient, NSView, NSViewLayerContentsRedrawPolicy};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSAttributedString, NSAttributedStringKey, NSNotFound, NSPoint, NSRange, NSRangePointer,
    NSRect, NSSize, NSString,
};
use objc2_quartz_core::{CALayer, CAMetalLayer};

use crate::editor_state::EditorState;
use crate::scratch_buffer::Cursor;
use crate::startup::StartupClock;

pub struct EditorIvars {
    state: RefCell<EditorState>,
    metal_layer: OnceCell<Retained<CAMetalLayer>>,
    /// 描画を予約済みか（同じランループ周回内の複数の変更を1フレームにまとめる）。
    redraw_pending: Cell<bool>,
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
            self.request_redraw();
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn view_did_change_backing_properties(&self) {
            self.sync_geometry();
            self.request_redraw();
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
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
                let mut delta = event.scrollingDeltaY();
                if !event.hasPreciseScrollingDeltas() {
                    delta *= state.line_height();
                }
                state.scroll_by(-delta);
            }
            self.after_change(false);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if let Some(context) = self.inputContext() {
                context.discardMarkedText();
            }
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            {
                let mut state = self.ivars().state.borrow_mut();
                state.buffer.unmark_text();
                let (line, byte) = state.display_position_at_point(point);
                state.buffer.set_cursor(Cursor { line, byte });
            }
            self.after_change(false);
        }
    }

    // SAFETY: 各メソッドのシグネチャはプロトコル定義と一致する。
    unsafe impl NSTextInputClient for EditorView {
        #[unsafe(method(insertText:replacementRange:))]
        fn insert_text(&self, string: &AnyObject, replacement: NSRange) {
            let text = string_from_input(string);
            self.ivars().state.borrow_mut().buffer.insert_text(&text, range_option(replacement));
            self.after_change(true);
        }

        #[unsafe(method(doCommandBySelector:))]
        fn do_command_by_selector(&self, selector: Sel) {
            if self.run_command(selector) {
                self.after_change(true);
            }
        }

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn set_marked_text(&self, string: &AnyObject, selected: NSRange, replacement: NSRange) {
            let text = string_from_input(string);
            let selected = selected.location..selected.location + selected.length;
            self.ivars().state.borrow_mut().buffer.set_marked_text(&text, selected, range_option(replacement));
            self.after_change(true);
        }

        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            self.ivars().state.borrow_mut().buffer.unmark_text();
            self.after_change(true);
        }

        #[unsafe(method(selectedRange))]
        fn selected_range(&self) -> NSRange {
            let range = self.ivars().state.borrow().buffer.selected_range_utf16();
            NSRange::new(range.start, range.end - range.start)
        }

        #[unsafe(method(markedRange))]
        fn marked_range(&self) -> NSRange {
            match self.ivars().state.borrow().buffer.marked_range_utf16() {
                Some(range) => NSRange::new(range.start, range.end - range.start),
                None => NSRange::new(NSNotFound as usize, 0),
            }
        }

        #[unsafe(method(hasMarkedText))]
        fn has_marked_text(&self) -> bool {
            self.ivars().state.borrow().buffer.marked().is_some()
        }

        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        fn attributed_substring(&self, range: NSRange, actual: NSRangePointer) -> Option<Retained<NSAttributedString>> {
            let (text, actual_range) = self
                .ivars()
                .state
                .borrow()
                .buffer
                .substring_utf16(range.location..range.location.saturating_add(range.length));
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
    pub fn new(mtm: MainThreadMarker, frame: NSRect, startup: StartupClock) -> Retained<Self> {
        let ivars = EditorIvars {
            state: RefCell::new(EditorState::new(startup)),
            metal_layer: OnceCell::new(),
            redraw_pending: Cell::new(false),
        };
        let this = Self::alloc(mtm).set_ivars(ivars);
        // SAFETY: NSView の指定イニシャライザ。
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        this.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::OnSetNeedsDisplay);
        this.setWantsLayer(true);
        this.ivars().state.borrow_mut().set_view_size(frame.size);
        this.setNeedsDisplay(true);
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
    fn request_redraw(&self) {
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
        self.ivars().state.borrow_mut().render(layer);
    }

    /// 倍率とビューの大きさを状態へ反映する。
    fn sync_geometry(&self) {
        let scale = self.window().map_or(1.0, |w| w.backingScaleFactor());
        let mut state = self.ivars().state.borrow_mut();
        state.set_scale(scale);
        state.set_view_size(self.bounds().size);
    }

    /// 状態が変わった後に呼ぶ。編集なら必要に応じてキャレットが見えるようスクロールする。
    fn after_change(&self, reveal_cursor: bool) {
        if reveal_cursor {
            self.ivars().state.borrow_mut().reveal_cursor();
        }
        if let Some(context) = self.inputContext() {
            context.invalidateCharacterCoordinates();
        }
        self.request_redraw();
    }

    /// AppKit の標準コマンド（キーバインド経由）を実行する。対応していれば true。
    fn run_command(&self, selector: Sel) -> bool {
        let mut state = self.ivars().state.borrow_mut();
        let buffer = &mut state.buffer;
        match selector {
            s if s == sel!(insertNewline:) => buffer.insert_text("\n", None),
            s if s == sel!(insertTab:) => buffer.insert_text("    ", None),
            s if s == sel!(deleteBackward:) => buffer.delete_backward(),
            s if s == sel!(deleteForward:) => buffer.delete_forward(),
            s if s == sel!(moveLeft:) => buffer.move_left(),
            s if s == sel!(moveRight:) => buffer.move_right(),
            s if s == sel!(moveUp:) => buffer.move_vertical(-1),
            s if s == sel!(moveDown:) => buffer.move_vertical(1),
            _ => return false,
        }
        true
    }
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
