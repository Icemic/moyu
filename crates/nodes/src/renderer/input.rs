use std::sync::Arc;

use glam::vec3a;
use huozi::layout::Vertex;
use moyu_core::base::{MVPMatrix, Rect, Transform};
use moyu_core::core::render_command::RenderCommand;
use moyu_core::traits::{
    Node, NodeBaseTrait, RedrawStatus, RenderCommandSender, Renderer, RendererUpdatePayload,
};
use wgpu::util::{BufferInitDescriptor, DeviceExt};
use wgpu::*;

use crate::nodes::Input;
use crate::text_runtime::text_runtime;

use super::text::{TextGpu, build_text_mesh};

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct InputOverlayVertex {
    position: [f32; 3],
    color: [f32; 4],
}

impl InputOverlayVertex {
    fn desc<'a>() -> VertexBufferLayout<'a> {
        use std::mem;
        VertexBufferLayout {
            array_stride: mem::size_of::<Self>() as BufferAddress,
            step_mode: VertexStepMode::Vertex,
            attributes: &[
                VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: VertexFormat::Float32x3,
                },
                VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: VertexFormat::Float32x4,
                },
            ],
        }
    }
}

pub struct InputRenderer {
    text_gpu: Arc<TextGpu>,
    overlay_pipeline: RenderPipeline,
}

impl InputRenderer {
    pub fn new(
        device: &Device,
        format: TextureFormat,
        sample_count: u32,
        text_gpu: Arc<TextGpu>,
    ) -> Self {
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Input Overlay Shader"),
            source: ShaderSource::Wgsl(include_str!("shaders/input_overlay.wgsl").into()),
        });
        let overlay_bind_group_layout = MVPMatrix::bind_group_layout(device);
        let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("Input Overlay Pipeline Layout"),
            bind_group_layouts: &[Some(&overlay_bind_group_layout)],
            immediate_size: 0,
        });
        let overlay_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Input Overlay Pipeline"),
            layout: Some(&layout),
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(InputOverlayVertex::desc())],
                compilation_options: PipelineCompilationOptions::default(),
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(ColorTargetState {
                    format,
                    blend: Some(BlendState {
                        color: BlendComponent {
                            src_factor: BlendFactor::SrcAlpha,
                            dst_factor: BlendFactor::OneMinusSrcAlpha,
                            operation: BlendOperation::Add,
                        },
                        alpha: BlendComponent {
                            src_factor: BlendFactor::One,
                            dst_factor: BlendFactor::OneMinusSrcAlpha,
                            operation: BlendOperation::Add,
                        },
                    }),
                    write_mask: ColorWrites::ALL,
                })],
                compilation_options: PipelineCompilationOptions::default(),
            }),
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: None,
            multisample: MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });

        Self {
            text_gpu,
            overlay_pipeline,
        }
    }

    fn upload_text_mesh(
        &self,
        node: &mut Input,
        device: &Device,
        render_queue: &RenderCommandSender,
        vertices: &[Vertex],
        indices: &[u16],
    ) {
        upload_mesh(
            label("Input Text"),
            device,
            render_queue,
            &mut node.vertex_buffer,
            &mut node.index_buffer,
            &mut node.num_indices,
            vertices,
            indices,
        );
    }

    fn upload_overlay_mesh(
        label_prefix: &'static str,
        device: &Device,
        render_queue: &RenderCommandSender,
        vertex_buffer: &mut Option<Buffer>,
        index_buffer: &mut Option<Buffer>,
        num_indices: &mut u32,
        vertices: &[InputOverlayVertex],
        indices: &[u16],
    ) {
        upload_mesh(
            label_prefix,
            device,
            render_queue,
            vertex_buffer,
            index_buffer,
            num_indices,
            vertices,
            indices,
        );
    }
}

