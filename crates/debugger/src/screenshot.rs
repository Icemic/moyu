//! Taking a screenshot of the stage.
//!
//! Reuses the engine's existing snapshot path: the render pass copies the surface into
//! a buffer that is read back once mapped, so native and web produce the same result
//! and no separate canvas reading is needed.

use std::time::Duration;

use moyu_core::base::{Snapshot, SnapshotFormat};
use moyu_core::core::try_get_core;
use moyu_pal::time::{Instant, sleep};

use super::DebugSession;
use super::nodes;

/// How long to wait for the engine to render the frame carrying the snapshot.
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(5);
/// Gap between checks for the readback result.
const SNAPSHOT_POLL_INTERVAL: Duration = Duration::from_millis(10);
/// Outline width of a highlighted node, in output pixels.
const HIGHLIGHT_THICKNESS: u32 = 3;
/// Outline color used when a request does not name one.
pub(super) const DEFAULT_HIGHLIGHT_COLOR: [u8; 4] = [0xFF, 0x2D, 0x55, 0xFF];

/// A captured frame, encoded as an image file.
pub(super) struct Capture {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// What a screenshot request asks for.
pub(super) struct Options {
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
    pub keep_aspect_ratio: bool,
    /// Capture only this node's stage bounds.
    pub clip_to_node_id: Option<u32>,
    /// Outline these nodes' stage bounds.
    pub highlight_node_ids: Vec<u32>,
    pub highlight_color: [u8; 4],
}

/// Capture the next rendered frame.
///
/// The engine only copies the surface while rendering, so this asks for a snapshot and
/// waits for the frame that carries it; a paused engine therefore reports a timeout.
pub(super) async fn capture(_session: &DebugSession, options: &Options) -> Result<Capture, String> {
    let core = try_get_core().ok_or_else(|| "Engine core is not ready yet".to_string())?;
    let graphics = core
        .graphics()
        .ok_or_else(|| "Graphics are not ready yet".to_string())?;

    if !graphics.request_snapshot() {
        return Err("The rendering surface does not support snapshots".to_string());
    }

    let deadline = Instant::now() + SNAPSHOT_TIMEOUT;

    let mut snapshot = loop {
        if let Some((data, width, height, stride, format)) = graphics.try_get_snapshot() {
            let format = SnapshotFormat::try_from(format)
                .map_err(|format| format!("Unsupported snapshot format: {format:?}"))?;

            break Snapshot {
                width,
                height,
                data,
                stride,
                format,
            };
        }

        if Instant::now() >= deadline {
            return Err(
                "The engine did not render a frame to capture; it may be paused".to_string(),
            );
        }

        sleep(SNAPSHOT_POLL_INTERVAL).await;
    };

    // The snapshot covers the whole stage, so stage coordinates map onto it linearly.
    let (stage_width, stage_height) = core.stage_size().logical_size_f32();
    let mut visible = (stage_width.max(1.0), stage_height.max(1.0));
    let mut origin = (0.0f32, 0.0f32);

    if let Some(node_id) = options.clip_to_node_id {
        let rect = nodes::stage_rect_of(node_id)
            .ok_or_else(|| format!("No node with id {node_id} has bounds to clip to"))?;

        let pixels_per_unit = snapshot.width as f32 / visible.0;
        let left = (rect.0 * pixels_per_unit).round().max(0.0) as u32;
        let top = (rect.1 * pixels_per_unit).round().max(0.0) as u32;
        let right = (((rect.0 + rect.2) * pixels_per_unit).round().max(0.0) as u32)
            .min(snapshot.width);
        let bottom = (((rect.1 + rect.3) * pixels_per_unit).round().max(0.0) as u32)
            .min(snapshot.height);

        if left < right && top < bottom {
            snapshot
                .crop(left, top, right - left, bottom - top)
                .map_err(|err| format!("Failed to clip the snapshot: {err}"))?;

            origin = (
                left as f32 / pixels_per_unit,
                top as f32 / pixels_per_unit,
            );
            visible = (
                snapshot.width as f32 / pixels_per_unit,
                snapshot.height as f32 / pixels_per_unit,
            );
        }
    }

    snapshot = resize(snapshot, options.max_width, options.max_height, options.keep_aspect_ratio)?;

    if !options.highlight_node_ids.is_empty() {
        // Scale separately per axis: a capture that does not keep the aspect ratio
        // stretches the stage, and the outlines have to stretch with it.
        let scale_x = snapshot.width as f32 / visible.0;
        let scale_y = snapshot.height as f32 / visible.1;

        for node_id in &options.highlight_node_ids {
            let Some(rect) = nodes::stage_rect_of(*node_id) else {
                continue;
            };

            snapshot
                .stroke_rect(
                    (rect.0 - origin.0) * scale_x,
                    (rect.1 - origin.1) * scale_y,
                    rect.2 * scale_x,
                    rect.3 * scale_y,
                    options.highlight_color,
                    HIGHLIGHT_THICKNESS,
                )
                .map_err(|err| format!("Failed to outline a node: {err}"))?;
        }
    }

    let data = snapshot
        .save_to_buffer()
        .map_err(|err| format!("Failed to encode the snapshot: {err}"))?;

    Ok(Capture {
        width: snapshot.width,
        height: snapshot.height,
        data,
    })
}

/// Parse `#RGB`, `#RRGGBB` or `#RRGGBBAA`, falling back to the default highlight color.
pub(super) fn parse_color(text: &str) -> Option<[u8; 4]> {
    let hex = text.strip_prefix('#')?;
    let digit = |index: usize| u8::from_str_radix(&hex[index..index + 1], 16).ok();

    match hex.len() {
        3 => {
            let r = digit(0)?;
            let g = digit(1)?;
            let b = digit(2)?;
            Some([r * 17, g * 17, b * 17, 0xFF])
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some([r, g, b, 0xFF])
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some([r, g, b, a])
        }
        _ => None,
    }
}

/// Scale the capture down to fit the requested bounds. The snapshot is left untouched
/// when it already fits, or when no bounds were given.
fn resize(
    mut snapshot: Snapshot,
    max_width: Option<u32>,
    max_height: Option<u32>,
    keep_aspect_ratio: bool,
) -> Result<Snapshot, String> {
    let (Some(max_width), Some(max_height)) = (max_width, max_height) else {
        return Ok(snapshot);
    };

    if snapshot.width <= max_width && snapshot.height <= max_height {
        return Ok(snapshot);
    }

    snapshot
        .resize(max_width, max_height, keep_aspect_ratio)
        .map_err(|err| format!("Failed to resize the snapshot: {err}"))?;

    Ok(snapshot)
}
