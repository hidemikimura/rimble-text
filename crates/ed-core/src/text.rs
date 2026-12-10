//! 不変テキスト（ピースツリーのスナップショット）。複製は `Arc` の複製で O(1)。
//!
//! 位置はすべて UTF-8 のバイトオフセット。行は LF / CRLF / CR で区切る（CRLF は1改行）。
//! 位置と行番号・UTF-16 位置の相互変換は木の集計値を辿るので O(log n + ピース長)。

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use crate::piece::{AddBuffer, ByteSource, Piece, PieceOrigin, PieceRef, Source, split_into_pieces};
use crate::summary::TextSummary;
use crate::tree::{self, Node, NodeKind};

#[derive(Clone)]
pub struct Text {
    root: Arc<Node>,
}

impl Default for Text {
    fn default() -> Self {
        Self { root: Node::empty() }
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Text").field("len", &self.len()).field("lines", &self.line_count()).finish()
    }
}

impl Text {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_str(text: &str, add: &mut AddBuffer) -> Self {
        Self { root: tree::build(add.append(text)) }
    }

    /// 元ファイル（mmap など）の区間から作る。区間は UTF-8 として妥当であること。
    pub fn from_source(source: Arc<dyn ByteSource>, range: Range<usize>) -> Self {
        let source = Source::Original(source);
        Self { root: tree::build(split_into_pieces(&source, range)) }
    }

    /// 集計済みの区間列（元ファイル内の連続した区間を先頭から順に）から作る。O(区間数)。
    /// ed-io が `pread` で並列に集計した結果を使い、ここではファイルの中身に触れない（mmap のページを常駐させない）。
    /// 各区間の集計値は `TextSummary::of` の結果と一致すること。
    pub fn from_indexed(source: Arc<dyn ByteSource>, pieces: Vec<(Range<usize>, TextSummary)>) -> Self {
        let source = Source::Original(source);
        let pieces = pieces.into_iter().map(|(range, summary)| Piece::with_summary(source.clone(), range, summary));
        Self { root: tree::build(pieces.collect()) }
    }

    /// 追記バッファの専用セグメント（通し位置 `base` から）全体を内容とするテキスト。
    /// 改行コードの変換など、ワーカーで全文を作り直す時に使う（O(n) なのでメインスレッドで呼ばない）。
    pub fn from_added(segment: Arc<[u8]>, base: u64) -> Self {
        let len = segment.len();
        let source = Source::Added { segment, base };
        Self { root: tree::build(split_into_pieces(&source, 0..len)) }
    }

    /// 永続化用のピース列（ジャーナルのチェックポイント）。O(ピース数)。
    /// 同じソースの連続した区間はまとめる（10GB のファイルでも、編集箇所が少なければ数百バイトで済む）。
    pub fn piece_refs(&self) -> Vec<PieceRef> {
        let mut refs: Vec<PieceRef> = Vec::new();
        tree::for_each_piece(&self.root, &mut |piece| {
            let next = piece.to_ref();
            match refs.last_mut() {
                Some(last) if last.origin == next.origin && last.start + last.len == next.start => last.len += next.len,
                _ => refs.push(next),
            }
        });
        refs
    }

    /// ピース列から組み直す。`added` は追記ファイル全体（通し位置 0 から）。
    /// 範囲がソースの外を指していたら `None`（ジャーナルと追記ファイルが食い違っている）。
    pub fn from_piece_refs(refs: &[PieceRef], original: Option<Arc<dyn ByteSource>>, added: Arc<[u8]>) -> Option<Text> {
        let added = Source::Added { segment: added, base: 0 };
        let original = original.map(Source::Original);
        let mut pieces = Vec::with_capacity(refs.len());
        for r in refs {
            let source = match r.origin {
                PieceOrigin::Original => original.as_ref()?,
                PieceOrigin::Added => &added,
            };
            let range = ref_range(r).filter(|range| range.end <= source.bytes().len())?;
            pieces.extend(split_into_pieces(source, range));
        }
        Some(Self { root: tree::build(pieces) })
    }

