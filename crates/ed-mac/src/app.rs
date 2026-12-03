//! NSApplication の初期化、アプリのデリゲート、ウィンドウ生成。

use std::cell::OnceCell;
use std::path::PathBuf;

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSApplicationTerminateReply,
    NSBackingStoreType, NSWindow, NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_foundation::{MainThreadMarker, NSArray, NSNotification, NSPoint, NSRect, NSSize, NSString, NSURL};

use crate::editor_view::EditorView;
use crate::menu::main_menu;
use crate::signpost;
use crate::startup::{StartupClock, mark};

pub const APP_NAME: &str = "Rimble Text";
const INITIAL_WINDOW_SIZE: NSSize = NSSize::new(1000.0, 720.0);

pub struct DelegateIvars {
    window: OnceCell<Retained<NSWindow>>,
    view: OnceCell<Retained<EditorView>>,
}

define_class!(
    // SAFETY: NSObject のサブクラス化に特別な要件はない。Drop は実装しない。
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DelegateIvars]
    struct AppDelegate;

    // SAFETY: NSObjectProtocol に安全性の要件はない。
    unsafe impl NSObjectProtocol for AppDelegate {}

    // SAFETY: 各メソッドのシグネチャはプロトコル定義と一致する。
    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _notification: &NSNotification) {
            if let Some(view) = self.ivars().view.get() {
                view.clean_cache();
            }
        }

        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _application: &NSApplication, urls: &NSArray<NSURL>) {
            let paths: Vec<PathBuf> = urls.iter().filter_map(|url| url.to_file_path()).collect();
            self.show_window();
            if let Some(view) = self.ivars().view.get() {
                view.open_paths(paths);
            }
        }

        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _application: &NSApplication, has_visible_windows: bool) -> bool {
            if !has_visible_windows {
                self.show_window();
            }
            true
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _application: &NSApplication) -> NSApplicationTerminateReply {
            let ok = self.ivars().view.get().is_none_or(|view| view.confirm_quit());
            if ok { NSApplicationTerminateReply::TerminateNow } else { NSApplicationTerminateReply::TerminateCancel }
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker, window: Retained<NSWindow>, view: Retained<EditorView>) -> Retained<Self> {
        let ivars = DelegateIvars { window: OnceCell::from(window), view: OnceCell::from(view) };
        let this = Self::alloc(mtm).set_ivars(ivars);
        // SAFETY: NSObject の指定イニシャライザ。
        unsafe { msg_send![super(this), init] }
    }

    fn show_window(&self) {
        if let Some(window) = self.ivars().window.get() {
            window.makeKeyAndOrderFront(None);
        }
    }
}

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
    EditorView::register_io_target(&view);
    let paths = command_line_paths();
    if !paths.is_empty() {
        view.open_paths(paths);
    }
    let delegate = AppDelegate::new(mtm, window, view);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.activate();
    drop(_launch);
    app.run();
}

/// コマンドライン引数のファイル（`-` で始まるものはオプションとして無視する）。
fn command_line_paths() -> Vec<PathBuf> {
    std::env::args_os().skip(1).filter(|arg| !arg.to_string_lossy().starts_with('-')).map(PathBuf::from).collect()
}

fn create_window(mtm: MainThreadMarker, startup: StartupClock) -> (Retained<NSWindow>, Retained<EditorView>) {
    let frame = NSRect::new(NSPoint::new(0.0, 0.0), INITIAL_WINDOW_SIZE);
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable
        | NSWindowStyleMask::FullSizeContentView;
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
    // 閉じたウィンドウは Dock のクリックで再表示する（タブはそのまま残る）。
    unsafe { window.setReleasedWhenClosed(false) };
    // タブバーをタイトルバー領域に自前で描く。
    window.setTitlebarAppearsTransparent(true);
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    window.setTitle(&NSString::from_str(APP_NAME));
    mark(c"NSWindow allocated");
    let view = EditorView::new(mtm, frame, startup);
    mark(c"EditorView created");
    window.setContentView(Some(&view));
    window.makeFirstResponder(Some(&view));
    window.center();
    (window, view)
}
