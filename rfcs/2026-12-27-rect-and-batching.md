# RFC：`<rect>` 矢量盒图元、圆角裁剪与 2D 遮挡分层批处理

- **状态**：已接受
- **日期**：2026-12-27
- **作者**：末语项目组
- **适用范围**：`moyu_core`、`moyu_nodes`、`moyu_app`、`myui`、`@momoyu-ink/kit`
- **相关实现**：`crates/core/src/core/{render_command.rs,batcher.rs,render.rs}`、`crates/nodes/src/nodes/{rect.rs,sprite.rs,clip.rs}`、`crates/nodes/src/renderer/{rect.rs,shaders/rect.wgsl,sprite.rs,shaders/sprite.wgsl,clip.rs,shaders/clip_rounded.wgsl}`、`crates/app/src/lib.rs`、`crates/myui/src/assembly.rs`、`packages/kit/src/{declaration.ts,components/box-shadow.tsx,spring/primitives.ts}`
- **相关 RFC**：[基础节点系统](./2026-07-20-node-system.md)、[Clip 裁剪节点](./2026-07-20-clip.md)、[Sprite 节点与渲染器](./2026-10-04-sprite.md)、[myui 通用 GUI 运行库与桌面能力](./2026-12-26-myui.md)、[系统外观感知与圆角/自定义 Shader Backdrop](./2026-12-27-appearance-and-backdrop.md)、[按需脏绘](./2026-12-29-on-demand-redraw.md)

## 摘要

本文定义末语引擎的矢量盒图元节点 `<rect>`、四角独立圆角 `<sprite borderRadius>`、离屏圆角 `<clip borderRadius>` 以及 `moyu_core` 2D 遮挡分层批处理器（Topological Layer Batcher）的长期语义与实现规范。方案零新增 Rust 外部依赖，完全兼容 WebGL2 / GLES / Vulkan / Metal / DX12 / WebGPU：

1. **统一矢量盒图元 `<rect>`**：通过纯 WGSL 静态双管线（`rect_pipeline` + `shadow_pipeline`），单个节点同时支持纯色/线性/径向渐变填充（最多 4 停靠点）、四角独立圆角 `[tl, tr, br, bl]`、统一或四边独立描边、外阴影与内阴影、省略宽高自动包裹子节点以及圆角 SDF 命中测试。
2. **`<sprite borderRadius>` 四角独立圆角与实例化绘制**：向后兼容单值 `number`，保持 `SpriteInstance` 为 128B 零字节增长，并以 CPU 缓存的 `InstanceData` 接入 `RenderCommand::DrawInstanced`，使共享纹理精灵跨卡片合并绘制。
3. **`<clip borderRadius>` 双路径圆角裁剪**：全零圆角维持零开销硬件 `set_scissor_rect` 并释放离屏资源；非零圆角复用 `BeginRenderTargetPass` / `EndRenderTargetPass` 与 `clip_rounded.wgsl` 逆变换 SDF 遮罩合成，不引入 stencil attachment。
4. **2D 遮挡分层批处理器（`moyu_core`）**：通过 8×8 粗网格 `u64` 位掩码与逆向拓扑分层，将互不重叠且管线/纹理相同的图元写入每帧共享 GPU 实例缓冲（`InstanceBufferArena`）合并为单次 instanced draw call，同时严格保持画家算法像素顺序。
5. **双端装配与 `@momoyu-ink/kit` 规范**：`moyu_app` 与 `myui` 同步注册 `<rect>` 并向 `ClipRenderer::new` 传入 `sample_count`；`@momoyu-ink/kit` 提供 `<rect>` JSX 声明、TS bindings、`animated.rect`、基于 `<rect>` 的 `<BoxShadow>` 与 `resolveBoxShadowPreset`。

## 背景

在桌面 GUI 与游戏 UI 卡片场景下，缺少原生矢量盒模型与遮挡感知批处理会带来以下结构性限制：

