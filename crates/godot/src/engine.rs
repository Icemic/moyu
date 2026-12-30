//! The engine node: one Moyu runtime inside a Godot process.
//!
//! Add a `MoyuEngine` node to a scene and it starts the engine on `_ready`, feeds it a
//! frame every `_process` and takes the finished frames as a texture. The scene decides
//! where that texture goes: a `TextureRect` for a 2D layout, a `MeshInstance3D` material
//! for a picture inside a 3D scene.
//!
//! Only one engine runs per process: the singletons behind it (the core, the loaded
//! configuration, the script runtime) are set once and have no reset path, so a second
//! node reports an error instead of starting a half-working instance, and so does a node
//! that enters the tree again after a shutdown.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use godot::classes::control::{FocusMode, MouseFilter};
use godot::classes::display_server::{CursorShape, MouseMode};
use godot::classes::notify::NodeNotification;
use godot::classes::{
    Control, DisplayServer, Engine, InputEvent, InputEventKey, InputEventMouse, InputEventMouseButton,
    InputEventMouseMotion, InputEventScreenDrag, InputEventScreenTouch, Node, Os, ProjectSettings,
    RenderingServer, SceneTree, Texture2D, XrServer,
};
use godot::global::{Key, MouseButton as GodotMouseButton};
use godot::obj::Singleton;
use godot::prelude::*;

use moyu_core::base::{MoyuCursor, SurfaceSize};
use moyu_core::core::{
    Core, ExternalGraphicsContext, ImeEvent, KeyInput, KeyboardModifiers, PointerButton, TouchPhase,
    WindowSystem, WindowSystemEvent, set_core,
};
use moyu_core::events::{KeyboardEventKind, KeyboardLocation, SystemTheme, WheelEventDeltaMode};
use moyu_pal::visible_hand::VisibleHand;
use tokio::runtime::Handle;

use crate::bridge::Bridge;
use crate::handles;
use crate::output::Output;
use crate::window_system::{GodotWindowSystem, WindowCommand};

/// States of [`ENGINE_STATE`], the claim every engine node contends for.
const STATE_IDLE: u8 = 0;
const STATE_RUNNING: u8 = 1;
const STATE_STOPPED: u8 = 2;

static ENGINE_STATE: AtomicU8 = AtomicU8::new(STATE_IDLE);

/// The engine node.
#[derive(GodotClass)]
#[class(base = Node)]
pub struct MoyuEngine {
    base: Base<Node>,

    /// The project to run: its `index.json`, or the directory that holds it. Empty uses
    /// the default location — `res://moyu-project` in the editor, a `moyu-project`
    /// folder next to the game executable in an exported build. A `res://` path is
    /// globalized, which only works while the project is on disk (editor and debug
    /// builds); anything else is taken as a file system path.
    #[export]
    project_path: GString,

    /// Resolution the engine renders at, in pixels. Zero means the engine renders at
    /// the size the picture is displayed at, which keeps it sharp when the window is
    /// resized; a non-zero size renders at exactly that resolution and lets the scene
    /// scale the result.
    #[export]
    output_size: Vector2i,

    /// Where the engine's picture appears on screen, in viewport pixels. Input positions
    /// are mapped through this rectangle into stage coordinates. A zero size means the
    /// whole viewport.
    #[export]
    stage_rect: Rect2,

    /// Whether frames are fed to the engine. A paused engine stops rendering and leaves
    /// its last frame on screen.
    #[export]
    paused: bool,

    session: Option<Session>,
    /// Whether a start has been attempted; a failed start is not retried every frame.
    started: bool,
    /// Whether the scene has been told that the texture is ready.
    announced: bool,
    /// Set when the texture becomes usable. The signal is emitted once the session is
    /// back in the node, because handlers call `get_texture()` and `frame_count()`.
    output_ready_pending: bool,
    /// Set when the engine asked to quit. Emitted once the session is back in the node for
    /// the same reason as `output_ready_pending`.
    quit_requested_pending: bool,
    /// The scene tree whose quit handling the node took over, with the value to put back
    /// when the engine stops. A window close goes through the engine while it runs.
    quit_takeover: Option<(Gd<SceneTree>, bool)>,

    /// Physical pixels of the active target, not the pending resize request.
    surface_physical: Vector2i,

    /// Cursor the engine asked for, re-applied every frame.
    cursor_shape: Option<CursorShape>,
    /// Whether the engine asked for a hidden cursor; it overrides the shape.
    cursor_hidden: bool,
    /// A control covering the engine's picture that carries the cursor shape.
    ///
    /// Godot picks the cursor shape from the control under the pointer while it dispatches
    /// input — once per event, after `_process` — so a control that always reports the
    /// shape the engine asked for makes Godot's own choice the right one, instead of the
    /// engine fighting it after every event.
    cursor_area: Option<Gd<Control>>,
    /// A preedit was seen; its result may arrive with non-empty keycodes.
    ime_composing: bool,
    /// Characters delivered after preedit cleared, until the input batch ends.
    ime_commit: Option<String>,
}

