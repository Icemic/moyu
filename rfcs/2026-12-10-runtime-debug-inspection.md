# RFC：运行时调试桥的节点观察能力增强

- **状态**：草案（待评审）
- **日期**：2026-12-10
- **作者**：末语项目组
- **适用范围**：`moyu_core`、`moyu_nodes`、`moyu_debugger`、`moyu-devtool`
- **相关实现**：`crates/core/src/traits/node.rs`、`crates/core/src/nodes/node.rs`、`crates/core/src/utils/hit_test.rs`、`crates/core/src/utils/fps_meter.rs`、`crates/core/src/base/snapshot.rs`、`crates/nodes/src/nodes/{text,sprite,video,editable}.rs`、`crates/debugger/src/{nodes,props,state,screenshot,lib,protocol}.rs`、`crates/devtool/src/service/mcp.rs`
- **相关 RFC**：[运行时调试桥](./2026-09-25-runtime-debug-bridge.md)、[运行时输入注入](./2026-10-02-input-injection.md)
- **迭代文档**：[docs/debug-inspection.iteration.md](../docs/debug-inspection.iteration.md)

## 摘要

调试桥已经能列举节点、读取属性、注入输入，但列举结果里几乎没有**语义**：树里是一串匿名的 `container` / `sprite` / `text`，`visible` 是自身标志而非有效可见性，`interactive` 是默认值而非“能不能点”，各节点类型自己知道的文本、资源、加载状态、播放进度全都读不到。

本文为调试桥补齐**观察类**能力，且**不引入任何 kit/JS 侧改动**：

1. 让节点通过两个可选的 trait 方法自述事实（`debug_content` / `debug_state`）；
2. 把“标志”算成“派生事实”（有效可见性、有效不透明度、有效可交互性、能否命中、几何、路径）；
3. 新增两个只读请求：`engine:hittest`（命中查询）与 `engine:find`（过滤查询）；
4. 扩充 `engine:tree`（`include` 参数）、`engine:props`（`state` / `derived`）、`engine:state`（帧号 / fps / 指针 / 焦点）、`engine:screenshot`（高亮 / 裁剪）。

所有新字段都是**可选增加**：不传 `include`、不传新参数时，旧请求的输出逐字节不变。

## 背景

### 现状

- `engine:tree`（`crates/debugger/src/nodes.rs:80`）每个节点只给 `id` / `type` / `label` / `visible` / `children`。
- `engine:props`（`crates/debugger/src/nodes.rs:100`）给 props 旁表（JS 说过的属性）+ 12 个 `derived` 字段。
- `engine:state`（`crates/debugger/src/state.rs`）给 entry、平台、版本、surface 尺寸、节点数、运行时长、headless、日志状况。
- `engine:screenshot`（`crates/debugger/src/screenshot.rs`）整幅截图 + 缩放。
- 输入注入（`engine:mouse` / `engine:touch` / `engine:key`）已经能返回命中节点与冒泡链。

### 不足

**语义**

1. 节点类型自己的关键事实没有出口：`Text` 有 `text` / `total_width` / `total_height` / 打印进度（`crates/nodes/src/nodes/text.rs:31-69`），`Sprite` 有 `src` / 已加载纹理 / 加载中的纹理（`sprite.rs:41-47`），`Video` 有 `src` / 播放状态，`Editable` 有当前值。树里全是匿名节点。
2. `label` 不可依赖：它默认空串，且只有作者在**宿主元素**上写 `label` 才有（`packages/kit/src/react.ts:60`）；自定义组件的 `label` 是组件 prop，不会传到节点。`label` 同时又是 `NodeProps` 的正式字段，删除时会 `Patch::Reset` 清空（`crates/core/src/utils/patch.rs:14`）。

**标志 vs 事实**

