//! Metal 描画: 矩形インスタンスの配列を1回のドローコールで描く。

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_core_foundation::CGSize;
use objc2_metal::{
    MTLClearColor, MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLDevice, MTLDrawable, MTLLoadAction,
    MTLPixelFormat, MTLPrimitiveType, MTLRenderCommandEncoder, MTLRenderPassDescriptor, MTLRenderPipelineState,
    MTLResourceOptions, MTLStoreAction,
};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};

use crate::glyph_atlas::{ATLAS_SIZE, GlyphAtlas};
use crate::gpu::GpuContext;
use crate::startup::mark;

const VERTICES_PER_QUAD: usize = 4;

pub const KIND_SOLID: u32 = 0;
pub const KIND_MASK_GLYPH: u32 = 1;
pub const KIND_COLOR_GLYPH: u32 = 2;

/// シェーダの `Instance` と同じレイアウト（64バイト）。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Instance {
    pub pos: [f32; 2],
    pub size: [f32; 2],
    pub uv_pos: [f32; 2],
    pub uv_size: [f32; 2],
    pub color: [f32; 4],
    pub kind: u32,
    pub _pad: [u32; 3],
}

const _: () = assert!(size_of::<Instance>() == 64);

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Uniforms {
    viewport_size: [f32; 2],
    atlas_size: [f32; 2],
}

pub struct Renderer {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pipeline: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    layer: Retained<CAMetalLayer>,
    pub atlas: GlyphAtlas,
    last_command_buffer: Option<Retained<ProtocolObject<dyn MTLCommandBuffer>>>,
    /// デバッグビルドのみ: 次のフレームの書き出し先。
    #[cfg(debug_assertions)]
    dump_to: Option<std::path::PathBuf>,
}

impl Renderer {
    pub fn new(gpu: GpuContext, layer: Retained<CAMetalLayer>, scale: f64) -> Self {
        let GpuContext { device, queue, pipeline } = gpu;
        layer.setDevice(Some(&device));
        layer.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
        #[cfg(debug_assertions)]
        let dump_to = crate::frame_dump::dump_path();
        #[cfg(debug_assertions)]
        layer.setFramebufferOnly(dump_to.is_none());
        #[cfg(not(debug_assertions))]
        layer.setFramebufferOnly(true);
        layer.setContentsScale(scale);
        let atlas = GlyphAtlas::new(&device, scale);
        Self {
            device,
            queue,
            pipeline,
            layer,
            atlas,
            last_command_buffer: None,
            #[cfg(debug_assertions)]
            dump_to,
        }
    }

    /// 次のフレームまでに GPU がアトラスを読み終えるのを待つ（アトラス作り直し前に使う）。
    pub fn wait_for_gpu(&mut self) {
        if let Some(buffer) = self.last_command_buffer.take() {
            buffer.waitUntilCompleted();
        }
    }

    pub fn set_scale(&mut self, scale: f64) {
        self.layer.setContentsScale(scale);
    }

    /// 1フレーム描いて表示する。`on_presented` は表示された時に任意のスレッドで呼ばれる。
    pub fn render(
        &mut self,
        drawable_size: CGSize,
        clear: [f64; 4],
        instances: &[Instance],
        on_presented: Option<Box<dyn Fn() + 'static>>,
    ) {
        if drawable_size.width < 1.0 || drawable_size.height < 1.0 {
            return;
        }
        self.layer.setDrawableSize(drawable_size);
        let Some(drawable) = self.layer.nextDrawable() else {
            return;
        };
        if on_presented.is_some() {
            mark(c"first drawable acquired");
        }
        let Some(command_buffer) = self.queue.commandBuffer() else {
            return;
        };
        let pass = render_pass(&drawable, clear);
        let Some(encoder) = command_buffer.renderCommandEncoderWithDescriptor(&pass) else {
            return;
        };
        self.encode(&encoder, drawable_size, instances);
        encoder.endEncoding();

        if let Some(callback) = on_presented {
            let block = RcBlock::new(move |_drawable: NonNull<ProtocolObject<dyn MTLDrawable>>| callback());
            // SAFETY: ブロックは Metal 側で保持され、表示時に一度呼ばれる。
            unsafe { drawable.addPresentedHandler(RcBlock::as_ptr(&block)) };
        }
        command_buffer.presentDrawable(ProtocolObject::from_ref(&*drawable));
        command_buffer.commit();
        #[cfg(debug_assertions)]
        if let Some(path) = self.dump_to.take() {
            command_buffer.waitUntilCompleted();
            match crate::frame_dump::write_texture(&drawable.texture(), &path) {
                Ok(()) => eprintln!("[debug] frame written to {}", path.display()),
                Err(e) => eprintln!("[debug] failed to write frame to {}: {e}", path.display()),
            }
        }
        self.last_command_buffer = Some(command_buffer);
    }

    fn encode(&self, encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>, size: CGSize, instances: &[Instance]) {
        if instances.is_empty() {
            return;
        }
        let uniforms = Uniforms {
            viewport_size: [size.width as f32, size.height as f32],
            atlas_size: [ATLAS_SIZE as f32, ATLAS_SIZE as f32],
        };
        let length = size_of_val(instances);
        let bytes = NonNull::from(instances).cast::<c_void>();
        // SAFETY: bytes は length バイトの有効な領域。共有メモリへコピーされる。
        let Some(buffer) = (unsafe {
            self.device.newBufferWithBytes_length_options(bytes, length, MTLResourceOptions::StorageModeShared)
        }) else {
            return;
        };
        encoder.setRenderPipelineState(&self.pipeline);
        // SAFETY: インデックスはシェーダの [[buffer(n)]] / [[texture(0)]] と一致し、
        // uniforms はスタック上の有効な値（setVertexBytes はコピーする）。
        unsafe {
            encoder.setVertexBuffer_offset_atIndex(Some(&buffer), 0, 0);
            encoder.setVertexBytes_length_atIndex(NonNull::from(&uniforms).cast(), size_of::<Uniforms>(), 1);
            encoder.setFragmentTexture_atIndex(Some(self.atlas.texture()), 0);
            encoder.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                VERTICES_PER_QUAD,
                instances.len(),
            );
        }
    }
}

fn render_pass(drawable: &ProtocolObject<dyn CAMetalDrawable>, clear: [f64; 4]) -> Retained<MTLRenderPassDescriptor> {
    let pass = MTLRenderPassDescriptor::renderPassDescriptor();
    // SAFETY: インデックス 0 のカラーアタッチメントは常に存在する。
    let attachment = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
    attachment.setTexture(Some(&drawable.texture()));
    attachment.setLoadAction(MTLLoadAction::Clear);
    attachment.setStoreAction(MTLStoreAction::Store);
    attachment.setClearColor(MTLClearColor { red: clear[0], green: clear[1], blue: clear[2], alpha: clear[3] });
    pass
}
