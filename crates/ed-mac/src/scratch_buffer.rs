//! M0 用の仮バッファ（`Vec<String>`）と IME の未確定文字列。
//!
//! M1 で ed-core のピースツリーに置き換える。ここでの文書全体の UTF-16 位置計算は
//! 行数に比例する O(n) だが、M0 の固定テキスト（数百行）に限って許容している。

use std::ops::Range;

use crate::utf16::{byte_to_utf16, len_utf16, next_char_boundary, prev_char_boundary, utf16_to_byte};

/// カーソル位置（行番号と、その行内の UTF-8 バイトオフセット）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    pub line: usize,
    pub byte: usize,
}

/// IME の未確定文字列。バッファには入れず、カーソル位置に重ねて表示する。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkedText {
    pub text: String,
    /// 未確定文字列内の選択範囲（変換中の文節）。UTF-16 単位。
    pub selected_utf16: Range<usize>,
}

/// 表示用の1行。未確定文字列があればカーソル位置に挿入済み。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayLine {
    pub text: String,
    /// 未確定文字列の範囲（`text` 内の UTF-8 バイト）。
    pub marked: Option<Range<usize>>,
    /// 変換中の文節の範囲（`text` 内の UTF-8 バイト）。
    pub marked_selected: Option<Range<usize>>,
}

#[derive(Clone, Debug)]
pub struct ScratchBuffer {
    lines: Vec<String>,
    cursor: Cursor,
    marked: Option<MarkedText>,
}

