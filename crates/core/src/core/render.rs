use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use anyhow::Result;
use log::error;
use moyu_pal::config::get_engine_config;
use moyu_pal::platform::show_fatal_error_and_exit;
use moyu_pal::sync::Mutex;
use moyu_pal::time::Instant;
use moyu_resource::ResourceManager;
use wgpu::util::{DeviceExt, StagingBelt};
use wgpu::{COPY_BYTES_PER_ROW_ALIGNMENT, Device, Instance, Queue};

use crate::base::*;
use crate::core::batcher::{
    BatchBucket, BatchStats, DrawBatcher, InstanceBufferArena, StandaloneDraw,
};
use crate::core::perf::PerfMonitor;
use crate::core::render_command::RenderCommand;
use crate::core::render_output::FrameOutput;
use crate::core::render_state::RenderState;
use crate::core::{NodeMap, WindowSystem};
use crate::surface::create_render_context;
use crate::traits::*;
use crate::utils::coordinates::{
    calculate_surface_physical_coordinates,
    calculate_surface_physical_coordinates_by_scale_and_translate,
};
use crate::utils::walk::{walk_nodes_enter_leave, walk_nodes_enter_leave_logical};

/// The graphics objects a caller provides when the device is not the engine's own.
///
/// A caller that composites the engine's frames takes them from a texture that must live
/// on its own device, so it builds the `wgpu` objects on top of that device (through
/// `wgpu-hal`) and passes them in.
pub struct ExternalGraphicsContext {
    pub instance: Instance,
    pub device: Device,
    pub queue: Queue,
}

/// Frames presented since the process started.
///
/// Graphics instances come and go with the surface, so the counter lives outside them:
/// a client waiting for a new frame must never see it go backwards.
static PRESENTED_FRAMES: AtomicU64 = AtomicU64::new(0);

pub struct Graphics {
    pub(crate) window_system: Arc<dyn WindowSystem>,
    pub(crate) instance: Instance,
    pub(crate) output: Box<dyn FrameOutput>,
    pub(crate) device: Device,
    pub(crate) queue: Queue,
    sample_count: u32,
    msaa_view: Mutex<Option<wgpu::TextureView>>,

    pub(crate) resource_manager: Arc<ResourceManager>,
    pub(crate) sender: std::sync::mpsc::SyncSender<RenderCommand>,
    pub(crate) receiver: std::sync::mpsc::Receiver<RenderCommand>,

    pub(crate) renderers: Arc<Mutex<HashMap<String, Box<dyn Renderer>>>>,

    node_map: NodeMap,

    staging_belt: RefCell<StagingBelt>,
    stage_size: Mutex<SurfaceSize>,
    mvp_buffer: wgpu::Buffer,
    mvp_bind_group: wgpu::BindGroup,
    perf: PerfMonitor,
    /// Timer from graphics created.
    ///
    /// Since [Graphics] can be created multiple times, this timer will be reset every time.
    instant: Instant,
    need_reconfigure: AtomicBool,
    /// Flag to request a screenshot on the next render
    snapshot_requested: AtomicBool,
    /// Buffer to store screenshot data
    /// Tuple: (buffer, width, height, bytes_per_row, receiver)
    snapshot_buffer: Arc<
        Mutex<
            Option<(
                wgpu::Buffer,
                u32,
                u32,
                u32,
                Option<std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>>,
            )>,
        >,
    >,
    /// Filter registry for managing filter renderers
    filter_registry: RefCell<crate::core::filter_registry::FilterRegistry>,

    /// Texture pool for filter intermediate textures
    texture_pool: RefCell<crate::core::texture_pool::TexturePool>,

    /// Frame-shared GPU instance buffer arena for batched instanced draws.
    instance_arena: RefCell<InstanceBufferArena>,

    /// Batching statistics captured from the most recently submitted frame.
    last_frame_batch_stats: Mutex<BatchStats>,

    /// Surface and scene-tree dirty latch (initial frame, DPI change, tree mutations).
    dirty: Arc<AtomicBool>,

    /// Whether the one-time warning for an unsupported renderer has already been logged.
    warned_unsupported_redraw: AtomicBool,
}

unsafe impl Send for Graphics {}
unsafe impl Sync for Graphics {}

impl Graphics {
    pub async fn init(
        window_system: Arc<dyn WindowSystem>,
        surface_size: &SurfaceSize,
        stage_size: &SurfaceSize,
        node_map: NodeMap,
        dirty: Arc<AtomicBool>,
    ) -> Result<Self> {
        let physical_size = surface_size.physical_size();

        let (instance, device, queue, output) =
            create_render_context(&window_system, physical_size).await?;

        Ok(Self::from_parts(
            window_system,
            instance,
            device,
            queue,
            output,
            surface_size,
            stage_size,
            node_map,
            dirty,
        ))
    }

    /// Initialize on a device the caller provides, rendering into an engine-owned
    /// texture.
    ///
    /// A caller that composites the engine's frames itself brings its own device — Godot
    /// bridges its Vulkan device — and takes the finished frames from the output texture
    /// instead of presenting them.
    pub fn init_on_device(
        window_system: Arc<dyn WindowSystem>,
        context: ExternalGraphicsContext,
        surface_size: &SurfaceSize,
        stage_size: &SurfaceSize,
        node_map: NodeMap,
        dirty: Arc<AtomicBool>,
    ) -> Self {
        let output = Box::new(crate::core::render_output::TextureOutput::new(
            &context.device,
            surface_size.physical_size(),
        ));

        Self::from_parts(
            window_system,
            context.instance,
            context.device,
            context.queue,
            output,
            surface_size,
            stage_size,
            node_map,
            dirty,
        )
    }

