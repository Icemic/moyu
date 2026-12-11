# RFC：已读记录（Read Record）

- **状态**：草案（待评审）
- **日期**：2026-12-10
- **作者**：末语项目组
- **适用范围**：`sixu`（运行期行标识）、`moyu_scenario`（已读记录）、`moyu_pal`（appdata 追加/原子写）、`packages/kit`（跳过策略）
- **相关实现**：`sixu/src/runtime/executor.rs`、`sixu/src/runtime.rs`、`sixu/src/fingerprint.rs`、`crates/scenario/src/{executor,lib,commands,types}.rs`、`crates/platform/src/fs/appdata_*.rs`、`packages/kit/src/hooks/useStage.ts`
- **相关文档**：[scenario backlog 迭代](../docs/scenario-backlog.iteration.md)、sixu `docs/ast-fingerprint.md`

## 摘要

已读记录要解决两件事：**一行的稳定身份**，以及**全项目共享的访问记录**。本方案：

1. 行身份直接复用 sixu 已有的 `fingerprint_child_semantics(child)`（AST 内容指纹），截断为 64 位。**不改剧本语法、不动 AST 公开结构、不改存档格式**；
2. sixu 只在运行期把正在执行的文本行的指纹通过 `handle_text` 交给执行器（新增 `LineContext`）；
3. `moyu_scenario` 维护一个全局 `HashSet<u64>`，落盘为 `appdata/read_record.bin`（快照）+ `appdata/read_journal.bin`（追加日志）；
4. 文本事件带 `lineId` 和 `wasRead`，kit 据此实现「仅快进已读」；已读状态在**推进时**写库（pending 模式），避免“停下来的未读行被立刻标成已读”。

## 背景

### 现状

- sixu 的 `fingerprint_child_semantics`（`sixu/src/fingerprint.rs:102`）已经能为单个 `Child` 计算稳定的 128 位语义指纹：attributes + content 参与，注释和 marker 不参与，template literal 按 AST 结构编码而不是按求值结果。算法带版本前缀 `sixu:block-fingerprint:v1`。
- 运行期执行器（`sixu/src/runtime/executor.rs:26`）的 `handle_text` 只拿到已经解析好的 `leading/text/tailing`，**拿不到这一行在 AST 里的身份**；`process_child` 里 `child` 在进入内容分支前是可见的（`sixu/src/runtime.rs:428`）。
- `ScenarioEvent::Text`（`crates/scenario/src/types.rs`）只有三个文本字段，宿主无法判断“这行读过没有”。
- kit 的跳过是宿主驱动的：`skipState` + `nextLine()` 定时链（`packages/kit/src/hooks/useStage.ts`），已经有 skip/auto blocker 和 `getSeekingType() === 'warp'` 抑制现场效果的约定。
- 全局持久化现状：permanent variables 存在 `appdata/global_data.json`，每次修改整文件重写；存档在 `appdata/saves/*.sav`（zip）；Web 走 OPFS，不支持时退化为 localStorage + base64（`crates/platform/src/fs/appdata_web.rs`）。`write_to_appdata` 是直接整写，不是原子替换（`crates/platform/src/fs/appdata_native.rs`）。

### 不足

1. **没有行身份**。按行号或 `(story, paragraph, index)` 记录，插入/删除一行会让后面全部错位——玩家会看到“没读过的剧情被跳过”。常见 Web 引擎的 `(sceneName, sentenceIndex)` bitset 就是这种问题。
2. **不能复用 `//#marker`**。`handle_marker` 每触发一次就生成一份完整 `RuntimeSnapshot` 并塞进 `checkpoints`（`crates/scenario/src/executor.rs:96`），每行一个 marker 等于每行一份快照；而且 marker 的触发时机在文本之后，语义是跳转锚点，不是已读身份。
3. **不能要求作者手工加标识**。sixu 的核心使用方式是手写剧本，任何需要额外注释行的方案都不可接受（本 RFC 明确拒绝）。
4. **已读不能进存档槽**。已读是跨存档、跨周目的全局进度，读旧档不应回滚。
5. **不能塞进 permanent variables**。设置项级别的 key/value 和几十万行的集合不是一类数据；框架每次改设置都整文件重写，写入量不可接受，而且 `u64` 过大时过 JS 边界还有 2^53 精度问题。

