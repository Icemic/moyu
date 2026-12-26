struct VertexInput {
    @location(0) position: vec2<f32>,
};

struct RectInstanceInput {
    // (a, b, c, d) of global 2D affine transform
    @location(1) xform_0: vec4<f32>,
    // (tx, ty, width, height)
    @location(2) xform_1: vec4<f32>,
    // (top_left, top_right, bottom_right, bottom_left)
    @location(3) radii: vec4<f32>,
    // (top, right, bottom, left)
    @location(4) border_widths: vec4<f32>,
    @location(5) border_color: vec4<f32>,
    @location(6) color_0: vec4<f32>,
    @location(7) color_1: vec4<f32>,
    @location(8) color_2: vec4<f32>,
    @location(9) color_3: vec4<f32>,
    @location(10) grad_stops: vec4<f32>,
    // (kind + stop_count * 4, angle_or_radius, center_x, center_y)
    @location(11) grad_params: vec4<f32>,
    // (tint_r, tint_g, tint_b, tint_a * global_opacity)
    @location(12) tint_opacity: vec4<f32>,
};

struct RectVertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) box_size: vec2<f32>,
    @location(2) radii: vec4<f32>,
    @location(3) border_widths: vec4<f32>,
    @location(4) border_color: vec4<f32>,
    @location(5) color_0: vec4<f32>,
    @location(6) color_1: vec4<f32>,
    @location(7) color_2: vec4<f32>,
    @location(8) color_3: vec4<f32>,
    @location(9) grad_stops: vec4<f32>,
    @location(10) grad_params: vec4<f32>,
    @location(11) tint_opacity: vec4<f32>,
};

struct ShadowInstanceInput {
    @location(1) xform_0: vec4<f32>,
    @location(2) xform_1: vec4<f32>,
    @location(3) radii: vec4<f32>,
    // (offset_x, offset_y, blur, spread)
    @location(4) shadow_geom: vec4<f32>,
    // (r, g, b, a * tint_a * global_opacity)
    @location(5) shadow_color: vec4<f32>,
    // (pad, is_inset, is_cutout, unused)
    @location(6) shadow_flags: vec4<f32>,
};

struct ShadowVertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) box_size: vec2<f32>,
    @location(2) radii: vec4<f32>,
    @location(3) shadow_geom: vec4<f32>,
    @location(4) shadow_color: vec4<f32>,
    @location(5) shadow_flags: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> mvp_matrix: mat4x4<f32>;

fn transform_2d(local: vec2<f32>, xform_0: vec4<f32>, translate: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(
        xform_0.x * local.x + xform_0.z * local.y + translate.x,
        xform_0.y * local.x + xform_0.w * local.y + translate.y,
    );
}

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

fn sample_gradient(
    t_in: f32,
    stop_count: u32,
    c0: vec4<f32>,
    c1: vec4<f32>,
    c2: vec4<f32>,
    c3: vec4<f32>,
    stops: vec4<f32>,
) -> vec4<f32> {
    let t = clamp(t_in, 0.0, 1.0);
    if (stop_count <= 1u || t <= stops.x) {
        return c0;
    }
    if (stop_count >= 2u && t <= stops.y) {
        let denom = max(stops.y - stops.x, 0.00001);
        return mix(c0, c1, clamp((t - stops.x) / denom, 0.0, 1.0));
    }
    if (stop_count == 2u) {
        return c1;
    }
    if (t <= stops.z) {
        let denom = max(stops.z - stops.y, 0.00001);
        return mix(c1, c2, clamp((t - stops.y) / denom, 0.0, 1.0));
    }
    if (stop_count == 3u) {
        return c2;
    }
    if (t <= stops.w) {
        let denom = max(stops.w - stops.z, 0.00001);
        return mix(c2, c3, clamp((t - stops.z) / denom, 0.0, 1.0));
    }
    return c3;
}

@vertex
fn vs_rect(model: VertexInput, instance: RectInstanceInput) -> RectVertexOutput {
    var out: RectVertexOutput;
    let size = instance.xform_1.zw;
    // Expand by 1 logical pixel on every side so AA fringes are not clipped.
    let pad = 1.0;
    let local = mix(vec2<f32>(-pad, -pad), size + vec2<f32>(pad, pad), model.position);
    let world = transform_2d(local, instance.xform_0, instance.xform_1.xy);
    out.clip_position = mvp_matrix * vec4<f32>(world, 0.0, 1.0);
    out.local_pos = local;
    out.box_size = size;
    out.radii = instance.radii;
    out.border_widths = instance.border_widths;
    out.border_color = instance.border_color;
    out.color_0 = instance.color_0;
    out.color_1 = instance.color_1;
    out.color_2 = instance.color_2;
    out.color_3 = instance.color_3;
    out.grad_stops = instance.grad_stops;
    out.grad_params = instance.grad_params;
    out.tint_opacity = instance.tint_opacity;
    return out;
}

