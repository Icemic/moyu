# RFC：Input 节点系统剪贴板与撤销/重做

- **状态**：已接受
- **日期**：2026-12-23
- **作者**：末语项目组
- **适用范围**：`moyu_pal`、`moyu_core`、`moyu_nodes`、`moyu`、`@momoyu-ink/kit`
- **相关实现**：`crates/platform/src/clipboard.rs`、`crates/core/src/core/window_system.rs`、`crates/core/src/traits/editable_target.rs`、`crates/core/src/core/editable.rs`、`crates/moyu/src/winit_window_system.rs`、`crates/moyu/src/headless/window_system.rs`、`crates/nodes/src/nodes/input_history.rs`、`crates/nodes/src/nodes/input.rs`、`packages/kit/src/components/input.tsx`
- **相关 RFC**：[Input / TextArea 节点与 huozi 编辑能力](./2026-12-21-input-textarea.md)、[WindowSystem 抽象](./2026-09-06-window-system-abstraction.md)、[无窗口运行](./2026-10-22-headless-runtime.md)

## 摘要

为 `input` 节点定义系统剪贴板（Copy / Cut / Paste）与撤销/重做（Undo / Redo）语义。

剪贴板按引擎四层职责划分：平台依赖收口在 `moyu_pal::clipboard`，`moyu_core` 通过 `WindowSystem` 与 `EditableTarget` 定义抽象和路由边界，`moyu` 组装桌面端与 headless 实现，`moyu_nodes` 的 `Input` 节点实现选区读写语义。

撤销/重做由 `EditHistory` 维护全文快照栈与合并策略，通过 `InputState`（`canUndo` / `canRedo`）、`InputChangeSource`（`cut` / `paste` / `undo` / `redo`）、`InputCommand`（`copy` / `cut` / `paste` / `undo` / `redo` / `clearHistory`）及 Kit `InputHandle` 对外暴露。

## 背景

[2026-12-21-input-textarea.md](./2026-12-21-input-textarea.md) 引入了基于 `huozi::editing::PlainEditor` 的 `input` 节点，提供光标、选区、导航、删除、滚动、密码掩码与 IME 组合输入。桌面输入场景需要标准的剪贴板读写与编辑历史回退，同时上层 UI 需要以命令方式触发这些操作，并依据 `canUndo` / `canRedo` 控制交互状态。

## 目标

- 剪贴板平台依赖仅存在于 `moyu_pal::clipboard`，`moyu_core`、`moyu_nodes` 与 `moyu` 不直接依赖具体剪贴板库。
- `WindowSystem` 与 `EditableTarget` 的扩展保持向后兼容，不影响旧 `editable` 节点，并为后续 Web 浏览器原生剪贴板事件通道保留接入边界。
- `Input` 节点提供带时间窗与连续性合并的 Undo / Redo 历史栈。
- `InputState`、`InputChangeSource`、`InputCommand` 与 Kit `InputHandle` 统一暴露剪贴板与历史操作。

## 非目标

- Web 端 DOM `copy` / `cut` / `paste` 事件桥及移动端原生剪贴板适配。
- 富文本剪贴板格式（仅支持纯文本）。
- 修改旧 `editable` 节点的公开语义、事件或命令。

## 设计

### 总体分层

```mermaid
flowchart LR
  subgraph PAL["moyu_pal"]
    PC["PlatformClipboard\n(desktop: arboard)"]
    MC["MemoryClipboard\n(headless)"]
  end

  subgraph Moyu["moyu"]
    WWS["WinitWindowSystem"]
    HWS["HeadlessWindowSystem"]
    PC --> WWS
    MC --> HWS
  end

  subgraph Core["moyu_core"]
    WS["WindowSystem\nread/write_clipboard_text"]
    EM["EditableManager\nCtrl/Cmd+C/X/V 路由"]
    ET["EditableTarget\ncopy/cut_selection, paste_text"]
    WWS --> WS
    HWS --> WS
    WS --> EM
    EM --> ET
  end

  subgraph Nodes["moyu_nodes"]
    IN["Input 节点"]
    EH["EditHistory\n快照栈 + 合并"]
    ET --> IN
    IN --> EH
  end

  IN -->|InputEvent / InputState| K["Kit Input / TextArea"]
  K -->|InputCommand / InputHandle| IN
```

