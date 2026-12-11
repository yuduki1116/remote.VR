#include <metal_stdlib>
using namespace metal;

struct Uniforms {
    float3x3 rot;      // render-head <- current-head
    float tanDispV;    // vertical half-FOV (tangent) of the display
    float k1;
    float k2;
    float tanRenderH;  // half-FOV (tangent) the PC rendered with
    float tanRenderV;
    float offX;        // lens centre shift (ndc, already signed per eye)
    float offY;
    float eye;         // 0 = left, 1 = right
    float aspect;      // eye viewport width / height
    float pad;
};

struct VOut {
    float4 pos [[position]];
    float2 ndc;
};

vertex VOut vs_main(uint vid [[vertex_id]]) {
    float2 p[3] = { float2(-1.0, -1.0), float2(3.0, -1.0), float2(-1.0, 3.0) };
    VOut o;
    o.pos = float4(p[vid], 0.0, 1.0);
    o.ndc = p[vid];
    return o;
}

// Timewarp + lens pre-distortion in one pass.
fragment float4 fs_main(VOut in [[stage_in]],
                        constant Uniforms &u [[buffer(0)]],
                        texture2d<float> tex [[texture(0)]]) {
    constexpr sampler s(filter::linear, address::clamp_to_edge);
    float2 p = float2((in.ndc.x - u.offX) * u.aspect, in.ndc.y - u.offY);
    float r2 = dot(p, p);
    float f = 1.0 + u.k1 * r2 + u.k2 * r2 * r2;
    float2 t = p * f * u.tanDispV;
    float3 d = normalize(float3(t.x, t.y, -1.0));
    float3 dr = u.rot * d;
    if (dr.z > -1e-3) { return float4(0.0, 0.0, 0.0, 1.0); }
    float2 q = dr.xy / (-dr.z);
    float2 uv = float2(q.x / u.tanRenderH, q.y / u.tanRenderV);
    if (abs(uv.x) > 1.0 || abs(uv.y) > 1.0) { return float4(0.0, 0.0, 0.0, 1.0); }
    float2 tc = float2((uv.x * 0.5 + 0.5) * 0.5 + u.eye * 0.5, 0.5 - uv.y * 0.5);
    return float4(tex.sample(s, tc).rgb, 1.0);
}

// Solid colour used while no video has arrived yet.
fragment float4 fs_idle(VOut in [[stage_in]]) {
    float g = 0.06 + 0.04 * (in.ndc.y * 0.5 + 0.5);
    return float4(g * 0.6, g * 0.7, g * 1.3, 1.0);
}
