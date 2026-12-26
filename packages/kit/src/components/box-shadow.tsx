import { useMemo } from 'react';
import type { ShaderSource } from '../bindings/ShaderSource';
import type { MoyuShaderAttributes } from '../declaration';
import { getPlatform } from '../utils';

export type BoxShadowPlatform = 'auto' | 'windows' | 'macos';
export type BoxShadowElevation = 'sm' | 'md' | 'lg';
export type BoxShadowTheme = 'dark' | 'light';
export type BoxShadowRadius = number | readonly [number, number, number, number];

interface ShadowLayer {
  offsetX: number;
  offsetY: number;
  blur: number;
  alpha: number;
}

interface ShadowPreset {
  primary: ShadowLayer;
  ambient?: ShadowLayer;
}

// Windows presets follow Microsoft Fluent 2 Elevation tokens (`shadow8`, `shadow16`, `shadow28`).
// macOS presets reflect typical AppKit / HIG floating panel shadow proportions.
const SHADOW_PRESETS: Record<'windows' | 'macos', Record<BoxShadowElevation, Record<BoxShadowTheme, ShadowPreset>>> = {
  windows: {
    sm: {
      dark: {
        primary: { offsetX: 0, offsetY: 4, blur: 8, alpha: 0.28 },
        ambient: { offsetX: 0, offsetY: 0, blur: 2, alpha: 0.24 },
      },
      light: {
        primary: { offsetX: 0, offsetY: 4, blur: 8, alpha: 0.14 },
        ambient: { offsetX: 0, offsetY: 0, blur: 2, alpha: 0.12 },
      },
    },
    md: {
      dark: {
        primary: { offsetX: 0, offsetY: 8, blur: 16, alpha: 0.28 },
        ambient: { offsetX: 0, offsetY: 0, blur: 2, alpha: 0.24 },
      },
      light: {
        primary: { offsetX: 0, offsetY: 8, blur: 16, alpha: 0.14 },
        ambient: { offsetX: 0, offsetY: 0, blur: 2, alpha: 0.12 },
      },
    },
    lg: {
      dark: {
        primary: { offsetX: 0, offsetY: 14, blur: 28, alpha: 0.28 },
        ambient: { offsetX: 0, offsetY: 0, blur: 8, alpha: 0.24 },
      },
      light: {
        primary: { offsetX: 0, offsetY: 14, blur: 28, alpha: 0.14 },
        ambient: { offsetX: 0, offsetY: 0, blur: 8, alpha: 0.12 },
      },
    },
  },
  macos: {
    sm: {
      dark: { primary: { offsetX: 0, offsetY: 2, blur: 8, alpha: 0.32 } },
      light: { primary: { offsetX: 0, offsetY: 2, blur: 8, alpha: 0.14 } },
    },
    md: {
      dark: { primary: { offsetX: 0, offsetY: 6, blur: 20, alpha: 0.42 } },
      light: { primary: { offsetX: 0, offsetY: 6, blur: 20, alpha: 0.18 } },
    },
    lg: {
      dark: { primary: { offsetX: 0, offsetY: 16, blur: 44, alpha: 0.5 } },
      light: { primary: { offsetX: 0, offsetY: 16, blur: 44, alpha: 0.24 } },
    },
  },
};

