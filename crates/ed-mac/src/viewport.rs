//! 縦スクロールと可視行の計算（ポイント単位、y は下向き）。

use std::ops::Range;

/// テキスト領域上端の余白（ポイント）。
pub const TOP_PADDING: f64 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// 文書先頭からのスクロール量（ポイント）。
    pub scroll_y: f64,
    pub line_height: f64,
    pub view_height: f64,
}

impl Viewport {
    pub fn new(line_height: f64) -> Self {
        Self { scroll_y: 0.0, line_height, view_height: 0.0 }
    }

    /// スクロール可能な最大値。最終行が画面上端に来るところまで許す。
    pub fn max_scroll(&self, line_count: usize) -> f64 {
        (line_count.saturating_sub(1) as f64 * self.line_height).max(0.0)
    }

    /// スクロール量を範囲内に収めた新しい Viewport を返す。
    pub fn scrolled_by(self, delta_y: f64, line_count: usize) -> Self {
        let scroll_y = (self.scroll_y + delta_y).clamp(0.0, self.max_scroll(line_count));
        Self { scroll_y, ..self }
    }

    pub fn with_view_height(self, view_height: f64) -> Self {
        Self { view_height, ..self }
    }

    /// 少しでも見えている行の範囲。
    pub fn visible_lines(&self, line_count: usize) -> Range<usize> {
        let top = ((self.scroll_y - TOP_PADDING) / self.line_height).floor().max(0.0) as usize;
        let bottom = ((self.scroll_y + self.view_height - TOP_PADDING) / self.line_height).ceil();
        let bottom = (bottom.max(0.0) as usize).min(line_count);
        top.min(bottom)..bottom
    }

    /// 行の上端の y 座標（ビュー座標）。
    pub fn line_top(&self, line: usize) -> f64 {
        TOP_PADDING + line as f64 * self.line_height - self.scroll_y
    }

    /// ビュー座標の y にある行（範囲外は端の行へ丸める）。
    pub fn line_at_y(&self, y: f64, line_count: usize) -> usize {
        let line = ((y + self.scroll_y - TOP_PADDING) / self.line_height).floor().max(0.0) as usize;
        line.min(line_count.saturating_sub(1))
    }

    /// `line` が画面内に収まるようにスクロールした Viewport を返す。
    pub fn scrolled_to_show(self, line: usize, line_count: usize) -> Self {
        let top = TOP_PADDING + line as f64 * self.line_height;
        let bottom = top + self.line_height;
        let scroll_y = if top < self.scroll_y {
            top - TOP_PADDING
        } else if bottom > self.scroll_y + self.view_height {
            bottom - self.view_height
        } else {
            self.scroll_y
        };
        Self { scroll_y: scroll_y.clamp(0.0, self.max_scroll(line_count)), ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport() -> Viewport {
        Viewport::new(20.0).with_view_height(100.0)
    }

    #[test]
    fn visible_lines_cover_partially_visible_rows() {
        let v = viewport();
        assert_eq!(v.visible_lines(1000), 0..5);
        let v = v.scrolled_by(30.0, 1000);
        assert_eq!(v.visible_lines(1000), 1..7);
    }

    #[test]
    fn visible_lines_are_clamped_to_document() {
        assert_eq!(viewport().visible_lines(3), 0..3);
        assert_eq!(viewport().visible_lines(0), 0..0);
    }

    #[test]
    fn scrolling_is_clamped() {
        let v = viewport();
        assert_eq!(v.scrolled_by(-50.0, 10).scroll_y, 0.0);
        assert_eq!(v.scrolled_by(10_000.0, 10).scroll_y, 180.0);
    }

    #[test]
    fn maps_y_to_line() {
        let v = viewport().scrolled_by(40.0, 100);
        assert_eq!(v.line_at_y(0.0, 100), 1);
        assert_eq!(v.line_at_y(-500.0, 100), 0);
        assert_eq!(v.line_at_y(1e6, 100), 99);
        assert_eq!(v.line_top(2), TOP_PADDING);
    }

    #[test]
    fn scrolls_to_show_line_below_and_above() {
        let v = viewport().scrolled_to_show(10, 100);
        assert_eq!(v.scroll_y, TOP_PADDING + 220.0 - 100.0);
        let v = v.scrolled_to_show(0, 100);
        assert_eq!(v.scroll_y, 0.0);
    }
}
