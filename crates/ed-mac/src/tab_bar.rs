//! タイトルバー領域に自前で描くタブバーの配置と当たり判定（座標はビュー座標、y 下向き）。

/// タブバーの高さ（ポイント）。タイトルバーを兼ねる。
pub const TAB_BAR_HEIGHT: f64 = 36.0;
/// 信号機ボタン（閉じる・最小化・拡大）を避ける左余白。
pub const TABS_LEFT: f64 = 80.0;
/// フルスクリーンでは信号機ボタンが隠れるので、タブを左端から並べる。
pub const FULL_SCREEN_TABS_LEFT: f64 = 0.0;
const TABS_RIGHT_PADDING: f64 = 8.0;
/// タブをドラッグ中に、見える範囲の端からこの内側にポインタがあれば、タブ列をその向きへ送り続ける。
pub const AUTOSCROLL_EDGE: f64 = 24.0;
/// タブ1つの幅の既定（設定 `tab_bar_tab_width`）。
pub const DEFAULT_TAB_WIDTH: f64 = 180.0;
/// タブの上下の余白。
pub const TAB_INSET_Y: f64 = 5.0;
/// 閉じるボタン（未保存なら ● を表示）の大きさと右余白。
pub const CLOSE_SIZE: f64 = 16.0;
const CLOSE_RIGHT: f64 = 8.0;
/// 新規タブボタン（＋）の幅。タブ列のすぐ右に置く。
pub const NEW_TAB_WIDTH: f64 = 32.0;
/// タイトル文字列の左余白。
pub const TITLE_LEFT: f64 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabSlot {
    pub x: f64,
    pub width: f64,
}

impl TabSlot {
    /// 閉じるボタンの左上 x。
    pub fn close_x(&self) -> f64 {
        self.x + self.width - CLOSE_RIGHT - CLOSE_SIZE
    }

    pub fn close_y() -> f64 {
        (TAB_BAR_HEIGHT - CLOSE_SIZE) / 2.0
    }

