//! プレビュー（Markdown・CSV・TSV）の表示の状態（AppKit 非依存）。プレビューの WebView に何を出しているか・出す途中かを覚え、
//! アクティブなタブが変わるたびに、作り直すか・そのまま出すか・隠すかを決める。
//!
//! 作り直すのは、タブ・内容（`Text` の同一性）・色のどれかが前に作った時と違う時だけ。

use std::path::{Path, PathBuf};

use ed_core::Text;

use crate::csv_preview;
use crate::markdown::{self, PreviewStyle};
use crate::workspace::{Tab, TabId};

/// プレビューの種類（拡張子で決める）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewKind {
    Markdown,
    /// CSV・TSV の表。`delimiter` は欄の区切り。
    Table {
        delimiter: u8,
    },
}

impl PreviewKind {
    /// プレビュー中のステータスバーの左端の文言。
    pub fn previewing_label(self) -> &'static str {
        match self {
            PreviewKind::Markdown => "Markdown プレビュー（読み取り専用）",
            PreviewKind::Table { .. } => "表のプレビュー（読み取り専用）",
        }
    }
}

/// プレビューに切り替えられるファイルなら、その種類（`.md`・`.markdown`・`.csv`・`.tsv`・`.tab`）。
pub fn kind_for(path: Option<&Path>) -> Option<PreviewKind> {
    if markdown::is_markdown(path) {
        return Some(PreviewKind::Markdown);
    }
    let extension = path.and_then(Path::extension).and_then(|e| e.to_str())?;
    csv_preview::delimiter_for(extension).map(|delimiter| PreviewKind::Table { delimiter })
}

/// プレビューに出したいもの。
#[derive(Clone)]
pub struct Wanted {
    pub tab: TabId,
    pub kind: PreviewKind,
    pub text: Text,
    pub style: PreviewStyle,
    /// 文書のフォルダ（相対パスの画像とリンクの起点）。
    pub base_dir: Option<PathBuf>,
}

impl Wanted {
    fn same(&self, other: &Wanted) -> bool {
        self.tab == other.tab
            && self.kind == other.kind
            && self.text.ptr_eq(&other.text)
            && self.style == other.style
            && self.base_dir == other.base_dir
    }
}

/// 次にすること。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewStep {
    /// プレビューを隠す（エディタを出す）。
    Hide,
    /// 作り終えたものを出す。
    Show,
    /// 作っている途中（隠したまま待つ）。
    Wait,
    /// 作り直す（計算用スレッドへ依頼する。届くまで隠す）。
    Render,
}

#[derive(Default)]
pub struct PreviewSync {
    /// 最後に作るよう依頼したもの。
    current: Option<Wanted>,
    /// `current` を WebView が読み終えた。
    loaded: bool,
}

impl PreviewSync {
    /// アクティブなタブに合わせて次にすることを決める。`wanted` が `None` ならプレビューを出さない。
    pub fn step(&mut self, wanted: Option<Wanted>) -> PreviewStep {
        let Some(wanted) = wanted else { return PreviewStep::Hide };
        match &self.current {
            Some(current) if current.same(&wanted) => {
                if self.loaded {
                    PreviewStep::Show
                } else {
                    PreviewStep::Wait
                }
            }
            _ => {
                self.current = Some(wanted);
                self.loaded = false;
                PreviewStep::Render
            }
        }
    }

    /// 計算用スレッドから届いた HTML が、今出したいものか（古い依頼の結果なら捨てる）。
    pub fn is_current(&self, wanted: &Wanted) -> bool {
        self.current.as_ref().is_some_and(|current| current.same(wanted))
    }

    /// 閉じたタブのものなら忘れる（文書の内容を持ち続けないように）。
    pub fn forget_closed(&mut self, is_open: impl Fn(TabId) -> bool) {
        if self.current.as_ref().is_some_and(|current| !is_open(current.tab)) {
            self.current = None;
            self.loaded = false;
        }
    }

    /// WebView が読み終えた。
    pub fn finish_loading(&mut self) {
        if self.current.is_some() {
            self.loaded = true;
        }
    }

    /// 最後に作るよう依頼したもの。
    pub fn current(&self) -> Option<&Wanted> {
        self.current.as_ref()
    }
}

/// タブがプレビューを出すなら、出したいもの。読み込み中・まだ復元していない時は出さない。
pub fn wanted(tab: &Tab, style: &PreviewStyle) -> Option<Wanted> {
    let document = &tab.document;
    let kind = kind_for(document.path.as_deref())?;
    let ready = shows_preview(tab) && !document.loading && document.pending_restore.is_none();
    ready.then(|| Wanted {
        tab: tab.id,
        kind,
        text: document.buffer.text().clone(),
        style: style.clone(),
        base_dir: document.path.as_deref().and_then(|p| p.parent()).map(ToOwned::to_owned),
    })
}

/// タブがエディタの代わりにプレビューを出している（出せない大きさになっていたらエディタに戻す）。
pub fn shows_preview(tab: &Tab) -> bool {
    tab.view.preview && can_preview(tab)
}

/// プレビューに切り替えられるタブか（Markdown は上限より小さい時だけ。CSV・TSV は先頭だけ表にするので大きさを問わない）。
pub fn can_preview(tab: &Tab) -> bool {
    match kind_for(tab.document.path.as_deref()) {
        Some(PreviewKind::Markdown) => tab.document.buffer.text().len() <= markdown::MAX_PREVIEW_BYTES,
        Some(PreviewKind::Table { .. }) => true,
        None => false,
    }
}

