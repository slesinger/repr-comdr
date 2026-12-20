extends Node3D
## Repair bench: 3D tabletop with the board, a TV and the instruments panel.
## All hardware behaviour comes from the Rust core via RepairBench; this script
## only builds the scene and forwards player actions.
##
## Placeholder visuals: boxes and labels. Photo textures replace them later
## (see docs/architecture.md, "Assets").

const MM := 0.001  # board data is in millimetres, the scene in metres
const BOARD_TOP := 0.045  # table top (0.04) + standoffs

var bench: RepairBench
var selected := ""
var component_nodes := {}  # designator -> MeshInstance3D
var component_data := {}  # designator -> Dictionary from Rust

# Scene pieces
var camera: Camera3D
var cam_yaw := 0.0
var cam_pitch := -0.9
var cam_dist := 0.7
var cam_target := Vector3(0, BOARD_TOP + 0.05, -0.1)
var tv_screen: MeshInstance3D
var tv_label: Label3D
var power_led: MeshInstance3D
var board_root: Node3D

# UI
var ui := {}

var _noise_t := 0.0


func _ready() -> void:
	bench = RepairBench.new()
	_build_environment()
	_build_ui()
	var ids: PackedStringArray = RepairBench.case_ids()
	for id in ids:
		ui.case_select.add_item(id)
	if ids.size() > 0:
		_load_case(ids[0])


# ---------------------------------------------------------------- scene ----

func _build_environment() -> void:
	var env := WorldEnvironment.new()
	var e := Environment.new()
	e.background_mode = Environment.BG_COLOR
	e.background_color = Color(0.12, 0.12, 0.14)
	e.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	e.ambient_light_color = Color(0.5, 0.5, 0.55)
	e.ambient_light_energy = 0.25
	env.environment = e
	add_child(env)

	var sun := DirectionalLight3D.new()
	sun.rotation_degrees = Vector3(-60, 30, 0)
	sun.shadow_enabled = true
	sun.light_energy = 0.7
	add_child(sun)

	var lamp := OmniLight3D.new()
	lamp.position = Vector3(-0.2, 0.6, 0.2)
	lamp.omni_range = 2.0
	lamp.light_energy = 0.8
	add_child(lamp)

	camera = Camera3D.new()
	camera.fov = 50
	add_child(camera)
	_update_camera()

	# Workbench table
	_box(self, Vector3(1.4, 0.04, 0.9), Vector3(0, 0.02, 0), Color(0.45, 0.32, 0.2))
	# ESD mat under the board
	_box(self, Vector3(0.5, 0.002, 0.34), Vector3(0, 0.041, 0), Color(0.15, 0.3, 0.45))

	_build_tv()

	board_root = Node3D.new()
	add_child(board_root)


func _build_tv() -> void:
	var tv := Node3D.new()
	tv.position = Vector3(0.0, 0.04, -0.38)
	add_child(tv)
	_box(tv, Vector3(0.36, 0.28, 0.25), Vector3(0, 0.14, 0), Color(0.2, 0.2, 0.2))
	tv_screen = MeshInstance3D.new()
	var q := QuadMesh.new()
	q.size = Vector2(0.30, 0.22)
	tv_screen.mesh = q
	tv_screen.position = Vector3(0, 0.15, 0.126)
	tv_screen.material_override = _mat(Color.BLACK, true)
	tv.add_child(tv_screen)
	tv_label = Label3D.new()
	tv_label.position = Vector3(0, 0.15, 0.128)
	tv_label.pixel_size = 0.0006
	tv_label.font_size = 48
	tv_label.modulate = Color("7c70da")
	tv_label.outline_size = 0
	tv.add_child(tv_label)


func _build_board() -> void:
	for c in board_root.get_children():
		c.queue_free()
	component_nodes.clear()
	component_data.clear()

	var size_mm: Vector2 = bench.board_size_mm()
	var origin := Vector3(-size_mm.x * MM / 2.0, BOARD_TOP, -size_mm.y * MM / 2.0)
	_box(board_root, Vector3(size_mm.x * MM, 0.0016, size_mm.y * MM),
		Vector3(0, BOARD_TOP + 0.0008, 0), Color(0.1, 0.35, 0.18))

	for c in bench.components():
		var d: String = c.designator
		component_data[d] = c
		var pos: Vector2 = c.pos_mm
		var sz: Vector2 = c.size_mm
		var h := 0.004
		var col := Color(0.08, 0.08, 0.08)
		match d:
			"PSU":
				h = 0.05
				col = Color(0.35, 0.3, 0.25)
			"F1":
				h = 0.006
				col = Color(0.75, 0.75, 0.8)
		if d.begins_with("VR"):
			h = 0.012
		var center := origin + Vector3((pos.x + sz.x / 2.0) * MM, 0.0016 + h / 2.0,
			(pos.y + sz.y / 2.0) * MM)
		var mi := _box(board_root, Vector3(sz.x * MM, h, sz.y * MM), center, col)
		mi.set_meta("designator", d)
		component_nodes[d] = mi

		var body := StaticBody3D.new()
		body.set_meta("designator", d)
		var shape := CollisionShape3D.new()
		var bs := BoxShape3D.new()
		bs.size = Vector3(sz.x * MM, h, sz.y * MM)
		shape.shape = bs
		body.add_child(shape)
		mi.add_child(body)

		var label := Label3D.new()
		label.text = d
		label.pixel_size = 0.00025
		label.font_size = 48
		label.rotation_degrees = Vector3(-90, 0, 0)
		label.position = Vector3(0, h / 2.0 + 0.0005, 0)
		label.modulate = Color(0.9, 0.9, 0.9) if d != "F1" else Color(0.1, 0.1, 0.1)
		mi.add_child(label)

	# Power LED at the front right of the case area
	power_led = MeshInstance3D.new()
	var s := SphereMesh.new()
	s.radius = 0.004
	s.height = 0.008
	power_led.mesh = s
	power_led.position = origin + Vector3(size_mm.x * MM - 0.02, 0.006, size_mm.y * MM + 0.01)
	board_root.add_child(power_led)


