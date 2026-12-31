//! Built-in performance HUD rendered at the end of the main render pass.
//!
//! Draws directly in surface logical coordinates using a pre-baked monospace ASCII
//! atlas so it never perturbs scene nodes, batch statistics, or on-demand redraw.

use std::time::Duration;

use bytemuck::{Pod, Zeroable};
use moyu_pal::time::Instant;
use wgpu::util::DeviceExt;
use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingResource, BindingType, BlendComponent, BlendFactor,
    BlendOperation, BlendState, Buffer, BufferAddress, BufferUsages, ColorTargetState, ColorWrites,
    Device, Extent3d, FilterMode, FragmentState, FrontFace, MipmapFilterMode, MultisampleState,
    PipelineCompilationOptions, PipelineLayoutDescriptor, PolygonMode, PrimitiveState,
    PrimitiveTopology, Queue, RenderPass, RenderPipeline, RenderPipelineDescriptor,
    SamplerBindingType, SamplerDescriptor, ShaderModuleDescriptor, ShaderSource, ShaderStages,
    TexelCopyBufferLayout, TexelCopyTextureInfo, TextureAspect, TextureDescriptor,
    TextureDimension, TextureFormat, TextureSampleType, TextureUsages, TextureViewDescriptor,
    TextureViewDimension, VertexBufferLayout, VertexState, VertexStepMode, vertex_attr_array,
};

use super::PerfSnapshot;

const ATLAS_PNG: &[u8] = include_bytes!("../../../static/perf-font-atlas.png");

// Atlas geometry matching crates/core/static/perf-font-atlas.png (Inconsolata SemiBold 28px).
const ATLAS_COLS: u32 = 16;
const ATLAS_ROWS: u32 = 6;
const CELL_W: f32 = 28.0;
const CELL_H: f32 = 36.0;
const BAKED_ADVANCE_X: f32 = 14.0;
const BAKED_MARGIN_X: f32 = 7.0;

// Visual styling in surface logical pixels.
const FONT_SCALE: f32 = 0.5;
const QUAD_W: f32 = CELL_W * FONT_SCALE;
const QUAD_H: f32 = CELL_H * FONT_SCALE;
const ADVANCE_X: f32 = BAKED_ADVANCE_X * FONT_SCALE;
const GLYPH_OFFSET_X: f32 = -BAKED_MARGIN_X * FONT_SCALE;

const ORIGIN_X: f32 = 0.0;
const ORIGIN_Y: f32 = 0.0;
const PAD_X: f32 = 10.0;
const PAD_Y: f32 = 1.0;
const BG_COLOR: [f32; 4] = [0.06, 0.07, 0.09, 0.78];
const TEXT_COLOR: [f32; 4] = [0.95, 0.96, 0.98, 1.0];

const REFRESH_INTERVAL: Duration = Duration::from_millis(250);
const MAX_CHARS: usize = 128;
const MAX_VERTICES: usize = (1 + MAX_CHARS) * 6;

const HUD_WGSL: &str = r#"
struct VertexInput {
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
}

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
}

@group(0) @binding(0) var atlas_tex: texture_2d<f32>;
@group(0) @binding(1) var atlas_sampler: sampler;

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    return VertexOutput(vec4<f32>(in.pos, 0.0, 1.0), in.uv, in.color);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    if (in.uv.x < 0.0) {
        return in.color;
    }
    // The atlas has one mip level, so sampling after the background return needs no derivatives.
    let alpha = textureSampleLevel(atlas_tex, atlas_sampler, in.uv, 0.0).r;
    return vec4<f32>(in.color.rgb, in.color.a * alpha);
}
"#;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct HudVertex {
    pos: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
}

impl HudVertex {
    fn desc() -> VertexBufferLayout<'static> {
        const ATTRIBS: [wgpu::VertexAttribute; 3] =
            vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4];
        VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as BufferAddress,
            step_mode: VertexStepMode::Vertex,
            attributes: &ATTRIBS,
        }
    }
}

