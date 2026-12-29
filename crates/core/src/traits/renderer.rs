use std::sync::mpsc::SyncSender;

use crate::base::Bound;
use wgpu::{BindGroupLayout, Device, Queue, RenderPipeline};

use crate::core::render_command::RenderCommand;

use super::{Node, RendererUpdatePayload};

pub type RenderCommandSender = SyncSender<RenderCommand>;

/// Whether a renderer needs a GPU frame after Pass A/B updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedrawStatus {
    /// This renderer has not opted into on-demand redraw.
    /// Triggers a one-time warning and forces rendering while its node is active.
    Unsupported,
    /// No visual output changed this frame.
    Clean,
    /// Visual output or GPU resources need updating; submit a frame.
    Dirty,
}

pub trait Renderer {
    fn name(&self) -> &'static str;
    fn render_pipeline(&self) -> &RenderPipeline;
    fn bind_group_layout(&self) -> &BindGroupLayout;

    fn begin(&self) {}
    fn finish(&self) {}

    #[allow(unused_variables)]
    fn prepare(
        &mut self,
        node: &mut dyn Node,
        device: &Device,
        queue: &Queue,
        payload: &RendererUpdatePayload,
    ) {
    }

    /// Read-only check called in Pass A right after `prepare` on otherwise-clean visible nodes.
    ///
    /// Defaults to [`RedrawStatus::Unsupported`] so custom renderers keep rendering
    /// continuously while their visible nodes are active.
    #[allow(unused_variables)]
    fn needs_redraw(&self, node: &dyn Node, now: f64) -> RedrawStatus {
        RedrawStatus::Unsupported
    }

    fn update(
        &mut self,
        node: &mut dyn Node,
        device: &Device,
        queue: &Queue,
        render_queue: &RenderCommandSender,
        payload: &RendererUpdatePayload,
    );

    fn should_collect_commands(&self, node: &dyn Node, stage_bound: &Bound) -> bool {
        node.base().visible() && node.base().global_content_bounds().intersects(stage_bound)
    }

    fn collect_commands(&self, node: &dyn Node, render_queue: &RenderCommandSender);
    #[allow(unused_variables)]
    fn collect_post_commands(&self, node: &dyn Node, render_queue: &RenderCommandSender) {}
}