| 层 | 职责 |
| --- | --- |
| `moyu_pal::clipboard` | 提供 `ClipboardError` / `ClipboardResult`、`PlatformClipboard` 与 `MemoryClipboard` |
| `moyu_core` | `WindowSystem` 声明剪贴板读写默认方法；`EditableTarget` 声明选区读写默认方法；`EditableManager` 拦截快捷键并在无锁状态下调用剪贴板 |
| `moyu` | `WinitWindowSystem` 持有 `PlatformClipboard`，`HeadlessWindowSystem` 持有 `MemoryClipboard` |
| `moyu_nodes` | `Input` 实现选区复制/剪切/粘贴与命令处理；`EditHistory` 维护撤销/重做栈与合并逻辑 |
| `@momoyu-ink/kit` | `InputHandle` 暴露 `copy` / `cut` / `paste` / `undo` / `redo` / `clearHistory` |

### 系统剪贴板与 Copy / Cut / Paste

#### 平台实现与生命周期

- `moyu_pal` 仅在桌面目标（Windows / macOS / Linux）依赖 `arboard`。
- `PlatformClipboard` 以 `Mutex<Option<arboard::Clipboard>>` 延迟初始化并长期持有实例，避免 Linux X11 下剪贴板对象释放后内容丢失。非桌面目标返回 `ClipboardError::Unsupported`。
- 读取时将 `ContentNotAvailable`（空剪贴板或非文本内容）映射为 `Ok(None)`；其他底层错误清理缓存句柄并返回 `ClipboardError::Platform`。
- `HeadlessWindowSystem` 使用 `MemoryClipboard`，无窗口运行时与调试桥具备完整的剪贴板读写行为。

#### `WindowSystem` 与 `EditableTarget` 边界

- `WindowSystemError` 实现 `From<moyu_pal::clipboard::ClipboardError>`。
- `WindowSystem` 提供默认返回 `Unsupported` 的 `read_clipboard_text()` 与 `write_clipboard_text(&str)`。
- `EditableTarget` 提供带默认实现的 `copy_selection(&self) -> Option<String>`、`cut_selection(&mut self) -> Option<String>` 与 `paste_text(&mut self, text: &str)`。
- 未来接入 Web 时，浏览器原生 `copy` / `cut` / `paste` 事件可直接转换为窗口事件并路由至这三个方法，节点层语义保持不变。

#### 锁顺序与剪切语义

- `EditableManager` 处理 `Ctrl/Cmd+C`、`X`、`V` 时，先短时持有节点锁读取选区或检查可编辑状态，释放所有锁后再调用 `WindowSystem` 剪贴板接口。
- 剪切（快捷键与 `InputCommand::Cut` 均一致）先调用 `write_clipboard_text(&text)`，仅在写入成功后才调用 `cut_selection()` 删除选区文本，避免剪贴板不支持或写入失败导致数据丢失。

#### 节点边界规则

- `secureTextEntry`：禁止 Copy / Cut，允许 Paste。
- `readOnly`：允许 Copy，禁止 Cut / Paste。
- `disabled` 或组合输入期间：忽略 Copy / Cut / Paste。
- 空选区 Copy / Cut：无操作，保留原剪贴板内容。
- Paste 文本遵循 `sanitize_text()` 规则（单行将换行归一为空格，多行将 `\r\n` / `\r` 归一为 `\n`）。

### 撤销 / 重做（`EditHistory`）

`EditHistory` 维护全文快照栈，使用 `moyu_pal::time::{Duration, Instant}` 保持 Native 与 Web 行为一致。

