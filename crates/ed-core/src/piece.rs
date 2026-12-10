//! ピース（ソースの一区間）と、追記専用バッファ。
//!
//! ソースは2種類: 元ファイル（ed-io が mmap したもの。`ByteSource` 越しに参照）と、
//! ユーザーが入力したテキストを積む追記専用バッファ（`AddBuffer`）。
//!
//! 追記専用バッファは「セグメント」の列で、各セグメントは不変の `Arc<[u8]>`。
//! 入力のたびに最新セグメントを「旧内容＋追記分」で作り直す（上限 `SEGMENT_LIMIT` なので
//! コピーは数 µs）。同じ `base` を持つセグメントは常に前方一致するので、古いスナップショットが
//! 持つ短いセグメントも有効なまま。`base` は追記バッファ全体での通し位置（M2 のジャーナル用）。

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use crate::summary::TextSummary;

/// 1つのピースの最大長。分割時の集計値の再計算をこの長さに抑える。
pub const MAX_PIECE_LEN: usize = 64 * 1024;
/// 追記バッファの1セグメントの上限。これを超えたら新しいセグメントを始める。
const SEGMENT_LIMIT: usize = 16 * 1024;

/// 元ファイルの内容。ed-io が mmap などで実装する。
pub trait ByteSource: Send + Sync + 'static {
    fn bytes(&self) -> &[u8];

    /// `range` の内容を順に `visit` へ渡す（全体を読む処理用）。既定は `bytes()` の区間をそのまま渡す。
    /// mmap したファイルは、ページを常駐させないよう `pread` で読んで渡す（ed-io）。
    fn read_range(&self, range: Range<usize>, visit: &mut dyn FnMut(&[u8])) {
        visit(&self.bytes()[range]);
    }
}

impl ByteSource for Vec<u8> {
    fn bytes(&self) -> &[u8] {
        self
    }
}

#[derive(Clone)]
pub enum Source {
    Original(Arc<dyn ByteSource>),
    Added { segment: Arc<[u8]>, base: u64 },
}

impl Source {
    pub fn bytes(&self) -> &[u8] {
        match self {
            Source::Original(source) => source.bytes(),
            Source::Added { segment, .. } => segment,
        }
    }

    /// `self` の後ろに `other` の内容が続いているとみなせるか（同じソースの連続区間か）。
    fn continues_with(&self, other: &Source) -> bool {
        match (self, other) {
            (Source::Original(a), Source::Original(b)) => Arc::ptr_eq(a, b),
            (Source::Added { base: a, .. }, Source::Added { base: b, .. }) => a == b,
            _ => false,
        }
    }

    /// `range` の集計。元ファイルは `read_range`（pread）で読む（すべて置換などで多くのピースを切っても、
    /// mmap のページを常駐させない）。
    fn summarize(&self, range: Range<usize>) -> TextSummary {
        match self {
            Source::Original(source) => {
                let mut bytes = Vec::with_capacity(range.len());
                source.read_range(range, &mut |chunk| bytes.extend_from_slice(chunk));
                TextSummary::of(&bytes)
            }
            Source::Added { segment, .. } => TextSummary::of(&segment[range]),
        }
    }

    /// 2つのうち長い方（追記セグメントは長い方が短い方を前方に含む）。
    fn longer(self, other: Source) -> Source {
        if other.bytes().len() > self.bytes().len() { other } else { self }
    }
}

impl fmt::Debug for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Source::Original(s) => write!(f, "Original({} bytes)", s.bytes().len()),
            Source::Added { segment, base } => write!(f, "Added(base={base}, {} bytes)", segment.len()),
        }
    }
}

/// ピースが参照するソースの種類（ジャーナルに書く形）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceOrigin {
    Original,
    Added,
}

/// 永続化用のピース。`start` は元ファイル内、または追記バッファ全体での通し位置。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PieceRef {
    pub origin: PieceOrigin,
    pub start: u64,
    pub len: u64,
}

#[derive(Clone, Debug)]
pub struct Piece {
    source: Source,
    range: Range<usize>,
    summary: TextSummary,
}

impl Piece {
    pub fn new(source: Source, range: Range<usize>) -> Self {
        let summary = source.summarize(range.clone());
        Self { source, range, summary }
    }