func _box(parent: Node, size: Vector3, pos: Vector3, color: Color) -> MeshInstance3D:
	var mi := MeshInstance3D.new()
	var bm := BoxMesh.new()
	bm.size = size
	mi.mesh = bm
	mi.position = pos
	mi.material_override = _mat(color)
	parent.add_child(mi)
	return mi


func _mat(color: Color, unshaded := false) -> StandardMaterial3D:
	var m := StandardMaterial3D.new()
	m.albedo_color = color
	m.roughness = 0.8
	if unshaded:
		m.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	return m


func _update_camera() -> void:
	var dir := Vector3(0, 0, 1).rotated(Vector3.RIGHT, cam_pitch).rotated(Vector3.UP, cam_yaw)
	camera.position = cam_target + dir * cam_dist
	camera.look_at(cam_target, Vector3.UP)


# ------------------------------------------------------------------- UI ----

func _build_ui() -> void:
	var layer := CanvasLayer.new()
	add_child(layer)
	var panel := PanelContainer.new()
	panel.position = Vector2(12, 12)
	panel.custom_minimum_size = Vector2(380, 0)
	layer.add_child(panel)
	var v := VBoxContainer.new()
	v.add_theme_constant_override("separation", 6)
	panel.add_child(v)

	ui.case_select = OptionButton.new()
	ui.case_select.item_selected.connect(func(i): _load_case(ui.case_select.get_item_text(i)))
	v.add_child(ui.case_select)

	ui.title = _label(v, "", 20)
	ui.customer = _label(v, "")
	ui.customer.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	ui.customer.custom_minimum_size = Vector2(360, 0)

	v.add_child(HSeparator.new())
	ui.power = Button.new()
	ui.power.toggle_mode = true
	ui.power.text = "Power: OFF"
	ui.power.toggled.connect(_on_power)
	v.add_child(ui.power)
	ui.symptoms = _label(v, "")

	v.add_child(HSeparator.new())
	ui.selected = _label(v, "Click a part on the board.")
	ui.selected.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	ui.selected.custom_minimum_size = Vector2(360, 0)
	ui.pin_select = OptionButton.new()
	v.add_child(ui.pin_select)
	var tools := HBoxContainer.new()
	v.add_child(tools)
	for t in [["DC V", "dc"], ["AC V", "ac"], ["Logic probe", "logic"]]:
		var b := Button.new()
		b.text = t[0]
		b.pressed.connect(_measure.bind(t[1]))
		tools.add_child(b)
	ui.reading = _label(v, "—", 22)

	v.add_child(HSeparator.new())
	var actions := HBoxContainer.new()
	v.add_child(actions)
	var rep := Button.new()
	rep.text = "Replace part"
	rep.pressed.connect(_on_replace)
	actions.add_child(rep)
	var done := Button.new()
	done.text = "Return to customer"
	done.pressed.connect(_on_evaluate)
	actions.add_child(done)
	ui.log = _label(v, "")
	ui.log.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	ui.log.custom_minimum_size = Vector2(360, 0)

	var help := _label(layer, "Right drag: orbit   Wheel: zoom   Left click: select part")
	help.position = Vector2(12, 870)


func _label(parent: Node, text: String, size := 0) -> Label:
	var l := Label.new()
	l.text = text
	if size > 0:
		l.add_theme_font_size_override("font_size", size)
	parent.add_child(l)
	return l


func _load_case(id: String) -> void:
	if not bench.load_case(id):
		push_error("unknown case " + id)
		return
	var info: Dictionary = bench.case_info()
	ui.title.text = info.get("title", "")
	ui.customer.text = "Customer: \"%s\"" % info.get("customer", "")
	ui.power.set_pressed_no_signal(false)
	ui.power.text = "Power: OFF"
	ui.reading.text = "—"
	ui.log.text = ""
	selected = ""
	_build_board()
	_select("")
	_refresh()


