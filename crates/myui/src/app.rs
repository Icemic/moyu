//! `App` entry point and `winit::application::ApplicationHandler` implementation.

use std::marker::PhantomData;
use std::sync::Arc;
#[cfg(not(native))]
use std::time::Duration;
#[cfg(native)]
use std::time::{Duration, Instant};

use anyhow::Context;
use moyu_core::core::{Core, WindowSystem, WindowSystemEvent, get_core, set_core, try_get_core};
use moyu_core::events::{GameEvent, WheelEventDeltaMode};
use moyu_core::utils::dispatch_event::dispatch_event;
use moyu_pal::config::WindowState;
use moyu_pal::platform;
use moyu_pal::sync::Mutex;
use moyu_pal::visible_hand::VisibleHand;
use winit::application::ApplicationHandler;
#[cfg(desktop)]
use winit::event::MouseButton;
use winit::event::{ElementState, MouseScrollDelta, StartCause, WindowEvent};
#[cfg(native)]
use winit::event_loop::ControlFlow;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use crate::assembly::prepare_ui;
use crate::config::{AppConfig, FramePacing, install_moyu_config};
use crate::handler::{
    AppContext, AppHandler, AppProxy, CloseAction, EventAction, EventTarget, PointerEvent,
};
use crate::window_system::{MyuiWindowSystem, create_windows};

#[cfg(native)]
type ScriptRuntime = VisibleHand<Arc<moyu_runtime::QuickVM>>;
#[cfg(web)]
type ScriptRuntime = ();

pub(crate) enum MyuiEvent<E> {
    Init,
    #[cfg(web)]
    Prepared,
    InitFinished,
    #[cfg(native)]
    VmWake,
    RequestRedraw,
    User(E),
    Quit,
}

/// Embeddable GUI application hosting a trimmed Moyu runtime.
pub struct App<E: Send + 'static = ()> {
    config: AppConfig,
    event_loop: EventLoop<MyuiEvent<E>>,
    #[cfg(native)]
    _async_runtime_handle: VisibleHand<Arc<tokio::runtime::Handle>>,
    #[cfg(native)]
    _owned_runtime: Option<tokio::runtime::Runtime>,
    #[cfg(android)]
    _android_app_handle: VisibleHand<winit::platform::android::activity::AndroidApp>,
}

