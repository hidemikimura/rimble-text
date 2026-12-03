//! NSApplication の初期化、メニュー、ウィンドウ生成。

use objc2::rc::Retained;
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSMenu, NSMenuItem, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString, ns_string};

use crate::editor_view::EditorView;
use crate::signpost;
use crate::startup::{StartupClock, mark};

pub const APP_NAME: &str = "Rimble Text";
const INITIAL_WINDOW_SIZE: NSSize = NSSize::new(1000.0, 720.0);

/// アプリを起動し、終了するまで戻らない。メインスレッドから呼ぶこと。
pub fn run(startup: StartupClock) {
    let mtm = MainThreadMarker::new().expect("ed_mac::run must be called on the main thread");
    let _launch = signpost::interval(c"launch until run loop");
    let app = NSApplication::sharedApplication(mtm);
    mark(c"sharedApplication");
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    mark(c"NSApplication ready");
    app.setMainMenu(Some(&main_menu(mtm)));
    mark(c"menu ready");

    let (window, view) = create_window(mtm, startup);
    mark(c"window created");
    window.makeKeyAndOrderFront(None);
    mark(c"window ordered front");
    // ランループ開始（finishLaunching 等で 20ms 以上かかる）を待たずに最初のフレームを描く。
    view.render_first_frame();
    app.activate();
    drop(_launch);
    app.run();
}

fn create_window(mtm: MainThreadMarker, startup: StartupClock) -> (Retained<NSWindow>, Retained<EditorView>) {
    let frame = NSRect::new(NSPoint::new(0.0, 0.0), INITIAL_WINDOW_SIZE);
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    // SAFETY: setReleasedWhenClosed(false) を直後に呼ぶ（ウィンドウコントローラ外で作るため）。
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // SAFETY: 上記の通り、Retained で所有し続けるので閉じても解放させない。
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&NSString::from_str(APP_NAME));
    mark(c"NSWindow allocated");
    let view = EditorView::new(mtm, frame, startup);
    mark(c"EditorView created");
    window.setContentView(Some(&view));
    window.makeFirstResponder(Some(&view));
    window.center();
    (window, view)
}

/// 最小限のメインメニュー（アプリメニューの「終了」のみ）。M5 でコマンドレジストリから生成する。
fn main_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let menu_bar = NSMenu::new(mtm);
    let app_menu = NSMenu::new(mtm);
    let quit_title = NSString::from_str(&format!("{APP_NAME} を終了"));
    // SAFETY: terminate: は NSApplication が実装するアクション。
    let quit = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &quit_title,
            Some(sel!(terminate:)),
            ns_string!("q"),
        )
    };
    app_menu.addItem(&quit);
    let app_item = NSMenuItem::new(mtm);
    app_item.setSubmenu(Some(&app_menu));
    menu_bar.addItem(&app_item);
    menu_bar
}
