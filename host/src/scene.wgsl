struct U {
    mvp: mat4x4<f32>,
    inv_vp: mat4x4<f32>,
    color: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct VO {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) ndc: vec2<f32>,
};

@vertex
fn vs_quad(@builtin(vertex_index) i: u32) -> VO {
    var c = array<vec2<f32>, 6>(
        vec2<f32>(-0.5, -0.5), vec2<f32>(0.5, -0.5), vec2<f32>(0.5, 0.5),
        vec2<f32>(-0.5, -0.5), vec2<f32>(0.5, 0.5), vec2<f32>(-0.5, 0.5));
    let p = c[i];
    var o: VO;
    o.pos = u.mvp * vec4<f32>(p, 0.0, 1.0);
    o.uv = vec2<f32>(p.x + 0.5, 0.5 - p.y);
    o.ndc = vec2<f32>(0.0, 0.0);
    return o;
}

@fragment
fn fs_quad(in: VO) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, in.uv);
    return vec4<f32>(c.rgb * u.color.rgb, c.a * u.color.a);
}

@vertex
fn vs_sky(@builtin(vertex_index) i: u32) -> VO {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    var o: VO;
    o.pos = vec4<f32>(p[i], 0.0, 1.0);
    o.uv = vec2<f32>(0.0, 0.0);
    o.ndc = p[i];
    return o;
}

@fragment
fn fs_sky(in: VO) -> @location(0) vec4<f32> {
    let n = u.inv_vp * vec4<f32>(in.ndc, 0.0, 1.0);
    let f = u.inv_vp * vec4<f32>(in.ndc, 1.0, 1.0);
    let dir = normalize(f.xyz / f.w - n.xyz / n.w);
    let t = clamp(dir.y * 0.5 + 0.5, 0.0, 1.0);
    let top = vec3<f32>(0.05, 0.07, 0.16);
    let mid = vec3<f32>(0.10, 0.12, 0.24);
    let bot = vec3<f32>(0.02, 0.02, 0.05);
    var col = mix(bot, mid, smoothstep(0.0, 0.5, t));
    col = mix(col, top, smoothstep(0.5, 1.0, t));
    // soft horizon glow
    let glow = exp(-abs(dir.y) * 9.0) * 0.10;
    col = col + vec3<f32>(0.15, 0.22, 0.45) * glow;
    // faint floor grid
    if (dir.y < -0.05) {
        let k = 1.6 / -dir.y;
        let gx = abs(fract(dir.x * k) - 0.5);
        let gz = abs(fract(dir.z * k) - 0.5);
        let line = 1.0 - smoothstep(0.0, 0.03 + 0.01 * k * 0.1, min(gx, gz));
        col = col + vec3<f32>(0.10, 0.18, 0.35) * line * exp(-k * 0.05) * 0.5;
    }
    return vec4<f32>(col, 1.0);
}