func _select(d: String) -> void:
	if selected != "" and component_nodes.has(selected):
		component_nodes[selected].material_override.emission_enabled = false
	selected = d
	ui.pin_select.clear()
	if d == "":
		ui.selected.text = "Click a part on the board."
		return
	var c: Dictionary = component_data[d]
	var m: StandardMaterial3D = component_nodes[d].material_override
	m.emission_enabled = true
	m.emission = Color(0.9, 0.6, 0.1)
	m.emission_energy_multiplier = 0.6
	var note := "verified, %d sources" % c.sources.size() if c.verified else "NOT verified yet"
	ui.selected.text = "%s — %s\n[%s]" % [d, c.part, note]
	ui.selected.tooltip_text = "\n".join(c.sources)
	for p in c.pins:
		var mark := "" if p.sourced else "  (unsourced)"
		ui.pin_select.add_item("pin %d  %s%s" % [p.number, p.name, mark], p.number)
	if c.pins.is_empty():
		ui.pin_select.add_item("(no pins modelled yet)", -1)


func _measure(tool: String) -> void:
	if selected == "" or ui.pin_select.item_count == 0:
		ui.reading.text = "Select a part and a pin first."
		return
	var pin: int = ui.pin_select.get_item_id(ui.pin_select.selected)
	if pin < 0:
		ui.reading.text = "No pins modelled for this part yet."
		return
	match tool:
		"dc":
			ui.reading.text = "%s pin %d: %.2f V DC" % [selected, pin, bench.measure_dc(selected, pin)]
		"ac":
			ui.reading.text = "%s pin %d: %.2f V AC" % [selected, pin, bench.measure_ac(selected, pin)]
		"logic":
			ui.reading.text = "%s pin %d: %s" % [selected, pin, bench.probe_logic(selected, pin).to_upper()]


func _on_power(on: bool) -> void:
	bench.set_power(on)
	ui.power.text = "Power: ON" if on else "Power: OFF"
	_refresh()


func _on_replace() -> void:
	if selected == "":
		ui.log.text = "Select a part to replace."
		return
	var err: String = bench.replace(selected)
	ui.log.text = err if err != "" else "%s replaced." % selected
	_refresh()


func _on_evaluate() -> void:
	match bench.evaluate():
		"fixed":
			ui.log.text = "Customer is happy: the machine works. Case closed!"
		"partially_fixed":
			ui.log.text = "It boots, but the customer says something is still wrong."
		_:
			ui.log.text = "Customer: \"It still doesn't work.\""


func _refresh() -> void:
	var screen: String = bench.screen()
	var audio: String = bench.audio()
	ui.symptoms.text = "TV: %s   Sound: %s   LED: %s" % [
		screen.replace("_", " "), audio, "on" if bench.power_led() else "off"]
	var led_mat := _mat(Color(0.25, 0.02, 0.02))
	if bench.power_led():
		led_mat.emission_enabled = true
		led_mat.emission = Color(1, 0.1, 0.05)
		led_mat.emission_energy_multiplier = 3.0
	if power_led:
		power_led.material_override = led_mat
	var m: StandardMaterial3D = tv_screen.material_override
	tv_label.text = ""
	match screen:
		"off":
			m.albedo_color = Color(0.05, 0.06, 0.05)
		"black":
			m.albedo_color = Color.BLACK
		"ready":
			m.albedo_color = Color("3e31a2")
			tv_label.text = "    **** COMMODORE 64 BASIC V2 ****\n\n 64K RAM SYSTEM  38911 BASIC BYTES FREE\n\nREADY.\n█"
			tv_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_LEFT
		"garbage":
			m.albedo_color = Color("3e31a2")
			tv_label.text = "@#%&*!?▒▓░@#%&\n*!?▒▓░@#%&*!?▒\n▓░@#%&*!?▒▓░@#"
		"no_signal":
			m.albedo_color = Color(0.5, 0.5, 0.5)


func _process(delta: float) -> void:
	if bench and bench.screen() == "no_signal":
		_noise_t += delta
		if _noise_t > 0.05:
			_noise_t = 0.0
			var g := randf_range(0.3, 0.7)
			tv_screen.material_override.albedo_color = Color(g, g, g)


# ---------------------------------------------------------------- input ----

func _unhandled_input(event: InputEvent) -> void:
	if event is InputEventMouseMotion and event.button_mask & MOUSE_BUTTON_MASK_RIGHT:
		cam_yaw -= event.relative.x * 0.005
		cam_pitch = clampf(cam_pitch - event.relative.y * 0.005, -1.45, -0.2)
		_update_camera()
	elif event is InputEventMouseButton and event.pressed:
		match event.button_index:
			MOUSE_BUTTON_WHEEL_UP:
				cam_dist = maxf(0.15, cam_dist * 0.9)
				_update_camera()
			MOUSE_BUTTON_WHEEL_DOWN:
				cam_dist = minf(1.5, cam_dist * 1.1)
				_update_camera()
			MOUSE_BUTTON_LEFT:
				_pick(event.position)


func _pick(screen_pos: Vector2) -> void:
	var from := camera.project_ray_origin(screen_pos)
	var to := from + camera.project_ray_normal(screen_pos) * 5.0
	var hit := get_world_3d().direct_space_state.intersect_ray(
		PhysicsRayQueryParameters3D.create(from, to))
	if hit and hit.collider.has_meta("designator"):
		_select(hit.collider.get_meta("designator"))
