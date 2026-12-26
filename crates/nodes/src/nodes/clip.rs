use anyhow::Result;
use moyu_core::base::{Bound, Rect};
use moyu_macros::Node;
use serde::{Deserialize, Serialize};

use moyu_core::apply_patch;
use moyu_core::nodes::NodeBase;
use moyu_core::traits::{Focusable, FocusablePayload, Node, NodeBaseTrait};
use moyu_core::utils::convert::{JSValue, from_js};
use moyu_core::utils::patch::Patch;
use ts_rs::TS;

use super::{BorderRadius, point_in_rounded_rect};

#[derive(Debug, Default, Node)]
pub struct Clip {
    pub rect: Rect,
    pub border_radius: BorderRadius,

    pub(crate) use_rounded_pass: bool,
    pub(crate) offscreen_view: Option<wgpu::TextureView>,
    pub(crate) msaa_view: Option<wgpu::TextureView>,
    pub(crate) buffer: Option<wgpu::Buffer>,
    pub(crate) bind_group: Option<wgpu::BindGroup>,
    pub(crate) last_width: u32,
    pub(crate) last_height: u32,

    #[base]
    node_base: NodeBase,
}

impl Clip {
    pub fn new(label: String) -> Self {
        Self {
            rect: Rect::default(),
            border_radius: BorderRadius::default(),
            use_rounded_pass: false,
            offscreen_view: None,
            msaa_view: None,
            buffer: None,
            bind_group: None,
            last_width: 0,
            last_height: 0,
            node_base: NodeBase::new(label),
        }
    }

    fn contains_bounds(&self, x: f32, y: f32) -> bool {
        let width = *self.base().width();
        let height = *self.base().height();
        point_in_rounded_rect(x, y, width, height, self.border_radius.to_corners())
    }
}

impl Focusable for Clip {
    fn contains(&self, x: f32, y: f32, _: &FocusablePayload) -> bool {
        self.contains_bounds(x, y)
    }

    fn contains_children(&self, x: f32, y: f32, _: &FocusablePayload) -> bool {
        self.contains_bounds(x, y)
    }
}

#[derive(Debug, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export, optional_fields)]
pub struct ClipProps {
    pub width: Patch<u32>,
    pub height: Patch<u32>,
    pub border_radius: Patch<BorderRadius>,
}

impl Node for Clip {
    fn create_instance(label: Option<String>) -> Result<Box<dyn Node>>
    where
        Self: Sized,
    {
        let label = label.unwrap_or_default();
        Ok(Box::new(Self::new(label)))
    }

    #[inline]
    fn node_type(&self) -> &'static str {
        "clip"
    }

    fn update_properties(&mut self, props: &mut JSValue) {
        let props: ClipProps = from_js(props).unwrap();
        apply_patch!(props.width => |v| self.base_mut().set_intrinsic_width(v as f32), 0);
        apply_patch!(props.height => |v| self.base_mut().set_intrinsic_height(v as f32), 0);
        apply_patch!(props.border_radius => self.border_radius, BorderRadius::default());
        self.base_mut().pend_update();
    }

    fn as_focusable(&self) -> Option<&dyn Focusable> {
        Some(self)
    }

    fn visible_bounds(&self) -> Bound {
        // Content outside the clip rect is not visible, so it must not enlarge
        // the bounds ancestors use for hit testing.
        let (width, height) = self.base().layout_size();
        Bound::new(0.0, 0.0, width, height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_clip_rejects_corner_hits_and_accepts_interior() {
        let mut clip = Clip::new("rounded".to_string());
        clip.base_mut().set_intrinsic_size(120.0, 80.0);
        clip.base_mut().set_layout_size(120.0, 80.0);
        clip.border_radius = BorderRadius::Corners([24.0, 0.0, 24.0, 0.0]);
        let payload = FocusablePayload {
            surface_size: moyu_core::base::SurfaceSize::default(),
            stage_size: moyu_core::base::SurfaceSize::default(),
        };

        assert!(!clip.contains(1.0, 1.0, &payload));
        assert!(!clip.contains_children(1.0, 1.0, &payload));
        assert!(clip.contains(119.0, 1.0, &payload));
        assert!(clip.contains_children(60.0, 40.0, &payload));
        assert!(!clip.contains(119.0, 79.0, &payload));
    }
}
