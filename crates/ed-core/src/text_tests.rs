use super::*;
use crate::MAX_PIECE_LEN;
use proptest::prelude::*;
use std::ops::Range;

fn text(s: &str) -> (Text, AddBuffer) {
    let mut add = AddBuffer::new();
    (Text::from_str(s, &mut add), add)
}

fn content(t: &Text) -> String {
    t.slice_to_string(0..t.len())
}

/// 参照実装: 文字列上で行頭オフセットを求める。
fn reference_line_starts(s: &str) -> Vec<usize> {
    let bytes = s.as_bytes();
    let mut starts = vec![0];
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => {
                starts.push(i + 2);
                i += 2;
                continue;
            }
            b'\r' | b'\n' => starts.push(i + 1),
            _ => {}
        }
        i += 1;
    }
    starts
}

#[test]
fn replace_returns_new_text_and_keeps_old_snapshot() {
    let (t, mut add) = text("hello world");
    let edited = t.replace(6..11, "Rust", &mut add);
    assert_eq!(content(&edited), "hello Rust");
    assert_eq!(content(&t), "hello world");
}

#[test]
fn lines_handle_lf_crlf_and_cr() {
    let (t, _) = text("a\r\nb\nc\rd");
    assert_eq!(t.line_count(), 4);
    assert_eq!(t.line_text(0), "a");
    assert_eq!(t.line_text(1), "b");
    assert_eq!(t.line_text(2), "c");
    assert_eq!(t.line_text(3), "d");
    assert_eq!(t.line_start(1), 3);
    assert_eq!(t.line_of_offset(2), 0, "between CR and LF belongs to the first line");
    assert_eq!(t.line_of_offset(3), 1);
}

#[test]
fn crlf_split_by_an_edit_is_still_one_break() {
    let (t, mut add) = text("a\rb");
    let t = t.replace(2..3, "\nb", &mut add); // "a\r" + "\nb" が別ピース
    assert_eq!(content(&t), "a\r\nb");
    assert_eq!(t.line_count(), 2);
    assert_eq!(t.line_start(1), 3);
    assert_eq!(t.line_range(0), 0..1);
}

#[test]
fn converts_utf16_offsets() {
    let (t, _) = text("aあ😀b");
    assert_eq!(t.utf16_len(), 5);
    assert_eq!(t.offset_to_utf16(4), 2);
    assert_eq!(t.utf16_to_offset(2), 4);
    assert_eq!(t.utf16_to_offset(3), 4, "inside surrogate pair snaps to char start");
    assert_eq!(t.utf16_to_offset(99), t.len());
}

#[test]
fn char_navigation_treats_crlf_and_multibyte_as_units() {
    let (t, _) = text("a\r\nあ");
    assert_eq!(t.next_char_offset(1), 3);
    assert_eq!(t.prev_char_offset(3), 1);
    assert_eq!(t.next_char_offset(3), 6);
    assert_eq!(t.prev_char_offset(6), 3);
    assert_eq!(t.clamp_offset(2), 1);
    assert_eq!(t.clamp_offset(4), 3);
}

#[test]
fn from_source_splits_large_input_and_reads_back() {
    let s = "行\n".repeat(50_000);
    let t = Text::from_source(Arc::new(s.clone().into_bytes()), 0..s.len());
    assert_eq!(content(&t), s);
    assert_eq!(t.line_count(), 50_001);
    assert_eq!(t.line_start(40_000), 40_000 * 4);
}

#[test]
fn typing_many_characters_keeps_tree_shallow() {
    let (mut t, mut add) = text("");
    for i in 0..20_000 {
        t = t.insert(t.len() / 2, if i % 7 == 0 { "\n" } else { "x" }, &mut add);
    }
    assert_eq!(t.len(), 20_000);
    assert!(t.depth() <= 8, "depth {}", t.depth());
}

#[test]
fn piece_refs_round_trip_through_original_and_add_file() {
    let original = "hello world\nline two";
    let mut t = Text::from_source(Arc::new(original.as_bytes().to_vec()), 0..original.len());
    let mut add = AddBuffer::new();
    t = t.insert(5, ", dear", &mut add).delete(0..1).insert(t.len() - 2, "ずっと", &mut add);
    let add_file: Vec<u8> = add.take_unflushed().iter().flat_map(|c| c.to_vec()).collect();
    let refs = t.piece_refs();
    let source: Arc<dyn ByteSource> = Arc::new(original.as_bytes().to_vec());
    let rebuilt = Text::from_piece_refs(&refs, Some(source), Arc::from(add_file.clone())).unwrap();
    assert_eq!(content(&rebuilt), content(&t));
    let truncated: Arc<[u8]> = Arc::from(&add_file[..2]);
    assert!(Text::from_piece_refs(&refs, None, truncated).is_none());
}