/// Fields drop in declaration order. Stop workers while the VM, globals and the
/// main thread's GPU references are still alive, even if a session is abandoned.
struct Session {
    _runtime: tokio::runtime::Runtime,
    _script: moyu_app::ScriptRuntime,
    _core_handle: VisibleHand<Arc<Core>>,
    core: Arc<Core>,
    window_system: Arc<GodotWindowSystem>,
    // Release the borrowed images after Core, while the bridge is still alive.
    output: Output,
    _bridge: Bridge,
    _async_handle: VisibleHand<Arc<Handle>>,

    frames: u64,
}

#[godot_api]
impl MoyuEngine {
    /// Emitted once Godot's bindings reference the engine's texture. Consumers take the
    /// texture from here on; before that it renders as Godot's placeholder.
    #[signal]
    fn output_ready();

    /// Emitted before the engine's texture is unregistered, so consumers can let go of
    /// it. Anything still holding the texture when the engine node leaves the tree must
    /// drop it here.
    #[signal]
    fn output_released();

    /// The project asked to quit. What that means is the scene's decision: quitting the
    /// scene tree, returning to a menu, or saving first.
    #[signal]
    fn quit_requested();

    /// The engine could not start, with the reason. A scene that handles this decides what
    /// happens next; a scene that ignores it leaves the report to the node, which shows the
    /// reason in an alert and ends the game.
    #[signal]
    fn start_failed(reason: GString);

    /// The texture to draw in 2D. `null` until the engine has started.
    #[func]
    fn get_texture(&self) -> Option<Gd<Texture2D>> {
        self.session
            .as_ref()
            .map(|session| session.output.texture())
    }

    /// Godot selects the sRGB view of the same RD texture for material albedo.
    #[func]
    fn get_texture_srgb(&self) -> Option<Gd<Texture2D>> {
        self.get_texture()
    }

    /// Frames the engine has rendered since it started, for liveness checks.
    #[func]
    fn frame_count(&self) -> i64 {
        self.session
            .as_ref()
            .map(|session| session.frames as i64)
            .unwrap_or(0)
    }

    /// Whether the engine is running.
    #[func]
    fn is_running(&self) -> bool {
        self.session.is_some()
    }

    /// Finish the IME result before the next input action or idle maintenance.
    #[func]
    fn _flush_ime_commit(&mut self) {
        if let Some(text) = self.ime_commit.take()
            && let Some(session) = self.session.as_ref()
        {
            session.core.handle_window_system_event(WindowSystemEvent::Ime {
                event: ImeEvent::Commit(text),
            });
        }
    }
}

#[godot_api]
impl INode for MoyuEngine {
    fn init(base: Base<Node>) -> Self {
        Self {
            base,
            project_path: GString::new(),
            output_size: Vector2i::new(1920, 1080),
            stage_rect: Rect2::new(Vector2::ZERO, Vector2::ZERO),
            paused: false,
            session: None,
            started: false,
            announced: false,
            output_ready_pending: false,
            quit_requested_pending: false,
            quit_takeover: None,
            surface_physical: Vector2i::ZERO,
            cursor_shape: None,
            cursor_hidden: false,
            cursor_area: None,
            ime_composing: false,
            ime_commit: None,
        }
    }

    fn ready(&mut self) {
        // The start waits for the first frame: children are made ready before their
        // scene, so `project_path` and the rest of the node's settings only hold what
        // the scene configured once its own `_ready` has run.
        log::info!("moyu engine node ready; starting on the first frame");
    }

    fn process(&mut self, _delta: f64) {
        if !self.started {
            self.started = true;
            let project_path = self.project_path.clone();
            match self.start(&project_path) {
                Ok(session) => {
                    self.session = Some(session);
                    log::info!("moyu engine started");
                }
                Err(reason) => {
                    godot_error!("the moyu engine could not start: {reason}");
                    self.report_start_failure(&reason);
                }
            }
            return;
        }

        self._flush_ime_commit();

        // The session is taken out for the duration of the frame, so the node's own
        // settings can be read while the session is borrowed mutably.
        let Some(mut session) = self.session.take() else {
            return;
        };
        self.step(&mut session);
        self.session = Some(session);

        // The signals go out only now that the session is back: a handler reads the
        // texture, the frame count and the run state through the node, and all three are
        // empty while the session is out of it.
        if self.output_ready_pending {
            self.output_ready_pending = false;
            self.base_mut().emit_signal("output_ready", &[]);
        }
        if self.quit_requested_pending {
            self.quit_requested_pending = false;
            self.base_mut().emit_signal("quit_requested", &[]);
        }
    }

    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        if let Some(commit) = self.ime_commit.as_mut() {
            // The first result may retain the candidate-selection keycode. Subsequent
            // characters have no logical key; a regular key starts the next action.
            if let Ok(key) = event.clone().try_cast::<InputEventKey>()
                && !key.is_ctrl_pressed() && !key.is_alt_pressed() && !key.is_meta_pressed()
                && let Some(text) = text_of(&key).filter(|text| !text.chars().any(char::is_control))
                && (commit.is_empty() || matches!(key.get_keycode(), Key::NONE | Key::UNKNOWN))
            {
                commit.push_str(&text);
                return;
            }
            self._flush_ime_commit();
        }
        let Some(session) = self.session.take() else {
            return;
        };

