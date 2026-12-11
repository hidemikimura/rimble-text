//! ed-mac: AppKit シェル、Metal 描画、入力（IME）、タブ。
//!
//! テキストは ed-core のバッファ、ファイル I/O は ed-io を I/O スレッドで使う。

mod app;
mod color;
mod color_names;
mod color_scheme;
mod commands;
mod compute_worker;
mod config_actions;
mod config_files;
mod config_io;
mod csv_preview;
#[cfg(debug_assertions)]
mod debug_events;
mod dialogs;
mod editing;
mod editor_actions;
mod editor_mouse;
mod editor_state;
mod editor_view;
mod encoding_actions;
mod file_drop;
mod find;
mod find_actions;
mod find_bar;
#[cfg(debug_assertions)]
mod frame_dump;
mod glyph_atlas;
mod gpu;
mod ime;
mod io_worker;
mod json_actions;
mod json_format;
mod key_bindings;
mod keymap;
mod long_line;
mod markdown;
mod markdown_refs;
mod menu;
mod metrics;
mod motion;
mod multi_cursor;
mod multi_cursor_actions;
mod palette;
mod palette_actions;
mod pasteboard;
mod persistence;
mod preview;
mod preview_actions;
mod preview_file;
mod preview_view;
mod renderer;
#[cfg(debug_assertions)]
mod sample_text;
mod save_actions;
mod scene;
mod scene_chrome;
mod session;
mod settings;
mod signpost;
mod startup;
mod status_bar;
mod syntax;
mod syntax_actions;
mod syntax_colors;
mod syntax_worker;
mod tab_bar;
mod tab_list;
mod text_layout;
mod update_actions;
mod update_check;
mod update_net;
mod utf16;
mod viewport;
mod workspace;

pub use app::{APP_NAME, run};
pub use startup::{EXIT_AFTER_FIRST_FRAME_ENV, StartupClock};
