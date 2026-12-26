import type { BorderRadius } from '../bindings/BorderRadius';
import type { RectShadow } from '../bindings/RectShadow';
import type { MoyuRectAttributes } from '../declaration';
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

function parseHexColor(color: string): [number, number, number, number] {
  const hex = color.trim().replace(/^#/, '');
  if (hex.length === 3 || hex.length === 4) {
    const r = Number.parseInt(hex[0] + hex[0], 16);
    const g = Number.parseInt(hex[1] + hex[1], 16);
    const b = Number.parseInt(hex[2] + hex[2], 16);
    const a = hex.length === 4 ? Number.parseInt(hex[3] + hex[3], 16) : 255;
    if ([r, g, b, a].every((v) => Number.isFinite(v))) {
      return [r, g, b, a / 255];
    }
  } else if (hex.length === 6 || hex.length === 8) {
    const r = Number.parseInt(hex.slice(0, 2), 16);
    const g = Number.parseInt(hex.slice(2, 4), 16);
    const b = Number.parseInt(hex.slice(4, 6), 16);
    const a = hex.length === 8 ? Number.parseInt(hex.slice(6, 8), 16) : 255;
    if ([r, g, b, a].every((v) => Number.isFinite(v))) {
      return [r, g, b, a / 255];
    }
  }
  return [0, 0, 0, 1];
}

function formatRgba(r: number, g: number, b: number, a: number): string {
  const alpha = Math.max(0, Math.min(1, a));
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}

function normalizeBorderRadius(radius: BoxShadowRadius | undefined): BorderRadius {
  if (radius === undefined) {
    return 0;
  }
  if (typeof radius === 'number') {
    return Math.max(0, radius);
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

export interface BoxShadowPresetOptions {
  platform?: BoxShadowPlatform;
  elevation?: BoxShadowElevation;
  theme?: BoxShadowTheme;
  offsetX?: number;
  offsetY?: number;
  blur?: number;
  spread?: number;
  color?: string;
  opacity?: number;
  inset?: boolean;
  cutout?: boolean;
}

/**
 * Resolve OS-native elevation presets (Windows Fluent 2 / macOS HIG) or manual CSS
 * parameters into `RectShadow[]` suitable for `<rect shadows={...} />`.
 */
export function resolveBoxShadowPreset({
  platform = 'auto',
  elevation = 'lg',
  theme = 'dark',
  offsetX,
  offsetY,
  blur,
  spread,
  color = '#000000',
  opacity = 1,
  inset = false,
  cutout = false,
}: BoxShadowPresetOptions = {}): RectShadow[] {
  const resolvedPlatform = resolvePlatform(platform);
  const preset = SHADOW_PRESETS[resolvedPlatform][elevation][theme];
  const hasManualOverride =
    offsetX !== undefined || offsetY !== undefined || blur !== undefined || spread !== undefined || inset;

  const [cr, cg, cb, ca] = parseHexColor(color);
  const opacityMul = Math.max(0, Math.min(1, opacity)) * ca;
  const resolvedSpread = spread ?? 0;
  const primaryAlpha = (hasManualOverride && color !== '#000000' ? 1 : preset.primary.alpha) * opacityMul;
  const layers: RectShadow[] = [];

  if (primaryAlpha > 0) {
    layers.push({
      offsetX: offsetX ?? preset.primary.offsetX,
      offsetY: offsetY ?? preset.primary.offsetY,
      blur: Math.max(0, blur ?? preset.primary.blur),
      spread: resolvedSpread,
      color: formatRgba(cr, cg, cb, primaryAlpha),
      inset,
      cutout: cutout && !inset,
    });
  }

  if (!hasManualOverride && preset.ambient) {
    const ambientAlpha = preset.ambient.alpha * opacityMul;
    if (ambientAlpha > 0) {
      layers.push({
        offsetX: preset.ambient.offsetX,
        offsetY: preset.ambient.offsetY,
        blur: Math.max(0, preset.ambient.blur),
        spread: resolvedSpread,
        color: formatRgba(cr, cg, cb, ambientAlpha),
        inset: false,
        cutout,
      });
    }
  }

  return layers;
}

export interface BoxShadowProps
  extends Omit<
      MoyuRectAttributes,
      | 'width'
      | 'height'
      | 'backgroundColor'
      | 'gradient'
      | 'borderRadius'
      | 'borderWidth'
      | 'borderColor'
      | 'shadows'
      | 'children'
      | 'opacity'
    >,
    BoxShadowPresetOptions {
  width: number;
  height: number;
  borderRadius?: BoxShadowRadius;
}

/**
 * Analytic CSS `box-shadow` backed by the native `<rect>` shadow pipeline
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
  interactive = false,
  ...rectProps
}: BoxShadowProps) {
  const shadows = resolveBoxShadowPreset({
    platform,
    elevation,
    theme,
    offsetX,
    offsetY,
    blur,
    spread,
    color,
    opacity,
    inset,
    cutout,
  });

  return (
    <rect
      {...rectProps}
      width={Math.max(0, width)}
      height={Math.max(0, height)}
      borderRadius={normalizeBorderRadius(borderRadius)}
      backgroundColor="transparent"
      shadows={shadows}
      interactive={interactive}
    />
  );
}
