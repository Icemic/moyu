use anyhow::Result;
use csscolorparser::Color;
use log::warn;
use moyu_core::apply_patch;
use moyu_core::base::Bound;
use moyu_core::nodes::NodeBase;
use moyu_core::traits::{Focusable, FocusablePayload, Node, NodeBaseTrait};
use moyu_core::utils::convert::{JSValue, from_js};
use moyu_core::utils::layout::measure_children_layout_size;
use moyu_core::utils::patch::Patch;
use moyu_macros::Node;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub const MAX_GRADIENT_STOPS: usize = 4;

/// Uniform or per-corner border radius in stage logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(untagged)]
#[ts(export)]
pub enum BorderRadius {
    Uniform(f32),
    /// `[top_left, top_right, bottom_right, bottom_left]`
    Corners([f32; 4]),
}

impl Default for BorderRadius {
    fn default() -> Self {
        Self::Uniform(0.0)
    }
}

impl BorderRadius {
    pub fn to_corners(self) -> [f32; 4] {
        match self {
            Self::Uniform(r) => {
                let r = r.max(0.0);
                [r, r, r, r]
            }
            Self::Corners([tl, tr, br, bl]) => [tl.max(0.0), tr.max(0.0), br.max(0.0), bl.max(0.0)],
        }
    }

    pub fn is_zero(self) -> bool {
        self.to_corners().iter().all(|&r| r <= 0.0)
    }
}

/// Uniform or per-side border width in stage logical pixels (`border-box` semantics).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(untagged)]
#[ts(export)]
pub enum BorderWidth {
    Uniform(f32),
    /// `[top, right, bottom, left]`
    Sides([f32; 4]),
}

impl Default for BorderWidth {
    fn default() -> Self {
        Self::Uniform(0.0)
    }
}

impl BorderWidth {
    pub fn to_sides(self) -> [f32; 4] {
        match self {
            Self::Uniform(w) => {
                let w = w.max(0.0);
                [w, w, w, w]
            }
            Self::Sides([t, r, b, l]) => [t.max(0.0), r.max(0.0), b.max(0.0), l.max(0.0)],
        }
    }

    pub fn is_zero(self) -> bool {
        self.to_sides().iter().all(|&w| w <= 0.0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, optional_fields)]
pub struct GradientStop {
    #[ts(type = "string")]
    pub color: Color,
    /// Normalized stop position in `0.0..=1.0`; omitted stops are evenly distributed.
    pub position: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "kebab-case")]
#[ts(export, optional_fields)]
pub enum RectGradient {
    Linear {
        /// Angle in degrees matching CSS `linear-gradient` (0 = to top, 90 = to right, 180 = to bottom).
        angle: Option<f32>,
        stops: Vec<GradientStop>,
    },
    Radial {
        /// Normalized center in `[0..1, 0..1]`, defaults to `[0.5, 0.5]`.
        center: Option<[f32; 2]>,
        /// Normalized radius relative to `min(width, height) * 0.5`, defaults to `1.0`.
        radius: Option<f32>,
        stops: Vec<GradientStop>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export, optional_fields)]
pub struct RectShadow {
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur: f32,
    pub spread: f32,
    #[ts(type = "string")]
    pub color: Color,
    pub inset: bool,
    /// Discard pixels inside the box to prevent darkening behind translucent panels.
    pub cutout: bool,
}