- **九宫格占位贴图过多**：为了绘制圆角背景、1px 边框、分割线、胶囊或正圆，上层不得不维护大量占位贴图，在不同 DPI 缩放下易发虚且难以动画化。
- **单元素节点过多**：一个带阴影和描边的圆角卡片需要叠加阴影着色器、背景贴图与边框贴图多个节点，带来额外的树遍历、布局计算、纹理绑定以及运行期 WGSL 拼接开销。
- **嵌套卡片树打断相邻批处理**：典型界面呈 `root -> card(rect) -> (subRect, coverSprite, text)` 的嵌套结构。单纯合并相邻绘制指令会被卡片内部的精灵与文本打断，无法跨卡片合并同管线图元；每节点独立持有 `wgpu::Buffer` 也会产生大量小缓冲分配。
- **WebGL2 / GLES 后端约束**：[surface.rs](../crates/core/src/surface.rs) 在 GL 后端使用 `downlevel_webgl2_defaults()`，不支持 Storage Buffer（`max_storage_buffers = 0`），顶点属性上限为 `16`，跨阶段插值标量上限为 `60 float`。矢量渲染与批处理方案必须满足上述硬约束。
- **主 RenderPass 无 Stencil**：[render.rs](../crates/core/src/core/render.rs) 主通道及内置/外部插件渲染管线均采用 `depth_stencil: None`。为圆角裁剪引入 stencil attachment 会破坏既有管线兼容性，且在无 MSAA 时产生圆角锯齿。

## 目标

- 零新增 Rust 外部依赖（复用 `moyu_nodes` 已引入的 `csscolorparser::Color`）。
- 定义 `<rect>` 的完整属性、布局、`border-box` 描边、内外阴影、双管线数据布局与圆角 SDF 命中语义。
- 定义 `<sprite>` 的四角独立 `borderRadius`（零 `SpriteInstance` 字节增长）及实例化绘制路径。
- 定义 `<clip borderRadius>` 的 scissor / 离屏逆变换 SDF 遮罩双路径与圆角命中判定。
- 定义 `RenderCommand::DrawInstanced`、`Draw.bind_group` 可选化、`bounds` 遮挡约定、2D 遮挡分层批处理器不变量与每帧共享实例缓冲机制。
- 保证 `moyu`（游戏 UI）与 `myui`（桌面 GUI）共享全部能力，且兼容 WebGL2 / GLES / Vulkan / Metal / DX12 / WebGPU。
- 保持 `@momoyu-ink/kit` `<BoxShadow>` 公开 API 完全向后兼容。

## 非目标

以下能力不属于本规范范围：

- **`<text>` 顶点/索引批处理**：`TextRenderer` 上报 `bounds` 以避免阻断无关区域的批处理，但 `TextGpu` 自身顶点合并不在本规范内。
- **按需脏绘（Dirty-Driven Redraw）**（见 [按需脏绘](./2026-12-29-on-demand-redraw.md)）。
- **通用 Flexbox 布局节点**。
- **动态纹理图集 / Bindless**（多张独立封面图仍按纹理分批）。
- **任意 SVG Path / 贝塞尔曲线矢量绘制**。

## 总体架构与数据流

