# RFC：按需脏绘（On-Demand / Dirty-Driven Redraw）

- **状态**：已接受
- **日期**：2026-12-29
- **作者**：末语项目组
- **适用范围**：`moyu_pal`、`moyu_core`、`moyu_nodes`、`moyu_live2d`、`moyu_spine`、`moyu_ops`、`moyu_app`
- **相关实现**：`crates/platform/src/config.rs`、`crates/core/src/{core.rs,core/handle_events.rs,core/render.rs,nodes/node.rs,nodes/null_renderer.rs,traits/renderer.rs,utils/fps_meter.rs}`、`crates/ops/src/node.rs`、`crates/app/src/splash.rs`、`crates/nodes/src/nodes/{backdrop.rs,input.rs,video.rs}`、`crates/nodes/src/renderer/*.rs`、`crates/live2d/src/renderer.rs`、`crates/spine/src/renderer.rs`
- **相关 RFC**：[myui 通用 GUI 运行库与桌面能力](./2026-12-26-myui.md)、[\<rect\> 矢量盒图元、圆角裁剪与 2D 遮挡分层批处理](./2026-12-27-rect-and-batching.md)、[系统外观感知与圆角/自定义 Shader Backdrop](./2026-12-27-appearance-and-backdrop.md)、[窗口系统抽象](./2026-09-06-window-system-abstraction.md)、[无窗口运行](./2026-10-22-headless-runtime.md)

## 摘要

本文定义末语引擎的**按需脏绘（On-Demand / Dirty-Driven Redraw）**规范：以**消除静态画面上的冗余 GPU 渲染与合成开销**为核心目标，在 `Graphics::update()` 的 Pass A 中紧跟 `renderer.prepare()` 之后、仅在帧尚未标脏时对可见节点执行只读 `Renderer::needs_redraw()` 检查（复用既有零分配的 `walk_nodes_enter_leave_logical`，零额外遍历、零额外加锁）。Pass B 结束后若场景仍干净，则直接提前返回、跳过 `BeginFrame` 与整个 Pass C，使渲染线程休眠、GPU 占用降为 0。

方案由 4 个正交部分构成：

1. **默认开启的配置开关（`onDemandRedraw: true`）**：在 `MoyuConfig` 中新增开关，明确与 `limitFPS` 及 `myui::FramePacing` 的组合规则。
2. **只读 `Renderer::needs_redraw(&self, node: &dyn Node, now: f64) -> RedrawStatus` 与按存活期回退**：默认返回 `RedrawStatus::Unsupported`；既有必需方法 `Renderer::update(...)` 签名与语义不变。活跃可见节点返回 `Unsupported` 时输出一次性 `log::warn!` 并在其存活期间强制绘制，移除或隐藏后自动恢复跳过 GPU 提交。回退状态仅使用单个 `AtomicBool` 表示。
3. **单遍 Pass C 与零额外命令队列**：`Core::dirty` 为单个 `Arc<AtomicBool>`（覆盖首帧、DPI 变化与场景树增删入口）；`Resized` / `Resumed` 与截图直接复用 `Graphics` 既有的 `need_reconfigure` 与 `snapshot_requested`；节点属性/布局变更由 Pass B 的 `NodeBase::update() -> bool` 自动捕获。干净帧在 `BeginFrame` 之前提前返回，无需暂存队列，也不复制 Pass C。
4. **零侵入既有事件循环、插件与 JS `requestAnimationFrame`**：CPU 侧 `prepare()` / `update()`、`Plugin::update()`、JS 定时器与 `requestAnimationFrame` 维持既有周期运行，天然兼容异步加载、自驱动画、剧本 `wait`、手柄与 Steam 回调。

## 背景

在未启用按需脏绘前，`moyu` 与 `myui` 每帧都会无条件执行 `BeginFrame`、命令收集、`DrawBatcher` 分层批处理、`surface.acquire()`、`RenderPass`、GPU 提交与 `present()`：

- 静态桌面 GUI 页面与视觉小说静止待机画面上，场景没有任何视觉变化，却依然每秒触发 60–120 次 GPU 渲染与桌面合成，造成不必要的显卡功耗、显存带宽占用与掉电。
- 内容未变化时的 CPU 场景树遍历本身非常轻量；若为了省掉这部分 CPU 而引入 0Hz 事件循环全休眠，则必须为全部异步资源、字体、媒体、`Plugin` 轮询、JS `requestAnimationFrame` 和节点内部动画建立事前唤醒与未来时间预测机制，复杂度和漏唤醒冻结风险大幅上升。
- Pass A（`prepare` + `measure`）与 Pass B（`NodeBase::update` + `arrange` + `bounds`）从不向渲染命令通道发送命令，只有 Pass C 负责写缓冲与绘制提交；且 Pass A 已经持有节点写锁与 `renderers` 查表。因此在 Pass A 内紧跟 `prepare()` 之后执行只读 `needs_redraw()` 检查，可使静态帧仅遍历 **2 遍**（Pass A + Pass B）、脏帧维持原本的 **3 遍**（零新增遍历），同时对 `Renderer::update()` 与 Pass C 保持零侵入。