    /// タイトルに使える幅。
    pub fn title_width(&self) -> f64 {
        (self.close_x() - self.x - TITLE_LEFT - 4.0).max(0.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabHit {
    Tab(usize),
    Close(usize),
    /// 新規タブボタン（＋）。
    NewTab,
    /// タブのない部分（ウィンドウのドラッグ・ダブルクリックでズーム）。
    Empty,
}

/// タブ列の左端（フルスクリーンかどうかで変わる）。
pub fn tabs_left(full_screen: bool) -> f64 {
    if full_screen { FULL_SCREEN_TABS_LEFT } else { TABS_LEFT }
}

/// タブ列: 左端・タブ1つの幅（設定 `tab_bar_tab_width`）・横スクロール量。
/// タブは同じ幅で並べ、見える範囲（左端から＋ボタンの手前まで）に収まらない分は横にスクロールして見る。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabStrip {
    pub left: f64,
    pub tab_width: f64,
    pub scroll: f64,
}

impl TabStrip {
    pub fn new(left: f64, tab_width: f64) -> Self {
        Self { left, tab_width, scroll: 0.0 }
    }

    /// タブを見せる範囲の右端（＋ボタンと右余白の分を除く）。
    pub fn visible_right(&self, bar_width: f64) -> f64 {
        (bar_width - TABS_RIGHT_PADDING - NEW_TAB_WIDTH).max(self.left)
    }

    /// スクロールの上限（収まっていれば 0）。
    pub fn max_scroll(&self, count: usize, bar_width: f64) -> f64 {
        let room = self.visible_right(bar_width) - self.left;
        (count as f64 * self.tab_width - room).max(0.0)
    }

    /// スクロール量を範囲に収めたもの。
    pub fn clamped(self, count: usize, bar_width: f64) -> Self {
        Self { scroll: self.scroll.clamp(0.0, self.max_scroll(count, bar_width)), ..self }
    }

    pub fn scrolled_by(self, delta: f64, count: usize, bar_width: f64) -> Self {
        Self { scroll: self.scroll + delta, ..self }.clamped(count, bar_width)
    }

    /// `index` のタブが全部見えるまでスクロールしたもの。
    pub fn revealing(self, index: usize, count: usize, bar_width: f64) -> Self {
        let start = index as f64 * self.tab_width;
        let room = self.visible_right(bar_width) - self.left;
        let scroll = if start < self.scroll {
            start
        } else if start + self.tab_width > self.scroll + room {
            start + self.tab_width - room
        } else {
            self.scroll
        };
        Self { scroll, ..self }.clamped(count, bar_width)
    }

    /// ドラッグ中のタブを x に置いた時の挿入先。x は見える範囲に収めてから使う（隠れた位置へは入れない）。
    pub fn drop_index(&self, count: usize, bar_width: f64, x: f64) -> usize {
        let x = x.clamp(self.left, (self.visible_right(bar_width) - 1.0).max(self.left));
        drop_index(&self.layout(count, bar_width), x)
    }

    /// タブをドラッグ中のポインタ x で、タブ列を送り続ける向き（-1 は左・先頭へ、1 は右・末尾へ）。
    /// 端の近く（`AUTOSCROLL_EDGE` の内側）か外にあり、その向きにまだ送れる時だけ。
    pub fn autoscroll_direction(&self, count: usize, bar_width: f64, x: f64) -> Option<isize> {
        let strip = self.clamped(count, bar_width);
        let right = strip.visible_right(bar_width);
        if x < strip.left + AUTOSCROLL_EDGE && strip.scroll > 0.0 {
            Some(-1)
        } else if x >= right - AUTOSCROLL_EDGE && strip.scroll < strip.max_scroll(count, bar_width) {
            Some(1)
        } else {
            None
        }
    }

    /// 各タブの位置（見える範囲の外にあるものも含む）。
    pub fn layout(&self, count: usize, bar_width: f64) -> Vec<TabSlot> {
        let strip = self.clamped(count, bar_width);
        let width = strip.tab_width.floor();
        (0..count).map(|i| TabSlot { x: strip.left - strip.scroll.round() + i as f64 * width, width }).collect()
    }
}

/// ＋ボタンの左端。タブ列のすぐ右で、タブが溢れていれば見える範囲の右（右端からはみ出さない）。
pub fn new_tab_button_x(slots: &[TabSlot], bar_width: f64, left: f64) -> f64 {
    let after_tabs = slots.last().map_or(left, |s| s.x + s.width);
    after_tabs.min(bar_width - TABS_RIGHT_PADDING - NEW_TAB_WIDTH).max(left)
}

pub fn hit_test(slots: &[TabSlot], bar_width: f64, strip: &TabStrip, x: f64, y: f64) -> TabHit {
    if !(0.0..TAB_BAR_HEIGHT).contains(&y) {
        return TabHit::Empty;
    }
    let plus = new_tab_button_x(slots, bar_width, strip.left);
    if (plus..plus + NEW_TAB_WIDTH).contains(&x) && y >= TAB_INSET_Y {
        return TabHit::NewTab;
    }
    // 見える範囲の外（信号機ボタンの下・＋ボタンの右）に隠れたタブは押せない。
    if !(strip.left..strip.visible_right(bar_width)).contains(&x) {
        return TabHit::Empty;
    }
    let Some(index) = slots.iter().position(|s| (s.x..s.x + s.width).contains(&x)) else {
        return TabHit::Empty;
    };
    let slot = slots[index];
    let close_y = TabSlot::close_y();
    let in_close =
        (slot.close_x()..slot.close_x() + CLOSE_SIZE).contains(&x) && (close_y..close_y + CLOSE_SIZE).contains(&y);
    if in_close { TabHit::Close(index) } else { TabHit::Tab(index) }
}

/// ドラッグ中のタブを x に置いたときの挿入先の位置。
pub fn drop_index(slots: &[TabSlot], x: f64) -> usize {
    let Some(first) = slots.first() else { return 0 };
    let index = ((x - first.x) / first.width).floor().max(0.0) as usize;
    index.min(slots.len() - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f64 = DEFAULT_TAB_WIDTH;

    fn strip() -> TabStrip {
        TabStrip::new(TABS_LEFT, W)
    }

    #[test]
    fn tabs_keep_the_fixed_width() {
        let slots = strip().layout(2, 1000.0);
        assert_eq!(slots[0], TabSlot { x: TABS_LEFT, width: W });
        assert_eq!(slots[1].x, TABS_LEFT + W);
        let many = strip().layout(20, 600.0);
        assert!(many.iter().all(|s| s.width == W), "溢れても縮めない");
        assert_eq!(new_tab_button_x(&many, 600.0, TABS_LEFT), 600.0 - TABS_RIGHT_PADDING - NEW_TAB_WIDTH);
    }

    #[test]
    fn scrolling_stays_within_the_overflow() {
        let bar = 600.0;
        let room = bar - TABS_RIGHT_PADDING - NEW_TAB_WIDTH - TABS_LEFT;
        assert_eq!(strip().max_scroll(2, bar), 0.0, "収まっていればスクロールしない");
        assert_eq!(strip().scrolled_by(50.0, 2, bar).scroll, 0.0);
        let max = 10.0 * W - room;
        assert_eq!(strip().max_scroll(10, bar), max);
        assert_eq!(strip().scrolled_by(1e6, 10, bar).scroll, max);
        assert_eq!(strip().scrolled_by(-5.0, 10, bar).scroll, 0.0);
        let scrolled = strip().scrolled_by(100.0, 10, bar);
        assert_eq!(scrolled.layout(10, bar)[0].x, TABS_LEFT - 100.0);
        // 閉じてタブが減ったら、スクロール量も収まる範囲に戻す。
        assert_eq!(TabStrip { scroll: max, ..strip() }.clamped(3, bar).scroll, 3.0 * W - room);
    }

    #[test]
    fn revealing_brings_the_whole_tab_into_view() {
        let bar = 600.0;
        let room = bar - TABS_RIGHT_PADDING - NEW_TAB_WIDTH - TABS_LEFT;
        let at_end = strip().revealing(9, 10, bar);
        assert_eq!(at_end.scroll, 10.0 * W - room);
        let last = at_end.layout(10, bar)[9];
        assert_eq!(last.x + last.width, TABS_LEFT + room);
        assert_eq!(at_end.revealing(0, 10, bar).scroll, 0.0);
        assert_eq!(at_end.revealing(8, 10, bar).scroll, at_end.scroll, "見えていれば動かさない");
    }

    #[test]
    fn hit_test_finds_tab_close_and_empty_space() {
        let s = strip();
        let slots = s.layout(2, 1000.0);
        assert_eq!(hit_test(&slots, 1000.0, &s, TABS_LEFT + 10.0, 18.0), TabHit::Tab(0));
        let close = slots[1].close_x() + 2.0;
        assert_eq!(hit_test(&slots, 1000.0, &s, close, 18.0), TabHit::Close(1));
        assert_eq!(hit_test(&slots, 1000.0, &s, 10.0, 18.0), TabHit::Empty);
        assert_eq!(hit_test(&slots, 1000.0, &s, 900.0, 18.0), TabHit::Empty);
        let plus = TABS_LEFT + 2.0 * W;
        assert_eq!(new_tab_button_x(&slots, 1000.0, TABS_LEFT), plus);
        assert_eq!(hit_test(&slots, 1000.0, &s, plus + 4.0, 18.0), TabHit::NewTab);
        assert_eq!(hit_test(&slots, 1000.0, &s, TABS_LEFT + 10.0, 50.0), TabHit::Empty);
        assert_eq!(drop_index(&slots, TABS_LEFT + W * 1.5), 1);
        assert_eq!(drop_index(&slots, 0.0), 0);
    }

    #[test]
    fn hidden_tabs_cannot_be_clicked() {
        let s = strip().scrolled_by(W / 2.0, 10, 600.0);
        let slots = s.layout(10, 600.0);
        assert!(slots[0].x < TABS_LEFT);
        assert_eq!(hit_test(&slots, 600.0, &s, TABS_LEFT - 5.0, 18.0), TabHit::Empty, "信号機ボタンの下");
        assert_eq!(hit_test(&slots, 600.0, &s, TABS_LEFT + 5.0, 18.0), TabHit::Tab(0));
        assert_eq!(drop_index(&slots, TABS_LEFT + 5.0), 0);
        // ドラッグで信号機ボタンの下・＋ボタンの右へ持っていっても、見えている端のタブの位置に入る。
        assert_eq!(s.drop_index(10, 600.0, 0.0), 0);
        let right = s.visible_right(600.0);
        let last_visible = slots.iter().rposition(|slot| slot.x < right).unwrap();
        assert_eq!(s.drop_index(10, 600.0, 590.0), last_visible);
        assert_eq!(strip().drop_index(0, 600.0, 300.0), 0, "タブがなくても落ちない");
    }

    #[test]
    fn dragging_to_an_edge_scrolls_only_where_more_tabs_are_hidden() {
        let bar = 600.0;
        let right = strip().visible_right(bar);
        assert_eq!(strip().autoscroll_direction(10, bar, right + 5.0), Some(1), "＋ボタンの上");
        assert_eq!(strip().autoscroll_direction(10, bar, right - 10.0), Some(1), "端の内側");
        assert_eq!(strip().autoscroll_direction(10, bar, TABS_LEFT - 5.0), None, "先頭なので左へは送れない");
        assert_eq!(strip().autoscroll_direction(10, bar, 300.0), None, "真ん中");
        let at_end = strip().revealing(9, 10, bar);
        assert_eq!(at_end.autoscroll_direction(10, bar, TABS_LEFT - 5.0), Some(-1), "信号機ボタンの上");
        assert_eq!(at_end.autoscroll_direction(10, bar, TABS_LEFT + 10.0), Some(-1));
        assert_eq!(at_end.autoscroll_direction(10, bar, right + 5.0), None, "末尾なので右へは送れない");
        assert_eq!(strip().autoscroll_direction(2, bar, right + 5.0), None, "収まっていれば送らない");
    }

    #[test]
    fn full_screen_moves_tabs_to_the_left_edge() {
        let s = TabStrip::new(tabs_left(true), W);
        let slots = s.layout(2, 1000.0);
        assert_eq!(slots[0].x, FULL_SCREEN_TABS_LEFT);
        assert_eq!(hit_test(&slots, 1000.0, &s, 10.0, 18.0), TabHit::Tab(0), "左端もタブ");
        assert_eq!(new_tab_button_x(&[], 1000.0, s.left), s.left);
        assert_eq!(tabs_left(false), TABS_LEFT);
    }
}