## 目标

- 行身份零侵入：不改剧本写法，不改 `Child` 公开结构，不改 `Block::fingerprint`，不改存档格式。
- 已读集合全项目共享，跨 story、跨存档、跨周目一致。
- 记录与查询在内存中 O(1)；落盘增量追加，单次会话写入量为 KB 级。
- 崩溃最多丢最近几条记录，不损坏其余数据，不阻塞游戏。
- 文本事件在显示前给出 `wasRead`，宿主不需要额外查询。
- 支持“仅快进已读”：快进停在第一条未读行之前。

## 非目标

- 不引入 `//#line` 或任何行标识语法。
- 不复用 `//#marker`。
- 不做按行号/索引的 bitset。
- 不把已读写进存档或 permanent variables。
- 不做“内容改写后的已读迁移/模糊匹配”（改字即视为新行）。
- 不覆盖 `@text` 命令与选项行（见「后续」）。
- 不做多实例锁、云同步、压缩。
- 不做引擎侧 `warp` 式“快进到未读”（见「后续」）。
- 不做已读百分比 UI、已读文本样式（可作为后续基于本 RFC 的独立改动）。

## 语义

### 行身份

```
lineKey = u64::from_be_bytes(Fingerprint::as_bytes()[0..8])
lineKey 的文本表示 = 16 位小写十六进制
```

- 指纹覆盖：说话人（leading）、正文（text）、tailing、attributes（含 `cond` 等条件）。
- 不覆盖：注释、marker、出现位置、story/paragraph 名。
- 结论：格式变化、注释、增删其他行、移动位置、改 story/paragraph 名都不影响身份；改这一行的文字/说话人/tailing/条件会变成新行；**全项目内完全相同的文本共享同一身份**。
- 64 位碰撞概率：10 万行约 2.7e-10，20 万行约 1e-9。

### 已读

- “已读”= 这一行的指纹存在于全局集合中。
- 一行被标记为已读的时机是它被**推进**（或保存、跳转、故事结束），不是它被 emit 的瞬间。
- 同一段文本重复出现时共享已读状态，不做出现序号区分（包括连续两次出现同一行：第二次会被视为已读）。

## 设计

### 1. sixu：运行期行上下文

新增：

```rust
// sixu/src/runtime/executor.rs
pub struct LineContext<'a> {
    /// Stable semantic fingerprint of the executing child's AST.
    /// Comments and markers are excluded; template literals are encoded structurally.
    pub content_fingerprint: Fingerprint,
    /// Marker bound to this child, if any. Reserved for future use.
    pub marker: Option<&'a LineMarker>,
}

fn handle_text(
    &mut self,
    ctx: &mut RuntimeContext,
    line: &LineContext<'_>,
    leading: Option<&str>,
    text: Option<&str>,
    tailing: Option<&str>,
) -> Result<bool>;
```

在 `process_child` 里，`match child.content` 之前**只对文本行**算一次：

```rust
// Only text lines pay for the fingerprint; a Block child would hash its whole subtree.
let line_fingerprint = match &child.content {
    ChildContent::TextLine(..) => Some(fingerprint_child_semantics(&child)),
    _ => None,
};
```

`TextLine` 分支里组上下文并调用：

```rust
let line = LineContext {
    content_fingerprint: line_fingerprint.expect("text line always carries a fingerprint"),
    marker: marker.as_ref(),
};
self.executor
    .handle_text(&mut self.context, &line, leading.as_deref(), text.as_deref(), tailing.as_deref())?;
```

- 只对 `TextLine` 计算并传递（`fingerprint_child_semantics` 对文本行是常数级开销；不要对 `Block` child 调用，那会递归哈希整棵子树）。
- 不改 `Child`、不改 `Block::encode`、不改 `Fingerprint` 协议。
- 因为指纹没有进入 `Block::fingerprint`，存档 block pool 的去重逻辑（`crates/scenario/src/utils.rs`）完全不受影响：内容相同的 block 指纹仍然相同，它们携带的行指纹也必然相同。这也避开了“把行标识写进 AST”会带来的问题：相同内容但不同标识的 block 被指纹合并后，读档后的行身份会串。
- 只改 `handle_text`；`handle_command` / `handle_extra_system_call` 暂不加，避免扩散。

