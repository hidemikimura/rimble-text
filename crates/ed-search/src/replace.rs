//! すべて置換。ワーカーで新しいテキストを組み立て、メインスレッドは `Buffer::replace_all` で差し替えるだけ。

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use ed_core::Text;

use crate::Matcher;
use crate::scan::{self, Hit, WINDOW};

/// 置換後のテキスト。`text` の挿入部分は追記バッファの通し位置 `base` に置いた `segment` を指す。
#[derive(Clone, Debug)]
pub struct Replaced {
    pub text: Text,
    pub segment: Arc<[u8]>,
    pub count: usize,
}

/// `range` の中の一致をすべて `replacement` に置き換えたテキストを作る。`base` は `Buffer::next_add_offset()`。
/// 一致がなければ `count` が 0 で `text` は元のまま。`cancel` が立ったら `None`。
pub fn replace_all(
    text: &Text,
    range: Range<usize>,
    matcher: &Matcher,
    replacement: &str,
    base: u64,
    cancel: &AtomicBool,
) -> Option<Replaced> {
    let expand = matcher.expand && replacement.contains('$');
    let mut segment = Vec::new();
    let mut ranges = Vec::new();
    let completed = scan::scan(text, range, &matcher.regex, WINDOW, cancel, &mut |hit| {
        let from = segment.len();
        if expand {
            expand_hit(matcher, hit, replacement, &mut segment);
        } else {
            segment.extend_from_slice(replacement.as_bytes());
        }
        ranges.push((hit.range.clone(), from..segment.len()));
        true
    });
    if !completed {
        return None;
    }
    let count = ranges.len();
    let segment: Arc<[u8]> = segment.into();
    let text = if count == 0 { text.clone() } else { text.replace_ranges(&ranges, Arc::clone(&segment), base) };
    Some(Replaced { text, segment, count })
}

fn expand_hit(matcher: &Matcher, hit: &Hit, replacement: &str, out: &mut Vec<u8>) {
    match matcher.regex.captures_at(hit.haystack, hit.start) {
        Some(caps) => caps.expand(replacement.as_bytes(), out),
        None => out.extend_from_slice(replacement.as_bytes()),
    }
}
