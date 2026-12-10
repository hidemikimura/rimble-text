//! session.json: タブの並び・パス・カーソル・スクロール・ウィンドウ位置。一時ファイル→rename で書く。

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use ed_core::LineEnding;
use serde::{Deserialize, Serialize};

pub const SESSION_VERSION: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionData {
    pub version: u32,
    pub window: Option<WindowFrame>,
    pub active: usize,
    pub tabs: Vec<TabRecord>,
}

/// スクリーン座標（AppKit、左下原点）。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowFrame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TabRecord {
    pub buffer: BufferRecord,
    /// (anchor, head) のバイトオフセット。
    pub selections: Vec<(usize, usize)>,
    pub primary: usize,
    pub scroll_x: f64,
    pub scroll_y: f64,
    /// Markdown のプレビューを出している（古い session.json にはないので既定は false）。
    #[serde(default)]
    pub preview: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BufferRecord {
    /// バッファのファイル名（クローン・追記ファイル・ジャーナル）に使う ID。
    pub id: String,
    pub path: Option<PathBuf>,
    /// 未保存の編集がある（ジャーナルから復元する）。false なら `path` から開き直す。
    pub dirty: bool,
    pub has_bom: bool,
    pub line_ending: LineEndingRecord,
    /// ピースが参照している元ファイル（開いた時点）。クローンがない時に、元ファイルをそのまま使えるかの判定に使う。
    pub fingerprint: Option<Fingerprint>,
    /// ディスク上のファイルを最後に確認した時（開いた時か、このアプリで保存した時）。
    /// 復元時にこれと違えば「ディスク上で変更された」と通知する。
    #[serde(default)]
    pub disk_fingerprint: Option<Fingerprint>,
    /// 文字コードの名前（`Encoding::name`）。開き直す時はこれを使う（判定し直さない）。ない時は判定する。
    #[serde(default)]
    pub encoding: Option<String>,
    /// 読み込み時に不正なバイト列を U+FFFD に置き換えた。
    #[serde(default)]
    pub lossy: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineEndingRecord {
    #[default]
    Lf,
    CrLf,
    Cr,
}

impl From<LineEnding> for LineEndingRecord {
    fn from(value: LineEnding) -> Self {
        match value {
            LineEnding::Lf => Self::Lf,
            LineEnding::CrLf => Self::CrLf,
            LineEnding::Cr => Self::Cr,
        }
    }
}

impl From<LineEndingRecord> for LineEnding {
    fn from(value: LineEndingRecord) -> Self {
        match value {
            LineEndingRecord::Lf => Self::Lf,
            LineEndingRecord::CrLf => Self::CrLf,
            LineEndingRecord::Cr => Self::Cr,
        }
    }
}

/// ファイルの同一性の目安（大きさと更新時刻）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fingerprint {
    pub len: u64,
    pub modified_ns: u128,
}

impl Fingerprint {
    pub fn of(path: &Path) -> Option<Self> {
        let meta = fs::metadata(path).ok()?;
        let modified_ns = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos();
        Some(Self { len: meta.len(), modified_ns })
    }
}

/// 読めない・壊れている・版が違う場合は `None`（空のセッションから始める）。
pub fn read_session(path: &Path) -> Option<SessionData> {
    let bytes = fs::read(path).ok()?;
    let data: SessionData = serde_json::from_slice(&bytes).ok()?;
    (data.version == SESSION_VERSION).then_some(data)
}

/// 書き出す。途中で落ちても前の session.json は壊れない。
pub fn write_session(path: &Path, data: &SessionData) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(data).map_err(io::Error::other)?;
    let temp = path.with_extension("json.tmp");
    let mut file = File::create(&temp)?;
    file.write_all(&json)?;
    file.sync_data()?;
    fs::rename(&temp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_rejects_other_versions() {
        let path = std::env::temp_dir().join(format!("ed-io-session-{}.json", std::process::id()));
        let data = SessionData {
            version: SESSION_VERSION,
            window: Some(WindowFrame { x: 1.0, y: 2.0, width: 800.0, height: 600.0 }),
            active: 1,
            tabs: vec![TabRecord {
                buffer: BufferRecord {
                    id: "b1".into(),
                    path: Some("/tmp/a.txt".into()),
                    dirty: true,
                    has_bom: false,
                    line_ending: LineEndingRecord::CrLf,
                    fingerprint: Some(Fingerprint { len: 3, modified_ns: 42 }),
                    disk_fingerprint: None,
                    encoding: Some("Shift_JIS".into()),
                    lossy: true,
                },
                selections: vec![(1, 2)],
                primary: 0,
                scroll_x: 0.0,
                scroll_y: 10.0,
                preview: true,
            }],
        };
        write_session(&path, &data).unwrap();
        assert_eq!(read_session(&path), Some(data.clone()));
        write_session(&path, &SessionData { version: 99, ..data }).unwrap();
        assert_eq!(read_session(&path), None);
        let _ = fs::remove_file(&path);
    }
}