### 2. moyu：已读记录

新增模块 `crates/scenario/src/read_record.rs`，由 `ScenarioPlugin` 与 `ScenarioExecutor` 通过 `Arc<Mutex<ReadRecord>>` 共享。

```rust
pub(crate) struct ReadRecord {
    keys: LineSet,            // HashSet<u64, BuildHasherDefault<IdentityHasher>>
    unsent: Vec<u64>,         // keys the writer queue refused; retried next frame
    pending: Option<u64>,     // line currently displayed but not acknowledged
    journal_bytes: usize,
}
```

`LineSet` 用 identity hasher（key 本身是 XXH3 输出，分布均匀，不需要 SipHash）：

```rust
#[derive(Default)]
pub(crate) struct IdentityHasher(u64);

impl Hasher for IdentityHasher {
    fn write(&mut self, _: &[u8]) {
        unreachable!("read record keys are only hashed as u64")
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = value;
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

pub(crate) type LineSet = HashSet<u64, BuildHasherDefault<IdentityHasher>>;
```

### 3. pending 时序

`pending` 保存“当前已经显示、但玩家尚未推进”的行。落点：

| 事件 | 动作 |
|---|---|
| `handle_text` emit（非 warp） | 先标记上一个 `pending`，再计算本行 `wasRead`，再设置本行 `pending` |
| `nextLine` 真正开始执行 | 标记 `pending` |
| `Finished` | 标记 `pending` |
| `saveGame` | 标记 `pending`（当前行会被存档保存并在读档后恢复显示） |
| `jumpToRecord` | 在 `begin_runtime_transition` 之前标记 `pending` |
| `startStory` / `terminateStory` / `loadGame` / `resetGame` / `warp` | 丢弃 `pending`（不标记） |
| `beforeunload` / 显式 flush | 只刷日志，不标记 |

约束：

- `nextLine` 的标记必须放在 `disable_next_line` 检查、以及“不可跳过 wait 直接返回”之后；被忽略的推进不能标记。
- `!` tailing 的自动推进会连续 emit 文本，所以标记必须由 executor 在“下一次 emit”完成，不能只依赖 `nextLine`。
- “先标记上一个、再查本行”是有意的：连续两行完全相同时，第二行会被视为已读。
- 整个流程只有单线程写 pending（executor 在 step loop 内，`nextLine` 在 `disable_next_line` 为 false 时才会执行），不存在并发覆盖。

`wasRead` 是**本次 emit 之前**的状态，宿主在显示前就能拿到。

### 4. 事件

`ScenarioEvent::Text`（`crates/scenario/src/types.rs`）新增两个可选字段：

```rust
pub struct TextLine {
    pub leading: Option<String>,
    pub text: Option<String>,
    pub tailing: Option<String>,
    /// 16 lowercase hex chars of the 64-bit line key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub line_id: Option<String>,
    /// Whether this line was already read before this emission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub was_read: Option<bool>,
}
```

- 引擎发出的字面文本行两个字段都有。
- 宿主（framework 的 `@text` 命令）自行构造的 `TextLine` 可以不带这两个字段；`#[ts(optional)]` 保证现有 TS 代码不需要改。
- 字段都表示“追加”，`ScenarioEvent` 仍是 untagged，旧宿主不会受影响。

### 5. 存储

文件直接放在 appdata 根目录，与 `global_data.json` 同级。

#### `read_record.bin`

```
offset  size  field
0       8     magic = b"MOYUREC\0"
8       2     format_version = 1 (u16 LE)
10      2     key_version_len (u16 LE)
12      N     key_version bytes (Fingerprint::VERSION, UTF-8)
12+N    4     key_count (u32 LE)
16+N    8*C   keys, u64 LE, ascending
```

- `key_version` 用来识别指纹算法版本；不匹配时视为空记录（打日志，下次 compact 覆盖）。
- 尾部多余字节忽略；`key_count` 与文件长度不匹配视为损坏。
- 键排序只是为了快照稳定、便于 diff，不影响查询。

