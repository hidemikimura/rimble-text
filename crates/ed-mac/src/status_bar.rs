//! 下端のステータスバーの項目と配置・当たり判定（座標はビュー座標、y 下向き）。
//!
//! 左端にカーソル位置か選択している文字数（クリックできない）。項目は右から 改行コード・文字コード・
//! （ファイルのタブだけ）パスをコピー・（Markdown のファイルだけ）編集／プレビューの切り替え・（損失ありの時だけ）警告。幅は固定にして、文字列の計測なしで当たり判定できるようにする。

use std::time::{Duration, Instant};

use ed_core::{LineEnding, Selections, Text};
use ed_io::{Encoding, encoding_choices};

use crate::workspace::Document;

/// ステータスバーの高さ（ポイント）。
pub const STATUS_BAR_HEIGHT: f64 = 24.0;
const RIGHT_PADDING: f64 = 8.0;
const LINE_ENDING_WIDTH: f64 = 64.0;
const ENCODING_WIDTH: f64 = 168.0;
const LOSSY_WIDTH: f64 = 84.0;
const COPY_PATH_WIDTH: f64 = 120.0;
const PREVIEW_WIDTH: f64 = 184.0;
/// 編集／プレビューの切り替えの左右の文言。
pub const EDIT_LABEL: &str = "編集";
pub const PREVIEW_LABEL: &str = "プレビュー";
/// プレビュー中のステータスバー左端の文言。
pub const PREVIEWING_LABEL: &str = "Markdown プレビュー（読み取り専用）";
/// パスをコピーするボタンの文言と、押した直後の文言。
pub const COPY_PATH_LABEL: &str = "パスをコピー";
pub const COPIED_LABEL: &str = "コピーしました";
/// 押した直後の文言を出しておく時間。
pub const COPIED_FEEDBACK: Duration = Duration::from_millis(1500);
/// 損失ありの警告の文言。
pub const LOSSY_LABEL: &str = "損失あり";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusItem {
    /// 読み込み時に不正なバイト列を置き換えた（クリックで文字コードのメニュー）。
    Lossy,
    Encoding,
    LineEnding,
    /// タブのファイルの絶対パスをクリップボードへコピーする。
    CopyPath,
    /// Markdown のファイルの、編集（左半分）とプレビュー（右半分）の切り替え。
    Preview,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StatusSlot {
    pub item: StatusItem,
    pub x: f64,
    pub width: f64,
}

/// ステータスバーの上端。
pub fn top(view_height: f64) -> f64 {
    (view_height - STATUS_BAR_HEIGHT).max(0.0)
}

/// 文書の右詰めの項目の位置。
pub fn slots(document: &Document, bar_width: f64) -> Vec<StatusSlot> {
    let path = document.path.as_deref();
    layout(document.lossy, path.is_some(), crate::markdown::is_markdown(path), bar_width)
}

/// 右詰めの項目の位置。パスのコピーはパスがある（無題でない）時、切り替えは Markdown のファイルの時だけ。
pub fn layout(lossy: bool, has_path: bool, markdown: bool, bar_width: f64) -> Vec<StatusSlot> {
    let mut items = vec![(StatusItem::LineEnding, LINE_ENDING_WIDTH), (StatusItem::Encoding, ENCODING_WIDTH)];
    if has_path {
        items.push((StatusItem::CopyPath, COPY_PATH_WIDTH));
    }
    if markdown {
        items.push((StatusItem::Preview, PREVIEW_WIDTH));
    }
    if lossy {
        items.push((StatusItem::Lossy, LOSSY_WIDTH));
    }
    let mut right = bar_width - RIGHT_PADDING;
    items
        .into_iter()
        .map(|(item, width)| {
            right -= width;
            StatusSlot { item, x: right, width }
        })
        .collect()
}

pub fn hit_test(slots: &[StatusSlot], view_height: f64, x: f64, y: f64) -> Option<StatusItem> {
    if y < top(view_height) {
        return None;
    }
    slots.iter().find(|s| (s.x..s.x + s.width).contains(&x)).map(|s| s.item)
}

/// 切り替えの項目（左端 `slot_x`）の `x` を押したのが右半分（プレビュー）か。
pub fn is_preview_half(slot_x: f64, x: f64) -> bool {
    x >= slot_x + PREVIEW_WIDTH / 2.0
}

/// 切り替えの項目の左右の半分の幅。
pub fn preview_half_width() -> f64 {
    PREVIEW_WIDTH / 2.0
}

/// パスのコピーボタンの文言。`copied_at`（押した時刻）から `COPIED_FEEDBACK` の間は「コピーしました」。
pub fn copy_path_label(copied_at: Option<Instant>, now: Instant) -> &'static str {
    match copied_at {
        Some(at) if now.saturating_duration_since(at) < COPIED_FEEDBACK => COPIED_LABEL,
        _ => COPY_PATH_LABEL,
    }
}