    /// 集計済みのピース（ワーカーが並列に集計した結果）。`summary` は区間の内容の集計値と一致すること。
    pub(crate) fn with_summary(source: Source, range: Range<usize>, summary: TextSummary) -> Self {
        debug_assert_eq!(summary.bytes, range.len());
        Self { source, range, summary }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.source.bytes()[self.range.clone()]
    }

    pub fn len(&self) -> usize {
        self.range.len()
    }

    pub(crate) fn source(&self) -> &Source {
        &self.source
    }

    pub(crate) fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    pub fn summary(&self) -> TextSummary {
        self.summary
    }

    /// ピース内の区間 `range`（ピース先頭からの相対位置）を切り出す。
    pub fn slice(&self, range: Range<usize>) -> Piece {
        if range == (0..self.len()) {
            return self.clone();
        }
        let start = self.range.start + range.start;
        Piece::new(self.source.clone(), start..start + range.len())
    }

    /// 元ファイルを参照するピースなら、そのソースとファイル内の区間（`sub` はピース内の相対位置）。
    pub(crate) fn original_range(&self, sub: Range<usize>) -> Option<(&Arc<dyn ByteSource>, Range<usize>)> {
        match &self.source {
            Source::Original(source) => Some((source, self.range.start + sub.start..self.range.start + sub.end)),
            Source::Added { .. } => None,
        }
    }

    pub fn to_ref(&self) -> PieceRef {
        let (origin, base) = match &self.source {
            Source::Original(_) => (PieceOrigin::Original, 0),
            Source::Added { base, .. } => (PieceOrigin::Added, *base),
        };
        PieceRef { origin, start: base + self.range.start as u64, len: self.range.len() as u64 }
    }

    /// `self` と `next` が同じソースの連続区間なら、1つにまとめたピースを返す。
    pub fn merged_with(&self, next: &Piece) -> Option<Piece> {
        let contiguous = self.range.end == next.range.start && self.source.continues_with(&next.source);
        if !contiguous || self.len() + next.len() > MAX_PIECE_LEN {
            return None;
        }
        let source = self.source.clone().longer(next.source.clone());
        Some(Piece { source, range: self.range.start..next.range.end, summary: self.summary.combine(next.summary) })
    }
}

/// 追記専用バッファ。1つの文書（Buffer）に1つ。
#[derive(Debug)]
pub struct AddBuffer {
    current: Arc<[u8]>,
    current_base: u64,
    /// これまでに追記した総バイト数（次の追記の通し位置）。
    total: u64,
    /// まだディスクへ書いていない追記分（順に連結すると、前回の `take_unflushed` 以降の追記内容）。
    unflushed: Vec<Arc<[u8]>>,
    /// `unflushed` の末尾に続く、小さな追記の溜まり。
    pending: Vec<u8>,
}

impl Default for AddBuffer {
    fn default() -> Self {
        Self::restored(0)
    }
}

impl AddBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    /// ディスク上に `total` バイトの追記ファイルがある状態から続ける（セッション復元）。
    pub fn restored(total: u64) -> Self {
        Self { current: Arc::from(Vec::new()), current_base: total, total, unflushed: Vec::new(), pending: Vec::new() }
    }

    pub fn total_len(&self) -> u64 {
        self.total
    }

    /// 前回呼んでから追記された内容を取り出す（追記ファイルへ書く分）。
    pub fn take_unflushed(&mut self) -> Vec<Arc<[u8]>> {
        self.seal_pending();
        std::mem::take(&mut self.unflushed)
    }

    fn seal_pending(&mut self) {
        if !self.pending.is_empty() {
            let bytes: Arc<[u8]> = Arc::from(std::mem::take(&mut self.pending));
            self.unflushed.push(bytes);
        }
    }

    /// テキストを追記し、それを指すピース列（各 `MAX_PIECE_LEN` 以下、文字境界で分割）を返す。
    pub fn append(&mut self, text: &str) -> Vec<Piece> {
        if text.is_empty() {
            return Vec::new();
        }
        if text.len() > SEGMENT_LIMIT {
            return self.append_dedicated(text);
        }
        if self.current.len() + text.len() > SEGMENT_LIMIT {
            self.current = Arc::from(Vec::new());
            self.current_base = self.total;
        }
        let start = self.current.len();
        let mut grown = Vec::with_capacity(start + text.len());
        grown.extend_from_slice(&self.current);
        grown.extend_from_slice(text.as_bytes());
        self.current = Arc::from(grown);
        self.total += text.len() as u64;
        self.pending.extend_from_slice(text.as_bytes());
        let source = Source::Added { segment: Arc::clone(&self.current), base: self.current_base };
        vec![Piece::new(source, start..start + text.len())]
    }

    /// 大きなテキスト（貼り付け・整形結果など）は専用セグメントに置く。
    fn append_dedicated(&mut self, text: &str) -> Vec<Piece> {
        let len = text.len();
        let segment: Arc<[u8]> = Arc::from(text.as_bytes());
        let base = self.append_segment(Arc::clone(&segment));
        split_into_pieces(&Source::Added { segment, base }, 0..len)
    }

    /// ワーカーで作った内容を専用セグメントとして足し、その通し位置を返す。
    /// 内容は O(1) で受け取る（コピーしない）。
    pub fn append_segment(&mut self, segment: Arc<[u8]>) -> u64 {
        let base = self.total;
        self.total += segment.len() as u64;
        self.seal_pending();
        self.unflushed.push(segment);
        self.current = Arc::from(Vec::new());
        self.current_base = self.total;
        base
    }
}

