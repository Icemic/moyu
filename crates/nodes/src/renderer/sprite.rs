use std::sync::{Arc, Weak};
use weak_table::WeakKeyHashMap;
use wgpu::{util::DeviceExt, *};

use moyu_core::base::{MVPMatrix, VertexDesc};
use moyu_core::core::render_command::{
    InstanceData as CmdInstanceData, InstancedDrawCommand, RenderCommand, next_batch_resource_id,
};
use moyu_core::traits::{Node, NodeBaseTrait, RendererUpdatePayload};
use moyu_core::traits::{RedrawStatus, RenderCommandSender, Renderer};
use moyu_resource::types::{Asset, AssetId, AssetKind, Texture, TextureStatus};

use crate::nodes::{NineSliceMode, Sprite, SpriteFit, SpriteMode};

pub const RECTANGLE_INDICES: &[u16] = &[0, 1, 2, 0, 2, 3];

/// Instance layout of the plain pipeline, shared by every sprite that does not
/// tile: normal draws plus nineslice `stretch` and `blank`.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SpriteInstance {
    pub transform_0: [f32; 4],
    pub transform_1: [f32; 4],
    pub transform_2: [f32; 4],
    pub transform_3: [f32; 4],
    pub local_bounds: [f32; 4],
    pub uv_bounds: [f32; 4],
    pub tint: [f32; 4],
    /// Per-corner rounded-corner clip radii `[top_left, top_right, bottom_right, bottom_left]`
    /// in local logical pixels; all zeros disables SDF corner clipping.
    pub border_radii: [f32; 4],
}

/// Instance layout of the tiling pipeline; only `repeat` and `mirror` nodes use it.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SpriteTilingInstance {
    pub transform_0: [f32; 4],
    pub transform_1: [f32; 4],
    pub transform_2: [f32; 4],
    pub transform_3: [f32; 4],
    pub local_bounds: [f32; 4],
    pub uv_bounds: [f32; 4],
    pub tint: [f32; 4],
    /// (repeat_x, repeat_y, mirror, unused): how the slice pattern tiles inside
    /// `local_bounds`; `1` on an axis draws the pattern once.
    pub uv_params: [f32; 4],
}

impl SpriteInstance {
    /// Add the tiling parameters, producing the instance the tiling pipeline reads.
    fn with_tiling(self, tile: [f32; 2], mirror: bool) -> SpriteTilingInstance {
        SpriteTilingInstance {
            transform_0: self.transform_0,
            transform_1: self.transform_1,
            transform_2: self.transform_2,
            transform_3: self.transform_3,
            local_bounds: self.local_bounds,
            uv_bounds: self.uv_bounds,
            tint: self.tint,
            uv_params: [tile[0], tile[1], if mirror { 1.0 } else { 0.0 }, 0.0],
        }
    }
}