3. 树里的 `visible` 是自身标志。父级 `visible=false` 时整棵子树不渲染（`crates/core/src/utils/walk.rs:38`）也不参与命中（`crates/core/src/utils/hit_test.rs:62`），但子节点仍然显示 `visible: true`。
4. `interactive` 默认为 `true`（`crates/core/src/nodes/node.rs:106`），`hitTestSelf` 同样默认 `true`，两者都不代表“有事件”，也不代表“能被点中”。树里连这两个字段都没有。
5. `derived.bounds` 是局部包围盒，输入注入用的是舞台坐标的 `global_content_bounds`（`nodes.rs:134-148`）。想知道“这个节点在屏幕哪里”必须自己算。
6. 缺少零尺寸、被祖先屏蔽、被兄弟遮挡这些“为什么看不见 / 点不到”的结论。

**查询**

7. 没有过滤：不能按类型 / 标签 / 内容 / 可命中筛选节点，只能整树拉回本地过滤。
8. `NodeBase` 没有 parent 指针（只有 `children`，`crates/core/src/nodes/node.rs:450`）。拿到一个 nodeId（例如输入注入返回的目标）无法知道它在树里的位置。
9. 判断一个节点要 N+1 次往返：`tree` 之后逐个 `props`。
10. 没有只读的命中查询。要知道“这点下去落到谁”必须真的注入一次点击，那是**有副作用**的（会触发 `onClick`）。

**运行时事实**

11. `FpsMeter` 只在 `show_fps` 打开时才 tick（`crates/core/src/core/render.rs:435`），外部读不到 fps；也没有帧号。
12. hover 目标、按下中的节点、当前聚焦的可编辑节点都在 `Core` 内部（`pointer_map`、`EditableManager`），调试桥完全看不到。
13. 截图无法聚焦：agent 只能靠坐标脑补“node 42 在哪”，也无法只截某个节点。

### 已经知道但做不到的事实

以下信息只存在于 kit/JS 侧，本次**不解决**，放到非目标：

- 真正绑定了哪些 `onClick`：kit 在 `filterProps` 里就把 `on*` 摘走了（`packages/kit/src/node.ts:72-83`），既不进引擎也不进 props 旁表；
- React 组件名与组件层级；
- 项目层语义（剧本、页面、变量），归 kit 的项目层调试通道。

## 目标

- 节点能在不改动 kit、不改动项目代码的前提下，自述“我显示什么、我处于什么状态”。
- 列表输出能区分匿名节点，且能一眼看出“这个节点实际不可见 / 实际点不到”。
- 提供只读的命中查询与过滤查询，让“这点下去会怎样”不需要副作用。
- 帧号与 fps 可读，客户端能据此自行做帧同步，消除“改了属性但读到上一帧 bounds”的误判。
- 截图能聚焦到节点。
- 全部保持向后兼容：旧请求的输出不变。

## 非目标

- **写操作**：从调试桥修改节点属性、暂停渲染、单步帧。仍受[运行时调试桥](./2026-09-25-runtime-debug-bridge.md) D7 约束，需要时另开 RFC。
- **事件监听器与组件名**：需要 kit 侧上报，另议。
- **属性变更历史与节点销毁记录**：本次不引入按节点的历史缓冲。
- **查询表达式语言**：`engine:find` 只接受扁平的字段条件。
- **逐节点帧戳**：不给 `NodeBase` 增加“包围盒由第几帧计算”的字段。
- **请求内部的等帧参数**：不在 `engine:props` / `engine:screenshot` 上加 `waitForFrame` 之类的阻塞式参数；需要帧同步的客户端轮询 `engine:state.frame`（见 §7）。
- **命令行镜像子命令**：`moyu debug` 不新增 `hittest` / `find` 子命令，只走 MCP 与编辑器。

## 设计

### 1. 节点自述事实

在 `Node` trait（`crates/core/src/traits/node.rs`）上增加两个**默认空实现**的方法：

```rust
pub trait Node: NodeBaseTrait + Debug + Send + Sync {
    // ...

    /// One-line summary of what this node shows, for node listings.
    ///
    /// Implementations should collapse whitespace and cap the result at roughly 256
    /// characters; the caller truncates for display. Must stay cheap: this runs once
    /// per node in a tree listing.
    fn debug_content(&self) -> Option<String> {
        None
    }

    /// Facts only this node type knows, as a JSON object.
    ///
    /// Keys are free-form so third-party nodes can add their own fields without
    /// touching the debug bridge. Called under a read lock on whichever thread
    /// answers the request; must not load assets, upload GPU work, or block.
    fn debug_state(&self) -> Option<serde_json::Value> {
        None
    }
}
```

