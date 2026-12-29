pub mod batcher;
mod editable;
pub mod filter_registry;
mod global;
mod handle_events;
mod input;
mod perf;
mod pointer_events;
mod render;
pub mod render_command;
pub(crate) mod render_output;
mod render_state;
pub mod texture_pool;
mod window_system;

use anyhow::Result;
use arc_swap::{ArcSwap, ArcSwapOption};
use cursor_icon::CursorIcon;
use dashmap::DashMap;
use dashmap::mapref::one::Ref;
use editable::EditableManager;
use log::{debug, error};
use moyu_pal::config::{StageSizeConfig, WindowState, get_engine_config};
use moyu_pal::sync::{Mutex, RwLock};
use moyu_pal::time::Instant;
use render::Graphics;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::base::*;
use crate::events::{SystemAppearance, SystemAppearanceEvent};
use crate::state::{MOUSE_IDENTIFIER, PointerSnapshot, PointerState};
use crate::utils::dispatch_event::dispatch_event;
use crate::{nodes::Container, traits::*};

pub use self::global::*;
pub use self::input::{
    InputError, KeyInput, KeyboardModifiers, PointerAction, PointerButton, PointerInputReport,
    TouchPhase,
};
pub use self::render_output::{FrameOutput, RenderTarget};
pub use self::window_system::{
    ImeEvent, SurfaceMetrics, WindowSystem, WindowSystemError, WindowSystemEvent,
    WindowSystemResult,
};
pub use render::ExternalGraphicsContext;

pub type NodeLock = Arc<RwLock<Box<dyn Node>>>;
pub type NodeMap = Arc<DashMap<u32, NodeLock>>;
pub type NodeRef<'a> = Ref<'a, u32, NodeLock>;
pub type NodeFactory = Box<dyn Fn(Option<String>) -> Result<Box<dyn Node>> + Send + Sync>;
pub type PluginLock = Arc<Mutex<dyn Plugin>>;
pub type PluginRef<'a> = Ref<'a, String, PluginLock>;

pub struct Core {
    pub(crate) window_system: Arc<dyn WindowSystem>,
    pub(crate) graphics: ArcSwapOption<Graphics>,
    #[cfg(native)]
    pub(crate) graphics_thread:
        ArcSwapOption<(std::thread::JoinHandle<()>, std::thread::JoinHandle<()>)>,

    pub(crate) node_factories: DashMap<String, NodeFactory>,
    pub(crate) plugins: DashMap<String, PluginLock>,

    /// timer from program start
    pub instant: Instant,

    pub(crate) node_map: NodeMap,
    /// map for current pointer states, mouse event is stored in index -1 while touch events are stored in their identifier
    pub(crate) pointer_map: DashMap<i32, PointerState>,
    editable: EditableManager,

    pub(crate) window_state: ArcSwap<WindowState>,
    pub(crate) system_appearance: ArcSwap<SystemAppearance>,
    pub(crate) cursor_state: ArcSwap<MoyuCursor>,
    pub(crate) modifiers_state: ArcSwap<KeyboardModifiers>,

    /// Pause the rendering process, default is `false`
    pub(crate) is_paused: AtomicBool,

    /// Non-tree surface invalidation latch (initial frame, resize/DPI/resume, OS expose, snapshot).
    pub(crate) dirty: Arc<AtomicBool>,

    /// Whether the caller drives graphics instead of the engine's own graphic threads.
    /// Set by [`Core::init_graphics_on_device`].
    pub(crate) caller_driven_graphics: AtomicBool,

    /// Size of current surface, which means the size of the window on desktop platforms, the size of the canvas \
    /// on web platform, and the size of the screen on mobile platforms.
    pub(crate) surface_size: Arc<RwLock<SurfaceSize>>,
    /// Size of the logical stage coordinate space.
    /// Fixed when `stage_size` config is `Fixed(w, h)`, or dynamically tracks
    /// `surface_size` when configured as `StageSizeConfig::Auto`.
    pub(crate) stage_size: Arc<RwLock<SurfaceSize>>,
    pub(crate) stage_transform: Arc<RwLock<(f32, f32, f32)>>,
}

fn resolve_stage_size(config: StageSizeConfig, surface_size: &SurfaceSize) -> SurfaceSize {
    let (width, height) = config.resolve(surface_size.logical_size());
    SurfaceSize::new(width, height, surface_size.scale_factor())
}