    /// Everything after the instance, device and frame output exist. Both entry points
    /// differ only in where those three come from.
    fn from_parts(
        window_system: Arc<dyn WindowSystem>,
        instance: Instance,
        device: Device,
        queue: Queue,
        output: Box<dyn FrameOutput>,
        surface_size: &SurfaceSize,
        stage_size: &SurfaceSize,
        node_map: NodeMap,
        dirty: Arc<AtomicBool>,
    ) -> Self {
        let sample_count = if get_engine_config().enable_msaa {
            4
        } else {
            1
        };

        device.on_uncaptured_error(Arc::new(|error| {
            log::error!("wgpu fatal error: {}", error);
            show_fatal_error_and_exit(&format!("Fatal graphics error: {error}"));
        }));

        let renderers = Arc::new(Mutex::new(HashMap::default()));

        let staging_belt = RefCell::new(StagingBelt::new(device.clone(), 1024 * 10));

        let surface_logical_size = surface_size.logical_size_f32();
        let stage_logical_size = stage_size.logical_size_f32();

        let mvp_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("MVP Buffer"),
            contents: bytemuck::bytes_of(&MVPMatrix::from_logical_size(
                stage_logical_size,
                surface_logical_size,
            )),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let mvp_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("MVP Matrix Bind Group"),
            layout: &MVPMatrix::bind_group_layout(&device),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: mvp_buffer.as_entire_binding(),
            }],
        });

        let (sender, receiver) = std::sync::mpsc::sync_channel::<RenderCommand>(1000000);
        let resource_sender = sender.clone();
        let resource_manager = ResourceManager::new(device.clone(), queue.clone(), move |buffer| {
            resource_sender
                .send(RenderCommand::SubmitCommandBuffer(buffer))
                .map_err(|_| anyhow::anyhow!("Render command channel disconnected"))
        });

        let perf = PerfMonitor::new(get_engine_config().show_perf);
        let instant = Instant::now();

        // 创建 Filter Registry 并注册滤镜
        let mut filter_registry = crate::core::filter_registry::FilterRegistry::new();
        filter_registry.register(Box::new(
            crate::nodes::filters::BlurPerfectFilterRenderer::new(&device, output.format()),
        ));
        filter_registry.register(Box::new(crate::nodes::filters::BlurFilterRenderer::new(
            &device,
            output.format(),
        )));
        filter_registry.register(Box::new(
            crate::nodes::filters::ColorAdjustFilterRenderer::new(&device, output.format()),
        ));
        let filter_registry = RefCell::new(filter_registry);

        Self {
            window_system,
            instance,
            output,
            device,
            queue,
            sample_count,
            msaa_view: Mutex::new(None),
            resource_manager: Arc::new(resource_manager),
            sender,
            receiver,
            renderers,
            node_map,
            staging_belt,
            stage_size: Mutex::new(*stage_size),
            mvp_buffer,
            mvp_bind_group,
            perf,
            instant,
            need_reconfigure: AtomicBool::new(false),
            snapshot_requested: AtomicBool::new(false),
            snapshot_buffer: Arc::new(Mutex::new(None)),
            filter_registry,
            texture_pool: RefCell::new(crate::core::texture_pool::TexturePool::new()),
            instance_arena: RefCell::new(InstanceBufferArena::new()),
            last_frame_batch_stats: Mutex::new(BatchStats::default()),
            dirty,
            warned_unsupported_redraw: AtomicBool::new(false),
        }
    }

    pub fn last_frame_batch_stats(&self) -> BatchStats {
        *self.last_frame_batch_stats.lock()
    }

    pub fn register_renderer(&self, name: &str, renderer: Box<dyn Renderer>) {
        let mut renderers = self.renderers.lock();
        if renderers.contains_key(name) {
            error!("There's already a renderer named '{}'.", name);
            return;
        }
        renderers.insert(name.to_owned(), renderer);
    }

    /// Get instance of wgpu. This is useful when you need to do some low-level operations.
    /// However, it may break the encapsulation of the framework, so use it with caution.
    pub fn instance(&self) -> &Instance {
        &self.instance
    }

    /// Get device of wgpu. This is useful when you need to do some low-level operations.
    /// However, it may break the encapsulation of the framework, so use it with caution.
    pub fn device(&self) -> &Device {
        &self.device
    }

    /// Get queue of wgpu. This is useful when you need to do some low-level operations.
    /// However, it may break the encapsulation of the framework, so use it with caution.
    pub fn queue(&self) -> &Queue {
        &self.queue
    }

    /// Drop the platform surface while keeping device resources alive.
    /// Blocks until the render thread confirms the surface has been released.
    pub fn release_surface(&self) {
        let (done, wait) = std::sync::mpsc::channel();
        if self
            .sender
            .send(RenderCommand::ReleaseSurface { done })
            .is_ok()
        {
            let _ = wait.recv();
        } else {
            self.release_surface_now();
        }
    }

    fn release_surface_now(&self) {
        self.output.release();
    }

    /// Queue a surface recreation on the render thread.
    /// Must be called before the next BeginFrame that follows a release.
    pub fn request_recreate_surface(&self) {
        let _ = self.sender.send(RenderCommand::RecreateSurface);
    }

    /// Recreate the platform surface from the current window (render-thread side).
    fn recreate_surface(&self) {
        self.output.recreate(&self.device);
    }

    /// Texture format the frame output renders with.
    pub fn output_format(&self) -> wgpu::TextureFormat {
        self.output.format()
    }

    /// The texture the frames currently live in, for outputs that own one.
    ///
    /// A caller that samples the engine's frames takes this texture and registers it with
    /// its own renderer; `None` means the frames belong to the platform (a swapchain).
    pub fn output_texture(&self) -> Option<wgpu::Texture> {
        self.output.texture()
    }

    pub fn sample_count(&self) -> u32 {
        self.sample_count
    }

    pub fn resource_manager(&self) -> &Arc<ResourceManager> {
        &self.resource_manager
    }

    fn surface_can_copy_src(&self) -> bool {
        self.output.supports_copy_src()
    }

    /// Request a screenshot to be taken on the next render
    pub fn request_snapshot(&self) -> bool {
        if !self.surface_can_copy_src() {
            log::warn!("Snapshot is not supported because the surface texture is not COPY_SRC");
            return false;
        }

        self.snapshot_requested.store(true, Ordering::Relaxed);
        true
    }

    /// Check if there's a screenshot ready and return it.
    ///
    /// Returns: (data, width, height, bytes_per_row, format)
    ///
    /// Note: The returned data may contain padding bytes to align with GPU requirements.
    /// `bytes_per_row` (aka `stride`) indicates the actual number of bytes per row in the buffer,
    /// while the actual image data is `width * 4` bytes per row.
    /// Callers should strip the padding when processing the image.
    pub fn try_get_snapshot(&self) -> Option<(Vec<u8>, u32, u32, u32, wgpu::TextureFormat)> {
        let mut snapshot_buffer = self.snapshot_buffer.lock();
        if let Some((buffer, width, height, bytes_per_row, rx)) = snapshot_buffer.take() {
            let buffer_slice = buffer.slice(..);

            // If there's no receiver, we need to start mapping
            let rx = if rx.is_none() {
                // Try to map the buffer asynchronously
                let (tx, rx) = std::sync::mpsc::channel();
                buffer_slice.map_async(wgpu::MapMode::Read, move |result| {
                    let _ = tx.send(result);
                });
                if let Err(err) = self.device.poll(wgpu::PollType::wait_indefinitely()) {
                    log::error!("Failed to poll device for snapshot: {}", err);
                    return None;
                }
                rx
            } else {
                rx.unwrap()
            };

            match rx.try_recv() {
                Ok(Ok(())) => {
                    let data = match buffer_slice.get_mapped_range() {
                        Ok(data) => data,
                        Err(err) => {
                            log::error!("Failed to get mapped snapshot buffer range: {}", err);
                            buffer.unmap();
                            return None;
                        }
                    };
                    let rgba_data = data.to_vec();
                    drop(data);
                    buffer.unmap();
                    return Some((
                        rgba_data,
                        width,
                        height,
                        bytes_per_row,
                        self.output.format(),
                    ));
                }
                Ok(Err(err)) => {
                    log::error!("Failed to map snapshot buffer: {}", err);
                    buffer.unmap();
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    *snapshot_buffer = Some((buffer, width, height, bytes_per_row, Some(rx)));
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    log::error!("Snapshot buffer mapping callback was dropped");
                    buffer.unmap();
                }
            }
        }
        None
    }

    /// reset surface
    fn refresh(&self) {
        self.instance.poll_all(true);

        self.output.refresh(&self.device);

        self.msaa_view.lock().take();

        self.texture_pool.borrow_mut().cleanup(f64::MAX);
    }

    pub fn reconfigure_surface(&self, surface_size: SurfaceSize, stage_size: SurfaceSize) {
        let (width, height) = surface_size.physical_size();
        self.output.set_size(width, height);
        *self.stage_size.lock() = stage_size;

        let stage_size = stage_size.logical_size_f32();

        self.queue.write_buffer(
            &self.mvp_buffer,
            0,
            bytemuck::bytes_of(&MVPMatrix::from_logical_size(
                stage_size,
                surface_size.logical_size_f32(),
            )),
        );

        self.need_reconfigure.store(true, Ordering::Relaxed);
    }

    /// Frames presented since the process started.
    ///
    /// Monotonic, and advanced only when a frame actually reaches the output. Clients
    /// use it to tell whether rendering is still moving and to wait for a new frame.
    pub fn frame(&self) -> u64 {
        PRESENTED_FRAMES.load(Ordering::Relaxed)
    }

    /// Frame rate the update loop has been running at, over the last meter interval.
    pub fn fps(&self) -> f32 {
        self.perf.fps()
    }

    pub(crate) fn toggle_perf_overlay(&self) {
        self.perf.toggle_overlay();
        self.dirty.store(true, Ordering::Release);
    }

    /// force clear render queue in case of unexpected error (for example, memory leak).
    pub fn clear_queue(&self) {
        self.queue.submit(vec![]);
    }

    pub fn update(&self) -> Result<()> {
        let update_start = Instant::now();

        // Clear the dirty latch before walking the tree so any concurrent mutation
        // arriving during this update remains pending for the next frame.
        let mut frame_dirty = self.dirty.swap(false, Ordering::AcqRel);

        if self.snapshot_requested.load(Ordering::Relaxed) {
            frame_dirty = true;
        }

        if self.need_reconfigure.swap(false, Ordering::Relaxed) {
            self.sender.send(RenderCommand::Reconfigure).unwrap();
            frame_dirty = true;
        }

        let track_on_demand = {
            let cfg = get_engine_config();
            cfg.on_demand_redraw && cfg.limit_fps
        };

        let device = self.device.clone();
        let queue = self.queue.clone();

        let (surface_width, surface_height) = self.output.size();

        let timestamp = self.instant.elapsed().as_secs_f64();

        let scale_factor = self.window_system.surface_metrics().scale_factor as f32;
        let surface_logical_size = (
            surface_width as f32 / scale_factor,
            surface_height as f32 / scale_factor,
        );

        let stage_logical_size = self.stage_size.lock().logical_size_f32();
        let mut is_idle_hud_flush = false;

        {
            let root_node = self.node_map.get(&0).unwrap();
            let mut root_node = root_node.upgradable_read();
            root_node.with_upgraded(|node| {
                node.base_mut()
                    .set_layout_size(stage_logical_size.0, stage_logical_size.1);
            });
            let upload_payload = RendererUpdatePayload {
                timestamp,
                resource_manager: self.resource_manager.clone(),
                surface_logical_size,
                stage_logical_size,
                scale_factor,
            };

            let stage_bound = Bound::new(0., 0., stage_logical_size.0, stage_logical_size.1);

            // Pass A: prepare renderer-backed content, then measure bottom-up.
            // Track hidden ancestor depth so invisible or shadowed subtrees skip `needs_redraw`.
            let hidden_depth = std::cell::Cell::new(0usize);
            let mut has_unsupported = false;
            walk_nodes_enter_leave_logical(
                root_node.as_ref(),
                &mut |child, _| {
                    let mut child = child.write();
                    let depth = hidden_depth.get();
                    let is_visible = depth == 0 && child.base().visible();
                    let hide_children = !is_visible || child.shadowed(ShadowKind::Rendering);
                    if hide_children {
                        hidden_depth.set(depth + 1);
                    }
                    let renderer_type = child.renderer_type();
                    if let Some(renderer) = self.renderers.lock().get_mut(renderer_type) {
                        renderer.prepare(child.as_mut(), &device, &queue, &upload_payload);
                        if track_on_demand && !frame_dirty && is_visible {
                            match renderer.needs_redraw(child.as_ref(), timestamp) {
                                RedrawStatus::Clean => {}
                                RedrawStatus::Dirty => {
                                    frame_dirty = true;
                                }
                                RedrawStatus::Unsupported => {
                                    has_unsupported = true;
                                    frame_dirty = true;
                                }
                            }
                        }
                    }
                },
                &mut |child, _| {
                    let depth = hidden_depth.get();
                    if depth > 0 {
                        hidden_depth.set(depth - 1);
                    }
                    child.write().measure();
                },
            );

            // Pass B: arrange and transform top-down, then calculate visual bounds bottom-up.
            root_node.with_upgraded(|node| node.arrange());
            walk_nodes_enter_leave_logical(
                root_node.as_ref(),
                &mut |child, parent| {
                    let mut child = child.write();
                    child.pre_update(parent.base());
                    if child.base_mut().update(parent.base(), false) {
                        frame_dirty = true;
                    }
                    child.arrange();
                },
                &mut |child, _| {
                    child.write().base_mut().calculate_content_bounds();
                },
            );
            root_node.with_upgraded(|node| node.base_mut().calculate_content_bounds());

            if track_on_demand
                && has_unsupported
                && !self.warned_unsupported_redraw.swap(true, Ordering::Relaxed)
            {
                log::warn!(
                    "Active renderer does not support on-demand redraw; falling back to continuous rendering while its nodes are active"
                );
            }
            if track_on_demand && !frame_dirty {
                if !self.perf.on_skipped_frame() {
                    #[cfg(web)]
                    self.window_system.request_redraw();
                    return Ok(());
                }
                is_idle_hud_flush = true;
            } else {
                self.perf.on_dirty_frame();
            }

            // Pass C: update renderer resources and collect commands using current-frame bounds.
            self.sender
                .send(RenderCommand::BeginFrame {
                    timestamp,
                    surface_logical_size,
                    stage_logical_size,
                    scale_factor,
                })
                .unwrap();

            walk_nodes_enter_leave(
                root_node.as_ref(),
                &mut |child, _parent| {
                    let mut _child = child.write();

                    let renderer_type = _child.renderer_type();
                    let mut collect_command = false;

                    if let Some(current_renderer) = self.renderers.lock().get_mut(renderer_type) {
                        current_renderer.update(
                            _child.as_mut(),
                            &device,
                            &queue,
                            &self.sender,
                            &upload_payload,
                        );

                        collect_command =
                            current_renderer.should_collect_commands(_child.as_ref(), &stage_bound);
                        if collect_command {
                            current_renderer.collect_commands(_child.as_ref(), &self.sender);
                        }
                    }

                    collect_command
                },
                &mut |child, _, collect_command| {
                    let _child = child.read();
                    let renderer_type = _child.renderer_type();

                    if let Some(current_renderer) = self.renderers.lock().get(renderer_type) {
                        if collect_command {
                            current_renderer.collect_post_commands(_child.as_ref(), &self.sender);
                        }
                    }
                },
            );
        }

        self.sender
            .send(RenderCommand::EndFrame {
                timestamp: self.instant.elapsed().as_secs_f64(),
            })
            .unwrap();

        if !is_idle_hud_flush {
            self.perf.on_submitted_frame(update_start.elapsed());
        }

        Ok(())
    }

    pub fn render(&self, block: bool) -> Result<()> {
        let device = self.device.clone();
        let queue = self.queue.clone();

        let color = &get_engine_config().background_color;
        let color = wgpu::Color {
            r: color.r as f64,
            g: color.g as f64,
            b: color.b as f64,
            a: color.a as f64,
        };

        // Helper function to create render pass
        fn begin_main_render_pass<'a>(
            encoder: &'a mut wgpu::CommandEncoder,
            view: &'a wgpu::TextureView,
            resolve_view: Option<&'a wgpu::TextureView>,
            viewport: [f32; 4],
            clear_color: wgpu::Color,
            clear: bool,
        ) -> wgpu::RenderPass<'static> {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Render Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: resolve_view,
                        ops: wgpu::Operations {
                            load: if clear {
                                wgpu::LoadOp::Clear(clear_color)
                            } else {
                                wgpu::LoadOp::Load
                            },
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    ..Default::default()
                })
                .forget_lifetime();

            pass.set_viewport(viewport[0], viewport[1], viewport[2], viewport[3], 0.0, 1.0);

            pass
        }

        let mut staging_belt = self.staging_belt.borrow_mut();
        let mut instance_arena = self.instance_arena.borrow_mut();
        let mut batcher = DrawBatcher::new();
        let mut frame_stats = BatchStats::default();

        let mut current_pass: Option<wgpu::RenderPass> = None;

        let mut state = RenderState::default();

        let mut encoder = None;

        let mut belt_encoder = None;

        let mut frame_target = None;

        // TODO: more strict size handling
        let mut surface_logical_size = (1., 1.);
        let mut stage_logical_size = (1., 1.);
        let mut scale_factor = 1.;

        let mut need_skip_current_frame = false;
        // After ReleaseSurface (Android suspend), the surface is gone. Stay in
        // this state and drop every stale frame command until RecreateSurface
        // (sent on resume) rebuilds the surface. Using RecreateSurface as the
        // exit signal — rather than the next BeginFrame — is essential: the
        // update thread keeps producing frames during the suspend/resume gap,
        // so a stale BeginFrame can arrive before resume and must be discarded
        // instead of being rendered against a None surface.
        let mut surface_released = false;

        let mut draw_count = 0;

        loop {
            let mut filter_registry = self.filter_registry.borrow_mut();
            let timestamp = self.instant.elapsed().as_secs_f64();

            let command = {
                if block {
                    if let Ok(command) = self.receiver.recv() {
                        command
                    } else {
                        log::error!("Render command channel unexpectedly disconnected.");
                        break;
                    }
                } else {
                    if let Ok(command) = self.receiver.try_recv() {
                        command
                    } else {
                        break;
                    }
                }
            };

            // Resource work is independent of the surface and must survive skipped frames.
            let resource_work = matches!(command, RenderCommand::SubmitCommandBuffer(_));
            if surface_released && !resource_work {
                match command {
                    RenderCommand::RecreateSurface => {
                        // Surface is rebuilt; resume normal frame processing.
                        self.recreate_surface();
                        surface_released = false;
                        continue;
                    }
                    RenderCommand::Reconfigure => {
                        // Let Reconfigure run so the surface config is up-to-date.
                        self.refresh();
                        continue;
                    }
                    RenderCommand::ReleaseSurface { done } => {
                        // Another release while already released.
                        self.release_surface_now();
                        let _ = done.send(());
                        continue;
                    }
                    // Drop all stale frame commands (BeginFrame/EndFrame/draw/...)
                    // that arrive before the surface is rebuilt.
                    _ => continue,
                }
            }

            if need_skip_current_frame && !resource_work {
                match command {
                    RenderCommand::EndFrame { .. } => {
                        need_skip_current_frame = false;
                    }
                    // Handle ReleaseSurface even during a skip cycle to avoid
                    // blocking the main thread's Suspended handler indefinitely.
                    RenderCommand::ReleaseSurface { done } => {
                        batcher.clear();
                        instance_arena.reset_epoch();
                        drop(current_pass.take());
                        frame_target.take();
                        encoder.take();
                        belt_encoder.take();
                        state.clear_frame_resources();

                        self.release_surface_now();

                        need_skip_current_frame = false;
                        surface_released = true;
                        let _ = done.send(());
                    }
                    _ => {
                        // skip other commands
                    }
                }
                continue;
            }

            match command {
                RenderCommand::SubmitCommandBuffer(buffer) => {
                    queue.submit([buffer]);
                }
                RenderCommand::BeginFrame {
                    timestamp: _,
                    surface_logical_size: surface,
                    stage_logical_size: stage,
                    scale_factor: scale,
                } => {
                    batcher.clear();
                    instance_arena.reset_epoch();
                    frame_stats = BatchStats::default();
                    let target = match self.output.acquire(&self.device) {
                        Some(target) => target,
                        None => {
                            need_skip_current_frame = true;
                            continue;
                        }
                    };

                    encoder = Some(device.create_command_encoder(
                        &wgpu::CommandEncoderDescriptor {
                            label: Some("Render Command Encoder"),
                        },
                    ));

                    belt_encoder = Some(device.create_command_encoder(
                        &wgpu::CommandEncoderDescriptor {
                            label: Some("Belt Command Encoder"),
                        },
                    ));

                    let v = target.view.clone();

                    // Check if the actual texture size matches the expected size derived from update logic
                    // If mismatch, it means the window has been resized but the update thread hasn't caught up,
                    // or the reconfigure command hasn't been processed yet.
                    // in this case, we should skip this frame to avoid texture out-of-bounds errors (e.g. CaptureBackdrop).
                    let expected_width = (surface.0 * scale) as u32;
                    let expected_height = (surface.1 * scale) as u32;

                    if target.size != (expected_width, expected_height) {
                        log::warn!(
                            "Surface size mismatch, waiting for reconfiguration: \
                            expected=({}, {}), actual=({}, {})",
                            expected_width,
                            expected_height,
                            target.size.0,
                            target.size.1
                        );
                        need_skip_current_frame = true;
                        continue;
                    }

                    frame_target = Some(target);
                    surface_logical_size = surface;
                    stage_logical_size = stage;
                    scale_factor = scale;

                    let (render_view, resolve_view) = if self.sample_count > 1 {
                        let mut msaa_view = self.msaa_view.lock();
                        let needs_recreation = msaa_view.as_ref().is_none_or(|view| {
                            view.texture().width() != v.texture().width()
                                || view.texture().height() != v.texture().height()
                                || view.texture().format() != v.texture().format()
                        });

                        if needs_recreation {
                            let texture = device.create_texture(&wgpu::TextureDescriptor {
                                label: Some("Main MSAA Texture"),
                                size: wgpu::Extent3d {
                                    width: v.texture().width(),
                                    height: v.texture().height(),
                                    depth_or_array_layers: 1,
                                },
                                mip_level_count: 1,
                                sample_count: self.sample_count,
                                dimension: wgpu::TextureDimension::D2,
                                format: v.texture().format(),
                                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                                view_formats: &[],
                            });
                            *msaa_view =
                                Some(texture.create_view(&wgpu::TextureViewDescriptor::default()));
                        }

                        (msaa_view.as_ref().unwrap().clone(), Some(v))
                    } else {
                        (v, None)
                    };

                    state.reset(
                        [0, 0, expected_width, expected_height],
                        surface.0 * scale,
                        surface.1 * scale,
                        render_view,
                        resolve_view,
                    );

                    current_pass = Some(begin_main_render_pass(
                        &mut encoder.as_mut().unwrap(),
                        &state.get_current_view().unwrap(),
                        state.get_current_resolve_view(),
                        state.get_current_viewport(),
                        color,
                        true,
                    ));
                    current_pass
                        .as_mut()
                        .unwrap()
                        .set_bind_group(0, &self.mvp_bind_group, &[]);

                    // Reset all filter renderers' frame-local state
                    filter_registry.reset_all_frames();
                }
                RenderCommand::EndFrame { timestamp: _ } => {
                    draw_count = 0;

                    flush_batcher(
                        &mut batcher,
                        &mut instance_arena,
                        &mut frame_stats,
                        &mut current_pass,
                        &mut encoder,
                        &mut belt_encoder,
                        &mut staging_belt,
                        &device,
                        &state,
                        &self.mvp_bind_group,
                        color,
                    );

                    if self.perf.overlay_visible() {
                        let pass = current_pass.get_or_insert_with(|| {
                            begin_main_render_pass(
                                encoder.as_mut().unwrap(),
                                &state.get_current_view().unwrap(),
                                state.get_current_resolve_view(),
                                state.get_current_viewport(),
                                color,
                                false,
                            )
                        });
                        self.perf.draw_overlay(
                            &device,
                            &queue,
                            self.output.format(),
                            self.sample_count,
                            pass,
                            surface_logical_size,
                            frame_target.as_ref().unwrap().size,
                            frame_stats,
                            self.node_map.len(),
                            self.resource_manager.asset_count(),
                        );
                    }

                    drop(current_pass.take());

                    staging_belt.finish();

                    let mut pending_snapshot = None;

                    // Handle screenshot request
                    if self.snapshot_requested.swap(false, Ordering::Relaxed) {
                        let stage_rect =
                            Rect::new(0.0, 0.0, stage_logical_size.0, stage_logical_size.1);
                        let (origin_x, origin_y, width, height) =
                            calculate_surface_physical_coordinates(
                                &stage_rect,
                                stage_logical_size,
                                surface_logical_size,
                                scale_factor,
                            );

                        // Calculate aligned bytes_per_row to satisfy COPY_BYTES_PER_ROW_ALIGNMENT (256)
                        let padded_bytes_per_row = (width * 4 + COPY_BYTES_PER_ROW_ALIGNMENT - 1)
                            / COPY_BYTES_PER_ROW_ALIGNMENT
                            * COPY_BYTES_PER_ROW_ALIGNMENT;

                        // Create a buffer to copy the texture data to
                        let buffer_size = (padded_bytes_per_row * height) as u64;
                        let snapshot_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                            label: Some("Screenshot Buffer"),
                            size: buffer_size,
                            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                            mapped_at_creation: false,
                        });

                        // Copy the texture to the buffer
                        encoder.as_mut().unwrap().copy_texture_to_buffer(
                            wgpu::TexelCopyTextureInfo {
                                texture: &frame_target.as_ref().unwrap().texture,
                                mip_level: 0,
                                origin: wgpu::Origin3d {
                                    x: origin_x,
                                    y: origin_y,
                                    z: 0,
                                },
                                aspect: wgpu::TextureAspect::All,
                            },
                            wgpu::TexelCopyBufferInfo {
                                buffer: &snapshot_buffer,
                                layout: wgpu::TexelCopyBufferLayout {
                                    offset: 0,
                                    bytes_per_row: Some(padded_bytes_per_row),
                                    rows_per_image: Some(height),
                                },
                            },
                            wgpu::Extent3d {
                                width,
                                height,
                                depth_or_array_layers: 1,
                            },
                        );

                        pending_snapshot =
                            Some((snapshot_buffer, width, height, padded_bytes_per_row, None));
                    }

                    // TODO: in winit, it is an empty function now, keep an eye on it.
                    self.window_system.pre_present_notify();

                    queue.submit(
                        std::iter::once(belt_encoder.take().unwrap().finish())
                            .chain(std::iter::once(encoder.take().unwrap().finish())),
                    );

                    *self.last_frame_batch_stats.lock() = frame_stats;
                    instance_arena.reset_epoch();

                    if let Some(snapshot) = pending_snapshot {
                        self.snapshot_buffer.lock().replace(snapshot);
                    }

                    staging_belt.recall();

                    state.clear_frame_resources();
                    frame_target.take().unwrap().present(&queue);

                    PRESENTED_FRAMES.fetch_add(1, Ordering::Relaxed);

                    self.texture_pool.borrow_mut().cleanup(timestamp);

                    #[cfg(web)]
                    self.window_system.request_redraw();
                }
                RenderCommand::WriteBuffer {
                    buffer,
                    offset,
                    data,
                    use_staging_belt,
                } => {
                    if use_staging_belt {
                        staging_belt
                            .write_buffer(
                                &mut belt_encoder.as_mut().unwrap(),
                                &buffer,
                                offset,
                                (data.len() as u64).try_into().unwrap(),
                            )
                            .copy_from_slice(&data);
                    } else {
                        queue.write_buffer(&buffer, offset, &data);
                    }

                    draw_count += 1;

                    if draw_count > 300 {
                        draw_count = 0;

                        staging_belt.finish();

                        queue.submit(std::iter::once(belt_encoder.take().unwrap().finish()));

                        belt_encoder = Some(device.create_command_encoder(
                            &wgpu::CommandEncoderDescriptor {
                                label: Some("Belt Command Encoder"),
                            },
                        ));

                        staging_belt.recall();
                    }
                }
                RenderCommand::Draw {
                    pipeline,
                    bind_group,
                    extra_bind_groups,
                    vertex_buffer,
                    index_buffer,
                    instance_buffer,
                    count,
                    instance_count,
                    bounds,
                } => {
                    if state
                        .get_current_scissor_rect()
                        .is_some_and(|rect| rect[2] == 0 || rect[3] == 0)
                    {
                        continue;
                    }

                    batcher.push_draw(
                        StandaloneDraw {
                            pipeline,
                            bind_group,
                            extra_bind_groups,
                            vertex_buffer,
                            index_buffer,
                            instance_buffer,
                            count,
                            instance_count,
                            bounds,
                        },
                        stage_logical_size,
                    );
                }
                RenderCommand::DrawInstanced(cmd) => {
                    if state
                        .get_current_scissor_rect()
                        .is_some_and(|rect| rect[2] == 0 || rect[3] == 0)
                    {
                        continue;
                    }

                    batcher.push_instanced(cmd, stage_logical_size);
                }
                RenderCommand::BeginClip { rect } => {
                    flush_batcher(
                        &mut batcher,
                        &mut instance_arena,
                        &mut frame_stats,
                        &mut current_pass,
                        &mut encoder,
                        &mut belt_encoder,
                        &mut staging_belt,
                        &device,
                        &state,
                        &self.mvp_bind_group,
                        color,
                    );
                    // 确保有活动的 pass
                    if current_pass.is_none() {
                        current_pass = Some(begin_main_render_pass(
                            &mut encoder.as_mut().unwrap(),
                            &state.get_current_view().unwrap(),
                            state.get_current_resolve_view(),
                            state.get_current_viewport(),
                            color,
                            false,
                        ));
                        current_pass
                            .as_mut()
                            .unwrap()
                            .set_bind_group(0, &self.mvp_bind_group, &[]);
                    }

                    let render_pass = current_pass.as_mut().unwrap();

                    // 计算捕获区域
                    let (x, y, w, h) = calculate_surface_physical_coordinates(
                        &rect,
                        stage_logical_size,
                        surface_logical_size,
                        scale_factor,
                    );

                    let rect = state.push_scissor_rect(x as i32, y as i32, w as i32, h as i32);
                    render_pass.set_scissor_rect(rect.0, rect.1, rect.2, rect.3);
                }
                RenderCommand::EndClip => {
                    flush_batcher(
                        &mut batcher,
                        &mut instance_arena,
                        &mut frame_stats,
                        &mut current_pass,
                        &mut encoder,
                        &mut belt_encoder,
                        &mut staging_belt,
                        &device,
                        &state,
                        &self.mvp_bind_group,
                        color,
                    );
                    // scissor_stack.pop();
                    state.pop_scissor_rect();
                    if let Some(rect) = state.get_current_scissor_rect() {
                        // 确保有活动的 pass
                        if current_pass.is_none() {
                            current_pass = Some(begin_main_render_pass(
                                &mut encoder.as_mut().unwrap(),
                                &state.get_current_view().unwrap(),
                                state.get_current_resolve_view(),
                                state.get_current_viewport(),
                                color,
                                false,
                            ));
                            current_pass.as_mut().unwrap().set_bind_group(
                                0,
                                &self.mvp_bind_group,
                                &[],
                            );
                        }
                        let render_pass = current_pass.as_mut().unwrap();
                        let w = rect[2].max(1);
                        let h = rect[3].max(1);
                        render_pass.set_scissor_rect(rect[0], rect[1], w, h);
                    }
                }
                RenderCommand::Barrier => {
                    flush_batcher(
                        &mut batcher,
                        &mut instance_arena,
                        &mut frame_stats,
                        &mut current_pass,
                        &mut encoder,
                        &mut belt_encoder,
                        &mut staging_belt,
                        &device,
                        &state,
                        &self.mvp_bind_group,
                        color,
                    );
                    // 结束当前 pass 并提交
                    drop(current_pass.take());
                    staging_belt.finish();
                    queue.submit(std::iter::once(belt_encoder.take().unwrap().finish()));
                    queue.submit(std::iter::once(encoder.take().unwrap().finish()));
                    instance_arena.reset_epoch();

                    // 创建新的 encoder（暂不开始 pass，等待纹理操作）
                    encoder = Some(device.create_command_encoder(
                        &wgpu::CommandEncoderDescriptor {
                            label: Some("Render Encoder"),
                        },
                    ));

                    belt_encoder = Some(device.create_command_encoder(
                        &wgpu::CommandEncoderDescriptor {
                            label: Some("Belt Command Encoder"),
                        },
                    ));
                    staging_belt.recall();
                    current_pass = None;
                }
                RenderCommand::CaptureBackdrop {
                    source_view,
                    final_view,
                    rect: region,
                    filters,
                } => {
                    flush_batcher(
                        &mut batcher,
                        &mut instance_arena,
                        &mut frame_stats,
                        &mut current_pass,
                        &mut encoder,
                        &mut belt_encoder,
                        &mut staging_belt,
                        &device,
                        &state,
                        &self.mvp_bind_group,
                        color,
                    );
                    // 此时 current_pass 应该是 None（刚执行完 Barrier）
                    if current_pass.is_some() {
                        drop(current_pass.take());
                    }

                    // 计算捕获区域

                    let (scale, tx, ty) = get_scale_and_translate(
                        stage_logical_size.0,
                        stage_logical_size.1,
                        surface_logical_size.0,
                        surface_logical_size.1,
                    );

                    let (region_x, region_y, width, height) =
                        calculate_surface_physical_coordinates_by_scale_and_translate(
                            &region,
                            scale,
                            tx,
                            ty,
                            scale_factor,
                        );

                    if width == 0 || height == 0 {
                        continue;
                    }

                    if !self.surface_can_copy_src() {
                        let _clear_pass = encoder.as_mut().unwrap().begin_render_pass(
                            &wgpu::RenderPassDescriptor {
                                label: Some("Clear Backdrop Fallback Pass"),
                                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                    view: &final_view,
                                    depth_slice: None,
                                    resolve_target: None,
                                    ops: wgpu::Operations {
                                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                        store: wgpu::StoreOp::Store,
                                    },
                                })],
                                depth_stencil_attachment: None,
                                ..Default::default()
                            },
                        );
                        log::warn!(
                            "CaptureBackdrop skipped because the surface texture is not COPY_SRC"
                        );
                        continue;
                    }

                    let source_texture = source_view.texture();
                    let final_texture = final_view.texture();

                    if source_texture.width() != width || source_texture.height() != height {
                        log::warn!(
                            "CaptureBackdrop: output texture size ({}, {}) does not match region size ({}, {})",
                            source_texture.width(),
                            source_texture.height(),
                            width,
                            height
                        );
                    }

                    // 2. 复制 output texture 的指定区域到临时纹理
                    encoder.as_mut().unwrap().copy_texture_to_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &frame_target.as_ref().unwrap().texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d {
                                x: region_x,
                                y: region_y,
                                z: 0,
                            },
                            aspect: wgpu::TextureAspect::All,
                        },
                        wgpu::TexelCopyTextureInfo {
                            texture: &source_texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        wgpu::Extent3d {
                            width,
                            height,
                            depth_or_array_layers: 1,
                        },
                    );

                    // 3. 应用滤镜到 final_texture
                    if !filters.is_empty() {
                        filter_registry.execute_filter_chain(
                            &device,
                            &self.queue,
                            &mut encoder.as_mut().unwrap(),
                            &source_view,
                            &final_view,
                            &filters,
                            width,
                            height,
                            scale * scale_factor,
                            state.get_current_format().unwrap(),
                            &mut self.texture_pool.borrow_mut(),
                            timestamp,
                        );
                    } else {
                        // 没有滤镜，直接复制
                        encoder.as_mut().unwrap().copy_texture_to_texture(
                            wgpu::TexelCopyTextureInfo {
                                texture: &source_texture,
                                mip_level: 0,
                                origin: wgpu::Origin3d::ZERO,
                                aspect: wgpu::TextureAspect::All,
                            },
                            wgpu::TexelCopyTextureInfo {
                                texture: &final_texture,
                                mip_level: 0,
                                origin: wgpu::Origin3d::ZERO,
                                aspect: wgpu::TextureAspect::All,
                            },
                            wgpu::Extent3d {
                                width,
                                height,
                                depth_or_array_layers: 1,
                            },
                        );
                    }
                }
                RenderCommand::Reconfigure => {
                    self.refresh();
                }
                RenderCommand::RecreateSurface => {
                    self.recreate_surface();
                }
                RenderCommand::ReleaseSurface { done } => {
                    batcher.clear();
                    instance_arena.reset_epoch();
                    drop(current_pass.take());
                    frame_target.take();
                    encoder.take();
                    belt_encoder.take();
                    state.clear_frame_resources();

                    self.release_surface_now();

                    // Drop stale commands from the old frame cycle until
                    // RecreateSurface rebuilds the surface on resume.
                    surface_released = true;
                    let _ = done.send(());
                }
                RenderCommand::BeginRenderTargetPass {
                    target_view,
                    resolve_view,
                    rect,
                    content_origin,
                } => {
                    flush_batcher(
                        &mut batcher,
                        &mut instance_arena,
                        &mut frame_stats,
                        &mut current_pass,
                        &mut encoder,
                        &mut belt_encoder,
                        &mut staging_belt,
                        &device,
                        &state,
                        &self.mvp_bind_group,
                        color,
                    );
                    if let Some(pass) = current_pass.take() {
                        drop(pass);
                    }

                    let (scale, tx, ty) = get_scale_and_translate(
                        stage_logical_size.0,
                        stage_logical_size.1,
                        surface_logical_size.0,
                        surface_logical_size.1,
                    );

                    let w = target_view.texture().width();
                    let h = target_view.texture().height();

                    let content_origin = content_origin.unwrap_or((rect.x(), rect.y()));
                    let origin_x = (content_origin.0 * scale + tx) * scale_factor;
                    let origin_y = (content_origin.1 * scale + ty) * scale_factor;
                    let origin_px = origin_x as u32;
                    let origin_py = origin_y as u32;

                    state.push_offscreen_state(
                        [0, 0, w, h],
                        (origin_px, origin_py),
                        [
                            -origin_x,
                            -origin_y,
                            surface_logical_size.0 * scale_factor,
                            surface_logical_size.1 * scale_factor,
                        ],
                        target_view,
                        resolve_view,
                    );

                    current_pass = Some(begin_main_render_pass(
                        &mut encoder.as_mut().unwrap(),
                        &state.get_current_view().unwrap(),
                        state.get_current_resolve_view(),
                        state.get_current_viewport(),
                        wgpu::Color::TRANSPARENT,
                        true,
                    ));

                    current_pass
                        .as_mut()
                        .unwrap()
                        .set_bind_group(0, &self.mvp_bind_group, &[]);
                }
                RenderCommand::EndRenderTargetPass => {
                    flush_batcher(
                        &mut batcher,
                        &mut instance_arena,
                        &mut frame_stats,
                        &mut current_pass,
                        &mut encoder,
                        &mut belt_encoder,
                        &mut staging_belt,
                        &device,
                        &state,
                        &self.mvp_bind_group,
                        color,
                    );
                    if let Some(pass) = current_pass.take() {
                        drop(pass);
                    }

                    state.pop_offscreen_state();

                    current_pass = Some(begin_main_render_pass(
                        &mut encoder.as_mut().unwrap(),
                        &state.get_current_view().unwrap(),
                        state.get_current_resolve_view(),
                        state.get_current_viewport(),
                        color,
                        false,
                    ));

                    current_pass
                        .as_mut()
                        .unwrap()
                        .set_bind_group(0, &self.mvp_bind_group, &[]);
                }
                RenderCommand::BeginOffscreenPass {
                    offscreen_view,
                    resolve_view,
                    rect,
                } => {
                    flush_batcher(
                        &mut batcher,
                        &mut instance_arena,
                        &mut frame_stats,
                        &mut current_pass,
                        &mut encoder,
                        &mut belt_encoder,
                        &mut staging_belt,
                        &device,
                        &state,
                        &self.mvp_bind_group,
                        color,
                    );
                    if let Some(pass) = current_pass.take() {
                        drop(pass);
                    }

                    let w = offscreen_view.texture().width();
                    let h = offscreen_view.texture().height();
                    let (scale, tx, ty) = get_scale_and_translate(
                        stage_logical_size.0,
                        stage_logical_size.1,
                        surface_logical_size.0,
                        surface_logical_size.1,
                    );
                    let origin_x = (rect.x() * scale + tx) * scale_factor;
                    let origin_y = (rect.y() * scale + ty) * scale_factor;
                    let origin_px = origin_x as u32;
                    let origin_py = origin_y as u32;

                    state.push_offscreen_state(
                        [0, 0, w, h],
                        (origin_px, origin_py),
                        [
                            -origin_x,
                            -origin_y,
                            surface_logical_size.0 * scale_factor,
                            surface_logical_size.1 * scale_factor,
                        ],
                        offscreen_view.clone(),
                        resolve_view,
                    );

                    // 开始新的 pass（清屏）
                    current_pass = Some(begin_main_render_pass(
                        &mut encoder.as_mut().unwrap(),
                        &state.get_current_view().unwrap(),
                        state.get_current_resolve_view(),
                        state.get_current_viewport(),
                        wgpu::Color::TRANSPARENT,
                        true,
                    ));

                    current_pass
                        .as_mut()
                        .unwrap()
                        .set_bind_group(0, &self.mvp_bind_group, &[]);
                }
                RenderCommand::EndOffscreenPass {
                    offscreen_view,
                    final_view,
                    rect,
                    filters,
                } => {
                    flush_batcher(
                        &mut batcher,
                        &mut instance_arena,
                        &mut frame_stats,
                        &mut current_pass,
                        &mut encoder,
                        &mut belt_encoder,
                        &mut staging_belt,
                        &device,
                        &state,
                        &self.mvp_bind_group,
                        color,
                    );
                    if let Some(pass) = current_pass.take() {
                        drop(pass);
                    }

                    state.pop_offscreen_state();

                    let (scale, tx, ty) = get_scale_and_translate(
                        stage_logical_size.0,
                        stage_logical_size.1,
                        surface_logical_size.0,
                        surface_logical_size.1,
                    );

                    let (_, _, w, h) =
                        calculate_surface_physical_coordinates_by_scale_and_translate(
                            &rect,
                            scale,
                            tx,
                            ty,
                            scale_factor,
                        );

                    if !filters.is_empty() {
                        filter_registry.execute_filter_chain(
                            &device,
                            &self.queue,
                            &mut encoder.as_mut().unwrap(),
                            &offscreen_view,
                            &final_view,
                            &filters,
                            w,
                            h,
                            scale * scale_factor,
                            state.get_current_format().unwrap(),
                            &mut self.texture_pool.borrow_mut(),
                            timestamp,
                        );
                    } else {
                        encoder.as_mut().unwrap().copy_texture_to_texture(
                            wgpu::TexelCopyTextureInfo {
                                texture: offscreen_view.texture(),
                                mip_level: 0,
                                origin: wgpu::Origin3d::ZERO,
                                aspect: wgpu::TextureAspect::All,
                            },
                            wgpu::TexelCopyTextureInfo {
                                texture: final_view.texture(),
                                mip_level: 0,
                                origin: wgpu::Origin3d::ZERO,
                                aspect: wgpu::TextureAspect::All,
                            },
                            wgpu::Extent3d {
                                width: w,
                                height: h,
                                depth_or_array_layers: 1,
                            },
                        );
                    }

                    // 重新开始主 pass
                    current_pass = Some(begin_main_render_pass(
                        &mut encoder.as_mut().unwrap(),
                        &state.get_current_view().unwrap(),
                        state.get_current_resolve_view(),
                        state.get_current_viewport(),
                        color,
                        false,
                    ));

                    current_pass
                        .as_mut()
                        .unwrap()
                        .set_bind_group(0, &self.mvp_bind_group, &[]);
                }
            }
        }

        Ok(())
    }
}