        for window_event in self.translate_input(&event) {
            session.core.handle_window_system_event(window_event);
        }

        self.session = Some(session);

        // The engine may have changed the cursor while handling this event, and Godot has
        // already made its own choice for it. Syncing here is what puts the engine's choice
        // on screen for the frame that is about to be drawn.
        self.sync_cursor();
    }

    /// Forward IME composition text to the engine.
    ///
    /// Godot reports composition through a notification rather than an input event, and
    /// the text itself comes from `DisplayServer`. The committed text arrives separately
    /// as key events, so only the composition state is forwarded here.
    fn on_notification(&mut self, what: NodeNotification) {
        match what {
            NodeNotification::OS_IME_UPDATE => self.forward_ime_composition(),
            NodeNotification::WM_CLOSE_REQUEST => self.handle_close_request(),
            _ => {}
        }
    }

    fn exit_tree(&mut self) {
        // The scene tree decides on its own about window closes again.
        if let Some((mut tree, previous)) = self.quit_takeover.take() {
            tree.set_auto_accept_quit(previous);
        }

        if let Some(mut session) = self.session.take() {
            ENGINE_STATE.store(STATE_STOPPED, Ordering::SeqCst);

            self.base_mut().emit_signal("output_released", &[]);
            session.output.unbind();
        } else {
            return;
        }

        log::info!("moyu engine stopped");
    }
}

impl MoyuEngine {
    /// Forward IME composition text to the engine.
    ///
    /// Godot reports composition through a notification rather than an input event, and the
    /// text itself comes from `DisplayServer`. The committed text arrives separately as key
    /// events, so only the composition state is forwarded here.
    fn forward_ime_composition(&mut self) {
        if self.session.is_none() {
            return;
        }

        let display = DisplayServer::singleton();
        let text = display.ime_get_text().to_string();
        let selection = display.ime_get_selection();
        if !text.is_empty() {
            self._flush_ime_commit();
            self.ime_composing = true;
        } else if std::mem::take(&mut self.ime_composing) {
            // Godot sends the result as Unicode key events after clearing preedit.
            // Finish this batch during idle, including cancellation with no result.
            self.ime_commit = Some(String::new());
            self.base_mut().call_deferred("_flush_ime_commit", &[]);
        }
        // Godot reports a character position and length; the editor expects UTF-8 offsets.
        // A selection-only change must reach the editor even when the text is unchanged.
        let cursor = (selection.x >= 0 && selection.y >= 0).then(|| {
            let mut chars = text.chars();
            let start: usize = chars.by_ref().take(selection.x as usize).map(char::len_utf8).sum();
            let length: usize = chars.take(selection.y as usize).map(char::len_utf8).sum();
            (start, start + length)
        });
        self.session.as_ref().unwrap().core
            .handle_window_system_event(WindowSystemEvent::ImePreedit { text, cursor });
    }

    /// Hand the window close to the project before the window goes away.
    ///
    /// The scene tree's own quit is deferred while the engine runs (see [`Self::take_over_quit`]),
    /// so this is what happens when the window close button is pressed: the project gets a
    /// `beforeunload` event first, and a project that wants to quit asks for it through the
    /// `system` plugin, which arrives back here as `quit_requested`.
    fn handle_close_request(&self) {
        let Some(session) = self.session.as_ref() else {
            // Nothing is running to ask, so the window closes the usual way.
            if let Some(mut tree) = self.base().get_tree_or_null() {
                tree.quit();
            }
            return;
        };

        log::debug!("window close requested");
        session
            .core
            .handle_window_system_event(WindowSystemEvent::CloseRequested);
    }

    /// One frame: apply what the engine asked for, render, and follow the frame texture.
    fn step(&mut self, session: &mut Session) {
        session.output.poll();
        self.apply_window_commands(session);
        self.report_focus(session);

        if !self.paused {
            self.apply_pending_resize(session);
            if !session.output.has_target() {
                return;
            }
            session.core.handle_window_system_event(WindowSystemEvent::Idle);
            session
                .core
                .handle_window_system_event(WindowSystemEvent::Frame);

            if let Err(error) = session.core.render_frame_inline() {
                godot_error!("rendering a frame failed: {error}");
                self.paused = true;
                return;
            }

            let frames = session.core.graphics().unwrap().frame();
            if frames != session.frames {
                session.frames = frames;
                session.output.publish();
            }
        }

        // The frames only become visible once Godot's bindings reference the texture.
        if !self.announced && session.frames > 0 && session.output.bound() {
            self.announced = true;
            self.output_ready_pending = true;
        }

        // Godot re-applies the cursor shape on every input event, from the control under the
        // pointer, and that happens after `_process`. Keeping both the area and the shape in
        // sync here is what makes the engine's choice the one that is drawn.
        self.sync_cursor();
    }

