//! メインメニュー。アクションはターゲットなし（ファーストレスポンダ＝エディタビューへ届く）。
//! M5 でコマンドレジストリから生成する形に置き換える。

use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{NSEventModifierFlags, NSMenu, NSMenuItem};
use objc2_foundation::{MainThreadMarker, NSString};

use crate::app::APP_NAME;

/// メニュー項目の定義: (タイトル, アクション, キー, 修飾キー)。
type ItemSpec<'a> = (&'a str, Sel, &'a str, NSEventModifierFlags);

const CMD: NSEventModifierFlags = NSEventModifierFlags::Command;

fn cmd_shift() -> NSEventModifierFlags {
    NSEventModifierFlags::Command | NSEventModifierFlags::Shift
}

pub fn main_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let bar = NSMenu::new(mtm);
    let quit = format!("{APP_NAME} を終了");
    let hide = format!("{APP_NAME} を隠す");
    add_submenu(mtm, &bar, APP_NAME, &[(&hide, sel!(hide:), "h", CMD), (&quit, sel!(terminate:), "q", CMD)]);
    add_submenu(
        mtm,
        &bar,
        "ファイル",
        &[
            ("新規タブ", sel!(newDocument:), "n", CMD),
            ("開く…", sel!(openDocument:), "o", CMD),
            ("保存", sel!(saveDocument:), "s", CMD),
            ("別名で保存…", sel!(saveDocumentAs:), "s", cmd_shift()),
            ("タブを閉じる", sel!(closeTab:), "w", CMD),
        ],
    );
    add_submenu(
        mtm,
        &bar,
        "編集",
        &[
            ("取り消す", sel!(undo:), "z", CMD),
            ("やり直す", sel!(redo:), "z", cmd_shift()),
            ("カット", sel!(cut:), "x", CMD),
            ("コピー", sel!(copy:), "c", CMD),
            ("ペースト", sel!(paste:), "v", CMD),
            ("すべてを選択", sel!(selectAll:), "a", CMD),
        ],
    );
    let window = add_submenu(
        mtm,
        &bar,
        "ウインドウ",
        &[
            ("しまう", sel!(performMiniaturize:), "m", CMD),
            ("次のタブ", sel!(selectNextTab:), "]", cmd_shift()),
            ("前のタブ", sel!(selectPreviousTab:), "[", cmd_shift()),
        ],
    );
    for number in 1..=9 {
        let title = if number == 9 { "最後のタブ".to_owned() } else { format!("タブ {number}") };
        let key = number.to_string();
        let item = make_item(mtm, (&title, sel!(selectTabByNumber:), &key, CMD));
        item.setTag(number);
        window.addItem(&item);
    }
    bar
}

fn add_submenu(mtm: MainThreadMarker, bar: &NSMenu, title: &str, items: &[ItemSpec<'_>]) -> Retained<NSMenu> {
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
    for &spec in items {
        menu.addItem(&make_item(mtm, spec));
    }
    let holder = NSMenuItem::new(mtm);
    holder.setSubmenu(Some(&menu));
    bar.addItem(&holder);
    menu
}

fn make_item(mtm: MainThreadMarker, (title, action, key, modifiers): ItemSpec<'_>) -> Retained<NSMenuItem> {
    // SAFETY: アクションはエディタビューまたは NSApplication / NSWindow が実装するセレクタ。
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(action),
            &NSString::from_str(key),
        )
    };
    item.setKeyEquivalentModifierMask(modifiers);
    item
}
