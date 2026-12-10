//! ワークスペースとセッション（未保存復元）の対応。保存する内容の組み立てと、ジャーナルへ書き出す差分の収集。
//!
//! ここは AppKit にもファイルにも触れない。書き出しは I/O スレッド（io_worker）が行う。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use ed_core::Text;
use ed_io::{BufferRecord, SESSION_VERSION, SessionData, TabRecord, WindowFrame};

use crate::workspace::{Tab, Workspace};

/// バッファ1つ分の書き出し。追記ファイルへ足す内容と、ジャーナルに書くスナップショット（変わった時だけ）。
pub struct BufferFlush {
    pub id: String,
    pub add: Vec<Arc<[u8]>>,
    /// ピース列は I/O スレッドで取り出す（ピース数に比例するのでメインスレッドではしない）。
    pub text: Option<Text>,
}

/// 新しいバッファ ID（時刻＋連番。プロセスをまたいでも重ならない）。
pub fn new_buffer_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    format!("{nanos:x}-{:x}", COUNTER.fetch_add(1, Ordering::Relaxed))
}

pub fn session_data(workspace: &Workspace, window: Option<WindowFrame>) -> SessionData {
    SessionData {
        version: SESSION_VERSION,
        window,
        active: workspace.active_index(),
        tabs: workspace.tabs().iter().map(tab_record).collect(),
    }
}

fn tab_record(tab: &Tab) -> TabRecord {
    let view = &tab.view;
    TabRecord {
        buffer: buffer_record(tab),
        selections: view.selections.iter().map(|s| (s.anchor, s.head)).collect(),
        primary: view.selections.primary_index(),
        scroll_x: view.viewport.scroll_x,
        scroll_y: view.viewport.scroll_y,
        preview: view.preview,
    }
}

fn buffer_record(tab: &Tab) -> BufferRecord {
    let document = &tab.document;
    // まだ中身を読んでいない復元タブは、前回の記録をそのまま引き継ぐ。
    if let Some(pending) = &document.pending_restore {
        return pending.clone();
    }
    let persist = &document.persist;
    BufferRecord {
        id: persist.id.clone(),
        path: document.path.clone(),
        dirty: tab.is_dirty(),
        has_bom: document.buffer.has_bom,
        line_ending: document.buffer.line_ending.into(),
        fingerprint: persist.fingerprint,
        disk_fingerprint: persist.disk_fingerprint,
        encoding: Some(document.encoding.name().to_owned()),
        lossy: document.lossy,
    }
}

/// ジャーナルへ書き出していない未保存の編集があるか（flush の予約に使う）。
pub fn has_unflushed(workspace: &Workspace) -> bool {
    workspace.tabs().iter().any(needs_checkpoint)
}

fn needs_checkpoint(tab: &Tab) -> bool {
    let document = &tab.document;
    !document.loading && tab.is_dirty() && document.persist.flushed_version != Some(document.buffer.version())
}

/// 全タブから書き出す差分を取り出し、書き出し済みとして印を付ける。
///
/// 追記バッファの内容は未編集に戻ったタブのものも必ず取り出す（追記ファイルの通し位置を崩さないため）。
pub fn collect_flush(workspace: &mut Workspace) -> Vec<BufferFlush> {
    workspace
        .tabs_mut()
        .filter(|tab| !tab.document.loading)
        .filter_map(|tab| {
            let checkpoint = needs_checkpoint(tab);
            let document = &mut tab.document;
            let add = document.buffer.take_unflushed_add();
            if checkpoint {
                document.persist.flushed_version = Some(document.buffer.version());
            }
            let text = checkpoint.then(|| document.buffer.text().clone());
            (!add.is_empty() || text.is_some()).then(|| BufferFlush { id: document.persist.id.clone(), add, text })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    use ed_core::{EditKind, Selections};

    fn type_into_active(workspace: &mut Workspace, text: &str) {
        let tab = workspace.active_mut();
        tab.view.selections = tab.document.buffer.insert(&tab.view.selections, text, EditKind::Insert, Instant::now());
    }

    #[test]
    fn buffer_ids_are_unique() {
        assert_ne!(new_buffer_id(), new_buffer_id());
    }

    #[test]
    fn flush_collects_add_bytes_and_a_checkpoint_once_per_version() {
        let mut ws = Workspace::new(20.0);
        assert!(!has_unflushed(&ws));
        type_into_active(&mut ws, "abc");
        assert!(has_unflushed(&ws));
        let flushes = collect_flush(&mut ws);
        assert_eq!(flushes.len(), 1);
        let added: Vec<u8> = flushes[0].add.iter().flat_map(|c| c.to_vec()).collect();
        assert_eq!(added, b"abc");
        assert_eq!(flushes[0].text.as_ref().map(Text::len), Some(3));
        assert!(!has_unflushed(&ws));
        assert!(collect_flush(&mut ws).is_empty(), "nothing new to write");
    }

    #[test]
    fn session_records_selections_dirty_state_and_pending_tabs() {
        let mut ws = Workspace::new(20.0);
        type_into_active(&mut ws, "hello");
        ws.active_mut().view.selections = Selections::caret(2);
        let data = session_data(&ws, None);
        assert_eq!(data.tabs.len(), 1);
        let tab = &data.tabs[0];
        assert!(tab.buffer.dirty);
        assert_eq!(tab.selections, vec![(2, 2)]);
        assert_eq!(tab.buffer.id, ws.active().document.persist.id);

        let mut restored = Workspace::new(20.0);
        restored.restore_session(&data);
        let again = session_data(&restored, None);
        assert_eq!(again.tabs[0].buffer, data.tabs[0].buffer, "an unloaded tab keeps its record");
        assert_eq!(again.tabs[0].selections, vec![(2, 2)]);
    }
}
