//! 大きなファイルの集計（ピースへの分割・各ピースの行数などの集計・UTF-8 の検証）を、`pread` で並列に行う。
//!
//! mmap を読まないのは、macOS では触ったページがファイルの大きさだけ常駐メモリに数えられ、
//! `madvise` でも減らないため（DESIGN.md 5章「M4 着手時の決定」）。ワーカースレッドから呼ぶこと。

use std::fs::File;
use std::io;
use std::ops::Range;
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use ed_core::{MAX_PIECE_LEN, TextSummary};

/// 1回の `pread` で読む大きさ（スレッドごと）。
const READ_BLOCK: usize = 4 * 1024 * 1024;
/// これより小さい範囲は1スレッドで集計する（スレッドを起こす方が高くつく）。
const PARALLEL_MIN: usize = 16 * 1024 * 1024;
/// 進捗を知らせる間隔。
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// 元ファイル内の区間とその集計値の列。
type Pieces = Vec<(Range<usize>, TextSummary)>;

/// 集計したピース列（元ファイル内の連続した区間を先頭から順に）。
pub(crate) struct Indexed {
    pub pieces: Pieces,
    /// UTF-8 として正しいか（`check_utf8` の時だけ確かめる。正しくないと分かった時点で集計をやめる）。
    pub valid_utf8: bool,
}

/// `file` の `range` を集計する。`progress(済んだバイト数)` を集計中に何度か呼ぶ（呼び出し元のスレッドで）。
pub(crate) fn index_file(
    file: &File,
    range: Range<usize>,
    check_utf8: bool,
    progress: &mut dyn FnMut(u64),
) -> io::Result<Indexed> {
    let threads = if range.len() < PARALLEL_MIN { 1 } else { thread::available_parallelism().map_or(4, usize::from) };
    let regions = split_regions(file, range, threads)?;
    let done = AtomicU64::new(0);
    let invalid = AtomicBool::new(false);
    let waiting = thread::current();
    let results: Vec<io::Result<Pieces>> = thread::scope(|scope| {
        let handles: Vec<_> = regions
            .into_iter()
            .map(|region| {
                let (done, invalid, waiting) = (&done, &invalid, waiting.clone());
                scope.spawn(move || {
                    let result = index_region(file, region, check_utf8, done, invalid);
                    waiting.unpark(); // 終わったらすぐ知らせる（小さいファイルで待たせない）
                    result
                })
            })
            .collect();
        while !handles.iter().all(|h| h.is_finished()) {
            progress(done.load(Ordering::Relaxed));
            thread::park_timeout(PROGRESS_INTERVAL);
        }
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|_| Err(io::Error::other("indexing thread panicked"))))
            .collect()
    });
    let mut pieces = Vec::new();
    for result in results {
        pieces.extend(result?);
    }
    progress(done.load(Ordering::Relaxed));
    Ok(Indexed { pieces, valid_utf8: !invalid.load(Ordering::Relaxed) })
}

/// 範囲をスレッド数に分ける。境目は文字の先頭（継続バイトでない位置）に合わせる。
fn split_regions(file: &File, range: Range<usize>, threads: usize) -> io::Result<Vec<Range<usize>>> {
    let step = range.len().div_ceil(threads.max(1)).max(1);
    let mut starts = vec![range.start];
    let mut at = range.start + step;
    while at < range.end {
        let start = char_start_at_or_after(file, at, range.end)?;
        if start > *starts.last().unwrap_or(&range.start) && start < range.end {
            starts.push(start);
        }
        at += step;
    }
    let ends = starts.iter().skip(1).copied().chain(std::iter::once(range.end));
    Ok(starts.iter().copied().zip(ends).map(|(s, e)| s..e).collect())
}

/// `at` 以降で最初の文字の先頭（UTF-8 の文字は4バイト以内なので、高々3バイト進める）。
fn char_start_at_or_after(file: &File, at: usize, end: usize) -> io::Result<usize> {
    let mut probe = [0u8; 4];
    let len = probe.len().min(end - at);
    file.read_exact_at(&mut probe[..len], at as u64)?;
    let skip = probe[..len].iter().take_while(|&&b| is_continuation(b)).count();
    Ok(at + skip.min(len))
}