#[test]
fn piece_refs_merge_contiguous_pieces_so_checkpoints_stay_small() {
    let original = "abc\nあいう\n".repeat(MAX_PIECE_LEN / 4); // 複数ピース
    let source: Arc<dyn ByteSource> = Arc::new(original.clone().into_bytes());
    let t = Text::from_source(Arc::clone(&source), 0..original.len());
    assert_eq!(t.piece_refs(), [PieceRef { origin: PieceOrigin::Original, start: 0, len: original.len() as u64 }]);
    let mut add = AddBuffer::new();
    let edited = t.insert(100, "x", &mut add).insert(101, "y", &mut add);
    let refs = edited.piece_refs();
    assert_eq!(refs.len(), 3, "original, the two typed characters as one, original: {refs:?}");
    let add_file: Vec<u8> = add.take_unflushed().iter().flat_map(|c| c.to_vec()).collect();
    let rebuilt = Text::from_piece_refs(&refs, Some(source), Arc::from(add_file)).unwrap();
    assert_eq!(content(&rebuilt), content(&edited));
}

#[test]
fn piece_refs_rebuild_from_an_indexed_original_without_rescanning() {
    let original = "一行目\r\n二行目\nthree\rfour".repeat(MAX_PIECE_LEN / 8);
    let source: Arc<dyn ByteSource> = Arc::new(original.clone().into_bytes());
    let saved = Text::from_source(Arc::clone(&source), 0..original.len());
    let mut add = AddBuffer::new();
    let unit = "一行目\r\n二行目\nthree\rfour".len();
    let deleted = saved.insert(3, "挿入", &mut add).delete(unit * 2000 + 3..unit * 4000 + 12);
    let edited = deleted.insert(deleted.len() - 4, "\r\n末尾", &mut add);
    let add_file: Arc<[u8]> = add.take_unflushed().iter().flat_map(|c| c.to_vec()).collect::<Vec<u8>>().into();
    let refs = edited.piece_refs();
    let rebuilt = Text::from_piece_refs_indexed(&refs, &saved, Arc::clone(&add_file)).unwrap();
    assert_eq!(content(&rebuilt), content(&edited));
    assert_eq!(rebuilt.summary(), edited.summary());
    assert_eq!(rebuilt.line_start(1000), edited.line_start(1000));
    let outside = [PieceRef { origin: PieceOrigin::Original, start: 0, len: original.len() as u64 + 1 }];
    assert!(Text::from_piece_refs_indexed(&outside, &saved, add_file).is_none());
}

#[test]
fn replace_ranges_splices_a_worker_segment_in_one_pass() {
    let original = "foo bar foo\r\nあfoo".repeat(MAX_PIECE_LEN / 8);
    let source: Arc<dyn ByteSource> = Arc::new(original.clone().into_bytes());
    let t = Text::from_source(source, 0..original.len());
    let ranges: Vec<Range<usize>> = original.match_indices("foo").map(|(i, m)| i..i + m.len()).collect();
    let segment: Arc<[u8]> = Arc::from("置換".repeat(ranges.len()).into_bytes());
    let base = 7;
    let replacements: Vec<(Range<usize>, Range<usize>)> =
        ranges.iter().enumerate().map(|(i, r)| (r.clone(), i * 6..i * 6 + 6)).collect();
    let replaced = t.replace_ranges(&replacements, Arc::clone(&segment), base);
    assert_eq!(content(&replaced), original.replace("foo", "置換"));
    assert_eq!(replaced.summary(), Text::from_str(&content(&replaced), &mut AddBuffer::new()).summary());
    assert_eq!(content(&t), original, "the original snapshot is unchanged");
    let refs = replaced.piece_refs();
    assert!(refs.iter().any(|r| r.origin == PieceOrigin::Added && r.start >= base), "segment pieces sit at base");
}

#[derive(Clone, Debug)]
enum Op {
    Insert(usize, String),
    Delete(usize, usize),
}

fn op_strategy() -> impl Strategy<Value = Op> {
    let text = proptest::string::string_regex("[a-cあ😀\r\n]{0,12}").unwrap();
    prop_oneof![
        (any::<usize>(), text).prop_map(|(at, s)| Op::Insert(at, s)),
        (any::<usize>(), 0usize..20).prop_map(|(at, len)| Op::Delete(at, len)),
    ]
}