// Analytic rounded-box Gaussian blur using the Abramowitz & Stegun `erf` approximation
// (Evan Wallace / Figma / GPUI method). Returns premultiplied RGBA as required by Moyu.
const BOX_SHADOW_WGSL = /* wgsl */ `
struct ParamsUniform {
    slots: array<vec4<u32>, 8>,
}

@group(1) @binding(3)
var<uniform> params: ParamsUniform;

fn read_param_f32(index: u32) -> f32 {
    let lane = params.slots[index / 4u];
    switch (index % 4u) {
        case 0u: { return bitcast<f32>(lane.x); }
        case 1u: { return bitcast<f32>(lane.y); }
        case 2u: { return bitcast<f32>(lane.z); }
        default: { return bitcast<f32>(lane.w); }
    }
}

fn erf_approx(x: vec2<f32>) -> vec2<f32> {
    let s = sign(x);
    // Clamp magnitude so the fourth-order polynomial never overflows in float32.
    let a = min(abs(x), vec2<f32>(10.0, 10.0));
    let poly = 1.0 + (0.278393 + (0.230389 + (0.000972 + 0.078108 * a) * a) * a) * a;
    let p2 = poly * poly;
    return s * (1.0 - 1.0 / (p2 * p2));
}

fn select_corner_radius(p: vec2<f32>, r: vec4<f32>) -> f32 {
    // r = (top_left, top_right, bottom_right, bottom_left)
    let right = select(r.w, r.z, p.x >= 0.0);
    let top = select(r.x, r.y, p.x >= 0.0);
    return select(top, right, p.y >= 0.0);
}

fn sd_rounded_box_4(p: vec2<f32>, half_size: vec2<f32>, r_in: vec4<f32>) -> f32 {
    let max_r = min(half_size.x, half_size.y);
    let r = min(select_corner_radius(p, r_in), max_r);
    let q = abs(p) - half_size + vec2<f32>(r, r);
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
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

fn eval_layer(
    rel_p: vec2<f32>,
    orig_half: vec2<f32>,
    orig_r: vec4<f32>,
    spread: f32,
    is_inset: bool,
    offset: vec2<f32>,
    blur: f32,
    alpha: f32,
) -> f32 {
    if (alpha <= 0.0001) {
        return 0.0;
    }
    let sigma = max(blur, 0.0) * 0.5;
    let lp = rel_p - offset;
    if (is_inset) {
        let hole_half = max(orig_half - vec2<f32>(spread, spread), vec2<f32>(0.0, 0.0));
        let hole_r = max(orig_r - vec4<f32>(spread), vec4<f32>(0.0));
        return (1.0 - box_shadow_blur(lp, hole_half, hole_r, sigma)) * alpha;
    }
    let out_half = orig_half + vec2<f32>(spread, spread);
    let out_r = select(
        vec4<f32>(0.0),
        max(orig_r + vec4<f32>(spread), vec4<f32>(0.0)),
        orig_r > vec4<f32>(0.0),
    );
    return box_shadow_blur(lp, out_half, out_r, sigma) * alpha;
}

@fragment
fn fs_main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {
    let sz = max(render_uniform.size, vec2<f32>(1.0, 1.0));
    let pad = read_param_f32(0u);
    let orig_r = vec4<f32>(
        max(read_param_f32(1u), 0.0),
        max(read_param_f32(2u), 0.0),
        max(read_param_f32(3u), 0.0),
        max(read_param_f32(4u), 0.0),
    );
    let spread = read_param_f32(5u);
    let color = vec3<f32>(read_param_f32(6u), read_param_f32(7u), read_param_f32(8u));
    let is_inset = read_param_f32(9u) > 0.5;
    let is_cutout = read_param_f32(10u) > 0.5;

    let orig_half = max(sz * 0.5 - vec2<f32>(pad, pad), vec2<f32>(0.5, 0.5));
    let rel_p = uv * sz - sz * 0.5;
    let orig_d = sd_rounded_box_4(rel_p, orig_half, orig_r);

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

    let a1 = eval_layer(
        rel_p,
        orig_half,
        orig_r,
        spread,
        is_inset,
        vec2<f32>(read_param_f32(11u), read_param_f32(12u)),
        read_param_f32(13u),
        read_param_f32(14u),
    );
    let a2 = eval_layer(
        rel_p,
        orig_half,
        orig_r,
        spread,
        is_inset,
        vec2<f32>(read_param_f32(15u), read_param_f32(16u)),
        read_param_f32(17u),
        read_param_f32(18u),
    );

    // Porter-Duff source-over composition for stacked shadow layers.
    let combined = a1 + a2 * (1.0 - a1);
    let total_a = clamp(combined * clip_mask, 0.0, 1.0);
    return vec4<f32>(color * total_a, total_a);
}
`;

