//! 検索バー: ステータスバーの上に重ねる AppKit の部品（入力欄・トグル・ボタン・件数）。
//!
//! 部品の操作はエディタビューのアクション（`findNext:` など）と、入力欄のデリゲート
//! （文字の変更・Enter・Esc）で受ける。背景は Metal の描画（scene_chrome::panel）が塗る。

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSAutoresizingMaskOptions,
    NSButton, NSButtonType, NSColor, NSControlSize, NSControlStateValueOff, NSControlStateValueOn, NSFont,
    NSLineBreakMode, NSTextField, NSTextFieldDelegate, NSView,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};

use ed_search::Query;

/// 検索バーの高さ（2行: 検索と置換）。
pub const FIND_BAR_HEIGHT: f64 = 60.0;
const PAD: f64 = 8.0;
const GAP: f64 = 4.0;
const ROW_HEIGHT: f64 = 22.0;
const TOGGLE_WIDTH: f64 = 34.0;
const FIELD_LEFT: f64 = PAD + 3.0 * (TOGGLE_WIDTH + GAP) + GAP;
const BUTTON_WIDTH: f64 = 60.0;
const WIDE_BUTTON_WIDTH: f64 = 96.0;
const CLOSE_WIDTH: f64 = 28.0;
/// 右側のボタンの列の幅（1行目: 前へ・次へ・すべて選択・閉じる）。
const BUTTONS_WIDTH: f64 = 2.0 * (BUTTON_WIDTH + GAP) + WIDE_BUTTON_WIDTH + GAP + CLOSE_WIDTH;
const FONT_SIZE: f64 = 12.0;

pub struct FindBar {
    pub container: Retained<NSView>,
    pub find_field: Retained<NSTextField>,
    pub replace_field: Retained<NSTextField>,
    case_button: Retained<NSButton>,
    word_button: Retained<NSButton>,
    regex_button: Retained<NSButton>,
    label: Retained<NSTextField>,
}

/// ボタンの定義: (タイトル, アクション, 幅, ツールチップ)。
type ButtonSpec = (&'static str, Sel, f64, &'static str);