约束：

- 两个方法都是**可选**的。未实现的节点类型（含 live2d / spine 等外部节点）零改动即可编译，只是不产生这两个字段。
- `debug_content` 必须便宜（树里会遍历整棵子树），实现应在生成时就截断；`debug_state` 只对单个节点调用，可以稍重，但不允许阻塞或触发加载。
- `debug_state` 必须返回 JSON object；顶层 `content` 键作为 `debug_content` 的兜底摘要。
- 两个方法都在读锁下调用，不改变现有线程规则。

各节点类型的首批实现（首轮范围）：

| 节点 | `debug_content` | `debug_state` 主要字段 |
| --- | --- | --- |
| `text` | `text`（去标记、折叠空白） | `text`、`totalSize`、`printing: { mode, active, rangeIndex, rangeCount }`、`overflow` |
| `sprite` | `src` | `src`、`loadState: 'idle' \| 'loading' \| 'loaded'`、`intrinsicSize`、`mode`、`nineSlice`（仅九宫格） |
| `video` | `src` | `src`、`state`（`idle` / `loading` / `playing` / `paused` / `stopped` / `ended` / `error`）、`looping`、`autoPlay`、`volume`、`muted`、`positionMs`、`durationMs`、`size` |
| `editable` | 当前值 | `value`、`disabled`、`readOnly`、`composing`、`composition` |
| `animation` | `src` | `src`、`format`、`playing`、`pixelRatio`、`frameSize` |
| `live2d` | `src` | `src`、`loaded`、`physics` / `pose` / `blink` / `breath` / `look` / `idle` / `hitTest` |
| `spine` | `src` | `src`、`atlas`、`skin`、`loaded`、`paused`、`timeScale`、`physics`、`hitArea` |

三处受引擎现有数据限制的取舍，实现时以引擎实际可读为准：

- `text` 的打印进度只能给到“当前区间序号 / 区间总数”（`printStartTime`、`currentRangeIndex`）。精确的字幕进度是渲染期算出的局部值，不落在字段上，因此不引入为调试专用状态。
- `sprite` 不存纹理尺寸，用 `intrinsicSize` 代替（它在本节点类型里就代表纹理尺寸，九宫格下代表目标尺寸）。
- 加载失败不单独记状态：`sprite` 失败后落回 `idle`，`video` 记为 `error`，`live2d` / `spine` 用 `loaded: false` 加日志。

**保底摘要**：`debug_content` 返回 `None` 时，调试桥回退到 props 旁表的 `text` / `src` / `value` 字段。这样即使节点类型没实现该方法，`content` 组仍然有内容。

`props` 旁表与 `debug_content` 的分工需要写清：旁表是“JS 说过什么”，`debug_state` 是“引擎现在的实际状态”。两者同时给出，差异本身就是线索（例如 `src` 已改但 `loadState` 仍是 `loading`）。

### 2. 派生事实

以下字段由调试桥在遍历时计算，都是纯读，不需要新的引擎状态：

| 字段 | 定义 |
| --- | --- |
| `effective.visible` | 自身 `visible` 且所有祖先 `visible`（根视为可见） |
| `effective.opacity` | `NodeBase.global_opacity`（引擎已维护的父子相乘值） |
| `effective.interactive` | 自身 `interactive` 且所有祖先 `interactive` |
| `hiddenBy` | 使 `effective.visible` 为假的最近节点 id：自身为假取自身，否则取最近的不可见祖先 |
| `interactiveBy` | 同上，针对 `interactive` |
| `hittable` | `effective.visible && effective.interactive && hitTestSelf && stageBounds 非空` |
| `cursor` | 与命中测试相同的继承规则（`hit_test.rs:66`）：自身设置值，否则最近祖先，根默认 `default` |
| `stageBounds` | `global_content_bounds`，舞台逻辑坐标 |
| `paintIndex` | 在父级 `children_in_paint_order()` 中的位次 |
| `path` | 从根到该节点的子索引链，如 `"0/3/1"` |

