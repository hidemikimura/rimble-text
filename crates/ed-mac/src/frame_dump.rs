//! デバッグビルド専用: 描画結果を BMP に書き出す（画面を見ずに描画を検証するため）。
//!
//! `RIMBLE_DUMP_FRAME=/path/to/frame.bmp` で描いたフレームを毎回そのファイルに上書きする。
//! `RIMBLE_DEMO_MARKED=1` で未確定文字列（IME 変換中）を模擬した状態から始める。
//! `RIMBLE_DEBUG_TYPE=文字列` で、起動時の無題タブと開いた各ファイルの先頭にその文字列を入力する
//! （キー入力を送れない環境で、未保存復元を `kill -9` まで通して確かめるため）。
//! `RIMBLE_DEBUG_QUIT_AFTER_SECS=秒` で、その秒数の後に通常の終了（Cmd+Q と同じ `terminate:`）をする。
//! `RIMBLE_DEBUG_SAVE_AFTER_SECS=秒` で、その秒数の後にアクティブなタブを保存する（Cmd+S と同じ `saveDocument:`）。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;

use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLOrigin, MTLRegion, MTLSize, MTLTexture};

pub const DUMP_FRAME_ENV: &str = "RIMBLE_DUMP_FRAME";
pub const DEMO_MARKED_ENV: &str = "RIMBLE_DEMO_MARKED";
pub const DEBUG_TYPE_ENV: &str = "RIMBLE_DEBUG_TYPE";
pub const DEBUG_QUIT_AFTER_ENV: &str = "RIMBLE_DEBUG_QUIT_AFTER_SECS";
pub const DEBUG_ACTIONS_ENV: &str = "RIMBLE_DEBUG_ACTIONS";
pub const DEBUG_SAVE_AFTER_ENV: &str = "RIMBLE_DEBUG_SAVE_AFTER_SECS";
pub const DUMP_PREVIEW_ENV: &str = "RIMBLE_DUMP_PREVIEW";

/// `RIMBLE_DUMP_PREVIEW=/path/x` で、作った Markdown のプレビューの HTML を `x.html` に上書きする（計算用スレッドから）。
pub fn dump_preview_html(html: &str) {
    let Some(path) = std::env::var_os(DUMP_PREVIEW_ENV).map(PathBuf::from) else { return };
    if let Err(error) = fs::write(path.with_extension("html"), html) {
        eprintln!("[debug] could not write the preview HTML: {error}");
    }
}

const BMP_HEADER_SIZE: u32 = 14 + 40;
const BYTES_PER_PIXEL: usize = 4;

pub fn dump_path() -> Option<PathBuf> {
    std::env::var_os(DUMP_FRAME_ENV).map(PathBuf::from)
}

/// BGRA8 テクスチャを読み戻して BMP（32bit, トップダウン）で保存する。
pub fn write_texture(texture: &ProtocolObject<dyn MTLTexture>, path: &Path) -> io::Result<()> {
    let width = texture.width();
    let height = texture.height();
    let row = width * BYTES_PER_PIXEL;
    let mut pixels = vec![0u8; row * height];
    let region = MTLRegion { origin: MTLOrigin { x: 0, y: 0, z: 0 }, size: MTLSize { width, height, depth: 1 } };
    // SAFETY: pixels は row×height バイトで、region はテクスチャ全体。GPU 完了後に呼ぶこと。
    unsafe {
        texture.getBytes_bytesPerRow_fromRegion_mipmapLevel(
            NonNull::new_unchecked(pixels.as_mut_ptr().cast()),
            row,
            region,
            0,
        );
    }
    fs::write(path, encode_bmp(width as u32, height as u32, &pixels))
}

fn encode_bmp(width: u32, height: u32, bgra: &[u8]) -> Vec<u8> {
    let image_size = bgra.len() as u32;
    let mut out = Vec::with_capacity(BMP_HEADER_SIZE as usize + bgra.len());
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(BMP_HEADER_SIZE + image_size).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&BMP_HEADER_SIZE.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(-(height as i32)).to_le_bytes()); // 負 = トップダウン
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&image_size.to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(bgra);
    out
}

/// 描画確認用の状態: サンプル文書、選択範囲、2つ目のカーソル、変換中の未確定文字列。
pub fn fill_demo(tab: &mut crate::workspace::Tab) {
    use ed_core::{AddBuffer, Buffer, Selection, Selections, Text};

    let content = crate::sample_text::sample_lines().join("\n");
    let mut add = AddBuffer::new();
    let text = Text::from_str(&content, &mut add);
    let caret = text.line_start(1) + 6;
    let selected = text.line_start(3)..text.line_start(3) + 11;
    let second = text.line_start(4) + 4;
    tab.document.buffer = Buffer::new(text, add);
    tab.view.selections = Selections::from_vec(
        vec![Selection::caret(caret), Selection::new(selected.start, selected.end), Selection::caret(second)],
        0,
    );
    tab.view.marked = Some(crate::ime::MarkedText::new("にほんごにゅうりょく".into(), 0..4));
}

/// `RIMBLE_DEBUG_TYPE` の文字列をキャレット位置に入力する（通常の編集と同じ経路）。
pub fn type_debug_text(tab: &mut crate::workspace::Tab) {
    if let Ok(text) = std::env::var(DEBUG_TYPE_ENV) {
        crate::editing::type_text(tab, &text, std::time::Instant::now());
    }
}

