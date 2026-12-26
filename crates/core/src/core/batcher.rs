use std::num::NonZeroU64;

use serde::Serialize;
use wgpu::util::StagingBelt;
use wgpu::{BindGroup, Buffer, CommandEncoder, Device, RenderPipeline};

use crate::base::Bound;
use crate::core::render_command::InstancedDrawCommand;

const GRID_DIM: usize = 8;
const INSTANCE_ALIGN: u64 = 16;
const MIN_ARENA_CAPACITY: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchStats {
    pub input_draws: u32,
    pub output_draws: u32,
    pub instanced_inputs: u32,
    pub instanced_outputs: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BatchKey {
    pub pipeline_id: u64,
    pub bind_group_id: u64,
    pub instance_stride: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LayerKey {
    Instanced(BatchKey),
    Standalone(u64),
}

struct LayerEntry {
    bounds: Option<Bound>,
    mask: u64,
    key: LayerKey,
}

struct PlannerLayer {
    mask: u64,
    /// When every item in this layer shares the same key, overlap checks can short-circuit.
    uniform_key: Option<LayerKey>,
    items: Vec<LayerEntry>,
}

/// Pure CPU occlusion-aware topological layer assigner.
///
/// Any two overlapping items `(prev, next)` satisfy either
/// `layer(prev) < layer(next)` (different key) or
/// `layer(prev) <= layer(next)` (same key, preserving submission order inside the layer).
struct LayerPlanner {
    layers: Vec<PlannerLayer>,
    next_standalone_id: u64,
}

impl LayerPlanner {
    fn new() -> Self {
        Self {
            layers: Vec::new(),
            next_standalone_id: 1,
        }
    }

    fn clear(&mut self) {
        self.layers.clear();
        self.next_standalone_id = 1;
    }

    fn alloc_standalone_key(&mut self) -> LayerKey {
        let id = self.next_standalone_id;
        self.next_standalone_id += 1;
        LayerKey::Standalone(id)
    }

    fn place(&mut self, key: LayerKey, bounds: Option<Bound>, stage_size: (f32, f32)) -> usize {
        let mask = compute_cell_mask(bounds, stage_size);
        let target_layer = self.assign_layer(key, bounds, mask);
        while self.layers.len() <= target_layer {
            self.layers.push(PlannerLayer {
                mask: 0,
                uniform_key: None,
                items: Vec::new(),
            });
        }
        let layer = &mut self.layers[target_layer];
        if layer.items.is_empty() {
            layer.uniform_key = Some(key);
        } else if layer.uniform_key != Some(key) {
            layer.uniform_key = None;
        }
        layer.mask |= mask;
        layer.items.push(LayerEntry { bounds, mask, key });
        target_layer
    }

    fn assign_layer(&self, key: LayerKey, bounds: Option<Bound>, mask: u64) -> usize {
        // Items without explicit bounds act as a conservative full-stage barrier.
        let Some(bounds) = bounds else {
            return self.layers.len();
        };
        if bounds.is_empty() {
            return 0;
        }

        let mut min_layer = 0usize;
        for layer_idx in (0..self.layers.len()).rev() {
            let layer = &self.layers[layer_idx];
            if (layer.mask & mask) == 0 {
                continue;
            }
            if layer.uniform_key == Some(key) {
                if layer_idx == 0 {
                    return min_layer;
                }
                for item in &layer.items {
                    if (item.mask & mask) == 0 {
                        continue;
                    }
                    let overlaps = match item.bounds {
                        None => true,
                        Some(item_bounds) => bounds_overlap(bounds, item_bounds),
                    };
                    if overlaps {
                        return min_layer.max(layer_idx);
                    }
                }
                continue;
            }
            for item in &layer.items {
                if (item.mask & mask) == 0 {
                    continue;
                }
                let overlaps = match item.bounds {
                    None => true,
                    Some(item_bounds) => bounds_overlap(bounds, item_bounds),
                };
                if overlaps {
                    if item.key != key {
                        return min_layer.max(layer_idx + 1);
                    }
                    min_layer = min_layer.max(layer_idx);
                }
            }
            // No lower layer k < layer_idx can push min_layer past k + 1 <= layer_idx.
            if min_layer >= layer_idx {
                break;
            }
        }
        min_layer
    }
}

/// Maps a stage-space AABB onto an 8x8 coarse bitmask (64 bits).
pub(crate) fn compute_cell_mask(bounds: Option<Bound>, stage_size: (f32, f32)) -> u64 {
    let (Some(b), true) = (bounds, stage_size.0 > 0.0 && stage_size.1 > 0.0) else {
        return u64::MAX;
    };
    if b.is_empty() {
        return 0;
    }

    let inv_w = GRID_DIM as f32 / stage_size.0;
    let inv_h = GRID_DIM as f32 / stage_size.1;
    let max_cell = (GRID_DIM - 1) as f32;

    let min_x = (b.min_x() * inv_w).floor().clamp(0.0, max_cell) as u32;
    let max_x = (b.max_x() * inv_w).floor().clamp(0.0, max_cell) as u32;
    let min_y = (b.min_y() * inv_h).floor().clamp(0.0, max_cell) as u32;
    let max_y = (b.max_y() * inv_h).floor().clamp(0.0, max_cell) as u32;

    let mut row_mask = 0u64;
    for x in min_x..=max_x {
        row_mask |= 1u64 << x;
    }

    let mut mask = 0u64;
    for y in min_y..=max_y {
        mask |= row_mask << (y * GRID_DIM as u32);
    }
    mask
}

/// Strict interior overlap so zero-gap edge-touching siblings can share layers.
#[inline]
fn bounds_overlap(a: Bound, b: Bound) -> bool {
    a.min_x() < b.max_x() && a.max_x() > b.min_x() && a.min_y() < b.max_y() && a.max_y() > b.min_y()
}

pub(crate) struct StandaloneDraw {
    pub pipeline: RenderPipeline,
    pub bind_group: Option<BindGroup>,
    pub extra_bind_groups: Vec<BindGroup>,
    pub vertex_buffer: Option<Buffer>,
    pub index_buffer: Option<Buffer>,
    pub instance_buffer: Option<Buffer>,
    pub count: u32,
    pub instance_count: u32,
    pub bounds: Option<Bound>,
}

pub(crate) enum BatchBucket {
    Instanced {
        key: BatchKey,
        pipeline: RenderPipeline,
        bind_group: Option<BindGroup>,
        vertex_buffer: Buffer,
        index_buffer: Buffer,
        index_count: u32,
        instance_bytes: Vec<u8>,
        instance_count: u32,
    },
    Standalone(StandaloneDraw),
}

pub(crate) struct DrawBatcher {
    planner: LayerPlanner,
    layers: Vec<Vec<BatchBucket>>,
    stats: BatchStats,
}

impl DrawBatcher {
    pub fn new() -> Self {
        Self {
            planner: LayerPlanner::new(),
            layers: Vec::new(),
            stats: BatchStats::default(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    pub fn clear(&mut self) {
        self.planner.clear();
        self.layers.clear();
        self.stats = BatchStats::default();
    }

    pub fn push_instanced(&mut self, cmd: InstancedDrawCommand, stage_size: (f32, f32)) {
        if cmd.instance_count == 0 || cmd.index_count == 0 {
            return;
        }
        let key = BatchKey {
            pipeline_id: cmd.pipeline_id,
            bind_group_id: cmd.bind_group_id,
            instance_stride: cmd.instance_stride,
        };
        let layer_idx = self
            .planner
            .place(LayerKey::Instanced(key), cmd.bounds, stage_size);
        while self.layers.len() <= layer_idx {
            self.layers.push(Vec::new());
        }

        self.stats.input_draws += 1;
        self.stats.instanced_inputs += 1;

        let buckets = &mut self.layers[layer_idx];
        if let Some(BatchBucket::Instanced {
            instance_bytes,
            instance_count,
            ..
        }) = buckets.iter_mut().find(|bucket| match bucket {
            BatchBucket::Instanced { key: k, .. } => *k == key,
            BatchBucket::Standalone(_) => false,
        }) {
            instance_bytes.extend_from_slice(cmd.instances.as_slice());
            *instance_count += cmd.instance_count;
            return;
        }

        self.stats.output_draws += 1;
        self.stats.instanced_outputs += 1;
        buckets.push(BatchBucket::Instanced {
            key,
            pipeline: cmd.pipeline,
            bind_group: cmd.bind_group,
            vertex_buffer: cmd.vertex_buffer,
            index_buffer: cmd.index_buffer,
            index_count: cmd.index_count,
            instance_bytes: cmd.instances.as_slice().to_vec(),
            instance_count: cmd.instance_count,
        });
    }

    pub fn push_draw(&mut self, draw: StandaloneDraw, stage_size: (f32, f32)) {
        let key = self.planner.alloc_standalone_key();
        let layer_idx = self.planner.place(key, draw.bounds, stage_size);
        while self.layers.len() <= layer_idx {
            self.layers.push(Vec::new());
        }
        self.stats.input_draws += 1;
        self.stats.output_draws += 1;
        self.layers[layer_idx].push(BatchBucket::Standalone(draw));
    }

    pub fn take_layers(&mut self) -> (Vec<Vec<BatchBucket>>, BatchStats) {
        self.planner.clear();
        let stats = std::mem::take(&mut self.stats);
        let layers = std::mem::take(&mut self.layers);
        (layers, stats)
    }
}

/// Reusable GPU instance buffer arena shared across all flushes within a single submission epoch.
///
/// Only reset the epoch at `BeginFrame` or immediately after `queue.submit` (e.g. `Barrier` /
/// `EndFrame`) so slices recorded by earlier flushes stay valid until GPU execution.
pub(crate) struct InstanceBufferArena {
    current: Option<Buffer>,
    capacity: u64,
    cursor: u64,
    retired: Vec<Buffer>,
}

impl InstanceBufferArena {
    pub fn new() -> Self {
        Self {
            current: None,
            capacity: 0,
            cursor: 0,
            retired: Vec::new(),
        }
    }

    pub fn reset_epoch(&mut self) {
        self.cursor = 0;
        self.retired.clear();
    }

    pub fn write(
        &mut self,
        device: &Device,
        staging_belt: &mut StagingBelt,
        belt_encoder: &mut CommandEncoder,
        bytes: &[u8],
    ) -> (Buffer, u64, u64) {
        let len = bytes.len() as u64;
        debug_assert!(len > 0);
        let aligned = (self.cursor + (INSTANCE_ALIGN - 1)) & !(INSTANCE_ALIGN - 1);

        if self.current.is_none() || aligned + len > self.capacity {
            let new_capacity = len
                .max(self.capacity.saturating_mul(2))
                .max(MIN_ARENA_CAPACITY)
                .next_power_of_two();
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Frame Shared Instance Buffer"),
                size: new_capacity,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            if let Some(prev) = self.current.replace(buffer) {
                self.retired.push(prev);
            }
            self.capacity = new_capacity;
            self.cursor = 0;
        }

        let offset = if self.cursor == 0 { 0 } else { aligned };
        let buffer = self.current.as_ref().unwrap();
        let size = NonZeroU64::new(len).unwrap();
        staging_belt
            .write_buffer(belt_encoder, buffer, offset, size)
            .copy_from_slice(bytes);
        self.cursor = offset + len;
        (buffer.clone(), offset, self.cursor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instanced(pipeline_id: u64, bind_group_id: u64) -> LayerKey {
        LayerKey::Instanced(BatchKey {
            pipeline_id,
            bind_group_id,
            instance_stride: 64,
        })
    }

    #[test]
    fn fifty_disjoint_nested_cards_merge_into_shared_layers() {
        let stage = (1920.0, 1080.0);
        let mut planner = LayerPlanner::new();
        let shadow_key = instanced(1, 0);
        let rect_key = instanced(2, 0);

        let mut shadow_layers = Vec::new();
        let mut bg_layers = Vec::new();
        let mut sub_rect_layers = Vec::new();
        let mut sprite_layers = Vec::new();
        let mut badge_layers = Vec::new();
        let mut text_layers = Vec::new();

        for i in 0..50u64 {
            let col = (i % 10) as f32;
            let row = (i / 10) as f32;
            let x = col * 190.0;
            let y = row * 210.0;
            let card = Some(Bound::new(x, y, x + 180.0, y + 200.0));
            let cover = Some(Bound::new(x + 8.0, y + 8.0, x + 172.0, y + 120.0));
            let badge = Some(Bound::new(x + 12.0, y + 12.0, x + 56.0, y + 32.0));
            let text = Some(Bound::new(x + 8.0, y + 132.0, x + 160.0, y + 160.0));
            let sprite_key = instanced(3, 100 + i);
            let text_key = planner.alloc_standalone_key();

            shadow_layers.push(planner.place(shadow_key, card, stage));
            bg_layers.push(planner.place(rect_key, card, stage));
            sub_rect_layers.push(planner.place(rect_key, cover, stage));
            sprite_layers.push(planner.place(sprite_key, cover, stage));
            badge_layers.push(planner.place(rect_key, badge, stage));
            text_layers.push(planner.place(text_key, text, stage));
        }

        assert!(shadow_layers.iter().all(|&l| l == 0));
        assert!(bg_layers.iter().all(|&l| l == 1));
        assert!(sub_rect_layers.iter().all(|&l| l == 1));
        assert!(sprite_layers.iter().all(|&l| l == 2));
        assert!(badge_layers.iter().all(|&l| l == 3));
        // Card text sits below cover in Y and only overlaps bg_rect (layer 1), so layer 2 is valid.
        assert!(text_layers.iter().all(|&l| l == 2));
    }

    #[test]
    fn same_key_overlapping_preserves_layer_and_different_key_elevates() {
        let stage = (1000.0, 1000.0);
        let mut planner = LayerPlanner::new();
        let rect_key = instanced(1, 0);
        let sprite_key = instanced(2, 10);

        let r1 = planner.place(rect_key, Some(Bound::new(0.0, 0.0, 200.0, 200.0)), stage);
        let r2 = planner.place(rect_key, Some(Bound::new(50.0, 50.0, 250.0, 250.0)), stage);
        let s1 = planner.place(
            sprite_key,
            Some(Bound::new(100.0, 100.0, 300.0, 300.0)),
            stage,
        );
        let modal = planner.place(rect_key, Some(Bound::new(0.0, 0.0, 500.0, 500.0)), stage);

        assert_eq!(r1, 0);
        assert_eq!(r2, 0);
        assert_eq!(s1, 1);
        assert_eq!(modal, 2);
    }

    #[test]
    fn transitive_overlap_chain_orders_strictly() {
        let stage = (1000.0, 1000.0);
        let mut planner = LayerPlanner::new();
        let rect_key = instanced(1, 0);
        let sprite_key = instanced(2, 10);

        let a = planner.place(rect_key, Some(Bound::new(0.0, 0.0, 100.0, 100.0)), stage);
        let b = planner.place(sprite_key, Some(Bound::new(80.0, 0.0, 200.0, 100.0)), stage);
        let c = planner.place(rect_key, Some(Bound::new(180.0, 0.0, 300.0, 100.0)), stage);

        assert!(a < b && b < c);
    }

    #[test]
    fn zero_gap_edge_touching_siblings_do_not_block() {
        let stage = (1000.0, 1000.0);
        let mut planner = LayerPlanner::new();
        let rect_key = instanced(1, 0);
        let sprite_key = instanced(2, 10);

        let left = planner.place(rect_key, Some(Bound::new(0.0, 0.0, 100.0, 100.0)), stage);
        let right = planner.place(
            sprite_key,
            Some(Bound::new(100.0, 0.0, 200.0, 100.0)),
            stage,
        );

        assert_eq!(left, 0);
        assert_eq!(right, 0);
    }

    #[test]
    fn unbounded_draw_acts_as_full_stage_barrier() {
        let stage = (1000.0, 1000.0);
        let mut planner = LayerPlanner::new();
        let rect_key = instanced(1, 0);
        let barrier_key = planner.alloc_standalone_key();

        let before = planner.place(rect_key, Some(Bound::new(0.0, 0.0, 50.0, 50.0)), stage);
        let barrier = planner.place(barrier_key, None, stage);
        let after = planner.place(
            rect_key,
            Some(Bound::new(900.0, 900.0, 950.0, 950.0)),
            stage,
        );

        assert_eq!(before, 0);
        assert_eq!(barrier, 1);
        assert_eq!(after, 2);
    }

    #[test]
    fn cell_mask_handles_edge_bounds() {
        let stage = (800.0, 800.0);
        assert_eq!(compute_cell_mask(None, stage), u64::MAX);
        assert_eq!(
            compute_cell_mask(Some(Bound::new(10.0, 10.0, 10.0, 50.0)), stage),
            0
        );
        assert_eq!(
            compute_cell_mask(Some(Bound::new(-50.0, -50.0, 10.0, 10.0)), stage),
            1
        );
        assert_eq!(
            compute_cell_mask(Some(Bound::new(0.0, 0.0, 800.0, 800.0)), stage),
            u64::MAX
        );
    }

    #[test]
    fn uniform_key_fast_path_handles_dense_same_key_and_elevates_mixed() {
        let stage = (1280.0, 720.0);
        let mut planner = LayerPlanner::new();
        let bunny_key = instanced(1, 1);
        let overlay_key = instanced(2, 0);

        for i in 0..1000u32 {
            let x = (i % 10) as f32 * 5.0;
            let y = (i % 10) as f32 * 5.0;
            let layer = planner.place(bunny_key, Some(Bound::new(x, y, x + 25.0, y + 32.0)), stage);
            assert_eq!(layer, 0);
        }

        let overlay = planner.place(overlay_key, Some(Bound::new(0.0, 0.0, 50.0, 50.0)), stage);
        assert_eq!(overlay, 1);

        let disjoint = planner.place(
            bunny_key,
            Some(Bound::new(500.0, 500.0, 525.0, 532.0)),
            stage,
        );
        assert_eq!(disjoint, 0);
    }
}
