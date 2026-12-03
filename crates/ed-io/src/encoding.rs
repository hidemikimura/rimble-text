//! 文字コードの判定と、UTF-8 への変換（読込）・UTF-8 からの変換（保存）。DESIGN.md 7章。
//!
//! 内部は常に UTF-8。UTF-8 以外のファイルは開く時にセッションの `clones/<id>` へ UTF-8 で書き出し、
//! それを mmap する（未保存復元はクローンと同じ仕組みで扱える）。

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::ops::Range;
use std::os::unix::fs::FileExt;
use std::path::Path;

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use ed_core::Text;
use encoding_rs::{
    BIG5, CoderResult, EUC_JP, EUC_KR, EncoderResult, GB18030, GBK, ISO_2022_JP, SHIFT_JIS, UTF_16BE, UTF_16LE,
    WINDOWS_1251, WINDOWS_1252,
};
pub use encoding_rs::{Encoding, UTF_8};

/// 判定に使う先頭の長さ。chardetng はこれで十分な精度が出る（全体を読むと大容量ファイルで遅い）。
pub(crate) const DETECT_PREFIX: usize = 1024 * 1024;
const CONVERT_BUFFER: usize = 1024 * 1024;
/// 「置換して保存」で、表現できない文字の代わりに書く文字。
const REPLACEMENT: &str = "?";

/// メニューに並べる文字コード。`bom` は保存時の BOM（`None` は UTF-16: 今のタブが同じ文字コードならそれに従い、違えば付ける）。
#[derive(Clone, Copy, Debug)]
pub struct EncodingChoice {
    pub label: &'static str,
    pub encoding: &'static Encoding,
    pub bom: Option<bool>,
}

pub fn encoding_choices() -> [EncodingChoice; 13] {
    let choice = |label, encoding, bom| EncodingChoice { label, encoding, bom };
    [
        choice("UTF-8", UTF_8, Some(false)),
        choice("UTF-8（BOM 付き）", UTF_8, Some(true)),
        choice("UTF-16LE", UTF_16LE, None),
        choice("UTF-16BE", UTF_16BE, None),
        choice("Shift_JIS", SHIFT_JIS, Some(false)),
        choice("EUC-JP", EUC_JP, Some(false)),
        choice("ISO-2022-JP", ISO_2022_JP, Some(false)),
        choice("GBK", GBK, Some(false)),
        choice("GB18030", GB18030, Some(false)),
        choice("Big5", BIG5, Some(false)),
        choice("EUC-KR", EUC_KR, Some(false)),
        choice("Windows-1252（西欧）", WINDOWS_1252, Some(false)),
        choice("Windows-1251（キリル）", WINDOWS_1251, Some(false)),
    ]
}

/// session.json に書いた名前（`Encoding::name`）から引く。
pub fn encoding_for_name(name: &str) -> Option<&'static Encoding> {
    Encoding::for_label(name.as_bytes())
}

pub(crate) fn is_utf8(encoding: &'static Encoding) -> bool {
    encoding == UTF_8
}

/// 判定結果。`bom_len` は先頭の BOM の長さ。`check_utf8` なら UTF-8 として読めそうなので、
/// 全体を集計する時に UTF-8 として正しいかを確かめる（正しくなければ `fallback_for_broken_utf8` で読み直す）。
pub(crate) struct Detected {
    pub encoding: &'static Encoding,
    pub bom_len: usize,
    pub check_utf8: bool,
}

