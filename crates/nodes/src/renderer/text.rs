use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use glam::vec3a;
use huozi::Huozi;
use huozi::constant::TEXTURE_SIZE;
use huozi::glyph_vertices::{TextRole, TextVertices, UnitVertices};
use huozi::layout::{EllipsisDirection, Vertex};
use log::error;
use wgpu::Texture;
use wgpu::{util::DeviceExt, *};

use moyu_core::base::{MVPMatrix, Transform};
use moyu_core::core::render_command::RenderCommand;
use moyu_core::traits::{Node, NodeBaseTrait, RenderCommandSender, RendererUpdatePayload};
use moyu_core::traits::{NodeEventSource, RedrawStatus, Renderer};

use crate::events::{
    TextEllipsisDirection, TextEllipsisPlacement, TextEllipsisRect, TextEvent, TextLayoutEvent,
};
use crate::nodes::{Text, TextPrintMode};
use crate::text_runtime::text_runtime;

/// GPU resources shared by the text and input renderers.
pub struct TextGpu {
    pub pipeline: RenderPipeline,
    texture: Texture,
    _sampler: Sampler,
    _view: TextureView,
    pub bind_group_layout: BindGroupLayout,
    pub bind_group: BindGroup,
    last_texture_version: AtomicU64,
}

impl TextGpu {
    pub fn new(device: &Device, format: TextureFormat, sample_count: u32) -> Self {
        let size = wgpu::Extent3d {
            width: TEXTURE_SIZE,
            height: TEXTURE_SIZE,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sdf texture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let _view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let _sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
            label: Some("text_bind_group_layout"),
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&_sampler),
                },
            ],
            label: Some("text_bind_group"),
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Text Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/text.wgsl").into()),
        });

        let render_pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("Text Pipeline Layout"),
            bind_group_layouts: &[
                Some(&MVPMatrix::bind_group_layout(device)),
                Some(&bind_group_layout),
            ],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Text Render Pipeline"),
            layout: Some(&render_pipeline_layout),
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(Vertex::desc())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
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
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: FrontFace::Ccw,
                cull_mode: Some(Face::Back),
                // Setting this to anything other than Fill requires Features::NON_FILL_POLYGON_MODE
                polygon_mode: PolygonMode::Fill,
                // Requires Features::DEPTH_CLIP_CONTROL
                unclipped_depth: false,
                // Requires Features::CONSERVATIVE_RASTERIZATION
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
            pipeline,
            texture,
            _sampler,
            _view,
            bind_group_layout,
            bind_group,
            last_texture_version: AtomicU64::new(0),
        }
    }

    /// Uploads the SDF atlas when Huozi has grown it since the last upload.
    pub fn ensure_atlas(&self, queue: &Queue, huozi: &Huozi) {
        let image_version = huozi.image_version();
        if self.last_texture_version.load(Ordering::Relaxed) == image_version {
            return;
        }
        self.last_texture_version
            .store(image_version, Ordering::Relaxed);
        let sdf_bitmap = huozi.texture_pixels();
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                aspect: wgpu::TextureAspect::All,
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
            },
            sdf_bitmap.pixels(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * sdf_bitmap.width()),
                rows_per_image: Some(sdf_bitmap.height()),
            },
            wgpu::Extent3d {
                width: sdf_bitmap.width(),
                height: sdf_bitmap.height(),
                depth_or_array_layers: 1,
            },
        );
    }

    /// Syncs the SDF atlas texture if Huozi has grown it since the last upload.
    pub fn sync_atlas(&self, queue: &Queue) {
        let guard = text_runtime().lock();
        if let Some(huozi) = guard.as_ref() {
            self.ensure_atlas(queue, huozi);
        }
    }
}

pub struct TextRenderer {
    gpu: Arc<TextGpu>,
}

impl TextRenderer {
    pub fn new(gpu: Arc<TextGpu>) -> Self {
        Self { gpu }
    }

    pub fn init_huozi_from_data(&self, font_data: Vec<u8>) {
        text_runtime().init_huozi_from_data(font_data);
    }

    pub fn init_huozi_from_env(&self) {
        text_runtime().init_huozi_from_env();
    }

