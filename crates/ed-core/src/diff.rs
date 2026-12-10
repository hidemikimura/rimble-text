//! 2つのテキストの変わった範囲（先頭と末尾の共通部分を除いた残り）。
//!
//! 構文の差分の再解析に使う（どの経路の編集でも、編集前後のスナップショットだけから求められる）。
//! 同じソースの同じ区間を指すピースはバイトを比べずに飛ばすので、編集が少なければ O(ピース数 + 変わったバイト数)。
//! ソースが違う区間（再読み込みなど）はバイトを比べる。

use std::ops::Range;
use std::sync::Arc;

use crate::piece::{Piece, Source};
use crate::text::Text;
use crate::tree;

/// 変わった範囲。`start..old_end`（変更前）が `start..new_end`（変更後）になった。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextChange {
    pub start: usize,
    pub old_end: usize,
    pub new_end: usize,
}

impl TextChange {
    /// 変わった範囲（変更後の位置）。
    pub fn new_range(&self) -> Range<usize> {
        self.start..self.new_end
    }

    /// 変更前の位置 `offset` を変更後の位置へずらす。変わった範囲の中は変更後の範囲の端へ寄せる。
    pub fn map_offset(&self, offset: usize) -> usize {
        if offset <= self.start {
            offset
        } else if offset >= self.old_end {
            offset - self.old_end + self.new_end
        } else {
            offset.min(self.new_end)
        }
    }
}

/// バイトを比べる量が上限を超えた（ソースの違う長い区間がある。再読み込みなど）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompareLimitExceeded;

/// `old` から `new` への変わった範囲。同じ内容なら `None`。バイトを比べる量が `compare_limit` を超えたら諦める
/// （メインスレッドで使う時に O(n) にしないため）。
pub fn changed_range(old: &Text, new: &Text, compare_limit: usize) -> Result<Option<TextChange>, CompareLimitExceeded> {
    let a = segments(old);
    let b = segments(new);
    let mut budget = compare_limit;
    let prefix = common_len(a.iter(), b.iter(), Direction::Forward, usize::MAX, &mut budget)?;
    if prefix == old.len() && prefix == new.len() {
        return Ok(None);
    }
    let limit = old.len().min(new.len()) - prefix;
    let suffix = common_len(a.iter().rev(), b.iter().rev(), Direction::Backward, limit, &mut budget)?;
    Ok(Some(TextChange { start: prefix, old_end: old.len() - suffix, new_end: new.len() - suffix }))
}

struct Segment {
    source: Source,
    range: Range<usize>,
}

impl Segment {
    fn bytes(&self) -> &[u8] {
        &self.source.bytes()[self.range.clone()]
    }
}

fn segments(text: &Text) -> Vec<Segment> {
    let mut out = Vec::new();
    tree::for_each_piece(text.root(), &mut |piece: &Piece| {
        out.push(Segment { source: piece.source().clone(), range: piece.range() });
    });
    out
}

#[derive(Clone, Copy)]
enum Direction {
    Forward,
    Backward,
}

/// 2つの区間列の先頭（`Backward` なら末尾）から一致するバイト数。`limit` で打ち切る。
fn common_len<'a>(
    mut a: impl Iterator<Item = &'a Segment>,
    mut b: impl Iterator<Item = &'a Segment>,
    dir: Direction,
    limit: usize,
    budget: &mut usize,
) -> Result<usize, CompareLimitExceeded> {
    let (mut sa, mut sb) = (a.next(), b.next());
    // 各区間で使い終わったバイト数（`Backward` では末尾から数える）。
    let (mut used_a, mut used_b) = (0usize, 0usize);
    let mut total = 0usize;
    while let (Some(x), Some(y)) = (sa, sb) {
        if total >= limit {
            return Ok(limit);
        }
        let (rem_a, rem_b) = (x.range.len() - used_a, y.range.len() - used_b);
        let n = rem_a.min(rem_b).min(limit - total);
        let (pa, pb) = match dir {
            Direction::Forward => (x.range.start + used_a, y.range.start + used_b),
            Direction::Backward => (x.range.end - used_a - n, y.range.end - used_b - n),
        };
        if !(same_source(&x.source, &y.source) && pa == pb) {
            *budget = budget.checked_sub(n).ok_or(CompareLimitExceeded)?;
            let (ba, bb) = match dir {
                Direction::Forward => (&x.bytes()[used_a..used_a + n], &y.bytes()[used_b..used_b + n]),
                Direction::Backward => {
                    let (ea, eb) = (x.range.len() - used_a, y.range.len() - used_b);
                    (&x.bytes()[ea - n..ea], &y.bytes()[eb - n..eb])
                }
            };
            let equal = match dir {
                Direction::Forward => ba.iter().zip(bb).take_while(|(p, q)| p == q).count(),
                Direction::Backward => ba.iter().rev().zip(bb.iter().rev()).take_while(|(p, q)| p == q).count(),
            };
            if equal < n {
                return Ok(total + equal);
            }
        }
        total += n;
        used_a += n;
        used_b += n;
        if used_a == x.range.len() {
            sa = a.next();
            used_a = 0;
        }
        if used_b == y.range.len() {
            sb = b.next();
            used_b = 0;
        }
    }
    Ok(total.min(limit))
}

/// 同じ位置なら同じバイトだと言えるソースか（元ファイルは同じ写像、追記は同じセグメント）。
fn same_source(a: &Source, b: &Source) -> bool {
    match (a, b) {
        (Source::Original(x), Source::Original(y)) => Arc::ptr_eq(x, y),
        (Source::Added { segment: x, .. }, Source::Added { segment: y, .. }) => Arc::ptr_eq(x, y),
        _ => false,
    }
}

#[cfg(test)]
#[path = "diff_tests.rs"]
mod tests;