## 目标

- 静态 GUI 页面与视觉小说静止待机画面达到 **0% GPU 渲染与合成占用**（渲染线程阻塞等待命令，`frame` 不再递增，`fps` 为 `0.0`），CPU 仅执行 2 遍无排序的逻辑树遍历（Pass A + Pass B）。
- 脏帧与高频动画场景（如 `bunnymark`）在已标脏后跳过剩余 `needs_redraw()` 检查，维持原本的单遍 Pass C（共 3 遍），零额外开销。
- 全部 14 个内置渲染器实现只读 `needs_redraw()`，无需修改 `Renderer::update()` 或在 `Clip` / `Filter` / `Backdrop` 中额外缓存参数。
- 第三方或自定义渲染器无需修改即可编译运行，并在活跃期间安全回退持续绘制，移除/隐藏后自动恢复跳过 GPU 提交。
- 无需修改 `Plugin` trait、异步资源加载器与 JS `requestAnimationFrame` polyfill。
- Desktop、Android、Web 与 Headless 平台行为一致。

## 非目标

- **0Hz CPU 事件循环全休眠**：需要连同 CPU 一起停摆的场景（例如 `myui` 隐藏浮层释放 DirectFlip 路径）继续由既有的 `FramePacing::Paused` 覆盖。
- **局部区域 / 脏矩形（Damage Rect）GPU 重绘**：脏帧仍执行全表面重绘。
- **多窗口拆分与打破 `Core` / `QuickVM` 全局单例**。

## 总体架构与数据流

```mermaid
flowchart TD
  TICK["既有帧调度触发\nGraphics::update()"]
  CORE_DIRTY["Core::dirty.swap(false)\n+ 读取 snapshot_requested / need_reconfigure"]
  PASS_A["Pass A（walk_nodes_enter_leave_logical + hidden_depth）\nprepare()\n若 track_on_demand && !frame_dirty && is_visible\n紧接着调用只读 renderer.needs_redraw(node, now)\n随后 measure()"]
  PASS_B["Pass B\narrange() / NodeBase::update() / bounds()\n汇总 frame_dirty"]
  DECIDE{"track_on_demand\n且 !frame_dirty?"}
  SKIP["Web 保持 request_redraw()\nupdate_fps_meter(false)\n直接返回 Ok(())"]
  PASS_C["既有单遍 Pass C\nBeginFrame -> update + collect -> EndFrame\nupdate_fps_meter(true)"]

  TICK --> CORE_DIRTY --> PASS_A --> PASS_B --> DECIDE
  DECIDE -- "是（全干净）" --> SKIP
  DECIDE -- "否（脏帧 / 不支持 / 压测 / 关闭按需）" --> PASS_C
```

## 详细设计

### 1. 配置项与帧调度正交规则（`MoyuConfig`）

在 [crates/platform/src/config.rs](../crates/platform/src/config.rs) 的 `MoyuConfig` 中新增字段（依赖既有 `#[serde(default, rename_all = "camelCase")]`，JSON 字段名为 `onDemandRedraw`）：

```rust
/// Whether to skip GPU rendering on frames with no visual changes after `update()`.
/// Defaults to `true`.
pub on_demand_redraw: bool,
```

默认值：`true`。与 `limitFPS` 及 `myui::FramePacing` 的组合语义如下：

| `FramePacing`（`myui`） | `onDemandRedraw` | `limitFPS` | 调度行为 |
| --- | --- | --- | --- |
| `Paused` | 任意 | 任意 | **强制 0fps CPU/GPU**（既有语义，例如附庸窗隐藏释放 DirectFlip） |
| `NativeRefresh` / `FixedInterval` | `false` | `true` | 持续绘制，跳过 `needs_redraw` 并按显示器刷新率 / `FixedInterval` 限速 |
| `NativeRefresh` / `FixedInterval` | `false` | `false` | 压测模式：持续无上限绘制，跳过 `needs_redraw` |
| `NativeRefresh` / `FixedInterval` | `true` | `false` | 压测模式：**视为强制持续无上限绘制**，跳过 `needs_redraw` |
| `NativeRefresh` / `FixedInterval` | `true` | `true` | **默认模式**：脏帧正常进入 Pass C 提交 GPU 绘制；干净帧提前返回跳过 GPU 帧提交 |

