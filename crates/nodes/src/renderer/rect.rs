use bytemuck::{Pod, Zeroable};
use moyu_core::base::{Bound, MVPMatrix, VertexDesc};
use moyu_core::core::render_command::{
    InstanceData, InstancedDrawCommand, RenderCommand, next_batch_resource_id,
};
use moyu_core::traits::{
    Node, NodeBaseTrait, RedrawStatus, RenderCommandSender, Renderer, RendererUpdatePayload,
};
use wgpu::util::DeviceExt;
use wgpu::*;

use crate::nodes::{Rect, RectGradient, resolve_gradient_stops, shadow_pad};
use crate::renderer::RECTANGLE_INDICES;

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct QuadVertex {
    position: [f32; 2],
}

impl VertexDesc for QuadVertex {
    fn attribs() -> &'static [wgpu::VertexAttribute] {
        static ATTRIBS: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Float32x2];
        &ATTRIBS
    }
}

/// 192-byte instance payload for `rect_pipeline` (12 attrs at locations 1..=12).
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct RectInstance {
    pub xform_0: [f32; 4],
    pub xform_1: [f32; 4],
    pub radii: [f32; 4],
    pub border_widths: [f32; 4],
    pub border_color: [f32; 4],
    pub color_0: [f32; 4],
    pub color_1: [f32; 4],
    pub color_2: [f32; 4],
    pub color_3: [f32; 4],
    pub grad_stops: [f32; 4],
    pub grad_params: [f32; 4],
    pub tint_opacity: [f32; 4],
}

impl VertexDesc for RectInstance {
    fn attribs() -> &'static [wgpu::VertexAttribute] {
        static ATTRIBS: [wgpu::VertexAttribute; 12] = wgpu::vertex_attr_array![
            1 => Float32x4,
            2 => Float32x4,
            3 => Float32x4,
            4 => Float32x4,
            5 => Float32x4,
            6 => Float32x4,
            7 => Float32x4,
            8 => Float32x4,
            9 => Float32x4,
            10 => Float32x4,
            11 => Float32x4,
            12 => Float32x4
        ];
        &ATTRIBS
    }

    fn desc<'a>() -> wgpu::VertexBufferLayout<'a> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: Self::attribs(),
        }
    }
}

/// 96-byte instance payload for `shadow_pipeline` (6 attrs at locations 1..=6).
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct ShadowInstance {
    pub xform_0: [f32; 4],
    pub xform_1: [f32; 4],
    pub radii: [f32; 4],
    pub shadow_geom: [f32; 4],
    pub shadow_color: [f32; 4],
    pub shadow_flags: [f32; 4],
}

impl VertexDesc for ShadowInstance {
    fn attribs() -> &'static [wgpu::VertexAttribute] {
        static ATTRIBS: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
            1 => Float32x4,
            2 => Float32x4,
            3 => Float32x4,
            4 => Float32x4,
            5 => Float32x4,
            6 => Float32x4
        ];
        &ATTRIBS
    }

    fn desc<'a>() -> wgpu::VertexBufferLayout<'a> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: Self::attribs(),
        }
    }
}

pub struct RectRenderer {
    rect_pipeline_id: u64,
    rect_pipeline: RenderPipeline,
    shadow_pipeline_id: u64,
    shadow_pipeline: RenderPipeline,
    quad_buffer: Buffer,
    index_buffer: Buffer,
}

impl RectRenderer {
    pub fn new(device: &Device, format: TextureFormat, sample_count: u32) -> Self {
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Rect Shader"),
            source: ShaderSource::Wgsl(include_str!("shaders/rect.wgsl").into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("Rect Pipeline Layout"),
            bind_group_layouts: &[Some(&MVPMatrix::bind_group_layout(device))],
            immediate_size: 0,
        });