/// `s` 上の任意の整数を文字境界へ丸める。
fn char_boundary(s: &str, raw: usize) -> usize {
    let mut at = raw % (s.len() + 1);
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

#[test]
fn text_from_indexed_pieces_matches_text_from_source() {
    let content = "一行目\r\n二行目\nthree\rfour".repeat(50).into_bytes();
    let len = content.len();
    let source: Arc<dyn ByteSource> = Arc::new(content.clone());
    let cuts = [0, 7, 100, 333, len];
    let pieces = cuts.windows(2).map(|w| (w[0]..w[1], TextSummary::of(&content[w[0]..w[1]]))).collect();
    let indexed = Text::from_indexed(Arc::clone(&source), pieces);
    let plain = Text::from_source(source, 0..len);
    assert_eq!(content_of(&indexed), content_of(&plain));
    assert_eq!(indexed.summary(), plain.summary());
    assert_eq!(indexed.line_start(57), plain.line_start(57));
}

/// 元ファイルの読み出しを数える ByteSource（`read_range` を通ったかを確かめる）。
struct CountingSource {
    bytes: Vec<u8>,
    reads: std::sync::Mutex<Vec<Range<usize>>>,
}

impl ByteSource for CountingSource {
    fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    fn read_range(&self, range: Range<usize>, visit: &mut dyn FnMut(&[u8])) {
        self.reads.lock().unwrap().push(range.clone());
        visit(&self.bytes[range]);
    }
}

#[test]
fn read_chunks_reads_original_pieces_through_the_source_in_coalesced_ranges() {
    let content = "abc\nあいう\n".repeat(30_000).into_bytes(); // 数百 KB（複数ピース）
    let len = content.len();
    let source = Arc::new(CountingSource { bytes: content.clone(), reads: Default::default() });
    let mut add = AddBuffer::new();
    let text = Text::from_source(source.clone(), 0..len).insert(10, "挿入", &mut add).delete(20..24);
    // ピースを作る時の集計の読み込みは数えない（ここで見るのは read_chunks の読み方）。
    source.reads.lock().unwrap().clear();
    let mut streamed = Vec::new();
    text.read_chunks(0..text.len(), &mut |chunk| streamed.extend_from_slice(chunk));
    assert_eq!(String::from_utf8(streamed).unwrap(), content_of(&text));
    let reads = std::mem::take(&mut *source.reads.lock().unwrap());
    // 挿入の前・挿入と削除の間・削除の後の3区間。削除の後は複数のピースだが1回で読む。
    assert_eq!(reads, [0..10, 10..14, 18..len]);
    let mut partial = Vec::new();
    text.read_chunks(4..13, &mut |chunk| partial.extend_from_slice(chunk));
    assert_eq!(String::from_utf8(partial).unwrap(), text.slice_to_string(4..13));
}

fn content_of(text: &Text) -> String {
    text.slice_to_string(0..text.len())
}

proptest! {
    // 試行回数は環境変数 PROPTEST_CASES で増やせる（既定 256）。

    /// ランダムな編集列を String と突き合わせ、内容・行・UTF-16 の全ての問い合わせが一致すること。
    #[test]
    fn random_edits_match_string_model(initial in "[a-cあ\r\n]{0,40}", ops in proptest::collection::vec(op_strategy(), 0..60)) {
        let (mut t, mut add) = text(&initial);
        let mut model = initial.clone();
        let mut snapshots = vec![(t.clone(), model.clone())];
        for op in ops {
            match op {
                Op::Insert(at, s) => {
                    let at = char_boundary(&model, at);
                    t = t.insert(at, &s, &mut add);
                    model.insert_str(at, &s);
                }
                Op::Delete(at, len) => {
                    let start = char_boundary(&model, at);
                    let end = char_boundary(&model, start + len.min(model.len() - start));
                    t = t.delete(start..end.max(start));
                    model.replace_range(start..end.max(start), "");
                }
            }
            snapshots.push((t.clone(), model.clone()));
        }
        prop_assert_eq!(content(&t), model.clone());
        prop_assert_eq!(t.len(), model.len());
        prop_assert_eq!(t.utf16_len(), model.encode_utf16().count());

        let starts = reference_line_starts(&model);
        prop_assert_eq!(t.line_count(), starts.len());
        for (line, &start) in starts.iter().enumerate() {
            prop_assert_eq!(t.line_start(line), start);
        }
        for (i, _) in model.char_indices().chain(std::iter::once((model.len(), ' '))) {
            let expected_line = starts.iter().rposition(|&s| s <= i).unwrap();
            let inside_crlf = i > 0 && model.as_bytes()[i - 1] == b'\r' && model.as_bytes().get(i) == Some(&b'\n');
            if !inside_crlf {
                prop_assert_eq!(t.line_of_offset(i), expected_line);
            }
            let u = model[..i].encode_utf16().count();
            prop_assert_eq!(t.offset_to_utf16(i), u);
            if !inside_crlf {
                let before = model[..i].replace("\r\n", "\n");
                prop_assert_eq!(t.char_count(0..i), before.chars().count());
                let wide = before.chars().filter(|c| c.len_utf8() >= 3).count();
                prop_assert_eq!(t.char_counts(0..i), (before.chars().count(), wide));
            }
            prop_assert_eq!(t.utf16_to_offset(u), i);
        }
        // ピース列と追記ファイルから組み直すと同じ内容になる（セッション復元）。
        let add_file: Vec<u8> = add.take_unflushed().iter().flat_map(|c| c.to_vec()).collect();
        let rebuilt = Text::from_piece_refs(&t.piece_refs(), None, Arc::from(add_file));
        prop_assert_eq!(rebuilt.map(|r| content(&r)), Some(model.clone()));
        // 過去のスナップショットは編集の影響を受けない（永続性）。
        for (snapshot, expected) in snapshots {
            prop_assert_eq!(content(&snapshot), expected);
        }
    }
}
