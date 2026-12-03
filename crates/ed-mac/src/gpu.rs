//! GPU 資源（デバイス・コマンドキュー・パイプライン）の生成。
//!
//! AppKit が Metal を読み込んだ後に作るので数 ms で済む。ワーカースレッドでの並行生成は
//! フレームワーク読み込みと競合して逆に遅くなったため採用していない（M0 の実測）。

use dispatch2::DispatchData;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::ns_string;
use objc2_metal::{
    MTLBlendFactor, MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice, MTLLibrary, MTLPixelFormat,
    MTLRenderPipelineDescriptor, MTLRenderPipelineState,
};

use crate::startup::mark;

/// build.rs が生成した事前コンパイル済みシェーダ。
static METALLIB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/text.metallib"));

pub struct GpuContext {
    pub device: Retained<ProtocolObject<dyn MTLDevice>>,
    pub queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pub pipeline: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
}

impl GpuContext {
    pub fn new() -> Self {
        let device = MTLCreateSystemDefaultDevice().expect("no Metal device");
        mark(c"metal device");
        let queue = device.newCommandQueue().expect("failed to create Metal command queue");
        let pipeline = build_pipeline(&device);
        mark(c"metal pipeline");
        Self { device, queue, pipeline }
    }
}

fn build_pipeline(device: &ProtocolObject<dyn MTLDevice>) -> Retained<ProtocolObject<dyn MTLRenderPipelineState>> {
    let data = DispatchData::from_static_bytes(METALLIB);
    let library = device.newLibraryWithData_error(&data).expect("embedded metallib must load");
    let vertex = library.newFunctionWithName(ns_string!("text_vertex")).expect("text_vertex missing");
    let fragment = library.newFunctionWithName(ns_string!("text_fragment")).expect("text_fragment missing");

    let descriptor = MTLRenderPipelineDescriptor::new();
    descriptor.setVertexFunction(Some(&vertex));
    descriptor.setFragmentFunction(Some(&fragment));
    // SAFETY: インデックス 0 のカラーアタッチメントは常に存在する。
    let color = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
    color.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
    color.setBlendingEnabled(true);
    // シェーダは乗算済みアルファを出力する。
    color.setSourceRGBBlendFactor(MTLBlendFactor::One);
    color.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    color.setSourceAlphaBlendFactor(MTLBlendFactor::One);
    color.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    device.newRenderPipelineStateWithDescriptor_error(&descriptor).expect("failed to build render pipeline")
}
