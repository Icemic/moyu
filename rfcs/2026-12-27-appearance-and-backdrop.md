# RFC：系统外观感知与圆角/自定义 Shader Backdrop

- **状态**：已接受
- **日期**：2026-12-27
- **作者**：末语项目组
- **适用范围**：`moyu_pal`、`moyu_core`、`moyu_winit`、`moyu_nodes`、`moyu`、`myui`、`@momoyu-ink/kit`
- **相关实现**：`crates/platform/src/appearance.rs`、`crates/core/src/{events/appearance.rs,core/window_system.rs,core.rs,plugins/system.rs}`、`crates/winit/src/{window.rs,events.rs}`、`crates/moyu/src/winit_window_system.rs`、`crates/myui/src/window_system.rs`、`crates/nodes/src/{nodes/backdrop.rs,renderer/backdrop.rs,renderer/pass.rs,renderer/shaders/backdrop.wgsl,renderer/shaders/shader_raw_helpers.wgsl}`、`packages/kit/src/{system.ts,hooks/useSystemAppearance.ts}`
- **相关 RFC**：[窗口系统抽象](./2026-09-06-window-system-abstraction.md)、[myui 通用 GUI 运行库与桌面能力](./2026-12-26-myui.md)、[\<rect\> 矢量盒图元、圆角裁剪与 2D 遮挡分层批处理](./2026-12-27-rect-and-batching.md)、[按需脏绘](./2026-12-29-on-demand-redraw.md)

## 摘要

本文定义末语引擎的**系统外观感知（`SystemAppearance`）**与 **`<backdrop>` 原生圆角、自定义 Shader 及外扩捕获（`capturePadding`）**规范：

1. **统一 `SystemAppearance` 模型**：合并操作系统深浅色（`light` / `dark`）与强调色（`accentColor`）为单一快照结构体，经 `SystemCommand::GetSystemAppearance` 查询与 `systemAppearanceChanged` 事件推送；`@momoyu-ink/kit` 提供 `getSystemAppearance()` 与共享订阅 Hook `useSystemAppearance()`。
2. **`<backdrop borderRadius>` 原生圆角与命中测试**：复用共享 `BorderRadius` 与 `point_in_rounded_rect`，在片元阶段通过逆变换四角圆角 SDF 与 `fwidth` 抗锯齿输出预乘 Alpha 遮罩，免除额外离屏 `<clip borderRadius>`。
3. **`<backdrop shader>` 双通道自定义材质**：复用 `ShaderPass`（共享全局 `RenderPipeline` 缓存与 32 个 `ShaderParam` 槽位），将滤镜处理后的 `final_view`（`channel0`）与原始清晰捕获的 `source_view`（`channel1`）同时开放给自定义 WGSL；编译失败或误传 `builtin` 时安全回退默认 blit。
4. **`capturePadding` 安全外扩与 UV 子区间映射**：按舞台逻辑像素外扩并裁剪捕获区域，绘制几何体保持节点自身 `rect`，通过 `uv_rect` 与扩展后的 `ShaderHiddenUniform { max_uv, uv_offset }` 对齐节点 `uv ∈ [0, 1]`，消除边缘模糊发暗与折射拉丝，同时保持 `<shader>` 节点 100% 向后兼容。

## 背景

`moyu` 与 `myui` 的通用 GUI 场景缺少两类基础能力：

- **缺少系统外观感知**：`WindowSystem` 与 `SystemPlugin` 未暴露操作系统深浅色与强调色，也未转发窗口主题变更事件，上层无法实现跟随系统的外观切换或读取用户强调色。
- **`<backdrop>` 表达能力受限**：既有 `backdrop.wgsl` 仅支持矩形与固定滤镜链。实现圆角毛玻璃时必须在外层嵌套离屏 `<clip borderRadius>`（产生额外的 `RenderTargetPass` 与 MSAA Resolve）；无法向自定义 WGSL 同时提供清晰背景与模糊背景以实现光学折射、色散和镜面边光；边缘模糊缺少安全外扩捕获区域，在窗口边界附近易出现发暗或采样拉丝。

## 目标