impl ScratchBuffer {
    pub fn new(lines: Vec<String>) -> Self {
        let lines = if lines.is_empty() { vec![String::new()] } else { lines };
        Self { lines, cursor: Cursor::default(), marked: None }
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn cursor(&self) -> Cursor {
        self.cursor
    }

    pub fn marked(&self) -> Option<&MarkedText> {
        self.marked.as_ref()
    }

    /// 表示用の行。範囲外なら `None`。
    pub fn display_line(&self, line: usize) -> Option<DisplayLine> {
        let text = self.lines.get(line)?;
        let marked = self.marked.as_ref().filter(|_| line == self.cursor.line);
        let Some(marked) = marked else {
            return Some(DisplayLine { text: text.clone(), marked: None, marked_selected: None });
        };
        let at = self.cursor.byte;
        let mut spliced = String::with_capacity(text.len() + marked.text.len());
        spliced.push_str(&text[..at]);
        spliced.push_str(&marked.text);
        spliced.push_str(&text[at..]);
        let sel_start = at + utf16_to_byte(&marked.text, marked.selected_utf16.start);
        let sel_end = at + utf16_to_byte(&marked.text, marked.selected_utf16.end);
        Some(DisplayLine {
            text: spliced,
            marked: Some(at..at + marked.text.len()),
            marked_selected: (sel_end > sel_start).then_some(sel_start..sel_end),
        })
    }

    /// キャレットを描く位置（表示行内の UTF-8 バイト）。未確定中は変換文節の末尾。
    pub fn caret_display_byte(&self) -> usize {
        match &self.marked {
            Some(m) => self.cursor.byte + utf16_to_byte(&m.text, m.selected_utf16.end),
            None => self.cursor.byte,
        }
    }

    // ---- UTF-16 の文書座標（NSTextInputClient 用）----

    /// 行頭の文書内 UTF-16 オフセット（改行は1単位）。O(行数)。
    pub fn line_start_utf16(&self, line: usize) -> usize {
        self.lines[..line].iter().map(|l| len_utf16(l) + 1).sum()
    }

    pub fn cursor_utf16(&self) -> usize {
        let c = self.cursor;
        self.line_start_utf16(c.line) + byte_to_utf16(&self.lines[c.line], c.byte)
    }

    /// 文書内 UTF-16 オフセットからカーソル位置へ（範囲外は末尾へ丸める）。
    pub fn cursor_from_utf16(&self, offset: usize) -> Cursor {
        let mut remaining = offset;
        for (line, text) in self.lines.iter().enumerate() {
            let len = len_utf16(text);
            if remaining <= len {
                return Cursor { line, byte: utf16_to_byte(text, remaining) };
            }
            remaining -= len + 1;
        }
        let last = self.lines.len() - 1;
        Cursor { line: last, byte: self.lines[last].len() }
    }

    /// 選択範囲（UTF-16）。M0 は選択なしなので、未確定中は変換文節、それ以外は長さ0。
    pub fn selected_range_utf16(&self) -> Range<usize> {
        let base = self.cursor_utf16();
        match &self.marked {
            Some(m) => base + m.selected_utf16.start..base + m.selected_utf16.end,
            None => base..base,
        }
    }

    pub fn marked_range_utf16(&self) -> Option<Range<usize>> {
        let m = self.marked.as_ref()?;
        let base = self.cursor_utf16();
        Some(base..base + len_utf16(&m.text))
    }

    /// 表示上の文書（未確定文字列を含む）の UTF-16 位置を、表示行と行内バイト位置へ変換する。
    pub fn display_position_from_utf16(&self, offset: usize) -> Cursor {
        let Some((marked, range)) = self.marked.as_ref().zip(self.marked_range_utf16()) else {
            return self.cursor_from_utf16(offset);
        };
        if (range.start..=range.end).contains(&offset) {
            let byte = self.cursor.byte + utf16_to_byte(&marked.text, offset - range.start);
            return Cursor { line: self.cursor.line, byte };
        }
        let doc_offset = if offset > range.end { offset - (range.end - range.start) } else { offset };
        let position = self.cursor_from_utf16(doc_offset);
        let shifted = position.line == self.cursor.line && position.byte >= self.cursor.byte;
        Cursor { byte: position.byte + if shifted { marked.text.len() } else { 0 }, ..position }
    }

    /// 表示行と行内バイト位置を、表示上の文書の UTF-16 位置へ変換する。
    pub fn utf16_from_display_position(&self, line: usize, display_byte: usize) -> usize {
        let line = line.min(self.lines.len() - 1);
        let display = self.display_line(line).map(|d| d.text).unwrap_or_default();
        let marked_len = self.marked.as_ref().map_or(0, |m| len_utf16(&m.text));
        let shift = if line > self.cursor.line { marked_len } else { 0 };
        self.line_start_utf16(line) + shift + byte_to_utf16(&display, display_byte.min(display.len()))
    }

    /// 未確定文字列を含む表示上の文書から、UTF-16 範囲の部分文字列を返す。
    pub fn substring_utf16(&self, range: Range<usize>) -> (String, Range<usize>) {
        let mut out = String::new();
        let mut pos = 0;
        let mut actual: Option<Range<usize>> = None;
        let line_count = self.lines.len();
        for line in 0..line_count {
            let display = self.display_line(line).map(|d| d.text).unwrap_or_default();
            let text_len = len_utf16(&display);
            let has_newline = line + 1 < line_count;
            let line_end = pos + text_len + usize::from(has_newline);
            let start = range.start.max(pos);
            let end = range.end.min(line_end);
            if start < end {
                let text_end = end.min(pos + text_len);
                if start < text_end {
                    let bytes = utf16_to_byte(&display, start - pos)..utf16_to_byte(&display, text_end - pos);
                    out.push_str(&display[bytes]);
                }
                if end > pos + text_len {
                    out.push('\n');
                }
                actual.get_or_insert(start..end).end = end;
            }
            if line_end >= range.end {
                break;
            }
            pos = line_end;
        }
        let actual = actual.unwrap_or(range.start..range.start);
        (out, actual)
    }

    // ---- 編集 ----

    /// 確定文字列の挿入。未確定文字列があれば置き換える。
    pub fn insert_text(&mut self, text: &str, replacement: Option<Range<usize>>) {
        if self.marked.take().is_none()
            && let Some(r) = replacement
        {
            self.delete_range_utf16(r);
        }
        self.insert_at_cursor(text);
    }

    /// 未確定文字列の設定。空文字列なら未確定状態を解除する。
    pub fn set_marked_text(&mut self, text: &str, selected: Range<usize>, replacement: Option<Range<usize>>) {
        if self.marked.is_none()
            && let Some(r) = replacement
        {
            self.delete_range_utf16(r);
        }
        if text.is_empty() {
            self.marked = None;
            return;
        }
        let len = len_utf16(text);
        let selected = selected.start.min(len)..selected.end.min(len);
        self.marked = Some(MarkedText { text: text.to_owned(), selected_utf16: selected });
    }

    /// 未確定文字列をそのまま確定する。
    pub fn unmark_text(&mut self) {
        if let Some(m) = self.marked.take() {
            self.insert_at_cursor(&m.text);
        }
    }

    pub fn delete_backward(&mut self) {
        let Cursor { line, byte } = self.cursor;
        if byte > 0 {
            let start = prev_char_boundary(&self.lines[line], byte);
            self.lines[line].replace_range(start..byte, "");
            self.cursor.byte = start;
        } else if line > 0 {
            let removed = self.lines.remove(line);
            let prev = &mut self.lines[line - 1];
            self.cursor = Cursor { line: line - 1, byte: prev.len() };
            prev.push_str(&removed);
        }
    }

    pub fn delete_forward(&mut self) {
        let Cursor { line, byte } = self.cursor;
        if byte < self.lines[line].len() {
            let end = next_char_boundary(&self.lines[line], byte);
            self.lines[line].replace_range(byte..end, "");
        } else if line + 1 < self.lines.len() {
            let next = self.lines.remove(line + 1);
            self.lines[line].push_str(&next);
        }
    }

    pub fn move_left(&mut self) {
        let Cursor { line, byte } = self.cursor;
        if byte > 0 {
            self.cursor.byte = prev_char_boundary(&self.lines[line], byte);
        } else if line > 0 {
            self.cursor = Cursor { line: line - 1, byte: self.lines[line - 1].len() };
        }
    }

    pub fn move_right(&mut self) {
        let Cursor { line, byte } = self.cursor;
        if byte < self.lines[line].len() {
            self.cursor.byte = next_char_boundary(&self.lines[line], byte);
        } else if line + 1 < self.lines.len() {
            self.cursor = Cursor { line: line + 1, byte: 0 };
        }
    }

    /// 上下移動。M0 では UTF-16 列を保つ簡易版（表示幅は考慮しない）。
    pub fn move_vertical(&mut self, delta: isize) {
        let Cursor { line, byte } = self.cursor;
        let target = line.saturating_add_signed(delta).min(self.lines.len() - 1);
        let column = byte_to_utf16(&self.lines[line], byte);
        self.cursor = Cursor { line: target, byte: utf16_to_byte(&self.lines[target], column) };
    }

    pub fn set_cursor(&mut self, cursor: Cursor) {
        let line = cursor.line.min(self.lines.len() - 1);
        let text = &self.lines[line];
        let byte = utf16_to_byte(text, byte_to_utf16(text, cursor.byte.min(text.len())));
        self.cursor = Cursor { line, byte };
    }

    fn insert_at_cursor(&mut self, text: &str) {
        let Cursor { line, byte } = self.cursor;
        let tail = self.lines[line].split_off(byte);
        let mut parts = text.split('\n');
        let first = parts.next().unwrap_or_default();
        self.lines[line].push_str(first);
        let mut current = line;
        for part in parts {
            current += 1;
            self.lines.insert(current, part.to_owned());
        }
        let end_byte = self.lines[current].len();
        self.lines[current].push_str(&tail);
        self.cursor = Cursor { line: current, byte: end_byte };
    }

    fn delete_range_utf16(&mut self, range: Range<usize>) {
        let start = self.cursor_from_utf16(range.start);
        let end = self.cursor_from_utf16(range.end.max(range.start));
        let tail = self.lines[end.line][end.byte..].to_owned();
        self.lines[start.line].truncate(start.byte);
        self.lines[start.line].push_str(&tail);
        self.lines.drain(start.line + 1..=end.line);
        self.cursor = start;
    }
}

#[cfg(test)]
#[path = "scratch_buffer_tests.rs"]
mod tests;
