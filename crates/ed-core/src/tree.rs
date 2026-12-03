//! 永続 B 木（ノードは不変、共有は `Arc`）。葉はピースの列。
//!
//! 編集は「切り出し（slice）」と「連結（concat）」の組み合わせで行い、変更のない部分木は
//! 新旧のルートで共有される（経路コピー）。連結は xi-rope と同じく高さを揃えて併合する。

use std::ops::Range;
use std::sync::Arc;

use crate::piece::Piece;
use crate::summary::TextSummary;

pub const MAX_CHILDREN: usize = 16;
pub const MIN_CHILDREN: usize = MAX_CHILDREN / 2;

#[derive(Debug)]
pub struct Node {
    height: usize,
    summary: TextSummary,
    kind: NodeKind,
}

#[derive(Debug)]
pub enum NodeKind {
    Leaf(Vec<Piece>),
    Internal(Vec<Arc<Node>>),
}

impl Node {
    pub fn empty() -> Arc<Node> {
        leaf(Vec::new())
    }

    pub fn summary(&self) -> TextSummary {
        self.summary
    }

    pub fn len(&self) -> usize {
        self.summary.bytes
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn kind(&self) -> &NodeKind {
        &self.kind
    }

    fn children(&self) -> &[Arc<Node>] {
        match &self.kind {
            NodeKind::Internal(children) => children,
            NodeKind::Leaf(_) => &[],
        }
    }

    fn is_ok_child(&self) -> bool {
        match &self.kind {
            NodeKind::Leaf(pieces) => pieces.len() >= MIN_CHILDREN,
            NodeKind::Internal(children) => children.len() >= MIN_CHILDREN,
        }
    }
}

/// ピース列から平衡した木を作る（ボトムアップ）。
pub fn build(pieces: Vec<Piece>) -> Arc<Node> {
    if pieces.len() <= MAX_CHILDREN {
        return leaf(pieces);
    }
    let mut level: Vec<Arc<Node>> = pieces.chunks(MAX_CHILDREN).map(|c| leaf(c.to_vec())).collect();
    while level.len() > 1 {
        level = level.chunks(MAX_CHILDREN).map(|c| internal(c.to_vec())).collect();
    }
    level.pop().unwrap_or_else(Node::empty)
}

fn leaf(pieces: Vec<Piece>) -> Arc<Node> {
    let summary = pieces.iter().fold(TextSummary::default(), |acc, p| acc.combine(p.summary()));
    Arc::new(Node { height: 0, summary, kind: NodeKind::Leaf(pieces) })
}

fn internal(children: Vec<Arc<Node>>) -> Arc<Node> {
    debug_assert!(!children.is_empty());
    debug_assert!(children.iter().all(|c| c.height == children[0].height));
    let height = children[0].height + 1;
    let summary = children.iter().fold(TextSummary::default(), |acc, c| acc.combine(c.summary));
    Arc::new(Node { height, summary, kind: NodeKind::Internal(children) })
}

/// 2つの木を連結する。
pub fn concat(a: Arc<Node>, b: Arc<Node>) -> Arc<Node> {
    if a.len() == 0 {
        return b;
    }
    if b.len() == 0 {
        return a;
    }
    let (h1, h2) = (a.height, b.height);
    match h1.cmp(&h2) {
        std::cmp::Ordering::Less => {
            let children = b.children();
            if h1 + 1 == h2 && a.is_ok_child() {
                return merge_nodes(&[a], children);
            }
            let joined = concat(a, Arc::clone(&children[0]));
            if joined.height + 1 == h2 {
                merge_nodes(&[joined], &children[1..])
            } else {
                merge_nodes(joined.children(), &children[1..])
            }
        }
        std::cmp::Ordering::Equal => {
            if a.is_ok_child() && b.is_ok_child() {
                return internal(vec![a, b]);
            }
            if h1 == 0 {
                return merge_leaves(&a, &b);
            }
            merge_nodes(a.children(), b.children())
        }
        std::cmp::Ordering::Greater => {
            let children = a.children();
            let last = children.len() - 1;
            if h2 + 1 == h1 && b.is_ok_child() {
                return merge_nodes(children, &[b]);
            }
            let joined = concat(Arc::clone(&children[last]), b);
            if joined.height + 1 == h1 {
                merge_nodes(&children[..last], &[joined])
            } else {
                merge_nodes(&children[..last], joined.children())
            }
        }
    }
}

fn merge_nodes(left: &[Arc<Node>], right: &[Arc<Node>]) -> Arc<Node> {
    let all: Vec<Arc<Node>> = left.iter().chain(right).cloned().collect();
    if all.len() <= MAX_CHILDREN {
        return internal(all);
    }
    let (l, r) = all.split_at(all.len() / 2);
    internal(vec![internal(l.to_vec()), internal(r.to_vec())])
}

fn merge_leaves(a: &Node, b: &Node) -> Arc<Node> {
    let (NodeKind::Leaf(left), NodeKind::Leaf(right)) = (&a.kind, &b.kind) else {
        unreachable!("merge_leaves called with internal nodes");
    };
    let mut pieces = Vec::with_capacity(left.len() + right.len());
    pieces.extend_from_slice(left);
    for piece in right {
        push_coalescing(&mut pieces, piece.clone());
    }
    if pieces.len() <= MAX_CHILDREN {
        return leaf(pieces);
    }
    let right_half = pieces.split_off(pieces.len() / 2);
    internal(vec![leaf(pieces), leaf(right_half)])
}

/// 直前のピースと連続していれば1つにまとめて積む（連続入力でピースが増えないように）。
fn push_coalescing(pieces: &mut Vec<Piece>, piece: Piece) {
    if let Some(merged) = pieces.last().and_then(|last| last.merged_with(&piece)) {
        *pieces.last_mut().expect("checked by and_then") = merged;
    } else {
        pieces.push(piece);
    }
}

/// `range` の部分を切り出した木を返す。範囲は `node.len()` 以内であること。
pub fn slice(node: &Arc<Node>, range: Range<usize>) -> Arc<Node> {
    if range.start == 0 && range.end == node.len() {
        return Arc::clone(node);
    }
    if range.is_empty() {
        return Node::empty();
    }
    match &node.kind {
        NodeKind::Leaf(pieces) => {
            let mut out = Vec::new();
            let mut offset = 0;
            for piece in pieces {
                let piece_range = offset..offset + piece.len();
                offset = piece_range.end;
                let start = range.start.max(piece_range.start);
                let end = range.end.min(piece_range.end);
                if start < end {
                    out.push(piece.slice(start - piece_range.start..end - piece_range.start));
                }
            }
            leaf(out)
        }
        NodeKind::Internal(children) => {
            let mut result = Node::empty();
            let mut offset = 0;
            for child in children {
                let child_range = offset..offset + child.len();
                offset = child_range.end;
                let start = range.start.max(child_range.start);
                let end = range.end.min(child_range.end);
                if start < end {
                    let part = slice(child, start - child_range.start..end - child_range.start);
                    result = concat(result, part);
                }
                if offset >= range.end {
                    break;
                }
            }
            result
        }
    }
}

/// 葉のピースを順に訪問する。`range` と重なる部分だけを `visit(ピース内のバイト列)` に渡す。
pub fn for_each_chunk<'a>(node: &'a Node, range: Range<usize>, visit: &mut impl FnMut(&'a [u8])) {
    let mut offset = 0;
    match &node.kind {
        NodeKind::Leaf(pieces) => {
            for piece in pieces {
                let piece_range = offset..offset + piece.len();
                offset = piece_range.end;
                let start = range.start.max(piece_range.start);
                let end = range.end.min(piece_range.end);
                if start < end {
                    visit(&piece.bytes()[start - piece_range.start..end - piece_range.start]);
                }
                if offset >= range.end {
                    return;
                }
            }
        }
        NodeKind::Internal(children) => {
            for child in children {
                let child_range = offset..offset + child.len();
                offset = child_range.end;
                if range.start < child_range.end && child_range.start < range.end {
                    let start = range.start.saturating_sub(child_range.start);
                    let end = (range.end - child_range.start).min(child.len());
                    for_each_chunk(child, start..end, visit);
                }
                if offset >= range.end {
                    return;
                }
            }
        }
    }
}

/// 葉のピースを先頭から順に訪問する。
/// `range` にかかるピースを順に、ピース内の相対区間と一緒に渡す。
pub fn for_each_piece_in(node: &Node, range: Range<usize>, visit: &mut impl FnMut(&Piece, Range<usize>)) {
    let mut offset = 0;
    match &node.kind {
        NodeKind::Leaf(pieces) => {
            for piece in pieces {
                let piece_range = offset..offset + piece.len();
                offset = piece_range.end;
                let start = range.start.max(piece_range.start);
                let end = range.end.min(piece_range.end);
                if start < end {
                    visit(piece, start - piece_range.start..end - piece_range.start);
                }
                if offset >= range.end {
                    return;
                }
            }
        }
        NodeKind::Internal(children) => {
            for child in children {
                let child_range = offset..offset + child.len();
                offset = child_range.end;
                if child_range.end > range.start && child_range.start < range.end {
                    let start = range.start.max(child_range.start) - child_range.start;
                    let end = range.end.min(child_range.end) - child_range.start;
                    for_each_piece_in(child, start..end, visit);
                }
                if offset >= range.end {
                    return;
                }
            }
        }
    }
}

pub fn for_each_piece(node: &Node, visit: &mut impl FnMut(&Piece)) {
    match &node.kind {
        NodeKind::Leaf(pieces) => pieces.iter().for_each(&mut *visit),
        NodeKind::Internal(children) => children.iter().for_each(|c| for_each_piece(c, visit)),
    }
}
