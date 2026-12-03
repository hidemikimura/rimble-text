//! ファイル I/O 専用スレッド。メインスレッドではファイルを読み書きしない（絶対ルール）。
//!
//! 起動時にセッションを読むために `run()` の最初で起こす。結果はメインキューへ
//! `dispatch_async` で戻し、`deliver` に渡す（起動時のセッションだけはチャネルで直接返す）。

use std::collections::HashSet;
use std::path::PathBuf;
use std::thread;

use crossbeam_channel::{Receiver, Sender, unbounded};
use dispatch2::DispatchQueue;
use ed_core::Text;
use ed_io::{
    BufferRecord, Fingerprint, IoError, OpenedFile, RestoredBuffer, SessionData, SessionDir, append_add,
    append_checkpoint, open_utf8, read_session, restore_buffer, save_utf8, write_session,
};

use crate::session::BufferFlush;
use crate::signpost;
use crate::workspace::TabId;

/// セッションの保存先を変える（テスト・手動確認用）。
pub const SESSION_DIR_ENV: &str = "RIMBLE_SESSION_DIR";

pub enum IoRequest {
    /// 起動時に1回。セッションを読み、アクティブなタブを復元して `reply` へ返す。
    LoadSession { reply: Sender<SessionLoad> },
    Open { tab: TabId, path: PathBuf, buffer_id: String },
    Restore { tab: TabId, record: BufferRecord },
    Save { tab: TabId, path: PathBuf, text: Text, with_bom: bool },
    /// 追記ファイル・ジャーナル・session.json を書く。`done` があれば書き終えたら知らせる（終了時）。
    Flush { buffers: Vec<BufferFlush>, session: Option<SessionData>, done: Option<Sender<()>> },
    /// 閉じたタブのクローン・追記ファイル・ジャーナルを消す。
    DeleteBuffer { id: String },
    /// クローンの容量の上限を超えたので、未編集のタブのクローンを手放す。
    DropClone { id: String },
    /// 保存した後、それより前のジャーナルを消す（保存後に落ちた時、保存前の内容を黙って戻さないため）。
    /// 追記ファイルは通し位置を保つため残す。
    ClearJournal { id: String },
}

pub struct SessionLoad {
    pub data: Option<SessionData>,
    /// アクティブなタブの復元結果。
    pub active: Option<Result<RestoredBuffer, IoError>>,
}

pub enum IoResponse {
    /// `clone_bytes` は開いた後のクローンの合計サイズ（容量の上限の判定用）。
    Opened { tab: TabId, result: Result<OpenedFile, IoError>, clone_bytes: u64 },
    Restored { tab: TabId, result: Result<RestoredBuffer, IoError>, clone_bytes: u64 },
    /// `snapshot` は保存した内容。保存中に編集が続いても、保存済みの印はこの版に付ける。
    Saved { tab: TabId, path: PathBuf, snapshot: Text, fingerprint: Option<Fingerprint>, result: Result<(), IoError> },
    /// 起動時のセッションが待ち時間を過ぎてから届いた。
    SessionLoaded,
}

pub struct IoWorker {
    requests: Sender<IoRequest>,
}

impl IoWorker {
    /// スレッドを起こす。`deliver` はメインスレッドで呼ばれる。
    pub fn spawn(deliver: fn(IoResponse)) -> Self {
        let (requests, receiver) = unbounded();
        thread::Builder::new()
            .name("io.rimble-text.io".into())
            .spawn(move || Worker { dir: session_dir(), broken: HashSet::new(), deliver }.serve(&receiver))
            .expect("spawning the I/O thread must succeed");
        Self { requests }
    }

    pub fn send(&self, request: IoRequest) {
        // 受信側はプロセス終了まで生きているので失敗しない。失敗しても要求を捨てるだけ。
        let _ = self.requests.send(request);
    }
}

fn session_dir() -> SessionDir {
    std::env::var_os(SESSION_DIR_ENV).map_or_else(SessionDir::default_location, SessionDir::at)
}

struct Worker {
    dir: SessionDir,
    /// 書き出しに失敗したバッファ（追記ファイルの通し位置が崩れたかもしれないので、以後は書かない）。
    broken: HashSet<String>,
    deliver: fn(IoResponse),
}

