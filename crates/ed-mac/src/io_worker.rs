//! ファイル I/O 専用スレッド。メインスレッドではファイルを読み書きしない（絶対ルール）。
//!
//! 起動時にセッションを読むために `run()` の最初で起こす。結果はメインキューへ
//! `dispatch_async` で戻し、`deliver` に渡す（起動時のセッションだけはチャネルで直接返す）。

use std::collections::HashSet;
use std::path::PathBuf;
use std::thread;

use crossbeam_channel::{Receiver, Sender, unbounded};
use dispatch2::DispatchQueue;
use std::sync::Arc;

use ed_core::{LineEnding, Text, convert_line_endings};
use ed_io::{
    BufferRecord, Encoding, Fingerprint, IoError, OpenObserver, OpenedFile, Preview, RestoredBuffer, SaveFormat,
    SessionData, SessionDir, append_add, append_checkpoint, open_text_observed, read_session, restore_buffer,
    save_text, write_session,
};

use crate::config_files::ConfigKind;
use crate::config_io::{self, ConfigLoad};
use crate::session::BufferFlush;
use crate::signpost;
use crate::workspace::TabId;

/// セッションの保存先を変える（テスト・手動確認用）。
pub const SESSION_DIR_ENV: &str = "RIMBLE_SESSION_DIR";

pub enum IoRequest {
    /// 起動時に1回。セッションを読み、アクティブなタブを復元して `reply` へ返す。
    LoadSession {
        reply: Sender<SessionLoad>,
    },
    /// `encoding` があればその文字コードで開く（なければ判定する）。
    /// `keep_view` は応答へそのまま返す（開き直しで選択範囲とスクロールを保つ）。
    Open {
        tab: TabId,
        path: PathBuf,
        buffer_id: String,
        encoding: Option<&'static Encoding>,
        keep_view: bool,
    },
    Restore {
        tab: TabId,
        record: BufferRecord,
    },
    Save {
        tab: TabId,
        path: PathBuf,
        text: Text,
        format: SaveFormat,
    },
    /// 改行コードを変換した全文を作る（O(n)）。`base` は追記バッファの今の末尾。
    ConvertLineEndings {
        tab: TabId,
        text: Text,
        base: u64,
        ending: LineEnding,
    },
    /// 追記ファイル・ジャーナル・session.json を書く。`done` があれば書き終えたら知らせる（終了時）。
    Flush {
        buffers: Vec<BufferFlush>,
        session: Option<SessionData>,
        done: Option<Sender<()>>,
    },
    /// 閉じたタブのクローン・追記ファイル・ジャーナルを消す。
    DeleteBuffer {
        id: String,
    },
    /// クローンの容量の上限を超えたので、未編集のタブのクローンを手放す。
    DropClone {
        id: String,
    },
    /// 保存した後、それより前のジャーナルを消す（保存後に落ちた時、保存前の内容を黙って戻さないため）。
    /// 追記ファイルは通し位置を保つため残す。
    ClearJournal {
        id: String,
    },
    /// 利用者の設定・キーバインドを読み、`reply` へ返してから `ConfigLoaded` を知らせる
    /// （起動時は最初のフレームの前に受け取れるよう、チャネルで直接受け取る）。
    LoadConfig {
        kind: ConfigKind,
        reply: Sender<ConfigLoad>,
    },
    /// ⌘, などで開く前に、既定のファイルを書き出し、利用者のファイルがなければ作る。
    PrepareConfig {
        kind: ConfigKind,
    },
    /// 「配色をカスタマイズ…」で開く配色のファイルを用意する（`setting` は設定の `color_scheme`）。
    PrepareColorScheme {
        setting: String,
    },
}

pub struct SessionLoad {
    pub data: Option<SessionData>,
    /// アクティブなタブの復元結果。
    pub active: Option<Result<RestoredBuffer, IoError>>,
}

