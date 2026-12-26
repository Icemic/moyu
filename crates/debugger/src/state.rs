//! Engine facts exposed through `engine:state`.

use moyu_core::base::SurfaceSize;
use moyu_core::core::batcher::BatchStats;
use moyu_core::core::try_get_core;
use moyu_core::state::PointerSnapshot;
use moyu_pal::config::get_engine_config;
use serde::Serialize;

use super::DebugSession;
use crate::logs::{self, LogStats};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStateSnapshot {
    /// Entry file the engine was started with.
    pub entry: String,
    pub platform: &'static str,
    pub engine_version: &'static str,
    pub surface_size: SurfaceSize,
    pub node_count: usize,
    pub uptime_ms: u64,
    /// Whether the engine has finished starting up.
    pub ready: bool,
    /// Whether the host started this engine without a window.
    pub headless: bool,
    /// Frames presented since the process started.
    ///
    /// Monotonic. A client that needs values recomputed by a render reads this, waits
    /// for it to grow, and reads again.
    pub frame: u64,
    /// Rate the update loop has been running at, over the last meter interval.
    pub fps: f32,
    /// Batching draw call counts recorded on the most recent presented frame.
    pub batch_stats: BatchStats,
    /// Whether rendering is paused.
    pub paused: bool,
    /// What pointers are doing, as node ids.
    pub pointer: PointerSnapshot,
    pub focus: FocusSnapshot,
    pub logs: LogStats,
}

/// What currently holds input focus.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FocusSnapshot {
    /// Node of the focused editable, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editable_node_id: Option<u32>,
}

impl EngineStateSnapshot {
    /// `None` while the engine core does not exist yet.
    pub fn capture(session: &DebugSession) -> Option<Self> {
        let core = try_get_core()?;
        // Graphics come and go with the surface, so a missing one reports zeros rather
        // than failing the whole snapshot.
        let (frame, fps, batch_stats) = match core.graphics() {
            Some(graphics) => (
                graphics.frame(),
                graphics.fps(),
                graphics.last_frame_batch_stats(),
            ),
            None => (0, 0.0, BatchStats::default()),
        };

        Some(Self {
            entry: get_engine_config().entry.clone().unwrap_or_default(),
            platform: platform_name(),
            engine_version: env!("CARGO_PKG_VERSION"),
            surface_size: core.surface_size(),
            node_count: core.node_map().len(),
            uptime_ms: session.started_at.elapsed().as_millis() as u64,
            ready: super::is_ready(),
            headless: moyu_pal::platform::is_headless(),
            frame,
            fps,
            batch_stats,
            paused: core.is_paused(),
            pointer: core.pointer_snapshot(),
            focus: FocusSnapshot {
                editable_node_id: core.editable().active_target(),
            },
            logs: logs::stats(),
        })
    }
}

pub(super) const fn platform_name() -> &'static str {
    #[cfg(windows)]
    {
        "windows"
    }
    #[cfg(macos)]
    {
        "macos"
    }
    #[cfg(linux)]
    {
        "linux"
    }
    #[cfg(android)]
    {
        "android"
    }
    #[cfg(ios)]
    {
        "ios"
    }
    #[cfg(web)]
    {
        "web"
    }
}
