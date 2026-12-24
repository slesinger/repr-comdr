extends SceneTree
## Headless integration tests: the GDExtension loads, the Rust core answers
## through it, and the main scene builds without script errors.
## Run: godot --headless --path game -s res://tests/run_tests.gd

## Preloaded, not class_name: works without an editor import (global class cache).
const PartTextures = preload("res://scripts/part_textures.gd")
var failures := 0


func check(cond: bool, what: String) -> void:
	if cond:
		print("  ok   ", what)
	else:
		failures += 1
		printerr("  FAIL ", what)


## Let the power-on reset pass (0.3 s): then the CPU runs.
func out_of_reset(b: RepairBench) -> void:
	for i in 18:
		b.run_frame()


func bench_has_cart(scene: Node) -> bool:
	return scene.bench.has_cart()


func _initialize() -> void:
	print("repr-comdr integration tests")
	check(ClassDB.class_exists("RepairBench"), "RepairBench class registered by the extension")

	var ids: PackedStringArray = RepairBench.case_ids()
	check(ids.has("001_dead_pla"), "built-in case 001_dead_pla present")

	var b := RepairBench.new()
	check(b.load_case("001_dead_pla"), "load case")
	check(not b.load_case("nope"), "unknown case rejected")
	b.load_case("001_dead_pla")
	check(b.screen() == "off", "screen off before power")
	b.set_power(true)
	check(b.power_led(), "power LED on")
	check(b.screen() == "black", "dead PLA gives black screen")
	check(b.probe_logic("U8", 15) == "floating", "/KERNAL floats at the PLA")
	check(absf(b.measure_dc("U6", 6) - 5.04) < 0.01, "CPU VCC 5.04 V (brick under ~0.5 A load)")
	check(is_nan(b.measure_dc("U8", 99)), "unmodelled pin gives NAN")
	check(is_nan(b.measure_ohms("C66", 1)), "no ohms reading while powered")
	check(b.replace("U8") != "", "replace refused while powered")
	b.set_power(false)
	check(b.replace("U8") == "", "replace U8 powered off")
	b.set_power(true)
	check(not b.is_running() and b.probe_logic("U6", 40) == "low", "/RES is low right after power-on")
	out_of_reset(b)
	check(b.is_running() and b.probe_logic("U6", 40) == "high", "/RES is high: the 6510 runs our KERNAL")
	b.boot()
	check(b.screen() == "ready", "READY after replacing PLA: " + b.screen())
	check(b.probe_logic("U4", 22) == "pulsing", "KERNAL /CS pulses while the KERNAL runs")
	check(b.evaluate() == "fixed", "case evaluates as fixed")

	var e: Dictionary = b.effort()
	check(e.spent > 0 and e.spent < e.budget, "effort charged within budget: %d/%d" % [e.spent, e.budget])
	check(b.hand_back() == "fixed" and b.effort().closed, "hand back closes the case")
	check(b.effort().stars >= 1, "fixed case earns stars")
	b.set_power(false)
	var r100: float = b.measure_ohms_between("R100", 1, "R100", 2)
	check(r100 > 100.0 and r100 <= 1801.0, "ohms across R100: %.0f" % r100)
	var dz: PackedFloat64Array = b.measure_diode_between("R100", 1, "R100", 2)
	check(dz.size() == 2 and not is_nan(dz[0]), "diode test between two pins")
	b.set_power(true)
	check(is_nan(b.measure_ohms_between("R100", 1, "R100", 2)), "no two-pin ohms while powered")
	check(b.replace_cost("U8") > b.replace_cost("U10"), "64-pin PLA costs more than DRAM")
	check(b.docs("U9").size() >= 2, "SID has documentation links")
	check(b.board_docs().size() >= 3, "board documentation links")

	b.load_case("001_dead_pla")
	check(b.effort().spent == 0, "fresh case starts at zero effort")
	b.set_power(true)
	b.hand_back()
	check(not b.effort().closed and b.effort().spent > 1, "unfixed hand back costs extra")

	b.load_case("007_shorted_sid_supply_cap")
	check(b.measure_ohms("C66", 1) < 1.0, "shorted C66 reads ~0 ohm to GND")
	check(b.measure_ohms("C58", 1) > 5000.0, "+5V to GND: only the bias resistors in the modulator")
	var d: PackedFloat64Array = b.measure_diode("Q2", 3)
	check(d[0] > 0.5 and d[0] < 0.75 and d[1] > 1.4, "Q2 base-emitter junction in the diode test")
	d = b.measure_diode("U6", 30)
	check(is_inf(d[0]) and d[1] > 0.5 and d[1] < 0.6, "CPU data pin protection diode")
	check(abs(b.measure_ohms("Q3", 1) - 1000.0) < 1.0, "R12 1 k on Q3 emitter to GND")
	b.load_case("008_shorted_cia")
	b.set_power(true)
	check(b.measure_dc("U6", 6) < 2.5, "shorted CIA pulls +5V down")
	check(abs(b.measure_current("PSU", 4) - 1.5) < 0.01, "brick at its 1.5 A limit")
	check(is_nan(b.measure_current("U6", 6)), "no ammeter inside the board")
	check(b.touch("U1") < 30.0, "just switched on: still cold")
	b.wait(60)
	check(b.touch("U1") > 100.0 and b.touch("U2") < 35.0, "a minute later the shorted CIA is the hot one")
	var temps: Dictionary = b.temperatures()
	check(temps["U1"] > 100.0 and temps["U2"] < 35.0, "thermal camera sees the hot CIA")
	b.set_power(false)
	b.wait(120)
	check(b.touch("U1") < 40.0, "it cools down with the power off")
	b.load_case("004_char_rom")
	b.set_power(true)
	b.boot()
	check(b.screen() == "garbage", "dead character ROM garbles the screen: " + b.screen())

	b.load_case("002_blown_fuse")
	b.set_power(true)
	b.boot()
	check(b.screen() == "ready" and b.audio() == "silent", "blown fuse: picture ok, no sound")

	# Sound test of the cartridge (#30): the SID plays through to the socket,
	# but not past a blown fuse.
	for c in ["004_char_rom", "002_blown_fuse"]:
		b.load_case(c)
		b.insert_diag_cart()
		b.set_power(true)
		for i in 268:
			b.run_frame()
		var loud := 0
		for x in b.take_audio():
			if absf(x) > 0.05:
				loud += 1
		check((loud > 1000) == (c == "004_char_rom"), "%s: cartridge sound test, %d loud samples" % [c, loud])

	# SID test cartridge (#32): a test program for the sound chip.
	b.load_case("004_char_rom")
	check(b.insert_cart("sid") == "" and b.cart_kind() == "sid", "SID test cart plugs in")
	b.set_power(true)
	for i in 100:
		b.run_frame()
	var sid_loud := 0
	for x in b.take_audio():
		if absf(x) > 0.05:
			sid_loud += 1
	check(sid_loud > 1000, "SID test cart plays: %d loud samples" % sid_loud)
	b.set_power(false)

	# Diagnostic cartridge: the real CPU runs our ROM and shows results.
	b.load_case("001_dead_pla")
	check(b.insert_diag_cart() == "", "plug diagnostic cartridge")
	b.set_power(true)
	check(b.insert_diag_cart() != "", "cartridge refused while powered")
	out_of_reset(b)
	check(b.screen() == "emulated", "cartridge program drives the TV: " + b.screen())
	for i in 20:
		b.run_frame()
	check(b.probe_logic("U8", 50) == "floating", "dead PLA: /ROMH floats under the running CPU")
	var sz: Vector2i = RepairBench.frame_size()
	check(b.frame_rgba().size() == sz.x * sz.y * 4, "frame is RGBA %dx%d" % [sz.x, sz.y])
	b.set_power(false)
	b.replace("U8")
	b.set_power(true)
	for i in 60:
		b.run_frame()
	check(b.probe_logic("U8", 50) == "pulsing", "good PLA: /ROMH pulses")
	b.set_power(false)
	check(b.remove_cart() == "" and not b.has_cart(), "pull cartridge")
	b.set_power(true)
	b.boot()
	check(b.screen() == "ready", "without cartridge the KERNAL boots to READY")

	# Take parts out, put them back, swap in a good one.
	b.load_case("001_dead_pla")
	check(b.remove("U8") == "" and b.is_removed("U8"), "desolder U8")
	check(b.effort().spent == b.remove_cost("U8"), "desoldering charged")
	check(is_nan(b.measure_dc("U8", 10)), "no reading on a removed part")
	check(b.install("U8", false, true) == "" and b.is_socketed("U8"), "refit U8 into a new socket")
	b.set_power(true)
	check(b.screen() == "black", "the same dead PLA is still dead")
	b.set_power(false)
	check(b.remove_cost("U8") == 1, "socketed chip comes out cheaply")
	b.remove("U8")
	check(b.install("U8", true, false) == "", "fit a known good PLA")
	b.set_power(true)
	b.boot()
	check(b.screen() == "ready", "READY with the good PLA: " + b.screen())

	# Main scene builds and runs a few frames.
	var scene: Node = load("res://scenes/main.tscn").instantiate()
	scene.settings_path = "user://test_settings.cfg"  # not the player's own
	DirAccess.remove_absolute(scene.settings_path)
	scene.save_path = "user://test_progress.cfg"
	DirAccess.remove_absolute(scene.save_path)
	root.add_child(scene)
	await process_frame
	await process_frame
	check(scene.component_nodes.has("U8"), "main scene built the board")
	scene._select("U6")
	check(scene.ui.verified.text.contains("verified"), "selection shows verification state")
	scene.ui.power.button_pressed = true
	scene._measure("dc")
	check(scene.ui.reading.text.contains("V DC"), "UI measurement shows a reading: " + scene.ui.reading.text)
	check(scene.ui.docs_box.get_child_count() >= 2, "part panel lists documentation links")
	check(scene.ui.effort.text.contains("Effort"), "effort shown: " + scene.ui.effort.text)
	scene.ui.power.button_pressed = false
	scene.ui.cart.button_pressed = true
	check(bench_has_cart(scene), "UI plugs the cartridge")
	scene.ui.sid_cart.button_pressed = true
	check(scene.bench.cart_kind() == "sid" and not scene.ui.cart.button_pressed
		and scene.ui.sid_cart.text.ends_with("IN"), "one port: SID cart replaces the diag cart")
	scene.ui.cart.button_pressed = true
	check(scene.bench.cart_kind() == "diag", "diag cart back in")
	scene.ui.power.button_pressed = true
	out_of_reset(scene.bench)
	await process_frame
	scene._process(0.02)
	check(scene.tv_texture != null, "TV shows the emulated picture")
	check(scene.audio_player != null and scene.audio_player.playing, "speaker stream plays")
	scene._push_audio()

	# Blown F1 (#25): boots to READY, but the missing sound must stand out.
	scene.ui.power.button_pressed = false
	scene._load_case("002_blown_fuse")
	scene.ui.power.button_pressed = true
	check(scene.ui.sym_audio.text.begins_with("SILENT"), "002: silence highlighted: " + scene.ui.sym_audio.text)
	check(scene.ui.sym_audio.get_theme_color("font_color") == Color(1.0, 0.35, 0.3), "002: silence shown in red")
	scene.ui.power.button_pressed = false

	# The scene is centred in the part of the window the left panel leaves free (#23).
	# The right tools panel is taken off the free area too (#26).
	var free_x: float = scene.ui.panel.size.x
	var view_w: float = scene.get_viewport().get_visible_rect().size.x - scene.ui.tools_panel.size.x
	var centre: Vector2 = scene.camera.unproject_position(scene.cam_target)
	check(absf(centre.x - (free_x + view_w) * 0.5) < 2.0,
		"camera target centred right of the panel: x=%.1f free=%.1f w=%.1f" % [centre.x, free_x, view_w])

	# Camera input: the left panel swallows the wheel, the 3D view zooms.
	var wheel := func(pos: Vector2) -> void:
		var ev := InputEventMouseButton.new()
		ev.button_index = MOUSE_BUTTON_WHEEL_UP
		ev.pressed = true
		ev.position = pos
		scene._unhandled_input(ev)
	var d0: float = scene.cam_dist
	wheel.call(Vector2(20, 20))
	check(scene.cam_dist == d0, "wheel over the left panel does not zoom the scene")
	wheel.call(Vector2(1000, 20))
	check(scene.cam_dist < d0, "wheel over the 3D view zooms")
	var t0: Vector3 = scene.cam_target
	var drag := InputEventMouseMotion.new()
	drag.button_mask = MOUSE_BUTTON_MASK_MIDDLE
	drag.relative = Vector2(-50, 0)
	drag.position = Vector2(1000, 20)
	scene._unhandled_input(drag)
	check(scene.cam_target.distance_to(t0) > 0.005, "middle drag pans the camera")
	# Grab semantics (issue #18): dragging toward the player pulls the scene
	# toward the player, so the camera target moves away from the camera.
	var cam_fwd: Vector3 = -scene.camera.global_basis.z
	cam_fwd.y = 0
	var t1: Vector3 = scene.cam_target
	drag.relative = Vector2(0, 50)
	scene._unhandled_input(drag)
	check((scene.cam_target - t1).dot(cam_fwd) > 0.0, "dragging down pulls the scene toward the player")
	var home := InputEventKey.new()
	home.keycode = KEY_HOME
	home.pressed = true
	scene._unhandled_input(home)
	check(scene.cam_target == scene.CAM_TARGET_HOME, "Home resets the view")

	# Left button (#94): a drag moves the scene, a click still picks, on release.
	var left := func(pos: Vector2, down: bool) -> void:
		var ev := InputEventMouseButton.new()
		ev.button_index = MOUSE_BUTTON_LEFT
		ev.pressed = down
		ev.position = pos
		scene._unhandled_input(ev)
	var move := func(pos: Vector2, mask: int) -> void:
		var ev := InputEventMouseMotion.new()
		ev.button_mask = mask
		ev.position = pos
		scene._unhandled_input(ev)
	await physics_frame
	await physics_frame
	# The test window is tiny, so its panels cover it: hide them for the mouse.
	for k in ["panel", "tools_panel"]:
		scene.ui[k].visible = false
	scene._update_camera()
	scene._select("")
	var at: Vector2 = scene.camera.unproject_position(scene.component_nodes["U6"].global_position)
	left.call(at, true)
	check(scene.selected == "", "pressing the left button picks nothing yet")
	left.call(at, false)
	check(scene.selected == "U6", "left click selects the part: " + scene.selected)
	scene._select("")
	var held: Vector3 = scene._bench_point(at)
	left.call(at, true)
	move.call(at + Vector2(2, 0), MOUSE_BUTTON_MASK_LEFT)
	check(scene.cam_target == scene.CAM_TARGET_HOME, "a shaky click does not move the scene")
	move.call(at + Vector2(10, 4), MOUSE_BUTTON_MASK_LEFT)
	check(scene.camera.unproject_position(held).distance_to(at + Vector2(10, 4)) < 0.5,
		"left drag keeps the grabbed point under the mouse")
	left.call(at + Vector2(10, 4), false)
	check(scene.selected == "", "a drag selects nothing")
	left.call(at, true)
	var t2: Vector3 = scene.cam_target
	move.call(at + Vector2(20, 0), 0)
	check(scene.cam_target == t2 and not scene._left_down, "a release lost over a panel ends the drag")
	# Right button (#99): a click opens the round menu, a drag still orbits.
	var right := func(pos: Vector2, down: bool) -> void:
		var ev := InputEventMouseButton.new()
		ev.button_index = MOUSE_BUTTON_RIGHT
		ev.pressed = down
		ev.position = pos
		scene._unhandled_input(ev)
	scene._unhandled_input(home)
	at = scene.camera.unproject_position(scene.component_nodes["U6"].global_position)
	var menu: Control = scene.ui.menu
	right.call(at, true)
	var spin := InputEventMouseMotion.new()
	spin.button_mask = MOUSE_BUTTON_MASK_RIGHT
	spin.position = at + Vector2(12, 0)
	spin.relative = Vector2(12, 0)
	var yaw: float = scene.cam_yaw
	scene._unhandled_input(spin)
	right.call(at + Vector2(12, 0), false)
	check(scene.cam_yaw != yaw and not menu.visible, "a right drag orbits and opens no menu")
	scene.cam_yaw = yaw
	scene._update_camera()
	right.call(at, true)
	right.call(at, false)
	var labels := func() -> Array: return menu.items.map(func(it: Dictionary) -> String: return it.label)
	check(menu.visible and scene.selected == "U6" and "Desolder" in labels.call() and "Replace" in labels.call(),
		"right click on a part: %s" % [labels.call()])
	for i in menu.items.size():
		check(menu.item_at(menu.item_pos(i)) == i, "segment %d is where it is drawn" % i)
	check(menu.item_at(menu.center) == -1, "the middle closes the menu")
	# The menu covers the window, so that it catches every click.
	check(menu.size == scene.get_viewport().get_visible_rect().size, "the menu catches every click")
	var press := InputEventMouseButton.new()
	press.button_index = MOUSE_BUTTON_LEFT
	press.pressed = true
	press.position = menu.item_pos(labels.call().find("Desolder"))
	menu._gui_input(press)
	check(scene.bench.is_removed("U6") and not menu.visible, "Desolder with a click in the menu")
	check(scene.ui.menu_result.visible, "the result shows where the menu was")
	scene._part_menu(at, "U6")
	menu.choose(labels.call().find("Put it back"))
	check(not scene.bench.is_removed("U6"), "Put it back from the menu")
	scene._select_pin(1)
	scene._pin_menu(at, "U6", 1)
	check("Resolder" in labels.call() and "DC V" in labels.call(), "pin menu: %s" % [labels.call()])
	menu.choose(labels.call().find("Whole U6"))
	check(menu.visible and "Desolder" in labels.call(), "from the pin to the whole part")
	scene._board_menu(at)
	menu.choose(labels.call().find("Power on"))
	check(scene.bench.is_powered(), "power from the board menu")
	scene._part_menu(at, "U6")
	menu.choose(labels.call().find("Desolder"))
	check(menu.visible and not scene.bench.is_removed("U6"), "no soldering on a live board")
	menu.close()
	scene.ui.power.button_pressed = false
	for k in ["panel", "tools_panel"]:
		scene.ui[k].visible = true
	scene._unhandled_input(home)

	# Part in hand: remove, inspect, rotate, put back.
	scene.ui.power.button_pressed = false
	scene._select("U7")
	scene._on_remove()
	check(scene.bench.is_removed("U7"), "UI desolders the VIC-II")
	# It lies on the table (#88); a click there takes it in hand.
	check(scene.table_parts.has("U7") and not scene.ui.hand_panel.visible, "VIC-II lies on the table")
	scene._select("U10")
	scene._on_remove()
	scene._select("C66")
	scene._on_remove()
	check(scene.table_parts.size() == 3, "three parts out at once")
	var spots: Array = scene.table_parts.values().map(func(t: Dictionary) -> Rect2: return t.spot)
	check(not spots[0].intersects(spots[1]) and not spots[0].intersects(spots[2])
		and not spots[1].intersects(spots[2]), "they do not lie on each other")
	check(spots.all(func(s: Rect2) -> bool: return s.end.y < -0.07), "they lie behind the board: %s" % [spots])
	check(scene.table_parts["U7"].node.rotation.y != scene.table_parts["U10"].node.rotation.y, "each at its own angle")
	await physics_frame
	await physics_frame
	var lies: Vector3 = scene.table_parts["U7"].node.global_position
	var from_above: Dictionary = scene._hit_ray(lies + Vector3(0, 0.2, 0), lies - Vector3(0, 0.1, 0))
	check(from_above.get("d", "") == "U7" and from_above.get("table", false), "a click finds the VIC-II on the table")
	scene._pick_hit(from_above)
	check(scene.selected == "U7" and scene.ui.hand_panel.visible and scene.hand_root.get_child_count() > 10,
		"VIC-II in hand with its legs")
	check(not scene.table_parts["U7"].node.visible, "in hand, not on the table")
	scene._show_in_hand("")
	check(scene.table_parts["U7"].node.visible and scene.selected == "U7", "put down again, still selected")
	for d2 in ["U10", "C66"]:
		scene._select(d2)
		scene._on_install(false)
	check(scene.table_parts.keys() == ["U7"], "refitted parts leave the table")
	scene._select("U7")
	scene._show_in_hand("U7")
	check(not scene.component_nodes["U7"].visible and scene.footprint_nodes["U7"].pads.visible,
		"empty holes on the board")
	var turn := InputEventMouseMotion.new()
	turn.button_mask = MOUSE_BUTTON_MASK_LEFT
	turn.relative = Vector2(40, 10)
	var before: Basis = scene.hand_root.basis
	scene._on_hand_input(turn)
	check(not scene.hand_root.basis.is_equal_approx(before), "mouse drag turns the part")
	scene._on_install(false, true)
	check(not scene.bench.is_removed("U7") and not scene.ui.hand_panel.visible, "VIC-II back in")
	check(scene.footprint_nodes["U7"].socket.visible, "socket shows on the board")
	scene._part_menu(Vector2(500, 400), "U7")
	check(scene.ui.menu.items[0].label == "Pull out", "next time it is pulled: " + scene.ui.menu.items[0].label)
	scene.ui.menu.close()

	# Double click on a part glides the camera over it, looking straight down (#38).
	scene.focus_on("U8")
	await create_timer(scene.FOCUS_TIME + 0.2).timeout
	var u8: Vector3 = scene.component_nodes["U8"].global_position
	check(scene.cam_target.distance_to(u8) < 0.001, "camera centred on U8")
	check(is_equal_approx(scene.cam_pitch, scene.CAM_PITCH_TOP), "camera looks down on U8")
	check(scene.cam_dist < 0.4, "camera came close: %.2f m" % scene.cam_dist)

	# Black probe clipped to a pin: Ω reads between the two pins.
	scene.ui.power.button_pressed = false
	scene._select("R100")
	scene._set_black_here()
	check(scene.ui.black.text.contains("R100"), "black probe on a pin: " + scene.ui.black.text)
	scene._measure("ohm")
	check(scene.ui.reading.text.contains(" to R100 pin"), "two-point Ω reading: " + scene.ui.reading.text)
	scene._set_black_gnd()
	check(scene.ui.black.text.ends_with("GND"), "black probe back on GND")

	# New Repair: random job of the chosen difficulty, case hidden until fixed.
	check(RepairBench.difficulty_names().size() == 5, "five named difficulties")
	scene.ui.difficulty.select(0)
	scene._on_new_repair()
	var job: Dictionary = scene.bench.case_info()
	check(job.get("difficulty", 0) == 1, "random job is level 1: %s" % job)
	check(scene.job_hidden and scene.ui.title.text.begins_with("Repair job #"),
		"random job title hidden: " + scene.ui.title.text)
	check(scene.ui.case_select.selected == -1, "case dropdown hides the random job")
	check(scene.ui.customer.text.length() > 5, "customer story shown")
	for f in ["002_blown_fuse:F1", "004_char_rom:U5", "020_space_bar:KB1", "022_worn_switch:SW1",
			"023_dead_brick:PSU", "024_tired_keys:KB1"]:
		if job.get("id", "") == f.get_slice(":", 0):
			scene._select(f.get_slice(":", 1))
			scene._on_replace()
	if job.get("id", "") == "063_tape_wont_turn":
		scene.bench.clean_contacts("CN3")
	_give_back(scene)
	check(not scene.job_hidden and scene.ui.title.text == job.get("title", ""),
		"fixed random job reveals the case: " + scene.ui.title.text)
	check(scene.ui.log.text.contains(job.get("id", "?")), "log names the case: " + scene.ui.log.text)

	# Contact cleaner (#146): from the can on the table, on a connector or a socket.
	scene._load_case("063_tape_wont_turn")
	var before_spray: int = scene.bench.effort().spent
	scene._use_instrument("contact")
	check(scene.clean_tool == "contact" and scene.clean_node != null, "a click on the can takes it")
	scene._on_clean_contacts("U6")
	check(scene.ui.log.text.contains("soldered") and scene.bench.effort().spent == before_spray, "no contacts on a soldered chip")
	var edge: Node3D = scene.component_nodes["CN3"].get_parent()
	scene.camera.global_position = edge.global_position + Vector3(0, 0.15, 0.02)
	scene.camera.look_at(edge.global_position)
	await physics_frame
	await physics_frame
	scene._clean_press(scene.camera.unproject_position(edge.global_position))
	scene._stop_wiping()
	check(scene.bench.effort().spent == before_spray + 2, "2 points: " + scene.ui.log.text)
	check(scene.bench.evaluate() == "fixed", "the cassette port has contact again")
	scene._put_tools_away()
	check(scene.clean_tool == "", "Escape puts the can back")
	scene._load_case("061_sid_in_a_socket")
	check(scene.bench.is_socketed("U9") and scene.footprint_nodes["U9"].socket.visible, "this SID came in a socket")
	scene._on_clean_contacts("U9")
	check(scene.bench.evaluate() == "fixed", "the socket is clean")
	scene._update_camera()

	# The serial and cassette ports have their own symptoms.
	scene._load_case("047_wobbly_socket")
	scene.ui.power.button_pressed = true
	scene.bench.wait(2.5)
	scene._refresh()
	check(scene.ui.sym_disk.text == "DEVICE NOT PRESENT", "disk symptom: " + scene.ui.sym_disk.text)
	check(scene.ui.sym_tape.text == "ok", "tape symptom: " + scene.ui.sym_tape.text)
	scene.ui.power.button_pressed = false
	scene._select("CN4")
	scene.ui.pin_select.select(scene.ui.pin_select.get_item_index(5))
	scene._on_reflow()
	check(scene.bench.evaluate() == "fixed", "the socket's pin is resoldered: " + scene.ui.log.text)
	scene._load_case("049_runaway_tape")
	scene.ui.power.button_pressed = true
	scene.bench.wait(2.5)
	scene._refresh()
	check(scene.ui.sym_tape.text == "NEVER STOPS", "tape symptom: " + scene.ui.sym_tape.text)
	check(scene.ui.sym_disk.text == "ok", "disk symptom: " + scene.ui.sym_disk.text)
	scene.ui.power.button_pressed = false

	# Harder levels (#21): worn markings hide the part number and its docs.
	scene._load_case("009_nephew_repair")
	check(scene.component_data["U5"].unreadable and scene.c_part("U5") == "", "U5 marking unreadable")
	check(scene.c_part("U7") != "", "other parts still readable")
	scene._select("U5")
	check(scene.ui.selected.text.contains("unreadable") and scene.bench.docs("U5").is_empty()
		and not scene.bench.docs("U7").is_empty(),
		"no part number, no datasheet: " + scene.ui.selected.text)

	# Signal-level fault (#21): a cracked joint is resoldered, not replaced.
	scene._load_case("011_cold_joint")
	scene._select("U11")
	for i in scene.ui.pin_select.item_count:
		if scene.ui.pin_select.get_item_id(i) == 17:
			scene.ui.pin_select.select(i)
	scene._on_reflow()
	check(scene.ui.log.text.contains("resoldered"), "resolder: " + scene.ui.log.text)
	_give_back(scene)
	check(scene.ui.log.text.contains("Case closed"),
		"cold joint fixed by resoldering: " + scene.ui.log.text)

	# Broken trace (#21): a new chip does not help, a wire bridge does.
	scene._load_case("013_broken_trace")
	scene._select("U5")
	for i in scene.ui.pin_select.item_count:
		if scene.ui.pin_select.get_item_id(i) == 24:
			scene.ui.pin_select.select(i)
	scene._on_bridge()
	check(scene.ui.log.text.contains("Wire bridge"), "bridge: " + scene.ui.log.text)
	_give_back(scene)
	check(scene.ui.log.text.contains("Case closed"), "broken trace fixed by a wire: " + scene.ui.log.text)

	# Hover highlight (#42): soft glow and a name tag, selection stays amber.
	scene._select("U7")
	scene._hover("U9", Vector2(300, 300))
	var u9: StandardMaterial3D = scene.component_nodes["U9"].material_override
	check(u9.emission_enabled and scene.ui.hover_label.visible and scene.ui.hover_label.text.begins_with("U9"),
		"hovered part glows and names itself: " + scene.ui.hover_label.text)
	scene._hover("U7")
	check(not u9.emission_enabled, "glow follows the mouse")
	check(scene.component_nodes["U7"].material_override.emission == Color(0.9, 0.6, 0.1), "selected stays amber")
	scene._hover("")
	check(not scene.ui.hover_label.visible, "no tag off the board")

	# Thermal camera (#22): false colours, warm-up over time, colours restored.
	scene._load_case("008_shorted_cia")
	var base: Color = scene.component_nodes["U1"].material_override.albedo_color
	scene.ui.power.button_pressed = true
	scene.ui.thermal.button_pressed = true
	var cold: Color = scene.component_nodes["U1"].material_override.albedo_color
	scene._on_wait()
	scene._on_wait()
	var hot: Color = scene.component_nodes["U1"].material_override.albedo_color
	check(hot != cold and hot.r > 0.9, "shorted CIA glows on the camera after a minute: %s" % hot)
	check(scene.heat_color(25.0).b > scene.heat_color(25.0).r, "ambient is blue")
	scene.ui.thermal.button_pressed = false
	check(scene.component_nodes["U1"].material_override.albedo_color == base, "colours restored")
	scene.ui.power.button_pressed = false

	# Nose (#29): the shorted reservoir cap smells of electrolyte.
	scene._load_case("007_shorted_sid_supply_cap")
	scene._select("C66")
	scene._measure("nose")
	check(scene.ui.reading.text.contains("electrolyte"), "nose: " + scene.ui.reading.text)
	scene._select("U7")
	scene._measure("nose")
	check(scene.ui.reading.text.contains("nothing"), "nose far away: " + scene.ui.reading.text)
	# The whole board (#82): a cloud near C66, not on it, gone after 10 s.
	var sniffed: int = scene.bench.effort().spent
	scene.ui.tool_buttons["Nose"].pressed.emit()
	var smells: RefCounted = scene.smell_map
	var c66: Vector2 = scene._board_mm(scene.component_nodes["C66"].get_parent().position)
	check(smells.kinds == ["electrolyte"] and smells.strength(c66) > 0.4, "a cloud over C66: %.2f" % smells.strength(c66))
	check(smells.strength(Vector2(20, 20)) < 0.05 or c66.distance_to(Vector2(20, 20)) < 80.0, "none far away")
	check(scene.bench.effort().spent == sniffed + 1 and scene.ui.smells.visible, "1 point, with a legend")
	scene._process(5.0)
	check(scene.smell_map != null, "still in the air after 5 s")
	scene._process(5.1)
	check(scene.smell_map == null and not scene.ui.smells.visible, "gone after 10 s")

	# Screen panel (#27): the TV picture straight on.
	scene._load_case("004_char_rom")
	scene.ui.screen_toggle.button_pressed = true
	scene.ui.power.button_pressed = true
	out_of_reset(scene.bench)
	for i in 3:
		await process_frame
		scene._process(0.02)
	check(scene.ui.screen_panel.visible and scene.ui.screen_pic.texture == scene.tv_texture
		and scene.tv_texture != null, "screen panel shows the emulated picture")
	scene._show_screen_panel(false)
	check(not scene.ui.screen_panel.visible and not scene.ui.screen_toggle.button_pressed, "panel hides")
	scene.ui.power.button_pressed = false

	# Magnifier (#39): a loupe at the mouse, visible damage on the part.
	scene._load_case("011_cold_joint")
	scene._select("U11")
	scene.ui.magnifier.button_pressed = true
	check(scene.ui.reading.text.contains("pin 17") and scene.ui.reading.text.contains("crack"),
		"loupe finds the cracked joint: " + scene.ui.reading.text)
	scene._move_loupe(Vector2(40, 40))
	check(scene.ui.loupe.visible and scene.loupe_cam.fov > 0.0,
		"loupe follows the mouse")
	scene._magnify("U10")
	check(scene.ui.reading.text.contains("nothing unusual"), "good part looks fine")
	scene.ui.magnifier.button_pressed = false

	# Test harness (#33): dead keys show; the diag cart pins down the port bit.
	scene._load_case("012_dead_keys")
	scene.ui.power.button_pressed = true
	scene.bench.boot()
	scene._refresh()
	check(scene.ui.sym_kbd.text == "SOME KEYS DEAD", "keyboard symptom: " + scene.ui.sym_kbd.text)
	scene.ui.power.button_pressed = false
	scene.ui.harness.button_pressed = true
	scene.ui.cart.button_pressed = true
	check(scene.bench.has_harness() and scene.ui.harness.text.ends_with("IN"), "harness plugged in")
	scene.ui.power.button_pressed = true
	scene.bench.wait(5)
	var rows: PackedStringArray = scene.bench.screen_text()
	check(rows.size() > 19 and rows[19].contains("BAD") and rows[19].contains("3"),
		"diag cart: keyboard port bad bit 3: %s" % [rows[19] if rows.size() > 19 else rows])
	scene.ui.power.button_pressed = false

	# Typing (roadmap 3): F10 turns the PC keyboard into the C64 one.
	scene._load_case("004_char_rom")
	scene.ui.power.button_pressed = true
	scene.bench.boot()
	var f10 := InputEventKey.new()
	f10.keycode = KEY_F10
	f10.pressed = true
	scene._input(f10)
	check(scene.ui.type_toggle.button_pressed, "F10 starts typing mode")
	for down in [true, false]:
		var hk := InputEventKey.new()
		hk.physical_keycode = KEY_H
		hk.pressed = down
		scene._input(hk)
		scene.bench.wait(0.2)
	var typed: PackedStringArray = scene.bench.screen_text()
	check(typed.size() > 6 and typed[6].begins_with("H"), "typed H on the TV: %s" % [typed])
	scene._input(f10)
	check(not scene.ui.type_toggle.button_pressed, "F10 stops typing mode")
	scene.ui.power.button_pressed = false

	# Oscilloscope (roadmap 4): a clock on the healthy board is a square wave.
	scene._load_case("004_char_rom")
	scene.ui.power.button_pressed = true
	scene._select("U6")
	var spent := func() -> int: return scene.bench.effort().spent
	var e0: int = spent.call()
	scene._on_scope()
	check(scene.ui.scope_panel.visible and scene.scope_ch[0].part == "" and spent.call() == e0,
		"the scope opens for free and waits for a pin")
	var phi := -1
	for p in scene.component_data["U6"].pins:
		if p.name.contains("PHI0") or p.name.contains("Φ0"):
			phi = p.number
	scene.ui.timebase.select(5)
	# Clicks on pins (#95), as the ray from above hits them.
	var click_pin := func(d: String, pin: int) -> void:
		var at_pin: Vector3 = scene.board_root.global_transform * scene._pin_spot(d, pin, Vector3.INF)
		var hit: Dictionary = scene._hit_ray(at_pin + Vector3(0, 0.2, 0), at_pin - Vector3(0, 0.01, 0))
		scene._pick_hit(hit)
		scene._scope_click(hit)
	# Every leg of every chip and contact of every connector on the KiCad
	# replica is a pin of the simulation, with something for the scope.
	var blank := PackedStringArray()
	var pins := 0
	for part: String in scene.component_data:
		if not (part.begins_with("U") or part.begins_with("CN") or part.begins_with("RP")):
			continue
		for pad in scene.board_model.footprints.get(part, {}).get("pads", []):
			if pad.n in ["", "pe"]:  # shield lugs
				continue
			pins += 1
			var n: int = scene.BoardModel.pin_for(scene.component_data[part], pad.n)
			if n < 0 or scene.bench.scope(part, n, 1e-3, 100).size() != 100:
				blank.append("%s/%s" % [part, pad.n])
	check(pins > 500 and blank.is_empty(), "the scope works on all %d pins %s" % [pins, ", ".join(blank)])
	var aec: PackedVector2Array = scene.bench.scope("U7", 16, 2e-6, 100)
	check(aec == scene.bench.scope_triggered("U7", 16, "U8", 38, 2e-6, 100), "two probes on one net show the same moment")
	await physics_frame
	await physics_frame
	click_pin.call("U6", phi)
	var ch: Dictionary = scene.scope_ch[0]
	var lo := 99.0
	var hi := -99.0
	for col in ch.trace:
		lo = minf(lo, col.x)
		hi = maxf(hi, col.y)
	check(ch.part == "U6" and ch.pin == phi and ch.trace.size() == scene.SCOPE_W and hi - lo > 1.0,
		"clicking a pin shows its trace: %s, %.2f..%.2f V" % [scene.ui.scope_info[0].text, lo, hi])
	check(spent.call() == e0 + 1, "hooking the probe costs 1 point")
	click_pin.call("U6", phi)
	check(spent.call() == e0 + 1, "the same pin again is free")
	click_pin.call("U7", 1)
	check(scene.scope_ch[0].part == "U7" and spent.call() == e0 + 2, "the open scope follows to the next pin, 1 point")
	scene.ui.scope_probe[1].pressed.emit()
	click_pin.call("U6", phi)
	check(scene.scope_ch[0].part == "U7" and scene.scope_ch[1].part == "U6", "the blue probe hangs beside the yellow one")
	check(scene.scope_ch[0].zero < 4.0 and scene.scope_ch[1].zero > 4.0, "two traces share the screen, one above the other")
	var n0: Node3D = scene.scope_ch[0].node
	var n1: Node3D = scene.scope_ch[1].node
	check(n0 != null and n1 != null and n0.is_visible_in_tree(), "both probes are visible on their pins")
	var tip: Vector3 = n1.get_child(0).global_position
	check(tip.distance_to(scene.board_root.global_transform * scene.scope_ch[1].spot) < 0.004, "the clip sits on the pin")
	scene.ui.scope_panel.visible = false
	check(not n0.is_visible_in_tree(), "closing the scope puts the probes away")
	scene._on_scope()
	check(spent.call() == e0 + 3, "opening it again with the same pins is free")
	scene.ui.power.button_pressed = false
	scene._select("U7")
	scene._on_remove()
	check(scene.scope_ch[0].part == "" and scene.scope_ch[1].part == "U6", "a removed part drops its probe")
	scene._on_install(false)
	scene.ui.scope_panel.visible = false
	scene.ui.power.button_pressed = false

	# Call Petr (#80): the next step, paid once, then he follows the repair.
	scene._load_case("002_blown_fuse")
	check(not scene.ui.petr_says.visible, "Petr is silent until called")
	scene.ui.petr.pressed.emit()
	check(scene.ui.petr_says.visible and scene.ui.petr_says.text.contains("U9 pin 28"), scene.ui.petr_says.text)
	check(spent.call() == 68, "his advice costs four chip swaps: %d" % spent.call())
	scene.bench.measure_dc("U9", 28)
	scene.bench.measure_ac("F1", 2)
	scene.ui.petr.pressed.emit()
	check(scene.ui.petr_says.text.contains("replace F1"), "he skips what the player has done")
	var paid: int = spent.call()
	scene.ui.petr.pressed.emit()
	check(spent.call() == paid and scene.ui.petr_says.text.contains("As I said"), "repeating is free")
	scene._select("F1")
	scene._on_replace()
	scene.ui.petr.pressed.emit()
	check(scene.ui.petr_says.text.contains("it is fixed"), "he sees that it is fixed")

	# A chip on a visit in another C64 (#87).
	scene._load_case("009_nephew_repair")
	scene._select("U5")
	scene._part_menu(Vector2(500, 400), "U5")
	check(scene.ui.menu.items.any(func(it: Dictionary) -> bool: return it.label == "Try in another C64"),
		"the menu offers another C64 for a chip")
	scene.ui.menu.close()
	var try_cost: int = scene.bench.try_chip_cost("U5")
	scene._on_try_chip("U5")
	check(scene.ui.log.text.contains("garbage") and scene.ui.log.text.contains("chip is bad"), scene.ui.log.text)
	check(spent.call() == try_cost and not scene.bench.is_removed("U5"), "%d points, and it is back in the board" % try_cost)
	scene._select("U9")
	scene._on_try_chip("U9")
	check(scene.ui.log.text.contains("chip is good"), "the SID is fine, only its supply is missing: " + scene.ui.log.text)

	# Tools panel (#26): every instrument listed, the missing ones greyed out.
	for t in ["Touch", "Thermal camera", "Nose", "Magnifier", "Test harness"]:
		check(scene.ui.tool_buttons.has(t) and not scene.ui.tool_buttons[t].disabled, "tool usable: " + t)
	check(scene.ui.cart.get_parent().get_parent().get_parent().get_parent().get_parent() == scene.ui.tools_panel,
		"diagnostic cartridge sits in the tools panel")
	check(scene._over_panel(scene.ui.tools_panel.get_global_rect().get_center()), "tools panel swallows clicks")

	# Part photos (#20): every photo in the shipped index exists and is licensed.
	var shipped := PartTextures.new(PartTextures.INDEX, "")
	for pe in shipped.entries:
		check(shipped.load_texture(pe) != null, "photo loads: " + pe.file)
		check(pe.license != "" and pe.source != "", "photo has source and licence: " + pe.id)
	# The pipeline with a made-up photo in user://.
	var img := Image.create(64, 20, false, Image.FORMAT_RGB8)
	img.fill(Color(0.2, 0.2, 0.2))
	img.save_png("user://test_vic.png")
	var cfg := ConfigFile.new()
	cfg.set_value("vic", "file", "test_vic.png")
	cfg.set_value("vic", "match", ["8565"])
	cfg.set_value("vic", "source", "test")
	cfg.set_value("vic", "license", "MIT")
	cfg.set_value("rotation", "U7", 270.0)
	cfg.save("user://test_parts.cfg")
	var pt := PartTextures.new("user://test_parts.cfg", "")
	var u7: Dictionary = scene.component_data["U7"]
	check(pt.texture_for(u7) != null, "photo found for U7 by part number")
	check(pt.texture_for({"designator": "U7", "part": "", "unreadable": true}) == null,
		"no photo for an unreadable marking")
	check(pt.rotation_for("U7", u7.size_mm) == 270.0 and pt.rotation_for("U6", Vector2(10, 50)) == 90.0
		and pt.rotation_for("U6", Vector2(50, 10)) == 0.0, "photo rotation: override, then footprint")
	scene.part_textures = pt
	scene._build_board()
	check(scene.photo_nodes.has("U7") and not scene.photo_nodes.has("U6"), "board shows the photo on U7 only")
	var q: MeshInstance3D = scene.photo_nodes["U7"]
	var pm: PlaneMesh = q.mesh
	check(pm.size.x > pm.size.y, "photo quad keeps the long side along the photo")
	scene._on_thermal(true)
	check(not q.visible, "thermal camera hides the photo")
	scene._on_thermal(false)
	check(q.visible, "photo back after the thermal camera")
	scene._show_in_hand("U7")
	await process_frame
	var photo_in_hand := false
	for n in scene.hand_root.get_children():
		for m in n.get_children():
			photo_in_hand = photo_in_hand or m.has_meta("photo")
	check(photo_in_hand, "part in hand shows the photo")

	# Without the board model (no replica data) the board photo is used.
	var real_model = scene.board_model
	scene.board_model = scene.BoardModel.new("res://no_such_board.json")
	# Whole-board photo: the PCB and every other part's top come from it.
	var bimg := Image.create(371, 126, false, Image.FORMAT_RGB8)
	bimg.fill(Color(0.1, 0.4, 0.2))
	bimg.save_png("user://test_board.png")
	cfg.set_value("board", "file", "test_board.png")
	cfg.set_value("board", "source", "test")
	cfg.set_value("board", "license", "MIT")
	cfg.save("user://test_parts.cfg")
	pt = PartTextures.new("user://test_parts.cfg", "")
	check(pt.board_texture() != null, "board photo loads")
	scene.part_textures = pt
	scene._build_board()
	check(scene.photo_nodes.has("U6") and scene.photo_nodes.has("R100"), "parts take their tops from the board photo")
	check(not scene.photo_nodes.has("PSU"), "off-board PSU gets no board photo")
	var um: StandardMaterial3D = scene.photo_nodes["U6"].material_override
	var u6: Dictionary = scene.component_data["U6"]
	check(is_equal_approx(um.uv1_offset.x, u6.pos_mm.x / scene.bench.board_size_mm().x), "U6 shows its own rectangle of the board photo")
	scene._show_in_hand("U6")
	await process_frame
	var board_in_hand := false
	for n in scene.hand_root.get_children():
		for m in n.get_children():
			board_in_hand = board_in_hand or m.has_meta("photo")
	check(board_in_hand, "part in hand shows its board photo top")
	scene._show_in_hand("")
	scene.ui.power.button_pressed = false
	check(scene.bench.remove("U6") == "", "U6 desoldered")
	scene._show_place("U6")
	var fp: MeshInstance3D = scene.footprint_nodes["U6"].pads
	check(fp.visible and fp.get_child_count() == 1, "empty U6 place shows pads and holes")
	scene.bench.install("U6", false, false)
	scene._show_place("U6")
	check(not fp.visible, "pads hidden again once U6 is back")
	scene.board_model = real_model
	scene.part_textures = PartTextures.new("res://no_such_parts.cfg", "")
	scene._build_board()

	# Glass fuse (#91): the broken wire shows, and a new fuse blows again
	# while C63 behind it is shorted.
	var seen := func() -> Array:
		return scene.component_nodes["F1"].get_children().filter(
			func(n: Node) -> bool: return n.is_in_group("whole")).map(func(n: Node3D) -> bool: return n.visible)
	scene._load_case("001_dead_pla")
	check(seen.call() == [true], "good fuse: whole wire")
	scene._load_case("019_fuse_blows_again")
	check(seen.call() == [false], "blown fuse: broken wire")
	scene._select("F1")
	scene._on_remove()
	check(scene.table_parts["F1"].body.get_children().any(
		func(n: Node) -> bool: return n.is_in_group("blown") and n.visible), "blown fuse on the table")
	scene._on_install(true)
	check(seen.call() == [true], "new fuse in")
	scene.ui.power.button_pressed = true
	check(seen.call() == [false], "it blows at power-on")
	scene.ui.power.button_pressed = false
	scene._load_case("001_dead_pla")

	# Connectors and the RF modulator (#89): bodies on the board, contacts to
	# measure on, and no desoldering.
	for cn in ["CN1", "CN2", "CN3", "CN4", "CN5", "CN6", "CN7", "CN8", "CN9", "CN10", "M1"]:
		check(scene.component_nodes.has(cn) and scene.component_data[cn].connector
			and scene.component_nodes[cn].get_child_count() + (2 if cn in ["CN2", "CN3"] else 0) >= 2,
			"%s modelled" % cn)
	var user_port: Dictionary = scene.component_data["CN2"]
	var pa2: int = scene.BoardModel.pin_for(user_port, "M")
	check(scene._pin_label("CN2", pa2) == "M" and scene._pin_name("CN2", pa2) == "PA2", "user port contact M = PA2")
	check(scene._pin_name("CN2", scene.BoardModel.pin_for(user_port, "4")) == "CNT1", "user port contact 4 = CNT1")
	check(scene.BoardModel.pin_for(scene.component_data["SW1"], "6") == -1
		and scene.board_model.pad_signal("SW1", "1") == "9V_AC1", "a pad outside the model keeps its name")
	scene._select("CN2")
	scene._part_menu(Vector2(500, 400), "CN2")
	check(not scene.ui.menu.items.any(func(it: Dictionary) -> bool: return it.label in ["Desolder", "Replace"]),
		"a connector stays on the board")
	scene.ui.menu.close()
	check(scene.bench.remove("CN2") != "" and scene.bench.replace("CN2") != "", "bench refuses to take CN2 out")
	scene._select("CN3")
	scene._select_pin(scene.BoardModel.pin_for(scene.component_data["CN3"], "B"))
	scene._measure("dc")
	check(scene.ui.reading.text.begins_with("CN3 pin B:"), "cassette port reading: " + scene.ui.reading.text)
	scene._select("U6")

	# Board model from the KiCad replica: outline, pads, legs, pin picking.
	var bm = scene.board_model
	check(bm.loaded() and bm.footprints.has("U7") and bm.footprints["U7"].pads.size() == 40,
		"board model has the VIC-II footprint with 40 pads")
	check(scene.bench.board_size_mm().is_equal_approx(bm.size_mm), "simulation board size = replica outline")
	check(scene.BoardModel.pin_for(scene.component_data["Q5"], "B") == 3, "transistor pad B -> pin 3 (base)")
	check(scene.footprint_nodes["U9"].leads.get_child_count() == 2, "U9 has legs and solder joints")
	var cu: Node3D = scene.board_root.get_node_or_null("Copper")
	check(cu != null and (cu.get_node("Top") as MeshInstance3D).mesh.get_surface_count() == 1
		and (cu.get_node("Bottom") as MeshInstance3D).mesh.get_surface_count() == 1,
		"copper of both layers from the replica")
	var vias := 0
	for n in cu.get_children():
		if n is MultiMeshInstance3D:
			vias = maxi(vias, n.multimesh.instance_count)
	check(vias == 2 * 642, "642 vias, ring on both faces: %d" % vias)
	var pin_body: StaticBody3D = null
	for n in scene.board_root.get_children():
		if n is StaticBody3D and n.get_meta("designator", "") == "U9" and n.get_meta("pad", "") == "28":
			pin_body = n
	check(pin_body != null and pin_body.get_meta("pin") == 28, "U9 pad 28 is pickable as pin 28")
	await physics_frame
	var above: Vector3 = pin_body.global_position + Vector3(0, 0.05, 0)
	scene._pick_hit(scene._hit_ray(above, above - Vector3(0, 0.1, 0)))
	check(scene.selected == "U9" and scene.ui.pin_select.get_selected_id() == 28,
		"click on the leg selects U9 pin 28: %s %d" % [scene.selected, scene.ui.pin_select.get_selected_id()])
	scene.ui.flip.button_pressed = true
	check(scene.board_root.global_basis.y.y < -0.99 and scene.component_nodes["U9"].global_position.y
		> scene.BOARD_TOP, "turned over: solder side up, parts above the mat")
	scene.ui.flip.button_pressed = false
	check(scene.board_root.transform == Transform3D.IDENTITY, "board back component side up")
	scene.ui.power.button_pressed = false
	scene.bench.remove("U9")
	scene._show_place("U9")
	check(not scene.footprint_nodes["U9"].leads.visible, "pulled U9 takes its legs, holes stay")
	scene.bench.install("U9", false, false)
	scene._show_place("U9")

	# Electrolytics are drawn cans (no photo needed): radial stands, axial lies.
	check(scene.component_nodes["C43"].mesh is CylinderMesh and scene.photo_nodes.has("C43"),
		"C43 is a can with a vent-cross top")
	var c63: MeshInstance3D = scene.component_nodes["C63"]
	check(c63.mesh is CylinderMesh and not scene.photo_nodes.has("C63")
		and absf(c63.rotation_degrees.x) == 90.0, "axial C63 lies along its footprint")
	scene._on_thermal(true)
	check((scene.component_nodes["C43"].material_override as StandardMaterial3D).albedo_texture == null,
		"thermal camera paints the can in false colour")
	scene._on_thermal(false)
	check((scene.component_nodes["C43"].material_override as StandardMaterial3D).albedo_texture != null,
		"sleeve back after the thermal camera")
	scene._show_in_hand("C66")
	await process_frame
	var can_in_hand := false
	for n in scene.hand_root.get_children():
		can_in_hand = can_in_hand or (n is MeshInstance3D and n.mesh is CylinderMesh)
	check(can_in_hand, "C66 in hand is a can")
	scene._show_in_hand("")

	# Dirt and visible damage (#81 phase 3).
	scene._load_case("007_shorted_sid_supply_cap")
	await process_frame
	check(scene.board_root.get_node_or_null("Dirt") != null, "board has its layer of dust and grime")
	# Every job comes in with its own amount of dirt (#145).
	var mm: Vector2 = scene.bench.board_size_mm()
	var rolls := range(200).map(func(i: int) -> Dictionary: return scene.BoardWear.roll(i, mm))
	var dusts := rolls.map(func(r: Dictionary) -> float: return r.dust)
	check(dusts.min() < 0.12 and dusts.max() > 0.95, "from nearly clean to filthy: %.2f to %.2f" % [dusts.min(), dusts.max()])
	check(rolls.any(func(r: Dictionary) -> bool: return r.spills.is_empty())
		and rolls.any(func(r: Dictionary) -> bool: return r.spills.size() > 5), "spills on some boards")
	check(rolls.all(func(r: Dictionary) -> bool: return r.spills.all(func(q: Dictionary) -> bool:
		return Rect2(Vector2.ZERO, mm).has_point(q.at))), "all spills on the board")
	check(scene.BoardWear.roll(5, mm) == rolls[5], "the same seed gives the same dirt")
	var first_dirt: int = scene.dirt_seed
	scene._load_case("007_shorted_sid_supply_cap")
	check(scene.dirt_seed != first_dirt, "the same job again: other dirt")
	check(scene.stains.has("C66") and scene.stains["C66"].get_meta("kind") == "residue",
		"shorted C66 shows dried electrolyte")
	check(not scene.stains.has("U9"), "nothing on a healthy part")
	scene._load_case("001_dead_pla")
	check(scene.stains.is_empty(), "a new job starts without the old stains")

	# Cleaning (#97).
	var cl: RefCounted = scene.cleaning
	var spot := Vector2(200, 60)
	cl.stroke("air", 0, spot, spot + Vector2(10, 0))
	check(cl.left_at(0, spot).r < 0.6 and cl.left_at(0, spot).g == 1.0, "air blows dust off, grime stays")
	check(not cl.stroke("brush", 0, spot, spot) and cl.left_at(0, spot).g == 1.0, "a dry brush does nothing")
	cl.stroke("alcohol", 0, spot, spot)
	check(cl.stroke("brush", 0, spot, spot) and cl.left_at(0, spot).g < 1.0, "the brush works on wet board")
	for i in 20:
		cl.stroke("brush", 0, spot, spot)
	check(cl.left_at(0, spot).g > 0.1, "the brush leaves a film")
	for i in 20:
		cl.stroke("swab", 0, spot, spot)
	check(cl.left_at(0, spot).g < 0.02, "the swab takes it off")
	check(cl.left_at(1, spot) == Color.WHITE, "the other side is as dirty as before")
	cl.dry(29.0)
	check(cl.is_wet(0, spot), "wet after 29 s")
	cl.dry(1.5)
	check(not cl.is_wet(0, spot) and cl.wet_left == 0.0, "dry after 30 s")
	# With the mouse: the tool wipes instead of panning, for 1 point.
	for k in ["panel", "tools_panel"]:
		scene.ui[k].visible = false
	scene._unhandled_input(home)
	await physics_frame
	await physics_frame
	var clean_from: int = spent.call()
	var cam_at: Vector3 = scene.cam_target
	scene.ui.tool_buttons["Isopropyl alcohol"].button_pressed = true
	at = scene.camera.unproject_position(Vector3(0, scene.BOARD_TOP + 0.0016, 0))
	left.call(at, true)
	move.call(at + Vector2(3, 0), MOUSE_BUTTON_MASK_LEFT)
	left.call(at + Vector2(3, 0), false)
	check(scene.cleaning.is_wet(0, Vector2(195, 68)), "the spray wets the board under the mouse")
	check(scene.cam_target == cam_at and spent.call() == clean_from + 1, "no panning, 1 point per tool picked up")
	scene.ui.tool_buttons["Isopropyl alcohol"].button_pressed = false
	check(scene.clean_tool == "", "the tool is put down")
	for k in ["panel", "tools_panel"]:
		scene.ui[k].visible = true

	# Instruments on the table (#79): a click opens the meter, its leads go to pins.
	scene._load_case("004_char_rom")
	scene.ui.power.button_pressed = false
	for k in ["panel", "tools_panel"]:
		scene.ui[k].visible = false
	scene._unhandled_input(home)
	await physics_frame
	await physics_frame
	for t in scene.instruments:
		var over_it: Vector3 = scene.instruments[t].global_position + Vector3(0, 0.3, 0)
		check(scene._hit_ray(over_it, over_it - Vector3(0, 0.4, 0)).get("instrument", "") == t,
			"on the table: " + t)
	scene._use_instrument("brush")
	check(scene.clean_tool == "brush" and not scene.instruments.brush.visible, "the brush is in hand, not on the table")
	scene._use_instrument("magnifier")
	scene._put_tools_away()
	check(scene.clean_tool == "" and scene.instruments.brush.visible and scene.instruments.magnifier.visible, "and back")
	var met: int = spent.call()
	scene._click(scene.camera.unproject_position(scene.instruments.meter.global_position + Vector3(0, 0.02, 0)), false)
	check(scene.ui.meter_panel.visible and spent.call() == met, "a click on the meter opens its view for free")
	var face: Control = scene.ui.meter_face
	var tap := func(at_face: Vector2) -> void:
		var ev := InputEventMouseButton.new()
		ev.button_index = MOUSE_BUTTON_LEFT
		ev.pressed = true
		ev.position = at_face
		face._gui_input(ev)
	var dial := func(mode: String) -> void:
		for m in face.MODES:
			if m[0] == mode:
				tap.call(face.DIAL + Vector2.UP.rotated(deg_to_rad(m[2])) * 60.0)
	var tap_pin := func(d: String, pin: int) -> void:
		var at_pin: Vector3 = scene.board_root.global_transform * scene._pin_spot(d, pin, Vector3.INF)
		var hit: Dictionary = scene._hit_ray(at_pin + Vector3(0, 0.2, 0), at_pin - Vector3(0, 0.01, 0))
		scene._pick_hit(hit)
		scene._pin_clicked(hit)
	dial.call("ohm")
	check(scene.meter_mode == "ohm" and face.reading == "OL" and spent.call() == met, "leads in the air read OL, free")
	tap.call(face.JACK.red)
	check(scene.lead_held == "red" and scene._carried != null, "a click on the red lead takes it")
	tap_pin.call("U6", 1)
	check(scene.leads.red.part == "U6" and scene.leads.red.node != null and scene._carried == null, "the red probe is on U6")
	check(spent.call() == met + 1 and face.reading != "", "1 point for the reading: %s %s" % [face.reading, face.unit])
	tap_pin.call("U6", 1)
	scene._meter_tick()
	check(spent.call() == met + 1, "the same pin again and the live display are free")
	tap.call(face.JACK.black)
	tap_pin.call("U7", 1)
	check(scene.leads.black.part == "U7" and scene.leads.red.part == "U6" and spent.call() == met + 2,
		"the black probe on U7, 1 point: " + scene.ui.reading.text)
	tap.call(face.JACK.black)
	check(scene.leads.black.part == "" and scene.lead_held == "", "the black lead goes back to GND")
	# The black probe on the chassis (#132): bare metal is GND and costs nothing.
	check(scene.leads.black.node != null, "left alone, the black probe hangs on the cartridge port's shield")
	met = spent.call()
	tap.call(face.JACK.black)
	var shield: Node3D = scene.component_nodes["CN6"].get_parent()
	var can: Vector3 = shield.global_position + Vector3(0.01, 0.2, 0)
	var steel: Dictionary = scene._ground_under(Vector2.ZERO, scene._hit_ray(can, can - Vector3(0, 0.25, 0)))
	check(not steel.is_empty(), "the shield of the cartridge port is grounded metal")
	scene._clip_ground(steel.name, steel.spot)
	check(scene.leads.black.part == "" and scene.leads.black.node != null and scene._carried == null
		and scene.ui.black.text.contains("shield"), "the black probe is on the shield: " + scene.ui.black.text)
	check(spent.call() == met, "GND here or there is the same reading, free")
	check(scene._ground_under(Vector2.ZERO, {"d": "U7", "pad": ""}).is_empty(), "a chip's plastic is no ground")
	check(scene.board_model.ground_spots.size() > 8, "screw holes and vias of the ground plane: %d" % scene.board_model.ground_spots.size())
	tap.call(face.JACK.black)
	check(scene.leads.black.ground.is_empty() and scene.lead_held == "", "the lead again: back to its usual place")
	met = spent.call()
	scene.ui.power.button_pressed = true
	met = spent.call()
	scene._meter_tick()
	check(face.reading == "----" and spent.call() == met, "no ohms with the power on, and nothing charged")
	dial.call("dc")
	tap.call(face.JACK.red)
	var vcc := -1
	for p in scene.component_data["U7"].pins:
		if p.name.contains("VCC") or p.name.contains("VDD"):
			vcc = p.number
	tap_pin.call("U7", vcc)
	check(absf(face.reading.to_float() - 5.0) < 0.3, "+5 V on the display: %s %s" % [face.reading, face.unit])
	met = spent.call()
	scene.ui.power.button_pressed = false
	scene._meter_tick()
	check(face.reading == "0.00" and spent.call() == met, "the display is live: %s after power off" % face.reading)
	scene._on_scope()
	check(not scene.ui.scope_panel.get_rect().intersects(scene.ui.meter_panel.get_rect()), "the scope opens beside the meter")
	scene.ui.scope_panel.visible = false
	# The logic probe takes over the clicks; on a pin its light shows the level.
	scene.ui.power.button_pressed = true
	met = spent.call()
	scene._use_instrument("logic")
	check(scene.lead_held == "logic" and not scene.instruments.logic.visible, "the logic probe is in hand")
	tap_pin.call("U7", vcc)
	check(scene.leads.logic.level == "high" and spent.call() == met + 1, "it lights HIGH on +5 V, 1 point")
	check(scene.leads.red.pin == vcc, "the meter's probe stays")
	scene._put_tools_away()
	check(scene.instruments.logic.visible and not scene.ui.meter_panel.visible and scene.leads.red.node == null,
		"Escape puts the probe back and closes the meter")
	scene.ui.power.button_pressed = false
	scene._select("U7")
	scene._on_remove()
	check(scene.leads.red.part == "", "a removed part drops the meter's probe")
	for k in ["panel", "tools_panel"]:
		scene.ui[k].visible = true

	# Settings (#104): the player's own ROM images.
	var C64Keys: GDScript = load("res://scripts/c64_keys.gd")
	var key_for := func(unicode: String, code: int, shift := false) -> Array:
		var ev := InputEventKey.new()
		ev.physical_keycode = code
		ev.unicode = unicode.unicode_at(0) if unicode != "" else 0
		ev.shift_pressed = shift
		return C64Keys.positions(ev)
	check(key_for.call("\"", KEY_APOSTROPHE, true) == [[7, 3], [1, 7]], "a quote is SHIFT+2 on the C64")
	check(key_for.call("+", KEY_1) == [[5, 0]] and key_for.call("1", KEY_1, true) == [[7, 0]], "characters go by the PC layout")
	check(key_for.call("ě", KEY_2) == [[7, 3]], "a letter the C64 lacks goes by the key's place")
	check(key_for.call("a", KEY_A) == [[1, 2]] and key_for.call("A", KEY_A, true) == [[1, 2], [1, 7]], "letters, and SHIFT with them")
	check(key_for.call("", KEY_UP) == [[0, 7], [1, 7]], "cursor up")
	check(key_for.call("", KEY_F3) == [[0, 5]] and key_for.call("", KEY_F2) == [[0, 4], [1, 7]]
		and key_for.call("", KEY_F8) == [[0, 3], [1, 7]], "F1-F8 are the C64's, the even ones with SHIFT (#114)")
	check(key_for.call("", KEY_F9) == [] and key_for.call("", KEY_F10) == [], "F9 and F10 are the game's")
	var save := func(name: String, bytes: PackedByteArray) -> String:
		var f := FileAccess.open("user://" + name, FileAccess.WRITE)
		f.store_buffer(bytes)
		return "user://" + name
	# A stand-in: BASIC jumps to the KERNAL, which paints the border and
	# waits. No Commodore code here.
	var fake_basic := PackedByteArray()
	fake_basic.resize(0x2000)
	fake_basic[1] = 0xE1
	var fake_kernal := PackedByteArray()
	fake_kernal.resize(0x2000)
	for i in 8:  # LDA #2, STA $D020, JMP $E005
		fake_kernal[i] = [0xA9, 0x02, 0x8D, 0x20, 0xD0, 0x4C, 0x05, 0xE0][i]
	fake_kernal[0x1FFD] = 0xE0
	var st: Node = scene.ui.settings
	st.set_path("basic", save.call("test_basic.bin", fake_basic))
	check(st.result_text().contains("KERNAL") and not scene.bench.has_basic(), "BASIC alone: " + st.result_text())
	st.set_path("kernal", save.call("test_kernal.bin", fake_kernal))
	check(scene.bench.has_basic(), "both images: " + st.result_text())
	scene._load_case("004_char_rom")
	scene.ui.power.button_pressed = true
	scene.bench.boot()
	var px: PackedByteArray = scene.bench.frame_rgba()
	check(px[0] > px[1] + 30 and px[0] > px[2] + 30, "the board runs the player's KERNAL: red border")
	st.set_path("chargen", save.call("test_chargen.bin", fake_basic))
	check(st.result_text().contains("4096"), "wrong size is refused: " + st.result_text())
	st.set_path("chargen", "")
	var again: Node = load("res://scripts/rom_settings.gd").new()
	again.load_from(scene.settings_path)
	check(again.data.kernal == fake_kernal, "the choice is remembered")
	again.free()
	scene.ui.power.button_pressed = false
	_cartridge_tests(scene, st, fake_basic)
	_freezer_tests(scene)
	st._picking = "kernal"
	st.web_file("my kernal.bin", fake_kernal.size(), Marshalls.raw_to_base64(fake_kernal))
	check(st.data.kernal == fake_kernal and st.paths.kernal == "user://roms/kernal/my kernal.bin",
		"a file from the browser: " + st.paths.kernal)
	DirAccess.remove_absolute(st.paths.kernal)
	for slot in ["basic", "kernal"]:
		st.set_path(slot, "")
	check(not scene.bench.has_basic(), "cleared: our own KERNAL again")
	for name in ["test_basic.bin", "test_kernal.bin", "test_chargen.bin", "test_settings.cfg"]:
		DirAccess.remove_absolute("user://" + name)

	# The 1541-II (#106): the cable switches it on, the light shows the self test.
	scene._load_case("004_char_rom")
	var drive: Dictionary = scene.bench.drive_state()
	check(not drive.connected and drive.files >= 5, "drive unplugged, %d files on %s" % [drive.files, drive.disk])
	var lamp: StandardMaterial3D = scene.floppy.get_node("Light").material_override
	var green: StandardMaterial3D = scene.floppy.get_node("Power").material_override
	check(not lamp.emission_enabled and not green.emission_enabled, "drive lights off")
	var drive_paid: int = scene.bench.effort().spent
	scene._use_instrument("drive_cable")
	scene._show_drive()
	check(scene.bench.drive_state().connected and lamp.emission_enabled and green.emission_enabled,
		"plugged in: power and self test lights on")
	check(scene.bench.effort().spent == drive_paid + 1, "plugging the drive in costs a point")
	var plug_at: Vector3 = scene.floppy.get_node("Cable").get_child(0).global_position
	check(plug_at.distance_to(scene.component_nodes.CN4.global_position) < 0.03, "the plug sits in CN4")
	for i in 75:
		scene.bench.run_frame()
	scene._show_drive()
	check(not lamp.emission_enabled and green.emission_enabled, "self test over: red light off")
	check(scene.bench.drive_state().status.begins_with("73"), scene.bench.drive_state().status)
	_datasette_tests(scene)
	await _bench_tests(scene)
	await _workshop_tests(scene)
	await _window_tests(scene)
	scene._load_case("001_dead_pla")
	check(not scene.bench.drive_state().connected and not green.emission_enabled, "a new job starts unplugged")
	st.set_path("disk", save.call("test_disk.d64", fake_basic))
	check(scene.bench.drive_state().disk == drive.disk and st.result_text() != "", "not a disk: " + st.result_text())
	st.set_path("disk", "")
	DirAccess.remove_absolute("user://test_disk.d64")

	# Keyboard and case (#10).
	scene._load_case("020_space_bar")
	var all_keys := 0
	var lines := {}
	for id in scene.key_nodes:
		all_keys += scene.key_nodes[id].size()
		lines[id] = true
	check(all_keys == 66 and lines.size() == 65, "66 keys, SHIFT LOCK shares a contact: %d, %d" % [all_keys, lines.size()])
	for kc in 8:
		for kr in 8:
			check(lines.has("%d,%d" % [kc, kr]), "matrix %d,%d has a key" % [kc, kr])
	scene.ui.power.button_pressed = true
	scene.bench.boot()
	check(scene.bench.keyboard() == "dead_keys", "the space bar is dead")
	var key_a: Node3D = scene.key_nodes["1,2"][0]
	var rest_y: float = key_a.position.y
	scene._press_key([1, 2], true)
	check(key_a.position.y < rest_y, "the key goes down")
	for i in 5:
		scene.bench.run_frame()
	scene._press_key([1, 2], false)
	for i in 5:
		scene.bench.run_frame()
	check(key_a.position.y == rest_y, "and up again")
	check("\n".join(scene.bench.screen_text()).contains("\nA"), "A is on the screen")
	check(not scene._case_item().why.is_empty(), "no case with the power on")
	scene.ui.power.button_pressed = false
	scene._on_clean_keys()
	scene.ui.power.button_pressed = true
	scene.bench.boot()
	check(scene.bench.keyboard() == "ok", "clean contacts: every key works")
	scene.ui.power.button_pressed = false
	check(scene.keyboard_cable != null, "the ribbon goes to CN1")
	scene._set_case(true, false)
	check(scene.keyboard_cable == null and scene.case_lower.position == scene.CASE_HOME, "closed around the board")
	var keyboard_y: float = scene.component_nodes.KB1.global_position.y
	check(keyboard_y > 0.06 and keyboard_y < 0.1, "keyboard in the upper shell: %.3f" % keyboard_y)
	scene._on_flip(true)
	check(not scene.board_flipped, "a closed computer's board does not turn over")
	scene.ui.harness.button_pressed = true
	check(not scene.bench.has_harness(), "no harness inside the case")
	scene._set_case(false, false)
	check(scene.keyboard_cable != null and scene.case_lower.position == scene.CASE_OFF, "open again")

	# Escape (#103) puts every tool down, but unplugs nothing.
	var esc := InputEventKey.new()
	esc.keycode = KEY_ESCAPE
	esc.pressed = true
	scene.ui.power.button_pressed = false
	scene.ui.harness.button_pressed = true
	var plugged: bool = scene.ui.harness.button_pressed
	scene.ui.tool_buttons["Compressed air"].button_pressed = true
	scene.ui.magnifier.button_pressed = true
	scene.ui.thermal.button_pressed = true
	scene._on_scope()
	scene.ui.type_toggle.button_pressed = true
	scene._input(esc)
	check(not scene.ui.type_toggle.button_pressed and scene.clean_tool == "air", "Escape first stops typing")
	scene._input(esc)
	check(scene.clean_tool == "" and scene.clean_node == null
		and not scene.ui.tool_buttons["Compressed air"].button_pressed, "Escape puts the cleaning tool down")
	check(not scene.ui.magnifier.button_pressed and not scene.thermal_on
		and not scene.ui.scope_panel.visible, "Escape puts the magnifier, thermal camera and scope away")
	check(plugged and scene.ui.harness.button_pressed, "Escape leaves the harness plugged in")
	check(not scene._put_tools_away(), "nothing left to put away")

	await _workspace_tests(scene)
	await _modulator_tests(scene)
	await _alternative_tests(scene)
	await _progress_tests(scene)

	print("%d failure(s)" % failures)
	quit(1 if failures > 0 else 0)


