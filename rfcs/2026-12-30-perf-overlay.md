# RFC：内置性能浮层（Performance Overlay）

- **状态**：已接受
- **日期**：2026-12-30
- **作者**：末语项目组
- **适用范围**：`moyu_pal`、`moyu_resource`、`moyu_core`
- **相关实现**：`crates/platform/src/config.rs`、`crates/resource/src/lib.rs`、`crates/core/src/{core.rs,core/handle_events.rs,core/render.rs,core/perf/mod.rs,core/perf/overlay.rs}`、`crates/core/static/{perf-font-atlas.png,Inconsolata-OFL.txt}`（原 `crates/core/src/utils/fps_meter.rs` 已并入 `core/perf/mod.rs`）
- **相关 RFC**：[按需脏绘](./2026-12-29-on-demand-redraw.md)、[运行时调试检查](./2026-12-10-runtime-debug-inspection.md)、[窗口系统抽象](./2026-09-06-window-system-abstraction.md)

## 摘要

本文定义末语引擎的**内置性能浮层（Performance Overlay）**规范：在 `moyu_core` 的主渲染通道末尾按表面逻辑坐标叠画单行性能条带，取代此前通过修改窗口标题显示 FPS 的方式。

方案由 4 个部分构成：

1. **渲染管线末端的独立 HUD 层**：在 `RenderCommand::EndFrame` 中紧跟 `flush_batcher` 后执行单次 `draw`，仅依赖 `moyu_core`、`moyu_image` 与 `wgpu`。浮层不创建场景节点，不计入节点数与绘制批统计，也不受 `stageSize` 缩放和黑边影响。
2. **内嵌 8-bit 灰度等宽图集**：将 Inconsolata SemiBold（`wght=600`）的可打印 ASCII（`0x20–0x7E`）预生成为 448×216 的 8-bit 灰度 PNG（约 7 KB，附 SIL OFL-1.1 许可）。浮层首次开启时才解码并上传为 `R8Unorm` 纹理与创建管线，默认关闭时不分配 GPU 资源。
3. **单行开发指标与节流刷新**：以全小写紧凑格式展示帧率或静止状态、平滑 CPU 更新耗时、绘制调用数（输出/输入）、活跃节点数与已缓存资源数；文本每 250 ms 更新一次，其余帧复用顶点缓冲。
4. **会话开关与按需脏绘协作**：提供配置字段 `showPerf` 控制启动时初始显隐，`Shift+F12` 仅切换当前会话状态；在开启 `onDemandRedraw` 时，帧率跌至 `0.0` 后仅额外提交 1 帧刷新为 `0.0 idle`，之后保持跳过 GPU 提交。

## 背景

此前引擎通过 `Graphics::update_fps_meter()` 每秒调用 `window_system.set_title("fps(rendering): ...")` 显示帧率：

- 会覆盖项目自身的窗口标题；
- 在全屏、无边框自绘标题栏、Web 与移动端上无法稳定可见；
- 只能展示单一帧率数值，日常开发无法同时查看 CPU 更新耗时、绘制调用合并情况、节点数与资源缓存数。

性能浮层是观测工具，应当与被观测的场景树、批处理统计、用户字体配置以及按需脏绘调度保持隔离。在主渲染通道末尾直接绘制可满足上述约束，且改动集中在 `moyu_core` 内，不要求上层应用或 `moyu_nodes` 配合注册节点或插件。

## 目标

- 在所有使用 `moyu_core` 的运行入口（`moyu`、`myui`、Web、Android）中一致地提供左上角性能条带，取代修改窗口标题的 FPS 显示。
- 不向场景树插入节点，不影响 `node_map.len()`、`BatchStats`、命中测试与布局测量。
- 即使项目 `fontFile` 配置错误或加载失败，浮层仍能正常显示清晰的等宽文本。
- 默认关闭时零纹理、零管线、零顶点缓冲分配；开启后仅增加 1 次绘制调用。
- 与 `onDemandRedraw` 协作，静止页面仍保持跳过 GPU 提交。

## 非目标

- 不提供可拖拽面板、折线图、多行展开或运行期字号调节界面。
- 不采集进程内存、显存占用或 JS 堆大小。
- 不持久化 `Shift+F12` 切换后的显隐状态，也不回写配置文件。

## 总体架构与数据流

