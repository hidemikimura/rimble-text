//! ed-mac: AppKit シェル、Metal 描画、入力（IME）。
//!
//! M0（技術検証）の範囲: ウィンドウ、自前テキスト描画、縦スクロール、IME。
//! バッファは仮の `Vec<String>`（`scratch_buffer`）で、M1 で ed-core に置き換える。

mod app;
mod editor_state;
mod editor_view;
#[cfg(debug_assertions)]
mod frame_dump;
mod glyph_atlas;
mod gpu;
mod renderer;
mod sample_text;
mod scene;
mod scratch_buffer;
mod signpost;
mod startup;
mod text_layout;
mod utf16;
mod viewport;

pub use app::{APP_NAME, run};
pub use startup::{EXIT_AFTER_FIRST_FRAME_ENV, StartupClock};
