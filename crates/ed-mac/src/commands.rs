//! AppKit の標準キーバインド（`doCommandBySelector:` のセレクタ名）を編集コマンドへ対応づける。

use crate::motion::Motion;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditCommand {
    /// カーソル移動。`true` なら選択を広げる。
    Move(Motion, bool),
    /// 選択範囲、なければカーソルから移動先までを削除する。
    Delete(Motion),
    DeleteToLineStart,
    Newline,
    /// Tab: 選択範囲があれば選んだ行のインデントを増やし、なければインデントの文字を入れる。
    InsertTab,
    /// 選んだ行（カーソルのある行）のインデントを1段増やす・減らす。
    Indent,
    Unindent,
    SelectAll,
    /// Esc: 複数カーソルを主カーソル1つに戻し、選択を解除する。
    SingleCaret,
    /// カーソルを動かさずにスクロールする（ページ単位）。
    ScrollPage(bool),
    /// カーソルを動かさずに先頭・末尾へスクロールする（Home / End キー）。
    ScrollToEdge(bool),
}

impl EditCommand {
    /// 文書を書き換えるコマンドか（読み取り専用のタブでは実行しない）。
    pub fn edits(self) -> bool {
        matches!(
            self,
            Self::Delete(_) | Self::DeleteToLineStart | Self::Newline | Self::InsertTab | Self::Indent | Self::Unindent
        )
    }
}

pub fn from_selector(name: &str) -> Option<EditCommand> {
    use EditCommand::*;
    use Motion::*;
    let (base, extend) = match name.strip_suffix("AndModifySelection:") {
        Some(base) => (base, true),
        None => (name.strip_suffix(':').unwrap_or(name), false),
    };
    let motion = match base {
        "moveLeft" | "moveBackward" => Some(Left),
        "moveRight" | "moveForward" => Some(Right),
        "moveUp" => Some(Up),
        "moveDown" => Some(Down),
        "moveWordLeft" | "moveWordBackward" => Some(WordLeft),
        "moveWordRight" | "moveWordForward" => Some(WordRight),
        "moveToLeftEndOfLine" | "moveToBeginningOfLine" | "moveToBeginningOfParagraph" => Some(LineStart),
        "moveToRightEndOfLine" | "moveToEndOfLine" | "moveToEndOfParagraph" => Some(LineEnd),
        "moveToBeginningOfDocument" => Some(DocStart),
        "moveToEndOfDocument" => Some(DocEnd),
        "pageUp" | "moveParagraphBackward" => Some(PageUp),
        "pageDown" | "moveParagraphForward" => Some(PageDown),
        _ => None,
    };
    if let Some(motion) = motion {
        return Some(Move(motion, extend));
    }
    let command = match name {
        "insertNewline:" | "insertLineBreak:" | "insertNewlineIgnoringFieldEditor:" => Newline,
        "insertTab:" | "insertTabIgnoringFieldEditor:" => InsertTab,
        "indent:" => Indent,
        "unindent:" => Unindent,
        "deleteBackward:" | "deleteBackwardByDecomposingPreviousCharacter:" => Delete(Left),
        "deleteForward:" => Delete(Right),
        "deleteWordBackward:" => Delete(WordLeft),
        "deleteWordForward:" => Delete(WordRight),
        "deleteToBeginningOfLine:" | "deleteToBeginningOfParagraph:" => DeleteToLineStart,
        "deleteToEndOfLine:" | "deleteToEndOfParagraph:" => Delete(LineEnd),
        "selectAll:" => SelectAll,
        "cancelOperation:" => SingleCaret,
        "scrollPageUp:" => ScrollPage(false),
        "scrollPageDown:" => ScrollPage(true),
        "scrollToBeginningOfDocument:" => ScrollToEdge(false),
        "scrollToEndOfDocument:" => ScrollToEdge(true),
        _ => return None,
    };
    Some(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_standard_selectors() {
        assert_eq!(from_selector("moveLeft:"), Some(EditCommand::Move(Motion::Left, false)));
        assert_eq!(from_selector("moveWordRightAndModifySelection:"), Some(EditCommand::Move(Motion::WordRight, true)));
        assert_eq!(
            from_selector("moveToEndOfDocumentAndModifySelection:"),
            Some(EditCommand::Move(Motion::DocEnd, true))
        );
        assert_eq!(from_selector("deleteWordBackward:"), Some(EditCommand::Delete(Motion::WordLeft)));
        assert_eq!(from_selector("insertNewline:"), Some(EditCommand::Newline));
        assert_eq!(from_selector("unindent:"), Some(EditCommand::Unindent));
        assert!(EditCommand::Indent.edits());
        assert_eq!(from_selector("noop:"), None);
    }
}