### 2. `Renderer::needs_redraw` 与按存活期回退

在 [crates/core/src/traits/renderer.rs](../crates/core/src/traits/renderer.rs) 中定义只读检查方法与状态枚举，`Renderer::update(...)` 保持为既有必需方法：

```rust
/// Whether a renderer needs a GPU frame after Pass A/B updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedrawStatus {
    /// This renderer has not opted into on-demand redraw.
    /// Triggers a one-time warning and forces rendering while its node is active.
    Unsupported,
    /// No visual output changed this frame.
    Clean,
    /// Visual output or GPU resources need updating; submit a frame.
    Dirty,
}

pub trait Renderer {
    // ... existing methods ...

    /// Read-only check called in Pass A right after `prepare` on otherwise-clean visible nodes.
    ///
    /// Defaults to [`RedrawStatus::Unsupported`] so custom renderers keep rendering
    /// continuously while their visible nodes are active.
    #[allow(unused_variables)]
    fn needs_redraw(&self, node: &dyn Node, now: f64) -> RedrawStatus {
        RedrawStatus::Unsupported
    }

    fn update(
        &mut self,
        node: &mut dyn Node,
        device: &Device,
        queue: &Queue,
        render_queue: &RenderCommandSender,
        payload: &RendererUpdatePayload,
    );
}
```

#### 按存活期回退语义

- `Graphics` 维护一个 `warned_unsupported_redraw: AtomicBool`（零堆分配、零循环内额外加锁）。
- 在 Pass A 内通过 `hidden_depth: Cell<usize>` 跟踪有效可见性；仅在 `track_on_demand && !frame_dirty && is_visible` 时紧跟 `renderer.prepare()` 调用 `renderer.needs_redraw()`：
  - 任意可见节点返回 `RedrawStatus::Unsupported` 时，本帧 `has_unsupported = true`、`frame_dirty = true`（强制进入 Pass C 提交 GPU 帧）。
- Pass B 结束后：
  - 若 `track_on_demand && has_unsupported`，首次出现时通过 `self.warned_unsupported_redraw.swap(true, Ordering::Relaxed)` 输出一次性警告：
    ```rust
    log::warn!(
        "Active renderer does not support on-demand redraw; falling back to continuous rendering while its nodes are active"
    );
    ```
  - 若 `track_on_demand && !frame_dirty`（完整扫完所有可见节点且全部 `Clean`），直接跳过 Pass C；不支持的节点移除或隐藏后，引擎**自动恢复跳过 GPU 提交**。
- 启动时无条件注册但当前场景未挂载的渲染器（如 `Live2dRenderer` / `SpineRenderer`）不会触发警告或回退。

#### 内置渲染器适配矩阵（14 个）

