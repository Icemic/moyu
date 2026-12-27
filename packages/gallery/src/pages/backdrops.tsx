import { useLingui } from '@lingui/react/macro';
import {
  animated,
  type BorderRadius,
  Button,
  type MoyuBackdropAttributes,
  Select,
  Slider,
  useSpring,
} from '@momoyu-ink/kit';
import { useState } from 'react';
import { DemoChip, Panel } from '../components/chrome';
import {
  BUTTON_SPRITE,
  BUTTON_TEXT_STYLE,
  COLOR,
  currentGalleryMode,
  ITEM_COLORS,
  SELECT_LIST,
  SELECT_OPTION,
  SELECT_TRIGGER,
  SLIDER_THUMB,
  SLIDER_TRACK,
  TEXT,
} from '../theme';

type BackdropMode = 'liquid' | 'standard';
type RadiusPreset = 'uniform' | 'asymmetric' | 'pill';

const LIQUID_GLASS_WGSL = `
struct ParamsUniform {
  slots: array<vec4<u32>, 8>,
}

struct VertexOutput {
  @builtin(position) position: vec4<f32>,
  @location(0) uv: vec2<f32>,
}

@group(1) @binding(3)
var<uniform> params: ParamsUniform;

fn read_param_u32(index: u32) -> u32 {
  let lane = params.slots[index / 4u];
  switch (index % 4u) {
    case 0u: { return lane.x; }
    case 1u: { return lane.y; }
    case 2u: { return lane.z; }
    default: { return lane.w; }
  }
}

fn read_param_f32(index: u32) -> f32 {
  return bitcast<f32>(read_param_u32(index));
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

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
  let radii = vec4<f32>(
    read_param_f32(0u),
    read_param_f32(1u),
    read_param_f32(2u),
    read_param_f32(3u),
  );
  let refraction = read_param_f32(4u);
  let dispersion = read_param_f32(5u);
  let tint = vec4<f32>(
    read_param_f32(6u),
    read_param_f32(7u),
    read_param_f32(8u),
    read_param_f32(9u),
  );
  let rim_boost = read_param_f32(10u);

  let size = max(render_uniform.size, vec2<f32>(1.0, 1.0));
  let half_size = size * 0.5;
  let p = (input.uv - vec2<f32>(0.5, 0.5)) * size;
  let d = sd_rounded_box_4(p, half_size, radii);

  // Finite-difference outward normal from the rounded box SDF.
  let eps = 1.0;
  let dx = sd_rounded_box_4(p + vec2<f32>(eps, 0.0), half_size, radii)
         - sd_rounded_box_4(p - vec2<f32>(eps, 0.0), half_size, radii);
  let dy = sd_rounded_box_4(p + vec2<f32>(0.0, eps), half_size, radii)
         - sd_rounded_box_4(p - vec2<f32>(0.0, eps), half_size, radii);
  let n_len = max(length(vec2<f32>(dx, dy)), 0.0001);
  let normal = vec2<f32>(dx, dy) / n_len;

  let bevel_width = 40.0;
  let inside = max(-d, 0.0);
  let edge_t = clamp(1.0 - inside / bevel_width, 0.0, 1.0);
  let lens_curve = edge_t * edge_t * (3.0 - 2.0 * edge_t);

  // Shift UV outward near the bevel so the rim wraps real surrounding pixels captured via capturePadding.
  let refract_px = lens_curve * 32.0 * refraction;
  let refract_uv = input.uv + normal * (refract_px / size);
  let ca_uv = normal * (lens_curve * 5.0 * dispersion / size);

  // Sample both channels unconditionally to stay in uniform control flow.
  let blur_r = sampleChannel0(refract_uv + ca_uv).r;
  let blur_g = sampleChannel0(refract_uv).g;
  let blur_b = sampleChannel0(refract_uv - ca_uv).b;
  let sharp_r = sampleChannel1(refract_uv + ca_uv).r;
  let sharp_g = sampleChannel1(refract_uv).g;
  let sharp_b = sampleChannel1(refract_uv - ca_uv).b;

  let blurred = vec3<f32>(blur_r, blur_g, blur_b);
  let sharp = vec3<f32>(sharp_r, sharp_g, sharp_b);

  // Blend sharper refracted background along the glass rim over the frosted core.
  let rim_sharp_mix = smoothstep(0.22, 0.94, edge_t) * 0.85 * refraction;
  var glass = mix(blurred, sharp, rim_sharp_mix);
  glass = mix(glass, tint.rgb, tint.a);

  // Directional specular highlight and subtle outer contrast edge along the curved bevel.
  let light_dir = normalize(vec2<f32>(-0.55, -0.83));
  let spec_primary = pow(clamp(dot(-normal, light_dir), 0.0, 1.0), 2.0);
  let spec_bounce = pow(clamp(dot(normal, light_dir), 0.0, 1.0), 2.6) * 0.55;
  let edge_line = smoothstep(2.4, 0.0, inside);
  let inner_groove = smoothstep(6.0, 2.0, inside) * (1.0 - smoothstep(2.0, 0.0, inside));
  let rim_sheen = smoothstep(18.0, 0.0, inside) * (0.16 + 0.42 * (spec_primary + spec_bounce));
  let specular = (edge_line * (0.48 + 0.5 * spec_primary) + rim_sheen) * rim_boost;

  glass = glass * (1.0 - inner_groove * 0.14) + vec3<f32>(specular);
  glass = clamp(glass, vec3<f32>(0.0), vec3<f32>(1.0));

  let aa = max(fwidth(d), 0.75);
  let mask = clamp(0.5 - d / aa, 0.0, 1.0);
  return vec4<f32>(glass * mask, mask);
}
`;

