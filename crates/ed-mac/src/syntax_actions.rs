//! シンタックスハイライトを構文スレッドへ頼み、結果を受け取る。
//!
//! 描く直前（`render_now`）に、アクティブなタブの今の内容と見えている範囲の色がそろっているかを確かめ、
//! なければ頼む（編集・スクロール・タブの切り替え・開き直しのどの経路でも描く前に通るため）。

use ed_syntax::Language;
use objc2::DefinedClass;

use crate::editor_actions::with_view;
use crate::editor_view::EditorView;
use crate::long_line;
use crate::syntax::wanted_ranges;
use crate::syntax_worker::{SyntaxResponse, SyntaxWorker};

/// 構文スレッドの結果が届いた（メインキューから呼ばれる）。描く時に取っていれば何もしない。
fn notify() {
    with_view(|view| {
        if view.receive_syntax() {
            view.request_redraw();
        }
    });
}

impl EditorView {
    fn syntax(&self) -> &SyntaxWorker {
        self.ivars().syntax.get_or_init(|| SyntaxWorker::spawn(notify))
    }

    /// 届いている結果を受け取る。アクティブなタブの色が変わったら true。
    fn receive_syntax(&self) -> bool {
        let Some(worker) = self.ivars().syntax.get() else { return false };
        let mut redraw = false;
        for response in worker.take_responses() {
            redraw |= self.handle_syntax(response);
        }
        redraw
    }

    /// アクティブなタブの見えている範囲の色がなければ頼む。対象外の文書なら色を捨てる。
    pub(crate) fn request_syntax(&self) {
        // 描く直前なので、届いている結果はここで受け取る（描き直しは頼まない）。
        self.receive_syntax();
        let job = {
            let mut state = self.ivars().state.borrow_mut();
            let max_bytes = state.settings.syntax_max_bytes();
            let widths = state.char_widths();
            let text_width = state.geometry().text_area_size().0;
            let tab = state.workspace.active_mut();
            let document = &tab.document;
            let text = document.buffer.text().clone();
            let language = document.path.as_deref().and_then(Language::from_path);
            let busy = document.loading || document.progress.is_some() || document.pending_restore.is_some();
            let Some(language) = language.filter(|_| !busy && !text.is_empty() && text.len() <= max_bytes) else {
                tab.view.syntax.clear();
                return;
            };
            tab.view.syntax.set_language(language);
            tab.view.syntax.follow(&text);
            let viewport = &tab.view.viewport;
            let lines = viewport.visible_lines(text.line_count());
            let xs = viewport.scroll_x..viewport.scroll_x + text_width;
            let wanted = wanted_ranges(&text, lines, viewport.page_lines(), |line| {
                let range = text.line_range(line);
                let chunks = long_line::chunks_in(&text, &range, xs.clone(), widths);
                Some(chunks.first()?.start..chunks.last()?.end)
            });
            let id = tab.id;
            tab.view.syntax.needs_request(&text, &wanted).map(|ranges| (id, language, text, ranges, max_bytes))
        };
        if let Some((tab, language, text, ranges, max_bytes)) = job {
            self.syntax().highlight(tab, language, text, ranges, max_bytes);
        }
    }

    /// デバッグ用: スクロールの1回分（`RIMBLE_DEBUG_ACTIONS` の `scroll=`。上へは負の値）。
    #[cfg(debug_assertions)]
    pub(crate) fn debug_scroll(&self, dy: f64) {
        self.ivars().state.borrow_mut().scroll_by(0.0, dy);
        self.after_change(false);
    }

    fn handle_syntax(&self, response: SyntaxResponse) -> bool {
        {
            let mut state = self.ivars().state.borrow_mut();
            let active = state.workspace.active().id == response.tab;
            let Some(tab) = state.workspace.tab_mut(response.tab) else { return false };
            let current = tab.document.buffer.text().clone();
            tab.view.syntax.receive(response.highlights, &current);
            active
        }
    }
}