    /// Keep the cursor the engine asked for on screen.
    ///
    /// The area control reports the shape to Godot, which uses it while dispatching input;
    /// the direct call covers the changes that happen outside an input turn, and the
    /// comparison keeps the steady case free of platform calls.
    fn sync_cursor(&mut self) {
        let origin = self.stage_origin();
        let picture = self.picture_size();
        if let Some(area) = self.cursor_area.as_mut() {
            area.set_position(origin);
            area.set_size(picture);
            if let Some(shape) = self.cursor_shape {
                area.set_default_cursor_shape(control_cursor_shape(shape));
            }
        }

        let Some(shape) = self.cursor_shape else {
            return;
        };
        if self.cursor_hidden {
            return;
        }

        let mut display = DisplayServer::singleton();
        let current = display.cursor_get_shape();
        if current != shape {
            log::debug!("[cursor] {current:?} -> {shape:?}");
            display.cursor_set_shape(shape);
        }
    }

    /// Bring the engine up on Godot's device.
    fn start(&mut self, project_path: &GString) -> Result<Session, String> {
        if ENGINE_STATE
            .compare_exchange(STATE_IDLE, STATE_RUNNING, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            // The claim belongs to whoever holds it; this node never took it.
            return Err(match ENGINE_STATE.load(Ordering::SeqCst) {
                STATE_RUNNING => "this process already runs a moyu engine".to_string(),
                _ => "the moyu engine cannot be started again after it stopped".to_string(),
            });
        }

        match self.start_claimed(project_path) {
            Ok(session) => Ok(session),
            Err(reason) => {
                // The engine's process-wide state — the configuration, the core, the data
                // directory — is set up once and has no reset path, so a start that failed
                // halfway leaves the engine unusable rather than half-working. Keeping the
                // claim stops a later node from taking that state on again.
                ENGINE_STATE.store(STATE_STOPPED, Ordering::SeqCst);
                Err(reason)
            }
        }
    }

    /// Start the engine, the claim for it already taken.
    fn start_claimed(&mut self, project_path: &GString) -> Result<Session, String> {
        self.check_rendering_setup()?;

        let rd = RenderingServer::singleton()
            .get_rendering_device()
            .ok_or("Godot has no Vulkan rendering device")?;
        let raw = handles::query(&rd)?;

        // Locals drop in reverse declaration order on startup failure. Keep the
        // installed handle alive until the runtime has stopped, even on config errors.
        let async_handle;
        let startup_runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("moyu-async")
            .build()
            .map_err(|error| format!("could not start the async runtime: {error}"))?;

        async_handle = {
            let _guard = startup_runtime.enter();
            moyu_pal::platform::setup()
        };
        moyu_core::setup();
        // The host owns log persistence; do not create a second desktop log file.
        moyu_pal::logger::setup(moyu_debugger::create_logger, false);

        // The engine keeps saves and global data in a directory of its own; a Godot game
        // expects them under `user://`, so the engine is pointed there.
        let data_dir = std::path::Path::new(&Os::singleton().get_user_data_dir().to_string())
            .join("moyu");
        log::info!("moyu data directory: {}", data_dir.display());
        moyu_pal::dir::set_appdata_root(data_dir)
            .expect("the moyu data directory is set once per process");

        // The engine reads its configuration before anything else exists, and a caller that
        // already knows where the project lives loads it directly.
        let entry = resolve_entry(&project_path.to_string());
        startup_runtime.block_on(moyu_pal::config::setup_with_entry(&entry, None))?;

        let bridge = Bridge::open(&raw).map_err(|error| format!("bridging the device: {error}"))?;

        let surface = self.desired_surface();
        let physical = surface.physical_size();
        self.surface_physical = Vector2i::new(physical.0 as i32, physical.1 as i32);
        let output = Output::create(rd, &bridge.device, surface)?;

        let window_system = Arc::new(GodotWindowSystem::new(physical, surface.scale_factor(), system_theme()));
        let core = Arc::new(Core::new(window_system.clone()));
        let core_handle = set_core(core.clone());

        // From here on workers can borrow the core and device. Move the runtime
        // last so rollback stops them before releasing the script and core.
        let script;
        let runtime = startup_runtime;

        // The debug bridge answers requests about the core, so it starts once the core exists.
        moyu_debugger::start();

        core.init_graphics_on_device(ExternalGraphicsContext {
            instance: bridge.instance(),
            device: bridge.device.clone(),
            queue: bridge.queue.clone(),
            output: output.target(),
        });
        moyu_app::register_builtins(&core);

        runtime.block_on(moyu_app::register_plugins(&core));

        // The project script runs here, so the scene it builds exists before the first
        // frame is drawn.
        script = moyu_app::load_user_script(&core, || {})
            .map_err(|error| format!("loading the project script: {error}"))?;

        // The cursor area is a plain control that passes input through: it exists so Godot
        // has a control to take the cursor shape from while it dispatches input.
        let mut cursor_area = Control::new_alloc();
        cursor_area.set_mouse_filter(MouseFilter::PASS);
        cursor_area.set_focus_mode(FocusMode::NONE);
        self.base_mut().add_child(&cursor_area);
        self.cursor_area = Some(cursor_area);

        self.take_over_quit();
        moyu_app::announce_ready(core.clone(), true);

        Ok(Session {
            _runtime: runtime,
            _script: script,
            _core_handle: core_handle,
            core,
            window_system,
            output,
            _bridge: bridge,
            _async_handle: async_handle,
            frames: 0,
        })
    }