pub(super) struct PerfOverlay {
    pipeline: RenderPipeline,
    bind_group: BindGroup,
    vertex_buffer: Buffer,
    vertices: Vec<HudVertex>,
    vertex_count: u32,
    cached_text: String,
    cached_surface_size: (f32, f32),
    last_refresh: Instant,
}

impl PerfOverlay {
    pub(super) fn new(
        device: &Device,
        queue: &Queue,
        format: TextureFormat,
        sample_count: u32,
    ) -> Self {
        let image = moyu_image::decode(ATLAS_PNG).expect("embedded perf font atlas must decode");
        let width = image.width();
        let height = image.height();
        let alpha_bytes: Vec<u8> = image.data().chunks_exact(4).map(|px| px[0]).collect();

        let texture = device.create_texture(&TextureDescriptor {
            label: Some("Perf Overlay Atlas"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::R8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: TextureAspect::All,
            },
            &alpha_bytes,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width),
                rows_per_image: Some(height),
            },
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        let view = texture.create_view(&TextureViewDescriptor::default());
        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("Perf Overlay Sampler"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let bind_group_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Perf Overlay Bind Group Layout"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        multisampled: false,
                        view_dimension: TextureViewDimension::D2,
                        sample_type: TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("Perf Overlay Bind Group"),
            layout: &bind_group_layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(&sampler),
                },
            ],
        });

        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Perf Overlay Shader"),
            source: ShaderSource::Wgsl(HUD_WGSL.into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("Perf Overlay Pipeline Layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Perf Overlay Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(HudVertex::desc())],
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
        });

        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Perf Overlay Vertex Buffer"),
            contents: &vec![0u8; MAX_VERTICES * std::mem::size_of::<HudVertex>()],
            usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
        });

        Self {
            pipeline,
            bind_group,
            vertex_buffer,
            vertices: Vec::with_capacity(MAX_VERTICES),
            vertex_count: 0,
            cached_text: String::new(),
            cached_surface_size: (0.0, 0.0),
            last_refresh: Instant::now(),
        }
    }

    pub(super) fn draw(
        &mut self,
        queue: &Queue,
        pass: &mut RenderPass,
        surface_logical_size: (f32, f32),
        viewport_physical_size: (u32, u32),
        snapshot: PerfSnapshot,
    ) {
        if viewport_physical_size.0 == 0
            || viewport_physical_size.1 == 0
            || surface_logical_size.0 <= 0.0
            || surface_logical_size.1 <= 0.0
        {
            return;
        }

        let is_idle = snapshot.fps == 0.0;
        let showing_idle = self.cached_text.starts_with("0.0 idle");
        let need_text_update = self.cached_text.is_empty()
            || self.last_refresh.elapsed() >= REFRESH_INTERVAL
            || is_idle != showing_idle;

        let mut dirty = false;
        if need_text_update {
            self.last_refresh = Instant::now();
            let PerfSnapshot {
                fps,
                frame_time_ms,
                batch_stats,
                node_count,
                asset_count,
            } = snapshot;
            let next = if is_idle {
                format!(
                    "0.0 idle | {frame_time_ms:.1}ms | dc {}/{} | nodes {node_count} | assets {asset_count}",
                    batch_stats.output_draws, batch_stats.input_draws
                )
            } else {
                format!(
                    "{fps:.1} fps | {frame_time_ms:.1}ms | dc {}/{} | nodes {node_count} | assets {asset_count}",
                    batch_stats.output_draws, batch_stats.input_draws
                )
            };
            if next != self.cached_text {
                self.cached_text = next;
                dirty = true;
            }
        }

        if self.cached_surface_size != surface_logical_size {
            self.cached_surface_size = surface_logical_size;
            dirty = true;
        }

        if dirty {
            self.rebuild_vertices(surface_logical_size);
            if !self.vertices.is_empty() {
                queue.write_buffer(&self.vertex_buffer, 0, bytemuck::cast_slice(&self.vertices));
            }
        }

        if self.vertex_count == 0 {
            return;
        }

        pass.set_viewport(
            0.0,
            0.0,
            viewport_physical_size.0 as f32,
            viewport_physical_size.1 as f32,
            0.0,
            1.0,
        );
        pass.set_scissor_rect(0, 0, viewport_physical_size.0, viewport_physical_size.1);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.draw(0..self.vertex_count, 0..1);
    }

    fn rebuild_vertices(&mut self, (sw, sh): (f32, f32)) {
        self.vertices.clear();
        let char_count = self.cached_text.bytes().take(MAX_CHARS).count();
        let bar_w = PAD_X * 2.0 + char_count as f32 * ADVANCE_X;
        let bar_h = PAD_Y * 2.0 + QUAD_H;

        push_quad(
            &mut self.vertices,
            sw,
            sh,
            ORIGIN_X,
            ORIGIN_Y,
            bar_w,
            bar_h,
            [-1.0, -1.0],
            [-1.0, -1.0],
            BG_COLOR,
        );

        let du = 1.0 / ATLAS_COLS as f32;
        let dv = 1.0 / ATLAS_ROWS as f32;
        let text_y = ORIGIN_Y + PAD_Y;

        for (idx, byte) in self.cached_text.bytes().take(MAX_CHARS).enumerate() {
            let glyph_idx = if (0x20..=0x7E).contains(&byte) {
                (byte - 0x20) as u32
            } else {
                0
            };
            if glyph_idx == 0 {
                continue;
            }
            let col = glyph_idx % ATLAS_COLS;
            let row = glyph_idx / ATLAS_COLS;
            let u0 = col as f32 * du;
            let v0 = row as f32 * dv;
            let x = ORIGIN_X + PAD_X + idx as f32 * ADVANCE_X + GLYPH_OFFSET_X;

            push_quad(
                &mut self.vertices,
                sw,
                sh,
                x,
                text_y,
                QUAD_W,
                QUAD_H,
                [u0, v0],
                [u0 + du, v0 + dv],
                TEXT_COLOR,
            );
        }

        self.vertex_count = self.vertices.len() as u32;
    }
}