func _mouse(scene: Node, button: int, pressed: bool, pos: Vector2) -> void:
	var ev := InputEventMouseButton.new()
	ev.button_index = button
	ev.pressed = pressed
	ev.position = pos
	ev.global_position = pos
	scene._unhandled_input(ev)


func _drag(scene: Node, from: Vector2, to: Vector2) -> void:
	_mouse(scene, MOUSE_BUTTON_LEFT, true, from)
	for i in range(1, 11):
		var ev := InputEventMouseMotion.new()
		ev.button_mask = MOUSE_BUTTON_MASK_LEFT
		ev.position = from.lerp(to, i / 10.0)
		scene._unhandled_input(ev)
	_mouse(scene, MOUSE_BUTTON_LEFT, false, to)


## Issues #110 to #113: power at the connector, typing on the selected
## keyboard, the screen panel's menu, moving the things on the table.
func _workspace_tests(scene: Node) -> void:
	var menu: Control = scene.ui.menu
	var find := func(label: String) -> int:
		for i in menu.items.size():
			if menu.items[i].label == label:
				return i
		return -1
	DirAccess.remove_absolute(scene.settings_path)
	scene._load_case("004_char_rom")
	var at := Vector2(600, 400)

	# #110
	scene._show_screen_panel(false)
	scene._part_menu(at, "CN7")
	menu.choose(find.call("Power on"))
	check(scene.bench.is_powered() and scene.ui.power.button_pressed, "power on at CN7")
	check(scene.ui.screen_panel.visible, "power on opens the screen panel (#112)")
	scene._part_menu(at, "CN7")
	menu.choose(find.call("Unplug the supply"))
	check(not scene.bench.is_removed("PSU"), "the live supply stays plugged in")
	menu.choose(find.call("Power off"))
	check(not scene.bench.is_powered() and not scene.ui.screen_panel.visible,
		"power off at CN7 closes the panel that opened by itself (#121)")
	scene._part_menu(at, "CN7")
	menu.choose(find.call("Unplug the supply"))
	check(scene.bench.is_removed("PSU"), "supply unplugged")
	scene._part_menu(at, "CN7")
	menu.choose(find.call("Power on"))
	check(not scene.bench.is_powered(), "no power on at CN7 without the cable: " + menu.items[find.call("Power on")].why)
	menu.close()
	scene.ui.power.button_pressed = true
	check(scene.bench.is_powered() and scene.bench.power_led() and not scene.bench.is_removed("PSU"),
		"the MACHINE panel needs no cable")

	# #121: a panel the player opened stays, also when it was closed meanwhile.
	scene.ui.power.button_pressed = false
	check(not scene.ui.screen_panel.visible, "MACHINE panel: off closes it too")
	scene._show_screen_panel(true)
	scene.ui.power.button_pressed = true
	scene.ui.power.button_pressed = false
	check(scene.ui.screen_panel.visible, "the player's own panel stays")
	scene._show_screen_panel(false)
	scene.ui.power.button_pressed = true
	scene._load_case("004_char_rom")
	check(not scene.ui.screen_panel.visible, "a new job starts without it")

	# #122: the switch itself.
	scene._part_menu(at, "SW1")
	menu.choose(find.call("Power on"))
	check(scene.bench.is_powered(), "power on at SW1")
	scene._part_menu(at, "SW1")
	menu.choose(find.call("Power off"))
	check(not scene.bench.is_powered(), "power off at SW1")

	# #118: the keyboard's cable at CN1.
	scene._part_menu(at, "CN1")
	menu.choose(find.call("Unplug the keyboard"))
	check(scene.bench.is_removed("KB1") and scene.ui.log.text.contains("keyboard"), "keyboard unplugged: " + scene.ui.log.text)
	scene.ui.power.button_pressed = true
	scene._part_menu(at, "CN1")
	menu.choose(find.call("Plug in the keyboard"))
	check(scene.bench.is_removed("KB1"), "not while the machine is on")
	menu.close()
	scene.ui.power.button_pressed = false
	scene._part_menu(at, "CN1")
	menu.choose(find.call("Plug in the keyboard"))
	check(not scene.bench.is_removed("KB1"), "keyboard plugged in")
	scene.ui.power.button_pressed = true

	# #112
	scene._screen_menu(at)
	menu.choose(find.call("Zoom 2x"))
	check(scene.ui.screen_pic.size == Vector2(RepairBench.frame_size()) * 2.0, "picture twice its size")
	scene._screen_menu(at)
	menu.choose(find.call("Zoom 4x"))
	check(scene.ui.screen_pic.size == Vector2(RepairBench.frame_size()) * 4.0, "four times")
	scene._screen_menu(at)
	menu.choose(find.call("Normal size"))
	check(scene.screen_zoom == scene.SCREEN_SCALE, "and back")
	var loud: float = scene.audio_player.volume_db
	scene._screen_menu(at)
	menu.choose(find.call("Volume +"))
	check(scene.audio_player.volume_db > loud and menu.visible, "louder, the menu stays open")
	menu.choose(find.call("Mute"))
	check(scene.audio_player.volume_db < -70.0, "muted")
	scene._screen_menu(at)
	menu.choose(find.call("Volume −"))
	check(is_equal_approx(scene.audio_player.volume_db, loud), "a turn of the knob brings the sound back")
	menu.close()

	# #111
	scene.bench.boot()
	var key := func(code: Key, down: bool) -> void:
		var ev := InputEventKey.new()
		ev.keycode = code
		ev.physical_keycode = code
		ev.unicode = code if code < 128 else 0
		ev.pressed = down
		scene._input(ev)
		for i in 5:
			scene.bench.run_frame()
	scene._select("U6")
	key.call(KEY_Q, true)
	key.call(KEY_Q, false)
	scene._select("KB1")
	check(scene.ui.typing_note.visible and not scene.ui.type_toggle.button_pressed, "keyboard selected: typing without F10")
	key.call(KEY_B, true)
	key.call(KEY_B, false)
	var text: String = "\n".join(scene.bench.screen_text())
	check(text.contains("\nB") and not text.contains("\nQ"), "only what is typed on the selected keyboard arrives")
	key.call(KEY_F3, true)
	check(scene._keys_down.get(KEY_F3, []) == [[0, 5]] and scene._typing() and not scene.ui.type_toggle.button_pressed,
		"F3 is pressed on the C64 (#114)")
	key.call(KEY_F3, false)
	var panel_was: bool = scene.ui.screen_panel.visible
	for typing_mode in [false, true]:
		scene.ui.type_toggle.set_pressed_no_signal(typing_mode)
		for code in [KEY_F2, KEY_F9]:
			var ev := InputEventKey.new()
			ev.keycode = code
			ev.physical_keycode = code
			ev.pressed = true
			root.push_input(ev)
			var toggled: bool = scene.ui.screen_panel.visible != panel_was
			check(toggled == (code == KEY_F9), "F9 toggles the screen panel while typing, F2 does not")
			scene._show_screen_panel(panel_was)
			scene._release_typed()
	scene.ui.type_toggle.set_pressed_no_signal(false)
	key.call(KEY_C, true)
	check(not scene._keys_down.is_empty(), "C is down")
	key.call(KEY_ESCAPE, true)
	check(scene.selected == "" and scene._keys_down.is_empty() and not scene.ui.typing_note.visible,
		"Escape lets go of the keyboard and its keys")
	scene.ui.type_toggle.button_pressed = true
	check(scene._typing(), "F10 mode as before")
	scene.ui.type_toggle.button_pressed = false
	check(not scene._typing(), "and off")

	# #113, straight from above so that the mouse finds the things.
	scene.ui.power.button_pressed = false
	for k in ["panel", "tools_panel", "screen_panel"]:
		scene.ui[k].visible = false
	scene.cam_yaw = 0.0
	scene.cam_pitch = scene.CAM_PITCH_TOP
	scene.cam_dist = 1.5
	scene.cam_target = Vector3(0, 0.05, 0)
	scene._update_camera()
	await physics_frame
	await physics_frame
	check(scene.workspace.places.is_empty(), "everything at home")
	# The headless window is tiny: drags are given in world points.
	var screen := func(x: float, y: float, z: float) -> Vector2: return scene.camera.unproject_position(Vector3(x, y, z))
	for name: String in ["meter", "scope", "KB1", "case", "screws", "air", "drive", "tv", "PSU"]:
		var node: Node3D = scene._item_node(name)
		var mid: Vector2 = scene._item_rect(name, Vector2(node.position.x, node.position.z)).get_center()
		var c := Vector3(mid.x, 0.041, mid.y)
		var hit: Dictionary = scene._hit_ray(c + Vector3(0, 0.5, 0), c - Vector3(0, 0.02, 0))
		if name in scene.Workspace.FIXED:
			check(name in [hit.get("instrument", ""), hit.get("d", "")] and scene._item_of(hit) == "",
				"%s stays where it is: %s" % [name, hit])
		else:
			check(scene._item_of(hit) == name, "%s can be grabbed: %s" % [name, hit])
	var meter: Node3D = scene.instruments.meter
	var home: Vector3 = meter.position
	var view: Vector3 = scene.cam_target
	scene._moving = {"name": "meter", "height": 0.04, "offset": Vector2.ZERO, "taken": scene._taken("meter"),
		"had": [], "bounds": scene.Workspace.TABLE}
	scene._moving.taken.append(scene._computer_rect())
	scene._moving.had = scene.Workspace.overlaps(scene._item_rect("meter", Vector2(home.x, home.z)), scene._moving.taken)
	scene._move_item(screen.call(-0.6, 0.04, 0.3))
	check(Vector2(meter.position.x, meter.position.z).distance_to(Vector2(-0.6, 0.3)) < 0.03, "the meter moved: %s" % meter.position)
	var rest: Vector3 = meter.position
	scene._move_item(screen.call(0.0, 0.04, 0.0))
	check(not scene._item_rect("meter", Vector2(meter.position.x, meter.position.z)).intersects(scene._computer_rect()),
		"not onto the board")
	scene._move_item(screen.call(-0.6, 0.04, 0.3))
	scene._drop_item()
	rest = meter.position
	check(scene.cam_target == view, "the view stayed")
	var again: RefCounted = scene.Workspace.new()
	again.load_from(scene.settings_path)
	check(again.places.keys() == ["meter"] and again.places.meter.is_equal_approx(Vector2(rest.x, rest.z)),
		"saved for the next start: %s" % again.places)
	scene.workspace.places["KB1"] = Vector2(0.1, 0.34)
	scene.workspace.places["brush"] = Vector2(0.0, 0.11)
	scene._load_case("001_dead_pla")
	check(meter.position == rest and is_equal_approx(scene.component_nodes.KB1.get_parent().position.x, 0.1),
		"a new job leaves the things where they are")
	scene._set_case(true, false)
	check(scene.instruments.brush.position.z > scene.C64Case.FRONT, "a tool makes room for the case")
	await physics_frame
	await physics_frame
	var plug: Vector3 = scene.component_nodes.CN7.global_position + Vector3(0.035, 0, 0)
	check(scene._hit_ray(plug + Vector3(0, 0.2, 0), plug).get("d", "") == "CN7", "the closed computer is switched at its plug")
	scene._set_case(false, false)
	check(is_equal_approx(scene.instruments.brush.position.z, 0.11), "and comes back")
	# The whole way with the mouse: the meter moves, a drag on the TV or the
	# board pans.
	await physics_frame
	await physics_frame
	scene.camera.fov = 50
	scene.workspace.places["mug"] = Vector2(-0.3, 0.38)  # out of the way
	scene._lay_out()
	var meter_from: Vector2 = screen.call(rest.x, 0.05, rest.z)
	_drag(scene, meter_from, meter_from + Vector2(0, -8))
	check(meter.position.z < rest.z - 0.02 and scene.cam_target == view, "meter dragged with the mouse: %s" % meter.position)
	var tv_from: Vector2 = screen.call(0.0, 0.32, -0.38)
	_drag(scene, tv_from, tv_from + Vector2(12, 0))
	check(scene.tv_node.position == scene.TV_POS and scene.cam_target.x < view.x, "a drag on the TV moves the view")
	scene.cam_target = view
	scene._update_camera()
	var on_board: Vector2 = screen.call(0.0, 0.05, 0.0)
	_drag(scene, on_board, on_board + Vector2(-12, 0))
	check(scene.cam_target.x > view.x, "a drag on the board moves the view")
	scene.ui.settings.workspace_reset.emit()
	check(meter.position == home and scene.tv_node.position == scene.TV_POS and scene.workspace.places.is_empty(),
		"Reset workspace")
	again.load_from(scene.settings_path)
	check(again.places.is_empty(), "also in the file")
	# Settings from when the TV could be moved, with the meter in its place.
	again.places = {"tv": Vector2(0.4, 0.3), "meter": Vector2(0.0, -0.38), "brush": Vector2(0.0, 0.11)}
	again.save()
	scene.workspace.load_from(scene.settings_path)
	scene._clear_fixed_spots()
	check(scene.tv_node.position == scene.TV_POS and meter.position == home, "the TV is home and nothing stands in it")
	again.load_from(scene.settings_path)
	check(again.places.keys() == ["brush"] and not again.had_fixed, "the rest is kept: %s" % again.places)
	scene.ui.settings.workspace_reset.emit()
	DirAccess.remove_absolute(scene.settings_path)