`hittable` 的语义必须在文档与工具描述里固定下来：**它只由标志与几何推导**，既不代表有监听器，也不代表没有被兄弟遮挡。真正的答案由 `engine:hittest` 给出。

`hiddenBy` / `interactiveBy` 与 `effective` 在整树遍历时以参数传递，O(1)/节点；单节点查询时先从根做一次 DFS 拿到祖先链。

### 3. `engine:tree` 增加 `include`

```ts
interface EngineTreeRequest {
  type: 'engine:tree';
  sessionId: string;
  requestId: number;
  nodeId?: number;
  depth?: number;
  /** Extra per-node fields. Defaults to none, which keeps the pre-existing payload. */
  include?: TreeInclude[];
}

type TreeInclude = 'content' | 'state' | 'geometry' | 'path';
```

每个包含组在 `EngineNodeSnapshot` 上增加的字段：

```ts
interface EngineNodeSnapshot {
  id: number;
  type: string;
  label: string;
  /** The node's own flag. Use `effective.visible` for whether it is actually drawn. */
  visible: boolean;
  children: EngineNodeSnapshot[];

  /** `content` */
  content?: string;

  /** `state` */
  effective?: { visible: boolean; opacity: number; interactive: boolean };
  hittable?: boolean;
  hiddenBy?: number;
  interactiveBy?: number;
  cursor?: string;

  /** `geometry` */
  size?: { width: number; height: number };
  stageBounds?: { x: number; y: number; width: number; height: number };
  paintIndex?: number;

  /** `path` */
  parentId?: number;
  path?: string;
}
```

规则：

- 默认 `include` 为空，输出与本文之前完全一致。
- 组名未知时**忽略**，不报错：新客户端可以先请求新组名，旧引擎只是不返回对应字段。
- `path` 组在 `nodeId` 指向树中部时，需要一次从根的 DFS 确定祖先链；只有请求了该组才付出这个成本。
- `stageBounds` 来自最近一次渲染；从未渲染过的节点为空包围盒（`width` / `height` 为 0）。

### 4. `engine:props` 增补

```ts
interface EnginePropsRequest {
  type: 'engine:props';
  sessionId: string;
  requestId: number;
  nodeId: number;
}

interface EnginePropsResult {
  node: {
    id: number;
    type: string;
    /** Last property object received from JS. Unchanged. */
    props?: Record<string, unknown>;
    /** `Node::debug_content()`, or the side-table fallback. */
    content?: string;
    /** `Node::debug_state()`, when the node type implements it. */
    state?: Record<string, unknown>;
    derived: {
      // 既有字段保持不变
      visible: boolean;
      opacity: number;
      globalOpacity: number;
      interactive: boolean;
      zIndex: number;
      position: Point;
      scale: Point;
      rotation: number;
      skew: Point;
      size: Size;
      intrinsicSize: Size;
      bounds: Bounds;

      // 本文新增
      effective: { visible: boolean; opacity: number; interactive: boolean };
      hittable: boolean;
      hiddenBy?: number;
      interactiveBy?: number;
      cursor?: string;
      stageBounds: Bounds;
      hitTestSelf: boolean;
      excludeFromLayout: boolean;
      layoutPosition: Point;
      anchor: Point;
      pivot: Point;
      paintIndex?: number;
    };
  };
}
```

`bounds` 保持局部坐标语义（兼容）；`stageBounds` 是新增的舞台坐标版本，两者并存。

`content` / `state` 在节点类型未实现对应方法、且旁表也没有可回退内容时**缺省**，而不是给空串：缺省表示“不知道”，空串表示“知道且为空”。

### 5. `engine:hittest`

只读命中查询，不写入指针状态、不刷新 hover、不派发任何事件。