    /// Refuse setups this extension cannot work with, with a message that names the fix.
    fn check_rendering_setup(&self) -> Result<(), String> {
        // The bridge relies on this build's device creation policy, not just its ABI.
        let version = Engine::singleton().get_version_info();
        let field = |key: &str| version.get(key).and_then(|v| v.try_to::<GString>().ok());
        if !cfg!(all(windows, target_arch = "x86_64"))
            || version.get("hex").and_then(|v| v.try_to::<i64>().ok()) != Some(0x040702)
            || field("status") != Some("stable".into())
            || field("build") != Some("official".into())
            || field("hash") != Some("ed1daf0bf001b61586d9930840f2f1394092c079".into())
        {
            return Err("the Vulkan bridge requires official Godot 4.7.2 stable for Windows x86_64".into());
        }

        // Command-line overrides can leave the project thread setting unchanged.
        let os = Os::singleton();
        let server = RenderingServer::singleton();
        if os.get_thread_caller_id() != os.get_main_thread_id() || !server.is_on_render_thread() {
            return Err("Moyu requires Godot to render on the main thread".into());
        }
        let driver = server.get_current_rendering_driver_name();
        let method = server.get_current_rendering_method();
        if driver != "vulkan" || method != "forward_plus" {
            return Err(format!("Forward+ on Vulkan is required, got {method} on {driver}"));
        }

        // OpenXR can replace Vulkan instance and device creation via VulkanHooks.
        // Godot consumes --xr-mode before exposing OS.get_cmdline_args().
        let mut args = std::env::args_os().take_while(|arg| arg != "--" && arg != "++");
        while let Some(arg) = args.next() {
            if arg == "--xr-mode" && !args.next().is_some_and(|mode| mode == "off") {
                return Err("the Vulkan bridge does not support XR mode overrides".into());
            }
        }
        let xr = XrServer::singleton();
        if ProjectSettings::singleton()
            .get_setting_with_override("xr/openxr/enabled")
            .try_to::<bool>().ok() != Some(false)
            || (0..xr.get_interface_count()).any(|i| xr.get_interface(i).is_some_and(|x| x.is_initialized()))
        {
            return Err("the Vulkan bridge requires a non-XR project".into());
        }

        Ok(())
    }

    /// Activate the last prepared image and pipeline the newest request behind it.
    fn apply_pending_resize(&mut self, session: &mut Session) {
        if let Some(surface) = session.output.activate()
            && surface != session.core.surface_size()
        {
            let (width, height) = surface.physical_size();
            let scale_factor = surface.scale_factor();
            self.surface_physical = Vector2i::new(width as i32, height as i32);
            session.window_system.set_size((width, height), scale_factor);
            session.core.handle_window_system_event(WindowSystemEvent::Resized {
                physical_width: width,
                physical_height: height,
                scale_factor,
            });
            log::info!("engine surface: {width}x{height} px at {scale_factor:.2}x");
        }

        let wanted = self.desired_surface();
        if wanted != session.core.surface_size()
            && let Err(error) = session.output.prepare(wanted)
        {
            log::warn!("keeping the current Godot output: {error}");
        }
    }

    /// The surface the engine should render at, in pixels, or the pinned `output_size`.
    ///
    /// Use the viewport's screen scale so letterboxing does not count toward the picture size.
    fn desired_surface(&self) -> SurfaceSize {
        let pixels = if self.output_size.x > 0 && self.output_size.y > 0 {
            self.output_size
        } else {
            let scale = self.base().get_viewport().map_or(Vector2::ONE, |viewport| {
                viewport.get_screen_transform().scale()
            });
            let size = self.picture_size() * scale;
            Vector2i::new(size.x.round() as i32, size.y.round() as i32)
        };
        // The viewport scale is already included in the physical dimensions.
        SurfaceSize::from_physical_size(pixels.x.max(1) as u32, pixels.y.max(1) as u32, 1.0)
    }