```mermaid
flowchart TD
  subgraph JS["React / @momoyu-ink/kit"]
    RECT_JSX["&lt;rect&gt; / &lt;BoxShadow&gt;"]
    SPRITE_JSX["&lt;sprite borderRadius&gt;"]
    CLIP_JSX["&lt;clip borderRadius&gt;"]
    OTHER_JSX["&lt;text&gt; / &lt;input&gt; / 其他节点"]
  end

  subgraph Nodes["moyu_nodes"]
    RECT_R["RectRenderer\n(rect_pipeline + shadow_pipeline)"]
    SPRITE_R["SpriteRenderer\n(四角 SDF + InstanceData)"]
    CLIP_R["ClipRenderer\n(scissor / 离屏 SDF 遮罩)"]
    OTHER_R["其余内置渲染器\n(上报 global bounds)"]
  end

  subgraph Cmd["RenderCommand 流"]
    DI["DrawInstanced\n(pipeline_id + bind_group_id\n+ bounds + InstanceData)"]
    DR["Draw\n(bind_group: Option\n+ bounds: Option)"]
    PASS["Clip / Barrier /\nRenderTargetPass / OffscreenPass"]
  end

  subgraph Core["moyu_core"]
    BATCH["DrawBatcher / LayerPlanner\n(8x8 粗网格 u64 位掩码\n+ 逆向拓扑分层)"]
    ARENA["InstanceBufferArena\n(16B 对齐每帧共享缓冲)"]
  end

  GPU["wgpu RenderPass\n(兼容 WebGL2 / Native / WebGPU)"]

  RECT_JSX --> RECT_R --> DI
  SPRITE_JSX --> SPRITE_R --> DI
  CLIP_JSX --> CLIP_R --> PASS
  OTHER_JSX --> OTHER_R --> DR

  DI --> BATCH
  DR --> BATCH
  PASS -- "Flush 当前批" --> BATCH
  BATCH --> ARENA --> GPU
```

| 层 | 职责 |
| --- | --- |
| `moyu_core` | 扩展 `RenderCommand`（可选 `bind_group`、`bounds`、`InstanceData`、`DrawInstanced`），实现 `DrawBatcher`、`LayerPlanner` 与 `InstanceBufferArena`，在渲染线程各 Pass 边界执行 `flush` |
| `moyu_nodes` | 定义共享 `BorderRadius` / `BorderWidth` 与 `Rect` 节点、`RectRenderer` 双管线、`Sprite` 四角圆角与实例化命令、`Clip` 圆角离屏遮罩双路径，以及其余内置渲染器的 `bounds` 上报 |
| `moyu_app` / `myui` | 在 `register_builtins` 与 `register_ui_builtins` 中同步注册 `"rect"` + `RectRenderer`，并向 `ClipRenderer::new` 传入 `sample_count` |
| `@momoyu-ink/kit` | 提供 `<rect>` JSX 类型与生成的 TypeScript bindings、`animated.rect`，并将 `<BoxShadow>` 底层实现承载于 `<rect>`，同时导出 `resolveBoxShadowPreset` |

---

## `<rect>` 矢量盒图元

### 公开 API 与类型定义

Rust 侧注册节点类型 `rect`，Kit 侧以 `<rect>` intrinsic element 暴露。专有属性遵循通用 `Patch` 语义（缺失保持现值，传入写入新值，移除恢复默认值）：

| 属性 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `width` | `number` | 自动 | 显式宽度；省略时按子元素布局宽度自动包裹 |
| `height` | `number` | 自动 | 显式高度；省略时按子元素布局高度自动包裹 |
| `backgroundColor` | `string` | 透明 | 纯色背景（CSS 颜色值） |
| `gradient` | `RectGradient` | — | 渐变填充（至少 2 个停靠点时优先于 `backgroundColor`） |
| `borderRadius` | `BorderRadius` | `0` | 统一圆角或 `[tl, tr, br, bl]` 四角独立半径（舞台逻辑像素） |
| `borderWidth` | `BorderWidth` | `0` | 统一描边宽度或 `[top, right, bottom, left]` 四边独立宽度（`border-box` 语义） |
| `borderColor` | `string` | 透明 | 描边颜色（CSS 颜色值） |
| `shadows` | `RectShadow[]` | `[]` | 阴影列表（支持外阴影、内阴影与 `cutout`） |

`crates/nodes/src/nodes/rect.rs` 定义以下共享类型（`BorderRadius` 同时供 `Rect`、`Sprite`、`Clip` 复用）：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(untagged)]
#[ts(export)]
pub enum BorderRadius {
    Uniform(f32),
    /// [top_left, top_right, bottom_right, bottom_left]
    Corners([f32; 4]),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(untagged)]
#[ts(export)]
pub enum BorderWidth {
    Uniform(f32),
    /// [top, right, bottom, left]
    Sides([f32; 4]),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, optional_fields)]