fn label(name: &'static str) -> &'static str {
    name
}

fn upload_mesh<V: bytemuck::Pod>(
    label: &'static str,
    device: &Device,
    render_queue: &RenderCommandSender,
    vertex_buffer: &mut Option<Buffer>,
    index_buffer: &mut Option<Buffer>,
    num_indices: &mut u32,
    vertices: &[V],
    indices: &[u16],
) {
    if vertices.is_empty() || indices.is_empty() {
        *num_indices = 0;
        return;
    }
    *num_indices = indices.len() as u32;

    let vertex_bytes = bytemuck::cast_slice(vertices);
    let index_bytes = bytemuck::cast_slice(indices);

    let too_small = vertex_buffer
        .as_ref()
        .is_some_and(|buffer| buffer.size() < vertex_bytes.len() as BufferAddress)
        || index_buffer
            .as_ref()
            .is_some_and(|buffer| buffer.size() < index_bytes.len() as BufferAddress);
    if too_small {
        *vertex_buffer = None;
        *index_buffer = None;
    }

    if vertex_buffer.is_none() {
        *vertex_buffer = Some(device.create_buffer_init(&BufferInitDescriptor {
            label: Some(label),
            contents: vertex_bytes,
            usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
        }));
        *index_buffer = Some(device.create_buffer_init(&BufferInitDescriptor {
            label: Some(label),
            contents: index_bytes,
            usage: BufferUsages::INDEX | BufferUsages::COPY_DST,
        }));
        return;
    }

    render_queue
        .send(RenderCommand::WriteBuffer {
            buffer: vertex_buffer.as_ref().unwrap().clone(),
            offset: 0,
            data: vertex_bytes.to_vec(),
            use_staging_belt: true,
        })
        .unwrap();
    render_queue
        .send(RenderCommand::WriteBuffer {
            buffer: index_buffer.as_ref().unwrap().clone(),
            offset: 0,
            data: index_bytes.to_vec(),
            use_staging_belt: true,
        })
        .unwrap();
}

fn push_quad(
    vertices: &mut Vec<InputOverlayVertex>,
    indices: &mut Vec<u16>,
    rect: Rect,
    transform: &Transform,
    color: [f32; 4],
) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let x0 = rect.x();
    let y0 = rect.y();
    let x1 = x0 + rect.width();
    let y1 = y0 + rect.height();
    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
    let base = vertices.len() as u16;
    for (x, y) in corners {
        let p = transform.transform_point3a(vec3a(x, y, 1.0));
        vertices.push(InputOverlayVertex {
            position: [p.x, p.y, 1.0],
            color,
        });
    }
    indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
}