    /// Apply what the engine asked the window to do. Godot's window API only runs on the
    /// main thread, which is where this is called from.
    fn apply_window_commands(&mut self, session: &mut Session) {
        let commands = session.window_system.take_commands();
        if commands.is_empty() {
            return;
        }

        for command in commands {
            match command {
                WindowCommand::SetTitle(title) => {
                    DisplayServer::singleton().window_set_title(&title);
                }
                WindowCommand::StartDragWindow => {
                    DisplayServer::singleton().window_start_drag();
                }
                WindowCommand::SetCursor(cursor) => {
                    let mut display = DisplayServer::singleton();
                    match cursor {
                        MoyuCursor::Hidden => {
                            if !self.cursor_hidden {
                                display.mouse_set_mode(MouseMode::HIDDEN);
                                self.cursor_hidden = true;
                            }
                            self.cursor_shape = None;
                        }
                        MoyuCursor::Visible(_) => {
                            if self.cursor_hidden {
                                display.mouse_set_mode(MouseMode::VISIBLE);
                                self.cursor_hidden = false;
                            }
                            let shape = cursor_shape(cursor.name());
                            self.cursor_shape = Some(shape);
                            display.cursor_set_shape(shape);
                        }
                    }
                }
                WindowCommand::SetImeAllowed(allowed) => {
                    if !allowed {
                        self.ime_composing = false;
                        self.ime_commit = None;
                    }
                    DisplayServer::singleton().window_set_ime_active(allowed);
                }
                WindowCommand::SetImeCursorArea {
                    x,
                    y,
                    width,
                    height,
                } => {
                    // The caret area arrives in engine surface pixels and has to become a
                    // viewport position before Godot can place the candidate window.
                    let center = self.surface_to_design(Vector2::new(
                        (x + width as i32 / 2) as f32,
                        (y + height as i32) as f32,
                    ));
                    DisplayServer::singleton().window_set_ime_position(Vector2i::new(
                        center.x as i32,
                        center.y as i32,
                    ));
                }
                WindowCommand::RequestQuit => {
                    self.quit_requested_pending = true;
                }
            }
        }
    }

    /// Take the window close decision over from the scene tree.
    ///
    /// Godot ends the game as soon as the window close button is pressed, which drops the
    /// project before it can react — the windowed runtime instead hands the close to the
    /// project as a `beforeunload` event first. Deferring the tree's own quit is what gives
    /// the project that turn; it still quits by asking through the `system` plugin, which
    /// arrives here as `quit_requested`, and the scene does the rest. The previous setting
    /// is restored when the engine stops.
    fn take_over_quit(&mut self) {
        let Some(mut tree) = self.base().get_tree_or_null() else {
            return;
        };

        let previous = tree.is_auto_accept_quit();
        tree.set_auto_accept_quit(false);
        self.quit_takeover = Some((tree, previous));
    }

    /// Tell the scene why the engine is not running.
    ///
    /// A scene that handles `start_failed` decides what happens next. Without a handler the
    /// node reports the reason the way the windowed runtime does — a modal alert — and ends
    /// the game, so a project that cannot start is not a window with nothing in it.
    ///
    /// The alert is deferred and is not bound to this node. Showing it runs a nested event
    /// loop, which renders frames, and a frame borrows this node for the whole of `process`:
    /// showing it from there panics on the borrow, and showing it from a deferred method of
    /// this node has the same problem one call down. A scene tree timer runs a plain callable
    /// on the next frame instead, which nothing else can borrow.
    fn report_start_failure(&mut self, reason: &str) {
        let reason = GString::from(reason);
        self.base_mut()
            .emit_signal("start_failed", &[reason.to_variant()]);
        if self.base().has_connections("start_failed") {
            return;
        }

        let Some(mut tree) = self.base().get_tree_or_null() else {
            godot_error!("the engine could not start and there is no scene tree to report it in");
            return;
        };

        let alert_text = reason.clone();
        let mut quitting_tree = tree.clone();
        let timer = tree.create_timer(0.0);
        timer.signals().timeout().connect(move || {
            log::info!("the engine could not start, reporting it: {alert_text}");
            Os::singleton()
                .alert_ex(&alert_text)
                .title("Fatal Error")
                .done();
            quitting_tree.quit();
        });
    }

    /// Keep the engine's notion of input focus in step with the window's.
    fn report_focus(&mut self, session: &mut Session) {
        let focused = DisplayServer::singleton().window_is_focused();
        if focused == session.window_system.has_focus() {
            return;
        }

        if focused {
            session.window_system.set_theme(system_theme());
        } else {
            self.ime_composing = false;
            self.ime_commit = None;
        }
        session.window_system.set_focused(focused);
        session
            .core
            .handle_window_system_event(WindowSystemEvent::Focused(focused));
    }

    /// Where the engine's picture starts, in viewport (design) coordinates.
    fn stage_origin(&self) -> Vector2 {
        if self.stage_rect.size == Vector2::ZERO {
            Vector2::ZERO
        } else {
            self.stage_rect.position
        }
    }

    /// The size the engine's picture covers, in viewport (design) coordinates.
    fn picture_size(&self) -> Vector2 {
        if self.stage_rect.size == Vector2::ZERO {
            self.base()
                .get_viewport()
                .map(|viewport| viewport.get_visible_rect().size)
                .unwrap_or(Vector2::new(1280.0, 720.0))
        } else {
            self.stage_rect.size
        }
    }

    /// Map a viewport (design) position onto the engine's surface pixels.
    fn map_position(&self, position: Vector2) -> (f64, f64) {
        let origin = self.stage_origin();
        let picture = self.picture_size();
        let scale = Vector2::new(
            self.surface_physical.x as f32 / picture.x,
            self.surface_physical.y as f32 / picture.y,
        );

        (
            ((position.x - origin.x) * scale.x) as f64,
            ((position.y - origin.y) * scale.y) as f64,
        )
    }