/// BOM → 先頭が UTF-8 として妥当か → chardetng の推定、の順に判定する。`forced` があればそれを使う（BOM だけ確かめる）。
/// `prefix` はファイルの先頭（最大 `DETECT_PREFIX`）、`whole` は `prefix` がファイル全体か。全体は読まない。
pub(crate) fn detect(prefix: &[u8], whole: bool, forced: Option<&'static Encoding>) -> Detected {
    let bom = Encoding::for_bom(prefix);
    if let Some(encoding) = forced {
        let bom_len = bom.filter(|(e, _)| *e == encoding).map_or(0, |(_, len)| len);
        return Detected { encoding, bom_len, check_utf8: is_utf8(encoding) };
    }
    if let Some((encoding, bom_len)) = bom {
        return Detected { encoding, bom_len, check_utf8: is_utf8(encoding) };
    }
    if prefix_is_utf8(prefix, whole) {
        // ISO-2022-JP は7ビットなので UTF-8 としても妥当になる。ESC を含む ASCII だけの時は推定に回す。
        let maybe_jis = prefix.contains(&ESC) && prefix.is_ascii();
        if maybe_jis && guess(prefix, whole) == ISO_2022_JP {
            return Detected { encoding: ISO_2022_JP, bom_len: 0, check_utf8: false };
        }
        return Detected { encoding: UTF_8, bom_len: 0, check_utf8: true };
    }
    Detected { encoding: fallback_for_broken_utf8(prefix, whole), bom_len: 0, check_utf8: false }
}

/// UTF-8 として正しくないと分かった時の文字コード。少し壊れているだけの UTF-8 は、不正な箇所を
/// U+FFFD にして UTF-8 として読む（損失ありになる）。そうでなければ chardetng で推定する。
pub(crate) fn fallback_for_broken_utf8(prefix: &[u8], whole: bool) -> &'static Encoding {
    if mostly_utf8(prefix, whole) { UTF_8 } else { guess(prefix, whole) }
}

/// 先頭が UTF-8 として正しいか（`whole` でなければ、末尾で切れた文字は不正としない）。
fn prefix_is_utf8(prefix: &[u8], whole: bool) -> bool {
    match simdutf8::compat::from_utf8(prefix) {
        Ok(_) => true,
        Err(error) => !whole && error.error_len().is_none(),
    }
}

/// UTF-8 として正しい多バイト文字が、不正なバイト列より多いか。従来の文字コードの文は
/// 多バイト文字として正しい並びになることがまれなので、これで取り違えることはほぼない。
/// `whole` でなければ、末尾で切れた文字は不正に数えない。
fn mostly_utf8(prefix: &[u8], whole: bool) -> bool {
    let chunks: Vec<_> = prefix.utf8_chunks().collect();
    let multibyte: usize = chunks.iter().map(|c| c.valid().chars().filter(|ch| !ch.is_ascii()).count()).sum();
    let truncated = !whole && chunks.last().is_some_and(|c| !c.invalid().is_empty());
    let invalid = chunks.iter().filter(|c| !c.invalid().is_empty()).count() - usize::from(truncated);
    multibyte > invalid
}

const ESC: u8 = 0x1B;

/// chardetng で推定する。UTF-8 でないことは確かめてあるので、候補から外す。
fn guess(prefix: &[u8], whole: bool) -> &'static Encoding {
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Allow);
    detector.feed(prefix, whole);
    detector.guess(None, Utf8Detection::Deny)
}

/// `file` の `range` を `encoding` から UTF-8 に変換して `dst` へ書く（一時ファイル→rename）。
/// `pread` で少しずつ読む（mmap を読まない。index.rs の冒頭を参照）。`progress(済んだバイト数)` を時々呼ぶ。
/// 戻り値は不正なバイト列を U+FFFD に置き換えたか。ワーカースレッドから呼ぶこと（O(n)）。
pub(crate) fn decode_to_file(
    file: &File,
    range: Range<usize>,
    encoding: &'static Encoding,
    dst: &Path,
    progress: &mut dyn FnMut(u64),
) -> io::Result<bool> {
    let temp = dst.with_extension("converting");
    let result =
        write_decoded(file, range, encoding, &temp, progress).and_then(|lossy| fs::rename(&temp, dst).map(|()| lossy));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn write_decoded(
    file: &File,
    range: Range<usize>,
    encoding: &'static Encoding,
    temp: &Path,
    progress: &mut dyn FnMut(u64),
) -> io::Result<bool> {
    let mut writer = BufWriter::with_capacity(CONVERT_BUFFER, File::create(temp)?);
    let mut decoder = encoding.new_decoder_without_bom_handling();
    let mut input = vec![0u8; CONVERT_BUFFER];
    let mut out = vec![0u8; CONVERT_BUFFER];
    let mut lossy = false;
    let mut pos = range.start;
    loop {
        let len = input.len().min(range.end - pos);
        file.read_exact_at(&mut input[..len], pos as u64)?;
        pos += len;
        let last = pos == range.end;
        let mut rest = &input[..len];
        loop {
            let (result, read, written, had_errors) = decoder.decode_to_utf8(rest, &mut out, last);
            lossy |= had_errors;
            writer.write_all(&out[..written])?;
            rest = &rest[read..];
            if result == CoderResult::InputEmpty {
                break;
            }
        }
        progress((pos - range.start) as u64);
        if last {
            break;
        }
    }
    let file = writer.into_inner().map_err(io::IntoInnerError::into_error)?;
    file.sync_data()?;
    Ok(lossy)
}

/// 保存時に表現できない文字が見つかった（`offset` は文書内のバイト位置）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unmappable {
    pub offset: usize,
    pub ch: char,
}