impl Renderer for InputRenderer {
    fn name(&self) -> &'static str {
        "input"
    }

    fn render_pipeline(&self) -> &RenderPipeline {
        &self.text_gpu.pipeline
    }

    fn bind_group_layout(&self) -> &BindGroupLayout {
        &self.text_gpu.bind_group_layout
    }

    fn prepare(
        &mut self,
        node: &mut dyn Node,
        _device: &Device,
        _queue: &Queue,
        _payload: &RendererUpdatePayload,
    ) {
        let node = node.as_any_mut().downcast_mut::<Input>().unwrap();
        let mut guard = text_runtime().lock();
        let Some(huozi) = guard.as_mut() else {
            return;
        };
        if !node.base_mut().take_prepare() {
            return;
        }
        node.prepare_render(huozi);
    }

    fn needs_redraw(&self, node: &dyn Node, now: f64) -> RedrawStatus {
        let node = node.as_any().downcast_ref::<Input>().unwrap();
        if node.needs_redraw(now) {
            RedrawStatus::Dirty
        } else {
            RedrawStatus::Clean
        }
    }

    fn update(
        &mut self,
        node: &mut dyn Node,
        device: &Device,
        queue: &Queue,
        render_queue: &RenderCommandSender,
        payload: &RendererUpdatePayload,
    ) {
        self.text_gpu.sync_atlas(queue);
        let node = node.as_any_mut().downcast_mut::<Input>().unwrap();
        let scroll_changed = node.update_scroll(payload.timestamp);
        let blink_changed = node.update_blink(payload.timestamp);
        let need_text = node.base_mut().pop_update_vertices() || scroll_changed;
        let need_overlay = node.take_overlay_dirty() || scroll_changed || blink_changed;

        node.clip_rect =
            node.content_clip_rect(payload.stage_logical_size.0, payload.stage_logical_size.1);

        if !need_text && !need_overlay {
            return;
        }

        if need_text {
            let transform = *node.base().global_transform();
            let tint = node.base().tint().clone();
            let opacity = *node.base().global_opacity();
            let (vertices, indices) = build_text_mesh(
                &node.glyph_vertices,
                node.render_offset(),
                &transform,
                &tint,
                opacity,
            );
            self.upload_text_mesh(node, device, render_queue, &vertices, &indices);
        }

        if need_overlay {
            let transform = *node.base().global_transform();
            let mut sel_vertices = Vec::new();
            let mut sel_indices = Vec::new();
            let selection_color = node.selection_color().to_array();
            for &rect in &node.selection_rects {
                push_quad(
                    &mut sel_vertices,
                    &mut sel_indices,
                    rect,
                    &transform,
                    selection_color,
                );
            }
            InputRenderer::upload_overlay_mesh(
                "Input Selection",
                device,
                render_queue,
                &mut node.selection_vertex_buffer,
                &mut node.selection_index_buffer,
                &mut node.selection_num_indices,
                &sel_vertices,
                &sel_indices,
            );

            let mut caret_vertices = Vec::new();
            let mut caret_indices = Vec::new();
            if let Some(rect) = node.caret_quad() {
                push_quad(
                    &mut caret_vertices,
                    &mut caret_indices,
                    rect,
                    &transform,
                    node.caret_color().to_array(),
                );
            }
            InputRenderer::upload_overlay_mesh(
                "Input Caret",
                device,
                render_queue,
                &mut node.caret_vertex_buffer,
                &mut node.caret_index_buffer,
                &mut node.caret_num_indices,
                &caret_vertices,
                &caret_indices,
            );
        }
    }

    fn collect_commands(&self, node: &dyn Node, render_queue: &RenderCommandSender) {
        let node = node
            .as_any()
            .downcast_ref::<Input>()
            .expect("this node is not an input node");

        render_queue
            .send(RenderCommand::BeginClip {
                rect: node.clip_rect,
            })
            .unwrap();

        let bounds = Some(*node.base().global_content_bounds());

        if node.selection_num_indices > 0
            && let (Some(vertex_buffer), Some(index_buffer)) = (
                node.selection_vertex_buffer.as_ref(),
                node.selection_index_buffer.as_ref(),
            )
        {
            render_queue
                .send(RenderCommand::Draw {
                    pipeline: self.overlay_pipeline.clone(),
                    bind_group: None,
                    extra_bind_groups: vec![],
                    vertex_buffer: Some(vertex_buffer.clone()),
                    index_buffer: Some(index_buffer.clone()),
                    instance_buffer: None,
                    count: node.selection_num_indices,
                    instance_count: 1,
                    bounds,
                })
                .unwrap();
        }

        if node.num_indices > 0
            && let (Some(vertex_buffer), Some(index_buffer)) =
                (node.vertex_buffer.as_ref(), node.index_buffer.as_ref())
        {
            render_queue
                .send(RenderCommand::Draw {
                    pipeline: self.text_gpu.pipeline.clone(),
                    bind_group: Some(self.text_gpu.bind_group.clone()),
                    extra_bind_groups: vec![],
                    vertex_buffer: Some(vertex_buffer.clone()),
                    index_buffer: Some(index_buffer.clone()),
                    instance_buffer: None,
                    count: node.num_indices,
                    instance_count: 1,
                    bounds,
                })
                .unwrap();
        }

        if node.caret_num_indices > 0
            && let (Some(vertex_buffer), Some(index_buffer)) = (
                node.caret_vertex_buffer.as_ref(),
                node.caret_index_buffer.as_ref(),
            )
        {
            render_queue
                .send(RenderCommand::Draw {
                    pipeline: self.overlay_pipeline.clone(),
                    bind_group: None,
                    extra_bind_groups: vec![],
                    vertex_buffer: Some(vertex_buffer.clone()),
                    index_buffer: Some(index_buffer.clone()),
                    instance_buffer: None,
                    count: node.caret_num_indices,
                    instance_count: 1,
                    bounds,
                })
                .unwrap();
        }
    }

    fn collect_post_commands(&self, _node: &dyn Node, render_queue: &RenderCommandSender) {
        render_queue.send(RenderCommand::EndClip).unwrap();
    }
}