    fn update_vertices(
        &self,
        device: &Device,
        _: &Queue,
        render_queue: &RenderCommandSender,
        node: &mut Text,
        last_index: usize,
        fade_from_index: Option<usize>,
        fade_progress: f32,
    ) {
        let glyphs = &node.glyph_vertices[..last_index];

        // transform to global
        let transform = node.base().global_transform();
        let tint = node.base().tint();
        let opacity = node.base().global_opacity();

        let mut vertices: Vec<Vertex> = Vec::with_capacity(glyphs.len() * 4 * 3);
        let mut indices: Vec<u16> = Vec::with_capacity(glyphs.len() * 6);

        // Submit layer by layer so that backgrounds stay below text and decorations
        // stay above it; each layer keeps the per-element (typewriter) order.
        for layer in DRAW_LAYERS {
            for (element_index, element) in glyphs.iter().enumerate() {
                let fade = fade_from_index
                    .is_some_and(|index| element_index >= index)
                    .then_some(fade_progress);
                push_layer(&mut vertices, &mut indices, element, layer, fade);
            }
        }

        for vertex in &mut vertices {
            // FIXME: convertion between Vec2 and [f32; 2] may cause additional cost
            // y axis is inverted, so we need to invert it back, apply transform and invert it again
            let p = transform.transform_point3a(vec3a(vertex.position[0], vertex.position[1], 1.0));

            vertex.position[0] = p.x;
            vertex.position[1] = p.y;

            // calculate color with tint and pre-multiplied alpha
            let tint_a = tint.a * opacity;
            let color_r = vertex.color[0] * tint.r * tint_a;
            let color_g = vertex.color[1] * tint.g * tint_a;
            let color_b = vertex.color[2] * tint.b * tint_a;
            let color_a = vertex.color[3] * tint_a;

            vertex.color = [color_r, color_g, color_b, color_a];
        }

        // drop the old buffer if the size is not enough
        if let Some(vertex_buffer) = &node.vertex_buffer {
            if vertex_buffer.size()
                < (vertices.len() * std::mem::size_of::<Vertex>()) as wgpu::BufferAddress
            {
                node.vertex_buffer = None;
            }
        }

        if node.vertex_buffer.is_none() {
            let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Text Vertex Buffer"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            });
            let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Index Buffer"),
                contents: bytemuck::cast_slice(&indices),
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            });

            node.vertex_buffer = Some(vertex_buffer);
            node.index_buffer = Some(index_buffer);
            node.num_indices = indices.len() as u32;
        } else {
            node.num_indices = indices.len() as u32;

            if vertices.is_empty() || indices.is_empty() {
                return;
            }

            let buf_vertices = bytemuck::cast_slice(&vertices);
            let buf_indices = bytemuck::cast_slice(&indices);

            render_queue
                .send(RenderCommand::WriteBuffer {
                    buffer: node.vertex_buffer.as_ref().unwrap().clone(),
                    offset: 0,
                    data: buf_vertices.to_vec(),
                    use_staging_belt: true,
                })
                .unwrap();

            render_queue
                .send(RenderCommand::WriteBuffer {
                    buffer: node.index_buffer.as_ref().unwrap().clone(),
                    offset: 0,
                    data: buf_indices.to_vec(),
                    use_staging_belt: true,
                })
                .unwrap();
        }
    }

    fn update_cursor_position(&self, node: &mut Text, next_index: usize) {
        node.cursor_position = Some(get_cursor_position(node, next_index));
    }
}

