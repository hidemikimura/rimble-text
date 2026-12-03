//! 起動時間の計測: プロセス生成から最初のフレームが画面に出るまで。

use std::ffi::{CStr, c_int};
use std::mem::{MaybeUninit, size_of};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::signpost;

/// これが設定されていると、最初のフレームを表示した直後に終了する（ベンチマーク用）。
pub const EXIT_AFTER_FIRST_FRAME_ENV: &str = "RIMBLE_EXIT_AFTER_FIRST_FRAME";
/// これが設定されていると、起動の各段階の経過時間を標準エラーへ出す。
pub const STARTUP_TRACE_ENV: &str = "RIMBLE_STARTUP_TRACE";

static MAIN_ENTERED: OnceLock<Instant> = OnceLock::new();
static TRACE_ENABLED: OnceLock<bool> = OnceLock::new();

/// 起動の段階を記録する（`RIMBLE_STARTUP_TRACE` 設定時のみ出力。signpost は常に出す）。
pub fn mark(label: &'static CStr) {
    signpost::event(label);
    let enabled = *TRACE_ENABLED.get_or_init(|| std::env::var_os(STARTUP_TRACE_ENV).is_some());
    if let (true, Some(start)) = (enabled, MAIN_ENTERED.get()) {
        eprintln!("[startup-trace] {:>8.2} ms  {}", start.elapsed().as_secs_f64() * 1e3, label.to_string_lossy());
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StartupClock {
    /// カーネルが記録したプロセス開始時刻（UNIX 時刻）。取得できなければ `None`。
    process_start: Option<Duration>,
    main_entered: Instant,
}

impl StartupClock {
    /// `main` の先頭で呼ぶ。
    pub fn capture() -> Self {
        let main_entered = *MAIN_ENTERED.get_or_init(Instant::now);
        Self { process_start: process_start_time(), main_entered }
    }

    /// プロセス開始からの経過時間（取得できなければ `main` からの経過時間）。
    pub fn since_process_start(&self) -> Duration {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        match self.process_start {
            Some(start) => now.saturating_sub(start),
            None => self.main_entered.elapsed(),
        }
    }

    pub fn since_main(&self) -> Duration {
        self.main_entered.elapsed()
    }

    /// 最初のフレームの表示時に呼ぶ。標準エラーへ出力し、必要なら終了する。
    pub fn report_first_frame(&self) {
        let total = self.since_process_start();
        let from_main = self.since_main();
        eprintln!(
            "[startup] first frame presented: {:.2} ms since process start ({:.2} ms since main)",
            total.as_secs_f64() * 1e3,
            from_main.as_secs_f64() * 1e3,
        );
        if std::env::var_os(EXIT_AFTER_FIRST_FRAME_ENV).is_some() {
            std::process::exit(0);
        }
    }
}

/// `proc_pidinfo(PROC_PIDTBSDINFO)` でプロセス開始時刻を得る。
fn process_start_time() -> Option<Duration> {
    let mut info = MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    let size = size_of::<libc::proc_bsdinfo>() as c_int;
    // SAFETY: info は proc_bsdinfo 1つ分の書き込み可能な領域で、size はその大きさ。
    let written =
        unsafe { libc::proc_pidinfo(libc::getpid(), libc::PROC_PIDTBSDINFO, 0, info.as_mut_ptr().cast(), size) };
    if written != size {
        return None;
    }
    // SAFETY: proc_pidinfo が構造体全体を書き込んだことを確認済み。
    let info = unsafe { info.assume_init() };
    Some(Duration::from_secs(info.pbi_start_tvsec) + Duration::from_micros(info.pbi_start_tvusec))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_start_is_in_the_past() {
        let start = process_start_time().expect("proc_pidinfo should work for own pid");
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        assert!(start <= now);
    }

    #[test]
    fn elapsed_since_process_start_is_at_least_since_main() {
        let clock = StartupClock::capture();
        assert!(clock.since_process_start() >= clock.since_main());
    }
}