function parseHexColor(color: string): [number, number, number, number] {
  const hex = color.trim().replace(/^#/, '');
  if (hex.length === 3 || hex.length === 4) {
    const r = Number.parseInt(hex[0] + hex[0], 16);
    const g = Number.parseInt(hex[1] + hex[1], 16);
    const b = Number.parseInt(hex[2] + hex[2], 16);
    const a = hex.length === 4 ? Number.parseInt(hex[3] + hex[3], 16) : 255;
    if ([r, g, b, a].every((v) => Number.isFinite(v))) {
      return [r / 255, g / 255, b / 255, a / 255];
    }
  } else if (hex.length === 6 || hex.length === 8) {
    const r = Number.parseInt(hex.slice(0, 2), 16);
    const g = Number.parseInt(hex.slice(2, 4), 16);
    const b = Number.parseInt(hex.slice(4, 6), 16);
    const a = hex.length === 8 ? Number.parseInt(hex.slice(6, 8), 16) : 255;
    if ([r, g, b, a].every((v) => Number.isFinite(v))) {
      return [r / 255, g / 255, b / 255, a / 255];
    }
  }
  return [0, 0, 0, 1];
}

function normalizeRadii(radius: BoxShadowRadius | undefined): [number, number, number, number] {
  if (radius === undefined) {
    return [0, 0, 0, 0];
  }
  if (typeof radius === 'number') {
    const r = Math.max(0, radius);
    return [r, r, r, r];
  }
  return [Math.max(0, radius[0]), Math.max(0, radius[1]), Math.max(0, radius[2]), Math.max(0, radius[3])];
}

let cachedAutoPlatform: 'windows' | 'macos' | null = null;
function resolvePlatform(platform: BoxShadowPlatform): 'windows' | 'macos' {
  if (platform !== 'auto') {
    return platform;
  }
  if (cachedAutoPlatform === null) {
    try {
      cachedAutoPlatform = getPlatform().isMacOS ? 'macos' : 'windows';
    } catch {
      cachedAutoPlatform = 'windows';
    }
  }
  return cachedAutoPlatform;
}

export interface BoxShadowProps
  extends Omit<
    MoyuShaderAttributes,
    'width' | 'height' | 'shader' | 'timeControl' | 'displayChannel' | 'children' | 'opacity'
  > {
  width: number;
  height: number;
  platform?: BoxShadowPlatform;
  elevation?: BoxShadowElevation;
  theme?: BoxShadowTheme;
  offsetX?: number;
  offsetY?: number;
  blur?: number;
  spread?: number;
  borderRadius?: BoxShadowRadius;
  color?: string;
  opacity?: number;
  inset?: boolean;
  cutout?: boolean;
}

/**
 * Analytic CSS `box-shadow` rendered via an `erf`-based rounded-box WGSL shader
 * with OS-native elevation presets (`windows` Fluent 2 / `macos` HIG).
 */
export function BoxShadow({
  width,
  height,
  platform = 'auto',
  elevation = 'lg',
  theme = 'dark',
  offsetX,
  offsetY,
  blur,
  spread,
  borderRadius = 0,
  color = '#000000',
  opacity = 1,
  inset = false,
  cutout = false,
  x = 0,
  y = 0,
  interactive = false,
  ...shaderProps
}: BoxShadowProps) {
  const resolvedPlatform = resolvePlatform(platform);
  const preset = SHADOW_PRESETS[resolvedPlatform][elevation][theme];
  const hasManualOverride =
    offsetX !== undefined || offsetY !== undefined || blur !== undefined || spread !== undefined || inset;

  const [cr, cg, cb, ca] = parseHexColor(color);
  const opacityMul = Math.max(0, Math.min(1, opacity)) * ca;
  const [rtl, rtr, rbr, rbl] = normalizeRadii(borderRadius);
  const resolvedSpread = spread ?? 0;

  const layer1: ShadowLayer = {
    offsetX: offsetX ?? preset.primary.offsetX,
    offsetY: offsetY ?? preset.primary.offsetY,
    blur: Math.max(0, blur ?? preset.primary.blur),
    alpha: (hasManualOverride && color !== '#000000' ? 1 : preset.primary.alpha) * opacityMul,
  };
  const layer2: ShadowLayer =
    hasManualOverride || !preset.ambient
      ? { offsetX: 0, offsetY: 0, blur: 0, alpha: 0 }
      : {
          offsetX: preset.ambient.offsetX,
          offsetY: preset.ambient.offsetY,
          blur: Math.max(0, preset.ambient.blur),
          alpha: preset.ambient.alpha * opacityMul,
        };

  const maxBlur = Math.max(layer1.blur, layer2.alpha > 0 ? layer2.blur : 0);
  const maxOffsetX = Math.max(Math.abs(layer1.offsetX), layer2.alpha > 0 ? Math.abs(layer2.offsetX) : 0);
  const maxOffsetY = Math.max(Math.abs(layer1.offsetY), layer2.alpha > 0 ? Math.abs(layer2.offsetY) : 0);
  const pad = inset ? 0 : Math.ceil(Math.max(0, resolvedSpread) + maxBlur * 1.5 + Math.max(maxOffsetX, maxOffsetY) + 2);

  const shader = useMemo<ShaderSource>(
    () => ({
      type: 'raw',
      content: BOX_SHADOW_WGSL,
      params: [
        { name: 'pad', type: 'float', value: pad },
        { name: 'r_tl', type: 'float', value: rtl },
        { name: 'r_tr', type: 'float', value: rtr },
        { name: 'r_br', type: 'float', value: rbr },
        { name: 'r_bl', type: 'float', value: rbl },
        { name: 'spread', type: 'float', value: resolvedSpread },
        { name: 'color_r', type: 'float', value: cr },
        { name: 'color_g', type: 'float', value: cg },
        { name: 'color_b', type: 'float', value: cb },
        { name: 'is_inset', type: 'float', value: inset ? 1 : 0 },
        { name: 'is_cutout', type: 'float', value: cutout && !inset ? 1 : 0 },
        { name: 'offset1_x', type: 'float', value: layer1.offsetX },
        { name: 'offset1_y', type: 'float', value: layer1.offsetY },
        { name: 'blur1', type: 'float', value: layer1.blur },
        { name: 'alpha1', type: 'float', value: layer1.alpha },
        { name: 'offset2_x', type: 'float', value: layer2.offsetX },
        { name: 'offset2_y', type: 'float', value: layer2.offsetY },
        { name: 'blur2', type: 'float', value: layer2.blur },
        { name: 'alpha2', type: 'float', value: layer2.alpha },
      ],
    }),
    [
      pad,
      rtl,
      rtr,
      rbr,
      rbl,
      resolvedSpread,
      cr,
      cg,
      cb,
      inset,
      cutout,
      layer1.offsetX,
      layer1.offsetY,
      layer1.blur,
      layer1.alpha,
      layer2.offsetX,
      layer2.offsetY,
      layer2.blur,
      layer2.alpha,
    ],
  );

  const boxWidth = Math.max(0, width);
  const boxHeight = Math.max(0, height);

  return (
    <shader
      {...shaderProps}
      x={x - pad}
      y={y - pad}
      width={boxWidth + pad * 2}
      height={boxHeight + pad * 2}
      shader={shader}
      interactive={interactive}
    />
  );
}
