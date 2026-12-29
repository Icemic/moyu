use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use wgpu::{BindGroup, Buffer, RenderPipeline, TextureView};

use crate::base::{Bound, Rect};

static NEXT_BATCH_RESOURCE_ID: AtomicU64 = AtomicU64::new(1);

/// Returns a process-wide unique non-zero ID for batching pipelines and bind groups.
/// `0` is reserved for absent optional bind groups.
pub fn next_batch_resource_id() -> u64 {
    NEXT_BATCH_RESOURCE_ID.fetch_add(1, Ordering::Relaxed)
}

/// Inline byte capacity for single-instance payloads without heap allocation.
/// Sized to fit `RectInstance` (192B), `SpriteInstance` (128B), and `ShadowInstance` (96B).
pub const INLINE_INSTANCE_CAPACITY: usize = 192;

#[derive(Debug, Clone)]
pub enum InstanceData {
    Inline {
        buf: [u8; INLINE_INSTANCE_CAPACITY],
        len: u8,
    },
    Heap(Vec<u8>),
}

impl InstanceData {
    pub fn from_slice(bytes: &[u8]) -> Self {
        if bytes.len() <= INLINE_INSTANCE_CAPACITY {
            let mut buf = [0u8; INLINE_INSTANCE_CAPACITY];
            buf[..bytes.len()].copy_from_slice(bytes);
            Self::Inline {
                buf,
                len: bytes.len() as u8,
            }
        } else {
            Self::Heap(bytes.to_vec())
        }
    }

    pub fn as_slice(&self) -> &[u8] {
        match self {
            Self::Inline { buf, len } => &buf[..*len as usize],
            Self::Heap(vec) => vec.as_slice(),
        }
    }
}

#[derive(Debug)]
pub struct InstancedDrawCommand {
    pub pipeline_id: u64,
    pub pipeline: RenderPipeline,
    /// Stable ID for optional `@group(1)` bind group (`0` when `None`).
    pub bind_group_id: u64,
    pub bind_group: Option<BindGroup>,
    pub vertex_buffer: Buffer,
    pub index_buffer: Buffer,
    pub index_count: u32,
    /// Stage-space AABB used for occlusion layering. `None` forces a full-stage barrier.
    pub bounds: Option<Bound>,
    pub instances: InstanceData,
    pub instance_stride: u32,
    pub instance_count: u32,
}

/// 滤镜配置（可序列化，用于 JS 互操作）
#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "kebab-case")]
#[ts(optional_fields)]
pub enum FilterKind {
    BlurPerfect {
        radius: f32,
    },
    Blur {
        radius: f32,
        continuous: Option<bool>,
    },
    Brightness {
        amount: f32, // 0.0 = 全黑, 1.0 = 正常, 2.0 = 双倍亮度
    },
    Contrast {
        amount: f32, // 0.0 = 全灰, 1.0 = 正常, 2.0 = 双倍对比度
    },
    Saturation {
        amount: f32, // 0.0 = 灰度, 1.0 = 正常, 2.0 = 双倍饱和
    },
    HueRotate {
        degrees: f32, // 0-360
    },
    Grayscale {
        amount: f32, // 0.0 = 彩色, 1.0 = 完全灰度
    },
    Sepia {
        amount: f32, // 0.0 = 正常, 1.0 = 完全褐色
    },
    Invert {
        amount: f32, // 0.0 = 正常, 1.0 = 完全反转
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug)]
pub enum RenderCommand {
    BeginFrame {
        timestamp: f64,
        surface_logical_size: (f32, f32),
        stage_logical_size: (f32, f32),
        scale_factor: f32,
    },
    EndFrame {
        timestamp: f64,
    },
    /// Submit independent resource work even when the current frame is discarded.
    SubmitCommandBuffer(wgpu::CommandBuffer),
    WriteBuffer {
        buffer: Buffer,
        offset: u64,
        data: Vec<u8>,
        use_staging_belt: bool,
    },
    /// 标准绘制指令
    Draw {
        pipeline: RenderPipeline,
        bind_group: Option<BindGroup>,
        extra_bind_groups: Vec<BindGroup>,
        vertex_buffer: Option<Buffer>,
        index_buffer: Option<Buffer>,
        /// 绘制所需的 Uniform/Instance 数据缓冲
        /// 由 Renderer 预先写入（使用 StagingBelt），Queue 只负责绑定
        instance_buffer: Option<Buffer>,
        /// 绘制索引数/顶点数
        count: u32,
        /// 实例数 (默认为 1)
        instance_count: u32,
        /// Stage-space AABB used for occlusion layering. `None` forces a full-stage barrier.
        bounds: Option<Bound>,
    },

    /// Instanced draw eligible for topological layer batching.
    DrawInstanced(InstancedDrawCommand),

    /// 裁剪指令
    BeginClip {
        rect: Rect,
    },
    EndClip,

    /// 强制提交当前 RenderPass，开始新的渲染周期
    /// 用于在需要纹理操作时打断当前 pass
    Barrier,

    /// 捕获背景并应用滤镜（在 Barrier 之后执行）
    CaptureBackdrop {
        source_view: TextureView,
        final_view: TextureView,
        rect: Rect,
        filters: Vec<FilterKind>,
    },

    /// Generic render-target pass for subtree rendering.
    BeginRenderTargetPass {
        target_view: TextureView,
        resolve_view: Option<TextureView>,
        rect: Rect,
        content_origin: Option<(f32, f32)>,
    },
    EndRenderTargetPass,

    /// 离屏渲染（用于滤镜）
    BeginOffscreenPass {
        offscreen_view: TextureView,
        resolve_view: Option<TextureView>,
        rect: Rect,
    },
    EndOffscreenPass {
        offscreen_view: TextureView,
        final_view: TextureView,
        rect: Rect,
        filters: Vec<FilterKind>,
    },

    ReleaseSurface {
        done: std::sync::mpsc::Sender<()>,
    },

    /// Recreate the wgpu surface from the current window handle.
    /// Must be sent before any BeginFrame that follows a ReleaseSurface.
    RecreateSurface,

    Reconfigure,
}

pub struct RenderQueue {
    pub commands: Vec<RenderCommand>,
}

impl RenderQueue {
    pub fn new() -> Self {
        Self {
            commands: Vec::new(),
        }
    }

    pub fn push(&mut self, command: RenderCommand) {
        self.commands.push(command);
    }

    pub fn clear(&mut self) {
        self.commands.clear();
    }
}
