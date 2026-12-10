//! エディタビューの状態（タブ群・シェイパー・描画器）と、それに対する操作。ObjC クラスから呼ばれる。
//!
//! AppKit に触る処理（クリップボード・パネル・アラート）は editor_view 側で行い、ここは持たない。

use std::time::Instant;

use ed_core::{EditKind, Selection, Selections};
use objc2::rc::Retained;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_quartz_core::CAMetalLayer;

use crate::commands::EditCommand;
use crate::config_files;
use crate::editing;
use crate::find::FindSession;
use crate::glyph_atlas::{AtlasError, GlyphAtlas};
use crate::gpu::GpuContext;
use crate::ime::{DisplayLine, ImeDocument, MarkedText};
use crate::long_line;
use crate::metrics::CoreTextMetrics;
use crate::motion::{self, MoveContext};
use crate::palette::PaletteState;
use crate::renderer::Renderer;
use crate::scene::{self, Geometry, Painter, TEXT_TOP};
use crate::settings::Settings;
use crate::signpost;
use crate::startup::{StartupClock, mark};
use crate::tab_bar::TabStrip;
use crate::text_layout::{FontSpec, Shaper};
use crate::workspace::{Tab, Workspace};

pub struct EditorState {
    pub workspace: Workspace,
    shaper: Shaper,
    renderer: Option<Renderer>,
    scale: f64,
    view_size: CGSize,
    /// 数字1文字の幅（行番号の溝の幅に使う）。
    digit_width: f64,
    /// 直前のフレームでの可視行の最大幅（横スクロールの上限）。
    content_width: f64,
    /// 最初のフレームを出すまで保持し、出したら `None` にする。
    startup: Option<StartupClock>,
    /// キー入力から描画までの区間（Instruments で入力遅延を見る）。
    input_latency: Option<signpost::Interval>,
    /// ステータスバーの上に開いているパネル（検索バー）の高さ。
    panel_height: f64,
    /// 検索バーの状態（ウィンドウで1つ。結果はタブごとに `View::find`）。
    pub find: FindSession,
    /// 開いているコマンドパレット。
    pub palette: Option<PaletteState>,
    /// 今の設定（起動直後は既定の値。I/O スレッドで読んだら `apply_settings` で差し替える）。
    pub settings: Settings,
    /// Tab キーで入れる文字列（設定の `tab_size`・`translate_tabs_to_spaces` から作る）。
    indent: String,
    /// ⌘D の「次の出現」の検索待ちと、その間に押された分。
    pub occurrence: crate::multi_cursor::OccurrenceQueue,
    /// 今の配色（起動直後は組み込みの暗い配色。設定と一緒に I/O スレッドで作ったものに差し替える）。
    pub colors: crate::color_scheme::Colors,
    /// ウィンドウがフルスクリーンか（信号機ボタンが隠れるのでタブを左に詰める）。
    pub full_screen: bool,
    /// 直前の編集コマンドを断った（インデントする行が多すぎる）。ビューが警告音を鳴らす。
    refused: bool,
    /// Markdown のプレビューの WebView に出しているもの。
    pub preview: crate::preview::PreviewSync,
    /// タブ列の横スクロール量（描く時に範囲へ収める）。
    tab_scroll: f64,
    /// 最後にアクティブなタブを見えるようにした時の（タブ・ウィンドウの幅・タブの幅）。変わったら送り直す。
    tab_revealed: Option<(crate::workspace::TabId, f64, f64)>,
}