impl<E: Send + 'static> App<E> {
    /// Create a desktop `myui` application.
    ///
    /// Reuses `config.tokio_handle` or the caller's current Tokio runtime if available,
    /// otherwise spawns an internal multi-threaded Tokio runtime owned by this `App`.
    #[cfg(desktop)]
    pub fn new(config: AppConfig) -> anyhow::Result<Self> {
        if config.setup_logger {
            moyu_pal::logger::setup(moyu_debugger::create_logger, true);
        }

        let (async_runtime_handle, owned_runtime) = init_native_runtime(&config)?;

        moyu_pal::task::block_on_without_runtime(install_moyu_config(&config.entry))?;
        moyu_core::setup();

        let event_loop = EventLoop::<MyuiEvent<E>>::with_user_event()
            .build()
            .context("failed to build winit event loop")?;

        Ok(Self {
            config,
            event_loop,
            _async_runtime_handle: async_runtime_handle,
            _owned_runtime: owned_runtime,
        })
    }

    /// Create an Android `myui` application bound to `android_app`.
    #[cfg(android)]
    pub fn new_android(
        android_app: winit::platform::android::activity::AndroidApp,
        config: AppConfig,
    ) -> anyhow::Result<Self> {
        use winit::platform::android::EventLoopBuilderExtAndroid;

        if config.setup_logger {
            moyu_pal::logger::setup(moyu_debugger::create_logger, false);
        }

        let android_app_handle = platform::setup_android(&android_app);
        let (async_runtime_handle, owned_runtime) = init_native_runtime(&config)?;

        moyu_pal::task::block_on_without_runtime(install_moyu_config(&config.entry))?;
        moyu_core::setup();

        let mut builder = EventLoop::<MyuiEvent<E>>::with_user_event();
        builder.with_android_app(android_app);
        let event_loop = builder
            .build()
            .context("failed to build Android winit event loop")?;

        Ok(Self {
            config,
            event_loop,
            _async_runtime_handle: async_runtime_handle,
            _owned_runtime: owned_runtime,
            _android_app_handle: android_app_handle,
        })
    }

    /// Create a web (WASM) `myui` application.
    #[cfg(web)]
    pub async fn new_web(config: AppConfig) -> anyhow::Result<Self> {
        if config.setup_logger {
            moyu_pal::logger::setup(moyu_debugger::create_logger, false);
        }
        platform::setup();

        install_moyu_config(&config.entry).await?;
        moyu_core::setup();

        let event_loop = EventLoop::<MyuiEvent<E>>::with_user_event()
            .build()
            .context("failed to build web winit event loop")?;

        Ok(Self { config, event_loop })
    }

    /// Return a cloneable cross-thread proxy for posting custom events, redraws, or quit requests.
    pub fn create_proxy(&self) -> AppProxy<E> {
        AppProxy::new(self.event_loop.create_proxy())
    }

    /// Run the platform event loop until the application exits.
    pub fn run<H: AppHandler<E>>(self, handler: H) -> anyhow::Result<()> {
        let proxy = self.event_loop.create_proxy();

        #[cfg(native)]
        moyu_runtime::set_vm_wake_hook(Arc::new({
            let proxy = proxy.clone();
            move || {
                let _ = proxy.send_event(MyuiEvent::VmWake);
            }
        }));

        let mut app = MyuiApplication {
            config: self.config,
            event_proxy: proxy,
            handler,
            window_system: None,
            frame_pacing: FramePacing::NativeRefresh,
            #[cfg(native)]
            frame_interval: Duration::from_secs_f64(1.0 / 60.0),
            #[cfg(native)]
            next_redraw_at: None,
            last_window_state: WindowState::Idle,
            #[cfg(desktop)]
            last_cursor_pos: (0.0, 0.0),
            initialized: false,
            shutting_down: false,
            _vm_handle: Arc::new(Mutex::new(None)),
            _core_handle: Arc::new(Mutex::new(None)),
            _marker: PhantomData,
        };
        app.frame_pacing = app.config.initial_pacing;

        self.event_loop
            .run_app(&mut app)
            .context("winit event loop failed")?;
        drop(app);
        Ok(())
    }
}

#[cfg(native)]
fn init_native_runtime(
    config: &AppConfig,
) -> anyhow::Result<(
    VisibleHand<Arc<tokio::runtime::Handle>>,
    Option<tokio::runtime::Runtime>,
)> {
    if let Some(handle) = config.tokio_handle.clone() {
        Ok((platform::setup_with_runtime(handle), None))
    } else if let Ok(handle) = tokio::runtime::Handle::try_current() {
        Ok((platform::setup_with_runtime(handle), None))
    } else {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .context("failed to create internal Tokio runtime")?;
        let handle = platform::setup_with_runtime(runtime.handle().clone());
        Ok((handle, Some(runtime)))
    }
}

struct MyuiApplication<E: Send + 'static, H: AppHandler<E>> {
    config: AppConfig,
    event_proxy: EventLoopProxy<MyuiEvent<E>>,
    handler: H,
    window_system: Option<Arc<MyuiWindowSystem>>,
    frame_pacing: FramePacing,
    #[cfg(native)]
    frame_interval: Duration,
    #[cfg(native)]
    next_redraw_at: Option<Instant>,
    last_window_state: WindowState,
    #[cfg(desktop)]
    last_cursor_pos: (f64, f64),
    initialized: bool,
    shutting_down: bool,
    _vm_handle: Arc<Mutex<Option<ScriptRuntime>>>,
    _core_handle: Arc<Mutex<Option<VisibleHand<Arc<Core>>>>>,
    _marker: PhantomData<E>,
}

