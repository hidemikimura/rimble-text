//! ed-io: ファイルの読込・保存、文字コードの判定と変換、APFS クローン、未保存復元のセッション（ジャーナル）。
//!
//! すべてワーカースレッドから呼ぶ前提（メインスレッドでファイル I/O をしない）。

mod crc32;
mod encoding;
mod error;
mod index;
mod journal;
mod open;
mod restore;
mod save;
mod session_dir;
mod session_file;

pub use encoding::{Encoding, EncodingChoice, UTF_8, encoding_choices, encoding_for_name};
pub use error::IoError;
pub use journal::{append_add, append_checkpoint, read_add, read_latest};
pub use open::{OpenObserver, OpenedFile, Preview, open_text, open_text_observed};
pub use restore::{RestoreNotice, RestoredBuffer, restore_buffer};
pub use save::{SaveFormat, save_text};
pub use session_dir::SessionDir;
pub use session_file::{
    BufferRecord, Fingerprint, LineEndingRecord, SESSION_VERSION, SessionData, TabRecord, WindowFrame, read_session,
    write_session,
};
