use anyhow::Result;
use moyu_core::base::Rect;
use moyu_macros::Node;
use serde::{Deserialize, Serialize};

use moyu_core::apply_patch;
use moyu_core::core::render_command::FilterKind;
use moyu_core::nodes::NodeBase;
use moyu_core::traits::{Focusable, FocusablePayload, Node, NodeBaseTrait};
use moyu_core::utils::convert::{JSValue, from_js};
use moyu_core::utils::patch::Patch;
use ts_rs::TS;

use super::{BorderRadius, point_in_rounded_rect};

#[derive(Debug, Node)]
pub struct Backdrop {
    pub filters: Vec<FilterKind>,
    pub border_radius: BorderRadius,

    /// Source texture for capturing backdrop (before filter)
    pub source_view: Option<wgpu::TextureView>,

    /// Final texture after applying filters
    pub final_view: Option<wgpu::TextureView>,

    /// Rect area to capture and draw, relative to the stage
    pub rect: Option<Rect>,
    pub buffer: Option<wgpu::Buffer>,
    pub bind_group: Option<wgpu::BindGroup>,

    /// Last allocated texture size (for detecting resize)
    pub(crate) last_width: u32,
    pub(crate) last_height: u32,

    #[base]
    node_base: NodeBase,
}

impl Default for Backdrop {
    fn default() -> Self {
        Self {
            filters: Vec::new(),
            border_radius: BorderRadius::default(),
            source_view: None,
            final_view: None,
            rect: None,
            buffer: None,
            bind_group: None,
            last_width: 0,
            last_height: 0,
            node_base: NodeBase::default(),
        }
    }
}

impl Backdrop {
    pub fn new(label: String) -> Self {
        Self {
            filters: vec![],
            border_radius: BorderRadius::default(),
            source_view: None,
            final_view: None,
            rect: None,
            buffer: None,
            bind_group: None,
            last_width: 0,
            last_height: 0,
            node_base: NodeBase::new(label),
        }
    }
}

impl Focusable for Backdrop {
    fn contains(&self, x: f32, y: f32, _: &FocusablePayload) -> bool {
        let width = *self.base().width();
        let height = *self.base().height();
        point_in_rounded_rect(x, y, width, height, self.border_radius.to_corners())
    }
}

#[derive(Debug, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export, optional_fields)]
pub struct BackdropProps {
    pub filters: Patch<Vec<FilterKind>>,
    pub width: Patch<u32>,
    pub height: Patch<u32>,
    pub border_radius: Patch<BorderRadius>,
}

impl Node for Backdrop {
    fn create_instance(label: Option<String>) -> Result<Box<dyn Node>>
    where
        Self: Sized,
    {
        let label = label.unwrap_or_default();
        Ok(Box::new(Self::new(label)))
    }

    #[inline]
    fn node_type(&self) -> &'static str {
        "backdrop"
    }

    fn update_properties(&mut self, props: &mut JSValue) {
        let props: BackdropProps = from_js(props).unwrap();
        apply_patch!(props.filters => self.filters, Vec::new());
        apply_patch!(props.width => |v| self.base_mut().set_intrinsic_width(v as f32), 0);
        apply_patch!(props.height => |v| self.base_mut().set_intrinsic_height(v as f32), 0);
        apply_patch!(props.border_radius => self.border_radius, BorderRadius::default());
        self.base_mut().pend_update();
    }

    fn as_focusable(&self) -> Option<&dyn Focusable> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_backdrop_rejects_corner_hits_and_accepts_interior() {
        let mut backdrop = Backdrop::new("rounded".to_string());
        backdrop.base_mut().set_intrinsic_size(120.0, 80.0);
        backdrop.base_mut().set_layout_size(120.0, 80.0);
        backdrop.border_radius = BorderRadius::Corners([24.0, 0.0, 24.0, 0.0]);
        let payload = FocusablePayload {
            surface_size: moyu_core::base::SurfaceSize::default(),
            stage_size: moyu_core::base::SurfaceSize::default(),
        };

        assert!(!backdrop.contains(1.0, 1.0, &payload));
        assert!(backdrop.contains(119.0, 1.0, &payload));
        assert!(backdrop.contains(60.0, 40.0, &payload));
        assert!(!backdrop.contains(119.0, 79.0, &payload));
        assert!(backdrop.contains(1.0, 79.0, &payload));
    }
}