impl VertexDesc for SpriteInstance {
    fn attribs() -> &'static [wgpu::VertexAttribute] {
        static ATTRIBS: [wgpu::VertexAttribute; 8] = wgpu::vertex_attr_array![
            2 => Float32x4, // transform_0
            3 => Float32x4, // transform_1
            4 => Float32x4, // transform_2
            5 => Float32x4, // transform_3
            6 => Float32x4, // local_bounds
            7 => Float32x4, // uv_bounds
            8 => Float32x4, // tint
            9 => Float32x4  // clip_params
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

impl VertexDesc for SpriteTilingInstance {
    fn attribs() -> &'static [wgpu::VertexAttribute] {
        static ATTRIBS: [wgpu::VertexAttribute; 8] = wgpu::vertex_attr_array![
            2 => Float32x4, // transform_0
            3 => Float32x4, // transform_1
            4 => Float32x4, // transform_2
            5 => Float32x4, // transform_3
            6 => Float32x4, // local_bounds
            7 => Float32x4, // uv_bounds
            8 => Float32x4, // tint
            9 => Float32x4  // uv_params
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

/// Instances for one draw, in the layout of the pipeline that consumes them.
enum InstanceData {
    Plain(Vec<SpriteInstance>),
    Tiling(Vec<SpriteTilingInstance>),
}

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SpriteVertex {
    pub position: [f32; 2],
}

impl VertexDesc for SpriteVertex {
    fn attribs() -> &'static [wgpu::VertexAttribute] {
        static ATTRIBS: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![
            0 => Float32x2,
        ];
        &ATTRIBS
    }
}

fn calculate_sprite_instance(
    node: &dyn Node,
    tex_width: f32,
    tex_height: f32,
    origin: &[f32; 2],
    area: &[f32; 4],
    scale: &[f32; 2],
) -> SpriteInstance {
    let [x0, y0, x1, y1] = *area;
    let [x_scale, y_scale] = *scale;

    // scale size to fit area
    let width = tex_width * (x1 - x0);
    let height = tex_height * (y1 - y0);

    let w0 = origin[0] * tex_width;
    let w1 = w0 + width * x_scale;
    let h0 = origin[1] * tex_height;
    let h1 = h0 + height * y_scale;

    let local_bounds = [w0, h0, w1, h1];
    let uv_bounds = [x0, y0, x1, y1];
    build_sprite_instance(node, local_bounds, uv_bounds, [0.0; 4])
}

fn build_sprite_instance(
    node: &dyn Node,
    local_bounds: [f32; 4],
    uv_bounds: [f32; 4],
    border_radii: [f32; 4],
) -> SpriteInstance {
    let global_transform = node.base().global_transform();
    let tint = node.base().tint();
    let opacity = node.base().global_opacity();
    let tint_vec = [
        tint.r as f32,
        tint.g as f32,
        tint.b as f32,
        tint.a as f32 * opacity,
    ];

    SpriteInstance {
        transform_0: [
            global_transform.x_axis.x,
            global_transform.x_axis.y,
            global_transform.x_axis.z,
            0.0,
        ],
        transform_1: [
            global_transform.y_axis.x,
            global_transform.y_axis.y,
            global_transform.y_axis.z,
            0.0,
        ],
        transform_2: [
            global_transform.z_axis.x,
            global_transform.z_axis.y,
            global_transform.z_axis.z,
            0.0,
        ],
        transform_3: [
            global_transform.w_axis.x,
            global_transform.w_axis.y,
            global_transform.w_axis.z,
            1.0,
        ],
        local_bounds,
        uv_bounds,
        tint: tint_vec,
        border_radii,
    }
}

fn calculate_fitted_sprite_instance(
    node: &dyn Node,
    tex_width: f32,
    tex_height: f32,
    area: &[f32; 4],
    target_w: f32,
    target_h: f32,
    fit: SpriteFit,
    border_radii: [f32; 4],
) -> SpriteInstance {
    let [ax0, ay0, ax1, ay1] = *area;
    let src_w = (tex_width * (ax1 - ax0)).max(1.0);
    let src_h = (tex_height * (ay1 - ay0)).max(1.0);
    let dst_w = target_w.max(1.0);
    let dst_h = target_h.max(1.0);

    let (local_bounds, uv_bounds) = match fit {
        SpriteFit::Fill => ([0.0, 0.0, dst_w, dst_h], [ax0, ay0, ax1, ay1]),
        SpriteFit::Cover => {
            let src_aspect = src_w / src_h;
            let dst_aspect = dst_w / dst_h;
            if src_aspect > dst_aspect {
                let keep = (dst_aspect / src_aspect).clamp(0.0, 1.0);
                let span = ax1 - ax0;
                let inset = span * (1.0 - keep) * 0.5;
                (
                    [0.0, 0.0, dst_w, dst_h],
                    [ax0 + inset, ay0, ax1 - inset, ay1],
                )
            } else {
                let keep = (src_aspect / dst_aspect).clamp(0.0, 1.0);
                let span = ay1 - ay0;
                let inset = span * (1.0 - keep) * 0.5;
                (
                    [0.0, 0.0, dst_w, dst_h],
                    [ax0, ay0 + inset, ax1, ay1 - inset],
                )
            }
        }
        SpriteFit::Contain => {
            let scale = (dst_w / src_w).min(dst_h / src_h);
            let draw_w = src_w * scale;
            let draw_h = src_h * scale;
            let ox = (dst_w - draw_w) * 0.5;
            let oy = (dst_h - draw_h) * 0.5;
            ([ox, oy, ox + draw_w, oy + draw_h], [ax0, ay0, ax1, ay1])
        }
    };

    build_sprite_instance(node, local_bounds, uv_bounds, border_radii)
}

pub struct SpriteRenderer {
    pipeline_id: u64,
    pipeline: RenderPipeline,
    tile_pipeline_id: u64,
    tile_pipeline: RenderPipeline,
    bind_group_layout: BindGroupLayout,
    sampler: Sampler,
    quad_buffer: Buffer,
    index_buffer: Buffer,
    bind_group_map: WeakKeyHashMap<Weak<AssetId>, (u64, BindGroup)>,
    last_sweep: u64,
}

impl SpriteRenderer {
    pub fn new(device: &Device, format: TextureFormat, sample_count: u32) -> Self {
        let bind_group_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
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
                    ty: BindingType::Sampler(
                        // SamplerBindingType::Comparison is only for TextureSampleType::Depth
                        // SamplerBindingType::Filtering if the sample_type of the texture is:
                        //     TextureSampleType::Float { filterable: true }
                        // Otherwise you'll get an error.
                        SamplerBindingType::Filtering,
                    ),
                    count: None,
                },
            ],
            label: Some("texture_bind_group_layout"),
        });