| 渲染器 | 文件 | `needs_redraw` 判定逻辑 | 备注 |
| --- | --- | --- | --- |
| `VoidRenderer` | `crates/core/src/nodes/null_renderer.rs` | 始终返回 `Clean` | 无状态 |
| `RectRenderer` | `crates/nodes/src/renderer/rect.rs` | 始终返回 `Clean` | 属性/变换变化已由 Pass B 捕获 |
| `ClipRenderer` | `crates/nodes/src/renderer/clip.rs` | 始终返回 `Clean` | 尺寸/圆角/变换变化已由 Pass B 捕获，无需参数缓存 |
| `OffscreenPassRenderer` (`Filter`) | `crates/nodes/src/renderer/filter.rs` | 始终返回 `Clean` | 参数/变换变化已由 Pass B 捕获，无需参数缓存 |
| `ShaderSlotRenderer` | `crates/nodes/src/renderer/shader.rs` | 始终返回 `Clean` | 子节点变化由父/子脏标志及 `ShaderRenderer` 捕获 |
| `SpriteRenderer` | `crates/nodes/src/renderer/sprite.rs` | `node.base().needs_update_vertices() && sprite.texture_id.load().is_some()` 为 `true` 时 `Dirty`，否则 `Clean` | 纹理就绪后 `prepare()` 会标脏顶点 |
| `BackdropRenderer` | `crates/nodes/src/renderer/backdrop.rs` | `(shader_pipeline.is_some() && shader_uses_time) \|\| shader_dirty`（检测 WGSL 中的 `builtins.time` / `builtins.time_delta` / `builtins.frame`）或待加载 `File` shader 资源已就绪时 `Dirty`，否则 `Clean` | 静态自定义 shader 保持 `Clean`，无需缓存 `BackdropParams` |
| `TextRenderer` | `crates/nodes/src/renderer/text.rs` | `needs_update_vertices() \|\| print_start_time.is_some()` 时 `Dirty`，否则 `Clean` | SDF 图集上传通过 `TextGpu::sync_atlas(queue)` 延后至 Pass C，跳过帧零 GPU 上传 |
| `InputRenderer` | `crates/nodes/src/renderer/input.rs` | 滚动、光标闪烁翻转、overlay、`blink_reset` 或 `needs_update_vertices()` 时 `Dirty`，否则 `Clean` | 聚焦静止时仅在光标翻转帧提交（约 2fps）；图集上传同样延后至 Pass C |
| `AnimationRenderer` | `crates/nodes/src/renderer/animation.rs` | `view.is_some() && (needs_update_vertices() \|\| (decoder.is_some() && frame_deadline.is_none_or(\|d\| now >= d)))` 时 `Dirty`，否则 `Clean` | 等待下一帧到期期间返回 `Clean` |
| `ShaderRenderer` | `crates/nodes/src/renderer/shader.rs` | `matches!(time_control, Auto \| Manual) && playing`、活跃 `Transition`、内部脏标志或待加载 `File` shader 已就绪时 `Dirty`，否则 `Clean` | 暂停的 `Manual` / `Auto` 与 `Transition` 稳定态返回 `Clean` |
| `VideoRenderer` | `crates/nodes/src/renderer/video.rs` | 处于 `Playing \| Loading`、`needs_update_vertices()` 或新帧 `pts_us != last_uploaded_pts` 时 `Dirty`，否则 `Clean` | 暂停/停止/结束后返回 `Clean` |
| `Live2dRenderer` | `crates/live2d/src/renderer.rs` | 新 `snapshot`、模型/epoch 切换或纹理全部就绪/出错时 `Dirty`，否则 `Clean` | 无模型或静止时返回 `Clean` |
| `SpineRenderer` | `crates/spine/src/renderer.rs` | 新 `snapshot`、模型/epoch 切换或纹理全部就绪/出错时 `Dirty`，否则 `Clean` | 无模型或静止时返回 `Clean` |

### 3. 脏标志与 `Graphics::update()` 流程

1. **入口清脏（无竞态）**：`Graphics::update()` 在遍历场景树**之前**执行 `self.dirty.swap(false, Ordering::AcqRel)`，并直接检查既有的 `snapshot_requested` 与 `need_reconfigure`。遍历期间任何并发 JS 修改都会重新置位 `dirty = true`，下一拍必然重新绘制。
2. **Pass A 内联检查（零额外遍历）**：在 `walk_nodes_enter_leave_logical` 中用 `hidden_depth: Cell<usize>` 屏蔽不可见及 `ShadowKind::Rendering` 子树（如 `<shader-slot>` 非当前渲染通道），避免对 Pass C 不会消费的子节点误报 `Dirty`；紧跟 `renderer.prepare()` 之后、当 `track_on_demand && !frame_dirty && is_visible` 时调用只读 `renderer.needs_redraw(child.as_ref(), timestamp)`（直接复用已持有的 `child` 与 `renderers` 锁，无 `children_in_paint_order()` 克隆与排序）。
3. **Pass B 自动捕获变换/布局变动**：`NodeBase::update(&mut self, parent, force) -> bool` 返回本节点本帧是否实际重算了 `transform` / `global_transform` / `global_opacity`。
4. **Pass B 后决策与跳过**：
   - 若 `track_on_demand && has_unsupported`：首次出现时打印一次性 `warn`。
   - 若 `track_on_demand && !frame_dirty`：`#[cfg(web)]` 下保持调用 `window_system.request_redraw()` 以维持浏览器 tick 循环，调用 `self.update_fps_meter(false)` 后直接 `return Ok(())`。
   - 否则直接进入既有的单遍 Pass C（`BeginFrame` -> `update` / `should_collect_commands` / `collect_commands` / `collect_post_commands` -> `EndFrame`），末尾调用 `self.update_fps_meter(true)`。
5. **渲染 FPS 统计规则**：`FpsMeter::tick(&self, rendered: bool) -> bool` 直接按 `rendered` 决定是否递增计数，使 `showFPS` 标题与 `debug_state.fps` 在静态画面上准确衰减到 `0.0`。

### 4. 脏源覆盖（复用既有状态 + 边界 `mark_dirty`）