impl Drop for Graphics {
    fn drop(&mut self) {
        self.queue.submit(vec![]);
    }
}

#[allow(clippy::too_many_arguments)]
fn flush_batcher(
    batcher: &mut DrawBatcher,
    instance_arena: &mut InstanceBufferArena,
    frame_stats: &mut BatchStats,
    current_pass: &mut Option<wgpu::RenderPass<'_>>,
    encoder: &mut Option<wgpu::CommandEncoder>,
    belt_encoder: &mut Option<wgpu::CommandEncoder>,
    staging_belt: &mut StagingBelt,
    device: &Device,
    state: &RenderState,
    mvp_bind_group: &wgpu::BindGroup,
    clear_color: wgpu::Color,
) {
    if batcher.is_empty() {
        return;
    }

    let (layers, stats) = batcher.take_layers();
    frame_stats.input_draws += stats.input_draws;
    frame_stats.output_draws += stats.output_draws;
    frame_stats.instanced_inputs += stats.instanced_inputs;
    frame_stats.instanced_outputs += stats.instanced_outputs;

    let need_create_pass = current_pass.is_none();
    if need_create_pass {
        let mut pass = encoder
            .as_mut()
            .unwrap()
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Main Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: state.get_current_view().unwrap(),
                    depth_slice: None,
                    resolve_target: state.get_current_resolve_view(),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            })
            .forget_lifetime();
        let viewport = state.get_current_viewport();
        pass.set_viewport(viewport[0], viewport[1], viewport[2], viewport[3], 0.0, 1.0);
        pass.set_bind_group(0, mvp_bind_group, &[]);
        *current_pass = Some(pass);
    }
    let _ = clear_color;

    let render_pass = current_pass.as_mut().unwrap();
    if let Some(rect) = state.get_current_scissor_rect() {
        let w = rect[2].max(1);
        let h = rect[3].max(1);
        render_pass.set_scissor_rect(rect[0], rect[1], w, h);
    }

    let belt_enc = belt_encoder.as_mut().unwrap();
    for layer in layers {
        for bucket in layer {
            match bucket {
                BatchBucket::Instanced {
                    pipeline,
                    bind_group,
                    vertex_buffer,
                    index_buffer,
                    index_count,
                    instance_bytes,
                    instance_count,
                    ..
                } => {
                    let (shared_buf, start, end) =
                        instance_arena.write(device, staging_belt, belt_enc, &instance_bytes);
                    render_pass.set_pipeline(&pipeline);
                    if let Some(bg) = bind_group.as_ref() {
                        render_pass.set_bind_group(1, bg, &[]);
                    }
                    render_pass.set_vertex_buffer(0, vertex_buffer.slice(..));
                    render_pass.set_vertex_buffer(1, shared_buf.slice(start..end));
                    render_pass.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint16);
                    render_pass.draw_indexed(0..index_count, 0, 0..instance_count);
                }
                BatchBucket::Standalone(draw) => {
                    render_pass.set_pipeline(&draw.pipeline);
                    if let Some(bg) = draw.bind_group.as_ref() {
                        render_pass.set_bind_group(1, bg, &[]);
                    }
                    for (i, bg) in draw.extra_bind_groups.iter().enumerate() {
                        render_pass.set_bind_group((2 + i) as u32, bg, &[]);
                    }
                    if let Some(vb) = draw.vertex_buffer {
                        render_pass.set_vertex_buffer(0, vb.slice(..));
                    }
                    if let Some(ib) = draw.instance_buffer {
                        render_pass.set_vertex_buffer(1, ib.slice(..));
                    }
                    if let Some(index_buffer) = draw.index_buffer {
                        render_pass
                            .set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint16);
                        render_pass.draw_indexed(0..draw.count, 0, 0..draw.instance_count);
                    } else {
                        render_pass.draw(0..draw.count, 0..draw.instance_count);
                    }
                }
            }
        }
    }
}
