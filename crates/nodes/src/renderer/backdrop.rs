use moyu_core::base::{Bound, MVPMatrix, Rect};
use moyu_core::utils::coordinates::calculate_surface_physical_coordinates;
use moyu_resource::types::{Asset, AssetKind, PlainStatus};
use wgpu::util::DeviceExt;
use wgpu::*;

use moyu_core::core::render_command::RenderCommand;
use moyu_core::traits::{
    Node, NodeBaseTrait, RedrawStatus, RenderCommandSender, Renderer, RendererUpdatePayload,
};

use super::pass::{ShaderPass, ShaderPassBuiltins};
use crate::nodes::ShaderSource as NodeShaderSource;
use crate::nodes::backdrop::Backdrop;

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub struct BackdropParams {
    pub position: [f32; 2],
    pub size: [f32; 2],
    pub tint: [f32; 4],
    pub inv_xform_0: [f32; 4],
    pub box_xform: [f32; 4],
    pub radii: [f32; 4],
    pub uv_rect: [f32; 4],
}

fn compute_capture_rect(rect: Rect, padding: f32, stage_size: (f32, f32)) -> Rect {
    let pad = if padding.is_finite() {
        padding.max(0.0)
    } else {
        0.0
    };
    let stage_w = stage_size.0.max(0.0);
    let stage_h = stage_size.1.max(0.0);
    let min_x = (rect.x() - pad).clamp(0.0, stage_w);
    let min_y = (rect.y() - pad).clamp(0.0, stage_h);
    let max_x = (rect.x() + rect.width() + pad).clamp(min_x, stage_w);
    let max_y = (rect.y() + rect.height() + pad).clamp(min_y, stage_h);
    Rect::new(min_x, min_y, max_x - min_x, max_y - min_y)
}

fn compute_capture_uv_mapping(rect: Rect, capture_rect: Rect) -> ([f32; 2], [f32; 2]) {
    if capture_rect.width() <= 0.0 || capture_rect.height() <= 0.0 {
        return ([0.0, 0.0], [1.0, 1.0]);
    }
    let u0 = ((rect.x() - capture_rect.x()) / capture_rect.width()).clamp(0.0, 1.0);
    let v0 = ((rect.y() - capture_rect.y()) / capture_rect.height()).clamp(0.0, 1.0);
    let u_scale = (rect.width() / capture_rect.width()).clamp(0.0, 1.0 - u0);
    let v_scale = (rect.height() / capture_rect.height()).clamp(0.0, 1.0 - v0);
    ([u0, v0], [u_scale, v_scale])
}

fn build_backdrop_params(
    backdrop: &Backdrop,
    rect: Rect,
    uv_offset: [f32; 2],
    uv_scale: [f32; 2],
) -> Option<BackdropParams> {
    let gt = backdrop.base().global_transform();
    let a = gt.x_axis.x;
    let b = gt.x_axis.y;
    let c = gt.y_axis.x;
    let d = gt.y_axis.y;
    let det = a * d - b * c;
    if det.abs() <= 1e-6 {
        return None;
    }
    let inv_det = 1.0 / det;
    Some(BackdropParams {
        position: [rect.x(), rect.y()],
        size: [rect.width(), rect.height()],
        tint: [
            backdrop.base().tint().r,
            backdrop.base().tint().g,
            backdrop.base().tint().b,
            backdrop.base().tint().a * backdrop.base().global_opacity(),
        ],
        inv_xform_0: [d * inv_det, -b * inv_det, -c * inv_det, a * inv_det],
        box_xform: [
            gt.w_axis.x,
            gt.w_axis.y,
            *backdrop.base().width(),
            *backdrop.base().height(),
        ],
        radii: backdrop.border_radius.to_corners(),
        uv_rect: [uv_offset[0], uv_offset[1], uv_scale[0], uv_scale[1]],
    })
}

pub struct BackdropRenderer {
    format: TextureFormat,
    pipeline: RenderPipeline,
    bind_group_layout: BindGroupLayout,
    sampler: Sampler,
    shader_pass: ShaderPass,
}