impl Worker {
    fn serve(mut self, receiver: &Receiver<IoRequest>) {
        for request in receiver {
            if let Some(response) = self.handle(request) {
                let deliver = self.deliver;
                DispatchQueue::main().exec_async(move || deliver(response));
            }
        }
    }

    fn handle(&mut self, request: IoRequest) -> Option<IoResponse> {
        match request {
            IoRequest::LoadSession { reply } => {
                self.load_session(&reply);
                None
            }
            IoRequest::Open { tab, path, buffer_id } => {
                let _span = signpost::interval(c"open file");
                let result = open_utf8(&path, &self.dir.clone_path(&buffer_id));
                Some(IoResponse::Opened { tab, result, clone_bytes: self.dir.clone_bytes() })
            }
            IoRequest::Restore { tab, record } => {
                let _span = signpost::interval(c"restore buffer");
                let result = restore_buffer(&self.dir, &record);
                Some(IoResponse::Restored { tab, result, clone_bytes: self.dir.clone_bytes() })
            }
            IoRequest::Save { tab, path, text, with_bom } => {
                let _span = signpost::interval(c"save file");
                let result = save_utf8(&path, &text, with_bom);
                let fingerprint = Fingerprint::of(&path);
                Some(IoResponse::Saved { tab, path, snapshot: text, fingerprint, result })
            }
            IoRequest::Flush { buffers, session, done } => {
                self.flush(buffers, session.as_ref());
                if let Some(done) = done {
                    let _ = done.send(());
                }
                None
            }
            IoRequest::DeleteBuffer { id } => {
                self.dir.remove_buffer(&id);
                self.broken.remove(&id);
                None
            }
            IoRequest::DropClone { id } => {
                let _ = std::fs::remove_file(self.dir.clone_path(&id));
                None
            }
            IoRequest::ClearJournal { id } => {
                let _ = std::fs::remove_file(self.dir.journal_path(&id));
                None
            }
        }
    }

    /// 返信した後で、どのタブからも参照されていないファイルを消す（返信を待たせない）。
    fn load_session(&self, reply: &Sender<SessionLoad>) {
        let _span = signpost::interval(c"load session");
        let data = read_session(&self.dir.session_file());
        let active = data.as_ref().and_then(|d| d.tabs.get(d.active)).map(|tab| restore_buffer(&self.dir, &tab.buffer));
        let keep: HashSet<String> = data.iter().flat_map(|d| &d.tabs).map(|tab| tab.buffer.id.clone()).collect();
        if reply.send(SessionLoad { data, active }).is_ok() {
            let deliver = self.deliver;
            DispatchQueue::main().exec_async(move || deliver(IoResponse::SessionLoaded));
        }
        self.dir.remove_unreferenced(&keep);
        if let Err(error) = self.dir.create_dirs() {
            eprintln!("rimble-text: cannot create the session directory: {error}");
        }
    }

    fn flush(&mut self, buffers: Vec<BufferFlush>, session: Option<&SessionData>) {
        let _span = signpost::interval(c"flush session");
        if let Err(error) = self.dir.create_dirs() {
            eprintln!("rimble-text: cannot create the session directory: {error}");
            return;
        }
        for buffer in buffers {
            self.flush_buffer(buffer);
        }
        if let Some(session) = session
            && let Err(error) = write_session(&self.dir.session_file(), session)
        {
            eprintln!("rimble-text: failed to write the session: {error}");
        }
    }

    /// 追記ファイルを先に書き、その後でジャーナルを書く（正常なレコードが指す範囲を常に揃える）。
    fn flush_buffer(&mut self, buffer: BufferFlush) {
        if self.broken.contains(&buffer.id) {
            return;
        }
        let journal = self.dir.journal_path(&buffer.id);
        let result = append_add(&self.dir.add_path(&buffer.id), &buffer.add)
            .and_then(|()| buffer.text.map_or(Ok(()), |text| append_checkpoint(&journal, &text.piece_refs())));
        if let Err(error) = result {
            // 追記ファイルの途中で失敗すると以後の位置がずれるので、このバッファの復元は諦める（壊れた内容は戻さない）。
            eprintln!("rimble-text: failed to write the journal of {}: {error}", buffer.id);
            let _ = std::fs::remove_file(&journal);
            self.broken.insert(buffer.id);
        }
    }
}
