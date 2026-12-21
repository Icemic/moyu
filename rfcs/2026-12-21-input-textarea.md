# RFC：Input / TextArea 节点与 huozi 编辑能力

- **状态**：草案（范围与核心决策已确认，待评审后实施）
- **日期**：2026-12-21
- **作者**：末语项目组
- **适用范围**：`moyu_core`、`moyu_nodes`、`moyu_ops`、`moyu_app`、`@momoyu-ink/kit`、`@momoyu-ink/gallery`、`moyu-docs`
- **相关实现**：`crates/nodes/src/nodes/input.rs`（新增）、`crates/nodes/src/events/input.rs`（新增）、`crates/nodes/src/renderer/input.rs`（新增）、`crates/nodes/src/text_runtime.rs`（新增，名称可调整）、`crates/nodes/src/renderer/text.rs`（抽取共享文本运行时）、`crates/core/src/core/editable.rs`、`crates/core/src/traits/editable_target.rs`、`crates/core/src/core/pointer_events.rs`、`crates/core/src/core/handle_events.rs`、`crates/core/src/core/window_system.rs`、`crates/moyu/src/winit_window_system.rs`、`packages/kit/src/components/input.tsx`、`packages/kit/src/components/textarea.tsx`（新增）
- **相关 RFC**：[基础节点系统](./2026-07-20-node-system.md)、[布局系统](./2026-07-20-layout-system.md)、[Clip](./2026-07-20-clip.md)、[Editable 节点与 Input 组件](./2026-07-24-editable-input.md)、[运行时输入注入](./2026-10-02-input-injection.md)
- **相关文档**：`docs/input-textarea.iteration.md`（完整实施细节与上下文保存）

## 摘要

huozi 0.30 引入了内置编辑能力：`PlainEditor` 与 `RichTextEditor` 提供文本状态、选区、光标、点击命中、拖拽/双击/三击选择、导航、删除、IME 组合输入及选区/光标/候选窗几何，并直接输出可渲染的布局结果。

本 RFC 新增独立的 `input` 节点，基于 `huozi::editing::PlainEditor` 实现单行 `Input` 与多行 `TextArea` 的完整编辑能力。节点自己持有编辑状态并负责文本、选区与光标的绘制；Kit 组件退化为外观与控制层。二者在 Rust 侧共用同一个 `input` 节点，仅通过 `multiline` 等 props 区分单行与多行。

旧的 `editable` 节点、其事件/命令及既有行为保持不动，以保证旧版 Kit 和已有项目的兼容性；新版 `@momoyu-ink/kit` 的 `Input` 与新增 `TextArea` 切换到新的 `input` 节点。

本次不包含富文本编辑、剪贴板、撤销重做、输入校验/过滤/`maxLength`，也不新增 Web / 移动端文本输入桥。

## 背景

现有编辑能力由 `editable` 节点与 Kit `Input` 分层实现：

- `editable` 只维护已提交文本、composition 和末尾编辑，没有任意 caret、选区、导航、删除前方、选择等能力。
- Kit `Input` 自己拼接 `displayValue`、计算省略文本、监听 `TextLayoutEvent` 得到末尾坐标、通过 `setCaretRect` 回写候选窗位置，并用定时器驱动 caret `<sprite>` 和 React 状态更新。
- 要实现任意位置光标、选区、鼠标交互甚至多行，按此前 `docs/text-editing.iteration.md` 的规划需要再建立一套自研文本几何（上游几何查询、UTF-16 映射、offset 命令、选区 sprite 节点等）。

huozi 0.30 已提供这些编辑能力后，继续维护上层几何与选区层既重复又容易产生光标/IME/渲染不一致。直接把 `PlainEditor` 放进一个新的节点，并由节点输出渲染结果，可以同时获得选区、鼠标/键盘选择、多段文本和候选窗几何，并显著减少 JS 层状态与节点数量。

## 已确认的范围决策