## A freezer cartridge has two buttons, at the connector and at the TV picture.
func _freezer_tests(scene: Node) -> void:
	var menu: Control = scene.ui.menu
	var labels := func() -> Array: return menu.items.map(func(i: Dictionary) -> String: return i.label)
	var at := Vector2(600, 400)
	var ar := PackedByteArray()  # $E000: LDA #5, STA $D020 (green border), wait here
	ar.resize(0x2000)
	for at_byte: Array in [[0, [0xA9, 5, 0x8D, 0x20, 0xD0, 0x4C, 5, 0xE0]], [0x1FFA, [0, 0xE0, 0, 0xE0, 0, 0xE0]]]:
		for i in at_byte[1].size():
			ar[at_byte[0] + i] = at_byte[1][i]
	var image := "C64 CARTRIDGE   ".to_ascii_buffer()
	image.append_array([0, 0, 0, 0x40, 1, 0, 0, 1])
	image.resize(0x40)
	image.append_array("CHIP".to_ascii_buffer())
	image.append_array([0, 0, 0x20, 0x10, 0, 0, 0, 0, 0x80, 0, 0x20, 0])
	image.append_array(ar)
	var border := func() -> Color:
		var px: PackedByteArray = scene.bench.frame_rgba()
		return Color8(px[0], px[1], px[2])
	check(scene.bench.insert_cart_file("ar.crt", image) == "", "an Action Replay plugs in")
	scene._part_menu(at, "CN6")
	var freeze_at: int = labels.call().find("Freeze")
	check(labels.call()[freeze_at + 1] == "Reset" and menu.items[freeze_at].why != "",
		"its buttons need the power on: %s" % [labels.call()])
	menu.close()
	scene.ui.power.button_pressed = true
	scene.bench.boot()
	var before: Color = border.call()
	scene._screen_menu(at)
	menu.choose(labels.call().find("Freeze"))
	for i in 5:
		scene.bench.run_frame()
	var frozen: Color = border.call()
	check(frozen != before and frozen.g > frozen.r and frozen.g > frozen.b, "Freeze starts the cartridge: %s" % frozen)
	scene.bench.freeze_button(false)
	scene._part_menu(at, "CN6")
	menu.choose(labels.call().find("Reset"))
	scene.bench.boot()
	check(border.call() == before, "Reset boots the C64 again: %s" % border.call())
	scene.ui.power.button_pressed = false
	check(scene.bench.remove_cart() == "", "the freezer comes out")
	scene._part_menu(at, "CN6")
	check(not labels.call().has("Freeze"), "no buttons without it")
	menu.close()


