//! エディタビューの状態と、描画・座標変換。ObjC クラス（editor_view）から呼ばれる。

use objc2::rc::Retained;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_quartz_core::CAMetalLayer;

use crate::glyph_atlas::AtlasError;
use crate::gpu::GpuContext;
use crate::renderer::Renderer;
use crate::sample_text::sample_lines;
use crate::scene::{self, BACKGROUND, SceneInput, TEXT_LEFT};
use crate::scratch_buffer::ScratchBuffer;
use crate::signpost;
use crate::startup::{StartupClock, mark};
use crate::text_layout::Shaper;
use crate::viewport::Viewport;

pub struct EditorState {
    pub buffer: ScratchBuffer,
    pub viewport: Viewport,
    shaper: Shaper,
    renderer: Option<Renderer>,
    scale: f64,
    view_size: CGSize,
    /// 最初のフレームを出すまで保持し、出したら `None` にする。
    startup: Option<StartupClock>,
}

impl EditorState {
    pub fn new(startup: StartupClock) -> Self {
        let shaper = Shaper::new();
        mark(c"font loaded");
        #[allow(unused_mut)]
        let mut buffer = ScratchBuffer::new(sample_lines());
        #[cfg(debug_assertions)]
        if std::env::var_os(crate::frame_dump::DEMO_MARKED_ENV).is_some() {
            buffer.set_cursor(crate::scratch_buffer::Cursor { line: 1, byte: 6 });
            buffer.set_marked_text("にほんごにゅうりょく", 0..4, None);
        }
        Self {
            buffer,
            viewport: Viewport::new(shaper.line_height),
            shaper,
            renderer: None,
            scale: 1.0,
            view_size: CGSize::new(0.0, 0.0),
            startup: Some(startup),
        }
    }

    pub fn line_height(&self) -> f64 {
        self.shaper.line_height
    }

    pub fn set_view_size(&mut self, size: CGSize) {
        self.view_size = size;
        self.viewport = self.viewport.with_view_height(size.height);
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

    pub fn scroll_by(&mut self, delta_y: f64) {
        self.viewport = self.viewport.scrolled_by(delta_y, self.buffer.line_count());
    }

    pub fn reveal_cursor(&mut self) {
        let line = self.buffer.cursor().line;
        self.viewport = self.viewport.scrolled_to_show(line, self.buffer.line_count());
    }

    /// 1フレーム描く。`layer` は最初の呼び出しで Renderer の生成に使う。
    pub fn render(&mut self, layer: &Retained<CAMetalLayer>) {
        let _frame = signpost::interval(c"frame");
        let scale = self.scale;
        let first = self.startup.is_some();
        let renderer = self.renderer.get_or_insert_with(|| Renderer::new(GpuContext::new(), layer.clone(), scale));
        if first {
            mark(c"renderer ready");
        }
        let input =
            SceneInput { buffer: &self.buffer, viewport: &self.viewport, scale, view_width: self.view_size.width };
        let instances = match scene::build(&mut self.shaper, &mut renderer.atlas, &input) {
            Ok(instances) => instances,
            Err(AtlasError::Full) => {
                renderer.wait_for_gpu();
                renderer.atlas.reset(scale);
                scene::build(&mut self.shaper, &mut renderer.atlas, &input).unwrap_or_default()
            }
        };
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
        renderer.render(drawable_size, BACKGROUND, &instances, on_presented);
        if first {
            mark(c"first frame committed");
        }
    }

    /// 表示上の文書の UTF-16 範囲の先頭行部分を囲む矩形（ビュー座標、y下向き）。
    pub fn rect_for_utf16_range(&mut self, start: usize, end: usize) -> CGRect {
        let from = self.buffer.display_position_from_utf16(start);
        let to = self.buffer.display_position_from_utf16(end.max(start));
        let display = self.buffer.display_line(from.line).map(|d| d.text).unwrap_or_default();
        let layout = self.shaper.layout(&display);
        let x0 = layout.x_for_byte(from.byte);
        let x1 = if to.line == from.line { layout.x_for_byte(to.byte) } else { x0 };
        let top = self.viewport.line_top(from.line);
        CGRect::new(CGPoint::new(TEXT_LEFT + x0, top), CGSize::new((x1 - x0).max(0.0), self.shaper.line_height))
    }

    /// ビュー座標の点にある文字位置（表示上の文書の UTF-16）。
    pub fn utf16_at_point(&mut self, point: CGPoint) -> usize {
        let (line, byte) = self.display_position_at_point(point);
        self.buffer.utf16_from_display_position(line, byte)
    }

    /// ビュー座標の点にある（表示行, 行内バイト位置）。
    pub fn display_position_at_point(&mut self, point: CGPoint) -> (usize, usize) {
        let line = self.viewport.line_at_y(point.y, self.buffer.line_count());
        let display = self.buffer.display_line(line).map(|d| d.text).unwrap_or_default();
        let byte = self.shaper.layout(&display).byte_for_x(point.x - TEXT_LEFT);
        (line, byte)
    }
}