impl FindBar {
    /// `target` はボタンのアクションと入力欄のデリゲートを受けるビュー（エディタビュー）。
    /// `dark` は配色の背景が暗いか（入力欄とボタンの外観を合わせる）。
    pub fn new<T>(mtm: MainThreadMarker, target: &T, width: f64, dark: bool) -> Self
    where
        T: NSTextFieldDelegate + AsRef<AnyObject> + objc2::Message,
    {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, FIND_BAR_HEIGHT));
        let container = NSView::initWithFrame(NSView::alloc(mtm), frame);
        container.setAppearance(appearance(dark).as_deref());
        container.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        let top_row = FIND_BAR_HEIGHT - PAD - ROW_HEIGHT;
        let bottom_row = PAD;
        let field_width = (width - FIELD_LEFT - BUTTONS_WIDTH - 2.0 * PAD).max(80.0);
        let any = target.as_ref();
        let delegate = ProtocolObject::from_ref(target);
        let find_field = text_field(
            mtm,
            "検索",
            delegate,
            NSRect::new(NSPoint::new(FIELD_LEFT, top_row), NSSize::new(field_width, ROW_HEIGHT)),
        );
        let replace_field = text_field(
            mtm,
            "置換",
            delegate,
            NSRect::new(NSPoint::new(FIELD_LEFT, bottom_row), NSSize::new(field_width, ROW_HEIGHT)),
        );
        // SAFETY: 2つの入力欄はどちらも container の子で、container と同じ間だけ生きる。
        unsafe {
            find_field.setNextKeyView(Some(&replace_field));
            replace_field.setNextKeyView(Some(&find_field));
        }
        let toggle = |title, tip, index: f64| {
            let x = PAD + index * (TOGGLE_WIDTH + GAP);
            let button = button(mtm, any, (title, sel!(findOptionChanged:), TOGGLE_WIDTH, tip), x, top_row);
            button.setButtonType(NSButtonType::PushOnPushOff);
            container.addSubview(&button);
            button
        };
        let case_button = toggle("Aa", "大文字と小文字を区別する", 0.0);
        let word_button = toggle("単語", "単語単位で探す", 1.0);
        let regex_button = toggle(".*", "正規表現", 2.0);
        let label = NSTextField::labelWithString(&NSString::new(), mtm);
        label.setFrame(NSRect::new(
            NSPoint::new(PAD, bottom_row + 3.0),
            NSSize::new(FIELD_LEFT - PAD - GAP, ROW_HEIGHT - 3.0),
        ));
        label.setFont(Some(&NSFont::systemFontOfSize(FONT_SIZE - 1.0)));
        label.setTextColor(Some(&NSColor::secondaryLabelColor()));
        label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        container.addSubview(&label);
        container.addSubview(&find_field);
        container.addSubview(&replace_field);
        let right = FIELD_LEFT + field_width + PAD;
        let rows: [(&[ButtonSpec], f64); 2] = [
            (
                &[
                    ("前へ", sel!(findPrevious:), BUTTON_WIDTH, "前の一致（⇧⌘G / ⇧Enter）"),
                    ("次へ", sel!(findNext:), BUTTON_WIDTH, "次の一致（⌘G / Enter）"),
                    ("すべて選択", sel!(selectAllMatches:), WIDE_BUTTON_WIDTH, "すべての一致を選択（⌃⌘G / ⌥Enter）"),
                    ("✕", sel!(closeFindBar:), CLOSE_WIDTH, "閉じる（Esc）"),
                ],
                top_row,
            ),
            (
                &[
                    ("置換", sel!(replaceNext:), BUTTON_WIDTH, "この一致を置換して次へ（⌥⌘E）"),
                    ("すべて置換", sel!(replaceAllMatches:), WIDE_BUTTON_WIDTH, "すべての一致を置換"),
                ],
                bottom_row,
            ),
        ];
        for (specs, y) in rows {
            let mut x = right;
            for &spec in specs {
                let button = button(mtm, any, spec, x, y);
                button.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
                container.addSubview(&button);
                x += spec.2 + GAP;
            }
        }
        Self { container, find_field, replace_field, case_button, word_button, regex_button, label }
    }

    /// 入力欄とトグルの今の状態。
    pub fn query(&self) -> Query {
        let on = |button: &NSButton| button.state() == NSControlStateValueOn;
        Query {
            pattern: self.find_field.stringValue().to_string(),
            regex: on(&self.regex_button),
            case_sensitive: on(&self.case_button),
            whole_word: on(&self.word_button),
        }
    }

    pub fn replacement(&self) -> String {
        self.replace_field.stringValue().to_string()
    }

    pub fn set_pattern(&self, pattern: &str) {
        self.find_field.setStringValue(&NSString::from_str(pattern));
    }

    pub fn set_options(&self, query: &Query) {
        let state = |on: bool| if on { NSControlStateValueOn } else { NSControlStateValueOff };
        self.case_button.setState(state(query.case_sensitive));
        self.word_button.setState(state(query.whole_word));
        self.regex_button.setState(state(query.regex));
    }

    /// 件数や誤りを出す。長い文言（正規表現の誤り）はツールチップでも読めるようにする。
    pub fn set_label(&self, text: &str) {
        if self.label.stringValue().to_string() == text {
            return;
        }
        let string = NSString::from_str(text);
        self.label.setStringValue(&string);
        self.label.setToolTip(Some(&string));
    }

    /// 親（エディタビュー、上が原点）の中で、ステータスバーの上に置く。
    pub fn set_dark(&self, dark: bool) {
        self.container.setAppearance(appearance(dark).as_deref());
    }

    pub fn place(&self, panel_top: f64, width: f64) {
        self.container.setFrame(NSRect::new(NSPoint::new(0.0, panel_top), NSSize::new(width, FIND_BAR_HEIGHT)));
    }
}

/// 配色に合わせた AppKit の外観（暗い配色なら Dark Aqua）。
pub fn appearance(dark: bool) -> Option<Retained<NSAppearance>> {
    // SAFETY: AppKit が定義する定数の文字列。読むだけ。
    let name = unsafe { if dark { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua } };
    NSAppearance::appearanceNamed(name)
}

fn text_field(
    mtm: MainThreadMarker,
    placeholder: &str,
    delegate: &ProtocolObject<dyn NSTextFieldDelegate>,
    frame: NSRect,
) -> Retained<NSTextField> {
    let field = NSTextField::textFieldWithString(&NSString::new(), mtm);
    field.setFrame(frame);
    field.setPlaceholderString(Some(&NSString::from_str(placeholder)));
    field.setUsesSingleLineMode(true);
    field.setFont(Some(&NSFont::systemFontOfSize(FONT_SIZE)));
    field.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    // SAFETY: デリゲート（エディタビュー）は入力欄を含む検索バーより長く生きる（検索バーはビューが持つ）。
    unsafe { field.setDelegate(Some(delegate)) };
    field
}

fn button(
    mtm: MainThreadMarker,
    target: &AnyObject,
    (title, action, width, tip): ButtonSpec,
    x: f64,
    y: f64,
) -> Retained<NSButton> {
    // SAFETY: target はアクションのセレクタを実装するエディタビュー。
    let button =
        unsafe { NSButton::buttonWithTitle_target_action(&NSString::from_str(title), Some(target), Some(action), mtm) };
    button.setControlSize(NSControlSize::Small);
    button.setFont(Some(&NSFont::systemFontOfSize(FONT_SIZE - 1.0)));
    button.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(width, ROW_HEIGHT)));
    button.setToolTip(Some(&NSString::from_str(tip)));
    button
}