| 议题 | 决策 |
| --- | --- |
| 富文本 | 本次不考虑，仅做 `Input` / `TextArea` 纯文本场景 |
| 单行/多行 | 共用同一个 `input` 节点；Rust 通过 `multiline` 等 props 区分；Kit 暴露为 `Input` 与 `TextArea` 两个组件 |
| 旧 `editable` 节点 | 保留且不修改其行为、类型与命令；旧 Kit 继续使用它 |
| 新节点命名 | 节点类型为 `input`，Kit 新组件使用它 |
| 剪贴板 | 不做 Copy / Cut / Paste 系统剪贴板 |
| 撤销/重做 | 不做 |
| 输入校验/过滤/`maxLength` | 不做 |
| JS 选区偏移 | 使用 UTF-16 code unit（与 JS 字符串索引一致），Rust 内部转换为 Unicode scalar offset |
| 组合输入期间交互 | 按主流桌面输入法/浏览器惯例处理，细节见迭代文档 |
| 文档 | 新 RFC 取代上述规划文档中“在 Kit 层自研文本几何”的方向；实现细节维护在临时迭代文档 |

## 目标

- 新增 `input` 节点，基于 huozi `PlainEditor` 支持完整的纯文本编辑：
  - 任意位置插入/删除、选区替换、按字素/词/行导航与删除；
  - 键盘选择、鼠标点击定位、拖拽选择、Shift+点击扩展、双击选词、三击选行；
  - IME 预编辑文本在插入点或选区位置显示，提交/取消符合现有平台时序；
  - `readOnly` 可聚焦、可导航/建立选区但不能修改，且不启用 IME；
  - `disabled` 不可聚焦、不可编辑；
  - 单行水平滚动、多行垂直滚动、光标保持可见；
  - `secureTextEntry` 遮蔽显示但保持真实文本与选区状态。
- 把文本布局、选区/光标绘制、候选窗几何收回到 Rust 节点与渲染器。
- 抽出共享文本运行时，让 `Text` 与 `input` 共用同一个 `Huozi` 实例、字体数据与 SDF 图集纹理。
- 扩展 Core 编辑输入管线，使指针拖动、点击序列、详细 IME preedit 光标信息和只读交互可用；同时保持旧 `editable` 节点行为不变。
- Kit 提供新的 `Input` 与 `TextArea` 组件、受控/非受控接口、选区事件和命令式 handle。

## 非目标

- 富文本编辑、`RichTextEditor` 节点/组件、markup 值、样式工具栏。
- 系统剪贴板、Copy/Cut/Paste、右键文本菜单。
- 撤销/重做历史。
- `maxLength`、输入过滤、表单校验。
- Web 隐藏 textarea 输入桥、Android/iOS 软键盘与原生输入桥、accessibility。
- 拖拽选择手柄、放大镜、长按菜单。
- 自动增高文本框、自动省略号、横向/纵向滚动条控件。
- 在引擎层引入新的通用焦点遍历（Tab 顺序/focus scope）。
- 修改旧 `editable` 节点的公开语义、事件或命令。

## 总体架构

```mermaid
flowchart LR
  subgraph Core
    WM[WindowSystem / synthetic input]
    EM[EditableManager]
    WM --> EM
  end

  subgraph Nodes["moyu_nodes"]
    TR[TextRuntime / Huozi 共享]
    IN[input 节点\nPlainEditor + 样式/滚动/secure 投影]
    IR[InputRenderer\ntext + selection + caret]
    T[Text 节点]
    TXR[TextRenderer]
    IN --> TR
    T --> TR
    TR --> TXR
    TR --> IR
    IN --> IR
  end

  EM -->|focus / keyboard / pointer / IME| IN
  IN -->|InputEvent| K[Kit Input / TextArea]
  K -->|props / commands / focus| IN
  IN -->|ime_cursor_rect| EM
  IR -->|RenderCommand| GPU[Graphics]
  TXR -->|RenderCommand| GPU
```

