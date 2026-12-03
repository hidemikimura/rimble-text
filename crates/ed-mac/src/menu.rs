//! メインメニュー。アクションはターゲットなし（ファーストレスポンダ＝エディタビューへ届く）。
//! M5 でコマンドレジストリから生成する形に置き換える。

use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{NSEventModifierFlags, NSMenu, NSMenuItem};
use objc2_foundation::{MainThreadMarker, NSString};

use ed_io::encoding_choices;

use crate::app::APP_NAME;
use crate::status_bar::{LINE_ENDINGS, line_ending_label};

/// メニュー項目の定義: (タイトル, アクション, キー, 修飾キー)。
type ItemSpec<'a> = (&'a str, Sel, &'a str, NSEventModifierFlags);

const CMD: NSEventModifierFlags = NSEventModifierFlags::Command;

fn cmd_shift() -> NSEventModifierFlags {
    NSEventModifierFlags::Command | NSEventModifierFlags::Shift
}

fn cmd_option() -> NSEventModifierFlags {
    NSEventModifierFlags::Command | NSEventModifierFlags::Option
}

fn cmd_control() -> NSEventModifierFlags {
    NSEventModifierFlags::Command | NSEventModifierFlags::Control
}

const NONE: NSEventModifierFlags = NSEventModifierFlags::empty();

pub fn main_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let bar = NSMenu::new(mtm);
    let quit = format!("{APP_NAME} を終了");
    let hide = format!("{APP_NAME} を隠す");
    add_submenu(mtm, &bar, APP_NAME, &[(&hide, sel!(hide:), "h", CMD), (&quit, sel!(terminate:), "q", CMD)]);
    let file = add_submenu(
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
    file.addItem(&NSMenuItem::separatorItem(mtm));
    for item in encoding_items(mtm) {
        file.addItem(&item);
    }
    file.addItem(&submenu_item(mtm, "改行コード", &line_ending_menu(mtm)));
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
    add_submenu(
        mtm,
        &bar,
        "検索",
        &[
            ("検索…", sel!(showFindBar:), "f", CMD),
            ("置換…", sel!(showReplaceBar:), "f", cmd_option()),
            ("次を検索", sel!(findNext:), "g", CMD),
            ("前を検索", sel!(findPrevious:), "g", cmd_shift()),
            ("すべての一致を選択", sel!(selectAllMatches:), "g", cmd_control()),
            ("選択範囲を検索に使う", sel!(useSelectionForFind:), "e", CMD),
            ("置換して次へ", sel!(replaceNext:), "e", cmd_option()),
            ("すべて置換", sel!(replaceAllMatches:), "", NONE),
        ],
    );
    add_submenu(
        mtm,
        &bar,
        "ツール",
        &[
            ("コマンドパレット…", sel!(showCommandPalette:), "p", cmd_shift()),
            ("JSON を整形", sel!(formatJson:), "j", cmd_option()),
            ("JSON を圧縮", sel!(minifyJson:), "", NONE),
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

/// 「文字コードを指定して開き直す」「文字コードを指定して保存」の2項目（ファイルメニューとステータスバーで使う）。
fn encoding_items(mtm: MainThreadMarker) -> [Retained<NSMenuItem>; 2] {
    [
        submenu_item(mtm, "文字コードを指定して開き直す", &encoding_menu(mtm, sel!(reopenWithEncoding:))),
        submenu_item(mtm, "文字コードを指定して保存", &encoding_menu(mtm, sel!(saveWithEncoding:))),
    ]
}

/// ステータスバーの文字コードをクリックした時のメニュー。
pub fn encoding_actions_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let menu = NSMenu::new(mtm);
    for item in encoding_items(mtm) {
        menu.addItem(&item);
    }
    menu
}

/// 文字コードの選択肢（tag は `encoding_choices` の添字）。チェックは EditorView の validateMenuItem が付ける。
fn encoding_menu(mtm: MainThreadMarker, action: Sel) -> Retained<NSMenu> {
    let menu = NSMenu::new(mtm);
    for (index, choice) in encoding_choices().iter().enumerate() {
        let item = make_item(mtm, (choice.label, action, "", NSEventModifierFlags::empty()));
        item.setTag(index as isize);
        menu.addItem(&item);
    }
    menu
}

/// 改行コードの選択肢（tag は `LINE_ENDINGS` の添字）。
pub fn line_ending_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let menu = NSMenu::new(mtm);
    for (index, ending) in LINE_ENDINGS.iter().enumerate() {
        let item =
            make_item(mtm, (line_ending_label(*ending), sel!(convertLineEndings:), "", NSEventModifierFlags::empty()));
        item.setTag(index as isize);
        menu.addItem(&item);
    }
    menu
}

fn submenu_item(mtm: MainThreadMarker, title: &str, submenu: &NSMenu) -> Retained<NSMenuItem> {
    let item = NSMenuItem::new(mtm);
    item.setTitle(&NSString::from_str(title));
    item.setSubmenu(Some(submenu));
    item
}
