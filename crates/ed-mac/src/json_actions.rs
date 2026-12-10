//! JSON の整形・圧縮のコマンドと、計算用スレッドからの応答の振り分け。

use std::time::Instant;

use ed_core::{Selection, Selections, Text};
use ed_json::{JsonError, Style};
use objc2::{DefinedClass, MainThreadOnly};

use crate::compute_worker::{ComputeRequest, ComputeResponse, ComputeWorker};
use crate::dialogs;
use crate::editor_actions::with_view;
use crate::editor_view::EditorView;
use crate::find::FindResults;
use crate::json_format::{self, Formatted};
use crate::workspace::TabId;

/// 計算用スレッドの応答を受け取る（メインキューから呼ばれる）。
fn deliver(response: ComputeResponse) {
    with_view(|view| view.handle_compute(response));
}

impl EditorView {
    pub(crate) fn compute(&self) -> &ComputeWorker {
        self.ivars().compute.get_or_init(|| ComputeWorker::spawn(deliver))
    }

    fn handle_compute(&self, response: ComputeResponse) {
        match response {
            ComputeResponse::Json { tab, original, base, result } => self.finish_json(tab, &original, base, result),
            ComputeResponse::Searched { tab, generation, text, found } => {
                let results = FindResults { text, matches: found.matches, truncated: found.truncated };
                self.finish_search(tab, generation, results);
            }
            ComputeResponse::Replaced { tab, original, base, replaced } => {
                self.finish_replace_all(tab, original, base, replaced);
            }
            ComputeResponse::Occurrence { tab, text, found, request } => {
                self.finish_occurrence(tab, &text, found, request);
            }
            ComputeResponse::Markdown { wanted, file } => self.finish_preview(&wanted, file),
        }
    }

    /// 選択範囲（なければ文書全体）の JSON を整形・圧縮する（計算用スレッド、1回の Undo で戻る）。
    pub(crate) fn format_json(&self, style: Style) {
        self.cancel_composition();
        let request = {
            let mut state = self.ivars().state.borrow_mut();
            let indent = state.settings.json_indent;
            let Some(tab) = state.writable_tab() else { return };
            let document = &tab.document;
            let text = document.buffer.text().clone();
            let ending = document.buffer.line_ending;
            ComputeRequest::Json {
                tab: tab.id,
                ranges: json_format::target_ranges(&tab.view.selections, text.len()),
                options: json_format::options_for(style, document.path.as_deref(), ending, indent),
                base: document.buffer.next_add_offset(),
                text,
            }
        };
        self.compute().send(request);
    }

    /// 整形の結果。依頼した後に編集されていたら捨てる。誤りならその位置へカーソルを置いて知らせる。
    fn finish_json(&self, tab: TabId, original: &Text, base: u64, result: Result<Formatted, JsonError>) {
        let error = {
            let mut state = self.ivars().state.borrow_mut();
            let Some(target) = state.workspace.tab_mut(tab) else { return };
            let buffer = &mut target.document.buffer;
            if target.document.loading || !buffer.text().ptr_eq(original) {
                return;
            }
            match result {
                Ok(formatted) => {
                    let whole = formatted.ranges.len() == 1 && formatted.text.len() == formatted.ranges[0].len();
                    let selections = if whole {
                        Selections::caret(0)
                    } else {
                        let selected = formatted.ranges.iter().map(|r| Selection::new(r.start, r.end)).collect();
                        Selections::from_vec(selected, 0)
                    };
                    let applied = buffer.replace_all(
                        formatted.segment,
                        base,
                        formatted.text,
                        &target.view.selections,
                        Instant::now(),
                    );
                    if applied {
                        target.view.selections = selections;
                    }
                    None
                }
                Err(error) => {
                    let (line, column) = line_column(buffer.text(), error.offset);
                    target.view.selections = Selections::caret(error.offset.min(buffer.text().len()));
                    Some(format!("{line} 行 {column} 列: {error}"))
                }
            }
        };
        self.after_change(true);
        if let Some(detail) = error {
            dialogs::show_error(self.mtm(), "JSON として読めませんでした", &detail);
        }
    }
}

/// 1 始まりの行と列（列は文字数）。
fn line_column(text: &Text, offset: usize) -> (usize, usize) {
    let offset = offset.min(text.len());
    let line = text.line_of_offset(offset);
    let start = text.line_start(line);
    (line + 1, text.char_count(start..offset) + 1)
}