impl<E: Send + 'static, H: AppHandler<E>> MyuiApplication<E, H> {
    fn window_system(&self) -> &Arc<MyuiWindowSystem> {
        self.window_system
            .as_ref()
            .expect("window system is created on resumed")
    }

    #[cfg(native)]
    fn refresh_frame_interval(&mut self) {
        let next = moyu_winit::monitor_frame_interval(self.window_system().host_window());
        if self.frame_interval != next {
            self.frame_interval = next;
            if self.initialized {
                self.schedule_next_redraw(Instant::now());
            }
        }
    }

    #[cfg(native)]
    fn schedule_next_redraw(&mut self, now: Instant) {
        let Some(ws) = &self.window_system else {
            self.next_redraw_at = None;
            return;
        };
        if !ws.is_overlay_visible() {
            self.next_redraw_at = None;
            return;
        }
        let metrics = ws.surface_metrics();
        if metrics.physical_width == 0 || metrics.physical_height == 0 {
            self.next_redraw_at = None;
            return;
        }

        let interval = match self.frame_pacing {
            FramePacing::NativeRefresh => self.frame_interval,
            FramePacing::FixedInterval(interval) if !interval.is_zero() => interval,
            FramePacing::FixedInterval(_) => self.frame_interval,
            FramePacing::Paused => {
                self.next_redraw_at = None;
                return;
            }
        };

        let next = match self.next_redraw_at {
            Some(scheduled_at) if scheduled_at > now => scheduled_at,
            Some(mut candidate) => {
                while candidate <= now {
                    candidate = candidate.checked_add(interval).unwrap_or(now);
                }
                candidate
            }
            None => now.checked_add(interval).unwrap_or(now),
        };
        self.next_redraw_at = Some(next);
    }

    fn with_ctx<R>(&mut self, f: impl FnOnce(&mut H, &mut AppContext<'_>) -> R) -> Option<R> {
        let ws = self.window_system.as_ref()?.clone();
        let mut quit_requested = false;
        let mut reschedule_redraw = false;
        let core = try_get_core();
        let result = {
            let mut ctx = AppContext {
                core,
                window_system: &ws,
                frame_pacing: &mut self.frame_pacing,
                quit_requested: &mut quit_requested,
                reschedule_redraw: &mut reschedule_redraw,
            };
            f(&mut self.handler, &mut ctx)
        };
        if reschedule_redraw {
            #[cfg(native)]
            {
                self.next_redraw_at = None;
                self.schedule_next_redraw(Instant::now());
            }
        }
        if quit_requested {
            let _ = self.event_proxy.send_event(MyuiEvent::Quit);
        }
        Some(result)
    }

    fn finish_start(&mut self) {
        let core = get_core();

        #[cfg(desktop)]
        core.move_to_center();
        core.sync_surface_size_with_window(false);

        self.window_system().show_all();
        self.window_system().ui_window().focus_window();
        #[cfg(native)]
        self.schedule_next_redraw(Instant::now());

        if self.config.enable_debugger {
            moyu_debugger::mark_ready();
        }
        dispatch_event(GameEvent::Ready);
        self.initialized = true;
        self.last_window_state = self.window_system().window_state();

        self.with_ctx(|handler, ctx| handler.on_ready(ctx));
    }

    fn handle_shutdown(&mut self, event_loop: &ActiveEventLoop) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;
        self.initialized = false;
        #[cfg(native)]
        {
            self.next_redraw_at = None;
        }

        if let Some(ws) = &self.window_system {
            ws.hide_all();
        }

        self.with_ctx(|handler, ctx| handler.on_shutdown(ctx));

        self._vm_handle.lock().take();
        self._core_handle.lock().take();
        event_loop.exit();
    }

    fn notify_window_state_if_changed(&mut self) {
        let Some(ws) = &self.window_system else {
            return;
        };
        let state = ws.window_state();
        if state != self.last_window_state {
            self.last_window_state = state;
            self.with_ctx(|handler, ctx| handler.on_window_state_changed(state, ctx));
        }
    }

    fn intercept_event(&mut self, target: EventTarget, event: &WindowEvent) -> EventAction {
        let Some(ws) = &self.window_system else {
            return EventAction::Propagate;
        };
        let modifiers = ws.modifiers();
        match event {
            WindowEvent::KeyboardInput {
                event: key_ev,
                is_synthetic,
                ..
            } if !*is_synthetic => {
                let input = moyu_winit::key_input_from_winit(key_ev, modifiers);
                self.with_ctx(|handler, ctx| handler.on_key_event(target, &input, ctx))
                    .unwrap_or(EventAction::Propagate)
            }
            WindowEvent::CursorMoved { position, .. } => {
                let ev = PointerEvent::Moved {
                    physical_x: position.x,
                    physical_y: position.y,
                };
                self.with_ctx(|handler, ctx| handler.on_pointer_event(target, &ev, ctx))
                    .unwrap_or(EventAction::Propagate)
            }
            WindowEvent::CursorEntered { .. } => self
                .with_ctx(|handler, ctx| {
                    handler.on_pointer_event(target, &PointerEvent::Entered, ctx)
                })
                .unwrap_or(EventAction::Propagate),
            WindowEvent::CursorLeft { .. } => self
                .with_ctx(|handler, ctx| handler.on_pointer_event(target, &PointerEvent::Left, ctx))
                .unwrap_or(EventAction::Propagate),
            WindowEvent::MouseInput { button, state, .. } => {
                let Some(button) = moyu_winit::from_winit_button(*button) else {
                    return EventAction::Propagate;
                };
                let ev = PointerEvent::Button {
                    button,
                    pressed: *state == ElementState::Pressed,
                };
                self.with_ctx(|handler, ctx| handler.on_pointer_event(target, &ev, ctx))
                    .unwrap_or(EventAction::Propagate)
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (delta_x, delta_y, mode) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => {
                        (*x as f64, *y as f64, WheelEventDeltaMode::Line)
                    }
                    MouseScrollDelta::PixelDelta(position) => {
                        (position.x, position.y, WheelEventDeltaMode::Pixel)
                    }
                };
                self.with_ctx(|handler, ctx| {
                    handler.on_wheel_event(target, delta_x, delta_y, mode, ctx)
                })
                .unwrap_or(EventAction::Propagate)
            }
            _ => EventAction::Propagate,
        }
    }
}