#[allow(clippy::too_many_arguments)]
fn push_quad(
    out: &mut Vec<HudVertex>,
    sw: f32,
    sh: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    uv0: [f32; 2],
    uv1: [f32; 2],
    color: [f32; 4],
) {
    let x0 = (x / sw) * 2.0 - 1.0;
    let x1 = ((x + w) / sw) * 2.0 - 1.0;
    let y0 = 1.0 - (y / sh) * 2.0;
    let y1 = 1.0 - ((y + h) / sh) * 2.0;

    out.extend_from_slice(&[
        HudVertex {
            pos: [x0, y0],
            uv: [uv0[0], uv0[1]],
            color,
        },
        HudVertex {
            pos: [x0, y1],
            uv: [uv0[0], uv1[1]],
            color,
        },
        HudVertex {
            pos: [x1, y0],
            uv: [uv1[0], uv0[1]],
            color,
        },
        HudVertex {
            pos: [x1, y0],
            uv: [uv1[0], uv0[1]],
            color,
        },
        HudVertex {
            pos: [x0, y1],
            uv: [uv0[0], uv1[1]],
            color,
        },
        HudVertex {
            pos: [x1, y1],
            uv: [uv1[0], uv1[1]],
            color,
        },
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atlas_png_decodes_with_expected_dimensions() {
        let image = moyu_image::decode(ATLAS_PNG).expect("atlas PNG should decode");
        assert_eq!(image.width(), (ATLAS_COLS as f32 * CELL_W) as u32);
        assert_eq!(image.height(), (ATLAS_ROWS as f32 * CELL_H) as u32);
        assert!(image.data().chunks_exact(4).any(|px| px[0] > 0));
        assert!(image.data().chunks_exact(4).any(|px| px[0] == 0));
    }
}