职责分层：

| 层 | 职责 |
| --- | --- |
| Core / `EditableManager` | 窗口级 active 编辑目标、焦点切换、键盘/IME 路由、窗口失焦、候选窗区域上送、指针捕获与点击序列识别、详细信息传递 |
| `EditableTarget` | 节点面向 Core 的编辑能力边界；对指针与带 cursor 的 preedit 采用带默认实现的新增方法，避免影响旧 `editable` |
| `input` 节点 | 持有 `PlainEditor`、props、编辑操作、组合输入、选区/光标/滚动状态、状态与事件、命令；依赖共享文本运行时执行 huozi 操作 |
| 共享文本运行时 | 唯一的 `Huozi` 实例与字体异步初始化；文本绘制所需的 GPU 管线/纹理/图集版本可被 `TextRenderer` 与 `InputRenderer` 共享 |
| `InputRenderer` | 在节点 `prepare` 阶段按需刷新布局并生成 glyph 网格；绘制选区背景、正文、光标；处理视口裁剪、闪烁与 GPU 缓冲 |
| Kit `Input` / `TextArea` | 背景与状态皮肤、尺寸/间距、placeholder 配置、受控值同步、事件转发、focus/blur/selection handle；不参与文本布局与 caret/选区几何计算 |
| Gallery | 人工验证单行/多行、键盘、指针、IME、变换、只读、密码、滚动等场景 |

## `input` 节点语义

### 节点类型与渲染器

- 注册节点类型 `input`，`renderer_type()` 为 `"input"`。
- 节点实现 `Focusable`、`EditableTarget`、`NodeEventSource<Event = InputEvent>`、`Command`、`Node`。
- 节点负责自身全部绘制，不需要 Kit 提供 Text / Clip / caret 子节点。Kit 只提供背景 sprite 与外层控制节点。

### 内部状态

节点内部至少包含：

- `PlainEditor`：真实文本、selection、composition、布局缓存。
- 文本样式与布局样式（复用与 `Text` 相同的样式属性解析）。
- 行为属性：`multiline`、`disabled`、`read_only`、`secure_text_entry`。
- 盒模型与外观：`width`、`height`、`padding_x`、`padding_y`、`vertical_align`、`placeholder`、`placeholder_color`、`caret_color`、`caret_width`、`caret_blink_interval`、`selection_color`。
- 视口滚动偏移 `scroll_x` / `scroll_y`。
- 缓存几何：选区矩形、光标矩形、IME 候选区矩形（局部坐标，含 padding/对齐/滚动偏移）。
- 渲染缓存：glyph 顶点、GPU 顶点/索引缓冲、脏标记、光标闪烁重置标记。
- secure 模式下的掩码显示投影（见迭代文档）。

### 单行与多行

`multiline = false`（默认，Input）：

- 不插入换行；Enter 不产生换行。
- 所有进入文档的文本（props、普通输入、IME commit、命令）中的换行序列归一为单个空格；IME preedit 在单行模式下同样做单行清理。
- 强制不折行（`NoWrap`），文本横向溢出时由节点内部水平滚动并保持光标可见。
- 默认保留空格（`WhiteSpaceMode::Preserve`）。

`multiline = true`（TextArea）：

- Enter 插入段落/换行；`\r\n`、`\r` 归一为 `\n`。
- 支持软换行（默认允许 wrap）、跨行选区、上下行移动、垂直滚动跟随光标。
- 默认保留空格与换行（`WhiteSpaceMode::Preserve`）。

二者共用同一套编辑、选区、坐标命中、IME、渲染和事件协议；差异只体现在换行处理、默认布局样式与滚动轴。

### 尺寸、布局与滚动