/// プレビューのリンクを押した時にすること。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkAction {
    /// ページの中（`#…`）へ移る。
    InPage,
    /// ローカルのファイルをこのエディタのタブで開く（実行できるファイルでも、文字として開くだけ）。
    OpenInEditor,
    /// 既定のアプリ（ブラウザ・メール）で開く。
    OpenElsewhere,
    /// 何もしない（`javascript:` などのスキーム）。
    Ignore,
}

/// リンク先 `target` を押した時にすること。`current` は今のページの URL。
pub fn link_action(target: &str, current: Option<&str>) -> LinkAction {
    let without_fragment = |url: &str| url.split_once('#').map_or(url, |(page, _)| page).to_owned();
    if target.contains('#') && current.is_some_and(|current| without_fragment(target) == without_fragment(current)) {
        return LinkAction::InPage;
    }
    let has_scheme = |scheme: &str| target.get(..scheme.len()).is_some_and(|s| s.eq_ignore_ascii_case(scheme));
    if has_scheme("file:") {
        LinkAction::OpenInEditor
    } else if ["http:", "https:", "mailto:"].into_iter().any(has_scheme) {
        LinkAction::OpenElsewhere
    } else {
        LinkAction::Ignore
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color_scheme::Colors;
    use ed_core::AddBuffer;

    fn wanted_for(tab: u64, text: &Text) -> Option<Wanted> {
        let style = PreviewStyle::from_colors(&Colors::default());
        Some(Wanted {
            tab: TabId::for_tests(tab),
            kind: PreviewKind::Markdown,
            text: text.clone(),
            style,
            base_dir: None,
        })
    }

    #[test]
    fn markdown_csv_and_tsv_files_can_be_previewed() {
        let kind = |path: &str| kind_for(Some(Path::new(path)));
        assert_eq!(kind("/a/README.md"), Some(PreviewKind::Markdown));
        assert_eq!(kind("/a/data.CSV"), Some(PreviewKind::Table { delimiter: b',' }));
        assert_eq!(kind("/a/data.tsv"), Some(PreviewKind::Table { delimiter: b'\t' }));
        assert_eq!(kind("/a/a.txt"), None);
        assert_eq!(kind("csv"), None, "a bare name is not an extension");
        assert_eq!(kind_for(None), None);
    }

    #[test]
    fn links_stay_in_the_page_open_here_or_open_elsewhere() {
        let page = Some("file:///Users/a/docs/");
        assert_eq!(link_action("file:///Users/a/docs/#fn-1", page), LinkAction::InPage);
        assert_eq!(link_action("file:///Users/a/docs/#b", Some("file:///Users/a/docs/#a")), LinkAction::InPage);
        assert_eq!(link_action("file:///Users/a/docs/other.md", page), LinkAction::OpenInEditor);
        assert_eq!(link_action("file:///Users/a/docs/other.md#x", page), LinkAction::OpenInEditor);
        assert_eq!(link_action("https://example.com/#a", page), LinkAction::OpenElsewhere);
        assert_eq!(link_action("HTTP://example.com", None), LinkAction::OpenElsewhere);
        assert_eq!(link_action("mailto:a@example.com", page), LinkAction::OpenElsewhere);
        assert_eq!(link_action("javascript:alert(1)", page), LinkAction::Ignore);
        assert_eq!(link_action("x-apple.systempreferences:", page), LinkAction::Ignore);
    }

    #[test]
    fn renders_once_then_waits_then_shows() {
        let text = Text::from_str("# a", &mut AddBuffer::new());
        let mut sync = PreviewSync::default();
        assert_eq!(sync.step(wanted_for(1, &text)), PreviewStep::Render);
        assert_eq!(sync.step(wanted_for(1, &text)), PreviewStep::Wait);
        assert!(sync.is_current(&wanted_for(1, &text).unwrap()));
        sync.finish_loading();
        assert_eq!(sync.step(wanted_for(1, &text)), PreviewStep::Show);
        assert_eq!(sync.step(None), PreviewStep::Hide);
        assert_eq!(sync.step(wanted_for(1, &text)), PreviewStep::Show, "coming back without changes keeps the page");
    }

    #[test]
    fn another_tab_new_text_or_new_colours_render_again() {
        let mut buffer = AddBuffer::new();
        let text = Text::from_str("# a", &mut buffer);
        let edited = Text::from_str("# a", &mut buffer);
        let mut sync = PreviewSync::default();
        sync.step(wanted_for(1, &text));
        sync.finish_loading();
        assert_eq!(sync.step(wanted_for(2, &text)), PreviewStep::Render, "another tab");
        assert!(!sync.is_current(&wanted_for(1, &text).unwrap()), "the old tab's result is stale");
        sync.finish_loading();
        assert_eq!(sync.step(wanted_for(2, &edited)), PreviewStep::Render, "the content changed");
        sync.finish_loading();
        let mut recoloured = wanted_for(2, &edited).unwrap();
        recoloured.style.dark = !recoloured.style.dark;
        assert_eq!(sync.step(Some(recoloured.clone())), PreviewStep::Render, "the colours changed");
        let mut old_colours = recoloured.clone();
        old_colours.style.dark = !old_colours.style.dark;
        assert!(!sync.is_current(&old_colours), "a result in the old colours is stale");
        let mut moved = recoloured;
        moved.base_dir = Some("/elsewhere".into());
        assert!(!sync.is_current(&moved), "a result for the old folder is stale");
    }

    #[test]
    fn a_closed_tab_is_forgotten() {
        let text = Text::from_str("# a", &mut AddBuffer::new());
        let mut sync = PreviewSync::default();
        sync.step(wanted_for(1, &text));
        sync.forget_closed(|tab| tab == TabId::for_tests(1));
        assert!(sync.current().is_some(), "still open");
        sync.forget_closed(|_| false);
        assert!(sync.current().is_none());
    }
}
