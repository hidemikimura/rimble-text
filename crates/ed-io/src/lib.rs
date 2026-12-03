//! ed-io: ファイルの読込・保存（UTF-8）、APFS クローン、未保存復元のセッション（ジャーナル）。
//!
//! すべてワーカースレッドから呼ぶ前提（メインスレッドでファイル I/O をしない）。
//! 文字コード（M3）は今後追加する。

mod crc32;
mod error;
mod journal;
mod open;
mod restore;
mod save;
mod session_dir;
mod session_file;

pub use error::IoError;
pub use journal::{append_add, append_checkpoint, read_add, read_latest};
pub use open::{OpenedFile, open_utf8};
pub use restore::{RestoreNotice, RestoredBuffer, restore_buffer};
pub use save::save_utf8;
pub use session_dir::SessionDir;
pub use session_file::{
    BufferRecord, Fingerprint, LineEndingRecord, SESSION_VERSION, SessionData, TabRecord, WindowFrame, read_session,
    write_session,
};