- `width` / `height` 定义节点的可命中、可绘制视口尺寸；`padding_x` / `padding_y` 定义内容区内边距。
- `measure()` 将节点布局尺寸设为固定 `width × height`（不小于 0），不依赖子节点测量。
- 文本内容在内容区内按 `vertical_align`（`start | center | end`）对齐；内容超出内容区时只显示滚动后的窗口。
- 节点渲染器把自身绘制裁剪到内容区（含 padding 之外不绘制）。
- 内容、选区、样式或尺寸变化后自动调整滚动偏移使光标可见，策略与浏览器一致的最小扰动：
  - 光标顶部高于视口上沿 → 上滚；
  - 光标底部低于视口下沿 → 下滚；
  - 水平方向同理使用光标左/右边界。
- 滚动偏移属于节点内部实现，不构成公共状态；命中、IME 候选窗、光标/选区渲染必须使用同一偏移。

### 文本样式

`input` 节点接受与 `Text` 一致的文本与排版样式属性（字号、字体族、字重、斜体、合成、基线偏移、locale、填充色、描边、阴影、行高、对齐、空白处理、换行模式等），由共享属性解析 helper 复用，不复制另一套字段定义。节点本身不提供打字机模式、markup 解析或交互区域。

### `secureTextEntry`

- 真实文档与选区保存在真实 `PlainEditor`；渲染、命中与光标/选区几何来自与真实文本等长的掩码显示投影（每个 Unicode scalar 对应一个掩码字符）。
- 事件中的 `value` 仍为真实值，不返回掩码文本。
- 语义导航（字素/词/删除）基于真实文本；点击坐标通过掩码布局得到 offset 后映射回真实选区。
- 输入法预编辑在安全模式下同样遮蔽显示。
- 本次不做剪贴板，因此不涉及安全模式下复制行为；未来增加剪贴板时必须禁止或脱敏。

### 状态、事件与命令

对外状态（经 bindings 导出）：

```ts
interface InputSelection {
  anchor: number; // UTF-16 code unit offset in value
  focus: number;
}

interface InputState {
  value: string;              // 真实提交文本
  isComposing: boolean;
  compositionText: string;
  selection: InputSelection;  // UTF-16 offsets，指向 value
}
```

事件：

- `focus` / `blur`
- `input`：显示文本、提交值或组合文本发生变化时派发
- `change`：提交值因用户编辑发生变化时派发，带 `source`
- `selectionChange`：选区（anchor/focus）实际变化时派发
- `compositionStart` / `compositionUpdate` / `compositionEnd`
- 所有事件携带完整 `InputState`；`change` 额外携带 `InputChangeSource`

`InputChangeSource` 包含：`insertText`、`insertCompositionText`、`deleteBackward`、`deleteForward`、`deleteWordBackward`、`deleteWordForward`、`insertLineBreak`。

命令：

- `getState` → `InputState`
- `setValue { value }`：程序化替换文本；值相同则完全无操作；不同则取消组合输入、按单行/多行规则归一、将选区折叠到文本末尾；不触发 `change`（组合被取消时仍按组合取消派发 `compositionEnd`/`input`）
- `setSelection { anchor, focus }`：UTF-16 偏移，越界/落在代理对中间时钳制到最近合法边界；组合输入期间忽略
- `selectAll`：选择全文（组合输入期间忽略）

聚焦/失焦继续复用 Core 现有 `focus_editable` / `blur_editable` bridge；不新增节点级 focus 命令。

程序化 `value` prop 更新与 `setValue` 语义一致：同值无操作（不打断组合、不移动选区）；异值替换并折叠选区到末尾。

### 事件顺序约定

- 内容变更：选区变更事件（若选区变化）→ `change` → `input`；组合结束时 `compositionEnd` 在最前。
- 纯选区移动：只派发 `selectionChange`。
- 组合输入：首次/变化派发 `compositionStart` / `compositionUpdate`，随后 `input`；空 preedit 的 pending clear 语义沿用旧实现：先 `compositionUpdate` + `input`，若下一轮前未收到 commit，再由 `settle_pending_clear` 取消并派发 `compositionEnd` + `input`。
- 详见迭代文档中的事件顺序表。

