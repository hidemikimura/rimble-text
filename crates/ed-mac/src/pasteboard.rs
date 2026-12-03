//! 一般クリップボード（NSPasteboard）の文字列の読み書き。

use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::NSString;

pub fn read_string() -> Option<String> {
    let pasteboard = NSPasteboard::generalPasteboard();
    // SAFETY: NSPasteboardTypeString は AppKit が提供する不変の静的文字列。
    let kind = unsafe { NSPasteboardTypeString };
    pasteboard.stringForType(kind).map(|s| s.to_string())
}

pub fn write_string(text: &str) {
    let pasteboard = NSPasteboard::generalPasteboard();
    pasteboard.clearContents();
    // SAFETY: 同上。
    let kind = unsafe { NSPasteboardTypeString };
    pasteboard.setString_forType(&NSString::from_str(text), kind);
}