pub struct GradientStop {
    #[ts(type = "string")]
    pub color: Color,
    /// Normalized stop position in 0.0..=1.0; omitted stops are evenly distributed.
    pub position: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "kebab-case")]
#[ts(export, optional_fields)]
pub enum RectGradient {
    Linear {
        /// Angle in degrees matching CSS linear-gradient (0 = to top, 90 = to right, 180 = to bottom).
        angle: Option<f32>,
        stops: Vec<GradientStop>,
    },
    Radial {
        /// Normalized center in [0..1, 0..1], defaults to [0.5, 0.5].
        center: Option<[f32; 2]>,
        /// Normalized radius relative to min(width, height) * 0.5, defaults to 1.0.
        radius: Option<f32>,
        stops: Vec<GradientStop>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export, optional_fields)]
pub struct RectShadow {
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur: f32,
    pub spread: f32,
    #[ts(type = "string")]
    pub color: Color,
    pub inset: bool,
    /// Discard pixels inside the box to prevent darkening behind translucent panels.
    pub cutout: bool,
}

#[derive(Debug, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export, optional_fields)]
pub struct RectProps {
    pub width: Patch<f32>,
    pub height: Patch<f32>,
    #[ts(type = "string", optional)]
    pub background_color: Patch<Color>,
    pub gradient: Patch<RectGradient>,
    pub border_radius: Patch<BorderRadius>,
    pub border_width: Patch<BorderWidth>,
    #[ts(type = "string", optional)]
    pub border_color: Patch<Color>,
    pub shadows: Patch<Vec<RectShadow>>,
}
```

渐变停靠点上限为 `MAX_GRADIENT_STOPS = 4`（超出截断并输出警告，以满足 WebGL2 顶点属性限制）；省略 `position` 的停靠点自动均匀分布；少于 2 个停靠点时回退为 `backgroundColor` 纯色填充。

### 尺寸、布局与命中测试语义

- **自动包裹子节点**：显式指定 `width` / `height` 时固定对应轴尺寸；省略某轴时通过 `measure_children_layout_size` 按子元素布局尺寸自动计算，可用于胶囊按钮、标签与自适应卡片。
- **`border-box` 语义**：`borderWidth` 在 `width × height` 盒体内部向内绘制，不改变节点布局尺寸。
- **阴影边界分离**：阴影不扩大 `layout_size()` 与 `Focusable::contains` 命中范围；但视锥剔除与上报给批处理器的外阴影 `bounds` 按 `spread + 1.5 * blur + max(|offset_x|, |offset_y|)` 扩展，防止阴影被误剔除或漏判遮挡。
- **圆角命中测试**：`Focusable::contains` 在任一圆角半径大于 `0` 时使用四角圆角 SDF 判定，圆角外的透明角落不接收命中。

### 双管线与实例布局（WebGL2 / GLES 兼容）

`crates/nodes/src/renderer/shaders/rect.wgsl` 静态预编译两条管线，共享单位四边形顶点/索引缓冲（`@location(0)` 占 1 个属性槽位），且均不绑定 `@group(1)`（仅使用 `@group(0)` 的 `MVPMatrix`）：

**管线 A：`rect_pipeline`（盒体绘制，13 / 16 顶点属性，192B `RectInstance`，44 / 60 跨阶段插值标量）**

| Location | 字段 | 类型 | 说明 |
| --- | --- | --- | --- |
| 1 | `xform_0` | `vec4<f32>` | 全局 2D 仿射矩阵 `(a, b, c, d)` |
| 2 | `xform_1` | `vec4<f32>` | `(tx, ty, width, height)` |
| 3 | `radii` | `vec4<f32>` | `(tl, tr, br, bl)`（片元按 `min(w, h) * 0.5` 限制上限） |
| 4 | `border_widths` | `vec4<f32>` | `(top, right, bottom, left)` |
| 5 | `border_color` | `vec4<f32>` | 描边 RGBA |
| 6–9 | `color_0..color_3` | `vec4<f32>` | 纯色或最多 4 个渐变停靠点颜色 |
| 10 | `grad_stops` | `vec4<f32>` | 4 个停靠点的 `0.0..=1.0` 相对位置 `(p0, p1, p2, p3)` |
| 11 | `grad_params` | `vec4<f32>` | `(kind + stop_count * 4, angle_deg_or_radius, center_x, center_y)`；其中 `kind` 为 `0 = solid`、`1 = linear`、`2 = radial` |
| 12 | `tint_opacity` | `vec4<f32>` | `(tint_r, tint_g, tint_b, tint_a * global_opacity)` |

**管线 B：`shadow_pipeline`（解析 `erf` 阴影，7 / 16 顶点属性，96B `ShadowInstance`）**

| Location | 字段 | 类型 | 说明 |
| --- | --- | --- | --- |
| 1 | `xform_0` | `vec4<f32>` | 全局 2D 仿射矩阵 `(a, b, c, d)` |
| 2 | `xform_1` | `vec4<f32>` | `(tx, ty, width, height)` |
| 3 | `radii` | `vec4<f32>` | `(tl, tr, br, bl)` |
| 4 | `shadow_geom` | `vec4<f32>` | `(offset_x, offset_y, blur, spread)` |
| 5 | `shadow_color` | `vec4<f32>` | `(r, g, b, a * tint_a * global_opacity)` |
| 6 | `shadow_flags` | `vec4<f32>` | `(pad, is_inset, is_cutout, unused)` |

### 绘制顺序与片元算法

单个 `<rect>` 严格遵循 CSS 绘制顺序：**外阴影 → 盒体（填充 + 描边）→ 内阴影 → 子节点**。

1. **外阴影（`inset == false`）**：先于盒体提交，`quad` 按 `pad` 外扩，片元采用 Abramowitz & Stegun `erf` 近似解析积分计算圆角矩形高斯模糊；`cutout == true` 时丢弃盒体内部像素，避免半透明面板下方被阴影压暗。
2. **盒体（`rect_pipeline`）**：`quad` 四周外扩 `1.0` 逻辑像素防止抗锯齿羽化被三角形边界裁切。单次片元执行完成纯色/线性/径向渐变计算，并基于外圆角 SDF 与内圆角 SDF（按 `border_widths` 计算内盒尺寸与相邻边扣减后的圆角半径）的布尔差进行 Porter-Duff border-over-fill 合成；配合 `max(fwidth(dist), 0.75)` 保证 1px 非对称分割线锐利，最终输出预乘 Alpha `vec4(rgb * a, a)`。
3. **内阴影（`inset == true`）**：紧随盒体提交并裁剪在 `borderWidth` 以内的内边距盒圆角 SDF 内部，不会遮挡描边，同时盒体自身只需提交 1 个实例。

---

## `<sprite>` 四角独立圆角与实例化绘制

- `SpriteProps::border_radius` 使用共享类型 `BorderRadius`（`number | [tl, tr, br, bl]`），通过 `#[serde(untagged)]` 完全向后兼容单值 `number`。
- `SpriteInstance` 保持 128B（`8 × vec4<f32>`：`transform_0..3`、`local_bounds`、`uv_bounds`、`tint`、`border_radii`）：`vs_main` 由 `local_bounds` 推导 `box_size` 与局部坐标，`fs_main` 复用与 `rect.wgsl` 同构的 `sd_rounded_box_4` 进行片元阶段抗锯齿裁剪，免走离屏渲染通道。
- `SpriteRenderer` 使用 CPU 侧缓存的 `InstanceData` 并提交 `RenderCommand::DrawInstanced`（不持有每节点独立 GPU instance buffer），使共享同一纹理的精灵能够跨卡片合并绘制。

