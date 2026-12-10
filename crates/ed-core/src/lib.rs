//! ed-core: テキストバッファ（永続ピースツリー）、選択範囲、Undo、編集。
//!
//! UI 非依存で std のみに依存する（テストは proptest を使う）。設計は docs/DESIGN.md 4章。

mod buffer;
mod diff;
mod edit;
mod history;
mod indent;
mod line_ending;
mod piece;
mod selection;
mod summary;
mod text;
mod tree;
mod words;

pub use buffer::Buffer;
pub use diff::{CompareLimitExceeded, TextChange};
pub use edit::{Edit, edit_selections};
pub use history::{EditKind, GROUP_INTERVAL, History, Revision};
pub use indent::{MAX_INDENT_LINES, indent_edits, selected_lines, unindent_edits};
pub use line_ending::{LineEnding, convert_line_endings};
pub use piece::{AddBuffer, ByteSource, MAX_PIECE_LEN, PieceOrigin, PieceRef};
pub use selection::{Selection, Selections};
pub use summary::TextSummary;
pub use text::Text;
pub use words::{next_word_end, prev_word_start};
