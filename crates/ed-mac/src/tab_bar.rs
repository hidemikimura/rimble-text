//! タイトルバー領域に自前で描くタブバーの配置と当たり判定（座標はビュー座標、y 下向き）。

/// タブバーの高さ（ポイント）。タイトルバーを兼ねる。
pub const TAB_BAR_HEIGHT: f64 = 36.0;
/// 信号機ボタン（閉じる・最小化・拡大）を避ける左余白。
pub const TABS_LEFT: f64 = 80.0;
/// フルスクリーンでは信号機ボタンが隠れるので、タブを左端から並べる。
pub const FULL_SCREEN_TABS_LEFT: f64 = 0.0;
const TABS_RIGHT_PADDING: f64 = 8.0;
const MIN_TAB_WIDTH: f64 = 90.0;
const MAX_TAB_WIDTH: f64 = 220.0;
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

/// 各タブの位置。`left` はタブ列の左端（`tabs_left`）。幅は均等割り（＋ボタンの分を除く）で、
/// 上限・下限に収める（溢れた分は右端で切れる）。
pub fn layout(count: usize, bar_width: f64, left: f64) -> Vec<TabSlot> {
    if count == 0 {
        return Vec::new();
    }
    let available = (bar_width - left - TABS_RIGHT_PADDING - NEW_TAB_WIDTH).max(0.0);
    let width = (available / count as f64).clamp(MIN_TAB_WIDTH, MAX_TAB_WIDTH).floor();
    (0..count).map(|i| TabSlot { x: left + i as f64 * width, width }).collect()
}

/// ＋ボタンの左端。タブが溢れていても右端からはみ出さない。
pub fn new_tab_button_x(slots: &[TabSlot], bar_width: f64, left: f64) -> f64 {
    let after_tabs = slots.last().map_or(left, |s| s.x + s.width);
    after_tabs.min(bar_width - TABS_RIGHT_PADDING - NEW_TAB_WIDTH).max(left)
}

pub fn hit_test(slots: &[TabSlot], bar_width: f64, left: f64, x: f64, y: f64) -> TabHit {
    if !(0.0..TAB_BAR_HEIGHT).contains(&y) {
        return TabHit::Empty;
    }
    let plus = new_tab_button_x(slots, bar_width, left);
    if (plus..plus + NEW_TAB_WIDTH).contains(&x) && y >= TAB_INSET_Y {
        return TabHit::NewTab;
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

    #[test]
    fn tabs_share_width_within_limits() {
        let slots = layout(2, 1000.0, TABS_LEFT);
        assert_eq!(slots[0].width, MAX_TAB_WIDTH);
        assert_eq!(slots[1].x, TABS_LEFT + MAX_TAB_WIDTH);
        let slots = layout(20, 1000.0, TABS_LEFT);
        assert_eq!(slots[0].width, MIN_TAB_WIDTH);
        let slots = layout(4, 600.0, TABS_LEFT);
        assert_eq!(slots[0].width, ((600.0 - TABS_LEFT - TABS_RIGHT_PADDING - NEW_TAB_WIDTH) / 4.0_f64).floor());
        let overflowing = layout(20, 1000.0, TABS_LEFT);
        assert_eq!(new_tab_button_x(&overflowing, 1000.0, TABS_LEFT), 1000.0 - TABS_RIGHT_PADDING - NEW_TAB_WIDTH);
    }

    #[test]
    fn hit_test_finds_tab_close_and_empty_space() {
        let slots = layout(2, 1000.0, TABS_LEFT);
        assert_eq!(hit_test(&slots, 1000.0, TABS_LEFT, TABS_LEFT + 10.0, 18.0), TabHit::Tab(0));
        let close = slots[1].close_x() + 2.0;
        assert_eq!(hit_test(&slots, 1000.0, TABS_LEFT, close, 18.0), TabHit::Close(1));
        assert_eq!(hit_test(&slots, 1000.0, TABS_LEFT, 10.0, 18.0), TabHit::Empty);
        assert_eq!(hit_test(&slots, 1000.0, TABS_LEFT, 900.0, 18.0), TabHit::Empty);
        let plus = TABS_LEFT + 2.0 * MAX_TAB_WIDTH;
        assert_eq!(new_tab_button_x(&slots, 1000.0, TABS_LEFT), plus);
        assert_eq!(hit_test(&slots, 1000.0, TABS_LEFT, plus + 4.0, 18.0), TabHit::NewTab);
        assert_eq!(hit_test(&slots, 1000.0, TABS_LEFT, TABS_LEFT + 10.0, 50.0), TabHit::Empty);
        assert_eq!(drop_index(&slots, TABS_LEFT + MAX_TAB_WIDTH * 1.5), 1);
        assert_eq!(drop_index(&slots, 0.0), 0);
    }

    #[test]
    fn full_screen_moves_tabs_to_the_left_edge() {
        let left = tabs_left(true);
        let slots = layout(2, 1000.0, left);
        assert_eq!(slots[0].x, FULL_SCREEN_TABS_LEFT);
        assert_eq!(hit_test(&slots, 1000.0, left, 10.0, 18.0), TabHit::Tab(0), "左端もタブ");
        assert_eq!(new_tab_button_x(&[], 1000.0, left), left);
        assert_eq!(tabs_left(false), TABS_LEFT);
    }
}