- 提供统一的 `SystemAppearance` 查询、去重事件推送与前端共享订阅 Hook，零新增外部依赖。
- 明确跨平台强调色查询边界与刷新时机，避免引入高风险的操作系统消息钩子。
- 为 `<backdrop>` 提供原生四角独立圆角、圆角 SDF 命中测试与完全透明时的跳过优化。
- 通过复用 `ShaderPass` 为 `<backdrop>` 提供双通道自定义 WGSL 材质与 `capturePadding` 外扩捕获，兼容 WebGL2 / GLES / Vulkan / Metal / DX12 / WebGPU。
- 与按需脏绘配合，静态自定义 Backdrop Shader 不触发多余重绘。

## 非目标

- 不改动 `<shader>` 的过渡状态机与 `<shader-slot>` 语义。
- 不实现操作系统级窗体原生材质（如 Windows DWM Mica / Acrylic 或 macOS `NSVisualEffectView`）。
- 不引入 Win32 隐藏窗口或消息钩子监听实时强调色广播。
- 不改变 WebGL2 swapchain 无 `COPY_SRC` 时跳过 `CaptureBackdrop` 的既有平台降级行为。

## 总体架构与数据流

```mermaid
flowchart LR
  CAP["Barrier + CaptureBackdrop\n(capture_rect = rect + capturePadding)"]
  SRC["source_view (清晰原图)"]
  FIN["final_view (滤镜处理后)"]
  CHECK{"shader 是否存在\n且编译成功?"}
  BLIT["默认 backdrop.wgsl\n(uv_rect + sd_rounded_box_4)"]
  PASS["ShaderPass\nchannel0 = final_view\nchannel1 = source_view\n(支持 ShaderParam[32])"]
  OUT["当前 RenderPass\n预乘 Alpha 合成"]

  CAP --> SRC
  CAP --> FIN
  SRC --> CHECK
  FIN --> CHECK
  CHECK -- "否" --> BLIT --> OUT
  CHECK -- "是" --> PASS --> OUT
```

| 层 | 职责 |
| --- | --- |
| `moyu_pal::appearance` | 跨平台读取系统强调色（Windows 注册表 ABGR → `#rrggbb`；其余平台安全回退 `None`） |
| `moyu_core` | 定义 `SystemTheme`、`SystemAppearance`、`SystemAppearanceEvent`、`WindowSystem` 外观默认方法、`Core` 去重缓存及 `SystemCommand::GetSystemAppearance` |
| `moyu_winit` | 提供 `window_theme(window)` 与 `WindowEvent::ThemeChanged` → `WindowSystemEvent::ThemeChanged` 转换 |
| `moyu` / `myui` | 双端实现 `system_theme`（`myui` 双窗模式取主窗口 `host_window.theme()`）与 `system_accent_color` |
| `moyu_nodes` | 扩展 `Backdrop` / `BackdropRenderer` / `backdrop.wgsl` 与 `ShaderPass` 的 `ShaderHiddenUniform` |
| `@momoyu-ink/kit` | 导出生成的 TS bindings、`getSystemAppearance()` 与共享订阅 Hook `useSystemAppearance()` |

## 系统外观感知（`SystemAppearance`）

### Rust / TS 类型与事件规范

`crates/core/src/events/appearance.rs` 定义以下类型（经 `yarn generate:bindings` 导出至 `@momoyu-ink/kit`）：

```rust
/// Operating system light/dark color scheme preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum SystemTheme {
    Light,
    Dark,
}

/// Snapshot of the operating system appearance settings exposed to skins and scripts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SystemAppearance {
    pub theme: Option<SystemTheme>,
    pub accent_color: Option<String>,
}

/// Event dispatched when the cached [`SystemAppearance`] changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SystemAppearanceEvent {
    pub theme: Option<SystemTheme>,
    pub accent_color: Option<String>,
}
```

- 全局事件名固定为 `"systemAppearanceChanged"`。
- `SystemCommand` 新增 `GetSystemAppearance`，同步返回当前缓存的 `SystemAppearance`。
- `accent_color` 格式为小写 `#rrggbb` 标准 CSS 十六进制字符串；不可用时为 `null`（Rust `None`）。

### 跨平台查询边界

