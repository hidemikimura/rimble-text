//! Markdown プレビューの WKWebView（最初にプレビューを出す時に作る）と、ページの移動の扱い。
//!
//! JavaScript は切り、サイトのデータは残さない（非永続のデータストア）。読み込むのは自分で渡した HTML だけで、
//! リンクを押したら、ページ内（`#…`）へ移る・ローカルのファイルはこのエディタのタブで開く・
//! http(s) と mailto は既定のアプリで開く。ほかは何もしない。

use std::cell::RefCell;
use std::path::Path;
use std::ptr;

use block2::DynBlock;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSColor, NSDragOperation, NSDraggingDestination, NSDraggingInfo, NSEvent, NSWorkspace,
};
use objc2_foundation::{NSError, NSRect, NSString, NSURL};
use objc2_web_kit::{
    WKNavigation, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationType, WKWebView,
    WKWebViewConfiguration, WKWebsiteDataStore,
};

use crate::editor_actions::with_view;
use crate::file_drop;
use crate::preview::{self, LinkAction};

define_class!(
    // SAFETY:
    // - WKWebView のサブクラス化に特別な要件はない（ドロップの受け方だけを変える）。
    // - PreviewWebView は Drop を実装しない。
    #[unsafe(super(WKWebView, objc2_app_kit::NSView, objc2_app_kit::NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    pub struct PreviewWebView;

    // SAFETY: NSObjectProtocol に安全性の要件はない。
    unsafe impl NSObjectProtocol for PreviewWebView {}

    /// メニューのキー（⇧⌘P・⌘P など）は WebKit より先にメニューへ渡す。WebKit はキーをまずページへ送り、
    /// 使われなかった時だけ後から送り直すので、それに任せるとプレビュー中にコマンドパレットなどが開かなかった。
    /// メニューが使わないキーは WebKit に任せる（⌘C・⌘A はメニューの項目がファーストレスポンダの WebView へ届く）。
    impl PreviewWebView {
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            let app = NSApplication::sharedApplication(self.mtm());
            let by_menu = app.mainMenu().is_some_and(|menu| menu.performKeyEquivalent(event));
            // SAFETY: WKWebView の performKeyEquivalent: をそのまま呼ぶ。
            by_menu || unsafe { msg_send![super(self), performKeyEquivalent: event] }
        }
    }

    /// ファイルのドロップは WebView に任せず、エディタと同じく新しいタブで開く（`file_drop.rs`）。
    /// WebKit はドロップ先の登録を自分でし直すので、`unregisterDraggedTypes` だけでは下のエディタビューへ渡らない。
    // SAFETY: 各メソッドのシグネチャは NSDraggingDestination の定義と一致する。
    unsafe impl NSDraggingDestination for PreviewWebView {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            file_drop::operation(sender)
        }

        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            file_drop::operation(sender)
        }

        #[unsafe(method(draggingExited:))]
        fn dragging_exited(&self, _sender: Option<&ProtocolObject<dyn NSDraggingInfo>>) {}

        #[unsafe(method(prepareForDragOperation:))]
        fn prepare_for_drag_operation(&self, _sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            true
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag_operation(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            let paths = file_drop::dropped_paths(sender);
            let accepted = !paths.is_empty();
            if accepted {
                with_view(|view| view.open_paths(paths));
            }
            accepted
        }

        #[unsafe(method(concludeDragOperation:))]
        fn conclude_drag_operation(&self, _sender: Option<&ProtocolObject<dyn NSDraggingInfo>>) {}

        #[unsafe(method(draggingEnded:))]
        fn dragging_ended(&self, _sender: &ProtocolObject<dyn NSDraggingInfo>) {}
    }
);

#[derive(Default)]
pub struct DelegateIvars {
    /// 最後に `load_file` で読ませたファイルの URL（この URL への移動だけ許す）。
    expected_url: RefCell<Option<String>>,
    /// 最後に始めた読み込み（これが終わった時だけ「読み終えた」と知らせる。古い読み込みの完了は無視する）。
    navigation: RefCell<Option<Retained<WKNavigation>>>,
}

define_class!(
    // SAFETY:
    // - NSObject のサブクラス化に特別な要件はない。
    // - PreviewDelegate は Drop を実装しない。
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DelegateIvars]
    pub struct PreviewDelegate;

    // SAFETY: NSObjectProtocol に安全性の要件はない。
    unsafe impl NSObjectProtocol for PreviewDelegate {}

    // SAFETY: 各メソッドのシグネチャはプロトコル定義と一致する。
    unsafe impl WKNavigationDelegate for PreviewDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_policy(
            &self,
            web_view: &WKWebView,
            action: &WKNavigationAction,
            decision: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let allow = self.allows(web_view, action);
            decision.call((if allow { WKNavigationActionPolicy::Allow } else { WKNavigationActionPolicy::Cancel },));
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, _web_view: &WKWebView, navigation: Option<&WKNavigation>) {
            self.finished(navigation);
        }

        /// 失敗しても隠したまま待ち続けないよう、読み終えたことにする。
        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(&self, _web_view: &WKWebView, navigation: Option<&WKNavigation>, _error: &NSError) {
            self.finished(navigation);
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(&self, _web_view: &WKWebView, navigation: Option<&WKNavigation>, _error: &NSError) {
            self.finished(navigation);
        }
    }
);

