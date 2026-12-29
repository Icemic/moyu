use bytemuck::{Pod, Zeroable};
use moyu_core::base::{Bound, MVPMatrix};
use moyu_core::core::render_command::RenderCommand;
use moyu_core::traits::{
    Node, NodeBaseTrait, RedrawStatus, RenderCommandSender, Renderer, RendererUpdatePayload,
};
use moyu_core::utils::coordinates::{
    calculate_layout_rect, calculate_surface_physical_coordinates,
};
use wgpu::util::DeviceExt;
use wgpu::*;

use crate::nodes::Clip;

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct RoundedClipParams {
    rect_pos: [f32; 2],
    rect_size: [f32; 2],
    inv_xform_0: [f32; 4],
    box_xform: [f32; 4],
    radii: [f32; 4],
}

pub struct ClipRenderer {
    format: TextureFormat,
    sample_count: u32,
    pipeline: RenderPipeline,
    bind_group_layout: BindGroupLayout,
    sampler: Sampler,
}

impl ClipRenderer {
    pub fn new(device: &Device, format: TextureFormat, sample_count: u32) -> Self {
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Rounded Clip Shader"),
            source: ShaderSource::Wgsl(include_str!("shaders/clip_rounded.wgsl").into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Rounded Clip Bind Group Layout"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::VERTEX | ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("Rounded Clip Pipeline Layout"),
            bind_group_layouts: &[
                Some(&MVPMatrix::bind_group_layout(device)),
                Some(&bind_group_layout),
            ],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Rounded Clip Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: PipelineCompilationOptions::default(),
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(ColorTargetState {
                    format,
                    blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: ColorWrites::ALL,
                })],
                compilation_options: PipelineCompilationOptions::default(),
            }),
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: MultisampleState {
                count: sample_count,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });

        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("Rounded Clip Sampler"),
            address_mode_u: AddressMode::ClampToEdge,
            address_mode_v: AddressMode::ClampToEdge,
            address_mode_w: AddressMode::ClampToEdge,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            ..Default::default()
        });

        Self {
            format,
            sample_count,
            pipeline,
            bind_group_layout,
            sampler,
        }
    }
}

