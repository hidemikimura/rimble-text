//! 構文スレッド: tree-sitter の解析と色分け（DESIGN.md 11章「シンタックスハイライト」）。
//!
//! 計算用スレッドとは分ける（大きな文書の検索中も、打った行の色を待たせないため）。最初に色を付ける時に起こす。
//! タブごとに構文木を持ち、内容が変わったら差分で解析し直す。届いた依頼は溜まった分をまとめ、タブごとに最後の
//! 依頼だけを処理する。解析中に同じタブの新しい内容が依頼されたら、解析を止めて新しい内容からやり直す。
//! 結果は受け取り用のチャネルに入れ、メインキューへ `dispatch_async` で知らせる。描く時にもチャネルから取るので、
//! 慣性スクロールのようにイベントと描画が続いてメインキューが後回しになる間も、届いた色をすぐ描ける。

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use crossbeam_channel::{Receiver, Sender, unbounded};
use dispatch2::DispatchQueue;
use ed_core::Text;
use ed_syntax::{Language, ParseOutcome, SyntaxDocument};

use crate::signpost;
use crate::syntax::Highlights;
use crate::workspace::TabId;

/// 構文木を持っておく文書の大きさの合計の上限（色を付ける文書の大きさの上限の何倍か）。超えたら最も長く使って
/// いないものから捨てる（構文木は文書の約50倍のメモリを使うため）。今使った文書は捨てない。
const KEEP_FACTOR: usize = 4;

pub enum SyntaxRequest {
    Highlight {
        tab: TabId,
        language: Language,
        text: Text,
        ranges: Vec<Range<usize>>,
        /// 色を付ける文書の大きさの上限（設定。持っておく構文木の合計を決める）。
        max_bytes: usize,
        /// 依頼した時の通し番号と、このタブの最新の通し番号（違えば解析を止める）。
        generation: u64,
        latest: Arc<AtomicU64>,
    },
    /// タブを閉じた（構文木を捨てる）。
    Close(TabId),
}

pub struct SyntaxResponse {
    pub tab: TabId,
    pub highlights: Highlights,
}

pub struct SyntaxWorker {
    requests: Sender<SyntaxRequest>,
    responses: Receiver<SyntaxResponse>,
    /// タブごとの最新の通し番号（内容が変わった依頼で進める）と、最後に送った内容。
    latest: std::cell::RefCell<HashMap<TabId, (Arc<AtomicU64>, Text)>>,
}

impl SyntaxWorker {
    /// スレッドを起こす。`notify` は結果が届いた時にメインスレッドで呼ばれる（結果は `take_responses` で取る）。
    pub fn spawn(notify: fn()) -> Self {
        let (requests, receiver) = unbounded::<SyntaxRequest>();
        let (sender, responses) = unbounded::<SyntaxResponse>();
        thread::Builder::new()
            .name("io.rimble-text.syntax".into())
            .spawn(move || run(&receiver, &sender, notify))
            .expect("spawning the syntax thread must succeed");
        Self { requests, responses, latest: std::cell::RefCell::default() }
    }

    /// 届いている結果を全部取る（メインスレッドから）。
    pub fn take_responses(&self) -> Vec<SyntaxResponse> {
        self.responses.try_iter().collect()
    }

    pub fn highlight(&self, tab: TabId, language: Language, text: Text, ranges: Vec<Range<usize>>, max_bytes: usize) {
        let (latest, generation) = {
            let mut map = self.latest.borrow_mut();
            let (latest, sent) = map.entry(tab).or_insert_with(|| (Arc::new(AtomicU64::new(0)), text.clone()));
            let generation = if sent.ptr_eq(&text) {
                latest.load(Ordering::Relaxed)
            } else {
                *sent = text.clone();
                latest.fetch_add(1, Ordering::Relaxed) + 1
            };
            (Arc::clone(latest), generation)
        };
        // 受信側はプロセス終了まで生きているので失敗しない。失敗しても要求を捨てるだけ。
        let _ =
            self.requests.send(SyntaxRequest::Highlight { tab, language, text, ranges, max_bytes, generation, latest });
    }

    pub fn close(&self, tab: TabId) {
        self.latest.borrow_mut().remove(&tab);
        let _ = self.requests.send(SyntaxRequest::Close(tab));
    }
}

struct Entry {
    document: SyntaxDocument,
    last_used: u64,
}

fn run(receiver: &Receiver<SyntaxRequest>, responses: &Sender<SyntaxResponse>, notify: fn()) {
    let mut documents: HashMap<TabId, Entry> = HashMap::new();
    let mut clock = 0u64;
    while let Ok(first) = receiver.recv() {
        // 溜まった依頼をまとめる（タブごとに最後の依頼だけ）。
        let mut pending: Vec<SyntaxRequest> = vec![first];
        pending.extend(receiver.try_iter());
        let mut latest_by_tab: Vec<SyntaxRequest> = Vec::new();
        for request in pending {
            let tab = match &request {
                SyntaxRequest::Highlight { tab, .. } | SyntaxRequest::Close(tab) => *tab,
            };
            latest_by_tab.retain(|r| !matches!(r, SyntaxRequest::Highlight { tab: t, .. } if *t == tab));
            if let SyntaxRequest::Close(tab) = request {
                documents.remove(&tab);
            } else {
                latest_by_tab.push(request);
            }
        }
        for request in latest_by_tab {
            let SyntaxRequest::Highlight { tab, language, text, ranges, max_bytes, generation, latest } = request
            else {
                continue;
            };
            clock += 1;
            if let Some(highlights) = handle(&mut documents, tab, language, &text, &ranges, generation, &latest, clock)
            {
                // 受信側はプロセス終了まで生きているので失敗しない。
                let _ = responses.send(SyntaxResponse { tab, highlights });
                DispatchQueue::main().exec_async(notify);
            }
            evict(&mut documents, max_bytes.saturating_mul(KEEP_FACTOR));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle(
    documents: &mut HashMap<TabId, Entry>,
    tab: TabId,
    language: Language,
    text: &Text,
    ranges: &[Range<usize>],
    generation: u64,
    latest: &AtomicU64,
    clock: u64,
) -> Option<Highlights> {
    if latest.load(Ordering::Relaxed) != generation {
        return None;
    }
    if documents.get(&tab).is_some_and(|e| e.document.language() != language) {
        documents.remove(&tab);
    }
    let entry = match documents.entry(tab) {
        std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
        std::collections::hash_map::Entry::Vacant(e) => {
            e.insert(Entry { document: SyntaxDocument::new(language)?, last_used: clock })
        }
    };
    entry.last_used = clock;
    {
        let _span = signpost::interval(c"syntax parse");
        let mut cancelled = || latest.load(Ordering::Relaxed) != generation;
        if entry.document.update(text, &mut cancelled) == ParseOutcome::Cancelled {
            return None;
        }
    }
    let _span = signpost::interval(c"syntax highlight");
    let spans = ranges.iter().flat_map(|range| entry.document.highlight(range.clone())).collect();
    Some(Highlights { text: text.clone(), ranges: ranges.to_vec(), spans })
}

fn evict(documents: &mut HashMap<TabId, Entry>, budget: usize) {
    while documents.len() > 1 && documents.values().map(|e| e.document.text().len()).sum::<usize>() > budget {
        let Some(oldest) = documents.iter().min_by_key(|(_, e)| e.last_used).map(|(tab, _)| *tab) else { return };
        documents.remove(&oldest);
    }
}