impl Renderer for TextRenderer {
    fn name(&self) -> &'static str {
        "text"
    }

    fn render_pipeline(&self) -> &RenderPipeline {
        &self.gpu.pipeline
    }

    fn bind_group_layout(&self) -> &BindGroupLayout {
        &self.gpu.bind_group_layout
    }

    fn prepare(
        &mut self,
        node: &mut dyn Node,
        _: &Device,
        _queue: &Queue,
        _: &RendererUpdatePayload,
    ) {
        // update only when huozi is ready
        let mut huozi = text_runtime().lock();
        let Some(huozi) = huozi.as_mut() else {
            return;
        };

        let node = node.as_any_mut().downcast_mut::<Text>().unwrap();
        if !node.base_mut().take_prepare() {
            return;
        }

        let layout_result = if node.parse_markup {
            huozi.layout_parse_with::<'<', '>'>(
                &node.segments,
                &node.layout_style,
                &node.text_style,
                huozi::ColorSpace::SRGB,
                None,
            )
        } else {
            huozi.layout_plain(
                &node.segments,
                &node.layout_style,
                &node.text_style,
                huozi::ColorSpace::SRGB,
            )
        };

        match layout_result {
            Ok(layout) => {
                node.total_width = layout.width;
                node.total_height = layout.height;
                node.truncated = layout.truncated;
                node.ellipses = layout.ellipses;
                node.glyph_vertices = layout.glyphs;
                node.glyph_ranges = layout.segment_glyph_spans;
                node.interactions = layout.interactions;
                node.base_mut()
                    .set_intrinsic_size(layout.width as f32, layout.height as f32);
                node.base_mut().mark_update_vertices();

                let end_cursor_position = get_cursor_position(node, node.glyph_vertices.len());
                let ellipses = node
                    .ellipses
                    .iter()
                    .map(|marker| TextEllipsisPlacement {
                        direction: match marker.direction {
                            EllipsisDirection::Inline => TextEllipsisDirection::Inline,
                            EllipsisDirection::Block => TextEllipsisDirection::Block,
                        },
                        row: marker.row,
                        rect: TextEllipsisRect {
                            left: marker.rect.left,
                            top: marker.rect.top,
                            right: marker.rect.right,
                            bottom: marker.rect.bottom,
                        },
                        offset: marker.offset,
                    })
                    .collect();
                node.send_event(TextEvent::Layout(TextLayoutEvent {
                    text: node.text.clone(),
                    width: layout.width,
                    height: layout.height,
                    end_cursor_position,
                    truncated: node.truncated,
                    ellipses,
                }));
            }
            Err(err_msg) => {
                error!("{}", err_msg);
            }
        }
    }

    fn needs_redraw(&self, node: &dyn Node, _now: f64) -> RedrawStatus {
        let node = node.as_any().downcast_ref::<Text>().unwrap();
        if node.base().needs_update_vertices() || node.print_start_time.is_some() {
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
        self.gpu.sync_atlas(queue);
        let node = node.as_any_mut().downcast_mut::<Text>().unwrap();
        let need_update_vertices = node.base_mut().pop_update_vertices();

        // update vertices no matter if it is needed when it is printing
        if let Some(mut print_start_time) = node.print_start_time {
            // Some(0.) means the print_start_time is not initialized
            if print_start_time == 0. {
                print_start_time = payload.timestamp;
                node.print_start_time = Some(payload.timestamp);
                node.send_event(TextEvent::Start);
            }

            let (index, fade_from_index, progress, total_progress) = match node.print_mode {
                TextPrintMode::Instant => {
                    node.print_start_time = None;
                    (node.glyph_vertices.len(), None, 1.0, 1.0)
                }
                TextPrintMode::Typewriter => {
                    // current progress (in glyphs), it may be larger than the length of the text
                    let mut progress = (payload.timestamp - print_start_time) * node.print_speed;
                    let index;
                    let mut total_progress;

                    loop {
                        let last_range = node
                            .glyph_ranges
                            .get(node.current_range_index)
                            .map(|v| v.glyph_range.clone())
                            .unwrap_or_else(|| 0..node.glyph_vertices.len());
                        let total = last_range.end - last_range.start;
                        total_progress = progress / total as f64;
                        // check if the text is fully printed
                        if progress >= total as f64 {
                            // move to next segment
                            node.current_range_index += 1;

                            // reset progress for next segment
                            if node.current_range_index < node.glyph_ranges.len() {
                                node.print_start_time = Some(payload.timestamp);
                                progress -= total as f64;
                                continue;
                            }

                            // all segments printed
                            progress = 1.;
                            total_progress = 1.;
                            index = node.glyph_vertices.len();
                            node.print_start_time = None;
                        } else {
                            // calculate the progress in the current glyph
                            index = last_range.start + progress.ceil() as usize;
                            progress %= 1.0;
                        }
                        break;
                    }

                    (
                        index,
                        Some(index.saturating_sub(1)),
                        progress,
                        total_progress,
                    )
                }
                TextPrintMode::Printer => {
                    // current progress (in rows), it may be larger than the max row count of the text
                    let mut progress = (payload.timestamp - print_start_time) * node.print_speed;
                    let index;
                    let fade_from_index;
                    let mut total_progress;

                    loop {
                        let glyph_start = node
                            .glyph_ranges
                            .get(node.current_range_index)
                            .map(|v| v.glyph_range.start)
                            .unwrap_or(0);

                        let row_start = node
                            .glyph_vertices
                            .get(glyph_start)
                            .map(element_row)
                            .unwrap_or(0);
                        // max row + 1
                        let row_end = node
                            .glyph_vertices
                            .last()
                            .map(|element| element_row(element) + 1)
                            .unwrap_or(0);
                        let total = row_end - row_start;

                        total_progress = progress / total as f64;

                        // check if the text is fully printed
                        if progress >= total as f64 {
                            // move to next segment
                            node.current_range_index += 1;

                            // reset progress for next segment
                            if node.current_range_index < node.glyph_ranges.len() {
                                node.print_start_time = Some(payload.timestamp);
                                progress -= total as f64;
                                continue;
                            }

                            progress = 1.;
                            total_progress = 1.;
                            index = node.glyph_vertices.len();
                            fade_from_index = None;
                            node.print_start_time = None;
                        } else {
                            // calculate the progress in the current row
                            index = node
                                .glyph_vertices
                                .iter()
                                .position(|element| {
                                    element_row(element) as f64 - row_start as f64 >= progress
                                })
                                .unwrap_or(node.glyph_vertices.len());
                            fade_from_index = node.glyph_vertices.iter().position(|element| {
                                (element_row(element) + 1 - row_start) as f64 >= progress
                            });
                            progress %= 1.0;
                        }

                        break;
                    }

                    (index, fade_from_index, progress, total_progress)
                }
            };

            node.send_event(TextEvent::Progress(total_progress));

            self.update_vertices(
                device,
                queue,
                render_queue,
                node,
                index,
                fade_from_index,
                progress as f32,
            );

            if progress >= 1.0 {
                node.send_event(TextEvent::Finish);
            }

            self.update_cursor_position(node, index);
        } else if need_update_vertices {
            // re-render all when vertices need update and not printing
            self.update_vertices(
                device,
                queue,
                render_queue,
                node,
                node.glyph_vertices.len(),
                None,
                1.0,
            );
            self.update_cursor_position(node, node.glyph_vertices.len());
        }
    }

    fn begin(&self) {}
    fn finish(&self) {}

    fn collect_commands(&self, node: &dyn Node, render_queue: &RenderCommandSender) {
        let node = node
            .as_any()
            .downcast_ref::<Text>()
            .expect("this node is not a text node");

        if node.vertex_buffer.is_some() && node.index_buffer.is_some() && node.num_indices > 0 {
            let vertex_buffer = node.vertex_buffer.as_ref().unwrap();
            let index_buffer = node.index_buffer.as_ref().unwrap();
            let num_indices = node.num_indices;

            render_queue
                .send(RenderCommand::Draw {
                    pipeline: self.gpu.pipeline.clone(),
                    bind_group: Some(self.gpu.bind_group.clone()),
                    extra_bind_groups: vec![],
                    vertex_buffer: Some(vertex_buffer.clone()),
                    index_buffer: Some(index_buffer.clone()),
                    instance_buffer: None,
                    count: num_indices,
                    instance_count: 1,
                    bounds: Some(*node.base().global_content_bounds()),
                })
                .unwrap();
        }
    }
}