---

## `<clip>` 圆角裁剪

### 不采用 Stencil Buffer 的原因

主 RenderPass 及所有内置/外部插件渲染管线均使用 `depth_stencil: None`。在主通道强加 stencil attachment 会破坏现有管线兼容性，在关闭 MSAA 时产生圆角锯齿，并且使嵌套圆角裁剪的状态管理变得复杂。

### 双路径实现与命中测试

`ClipProps` 支持 `border_radius: Patch<BorderRadius>`：

1. **零圆角快路径（`is_zero()`）**：释放已持有的离屏纹理，发送 `BeginClip` / `EndClip` 走硬件 `set_scissor_rect`，零额外开销。
2. **非零圆角离屏路径（`!is_zero()`）**：
   - 在节点上按需分配离屏 `target_view` 与匹配当前 `sample_count` 的可选 `msaa_view`；
   - `collect_commands` 发送 `RenderCommand::BeginRenderTargetPass`；
   - `collect_post_commands` 发送 `RenderCommand::EndRenderTargetPass`，并以 `clip_rounded.wgsl` 提交全四边形合成 Draw：片元利用 `global_transform` 的逆 2×2 线性矩阵（`inv_xform_0`）与 `box_xform`（`(tx, ty, local_width, local_height)`）将 `stage_pos` 还原到局部空间计算四角圆角 SDF 抗锯齿遮罩 `mask`，仅对已包含全局透明度的离屏颜色乘以 `mask`，正确支持局部离屏裁剪、缩放与旋转且不产生双重透明度叠加。