        // shader
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Sprite Shader"),
            source: ShaderSource::Wgsl(include_str!("./shaders/sprite.wgsl").into()),
        });

        let render_pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("Sprite Pipeline Layout"),
            bind_group_layouts: &[
                Some(&MVPMatrix::bind_group_layout(device)),
                Some(&bind_group_layout),
            ],
            immediate_size: 0,
        });

        // Both pipelines share the module, layout and render state; the entry points
        // and the instance layout differ. The plain pipeline keeps the fragment inputs
        // minimal and omits the tiling parameters; the tiling pipeline is used solely
        // by repeat and mirror.
        let create_pipeline = |label: &str,
                               vertex_entry: &str,
                               fragment_entry: &str,
                               instance_layout: VertexBufferLayout| {
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&render_pipeline_layout),
                vertex: VertexState {
                    module: &shader,
                    entry_point: Some(vertex_entry),
                    buffers: &[Some(SpriteVertex::desc()), Some(instance_layout)],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(FragmentState {
                    module: &shader,
                    entry_point: Some(fragment_entry),
                    targets: &[Some(ColorTargetState {
                        format,
                        blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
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
            })
        };

        let pipeline = create_pipeline(
            "Sprite Render Pipeline",
            "vs_main",
            "fs_main",
            SpriteInstance::desc(),
        );
        let tile_pipeline = create_pipeline(
            "Sprite Tile Render Pipeline",
            "vs_tile",
            "fs_tile",
            SpriteTilingInstance::desc(),
        );

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });

        let quad_vertices = [
            SpriteVertex {
                position: [0.0, 0.0],
            },
            SpriteVertex {
                position: [0.0, 1.0],
            },
            SpriteVertex {
                position: [1.0, 1.0],
            },
            SpriteVertex {
                position: [1.0, 0.0],
            },
        ];
        let quad_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Sprite Quad Buffer"),
            contents: bytemuck::cast_slice(&quad_vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });

        // index buffers for each sprite are always the same.
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Sprite Renderer Index Buffer"),
            contents: bytemuck::cast_slice(RECTANGLE_INDICES),
            usage: wgpu::BufferUsages::INDEX,
        });

        Self {
            pipeline_id: next_batch_resource_id(),
            pipeline,
            tile_pipeline_id: next_batch_resource_id(),
            tile_pipeline,
            bind_group_layout,
            sampler,
            quad_buffer,
            index_buffer,
            bind_group_map: Default::default(),
            last_sweep: 0,
        }
    }
}

impl SpriteRenderer {
    fn get_bind_group(&mut self, device: &Device, texture: &Arc<Texture>) -> BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        texture.view.load().as_ref().unwrap(),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
            label: Some("bind_group"),
        })
    }
}