## #119, #120: the player's cartridges from a folder, at the connector CN6.
func _cartridge_tests(scene: Node, st: Node, rom: PackedByteArray) -> void:
	var menu: Control = scene.ui.menu
	var labels := func() -> Array: return menu.items.map(func(i: Dictionary) -> String: return i.label)
	var at := Vector2(600, 400)
	var dir := ProjectSettings.globalize_path("user://test_carts")
	DirAccess.make_dir_recursive_absolute(dir)
	st.set_cart_dir(dir)
	var dialog: Control = scene.ui.cart_dialog
	scene._choose_cart()
	check(dialog.visible and dialog.names() == ["Diag cart", "SID test cart"] and dialog.note().contains("No .crt"),
		"empty folder: %s" % [dialog.names()])
	dialog.hide()
	# Magic Desk with two banks, and one of a kind the game does not know.
	var crt := func(type: int) -> PackedByteArray:
		var d := "C64 CARTRIDGE   ".to_ascii_buffer()
		d.append_array([0, 0, 0, 0x40, 1, 0, 0, type])
		d.resize(0x40)
		for bank in 2:
			d.append_array("CHIP".to_ascii_buffer())
			d.append_array([0, 0, 0x20, 0x10, 0, 0, 0, bank, 0x80, 0, 0x20, 0])
			d.append_array(rom)
		return d
	var names := ["Freezer.crt", "Magic_Desk-game.CRT"]
	for i in 7:
		names.append("Game %d.crt" % i)
	names.append("notes.txt")
	for n: String in names:
		var f := FileAccess.open(dir.path_join(n), FileAccess.WRITE)
		f.store_buffer(crt.call(3 if n == "Freezer.crt" else 19))
		f.close()
	DirAccess.make_dir_recursive_absolute(dir.path_join("Tools"))
	DirAccess.copy_absolute(dir.path_join("Game 1.crt"), dir.path_join("Tools/Inner.crt"))
	st.show_carts()
	check(st._cart_note.text.begins_with("9 .crt"), "Settings count the files: " + st._cart_note.text)
	scene._part_menu(at, "CN6")
	menu.choose(labels.call().find("Plug in a cartridge"))
	check(dialog.visible and dialog.names().slice(0, 5) == ["Diag cart", "SID test cart", "Tools", "Freezer.crt", "Game 0.crt"]
		and dialog.names().size() == 12, "the dialog lists folders and files: %s" % [dialog.names()])
	dialog.select_name("Freezer.crt")
	check(dialog.tree.get_selected().get_text(1).begins_with("Freezer"), "type: " + dialog.tree.get_selected().get_text(1))
	dialog.confirm()
	check(scene.bench.cart_kind() == "" and dialog.visible and dialog.note().contains("freezer"), "refused: " + dialog.note())
	# Its search takes the keys, not the C64; Escape closes it.
	scene.ui.type_toggle.button_pressed = true
	check(not scene._typing(), "no typing on the C64 behind the dialog")
	var esc := InputEventKey.new()
	esc.keycode = KEY_ESCAPE
	esc.pressed = true
	scene._input(esc)
	check(not dialog.visible and scene._typing(), "Escape closes only the dialog")
	scene.ui.type_toggle.button_pressed = false
	scene._choose_cart()
	dialog.select_name("Tools")
	dialog.confirm()
	check(dialog.names() == ["Inner.crt"], "in the folder: %s" % [dialog.names()])
	dialog.go_up()
	check(dialog.tree.get_selected().get_text(0) == "Tools", "back up, on the folder it came from")
	dialog.filter.text = "magic"
	dialog.refresh()
	check(dialog.names() == ["Magic_Desk-game.CRT"], "search: %s" % [dialog.names()])
	scene.ui.power.button_pressed = true
	scene._choose_cart()
	dialog.select_name("Magic_Desk-game.CRT")
	dialog.confirm()
	check(dialog.plug.disabled and not scene.bench.has_cart(), "not while the machine is on: " + dialog.note())
	scene.ui.power.button_pressed = false
	scene._choose_cart()
	dialog.select_name("Magic_Desk-game.CRT")
	dialog.confirm()
	check(not dialog.visible and scene.bench.cart_kind() == "own" and scene.bench.cart_name() == "Magic_Desk-game.CRT",
		scene.ui.log.text)
	check(scene.ui.own_cart.button_pressed, "the tools panel shows it")
	scene._part_menu(at, "CN6")
	menu.choose(labels.call().find("Pull the cartridge"))
	check(not scene.bench.has_cart(), "pulled out")
	scene.ui.own_cart.button_pressed = true
	check(dialog.visible and not scene.ui.own_cart.button_pressed, "the panel's button asks which one")
	dialog.select_name("Diag cart")
	dialog.confirm()
	check(not dialog.visible and scene.bench.cart_kind() == "diag", "our own cartridge from the dialog")
	scene.ui.cart.button_pressed = false
	var again: Node = load("res://scripts/rom_settings.gd").new()
	again.load_from(scene.settings_path)
	check(again.carts_folder() == dir, "the folder is remembered")
	again.free()
	st.set_cart_dir("")
	check(st.carts_folder().ends_with("game/cartridges"), "default folder: " + st.carts_folder())
	var beside: Callable = scene.Cartridges.beside
	check(beside.call("/games/repr/repr-comdr.x86_64") == "/games/repr/cartridges"
		and beside.call("/Applications/repr-comdr.app/Contents/MacOS/repr-comdr") == "/Applications/cartridges",
		"beside the game, on a Mac beside the .app")
	for n: String in names:
		DirAccess.remove_absolute(dir.path_join(n))
	DirAccess.remove_absolute(dir.path_join("Tools/Inner.crt"))
	DirAccess.remove_absolute(dir.path_join("Tools"))
	st._picking = st.CARTS
	st.web_file("web game.crt", rom.size(), Marshalls.raw_to_base64(rom))
	check(scene.Cartridges.list(scene.Cartridges.WEB_DIR) == ["web game.crt"], "a cartridge added in the browser")
	st.clear_web_carts()
	check(scene.Cartridges.list(scene.Cartridges.WEB_DIR).is_empty(), "and cleared")
	DirAccess.remove_absolute(dir)


