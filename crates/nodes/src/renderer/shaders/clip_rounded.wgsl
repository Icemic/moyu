struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) stage_pos: vec2<f32>,
};

struct MVPMatrix {
    mvp: mat4x4<f32>,
};

@group(0) @binding(0)
var<uniform> mvp: MVPMatrix;

struct RoundedClipParams {
    rect_pos: vec2<f32>,
    rect_size: vec2<f32>,
    // Inverse 2x2 linear part of global_transform: (inv_a, inv_b, inv_c, inv_d).
    inv_xform_0: vec4<f32>,
    // (tx, ty, local_width, local_height).
    box_xform: vec4<f32>,
    // (top_left, top_right, bottom_right, bottom_left).
    radii: vec4<f32>,
};

@group(1) @binding(0)
var<uniform> params: RoundedClipParams;

@group(1) @binding(1)
var texture_sampler: sampler;

@group(1) @binding(2)
var texture_view: texture_2d<f32>;

fn select_corner_radius(p: vec2<f32>, r: vec4<f32>) -> f32 {
    let right = select(r.w, r.z, p.x >= 0.0);
    let top = select(r.x, r.y, p.x >= 0.0);
    return select(top, right, p.y >= 0.0);
}

fn sd_rounded_box_4(p: vec2<f32>, half_size: vec2<f32>, r_in: vec4<f32>) -> f32 {
    let max_r = min(half_size.x, half_size.y);
    let r = clamp(select_corner_radius(p, r_in), 0.0, max_r);
    let q = abs(p) - half_size + vec2<f32>(r, r);
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    var out: VertexOutput;
    var uv: vec2<f32>;
    switch vertex_index {
        case 0u: { uv = vec2<f32>(0.0, 0.0); }
        case 1u: { uv = vec2<f32>(1.0, 0.0); }
        case 2u: { uv = vec2<f32>(0.0, 1.0); }
        case 3u: { uv = vec2<f32>(1.0, 0.0); }
        case 4u: { uv = vec2<f32>(1.0, 1.0); }
        default: { uv = vec2<f32>(0.0, 1.0); }
    }

    let stage_pos = params.rect_pos + uv * params.rect_size;
    out.position = mvp.mvp * vec4<f32>(stage_pos, 0.0, 1.0);
    out.uv = uv;
    out.stage_pos = stage_pos;
    return out;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let color = textureSample(texture_view, texture_sampler, input.uv);
    let d_pos = input.stage_pos - params.box_xform.xy;
    let local_pos = vec2<f32>(
        params.inv_xform_0.x * d_pos.x + params.inv_xform_0.z * d_pos.y,
        params.inv_xform_0.y * d_pos.x + params.inv_xform_0.w * d_pos.y,
    );
    let half_size = max(params.box_xform.zw * 0.5, vec2<f32>(0.0, 0.0));
    let d = sd_rounded_box_4(local_pos - half_size, half_size, params.radii);
    let aa = max(fwidth(d), 0.75);
    let mask = clamp(0.5 - d / aa, 0.0, 1.0);
    // Children already inherited global opacity in the offscreen pass, so only apply the mask.
    return vec4<f32>(color.rgb * mask, color.a * mask);
}