```mermaid
flowchart TD
  CFG["MoyuConfig::show_perf\n启动初始值"] --> VIS["PerfMonitor::overlay_visible\n(AtomicBool, 会话内)"]
  KEY["WindowSystemEvent::Key\nShift+F12 非 repeat KeyDown"] --> TOGGLE["Graphics::toggle_perf_overlay()\n翻转开关并置 dirty = true"]
  TOGGLE --> VIS

  UPDATE["Graphics::update()"] --> DECIDE{"track_on_demand\n且 !frame_dirty?"}
  DECIDE -- "是" --> IDLE{"perf.on_skipped_frame()\n触发一次性 0.0 idle 刷新?"}
  IDLE -- "否" --> SKIP["跳过 Pass C 与 GPU 提交"]
  IDLE -- "是" --> FLUSH["is_idle_hud_flush = true"]
  DECIDE -- "否" --> RESET["perf.on_dirty_frame()\n正常执行 Pass C"]
  FLUSH --> PASSC["Pass C 结束后\n仅 !is_idle_hud_flush 时调用\nperf.on_submitted_frame(elapsed)"]
  RESET --> PASSC

  PASSC --> END["Graphics::render()\nRenderCommand::EndFrame"]
  END --> FLUSHB["flush_batcher(...)"]
  FLUSHB --> CHECK{"perf.overlay_visible()?"}
  CHECK -- "是" --> DRAW["perf.draw_overlay()\n懒初始化 PerfOverlay\n重设 viewport / scissor 并单次 draw"]
  CHECK -- "否" --> DONE["结束 RenderPass 并提交"]
  DRAW --> DONE
```

## 详细设计

### 1. 配置语义与快捷键

- `MoyuConfig::show_perf`（JSON 字段名 `showPerf`）用于控制启动时是否显示内置性能浮层。
- `Graphics` 仅持有单个 `perf: PerfMonitor` 字段，在 `Graphics::from_parts` 中以 `PerfMonitor::new(get_engine_config().show_perf)` 初始化。
- 原 `crates/core/src/utils/fps_meter.rs` 与 `Graphics::update_fps_meter()` 合并进 `PerfMonitor`；`crates/core/src/core/render.rs` 不再包含帧率/耗时统计细节或 `window_system.set_title(...)` 调用。
- `Core::handle_window_system_event` 在处理 `WindowSystemEvent::Key` 时检查 `input.kind == KeyboardEventKind::KeyDown && !input.repeat && input.modifiers.shift && (input.code == "F12" || input.key == "F12")`，命中后调用 `graphics.toggle_perf_overlay()`（翻转 `PerfMonitor::overlay_visible` 并置位 `self.dirty = true`）。
- 按键事件照常继续传给 `editable.handle_keyboard_input` 与 `dispatch_keyboard_event`，不引入跨线程同步返回值通道。

### 2. 字符图集与单次绘制管线

- **资产位置**：
  - `crates/core/static/perf-font-atlas.png`：由 Inconsolata 可变字体实例化 `wght=600, wdth=100`（Inconsolata SemiBold）后生成，覆盖 ASCII `0x20–0x7E` 共 95 个字符，排列为 16×6 网格。
  - `crates/core/static/Inconsolata-OFL.txt`：对应的 SIL OFL-1.1 许可文件。
- **格式与尺寸**：采用 8-bit 单通道灰度 PNG（`color_type = 0`，`bit_depth = 8`，`zlib` 压缩级别 9），尺寸 448×216（单元格 `28×36`，字号 28px，2× 超采样对应 14px 逻辑显示尺寸）。
- **懒加载与解码**：`PerfMonitor::overlay` 为 `RefCell<Option<PerfOverlay>>`，仅在 `overlay_visible()` 为 `true` 且到达 `EndFrame` 时初始化，并通过 `PerfSnapshot` 接收当帧汇总数据。使用 `moyu_image::decode` 解码（灰度图展开为 RGBA8 后取 `px[0]`），上传为 `TextureFormat::R8Unorm` 纹理并使用线性采样。
- **着色器与缓冲**：
  - 单份内联 WGSL，顶点属性为 `{ pos: vec2<f32>, uv: vec2<f32>, color: vec4<f32> }`。
  - `uv.x < 0.0` 时直接输出背景色；否则读取 `R8Unorm` 纹理 `r` 通道作为字符透明度与文字颜色相乘。
  - 预分配上限 `128` 字符的顶点缓冲（`(1 + 128) * 6` 个顶点），第 1 个矩形绘制背景条带，其余矩形绘制非空格字符。
- **布局常量（表面逻辑像素）**：
  - `ORIGIN_X = 0.0`、`ORIGIN_Y = 0.0`（紧贴窗口左上角）；
  - `PAD_X = 10.0`、`PAD_Y = 1.0`；
  - `FONT_SCALE = 0.5`（步进 `7.0`、字符矩形 `14.0×18.0`、左偏移 `-3.5`）；
  - `BG_COLOR = [0.06, 0.07, 0.09, 0.78]`、`TEXT_COLOR = [0.95, 0.96, 0.98, 1.0]`；
  - `REFRESH_INTERVAL = 250ms`。
- **视口保护**：入口处检查 `viewport_physical_size` 与 `surface_logical_size` 均大于 `0`；绘制前调用 `pass.set_viewport(...)` 与 `pass.set_scissor_rect(...)` 覆盖全表面，避免被前序裁剪或舞台视口影响。若 `current_pass` 已结束，通过 `begin_main_render_pass(..., clear = false)` 按 `LoadOp::Load` 续开。