## #135: the job on the bench and the stars outlive the game.
func _progress_tests(scene: Node) -> void:
	scene.progress.stars = {"002_blown_fuse": 2}
	scene._load_case("001_dead_pla")
	scene.job_hidden = true
	scene.job_number = 7
	scene._select("U8")
	scene._on_remove()
	scene._on_harness(true)
	scene._on_petr()
	scene.readings.push_front("U6 pin 40: 4.98 V DC")
	scene.cleaning.masks[0].fill(Color(0.5, 0.25, 1.0))
	check(scene._save_in > 0.0, "a change is saved soon")
	scene._save_progress()
	check(scene._save_in == 0.0, "and then there is nothing new to save")

	var next: Node = load("res://scenes/main.tscn").instantiate()
	next.settings_path = scene.settings_path
	next.save_path = scene.save_path
	root.add_child(next)
	await process_frame
	check(next.case_id == "001_dead_pla" and next.job_hidden and next.ui.title.text == "Repair job #7",
		"the job is back and still a secret: " + next.ui.title.text)
	check(next.ui.case_select.selected == -1, "the list does not give it away")
	check(next.bench.is_removed("U8") and next.table_parts.has("U8") and not next.component_nodes["U8"].visible,
		"the PLA still lies on the table")
	check(next.bench.effort() == scene.bench.effort() and next.bench.effort_log() == scene.bench.effort_log(),
		"the work log goes on: %s" % next.bench.effort())
	check(next.bench.has_harness() and next.ui.harness.button_pressed, "the harness stayed in")
	check(next.ui.petr_says.visible and next.ui.petr_says.text == scene.ui.petr_says.text, "what Petr said")
	check(next.readings == scene.readings and next.ui.history.text != "", "the old readings")
	check(next.dirt_seed == scene.dirt_seed and next.dirt == scene.dirt, "the same dirt")
	check(next.cleaning.left_at(0, Vector2(20, 20)).is_equal_approx(scene.cleaning.left_at(0, Vector2(20, 20))),
		"cleaned where it was: %s" % next.cleaning.left_at(0, Vector2(20, 20)))
	check(not next.ui.power.button_pressed, "switched off")

	# Finish it: the stars stay with the case.
	next._on_harness(false)
	next._select("U8")
	next._on_install(true)
	_give_back(next)
	check(next.ui.log.text.begins_with("Case closed"), "a saved job can be finished: " + next.ui.log.text)
	var stars: int = next.bench.effort().stars
	next._save_progress()
	next.queue_free()
	await process_frame
	scene.progress.load_from(scene.save_path)
	scene._show_stars()
	check(scene.progress.stars == {"001_dead_pla": stars, "002_blown_fuse": 2}, "stars: %s" % scene.progress.stars)
	check(scene.ui.case_select.get_item_text(0).ends_with("★".repeat(stars))
		and scene.ui.solved.text.begins_with("Solved: 2 of"), "shown in the list: " + scene.ui.solved.text)
	scene.progress.earned("001_dead_pla", 1)
	check(scene.progress.stars["001_dead_pla"] == stars, "a worse try does not take stars away")

	# A damaged file: a fresh start, not a crash.
	var f := FileAccess.open(scene.save_path, FileAccess.WRITE)
	f.store_string("[job]\nbench=\"nonsense\"\nnumber=\"x\"\n")
	f.close()
	scene.progress.load_from(scene.save_path)
	check(not scene._restore_job() and scene.progress.get_job("number", 0) == 0, "a damaged save is refused")
	DirAccess.remove_absolute(scene.save_path)
	scene._load_case("001_dead_pla")


