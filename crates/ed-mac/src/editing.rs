//! タブに対する編集コマンド（入力・削除・改行・クリップボード用の切り出し）。
//!
//! どのコマンドも全ての選択範囲に同時に作用する。Undo のまとまりは `EditKind` で決まる
//! （連続した文字入力・連続した削除は1秒以内なら1回の Undo で戻る）。

use std::time::Instant;

use ed_core::{
    Edit, EditKind, LineEnding, MAX_INDENT_LINES, Selection, Selections, Text, indent_edits, selected_lines,
    unindent_edits,
};

use crate::long_line;
use crate::motion::{LineMetrics, Motion, MoveContext};
use crate::workspace::Tab;

/// 改行コードだけが違う全文 `to` へ、選択範囲を（行, 行内の位置）で移す。改行の途中にあった位置は行末に寄せる。
pub fn map_selections_by_line(from: &Text, to: &Text, selections: &Selections) -> Selections {
    let map = |offset: usize| {
        let line = from.line_of_offset(offset);
        let column = offset - from.line_start(line);
        let range = to.line_range(line);
        (range.start + column).min(range.end)
    };
    selections.map(|s| Selection::new(map(s.anchor), map(s.head)))
}

/// 文字入力（IME の確定を含む）。改行を含むなら1回の Undo 単位に区切る。
pub fn type_text(tab: &mut Tab, text: &str, now: Instant) {
    let normalized = normalize_line_endings(text, tab.document.buffer.line_ending);
    let kind = if normalized.contains(['\n', '\r']) { EditKind::Other } else { EditKind::Insert };
    let buffer = &mut tab.document.buffer;
    tab.view.selections = buffer.insert(&tab.view.selections, &normalized, kind, now);
}

/// 貼り付け。行数と選択範囲の数が同じなら1行ずつ配る（複数カーソルからコピーした内容の復元）。
pub fn paste(tab: &mut Tab, text: &str, now: Instant) {
    let ending = tab.document.buffer.line_ending;
    let normalized = normalize_line_endings(text, ending);
    let lines: Vec<&str> = normalized.split(ending.as_str()).collect();
    let count = tab.view.selections.len();
    let mut index = 0;
    tab.view.selections = tab.document.buffer.edit(&tab.view.selections, EditKind::Other, now, |_, sel| {
        let piece = if count > 1 && lines.len() == count { lines[index] } else { normalized.as_str() };
        index += 1;
        Edit { range: sel.range(), text: piece.to_owned() }
    });
}

/// 選んだ行（カーソルのある行）のインデントを1段増やす（`increase`）か減らす（1回の Undo で戻る）。
/// 行数が `MAX_INDENT_LINES` を超える時は何もせず `false`。
pub fn change_indent(tab: &mut Tab, increase: bool, unit: &str, tab_size: usize, now: Instant) -> bool {
    let buffer = &mut tab.document.buffer;
    let Some(lines) = selected_lines(buffer.text(), &tab.view.selections, MAX_INDENT_LINES) else {
        return false;
    };
    let edits = if increase { indent_edits(&lines, unit) } else { unindent_edits(buffer.text(), &lines, tab_size) };
    tab.view.selections = buffer.apply_edits(&edits, &tab.view.selections, now);
    true
}

/// 改行して、現在行の先頭の空白（インデント）を引き継ぐ。
pub fn insert_newline(tab: &mut Tab, now: Instant) {
    let ending = tab.document.buffer.line_ending.as_str();
    tab.view.selections = tab.document.buffer.edit(&tab.view.selections, EditKind::Other, now, |text, sel| {
        let line = text.line_range(text.line_of_offset(sel.range().start));
        // インデントは行頭だけを見れば足りる（長大行で行全体を読まない）。
        let head = sel.range().start.min(long_line::window(text, &line, line.start, line.start).end);
        let before = text.slice_to_string(line.start..head);
        let indent: String = before.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        Edit { range: sel.range(), text: format!("{ending}{indent}") }
    });
}

