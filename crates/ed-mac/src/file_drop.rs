//! ファイルのドロップ。Finder などからウィンドウへドラッグしたファイルを新しいタブで開く。
//!
//! 受け付けるのはファイルの URL だけ（文字列のドラッグは受けない）。開く処理は
//! `EditorView::open_paths` と同じ経路なので、読み込みは I/O スレッドで行い、既に開いているファイルはそのタブを選ぶ。

use std::path::PathBuf;

use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSDragOperation, NSDraggingInfo, NSPasteboard, NSPasteboardTypeFileURL, NSView};
use objc2_foundation::{NSArray, NSString, NSURL};

/// ビューをファイルのドロップ先にする。
pub(crate) fn register(view: &NSView) {
    view.registerForDraggedTypes(&NSArray::from_slice(&[file_url_type()]));
}

/// ドラッグ中の内容にファイルがあれば受け、なければ受けない。受ける時の操作はドラッグ元が許すものから選ぶ
/// （Finder で ⌘ を押しながらドラッグすると Copy は許されない）。
/// このアプリの中から始まったドラッグ（Markdown のプレビューのリンクなど）は受けない。
pub(crate) fn operation(sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
    if sender.draggingSource().is_some() {
        return NSDragOperation::None;
    }
    let pasteboard = sender.draggingPasteboard();
    if !has_files(&pasteboard) {
        return NSDragOperation::None;
    }
    choose_operation(sender.draggingSourceOperationMask())
}

/// ファイルを開くのに使う操作。Copy → Generic → Link の順で、ドラッグ元が許すもの。
fn choose_operation(allowed: NSDragOperation) -> NSDragOperation {
    [NSDragOperation::Copy, NSDragOperation::Generic, NSDragOperation::Link]
        .into_iter()
        .find(|op| allowed.contains(*op))
        .unwrap_or(NSDragOperation::None)
}

/// ドロップされたファイルのパス（ドラッグした順）。
pub(crate) fn dropped_paths(sender: &ProtocolObject<dyn NSDraggingInfo>) -> Vec<PathBuf> {
    let pasteboard = sender.draggingPasteboard();
    let Some(items) = pasteboard.pasteboardItems() else { return Vec::new() };
    items
        .iter()
        .filter_map(|item| item.stringForType(file_url_type()))
        .filter_map(|url| file_url_to_path(&url))
        .collect()
}

fn has_files(pasteboard: &NSPasteboard) -> bool {
    pasteboard.canReadItemWithDataConformingToTypes(&NSArray::from_slice(&[file_url_type()]))
}

fn file_url_type() -> &'static NSString {
    // SAFETY: NSPasteboardTypeFileURL は AppKit が提供する不変の静的文字列。
    unsafe { NSPasteboardTypeFileURL }
}

/// ファイルの URL の文字列をパスにする。Finder が渡す参照 URL（`file:///.file/id=…`）も実際のパスに直す。
/// ファイル以外の URL・読めない文字列は `None`。
fn file_url_to_path(url: &NSString) -> Option<PathBuf> {
    let url = NSURL::URLWithString(url)?;
    if !url.isFileURL() {
        return None;
    }
    url.filePathURL()?.to_file_path()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path_of(url: &str) -> Option<PathBuf> {
        file_url_to_path(&NSString::from_str(url))
    }

    #[test]
    fn copy_is_preferred_when_allowed() {
        assert_eq!(choose_operation(NSDragOperation::Every), NSDragOperation::Copy);
    }

    #[test]
    fn generic_is_used_when_copy_is_not_allowed() {
        let allowed = NSDragOperation::Generic | NSDragOperation::Move;
        assert_eq!(choose_operation(allowed), NSDragOperation::Generic);
    }

    #[test]
    fn nothing_is_accepted_when_only_move_is_allowed() {
        assert_eq!(choose_operation(NSDragOperation::Move), NSDragOperation::None);
    }

    #[test]
    fn file_url_becomes_decoded_path() {
        assert_eq!(path_of("file:///tmp/a%20b.txt"), Some(PathBuf::from("/tmp/a b.txt")));
    }

    #[test]
    fn non_ascii_file_url_becomes_path() {
        assert_eq!(path_of("file:///tmp/%E3%83%A1%E3%83%A2.md"), Some(PathBuf::from("/tmp/メモ.md")));
    }

    #[test]
    fn non_file_url_is_rejected() {
        assert_eq!(path_of("https://example.com/a.txt"), None);
    }

    #[test]
    fn unparsable_string_is_rejected() {
        assert_eq!(path_of(""), None);
    }
}