/// Number of physical pixels one stage unit occupies on the given surface.
///
/// The stage is fitted into the surface uniformly (see
/// [`get_scale_and_translate`]), so the smaller of the two axis ratios
/// describes the actual display scale. Multi-resolution asset selection uses
/// this value as the target variant scale.
fn compute_asset_scale(surface: &SurfaceSize, stage: &SurfaceSize) -> f32 {
    let (surface_width, surface_height) = surface.logical_size();
    let (stage_width, stage_height) = stage.logical_size();
    let scale_factor = surface.scale_factor();

    let scale_x = surface_width * scale_factor / stage_width;
    let scale_y = surface_height * scale_factor / stage_height;

    scale_x.min(scale_y) as f32
}

impl Core {
    pub fn new(window_system: Arc<dyn WindowSystem>) -> Self {
        let env = get_engine_config();

        // store surface and stage size
        let metrics = window_system.surface_metrics();
        let mut physical_size = (metrics.physical_width, metrics.physical_height);

        if metrics.physical_width == 0 || metrics.physical_height == 0 {
            // for web, it is common to have zero size at the beginning
            // see: https://github.com/rust-windowing/winit/pull/2859
            // and https://github.com/rust-windowing/winit/pull/3502#issuecomment-1953234987
            #[cfg(not(web))]
            log::warn!(
                "Window size is zero (width: {}, height: {}), use initial surface size from config.",
                metrics.physical_width,
                metrics.physical_height
            );

            let logical_size = env.initial_surface_size.as_tuple();
            let scale_factor = metrics.scale_factor;
            physical_size = (
                (logical_size.0 as f64 * scale_factor) as u32,
                (logical_size.1 as f64 * scale_factor) as u32,
            );
        }

        let scale_factor = metrics.scale_factor;
        let surface_size =
            SurfaceSize::from_physical_size(physical_size.0, physical_size.1, scale_factor);

        let stage_size = resolve_stage_size(env.stage_size, &surface_size);
        let stage_logical = stage_size.logical_size_f32();
        let (scale, translate_x, translate_y) = get_scale_and_translate(
            stage_logical.0,
            stage_logical.1,
            surface_size.logical_size_f32().0,
            surface_size.logical_size_f32().1,
        );

        // The display ratio decides which variant file asset loading picks.
        let asset_scale = compute_asset_scale(&surface_size, &stage_size);
        moyu_resource::set_asset_scale(asset_scale);
        log::info!(
            "multi-resolution assets: {:?} (scales: {:?}, policy: {:?}), display ratio: {asset_scale:.3}",
            env.multi_res_assets,
            env.multi_res_asset_scales,
            env.multi_res_asset_policy,
        );

        let surface_size = Arc::new(RwLock::new(surface_size));
        let stage_size = Arc::new(RwLock::new(stage_size));
        let stage_transform = Arc::new(RwLock::new((scale, translate_x, translate_y)));

        // create root node
        let root_node = Container::new("Root Node".to_string());
        let root_node = root_node.into_node_lock();

        let node_map: NodeMap = Default::default();
        node_map.insert(0, root_node);

        let pointer_map: DashMap<i32, PointerState> = Default::default();
        // add mouse pointer which is always there
        pointer_map.insert(MOUSE_IDENTIFIER, PointerState::default());

        let dirty = Arc::new(AtomicBool::new(true));

        let editable = EditableManager::new(
            window_system.clone(),
            node_map.clone(),
            stage_transform.clone(),
        );

        let initial_appearance = SystemAppearance {
            theme: window_system.system_theme(),
            accent_color: window_system.system_accent_color(),
        };

        Self {
            window_system,
            graphics: ArcSwapOption::empty(),
            #[cfg(native)]
            graphics_thread: ArcSwapOption::empty(),

            node_factories: DashMap::new(),
            plugins: DashMap::new(),

            instant: Instant::now(),

            node_map,
            pointer_map,
            editable,

            window_state: ArcSwap::new(Arc::new(WindowState::Idle)),
            system_appearance: ArcSwap::new(Arc::new(initial_appearance)),
            cursor_state: ArcSwap::new(Arc::new(MoyuCursor::default())),
            modifiers_state: ArcSwap::new(Arc::new(KeyboardModifiers::default())),
            is_paused: AtomicBool::new(false),
            dirty,
            caller_driven_graphics: AtomicBool::new(false),

            surface_size,
            stage_size,
            stage_transform,
        }
    }
    pub fn register_node_type<T: Node + 'static>(&self, type_name: &str) {
        let factory = Box::new(|label: Option<String>| T::create_instance(label));
        self.node_factories.insert(type_name.to_string(), factory);
    }

    pub fn create_node_instance(
        &self,
        type_name: &str,
        label: Option<String>,
    ) -> Result<Box<dyn Node>> {
        if let Some(factory) = self.node_factories.get(type_name) {
            factory(label)
        } else {
            Err(anyhow::anyhow!("Unknown node type: {}", type_name))
        }
    }

    pub fn register_plugin(&self, name: &str, plugin: PluginLock) {
        if self.plugins.contains_key(name) {
            error!("There's already a plugin named '{}'.", name);
            return;
        }
        self.plugins.insert(name.to_owned(), plugin);
    }

    pub fn get_plugin(&self, name: &str) -> Option<PluginRef<'_>> {
        self.plugins.get(name)
    }

    /// The window system this core runs on.
    pub fn window_system(&self) -> &Arc<dyn WindowSystem> {
        &self.window_system
    }

    /// Move the window to the center of the screen. Only works on desktop platforms.
    pub fn move_to_center(&self) {
        if let Err(error) = self.window_system.move_to_center() {
            log::debug!("failed to move the window to center: {error}");
        }
    }

    /// Sync the engine surface size with the actual window size.
    pub fn sync_surface_size_with_window(&self, force_reconfigure: bool) {
        let metrics = self.window_system.surface_metrics();
        if metrics.physical_width == 0 || metrics.physical_height == 0 {
            return;
        }

        let surface_size = SurfaceSize::from_physical_size(
            metrics.physical_width,
            metrics.physical_height,
            metrics.scale_factor,
        );
        if force_reconfigure || self.surface_size() != surface_size {
            self.resize_stage(surface_size);
        }
    }

    /// Force the engine surface to reconfigure with the actual window size,
    /// then queue a surface recreation on the render thread. The forced
    /// reconfigure also schedules a Reconfigure command for the first frame
    /// after resume, which is needed to reliably re-establish the swapchain.
    pub fn reconfigure_surface_with_window(&self) {
        self.sync_surface_size_with_window(true);

        if let Some(graphics) = self.graphics.load().as_ref() {
            graphics.request_recreate_surface();
        }
    }

    /// Release platform render surfaces before Android destroys its SurfaceView.
    pub fn release_render_surface(&self) {
        if let Some(graphics) = self.graphics.load().as_ref() {
            graphics.release_surface();
        }
    }

    /// resize window, should be called in main thread
    pub fn resize_window(&self, logical_width: f64, logical_height: f64, factor: Option<f64>) {
        #[cfg(mobile)]
        {
            let _ = (logical_width, logical_height, factor);
            self.sync_surface_size_with_window(false);
        }

        #[cfg(web)]
        {
            // The page owns the size of the element the canvas is mounted in, and the canvas
            // fills it, so there is no requested size to honour. The observed canvas box
            // drives the surface instead. Ignoring the request keeps scripts that resize the
            // window from failing on the web.
            let _ = (logical_width, logical_height, factor);
        }

        #[cfg(desktop)]
        {
            if logical_width > 0. && logical_height > 0. {
                let factor =
                    factor.unwrap_or_else(|| self.window_system.surface_metrics().scale_factor);
                let surface_size = SurfaceSize::new(logical_width, logical_height, factor);
                self.resize_stage(surface_size);

                // The window saves and restores its previous state around the request.
                if let Err(error) = self
                    .window_system
                    .request_window_size(logical_width, logical_height)
                {
                    log::warn!("failed to resize the window: {error}");
                }
            }
        }
    }

    // reconfigure the surface everytime the window's size changes
    pub fn resize_stage(&self, new_size: SurfaceSize) {
        *(self.surface_size.write()) = new_size;

        let stage = resolve_stage_size(get_engine_config().stage_size, &new_size);
        *(self.stage_size.write()) = stage;
        let stage_size = stage.logical_size_f32();

        let (scale, translate_x, translate_y) = get_scale_and_translate(
            stage_size.0,
            stage_size.1,
            new_size.logical_size_f32().0,
            new_size.logical_size_f32().1,
        );

        *(self.stage_transform.write()) = (scale, translate_x, translate_y);

        // Only assets loaded after this point follow the new ratio.
        let asset_scale = compute_asset_scale(&new_size, &stage);
        moyu_resource::set_asset_scale(asset_scale);
        log::debug!("display ratio updated to {asset_scale:.3}");

        if let Some(graphics) = self.graphics.load().as_ref() {
            graphics.reconfigure_surface(new_size, stage);
            log::info!("Surface reconfigured with new size: {:?}", new_size);
        } else {
            log::warn!("No graphics instance found, skipping surface reconfiguration.");
        }
    }

    #[cfg(web)]
    pub async fn init_graphics(&self) -> Result<()> {
        let graphics = Graphics::init(
            self.window_system.clone(),
            &self.surface_size(),
            &self.stage_size(),
            self.node_map.clone(),
            self.dirty.clone(),
        )
        .await?;

        let graphics = Arc::new(graphics);
        self.graphics.store(Some(graphics.clone()));
        Ok(())
    }

    #[cfg(native)]
    pub fn init_graphics(&self) -> Result<()> {
        use anyhow::Context;
        let graphics = moyu_pal::task::block_on_without_runtime(Graphics::init(
            self.window_system.clone(),
            &self.surface_size(),
            &self.stage_size(),
            self.node_map.clone(),
            self.dirty.clone(),
        ))?;

        let graphics = Arc::new(graphics);
        // If the render thread cannot start, dropping the sender lets the update
        // thread exit without parking forever or holding the device alive.
        let (start, ready) = std::sync::mpsc::channel::<Arc<Graphics>>();
        let graphics_update_thread = std::thread::Builder::new()
            .name("Graphic Update".to_string())
            .spawn(move || {
                let Ok(update_graphics) = ready.recv() else {
                    return;
                };
                loop {
                    std::thread::park();
                    if let Err(err) = update_graphics.update() {
                        log::error!(
                            "Error occurs on graphic updating, terminate graphics thread: {:?}",
                            err
                        );
                        break;
                    }
                }
            })
            .context("Failed to start graphics update thread")?;

        let graphics2 = graphics.clone();
        let graphics_render_thread = std::thread::Builder::new()
            .name("Graphic Render".to_string())
            .spawn(move || {
                if let Err(err) = graphics2.render(true) {
                    log::error!(
                        "Error occurs on graphic rendering, terminate graphics thread: {:?}",
                        err
                    );
                } else {
                    log::error!("Graphics render thread exited unexpectedly.");
                }
            })
            .context("Failed to start graphics render thread")?;

        start
            .send(graphics.clone())
            .context("Graphics update thread stopped during startup")?;
        self.graphics.store(Some(graphics));
        self.graphics_thread.store(Some(Arc::new((
            graphics_update_thread,
            graphics_render_thread,
        ))));
        Ok(())
    }

    /// Initialize graphics on a device the caller provides, driving the frame loop from
    /// the caller's thread instead of the engine's graphic threads.
    ///
    /// A caller that shares its device with the engine — Godot bridges its Vulkan device
    /// — must also share its submission order: the engine renders on the caller's thread
    /// inside [`Core::render_frame_inline`], so its queue submissions never overlap the
    /// caller's own. The caller supplies the frame output on that same device.
    #[cfg(native)]
    pub fn init_graphics_on_device(&self, context: ExternalGraphicsContext) {
        let graphics = Graphics::from_parts(
            self.window_system.clone(),
            context.instance,
            context.device,
            context.queue,
            context.output,
            &self.surface_size(),
            &self.stage_size(),
            self.node_map.clone(),
            self.dirty.clone(),
        );

        self.graphics.store(Some(Arc::new(graphics)));
        self.caller_driven_graphics.store(true, Ordering::Relaxed);
    }

    /// Assemble and render one frame on the calling thread.
    ///
    /// Callers that own their frame loop call this right after submitting
    /// [`WindowSystemEvent::Frame`]. It is a no-op until graphics exists, so it may be
    /// called unconditionally.
    pub fn render_frame_inline(&self) -> anyhow::Result<()> {
        let Some(graphics) = self.graphics.load().as_ref().cloned() else {
            return Ok(());
        };

        graphics.update()?;
        graphics.render(false)?;
        Ok(())
    }

    /// get whole node map
    pub fn node_map(&self) -> &NodeMap {
        &self.node_map
    }

    /// get root node
    pub fn root_node<'a>(&'a self) -> NodeRef<'a> {
        self.node_map.get(&0).unwrap()
    }

    pub fn graphics(&self) -> Option<Arc<Graphics>> {
        self.graphics.load().as_ref().cloned()
    }

    pub fn editable(&self) -> &EditableManager {
        &self.editable
    }

    pub fn surface_size(&self) -> SurfaceSize {
        *self.surface_size.read()
    }

    /// get current surface size
    pub fn stage_size(&self) -> SurfaceSize {
        *self.stage_size.read()
    }

    /// Whether rendering is paused.
    pub fn is_paused(&self) -> bool {
        self.is_paused.load(Ordering::Relaxed)
    }

    pub fn mark_dirty(&self) {
        self.dirty.store(true, Ordering::Release);
    }

    /// What pointers are doing right now, as node ids only.
    ///
    /// Pointer state lives on the engine thread, so a caller on another thread reads a
    /// snapshot of it rather than a live view.
    pub fn pointer_snapshot(&self) -> PointerSnapshot {
        let hover_node_id = self.pointer_map.get(&MOUSE_IDENTIFIER).and_then(|state| {
            state
                .current_target
                .as_ref()
                .map(|target| *target.node.read().base().id())
        });

        let mut pressed_node_ids = Vec::new();

        for state in self.pointer_map.iter() {
            pressed_node_ids.extend(state.touch_down_id);
            pressed_node_ids.extend(
                state
                    .mouse_downs
                    .iter()
                    .flatten()
                    .map(|press| press.node_id),
            );
        }

        pressed_node_ids.sort_unstable();
        pressed_node_ids.dedup();

        PointerSnapshot {
            hover_node_id,
            pressed_node_ids,
        }
    }

    pub fn get_window_state(&self) -> WindowState {
        **self.window_state.load()
    }

    /// Snapshot of the cached operating system appearance (theme and accent color).
    pub fn system_appearance(&self) -> SystemAppearance {
        self.system_appearance.load().as_ref().clone()
    }

    /// Re-query the window system for OS theme and accent color, dispatching
    /// `systemAppearanceChanged` when the value differs from the cached snapshot.
    pub fn refresh_system_appearance(&self) {
        let next = SystemAppearance {
            theme: self.window_system.system_theme(),
            accent_color: self.window_system.system_accent_color(),
        };
        self.update_system_appearance(next);
    }

    pub(crate) fn update_system_appearance(&self, next: SystemAppearance) {
        let prev = self.system_appearance.swap(Arc::new(next.clone()));
        if *prev != next {
            dispatch_event(SystemAppearanceEvent::from(next));
        }
    }

    /// set window state, should be called in main thread
    pub fn set_window_state(&self, state: WindowState) {
        // get current focus state since focus may lost after state changes.
        let has_focus = self.window_system.has_focus();

        if let Err(error) = self.window_system.set_window_state(state) {
            log::warn!("failed to set window state: {error}");
        }

        // restore focus state
        if has_focus && state != WindowState::Minimized {
            self.window_system.focus_window();
        }

        self.window_state.store(Arc::new(state));
    }

    #[inline]
    fn set_cursor(&self, cursor: MoyuCursor) {
        let prev_cursor = self.cursor_state.swap(Arc::new(cursor));

        if *prev_cursor != cursor {
            debug!("set cursor to {}", cursor.name());
            self.window_system.set_cursor(cursor);
        }
    }

    /// Hand the project's cursor images to the window system, replacing the current set.
    ///
    /// Called after loading at startup and by the `setCustomCursors` system command. The
    /// window system keeps them from then on, so the engine does not need to stay in the
    /// path between a node's `cursor` property and the platform call.
    pub fn set_custom_cursors(&self, cursors: HashMap<CursorIcon, Arc<CursorImage>>) {
        self.window_system.set_custom_cursors(cursors);
    }

    /// Ask the window system to end the session.
    pub fn quit(&self) {
        self.window_system.request_quit();
    }
}

#[cfg(test)]
mod stage_size_tests {
    use super::*;

    #[test]
    fn auto_stage_size_tracks_surface_and_preserves_dpi_asset_scale() {
        let surface = SurfaceSize::from_physical_size(2400, 1500, 1.5);
        let stage = resolve_stage_size(StageSizeConfig::Auto, &surface);
        assert_eq!(stage, surface);
        assert_eq!(stage.logical_size(), (1600.0, 1000.0));
        assert!((compute_asset_scale(&surface, &stage) - 1.5).abs() < 1e-4);
    }

    #[test]
    fn fixed_stage_size_keeps_configured_dimensions_with_surface_dpi() {
        let surface = SurfaceSize::from_physical_size(2560, 1440, 2.0);
        let fixed = StageSizeConfig::Fixed("1920x1080".parse().unwrap());
        let stage = resolve_stage_size(fixed, &surface);
        assert_eq!(stage.logical_size(), (1920.0, 1080.0));
        assert_eq!(stage.scale_factor(), 2.0);
        assert!((compute_asset_scale(&surface, &stage) - (2560.0 / 1920.0)).abs() < 1e-4);
    }
}
