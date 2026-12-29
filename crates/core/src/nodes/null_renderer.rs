use wgpu::*;

use crate::traits::{Node, RedrawStatus, RenderCommandSender, Renderer, RendererUpdatePayload};

/// A renderer that does nothing.
///
/// This is used when your node don't need to render anything.
pub struct VoidRenderer {}

impl VoidRenderer {
    pub fn new(_: &Device, _: TextureFormat) -> Self {
        Self {}
    }
}

impl Renderer for VoidRenderer {
    fn name(&self) -> &'static str {
        "void"
    }

    fn render_pipeline(&self) -> &RenderPipeline {
        unreachable!();
    }

    fn bind_group_layout(&self) -> &BindGroupLayout {
        unreachable!();
    }

    fn needs_redraw(&self, _node: &dyn Node, _now: f64) -> RedrawStatus {
        RedrawStatus::Clean
    }

    fn update(
        &mut self,
        _: &mut dyn Node,
        _: &Device,
        _: &Queue,
        _: &RenderCommandSender,
        _: &RendererUpdatePayload,
    ) {
        // do nothing
    }

    fn begin(&self) {}
    fn finish(&self) {}

    fn collect_commands(&self, _: &dyn Node, _: &RenderCommandSender) {}
}