## Core 输入管线扩展

为保证旧 `editable` 节点不修改，扩展采用**新增带默认实现的方法**与**新增窗口事件类型**：

### `EditableTarget` 新增能力

保留全部现有方法不变，新增：

- 指针交互方法（默认无操作，返回是否接管）：接收节点局部坐标、指针类型/按钮、修饰键、点击次数、事件来源（真实指针/触摸/鼠标兼容）。
- 带 preedit cursor 的方法：默认实现转发为旧 `ImeEvent::Preedit(text)`，因此旧 `editable` 无需改动即可保持原行为；新 `input` 覆盖它以把 cursor 传给 huozi `set_compose`。
- 现有 `ime_cursor_rect()` 继续由节点提供；`input` 返回带 padding/对齐/滚动修正后的局部矩形，Manager 继续负责节点/舞台/DPI 变换。

旧 `editable` 不覆盖新增方法，行为完全保持。

### 窗口事件与 IME

- 保持公开 `ImeEvent` 类型不变（旧 `editable` 与相关代码继续编译）。
- 窗口系统为 `WindowEvent::Ime::Preedit(text, cursor)` 发送新增的详细事件（携带 cursor），Core Manager 路由给目标的带 cursor preedit 方法；旧目标通过默认实现降级到原 `ImeEvent::Preedit`。
- 组合输入的空 preedit / Commit 时序、IME 启停状态机、候选窗坐标转换沿用现有 Manager 规则。
- 候选窗矩形变化时才调用平台 `set_ime_cursor_area`。

### 指针路由与捕获

- 指针按下命中合法 editable 时先完成焦点切换，再把按下事件交给节点；节点接管后 Manager 记录指针捕获。
- 按住期间的移动与抬起无论当前命中哪个节点都路由给捕获目标（使用捕获时指针/按钮），直到抬起/取消/目标失效；坐标由 Core 通过节点全局变换逆矩阵换算为局部坐标。
- 旧 `editable` 节点不接管指针事件，保持原有“按下切换焦点”的行为。
- Core 维护 1/2/3 次点击序列（时间间隔、距离、目标与按钮），向节点传递 `clickCount`；`DoubleClick` JS 事件语义保持不变，三击由该序列支持。
- 触摸阶段同样路由；触摸 tap 产生的鼠标兼容事件不再重复触发节点编辑手势，避免一次轻触被双处理。
- 合成输入（调试桥 `engine:mouse` / `engine:touch` / `engine:key`）走同一套 Core 管线，因此也可驱动新输入框。

### 键盘

- `input` 节点实现完整键盘映射：字符输入、Backspace/Delete、按词删除、方向键、Home/End、Shift 扩展、Ctrl/Cmd+A、多行 Enter、组合期间 Escape 取消等。
- 保持现有规则：内建编辑在全局 JS KeyboardEvent 之前同步完成；JS `preventDefault()` 不撤销已完成的 Rust 编辑。
- 修饰键遵循平台惯例：macOS 的 Command 为 meta，Windows/Linux 的 Ctrl 为主修饰键；保留 Windows/Linux AltGr（Ctrl+Alt 产生字符）的输入路径。
- `readOnly` 允许导航、选区与全选，禁止所有文档修改且不启用 IME；`disabled` 不可聚焦。

## 共享文本运行时与渲染

### 共享文本运行时

现有 `TextRenderer` 独占 `Huozi`（包含字体数据与 2048×2048 的 SDF 图集）。新编辑器不得再创建第二个 `Huozi`，否则显存与字体内存翻倍，且文本与输入渲染来源不一致。