impl Renderer for SpriteRenderer {
    fn name(&self) -> &'static str {
        "sprite"
    }

    fn render_pipeline(&self) -> &RenderPipeline {
        &self.pipeline
    }

    fn bind_group_layout(&self) -> &BindGroupLayout {
        &self.bind_group_layout
    }

    fn prepare(
        &mut self,
        node: &mut dyn Node,
        _: &Device,
        _: &Queue,
        payload: &RendererUpdatePayload,
    ) {
        let node = node.as_any_mut().downcast_mut::<Sprite>().unwrap();

        if let Some(next_src) = node.next_src.take() {
            let texture_id = payload
                .resource_manager
                .load_asset(AssetKind::Texture, &next_src);
            node.next_texture_id.store(Some(texture_id));
        }

        // check if there's a pending texture change
        if let Some(next_texture_id) = node.next_texture_id.load().as_ref() {
            let texture = next_texture_id.asset_unchecked();
            let Asset::Texture(texture) = texture.as_ref() else {
                unreachable!("asset kind is not texture");
            };

            if TextureStatus::Ready == texture.status() {
                node.texture_id.store(node.next_texture_id.swap(None));
                node.update_intrinsic_size();
                node.base_mut().mark_update_vertices();
            }
        }

        if let Some(texture_id) = node.texture_id.load().as_ref() {
            let texture = texture_id.asset_unchecked();
            let Asset::Texture(texture) = texture.as_ref() else {
                unreachable!("asset kind is not texture");
            };

            if TextureStatus::Ready != texture.status() {
                return;
            }

            let size = match node.mode {
                SpriteMode::Normal => {
                    if node.target_width > 0 && node.target_height > 0 {
                        (node.target_width as f32, node.target_height as f32)
                    } else {
                        let [x1, y1, x2, y2] = node.area;
                        let (width, height) = texture.size();
                        let ratio = texture.pixel_ratio();
                        (
                            width as f32 / ratio * (x2 - x1),
                            height as f32 / ratio * (y2 - y1),
                        )
                    }
                }
                SpriteMode::Nineslice => (node.target_width as f32, node.target_height as f32),
            };
            node.base_mut().set_intrinsic_size(size.0, size.1);
        }
    }

    fn needs_redraw(&self, node: &dyn Node, _now: f64) -> RedrawStatus {
        let sprite = node.as_any().downcast_ref::<Sprite>().unwrap();
        if node.base().needs_update_vertices() && sprite.texture_id.load().is_some() {
            RedrawStatus::Dirty
        } else {
            RedrawStatus::Clean
        }
    }

    fn update(
        &mut self,
        node: &mut dyn Node,
        device: &Device,
        _: &Queue,
        _render_queue: &RenderCommandSender,
        payload: &RendererUpdatePayload,
    ) {
        // (image_logical_size * image_scale_factor) / (screen_logical_size * screen_scale_factor) * coordinate_factor
        // TODO: use scale_factor as image_scale_factor means force stretch, to be fixed

        let node = node.as_any_mut().downcast_mut::<Sprite>().unwrap();

        if let Some(texture_id) = node.texture_id.load().as_ref() {
            let texture = texture_id.asset_unchecked();
            let Asset::Texture(texture) = texture.as_ref() else {
                unreachable!("asset kind is not texture");
            };

            if TextureStatus::Ready != texture.status() {
                return;
            }

            let (tex_width, tex_height) = texture.size();
            // Texture pixels are converted to stage units, which does not depend
            // on which multi-resolution variant was loaded.
            let ratio = texture.pixel_ratio();
            let (tex_width, tex_height) = (tex_width as f32 / ratio, tex_height as f32 / ratio);

            if node.base_mut().pop_update_vertices() {
                let instances = match node.mode {
                    SpriteMode::Normal => {
                        let radii = node.border_radius.to_corners();
                        let inst = if node.target_width > 0 && node.target_height > 0 {
                            calculate_fitted_sprite_instance(
                                node,
                                tex_width,
                                tex_height,
                                &node.area,
                                node.target_width as f32,
                                node.target_height as f32,
                                node.fit,
                                radii,
                            )
                        } else {
                            let [x0, y0, x1, y1] = node.area;
                            let w = tex_width * (x1 - x0);
                            let h = tex_height * (y1 - y0);
                            build_sprite_instance(node, [0.0, 0.0, w, h], node.area, radii)
                        };
                        InstanceData::Plain(vec![inst])
                    }
                    SpriteMode::Nineslice => {
                        //
                        // (0,0)                            texture width
                        //     +-----------------------------------------------------------------------------+
                        //     |    (ax0,ay0)           |       area width                |                  |
                        //     |         +--------------+---------------------------------+------+           |
                        //     |         |      (1)     | top         (2)                 |  (3) |           |
                        //     |     ----+--------------|---------------------------------|------+---        |
                        //     |         |     left     |                                 |      |           |
                        //     |         |     (4)      |              (5)                |  (6) |  area     | texture height
                        //     |         |              |                                 |      | height    |
                        //     |         |              |                                 | right|           |
                        //     |     ----+--------------|---------------------------------+------+---        |
                        //     |         |      (7)     |              (8)         bottom |  (9) |           |
                        //     |         +--------------+---------------------------------+------+           |
                        //     |                        |                                 |   (ax1,ay1)      |
                        //     +-------------------------------------------------- --------------------------+
                        //                                                                                     (1,1)

                        let [ax0, ay0, ax1, ay1] = node.area;
                        let [bleft, btop, bright, bbottom] = node.bounds;

                        let bcenter_h = 1. - bleft - bright;
                        let bcenter_v = 1. - btop - bbottom;

                        // bounds relative to texture coordinates
                        let left = bleft * (ax1 - ax0);
                        let top = btop * (ay1 - ay0);
                        let right = bright * (ax1 - ax0);
                        let bottom = bbottom * (ay1 - ay0);
                        let center_h = (1. - bleft - bright) * (ax1 - ax0);
                        let center_v = (1. - btop - bbottom) * (ay1 - ay0);

                        // get the minimum width and height of the nine slice area (which means both edge and center are shrinked to 0)
                        let min_center_width = tex_width * center_h;
                        let min_center_height = tex_height * center_v;

                        let target_center_width =
                            (node.target_width as f32 - tex_width * (left + right)).max(0.);
                        let target_center_height =
                            (node.target_height as f32 - tex_height * (top + bottom)).max(0.);

                        // The center collapses when the edges already cover the whole
                        // area, so guard the division instead of producing NaN geometry.
                        let center_h_scale = if min_center_width > 0.0 {
                            target_center_width / min_center_width
                        } else {
                            0.0
                        };
                        let center_v_scale = if min_center_height > 0.0 {
                            target_center_height / min_center_height
                        } else {
                            0.0
                        };

                        // meshes to store vertices of 9 slices, the center slice last so
                        // that blank can draw the first 8 and skip it
                        let mut meshes = vec![];

                        // left top
                        meshes.push(calculate_sprite_instance(
                            node,
                            tex_width,
                            tex_height,
                            &[0., 0.],
                            &[ax0, ay0, (ax0 + left), (ay0 + top)],
                            &[1., 1.],
                        ));

                        // left center
                        meshes.push(calculate_sprite_instance(
                            node,
                            tex_width,
                            tex_height,
                            &[0., btop],
                            &[ax0, (ay0 + top), (ax0 + left), (ay1 - bottom)],
                            &[1., center_v_scale],
                        ));

                        // left bottom
                        meshes.push(calculate_sprite_instance(
                            node,
                            tex_width,
                            tex_height,
                            &[0., btop + bcenter_v * center_v_scale],
                            &[ax0, (ay1 - bottom), (ax0 + left), ay1],
                            &[1., 1.],
                        ));

                        // center top
                        meshes.push(calculate_sprite_instance(
                            node,
                            tex_width,
                            tex_height,
                            &[bleft, 0.],
                            &[(ax0 + left), ay0, (ax1 - right), (ay0 + top)],
                            &[center_h_scale, 1.],
                        ));

                        // center bottom
                        meshes.push(calculate_sprite_instance(
                            node,
                            tex_width,
                            tex_height,
                            &[bleft, btop + bcenter_v * center_v_scale],
                            &[(ax0 + left), (ay1 - bottom), (ax1 - right), ay1],
                            &[center_h_scale, 1.],
                        ));

                        // right top
                        meshes.push(calculate_sprite_instance(
                            node,
                            tex_width,
                            tex_height,
                            &[bleft + bcenter_h * center_h_scale, 0.],
                            &[(ax1 - right), ay0, ax1, (ay0 + top)],
                            &[1., 1.],
                        ));

                        // right center
                        meshes.push(calculate_sprite_instance(
                            node,
                            tex_width,
                            tex_height,
                            &[bleft + bcenter_h * center_h_scale, btop],
                            &[(ax1 - right), (ay0 + top), ax1, (ay1 - bottom)],
                            &[1., center_v_scale],
                        ));

                        // right bottom
                        meshes.push(calculate_sprite_instance(
                            node,
                            tex_width,
                            tex_height,
                            &[
                                bleft + bcenter_h * center_h_scale,
                                btop + bcenter_v * center_v_scale,
                            ],
                            &[(ax1 - right), (ay1 - bottom), ax1, ay1],
                            &[1., 1.],
                        ));

                        // center center, drawn last so blank can skip it
                        meshes.push(calculate_sprite_instance(
                            node,
                            tex_width,
                            tex_height,
                            &[bleft, btop],
                            &[(ax0 + left), (ay0 + top), (ax1 - right), (ay1 - bottom)],
                            &[center_h_scale, center_v_scale],
                        ));

                        if matches!(
                            node.nine_slice_mode,
                            NineSliceMode::Repeat | NineSliceMode::Mirror
                        ) {
                            // One tile factor per slice, in push order: corners stay at
                            // their natural size, edges stretch on one axis only and the
                            // center on both.
                            let factors = [
                                [1., 1.],
                                [1., center_v_scale],
                                [1., 1.],
                                [center_h_scale, 1.],
                                [center_h_scale, 1.],
                                [1., 1.],
                                [1., center_v_scale],
                                [1., 1.],
                                [center_h_scale, center_v_scale],
                            ];
                            let mirror = node.nine_slice_mode == NineSliceMode::Mirror;
                            InstanceData::Tiling(
                                meshes
                                    .into_iter()
                                    .zip(factors)
                                    .map(|(instance, tile)| instance.with_tiling(tile, mirror))
                                    .collect(),
                            )
                        } else {
                            InstanceData::Plain(meshes)
                        }
                    }
                };

                let (stride, count, bytes): (u32, u32, &[u8]) = match &instances {
                    InstanceData::Plain(items) => {
                        let stride = std::mem::size_of::<SpriteInstance>();
                        let count = match node.mode {
                            SpriteMode::Normal => items.len(),
                            // The center slice is last, so blank draws the first 8 and skips it.
                            SpriteMode::Nineslice => {
                                if node.nine_slice_mode == NineSliceMode::Blank {
                                    items.len().min(8)
                                } else {
                                    items.len()
                                }
                            }
                        };
                        (
                            stride as u32,
                            count as u32,
                            bytemuck::cast_slice(&items[..count]),
                        )
                    }
                    InstanceData::Tiling(items) => (
                        std::mem::size_of::<SpriteTilingInstance>() as u32,
                        items.len() as u32,
                        bytemuck::cast_slice(items),
                    ),
                };

                node.cached_instances = Some(CmdInstanceData::from_slice(bytes));
                node.cached_instance_stride = stride;
                node.cached_instance_count = count;
            }

            // create bind group if not exist
            if !self.bind_group_map.contains_key(texture_id) {
                let bind_group = self.get_bind_group(device, &texture);
                self.bind_group_map
                    .insert(texture_id.clone(), (next_batch_resource_id(), bind_group));
            }
        }

        let batch_timestamp = payload.timestamp as u64 / 10;
        if batch_timestamp > self.last_sweep {
            log::debug!("sweep bind_group_map");
            self.last_sweep = batch_timestamp;
            self.bind_group_map.remove_expired();
        }
    }

    fn begin(&self) {}
    fn finish(&self) {}

    fn collect_commands(&self, node: &dyn Node, render_queue: &RenderCommandSender) {
        let sprite = node.as_any().downcast_ref::<Sprite>().unwrap();
        let Some(texture_id) = sprite.texture_id.load().as_ref().cloned() else {
            return;
        };
        let Some((bind_group_id, bind_group)) = self.bind_group_map.get(&texture_id) else {
            return;
        };
        let Some(instances) = sprite.cached_instances.as_ref() else {
            return;
        };
        if sprite.cached_instance_count == 0 {
            return;
        }

        // Only repeat and mirror need the tiling entry points and the wider
        // instance layout they consume; every other draw stays on the plain
        // pipeline.
        let (pipeline_id, pipeline) = match sprite.mode {
            SpriteMode::Normal => (self.pipeline_id, &self.pipeline),
            SpriteMode::Nineslice => match sprite.nine_slice_mode {
                NineSliceMode::Repeat | NineSliceMode::Mirror => {
                    (self.tile_pipeline_id, &self.tile_pipeline)
                }
                NineSliceMode::Stretch | NineSliceMode::Blank => (self.pipeline_id, &self.pipeline),
            },
        };

        render_queue
            .send(RenderCommand::DrawInstanced(InstancedDrawCommand {
                pipeline_id,
                pipeline: pipeline.clone(),
                bind_group_id: *bind_group_id,
                bind_group: Some(bind_group.clone()),
                vertex_buffer: self.quad_buffer.clone(),
                index_buffer: self.index_buffer.clone(),
                index_count: 6,
                bounds: Some(*node.base().global_content_bounds()),
                instances: instances.clone(),
                instance_stride: sprite.cached_instance_stride,
                instance_count: sprite.cached_instance_count,
            }))
            .unwrap();
    }
}
