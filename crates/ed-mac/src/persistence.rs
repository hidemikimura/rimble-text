//! 未保存復元（ホットイグジット）: セッションの書き出しの予約、バッファの flush、起動時の復元、
//! 復元の通知、クローンの容量の上限。
//!
//! タイマーは変更があった時だけ1回予約する（アイドル時は何も動かない）。

use std::time::Duration;

use crossbeam_channel::{Receiver, bounded};
use dispatch2::{DispatchQueue, DispatchTime};
use ed_io::{IoError, RestoreNotice, RestoredBuffer, WindowFrame};
use objc2::{DefinedClass, MainThreadOnly};
use objc2_app_kit::{NSScreen, NSWindow};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use crate::dialogs;
use crate::editor_actions::with_view;
use crate::editor_view::EditorView;
use crate::io_worker::{IoRequest, SessionLoad};
use crate::session::{collect_flush, has_unflushed, session_data};
use crate::workspace::{Loaded, TabId};

/// 変更から session.json を書くまでの待ち（DESIGN.md 6章）。
const SESSION_DEBOUNCE: Duration = Duration::from_secs(1);
/// 未保存の編集をジャーナルへ書き出す間隔の既定値。異常終了時に失いうる最大量になる。
const DEFAULT_FLUSH_INTERVAL: Duration = Duration::from_secs(30);
/// flush の間隔（秒）を変える。
pub const FLUSH_INTERVAL_ENV: &str = "RIMBLE_FLUSH_INTERVAL_SECS";
/// 起動時、最初のフレームの前にセッションの読み込みを待つ上限。過ぎたら届き次第タブを足す。
const STARTUP_SESSION_WAIT: Duration = Duration::from_millis(300);
/// 終了時の flush を待つ上限。
const QUIT_FLUSH_WAIT: Duration = Duration::from_secs(3);
/// クローンの合計の上限（DESIGN.md 6章「クローンの保持」）。
const CLONE_CAP_BYTES: u64 = 10 * 1024 * 1024 * 1024;
/// 復元するウィンドウの大きさの下限（壊れた値で極小のウィンドウにしない）。
const MIN_RESTORED_WINDOW: f64 = 200.0;

/// 書き出しの間隔。環境変数があればそれを、なければ設定の `session_flush_seconds` を使う。
fn flush_interval(setting_secs: f64) -> Duration {
    std::env::var(FLUSH_INTERVAL_ENV)
        .ok()
        .and_then(|value| value.parse::<f64>().ok())
        .or(Some(setting_secs))
        .filter(|secs| secs.is_finite() && *secs > 0.0)
        .map_or(DEFAULT_FLUSH_INTERVAL, Duration::from_secs_f64)
}

fn after(delay: Duration, work: fn(&EditorView)) {
    let when = DispatchTime::try_from(delay).unwrap_or(DispatchTime::NOW);
    let _ = DispatchQueue::main().after(when, move || with_view(work));
}

impl EditorView {
    // ---- 起動時の復元 ----

    /// セッションを I/O スレッドで読み、待ち時間内に届けばタブとウィンドウの位置を戻す。
    /// 最初のフレームより前、ウィンドウを表示する前に呼ぶ。
    pub fn load_session(&self, window: &NSWindow) {
        let (reply, receiver) = bounded(1);
        self.io().send(IoRequest::LoadSession { reply });
        match receiver.recv_timeout(STARTUP_SESSION_WAIT) {
            Ok(load) => self.apply_session(load, Some(window)),
            Err(_) => *self.ivars().late_session.borrow_mut() = Some(receiver),
        }
    }

    /// 待ち時間を過ぎて届いたセッション。今のタブの後ろに足す。
    pub(crate) fn apply_late_session(&self) {
        let receiver: Option<Receiver<SessionLoad>> = self.ivars().late_session.borrow_mut().take();
        if let Some(load) = receiver.and_then(|r| r.try_recv().ok()) {
            self.apply_session(load, None);
        }
    }