impl Renderer for ClipRenderer {
    fn name(&self) -> &'static str {
        "clip"
    }

    fn render_pipeline(&self) -> &RenderPipeline {
        &self.pipeline
    }

    fn bind_group_layout(&self) -> &BindGroupLayout {
        &self.bind_group_layout
    }

    fn needs_redraw(&self, _node: &dyn Node, _now: f64) -> RedrawStatus {
        RedrawStatus::Clean
    }

    fn update(
        &mut self,
        node: &mut dyn Node,
        device: &Device,
        _queue: &Queue,
        render_queue: &RenderCommandSender,
        payload: &RendererUpdatePayload,
    ) {
        let rect = calculate_layout_rect(
            node,
            payload.stage_logical_size.0,
            payload.stage_logical_size.1,
        );

        let clip = node.as_any_mut().downcast_mut::<Clip>().unwrap();
        clip.rect = rect;

        // Fast path: keep rectangular clips on zero-cost hardware scissor rects.
        if clip.border_radius.is_zero() {
            clip.use_rounded_pass = false;
            if clip.offscreen_view.is_some() {
                clip.offscreen_view = None;
                clip.msaa_view = None;
                clip.buffer = None;
                clip.bind_group = None;
                clip.last_width = 0;
                clip.last_height = 0;
            }
            return;
        }

        let (_, _, width, height) = calculate_surface_physical_coordinates(
            &rect,
            payload.stage_logical_size,
            payload.surface_logical_size,
            payload.scale_factor,
        );

        if width == 0 || height == 0 {
            clip.use_rounded_pass = false;
            return;
        }

        let gt = clip.base().global_transform();
        let a = gt.x_axis.x;
        let b = gt.x_axis.y;
        let c = gt.y_axis.x;
        let d = gt.y_axis.y;
        let det = a * d - b * c;
        if det.abs() <= 1e-6 {
            clip.use_rounded_pass = false;
            return;
        }
        let inv_det = 1.0 / det;
        let params = RoundedClipParams {
            rect_pos: [rect.x(), rect.y()],
            rect_size: [rect.width(), rect.height()],
            inv_xform_0: [d * inv_det, -b * inv_det, -c * inv_det, a * inv_det],
            box_xform: [
                gt.w_axis.x,
                gt.w_axis.y,
                *clip.base().width(),
                *clip.base().height(),
            ],
            radii: clip.border_radius.to_corners(),
        };

        let needs_recreation =
            clip.offscreen_view.is_none() || clip.last_width != width || clip.last_height != height;

        if needs_recreation {
            let offscreen_texture = device.create_texture(&TextureDescriptor {
                label: Some("Rounded Clip Offscreen Texture"),
                size: Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: self.format,
                usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let offscreen_view = offscreen_texture.create_view(&TextureViewDescriptor::default());
            let msaa_view = if self.sample_count > 1 {
                Some(
                    device
                        .create_texture(&TextureDescriptor {
                            label: Some("Rounded Clip MSAA Texture"),
                            size: Extent3d {
                                width,
                                height,
                                depth_or_array_layers: 1,
                            },
                            mip_level_count: 1,
                            sample_count: self.sample_count,
                            dimension: TextureDimension::D2,
                            format: self.format,
                            usage: TextureUsages::RENDER_ATTACHMENT,
                            view_formats: &[],
                        })
                        .create_view(&TextureViewDescriptor::default()),
                )
            } else {
                None
            };

            let params_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Rounded Clip Params Buffer"),
                contents: bytemuck::bytes_of(&params),
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            });
            let bind_group = device.create_bind_group(&BindGroupDescriptor {
                label: Some("Rounded Clip Bind Group"),
                layout: &self.bind_group_layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: params_buffer.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::Sampler(&self.sampler),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: BindingResource::TextureView(&offscreen_view),
                    },
                ],
            });

            clip.offscreen_view = Some(offscreen_view);
            clip.msaa_view = msaa_view;
            clip.buffer = Some(params_buffer);
            clip.bind_group = Some(bind_group);
            clip.last_width = width;
            clip.last_height = height;
        } else if let Some(params_buffer) = &clip.buffer {
            render_queue
                .send(RenderCommand::WriteBuffer {
                    buffer: params_buffer.clone(),
                    offset: 0,
                    data: bytemuck::bytes_of(&params).to_vec(),
                    use_staging_belt: true,
                })
                .unwrap();
        }

        clip.use_rounded_pass = true;
    }

    fn collect_commands(&self, node: &dyn Node, render_queue: &RenderCommandSender) {
        let clip = node.as_any().downcast_ref::<Clip>().unwrap();

        if clip.use_rounded_pass
            && let Some(offscreen_view) = clip.offscreen_view.as_ref()
        {
            let target_view = clip
                .msaa_view
                .clone()
                .unwrap_or_else(|| offscreen_view.clone());
            let resolve_view = clip.msaa_view.as_ref().map(|_| offscreen_view.clone());
            render_queue
                .send(RenderCommand::BeginRenderTargetPass {
                    target_view,
                    resolve_view,
                    rect: clip.rect,
                    content_origin: None,
                })
                .unwrap();
            return;
        }

        render_queue
            .send(RenderCommand::BeginClip { rect: clip.rect })
            .unwrap();
    }

    fn collect_post_commands(&self, node: &dyn Node, render_queue: &RenderCommandSender) {
        let clip = node.as_any().downcast_ref::<Clip>().unwrap();

        if clip.use_rounded_pass
            && let Some(bind_group) = clip.bind_group.as_ref()
        {
            render_queue
                .send(RenderCommand::EndRenderTargetPass)
                .unwrap();
            render_queue
                .send(RenderCommand::Draw {
                    pipeline: self.pipeline.clone(),
                    bind_group: Some(bind_group.clone()),
                    extra_bind_groups: vec![],
                    vertex_buffer: None,
                    index_buffer: None,
                    instance_buffer: None,
                    count: 6,
                    instance_count: 1,
                    bounds: Some(Bound::from(clip.rect)),
                })
                .unwrap();
            return;
        }

        render_queue.send(RenderCommand::EndClip).unwrap();
    }
}
