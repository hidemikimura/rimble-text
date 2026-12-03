//! ファイル I/O 専用スレッド。メインスレッドではファイルを読み書きしない（絶対ルール）。
//!
//! 最初の要求が来た時にスレッドを起こす（起動時には作らない）。結果はメインキューへ
//! `dispatch_async` で戻し、`deliver` に渡す。

use std::path::PathBuf;
use std::thread;

use crossbeam_channel::{Receiver, Sender, unbounded};
use dispatch2::DispatchQueue;
use ed_core::Text;
use ed_io::{CacheDir, IoError, OpenedFile, open_utf8, save_utf8};

use crate::signpost;
use crate::workspace::TabId;

pub enum IoRequest {
    Open {
        tab: TabId,
        path: PathBuf,
    },
    Save {
        tab: TabId,
        path: PathBuf,
        text: Text,
        with_bom: bool,
    },
    /// 前回のプロセスが残したクローンを消す（起動後に1回）。
    CleanCache,
}

pub enum IoResponse {
    Opened {
        tab: TabId,
        result: Result<OpenedFile, IoError>,
    },
    /// `snapshot` は保存した内容。保存中に編集が続いても、保存済みの印はこの版に付ける。
    Saved {
        tab: TabId,
        path: PathBuf,
        snapshot: Text,
        result: Result<(), IoError>,
    },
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
            .spawn(move || serve(&receiver, deliver))
            .expect("spawning the I/O thread must succeed");
        Self { requests }
    }

    pub fn send(&self, request: IoRequest) {
        // 受信側はプロセス終了まで生きているので失敗しない。失敗しても要求を捨てるだけ。
        let _ = self.requests.send(request);
    }
}

fn serve(receiver: &Receiver<IoRequest>, deliver: fn(IoResponse)) {
    let cache = CacheDir::default_location();
    for request in receiver {
        let response = match request {
            IoRequest::Open { tab, path } => {
                let _span = signpost::interval(c"open file");
                let result = match &cache {
                    Some(cache) => open_utf8(&path, cache),
                    None => open_utf8(&path, &CacheDir::at(std::env::temp_dir().join("io.rimble-text"))),
                };
                IoResponse::Opened { tab, result }
            }
            IoRequest::Save { tab, path, text, with_bom } => {
                let _span = signpost::interval(c"save file");
                let result = save_utf8(&path, &text, with_bom);
                IoResponse::Saved { tab, path, snapshot: text, result }
            }
            IoRequest::CleanCache => {
                if let Some(cache) = &cache
                    && let Err(error) = cache.remove_stale_clones()
                {
                    eprintln!("rimble-text: failed to clean clone cache: {error}");
                }
                continue;
            }
        };
        DispatchQueue::main().exec_async(move || deliver(response));
    }
}
