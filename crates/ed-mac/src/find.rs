//! 検索の結果と、次・前の一致の選び方（AppKit 非依存）。検索そのものは計算用スレッドの ed-search。

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ed_core::Text;
use ed_search::{Matcher, Query};

use crate::workspace::TabId;

/// 選択範囲を検索文字列にする時の上限（それより長い・複数行の選択は使わない）。
pub const MAX_SEED_BYTES: usize = 1024;

/// あるタブの検索結果。`text` は探した内容（今の内容と違えば古い）。
#[derive(Clone, Debug)]
pub struct FindResults {
    pub text: Text,
    /// 昇順で重ならない。
    pub matches: Vec<Range<usize>>,
    /// 上限で打ち切った。
    pub truncated: bool,
}

impl FindResults {
    pub fn is_fresh(&self, text: &Text) -> bool {
        self.text.ptr_eq(text)
    }

    /// `selection` の次（`forward`）または前の一致。端まで行ったら反対の端へ回る。
    pub fn next(&self, selection: &Range<usize>, forward: bool) -> Option<Range<usize>> {
        let found = if forward {
            let index = self.matches.partition_point(|m| m.start < selection.end.max(selection.start + 1));
            self.matches.get(index).or(self.matches.first())
        } else {
            let index = self.matches.partition_point(|m| m.end <= selection.start && m.start < selection.start);
            index.checked_sub(1).and_then(|i| self.matches.get(i)).or(self.matches.last())
        };
        found.cloned()
    }

    /// `range` に重なる一致（描画で可視行の分だけ使う）。
    pub fn overlapping(&self, range: Range<usize>) -> &[Range<usize>] {
        let from = self.matches.partition_point(|m| m.end <= range.start);
        let to = self.matches.partition_point(|m| m.start < range.end);
        &self.matches[from..to.max(from)]
    }

    /// 検索バーに出す件数。選択範囲が一致なら何番目かも出す。
    pub fn label(&self, selection: &Range<usize>) -> String {
        let count = self.matches.len();
        if count == 0 {
            return "見つかりません".to_owned();
        }
        if self.truncated {
            return format!("{count} 件以上");
        }
        match self.matches.binary_search_by(|m| m.start.cmp(&selection.start)) {
            Ok(index) if self.matches[index] == *selection => format!("{} / {count} 件", index + 1),
            _ => format!("{count} 件"),
        }
    }
}

/// 結果が届いたら行う操作（検索中に押された「次へ」など）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindAction {
    Next,
    Previous,
    SelectAll,
}

/// 依頼する検索。
pub struct SearchJob {
    pub generation: u64,
    pub matcher: Matcher,
    pub cancel: Arc<AtomicBool>,
}

/// 検索バーの状態（ウィンドウで1つ）。
#[derive(Default)]
pub struct FindSession {
    pub visible: bool,
    pub query: Query,
    matcher: Option<Matcher>,
    /// 正規表現の誤り。
    error: Option<String>,
    /// 「すべて置換」の結果など、次に検索するまで出す知らせ。
    pub notice: Option<String>,
    /// 最後に依頼した検索の通し番号（これと違う結果は捨てる）。
    generation: u64,
    cancel: Option<Arc<AtomicBool>>,
    /// 最後に依頼した検索の対象（同じ内容を二重に探さない）。
    requested: Option<(TabId, Text)>,
    pub pending: Option<FindAction>,
}

impl FindSession {
    pub fn matcher(&self) -> Option<&Matcher> {
        self.matcher.as_ref()
    }

    /// 検索条件を変える。変わったら true（結果を捨てて探し直す）。
    pub fn set_query(&mut self, query: Query) -> bool {
        if query == self.query && (self.matcher.is_some() || self.error.is_some() || query.pattern.is_empty()) {
            return false;
        }
        self.cancel_search();
        self.notice = None;
        match Matcher::new(&query) {
            Ok(matcher) => (self.matcher, self.error) = (matcher, None),
            Err(error) => (self.matcher, self.error) = (None, Some(error.to_string())),
        }
        self.query = query;
        true
    }

    /// `tab` の `text` を探す依頼を作る。探す条件がない・同じ内容を依頼済みなら `None`。前の検索は止める。
    pub fn begin_search(&mut self, tab: TabId, text: &Text) -> Option<SearchJob> {
        let matcher = self.matcher.clone()?;
        if self.requested.as_ref().is_some_and(|(id, t)| *id == tab && t.ptr_eq(text)) {
            return None;
        }
        self.cancel_search();
        self.generation += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(Arc::clone(&cancel));
        self.requested = Some((tab, text.clone()));
        Some(SearchJob { generation: self.generation, matcher, cancel })
    }

    /// 最後に依頼した検索の結果か。
    pub fn accepts(&self, generation: u64) -> bool {
        generation == self.generation
    }

    /// 進んでいる検索を止める（次の `begin_search` は同じ内容でも依頼し直す）。
    pub fn cancel_search(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.requested = None;
    }

    /// 検索バーに出す文言。誤り、知らせ、結果の件数、探している最中の順に優先する。
    pub fn label(&self, results: Option<&FindResults>, text: &Text, selection: &Range<usize>) -> String {
        if let Some(error) = &self.error {
            return error.clone();
        }
        if let Some(notice) = &self.notice {
            return notice.clone();
        }
        if self.matcher.is_none() {
            return String::new();
        }
        match results.filter(|r| r.is_fresh(text)) {
            Some(results) => results.label(selection),
            None => "検索中…".to_owned(),
        }
    }
}

/// 選択文字列を検索文字列に使えるなら返す（1行で短いもの）。
pub fn seed_pattern(selected: &str) -> Option<&str> {
    let usable = !selected.is_empty() && selected.len() <= MAX_SEED_BYTES && !selected.contains(['\n', '\r']);
    usable.then_some(selected)
}

#[cfg(test)]
#[path = "find_tests.rs"]
mod tests;
