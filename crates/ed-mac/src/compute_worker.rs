//! 計算用スレッド: JSON の整形・圧縮、検索、すべて置換（どれも O(n) なのでメインスレッドでは行わない）。
//!
//! I/O スレッドとは分ける（大きな文書の検索中もセッションの書き出しや保存を待たせないため）。
//! 最初に使う時に起こす。結果はメインキューへ `dispatch_async` で戻す。
//! 検索と置換は `cancel` で止められる（新しい検索を依頼する前に、前の検索の `cancel` を立てる）。

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread;

use crossbeam_channel::{Sender, unbounded};
use dispatch2::DispatchQueue;
use ed_core::Text;
use ed_json::{JsonError, Options};
use ed_search::{Found, Matcher, Replaced};

use crate::json_format::{self, Formatted};
use crate::multi_cursor::overlaps_any;
use crate::signpost;
use crate::workspace::TabId;

/// 一度に探す一致の上限（ハイライトと「すべて選択」に使う。超えたら打ち切りを知らせる）。
pub const MATCH_LIMIT: usize = 1_000_000;

pub enum ComputeRequest {
    Json {
        tab: TabId,
        text: Text,
        ranges: Vec<Range<usize>>,
        options: Options,
        base: u64,
    },
    Search {
        tab: TabId,
        generation: u64,
        text: Text,
        range: Range<usize>,
        matcher: Matcher,
        cancel: Arc<AtomicBool>,
    },
    ReplaceAll {
        tab: TabId,
        text: Text,
        range: Range<usize>,
        matcher: Matcher,
        replacement: String,
        base: u64,
        cancel: Arc<AtomicBool>,
    },
    /// ⌘D: `after` から後ろ（なければ先頭から）で、選択済み（`taken`、昇順）と重ならない最初の一致。
    Occurrence {
        tab: TabId,
        text: Text,
        matcher: Matcher,
        after: usize,
        taken: Vec<Range<usize>>,
        request: OccurrenceRequest,
    },
}

/// ⌘D の依頼の中身（応答でそのまま返す）。
#[derive(Clone, Debug)]
pub struct OccurrenceRequest {
    /// ⌘K ⌘D で外す選択。
    pub skip: Option<Range<usize>>,
    /// 単語単位で探した（結果も単語単位の続きとして覚える）。
    pub whole_word: bool,
}

pub enum ComputeResponse {
    /// `original` は整形した元の内容（今の内容と違えば、その後に編集されたので捨てる）。
    Json {
        tab: TabId,
        original: Text,
        base: u64,
        result: Result<Formatted, JsonError>,
    },
    /// `text` は探した内容。`generation` は依頼の通し番号（古い検索の結果は捨てる）。
    Searched {
        tab: TabId,
        generation: u64,
        text: Text,
        found: Found,
    },
    Replaced {
        tab: TabId,
        original: Text,
        base: u64,
        replaced: Replaced,
    },
    Occurrence {
        tab: TabId,
        text: Text,
        found: Option<Range<usize>>,
        request: OccurrenceRequest,
    },
}

pub struct ComputeWorker {
    requests: Sender<ComputeRequest>,
}

impl ComputeWorker {
    /// スレッドを起こす。`deliver` はメインスレッドで呼ばれる。
    pub fn spawn(deliver: fn(ComputeResponse)) -> Self {
        let (requests, receiver) = unbounded::<ComputeRequest>();
        thread::Builder::new()
            .name("io.rimble-text.compute".into())
            .spawn(move || {
                for request in receiver {
                    if let Some(response) = handle(request) {
                        DispatchQueue::main().exec_async(move || deliver(response));
                    }
                }
            })
            .expect("spawning the compute thread must succeed");
        Self { requests }
    }

    pub fn send(&self, request: ComputeRequest) {
        // 受信側はプロセス終了まで生きているので失敗しない。失敗しても要求を捨てるだけ。
        let _ = self.requests.send(request);
    }
}

/// 止められた検索・置換は何も返さない。
fn handle(request: ComputeRequest) -> Option<ComputeResponse> {
    match request {
        ComputeRequest::Json { tab, text, ranges, options, base } => {
            let _span = signpost::interval(c"format json");
            let result = json_format::format_ranges(&text, &ranges, options, base);
            Some(ComputeResponse::Json { tab, original: text, base, result })
        }
        ComputeRequest::Search { tab, generation, text, range, matcher, cancel } => {
            let _span = signpost::interval(c"search");
            let found = ed_search::find_all(&text, range, &matcher, MATCH_LIMIT, &cancel)?;
            Some(ComputeResponse::Searched { tab, generation, text, found })
        }
        ComputeRequest::ReplaceAll { tab, text, range, matcher, replacement, base, cancel } => {
            let _span = signpost::interval(c"replace all");
            let replaced = ed_search::replace_all(&text, range, &matcher, &replacement, base, &cancel)?;
            Some(ComputeResponse::Replaced { tab, original: text, base, replaced })
        }
        ComputeRequest::Occurrence { tab, text, matcher, after, taken, request } => {
            let _span = signpost::interval(c"next occurrence");
            let found = next_occurrence(&text, &matcher, after, &taken);
            Some(ComputeResponse::Occurrence { tab, text, found, request })
        }
    }
}

/// ⌘D の次の出現。`after` から末尾、なければ先頭から `after` まで探す（合わせて文書を1回走査する）。
/// 探すのは主選択と同じ長さの文字列なので、`after` をまたぐ一致は主選択と重なり、数えなくてよい。
fn next_occurrence(text: &Text, matcher: &Matcher, after: usize, taken: &[Range<usize>]) -> Option<Range<usize>> {
    let never = AtomicBool::new(false);
    let mut free = |range: &Range<usize>| !overlaps_any(taken, range);
    let tail = ed_search::find_first(text, after..text.len(), matcher, &never, &mut free).flatten();
    tail.or_else(|| ed_search::find_first(text, 0..after, matcher, &never, &mut free).flatten())
}
