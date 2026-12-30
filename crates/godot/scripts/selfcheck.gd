extends SceneTree

# Exercise the bundled project through the same scenes as an interactive run.
var engine: MoyuEngine
var scene: String
var second_failure := ""
var finished := false

func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	scene = OS.get_cmdline_user_args()[0]
	var demo = load("res://scenes/%s.tscn" % scene).instantiate()
	root.add_child(demo)
	engine = demo.engine
	engine.start_failed.connect(_fail)
	await engine.output_ready
	await create_timer(0.5).timeout
	if not engine.is_running() or not engine.get_texture():
		return _fail("no output texture")

	if scene == "vn_2d":
		var second := MoyuEngine.new()
		# Keep the handler connected while the node checks whether the scene handled the error.
		second.start_failed.connect(func(reason: String): second_failure = reason)
		root.add_child(second)
		await process_frame
		await process_frame
		if second.is_running() or second_failure != "this process already runs a moyu engine":
			return _fail("unexpected second engine result: " + second_failure)
		second.queue_free()

		for point in [Vector2(1090, 135), Vector2(1060, 130), Vector2(200, 300)]:
			var motion := InputEventMouseMotion.new()
			motion.position = point
			Input.parse_input_event(motion)
			await process_frame
			await RenderingServer.frame_post_draw
			var expected := DisplayServer.CURSOR_POINTING_HAND if point.x > 980 else DisplayServer.CURSOR_ARROW
			if DisplayServer.cursor_get_shape() != expected:
				return _fail("wrong cursor at %s" % point)

	# Only compare the dialogue area: the cube in front of the 3D screen keeps rotating.
	var before := await _dialogue("start")
	_click()
	await create_timer(0.5).timeout
	var after := await _dialogue("after-click")
	if before.get_data() == after.get_data():
		return _fail("click did not change the dialogue")

	# A static scene may skip every frame. Resize while paused to queue a visible change.
	engine.paused = true
	var frames := engine.frame_count()
	var original := engine.get_texture().get_size()
	root.size = Vector2i(900, 520)
	await create_timer(0.25).timeout
	if engine.frame_count() != frames or engine.get_texture().get_size() != original:
		return _fail("output changed while paused")

	engine.paused = false
	await create_timer(0.5).timeout
	if engine.frame_count() <= frames:
		return _fail("pending resize did not redraw after resume")
	var size := engine.get_texture().get_size()
	if size == original or size != _picture().size.round():
		return _fail("unexpected output size after resize: %s" % size)
	if not DirAccess.dir_exists_absolute(OS.get_user_data_dir().path_join("moyu")):
		return _fail("missing user://moyu directory")
	if is_auto_accept_quit():
		return _fail("engine did not take over close requests")
	root.propagate_notification(Node.NOTIFICATION_WM_CLOSE_REQUEST)
	await create_timer(0.25).timeout

	# The fifth click asks the demo scene to quit. Let it shut down normally.
	for i in range(3):
		_click()
		await create_timer(0.25).timeout
	engine.quit_requested.connect(func(): finished = true)
	engine.output_released.connect(func():
		if finished:
			print("[selfcheck] complete"))
	_click()
	await create_timer(1.0).timeout
	_fail("the project did not quit after the last line")


func _picture() -> Rect2:
	return root.get_visible_rect() if scene == "vn_2d" else engine.stage_rect


func _dialogue(label: String) -> Image:
	await RenderingServer.frame_post_draw
	var image := root.get_texture().get_image()
	image.save_png("res://.godot/%s-%s.png" % [scene, label])
	var rect := _picture()
	return image.get_region(Rect2i(rect.position + rect.size * Vector2(0.08, 0.69), rect.size * Vector2(0.84, 0.12)))


func _click() -> void:
	for pressed in [true, false]:
		var button := InputEventMouseButton.new()
		button.button_index = MOUSE_BUTTON_LEFT
		button.pressed = pressed
		button.position = _picture().get_center()
		Input.parse_input_event(button)


func _fail(reason: String) -> void:
	push_error("[selfcheck] " + reason)
	quit(1)