/// 文字コードのメニューでの番号（`encoding_choices` の添字）。UTF-16 は BOM の有無を区別しない。
pub fn choice_index(encoding: &'static Encoding, has_bom: bool) -> Option<usize> {
    encoding_choices().iter().position(|c| c.encoding == encoding && c.bom.is_none_or(|bom| bom == has_bom))
}

/// 文字コードの表示名。
pub fn encoding_label(document: &Document) -> String {
    let has_bom = document.buffer.has_bom;
    match choice_index(document.encoding, has_bom) {
        Some(index) => encoding_choices()[index].label.to_owned(),
        None => document.encoding.name().to_owned(),
    }
}

pub fn line_ending_label(ending: LineEnding) -> &'static str {
    match ending {
        LineEnding::Lf => "LF",
        LineEnding::CrLf => "CRLF",
        LineEnding::Cr => "CR",
    }
}

/// ステータスバー左端の文言。読み込み中で進み具合が分かれば進み具合、そうでなければ `selection_label`。
pub fn left_label(document: &Document, selections: &Selections) -> String {
    match document.progress.filter(|_| document.loading) {
        Some(progress) if progress.preview => {
            format!("読み込み中 {}%（先頭だけを表示しています。読み終わるまで編集できません）", progress.percent())
        }
        Some(progress) => format!("読み込み中 {}%", progress.percent()),
        None => selection_label(document.buffer.text(), selections),
    }
}

/// ステータスバー左端の文言（読み込み後）。選択がなければ主カーソルの行と列（1始まり、列は文字数）、
/// あれば選択している文字数（CRLF は1文字。複数の選択範囲は合計）と、複数行にわたる時は行数。
/// 集計は O(選択範囲の数 × log n)（毎フレーム呼ぶので選択の中身は走査しない）。
pub fn selection_label(text: &Text, selections: &Selections) -> String {
    let selected: Vec<_> = selections.iter().filter(|s| !s.is_empty()).map(|s| s.range()).collect();
    if selected.is_empty() {
        let head = selections.primary().head;
        let line = text.line_of_offset(head);
        let column = text.char_count(text.line_start(line)..head);
        return format!("Line {}, Column {}", line + 1, column + 1);
    }
    let characters: usize = selected.iter().map(|r| text.char_count(r.clone())).sum();
    let spans: Vec<usize> = selected.iter().map(|r| lines_spanned(text, r)).collect();
    let characters = plural(characters, "character");
    if spans.iter().all(|&lines| lines == 1) {
        return format!("{characters} selected");
    }
    format!("{}, {characters} selected", plural(spans.iter().sum(), "line"))
}

/// 選択範囲がまたがる行数。次の行の先頭で終わる選択（行全体の選択）は、その行を数えない。
fn lines_spanned(text: &Text, range: &std::ops::Range<usize>) -> usize {
    let first = text.line_of_offset(range.start);
    let last = text.line_of_offset(range.end);
    let ends_at_line_start = last > first && text.line_start(last) == range.end;
    last - first + 1 - usize::from(ends_at_line_start)
}

fn plural(count: usize, noun: &str) -> String {
    if count == 1 { format!("1 {noun}") } else { format!("{count} {noun}s") }
}

/// 改行コードのメニューの並び（tag はこの添字）。
pub const LINE_ENDINGS: [LineEnding; 3] = [LineEnding::Lf, LineEnding::CrLf, LineEnding::Cr];