pub enum IoResponse {
    /// `clone_bytes` は開いた後のクローンの合計サイズ（容量の上限の判定用）。
    /// 大きなファイルの先頭（集計が終わる前に読み取り専用で表示する）。
    Preview {
        tab: TabId,
        preview: Preview,
    },
    /// 読み込み（集計・変換）の進み具合。
    Progress {
        tab: TabId,
        done: u64,
        total: u64,
    },
    Opened {
        tab: TabId,
        result: Result<OpenedFile, IoError>,
        clone_bytes: u64,
        keep_view: bool,
    },
    Restored {
        tab: TabId,
        result: Result<RestoredBuffer, IoError>,
        clone_bytes: u64,
    },
    /// `snapshot` は保存した内容。保存中に編集が続いても、保存済みの印はこの版に付ける。
    Saved {
        tab: TabId,
        path: PathBuf,
        snapshot: Text,
        format: SaveFormat,
        fingerprint: Option<Fingerprint>,
        result: Result<(), IoError>,
    },
    LineEndingsConverted(ConvertedText),
    /// 起動時のセッションが待ち時間を過ぎてから届いた。
    SessionLoaded,
    /// `LoadConfig` の結果を `reply` へ送った。
    ConfigLoaded,
    /// 開く設定ファイル（既定, 利用者）。
    /// 開くファイル（既定・利用者の順）。
    ConfigPrepared(Result<Vec<PathBuf>, String>),
}

/// 改行コードを変換した全文。`segment` を追記バッファの `base` から足すと `text` が参照する内容になる。
pub struct ConvertedText {
    pub tab: TabId,
    pub segment: Arc<[u8]>,
    pub base: u64,
    /// 変換した元の内容（今の内容と同じものでなければ、編集・開き直しの後なので捨てて依頼し直す）。
    pub original: Text,
    pub text: Text,
    pub ending: LineEnding,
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

/// 開いている途中の知らせを、そのままメインスレッドへ送る。
struct Observer {
    tab: TabId,
    deliver: fn(IoResponse),
}

impl OpenObserver for Observer {
    fn preview(&mut self, preview: Preview) {
        // 「open file」区間の中の、先頭を表示できるようになった時点（残りは行の集計）。
        signpost::event(c"open preview ready");
        post(self.deliver, IoResponse::Preview { tab: self.tab, preview });
    }

    fn progress(&mut self, done: u64, total: u64) {
        post(self.deliver, IoResponse::Progress { tab: self.tab, done, total });
    }
}

fn post(deliver: fn(IoResponse), response: IoResponse) {
    DispatchQueue::main().exec_async(move || deliver(response));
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
            IoRequest::Open { tab, path, buffer_id, encoding, keep_view } => {
                let _span = signpost::interval(c"open file");
                let mut observer = Observer { tab, deliver: self.deliver };
                let result = open_text_observed(&path, &self.dir.clone_path(&buffer_id), encoding, &mut observer);
                Some(IoResponse::Opened { tab, result, clone_bytes: self.dir.clone_bytes(), keep_view })
            }
            IoRequest::Restore { tab, record } => {
                let _span = signpost::interval(c"restore buffer");
                let result = restore_buffer(&self.dir, &record);
                Some(IoResponse::Restored { tab, result, clone_bytes: self.dir.clone_bytes() })
            }
            IoRequest::Save { tab, path, text, format } => {
                let _span = signpost::interval(c"save file");
                let result = save_text(&path, &text, format);
                let fingerprint = Fingerprint::of(&path);
                Some(IoResponse::Saved { tab, path, snapshot: text, format, fingerprint, result })
            }
            IoRequest::ConvertLineEndings { tab, text: original, base, ending } => {
                let _span = signpost::interval(c"convert line endings");
                let segment: Arc<[u8]> = convert_line_endings(&original, ending).into();
                let text = Text::from_added(Arc::clone(&segment), base);
                Some(IoResponse::LineEndingsConverted(ConvertedText { tab, segment, base, original, text, ending }))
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
            IoRequest::LoadConfig { kind, reply } => {
                let _span = signpost::interval(c"load config");
                reply.send(config_io::load(kind)).is_ok().then_some(IoResponse::ConfigLoaded)
            }
            IoRequest::PrepareConfig { kind } => Some(IoResponse::ConfigPrepared(config_io::prepare(kind))),
            IoRequest::PrepareColorScheme { setting } => {
                Some(IoResponse::ConfigPrepared(config_io::prepare_color_scheme(&setting)))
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