pub(crate) enum EncodeError {
    Io(io::Error),
    Unmappable(Unmappable),
}

impl From<io::Error> for EncodeError {
    fn from(error: io::Error) -> Self {
        EncodeError::Io(error)
    }
}

/// `text` を `encoding` で `writer` へ書く。`replace` なら表現できない文字を `?` にする。
pub(crate) fn encode_text(
    text: &Text,
    encoding: &'static Encoding,
    with_bom: bool,
    replace: bool,
    writer: &mut impl Write,
) -> Result<(), EncodeError> {
    if encoding == UTF_16LE || encoding == UTF_16BE {
        return encode_utf16(text, encoding == UTF_16LE, with_bom, writer);
    }
    if is_utf8(encoding) {
        if with_bom {
            writer.write_all(b"\xEF\xBB\xBF")?;
        }
        return for_each_str(text, |s, _| writer.write_all(s.as_bytes()).map_err(EncodeError::Io));
    }
    let mut encoder = encoding.new_encoder();
    let mut out = vec![0u8; CONVERT_BUFFER];
    for_each_str(text, |s, offset| encode_chunk(&mut encoder, s, offset, false, replace, &mut out, writer))?;
    // ISO-2022-JP などの状態を持つ文字コードは、最後に ASCII へ戻すエスケープを書く。
    encode_chunk(&mut encoder, "", text.len(), true, replace, &mut out, writer)
}

fn encode_chunk(
    encoder: &mut encoding_rs::Encoder,
    chunk: &str,
    chunk_offset: usize,
    last: bool,
    replace: bool,
    out: &mut [u8],
    writer: &mut impl Write,
) -> Result<(), EncodeError> {
    let mut rest = chunk;
    loop {
        let (result, read, written) = encoder.encode_from_utf8_without_replacement(rest, out, last);
        writer.write_all(&out[..written])?;
        rest = &rest[read..];
        match result {
            EncoderResult::InputEmpty => return Ok(()),
            EncoderResult::OutputFull => {}
            EncoderResult::Unmappable(_) if replace => writer.write_all(REPLACEMENT.as_bytes())?,
            EncoderResult::Unmappable(ch) => {
                let offset = chunk_offset + (chunk.len() - rest.len()) - ch.len_utf8();
                return Err(EncodeError::Unmappable(Unmappable { offset, ch }));
            }
        }
    }
}

fn encode_utf16(text: &Text, little: bool, with_bom: bool, writer: &mut impl Write) -> Result<(), EncodeError> {
    let unit = |u: u16| if little { u.to_le_bytes() } else { u.to_be_bytes() };
    if with_bom {
        writer.write_all(&unit(0xFEFF))?;
    }
    let mut bytes = Vec::with_capacity(CONVERT_BUFFER);
    for_each_str(text, |s, _| {
        bytes.clear();
        bytes.extend(s.encode_utf16().flat_map(unit));
        writer.write_all(&bytes).map_err(EncodeError::Io)
    })
}