    /// `from_piece_refs` と同じだが、元ファイルの区間は `indexed`（同じ元ファイルを集計済みのテキスト。
    /// `Text::from_indexed` など）のピースを使い回し、区間の端のピースだけを数え直す。
    /// 大きなファイルの復元で、元ファイルを mmap で読み通さないために使う。
    pub fn from_piece_refs_indexed(refs: &[PieceRef], indexed: &Text, added: Arc<[u8]>) -> Option<Text> {
        let mut originals = Vec::new();
        tree::for_each_piece(&indexed.root, &mut |piece| originals.push(piece.clone()));
        let added = Source::Added { segment: added, base: 0 };
        let mut pieces = Vec::with_capacity(refs.len());
        for r in refs {
            let range = ref_range(r)?;
            match r.origin {
                PieceOrigin::Original => pieces.extend(original_pieces(&originals, range)?),
                PieceOrigin::Added if range.end <= added.bytes().len() => {
                    pieces.extend(split_into_pieces(&added, range));
                }
                PieceOrigin::Added => return None,
            }
        }
        Some(Self { root: tree::build(pieces) })
    }

    /// 重ならない区間 `replacements`（文書内の区間 → `segment` 内の区間、文書の先頭から順）をまとめて置き換える。
    /// `segment` は追記バッファの通し位置 `base` に置く内容（ワーカーで作る。すべて置換など）。
    /// 1回の走査で組み直すので、置換の数が多くても O(ピース数 + 置換数)。区間は文字の境界であること。
    pub fn replace_ranges(&self, replacements: &[(Range<usize>, Range<usize>)], segment: Arc<[u8]>, base: u64) -> Text {
        let added = Source::Added { segment, base };
        let mut pieces = Vec::new();
        let keep = |range: Range<usize>, pieces: &mut Vec<Piece>| {
            tree::for_each_piece_in(&self.root, range, &mut |piece, sub| pieces.push(piece.slice(sub)));
        };
        let mut at = 0;
        for (range, inserted) in replacements {
            keep(at..range.start, &mut pieces);
            pieces.extend(split_into_pieces(&added, inserted.clone()));
            at = range.end;
        }
        keep(at..self.len(), &mut pieces);
        Self { root: tree::build(pieces) }
    }

