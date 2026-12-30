# moyu_godot — 在 Godot 里运行末语

把末语引擎做成 Godot 的扩展节点：引擎渲染到一张纹理，Godot 采样这张纹理并把它画进自己的场景。画面全程留在同一个 Vulkan 设备上，所以它可以并排放在 2D 界面里，也可以贴到 3D 物体的材质上参与遮挡与后处理。

## 运行示例

首次运行前，在仓库根目录准备以下本地文件，Git 会忽略它们：

- Godot 4.7.2 Windows x86_64：把解压后的可执行文件放到 `crates/godot/tools/godot/`，也可以用 `-GodotExe` 指定路径。
- 内置示例字体：`assets/fonts/SourceHanSansSC-Regular.otf`。用 `-Project` 运行其他工程时，字体由该工程的 `index.json` 指定。

```powershell
pwsh -File crates/godot/scripts/run-demo.ps1                          # 2D 场景
pwsh -File crates/godot/scripts/run-demo.ps1 -Scene vn_3d             # 3D 遮挡场景
pwsh -File crates/godot/scripts/selfcheck.ps1                    # 内部 2D/3D 回归
pwsh -File crates/godot/scripts/selfcheck.ps1 -GpuValidation      # 开启 Vulkan 验证层
```

脚本会构建 cdylib、拷进示例工程、写好 `.godot/extension_list.cfg`（Godot 只读这个文件，不扫描 `*.gdextension`），再以 Forward+ / Vulkan 启动。`run-demo.ps1` 是手动运行入口，`selfcheck.ps1` 是仓库内部回归入口，后者只使用内置示例工程，不接受外部项目参数。

2D、3D 场景只展示插件接入，不包含自动化断言。

## 跑自己的项目

开发时用 dev server，**不需要打包**：

```powershell
# 1. 在项目里起 dev server（以 gallery 为例）
cd packages/gallery; yarn dev          # http://localhost:6023

# 2. 另开一个终端，让 Godot 跑它
pwsh -File crates/godot/scripts/run-demo.ps1 -Project http://localhost:6023/index.json
```

`-Project` 接受两种形式：

| 形式 | 用途 |
| --- | --- |
| dev server URL | 开发时的常规方式。引擎从 dev server 拉入口脚本与资产，改文件后 vite 的热更新直接作用到 Godot 窗口里的运行时（实测日志 `[vite] hot updated: /src/...`），不需要重启 |
| 目录路径 | 运行组装好的工程：目录里有 `index.json`、bundle 与 `assets/`，例如 `crates/godot/demo/moyu-project`。分发时才需要这种形态（由 `moyu pack` 产出） |

不加 `-Project` 时跑的是示例仓库自带的 `crates/godot/demo/moyu-project`。

`-Project` 仅适用于手动运行。内部回归固定使用示例工程，不对任意项目的业务行为作自动判断。

## 用法

把 `MoyuEngine` 节点放进场景，在场景脚本里配好工程路径，再在 `output_ready` 信号里取纹理：

```gdscript
func _ready() -> void:
    engine.output_ready.connect(func(): screen.texture = engine.get_texture())
    engine.output_released.connect(func(): screen.texture = null)
```

节点导出属性：

| 属性 | 作用 |
| --- | --- |
| `project_path` | 工程入口：`index.json` 或其所在目录。留空用默认位置（编辑器里是 `res://moyu-project`，导出版里是可执行文件同级的 `moyu-project/`）；`res://` 路径会被转换，仅在工程位于磁盘上时可用（编辑器与调试构建） |
| `output_size` | 引擎渲染分辨率。**留零表示跟随窗口**（按画面在屏幕上的实际像素渲染，窗口缩放后依然清晰）；填具体尺寸则固定以该分辨率渲染，由场景缩放显示 |
| `stage_rect` | 引擎画面在视口里的位置与大小（设计坐标）；输入坐标按它换算回引擎画面像素。留空表示整个视口 |
| `paused` | 停止给引擎喂帧；画面停在最后一帧 |

当末语工程配置 `"stageSize": "auto"` 时，舞台跟随引擎的输出尺寸。把 `output_size` 设为 `(0, 0)`，窗口缩放时舞台尺寸会随画面更新，脚本收到 `resize` 事件。固定 `output_size` 时，窗口缩放只改变 Godot 显示纹理的大小。

方法与信号：