        let build_pipeline =
            |label: &str,
             vs_entry: &str,
             fs_entry: &str,
             instance_layout: VertexBufferLayout<'_>| {
                device.create_render_pipeline(&RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&pipeline_layout),
                    vertex: VertexState {
                        module: &shader,
                        entry_point: Some(vs_entry),
                        buffers: &[Some(QuadVertex::desc()), Some(instance_layout)],
                        compilation_options: PipelineCompilationOptions::default(),
                    },
                    fragment: Some(FragmentState {
                        module: &shader,
                        entry_point: Some(fs_entry),
                        targets: &[Some(ColorTargetState {
                            format,
                            blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                            write_mask: ColorWrites::ALL,
                        })],
                        compilation_options: PipelineCompilationOptions::default(),
                    }),
                    primitive: PrimitiveState {
                        topology: PrimitiveTopology::TriangleList,
                        front_face: FrontFace::Ccw,
                        cull_mode: None,
                        polygon_mode: PolygonMode::Fill,
                        ..Default::default()
                    },
                    depth_stencil: None,
                    multisample: MultisampleState {
                        count: sample_count,
                        mask: !0,
                        alpha_to_coverage_enabled: false,
                    },
                    multiview_mask: None,
                    cache: None,
                })
            };

        let rect_pipeline = build_pipeline(
            "Rect Render Pipeline",
            "vs_rect",
            "fs_rect",
            RectInstance::desc(),
        );
        let shadow_pipeline = build_pipeline(
            "Shadow Render Pipeline",
            "vs_shadow",
            "fs_shadow",
            ShadowInstance::desc(),
        );

        let quad_vertices = [
            QuadVertex {
                position: [0.0, 0.0],
            },
            QuadVertex {
                position: [0.0, 1.0],
            },
            QuadVertex {
                position: [1.0, 1.0],
            },
            QuadVertex {
                position: [1.0, 0.0],
            },
        ];
        let quad_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Rect Quad Buffer"),
            contents: bytemuck::cast_slice(&quad_vertices),
            usage: BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Rect Index Buffer"),
            contents: bytemuck::cast_slice(RECTANGLE_INDICES),
            usage: BufferUsages::INDEX,
        });

        Self {
            rect_pipeline_id: next_batch_resource_id(),
            rect_pipeline,
            shadow_pipeline_id: next_batch_resource_id(),
            shadow_pipeline,
            quad_buffer,
            index_buffer,
        }
    }
}