- 抽取共享文本运行时：唯一的 `Arc<Mutex<Option<Huozi>>>` 与字体初始化流程；节点在编辑交互中通过它取得 `&mut Huozi`，renderer 在 `prepare` 中使用同一实例。
- 抽取可共享的文本 GPU 资源（文本管线、绑定组、SDF 纹理、图集版本同步），由 `TextRenderer` 与 `InputRenderer` 共用。
- `InputRenderer` 独立注册，拥有自己的节点处理逻辑与选区/光标覆盖层绘制管线，不把编辑分支塞进 `Text` 的打字机/markup 渲染路径。
- 字体尚未就绪或 headless 无图形时：节点仍可保存文本/执行不依赖布局的文本操作与状态查询；依赖 huozi 布局的导航/命中/渲染暂不生效，待字体就绪后在下一次 prepare 正常布局。

### 渲染内容与顺序

节点渲染器按以下顺序绘制并裁剪到内容区：

1. 选区背景矩形（半透明色块，来自 `selection_geometry`）；
2. 正文 glyph 网格（来自 `PlainEditor::layout().render(...)`）；
3. placeholder（当真实文本和组合文本均为空时，以相同文本样式渲染，填充色使用 `placeholder_color`）；
4. 光标（来自 `cursor_geometry(caret_width)`；仅聚焦时显示，按闪烁间隔与活动时间显示/隐藏）。

- 光标闪烁由渲染时间戳驱动，不触发 React 重渲染；输入、点击、选区变化时重置闪烁周期。
- 文本/样式/内容变化才重新布局和生成 glyph 网格；仅选区、光标移动或闪烁只更新覆盖层数据，不重新排版正文。
- 选区/光标覆盖层以批量四边形绘制，不为每行创建 sprite 节点。
- 渲染使用与 `TextRenderer` 一致的坐标变换、颜色空间和裁剪语义。

## Kit 组件

新版 `@momoyu-ink/kit` 的 `Input` 与新增 `TextArea` 都渲染新的 `<input>` intrinsic 节点：

- `Input`：`multiline=false`，默认垂直居中对齐。
- `TextArea`：`multiline=true`，默认顶部对齐、支持换行与软换行。
- 外层 `container` 承载尺寸/变换节点属性；背景 `sprite` 保持现有 `idle / hover / press / focused / readOnly / disabled` 状态优先级；内部 `input` 节点填充视口并处理编辑。
- Kit 不再自己拼接显示文本、按字符替换密码圆点、监听 `TextLayoutEvent`、计算 caret 位置、放置 caret sprite、运行闪烁定时器或发送 `setCaretRect`。
- placeholder 由节点绘制；Kit 提供 `placeholder` 与 `placeholderColor`，同一排版/文本样式下使用占位颜色。
- 受控值：`value` 与节点当前值相同则不发变更，避免打断组合输入；`defaultValue` 仅初始化。`InputHandle` 提供 `focus()`、`blur()`、`getState()`、`setSelection(anchor, focus)`、`selectAll()`。
- 保留现有事件回调并新增 `onSelectionChange`；背景状态皮肤和 pointer 反馈行为与旧 Input 保持一致。
- 新组件 API 按本特性重新设计，允许对旧 Kit Input 的破坏性变更（例如 caret 从九宫格 sprite 配置改为颜色/宽度/闪烁配置，placeholderStyle 简化为 placeholderColor）。

## 兼容与迁移

- 旧 `editable` 节点、`EditableProps` / `EditableState` / `EditableCommand` / `EditableEvent` 与其行为保持源代码层面可用；旧 Kit 仍使用它。
- Core 扩展保持向后兼容：`EditableTarget` 新增方法均有默认实现；`ImeEvent` 不变；新窗口事件为新增变体/路径。
- `Text` 节点行为（打字机、markup、链接交互、排版样式）不得因共享运行时重构发生可观察变化。
- 新 Kit `Input` / `TextArea` 使用新节点与新的公开 API；仓库内 Gallery 与新页面同步迁移。
- 旧规划文档 `docs/text-editing.iteration.md` 中依赖 `TextGeometry`、`offsetAtStagePoint`、`getSelectionRects` 等上层几何的实施方案不再采用；新的实现细节以 `docs/input-textarea.iteration.md` 为准。

