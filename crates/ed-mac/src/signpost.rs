//! os_signpost の最小限のラッパー（Instruments の Points of Interest に出る）。
//!
//! C の `os_signpost_*` はマクロなので、マクロが展開先として使う
//! `_os_signpost_emit_with_name_impl` を直接呼ぶ。

use std::ffi::{CStr, c_char, c_void};
use std::sync::OnceLock;

/// os_log のサブシステム名（アプリ名確定までの仮の値）。
const SUBSYSTEM: &CStr = c"app.rimble.text";
/// Instruments の「Points of Interest」に表示されるカテゴリ。
const CATEGORY: &CStr = c"PointsOfInterest";
const EMPTY_FORMAT: &CStr = c"";

const TYPE_EVENT: u8 = 0;
const TYPE_INTERVAL_BEGIN: u8 = 1;
const TYPE_INTERVAL_END: u8 = 2;

#[repr(C)]
struct OsLog {
    _private: [u8; 0],
}

unsafe extern "C" {
    static __dso_handle: c_void;
    fn os_log_create(subsystem: *const c_char, category: *const c_char) -> *mut OsLog;
    fn os_signpost_enabled(log: *mut OsLog) -> bool;
    fn os_signpost_id_generate(log: *mut OsLog) -> u64;
    fn _os_signpost_emit_with_name_impl(
        dso: *const c_void,
        log: *mut OsLog,
        kind: u8,
        id: u64,
        name: *const c_char,
        format: *const c_char,
        buf: *mut u8,
        size: u32,
    );
}

struct LogHandle(*mut OsLog);
// SAFETY: os_log_t はスレッドセーフで、プロセス終了まで解放しない。
unsafe impl Send for LogHandle {}
// SAFETY: 同上。
unsafe impl Sync for LogHandle {}

fn log() -> *mut OsLog {
    static LOG: OnceLock<LogHandle> = OnceLock::new();
    // SAFETY: 引数は NUL 終端された静的文字列。
    LOG.get_or_init(|| LogHandle(unsafe { os_log_create(SUBSYSTEM.as_ptr(), CATEGORY.as_ptr()) })).0
}

fn emit(kind: u8, id: u64, name: &'static CStr) {
    let log = log();
    // SAFETY: log は os_log_create の戻り値。
    if !unsafe { os_signpost_enabled(log) } {
        return;
    }
    // 引数0個の os_log バッファ（summary=0, count=0）。
    let mut buf = [0u8; 2];
    // SAFETY: __dso_handle はこのイメージのヘッダ。name/format はイメージ内の静的文字列で、
    // buf は size バイトの有効な領域。
    unsafe {
        _os_signpost_emit_with_name_impl(
            &raw const __dso_handle,
            log,
            kind,
            id,
            name.as_ptr(),
            EMPTY_FORMAT.as_ptr(),
            buf.as_mut_ptr(),
            buf.len() as u32,
        );
    }
}

/// 単発のイベント。
pub fn event(name: &'static CStr) {
    // SAFETY: log は os_log_create の戻り値。
    let id = unsafe { os_signpost_id_generate(log()) };
    emit(TYPE_EVENT, id, name);
}

/// 区間。戻り値を drop した時点で終了する。
#[must_use = "the interval ends when this guard is dropped"]
pub struct Interval {
    id: u64,
    name: &'static CStr,
}

pub fn interval(name: &'static CStr) -> Interval {
    // SAFETY: log は os_log_create の戻り値。
    let id = unsafe { os_signpost_id_generate(log()) };
    emit(TYPE_INTERVAL_BEGIN, id, name);
    Interval { id, name }
}

impl Drop for Interval {
    fn drop(&mut self) {
        emit(TYPE_INTERVAL_END, self.id, self.name);
    }
}