impl PreviewDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DelegateIvars::default());
        // SAFETY: NSObject の init。
        unsafe { msg_send![super(this), init] }
    }

    /// 最後に始めた読み込みが終わったら、ビューに知らせる。
    fn finished(&self, navigation: Option<&WKNavigation>) {
        let latest =
            self.ivars().navigation.borrow().as_deref().is_some_and(|n| navigation.is_some_and(|f| ptr::eq(n, f)));
        if latest {
            with_view(|view| view.preview_loaded());
        }
    }

    /// 自分で渡したファイルの読み込みと、ページ内のリンクだけを許す。ほかのリンクは WebView の外で開く。
    fn allows(&self, web_view: &WKWebView, action: &WKNavigationAction) -> bool {
        // SAFETY: WebKit から渡された有効な WKNavigationAction。
        let (kind, request) = unsafe { (action.navigationType(), action.request()) };
        let Some(url) = request.URL() else { return false };
        let target = url.absoluteString().map(|s| s.to_string()).unwrap_or_default();
        if kind == WKNavigationType::Other {
            // 前のページの <meta http-equiv="refresh"> などによる移動は、渡したファイルでなければ止める。
            return self.ivars().expected_url.borrow().as_deref() == Some(target.as_str());
        }
        if kind != WKNavigationType::LinkActivated {
            return false;
        }
        // SAFETY: メインスレッドで、生きている WKWebView の今の URL を読む。
        let current = unsafe { web_view.URL() }.and_then(|url| url.absoluteString()).map(|s| s.to_string());
        match preview::link_action(&target, current.as_deref()) {
            LinkAction::InPage => return true,
            LinkAction::OpenInEditor => {
                if let Some(path) = url.path() {
                    let path = std::path::PathBuf::from(path.to_string());
                    // 判断を返してから開く（開く処理がタブを切り替え、この WebView を隠すため）。
                    dispatch2::DispatchQueue::main().exec_async(move || with_view(|view| view.open_paths(vec![path])));
                }
            }
            LinkAction::OpenElsewhere => {
                NSWorkspace::sharedWorkspace().openURL(&url);
            }
            LinkAction::Ignore => {}
        }
        false
    }
}

pub struct PreviewView {
    pub web: Retained<PreviewWebView>,
    /// WKWebView はデリゲートを弱く持つので、ここで保つ。
    delegate: Retained<PreviewDelegate>,
}

impl PreviewView {
    /// 隠した状態で作る。
    pub fn new(mtm: MainThreadMarker, frame: NSRect) -> Self {
        // SAFETY: メインスレッドで設定を作り、WebView を作る前に変える（作った後の変更は効かない）。
        let configuration = unsafe {
            let configuration = WKWebViewConfiguration::new(mtm);
            configuration.defaultWebpagePreferences().setAllowsContentJavaScript(false);
            configuration.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
            configuration
        };
        // SAFETY: WKWebView の指定イニシャライザ。設定は上で作った有効なもの。
        let web: Retained<PreviewWebView> =
            unsafe { msg_send![PreviewWebView::alloc(mtm), initWithFrame: frame, configuration: &*configuration] };
        let delegate = PreviewDelegate::new(mtm);
        // SAFETY: デリゲートは `self.delegate` が WebView と同じ間だけ保つ。
        unsafe { web.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
        web.setHidden(true);
        file_drop::register(&web);
        Self { web, delegate }
    }

    /// HTML のファイルを読み込む（読めるのはそのファイルだけ。画像は埋め込み済み）。
    pub fn load_file(&self, path: &Path) {
        let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(&path.to_string_lossy()), false);
        *self.delegate.ivars().expected_url.borrow_mut() = url.absoluteString().map(|s| s.to_string());
        // SAFETY: メインスレッドで、生きている WKWebView にファイルの URL を渡す。
        let navigation = unsafe { self.web.loadFileURL_allowingReadAccessToURL(&url, &url) };
        *self.delegate.ivars().navigation.borrow_mut() = navigation;
    }

    /// ページの外側（引っ張って行き過ぎた所）の色を背景に合わせる。
    pub fn set_background(&self, [r, g, b, a]: [f32; 4]) {
        let color = NSColor::colorWithSRGBRed_green_blue_alpha(r.into(), g.into(), b.into(), a.into());
        // SAFETY: メインスレッドで、生きている WKWebView に色を設定する（コピーされる）。
        unsafe { self.web.setUnderPageBackgroundColor(Some(&color)) };
    }

    /// デバッグビルド専用: 表示中のページを `path`（TIFF）に書き出す（`RIMBLE_DUMP_PREVIEW`）。
    #[cfg(debug_assertions)]
    pub fn dump_snapshot(&self, path: std::path::PathBuf) {
        let handler =
            block2::RcBlock::new(move |image: *mut objc2_app_kit::NSImage, _error: *mut objc2_foundation::NSError| {
                // SAFETY: WebKit が完了時に渡す NSImage（失敗なら null）。
                let Some(image) = (unsafe { image.as_ref() }) else { return };
                let written = image.TIFFRepresentation().is_some_and(|data| {
                    data.writeToFile_atomically(&NSString::from_str(&path.to_string_lossy()), true)
                });
                if !written {
                    eprintln!("[debug] could not write the preview snapshot");
                }
            });
        // SAFETY: メインスレッドで、生きている WKWebView の見えている範囲を撮る。
        unsafe { self.web.takeSnapshotWithConfiguration_completionHandler(None, &handler) };
    }
}