/// ソースの区間を、文字境界で `MAX_PIECE_LEN` 以下のピース列に分割する。
pub fn split_into_pieces(source: &Source, range: Range<usize>) -> Vec<Piece> {
    let bytes = source.bytes();
    let mut pieces = Vec::with_capacity(range.len() / MAX_PIECE_LEN + 1);
    let mut start = range.start;
    while start < range.end {
        let mut end = (start + MAX_PIECE_LEN).min(range.end);
        while end < range.end && end > start && is_continuation(bytes[end]) {
            end -= 1;
        }
        if end == start {
            end = (start + MAX_PIECE_LEN).min(range.end); // 不正な UTF-8 でも前進は保証する
        }
        pieces.push(Piece::new(source.clone(), start..end));
        start = end;
    }
    pieces
}

fn is_continuation(byte: u8) -> bool {
    (byte as i8) < -0x40
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consecutive_appends_coalesce_into_one_piece() {
        let mut add = AddBuffer::new();
        let a = add.append("ab").remove(0);
        let b = add.append("c").remove(0);
        let merged = a.merged_with(&b).expect("contiguous appends merge");
        assert_eq!(merged.bytes(), b"abc");
        // 古いピースは短いセグメントを指したまま有効。
        assert_eq!(a.bytes(), b"ab");
    }

    #[test]
    fn appends_start_new_segment_after_limit() {
        let mut add = AddBuffer::new();
        let first = add.append(&"x".repeat(SEGMENT_LIMIT)).remove(0);
        let second = add.append("y").remove(0);
        assert!(first.merged_with(&second).is_none());
        assert_eq!(add.total_len(), SEGMENT_LIMIT as u64 + 1);
    }

    #[test]
    fn unflushed_bytes_concatenate_to_appended_text_and_refs_use_global_offsets() {
        let mut add = AddBuffer::new();
        add.append("ab");
        let big = "x".repeat(SEGMENT_LIMIT + 1);
        let dedicated = add.append(&big);
        let tail = add.append("c").remove(0);
        let flushed: Vec<u8> = add.take_unflushed().iter().flat_map(|c| c.to_vec()).collect();
        assert_eq!(flushed, format!("ab{big}c").into_bytes());
        assert!(add.take_unflushed().is_empty());
        assert_eq!(
            dedicated[0].to_ref(),
            PieceRef { origin: PieceOrigin::Added, start: 2, len: dedicated[0].len() as u64 }
        );
        assert_eq!(tail.to_ref().start, 2 + big.len() as u64);
        let mut resumed = AddBuffer::restored(10);
        assert_eq!(resumed.append("z")[0].to_ref().start, 10);
    }

    #[test]
    fn large_text_is_split_on_char_boundaries() {
        let text = "あ".repeat(MAX_PIECE_LEN); // 3バイト文字
        let mut add = AddBuffer::new();
        let pieces = add.append(&text);
        assert!(pieces.len() > 1);
        let joined: Vec<u8> = pieces.iter().flat_map(|p| p.bytes().to_vec()).collect();
        assert_eq!(joined, text.as_bytes());
        assert!(pieces.iter().all(|p| p.len() <= MAX_PIECE_LEN && std::str::from_utf8(p.bytes()).is_ok()));
    }
}