#### 存储与容量上限

- 每条记录保存 `{ before, after, timestamp, kind }`，其中快照包含已提交文本与 scalar 选区 `(anchor, focus)`。
- 上限为 100 步与 256 KiB（`undo_stack` 文本总字节数）；超限时淘汰最旧记录，且始终至少保留最新 1 条记录。
- 产生新编辑记录时清空 `redo_stack`。

#### 合并规则（800 ms 时间窗）

满足合并窗口打开、距上次编辑不超过 800 ms 且 `last.after.selection == before.selection` 时按类型合并：

- **连续插入（`Insert`）**：上一条未以空白结尾时，新插入（含末尾空白）并入同一记录；上一条以空白结尾且本次也以空白结尾时，连续空白并入同一记录；从空白切回非空白时开启新记录。包含换行或替换选区的插入作为原子步骤。
- **连续删除（`DeleteBackward` / `DeleteForward`）**：同方向无选区单步删除合并。
- **原子步骤（`Atomic`）**：`Paste`、`Cut`、选区替换、按词删除、`Enter` 换行与 `IME Commit` 独立成步，不与前后合并。
- **打断合并组**：导航按键、鼠标按下、`blur`、`selectAll` 与 `setSelection` 结束当前合并组，但保留历史栈。

#### IME、安全模式与程序化更新

- **IME**：`Preedit` 不入栈；首次从非组合进入组合时（`set_compose` 覆盖选区之前）捕获 `pre_compose_snapshot`，在 `Commit` 时作为 `before` 以 `Atomic` 入栈；取消组合时丢弃快照。
- **`secureTextEntry`**：禁用 Undo / Redo，切入安全模式时清空历史。
- **程序化更新**：`value` prop 或 `setValue` 传入相同值时无操作并保留历史；传入不同值时清空历史。
- **快捷键**：Undo 为 `Ctrl/Cmd+Z`；Redo 为 `Ctrl/Cmd+Shift+Z`，非 macOS 平台同时支持 `Ctrl+Y`。

### 对外接口

- **`InputState`**：包含 `canUndo: boolean`、`canRedo: boolean`（仅在 `!disabled && !readOnly && !secureTextEntry` 且对应栈非空时为 `true`）。
- **`InputChangeSource`**：包含 `cut`、`paste`、`undo`、`redo`。
- **`InputCommand`**：包含 `copy`、`cut`、`paste`、`undo`、`redo`、`clearHistory`。
- **Kit `InputHandle`**：提供 `copy()`、`cut()`、`paste()`、`undo()`、`redo()`、`clearHistory()`。

## 兼容性与影响面

- 旧 `editable` 节点、事件与命令保持不变。
- `WindowSystem` 与 `EditableTarget` 的新增方法均带默认实现，未实现剪贴板的后端与旧节点保持既有行为。
- 桌面端通过 `arboard` 读写系统剪贴板；Headless 通过 `MemoryClipboard` 模拟；Web 与移动端当前在 `PlatformClipboard` 返回 `Unsupported`，编译与 Undo / Redo 正常可用。

## 替代方案

| 方案 | 取舍 |
| --- | --- |
| `Input` 节点直接调用 `moyu_pal::clipboard` | 改动面更小，但绕过了 `WindowSystem` 与 `EditableTarget` 边界，后续接入 Web DOM 剪贴板事件与 Headless 隔离测试需要额外分支。 |
| 在 `moyu_core` 内直接依赖 `arboard` | 会将平台剪贴板依赖泄漏到核心层，破坏 `moyu_pal` 与 `moyu_core` 的分层职责。 |
| Delta 区间补丁历史栈 | 大文本内存占用更低，但 `PlainEditor` 的按词删除等操作不返回被删区间，差量提取与选区同步复杂度显著高于快照栈；当前以独立 `EditHistory` 模块封装，后续需要时可透明替换底层存储。 |