impl EditorState {
    pub fn new(startup: StartupClock) -> Self {
        let shaper = Shaper::new(&FontSpec::default());
        mark(c"font loaded");
        let digit_width = shaper.cell_width;
        #[allow(unused_mut)]
        let mut workspace = Workspace::new(shaper.line_height);
        #[cfg(debug_assertions)]
        if std::env::var_os(crate::frame_dump::DEMO_MARKED_ENV).is_some() {
            crate::frame_dump::fill_demo(workspace.active_mut());
        }
        #[cfg(debug_assertions)]
        crate::frame_dump::type_debug_text(workspace.active_mut());
        Self {
            workspace,
            shaper,
            renderer: None,
            scale: 1.0,
            view_size: CGSize::new(0.0, 0.0),
            digit_width,
            content_width: 0.0,
            startup: Some(startup),
            input_latency: None,
            panel_height: 0.0,
            find: FindSession::default(),
            palette: None,
            occurrence: Default::default(),
            colors: Default::default(),
            full_screen: false,
            settings: Settings::default(),
            indent: Settings::default().indent_unit(),
            refused: false,
            preview: Default::default(),
            tab_scroll: 0.0,
            tab_revealed: None,
        }
    }

    /// プレビューについて次にすること。パレットを開いている間は隠す（パレットの一覧は WebView の下に描くため）。
    pub fn preview_step(&mut self) -> crate::preview::PreviewStep {
        let tabs = self.workspace.tabs();
        self.preview.forget_closed(|id| tabs.iter().any(|tab| tab.id == id));
        let style = crate::markdown::PreviewStyle::from_colors(&self.colors);
        let wanted = self.palette.is_none().then(|| crate::preview::wanted(self.workspace.active(), &style)).flatten();
        self.preview.step(wanted)
    }

    pub fn line_height(&self) -> f64 {
        self.shaper.line_height
    }

    /// 長大行の塊の横位置の見積もりに使う文字の幅。
    pub fn char_widths(&self) -> crate::long_line::CharWidths {
        self.shaper.char_widths()
    }

    pub fn geometry(&self) -> Geometry {
        let lines = self.workspace.active().document.buffer.text().line_count();
        Geometry::new(self.view_size.width, self.view_size.height, lines, self.digit_width)
            .with_panel(self.panel_height)
            .with_tabs(self.tab_strip())
    }

    /// タブ列（スクロール量はタブの数とビューの幅に収めたもの）。
    pub fn tab_strip(&self) -> TabStrip {
        let left = crate::tab_bar::tabs_left(self.full_screen);
        let strip = TabStrip { left, tab_width: self.settings.tab_bar_tab_width, scroll: self.tab_scroll };
        strip.clamped(self.workspace.tabs().len(), self.view_size.width)
    }

    /// タブ列を横にスクロールする（タブバーの上でのホイール・トラックパッド）。
    /// タブが収まっていてスクロールできなければ `false`（テキストをスクロールする）。
    pub fn scroll_tabs_by(&mut self, delta: f64) -> bool {
        let (count, width) = (self.workspace.tabs().len(), self.view_size.width);
        let strip = self.tab_strip();
        if strip.max_scroll(count, width) <= 0.0 {
            return false;
        }
        self.tab_scroll = strip.scrolled_by(delta, count, width).scroll;
        true
    }

    /// ドラッグ中のタブ `from` を x の位置へ動かし、動かした先の位置を返す。x は見える範囲に収めてから使い、
    /// 動かしたタブが見えるまで送る（端へ持っていくと、少しずつ送りながら並べ替えられる）。
    pub fn drag_tab_to(&mut self, from: usize, x: f64) -> usize {
        let to = self.tab_strip().drop_index(self.workspace.tabs().len(), self.view_size.width, x);
        self.workspace.move_tab(from, to);
        self.tab_revealed = None;
        to
    }

    /// ドラッグ中のタブを端へ持っていった時の自動スクロールの1段: タブを `direction` へ1つ動かし、
    /// 見えるまで送る（隠れていた隣のタブが1つ見えてくる）。送れなければ `None`。
    pub fn autoscroll_dragged_tab(&mut self, from: usize, x: f64) -> Option<usize> {
        let count = self.workspace.tabs().len();
        let direction = self.tab_strip().autoscroll_direction(count, self.view_size.width, x)?;
        let to = from.saturating_add_signed(direction).min(count.saturating_sub(1));
        self.workspace.move_tab(from, to);
        self.tab_revealed = None;
        Some(to)
    }

