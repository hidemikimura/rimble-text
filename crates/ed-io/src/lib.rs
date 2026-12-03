//! ed-io: ファイルの読込・保存（M1 は UTF-8 のみ）、APFS クローン、キャッシュ。
//!
//! すべてワーカースレッドから呼ぶ前提（メインスレッドでファイル I/O をしない）。
//! 文字コード（M3）、ジャーナルとセッション（M2）は今後追加する。

mod cache;
mod error;
mod open;
mod save;

pub use cache::CacheDir;
pub use error::IoError;
pub use open::{OpenedFile, open_utf8};
pub use save::save_utf8;