## 平台边界

- Windows / macOS / Linux Native：完整编辑、指针、IME、候选窗能力；Behavior 需在 Windows 使用 Microsoft 拼音实机验证，其余平台至少完成编译与可用环境实测。
- Web / Android / iOS：节点、Core 与 bindings 保持可编译；仍没有隐藏 textarea 或移动端软键盘输入桥，因此不承诺完整文本输入体验；但现有网页键盘/合成输入注入路径应可驱动编辑状态。
- 不在无实机验证的情况下宣称某平台 IME 已完成。

## 性能与不变量

- 共享唯一 `Huozi` 与图集纹理，避免重复字体/显存。
- 交互热路径：按键/指针事件只修改节点状态并在需要时刷新布局；渲染 prepare 仅对脏节点工作；选区/光标移动和闪烁不重新排版、不触发 React 更新。
- `ime_cursor_rect` 使用缓存结果，避免每帧计算/重复平台调用。
- 保持现有锁与事件不变量：Manager 状态锁不跨 NodeLock/窗口调用；不同时持有两个节点写锁；blur 前清除 active；内建编辑先于 JS 事件；事件异步派发。
- 指针捕获与坐标换算在 Core 完成，节点只接收局部坐标，保证变换/旋转/缩放下的命中与绘制一致。

## 待实现验证要点

- 单行：点击中部定位、拖拽/超出边界继续选择、双击选词、三击选行、Shift+点击、方向键/Home/End/按词移动、Shift 扩展、全选、输入/删除/选区替换、长文本水平滚动保持光标可见。
- 多行：Enter 换行、软换行、上下行保持视觉列、跨行选区与滚动、单行模式换行归一为空格。
- IME：中间位置预编辑、选区替换、候选窗随变换/缩放/旋转/DPI 与滚动正确；空 preedit/commit 时序；组合期间 Esc/点击/失焦行为；readOnly 无 IME。
- 外观/状态：placeholder 显示条件、secureTextEntry 掩码与真实值、光标闪烁重置、选区颜色、hover/press/focus/readOnly/disabled 背景。
- 受控/非受控：外部同值回写不打断组合、异值更新折叠光标、handle 命令与 `onSelectionChange`。
- 非回归：旧 `editable` 节点/旧 Kit 行为不变；`Text` 打字机/markup/交互不变；合成输入可驱动输入框。

## 被否决的方案

### 继续沿用上层自研文本几何

按旧迭代文档在 Kit 侧手写 `TextGeometry`、偏移查询命令与选区 sprite，会重复 huozi 已提供的命中/选区/导航/IME 几何，并且每行一个 sprite、每次内容变化靠 JS 重算，难以维护单行/多行一致性和变换下的坐标正确性。既然 huozi 已内置这些能力，应直接使用内置编辑器。

### 修改旧 `editable` 节点承载新功能

修改旧节点会破坏旧 Kit 与既有项目的状态、事件和光标回写协议。保留旧节点、新增 `input` 节点可以明确隔离新旧模型，迁移风险更低。

### 为编辑器和 Text 各建一个 `Huozi`

会重复字体数据与 2048² SDF 图集纹理，并让两套文本渲染状态不同步。共享唯一文本运行时是必要的。

### 让 Kit 继续绘制选区/光标

选区与光标几何必须与 huozi 编辑布局严格一致，并由节点渲染器批量绘制；放回 Kit 会重新引入 `TextLayoutEvent` 式跨层回写、React 高频更新和每行节点创建问题。

## 结论

末语将新增以 huozi `PlainEditor` 为核心的 `input` 节点，统一承载单行 Input 与多行 TextArea 的编辑状态、布局、选区和光标渲染；Core 以向后兼容的扩展方式提供指针捕获、点击序列与详细 IME 输入；Kit 仅保留外观、受控状态和业务事件。旧 `editable` 节点保持不动，新特性通过 `input` 节点与新版 Kit 组件交付。