    /// アクティブなタブ・ウィンドウの幅・タブの幅のどれかが変わっていたら、アクティブなタブが全部見えるまで
    /// タブ列をスクロールする。変わっていなければ範囲に収めるだけ（ホイールで送った位置を保つ）。
    fn reveal_active_tab(&mut self) {
        let key = (self.workspace.active().id, self.view_size.width, self.settings.tab_bar_tab_width);
        if self.tab_revealed == Some(key) {
            self.tab_scroll = self.tab_strip().scroll;
            return;
        }
        self.tab_revealed = Some(key);
        let (index, count) = (self.workspace.active_index(), self.workspace.tabs().len());
        self.tab_scroll = self.tab_strip().revealing(index, count, self.view_size.width).scroll;
    }

    pub fn set_view_size(&mut self, size: CGSize) {
        self.view_size = size;
        self.sync_viewports();
    }

    /// 溝の幅（行数の桁数）が変わるとテキスト領域の幅も変わるので、描画前に揃える。
    fn sync_viewports(&mut self) {
        let (width, height) = self.geometry().text_area_size();
        self.workspace.set_view_size(width, height);
    }

    /// 検索バーを開閉した時。テキスト領域の高さが変わる。
    pub fn set_panel_height(&mut self, height: f64) {
        self.panel_height = height;
        self.sync_viewports();
    }

    pub fn set_scale(&mut self, scale: f64) {
        if (scale - self.scale).abs() < f64::EPSILON {
            return;
        }
        self.scale = scale;
        if let Some(renderer) = &mut self.renderer {
            renderer.wait_for_gpu();
            renderer.set_scale(scale);
            renderer.atlas.reset(scale);
        }
    }

    pub fn begin_input(&mut self) {
        self.input_latency.get_or_insert_with(|| signpost::interval(c"input to frame"));
    }

    pub fn scroll_by(&mut self, delta_x: f64, delta_y: f64) {
        let content_width = self.content_width;
        let tab = self.workspace.active_mut();
        let lines = tab.document.buffer.text().line_count();
        let viewport = tab.view.viewport.scrolled_by(delta_y, lines);
        tab.view.viewport = viewport.scrolled_x_by(delta_x, content_width);
    }

    /// 主カーソルが見えるように縦横にスクロールする。
    pub fn reveal_cursor(&mut self) {
        self.sync_viewports();
        let tab = self.workspace.active();
        let text = tab.document.buffer.text();
        let head = tab.view.selections.primary().head;
        let line = text.line_of_offset(head);
        let display = ImeDocument { text, caret: head, marked: tab.view.marked.as_ref() }.display_at(line, head);
        let lines = text.line_count();
        let x = self.x_in_line(line, &display, display.display_byte(head));
        let tab = self.workspace.active_mut();
        tab.view.viewport = tab.view.viewport.scrolled_to_show(line, lines).scrolled_to_show_x(x);
    }

    // ---- 編集 ----