| 成员 | 说明 |
| --- | --- |
| `get_texture()` | 2D 用的纹理（UNORM 视图） |
| `get_texture_srgb()` | 3D 材质反照率用的纹理（sRGB 视图） |
| `frame_count()` / `is_running()` | 已渲染帧数 / 是否在运行 |
| `output_ready` | Godot 的绑定已指向引擎纹理，可以显示了 |
| `output_released` | 纹理即将注销；持有者必须在这里把手上的引用放掉 |
| `quit_requested` | 剧本要求退出；怎么退由场景决定 |
| `start_failed(reason)` | 引擎没能启动，参数是原因。场景接管了就由场景决定下一步；没人接管时节点自己弹窗报错并结束游戏 |

## 渲染与纹理交接

1. **同一线程提交**。引擎的帧必须与 Godot 的帧在同一线程提交，所以引擎在节点的 `_process` 里同步渲染（`Core::render_frame_inline`），不使用自己的渲染线程。
2. **一图两视图**。Godot 创建并持有原始 RID，末语通过 `FrameOutput` 借用同一张 Vulkan 图像。两个取纹理方法返回同一个 `Texture2DRD`，2D 画布按 UNORM 采样，3D 材质反照率使用 sRGB 视图。
3. **首次使用与重设尺寸**。Godot 先清屏，用一个工作组的 Compute Pass 建立采样布局，提交后末语才开始绘制。新尺寸通常晚一个 Godot 帧生效，准备期间沿用旧图。每帧绘制和可选的截图复制结束后，末语把图像转回采样布局。
4. **发布与回收**。首帧画好且绑定生效后才发 `output_ready`。更换尺寸时，等场景重绑且 wgpu 归还图像后，主线程才释放旧 RID。待回收图像达到 5 张时暂停分配，恢复后按最新请求准备。

### 光标

末语按鼠标悬停的节点切换光标形状。要使用自定义图片，请在 Godot 工程中调用 `Input.set_custom_mouse_cursor()`，按形状指定图片和热点。例如，末语的 `pointer` 对应 `Input.CURSOR_POINTING_HAND`，`grab` 和 `grabbing` 都对应 `Input.CURSOR_DRAG`。使用相同形状的 Godot 控件和末语节点共用一张图片。

Godot 在**每个输入事件**里都会按指针下的控件重设光标形状（指针下没有控件时设成箭头）。这件事发生在 `_process` 之后、本帧绘制之前，所以节点在 `_process` 里设的形状会被当帧的输入覆盖：鼠标在可点区域上移动时，形状就在箭头与手形之间高频来回切换。

节点为此自带一个盖住引擎画面的 `Control`，把引擎要的形状写进它的 `default_cursor_shape`。Godot 分派事件时从它取形状，自己设的就已经是引擎要的那个，不需要事后纠正。这个控件 `mouse_filter = PASS` 且不拿焦点，只是转发，不吃输入（点击照常到达引擎），大小也就是画面本身。

节点还会在每帧和每次处理完输入事件后检查光标形状，以处理脚本主动修改光标和平台行为差异。形状不一致时才调用平台接口。

### 输入与系统外观

节点收到 `NOTIFICATION_OS_IME_UPDATE` 时，从 `DisplayServer` 读取合成文本和选区，转换为 `WindowSystemEvent::ImePreedit`。Godot 4.7 的文档仅注明 macOS 支持这两项查询。没有键码、只携带 Unicode 字符的按键按 `ImeEvent::Commit` 处理。

输入框和 `system` 插件通过末语的 `PlatformClipboard` 读写纯文本。节点在启动和窗口重新获得焦点时读取系统主题，系统强调色由末语平台层提供。`startDragWindow` 请求交给 Godot 主线程执行。

### 关闭窗口

Godot 在按下窗口关闭按钮时会直接结束游戏，项目来不及反应。节点的处理是：引擎运行期间把场景树的自动退出关掉（`SceneTree.auto_accept_quit`，引擎停止时恢复），窗口关闭先作为 `beforeunload` 事件交给项目。这与窗口版运行时一致，所以「确定要退出游戏吗？」这类确认弹窗能正常工作。项目决定了才退：它通过 `system` 插件的 `quit` 把决定送回来，节点发 `quit_requested`，场景再退树。项目不决定就一直开着。

### 启动失败

引擎起不来时（入口连不上、配置解析不了、这台机器不支持所要求的渲染器等），节点发 `start_failed(reason)`。有人接管时后续由场景决定；没人接管时节点弹窗显示原因，然后结束游戏。

弹窗用场景树的定时器推迟到下一帧执行，不绑在节点上。原因很具体：弹窗会跑嵌套事件循环，而事件循环会渲染帧，而渲染帧会把节点借出去（`process` 期间）；在借出去的时候弹窗就会 panic（`Gd::bind_mut() failed, already bound`），连绑在节点的延迟方法也一样。定时器回调不属于任何节点，不受这个借用影响。