### 3. 指标定义与刷新策略

单行全小写文本包含 5 个数值字段：

- 活跃态：`{fps:.1} fps | {ms:.1}ms | dc {output}/{input} | nodes {node_count} | assets {asset_count}`
- 静止态：`0.0 idle | {ms:.1}ms | dc {output}/{input} | nodes {node_count} | assets {asset_count}`

各字段来源：

| 字段 | 来源 | 含义 |
| --- | --- | --- |
| `fps` / `idle` | `PerfMonitor::fps()` | 最近统计周期内实际提交渲染的帧率；为 `0.0` 时显示 `0.0 idle` |
| `ms` | `PerfMonitor::frame_time_ms` | `Graphics::update()` 的 CPU 耗时指数滑动平均（权重 `0.8 * prev + 0.2 * sample`） |
| `dc output/input` | `frame_stats`（当帧 `BatchStats`） | 当帧批处理后的输出绘制次数与原始输入绘制次数 |
| `nodes` | `self.node_map.len()` | 当前已注册的场景节点数 |
| `assets` | `self.resource_manager.asset_count()` | 当前 `ResourceManager::assets_map` 中的缓存资源数 |

刷新策略：仅在缓存文本为空、距上次刷新满 `250ms`、或 `fps == 0.0` 状态切换时重新格式化字符串；仅在文本内容或 `surface_logical_size` 变化时重建顶点并调用 `queue.write_buffer`。

### 4. 与按需脏绘的协作

`PerfMonitor` 内部维护 `idle_hud_flushed: Cell<bool>`：

- 当 `track_on_demand && !frame_dirty` 时调用 `self.perf.on_skipped_frame()`：
  - 内部执行 `tick_fps(false)`；只有当刚完成一个统计周期且 `overlay_visible()` 为 `true`、`fps() == 0.0`、`!idle_hud_flushed` 时，置 `idle_hud_flushed = true` 并返回 `true`，放行 1 帧进入 Pass C 以将浮层文字更新为 `0.0 idle`。
  - 该帧结束时跳过 `self.perf.on_submitted_frame(...)`，避免自刷新把 FPS 抬离 `0.0`。
  - 后续静止帧因 `idle_hud_flushed == true` 直接返回，不再提交 GPU 工作。
- 当场景再次变脏时调用 `self.perf.on_dirty_frame()` 重置 `idle_hud_flushed = false`。

## 兼容性与平台边界

- **跨平台一致**：`moyu`、`myui`、Web、Android 与 Headless 均共用 `moyu_core::core::render::Graphics`，无需在各个运行入口重复装配。
- **MSAA 与表面格式**：`PerfOverlay` 管线直接采用 `self.output.format()` 与 `self.sample_count`，兼容启用 MSAA 4x 与不同表面格式。
- **透明窗口**：混合模式使用 `color: (SrcAlpha, OneMinusSrcAlpha, Add)` 与 `alpha: (One, OneMinusSrcAlpha, Add)`，在透明背景窗口上保持正确的半透明合成。
- **截图行为**：浮层绘制在 `snapshot_requested` 拷贝之前；浮层开启时截图会包含浮层，关闭时不含浮层。
- **资产与许可**：仅增加 `perf-font-atlas.png`（约 7 KB）与 `Inconsolata-OFL.txt`（4.3 KB）；字形仅覆盖可打印 ASCII，不支持中文或图标字符。
- **单元测试**：`crates/core/src/core/perf/overlay.rs` 内置 `atlas_png_decodes_with_expected_dimensions`，校验灰度图集可被 `moyu_image::decode` 正常解码且尺寸为 `448×216`。

## 替代方案

| 方案 | 取舍 |
| --- | --- |
| 继续修改窗口标题显示 FPS | 覆盖应用标题，在全屏、Web、移动端与自绘标题栏上不可见，且仅能显示单个帧率数字。 |
| 在 `moyu_nodes` 中用 `Rect` + `Text` 节点和 `Plugin` 实现 | 需要跨 `moyu_core` / `moyu_nodes` / `moyu_app` / `myui` 修改并维护额外插件状态机；浮层本身会增加节点数与绘制调用，且修改文字会标脏场景树，需要额外的自刷新帧抵消逻辑。 |
| 将字符平均打包到 RGBA 四个通道（224×108） | 实测压缩体积反而大于单通道灰度 PNG（`8,247 B` 对比 `7,189 B`），因为四个无关字符交错破坏了 DEFLATE 的行内重复模式；显存占用完全相同（均为 `96,768 B`）；还会增加 shader 通道选择逻辑并影响图集肉眼检查。 |
| 直接内嵌 Inconsolata VF 或子集 TTF 并复用 `huozi` | 引入额外字体解析路径和运行时依赖，`moyu_core` 不依赖 `huozi`；预生成 8-bit 灰度等宽图集体积更小且与业务字体配置解耦。 |