    /// 編集コマンドを実行する。戻り値はカーソルを見える位置へスクロールすべきか。
    pub fn apply(&mut self, command: EditCommand, now: Instant) -> bool {
        if command.edits() && self.writable_tab().is_none() {
            return false;
        }
        let Self { workspace, shaper, indent, settings, refused, .. } = self;
        let tab = workspace.active_mut();
        let mut metrics = CoreTextMetrics { shaper };
        match command {
            EditCommand::Move(motion, extend) => {
                tab.document.buffer.break_undo_group();
                let text = tab.document.buffer.text().clone();
                let page_lines = tab.view.viewport.page_lines();
                let mut ctx = MoveContext { text: &text, metrics: &mut metrics, page_lines };
                tab.view.selections = ctx.move_all(&tab.view.selections, motion, extend);
            }
            EditCommand::Delete(motion) => editing::delete(tab, motion, &mut metrics, now),
            EditCommand::DeleteToLineStart => editing::delete_to_line_start(tab, now),
            EditCommand::Newline => editing::insert_newline(tab, now),
            EditCommand::InsertTab if tab.view.selections.iter().all(Selection::is_empty) => {
                editing::type_text(tab, indent, now)
            }
            EditCommand::InsertTab | EditCommand::Indent | EditCommand::Unindent => {
                let increase = command != EditCommand::Unindent;
                *refused = !editing::change_indent(tab, increase, indent, settings.tab_size, now);
            }
            EditCommand::SelectAll => tab.view.selections = motion::select_all(tab.document.buffer.text()),
            EditCommand::SingleCaret => {
                let head = tab.view.selections.primary().head;
                tab.view.selections = Selections::caret(head);
            }
            EditCommand::ScrollPage(down) => {
                let delta = tab.view.viewport.page_lines() as f64 * tab.view.viewport.line_height;
                let lines = tab.document.buffer.text().line_count();
                tab.view.viewport = tab.view.viewport.scrolled_by(if down { delta } else { -delta }, lines);
                return false;
            }
            EditCommand::ScrollToEdge(end) => {
                let lines = tab.document.buffer.text().line_count();
                tab.view.viewport = tab.view.viewport.scrolled_by(if end { f64::MAX } else { f64::MIN }, lines);
                return false;
            }
        }
        true
    }

    /// 直前の `apply` が編集を断ったか（読むと戻る）。
    pub fn take_refused(&mut self) -> bool {
        std::mem::take(&mut self.refused)
    }

    /// 設定を差し替える。フォントが変わったらシェイパーを作り直し、グリフのアトラスと行の高さを合わせる。
    /// 指定のフォントが見つからなかったら `false`。
    pub fn apply_settings(&mut self, settings: Settings) -> bool {
        self.indent = settings.indent_unit();
        let spec = FontSpec { face: settings.font_face.clone(), size: settings.font_size, tab_size: settings.tab_size };
        let old = &self.settings;
        let font_changed = (&old.font_face, old.font_size, old.tab_size) != (&spec.face, spec.size, spec.tab_size);
        self.settings = settings;
        if font_changed {
            self.shaper = Shaper::new(&spec);
            self.digit_width = self.shaper.cell_width;
            self.workspace.set_line_height(self.shaper.line_height);
            if let Some(renderer) = &mut self.renderer {
                renderer.atlas.reset(self.scale);
            }
        }
        !self.shaper.missing_face
    }

    /// 選択などを操作できるアクティブタブ（読み込み中と Markdown のプレビュー中は `None`）。
    pub fn editable_tab(&mut self) -> Option<&mut Tab> {
        let tab = self.workspace.active_mut();
        (!tab.document.loading && !crate::preview::shows_preview(tab)).then_some(tab)
    }

    /// 書き換えられるアクティブタブ（読み込み中と、既定の設定などの読み取り専用のファイルは `None`）。
    pub fn writable_tab(&mut self) -> Option<&mut Tab> {
        let tab = self.editable_tab()?;
        let read_only = tab.document.path.as_deref().is_some_and(config_files::is_read_only);
        (!read_only).then_some(tab)
    }

    /// 編集可能なアクティブタブのビューと、その文書でのカーソル移動の文脈を `f` に渡す（複数カーソルの操作）。
    pub fn with_motion<R>(
        &mut self,
        f: impl FnOnce(&mut crate::workspace::View, &mut MoveContext<'_, CoreTextMetrics<'_>>) -> R,
    ) -> Option<R> {
        let Self { workspace, shaper, .. } = self;
        let tab = workspace.active_mut();
        if tab.document.loading || crate::preview::shows_preview(tab) {
            return None;
        }
        tab.document.buffer.break_undo_group();
        let text = tab.document.buffer.text().clone();
        let page_lines = tab.view.viewport.page_lines();
        let mut metrics = CoreTextMetrics { shaper };
        let mut ctx = MoveContext { text: &text, metrics: &mut metrics, page_lines };
        Some(f(&mut tab.view, &mut ctx))
    }