#### `read_journal.bin`

- 连续的 8 字节小端 key，无头部。
- 长度不是 8 的整数倍时，丢弃尾部不完整记录。
- 重复 key 是允许的，加载时用集合去重。

#### 加载

加载放在 `ScenarioPlugin::init`，与 `global_data.json` 的加载相互独立：任一文件缺失或失败都不影响另一个，也不阻塞启动。

1. `read_record.bin` 存在且合法 → 灌入集合；
2. `read_journal.bin` 存在 → 按 8 字节重放；
3. 任一文件损坏 / 版本不匹配 → 打日志、当作空数据继续（不阻塞启动）；
4. 加载完成后，若 journal 已达到 compact 阈值（见下），下一帧由 `pump` 折进快照。

#### 写入与 compact

- **不攒批**：一行被确认已读时，它的 key 立刻交给写任务（一次 8 字节 append，不 fsync）。已读数据只有“写入频率”这一个成本，append 本身极便宜，没有理由为它引入“退出时可能丢最后 1 秒”的缓冲窗口。
- 写任务队列满（256 条）时，key 退回内存里的 `unsent`，`ScenarioPlugin::update` 每帧调用 `pump` 重试；这段时间 key 已在 `keys` 里，查询与统计不受影响。
- `journal_bytes >= 32 KiB` 时 compact：
  1. 写任务在锁内取当前全部 `keys` 生成快照字节（`unsent` 里的 key 本来就在 `keys` 中，随之一起写入）；
  2. `write_to_appdata_atomic("read_record.bin", bytes)`；
  3. 成功后 `remove_from_appdata("read_journal.bin")`，清空 `unsent`，`journal_bytes = 0`。
- 所有文件操作由单个写任务串行执行，不并发写同一文件。
- 崩溃 / 强退最多丢失“还没写出的那一次 append”（正常为 0 行），不需要退出钩子，也不需要宿主在 quit 前调用任何命令。
- 锁只用于读写内存数据，生成快照字节后立刻释放；不在持锁期间 `await` 或做文件 IO。
- `clearReadData` 先清空内存，再把删除文件的任务排进同一个写队列；队列的先进先出顺序保证它排在所有在途 append 之后，不会被旧数据写回。
- compact 期间的顺序保证：快照写成功之后才删 journal；快照一定包含“删除 journal 之前的所有 key”。因此崩溃不会造成数据回退：
  - 快照写到一半崩 → 旧快照保留，journal 完整；
  - 快照写完、删 journal 前崩 → 新快照有效，journal 重放只会产生重复 key；
  - 删 journal 时崩 → 新快照有效，journal 最多残留部分数据，重放无害。

#### 需要新增的平台能力

`crates/platform/src/fs`：

```rust
pub async fn append_to_appdata(relative_path: &str, data: Vec<u8>) -> Result<()>;
pub async fn write_to_appdata_atomic(relative_path: &str, data: Vec<u8>) -> Result<()>;
```

| 平台 | `append_to_appdata` | `write_to_appdata_atomic` |
|---|---|---|
| native | `OpenOptions::append(true)` 打开后写入 | 写 `<path>.tmp` 后 `rename` 覆盖 |
| web（OPFS） | `createWritable({ keepExistingData: true })` 后 seek 到末尾写入 | 直接调用现有 `write_to_appdata`（OPFS 只在 `close()` 时提交，等价原子） |
| web（localStorage） | 读 + 拼接 + 写（体积最多 32 KiB，可接受） | 直接调用现有 `write_to_appdata`（`setItem` 原子） |

失败处理：任何写失败都只打日志，数据继续留在内存，下次 flush 重试；不向上抛错、不阻塞游戏。

#### Web 注意

- localStorage 回退路径没有真正的 append，按上表退化为“读改写”，因为 journal 上限只有 32 KiB。
- `read_record.bin` 在 10 万行时约 800 KB，base64 后约 1.1 MB；仍在 localStorage 5 MB 配额内。如果以后超限，第一选择是降低 compact 阈值/拆分文件，而不是上压缩（随机哈希压缩率接近 0）。