@fragment
fn fs_rect(in: RectVertexOutput) -> @location(0) vec4<f32> {
    let half_size = max(in.box_size * 0.5, vec2<f32>(0.0, 0.0));
    let p = in.local_pos - half_size;
    let d_outer = sd_rounded_box_4(p, half_size, in.radii);
    let aa_outer = max(fwidth(d_outer), 0.75);
    let outer_alpha = clamp(0.5 - d_outer / aa_outer, 0.0, 1.0);
    if (outer_alpha <= 0.001) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }

    // Background fill: solid (0), linear gradient (1), radial gradient (2).
    let packed = u32(round(in.grad_params.x));
    let kind = packed & 3u;
    let stop_count = packed >> 2u;
    var fill = in.color_0;
    if (kind == 1u && stop_count >= 2u) {
        // CSS angle: 0 deg = to top (0, -1), 90 deg = to right (1, 0), 180 deg = to bottom (0, 1).
        let rad = in.grad_params.y * 0.01745329252;
        let dir = vec2<f32>(sin(rad), -cos(rad));
        let half_len = abs(dir.x) * half_size.x + abs(dir.y) * half_size.y;
        let t = (dot(p, dir) + half_len) / max(half_len * 2.0, 0.00001);
        fill = sample_gradient(
            t,
            stop_count,
            in.color_0,
            in.color_1,
            in.color_2,
            in.color_3,
            in.grad_stops,
        );
    } else if (kind == 2u && stop_count >= 2u) {
        let center_uv = vec2<f32>(in.grad_params.z, in.grad_params.w);
        let center_p = center_uv * in.box_size - half_size;
        let grad_r = max(min(half_size.x, half_size.y) * max(in.grad_params.y, 0.00001), 0.00001);
        let t = length(p - center_p) / grad_r;
        fill = sample_gradient(
            t,
            stop_count,
            in.color_0,
            in.color_1,
            in.color_2,
            in.color_3,
            in.grad_stops,
        );
    }

    let bg_pm = vec4<f32>(fill.rgb * fill.a, fill.a);
    let bw = max(in.border_widths, vec4<f32>(0.0));
    let has_border = max(max(bw.x, bw.y), max(bw.z, bw.w)) > 0.0 && in.border_color.a > 0.0;

    var out_pm = bg_pm;
    if (has_border) {
        // border_widths = (top, right, bottom, left)
        let inner_size = max(in.box_size - vec2<f32>(bw.w + bw.y, bw.x + bw.z), vec2<f32>(0.0));
        var inner_cov = 0.0;
        if (inner_size.x > 0.0 && inner_size.y > 0.0) {
            let inner_half = inner_size * 0.5;
            let inner_center = vec2<f32>(bw.w, bw.x) + inner_half;
            let inner_r = max(
                vec4<f32>(
                    in.radii.x - max(bw.w, bw.x),
                    in.radii.y - max(bw.y, bw.x),
                    in.radii.z - max(bw.y, bw.z),
                    in.radii.w - max(bw.w, bw.z),
                ),
                vec4<f32>(0.0),
            );
            let d_inner = sd_rounded_box_4(in.local_pos - inner_center, inner_half, inner_r);
            let aa_inner = max(fwidth(d_inner), 0.75);
            inner_cov = clamp(0.5 - d_inner / aa_inner, 0.0, 1.0);
        }
        let border_mask = clamp(1.0 - inner_cov, 0.0, 1.0);
        let bd_a = in.border_color.a * border_mask;
        let bd_pm = vec4<f32>(in.border_color.rgb * bd_a, bd_a);
        // Porter-Duff source-over: border over background.
        out_pm = bd_pm + bg_pm * (1.0 - bd_pm.a);
    }

    let tint = in.tint_opacity;
    let final_a = outer_alpha * tint.a;
    return vec4<f32>(out_pm.rgb * tint.rgb * final_a, out_pm.a * final_a);
}

fn erf_approx(x: vec2<f32>) -> vec2<f32> {
    let s = sign(x);
    let a = min(abs(x), vec2<f32>(10.0, 10.0));
    let poly = 1.0 + (0.278393 + (0.230389 + (0.000972 + 0.078108 * a) * a) * a) * a;
    let p2 = poly * poly;
    return s * (1.0 - 1.0 / (p2 * p2));
}

fn corner_inset_at_y(y: f32, half_y: f32, r_top: f32, r_bot: f32) -> f32 {
    let dist_top = half_y + y;
    if (dist_top < r_top) {
        let dy = r_top - dist_top;
        return r_top - sqrt(max(r_top * r_top - dy * dy, 0.0));
    }
    let dist_bot = half_y - y;
    if (dist_bot < r_bot) {
        let dy = r_bot - dist_bot;
        return r_bot - sqrt(max(r_bot * r_bot - dy * dy, 0.0));
    }
    return 0.0;
}