/// 削除。選択範囲があればそれを、なければカーソルから `motion` の移動先までを消す。
pub fn delete<M: LineMetrics>(tab: &mut Tab, motion: Motion, metrics: &mut M, now: Instant) {
    let kind = match motion {
        Motion::Left | Motion::Right => EditKind::Delete,
        _ => EditKind::Other,
    };
    let text = tab.document.buffer.text().clone();
    let mut ctx = MoveContext { text: &text, metrics, page_lines: 1 };
    tab.view.selections = tab.document.buffer.edit(&tab.view.selections, kind, now, |_, sel| {
        if !sel.is_empty() {
            return Edit { range: sel.range(), text: String::new() };
        }
        let target = ctx.target(sel.head, motion);
        Edit { range: sel.head.min(target)..sel.head.max(target), text: String::new() }
    });
}

/// 行頭（インデントは考えない）までを削除する（Cmd+Backspace）。
pub fn delete_to_line_start(tab: &mut Tab, now: Instant) {
    tab.view.selections = tab.document.buffer.edit(&tab.view.selections, EditKind::Other, now, |text, sel| {
        if !sel.is_empty() {
            return Edit { range: sel.range(), text: String::new() };
        }
        let start = text.line_start(text.line_of_offset(sel.head));
        let start = if start == sel.head { text.prev_char_offset(sel.head) } else { start };
        Edit { range: start..sel.head, text: String::new() }
    });
}

/// コピー対象の範囲。全て空の選択なら、カーソルのある行全体（改行込み）を対象にする（Sublime と同じ）。
pub fn clipboard_ranges(text: &Text, selections: &Selections) -> Vec<std::ops::Range<usize>> {
    if selections.iter().any(|s| !s.is_empty()) {
        return selections.iter().filter(|s| !s.is_empty()).map(Selection::range).collect();
    }
    let mut lines: Vec<usize> = selections.iter().map(|s| text.line_of_offset(s.head)).collect();
    lines.dedup();
    lines.into_iter().map(|line| text.line_start(line)..text.line_start(line + 1)).collect()
}

/// コピーする文字列（複数範囲は改行でつなぐ）。
pub fn copied_text(tab: &Tab) -> String {
    let text = tab.document.buffer.text();
    let ranges = clipboard_ranges(text, &tab.view.selections);
    let whole_lines = tab.view.selections.iter().all(Selection::is_empty);
    let separator = if whole_lines { "" } else { tab.document.buffer.line_ending.as_str() };
    ranges.into_iter().map(|r| text.slice_to_string(r)).collect::<Vec<_>>().join(separator)
}

/// 切り取り: `copied_text` と同じ範囲を削除する。
pub fn cut(tab: &mut Tab, now: Instant) -> String {
    let copied = copied_text(tab);
    let ranges = clipboard_ranges(tab.document.buffer.text(), &tab.view.selections);
    let sels = Selections::from_vec(ranges.iter().map(|r| Selection::new(r.start, r.end)).collect(), 0);
    tab.view.selections = tab
        .document
        .buffer
        .edit(&sels, EditKind::Other, now, |_, sel| Edit { range: sel.range(), text: String::new() });
    copied
}

pub fn undo(tab: &mut Tab) -> bool {
    match tab.document.buffer.undo(&tab.view.selections) {
        Some(sels) => tab.view.selections = sels,
        None => return false,
    }
    sync_line_ending(tab);
    true
}

pub fn redo(tab: &mut Tab) -> bool {
    match tab.document.buffer.redo(&tab.view.selections) {
        Some(sels) => tab.view.selections = sels,
        None => return false,
    }
    sync_line_ending(tab);
    true
}

/// Undo・Redo で改行コードの変換を戻した時のため、最初の改行から改行コードを判定し直す（開いた時と同じ規則、O(log n)）。
/// 改行のない文書では、変換で選んだ改行コードを保つ。
fn sync_line_ending(tab: &mut Tab) {
    let buffer = &mut tab.document.buffer;
    if buffer.text().line_count() >= 2 {
        buffer.line_ending = LineEnding::detect(buffer.text());
    }
}

/// 改行コードを文書の改行コードに揃える。
fn normalize_line_endings(text: &str, ending: LineEnding) -> String {
    if !text.contains('\r') && ending == LineEnding::Lf {
        return text.to_owned();
    }
    let unified = text.replace("\r\n", "\n").replace('\r', "\n");
    if ending == LineEnding::Lf { unified } else { unified.replace('\n', ending.as_str()) }
}

#[cfg(test)]
#[path = "editing_tests.rs"]
mod tests;