// Getter keeps the muted colour live across appearance mode switches.
const GROUP_LABEL = {
  fontSize: 18,
  get fillColor() {
    return COLOR.dim;
  },
};

function resolveBorderRadius(preset: RadiusPreset): BorderRadius {
  switch (preset) {
    case 'asymmetric':
      return [56, 14, 56, 14];
    case 'pill':
      return 200;
    default:
      return 32;
  }
}

function resolveCornerTuple(preset: RadiusPreset): [number, number, number, number] {
  const r = resolveBorderRadius(preset);
  return Array.isArray(r) ? r : [r, r, r, r];
}

const SCENE_WIDTH = 1032;
const SCENE_HEIGHT = 684;
const GRID_STEP = 64;
const GRID_XS = Array.from({ length: Math.floor(SCENE_WIDTH / GRID_STEP) + 1 }, (_, i) => i * GRID_STEP);
const GRID_YS = Array.from({ length: Math.floor(SCENE_HEIGHT / GRID_STEP) + 1 }, (_, i) => i * GRID_STEP);

function buildLiquidShader(
  preset: RadiusPreset,
  refraction: number,
  isDark: boolean,
): NonNullable<MoyuBackdropAttributes['shader']> {
  const [tl, tr, br, bl] = resolveCornerTuple(preset);
  const tint: [number, number, number, number] = isDark ? [0.09, 0.11, 0.16, 0.22] : [0.95, 0.97, 1.0, 0.16];
  const rimBoost = isDark ? 0.85 : 0.95;
  const dispersion = 0.85 * refraction;

  return {
    type: 'raw',
    content: LIQUID_GLASS_WGSL,
    params: [
      { name: 'rTL', type: 'float', value: tl },
      { name: 'rTR', type: 'float', value: tr },
      { name: 'rBR', type: 'float', value: br },
      { name: 'rBL', type: 'float', value: bl },
      { name: 'refraction', type: 'float', value: refraction },
      { name: 'dispersion', type: 'float', value: dispersion },
      { name: 'tintR', type: 'float', value: tint[0] },
      { name: 'tintG', type: 'float', value: tint[1] },
      { name: 'tintB', type: 'float', value: tint[2] },
      { name: 'tintA', type: 'float', value: tint[3] },
      { name: 'rimBoost', type: 'float', value: rimBoost },
    ],
  };
}

