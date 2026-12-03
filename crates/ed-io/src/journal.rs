//! バッファの永続化: 追記ファイル（ユーザーが入力した全テキスト）とジャーナル（ピース列）。
//!
//! ジャーナルはレコードの追記列で、各レコードはその時点のピース列全体（チェックポイント）。
//! 1文字の編集でもレコードはピース数 × 17 バイトで、10GB のファイルでも数百バイトで済む。
//! レコードは CRC 付きで、読み込みは最後の正常なレコードを採る（書きかけの末尾は捨てる）。
//! 追記ファイルは必ずジャーナルより先に書くので、正常なレコードが指す範囲は常に揃っている。

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;

use ed_core::{PieceOrigin, PieceRef};

use crate::crc32::crc32;

const MAGIC: &[u8; 4] = b"RJ1\0";
const HEADER_LEN: usize = 12;
const REF_LEN: usize = 17;
/// ジャーナルがこれと「最新レコードの4倍」の両方を超えたら、最新レコードだけに書き直す。
const RECHECKPOINT_BYTES: u64 = 1024 * 1024;

/// 追記ファイルへ書き足す。
pub fn append_add(path: &Path, chunks: &[Arc<[u8]>]) -> io::Result<()> {
    if chunks.is_empty() {
        return Ok(());
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    for chunk in chunks {
        file.write_all(chunk)?;
    }
    file.sync_data()
}

pub fn read_add(path: &Path) -> io::Result<Arc<[u8]>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Arc::from(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Arc::from(Vec::new())),
        Err(e) => Err(e),
    }
}

/// ピース列のレコードを書く。大きくなっていたら最新レコードだけのファイルに置き換える。
pub fn append_checkpoint(path: &Path, refs: &[PieceRef]) -> io::Result<()> {
    let record = encode_record(refs);
    let current = fs::metadata(path).map_or(0, |m| m.len());
    if current > RECHECKPOINT_BYTES && current > record.len() as u64 * 4 {
        let temp = path.with_extension("journal.tmp");
        let mut file = File::create(&temp)?;
        file.write_all(&record)?;
        file.sync_data()?;
        return fs::rename(&temp, path);
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(&record)?;
    file.sync_data()
}

/// 最後の正常なレコードのピース列。ファイルがない・正常なレコードがなければ `None`。
pub fn read_latest(path: &Path) -> io::Result<Option<Vec<PieceRef>>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut latest = None;
    let mut rest = bytes.as_slice();
    while let Some((refs, used)) = decode_record(rest) {
        latest = Some(refs);
        rest = &rest[used..];
    }
    Ok(latest)
}

fn encode_record(refs: &[PieceRef]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(4 + refs.len() * REF_LEN);
    payload.extend_from_slice(&(refs.len() as u32).to_le_bytes());
    for r in refs {
        payload.push(match r.origin {
            PieceOrigin::Original => 0,
            PieceOrigin::Added => 1,
        });
        payload.extend_from_slice(&r.start.to_le_bytes());
        payload.extend_from_slice(&r.len.to_le_bytes());
    }
    let mut record = Vec::with_capacity(HEADER_LEN + payload.len());
    record.extend_from_slice(MAGIC);
    record.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    record.extend_from_slice(&crc32(&payload).to_le_bytes());
    record.extend_from_slice(&payload);
    record
}

/// 先頭のレコードを読む。壊れていれば `None`。戻り値の2つ目は消費したバイト数。
fn decode_record(bytes: &[u8]) -> Option<(Vec<PieceRef>, usize)> {
    let header = bytes.get(..HEADER_LEN)?;
    if &header[..4] != MAGIC {
        return None;
    }
    let len = u32::from_le_bytes(header[4..8].try_into().ok()?) as usize;
    let crc = u32::from_le_bytes(header[8..12].try_into().ok()?);
    let payload = bytes.get(HEADER_LEN..HEADER_LEN.checked_add(len)?)?;
    if crc32(payload) != crc {
        return None;
    }
    let count = u32::from_le_bytes(payload.get(..4)?.try_into().ok()?) as usize;
    let body = payload.get(4..)?;
    if body.len() != count.checked_mul(REF_LEN)? {
        return None;
    }
    let refs = body.as_chunks::<REF_LEN>().0.iter().map(decode_ref).collect::<Option<Vec<_>>>()?;
    Some((refs, HEADER_LEN + len))
}

fn decode_ref(chunk: &[u8; REF_LEN]) -> Option<PieceRef> {
    let origin = match chunk[0] {
        0 => PieceOrigin::Original,
        1 => PieceOrigin::Added,
        _ => return None,
    };
    let start = u64::from_le_bytes(chunk[1..9].try_into().ok()?);
    let len = u64::from_le_bytes(chunk[9..17].try_into().ok()?);
    Some(PieceRef { origin, start, len })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refs(n: u64) -> Vec<PieceRef> {
        (0..n).map(|i| PieceRef { origin: PieceOrigin::Added, start: i * 10, len: 10 }).collect()
    }

    #[test]
    fn latest_valid_record_wins_and_torn_tail_is_ignored() {
        let path = std::env::temp_dir().join(format!("ed-io-journal-{}.journal", std::process::id()));
        let _ = fs::remove_file(&path);
        assert_eq!(read_latest(&path).unwrap(), None);
        append_checkpoint(&path, &refs(1)).unwrap();
        append_checkpoint(&path, &refs(2)).unwrap();
        // 書きかけのレコード（異常終了）を模擬する。
        let torn = encode_record(&refs(3));
        OpenOptions::new().append(true).open(&path).unwrap().write_all(&torn[..torn.len() - 5]).unwrap();
        assert_eq!(read_latest(&path).unwrap(), Some(refs(2)));
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn corrupted_record_stops_replay() {
        let mut bytes = encode_record(&refs(1));
        bytes.extend(encode_record(&refs(2)));
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        let (first, used) = decode_record(&bytes).unwrap();
        assert_eq!(first, refs(1));
        assert!(decode_record(&bytes[used..]).is_none());
    }

    #[test]
    fn rewrites_large_journal_to_single_record() {
        let path = std::env::temp_dir().join(format!("ed-io-journal-big-{}.journal", std::process::id()));
        let _ = fs::remove_file(&path);
        let big = refs(30_000); // 約 510KB のレコード
        for _ in 0..3 {
            append_checkpoint(&path, &big).unwrap();
        }
        append_checkpoint(&path, &refs(1)).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().len(), (HEADER_LEN + 4 + REF_LEN) as u64);
        assert_eq!(read_latest(&path).unwrap(), Some(refs(1)));
        let _ = fs::remove_file(&path);
    }
}