3. **圆角命中测试**：`Clip::contains` 与 `Clip::contains_children` 在 `border_radius` 非零时复用四角圆角 SDF 判定，确保圆角外部不命中子节点。

---

## 2D 遮挡分层批处理器（Topological Layer Batcher）

### `RenderCommand` 协议扩展

`crates/core/src/core/render_command.rs` 定义以下跨线程渲染规范：

- `next_batch_resource_id() -> u64`：为批处理管线和 bind group 分配全局唯一非零 ID（`0` 保留给缺省 bind group）。
- `InstanceData`：`Inline { buf: [u8; 192], len: u8 }`（覆盖 `RectInstance` 192B、`SpriteInstance` 128B、`ShadowInstance` 96B，单实例零堆分配）或 `Heap(Vec<u8>)`。
- `RenderCommand::Draw`：`bind_group` 为 `Option<BindGroup>`（无纹理管线无需占位 bind group），并携带 `bounds: Option<Bound>`。
- `RenderCommand::DrawInstanced(InstancedDrawCommand)`：

```rust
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
```

### 分层不变量与正确性

`crates/core/src/core/batcher.rs` 在同一 RenderPass 内累积绘制命令，并在遇到以下边界时执行 `flush`：`BeginClip`、`EndClip`、`Barrier`、`CaptureBackdrop`、`BeginRenderTargetPass`、`EndRenderTargetPass`、`BeginOffscreenPass`、`EndOffscreenPass`、`EndFrame`。

- `DrawInstanced` 的合并键为 `BatchKey = (pipeline_id, bind_group_id, instance_stride)`；普通 `Draw` 分配唯一的 `LayerKey::Standalone(id)`（独立成批次，仍携带 `bounds` 参与遮挡判定）。
- 两个包围盒仅在严格内部相交时（开区间 `<` 判断）视为重叠，使零间距紧贴排列的兄弟元素仍可合并。
- `bounds: None` 被保守视为全舞台障碍（`mask = u64::MAX`），直接放置于新顶层，保证未上报边界的自定义/外部渲染器顺序安全。
- 新图元 `D` 入队时，其目标层 `layer(D)` 满足：
  - 与已入队图元 `P` 不重叠：无顺序约束；
  - 与 `P` 重叠且 `key` 相同：`layer(D) >= layer(P)`（同层内保持入队顺序）；
  - 与 `P` 重叠且 `key` 不同：`layer(D) >= layer(P) + 1`（严格位于 `P` 上方）。

**正确性**：任意一对重叠图元 `(P, D)`（`P` 先入队）在按 `layer` 升序、同层按 `key` 分桶、桶内保序提交时，其相对绘制先后与原始深度优先画家顺序严格等价；任意不重叠图元之间混合互不影响，可安全重排合并。