## #133: the lid of the RF modulator and the amplifier under it.
func _modulator_tests(scene: Node) -> void:
	scene._load_case("068_no_colour_at_all")
	await physics_frame
	await physics_frame
	var click := func(d: String, pin: int) -> Dictionary:
		var at: Vector3 = scene.board_root.global_transform * scene._pin_spot(d, pin, Vector3.INF)
		return scene._hit_ray(at + Vector3(0, 0.2, 0), at - Vector3(0, 0.01, 0))
	check(click.call("M1-Q1", 3).get("d", "") == "M1", "the closed can hides what is in it")
	check(not scene.component_nodes["M1-Q1"].is_visible_in_tree() and scene._covered("M1-Q1"), "nothing to see either")
	scene.ui.power.button_pressed = true
	scene._on_lid(true)
	check(not scene.bench.lid_off(), "not on a live machine: " + scene.ui.log.text)
	scene.bench.boot()
	scene._refresh()
	check(scene.ui.sym_tv.text.ends_with("NO COLOUR"), "the TV is grey: " + scene.ui.sym_tv.text)
	scene.ui.power.button_pressed = false
	var e0: int = scene.bench.effort().spent
	scene._on_lid(true)
	check(scene.bench.lid_off() and scene.bench.effort().spent == e0 + 2, "the lid comes off for 2 points")
	await physics_frame
	await physics_frame
	check(scene.component_nodes["M1-Q1"].is_visible_in_tree() and not scene.component_nodes["M1"].visible, "the parts show")
	var missed := PackedStringArray()
	for d: String in scene.component_data:
		if scene.component_data[d].inside == "":
			continue
		for p in scene.component_data[d].pins:
			var hit: Dictionary = click.call(d, p.number)
			if hit.get("d", "") != d or hit.get("pin", -1) != p.number:
				missed.append("%s/%d: %s" % [d, p.number, hit])
	check(missed.is_empty(), "every leg in the can can be clicked: " + ", ".join(missed))
	check(click.call("M1", 4).get("pin", -1) == 4, "and the legs of the can")
	scene.ui.power.button_pressed = true
	scene.bench.boot()
	scene._measure_at("dc", "M1-Q1", 1)
	check(scene.ui.reading.text.contains("0.00"), "dead emitter: " + scene.ui.reading.text)
	scene.ui.power.button_pressed = false
	scene._select("M1-Q1")
	scene._on_remove()
	check(scene.table_parts.has("M1-Q1"), "the transistor lies on the table")
	scene._on_install(true)
	scene._on_lid(false)
	check(scene.selected == "M1" and not scene.bench.lid_off(), "closed again")
	_give_back(scene)
	check(scene.ui.log.text.begins_with("Case closed"), "fixed: " + scene.ui.log.text)
	scene._load_case("066_snow_with_music")
	scene.ui.power.button_pressed = true
	scene.bench.boot()
	scene._refresh()
	check(scene.bench.screen() == "no_signal" and scene.bench.audio() == "ok"
		and scene.tv_screen.material_override.albedo_texture == null, "snow on the TV, but it plays")
	scene.ui.power.button_pressed = false