    pub fn len(&self) -> usize {
        self.root.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn summary(&self) -> TextSummary {
        self.root.summary()
    }

    pub fn line_count(&self) -> usize {
        self.root.summary().breaks + 1
    }

    pub fn utf16_len(&self) -> usize {
        self.root.summary().utf16
    }

    /// 同じスナップショット（同じルート）か。保存済み判定に使う。
    pub(crate) fn root(&self) -> &Node {
        &self.root
    }

    /// `self` から `new` への変わった範囲（先頭と末尾の共通部分を除いた残り）。同じ内容なら `None`。
    /// 同じソースの同じ区間はバイトを比べないので、編集が少なければ O(ピース数 + 変わったバイト数)。
    /// ソースが違う区間のバイトを比べる量が `compare_limit` を超えたら諦める（メインスレッドで O(n) にしないため）。
    pub fn changed_range(
        &self,
        new: &Text,
        compare_limit: usize,
    ) -> Result<Option<crate::TextChange>, crate::CompareLimitExceeded> {
        if self.ptr_eq(new) {
            return Ok(None);
        }
        crate::diff::changed_range(self, new, compare_limit)
    }

    pub fn ptr_eq(&self, other: &Text) -> bool {
        Arc::ptr_eq(&self.root, &other.root)
    }

    /// 木の高さ（テスト・診断用）。
    pub fn depth(&self) -> usize {
        self.root.height()
    }

    // ---- 編集 ----

    /// `range` を `text` で置き換えた新しいテキストを返す。`self` は変わらない。
    pub fn replace(&self, range: Range<usize>, text: &str, add: &mut AddBuffer) -> Text {
        assert!(range.start <= range.end && range.end <= self.len(), "range {range:?} out of bounds");
        let left = tree::slice(&self.root, 0..range.start);
        let right = tree::slice(&self.root, range.end..self.len());
        let middle = tree::build(add.append(text));
        Text { root: tree::concat(tree::concat(left, middle), right) }
    }

    pub fn insert(&self, offset: usize, text: &str, add: &mut AddBuffer) -> Text {
        self.replace(offset..offset, text, add)
    }

    pub fn delete(&self, range: Range<usize>) -> Text {
        self.replace(range, "", &mut AddBuffer::new())
    }

    // ---- 読み取り ----

    /// `range` のバイト列を、ピース単位の断片として順に渡す。
    pub fn for_each_chunk<'a>(&'a self, range: Range<usize>, mut visit: impl FnMut(&'a [u8])) {
        let end = range.end.min(self.len());
        if range.start < end {
            tree::for_each_chunk(&self.root, range.start..end, &mut visit);
        }
    }

    /// `range` の内容を順に渡す（保存・変換など全体を読む処理用）。元ファイルの部分は `ByteSource::read_range`
    /// で読み、ファイル内で連続するピースは `READ_COALESCE` までまとめて1回で読む（mmap を常駐させない）。
    pub fn read_chunks(&self, range: Range<usize>, visit: &mut dyn FnMut(&[u8])) {
        let end = range.end.min(self.len());
        if range.start >= end {
            return;
        }
        let mut pending: Option<(Arc<dyn ByteSource>, Range<usize>)> = None;
        tree::for_each_piece_in(&self.root, range.start..end, &mut |piece, sub| {
            let Some((source, file_range)) = piece.original_range(sub.clone()) else {
                flush_read(&mut pending, visit);
                visit(&piece.bytes()[sub]);
                return;
            };
            if let Some((current, run)) = &mut pending
                && Arc::ptr_eq(current, source)
                && run.end == file_range.start
                && run.len() + file_range.len() <= READ_COALESCE
            {
                run.end = file_range.end;
                return;
            }
            flush_read(&mut pending, visit);
            pending = Some((Arc::clone(source), file_range));
        });
        flush_read(&mut pending, visit);
    }

    pub fn slice_to_string(&self, range: Range<usize>) -> String {
        let mut bytes = Vec::with_capacity(range.len());
        self.for_each_chunk(range, |chunk| bytes.extend_from_slice(chunk));
        String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
    }

    pub fn byte_at(&self, offset: usize) -> Option<u8> {
        let mut found = None;
        self.for_each_chunk(offset..offset + 1, |chunk| found = chunk.first().copied());
        found
    }

    /// 行の内容（改行を含まない）の範囲。範囲外の行は末尾の空範囲。
    pub fn line_range(&self, line: usize) -> Range<usize> {
        let start = self.line_start(line);
        if line + 1 >= self.line_count() {
            return start..self.len();
        }
        let next = self.line_start(line + 1);
        let terminator = if next >= 2 && self.byte_at(next - 2) == Some(b'\r') && self.byte_at(next - 1) == Some(b'\n')
        {
            2
        } else {
            1
        };
        start..next - terminator
    }

    pub fn line_text(&self, line: usize) -> String {
        self.slice_to_string(self.line_range(line))
    }

    /// 行頭のバイトオフセット。
    pub fn line_start(&self, line: usize) -> usize {
        if line == 0 {
            return 0;
        }
        if line >= self.line_count() {
            return self.len();
        }
        let p = find_nth_break_end(&self.root, line, TextSummary::default(), 0);
        if self.is_inside_crlf(p) { p + 1 } else { p }
    }

    /// `offset` を含む行の番号。
    pub fn line_of_offset(&self, offset: usize) -> usize {
        let offset = offset.min(self.len());
        let breaks = self.prefix_summary(offset).breaks;
        if self.is_inside_crlf(offset) { breaks - 1 } else { breaks }
    }

    /// 先頭から `offset` までの集計値。
    pub fn prefix_summary(&self, offset: usize) -> TextSummary {
        prefix_summary(&self.root, offset.min(self.len()))
    }

    /// `range` の文字数（CRLF は1文字）。O(log n)。範囲の端が CRLF の間にある時は数えない前提。
    pub fn char_count(&self, range: Range<usize>) -> usize {
        let end = self.prefix_summary(range.end).chars;
        end.saturating_sub(self.prefix_summary(range.start.min(range.end)).chars)
    }

    /// `range` の（文字数, UTF-8 で3バイト以上の文字の数）。O(log n)。
    /// 長大行の横位置を、行頭から読まずに見積もるために使う（3バイト以上の文字を全角とみなす）。
    pub fn char_counts(&self, range: Range<usize>) -> (usize, usize) {
        let (start, end) = (self.prefix_summary(range.start.min(range.end)), self.prefix_summary(range.end));
        (end.chars.saturating_sub(start.chars), end.wide_chars.saturating_sub(start.wide_chars))
    }

    pub fn offset_to_utf16(&self, offset: usize) -> usize {
        self.prefix_summary(offset).utf16
    }

    /// UTF-16 位置をバイトオフセットへ。サロゲートペアの途中は文字の先頭へ丸める。
    pub fn utf16_to_offset(&self, utf16: usize) -> usize {
        if utf16 >= self.utf16_len() {
            return self.len();
        }
        find_utf16(&self.root, utf16, 0, 0)
    }

    // ---- 文字境界 ----

    /// CR と LF の間か。
    pub fn is_inside_crlf(&self, offset: usize) -> bool {
        offset > 0 && self.byte_at(offset - 1) == Some(b'\r') && self.byte_at(offset) == Some(b'\n')
    }

    /// 有効なカーソル位置へ丸める（文字の途中や CRLF の間なら前へ）。
    pub fn clamp_offset(&self, offset: usize) -> usize {
        let mut offset = offset.min(self.len());
        while offset > 0 && self.byte_at(offset).is_some_and(is_continuation) {
            offset -= 1;
        }
        if self.is_inside_crlf(offset) { offset - 1 } else { offset }
    }

    /// 次の文字（Unicode スカラー値。CRLF は1つ）の境界。
    pub fn next_char_offset(&self, offset: usize) -> usize {
        let Some(first) = self.byte_at(offset) else { return self.len() };
        let mut next = offset + utf8_len(first);
        if first == b'\r' && self.byte_at(next) == Some(b'\n') {
            next += 1;
        }
        next.min(self.len())
    }

    /// 前の文字の境界。
    pub fn prev_char_offset(&self, offset: usize) -> usize {
        if offset == 0 {
            return 0;
        }
        let mut prev = offset - 1;
        while prev > 0 && self.byte_at(prev).is_some_and(is_continuation) {
            prev -= 1;
        }
        if self.is_inside_crlf(prev) { prev - 1 } else { prev }
    }
}

fn is_continuation(byte: u8) -> bool {
    (byte as i8) < -0x40
}

fn utf8_len(first: u8) -> usize {
    match first {
        0xF0.. => 4,
        0xE0.. => 3,
        0xC0.. => 2,
        _ => 1,
    }
}

/// `read_chunks` で、元ファイルの連続した区間をまとめて読む上限。
const READ_COALESCE: usize = 1024 * 1024;

fn flush_read(pending: &mut Option<(Arc<dyn ByteSource>, Range<usize>)>, visit: &mut dyn FnMut(&[u8])) {
    if let Some((source, range)) = pending.take() {
        source.read_range(range, visit);
    }
}

fn ref_range(r: &PieceRef) -> Option<Range<usize>> {
    let start = usize::try_from(r.start).ok()?;
    Some(start..start.checked_add(usize::try_from(r.len).ok()?)?)
}

/// 集計済みの元ファイルのピース列（ファイル内の位置の順）から、ファイル内の区間 `range` を覆うピースを切り出す。
/// 覆いきれなければ `None`。
fn original_pieces(indexed: &[Piece], range: Range<usize>) -> Option<Vec<Piece>> {
    let file_range = |piece: &Piece| piece.original_range(0..piece.len()).map_or(0..0, |(_, r)| r);
    let first = indexed.partition_point(|piece| file_range(piece).end <= range.start);
    let mut out = Vec::new();
    let mut covered = range.start;
    for piece in &indexed[first..] {
        let file = file_range(piece);
        if covered == range.end || file.start > covered {
            break;
        }
        let end = range.end.min(file.end);
        out.push(piece.slice(covered - file.start..end - file.start));
        covered = end;
    }
    (covered == range.end).then_some(out)
}

fn prefix_summary(node: &Node, offset: usize) -> TextSummary {
    let mut acc = TextSummary::default();
    let mut base = 0;
    match node.kind() {
        NodeKind::Leaf(pieces) => {
            for piece in pieces {
                let end = base + piece.len();
                if offset >= end {
                    acc = acc.combine(piece.summary());
                } else {
                    return acc.combine(TextSummary::of(&piece.bytes()[..offset - base]));
                }
                base = end;
            }
        }
        NodeKind::Internal(children) => {
            for child in children {
                let end = base + child.len();
                if offset >= end {
                    acc = acc.combine(child.summary());
                } else {
                    return acc.combine(prefix_summary(child, offset - base));
                }
                base = end;
            }
        }
    }
    acc
}

/// 先頭からの改行数が初めて `n` に達する位置（その改行の直後。CRLF の場合は CR の直後）。
fn find_nth_break_end(node: &Node, n: usize, mut acc: TextSummary, mut base: usize) -> usize {
    match node.kind() {
        NodeKind::Internal(children) => {
            for child in children {
                let next = acc.combine(child.summary());
                if next.breaks >= n {
                    return find_nth_break_end(child, n, acc, base);
                }
                acc = next;
                base += child.len();
            }
            base
        }
        NodeKind::Leaf(pieces) => {
            for piece in pieces {
                let next = acc.combine(piece.summary());
                if next.breaks >= n {
                    return base + scan_for_break(piece.bytes(), n, acc);
                }
                acc = next;
                base += piece.len();
            }
            base
        }
    }
}

fn scan_for_break(bytes: &[u8], n: usize, acc: TextSummary) -> usize {
    let mut count = acc.breaks;
    let mut prev_cr = acc.bytes > 0 && acc.ends_with_cr();
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'\n' if prev_cr => {}
            b'\n' | b'\r' => count += 1,
            _ => {}
        }
        prev_cr = b == b'\r';
        if count >= n {
            return i + 1;
        }
    }
    bytes.len()
}

fn find_utf16(node: &Node, target: usize, mut units: usize, mut base: usize) -> usize {
    match node.kind() {
        NodeKind::Internal(children) => {
            for child in children {
                let next = units + child.summary().utf16;
                if next > target {
                    return find_utf16(child, target, units, base);
                }
                units = next;
                base += child.len();
            }
            base
        }
        NodeKind::Leaf(pieces) => {
            for piece in pieces {
                let next = units + piece.summary().utf16;
                if next > target {
                    return base + scan_utf16(piece.bytes(), target - units);
                }
                units = next;
                base += piece.len();
            }
            base
        }
    }
}

/// ピース内で UTF-16 位置 `target` を含む文字の先頭バイト位置。
fn scan_utf16(bytes: &[u8], target: usize) -> usize {
    let mut units = 0;
    let mut i = 0;
    while i < bytes.len() {
        let len = utf8_len(bytes[i]);
        let width = if len == 4 { 2 } else { 1 };
        if units + width > target {
            return i;
        }
        units += width;
        i += len;
    }
    bytes.len()
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