impl Renderer for RectRenderer {
    fn name(&self) -> &'static str {
        "rect"
    }

    fn render_pipeline(&self) -> &RenderPipeline {
        &self.rect_pipeline
    }

    fn bind_group_layout(&self) -> &BindGroupLayout {
        unreachable!("RectRenderer uses no group(1) bind group layout")
    }

    fn needs_redraw(&self, _node: &dyn Node, _now: f64) -> RedrawStatus {
        RedrawStatus::Clean
    }

    fn update(
        &mut self,
        _node: &mut dyn Node,
        _device: &Device,
        _queue: &Queue,
        _render_queue: &RenderCommandSender,
        _payload: &RendererUpdatePayload,
    ) {
    }

    fn should_collect_commands(&self, node: &dyn Node, stage_bound: &Bound) -> bool {
        if !node.base().visible() {
            return false;
        }
        let rect = node.as_any().downcast_ref::<Rect>().unwrap();
        node.base().global_content_bounds().intersects(stage_bound)
            || rect.global_visual_bounds().intersects(stage_bound)
    }

    fn collect_commands(&self, node: &dyn Node, render_queue: &RenderCommandSender) {
        let rect = node.as_any().downcast_ref::<Rect>().unwrap();
        let (w, h) = rect.base().layout_size();
        if w <= 0.0 || h <= 0.0 {
            return;
        }

        let gt = rect.base().global_transform();
        let xform_0 = [gt.x_axis.x, gt.x_axis.y, gt.y_axis.x, gt.y_axis.y];
        let tx = gt.w_axis.x;
        let ty = gt.w_axis.y;
        let tint = rect.base().tint();
        let opacity = *rect.base().global_opacity();
        let tint_opacity = [tint.r, tint.g, tint.b, tint.a * opacity];
        let radii = rect.border_radius.to_corners();
        let border_widths = rect.border_width.to_sides();

        // 1. Outer shadows paint behind the box.
        for shadow in &rect.shadows {
            if shadow.inset || shadow.color.a <= 0.0 || opacity <= 0.0 {
                continue;
            }
            let pad = shadow_pad(shadow);
            let instance = ShadowInstance {
                xform_0,
                xform_1: [tx, ty, w, h],
                radii,
                shadow_geom: [
                    shadow.offset_x,
                    shadow.offset_y,
                    shadow.blur.max(0.0),
                    shadow.spread,
                ],
                shadow_color: [
                    shadow.color.r,
                    shadow.color.g,
                    shadow.color.b,
                    shadow.color.a * tint.a * opacity,
                ],
                shadow_flags: [pad, 0.0, if shadow.cutout { 1.0 } else { 0.0 }, 0.0],
            };
            let bounds = Bound::new(-pad, -pad, w + pad, h + pad).transform(gt);
            render_queue
                .send(RenderCommand::DrawInstanced(InstancedDrawCommand {
                    pipeline_id: self.shadow_pipeline_id,
                    pipeline: self.shadow_pipeline.clone(),
                    bind_group_id: 0,
                    bind_group: None,
                    vertex_buffer: self.quad_buffer.clone(),
                    index_buffer: self.index_buffer.clone(),
                    index_count: 6,
                    bounds: Some(bounds),
                    instances: InstanceData::from_slice(bytemuck::bytes_of(&instance)),
                    instance_stride: std::mem::size_of::<ShadowInstance>() as u32,
                    instance_count: 1,
                }))
                .unwrap();
        }

        // 2. Box fill / gradient + border in one instanced draw.
        let has_fill = rect.gradient.is_some() || rect.background_color.a > 0.0;
        let has_border = !rect.border_width.is_zero() && rect.border_color.a > 0.0;
        if (has_fill || has_border) && opacity > 0.0 {
            let (grad_params, colors, stops) = match &rect.gradient {
                Some(RectGradient::Linear { angle, stops }) if stops.len() >= 2 => {
                    let (count, c, p) = resolve_gradient_stops(stops);
                    (
                        [(1 + count * 4) as f32, angle.unwrap_or(180.0), 0.0, 0.0],
                        c,
                        p,
                    )
                }
                Some(RectGradient::Radial {
                    center,
                    radius,
                    stops,
                }) if stops.len() >= 2 => {
                    let (count, c, p) = resolve_gradient_stops(stops);
                    let [cx, cy] = center.unwrap_or([0.5, 0.5]);
                    (
                        [
                            (2 + count * 4) as f32,
                            radius.unwrap_or(1.0).max(0.0001),
                            cx,
                            cy,
                        ],
                        c,
                        p,
                    )
                }
                _ => {
                    let bg = &rect.background_color;
                    let mut c = [[0.0_f32; 4]; 4];
                    c[0] = [bg.r, bg.g, bg.b, bg.a];
                    ([4.0, 0.0, 0.0, 0.0], c, [0.0, 1.0, 1.0, 1.0])
                }
            };

            let instance = RectInstance {
                xform_0,
                xform_1: [tx, ty, w, h],
                radii,
                border_widths,
                border_color: [
                    rect.border_color.r,
                    rect.border_color.g,
                    rect.border_color.b,
                    rect.border_color.a,
                ],
                color_0: colors[0],
                color_1: colors[1],
                color_2: colors[2],
                color_3: colors[3],
                grad_stops: stops,
                grad_params,
                tint_opacity,
            };
            let bounds = Bound::new(-1.0, -1.0, w + 1.0, h + 1.0).transform(gt);
            render_queue
                .send(RenderCommand::DrawInstanced(InstancedDrawCommand {
                    pipeline_id: self.rect_pipeline_id,
                    pipeline: self.rect_pipeline.clone(),
                    bind_group_id: 0,
                    bind_group: None,
                    vertex_buffer: self.quad_buffer.clone(),
                    index_buffer: self.index_buffer.clone(),
                    index_count: 6,
                    bounds: Some(bounds),
                    instances: InstanceData::from_slice(bytemuck::bytes_of(&instance)),
                    instance_stride: std::mem::size_of::<RectInstance>() as u32,
                    instance_count: 1,
                }))
                .unwrap();
        }

        // 3. Inset shadows clip strictly inside the inner padding box so borders stay crisp.
        let [bt, br, bb, bl] = border_widths;
        let inner_w = w - bl - br;
        let inner_h = h - bt - bb;
        if inner_w > 0.0 && inner_h > 0.0 && opacity > 0.0 {
            let inner_tx = tx + gt.x_axis.x * bl + gt.y_axis.x * bt;
            let inner_ty = ty + gt.x_axis.y * bl + gt.y_axis.y * bt;
            let inner_radii = [
                (radii[0] - bl.max(bt)).max(0.0),
                (radii[1] - br.max(bt)).max(0.0),
                (radii[2] - br.max(bb)).max(0.0),
                (radii[3] - bl.max(bb)).max(0.0),
            ];
            let inner_bounds = Bound::new(bl, bt, bl + inner_w, bt + inner_h).transform(gt);

            for shadow in &rect.shadows {
                if !shadow.inset || shadow.color.a <= 0.0 {
                    continue;
                }
                let instance = ShadowInstance {
                    xform_0,
                    xform_1: [inner_tx, inner_ty, inner_w, inner_h],
                    radii: inner_radii,
                    shadow_geom: [
                        shadow.offset_x,
                        shadow.offset_y,
                        shadow.blur.max(0.0),
                        shadow.spread,
                    ],
                    shadow_color: [
                        shadow.color.r,
                        shadow.color.g,
                        shadow.color.b,
                        shadow.color.a * tint.a * opacity,
                    ],
                    shadow_flags: [0.0, 1.0, 0.0, 0.0],
                };
                render_queue
                    .send(RenderCommand::DrawInstanced(InstancedDrawCommand {
                        pipeline_id: self.shadow_pipeline_id,
                        pipeline: self.shadow_pipeline.clone(),
                        bind_group_id: 0,
                        bind_group: None,
                        vertex_buffer: self.quad_buffer.clone(),
                        index_buffer: self.index_buffer.clone(),
                        index_count: 6,
                        bounds: Some(inner_bounds),
                        instances: InstanceData::from_slice(bytemuck::bytes_of(&instance)),
                        instance_stride: std::mem::size_of::<ShadowInstance>() as u32,
                        instance_count: 1,
                    }))
                    .unwrap();
            }
        }
    }
}