/// `RIMBLE_DEBUG_SAVE_AFTER_SECS`・`RIMBLE_DEBUG_QUIT_AFTER_SECS` が設定されていれば、その秒数の後に
/// 保存（Cmd+S と同じ `saveDocument:`）・終了（Cmd+Q と同じ `terminate:`）を予約する。
pub fn schedule_debug_actions() {
    after_env_secs(DEBUG_SAVE_AFTER_ENV, |app| {
        // ターミナルから起動するとキーウィンドウがないことがあるので、ウィンドウの最初のレスポンダへ直接送る。
        let target = app.windows().firstObject().and_then(|window| window.firstResponder());
        let target = target.as_deref().map(|responder| -> &objc2::runtime::AnyObject { responder });
        // SAFETY: saveDocument: は送り手を1つ受け取るアクション。宛先はエディタのビュー（なければレスポンダチェーン）。
        unsafe { app.sendAction_to_from(objc2::sel!(saveDocument:), target, None) };
    });
    after_env_secs(DEBUG_QUIT_AFTER_ENV, |app| app.terminate(None));
    schedule_action_list();
}

/// `RIMBLE_DEBUG_ACTIONS` の「秒:セレクタ」を順に送る（例 `1:showFindBar:,2:findNext:`）。
/// `秒:find=文字列`・`秒:regex=文字列`（正規表現モードにする）・`秒:replace=文字列` は検索バーの入力欄に、
/// `秒:palette=文字列` はコマンドパレットの入力欄に入れる。`秒:palette-enter` はパレットで Enter を押す。
/// `秒:key=super+p` はキーを押し、`秒:click=x;y` はビューの座標をクリックする（アプリの中だけで作るイベント。debug_events）。
/// `秒:scroll=-400` は縦にスクロールする（ポイント。負の値で上へ）。キー入力を送れない環境で検索や JSON の動作を確かめる用。
fn schedule_action_list() {
    let Ok(list) = std::env::var(DEBUG_ACTIONS_ENV) else { return };
    for entry in list.split(',') {
        let Some((secs, action)) = entry.split_once(':') else { continue };
        let Ok(secs) = secs.trim().parse::<f64>() else { continue };
        let action = action.trim().to_owned();
        let when = dispatch2::DispatchTime::try_from(std::time::Duration::from_secs_f64(secs.max(0.0)));
        let _ = dispatch2::DispatchQueue::main().after(when.unwrap_or(dispatch2::DispatchTime::NOW), move || {
            send_debug_action(&action);
        });
    }
}

fn send_debug_action(action: &str) {
    if let Some(spec) = action.strip_prefix("key=") {
        crate::debug_events::send_key(spec);
        return;
    }
    if let Some(spec) = action.strip_prefix("click=") {
        crate::debug_events::send_click(&spec.replace(';', ","));
        return;
    }
    if let Some(dy) = action.strip_prefix("scroll=").and_then(|v| v.parse::<f64>().ok()) {
        crate::editor_actions::with_view(|view| view.debug_scroll(dy));
        return;
    }
    if let Some(query) = action.strip_prefix("palette=") {
        crate::editor_actions::with_view(|view| view.debug_palette(Some(query)));
        return;
    }
    if action == "palette-enter" {
        crate::editor_actions::with_view(|view| view.debug_palette(None));
        return;
    }
    for (prefix, field) in [("find=", 0), ("regex=", 1), ("replace=", 2)] {
        if let Some(value) = action.strip_prefix(prefix) {
            crate::editor_actions::with_view(|view| view.debug_set_find_field(field, value));
            return;
        }
    }
    // 編集コマンド（insertTab:・unindent: など）は、キー入力と同じ経路で実行する。
    if let Some(command) = crate::commands::from_selector(action) {
        crate::editor_actions::with_view(|view| view.run_command(command));
        return;
    }
    let Some(mtm) = objc2_foundation::MainThreadMarker::new() else { return };
    let Ok(name) = std::ffi::CString::new(action) else { return };
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    if let Some(window) = app.windows().firstObject() {
        eprintln!("[debug] window {} action {action}", window.windowNumber());
    }
    crate::editor_actions::with_view(|view| {
        let target: &objc2::runtime::AnyObject = view;
        let selector = objc2::runtime::Sel::register(&name);
        // SAFETY: respondsToSelector: は NSObject のメソッドで、セレクタを1つ受け取り BOOL を返す。
        let responds: bool = unsafe { objc2::msg_send![target, respondsToSelector: selector] };
        // ビューが受けないアクション（toggleFullScreen: など）は送り先を指定せず、レスポンダチェーン（ウィンドウ）へ送る。
        let to = if responds { Some(target) } else { None };
        // SAFETY: 送るのは送り手を1つ受け取るアクション（環境変数で指定したもの）。
        unsafe { app.sendAction_to_from(selector, to, None) };
    });
}

fn after_env_secs(env: &str, action: fn(&objc2_app_kit::NSApplication)) {
    let Some(secs) = std::env::var(env).ok().and_then(|v| v.parse::<f64>().ok()) else { return };
    let when = dispatch2::DispatchTime::try_from(std::time::Duration::from_secs_f64(secs.max(0.0)));
    let _ = dispatch2::DispatchQueue::main().after(when.unwrap_or(dispatch2::DispatchTime::NOW), move || {
        if let Some(mtm) = objc2_foundation::MainThreadMarker::new() {
            action(&objc2_app_kit::NSApplication::sharedApplication(mtm));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bmp_header_describes_top_down_32bit_image() {
        let bmp = encode_bmp(2, 1, &[0; 8]);
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(bmp.len(), 54 + 8);
        assert_eq!(i32::from_le_bytes(bmp[22..26].try_into().unwrap()), -1);
        assert_eq!(u16::from_le_bytes(bmp[28..30].try_into().unwrap()), 32);
    }
}