    fn apply_session(&self, load: SessionLoad, window: Option<&NSWindow>) {
        let Some(data) = load.data else { return };
        if let (Some(window), Some(frame)) = (window, data.window) {
            restore_window_frame(window, frame);
        }
        let expected = data.tabs.get(data.active).map(|t| t.buffer.id.clone());
        let active = {
            let mut state = self.ivars().state.borrow_mut();
            state.workspace.restore_session(&data);
            // 先に開いたタブと重なってアクティブなタブを足さなかった場合は、復元結果を使わない。
            let matches =
                state.workspace.active().document.pending_restore.as_ref().map(|r| &r.id) == expected.as_ref();
            let result = load.active.filter(|_| matches);
            result.and_then(|result| state.workspace.take_pending_restore().map(|(tab, _)| (tab, result)))
        };
        if let Some((tab, result)) = active {
            self.finish_restore(tab, result);
        }
        self.after_change(false);
    }

    /// アクティブなタブが復元待ちなら I/O スレッドへ依頼する（タブが選ばれた時に読む）。
    pub(crate) fn restore_active_if_pending(&self) {
        let pending = self.ivars().state.borrow_mut().workspace.take_pending_restore();
        if let Some((tab, record)) = pending {
            self.io().send(IoRequest::Restore { tab, record });
        }
    }

    /// 復元の完了。失敗したタブは復元待ちのまま残す（session.json に記録が残り、次回の起動でやり直す。
    /// ジャーナルを消さないため、ここでタブを閉じない）。閉じられたタブには何もしない。
    pub(crate) fn finish_restore(&self, tab: TabId, result: Result<RestoredBuffer, IoError>) {
        let title = self.ivars().state.borrow_mut().workspace.tab_mut(tab).map(|t| t.title());
        let Some(title) = title else { return };
        let restored = match result {
            Ok(restored) => restored,
            Err(error) => {
                let message = format!("「{title}」を復元できませんでした");
                let detail = format!("{error}\n未保存の変更は残してあります。次回の起動時にもう一度復元します。");
                DispatchQueue::main().exec_async(move || {
                    with_view(|view| dialogs::show_error(view.mtm(), &message, &detail));
                });
                return;
            }
        };
        let notice = restored.notice;
        let loaded = Loaded {
            buffer: restored.buffer,
            fingerprint: restored.fingerprint,
            disk_fingerprint: restored.disk_fingerprint,
            cloned: restored.cloned,
            encoding: restored.encoding,
            lossy: restored.lossy,
        };
        self.finish_load(tab, Ok(loaded), true);
        if let Some(notice) = notice {
            // 起動中やキー入力の途中で出さないよう、次のランループ周回でアラートを出す。
            DispatchQueue::main().exec_async(move || with_view(|view| view.show_restore_notice(&title, notice)));
        }
    }

    fn show_restore_notice(&self, title: &str, notice: RestoreNotice) {
        let (message, detail) = match notice {
            RestoreNotice::ChangedOnDisk => (
                format!("「{title}」はディスク上で変更されています"),
                "前回の未保存の変更を復元しました。保存するとディスク上の変更を上書きします。",
            ),
            RestoreNotice::EditsLost => (
                format!("「{title}」の未保存の変更を復元できませんでした"),
                "最後の自動書き出しより前に終了したか、元のファイルが変更されています。",
            ),
        };
        dialogs::alert(self.mtm(), &message, detail, &["OK"], false);
    }

    // ---- 書き出し ----

    /// 状態が変わるたびに呼ぶ。session.json の書き出しと、未保存の編集の flush を（まだなら）予約する。
    pub(crate) fn schedule_persistence(&self) {
        let ivars = self.ivars();
        if !ivars.session_write_pending.replace(true) {
            after(SESSION_DEBOUNCE, |view| {
                view.ivars().session_write_pending.set(false);
                view.write_session();
            });
        }
        let (unflushed, setting_secs) = {
            let state = ivars.state.borrow();
            (has_unflushed(&state.workspace), state.settings.session_flush_seconds)
        };
        if !ivars.flush_pending.get() && unflushed {
            ivars.flush_pending.set(true);
            after(flush_interval(setting_secs), |view| {
                view.ivars().flush_pending.set(false);
                view.flush_all(false);
            });
        }
    }

    /// 起動時のセッションがまだ届いていない（その間に session.json を書くと前回のタブを失う）。
    fn session_pending(&self) -> bool {
        self.ivars().late_session.borrow().is_some()
    }