/// テキストを妥当な UTF-8 の断片ごとに渡す（`offset` は断片の文書内の位置）。元ファイルの部分は pread で読む。
/// ピースは文字境界で切れているが、念のため境界をまたぐ文字は次の断片とつなぐ。
fn for_each_str(text: &Text, mut visit: impl FnMut(&str, usize) -> Result<(), EncodeError>) -> Result<(), EncodeError> {
    let mut result = Ok(());
    let mut carry: Vec<u8> = Vec::new();
    let mut offset = 0;
    text.read_chunks(0..text.len(), &mut |chunk| {
        if result.is_err() {
            return;
        }
        let joined;
        let bytes = if carry.is_empty() {
            chunk
        } else {
            carry.extend_from_slice(chunk);
            joined = std::mem::take(&mut carry);
            &joined[..]
        };
        let valid = match std::str::from_utf8(bytes) {
            Ok(s) => s,
            // 内部は常に妥当な UTF-8 なので、末尾で切れた文字だけが残る。
            Err(e) => std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap_or_default(),
        };
        result = visit(valid, offset);
        offset += valid.len();
        carry = bytes[valid.len()..].to_vec();
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_core::AddBuffer;

    fn encode(s: &str, encoding: &'static Encoding, replace: bool) -> Result<Vec<u8>, Option<Unmappable>> {
        let text = Text::from_str(s, &mut AddBuffer::new());
        let mut out = Vec::new();
        encode_text(&text, encoding, false, replace, &mut out).map_err(|e| match e {
            EncodeError::Unmappable(u) => Some(u),
            EncodeError::Io(_) => None,
        })?;
        Ok(out)
    }

    #[test]
    fn detects_bom_utf8_and_japanese_legacy_encodings() {
        let sjis = SHIFT_JIS.encode("日本語のテキストです。半角ｶﾅも含む").0;
        let euc = EUC_JP.encode("日本語のテキストです。漢字とひらがな").0;
        assert_eq!(detect(&sjis, true, None).encoding, SHIFT_JIS);
        assert_eq!(detect(&euc, true, None).encoding, EUC_JP);
        let jis = ISO_2022_JP.encode("日本語のテキスト").0;
        assert_eq!(detect(&jis, true, None).encoding, ISO_2022_JP);
        let utf8 = detect("日本語".as_bytes(), true, None);
        assert!(utf8.check_utf8 && utf8.encoding == UTF_8);
        let bom = detect(b"\xFF\xFEa\x00", true, None);
        assert_eq!((bom.encoding, bom.bom_len), (UTF_16LE, 2));
        assert_eq!(
            detect(b"\xFF\xFEa\x00", true, Some(UTF_16BE)).bom_len,
            0,
            "a forced encoding only strips its own BOM"
        );
    }

    #[test]
    fn mostly_utf8_with_a_few_broken_bytes_is_read_as_utf8() {
        let broken = detect(b"abc\xff\xfe\xe6\x97\xa5\xe6\x9c\xac\xe8\xaa\x9e\n", true, None);
        assert_eq!((broken.encoding, broken.check_utf8), (UTF_8, false));
        let cut = "日本語".as_bytes();
        assert!(detect(&cut[..4], false, None).check_utf8, "a char cut at the end of the prefix is not an error");
        assert!(!detect(&cut[..4], true, None).check_utf8, "but it is when the prefix is the whole file");
        let sjis = SHIFT_JIS.encode("abc日本語のテキスト").0;
        assert_eq!(detect(&sjis, true, None).encoding, SHIFT_JIS, "legacy text rarely forms valid UTF-8 sequences");
    }

    #[test]
    fn encodes_and_reports_or_replaces_unmappable_characters() {
        assert_eq!(encode("aあ", SHIFT_JIS, false).unwrap(), SHIFT_JIS.encode("aあ").0.to_vec());
        assert_eq!(encode("ab😀c", SHIFT_JIS, false), Err(Some(Unmappable { offset: 2, ch: '😀' })));
        assert_eq!(encode("ab😀c", SHIFT_JIS, true).unwrap(), b"ab?c");
        let jis = encode("日本", ISO_2022_JP, false).unwrap();
        assert!(jis.ends_with(b"\x1b(B"), "ISO-2022-JP returns to ASCII at the end");
        assert_eq!(encode("aあ", UTF_16BE, false).unwrap(), [0, b'a', 0x30, 0x42]);
    }

    #[test]
    fn choices_round_trip_through_their_names() {
        for choice in encoding_choices() {
            assert_eq!(encoding_for_name(choice.encoding.name()), Some(choice.encoding), "{}", choice.label);
        }
    }
}