- **`WindowSystem`**：新增默认方法 `system_theme(&self) -> Option<SystemTheme>` 与 `system_accent_color(&self) -> Option<String>`（均默认返回 `None`）；`WindowSystemEvent` 新增 `ThemeChanged(SystemTheme)`。
- **`moyu_winit`**：提供 `window_theme(window: &Window) -> Option<SystemTheme>`，并将 `WindowEvent::ThemeChanged` 映射为 `WindowSystemEvent::ThemeChanged`。
- **双端实现**：`moyu` 与 `myui` 均委托 `moyu_pal::appearance::read_system_accent_color()` 读取强调色；`myui` 在 `NativeBackdrop` 双窗模式下通过主窗口 `host_window.theme()` 查询深浅色。
- **Windows**：读取 `HKCU\Software\Microsoft\Windows\DWM\AccentColor`（`REG_DWORD`，内存字节序为 `0xAABBGGRR`），提取 `R/G/B` 格式化为小写 `#rrggbb`；键缺失或读取失败时返回 `None`。零新增外部依赖（复用已有 `windows` crate 并开启 `Win32_System_Registry`）。
- **macOS**：`#[cfg(macos)]` 分支预留为 `None`，待 macOS 真机环境接入 `[NSColor controlAccentColor]`（sRGB）。
- **Linux / Android / Web**：当前 `read_system_accent_color()` 返回 `None`，上层应提供默认品牌色回退。

### 刷新与去重语义

- `Core` 持有当前 `SystemAppearance` 缓存。
- 深浅色在启动初始化与每次收到 `WindowSystemEvent::ThemeChanged` 时更新。
- 强调色在启动初始化与每次收到 `WindowSystemEvent::Focused(true)` 时重新查询。
- 仅当新快照与上次缓存值不同时才更新缓存并派发 `systemAppearanceChanged`，避免冗余事件。

### `@momoyu-ink/kit` API

- `getSystemAppearance(): Promise<SystemAppearance>`：调用 `system` 插件的 `getSystemAppearance` 命令。
- `useSystemAppearance(): SystemAppearance`：模块级单例共享订阅 Hook：
  - 多组件订阅共享同一份状态与事件监听器，零订阅时自动卸载监听；
  - 监听 `systemAppearanceChanged` 推送并在引擎 `ready` 时主动刷新；
  - 使用递增请求序号保护并发查询与推送事件，防止较早发起的异步查询覆盖较新的推送值；
  - 若运行端尚未支持该命令，静默保留当前缓存值。

## `<backdrop>` 原生圆角、自定义 Shader 与捕获外扩

### `BackdropProps` 扩展

`crates/nodes/src/nodes/backdrop.rs` 在 `BackdropProps` 中新增以下字段（遵循通用 `Patch` 语义）：

| 属性 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `borderRadius` | `BorderRadius` | `0` | 统一圆角或 `[tl, tr, br, bl]` 四角独立半径（舞台逻辑像素），复用 `rect.rs` 定义的共享类型 |
| `shader` | `ShaderSource` | — | 自定义 WGSL 材质（支持 `raw` / `file` 与最多 32 个 `ShaderParam` 槽位；`builtin` 不支持并回退默认 blit） |
| `capturePadding` | `number` | `0` | 捕获区域向四周外扩的舞台逻辑像素；非有限值或负值限制为 `0.0` |

此外，在 `BackdropRenderer::collect_commands` 中，当 `tint.a * global_opacity <= 0.0` 时直接跳过捕获与绘制。

### 原生四角圆角与命中测试

- `BackdropParams`（80B，16B 对齐）扩展 `inv_xform_0: [f32; 4]`、`box_xform: [f32; 4]`、`radii: [f32; 4]` 与 `uv_rect: [f32; 4]`。
- `backdrop.wgsl` 在片元阶段通过 `global_transform` 的逆 2×2 线性矩阵将 `stage_pos` 还原到节点局部空间，复用 `sd_rounded_box_4` 与 `max(fwidth(d), 0.75)` 计算抗锯齿遮罩并输出预乘 Alpha：`vec4(color.rgb * tint.rgb * tint.a * mask, color.a * tint.a * mask)`。
- `Backdrop::contains` 复用 `point_in_rounded_rect`，使圆角外的透明角落不接收命中。

### 自定义 Shader（复用 `ShaderPass`）

- `BackdropRenderer` 内部持有一个 `ShaderPass` 实例，复用其按 `(source, sample_count)` 的全局 `RenderPipeline` 缓存与 Uniform 管理，不改动 `<shader>` 节点管线。
- 指定 `shader`（`raw` 或已加载的 `file`）时，仍先执行 `Barrier` + `CaptureBackdrop`，随后将两路捕获纹理绑定至 `ShaderPass` 并单次 `Draw` 合成：
  - **`channel0` = `final_view`**（经 `filters` 链模糊/调色后的背景纹理）
  - **`channel1` = `source_view`**（未经滤镜处理的原始清晰背景纹理）
