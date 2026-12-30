extends Control

## Show the engine's texture in a full-window TextureRect.

@onready var engine: MoyuEngine = $MoyuEngine
@onready var screen: TextureRect = $Screen

func _ready() -> void:
	# The launcher can override the project configured in the scene.
	var args := OS.get_cmdline_user_args()
	var index := args.find("--project")
	if index >= 0 and index + 1 < args.size():
		engine.project_path = args[index + 1]

	engine.output_ready.connect(_on_output_ready)
	engine.output_released.connect(_on_output_released)
	engine.quit_requested.connect(get_tree().quit)


func _on_output_ready() -> void:
	screen.texture = engine.get_texture()


func _on_output_released() -> void:
	screen.texture = null


func _unhandled_input(event: InputEvent) -> void:
	if event is InputEventKey and event.pressed and not event.echo:
		match event.keycode:
			KEY_P:
				engine.paused = not engine.paused
			KEY_ESCAPE:
				get_tree().quit()