## 资源与数据

**引擎工程是旁挂的数据目录**，不作为 Godot 资源导入（`moyu-project/.gdignore` 就是为此）：编辑器里引擎从磁盘读它，导出版里它被拷到可执行文件同级，由节点的默认位置找到。节点启动时将引擎数据目录设为 Godot 的 `user://moyu/`，存档、全局变量和 Godot 的用户数据放在一起。

```text
<game dir>/
├── game.exe
├── game.pck
└── moyu-project/          # 引擎工程，原样拷贝
    ├── index.json
    └── assets/

%APPDATA%/Godot/app_userdata/<game>/moyu/   # 引擎数据（user://moyu）
└── global_data.json
```

## 限制

- **官方 Godot 4.7.2 stable，Windows x86_64**：设备借用依赖该版本（`ed1daf0bf`）的 Vulkan 创建策略。其他版本或自定义构建需重新核对。扩展清单要求至少 4.7.2，节点启动时核对具体构建。
- **Forward+、Vulkan、主线程渲染、非 XR**：节点检查实际驱动、渲染方法及当前线程。Mobile、Compatibility、独立渲染线程和 XR 项目不在支持范围。项目须关闭 OpenXR，命令行只允许省略 `--xr-mode` 或指定 `--xr-mode off`。
- **Vulkan 1.2 及以上**：扩展借用 Godot 的主队列，只向 wgpu 暴露双方共用的设备能力。mipmap 由工作线程录制、渲染线程提交。节点退出时先通知场景解除绑定，停止 Tokio 运行时后再释放设备引用。
- **一个进程一个引擎**：Core、配置、脚本运行时都是「设置一次」的全局状态，第二个节点报错而不启动，卸载后也不能再起。启动中途失败的节点也会占住这个名额：失败前可能已经写好的全局状态回不去，占住名额比让下一个节点在半成品状态上开跑更清楚（失败原因由 `start_failed` 报告）。
- **引擎工程读文件系统，不读导出归档**：`res://` 里的文件在导出版中位于 PCK 内，只有 Godot 的 `FileAccess` 能读它，引擎读的是文件系统。所以引擎工程必须旁挂为目录（如上），不能放进 PCK。
- **光标图片**：图片由 Godot 工程管理。末语 `index.json` 中的 `cursor` 配置和运行时 `system.setCustomCursors` 不会替换 Godot 的光标图片。
- **光标承载控件盖住画面**：节点自带的光标承载控件覆盖引擎画面区域。它不吃输入，但如果场景把 Godot 自己的控件放在画面**之下**的绘制顺序里，那些控件不会再收到 GUI 输入（它们本来也被画面遮住）。

## 后续待办（非阻塞）

- [x] **P0.6：Windows 退出崩溃。** 正式依赖已锁定 Kira `af26f85`，本机默认构建的 2D、3D 自检、音频播放中退出和节点移除均正常退出。启动脚本的退出码传播另行处理。
- [ ] **同名音效并发加载。** 首次 `loadAndPlay` 返回的 Promise 完成前再次播放同名音效，可复现 `No sound data available to play`。等待首次加载完成后重放正常。检查 `crates/audio/src/manager.rs` 中已有条目但尚未解码的分支。
- [ ] **启动时的节点重入。** 历史 2D 日志在加载外部工程时出现过 `Gd<T>::bind_mut() failed, already bound`。本次未复现。再次出现时用 `RUST_BACKTRACE=1` 保留调用栈。

## 结构

| 文件 | 内容 |
| --- | --- |
| `src/bridge.rs` | 把 Godot 的 Vulkan 设备包进 wgpu-hal + wgpu-core；两个 drop callback 保证 Godot 始终是设备与实例的所有者 |
| `src/bridge/profile.rs` | 限制 HAL 对物理设备的能力查询，检查设备扩展和特性请求 |
| `src/handles.rs` | 取 Godot 暴露的实例、物理设备、逻辑设备、主队列及队列族索引 |
| `src/window_system.rs` | 引擎看到的窗口系统：没有 surface（于是引擎渲染到纹理），需要 Godot 的窗口操作排队交给主线程 |
| `src/output.rs`、`src/prepare_output.comp` | 输出纹理创建、采样布局初始化、借用、重绑与回收 |
| `src/engine.rs` | 引擎节点：启动、每帧渲染、输入翻译、暂停、退出 |
| `demo/` | Godot 示例工程：2D 场景、3D 遮挡场景、示例剧本工程 |
