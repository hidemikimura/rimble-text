//! デバッグビルド専用: キー入力とクリックを、このアプリの中だけで作って送る（`RIMBLE_DEBUG_ACTIONS` の `key=`・`click=`）。
//! システムへ送るのと違い、前面にある利用者のアプリには届かない。キーの経路（メニュー・WebView・入力欄）や
//! クリックでのフォーカスの移り方まで、実際の操作と同じ順に確かめるため。

use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSMenu};
use objc2_foundation::{MainThreadMarker, NSPoint, NSString};

use crate::editor_actions::with_view;
use crate::editor_view::EditorView;

/// US 配列のキーコード（`key=` で使う文字だけ）。
const KEY_CODES: &[(&str, u16)] = &[
    ("a", 0),
    ("s", 1),
    ("d", 2),
    ("f", 3),
    ("h", 4),
    ("g", 5),
    ("z", 6),
    ("x", 7),
    ("c", 8),
    ("v", 9),
    ("b", 11),
    ("q", 12),
    ("w", 13),
    ("e", 14),
    ("r", 15),
    ("y", 16),
    ("t", 17),
    ("1", 18),
    ("2", 19),
    ("3", 20),
    ("4", 21),
    ("6", 22),
    ("5", 23),
    ("9", 25),
    ("7", 26),
    ("8", 28),
    ("0", 29),
    ("]", 30),
    ("o", 31),
    ("u", 32),
    ("[", 33),
    ("i", 34),
    ("p", 35),
    ("l", 37),
    ("j", 38),
    ("k", 40),
    (",", 43),
    ("n", 45),
    ("m", 46),
    ("enter", 36),
    ("tab", 48),
    ("space", 49),
    ("escape", 53),
    ("down", 125),
    ("up", 126),
];

/// `super+shift+p` の形のキーを1回押す。アプリが前面にない（キーウィンドウがない）時も同じ結果になるよう、
/// NSApplication と同じ順（ウィンドウのキー割り当て → メニュー → ファーストレスポンダの keyDown:）で自分で配る。
pub fn send_key(spec: &str) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let mut flags = NSEventModifierFlags::empty();
    let mut key = "";
    for part in spec.split('+') {
        match part {
            "super" => flags |= NSEventModifierFlags::Command,
            "shift" => flags |= NSEventModifierFlags::Shift,
            "ctrl" => flags |= NSEventModifierFlags::Control,
            "alt" => flags |= NSEventModifierFlags::Option,
            other => key = other,
        }
    }
    let Some(&(_, code)) = KEY_CODES.iter().find(|(name, _)| *name == key) else {
        eprintln!("[debug] unknown key {spec}");
        return;
    };
    let chars = match key {
        "enter" => "\r".to_owned(),
        "tab" => "\t".to_owned(),
        "space" => " ".to_owned(),
        "escape" => "\u{1b}".to_owned(),
        "down" => "\u{f701}".to_owned(),
        "up" => "\u{f700}".to_owned(),
        _ if flags.contains(NSEventModifierFlags::Shift) => key.to_uppercase(),
        _ => key.to_owned(),
    };
    let app = NSApplication::sharedApplication(mtm);
    let Some(window) = app.keyWindow().or_else(|| app.windows().firstObject()) else { return };
    let window_number = window.windowNumber();
    let text = NSString::from_str(&chars);
    // charactersIgnoringModifiers は Shift だけは反映する（⇧⌘P なら "P"）。
    let plain = NSString::from_str(&chars);
    let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown, NSPoint::new(0.0, 0.0), flags, 0.0, window_number, None, &text, &plain, false, code,
    );
    let Some(event) = event else { return };
    let shortcut = flags.intersects(NSEventModifierFlags::Command | NSEventModifierFlags::Control);
    let route = with_menu_targets(&app, || {
        if shortcut && window.performKeyEquivalent(&event) {
            "window"
        } else if shortcut && app.mainMenu().is_some_and(|menu| menu.performKeyEquivalent(&event)) {
            "menu"
        } else {
            window.sendEvent(&event);
            "keyDown"
        }
    });
    eprintln!("[debug] key {spec} → {route}");
}

/// 前面にないアプリにはキーウィンドウがなく、メニューの宛先なしのアクションがどこにも届かない。その間だけ、
/// エディタビューが受けるアクションの項目の宛先をビューにして `send` を実行する（メニューのキーの照合は AppKit のまま）。
fn with_menu_targets(app: &NSApplication, send: impl FnOnce() -> &'static str) -> &'static str {
    let menu = app.mainMenu().filter(|_| app.keyWindow().is_none());
    let Some(menu) = menu else { return send() };
    let mut send = Some(send);
    let mut route = "";
    with_view(|view| {
        let target: &AnyObject = view;
        set_targets(&menu, view, Some(target));
        route = send.take().map_or("", |send| send());
        set_targets(&menu, view, None);
    });
    route
}

fn set_targets(menu: &NSMenu, view: &EditorView, target: Option<&AnyObject>) {
    for item in menu.itemArray() {
        if let Some(submenu) = item.submenu() {
            set_targets(&submenu, view, target);
        } else if item.action().is_some_and(|action| view.respondsToSelector(action)) {
            // SAFETY: 宛先は項目より長く生きるビュー（照合の後すぐ外す）。
            unsafe { item.setTarget(target) };
        }
    }
}

/// エディタビューの座標（左上が原点）`x,y` を1回クリックする。
pub fn send_click(spec: &str) {
    let Some((x, y)) = spec.split_once(',') else { return };
    let (Ok(x), Ok(y)) = (x.trim().parse::<f64>(), y.trim().parse::<f64>()) else { return };
    with_view(|view| {
        let Some(window) = view.window() else { return };
        let location = view.convertPoint_toView(NSPoint::new(x, y), None);
        let event = |kind| {
            NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind, location, NSEventModifierFlags::empty(), 0.0, window.windowNumber(), None, 0, 1, 1.0,
            )
        };
        let (Some(down), Some(up)) = (event(NSEventType::LeftMouseDown), event(NSEventType::LeftMouseUp)) else {
            return;
        };
        if window.isKeyWindow() {
            window.sendEvent(&down);
            window.sendEvent(&up);
        } else {
            // 前面にないウィンドウは最初のクリックを配らないので、キーウィンドウの NSWindow と同じ順に自分で配る
            // （押したビューをファーストレスポンダにしてから mouseDown:）。
            window.makeFirstResponder(Some(view));
            view.mouseDown(&down);
            view.mouseUp(&up);
        }
        eprintln!("[debug] click {x},{y}");
    });
}
