//! メインメニュー。アクションはターゲットなし（ファーストレスポンダ＝エディタビューへ届く）。
//! M5 でコマンドレジストリから生成する形に置き換える。

use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{NSEventModifierFlags, NSMenu, NSMenuItem};
use objc2_foundation::{MainThreadMarker, NSString};

use ed_io::encoding_choices;

use crate::app::APP_NAME;
use crate::keymap::{Keymap, Stroke};
use crate::status_bar::{LINE_ENDINGS, line_ending_label};

/// メニュー項目の定義: (タイトル, アクション)。キーはキーバインド（`apply_keymap`）が付ける。
type ItemSpec<'a> = (&'a str, Sel);

const NONE: NSEventModifierFlags = NSEventModifierFlags::empty();

/// このアプリが作った項目の印（representedObject）。AppKit が足す項目（絵文字と記号・音声入力など）の
/// キーを `apply_keymap` が外さないように見分ける。
const OWN_ITEM_MARK: &str = "io.rimble-text.menu-item";

pub fn main_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let bar = NSMenu::new(mtm);
    let quit = format!("{APP_NAME} を終了");
    let hide = format!("{APP_NAME} を隠す");
    add_submenu(
        mtm,
        &bar,
        APP_NAME,
        &[
            ("アップデートを確認…", sel!(checkForUpdates:)),
            ("設定…", sel!(openSettings:)),
            ("キーバインド…", sel!(openKeymap:)),
            ("配色をカスタマイズ…", sel!(customizeColorScheme:)),
            (&hide, sel!(hide:)),
            (&quit, sel!(terminate:)),
        ],
    );
    let file = add_submenu(
        mtm,
        &bar,
        "ファイル",
        &[
            ("新規タブ", sel!(newDocument:)),
            ("開く…", sel!(openDocument:)),
            ("保存", sel!(saveDocument:)),
            ("別名で保存…", sel!(saveDocumentAs:)),
            ("タブを閉じる", sel!(closeTab:)),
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
            ("取り消す", sel!(undo:)),
            ("やり直す", sel!(redo:)),
            ("カット", sel!(cut:)),
            ("コピー", sel!(copy:)),
            ("ペースト", sel!(paste:)),
            ("すべてを選択", sel!(selectAll:)),
        ],
    );
    add_submenu(
        mtm,
        &bar,
        "選択",
        &[
            ("次の出現を選択に追加", sel!(selectNextOccurrence:)),
            ("スキップして次の出現へ", sel!(skipOccurrence:)),
            ("上の行にカーソルを追加", sel!(addCaretAbove:)),
            ("下の行にカーソルを追加", sel!(addCaretBelow:)),
            ("選択範囲を行に分割", sel!(splitSelectionIntoLines:)),
        ],
    );
    add_submenu(
        mtm,
        &bar,
        "検索",
        &[
            ("検索…", sel!(showFindBar:)),
            ("置換…", sel!(showReplaceBar:)),
            ("次を検索", sel!(findNext:)),
            ("前を検索", sel!(findPrevious:)),
            ("すべての一致を選択", sel!(selectAllMatches:)),
            ("選択範囲を検索に使う", sel!(useSelectionForFind:)),
            ("置換して次へ", sel!(replaceNext:)),
            ("すべて置換", sel!(replaceAllMatches:)),
        ],
    );
    add_submenu(mtm, &bar, "表示", &[("Markdown プレビュー", sel!(toggleMarkdownPreview:))]);
    add_submenu(
        mtm,
        &bar,
        "ツール",
        &[
            ("コマンドパレット…", sel!(showCommandPalette:)),
            ("JSON を整形", sel!(formatJson:)),
            ("JSON を圧縮", sel!(minifyJson:)),
        ],
    );
    let window = add_submenu(
        mtm,
        &bar,
        "ウインドウ",
        &[
            ("しまう", sel!(performMiniaturize:)),
            ("次のタブ", sel!(selectNextTab:)),
            ("前のタブ", sel!(selectPreviousTab:)),
            ("タブの一覧…", sel!(showTabList:)),
        ],
    );
    for number in 1..=9 {
        let title = if number == 9 { "最後のタブ".to_owned() } else { format!("タブ {number}") };
        let item = make_item(mtm, (&title, sel!(selectTabByNumber:)));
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

fn make_item(mtm: MainThreadMarker, (title, action): ItemSpec<'_>) -> Retained<NSMenuItem> {
    // SAFETY: アクションはエディタビューまたは NSApplication / NSWindow が実装するセレクタ。
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(action),
            &NSString::new(),
        )
    };
    let mark = NSString::from_str(OWN_ITEM_MARK);
    // SAFETY: representedObject は任意のオブジェクトを保持する。読むのは `is_own_item` だけ（NSString として）。
    unsafe { item.setRepresentedObject(Some(&mark)) };
    item
}

/// `make_item` で作った項目か。
fn is_own_item(item: &NSMenuItem) -> bool {
    item.representedObject()
        .is_some_and(|object| object.downcast_ref::<NSString>().is_some_and(|mark| mark.to_string() == OWN_ITEM_MARK))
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
        let item = make_item(mtm, (choice.label, action));
        item.setTag(index as isize);
        menu.addItem(&item);
    }
    menu
}

/// 改行コードの選択肢（tag は `LINE_ENDINGS` の添字）。
pub fn line_ending_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let menu = NSMenu::new(mtm);
    for (index, ending) in LINE_ENDINGS.iter().enumerate() {
        let item = make_item(mtm, (line_ending_label(*ending), sel!(convertLineEndings:)));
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

/// キーバインドの1打をメニュー項目のキーに付け直す（割り当てのない項目はキーを外す）。
pub fn apply_keymap(menu: &NSMenu, keymap: &Keymap) {
    for item in menu.itemArray().iter() {
        if let Some(submenu) = item.submenu() {
            apply_keymap(&submenu, keymap);
            continue;
        }
        let Some(action) = item.action().filter(|_| is_own_item(&item)) else { continue };
        let command = action.name().to_str().unwrap_or_default();
        let (key, modifiers) = match keymap.menu_key(command, item.tag()) {
            Some(stroke) => {
                let (key, shift) = stroke.menu_equivalent();
                (key, stroke_modifiers(stroke, shift))
            }
            None => (String::new(), NONE),
        };
        item.setKeyEquivalent(&NSString::from_str(&key));
        item.setKeyEquivalentModifierMask(modifiers);
    }
}

fn stroke_modifiers(stroke: &Stroke, shift: bool) -> NSEventModifierFlags {
    let mut flags = NONE;
    for (on, flag) in [
        (stroke.command, NSEventModifierFlags::Command),
        (stroke.control, NSEventModifierFlags::Control),
        (stroke.option, NSEventModifierFlags::Option),
        (shift, NSEventModifierFlags::Shift),
    ] {
        if on {
            flags |= flag;
        }
    }
    flags
}

/// コマンド（と tag）のメニュー項目を実行する。項目がなければ `false`。
pub fn perform(menu: &NSMenu, command: &str, tag: Option<isize>) -> bool {
    for (index, item) in menu.itemArray().iter().enumerate() {
        if let Some(submenu) = item.submenu() {
            if perform(&submenu, command, tag) {
                return true;
            }
            continue;
        }
        let matches = item.action().is_some_and(|a| a.name().to_str() == Ok(command));
        if matches && tag.is_none_or(|t| t == item.tag()) {
            menu.update();
            if item.isEnabled() {
                menu.performActionForItemAtIndex(index as isize);
            }
            return true;
        }
    }
    false
}
