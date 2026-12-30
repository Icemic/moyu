extends Node3D

## Map the engine's texture onto a quad behind a spinning cube.

const QUAD_HALF := Vector2(2.0, 1.125)

@onready var engine: MoyuEngine = $MoyuEngine
@onready var screen: MeshInstance3D = $Screen
@onready var cube: MeshInstance3D = $Cube
@onready var camera: Camera3D = $Camera

func _ready() -> void:
	# The launcher can override the project configured in the scene.
	var args := OS.get_cmdline_user_args()
	var index := args.find("--project")
	if index >= 0 and index + 1 < args.size():
		engine.project_path = args[index + 1]

	engine.output_ready.connect(_on_output_ready)
	engine.output_released.connect(_on_output_released)
	engine.quit_requested.connect(get_tree().quit)
	get_viewport().size_changed.connect(_update_stage_rect)
	_update_stage_rect()


func _process(delta: float) -> void:
	cube.rotate_y(delta * 0.8)


func _on_output_ready() -> void:
	var material := screen.material_override as StandardMaterial3D
	material.albedo_texture = engine.get_texture_srgb()


func _update_stage_rect() -> void:
	# Input is mapped through the rectangle the quad covers on screen.
	var top_left := camera.unproject_position(screen.global_transform * Vector3(-QUAD_HALF.x, QUAD_HALF.y, 0))
	var bottom_right := camera.unproject_position(screen.global_transform * Vector3(QUAD_HALF.x, -QUAD_HALF.y, 0))
	engine.stage_rect = Rect2(top_left, bottom_right - top_left)


func _on_output_released() -> void:
	var material := screen.material_override as StandardMaterial3D
	material.albedo_texture = null


func _unhandled_input(event: InputEvent) -> void:
	if event is InputEventKey and event.pressed and not event.echo:
		match event.keycode:
			KEY_P:
				engine.paused = not engine.paused
			KEY_ESCAPE:
				get_tree().quit()
