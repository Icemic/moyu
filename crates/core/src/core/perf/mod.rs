//! Performance metrics tracking and built-in HUD overlay rendering.

mod overlay;

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use moyu_pal::time::Instant;
use wgpu::{Device, Queue, RenderPass, TextureFormat};

use self::overlay::PerfOverlay;
use crate::core::batcher::BatchStats;

const DEFAULT_FPS_INTERVAL_SECS: f32 = 1.0;

pub(crate) struct PerfSnapshot {
    pub fps: f32,
    pub frame_time_ms: f32,
    pub batch_stats: BatchStats,
    pub node_count: usize,
    pub asset_count: usize,
}

/// Consolidates FPS metering, CPU update timing, idle HUD gating, and lazy overlay rendering.
pub(crate) struct PerfMonitor {
    last_reset: Cell<Instant>,
    frame_count: Cell<u32>,
    current_fps: Cell<f32>,
    update_interval: f32,

    frame_time_ms: Cell<f32>,
    idle_hud_flushed: Cell<bool>,

    overlay_visible: AtomicBool,
    overlay: RefCell<Option<PerfOverlay>>,
}

impl PerfMonitor {
    pub(crate) fn new(overlay_visible: bool) -> Self {
        Self {
            last_reset: Cell::new(Instant::now()),
            frame_count: Cell::new(0),
            current_fps: Cell::new(0.0),
            update_interval: DEFAULT_FPS_INTERVAL_SECS,
            frame_time_ms: Cell::new(0.0),
            idle_hud_flushed: Cell::new(false),
            overlay_visible: AtomicBool::new(overlay_visible),
            overlay: RefCell::new(None),
        }
    }

    pub(crate) fn fps(&self) -> f32 {
        self.current_fps.get()
    }

    pub(crate) fn overlay_visible(&self) -> bool {
        self.overlay_visible.load(Ordering::Relaxed)
    }

    pub(crate) fn toggle_overlay(&self) {
        self.overlay_visible.fetch_xor(true, Ordering::AcqRel);
    }

    fn tick_fps(&self, rendered: bool) -> bool {
        let new_count = if rendered {
            let count = self.frame_count.get() + 1;
            self.frame_count.set(count);
            count
        } else {
            self.frame_count.get()
        };

        let now = Instant::now();
        let duration = now.duration_since(self.last_reset.get()).as_secs_f32();

        if duration >= self.update_interval {
            self.current_fps.set(new_count as f32 / duration);
            self.frame_count.set(0);
            self.last_reset.set(now);
            return true;
        }

        false
    }

    pub(crate) fn on_dirty_frame(&self) {
        self.idle_hud_flushed.set(false);
    }

    /// Returns `true` when one idle frame should be flushed to switch the HUD to `0.0 idle`.
    pub(crate) fn on_skipped_frame(&self) -> bool {
        let fps_updated = self.tick_fps(false);
        let need_idle_flush = fps_updated
            && self.overlay_visible()
            && self.fps() == 0.0
            && !self.idle_hud_flushed.get();
        if need_idle_flush {
            self.idle_hud_flushed.set(true);
        }
        need_idle_flush
    }

    pub(crate) fn on_submitted_frame(&self, update_duration: Duration) {
        let sample_ms = update_duration.as_secs_f32() * 1000.0;
        let prev = self.frame_time_ms.get();
        let next = if prev == 0.0 {
            sample_ms
        } else {
            prev * 0.8 + sample_ms * 0.2
        };
        self.frame_time_ms.set(next);
        self.tick_fps(true);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_overlay(
        &self,
        device: &Device,
        queue: &Queue,
        format: TextureFormat,
        sample_count: u32,
        pass: &mut RenderPass,
        surface_logical_size: (f32, f32),
        viewport_physical_size: (u32, u32),
        batch_stats: BatchStats,
        node_count: usize,
        asset_count: usize,
    ) {
        let snapshot = PerfSnapshot {
            fps: self.fps(),
            frame_time_ms: self.frame_time_ms.get(),
            batch_stats,
            node_count,
            asset_count,
        };
        self.overlay
            .borrow_mut()
            .get_or_insert_with(|| PerfOverlay::new(device, queue, format, sample_count))
            .draw(
                queue,
                pass,
                surface_logical_size,
                viewport_physical_size,
                snapshot,
            );
    }
}