/// 保存する時の BOM。UTF-16 の選択肢は、同じ文字コードなら今の有無を保ち、別の文字コードからなら付ける。
pub fn bom_for_choice(
    index: usize,
    current: &'static Encoding,
    current_bom: bool,
) -> Option<(&'static Encoding, bool)> {
    let choice = encoding_choices().get(index).copied()?;
    let bom = choice.bom.unwrap_or(if choice.encoding == current { current_bom } else { true });
    Some((choice.encoding, bom))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_core::Selection;
    use ed_io::{UTF_8, encoding_for_name};
    use std::time::{Duration, Instant};

    #[test]
    fn items_are_right_aligned_and_hit_only_inside_the_bar() {
        let slots = layout(true, true, false, 1000.0);
        let items: Vec<StatusItem> = slots.iter().map(|s| s.item).collect();
        assert_eq!(items, [StatusItem::LineEnding, StatusItem::Encoding, StatusItem::CopyPath, StatusItem::Lossy]);
        assert_eq!(slots[2].x + slots[2].width, slots[1].x, "the copy button sits just left of the encoding");
        assert_eq!(slots[0].x + slots[0].width, 1000.0 - RIGHT_PADDING);
        let y = 600.0 - STATUS_BAR_HEIGHT / 2.0;
        assert_eq!(hit_test(&slots, 600.0, slots[1].x + 1.0, y), Some(StatusItem::Encoding));
        assert_eq!(hit_test(&slots, 600.0, slots[1].x + 1.0, 300.0), None);
        assert_eq!(hit_test(&slots, 600.0, 10.0, y), None);
        assert_eq!(layout(false, true, false, 1000.0).len(), 3);
        let untitled: Vec<StatusItem> = layout(false, false, false, 1000.0).iter().map(|s| s.item).collect();
        assert_eq!(untitled, [StatusItem::LineEnding, StatusItem::Encoding], "no path, no copy button");
    }

    #[test]
    fn markdown_files_get_the_edit_and_preview_switch() {
        let slots = layout(false, true, true, 1000.0);
        let items: Vec<StatusItem> = slots.iter().map(|s| s.item).collect();
        let expected = [StatusItem::LineEnding, StatusItem::Encoding, StatusItem::CopyPath, StatusItem::Preview];
        assert_eq!(items, expected);
        let switch = slots[3];
        assert_eq!(switch.x + switch.width, slots[2].x, "the switch sits just left of the copy button");
        let y = 600.0 - STATUS_BAR_HEIGHT / 2.0;
        assert_eq!(hit_test(&slots, 600.0, switch.x + 1.0, y), Some(StatusItem::Preview));
        assert!(!is_preview_half(switch.x, switch.x + 1.0), "the left half is the editor");
        assert!(is_preview_half(switch.x, switch.x + switch.width - 1.0), "the right half is the preview");
    }

    #[test]
    fn the_copy_button_says_copied_for_a_moment_after_a_click() {
        let clicked = Instant::now();
        assert_eq!(copy_path_label(None, clicked), COPY_PATH_LABEL);
        assert_eq!(copy_path_label(Some(clicked), clicked + Duration::from_millis(100)), COPIED_LABEL);
        assert_eq!(copy_path_label(Some(clicked), clicked + COPIED_FEEDBACK), COPY_PATH_LABEL);
    }

    #[test]
    fn choices_distinguish_utf8_bom_but_not_utf16_bom() {
        assert_eq!(choice_index(UTF_8, false), Some(0));
        assert_eq!(choice_index(UTF_8, true), Some(1));
        let le = encoding_for_name("UTF-16LE").unwrap();
        assert_eq!(choice_index(le, false), choice_index(le, true));
        assert_eq!(bom_for_choice(2, le, false), Some((le, false)), "same UTF-16 keeps the missing BOM");
        assert_eq!(bom_for_choice(2, UTF_8, false), Some((le, true)), "converting to UTF-16 adds a BOM");
        assert_eq!(bom_for_choice(1, UTF_8, false), Some((UTF_8, true)));
        assert_eq!(bom_for_choice(99, UTF_8, false), None);
    }

    fn label(text: &str, selections: Vec<Selection>) -> String {
        let text = Text::from_str(text, &mut ed_core::AddBuffer::new());
        let primary = selections.len() - 1;
        selection_label(&text, &Selections::from_vec(selections, primary))
    }

    #[test]
    fn caret_shows_line_and_column_counted_in_characters() {
        assert_eq!(label("ab\r\nあいう", vec![Selection::caret(0)]), "Line 1, Column 1");
        assert_eq!(label("ab\r\nあいう", vec![Selection::caret(4 + 6)]), "Line 2, Column 3");
    }

    #[test]
    fn selections_show_characters_and_lines() {
        assert_eq!(label("abcdef", vec![Selection::new(4, 1)]), "3 characters selected");
        assert_eq!(label("abcdef", vec![Selection::new(1, 2)]), "1 character selected");
        // 「ab\r\ncd」の b から c まで: b・CRLF・c の3文字、2行。
        assert_eq!(label("ab\r\ncd\n", vec![Selection::new(1, 5)]), "2 lines, 3 characters selected");
        // 行全体（改行を含む）の選択は、次の行の先頭で終わっても1行と数える。
        assert_eq!(label("ab\ncd\n", vec![Selection::new(0, 3)]), "3 characters selected");
        assert_eq!(label("ab\ncd\nef", vec![Selection::new(0, 6)]), "2 lines, 6 characters selected");
        let two = vec![Selection::new(0, 1), Selection::new(3, 5)];
        assert_eq!(label("ab\ncd\n", two), "3 characters selected", "multiple selections are summed");
    }
}
