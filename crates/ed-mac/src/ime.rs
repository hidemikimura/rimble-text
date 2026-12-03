//! IME（NSTextInputClient）用の座標変換。
//!
//! AppKit が見る「文書」は、バッファのテキストのカーソル位置に未確定文字列を差し込んだもの。
//! 位置は UTF-16 単位。未確定文字列はバッファに入れず、確定時に初めて挿入する。

use std::ops::Range;

use ed_core::Text;

use crate::utf16::{len_utf16, utf16_to_byte};

/// IME の未確定文字列。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkedText {
    pub text: String,
    /// 未確定文字列内の選択範囲（変換中の文節）。UTF-16 単位。
    pub selected_utf16: Range<usize>,
}

impl MarkedText {
    pub fn new(text: String, selected_utf16: Range<usize>) -> Self {
        let len = len_utf16(&text);
        let selected_utf16 = selected_utf16.start.min(len)..selected_utf16.end.min(len);
        Self { text, selected_utf16 }
    }
}

/// 表示用の1行。未確定文字列があればカーソル位置に挿入済み。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayLine {
    pub text: String,
    /// バッファ上の行頭オフセット。
    pub buffer_start: usize,
    /// 未確定文字列の範囲（`text` 内の UTF-8 バイト）。
    pub marked: Option<Range<usize>>,
    /// 変換中の文節の範囲（`text` 内の UTF-8 バイト）。
    pub marked_selected: Option<Range<usize>>,
}

impl DisplayLine {
    /// バッファ上のオフセット（この行の内容の範囲内）を表示行内のバイト位置へ。
    pub fn display_byte(&self, buffer_offset: usize) -> usize {
        let local = buffer_offset.saturating_sub(self.buffer_start).min(self.buffer_len());
        match &self.marked {
            Some(m) if local >= m.start => local + m.len(),
            _ => local,
        }
    }

    /// 表示行内のバイト位置をバッファ上のオフセットへ（未確定文字列の中は挿入位置へ）。
    pub fn buffer_offset(&self, display_byte: usize) -> usize {
        let local = match &self.marked {
            Some(m) if display_byte >= m.end => display_byte - m.len(),
            Some(m) if display_byte > m.start => m.start,
            _ => display_byte,
        };
        self.buffer_start + local.min(self.buffer_len())
    }

    fn buffer_len(&self) -> usize {
        self.text.len() - self.marked.as_ref().map_or(0, Range::len)
    }
}

/// 未確定文字列を考慮した文書の見え方。
pub struct ImeDocument<'a> {
    pub text: &'a Text,
    /// 未確定文字列を差し込む位置（主カーソル）。
    pub caret: usize,
    pub marked: Option<&'a MarkedText>,
}

impl ImeDocument<'_> {
    pub fn display_line(&self, line: usize) -> DisplayLine {
        let range = self.text.line_range(line);
        let mut text = self.text.slice_to_string(range.clone());
        let caret_line = self.text.line_of_offset(self.caret);
        let Some(marked) = self.marked.filter(|_| caret_line == line) else {
            return DisplayLine { text, buffer_start: range.start, marked: None, marked_selected: None };
        };
        let at = (self.caret - range.start).min(text.len());
        text.insert_str(at, &marked.text);
        let sel_start = at + utf16_to_byte(&marked.text, marked.selected_utf16.start);
        let sel_end = at + utf16_to_byte(&marked.text, marked.selected_utf16.end);
        DisplayLine {
            text,
            buffer_start: range.start,
            marked: Some(at..at + marked.text.len()),
            marked_selected: (sel_end > sel_start).then_some(sel_start..sel_end),
        }
    }

    fn caret_utf16(&self) -> usize {
        self.text.offset_to_utf16(self.caret)
    }

    fn marked_len_utf16(&self) -> usize {
        self.marked.map_or(0, |m| len_utf16(&m.text))
    }

    pub fn marked_range(&self) -> Option<Range<usize>> {
        let m = self.marked?;
        let base = self.caret_utf16();
        Some(base..base + len_utf16(&m.text))
    }

    /// 選択範囲（UTF-16）。未確定中は変換中の文節、それ以外は `selection`（バイト範囲）。
    pub fn selected_range(&self, selection: Range<usize>) -> Range<usize> {
        match self.marked {
            Some(m) => {
                let base = self.caret_utf16();
                base + m.selected_utf16.start..base + m.selected_utf16.end
            }
            None => self.text.offset_to_utf16(selection.start)..self.text.offset_to_utf16(selection.end),
        }
    }

    /// 表示上の文書の UTF-16 位置 → （行, 表示行内バイト位置）。
    pub fn display_position(&self, utf16: usize) -> (usize, usize) {
        if let Some((m, range)) = self.marked.zip(self.marked_range())
            && (range.start..=range.end).contains(&utf16)
        {
            let line = self.text.line_of_offset(self.caret);
            let col = self.caret - self.text.line_start(line);
            return (line, col + utf16_to_byte(&m.text, utf16 - range.start));
        }
        let shifted = match self.marked_range() {
            Some(range) if utf16 > range.end => utf16 - range.len(),
            _ => utf16,
        };
        let offset = self.text.utf16_to_offset(shifted);
        let line = self.text.line_of_offset(offset);
        let display = self.display_line(line);
        (line, display.display_byte(offset))
    }

    /// （行, 表示行内バイト位置） → 表示上の文書の UTF-16 位置。
    pub fn display_utf16(&self, line: usize, display_byte: usize) -> usize {
        let display = self.display_line(line);
        let display_byte = display_byte.min(display.text.len());
        if let Some(m) = &display.marked
            && display_byte > m.start
            && display_byte <= m.end
        {
            return self.caret_utf16() + len_utf16(&display.text[m.start..display_byte]);
        }
        let offset = display.buffer_offset(display_byte);
        let base = self.text.offset_to_utf16(offset);
        let after_marked = display.marked.as_ref().map_or(offset > self.caret, |m| display_byte >= m.end);
        if self.marked.is_some() && after_marked { base + self.marked_len_utf16() } else { base }
    }

    /// 表示上の文書から UTF-16 範囲の文字列を取り出す。戻り値の2つ目は実際に返した範囲。
    pub fn substring(&self, range: Range<usize>) -> (String, Range<usize>) {
        let total = self.text.utf16_len() + self.marked_len_utf16();
        let range = range.start.min(total)..range.end.min(total).max(range.start.min(total));
        let mut out = String::new();
        match (self.marked, self.marked_range()) {
            (Some(m), Some(mr)) => {
                self.push_buffer(&mut out, range.start..range.end.min(mr.start));
                let inner = range.start.max(mr.start)..range.end.min(mr.end);
                if inner.start < inner.end {
                    let local = inner.start - mr.start..inner.end - mr.start;
                    out.push_str(&m.text[utf16_to_byte(&m.text, local.start)..utf16_to_byte(&m.text, local.end)]);
                }
                let after = range.start.max(mr.end)..range.end;
                if after.start < after.end {
                    self.push_buffer(&mut out, after.start - mr.len()..after.end - mr.len());
                }
            }
            _ => self.push_buffer(&mut out, range.clone()),
        }
        (out, range)
    }

    fn push_buffer(&self, out: &mut String, utf16: Range<usize>) {
        if utf16.start >= utf16.end {
            return;
        }
        let start = self.text.utf16_to_offset(utf16.start);
        let end = self.text.utf16_to_offset(utf16.end);
        out.push_str(&self.text.slice_to_string(start..end));
    }
}

#[cfg(test)]
#[path = "ime_tests.rs"]
mod tests;
