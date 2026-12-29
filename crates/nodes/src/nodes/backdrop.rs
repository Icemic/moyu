use std::sync::Arc;

use anyhow::Result;
use moyu_core::base::Rect;
use moyu_macros::Node;
use moyu_resource::types::AssetId;
use serde::{Deserialize, Serialize};

use moyu_core::apply_patch;
use moyu_core::core::render_command::FilterKind;
use moyu_core::nodes::NodeBase;
use moyu_core::traits::{Focusable, FocusablePayload, Node, NodeBaseTrait};
use moyu_core::utils::convert::{JSValue, from_js};
use moyu_core::utils::patch::Patch;
use ts_rs::TS;

use super::{BorderRadius, ShaderSource, point_in_rounded_rect};

#[derive(Debug, Node)]
pub struct Backdrop {
    pub filters: Vec<FilterKind>,
    pub border_radius: BorderRadius,
    pub shader: Option<ShaderSource>,
    pub capture_padding: f32,

    /// Source texture for capturing backdrop (before filter)
    pub source_view: Option<wgpu::TextureView>,

    /// Final texture after applying filters
    pub final_view: Option<wgpu::TextureView>,

    /// Rect area to capture and draw, relative to the stage
    pub rect: Option<Rect>,
    /// Stage-clamped capture rect (rect expanded by capture_padding)
    pub capture_rect: Option<Rect>,
    pub buffer: Option<wgpu::Buffer>,
    pub bind_group: Option<wgpu::BindGroup>,

    /// Last allocated texture size (for detecting resize)
    pub(crate) last_width: u32,
    pub(crate) last_height: u32,

    pub(crate) shader_asset_id: Option<Arc<AssetId>>,
    pub(crate) shader_dirty: bool,
    pub(crate) shader_failed: bool,
    pub(crate) shader_pipeline: Option<wgpu::RenderPipeline>,
    pub(crate) shader_uses_time: bool,
    pub(crate) shader_bind_group: Option<wgpu::BindGroup>,
    pub(crate) shader_render_uniform_buffer: Option<wgpu::Buffer>,
    pub(crate) shader_hidden_uniform_buffer: Option<wgpu::Buffer>,
    pub(crate) shader_builtins_uniform_buffer: Option<wgpu::Buffer>,
    pub(crate) shader_params_uniform_buffer: Option<wgpu::Buffer>,
    pub(crate) shader_elapsed_time: f64,
    pub(crate) shader_last_tick_at: Option<f64>,
    pub(crate) shader_frame: u32,

    #[base]
    node_base: NodeBase,
}

impl Default for Backdrop {
    fn default() -> Self {
        Self {
            filters: Vec::new(),
            border_radius: BorderRadius::default(),
            shader: None,
            capture_padding: 0.0,
            source_view: None,
            final_view: None,
            rect: None,
            capture_rect: None,
            buffer: None,
            bind_group: None,
            last_width: 0,
            last_height: 0,
            shader_asset_id: None,
            shader_dirty: false,
            shader_failed: false,
            shader_pipeline: None,
            shader_uses_time: false,
            shader_bind_group: None,
            shader_render_uniform_buffer: None,
            shader_hidden_uniform_buffer: None,
            shader_builtins_uniform_buffer: None,
            shader_params_uniform_buffer: None,
            shader_elapsed_time: 0.0,
            shader_last_tick_at: None,
            shader_frame: 0,
            node_base: NodeBase::default(),
        }
    }
}

impl Backdrop {
    pub fn new(label: String) -> Self {
        Self {
            node_base: NodeBase::new(label),
            ..Default::default()
        }
    }

    pub(crate) fn clear_shader_state(&mut self, failed: bool) {
        self.shader_failed = failed;
        self.shader_dirty = false;
        self.shader_pipeline = None;
        self.shader_uses_time = false;
        self.shader_bind_group = None;
    }

    pub(crate) fn advance_shader_timeline(&mut self, timestamp: f64) -> (f32, f32, u32) {
        let mut time_delta = 0.0;
        let frame = self.shader_frame;

        if let Some(last_tick_at) = self.shader_last_tick_at {
            time_delta = (timestamp - last_tick_at).max(0.0);
            self.shader_elapsed_time += time_delta;
        }

        self.shader_last_tick_at = Some(timestamp);
        self.shader_frame = self.shader_frame.saturating_add(1);

        (self.shader_elapsed_time as f32, time_delta as f32, frame)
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
    pub shader: Patch<ShaderSource>,
    pub capture_padding: Patch<f32>,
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
        let props: BackdropProps = match from_js(props) {
            Ok(props) => props,
            Err(err) => {
                log::error!(
                    "backdrop node {}: failed to parse props: {:?}",
                    self.base().id(),
                    err
                );
                return;
            }
        };
        apply_patch!(props.filters => self.filters, Vec::new());
        apply_patch!(props.width => |v| self.base_mut().set_intrinsic_width(v as f32), 0);
        apply_patch!(props.height => |v| self.base_mut().set_intrinsic_height(v as f32), 0);
        apply_patch!(props.border_radius => self.border_radius, BorderRadius::default());
        apply_patch!(
            props.capture_padding => |v| self.capture_padding = if v.is_finite() { v.max(0.0) } else { 0.0 },
            0.0_f32
        );
        match props.shader {
            Patch::Set(shader) => {
                let mut shader = shader.sanitize(*self.base().id());
                let same_file_src = match (self.shader.as_ref(), &mut shader) {
                    (
                        Some(ShaderSource::File {
                            src: current_src,
                            content: current_content,
                            ..
                        }),
                        ShaderSource::File {
                            src: next_src,
                            content: next_content,
                            ..
                        },
                    ) if current_src == next_src => {
                        next_content.clone_from(current_content);
                        true
                    }
                    _ => false,
                };
                let shader_dirty = self
                    .shader
                    .as_ref()
                    .map_or(true, |prev| prev.needs_pipeline_recompile(&shader));
                let shader_changed = self.shader.as_ref() != Some(&shader);
                let file_pending = matches!(shader, ShaderSource::File { .. }) && !same_file_src;

                self.shader = Some(shader);
                if file_pending {
                    self.shader_asset_id = None;
                    self.base_mut().pend_prepare();
                } else if !matches!(self.shader, Some(ShaderSource::File { .. })) {
                    self.shader_asset_id = None;
                }
                if shader_dirty {
                    self.clear_shader_state(false);
                    self.shader_dirty = true;
                } else if shader_changed {
                    self.shader_failed = false;
                }
            }
            Patch::Reset => {
                self.shader = None;
                self.shader_asset_id = None;
                self.clear_shader_state(false);
                self.shader_elapsed_time = 0.0;
                self.shader_last_tick_at = None;
                self.shader_frame = 0;
            }
            Patch::Missing => {}
        }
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
