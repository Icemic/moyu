use std::sync::{Arc, Weak};

use anyhow::{Result, anyhow};
use arc_swap::ArcSwapOption;
use moyu_macros::Plugin;
use moyu_pal::config::{CursorConfig, WindowState, get_engine_config};
use moyu_pal::url::Url;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::base::{Snapshot, load_cursors};
use crate::core::Core;
use crate::traits::PluginBaseTrait;
use crate::traits::{Command, Plugin};
use crate::utils::convert::{JSValue, create_promise, from_js, to_js};

#[derive(Plugin)]
pub struct SystemPlugin {
    // Core owns its plugins, so the back-reference must not keep it alive.
    core: Weak<Core>,
    snapshot: Arc<ArcSwapOption<Snapshot>>,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename_all = "camelCase")]
pub struct PlatformInfo {
    pub is_linux: bool,
    #[serde(rename = "isMacOS")]
    #[ts(rename = "isMacOS")]
    pub is_macos: bool,
    pub is_android: bool,
    #[serde(rename = "isIOS")]
    #[ts(rename = "isIOS")]
    pub is_ios: bool,
    pub is_wasm: bool,
    pub is_native: bool,
    pub is_desktop: bool,
    pub is_mobile: bool,
    pub is_web: bool,
}

impl PlatformInfo {
    pub const fn current() -> Self {
        Self {
            is_linux: cfg!(linux),
            is_macos: cfg!(macos),
            is_android: cfg!(android),
            is_ios: cfg!(ios),
            is_wasm: cfg!(wasm),
            is_native: cfg!(native),
            is_desktop: cfg!(desktop),
            is_mobile: cfg!(mobile),
            is_web: cfg!(web),
        }
    }
}

const PLATFORM_INFO: PlatformInfo = PlatformInfo::current();

/// Logical position of the window's inner area, in logical pixels.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LogicalPosition {
    x: i32,
    y: i32,
}

/// Logical size of the window's inner area, in logical pixels.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LogicalSize {
    width: u32,
    height: u32,
}

impl SystemPlugin {
    pub fn new(core: Arc<Core>) -> Self {
        Self {
            core: Arc::downgrade(&core),
            snapshot: Arc::new(ArcSwapOption::from(None)),
        }
    }

    pub fn snapshot(&self) -> Arc<ArcSwapOption<Snapshot>> {
        self.snapshot.clone()
    }
}