impl BackdropRenderer {
    pub fn new(device: &Device, format: TextureFormat, sample_count: u32) -> Self {
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Backdrop Shader"),
            source: ShaderSource::Wgsl(include_str!("shaders/backdrop.wgsl").into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Backdrop Bind Group Layout"),
            entries: &[
                // BackdropParams uniform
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
                // Sampler
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
                // Texture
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
            label: Some("Backdrop Pipeline Layout"),
            bind_group_layouts: &[
                Some(&MVPMatrix::bind_group_layout(device)),
                Some(&bind_group_layout),
            ],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Backdrop Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(ColorTargetState {
                    format,
                    blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleList,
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
            label: Some("Backdrop Sampler"),
            address_mode_u: AddressMode::ClampToEdge,
            address_mode_v: AddressMode::ClampToEdge,
            address_mode_w: AddressMode::ClampToEdge,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            ..Default::default()
        });

        let shader_pass = ShaderPass::new(device, format, sample_count);

        Self {
            format,
            pipeline,
            bind_group_layout,
            sampler,
            shader_pass,
        }
    }

    fn update_custom_shader(
        &mut self,
        backdrop: &mut Backdrop,
        device: &Device,
        render_queue: &RenderCommandSender,
        payload: &RendererUpdatePayload,
        rect: Rect,
        uv_offset: [f32; 2],
        uv_scale: [f32; 2],
    ) {
        if backdrop.shader.is_none() || backdrop.shader_failed {
            return;
        }

        if let Err(err) = self.try_update_custom_shader(
            backdrop,
            device,
            render_queue,
            payload,
            rect,
            uv_offset,
            uv_scale,
        ) {
            log::error!(
                "backdrop node {}: {}, falling back to default blit",
                backdrop.base().id(),
                err
            );
            backdrop.clear_shader_state(true);
        }
    }

    fn try_update_custom_shader(
        &mut self,
        backdrop: &mut Backdrop,
        device: &Device,
        render_queue: &RenderCommandSender,
        payload: &RendererUpdatePayload,
        rect: Rect,
        uv_offset: [f32; 2],
        uv_scale: [f32; 2],
    ) -> Result<(), String> {
        if matches!(
            backdrop.shader,
            Some(NodeShaderSource::File { content: None, .. })
        ) {
            let Some(asset_id) = backdrop.shader_asset_id.as_ref() else {
                return Ok(());
            };
            let asset = asset_id.asset_unchecked();
            let Asset::Plain(plain) = asset.as_ref() else {
                unreachable!("backdrop shader file asset kind is not plain");
            };

            match plain.status() {
                PlainStatus::Reading => return Ok(()),
                PlainStatus::Error => {
                    return Err(format!("failed to load shader source '{}'", asset_id.url()));
                }
                PlainStatus::Ready => {
                    let content = plain.content().ok_or_else(|| {
                        format!(
                            "shader source '{}' is ready but has no content",
                            asset_id.url()
                        )
                    })?;
                    if let Some(NodeShaderSource::File {
                        content: shader_content,
                        ..
                    }) = backdrop.shader.as_mut()
                    {
                        *shader_content = Some((*content).clone());
                    }
                    backdrop.clear_shader_state(false);
                    backdrop.shader_dirty = true;
                }
            }
        }

        let (compiled_pipeline, param_bytes) = match backdrop.shader.as_ref() {
            None | Some(NodeShaderSource::File { content: None, .. }) => return Ok(()),
            Some(NodeShaderSource::Builtin { .. }) => {
                return Err("builtin shader source is not supported on backdrop".to_owned());
            }
            Some(shader_source) => {
                let compiled = if backdrop.shader_dirty || backdrop.shader_pipeline.is_none() {
                    let source_code = match shader_source {
                        NodeShaderSource::Raw { content, .. } => content.as_str(),
                        NodeShaderSource::File {
                            content: Some(content),
                            ..
                        } => content.as_str(),
                        _ => "",
                    };
                    // Checking "builtins.time" also matches "builtins.time_delta".
                    let uses_time = source_code.contains("builtins.time")
                        || source_code.contains("builtins.frame");
                    let pipeline = self.shader_pass.compile_pipeline(
                        device,
                        shader_source,
                        self.shader_pass.sample_count(),
                    )?;
                    Some((pipeline, uses_time))
                } else {
                    None
                };
                let params = shader_source.pack_params_uniform_bytes()?;
                (compiled, params)
            }
        };

        if let Some((pipeline, uses_time)) = compiled_pipeline {
            backdrop.shader_pipeline = Some(pipeline);
            backdrop.shader_uses_time = uses_time;
            backdrop.shader_dirty = false;
            backdrop.shader_bind_group = None;
        }

        self.shader_pass.ensure_uniform_buffers(
            device,
            &mut backdrop.shader_render_uniform_buffer,
            &mut backdrop.shader_hidden_uniform_buffer,
            &mut backdrop.shader_builtins_uniform_buffer,
            &mut backdrop.shader_params_uniform_buffer,
        );

        let (time, time_delta, frame) = backdrop.advance_shader_timeline(payload.timestamp);

        let render_uniform_buffer = backdrop.shader_render_uniform_buffer.as_ref().unwrap();
        let hidden_uniform_buffer = backdrop.shader_hidden_uniform_buffer.as_ref().unwrap();
        let builtins_uniform_buffer = backdrop.shader_builtins_uniform_buffer.as_ref().unwrap();
        let params_uniform_buffer = backdrop.shader_params_uniform_buffer.as_ref().unwrap();

        if backdrop.shader_bind_group.is_none() {
            // channel0 exposes the filtered/blurred backdrop; channel1 exposes the raw sharp capture.
            let channel_views = [
                backdrop.final_view.clone(),
                backdrop.source_view.clone(),
                None,
                None,
            ];
            backdrop.shader_bind_group = Some(self.shader_pass.create_bind_group(
                device,
                render_uniform_buffer,
                hidden_uniform_buffer,
                builtins_uniform_buffer,
                params_uniform_buffer,
                &channel_views,
            ));
        }

        self.shader_pass
            .write_render_uniform(render_queue, render_uniform_buffer, rect);
        self.shader_pass.write_hidden_uniform(
            render_queue,
            hidden_uniform_buffer,
            uv_scale,
            uv_offset,
        );
        self.shader_pass.write_builtins_uniform(
            render_queue,
            builtins_uniform_buffer,
            ShaderPassBuiltins {
                time,
                time_delta,
                progress: 0.0,
                effect_id: -1,
                frame,
                channel_count: 2,
                stage_size: [payload.stage_logical_size.0, payload.stage_logical_size.1],
            },
        );
        self.shader_pass
            .write_params_uniform(render_queue, params_uniform_buffer, &param_bytes)
    }
}

impl Renderer for BackdropRenderer {
    fn name(&self) -> &'static str {
        "backdrop"
    }

    fn render_pipeline(&self) -> &RenderPipeline {
        unreachable!("BackdropRenderer does not use a render pipeline")
    }

    fn bind_group_layout(&self) -> &BindGroupLayout {
        unreachable!("BackdropRenderer does not use a bind group layout")
    }

    fn prepare(
        &mut self,
        node: &mut dyn Node,
        _device: &Device,
        _queue: &Queue,
        payload: &RendererUpdatePayload,
    ) {
        let backdrop = node.as_any_mut().downcast_mut::<Backdrop>().unwrap();

        if backdrop.shader_asset_id.is_some() {
            return;
        }

        let src = match backdrop.shader.as_ref() {
            Some(NodeShaderSource::File {
                src, content: None, ..
            }) => src.clone(),
            _ => return,
        };

        backdrop.shader_asset_id =
            Some(payload.resource_manager.load_asset(AssetKind::Plain, &src));
    }

    fn needs_redraw(&self, node: &dyn Node, _now: f64) -> RedrawStatus {
        let backdrop = node.as_any().downcast_ref::<Backdrop>().unwrap();
        if (backdrop.shader_pipeline.is_some() && backdrop.shader_uses_time)
            || backdrop.shader_dirty
        {
            return RedrawStatus::Dirty;
        }
        if matches!(
            backdrop.shader.as_ref(),
            Some(NodeShaderSource::File { content: None, .. })
        ) && let Some(asset_id) = backdrop.shader_asset_id.as_ref()
        {
            let asset = asset_id.asset_unchecked();
            if let Asset::Plain(plain) = asset.as_ref()
                && matches!(plain.status(), PlainStatus::Ready)
            {
                return RedrawStatus::Dirty;
            }
        }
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
        let backdrop = node.as_any_mut().downcast_mut::<Backdrop>().unwrap();

        let bounds = backdrop.base().global_content_bounds();

        let bounds = bounds.clamp(
            0.,
            0.,
            payload.stage_logical_size.0 as f32,
            payload.stage_logical_size.1 as f32,
        );

        if bounds.max_x() <= bounds.min_x() || bounds.max_y() <= bounds.min_y() {
            backdrop.rect = None;
            backdrop.capture_rect = None;
            return;
        }

        let rect = bounds.into_rect();
        let capture_rect =
            compute_capture_rect(rect, backdrop.capture_padding, payload.stage_logical_size);
        let (uv_offset, uv_scale) = compute_capture_uv_mapping(rect, capture_rect);

        let Some(params) = build_backdrop_params(backdrop, rect, uv_offset, uv_scale) else {
            backdrop.rect = None;
            backdrop.capture_rect = None;
            return;
        };

        let (_, _, width, height) = calculate_surface_physical_coordinates(
            &capture_rect,
            payload.stage_logical_size,
            payload.surface_logical_size,
            payload.scale_factor,
        );

        if width == 0 || height == 0 {
            backdrop.rect = None;
            backdrop.capture_rect = None;
            return;
        }

        // Check if we need to create or recreate textures
        let needs_recreation = backdrop.source_view.is_none()
            || backdrop.last_width != width
            || backdrop.last_height != height;

        if needs_recreation {
            // Create source texture
            let source_texture = device.create_texture(&TextureDescriptor {
                label: Some("Backdrop Source Texture"),
                size: Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: self.format,
                usage: TextureUsages::RENDER_ATTACHMENT
                    | TextureUsages::TEXTURE_BINDING
                    | TextureUsages::COPY_DST
                    | TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let source_view = source_texture.create_view(&TextureViewDescriptor::default());

            // Create final texture
            let final_texture = device.create_texture(&TextureDescriptor {
                label: Some("Backdrop Final Texture"),
                size: Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: self.format,
                usage: TextureUsages::RENDER_ATTACHMENT
                    | TextureUsages::TEXTURE_BINDING
                    | TextureUsages::COPY_DST
                    | TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let final_view = final_texture.create_view(&TextureViewDescriptor::default());

            let params_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Blit Params Buffer"),
                contents: bytemuck::bytes_of(&params),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });

            let bind_group = device.create_bind_group(&BindGroupDescriptor {
                label: Some("Blit Bind Group"),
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
                        resource: BindingResource::TextureView(&final_view),
                    },
                ],
            });

            // TODO: Call .destroy() on old textures to free memory immediately?
            // But currently there may be pending references in the render queue.
            backdrop.source_view = Some(source_view);
            backdrop.final_view = Some(final_view);
            backdrop.buffer = Some(params_buffer);
            backdrop.bind_group = Some(bind_group);
            // Force ShaderPass bind group recreation against the new capture views.
            backdrop.shader_bind_group = None;
            backdrop.rect = Some(rect);
            backdrop.capture_rect = Some(capture_rect);
            backdrop.last_width = width;
            backdrop.last_height = height;
        } else {
            backdrop.rect = Some(rect);
            backdrop.capture_rect = Some(capture_rect);

            if let Some(params_buffer) = &backdrop.buffer {
                let buf = bytemuck::bytes_of(&params);

                render_queue
                    .send(RenderCommand::WriteBuffer {
                        buffer: params_buffer.clone(),
                        offset: 0,
                        data: buf.to_vec(),
                        use_staging_belt: true,
                    })
                    .unwrap();
            }
        }

        self.update_custom_shader(
            backdrop,
            device,
            render_queue,
            payload,
            rect,
            uv_offset,
            uv_scale,
        );
    }

    fn collect_commands(&self, node: &dyn Node, render_queue: &RenderCommandSender) {
        let backdrop = node.as_any().downcast_ref::<Backdrop>().unwrap();

        if backdrop.base().tint().a * backdrop.base().global_opacity() <= 0.0 {
            return;
        }

        // 获取纹理引用
        let (source_view, final_view, rect, capture_rect) = match (
            backdrop.source_view.as_ref(),
            backdrop.final_view.as_ref(),
            backdrop.rect.as_ref(),
            backdrop.capture_rect.as_ref(),
        ) {
            (Some(sv), Some(fv), Some(rect), Some(capture_rect)) => {
                (sv.clone(), fv.clone(), *rect, *capture_rect)
            }
            _ => {
                // 纹理未初始化，跳过渲染
                return;
            }
        };

        // Commit any previous commands before capturing backdrop
        render_queue.send(RenderCommand::Barrier).unwrap();

        // Capture the backdrop
        render_queue
            .send(RenderCommand::CaptureBackdrop {
                source_view: source_view.clone(),
                final_view: final_view.clone(),
                rect: capture_rect,
                filters: backdrop.filters.clone(),
            })
            .unwrap();

        let (pipeline, bind_group) = match (
            backdrop.shader_pipeline.as_ref(),
            backdrop.shader_bind_group.as_ref(),
        ) {
            (Some(pipeline), Some(bind_group)) => (pipeline.clone(), bind_group.clone()),
            _ => (self.pipeline.clone(), backdrop.bind_group.clone().unwrap()),
        };

        render_queue
            .send(RenderCommand::Draw {
                pipeline,
                bind_group: Some(bind_group),
                extra_bind_groups: vec![],
                vertex_buffer: None,
                index_buffer: None,
                instance_buffer: None,
                count: 6,
                instance_count: 1,
                bounds: Some(Bound::from(rect)),
            })
            .unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn capture_rect_expands_and_clamps_to_stage_bounds() {
        let stage = (800.0, 600.0);

        // Interior rect expands symmetrically on all four sides.
        let interior = Rect::new(100.0, 120.0, 200.0, 150.0);
        assert_eq!(
            compute_capture_rect(interior, 24.0, stage),
            Rect::new(76.0, 96.0, 248.0, 198.0)
        );

        // Top-left edge clamps origin to (0, 0) while expanding right/bottom.
        let top_left = Rect::new(10.0, 5.0, 100.0, 80.0);
        assert_eq!(
            compute_capture_rect(top_left, 24.0, stage),
            Rect::new(0.0, 0.0, 134.0, 109.0)
        );

        // Bottom-right edge clamps max bounds to stage dimensions.
        let bottom_right = Rect::new(710.0, 540.0, 80.0, 50.0);
        assert_eq!(
            compute_capture_rect(bottom_right, 24.0, stage),
            Rect::new(686.0, 516.0, 114.0, 84.0)
        );

        // Negative and NaN padding collapse to the original rect.
        assert_eq!(compute_capture_rect(interior, -16.0, stage), interior);
        assert_eq!(compute_capture_rect(interior, f32::NAN, stage), interior);
    }

    #[test]
    fn capture_uv_mapping_aligns_node_rect_inside_capture_rect() {
        let stage = (800.0, 600.0);

        // Zero padding maps [0, 1] directly.
        let rect = Rect::new(100.0, 120.0, 200.0, 150.0);
        let (offset, scale) = compute_capture_uv_mapping(rect, rect);
        assert_eq!(offset, [0.0, 0.0]);
        assert_eq!(scale, [1.0, 1.0]);

        // Interior padded rect maps UV endpoints back to the exact node rect inside capture_rect.
        let padded = compute_capture_rect(rect, 25.0, stage);
        let (offset, scale) = compute_capture_uv_mapping(rect, padded);
        assert!(approx_eq(padded.x() + offset[0] * padded.width(), rect.x()));
        assert!(approx_eq(
            padded.y() + offset[1] * padded.height(),
            rect.y()
        ));
        assert!(approx_eq(
            padded.x() + (offset[0] + scale[0]) * padded.width(),
            rect.x() + rect.width()
        ));
        assert!(approx_eq(
            padded.y() + (offset[1] + scale[1]) * padded.height(),
            rect.y() + rect.height()
        ));

        // Edge-clamped capture rect produces asymmetric offsets that still map accurately.
        let edge_rect = Rect::new(10.0, 550.0, 100.0, 40.0);
        let edge_capture = compute_capture_rect(edge_rect, 20.0, stage);
        let (offset, scale) = compute_capture_uv_mapping(edge_rect, edge_capture);
        assert!(approx_eq(
            edge_capture.x() + offset[0] * edge_capture.width(),
            edge_rect.x()
        ));
        assert!(approx_eq(
            edge_capture.y() + offset[1] * edge_capture.height(),
            edge_rect.y()
        ));
        assert!(approx_eq(
            edge_capture.x() + (offset[0] + scale[0]) * edge_capture.width(),
            edge_rect.x() + edge_rect.width()
        ));
        assert!(approx_eq(
            edge_capture.y() + (offset[1] + scale[1]) * edge_capture.height(),
            edge_rect.y() + edge_rect.height()
        ));
    }
}