- **节点属性与布局变更（零手动标记）**：
  - 全部视觉 setter（`x`/`y`/`scale`/`rotation`/`skew`/`anchor`/`pivot`/`visible`/`tint`/`opacity`/`z_index`/尺寸）与全部内置节点的 `update_properties` 均已调用 `pend_update()` / `pend_prepare()`，由 Pass B 的 `NodeBase::update() -> bool` 自动捕获。
  - `Input` 编辑态变更（焦点、选区、输入、IME、滚动、光标闪烁）已由其内部脏标志覆盖并经 `InputRenderer::needs_redraw` 上报。
  - `NodeBase` 的子节点增删方法保持纯净，不调用 `pend_update()`，不触发兄弟节点级联刷新，也不跨层调用 `Core`。
- **复用 `Graphics` 既有状态（零额外 `mark_dirty()`）**：
  - `Resized` 与 `Resumed` 经 `need_reconfigure` 自动置 `frame_dirty = true`；
  - 调试器截图经 `snapshot_requested` 自动置 `frame_dirty = true`。
- **显式 `Core::mark_dirty()` 仅保留在以下边界处**：
  1. **首帧启动**：`Core::dirty` 初始值为 `true`。
  2. **DPI 变化**：[handle_events.rs](../crates/core/src/core/handle_events.rs) 中的 `ScaleFactorChanged`。
  3. **场景树增删入口**：[crates/ops/src/node.rs](../crates/ops/src/node.rs) 的 5 个增删函数与 [crates/app/src/splash.rs](../crates/app/src/splash.rs) 的 2 处增删。
- **异步资源与插件路径**：异步纹理/文本文件/字体/动画/视频/骨骼模型加载、JS `requestAnimationFrame`、`setTimeout`/`setInterval` 与所有 `Plugin` 轮询均维持既有 CPU tick 周期运行，数据到达或状态改变的当帧由 `prepare()` / `needs_redraw()` 自然返回 `RedrawStatus::Dirty`。

## 兼容性与平台边界

- **第三方与自定义渲染器**：未覆写 `needs_redraw()` 时默认返回 `RedrawStatus::Unsupported`，无需修改即可编译运行，仅在可见节点活跃期间输出一次性警告并维持持续绘制；节点移除或隐藏后自动恢复跳过 GPU 提交。
- **Web 平台**：跳过 GPU 提交时在 `#[cfg(web)]` 分支中继续调用 `window_system.request_redraw()`，防止浏览器端 tick 循环中断。
- **Desktop / Android / Headless 一致性**：按需脏绘决策完全位于 `Graphics::update()` 内，跨平台共用同一套语义；在配置中设置 `"onDemandRedraw": false` 或 `"limitFPS": false` 可立即恢复持续绘制。
- **静态状态观察方式**：静止跳过帧期间 `debug_state.frame` 停止自增且 `fps == 0.0`，但 `uptimeMs` 持续增长且 `paused == false`，可据此区分“跳过静止帧”与“渲染卡死”。
- **文本图集同步**：`TextGpu::sync_atlas(queue)` 置于 Pass C 的 `update()` 中，确保 `prepare()` 仅执行 CPU 排版而不向 GPU 提前上传图集。

## 替代方案

| 方案 | 取舍 |
| --- | --- |
| 0Hz CPU 事件循环休眠与事前时间预测调度 | 需要为全部异步资源、字体、媒体、`Plugin` 轮询、`requestAnimationFrame` 与节点动画建立唤醒钩子和未来时间预测，复杂度高且存在漏唤醒冻结风险。0% CPU 场景继续由 `myui` 的 `FramePacing::Paused` 覆盖。 |
| `Renderer::update_dirty` + 内部暂存队列 + 双份 Pass C | 将脏检查放入 `Renderer::update()` 会迫使引入额外暂存命令队列、复制 Pass C，并要求在 `Clip` / `Filter` / `Backdrop` 中额外缓存参数以避免在 `BeginFrame` 前发送 `WriteBuffer`。改为 Pass A 内联只读 `needs_redraw()` 后上述复杂度全部消失。 |
| Pass B 与 Pass C 之间独立 `walk_nodes_enter_leave` 检查遍 | 会额外触发 `children_in_paint_order()` 的 `Vec` 克隆排序与节点/渲染器二次加锁（静态帧 3 遍、脏帧 4 遍）。合并进 Pass A 后静态帧降为 2 遍、脏帧维持 3 遍。 |
| 在 `Graphics` 中维护未适配渲染器名称 `HashSet` | 引入堆分配与额外锁开销；单个 `AtomicBool` 足够表达回退警告状态。 |