```ts
interface EngineHitTestRequest {
  type: 'engine:hittest';
  sessionId: string;
  requestId: number;
  /** Stage coordinates, or `nodeId` to probe the center of a node. */
  x?: number;
  y?: number;
  nodeId?: number;
}

interface EngineHitTestDone {
  type: 'engine:hittest:done';
  sessionId: string;
  requestId: number;
  /** Stage coordinates actually probed. */
  point: { x: number; y: number };
  /** Node hit testing resolves to; the root node (id 0) when nothing else matches. */
  targetNodeId: number;
  /** Ancestors of the target, in the order events bubble through them. */
  bubbleNodeIds: number[];
  /** Point in the target's local coordinates. */
  localPoint: { x: number; y: number };
  cursor?: string;

  /** Present when `nodeId` was given. */
  requestedNodeId?: number;
  /** Present when the probe did not land on `requestedNodeId`. */
  coveredBy?: number;
  /** Present when `requestedNodeId` has an empty bounds, so it can never be hit. */
  emptyBounds?: boolean;
}
```

- 坐标解析规则与 `engine:mouse` 一致（`x`/`y` 与 `nodeId` 二选一），复用 `resolve_point`。
- 零尺寸节点永远不可能被命中，因此此时只回报 `emptyBounds`，不回报 `coveredBy`（否则会给出“被别的节点挡住”的错误结论）。
- 主线程执行，与输入注入同一条路径（复用 `run_on_engine_thread`），保证与渲染和输入状态一致。
- 不做“自动寻找可命中点”的容错：探针落在哪就报哪。
- v1 不返回“逐层跳过原因”，只回答“落到谁”和“请求的节点是否被覆盖 / 是否零尺寸”。

### 6. `engine:find`

```ts
interface EngineFindRequest {
  type: 'engine:find';
  sessionId: string;
  requestId: number;
  /** Exact node type, e.g. 'sprite'. Named `nodeType`: `type` is the envelope's. */
  nodeType?: string;
  labelContains?: string;
  contentContains?: string;
  /** Matches `effective.visible`. */
  visible?: boolean;
  /** Matches `hittable` as defined above. */
  hittable?: boolean;
  /** Intersects each node's `stageBounds` with this rectangle. */
  stageBounds?: { x: number; y: number; width: number; height: number };
  include?: TreeInclude[];
  /** Defaults to 50, capped at 200. */
  limit?: number;
}

interface EngineFindDone {
  type: 'engine:find:done';
  sessionId: string;
  requestId: number;
  /** True when the traversal stopped early because `limit` was reached. */
  truncated: boolean;
  /** Matches in depth-first order, children in paint order. */
  nodes: EngineNodeMatch[];
}
```

- `EngineNodeMatch` 的字段与 `EngineNodeSnapshot` 相同，但没有 `children`。
- `type` / `sessionId` / `requestId` 属于信封，请求载荷不能使用这三个键名：宿主拼装消息时会用信封的值覆盖同名载荷字段（本请求因此用 `nodeType`）。
- 顺序为深度优先 + 绘制顺序，也就是“文档顺序”，便于判断谁画在谁上面。
- 只有给出 `contentContains` 时才调用 `debug_content` / 读取旁表；其余条件是纯字段比较。
- 在请求线程执行（只读节点地图）。
- **遍历在收集到 `limit` 条后立即停止**，不继续扫描，也不回报匹配总数。`contentContains` 会为每个候选节点生成一次摘要字符串，这是查询里唯一昂贵的部分，所以刻意不做完整统计。
- 需要知道“是否还有更多”时看 `truncated`；需要更多结果时提高 `limit`（上限 200）或收紧条件。
- 空条件表示匹配所有节点，因此 `limit` 是必需的护栏。

### 7. `engine:state` 增补

```ts
interface EngineStateSnapshot {
  // 既有字段不变
  entry: string;
  platform: string;
  engineVersion: string;
  surfaceSize: { width: number; height: number; scaleFactor: number };
  nodeCount: number;
  uptimeMs: number;
  ready: boolean;
  headless: boolean;
  logs: { buffered: number; dropped: number };

  // 本文新增
  /** Presented frames since startup. */
  frame: number;
  /** Frames per second over the last meter interval. */
  fps: number;
  paused: boolean;
  pointer: { hoverNodeId?: number; pressedNodeIds: number[] };
  focus: { editableNodeId?: number };
}
```