### 6. 命令

`crates/scenario/src/commands.rs` 新增：

```rust
IsLineRead { line_id: String },   // 16 lowercase hex chars
GetReadStats,
ClearReadData,
FlushReadData,
```

- `isLineRead`：给调试和宿主兜底用；正常渲染路径不需要它（事件里已经带了 `wasRead`）。输入非法十六进制时返回 `false`。
- `getReadStats`：对当前已加载的 story 逐个统计“不同文本行指纹总数 / 其中已读数量”：

```rust
#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReadStatsEntry {
    pub story: String,
    pub total_lines: u32,
    pub read_lines: u32,
}
```

按需计算（10k 行量级约 1 ms），不做缓存；story 增删/热替换后自然重算。
- `clearReadData`：清空内存集合并删除两个文件。`resetGame`、`loadGame` **不会**清空已读。
- `flushReadData`：先重试 `unsent`，再排一个不携带 key 的 barrier 任务，resolve 时表示“此前提交的写入都已完成”。它只是给宿主机/测试一个确定性等待点，退出不需要它。

### 7. warp 与调试

- executor 在 `warp_state` 为 `Some` 时不更新 `pending`、不写库，只照常计算并携带 `wasRead`；`warp()` 通过 `begin_runtime_transition` 丢弃进入 warp 前的 `pending`。
- 与 framework 现有 `getSeekingType() === 'warp'` 抑制现场效果的约定一致。
- 调试工具的 host 驱动 fast-forward 会正常标记已读（和 Ctrl 跳过同路径）。这是可接受的；如后续需要，再加“暂停记录”的调试开关。

### 8. 性能

本机 release 实测（合成 10k 文本行，每行约 40 个中文字 + 60 字符角色名）：

| 操作 | 结果 |
|---|---|
| `fingerprint_child_semantics(&child)` | 95.8 ns/行 |
| `HashSet` 构建（50k keys / 390 KB） | 0.26 ms |
| `HashSet` 构建（200k keys / 1.56 MB） | 1.02 ms |
| `contains`（identity hasher） | 3.1–3.9 ns |
| `contains`（默认 SipHash） | 4.9–7.8 ns |
| 50k 排序 Vec 二分 | 10.7–12.8 ns |

结论：

- 每行新增约 100 ns，远低于一次事件分发（微秒级）；快进路径（80 ms/行）完全不受影响。
- 启动加载为毫秒级；内存约 11–12 B/key（50k ≈ 0.6 MB，200k ≈ 2.4 MB）。
- 每行一次 `fingerprint_child_semantics` 是常数开销；不要扩展到 `Block` child。
- 每次会话写入量：每行一次 8 B append（读 3600 行约 29 KB、3600 次 8 字节写）+ 偶发一次快照（几百 KB），相比“每 2 秒整写一次”降低约三个数量级；行级 append 的 syscall 成本远低于一次文本事件的转发成本。

### 9. kit 与 framework 接入

kit（`packages/kit/src/hooks/useStage.ts`）：

- `skipState` 增加 `readOnly: boolean`，`setSkipReadOnly(enabled)` 暴露给宿主。
- 记录最近一次文本事件的 `wasRead`（`lastTextRead`）。
- `startSkip()`：`readOnly && lastTextRead === false` 时不启动跳过。
- `dispatchTextLine`：`skipState.active && readOnly && e.wasRead === false` 时先 `stopSkip()`，再正常分发（打字机按正常速度播放）。
- `wasRead` 为 `undefined`（宿主自造文本行）时按“未知”处理：不停止、不推断。
- `fast-forward` / `warp` 不受 `readOnly` 影响。

framework（后续独立改动，不在本 RFC 实现范围）：

- 设置项 `skip_read_only`（默认 `false`），写入现有 settings。
- 可选：文本框根据 `wasRead` 显示已读样式、调试面板显示已读统计。

## 兼容性