## #134: modern parts in the places of the old ones.
## Put the computer together and call the customer.
func _give_back(scene: Node) -> void:
	scene._set_case(true, false)
	scene._on_evaluate()
	scene._set_case(false, false)


## #149 to #152: the scope's inputs, the phone, the whole computer, the joystick.
func _bench_tests(scene: Node) -> void:
	scene._load_case("002_blown_fuse")
	await physics_frame
	await physics_frame
	for i in 2:
		var scope: Node3D = scene.instruments.scope
		var at: Vector3 = scope.global_transform * scene.Instruments.input_at(i)
		var hit: Dictionary = scene._hit_ray(at + scope.global_basis.z * 0.1, at - scope.global_basis.z * 0.1)
		check(hit.get("instrument", "") == ["scope_yellow", "scope_blue"][i] and scene._item_of(hit) == "scope",
			"input %d: %s" % [i, hit])
		scene._use_instrument(hit.get("instrument", ""))
		check(scene.ui.scope_panel.visible and scene.scope_active == i and scene.ui.scope_probe[i].button_pressed
			and scene.ui.scope_hint.text.contains(["yellow", "blue"][i]), "takes its probe")
	scene.ui.scope_panel.visible = false

	var clock: MeshInstance3D = scene.instruments.phone.get_node("Lid/Clock")
	check(clock.get_meta("shown").length() == 11, "the clock on the phone: " + clock.get_meta("shown"))
	scene.Phone.show_clock(clock, "10-11", "09:05")
	# Two marks, the segments of both rows, a dash and a colon of two dots.
	check(clock.mesh.surface_get_array_len(0) == 24 * (2 + 12 + 1 + 23 + 2), "10-11 09:05 in segments")
	scene._use_instrument("phone")
	check(scene.ui.phone_panel.visible and scene.ui.petr.visible and scene.ui.petr.text.begins_with("Petr (expert)"),
		"the address book: " + scene.ui.petr.text)
	check(scene.customer_name in scene.Phone.NAMES
		and scene.ui.call_customer.text == scene.customer_name + " (customer)", scene.ui.call_customer.text)
	scene.ui.petr.pressed.emit()
	check(scene.ui.phone_title.text == "Calling Petr" and scene.ui.petr_says.visible and not scene.ui.petr.visible,
		"a call to Petr")
	scene._phone_page("")
	scene.ui.call_customer.pressed.emit()
	check(scene.ui.phone_title.text == "Calling " + scene.customer_name
		and scene.ui.customer_says.text.contains("no case on"), "not in pieces: " + scene.ui.customer_says.text)
	var spent: int = scene.bench.effort().spent
	scene._set_case(true, false)
	scene.ui.call_customer.pressed.emit()
	check(scene.ui.customer_says.visible and scene.ui.customer_says.text.contains("still wrong")
		and scene.bench.effort().spent > spent, "still broken: " + scene.ui.customer_says.text)
	scene._set_case(false, false)
	scene._on_cable("KB1", false)
	check(scene._in_pieces().contains("keyboard"), "the keyboard belongs to it")
	check(scene._put_tools_away() and not scene.ui.phone_panel.visible, "Escape folds the phone")

	scene._load_case("004_char_rom")
	var stick: Node3D = scene.instruments.joystick
	var key := func(code: int, down: bool) -> bool:
		var e := InputEventKey.new()
		e.keycode = code
		e.physical_keycode = code
		e.pressed = down
		return scene._stick_key(e)
	check(not key.call(KEY_UP, true), "not plugged in: the arrows are free")
	for d: String in ["CN9", "CN8"]:
		scene._on_joystick(d)
		var plug: Vector3 = stick.get_node("Cable").get_child(0).global_position
		check(plug.distance_to(scene.component_nodes[d].global_position) < 0.03, "plugged into " + d)
	scene.ui.power.button_pressed = true
	scene.bench.boot()
	scene._on_joystick("CN9")
	check(key.call(KEY_UP, true) and key.call(KEY_KP_0, true) and stick.get_node("Stick").rotation.x < 0.0, "up and fire")
	for i in 110:
		scene.bench.run_frame()
	check(scene.bench.logic_level("CN9", 6) == "low" and scene.bench.logic_level("CN9", 2) == "high",
		"on the port: %s %s" % [scene.bench.logic_level("CN9", 6), scene.bench.logic_level("CN9", 2)])
	check(key.call(KEY_UP, false) and key.call(KEY_KP_0, false) and stick.get_node("Stick").rotation == Vector3.ZERO, "let go")
	scene._load_case("001_dead_pla")
	check(scene.joystick_in == "", "a new job starts without the joystick")


