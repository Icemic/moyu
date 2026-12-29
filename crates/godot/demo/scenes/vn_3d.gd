extends Node3D

## Puts the engine's picture inside a 3D scene: the frame texture becomes the albedo of a
## quad, and Godot's own cube in front of it occludes the picture. Input is mapped through
## the quad's on-screen rectangle, so clicking the picture advances the dialogue.
##
## The engine node finds its project on its own; see `vn_2d.gd`. Run with `-- --selfcheck`
## to have the scene exercise display, input, pause and resume on its own.

## Half the quad's size, matching the mesh above.
const QUAD_HALF := Vector2(2.0, 1.125)

@onready var engine: MoyuEngine = $MoyuEngine
@onready var screen: MeshInstance3D = $Screen
@onready var cube: MeshInstance3D = $Cube
@onready var camera: Camera3D = $Camera

func _ready() -> void:
	engine.project_path = demo_project_path()
	engine.output_ready.connect(_on_output_ready)
	engine.output_released.connect(_on_output_released)
	engine.quit_requested.connect(_on_quit_requested)
	get_viewport().size_changed.connect(_update_stage_rect)
	_update_stage_rect()

	if OS.get_cmdline_user_args().has("--selfcheck"):
		_run_selfcheck()


## The project to run: `--project <path>` on the command line, otherwise the engine
## node's default location. This is how the demo runs another project without editing
## the scene.
func demo_project_path() -> String:
	var args := OS.get_cmdline_user_args()
	var index := args.find("--project")
	if index >= 0 and index + 1 < args.size():
		return args[index + 1]
	return ""


func _process(delta: float) -> void:
	# Godot keeps drawing its own content while the engine renders; the spinning cube is
	# what shows that.
	cube.rotate_y(delta * 0.8)


func _on_output_ready() -> void:
	# A 3D material samples the sRGB registration of the same image; the linear one is
	# what the 2D canvas needs.
	var material := screen.material_override as StandardMaterial3D
	material.albedo_texture = engine.get_texture_srgb()
	print("[demo] the engine's picture is on the quad, %d frames" % engine.frame_count())


func _update_stage_rect() -> void:
	# Input is mapped through the rectangle the quad covers on screen.
	var top_left := camera.unproject_position(screen.global_transform * Vector3(-QUAD_HALF.x, QUAD_HALF.y, 0))
	var bottom_right := camera.unproject_position(screen.global_transform * Vector3(QUAD_HALF.x, -QUAD_HALF.y, 0))
	engine.stage_rect = Rect2(top_left, bottom_right - top_left)


func _on_output_released() -> void:
	# The material has to let go of the texture before the engine frees it.
	var material := screen.material_override as StandardMaterial3D
	material.albedo_texture = null


func _on_quit_requested() -> void:
	print("[demo] the project asked to quit")
	get_tree().quit()


func _unhandled_input(event: InputEvent) -> void:
	if event is InputEventKey and event.pressed and not event.echo:
		match event.keycode:
			KEY_P:
				engine.paused = not engine.paused
				print("[demo] paused=%s frames=%d" % [engine.paused, engine.frame_count()])
			KEY_ESCAPE:
				get_tree().quit()
			_:
				pass


func _run_selfcheck() -> void:
	print("[selfcheck] waiting for the engine to render")
	while engine.frame_count() == 0:
		await get_tree().process_frame

	await _shot("selfcheck-3d-1-start")
	print("[selfcheck] running: frames=%d" % engine.frame_count())

	_click(engine.stage_rect.get_center())
	await _wait(1.0)
	await _shot("selfcheck-3d-2-after-click")
	print("[selfcheck] after click: frames=%d" % engine.frame_count())

	engine.paused = true
	var before := engine.frame_count()
	await _wait(1.0)
	var during := engine.frame_count()
	print("[selfcheck] pause result: frames %d -> %d" % [before, during])
	engine.paused = false
	await _wait(1.0)
	print("[selfcheck] resume result: frames %d -> %d" % [during, engine.frame_count()])

	await _shot("selfcheck-3d-3-resumed")
	print("[selfcheck] done")
	get_tree().quit()


func _wait(seconds: float) -> void:
	await get_tree().create_timer(seconds).timeout


func _click(position: Vector2) -> void:
	# parse_input_event feeds the event in as if the window had produced it, so it travels
	# the same path as a real click: Godot's input, then the engine node, then the engine.
	var down := InputEventMouseButton.new()
	down.button_index = MOUSE_BUTTON_LEFT
	down.pressed = true
	down.position = position
	Input.parse_input_event(down)

	var up := InputEventMouseButton.new()
	up.button_index = MOUSE_BUTTON_LEFT
	up.pressed = false
	up.position = position
	Input.parse_input_event(up)
	print("[demo] click sent at %s" % position)


func _shot(name: String) -> void:
	await RenderingServer.frame_post_draw
	var image := get_viewport().get_texture().get_image()
	image.save_png("res://%s.png" % name)
	# A single-colour window means nothing of the engine's picture reached the screen,
	# which is exactly the failure this check exists for.
	var colours := {}
	for y in range(0, image.get_height(), 16):
		for x in range(0, image.get_width(), 16):
			colours[image.get_pixel(x, y)] = true
	if colours.size() < 2:
		push_error("[selfcheck] %s is a single colour: the engine's picture is not displayed" % name)
	else:
		print("[selfcheck] %s has %d sampled colours" % [name, colours.size()])