fn get_cursor_position(node: &Text, next_index: usize) -> (f32, f32) {
    // `next_index` is the exclusive end of the visible element range. Only text
    // elements carry a caret, so walk backwards to the last visible text element.
    let visible = &node.glyph_vertices[..next_index.min(node.glyph_vertices.len())];
    visible
        .iter()
        .rev()
        .find_map(|element| match element {
            UnitVertices::Text(TextVertices {
                x,
                y,
                width,
                role: TextRole::Body,
                ..
            }) => Some(((x + width) as f32, *y as f32)),
            _ => None,
        })
        .unwrap_or((0., 0.))
}

/// The visual row of a drawable element; used by printer-mode progress tracking.
fn element_row(element: &UnitVertices) -> u32 {
    match element {
        UnitVertices::Text(text) => text.row,
        UnitVertices::Background(background) => background.row,
        UnitVertices::Line(line) => line.row,
        UnitVertices::Decoration(decoration) => decoration.row,
        UnitVertices::InlineObject(object) => object.row,
    }
}

/// Draw layers of a text node, in submission order.
///
/// The order decides how translucent overlaps, strokes and shadows compose:
/// backgrounds are below the text, decorations above it; text and shapes both
/// draw from shadow to stroke to fill.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DrawLayer {
    BackgroundShadow,
    BackgroundStroke,
    BackgroundFill,
    TextShadow,
    TextStroke,
    TextFill,
    Decoration,
}

pub(crate) const DRAW_LAYERS: [DrawLayer; 7] = [
    DrawLayer::BackgroundShadow,
    DrawLayer::BackgroundStroke,
    DrawLayer::BackgroundFill,
    DrawLayer::TextShadow,
    DrawLayer::TextStroke,
    DrawLayer::TextFill,
    DrawLayer::Decoration,
];

