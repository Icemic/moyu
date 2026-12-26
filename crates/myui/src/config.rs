//! Configuration types for embedding a `myui` application.

use std::time::Duration;

use moyu_pal::config::{MoyuConfig, StageSizeConfig};

/// Where the application loads its configuration and JavaScript entry from.
///
/// Maps directly onto `moyu_pal::config::{setup, setup_with_entry, setup_with_config}`.
#[derive(Debug, Clone)]
pub enum EntrySource {
    /// Use platform default discovery (`--entry` / `--params` / `./index.json`,
    /// Android launch intent, or web `__moyu_entry`).
    PlatformDefault,
    /// Load configuration from an explicit `index.json` / skin manifest path or URL.
    EntryFile {
        path: String,
        params: Option<String>,
    },
    /// Use a programmatically constructed [`MoyuConfig`] directly (no `index.json` required).
    Config(MoyuConfig),
}

/// Window composition mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WindowMode {
    /// Standard single window (decorated or frameless/transparent).
    #[default]
    Single,
    /// Desktop dual-window composition: a native host window (exposing a raw handle
    /// for `libmpv` / WebView / external viewports) paired with a borderless transparent
    /// owned overlay window hosting the Moyu `wgpu` UI surface.
    /// Falls back to [`Self::Single`] on web and mobile targets.
    NativeBackdrop,
}

/// Frame scheduling cadence for the UI surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FramePacing {
    /// Drive redraws at the current monitor's native refresh rate.
    #[default]
    NativeRefresh,
    /// Drive redraws at an explicit interval (e.g. matching video cadence in VRR fullscreen).
    FixedInterval(Duration),
    /// Pause UI redraws (0 fps) while keeping JS timers and host idle hooks responsive.
    Paused,
}

/// Window creation and desktop chrome options.
#[derive(Debug, Clone)]
pub struct WindowConfig {
    pub title: Option<String>,
    pub initial_size: Option<(u32, u32)>,
    pub min_size: Option<(u32, u32)>,
    pub resizable: Option<bool>,
    pub decorations: bool,
    pub transparent: Option<bool>,
    pub win11_rounded_corners: bool,
    /// Logical border width for frameless resize hit-testing; `0.0` disables it.
    pub resize_border_width: f64,
    pub mode: WindowMode,
    pub overlay_title: String,
    /// DOM mount container id for web builds.
    pub web_mount_element_id: String,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            title: None,
            initial_size: None,
            min_size: Some((400, 300)),
            resizable: None,
            decorations: true,
            transparent: None,
            win11_rounded_corners: true,
            resize_border_width: 6.0,
            mode: WindowMode::Single,
            overlay_title: "UI Overlay".to_string(),
            web_mount_element_id: "app".to_string(),
        }
    }
}

/// Top-level configuration for a `myui` [`crate::App`].
#[derive(Debug, Clone)]
pub struct AppConfig {
    pub entry: EntrySource,
    pub window: WindowConfig,
    pub enable_debugger: bool,
    pub setup_logger: bool,
    #[cfg(native)]
    pub tokio_handle: Option<tokio::runtime::Handle>,
    pub initial_pacing: FramePacing,
}

impl AppConfig {
    /// Use platform default discovery (`--entry` / `--params` / `./index.json`,
    /// Android launch intent, or web `__moyu_entry`).
    pub fn platform_default() -> Self {
        Self::new(EntrySource::PlatformDefault)
    }

    /// Load configuration from an explicit `index.json` / skin manifest path or URL.
    pub fn from_entry_file(path: impl Into<String>) -> Self {
        Self::from_entry_file_with_params(path, None)
    }

    /// Load configuration from an explicit `index.json` / skin manifest path with params.
    pub fn from_entry_file_with_params(path: impl Into<String>, params: Option<String>) -> Self {
        Self::new(EntrySource::EntryFile {
            path: path.into(),
            params,
        })
    }

    /// Use a programmatically constructed [`MoyuConfig`] directly.
    pub fn from_config(config: MoyuConfig) -> Self {
        Self::new(EntrySource::Config(config))
    }

    /// Load a JS entry directly from a directory without an `index.json` manifest.
    pub fn from_directory(dir: impl Into<String>, entry_filename: impl Into<String>) -> Self {
        Self::from_config(MoyuConfig {
            entry: Some(dir.into()),
            entry_filename: entry_filename.into(),
            stage_size: StageSizeConfig::Auto,
            window_resizable: true,
            window_title: "myui".to_string(),
            skip_splash: true,
            ..Default::default()
        })
    }

    fn new(entry: EntrySource) -> Self {
        Self {
            entry,
            window: WindowConfig::default(),
            enable_debugger: cfg!(debug_assertions),
            setup_logger: true,
            #[cfg(native)]
            tokio_handle: None,
            initial_pacing: FramePacing::NativeRefresh,
        }
    }

    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.window.title = Some(title.into());
        self
    }

    pub fn with_initial_size(mut self, width: u32, height: u32) -> Self {
        self.window.initial_size = Some((width, height));
        self
    }

    pub fn with_min_size(mut self, min_size: Option<(u32, u32)>) -> Self {
        self.window.min_size = min_size;
        self
    }

    pub fn with_resizable(mut self, resizable: bool) -> Self {
        self.window.resizable = Some(resizable);
        self
    }

    pub fn with_decorations(mut self, decorations: bool) -> Self {
        self.window.decorations = decorations;
        self
    }

    pub fn with_transparent(mut self, transparent: bool) -> Self {
        self.window.transparent = Some(transparent);
        self
    }

    pub fn with_window_mode(mut self, mode: WindowMode) -> Self {
        self.window.mode = mode;
        self
    }

    pub fn with_win11_rounded_corners(mut self, rounded: bool) -> Self {
        self.window.win11_rounded_corners = rounded;
        self
    }

    pub fn with_resize_border_width(mut self, logical_px: f64) -> Self {
        self.window.resize_border_width = logical_px.max(0.0);
        self
    }

    pub fn with_overlay_title(mut self, title: impl Into<String>) -> Self {
        self.window.overlay_title = title.into();
        self
    }

    pub fn with_web_mount_element_id(mut self, id: impl Into<String>) -> Self {
        self.window.web_mount_element_id = id.into();
        self
    }

    pub fn with_debugger(mut self, enable: bool) -> Self {
        self.enable_debugger = enable;
        self
    }

    pub fn with_logger(mut self, setup: bool) -> Self {
        self.setup_logger = setup;
        self
    }

    pub fn with_initial_pacing(mut self, pacing: FramePacing) -> Self {
        self.initial_pacing = pacing;
        self
    }

    #[cfg(native)]
    pub fn with_tokio_handle(mut self, handle: tokio::runtime::Handle) -> Self {
        self.tokio_handle = Some(handle);
        self
    }
}

/// Install the engine configuration into `moyu_pal::config`'s global `MOYU_ENV`.
pub(crate) async fn install_moyu_config(entry: &EntrySource) -> anyhow::Result<()> {
    match entry {
        EntrySource::PlatformDefault => {
            moyu_pal::config::setup().await;
            Ok(())
        }
        EntrySource::EntryFile { path, params } => {
            moyu_pal::config::setup_with_entry(path, params.clone())
                .await
                .map_err(anyhow::Error::msg)
        }
        EntrySource::Config(config) => {
            moyu_pal::config::setup_with_config(config.clone()).map_err(anyhow::Error::msg)
        }
    }
}