- 若传入 `ShaderSource::Builtin` 或 WGSL 编译失败，记录错误日志并安全回退至默认 `backdrop.wgsl` blit，避免节点消失或崩溃。
- **与按需脏绘配合**：编译自定义 WGSL 时扫描源码是否包含 `builtins.time`（同时匹配 `builtins.time_delta`）或 `builtins.frame`，将结果记录在 `Backdrop::shader_uses_time` 中；仅当 `shader_uses_time` 为真、存在待应用的 `shader_dirty` 或待加载 `File` 资源已就绪时，`BackdropRenderer::needs_redraw` 才返回 `Dirty`，静态自定义折射材质（如 Liquid Glass）在静止画面下可保持 `0.0 fps`。

### `capturePadding` 与 `ShaderHiddenUniform` UV 映射

- `capture_rect` 为节点 `rect` 向四周外扩 `capture_padding` 后再裁剪至舞台边界 `[0, stage_w] × [0, stage_h]`；`source_view` 与 `final_view` 按 `capture_rect` 的物理像素尺寸分配。
- 绘制几何体仍保持节点自身 `rect`，通过 `(rect.origin - capture_rect.origin) / capture_rect.size` 与 `rect.size / capture_rect.size` 计算子区间 `(uv_offset, uv_scale)`。
- 默认 blit 路径通过 `BackdropParams.uv_rect` 映射；`ShaderPass` 路径将 `ShaderHiddenUniform` 扩展为 `{ max_uv: [f32; 2], uv_offset: [f32; 2] }`，并在 `shader_raw_helpers.wgsl` 中将 `moyu_sample_uv_internal(uv)` 定义为：

```wgsl
fn moyu_sample_uv_internal(uv: vec2<f32>) -> vec2<f32> {
    return moyu_hidden_uniform_internal.uv_offset + uv * moyu_hidden_uniform_internal.max_uv;
}
```

`<shader>` 节点默认传入 `uv_offset = [0.0, 0.0]`，采样行为与既有实现完全等价；自定义 Backdrop Shader 调用 `sampleChannel0(uv)` 与 `sampleChannel1(uv)` 时 `uv ∈ [0, 1]` 严格对齐节点自身区域，且边界向外偏移采样时可获得外部背景像素。

## 兼容性与平台边界

- **WebGL2 swapchain 无 `COPY_SRC`**：保持既有 `Clear Backdrop Fallback Pass` 安全降级行为，不影响页面渲染。
- **`ShaderHiddenUniform` 向后兼容**：`uv_offset` 默认 `[0.0, 0.0]`，现有 `<shader>` 与内置转场特效零行为变化。
- **macOS 强调色**：条件编译隔离在 `crates/platform/src/appearance.rs` 的 `#[cfg(macos)]` 分支，待 macOS 真机环境补齐实现与验证。
- **透明节点早退**：`tint.a * global_opacity <= 0.0` 时跳过捕获与绘制，消除不可见节点的离屏拷贝开销。

## 替代方案

| 方案 | 取舍 |
| --- | --- |
| 将深浅色与强调色拆为两组独立命令与事件 | 会产生碎片化接口与瞬时状态不一致；合并为 `SystemAppearance` 更简洁且原子。 |
| 在 Windows 使用隐藏窗口监听强调色注册表广播 | 引入额外线程/消息钩子复杂度与崩溃风险；启动与 `Focused(true)` 重查已满足常规切换体验。 |
| 用外层 `<clip borderRadius>` 包裹 `<backdrop>` 实现圆角 | 多出整套离屏 `RenderTargetPass` 与 MSAA Resolve；在 `backdrop.wgsl` 内置 `sd_rounded_box_4` 成本更低。 |
| 为 `<backdrop shader>` 单独复制一套自定义着色器管线 | 与 `ShaderPass` 重复维护 Uniform、参数打包与缓存；直接复用 `ShaderPass` 改动范围最小且共享缓存。 |
| 无条件将带 `shader_pipeline` 的 `<backdrop>` 判为脏 | 静态折射/高光材质会在无动画时持续占用 GPU；检测 `builtins.time` / `builtins.frame` 可兼顾动态与静态场景。 |