impl Plugin for SystemPlugin {
    fn plugin_name(&self) -> &'static str {
        "system"
    }
    fn as_command(&mut self) -> Option<&mut dyn Command> {
        Some(self)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "subCommand"
)]
#[derive(TS)]
#[ts(export, optional_fields)]
pub enum SystemCommand {
    SetWindowSize {
        width: f64,
        height: f64,
        factor: Option<f64>,
    },
    SetWindowState {
        state: WindowState,
    },
    SetTitle {
        title: String,
    },
    /// Replace the project's custom mouse pointers.
    ///
    /// `cursors` takes the same shape as the `cursor` field of `index.json`, so any
    /// configuration is also a valid payload. An empty object clears every custom
    /// pointer and returns to the platform ones.
    SetCustomCursors {
        cursors: CursorConfig,
    },
    GetWindowState,
    GetWindowInnerPosition,
    GetWindowInnerSize,
    GetStageSize,
    GetPlatform,
    GetSystemAppearance,
    TakeSnapshot {
        width: Option<u32>,
        height: Option<u32>,
        keep_aspect_ratio: Option<bool>,
    },
    /// Read file using protocol [`assets:`, `saves:`, `data:`],
    /// other protocols are not supported and will be rejected for security reason.
    ReadFile {
        path: String,
        format: Option<ReadFormat>,
    },
    GetParams,
    /// Open a URL in the default browser. Only `http:` and `https:` protocols are supported,
    /// other protocols will be rejected for security reason.
    OpenUrl {
        url: String,
    },
    StartDragWindow,
    ReadClipboard,
    WriteClipboard {
        text: String,
    },
    Quit,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[derive(TS)]
pub enum ReadFormat {
    #[default]
    Text,
    Binary,
}

impl Command for SystemPlugin {
    fn execute(&mut self, payload: &mut JSValue) -> Result<Option<JSValue>> {
        let payload: SystemCommand = from_js(payload)?;
        let core = self
            .core
            .upgrade()
            .ok_or_else(|| anyhow!("The engine has stopped"))?;
        match payload {
            SystemCommand::SetWindowSize {
                width,
                height,
                factor,
            } => {
                core.resize_window(width, height, factor);
                core.move_to_center();
            }
            SystemCommand::SetWindowState { state } => {
                core.set_window_state(state);
            }
            SystemCommand::SetTitle { title } => {
                core.window_system().set_title(&title)?;
            }
            SystemCommand::SetCustomCursors { cursors } => {
                let weak_core = self.core.clone();
                let fut = async move {
                    let images = load_cursors(&cursors).await;
                    if let Some(core) = weak_core.upgrade() {
                        core.set_custom_cursors(images);
                    }
                    Ok::<(), anyhow::Error>(())
                };

                let promise = create_promise(fut)?;
                return Ok(Some(promise));
            }
            SystemCommand::GetWindowState => {
                let state = core.get_window_state();
                return Ok(Some(to_js(&state)?));
            }
            SystemCommand::GetWindowInnerPosition => {
                let metrics = core.window_system().surface_metrics();
                let (x, y) = core.window_system().window_position();
                let position = LogicalPosition {
                    x: (x as f64 / metrics.scale_factor).round() as i32,
                    y: (y as f64 / metrics.scale_factor).round() as i32,
                };
                return Ok(Some(to_js(&position)?));
            }
            SystemCommand::GetWindowInnerSize => {
                let metrics = core.window_system().surface_metrics();
                let size = LogicalSize {
                    width: (metrics.physical_width as f64 / metrics.scale_factor).round() as u32,
                    height: (metrics.physical_height as f64 / metrics.scale_factor).round() as u32,
                };
                return Ok(Some(to_js(&size)?));
            }
            SystemCommand::GetStageSize => {
                let size = core.stage_size();
                return Ok(Some(to_js(&size)?));
            }
            SystemCommand::GetPlatform => {
                return Ok(Some(to_js(&PLATFORM_INFO)?));
            }
            SystemCommand::GetSystemAppearance => {
                let appearance = core.system_appearance();
                return Ok(Some(to_js(&appearance)?));
            }
            SystemCommand::TakeSnapshot {
                width,
                height,
                keep_aspect_ratio,
            } => {
                if let Some(graphics) = core.graphics() {
                    if !graphics.request_snapshot() {
                        self.snapshot.store(None);
                        return Ok(None);
                    }

                    // Create an async function that will poll for the snapshot
                    let graphics_clone = graphics.clone();
                    let snapshot_store = self.snapshot.clone();
                    let fut = async move {
                        // Poll until the snapshot is ready
                        loop {
                            if let Some((
                                data,
                                origin_width,
                                origin_height,
                                bytes_per_row,
                                format,
                            )) = graphics_clone.try_get_snapshot()
                            {
                                let format = format.try_into().map_err(|format| {
                                    anyhow!("Unsupported texture format for snapshot: {:?}", format)
                                })?;
                                let mut snapshot = Snapshot {
                                    width: origin_width,
                                    height: origin_height,
                                    data,
                                    stride: bytes_per_row,
                                    format,
                                };

                                snapshot.resize(
                                    width.unwrap_or(origin_width),
                                    height.unwrap_or(origin_height),
                                    keep_aspect_ratio.unwrap_or(true),
                                )?;

                                snapshot_store.store(Some(Arc::new(snapshot)));
                                return Ok(());
                            }
                            // Small delay to avoid busy waiting
                            moyu_pal::time::sleep(std::time::Duration::from_millis(10)).await;
                        }
                    };

                    let promise = create_promise(fut)?;
                    return Ok(Some(promise));
                }
            }
            SystemCommand::ReadFile { path, format } => {
                let fut = async move {
                    let url = match Url::parse(&path) {
                        Ok(url) => url,
                        Err(_) => {
                            return Err(anyhow::anyhow!("Invalid URL format: {}.", path));
                        }
                    };

                    if !["assets", "saves", "data"].contains(&url.scheme()) {
                        return Err(anyhow::anyhow!(
                            "Unsupported URL scheme: {}. Only 'assets:', 'saves:', and 'data:' are supported.",
                            url.scheme()
                        ));
                    }

                    let data = moyu_pal::fs::read(&url).await?;

                    if format.unwrap_or_default() == ReadFormat::Binary {
                        return Err(anyhow!("Not support returning binary data yet."));
                    }

                    let text = String::from_utf8(data)?;
                    Ok(text)
                };

                let promise = create_promise(fut)?;
                return Ok(Some(promise));
            }
            SystemCommand::GetParams => {
                return Ok(Some(to_js(&get_engine_config().params)?));
            }
            SystemCommand::OpenUrl { url } => {
                let parsed_url =
                    Url::parse(&url).map_err(|_| anyhow!("Invalid URL format: {}.", url))?;
                if !["http", "https"].contains(&parsed_url.scheme()) {
                    return Err(anyhow!(
                        "Unsupported URL scheme: {}. Only 'http:' and 'https:' are supported.",
                        parsed_url.scheme()
                    ));
                }
                webbrowser::open(&url)?;
            }
            SystemCommand::StartDragWindow => {
                core.window_system().start_drag_window()?;
            }
            SystemCommand::ReadClipboard => {
                let text = core.window_system().read_clipboard_text()?;
                return Ok(Some(to_js(&text)?));
            }
            SystemCommand::WriteClipboard { text } => {
                core.window_system().write_clipboard_text(&text)?;
            }
            SystemCommand::Quit => {
                core.quit();
            }
        }

        Ok(None)
    }
}

// impl PluginEventSource for SystemPlugin {
//     type Event = SystemEvent;
// }

// #[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
// #[serde(rename_all = "camelCase")]
// pub enum SystemEvent {
//     WindowState,
// }

// impl Event for SystemEvent {
//     fn name(&self) -> &'static str {
//         "systemevent"
//     }
// }