- 无存档格式变更；旧的 `.sav` 可直接加载。
- 无剧本语法变更；现有手写 sixu 不需要任何修改。
- `TextLine` 新字段可选；未重新生成 bindings 的宿主仍可工作。
- sixu 的 `RuntimeExecutor::handle_text` 签名变化是 breaking change，但仓库内只有 `moyu_scenario` 一个实现（`crates/scenario/src/executor.rs`）和 sixu 自带测试需要跟进。
- 指纹协议升级（`Fingerprint::VERSION` 变化）会让 `key_version` 不匹配，已读数据整体作废一次；这是预期行为，会在日志中提示。

## 风险与缓解

| 风险 | 影响 | 处理 |
|---|---|---|
| 修改文本导致该行变未读 | 错别字修复后重读一次 | 接受；不做模糊匹配（误判会跳过未读内容） |
| 全项目相同文本共享已读 | 上下文不同的同一句话共享状态 | 接受；这是换取“插行/移动稳定”的代价 |
| 指纹版本升级 | 已读清空 | 版本不匹配时打日志；不做自动迁移 |
| 记到一半崩溃 | 最近几条丢失 | journal 尾部按 8 字节截断；快照在 journal 删除前写完 |
| 两个实例同时运行 | 可能互相覆盖 | 简单处理：不锁，日志提示；单实例游戏为主 |
| `@text` 命令不记录 | 用该命令显示的文本无法快进已读 | 记录为后续项；字面文本是主路径 |
| 已读文件持续增长 | 每次 compact 变慢 | 删除的行留下的孤儿 key 每行 8 B，可忽略；后续可加按 story 清理 |

## 测试与验证

- sixu：
  - `LineContext.content_fingerprint` 与 `fingerprint_child_semantics(child)` 一致；
  - 注释/marker 不影响指纹；template literal 改变量值不影响指纹；
  - 现有 executor 测试更新新签名。
- `moyu_scenario`：
  - pending：推进时标记、`disable_next_line` 时不标记、不可跳过 wait 时不标记、连续文本不丢标记、`Finished` 标记；
  - transition：`loadGame`/`resetGame`/`terminateStory`/`warp` 丢弃 pending；
  - 存储：journal 尾部半条记录丢弃、快照版本不匹配重置、快照 + journal 重放去重、compact 后 journal 清空；
  - warp：warp 期间不写库；
  - `getReadStats` 去重统计。
- 集成：gallery/framework 手动验证“仅快进已读”在首次阅读、重复文本、读档继续、跳过中途停止等场景下的行为。

## 后续（不在本 RFC 实现）

1. `@text` 命令与选项行的已读跟踪（`handle_command` 增加 `LineContext`，由宿主决定是否记录）。
2. 引擎侧 `skipToUnread`：内部快进到下一个未读行，替代 kit 的 80 ms/行 轮询。
3. 已读文本样式、已读统计页、backlog 已读标记。
4. 内容改写后的离线已读迁移工具（对比新旧剧本生成 key 映射），默认不启用。
5. 按 story 清理已读、多实例协调、云同步。

## 实施顺序

1. sixu：`LineContext` + `handle_text` 传指纹 + 测试。
2. `moyu_pal`：`append_to_appdata`、`write_to_appdata_atomic`。
3. `moyu_scenario`：`read_record.rs`（加载/写入/compact/pending）、executor、plugin、命令、事件字段、warp 抑制。
4. `yarn generate:bindings`。
5. kit：`readOnly` 跳过策略 + `lastTextRead`。
6. 文档：更新 `packages/kit/AGENTS.md`、`docs/` 下与 scenario 命令相关的说明。

## 决策记录

- 行身份 = sixu AST 内容指纹截断，不引入任何源码标记（拒绝 `//#line`）。
- 不复用 `//#marker`（checkpoint 快照开销 + 语义不同）。
- 全项目共享一个集合，不含 story/paragraph 作用域。
- pending 模式（推进时落库），不是“显示即已读”。
- 已读 key 不攒批：确认即交给写任务，宁可每行一次 8 B append，也不引入退出时丢失的缓冲窗口。
- journal + 快照双文件，文件名 `read_record.bin` / `read_journal.bin`，直接放 appdata 根目录。
- 不做多实例锁，不做压缩，不做模糊迁移。
- `wasRead` 随文本事件下发，kit/JS 不做逐行查询。
