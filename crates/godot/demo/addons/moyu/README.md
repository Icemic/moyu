# Moyu for Godot

[简体中文](#简体中文) · [English](#english) · [日本語](#日本語)

[Website](https://momoyu.ink/) · [Documentation](https://momoyu.ink/start/intro/) · [Quick Start](https://momoyu.ink/start/quick-start/) · [Source](https://github.com/Icemic/moyu)

## 简体中文

末语 Godot 插件通过 `MoyuEngine` 节点在 Godot 中运行末语视觉小说工程。使用末语的 React / TypeScript 工具编写界面与演出，将画面嵌入 Godot 的 2D 界面、游戏内屏幕或 3D 场景。

- **GPU 零拷贝**。与 Godot 共享图形设备，渲染结果直接作为纹理使用。
- **2D 与 3D 接入**。支持 `TextureRect` 显示和 3D 材质贴图。
- **开发服务器调试**。支持 HTTP(S) 入口，配合 Vite 热更新。
- **原生编辑器配置与导出**。通过检查器和项目设置配置，使用 Godot 导出游戏。

### 环境要求

当前为实验版本，仅支持官方 **Godot 4.7.2 stable、Windows x86_64、Forward+、主线程 Vulkan、非 XR**。每个游戏进程只能启动一次末语运行时。

### 运行示例

解压 `moyu-godot-*.7z`，在 Godot 项目管理器中导入根目录的 `project.godot`。按 F5 运行 2D 示例，或打开 `scenes/vn_3d.tscn` 后按 F6 运行 3D 示例。点击推进对话，按 P 暂停或恢复，按 Esc 退出。

### 接入已有工程

1. 将 `addons/moyu/` 复制到 Godot 工程并重新打开工程，插件自动加载。
2. 准备包含 `index.json`、入口脚本和资源的末语运行时工程，在其根目录创建空文件 `.gdignore`。在 **项目设置 → Moyu → General → Project Directory** 填写目录，默认 `res://moyu-project`。被文件面板隐藏时可直接填写路径。
3. 在场景中添加 `MoyuEngine` 和 `TextureRect`，分别命名为 `MoyuEngine`、`Screen`。将引擎的 `output_size` 设为 `(0, 0)`，按显示区域自动调整分辨率。
4. 在父节点脚本中连接纹理和退出信号。

```gdscript
extends Node

@onready var engine: MoyuEngine = $MoyuEngine
@onready var screen: TextureRect = $Screen

func _ready() -> void:
    engine.output_ready.connect(func(): screen.texture = engine.get_texture())
    engine.output_released.connect(func(): screen.texture = null)
    engine.quit_requested.connect(get_tree().quit)
```

3D 材质使用 `get_texture_srgb()`，并通过 `stage_rect` 指定画面在视口中的投影区域。设置 `paused = true` 可暂停渲染并保留当前画面。

### 调试与发布

在节点的 **Debug Project Path** 填写 `http://localhost:8080/index.json`，即可通过 F5/F6 加载开发服务器。留空使用项目设置。该值会随场景保存，所有导出版本均忽略它。

使用官方 Windows 导出模板，将完整游戏导出到独立空目录。插件自动将项目设置指定的工程复制到 EXE 旁的 `moyu-project/`，请仅在源目录中保留可分发文件。检查导出消息，确认资源复制成功。存档位于 `user://moyu/`。

## English

Moyu for Godot runs Moyu visual novel projects inside Godot through the `MoyuEngine` node. Build interfaces and visual novel sequences with Moyu's React / TypeScript tools, then display them in Godot UI, in-game screens, or 3D scenes.

- **Zero-copy GPU rendering**. Shares Godot's graphics device and exposes rendered frames as textures.
- **2D and 3D integration**. Supports `TextureRect` display and 3D material textures.
- **Development server support**. Loads HTTP(S) entry points with Vite hot updates.
- **Native configuration and export**. Uses Godot's Inspector, Project Settings, and game export workflow.

### Requirements

This experimental version supports only official **Godot 4.7.2 stable, Windows x86_64, Forward+, main-thread Vulkan rendering, and non-XR projects**. A game process can start the Moyu runtime only once.

### Run the demo

Extract `moyu-godot-*.7z` and import the top-level `project.godot` in Godot's Project Manager. Press F5 for the 2D demo, or open `scenes/vn_3d.tscn` and press F6 for the 3D demo. Click to advance the dialogue, press P to pause or resume, and Esc to quit.

### Add Moyu to an existing project

1. Copy `addons/moyu/` into your Godot project and reopen it. The extension loads automatically.
2. Prepare a Moyu runtime project containing `index.json`, the entry script, and assets. Add an empty `.gdignore` file at its root. Set its directory under **Project Settings → Moyu → General → Project Directory**, which defaults to `res://moyu-project`. Enter the path directly if the folder is hidden in the FileSystem dock.
3. Add a `MoyuEngine` and a `TextureRect` named `MoyuEngine` and `Screen` to your scene. Set the engine's `output_size` to `(0, 0)` to match the display area automatically.
4. Connect the texture and quit signals in the parent node's script.

```gdscript
extends Node

@onready var engine: MoyuEngine = $MoyuEngine
@onready var screen: TextureRect = $Screen

func _ready() -> void:
    engine.output_ready.connect(func(): screen.texture = engine.get_texture())
    engine.output_released.connect(func(): screen.texture = null)
    engine.quit_requested.connect(get_tree().quit)
```

For 3D materials, use `get_texture_srgb()` and set `stage_rect` to the screen's projected rectangle in the viewport. Set `paused = true` to suspend rendering while retaining the current frame.

### Development and distribution

Set the node's **Debug Project Path** to `http://localhost:8080/index.json` to load a development server with F5/F6. Leave it empty to use Project Settings. This value is saved with the scene and ignored by every exported build.

Use the official Windows export templates to export the complete game into a separate empty directory. The extension copies the project selected in Project Settings to `moyu-project/` beside the executable. Keep only distributable files in the source directory and check export messages for copy errors. Saves are stored in `user://moyu/`.

## 日本語

Moyu for Godot は、`MoyuEngine` ノードを通じて Godot 内で末語のビジュアルノベルプロジェクトを実行する拡張機能です。末語の React / TypeScript ツールで UI や演出を作成し、Godot の 2D UI、ゲーム内モニター、3D シーンに表示できます。

- **GPU ゼロコピー描画**。Godot とグラフィックスデバイスを共有し、描画結果をテクスチャとして利用できます。
- **2D・3D 対応**。`TextureRect` での表示と 3D マテリアルへの適用をサポートします。
- **開発サーバーとの連携**。HTTP(S) のエントリーポイントを読み込み、Vite のホットアップデートを利用できます。
- **Godot 標準の設定とエクスポート**。インスペクター、プロジェクト設定、ゲームのエクスポート機能から操作できます。

### 動作環境

実験版として、公式 **Godot 4.7.2 stable、Windows x86_64、Forward+、メインスレッドでの Vulkan 描画、非 XR プロジェクト**のみをサポートします。末語ランタイムを起動できるのは、ゲームのプロセスごとに一度だけです。

### サンプルの実行

`moyu-godot-*.7z` を展開し、Godot のプロジェクトマネージャーでルートの `project.godot` をインポートします。F5 で 2D サンプルを実行できます。3D サンプルは `scenes/vn_3d.tscn` を開いて F6 で実行します。クリックで会話を進め、P で一時停止・再開、Esc で終了します。

### 既存のプロジェクトへの導入

1. `addons/moyu/` を Godot プロジェクトにコピーし、プロジェクトを開き直します。拡張機能は自動的に読み込まれます。
2. `index.json`、エントリースクリプト、アセットを含む末語の実行用プロジェクトを用意し、ルートに空の `.gdignore` ファイルを作成します。**プロジェクト設定 → Moyu → General → Project Directory** にディレクトリを指定します。既定値は `res://moyu-project` です。ファイルシステムドックに表示されない場合は、パスを直接入力してください。
3. シーンに `MoyuEngine` と `TextureRect` を追加し、それぞれ `MoyuEngine`、`Screen` と命名します。エンジンの `output_size` を `(0, 0)` に設定すると、表示領域に合わせて解像度を自動調整します。
4. 親ノードのスクリプトでテクスチャと終了シグナルを接続します。

```gdscript
extends Node

@onready var engine: MoyuEngine = $MoyuEngine
@onready var screen: TextureRect = $Screen

func _ready() -> void:
    engine.output_ready.connect(func(): screen.texture = engine.get_texture())
    engine.output_released.connect(func(): screen.texture = null)
    engine.quit_requested.connect(get_tree().quit)
```

3D マテリアルには `get_texture_srgb()` を使用し、`stage_rect` にビューポート内の投影矩形を設定します。`paused = true` にすると、現在の画面を保持したまま描画を一時停止します。

### 開発と配布

ノードの **Debug Project Path** に `http://localhost:8080/index.json` を指定すると、F5/F6 で開発サーバーから読み込めます。空欄の場合はプロジェクト設定を使用します。この値はシーンに保存されますが、すべてのエクスポート版で無視されます。

公式 Windows エクスポートテンプレートを使用し、空の出力ディレクトリにゲーム全体をエクスポートしてください。プロジェクト設定で指定した実行用プロジェクトは、実行ファイルと同じ場所の `moyu-project/` に自動コピーされます。コピー元には配布用ファイルのみを置き、エクスポートメッセージでコピーエラーがないことを確認してください。セーブデータは `user://moyu/` に保存されます。

---

[MPL-2.0](LICENSE.txt)