export function BackdropsPage() {
  const { t } = useLingui();
  const [mode, setMode] = useState<BackdropMode>('liquid');
  const [radiusPreset, setRadiusPreset] = useState<RadiusPreset>('uniform');
  const [blurred, setBlurred] = useState(true);
  const [blurValue, setBlurValue] = useState(0.5);
  const [saturationValue, setSaturationValue] = useState(0.65);
  const [paddingValue, setPaddingValue] = useState(0.5);
  const [refractionValue, setRefractionValue] = useState(0.75);
  const [hitCount, setHitCount] = useState(0);

  const isDark = currentGalleryMode() === 'dark';
  const blurRadius = Math.round(2 + blurValue * 18);
  const saturation = saturationValue * 2;
  const capturePadding = Math.round(paddingValue * 48);
  const borderRadius = resolveBorderRadius(radiusPreset);

  const backdropStyle = useSpring({
    opacity: blurred ? 0.98 : 0,
    config: { duration: 240 },
  });

  const shader = mode === 'liquid' ? buildLiquidShader(radiusPreset, refractionValue, isDark) : undefined;

  return (
    <hbox gap={32}>
      <Panel title={t`控制台`} note={t`调整材质样式、圆角与背景滤镜参数。`} width={400} height={980}>
        <vbox gap={18}>
          <vbox gap={8} zIndex={3}>
            <text {...GROUP_LABEL} text={t`材质样式`} />
            <Select
              value={mode}
              onValueChange={(value) => setMode(value as BackdropMode)}
              options={[
                { value: 'liquid', text: t`液态玻璃` },
                { value: 'standard', text: t`标准毛玻璃` },
              ]}
              trigger={{ ...SELECT_TRIGGER }}
              list={{ ...SELECT_LIST }}
              option={{ ...SELECT_OPTION }}
              textStyle={BUTTON_TEXT_STYLE}
              textAlign="left"
              textOffsetX={18}
            />
          </vbox>

          <Button
            sprite={{ ...BUTTON_SPRITE, targetWidth: 360, targetHeight: 56 }}
            text={blurred ? t`关闭效果` : t`开启效果`}
            textStyle={BUTTON_TEXT_STYLE}
            onPress={() => setBlurred((value) => !value)}
          />

          <vbox gap={8} zIndex={2}>
            <text {...GROUP_LABEL} text={t`圆角样式`} />
            <Select
              value={radiusPreset}
              onValueChange={(value) => setRadiusPreset(value as RadiusPreset)}
              options={[
                { value: 'uniform', text: t`统一圆角` },
                { value: 'asymmetric', text: t`不对称圆角` },
                { value: 'pill', text: t`胶囊圆角` },
              ]}
              trigger={{ ...SELECT_TRIGGER }}
              list={{ ...SELECT_LIST }}
              option={{ ...SELECT_OPTION }}
              textStyle={BUTTON_TEXT_STYLE}
              textAlign="left"
              textOffsetX={18}
            />
          </vbox>

          <vbox gap={8}>
            <text {...GROUP_LABEL} text={t`模糊半径`} />
            <Slider
              value={blurValue}
              onValueChange={setBlurValue}
              track={{ ...SLIDER_TRACK, targetWidth: 360 }}
              thumb={SLIDER_THUMB}
            />
            <text {...TEXT.body} text={t`${blurRadius} px`} />
          </vbox>

          <vbox gap={8}>
            <text {...GROUP_LABEL} text={t`色彩饱和度`} />
            <Slider
              value={saturationValue}
              onValueChange={setSaturationValue}
              track={{ ...SLIDER_TRACK, targetWidth: 360 }}
              thumb={SLIDER_THUMB}
            />
            <text {...TEXT.body} text={`${Math.round(saturation * 100)}%`} />
          </vbox>

          <vbox gap={8}>
            <text {...GROUP_LABEL} text={t`边缘外扩采样`} />
            <Slider
              value={paddingValue}
              onValueChange={setPaddingValue}
              track={{ ...SLIDER_TRACK, targetWidth: 360 }}
              thumb={SLIDER_THUMB}
            />
            <text {...TEXT.body} text={t`${capturePadding} px`} />
          </vbox>

          <vbox gap={8} opacity={mode === 'liquid' ? 1 : 0.42}>
            <text {...GROUP_LABEL} text={t`边缘折射强度`} />
            <Slider
              value={refractionValue}
              onValueChange={setRefractionValue}
              disabled={mode !== 'liquid'}
              track={{ ...SLIDER_TRACK, targetWidth: 360 }}
              thumb={SLIDER_THUMB}
            />
            <text {...TEXT.body} text={`${Math.round(refractionValue * 100)}%`} />
          </vbox>
        </vbox>
      </Panel>

      <Panel
        title={t`效果预览`}
        note={t`拖动外扩采样可对比边缘过渡，点击玻璃本体可测试圆角点击区域。`}
        width={1072}
        height={980}
      >
        <container>
          {/* Clip only the background so <backdrop> stays in the main surface pass and captures it. */}
          <clip width={SCENE_WIDTH} height={SCENE_HEIGHT} borderRadius={12}>
            {/* Full-bleed dark gradient + crisp grid + shapes crossing all four edges make bevel refraction unmistakable. */}
            <rect
              width={SCENE_WIDTH}
              height={SCENE_HEIGHT}
              gradient={{
                type: 'linear',
                angle: 135,
                stops: [{ color: '#0f172a' }, { color: '#1e1b4b', position: 0.5 }, { color: '#132a3e' }],
              }}
            />

            <rect
              x={220}
              y={36}
              width={320}
              height={260}
              borderRadius={999}
              gradient={{
                type: 'radial',
                center: [0.35, 0.35],
                radius: 1.2,
                stops: [{ color: '#fde047' }, { color: '#f97316', position: 0.5 }, { color: '#db2777' }],
              }}
            />
            <rect
              x={680}
              y={26}
              width={320}
              height={320}
              borderRadius={32}
              gradient={{
                type: 'linear',
                angle: 20,
                stops: [{ color: '#7c3aed' }, { color: '#ec4899', position: 0.55 }, { color: '#fb7185' }],
              }}
            />
            <rect
              x={660}
              y={390}
              width={350}
              height={260}
              borderRadius={36}
              gradient={{
                type: 'linear',
                angle: 145,
                stops: [{ color: '#06b6d4' }, { color: '#3b82f6', position: 0.55 }, { color: '#10b981' }],
              }}
            />
            <sprite src="images/sample.png" x={18} y={48} targetWidth={240} targetHeight={240} borderRadius={20} />

            {/* Crisp horizontal & vertical stripes crossing every edge and corner of the glass */}
            {GRID_XS.map((gx) => (
              <rect
                key={`gx-${gx}`}
                x={gx}
                y={0}
                width={2}
                height={SCENE_HEIGHT}
                backgroundColor="rgba(255,255,255,0.22)"
              />
            ))}
            {GRID_YS.map((gy) => (
              <rect
                key={`gy-${gy}`}
                x={0}
                y={gy}
                width={SCENE_WIDTH}
                height={2}
                backgroundColor="rgba(255,255,255,0.22)"
              />
            ))}

            {/* Diagonal ribbons slice across every edge and corner so bevel refraction and padding read immediately. */}
            <rect x={190} y={120} width={1400} height={22} borderRadius={11} pivot={[0.5, 0.5]} rotation={-0.45} backgroundColor="#facc15" />
            <rect x={360} y={245} width={1400} height={22} borderRadius={11} pivot={[0.5, 0.5]} rotation={-0.45} backgroundColor="#38bdf8" />
            <rect x={530} y={375} width={1400} height={22} borderRadius={11} pivot={[0.5, 0.5]} rotation={-0.45} backgroundColor="#f472b6" />
            <rect x={700} y={505} width={1400} height={22} borderRadius={11} pivot={[0.5, 0.5]} rotation={-0.45} backgroundColor="#34d399" />
            <rect x={860} y={625} width={1400} height={22} borderRadius={11} pivot={[0.5, 0.5]} rotation={-0.45} backgroundColor="#fb923c" />

            <text text="LIQUID" fontSize={124} fontWeight={700} fillColor="#ffffff" x={48} y={92} rotation={-0.04} />
            <text text="GLASS" fontSize={124} fontWeight={700} fillColor="#7dd3fc" x={460} y={248} rotation={0.04} />
            <text text={t`折射与光影`} fontSize={68} fontWeight={700} fillColor="#ffffff" x={160} y={428} />
            <text text="LAYER 01" fontSize={58} fontWeight={700} fillColor="#5eead4" x={196} y={560} />
          </clip>

          <animated.backdrop
            label="Backdrop Demo"
            width={800}
            height={420}
            x={116}
            y={132}
            visible={mode === 'liquid' ? blurred : true}
            borderRadius={borderRadius}
            capturePadding={capturePadding}
            shader={shader}
            filters={[
              { type: 'blur', radius: blurRadius },
              { type: 'saturation', amount: saturation },
            ]}
            opacity={backdropStyle.opacity}
            cursor="pointer"
            onClick={() => setHitCount((count) => count + 1)}
          />

          {/* Foreground content: drawn after the backdrop, so it stays sharp. */}
          <vbox x={180} y={286} gap={20}>
            <text
              text={mode === 'liquid' ? t`液态玻璃效果` : t`圆角毛玻璃效果`}
              fontSize={28}
              fontWeight={600}
              fillColor="#ffffff"
            />
            <hbox gap={16} alignItems="center">
              <DemoChip
                label={mode === 'liquid' ? t`边缘折射与高光` : t`圆角背景模糊`}
                width={220}
                height={48}
                color={ITEM_COLORS[4]}
              />
              <DemoChip label={t`外扩 ${capturePadding} px`} width={160} height={48} color={ITEM_COLORS[0]} />
              <DemoChip label={t`点击 ${hitCount} 次`} width={140} height={48} color={ITEM_COLORS[2]} />
            </hbox>
          </vbox>

          <text
            {...TEXT.body}
            y={SCENE_HEIGHT + 24}
            text={t`已点击玻璃本体 ${hitCount} 次（圆角外透明区域不响应点击）`}
          />
        </container>
      </Panel>
    </hbox>
  );
}