    /// Map a point of the engine's surface back onto viewport (design) coordinates.
    fn surface_to_design(&self, position: Vector2) -> Vector2 {
        let origin = self.stage_origin();
        let picture = self.picture_size();
        let scale = Vector2::new(
            picture.x / self.surface_physical.x as f32,
            picture.y / self.surface_physical.y as f32,
        );

        origin + Vector2::new(position.x * scale.x, position.y * scale.y)
    }

    /// Translate a Godot input event into the engine's window system events.
    fn translate_input(&self, event: &Gd<InputEvent>) -> Vec<WindowSystemEvent> {
        let mut events = Vec::new();

        // Moyu already generates mouse compatibility events from the original touch.
        if event.get_device() == InputEvent::DEVICE_ID_EMULATION && event.is_dynamic_class_of::<InputEventMouse>() {
            return events;
        }

        if let Ok(motion) = event.clone().try_cast::<InputEventMouseMotion>() {
            let (x, y) = self.map_position(motion.get_position());
            events.push(WindowSystemEvent::CursorMoved {
                physical_x: x,
                physical_y: y,
            });
            return events;
        }

        if let Ok(button) = event.clone().try_cast::<InputEventMouseButton>() {
            let (x, y) = self.map_position(button.get_position());
            let pressed = button.is_pressed();
            let echo = button.is_echo();

            // The engine reads the pointer position from the motion that precedes the
            // press, and Godot does not always send one, so it is sent here.
            events.push(WindowSystemEvent::CursorMoved {
                physical_x: x,
                physical_y: y,
            });

            match button.get_button_index() {
                GodotMouseButton::WHEEL_UP => events.push(WindowSystemEvent::Wheel {
                    delta_x: 0.0,
                    delta_y: 1.0,
                    mode: WheelEventDeltaMode::Line,
                }),
                GodotMouseButton::WHEEL_DOWN => events.push(WindowSystemEvent::Wheel {
                    delta_x: 0.0,
                    delta_y: -1.0,
                    mode: WheelEventDeltaMode::Line,
                }),
                GodotMouseButton::WHEEL_LEFT | GodotMouseButton::WHEEL_RIGHT => {}
                index => {
                    // A press repeats while the button is held; the engine only wants the
                    // first one, and every release.
                    if !echo && let Some(button) = pointer_button(index) {
                        events.push(WindowSystemEvent::PointerButton { button, pressed });
                    }
                }
            }

            return events;
        }

        if let Ok(touch) = event.clone().try_cast::<InputEventScreenTouch>() {
            let (x, y) = self.map_position(touch.get_position());
            events.push(WindowSystemEvent::Touch {
                identifier: touch.get_index() as u32,
                phase: if touch.is_pressed() {
                    TouchPhase::Start
                } else {
                    TouchPhase::End
                },
                physical_x: x,
                physical_y: y,
            });
            return events;
        }

        if let Ok(drag) = event.clone().try_cast::<InputEventScreenDrag>() {
            let (x, y) = self.map_position(drag.get_position());
            events.push(WindowSystemEvent::Touch {
                identifier: drag.get_index() as u32,
                phase: TouchPhase::Move,
                physical_x: x,
                physical_y: y,
            });
            return events;
        }

        if let Ok(key) = event.clone().try_cast::<InputEventKey>() {
            let modifiers = KeyboardModifiers {
                ctrl: key.is_ctrl_pressed(),
                shift: key.is_shift_pressed(),
                alt: key.is_alt_pressed(),
                meta: key.is_meta_pressed(),
            };
            events.push(WindowSystemEvent::ModifiersChanged { modifiers });
            let text = text_of(&key);
            // Unicode-only key presses carry committed IME text, not a physical key.
            if key.get_keycode() == Key::NONE && key.get_physical_keycode() == Key::NONE
                && let Some(text) = text
            {
                events.push(WindowSystemEvent::Ime {
                    event: ImeEvent::Commit(text),
                });
                return events;
            }
            events.push(WindowSystemEvent::Key {
                input: KeyInput {
                    kind: if key.is_pressed() {
                        KeyboardEventKind::KeyDown
                    } else {
                        KeyboardEventKind::KeyUp
                    },
                    key: key_name(key.get_keycode()),
                    code: key_name(key.get_physical_keycode()),
                    location: KeyboardLocation::Standard,
                    repeat: key.is_echo(),
                    modifiers,
                    text,
                },
            });
            return events;
        }

        events
    }
}

/// Read Godot's theme on the main thread before the core snapshots the appearance.
fn system_theme() -> Option<SystemTheme> {
    let display = DisplayServer::singleton();
    display.is_dark_mode_supported().then(|| {
        if display.is_dark_mode() {
            SystemTheme::Dark
        } else {
            SystemTheme::Light
        }
    })
}

/// Godot's mouse buttons as the engine names them.
fn pointer_button(index: GodotMouseButton) -> Option<PointerButton> {
    match index {
        GodotMouseButton::LEFT => Some(PointerButton::Left),
        GodotMouseButton::MIDDLE => Some(PointerButton::Middle),
        GodotMouseButton::RIGHT => Some(PointerButton::Right),
        GodotMouseButton::XBUTTON1 => Some(PointerButton::Back),
        GodotMouseButton::XBUTTON2 => Some(PointerButton::Forward),
        _ => None,
    }
}