/// Appends one element's vertices for a given layer; elements without that layer
/// contribute nothing.
pub(crate) fn push_layer(
    vertices: &mut Vec<Vertex>,
    indices: &mut Vec<u16>,
    element: &UnitVertices,
    layer: DrawLayer,
    fade: Option<f32>,
) {
    match (element, layer) {
        (UnitVertices::Background(background), DrawLayer::BackgroundShadow) => {
            push_quads(vertices, indices, &background.vertices.shadow, fade);
        }
        (UnitVertices::Background(background), DrawLayer::BackgroundStroke) => {
            push_quads(vertices, indices, &background.vertices.stroke, fade);
        }
        (UnitVertices::Background(background), DrawLayer::BackgroundFill) => {
            push_quads(vertices, indices, &background.vertices.fill, fade);
        }
        (UnitVertices::Text(text), DrawLayer::TextShadow) => {
            if let Some(shadow) = &text.shadow {
                push_quads(vertices, indices, shadow, fade);
            }
        }
        (UnitVertices::Text(text), DrawLayer::TextStroke) => {
            if let Some(stroke) = &text.stroke {
                push_quads(vertices, indices, stroke, fade);
            }
        }
        (UnitVertices::Text(text), DrawLayer::TextFill) => {
            push_quads(vertices, indices, &text.fill, fade);
        }
        // Lines and decorations share one layer; each element draws its own
        // shadow, stroke and fill in sequence.
        (UnitVertices::Line(line), DrawLayer::Decoration) => {
            push_quads(vertices, indices, &line.vertices.shadow, fade);
            push_quads(vertices, indices, &line.vertices.stroke, fade);
            push_quads(vertices, indices, &line.vertices.fill, fade);
        }
        (UnitVertices::Decoration(decoration), DrawLayer::Decoration) => {
            push_quads(vertices, indices, &decoration.vertices.shadow, fade);
            push_quads(vertices, indices, &decoration.vertices.stroke, fade);
            push_quads(vertices, indices, &decoration.vertices.fill, fade);
        }
        // Inline objects are drawn by the caller from its own resources; huozi
        // only reports their layout rect, so there is nothing to upload here.
        _ => {}
    }
}

/// Appends a run of quads; every 4 consecutive vertices form one, expanded
/// counter-clockwise as `[0, 1, 2, 0, 2, 3]`.
pub(crate) fn push_quads(
    vertices: &mut Vec<Vertex>,
    indices: &mut Vec<u16>,
    quads: &[Vertex],
    fade: Option<f32>,
) {
    let base = vertices.len() as u16;
    vertices.extend_from_slice(quads);
    if let Some(progress) = fade {
        for vertex in &mut vertices[base as usize..] {
            vertex.color[3] *= progress;
        }
    }
    for quad in 0..(quads.len() / 4) as u16 {
        let offset = base + quad * 4;
        indices.extend([
            offset,
            offset + 1,
            offset + 2,
            offset,
            offset + 2,
            offset + 3,
        ]);
    }
}

/// Builds a transformed, tinted vertex mesh from Huozi glyph output.
///
/// The offset is applied in node-local space before the node transform, so
/// callers can place content inside padding and apply scroll offsets.
pub(crate) fn build_text_mesh(
    glyphs: &[UnitVertices],
    offset: (f32, f32),
    transform: &Transform,
    tint: &csscolorparser::Color,
    opacity: f32,
) -> (Vec<Vertex>, Vec<u16>) {
    let mut vertices: Vec<Vertex> = Vec::with_capacity(glyphs.len() * 4 * 3);
    let mut indices: Vec<u16> = Vec::with_capacity(glyphs.len() * 6);
    for layer in DRAW_LAYERS {
        for element in glyphs {
            push_layer(&mut vertices, &mut indices, element, layer, None);
        }
    }
    for vertex in &mut vertices {
        let x = vertex.position[0] + offset.0;
        let y = vertex.position[1] + offset.1;
        let p = transform.transform_point3a(vec3a(x, y, 1.0));
        vertex.position[0] = p.x;
        vertex.position[1] = p.y;
        let tint_a = tint.a * opacity;
        vertex.color = [
            vertex.color[0] * tint.r * tint_a,
            vertex.color[1] * tint.g * tint_a,
            vertex.color[2] * tint.b * tint_a,
            vertex.color[3] * tint_a,
        ];
    }
    (vertices, indices)
}