    /// ビュー座標の点の（行, 行頭からの x）。矩形選択の起点と現在位置に使う。
    pub fn line_and_x_at_point(&mut self, point: CGPoint) -> (usize, f64) {
        let left = self.geometry().text_left();
        let tab = self.workspace.active();
        let lines = tab.document.buffer.text().line_count();
        let line = tab.view.viewport.line_at_y(point.y - TEXT_TOP, lines);
        (line, (point.x - left + tab.view.viewport.scroll_x).max(0.0))
    }

    // ---- IME（NSTextInputClient）----

    fn ime_document(&self) -> ImeDocument<'_> {
        let tab = self.workspace.active();
        ImeDocument {
            text: tab.document.buffer.text(),
            caret: tab.view.selections.primary().head,
            marked: tab.view.marked.as_ref(),
        }
    }

    /// 確定文字列の挿入。未確定文字列があればそれを置き換える。
    pub fn insert_text(&mut self, text: &str, replacement: Option<std::ops::Range<usize>>, now: Instant) {
        let Some(tab) = self.writable_tab() else { return };
        if tab.view.marked.take().is_none()
            && let Some(range) = replacement
        {
            select_utf16(tab, range);
        }
        editing::type_text(tab, text, now);
    }

    /// 未確定文字列の設定。変換開始時に選択範囲があれば先に消す。空文字列なら未確定状態を解除する。
    pub fn set_marked_text(
        &mut self,
        text: &str,
        selected: std::ops::Range<usize>,
        replacement: Option<std::ops::Range<usize>>,
        now: Instant,
    ) {
        let Some(tab) = self.writable_tab() else { return };
        if tab.view.marked.is_none() {
            if let Some(range) = replacement {
                select_utf16(tab, range);
            }
            if tab.view.selections.iter().any(|s| !s.is_empty()) {
                tab.view.selections = tab.document.buffer.insert(&tab.view.selections, "", EditKind::Other, now);
            }
        }
        tab.view.marked = (!text.is_empty()).then(|| MarkedText::new(text.to_owned(), selected));
    }

    /// 未確定文字列をそのまま確定する。
    pub fn unmark_text(&mut self, now: Instant) {
        let Some(tab) = self.writable_tab() else { return };
        if let Some(marked) = tab.view.marked.take() {
            editing::type_text(tab, &marked.text, now);
        }
    }

    pub fn has_marked_text(&self) -> bool {
        self.workspace.active().view.marked.is_some()
    }

    pub fn selected_range_utf16(&self) -> std::ops::Range<usize> {
        let selection = self.workspace.active().view.selections.primary().range();
        self.ime_document().selected_range(selection)
    }

    pub fn marked_range_utf16(&self) -> Option<std::ops::Range<usize>> {
        self.ime_document().marked_range()
    }

    pub fn substring_utf16(&self, range: std::ops::Range<usize>) -> (String, std::ops::Range<usize>) {
        self.ime_document().substring(range)
    }

    /// 表示上の文書の UTF-16 範囲の先頭行部分を囲む矩形（ビュー座標、y 下向き）。
    pub fn rect_for_utf16_range(&mut self, start: usize, end: usize) -> CGRect {
        let (from_line, from, from_byte) = self.ime_document().display_position(start);
        let (to_line, to, to_byte) = self.ime_document().display_position(end.max(start));
        let x0 = self.x_in_line(from_line, &from, from_byte);
        let x1 = if to_line == from_line { self.x_in_line(to_line, &to, to_byte) } else { x0 };
        let viewport = self.workspace.active().view.viewport;
        let left = self.geometry().text_left() - viewport.scroll_x;
        let top = TEXT_TOP + viewport.line_top(from_line);
        CGRect::new(CGPoint::new(left + x0, top), CGSize::new((x1 - x0).max(0.0), self.shaper.line_height))
    }

    /// ビュー座標の点にある文字位置（表示上の文書の UTF-16）。
    pub fn utf16_at_point(&mut self, point: CGPoint) -> usize {
        let (display, byte) = self.display_at_point(point);
        self.ime_document().display_utf16(&display, byte)
    }

    /// ビュー座標の点にある（表示行の塊, 塊内のバイト位置）。
    fn display_at_point(&mut self, point: CGPoint) -> (DisplayLine, usize) {
        let x = point.x - self.geometry().text_left();
        let widths = self.shaper.char_widths();
        let tab = self.workspace.active();
        let text = tab.document.buffer.text();
        let line = tab.view.viewport.line_at_y(point.y - TEXT_TOP, text.line_count());
        let x = x + tab.view.viewport.scroll_x;
        let range = text.line_range(line);
        let span = long_line::chunk_at_x(text, &range, x, widths);
        let span_x = long_line::span_x(text, range.start, span.start, widths);
        let doc = ImeDocument { text, caret: tab.view.selections.primary().head, marked: tab.view.marked.as_ref() };
        let display = doc.display_span(&range, span);
        let byte = self.shaper.layout(&display.text).byte_for_x(x - span_x);
        (display, byte)
    }

    /// 表示行の塊 `display` 内のバイト位置の、行頭からの x（長大行では塊の位置が概算）。
    fn x_in_line(&mut self, line: usize, display: &DisplayLine, byte: usize) -> f64 {
        let text = self.workspace.active().document.buffer.text();
        let span_x = long_line::span_x(text, text.line_start(line), display.buffer_start, self.shaper.char_widths());
        span_x + self.shaper.layout(&display.text).x_for_byte(byte)
    }

    /// ビュー座標の点にあるバッファ上のオフセット（未確定文字列は無視）。
    pub fn offset_at_point(&mut self, point: CGPoint) -> usize {
        let (display, byte) = self.display_at_point(point);
        display.buffer_offset(byte)
    }

    // ---- 描画 ----

    /// 1フレーム描く。`layer` は最初の呼び出しで Renderer の生成に使う。
    pub fn render(&mut self, layer: &Retained<CAMetalLayer>) {
        let _frame = signpost::interval(c"frame");
        self.sync_viewports();
        self.reveal_active_tab();
        let scale = self.scale;
        let geometry = self.geometry();
        let first = self.startup.is_some();
        let renderer = self.renderer.get_or_insert_with(|| Renderer::new(GpuContext::new(), layer.clone(), scale));
        if first {
            mark(c"renderer ready");
        }
        let (shaper, workspace, palette, colors) =
            (&mut self.shaper, &self.workspace, self.palette.as_ref(), &self.colors);
        let mut build = |atlas: &mut GlyphAtlas| {
            let mut painter = Painter { out: Vec::new(), shaper: &mut *shaper, atlas, scale, geometry, colors };
            scene::build(&mut painter, workspace, palette).map(|width| (painter.out, width))
        };
        let (instances, width) = match build(&mut renderer.atlas) {
            Ok(frame) => frame,
            Err(AtlasError::Full) => {
                renderer.wait_for_gpu();
                renderer.atlas.reset(scale);
                build(&mut renderer.atlas).unwrap_or_default()
            }
        };
        self.content_width = width;
        if first {
            mark(c"scene built");
        }
        let drawable_size = CGSize::new(self.view_size.width * scale, self.view_size.height * scale);
        let on_presented = self.startup.take().map(|clock| {
            Box::new(move || {
                signpost::event(c"first frame presented");
                clock.report_first_frame();
            }) as Box<dyn Fn()>
        });
        let background = self.colors.background.map(f64::from);
        renderer.render(drawable_size, background, &instances, on_presented);
        self.input_latency = None;
        if first {
            mark(c"first frame committed");
        }
    }
}

/// 表示上の文書の UTF-16 範囲（未確定文字列なし）を選択する。
fn select_utf16(tab: &mut Tab, range: std::ops::Range<usize>) {
    let text = tab.document.buffer.text();
    let start = text.utf16_to_offset(range.start);
    let end = text.utf16_to_offset(range.end.max(range.start));
    tab.view.selections = Selections::single(Selection::new(start, end));
}