/// 1スレッド分。ピースの切り方は `ed_core::split_into_pieces` と同じ（最大長から文字の先頭まで戻す）。
fn index_region(
    file: &File,
    region: Range<usize>,
    check_utf8: bool,
    done: &AtomicU64,
    invalid: &AtomicBool,
) -> io::Result<Pieces> {
    let mut pieces = Vec::with_capacity(region.len() / MAX_PIECE_LEN + 1);
    let mut buf = vec![0u8; READ_BLOCK.min(region.len())];
    let mut pos = region.start;
    while pos < region.end && !(check_utf8 && invalid.load(Ordering::Relaxed)) {
        let len = buf.len().min(region.end - pos);
        let block = &mut buf[..len];
        file.read_exact_at(block, pos as u64)?;
        let at_end = pos + len == region.end;
        let consumed = cut_pieces(block, pos, at_end, &mut pieces);
        if check_utf8 && !is_valid_utf8_block(&block[..consumed]) {
            invalid.store(true, Ordering::Relaxed);
        }
        done.fetch_add(consumed as u64, Ordering::Relaxed);
        pos += consumed;
    }
    Ok(pieces)
}

/// 読んだ塊をピースに切って集計する。最大長に満たない末尾は（範囲の終わりでなければ）次の塊で読み直す。
/// 戻り値は使ったバイト数。
fn cut_pieces(block: &[u8], offset: usize, at_end: bool, pieces: &mut Pieces) -> usize {
    let mut start = 0;
    while start < block.len() {
        if block.len() - start < MAX_PIECE_LEN && !at_end {
            break;
        }
        let mut end = (start + MAX_PIECE_LEN).min(block.len());
        while end < block.len() && end > start && is_continuation(block[end]) {
            end -= 1;
        }
        if end == start {
            end = (start + MAX_PIECE_LEN).min(block.len()); // 不正な UTF-8 でも前進は保証する
        }
        pieces.push((offset + start..offset + end, TextSummary::of(&block[start..end])));
        start = end;
    }
    start
}

/// 文字の先頭から始まり、文字の先頭の直前で終わる塊が UTF-8 として正しいか。
fn is_valid_utf8_block(block: &[u8]) -> bool {
    simdutf8::basic::from_utf8(block).is_ok()
}

fn is_continuation(byte: u8) -> bool {
    (byte as i8) < -0x40
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_file(name: &str, content: &[u8]) -> File {
        let path = std::env::temp_dir().join(format!("ed-io-index-{name}-{}", std::process::id()));
        let mut file = File::create(&path).unwrap();
        file.write_all(content).unwrap();
        File::open(&path).unwrap()
    }

    #[test]
    fn pieces_cover_the_range_on_char_boundaries_and_match_direct_counting() {
        // 複数スレッドに分かれる大きさで、境目に多バイト文字がかかるようにする。
        let unit = "あいうえお\r\nabc\n😀\r".repeat(9);
        let content = unit.repeat(PARALLEL_MIN / unit.len() + 1000).into_bytes();
        let file = temp_file("cover", &content);
        let range = 3..content.len();
        let mut reported = 0;
        let indexed = index_file(&file, range.clone(), true, &mut |done| reported = done).unwrap();
        assert!(indexed.valid_utf8);
        assert_eq!(reported, range.len() as u64);
        let mut expected_start = range.start;
        let mut total = TextSummary::default();
        for (piece, summary) in &indexed.pieces {
            assert_eq!(piece.start, expected_start, "pieces are contiguous");
            assert!(piece.len() <= MAX_PIECE_LEN);
            assert_eq!(*summary, TextSummary::of(&content[piece.clone()]));
            total = total.combine(*summary);
            expected_start = piece.end;
        }
        assert_eq!(expected_start, range.end);
        assert_eq!(total, TextSummary::of(&content[range]));
    }

    #[test]
    fn invalid_utf8_is_reported() {
        let mut content = "abc".repeat(1000).into_bytes();
        content[1500] = 0xFF;
        let file = temp_file("invalid", &content);
        let indexed = index_file(&file, 0..content.len(), true, &mut |_| {}).unwrap();
        assert!(!indexed.valid_utf8);
        let unchecked = index_file(&file, 0..content.len(), false, &mut |_| {}).unwrap();
        assert!(unchecked.valid_utf8, "not checked");
    }
}