### 加速结构与每帧共享缓冲

- **8×8 粗网格 `u64` 位掩码**：将舞台逻辑区域划分为 8×8 共 64 格。每个图元与每个 `PlannerLayer` 维护 `u64` 覆盖掩码。`LayerPlanner` 从顶层向下扫描，位与为 `0` 时整层跳过；命中时再检查精确 AABB 重叠。
- **`uniform_key` $O(1)$ 快路径**：每个 `PlannerLayer` 跟踪 `uniform_key: Option<LayerKey>`。当整层仅包含同一种 `LayerKey` 时，第 0 层无需逐项扫描即可直接复用返回，避免高重叠同键精灵场景退化为 $O(N^2)$。
- **`InstanceBufferArena` 每帧共享实例缓冲**：维护 16B 对齐的动态增长 GPU 顶点缓冲（`VERTEX | COPY_DST`），在 `BeginFrame` / `Barrier` / `EndFrame` 重置游标。`flush` 时通过 `StagingBelt` 将合并批次的实例数据写入连续区间，以 `set_vertex_buffer(1, buffer.slice(offset..end))` + `draw_indexed` 提交，消除每节点独立缓冲分配并规避 WebGL2 `first_instance` 限制。

### 内置渲染器约定与典型分层效果

所有内置渲染器（`TextRenderer`、`InputRenderer`、`AnimationRenderer`、`ShaderRenderer`、`BackdropRenderer`、`VideoRenderer` 等）在提交 `RenderCommand::Draw` 时上报 `bounds: Some(*node.base().global_content_bounds())`；无 `@group(1)` 的管线（如 `InputRenderer` 的纯色覆盖管线）直接传递 `bind_group: None`。

以 50 张互不重叠的嵌套卡片树 `root -> 50 × (rect卡片 -> 子rect + 封面sprite + 角标rect + text)` 为例，分层结果如下：

| 层级 | 合并内容 | Draw Call |
| --- | --- | --- |
| Layer 0 | 50 张卡片的外阴影（`shadow_pipeline`） | 1 |
| Layer 1 | 50 张卡片背景 + 50 个子 `<rect>`（`rect_pipeline`） | 1 |
| Layer 2 | 50 张封面 `<sprite>`（同纹理自动合并） | 独立纹理数 |
| Layer 3 | 50 个盖在封面上的角标 `<rect>` | 1 |
| Layer 4 | 50 张卡片的 `<text>`（上报 `bounds` 不阻断前 4 层） | 按节点 |
| Layer 5+ | 覆盖在卡片上方的弹层（自动抬升） | 按遮挡层 |

---

## 双端装配与 `@momoyu-ink/kit` 约定

1. **双端注册**：`crates/app/src/lib.rs`（`register_builtins`）与 `crates/myui/src/assembly.rs`（`register_ui_builtins`）均注册 `"rect"` 节点与 `RectRenderer`，并以当前 `sample_count` 初始化 `ClipRenderer::new`。
2. **TypeScript 类型与 JSX**：`@momoyu-ink/kit` 导出生成的 `RectProps`、`BorderRadius`、`BorderWidth`、`RectGradient`、`GradientStop`、`RectShadow`、`SpriteFit` 等类型，在 `declaration.ts` 声明 `<rect>` JSX intrinsic element，并在 `spring/primitives.ts` 注册 `animated.rect`。
3. **`<BoxShadow>` 与预设工具**：`<BoxShadow>` 公开 Props 保持不变，内部渲染为 `<rect backgroundColor="transparent" shadows={...} />`（解析 `erf` 高斯模糊、零运行期 WGSL 编译、无额外布局偏移）。同时导出 `resolveBoxShadowPreset(options)`，支持将操作系统原生 elevation 预设（Windows Fluent 2 / macOS）直接传入 `<rect shadows={...} />` 以单节点绘制阴影、填充与描边。