/// The engine's cursor names as Godot's cursor shapes.
fn cursor_shape(name: &str) -> CursorShape {
    match name {
        "default" => CursorShape::ARROW,
        "pointer" => CursorShape::POINTING_HAND,
        "text" | "vertical-text" => CursorShape::IBEAM,
        "crosshair" => CursorShape::CROSS,
        "move" | "all-scroll" => CursorShape::MOVE,
        "wait" | "progress" => CursorShape::WAIT,
        "help" => CursorShape::HELP,
        "not-allowed" | "no-drop" => CursorShape::FORBIDDEN,
        "grab" | "grabbing" | "dnd-ask" => CursorShape::DRAG,
        "e-resize" | "w-resize" | "ew-resize" | "col-resize" => CursorShape::HSIZE,
        "n-resize" | "s-resize" | "ns-resize" | "row-resize" => CursorShape::VSIZE,
        _ => CursorShape::ARROW,
    }
}

/// A display-server cursor shape as the control property that carries it.
///
/// The two enums share their ordinals, so this is the same value under the type the
/// control property expects.
fn control_cursor_shape(shape: CursorShape) -> godot::classes::control::CursorShape {
    match shape {
        CursorShape::ARROW => godot::classes::control::CursorShape::ARROW,
        CursorShape::IBEAM => godot::classes::control::CursorShape::IBEAM,
        CursorShape::POINTING_HAND => godot::classes::control::CursorShape::POINTING_HAND,
        CursorShape::CROSS => godot::classes::control::CursorShape::CROSS,
        CursorShape::WAIT => godot::classes::control::CursorShape::WAIT,
        CursorShape::BUSY => godot::classes::control::CursorShape::BUSY,
        CursorShape::DRAG => godot::classes::control::CursorShape::DRAG,
        CursorShape::CAN_DROP => godot::classes::control::CursorShape::CAN_DROP,
        CursorShape::FORBIDDEN => godot::classes::control::CursorShape::FORBIDDEN,
        CursorShape::VSIZE => godot::classes::control::CursorShape::VSIZE,
        CursorShape::HSIZE => godot::classes::control::CursorShape::HSIZE,
        CursorShape::BDIAGSIZE => godot::classes::control::CursorShape::BDIAGSIZE,
        CursorShape::FDIAGSIZE => godot::classes::control::CursorShape::FDIAGSIZE,
        CursorShape::MOVE => godot::classes::control::CursorShape::MOVE,
        CursorShape::VSPLIT => godot::classes::control::CursorShape::VSPLIT,
        CursorShape::HSPLIT => godot::classes::control::CursorShape::HSPLIT,
        CursorShape::HELP => godot::classes::control::CursorShape::HELP,
        _ => godot::classes::control::CursorShape::ARROW,
    }
}

/// The engine names keys as the DOM does, which is not quite what Godot's names look like.
fn key_name(keycode: Key) -> String {
    let name = Os::singleton().get_keycode_string(keycode).to_string();

    match name.as_str() {
        "Space" => " ".to_string(),
        "Left" => "ArrowLeft".to_string(),
        "Right" => "ArrowRight".to_string(),
        "Up" => "ArrowUp".to_string(),
        "Down" => "ArrowDown".to_string(),
        // Letters and digits are single characters in both vocabularies; the DOM uses the
        // lowercase form unless a modifier makes it an upper-case letter.
        single if single.len() == 1 => single.to_ascii_lowercase(),
        other => other.to_string(),
    }
}

/// Text a key produced, for editable input.
fn text_of(key: &Gd<InputEventKey>) -> Option<String> {
    if !key.is_pressed() {
        return None;
    }

    let unicode = key.get_unicode();
    if unicode == 0 {
        return None;
    }

    char::from_u32(unicode).map(|c| c.to_string())
}

/// Turn whatever the scene configured into an entry file path.
fn resolve_entry(project_path: &str) -> String {
    let path = if project_path.is_empty() {
        default_project_root()
    } else if project_path.starts_with("res://") {
        // Godot's resource paths are not file system paths; only a project that is on
        // disk (editor and debug builds) can be reached this way.
        ProjectSettings::singleton()
            .globalize_path(project_path)
            .to_string()
    } else {
        project_path.to_owned()
    };

    let path = std::path::PathBuf::from(path);
    if path.is_dir() {
        path.join("index.json").to_string_lossy().into_owned()
    } else {
        path.to_string_lossy().into_owned()
    }
}

/// Where the engine project lives when the scene does not say.
///
/// In the editor it sits inside the Godot project, so `res://` finds it. An exported
/// game carries it next to the executable instead: inside the export archive only
/// Godot's own `FileAccess` can read, and the engine reads the file system.
fn default_project_root() -> String {
    let os = Os::singleton();
    if os.has_feature("editor") {
        return ProjectSettings::singleton()
            .globalize_path("res://moyu-project")
            .to_string();
    }

    let executable = os.get_executable_path().to_string();
    let directory = std::path::Path::new(&executable)
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."));

    directory.join("moyu-project").to_string_lossy().into_owned()
}
