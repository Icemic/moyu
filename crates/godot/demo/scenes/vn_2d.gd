extends Control

## Shows the engine's picture in 2D: the frame texture goes onto a TextureRect that
## covers the window, and the engine node receives the project's input back.
##
## The engine node finds its project on its own (`res://moyu-project` in the editor, a
## folder next to the executable in an exported build); set `project_path` to run a
## project from somewhere else.
##
## Run with `-- --selfcheck` to have the scene exercise display, input, pause, resume,
## engine data and quit on its own.

@onready var engine: MoyuEngine = $MoyuEngine
@onready var screen: TextureRect = $Screen

func _ready() -> void:
	engine.project_path = demo_project_path()
	engine.output_ready.connect(_on_output_ready)
	engine.output_released.connect(_on_output_released)
	engine.quit_requested.connect(_on_quit_requested)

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


func _on_output_ready() -> void:
	# Godot's bindings reference the engine's texture from here on, so it can be shown.
	screen.texture = engine.get_texture()
	print("[demo] engine output ready, %d frames" % engine.frame_count())


func _on_output_released() -> void:
	screen.texture = null


func _on_quit_requested() -> void:
	print("[demo] the project asked to quit")
	get_tree().quit()


func _unhandled_input(event: InputEvent) -> void:
	if event is InputEventKey and event.pressed and not event.echo:
		match event.keycode:
			KEY_P:
				_set_paused(not engine.paused)
			KEY_ESCAPE:
				get_tree().quit()
			_:
				pass


func _set_paused(paused: bool) -> void:
	engine.paused = paused
	# A paused engine stops rendering, so the frame count is what tells whether it did.
	print("[demo] paused=%s frames=%d" % [paused, engine.frame_count()])


func _run_selfcheck() -> void:
	print("[selfcheck] waiting for the engine to render")
	while engine.frame_count() == 0:
		await get_tree().process_frame

	await _shot("selfcheck-2d-1-start")
	print("[selfcheck] running: frames=%d" % engine.frame_count())

	# One engine per process: a second node reports the reason instead of starting another.
	# Handling `start_failed` is what takes that report here instead of the node's own
	# fallback, which is the alert plus quitting the game.
	var second := MoyuEngine.new()
	var failure := {"reason": ""}
	second.start_failed.connect(func(reason: String) -> void: failure["reason"] = reason)
	add_child(second)
	await get_tree().process_frame
	await get_tree().process_frame
	if second.is_running():
		push_error("[selfcheck] a second engine node started")
	elif failure["reason"].is_empty():
		push_error("[selfcheck] the second node did not report why it could not start")
	else:
		print("[selfcheck] second node refused to start: %s" % failure["reason"])
	second.queue_free()

	# Input: a click through Godot's own input path, aimed at the middle of the screen.
	_click(size / 2)
	await _wait(1.0)
	await _shot("selfcheck-2d-2-after-click")
	print("[selfcheck] after click: frames=%d" % engine.frame_count())

	# Pause: the frame count must stop advancing while Godot keeps drawing.
	_set_paused(true)
	var before := engine.frame_count()
	await _wait(1.0)
	var during := engine.frame_count()
	print("[selfcheck] pause result: frames %d -> %d" % [before, during])
	_set_paused(false)
	await _wait(1.0)
	print("[selfcheck] resume result: frames %d -> %d" % [during, engine.frame_count()])

	await _shot("selfcheck-2d-3-resumed")

	# Cursor: the project asks for the pointer over its clickable area, and the host has to
	# keep that choice even though Godot sets the cursor shape itself while the pointer is
	# over its own controls. The positions are the bundled project's layout, so this only
	# runs for it; another project has its own layout to check by hand.
	if demo_project_path().is_empty():
		_move_mouse(Vector2(1090, 135))
		await _wait(0.5)
		var cursor_shape: int = DisplayServer.cursor_get_shape()
		if cursor_shape == DisplayServer.CURSOR_POINTING_HAND:
			print("[selfcheck] cursor over the clickable area is the pointer")
		else:
			push_error("[selfcheck] cursor over the clickable area is shape %d, expected the pointer" % cursor_shape)

		# Moving within the area must not flip the cursor back: that is the case where
		# Godot's own input handling resets it, once per event.
		for _i in range(6):
			_move_mouse(Vector2(1050 + _i * 8, 130))
			await get_tree().process_frame
		cursor_shape = DisplayServer.cursor_get_shape()
		if cursor_shape == DisplayServer.CURSOR_POINTING_HAND:
			print("[selfcheck] cursor stays the pointer while moving inside the clickable area")
		else:
			push_error("[selfcheck] cursor became shape %d while moving inside the clickable area" % cursor_shape)

		_move_mouse(Vector2(200, 300))
		await _wait(0.5)
		cursor_shape = DisplayServer.cursor_get_shape()
		if cursor_shape == DisplayServer.CURSOR_ARROW:
			print("[selfcheck] cursor off the clickable area is the arrow again")
		else:
			push_error("[selfcheck] cursor off the clickable area is shape %d, expected the arrow" % cursor_shape)

	# Resize: the engine follows the window, so the picture keeps its sharpness instead of
	# being scaled up from the old size.
	var window_before := Vector2i(DisplayServer.window_get_size())
	DisplayServer.window_set_size(Vector2i(900, 520))
	await _wait(1.5)
	await _shot("selfcheck-2d-4-resized")
	print("[selfcheck] window resized %s -> %s" % [window_before, DisplayServer.window_get_size()])

	# Engine data: the demo project wrote a permanent variable at startup, so the engine
	# saved its global data. It must land in Godot's user data directory, not in the
	# engine's own per-user directory.
	await _wait(1.0)
	var data_dir := OS.get_user_data_dir().path_join("moyu")
	if DirAccess.dir_exists_absolute(data_dir):
		print("[selfcheck] engine data directory is user://moyu")
	else:
		push_error("[selfcheck] engine data directory %s does not exist" % data_dir)

	# Window close: the node holds the decision so the project can answer first. The scene
	# tree would otherwise end the game the moment the close button is pressed, and the
	# project would never see the request; with the decision here, the close arrives as a
	# `beforeunload` event and the project answers by asking through the `system` plugin.
	if get_tree().is_auto_accept_quit():
		push_error("[selfcheck] the engine node does not hold the window close decision")
	else:
		print("[selfcheck] the engine node holds the window close decision")

	get_tree().root.propagate_notification(NOTIFICATION_WM_CLOSE_REQUEST)
	await _wait(0.5)
	if engine.is_running():
		print("[selfcheck] a close request reached the project and the game stayed open")
	else:
		push_error("[selfcheck] the engine stopped on a window close request")

	# Quit: the bundled project's script asks the scene to quit after its last line, which
	# only that project does.
	if demo_project_path().is_empty():
		print("[selfcheck] clicking through the remaining lines")
		for _i in range(5):
			_click(size / 2)
			await _wait(0.4)

		for _i in range(60):
			await get_tree().process_frame

		push_error("[selfcheck] the project never asked to quit")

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


func _move_mouse(position: Vector2) -> void:
	var motion := InputEventMouseMotion.new()
	motion.position = position
	Input.parse_input_event(motion)
	print("[demo] mouse moved to %s" % position)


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