实现要点：

- `FpsMeter` 改为**无条件** tick（当前只在 `show_fps` 时 tick，`render.rs:435`）；窗口标题仍然只在 `show_fps` 时更新。代价是每帧一次时间读取，渲染路径本身已经在同一位置取时间。
- `Graphics` 增加帧计数（原子 `u64`），每次呈现一帧后自增，提供 `frame()` / `fps()` 访问器。
- `Core` 提供指针与焦点的只读快照：新增访问器把 `pointer_map` 的 hover 目标与各按钮按下目标、以及 `EditableManager` 的活动目标以纯 id 形式导出；不暴露 `PointerState` 内部结构。
- `paused` 来自既有的 `Core::is_paused`。

帧同步由客户端完成：读 `engine:state` 记下 `frame`，隔一帧（或几十毫秒）后再读并确认帧号已增长，然后再读 `engine:props` 或请求截图。帧号只保证单调递增，不承诺与某次属性更新有因果对应，因此协议不提供阻塞式等帧。

### 8. `engine:screenshot` 增补

```ts
interface EngineScreenshotRequest {
  type: 'engine:screenshot';
  sessionId: string;
  requestId: number;
  maxWidth?: number;
  maxHeight?: number;
  keepAspectRatio?: boolean;

  /** Draws a rectangle over each node's stage bounds. */
  highlightNodeIds?: number[];
  /** Captures only this node's stage bounds. */
  clipToNodeId?: number;
  /** Outline color, `#RRGGBB`; defaults to '#FF2D55'. */
  highlightColor?: string;
}
```

处理顺序固定为：**裁剪 → 缩放 → 画框 → 编码**。这样描边宽度在输出像素上恒定（3 px），不受缩放影响；节点包围盒先按裁剪偏移平移、再按缩放比例映射。

- 包围盒为空的节点跳过绘制；超出图像范围的部分被裁掉。
- 读取节点包围盒发生在截图线程，与渲染线程通过节点读锁互斥，不需要主线程往返。
- 图像处理落在 `Snapshot` 上：新增 `crop(rect)` 与 `stroke_rect(rect, rgba, thickness)`，两者都在既有 `Snapshot` 内部按 `SnapshotFormat` 归一化后操作，`Rgba16f` 与既有编码路径一样不支持。
- 截图本身就以“等一帧”为前提：`request_snapshot` 之后必须等到渲染线程回读完成，因此不额外提供等帧参数。需要更晚的帧时，客户端先按 §7 的方法等帧，再请求截图。

### 9. capabilities

`engine:hello` 的 `capabilities` 增加：

- `hittest` —— 能回答 `engine:hittest`；
- `find` —— 能回答 `engine:find`。

`state` / `tree` / `props` / `screenshot` 能力名不变：本文对这些请求的改动都是可选参数与可选字段，未改变能力本身。

### 10. 线程与执行模型

| 请求 | 执行位置 | 理由 |
| --- | --- | --- |
| `engine:tree` | 请求线程 | 只读节点地图，与现状一致 |
| `engine:props` | 请求线程 | 同上 |
| `engine:find` | 请求线程 | 同上 |
| `engine:hittest` | 引擎主线程 | 与输入注入、渲染共用命中测试状态 |
| `engine:state` | 请求线程 | 帧号 / fps / 指针快照都是原子或短锁读 |
| `engine:screenshot` | 截图线程 | 复用既有回读路径 |

`debug_content` / `debug_state` 在请求线程的节点读锁下调用，与现有 `tree()` / `details()` 的加锁方式相同。

### 11. 客户端

MCP 工具（`crates/devtool/src/service/mcp.rs`）：

| 工具 | 变化 |
| --- | --- |
| `debug_tree` | 新增 `include`，**默认 `["content","state"]`**；文本渲染显示内容摘要与不可见 / 不可命中的标记 |
| `debug_props` | 输出包含 `content` / `state` 与增补后的 `derived` |
| `debug_state` | 输出包含帧号、fps、暂停、指针与焦点 |
| `debug_screenshot` | 新增 `highlightNodeIds` / `clipToNodeId` / `highlightColor` |
| `debug_hittest` | 新增：返回命中节点、冒泡链、是否被覆盖 |
| `debug_find` | 新增：按条件返回扁平节点列表 |

协议默认值（`include` 为空）与 MCP 默认值（`include` 为 `["content","state"]`）不同是**刻意**的：协议要兼容旧客户端，MCP 要面向 agent 好用。两者都必须在工具描述与文档里写明，避免出现“引擎默认与 MCP 默认不一致且无人知道”的重复问题。

工具清单以 `tool_definitions` 为唯一来源：`tools/call` 的“是不是已知工具”直接由它派生，因此结构上不可能再出现第二份清单。处理逻辑仍留在 `call_tool` 的 match 里——各工具的参数与结果形态差异很大，收成函数指针表只是把同样的代码挪个位置，不会减少维护点。

命令行暂不新增子命令（见非目标）。

## 兼容性与影响面

| 场景 | 影响 |
| --- | --- |
| 旧客户端发旧请求 | 输出逐字节不变：`include` 缺省，新字段均为可选 |
| 旧客户端解析 `engine:state` | 多出字段，JSON 解析不受影响 |
| 新客户端 → 旧引擎 | `include` 未知组被忽略；`engine:hittest` / `engine:find` 返回 `not_supported`；`capabilities` 可先行判断 |
| 性能 | 树上每个节点多一次可选的 `debug_content` 调用；`find` 与 `path` 各多一次遍历；`fps` 每帧一次时间读取；`hittest` 一次主线程往返 |

## 风险

- **`debug_content` 在热路径上的分配**：只在大树 + `include: ["content"]` 时发生，且实现要求在生成时截断。MCP 默认开启，因此大场景下列表输出会明显变大，用 `limit` / `depth` 控制。
- **`hittable` 被误读成“有监听器”**：靠命名与文档强制区分，工具描述里必须原样写出这句限定。
- **主线程往返**：`engine:hittest` 与输入注入一样可能被渲染阻塞；不提高到主线程优先级，保持与输入注入一致。
- **截图图像处理**：`Snapshot` 新增的裁剪 / 描边需要处理 `stride` 与 BGR(A) 通道序；只支持 `Rgba8` / `Bgra8`，与既有编码路径一致。
- **帧号语义**：帧号只保证单调递增，不保证与具体节点属性的因果对应；客户端靠“读帧号 → 等 → 再读”自行同步，协议不提供阻塞式等帧，所以读到滞后一帧的 bounds 仍然可能。
- **范围蔓延**：本文严格限定为观察类。写属性、暂停、单步需要另开 RFC。

## 分阶段实施

详细任务、改动文件清单与验收都放在迭代文档：[docs/debug-inspection.iteration.md](../docs/debug-inspection.iteration.md)。

| 迭代 | 范围 |
| --- | --- |
| M1 | `Node::debug_content` / `debug_state` 与 text / sprite / video / editable / animation 的实现 |
| M2 | 派生事实计算 + `engine:tree` 的 `include` + `engine:props` 增补 |
| M3 | `engine:hittest` + `engine:find` + `path` / `parentId` |
| M4 | `engine:state` 增补（帧号 / fps / 暂停 / 指针 / 焦点）+ 截图高亮 / 裁剪 |
| M5 | MCP 工具（新增两个、参数扩展、表驱动重构、结构化输出与限量）+ README 同步 |

## 决策记录

| 编号 | 决策 | 日期 |
| --- | --- | --- |
| D1 | 节点语义通过 `Node` trait 的两个**默认空实现**方法暴露（`debug_content` / `debug_state`），拆分而不是合并：列表要便宜的单行摘要，单节点诊断要完整事实。第三方节点零改动兼容。 | 2026-12-10 |
| D2 | `debug_state` 返回自由形态的 JSON object，不定义每类型的 schema；顶层 `content` 键作为摘要兜底。 | 2026-12-10 |
| D3 | `debug_content` 返回 `None` 时回退到 props 旁表的 `text` / `src` / `value`，保证未实现该方法的节点类型也有摘要。 | 2026-12-10 |
| D4 | 有效可见性 / 不透明度 / 可交互性、`hiddenBy` / `interactiveBy`、`hittable`、`cursor`、舞台包围盒、绘制序号、路径全部由调试桥计算，不写入节点的引擎状态。 | 2026-12-10 |
| D5 | `hittable` 只是标志与几何的推导，文档与工具描述必须声明它既不代表有监听器，也不代表未被遮挡；真实答案由 `engine:hittest` 给出。 | 2026-12-10 |
| D6 | `engine:tree` 用 `include: ('content'\|'state'\|'geometry'\|'path')[]` 按组开关额外字段，默认空数组保持旧输出；未知组名忽略以支持新旧版本混用。 | 2026-12-10 |
| D7 | `engine:hittest` 为只读查询，不写指针状态、不刷新 hover、不派发事件；给 `nodeId` 时报告 `coveredBy` / `emptyBounds`，不做自动寻找可命中点的容错。 | 2026-12-10 |
| D8 | `engine:find` 只接受扁平字段条件，不引入表达式语言；结果按深度优先 + 绘制顺序排列，`limit` 默认 50、上限 200；遇到 `limit` 立即停止遍历，只回报 `truncated`，不回报匹配总数（`contentContains` 需要逐节点生成摘要，完整统计太贵）。 | 2026-12-10 |
| D9 | 帧计数落在 `Graphics`（一个原子 `u64`，在唯一的呈现点自增），`FpsMeter` 改为无条件 tick；只把 `frame` / `fps` 暴露到 `engine:state`，不加逐节点帧戳，也不在请求上加 `waitForFrame`，帧同步由客户端轮询 `frame` 完成。 | 2026-12-10 |
| D10 | 截图的裁剪与描边落在 `Snapshot` 上（先裁剪、再缩放、后画框），描边宽度按输出像素恒定；只支持 `Rgba8` / `Bgra8`。 | 2026-12-10 |
| D11 | 协议默认值面向兼容（`include` 为空），MCP 默认值面向 agent（`include` 为 `content` + `state`），差异必须在工具描述与文档中写明。 | 2026-12-10 |
| D12 | 写属性、暂停、单步仍不在范围内；事件监听器与组件名需要 kit 侧改动，另议。 | 2026-12-10 |
| D13 | MCP 工具清单以 `tool_definitions` 为唯一来源，已知工具判断由它派生；处理逻辑保留在 `call_tool` 的 match 中，不引入函数指针表。 | 2026-12-10 |

## 替代方案

- **全部默认返回**：树里直接塞内容摘要与派生事实。省一个参数，但破坏旧客户端输出、且让想省带宽的客户端无法选择；内容摘要的字符串开销约为其余字段的十倍。
- **只用一个 `debug_state` 方法**：树要为每个节点构造完整 JSON 才能取摘要，成本与复杂度都更高。
- **调试桥 `downcast` 到具体节点类型**：不必改 `moyu_core`，但会让调试桥依赖 `moyu_nodes`，并且外部节点（live2d / spine）永远无法自述。
- **图像处理放到 `moyu_image`**：更通用的归属，但需要给 `Snapshot` 增加公开的格式归一化出口，`moyu_debugger` 也要新增依赖；直接加在 `Snapshot` 上更省接口。
- **用 `engine:eval` 拼装语义**：需要 kit 把内部状态暴露到 `globalThis`，属于跨仓库改动，而且看不到引擎派生事实（`global_opacity`、`global_content_bounds`、有效可见性）。
- **给每个节点记录“包围盒由第几帧计算”**：能精确表达新鲜度，但要在渲染路径上给每个节点写一个帧号字段；客户端轮询 `engine:state.frame` 以更低代价覆盖了同样的需求。
- **在请求上加 `waitForFrame`**：客户端少写一个轮询，但把轮询与超时语义塞进协议，而且没有逐节点帧戳时它并不能真正保证新鲜度，容易给出虚假的安全感；客户端轮询 `frame` 成本相同、协议面更小。
