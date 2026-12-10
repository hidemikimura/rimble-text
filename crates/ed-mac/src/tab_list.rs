//! タブ一覧の候補（AppKit 非依存）。コマンドパレットと同じ入力欄・一覧で、候補を開いているタブにする（palette_actions）。

use std::path::Path;

use crate::palette::PaletteItem;
use crate::workspace::Tab;

/// 未保存のタブの名前の後ろに付ける印（タブバーと同じ）。
const DIRTY_MARK: &str = "●";
/// 右に出すフォルダの最大の文字数。超えたら先頭を「…」にして末尾を残す。
const MAX_FOLDER_CHARS: usize = 48;
const ELLIPSIS: char = '…';

/// タブの並び順の候補。名前を左に、フォルダを右に（コマンドのキーの位置）出す。
pub fn entries(tabs: &[Tab], home: Option<&Path>) -> Vec<PaletteItem> {
    tabs.iter().map(|tab| entry(&tab.title(), tab.document.path.as_deref(), tab.is_dirty(), home)).collect()
}

/// 1つのタブの候補。
pub fn entry(title: &str, path: Option<&Path>, dirty: bool, home: Option<&Path>) -> PaletteItem {
    let title = if dirty { format!("{title} {DIRTY_MARK}") } else { title.to_owned() };
    let folder = path.and_then(Path::parent).map(|folder| folder_label(folder, home)).unwrap_or_default();
    PaletteItem { title, shortcut: folder }
}

/// フォルダの表記。ホームの下は「~」から書き、長ければ先頭を省く。
fn folder_label(folder: &Path, home: Option<&Path>) -> String {
    let label = match home.and_then(|home| folder.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => folder.display().to_string(),
    };
    let count = label.chars().count();
    if count <= MAX_FOLDER_CHARS {
        return label;
    }
    let tail: String = label.chars().skip(count - (MAX_FOLDER_CHARS - 1)).collect();
    format!("{ELLIPSIS}{tail}")
}

#[cfg(test)]
#[path = "tab_list_tests.rs"]
mod tests;
