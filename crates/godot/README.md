# moyu_godot

末语视觉小说引擎的 Godot GDExtension。通过 `MoyuEngine` 节点运行末语工程，将输出纹理接入 Godot 的 2D 界面或 3D 材质。

[官网](https://momoyu.ink/) · [末语文档](https://momoyu.ink/start/intro/) · [插件使用说明](demo/addons/moyu/README.md)

## 支持范围

当前为实验集成，支持官方 Godot **4.7.2 stable**（`ed1daf0bf`）、Windows x86_64、Forward+、Vulkan 1.2 及以上、主线程渲染、非 XR。其他 Godot 构建、平台和渲染方式尚未支持。

每个进程最多启动一次末语运行时，停止或启动失败后不能重新创建。Windows DLL 依赖 `VCRUNTIME140.dll`，干净系统分发验收尚未完成。

## 架构

Godot 持有 Vulkan 实例、设备、队列和输出图像。扩展通过 `wgpu-hal` 借用设备，在 Godot 主线程同步执行末语帧渲染。正常显示使用同设备、同队列的 GPU 零拷贝路径，无 CPU 回读或逐帧 GPU 空闲等待。

输出图像由 Godot 初始化，末语在每帧提交前恢复采样布局。重设尺寸时保留上一有效画面，等待场景解除绑定和 wgpu 归还引用后释放旧图像。退出时先停止异步运行时，再释放图形资源。

| 模块 | 职责 |
| --- | --- |
| `src/engine.rs` | 节点生命周期、帧调度、输入转换与系统交互 |
| `src/bridge.rs`、`src/bridge/profile.rs` | 设备借用、Vulkan 能力查询与启动检查 |
| `src/output.rs` | 输出纹理初始化、发布与回收 |
| `src/project.rs`、`src/editor.rs` | 工程配置、调试入口与 Windows 导出 |
| `src/window_system.rs` | 末语窗口接口与 Godot 主线程命令转发 |

## 配置与接口

项目设置 `moyu/general/project_directory` 指定末语运行时工程目录，默认 `res://moyu-project`。工程须包含 `index.json`、入口脚本及资源。在目录根部添加空文件 `.gdignore`，由末语直接从文件系统加载。

| 节点属性 | 行为 |
| --- | --- |
| `debug_project_path` | 编辑器运行时的启动入口覆盖，接受目录、入口文件、`res://` 路径或 HTTP(S) URL。留空使用项目设置，导出包始终忽略 |
| `output_size` | 输出纹理像素尺寸，默认 `1920 × 1080`。设为 `(0, 0)` 时根据显示区域自动计算 |
| `stage_rect` | 视口设计坐标中的显示矩形，用于输入映射和自动输出尺寸。零尺寸表示整个视口 |
| `paused` | 暂停帧渲染并保留最后画面 |

`get_texture()` 用于 2D，`get_texture_srgb()` 用于 3D 反照率材质，两者返回同一 `Texture2DRD`，由 Godot 选择对应视图。`frame_count()` 和 `is_running()` 提供运行状态。

| 信号 | 场景处理 |
| --- | --- |
| `output_ready` | 获取并绑定输出纹理 |
| `output_released` | 解除纹理引用 |
| `quit_requested` | 处理退出、场景切换或返回菜单 |
| `start_failed(reason)` | 处理启动错误。未连接时由节点提示错误并退出 |

引擎运行期间，窗口关闭请求转为末语 `beforeunload` 事件。自定义光标图片由 Godot 管理。存档和全局变量写入 `user://moyu/`。

## 构建与验证

从仓库根目录执行。示例需要 PowerShell 7 和官方 Godot 可执行文件。使用 Git LFS 检出示例图片及 `packages/gallery/assets/fonts/SourceHanSansCN-VF.otf`。Godot 放在 `crates/godot/tools/godot/`，或通过脚本的 `-GodotExe` 指定。

```powershell
cargo build --locked -p moyu_godot
pwsh -File crates/godot/scripts/run-demo.ps1
pwsh -File crates/godot/scripts/run-demo.ps1 -Scene vn_3d
pwsh -File crates/godot/scripts/run-demo.ps1 -Project http://localhost:8080/index.json
pwsh -File crates/godot/scripts/selfcheck.ps1
pwsh -File crates/godot/scripts/selfcheck.ps1 -GpuValidation
```

运行脚本构建并部署 Debug DLL，复制 Gallery 字体及其许可证。自检固定使用内置工程，`-GpuValidation` 需要 Vulkan SDK 验证层。

本地验证 Release 库时，执行以下命令更新示例工程：

```powershell
pwsh -File crates/godot/scripts/prepare-demo.ps1 -Release
```

开发脚本会替换示例目录中的 DLL，构建前须关闭使用该文件的进程。

## 插件分发

[Release 工作流](../../.github/workflows/release.yml)在支持的平台上同时编译 `moyu` 和 `moyu_godot`。`package-godot` 汇集各平台的 Release 库，按 `moyu.gdextension` 检查库文件，将示例工程、插件、三语说明、字体和许可证打成一个 7z 包。编辑器、Debug 导出和 Release 导出共用同一份平台库。

`main` 对应 `moyu-godot-dev.7z`，`v*` 标签对应 `moyu-godot-<版本号>.7z`（去掉前缀 `v`）。构建或打包失败会阻止 GitHub Release 和 R2 发布。插件包只上传到 GitHub Release，不写入引擎下载清单。

## 导出与已知限制

Windows 导出插件根据项目设置复制完整运行时工程到 EXE 旁的 `moyu-project/`，跳过 `.gdignore`。仅导出 PCK 不部署工程。请使用独立空目录，重复导出不会删除旧文件。

- 复制错误会显示在 Godot 导出消息中，CLI 仍可能返回 0，自动化验收须检查日志和产物。
- `register-docs` 将公开 API 文档编入分发库，导出包启动时 godot-rust 会产生相应警告。
- 首次无缓存的无界面导入曾异常退出，图形编辑器扫描通过。启动阶段仍有偶发节点重入问题。
- Godot Windows 输入法对部分 Unicode 补充平面字符存在已知限制。

验证记录与未决事项见 [Godot 路线图](../../docs/roadmap/2026-12-29-godot-tasks.md)。本模块采用 [MPL-2.0](../../LICENSE.txt)。
