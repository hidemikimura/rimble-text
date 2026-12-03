//! モーダルのアラートとファイル選択パネル。呼び出し中はランループが入れ子で回るので、
//! 呼ぶ側は EditorState の借用を持っていてはならない。

use std::path::{Path, PathBuf};

use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSModalResponseOK, NSOpenPanel, NSSavePanel};
use objc2_foundation::{MainThreadMarker, NSString, NSURL};

/// アラートを出し、押されたボタンの番号（`buttons` の添字）を返す。
pub fn alert(mtm: MainThreadMarker, message: &str, info: &str, buttons: &[&str], warning: bool) -> usize {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(message));
    alert.setInformativeText(&NSString::from_str(info));
    alert.setAlertStyle(if warning { NSAlertStyle::Warning } else { NSAlertStyle::Informational });
    for title in buttons {
        alert.addButtonWithTitle(&NSString::from_str(title));
    }
    let response = alert.runModal();
    usize::try_from(response - NSAlertFirstButtonReturn).unwrap_or(0)
}

pub fn show_error(mtm: MainThreadMarker, message: &str, detail: &str) {
    alert(mtm, message, detail, &["OK"], true);
}

/// 開くファイルを選ばせる（複数可）。
pub fn choose_files(mtm: MainThreadMarker) -> Vec<PathBuf> {
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setAllowsMultipleSelection(true);
    panel.setCanChooseDirectories(false);
    if panel.runModal() != NSModalResponseOK {
        return Vec::new();
    }
    panel.URLs().iter().filter_map(|url| url.to_file_path()).collect()
}

/// 保存先を選ばせる。
pub fn choose_save_path(mtm: MainThreadMarker, name: &str, directory: Option<&Path>) -> Option<PathBuf> {
    let panel = NSSavePanel::savePanel(mtm);
    panel.setNameFieldStringValue(&NSString::from_str(name));
    if let Some(url) = directory.and_then(NSURL::from_directory_path) {
        panel.setDirectoryURL(Some(&url));
    }
    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    panel.URL().and_then(|url| url.to_file_path())
}