impl<E: Send + 'static, H: AppHandler<E>> ApplicationHandler<MyuiEvent<E>>
    for MyuiApplication<E, H>
{
    fn new_events(
        &mut self,
        _event_loop: &ActiveEventLoop,
        #[cfg_attr(not(native), allow(unused_variables))] cause: StartCause,
    ) {
        #[cfg(native)]
        if matches!(cause, StartCause::ResumeTimeReached { .. }) && self.initialized {
            let now = Instant::now();
            if let Some(vm) = moyu_runtime::try_get_vm()
                && vm
                    .next_timer_deadline()
                    .is_some_and(|deadline| deadline <= now)
            {
                vm.tick();
            }

            if self.next_redraw_at.is_some_and(|deadline| deadline <= now) {
                let ws = self.window_system();
                if ws.is_overlay_visible() {
                    let metrics = ws.surface_metrics();
                    if metrics.physical_width > 0 && metrics.physical_height > 0 {
                        ws.ui_window().request_redraw();
                    }
                }
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: MyuiEvent<E>) {
        match event {
            #[cfg(native)]
            MyuiEvent::VmWake => {
                if let Some(vm) = moyu_runtime::try_get_vm() {
                    vm.tick();
                }
            }
            MyuiEvent::RequestRedraw => {
                if let Some(ws) = &self.window_system {
                    ws.request_redraw();
                }
            }
            MyuiEvent::User(custom) => {
                self.with_ctx(|handler, ctx| handler.on_user_event(custom, ctx));
            }
            MyuiEvent::Init => {
                let core = get_core().clone();
                let proxy = self.event_proxy.clone();

                #[cfg(native)]
                {
                    let on_load = move || {
                        log::info!("User script loaded.");
                        let _ = proxy.send_event(MyuiEvent::InitFinished);
                    };
                    if let Err(error) = moyu_pal::task::block_on_without_runtime(prepare_ui(&core))
                    {
                        log::error!("Failed to prepare myui runtime: {error:#}");
                        let _ = self.event_proxy.send_event(MyuiEvent::Quit);
                        return;
                    }

                    self.with_ctx(|handler, ctx| handler.on_init(ctx));

                    match moyu_ops::spawn::spawn_runtime_with_core(&core, on_load) {
                        Ok(handle) => {
                            self._vm_handle.lock().replace(handle);
                        }
                        Err(error) => {
                            log::error!("Failed to load user script: {error:#}");
                            let _ = self.event_proxy.send_event(MyuiEvent::Quit);
                        }
                    }
                }

                #[cfg(web)]
                {
                    moyu_pal::task::spawn(async move {
                        if let Err(error) = prepare_ui(&core).await {
                            log::error!("Failed to prepare myui runtime: {error:#}");
                            let _ = proxy.send_event(MyuiEvent::Quit);
                            return;
                        }
                        let _ = proxy.send_event(MyuiEvent::Prepared);
                    });
                }
            }
            #[cfg(web)]
            MyuiEvent::Prepared => {
                self.with_ctx(|handler, ctx| handler.on_init(ctx));
                let core = get_core().clone();
                let proxy = self.event_proxy.clone();
                let on_load = move || {
                    log::info!("User script loaded.");
                    let _ = proxy.send_event(MyuiEvent::InitFinished);
                };
                if let Err(error) = moyu_ops::spawn::spawn_runtime_with_core(&core, on_load) {
                    log::error!("Failed to load user script: {error:#}");
                    let _ = self.event_proxy.send_event(MyuiEvent::Quit);
                }
            }
            MyuiEvent::InitFinished => {
                self.finish_start();
            }
            MyuiEvent::Quit => {
                self.handle_shutdown(event_loop);
            }
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if try_get_core().is_some() {
            #[cfg(native)]
            self.refresh_frame_interval();

            #[cfg(mobile)]
            if let Some(core) = try_get_core() {
                core.handle_window_system_event(WindowSystemEvent::Resumed);
            }

            if let Some(ws) = &self.window_system {
                ws.show_all();
            }
            return;
        }

        let (host_window, overlay_window) = match create_windows(event_loop, &self.config.window) {
            Ok(windows) => windows,
            Err(error) => {
                log::error!("Failed to create windows: {error:#}");
                event_loop.exit();
                return;
            }
        };

        let quit_proxy = self.event_proxy.clone();
        let ws = Arc::new(MyuiWindowSystem::new(
            host_window,
            overlay_window,
            self.config.window.clone(),
            Arc::new(move || {
                let _ = quit_proxy.send_event(MyuiEvent::Quit);
            }),
        ));
        self.window_system = Some(ws.clone());

        #[cfg(native)]
        self.refresh_frame_interval();

        let core = Arc::new(Core::new(ws));
        let core_handle = set_core(core);
        self._core_handle.lock().replace(core_handle);

        if self.config.enable_debugger {
            moyu_debugger::start();
        }

        let _ = self.event_proxy.send_event(MyuiEvent::Init);
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        #[cfg(native)]
        {
            self.next_redraw_at = None;
        }
        #[cfg(mobile)]
        if let Some(core) = try_get_core() {
            core.handle_window_system_event(WindowSystemEvent::Suspended);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let mut idle_delay: Option<Duration> = None;
        if self.initialized {
            self.window_system().prepare_cursors(event_loop);
            idle_delay = self.with_ctx(|handler, ctx| handler.on_idle(ctx)).flatten();
        }

        if let Some(core) = try_get_core() {
            core.handle_window_system_event(WindowSystemEvent::Idle);
        }

        #[cfg(native)]
        {
            let now = Instant::now();
            let redraw_deadline = self.initialized.then_some(self.next_redraw_at).flatten();
            let timer_deadline = moyu_runtime::try_get_vm().and_then(|vm| vm.next_timer_deadline());
            let idle_deadline = idle_delay.map(|d| now + d);

            let earliest = [redraw_deadline, timer_deadline, idle_deadline]
                .into_iter()
                .flatten()
                .min();

            let control_flow = earliest
                .map(ControlFlow::WaitUntil)
                .unwrap_or(ControlFlow::Wait);
            event_loop.set_control_flow(control_flow);
        }
        #[cfg(not(native))]
        {
            let _ = (event_loop, idle_delay);
        }
    }

    fn window_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if matches!(event, WindowEvent::CloseRequested) {
            let allow = self
                .with_ctx(|handler, ctx| handler.on_close_requested(ctx))
                .unwrap_or(CloseAction::Allow);
            if allow == CloseAction::Allow {
                let _ = self.event_proxy.send_event(MyuiEvent::Quit);
            }
            return;
        }

        if !self.initialized {
            return;
        }

        let ws = self.window_system().clone();
        let is_dual = ws.is_dual_window();
        let is_host = window_id == ws.host_window().id();
        let is_ui = window_id == ws.ui_window().id();

        if is_dual && is_host {
            match &event {
                WindowEvent::Moved(_)
                | WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. } => {
                    #[cfg(desktop)]
                    ws.set_resize_cursor(None);
                    ws.sync_overlay_to_host();
                    ws.sync_window_visuals();
                    #[cfg(native)]
                    self.refresh_frame_interval();
                    self.notify_window_state_if_changed();
                    if !matches!(event, WindowEvent::Moved(_)) {
                        ws.request_redraw();
                    }
                }
                WindowEvent::Focused(true) => {
                    ws.sync_overlay_to_host();
                    ws.sync_window_visuals();
                    ws.request_redraw();
                    if let Some(core) = try_get_core() {
                        core.refresh_system_appearance();
                    }
                }
                WindowEvent::ThemeChanged(_) => {
                    if let Some(system_event) = ws.convert_window_event(&event)
                        && let Some(core) = try_get_core()
                    {
                        core.handle_window_system_event(system_event);
                    }
                }
                _ => {
                    let _ = self.intercept_event(EventTarget::Backdrop, &event);
                }
            }
            return;
        }

        if !is_ui {
            return;
        }

        if self.intercept_event(EventTarget::Primary, &event) == EventAction::Consumed {
            return;
        }

        #[cfg(desktop)]
        match &event {
            WindowEvent::CursorMoved { position, .. } => {
                self.last_cursor_pos = (position.x, position.y);
                let resize_cursor = ws
                    .hit_resize_direction(position.x, position.y)
                    .map(MyuiWindowSystem::cursor_for_resize);
                ws.set_resize_cursor(resize_cursor);
            }
            WindowEvent::CursorEntered { .. }
            | WindowEvent::CursorLeft { .. }
            | WindowEvent::Focused(false) => {
                ws.set_resize_cursor(None);
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let (cx, cy) = self.last_cursor_pos;
                if let Some(dir) = ws.hit_resize_direction(cx, cy) {
                    ws.start_resize(dir);
                    return;
                }
            }
            _ => {}
        }

        if let Some(system_event) = ws.convert_window_event(&event)
            && let Some(core) = try_get_core()
        {
            core.handle_window_system_event(system_event);
        }

        match &event {
            WindowEvent::RedrawRequested => {
                #[cfg(native)]
                self.schedule_next_redraw(Instant::now());
            }
            WindowEvent::Moved(_) | WindowEvent::ScaleFactorChanged { .. } => {
                #[cfg(native)]
                self.refresh_frame_interval();
                if !is_dual {
                    ws.sync_window_visuals();
                }
            }
            WindowEvent::Resized(_) => {
                if !is_dual {
                    ws.sync_window_visuals();
                }
                self.notify_window_state_if_changed();
            }
            _ => {}
        }
    }
}
