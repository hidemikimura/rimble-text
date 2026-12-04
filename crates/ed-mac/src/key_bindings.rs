//! キーバインドの実行: 続けて押すキー（⌘K ⌘D）と、メニューにないコマンドの割り当て。
//!
//! 1打でメニュー項目に付いた割り当ては AppKit のメニューが実行する（項目の有効・無効の判定と点滅もそちら）。

use objc2::runtime::{AnyObject, NSObjectProtocol, Sel};
use objc2::{DefinedClass, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags};

use crate::commands;
use crate::editor_view::EditorView;
use crate::keymap::{Binding, Lookup, Stroke};
use crate::menu;

/// キーイベントがどこから来たか。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeySource {
    /// performKeyEquivalent:（この後メニューにも渡る）。
    KeyEquivalent,
    /// keyDown:（メニューを通らなかった。1打の割り当てもここで実行する）。
    KeyDown,
}

impl EditorView {
    /// 割り当てのあるキーなら実行して `true`。IME の変換中は何もしない。
    pub(crate) fn handle_key_binding(&self, event: &NSEvent, source: KeySource) -> bool {
        if self.ivars().state.borrow().has_marked_text() {
            return false;
        }
        // performKeyEquivalent: は子の入力欄（検索バー・パレット）にフォーカスがある時もこのビューに来る。
        // 入力欄で打ったキーはメニューにだけ任せ、続けて押すキーやエディタのコマンドには使わない。
        if source == KeySource::KeyEquivalent && !self.has_focus() {
            self.ivars().pending_keys.borrow_mut().clear();
            return false;
        }
        let Some(stroke) = stroke_of(event) else { return false };
        let mut pressed = self.ivars().pending_keys.borrow().clone();
        pressed.push(stroke.clone());
        let binding = {
            let keymap = self.ivars().keymap.borrow();
            match keymap.lookup(&pressed) {
                Lookup::Prefix => {
                    *self.ivars().pending_keys.borrow_mut() = pressed;
                    return true;
                }
                Lookup::None => None,
                Lookup::Command(binding) => {
                    let on_menu = pressed.len() == 1
                        && keymap.menu_key(&binding.command, binding.tag.unwrap_or(0)) == Some(&stroke);
                    if on_menu && source == KeySource::KeyEquivalent {
                        return false;
                    }
                    Some(binding.clone())
                }
            }
        };
        let was_chord = !std::mem::take(&mut *self.ivars().pending_keys.borrow_mut()).is_empty();
        match binding {
            Some(binding) => {
                self.run_binding(&binding);
                true
            }
            // 続けて押すキーの2打目が外れたら、そのキーは捨てる（Sublime と同じ）。
            None => was_chord,
        }
    }

    /// 編集コマンドならそのまま、メニューにあればメニュー項目として、なければアクションとして送る。
    fn run_binding(&self, binding: &Binding) {
        if let Some(command) = commands::from_selector(&binding.command) {
            self.run_command(command);
            return;
        }
        let app = NSApplication::sharedApplication(self.mtm());
        if let Some(main_menu) = app.mainMenu()
            && menu::perform(&main_menu, &binding.command, binding.tag)
        {
            return;
        }
        let Ok(name) = std::ffi::CString::new(binding.command.as_str()) else { return };
        let action = Sel::register(&name);
        let sender: &AnyObject = self;
        // SAFETY: 送り手を1つ受け取るアクション。ターゲットなし（ファーストレスポンダから辿る）。
        let sent = unsafe { app.sendAction_to_from(action, None, Some(sender)) };
        if !sent && self.respondsToSelector(action) {
            // SAFETY: 同上。エディタビューが実装している。
            unsafe { app.sendAction_to_from(action, Some(sender), Some(sender)) };
        }
    }
}

fn stroke_of(event: &NSEvent) -> Option<Stroke> {
    let chars = event.charactersByApplyingModifiers(NSEventModifierFlags::empty())?.to_string();
    let flags = event.modifierFlags();
    Stroke::from_event(
        &chars,
        flags.contains(NSEventModifierFlags::Command),
        flags.contains(NSEventModifierFlags::Control),
        flags.contains(NSEventModifierFlags::Option),
        flags.contains(NSEventModifierFlags::Shift),
    )
}