    fn write_session(&self) {
        if self.session_pending() {
            return;
        }
        let session = session_data(&self.ivars().state.borrow().workspace, self.window_frame());
        self.io().send(IoRequest::Flush { buffers: Vec::new(), session: Some(session), done: None });
    }

    /// 未保存の編集とセッションをすぐに書き出す（タブ・ウィンドウを閉じた時、非アクティブになった時、終了時）。
    /// `wait` なら書き終えるまで待つ（終了時）。
    pub fn flush_all(&self, wait: bool) {
        if wait {
            self.wait_for_late_session();
        }
        let pending = self.session_pending();
        let (buffers, session) = {
            let frame = self.window_frame();
            let mut state = self.ivars().state.borrow_mut();
            let session = (!pending).then(|| session_data(&state.workspace, frame));
            (collect_flush(&mut state.workspace), session)
        };
        if !wait {
            self.io().send(IoRequest::Flush { buffers, session, done: None });
            return;
        }
        let (done, finished) = bounded(1);
        self.io().send(IoRequest::Flush { buffers, session, done: Some(done) });
        if finished.recv_timeout(QUIT_FLUSH_WAIT).is_err() {
            eprintln!("rimble-text: the session flush did not finish before quitting");
        }
    }

    /// 終了時、起動時のセッションがまだ届いていなければ待って取り込む（取り込まずに終えると前回のタブを失う）。
    fn wait_for_late_session(&self) {
        let receiver = self.ivars().late_session.borrow_mut().take();
        if let Some(load) = receiver.and_then(|r| r.recv_timeout(QUIT_FLUSH_WAIT).ok()) {
            self.apply_session(load, None);
        }
    }

    fn window_frame(&self) -> Option<WindowFrame> {
        self.window().map(|window| {
            let frame = window.frame();
            WindowFrame { x: frame.origin.x, y: frame.origin.y, width: frame.size.width, height: frame.size.height }
        })
    }

    // ---- クローンの容量 ----

    /// クローンの合計が上限を超えたら、未編集のタブ（`keep` 以外）のクローンを手放す。
    /// 保存後に編集を始めたタブ（ピースが古いクローンを指す）は手放さない。
    pub(crate) fn enforce_clone_cap(&self, clone_bytes: u64, keep: TabId) {
        let Some(mut excess) = clone_bytes.checked_sub(CLONE_CAP_BYTES).filter(|e| *e > 0) else { return };
        let mut dropped = Vec::new();
        {
            let mut state = self.ivars().state.borrow_mut();
            for tab in state.workspace.tabs_mut() {
                let persist = &tab.document.persist;
                let droppable = tab.id != keep
                    && persist.cloned
                    && !tab.document.loading
                    && !tab.document.buffer.is_dirty()
                    && persist.fingerprint == persist.disk_fingerprint;
                if !droppable || excess == 0 {
                    continue;
                }
                excess = excess.saturating_sub(tab.document.buffer.text().len() as u64);
                tab.document.persist.cloned = false;
                dropped.push(tab.document.persist.id.clone());
            }
        }
        for id in dropped {
            self.io().send(IoRequest::DropClone { id });
        }
    }
}

/// 保存したウィンドウの位置と大きさを戻す。どの画面にもかからない（外部ディスプレイを外した等）なら戻さない。
fn restore_window_frame(window: &NSWindow, frame: WindowFrame) {
    let valid = [frame.x, frame.y, frame.width, frame.height].iter().all(|v| v.is_finite())
        && frame.width >= MIN_RESTORED_WINDOW
        && frame.height >= MIN_RESTORED_WINDOW;
    if !valid {
        return;
    }
    let rect = NSRect::new(NSPoint::new(frame.x, frame.y), NSSize::new(frame.width, frame.height));
    let on_screen = NSScreen::screens(window.mtm()).iter().any(|screen| intersects(screen.visibleFrame(), rect));
    if on_screen {
        window.setFrame_display(rect, false);
    }
}

fn intersects(a: NSRect, b: NSRect) -> bool {
    a.origin.x < b.origin.x + b.size.width
        && b.origin.x < a.origin.x + a.size.width
        && a.origin.y < b.origin.y + b.size.height
        && b.origin.y < a.origin.y + a.size.height
}
