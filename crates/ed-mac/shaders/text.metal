// テキスト描画用シェーダ。build.rs で事前コンパイルし .metallib をバイナリへ埋め込む。
// 1インスタンス = 1矩形（グリフまたは単色矩形）。三角形ストリップ4頂点で描く。
#include <metal_stdlib>
using namespace metal;

// Rust 側 `renderer::Instance` と同じレイアウト（64バイト）。
struct Instance {
    float2 pos;      // 左上（デバイスピクセル、y下向き）
    float2 size;     // 幅・高さ（デバイスピクセル）
    float2 uv_pos;   // アトラス上の左上（テクセル）
    float2 uv_size;  // アトラス上の幅・高さ（テクセル）
    float4 color;    // 乗算済みでない RGBA
    uint kind;       // 0: 単色矩形, 1: マスクグリフ, 2: カラーグリフ（絵文字）
};

struct Uniforms {
    float2 viewport_size; // デバイスピクセル
    float2 atlas_size;    // テクセル
};

struct VertexOut {
    float4 position [[position]];
    float2 uv;
    float4 color;
    uint kind [[flat]];
};

vertex VertexOut text_vertex(uint vid [[vertex_id]],
                             uint iid [[instance_id]],
                             const device Instance *instances [[buffer(0)]],
                             constant Uniforms &u [[buffer(1)]]) {
    Instance inst = instances[iid];
    float2 corner = float2(float(vid & 1), float((vid >> 1) & 1));
    float2 px = inst.pos + corner * inst.size;
    float2 ndc = float2(px.x / u.viewport_size.x * 2.0 - 1.0,
                        1.0 - px.y / u.viewport_size.y * 2.0);
    VertexOut out;
    out.position = float4(ndc, 0.0, 1.0);
    out.uv = (inst.uv_pos + corner * inst.uv_size) / u.atlas_size;
    out.color = inst.color;
    out.kind = inst.kind;
    return out;
}

fragment float4 text_fragment(VertexOut in [[stage_in]],
                              texture2d<float> atlas [[texture(0)]]) {
    constexpr sampler s(coord::normalized, filter::nearest, address::clamp_to_edge);
    if (in.kind == 0) {
        return float4(in.color.rgb * in.color.a, in.color.a);
    }
    float4 texel = atlas.sample(s, in.uv);
    if (in.kind == 2) {
        return texel; // 乗算済み BGRA をそのまま
    }
    float a = texel.a * in.color.a;
    return float4(in.color.rgb * a, a);
}