impl Default for RectShadow {
    fn default() -> Self {
        Self {
            offset_x: 0.0,
            offset_y: 0.0,
            blur: 0.0,
            spread: 0.0,
            color: Color::new(0.0, 0.0, 0.0, 1.0),
            inset: false,
            cutout: false,
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export, optional_fields)]
pub struct RectProps {
    pub width: Patch<f32>,
    pub height: Patch<f32>,
    #[ts(type = "string", optional)]
    pub background_color: Patch<Color>,
    pub gradient: Patch<RectGradient>,
    pub border_radius: Patch<BorderRadius>,
    pub border_width: Patch<BorderWidth>,
    #[ts(type = "string", optional)]
    pub border_color: Patch<Color>,
    pub shadows: Patch<Vec<RectShadow>>,
}

/// Evaluates whether local point `(x, y)` lies inside a rounded rectangle `[0..w, 0..h]`.
pub(crate) fn point_in_rounded_rect(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    radii: [f32; 4],
) -> bool {
    if width <= 0.0 || height <= 0.0 || x < 0.0 || y < 0.0 || x > width || y > height {
        return false;
    }
    let half_w = width * 0.5;
    let half_h = height * 0.5;
    let px = x - half_w;
    let py = y - half_h;
    let max_r = half_w.min(half_h);
    // radii = [top_left, top_right, bottom_right, bottom_left]
    let r = if py >= 0.0 {
        if px >= 0.0 { radii[2] } else { radii[3] }
    } else if px >= 0.0 {
        radii[1]
    } else {
        radii[0]
    }
    .clamp(0.0, max_r);

    let qx = px.abs() - half_w + r;
    let qy = py.abs() - half_h + r;
    let out_dist = qx.max(0.0).hypot(qy.max(0.0));
    let in_dist = qx.max(qy).min(0.0);
    out_dist + in_dist - r <= 0.0
}

/// Packs up to `MAX_GRADIENT_STOPS` stops, distributing omitted positions evenly and
/// enforcing non-decreasing stop order within `0.0..=1.0`.
pub(crate) fn resolve_gradient_stops(stops: &[GradientStop]) -> (u32, [[f32; 4]; 4], [f32; 4]) {
    if stops.len() > MAX_GRADIENT_STOPS {
        warn!(
            "Rect gradient has {} stops; truncating to {MAX_GRADIENT_STOPS}",
            stops.len()
        );
    }

    let count = stops.len().min(MAX_GRADIENT_STOPS);
    let mut colors = [[0.0_f32; 4]; 4];
    let mut positions = [1.0_f32; 4];
    if count == 0 {
        return (0, colors, positions);
    }

    for i in 0..count {
        let c = &stops[i].color;
        colors[i] = [c.r, c.g, c.b, c.a];
        if let Some(p) = stops[i].position {
            positions[i] = p.clamp(0.0, 1.0);
        } else {
            positions[i] = f32::NAN;
        }
    }

    if count == 1 {
        positions[0] = if positions[0].is_nan() {
            0.0
        } else {
            positions[0]
        };
        return (1, colors, positions);
    }

    if positions[0].is_nan() {
        positions[0] = 0.0;
    }
    if positions[count - 1].is_nan() {
        positions[count - 1] = 1.0;
    }

    let mut last_explicit = 0usize;
    for i in 1..count {
        if !positions[i].is_nan() {
            let start = positions[last_explicit];
            let end = positions[i].max(start);
            positions[i] = end;
            let span = (i - last_explicit) as f32;
            for j in (last_explicit + 1)..i {
                let t = (j - last_explicit) as f32 / span;
                positions[j] = start + (end - start) * t;
            }
            last_explicit = i;
        }
    }

    for i in 1..count {
        if positions[i] < positions[i - 1] {
            positions[i] = positions[i - 1];
        }
    }

    (count as u32, colors, positions)
}

/// Outward expansion (in logical pixels) required to contain an outer shadow's Gaussian tail.
pub(crate) fn shadow_pad(shadow: &RectShadow) -> f32 {
    if shadow.inset {
        return 0.0;
    }
    let spread = shadow.spread.max(0.0);
    let blur = shadow.blur.max(0.0);
    let max_offset = shadow.offset_x.abs().max(shadow.offset_y.abs());
    (spread + blur * 1.5 + max_offset + 2.0).ceil()
}

#[derive(Debug, Node)]
pub struct Rect {
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub background_color: Color,
    pub gradient: Option<RectGradient>,
    pub border_radius: BorderRadius,
    pub border_width: BorderWidth,
    pub border_color: Color,
    pub shadows: Vec<RectShadow>,

    #[base]
    node_base: NodeBase,
}

impl Default for Rect {
    fn default() -> Self {
        Self {
            width: None,
            height: None,
            background_color: Color::new(0.0, 0.0, 0.0, 0.0),
            gradient: None,
            border_radius: BorderRadius::default(),
            border_width: BorderWidth::default(),
            border_color: Color::new(0.0, 0.0, 0.0, 0.0),
            shadows: Vec::new(),
            node_base: NodeBase::default(),
        }
    }
}

impl Rect {
    pub fn new(label: String) -> Self {
        Self {
            node_base: NodeBase::new(label),
            ..Self::default()
        }
    }

    /// Global visual bounds including the 1px AA fringe and any outer shadows.
    pub(crate) fn global_visual_bounds(&self) -> Bound {
        let (w, h) = self.base().layout_size();
        let mut local = Bound::new(-1.0, -1.0, w + 1.0, h + 1.0);
        for shadow in &self.shadows {
            if !shadow.inset && shadow.color.a > 0.0 {
                let pad = shadow_pad(shadow);
                local = local.union(&Bound::new(-pad, -pad, w + pad, h + pad));
            }
        }
        local.transform(self.base().global_transform())
    }
}

impl Focusable for Rect {
    fn contains(&self, x: f32, y: f32, _: &FocusablePayload) -> bool {
        let (w, h) = self.base().layout_size();
        point_in_rounded_rect(x, y, w, h, self.border_radius.to_corners())
    }
}

impl Node for Rect {
    fn create_instance(label: Option<String>) -> Result<Box<dyn Node>>
    where
        Self: Sized,
    {
        Ok(Box::new(Self::new(label.unwrap_or_default())))
    }