## #153, #155: the room is scenery that never gets in the way.
func _workshop_tests(scene: Node) -> void:
	var shop: Node3D = scene.workshop
	check(shop.find_children("*", "CollisionObject3D", true, false).is_empty(), "nothing in the room catches the mouse")
	for kind: String in ["wood", "plaster"]:
		var picture: Texture2D = shop.Solids.material(kind).albedo_texture
		check(picture is ImageTexture and picture.get_width() >= 512, "%s has its texture without an import" % kind)
	check(shop.pieces.keys() == ["Shelves", "Cabinet", "WallShelves"], "furniture: %s" % [shop.pieces.keys()])
	var on_wall := func(n: String) -> Rect2:
		var b: AABB = shop._bounds[n]
		return Rect2(b.position.x, b.position.y, b.size.x, b.size.y)
	check(on_wall.call("Shelves").end.x < -0.7 and on_wall.call("Cabinet").position.x > 0.7, "beside the table, left and right")
	for place: Rect2 in shop.POSTER_SPOTS:
		check(shop.pieces.keys().all(func(n: String) -> bool: return not on_wall.call(n).intersects(place)), "room for a poster at %s" % place)
	shop.look_from(Vector3(0, 0.8, 0.6), Vector3(0, 0.05, 0))
	check(shop.pieces.values().all(func(n: Node3D) -> bool: return n.visible) and shop._beam.visible, "all of it seen from the front")
	shop.look_from(Vector3(0, 0.7, -1.3), Vector3(0, 0.05, 0))
	check(not shop.pieces.WallShelves.visible and shop.pieces.Shelves.visible, "from behind the wall its shelves step aside")
	shop.look_from(shop.LAMP_HEAD + Vector3(0, 0.3, 0), shop.LAMP_HEAD - Vector3(0, 0.5, 0))
	check(not shop._beam.visible and shop.spot.is_visible_in_tree(), "the lamp steps aside and still shines")
	scene._update_camera()

	var deck: Rect2 = scene._item_rect("datasette", Vector2(scene.DECK_POS.x, scene.DECK_POS.z))
	var drive: Rect2 = scene._item_rect("drive", Vector2(scene.DRIVE_POS.x, scene.DRIVE_POS.z))
	check(deck.end.x < drive.position.x and deck.position.y < drive.end.y and deck.end.y > drive.position.y
		and scene.Workspace.TABLE.encloses(deck), "the datasette stands left of the drive: %s" % deck)
	for name: String in scene.TABLE_THINGS:
		var at: Vector3 = scene.TABLE_THINGS[name][0]
		var r: Rect2 = scene._item_rect(name, Vector2(at.x, at.z))
		check(scene._item_of({"instrument": name}) == name and scene.Workspace.TABLE.encloses(r)
			and not scene._taken(name).any(func(t: Rect2) -> bool: return t.intersects(r)), "%s has its own place: %s" % [name, r])
	scene.workspace.places["meter"] = Vector2(scene.DECK_POS.x, scene.DECK_POS.z)
	scene._clear_fixed_spots()
	check(not scene.workspace.places.has("meter"), "what lay where the datasette stands now goes home")
	await physics_frame


## #154, #157: windows with a focus, and who gets the keys.
func _window_tests(scene: Node) -> void:
	var key := func(code: int, down := true) -> void:
		var e := InputEventKey.new()
		e.keycode = code
		e.physical_keycode = code
		e.pressed = down
		root.push_input(e)
	var framed := func(w: Control) -> bool: return w.get_theme_stylebox("panel").border_color == scene.ACCENT
	scene._load_case("004_char_rom")
	scene._put_tools_away()
	scene._show_screen_panel(false)
	scene.ui.power.button_pressed = true
	var tv: Control = scene.ui.screen_panel
	check(tv.visible and not scene._typing() and not framed.call(tv), "opened by the power switch: the keys stay with the game")
	scene._focus_at(tv.get_global_rect().get_center())
	check(scene.focused_window == tv and framed.call(tv) and scene._typing() and scene.ui.typing_note.visible, "a click on the TV SCREEN: typing")
	key.call(KEY_A)
	check(scene._keys_down.has(KEY_A), "A goes to the C64")
	key.call(KEY_A, false)
	scene._on_scope()
	check(scene.focused_window == scene.ui.scope_panel and framed.call(scene.ui.scope_panel) and not framed.call(tv) and not scene._typing(),
		"a window that opens has the focus, one at a time")
	scene.ui.scope_panel.visible = false
	check(scene.focused_window == null, "a closed window has none")
	scene._focus_window(tv)
	key.call(KEY_ESCAPE)
	check(scene.focused_window == null and tv.visible and not scene._typing(), "Escape: out of the window, which stays")
	scene._focus_window(tv)
	scene._use_instrument("joystick")
	check(scene.joystick_held and scene.joystick_in == "CN8" and not scene._typing() and scene.instruments.joystick.get_node("Held").visible,
		"a click takes the joystick in hand and plugs it in")
	var stick: Node3D = scene.instruments.joystick.get_node("Stick")
	for pair: Array in [[KEY_W, Vector3(-1, 0, 0)], [KEY_S, Vector3(1, 0, 0)], [KEY_A, Vector3(0, 0, 1)], [KEY_D, Vector3(0, 0, -1)],
			[KEY_UP, Vector3(-1, 0, 0)], [KEY_LEFT, Vector3(0, 0, 1)]]:
		key.call(pair[0])
		check(stick.rotation.sign() == pair[1], "%s moves the stick" % OS.get_keycode_string(pair[0]))
		key.call(pair[0], false)
	var up: float = scene.instruments.joystick.get_node("FireL").position.y
	key.call(KEY_SPACE)
	check(scene.instruments.joystick.get_node("FireL").position.y < up, "the space bar fires")
	key.call(KEY_ESCAPE)
	check(not scene.joystick_held and scene._stick_held.is_empty() and scene.joystick_in == "CN8", "Escape lets go of it, it stays plugged in")
	key.call(KEY_SPACE, false)
	scene._use_instrument("joystick")
	scene._select("KB1")
	check(not scene.joystick_held and scene._typing(), "the keyboard takes the keys back")
	scene._select("")
	scene.ui.screen_close.pressed.emit()
	check(not tv.visible and not scene.ui.screen_toggle.button_pressed, "the TV SCREEN has a close button")
	scene._load_case("001_dead_pla")
	await physics_frame


## The 1530 (#139): the plug, PLAY, the turning tape, the player's own .tap.
func _datasette_tests(scene: Node) -> void:
	var deck: Node3D = scene.datasette
	scene._load_case("004_char_rom")
	check(not scene.bench.deck_state().connected, "a new job starts without the datasette")
	scene._use_instrument("datasette_cable")
	check(scene.bench.deck_state().connected, "the cable plugs it in")
	scene.bench.set_power(true)
	var plug: Vector3 = deck.get_node("Cable").get_child(0).global_position
	check(plug.distance_to(scene.component_nodes.CN3.global_position) < 0.03, "the plug sits on CN3")
	var key_up: float = deck.get_node("PLAY").position.y
	scene._on_deck_key("play")
	check(deck.get_node("PLAY").position.y < key_up, "PLAY stays down")
	var before: float = deck.get_node("SpoolR").rotation.y
	for i in 200:
		scene.bench.run_frame()
	scene._show_deck(2.0)
	var s: Dictionary = scene.bench.deck_state()
	check(s.turning and s.position > 0.0 and deck.get_node("SpoolR").rotation.y > before, "the tape turns")
	scene._on_deck_key("rewind")
	s = scene.bench.deck_state()
	check(not s.play and s.position == 0.0, "rewound")
	var tap := "C64-TAPE-RAW".to_ascii_buffer()
	tap.append_array(PackedByteArray([1, 0, 0, 0, 2, 0, 0, 0, 0x30, 0x42]))
	check(scene.bench.set_own_tape("mine.tap", tap) == "" and scene.bench.deck_state().tape == "mine.tap", "own .tap")
	check(scene.bench.set_own_tape("x", PackedByteArray([1, 2, 3])) != "", "not a tape")
	check(scene.bench.set_own_tape("", PackedByteArray()) == "", "our cassette again")
	scene._use_instrument("datasette_cable")
	check(not scene.bench.deck_state().connected, "unplugged")


func _alternative_tests(scene: Node) -> void:
	scene._load_case("066_snow_with_music")
	var labels := func() -> Array: return scene.ui.menu.items.map(func(i: Dictionary) -> String: return i.label)
	var at := Vector2(400, 300)
	scene._select("U7")
	scene._part_menu(at, "U7")
	scene.ui.menu.choose(labels.call().find("Something else"))
	await process_frame
	check(labels.call() == ["VIC-II Kawari"], "what goes in U7: %s" % [labels.call()])
	var cost: int = scene.ui.menu.items[0].cost
	var e0: int = scene.bench.effort().spent
	scene.ui.menu.choose(0)
	check(scene.bench.alternative("U7") == "VIC-II Kawari" and scene.bench.effort().spent == e0 + cost and cost > 10,
		"fitted for %d points" % cost)
	check(scene.c_part("U7") == "VIC-II Kawari"
		and scene.component_nodes["U7"].material_override.albedo_color == scene.ALTERNATIVE_COLORS.U7, "it looks different")
	scene.ui.power.button_pressed = true
	scene.bench.boot()
	scene._refresh()
	check(scene.bench.screen() == "ready", "HDMI goes past the dead modulator: " + scene.bench.screen())
	scene.ui.power.button_pressed = false
	scene._on_alternative("M1", scene.bench.alternatives("M1")[0])
	await physics_frame
	await physics_frame
	var m1: Node3D = scene.component_nodes["M1"]
	check(not m1.visible and m1.get_parent().get_node("AvBoard").visible, "a small board instead of the can")
	scene._part_menu(at, "M1")
	check(labels.call().find("Take the lid off") < 0, "no lid any more")
	scene.ui.menu.close()
	for a in scene.bench.alternatives("M1"):
		if a.id == "original":
			scene._on_alternative("M1", a)
	check(m1.visible and scene.bench.alternative("M1") == "", "the can is back")
	scene._on_alternative("U9", scene.bench.alternatives("U9")[0])
	scene._select("U9")
	scene._on_remove()
	check(scene.table_parts.has("U9"), "the new SID lies on the table")
	scene._on_install(true)
	check(scene.bench.alternative("U9") == "", "a good SID is an original one")