fn box_shadow_blur(p: vec2<f32>, half_size: vec2<f32>, r_in: vec4<f32>, sigma: f32) -> f32 {
    if (half_size.x <= 0.0 || half_size.y <= 0.0) {
        return 0.0;
    }

    let max_r = min(half_size.x, half_size.y);
    let r = clamp(r_in, vec4<f32>(0.0), vec4<f32>(max_r));

    if (sigma <= 0.001) {
        return clamp(0.5 - sd_rounded_box_4(p, half_size, r), 0.0, 1.0);
    }

    let inv_s_sqrt2 = 1.0 / (sigma * 1.41421356);
    let max_corner = max(max(r.x, r.y), max(r.z, r.w));
    if (max_corner <= 0.001) {
        let ex = erf_approx(vec2<f32>(p.x + half_size.x, p.x - half_size.x) * inv_s_sqrt2);
        let ey = erf_approx(vec2<f32>(p.y + half_size.y, p.y - half_size.y) * inv_s_sqrt2);
        return clamp(0.25 * (ex.x - ex.y) * (ey.x - ey.y), 0.0, 1.0);
    }

    let y_low = max(-half_size.y, p.y - 3.0 * sigma);
    let y_high = min(half_size.y, p.y + 3.0 * sigma);
    if (y_low >= y_high) {
        return 0.0;
    }

    let inv_s_sqrt2pi = 0.39894228 / sigma;
    let inv_2s2 = 0.5 / (sigma * sigma);
    let steps = 8u;
    let dy = (y_high - y_low) / f32(steps);
    var acc = 0.0;

    for (var i = 0u; i < steps; i = i + 1u) {
        let y = y_low + (f32(i) + 0.5) * dy;
        let inset_l = corner_inset_at_y(y, half_size.y, r.x, r.w);
        let inset_r = corner_inset_at_y(y, half_size.y, r.y, r.z);
        let x_min = -half_size.x + inset_l;
        let x_max = half_size.x - inset_r;
        if (x_max > x_min) {
            let ex = erf_approx(vec2<f32>(p.x - x_min, p.x - x_max) * inv_s_sqrt2);
            let h_integral = 0.5 * (ex.x - ex.y);
            let dy_p = p.y - y;
            let weight = exp(-(dy_p * dy_p) * inv_2s2) * inv_s_sqrt2pi;
            acc = acc + h_integral * weight * dy;
        }
    }

    return clamp(acc, 0.0, 1.0);
}

@vertex
fn vs_shadow(model: VertexInput, instance: ShadowInstanceInput) -> ShadowVertexOutput {
    var out: ShadowVertexOutput;
    let size = instance.xform_1.zw;
    let pad = instance.shadow_flags.x;
    let local = mix(vec2<f32>(-pad, -pad), size + vec2<f32>(pad, pad), model.position);
    let world = transform_2d(local, instance.xform_0, instance.xform_1.xy);
    out.clip_position = mvp_matrix * vec4<f32>(world, 0.0, 1.0);
    out.local_pos = local;
    out.box_size = size;
    out.radii = instance.radii;
    out.shadow_geom = instance.shadow_geom;
    out.shadow_color = instance.shadow_color;
    out.shadow_flags = instance.shadow_flags;
    return out;
}

@fragment
fn fs_shadow(in: ShadowVertexOutput) -> @location(0) vec4<f32> {
    let orig_half = max(in.box_size * 0.5, vec2<f32>(0.5, 0.5));
    let rel_p = in.local_pos - orig_half;
    let orig_d = sd_rounded_box_4(rel_p, orig_half, in.radii);

    let is_inset = in.shadow_flags.y > 0.5;
    let is_cutout = in.shadow_flags.z > 0.5;

    var clip_mask = 1.0;
    if (is_inset) {
        clip_mask = clamp(0.5 - orig_d, 0.0, 1.0);
        if (clip_mask <= 0.001) {
            return vec4<f32>(0.0, 0.0, 0.0, 0.0);
        }
    } else if (is_cutout) {
        if (orig_d < -1.0) {
            discard;
        }
        clip_mask = clamp(orig_d + 0.5, 0.0, 1.0);
    }

    let offset = in.shadow_geom.xy;
    let sigma = max(in.shadow_geom.z, 0.0) * 0.5;
    let spread = in.shadow_geom.w;
    let lp = rel_p - offset;

    var shadow_a = 0.0;
    if (is_inset) {
        let hole_half = max(orig_half - vec2<f32>(spread, spread), vec2<f32>(0.0, 0.0));
        let hole_r = max(in.radii - vec4<f32>(spread), vec4<f32>(0.0));
        shadow_a = (1.0 - box_shadow_blur(lp, hole_half, hole_r, sigma)) * in.shadow_color.a;
    } else {
        let out_half = orig_half + vec2<f32>(spread, spread);
        let out_r = select(
            vec4<f32>(0.0),
            max(in.radii + vec4<f32>(spread), vec4<f32>(0.0)),
            in.radii > vec4<f32>(0.0),
        );
        shadow_a = box_shadow_blur(lp, out_half, out_r, sigma) * in.shadow_color.a;
    }

    let total_a = clamp(shadow_a * clip_mask, 0.0, 1.0);
    return vec4<f32>(in.shadow_color.rgb * total_a, total_a);
}