    #[inline]
    fn node_type(&self) -> &'static str {
        "rect"
    }

    fn update_properties(&mut self, props: &mut JSValue) {
        let props: RectProps = from_js(props).unwrap();
        match props.width {
            Patch::Set(v) => self.width = Some(v.max(0.0)),
            Patch::Reset => self.width = None,
            Patch::Missing => {}
        }
        match props.height {
            Patch::Set(v) => self.height = Some(v.max(0.0)),
            Patch::Reset => self.height = None,
            Patch::Missing => {}
        }
        apply_patch!(props.background_color => self.background_color, Color::new(0.0, 0.0, 0.0, 0.0));
        match props.gradient {
            Patch::Set(g) => self.gradient = Some(g),
            Patch::Reset => self.gradient = None,
            Patch::Missing => {}
        }
        apply_patch!(props.border_radius => self.border_radius, BorderRadius::default());
        apply_patch!(props.border_width => self.border_width, BorderWidth::default());
        apply_patch!(props.border_color => self.border_color, Color::new(0.0, 0.0, 0.0, 0.0));
        apply_patch!(props.shadows => self.shadows, Vec::new());
        self.base_mut().pend_update();
    }

    fn measure(&mut self) {
        let (content_w, content_h) = if self.width.is_none() || self.height.is_none() {
            measure_children_layout_size(self.base())
        } else {
            (0.0, 0.0)
        };
        let w = self.width.unwrap_or(content_w).max(0.0);
        let h = self.height.unwrap_or(content_h).max(0.0);
        self.base_mut().set_layout_size(w, h);
    }

    fn as_focusable(&self) -> Option<&dyn Focusable> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stop(pos: Option<f32>) -> GradientStop {
        GradientStop {
            color: Color::new(1.0, 0.0, 0.0, 1.0),
            position: pos,
        }
    }

    #[test]
    fn gradient_stops_distribute_truncate_and_clamp_monotonically() {
        let (count, _, pos) = resolve_gradient_stops(&[stop(None), stop(None), stop(None)]);
        assert_eq!(count, 3);
        assert!((pos[0] - 0.0).abs() < 1e-6);
        assert!((pos[1] - 0.5).abs() < 1e-6);
        assert!((pos[2] - 1.0).abs() < 1e-6);

        let (count, _, pos) = resolve_gradient_stops(&[
            stop(Some(0.6)),
            stop(Some(0.2)),
            stop(None),
            stop(Some(0.8)),
            stop(Some(1.0)),
        ]);
        assert_eq!(count, 4);
        assert!((pos[0] - 0.6).abs() < 1e-6);
        assert!((pos[1] - 0.6).abs() < 1e-6);
        assert!((pos[2] - 0.7).abs() < 1e-6);
        assert!((pos[3] - 0.8).abs() < 1e-6);
    }

    #[test]
    fn rounded_rect_hit_test_respects_per_corner_radii() {
        let radii = [20.0, 0.0, 100.0, 0.0];
        // Top-left corner outside r=20 misses; top-right corner with r=0 hits.
        assert!(!point_in_rounded_rect(1.0, 1.0, 100.0, 60.0, radii));
        assert!(point_in_rounded_rect(99.0, 1.0, 100.0, 60.0, radii));
        // Bottom-right corner clamps radius to min(w, h)/2 = 30.
        assert!(!point_in_rounded_rect(99.0, 59.0, 100.0, 60.0, radii));
        assert!(point_in_rounded_rect(50.0, 30.0, 100.0, 60.0, radii));
    }

    #[test]
    fn outer_shadow_expands_visual_bounds_but_inset_does_not() {
        let mut rect = Rect::new("card".to_string());
        rect.base_mut().set_layout_size(100.0, 50.0);
        rect.shadows = vec![RectShadow {
            offset_x: 0.0,
            offset_y: 8.0,
            blur: 16.0,
            spread: 2.0,
            inset: false,
            ..Default::default()
        }];
        let pad = shadow_pad(&rect.shadows[0]);
        assert_eq!(pad, 36.0);
        let vb = rect.global_visual_bounds();
        assert_eq!(vb, Bound::new(-36.0, -36.0, 136.0, 86.0));

        rect.shadows[0].inset = true;
        assert_eq!(shadow_pad(&rect.shadows[0]), 0.0);
        assert_eq!(
            rect.global_visual_bounds(),
            Bound::new(-1.0, -1.0, 101.0, 51.0)
        );
    }
}
