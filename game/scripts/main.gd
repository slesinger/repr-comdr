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
var component_nodes := {}  # designator -> MeshInstance3D (the part's body)
var footprint_nodes := {}  # designator -> {pads, socket}: what shows when the part is out
var component_data := {}  # designator -> Dictionary from Rust

# Scene pieces
var camera: Camera3D
var cam_yaw := 0.0
var cam_pitch := -0.9
var cam_dist := 0.84
const CAM_TARGET_HOME := Vector3(-0.09, BOARD_TOP + 0.05, -0.08)
var cam_target := CAM_TARGET_HOME
const CAM_PITCH_TOP := -1.5  # steepest view, just short of straight down
const CAM_DIST_MIN := 0.12
const CAM_DIST_MAX := 2.2
const FOCUS_TIME := 0.35  # seconds for the double-click glide
var _focus_tween: Tween
const PAN_KEY_SPEED := 0.6  # fraction of the camera distance per second
var tv_screen: MeshInstance3D
var tv_label: Label3D
var tv_node: Node3D
var power_led: MeshInstance3D
var led_home := Vector3.ZERO  # its place while the case is off
var board_root: Node3D

# Part in hand: close-up view in its own little world, rotated with the mouse.
var hand_view: SubViewportContainer
var hand_root: Node3D  # the model of the part being inspected
var hand_cam: Camera3D
var hand_dist := 0.1
var hand_part := ""
const DIP_REST := 0.00485  # centre of a DIP model over the tips of its legs
var table_parts := {}  # designator -> {node, body, spot, label}: parts out of the board
const MAT := Vector2(0.5, 0.34)  # the ESD mat
# Where parts out of the board land (x, z in metres): behind it, then the
# whole back of the table.
const TABLE_BEHIND := Rect2(-0.3, -0.24, 0.52, 0.145)
const TABLE_BACK := Rect2(-0.62, -0.42, 1.2, 0.325)
const TV_POS := Vector3(0.0, 0.04, -0.38)

# Random job ("New Repair"): the case id and title stay hidden until fixed.
var job_hidden := false
var job_number := 0

# UI
var ui := {}
var settings_path := "user://settings.cfg"
var save_path := "user://progress.cfg"
const SaveGame = preload("res://scripts/save_game.gd")
var progress := SaveGame.new()

var _noise_t := 0.0
var _emu_t := 0.0
var _tv_judge_t := 0.0
var tv_texture: ImageTexture
## Preloaded, not class_name: works without an editor import (global class cache).
const PartTextures = preload("res://scripts/part_textures.gd")
var part_textures := PartTextures.new()
const BoardModel = preload("res://scripts/board_model.gd")
## Bare board from the KiCad replica (outline, pads, legs, joints); empty =
## plain box and the old placeholder pads.
var board_model := BoardModel.new()
var offboard_root: Node3D  # PSU and power LED: they stay when the board turns over
var board_flipped := false
var board_lift := 0.0  # tallest part: how far the turned board rests above the mat
var hovered_pin := -1
var hovered_pad := ""
const BoardWear = preload("res://scripts/board_wear.gd")
const Cleaning = preload("res://scripts/cleaning.gd")
const RadialMenu = preload("res://scripts/radial_menu.gd")
const Connectors = preload("res://scripts/connectors.gd")
const Modulator = preload("res://scripts/modulator.gd")
const Probes = preload("res://scripts/probes.gd")
const Instruments = preload("res://scripts/instruments.gd")
const MeterFace = preload("res://scripts/meter_face.gd")
const C64Keys = preload("res://scripts/c64_keys.gd")
const SmellMap = preload("res://scripts/smell_map.gd")
const RomSettings = preload("res://scripts/rom_settings.gd")
const Cartridges = preload("res://scripts/cartridges.gd")
const CartridgeDialog = preload("res://scripts/cartridge_dialog.gd")
const Floppy = preload("res://scripts/floppy.gd")
const Phone = preload("res://scripts/phone.gd")
const Joystick = preload("res://scripts/joystick.gd")
const Datasette = preload("res://scripts/datasette.gd")
const Keyboard = preload("res://scripts/keyboard.gd")
const C64Case = preload("res://scripts/c64c_case.gd")
const Workspace = preload("res://scripts/workspace.gd")
const PowerCable = preload("res://scripts/power_cable.gd")
const Workshop = preload("res://scripts/workshop.gd")
var workshop: Workshop  # the room: table, furniture, lamp
var case_id := ""  # the loaded case
var dirt_seed := 0  # rolled for every job that comes in (#145)
var dirt := {}  # see BoardWear.roll
var stains := {}  # designator -> stain node (soot, electrolyte) on the board
var _glance_t := 0.0
var photo_nodes := {}  # designator -> photo quad on top of the board part
const EMU_FRAME := 0.02  # one PAL frame, 50 Hz


func _ready() -> void:
	# Arrows and marks that Godot's own font lacks; browsers have no system fonts to fall back on.
	var symbols: Array[Font] = [load("res://fonts/symbols.ttf")]
	ThemeDB.fallback_font.fallbacks = symbols
	bench = RepairBench.new()
	_build_environment()
	_build_ui()
	_build_audio()
	get_viewport().size_changed.connect(_update_camera)
	get_viewport().size_changed.connect(func() -> void: _set_screen_zoom(screen_zoom))
	ui.panel.resized.connect(_update_camera)
	ui.tools_panel.resized.connect(_update_camera)
	_update_camera()
	workspace.load_from(settings_path)
	ui.settings.load_from(settings_path)
	progress.load_from(save_path)
	var ids: PackedStringArray = RepairBench.case_ids()
	for id in ids:
		ui.case_select.add_item(id)
		ui.case_select.set_item_metadata(-1, id)
	_show_stars()
	if _restore_job():
		_clear_fixed_spots()
	elif ids.size() > 0:
		_load_case(ids[0])
		_clear_fixed_spots()
	if OS.has_feature("web"):
		_show_in_page()


## The web page covers the game while it loads (web/shell.html). Uncover it once
## the first pictures are drawn, which takes long: shaders get compiled.
func _show_in_page() -> void:
	for i in 3:
		await RenderingServer.frame_post_draw
	JavaScriptBridge.eval("window.reprComdrReady && window.reprComdrReady()", true)


# ---------------------------------------------------------------- sound ----
# The machine's A/V socket into the TV speaker: what the SID plays reaches us
# only when the board's audio path works (the bench sends silence otherwise).
var audio_player: AudioStreamPlayer
var audio_playback: AudioStreamGeneratorPlayback


func _build_audio() -> void:
	var gen := AudioStreamGenerator.new()
	gen.mix_rate = RepairBench.audio_rate()
	gen.buffer_length = 0.25
	audio_player = AudioStreamPlayer.new()
	audio_player.stream = gen
	# The web's default plays ready-made samples only; this sound is generated.
	audio_player.playback_type = AudioServer.PLAYBACK_TYPE_STREAM
	add_child(audio_player)
	_set_volume(volume)
	audio_player.play()
	audio_playback = audio_player.get_stream_playback()


# The TV's volume knob: 1 = the samples as they are.
const VOLUME_STEP := 0.1
var volume := 0.5
var muted := false


func _set_volume(to: float) -> void:
	volume = clampf(snappedf(to, VOLUME_STEP), 0.0, 1.0)
	audio_player.volume_db = -80.0 if muted or volume == 0.0 else linear_to_db(volume)


## Hand the sound of the last emulated frames to the speaker.
func _push_audio() -> int:
	var samples: PackedFloat32Array = bench.take_audio()
	if audio_playback == null:
		return samples.size()
	var n := mini(samples.size(), audio_playback.get_frames_available())
	var frames := PackedVector2Array()
	frames.resize(n)
	var start := samples.size() - n  # if behind, drop the oldest
	for i in n:
		var v := samples[start + i]
		frames[i] = Vector2(v, v)
	audio_playback.push_buffer(frames)
	return samples.size()


# ---------------------------------------------------------------- scene ----

func _build_environment() -> void:
	Workshop.room_light(self)
	workshop = Workshop.new()
	add_child(workshop)

	camera = Camera3D.new()
	camera.fov = 50
	add_child(camera)
	_update_camera()

	# ESD mat under the board
	_box(self, Vector3(MAT.x, 0.002, MAT.y), Vector3(0, 0.041, 0), Color(0.15, 0.3, 0.45))

	_build_tv()

	board_root = Node3D.new()
	add_child(board_root)
	offboard_root = Node3D.new()
	add_child(offboard_root)
	probe_root = Node3D.new()
	add_child(probe_root)
	_build_instruments()


func _build_tv() -> void:
	var tv := Node3D.new()
	tv.position = TV_POS
	add_child(tv)
	tv_node = tv
	Instruments._pick(tv, "tv", Vector3(0.36, 0.28, 0.25), 0.14)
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
	for c in board_root.get_children() + offboard_root.get_children():
		c.get_parent().remove_child(c)  # names (Copper, Dirt) free at once
		c.queue_free()
	component_nodes.clear()
	photo_nodes.clear()
	footprint_nodes.clear()
	for d in component_data:
		if component_data[d].inside != "":
			board_model.footprints.erase(d)  # those pads are not on the main board
	component_data.clear()
	stains.clear()
	cleaning = Cleaning.new(bench.board_size_mm())
	dirt = BoardWear.roll(dirt_seed, bench.board_size_mm())
	_show_clean_state()
	smell_map = null
	_show_smells()
	table_parts.clear()  # their nodes went with offboard_root
	_unhook_all()
	hovered = ""

	var size_mm: Vector2 = bench.board_size_mm()
	var origin := Vector3(-size_mm.x * MM / 2.0, BOARD_TOP, -size_mm.y * MM / 2.0)
	var model: bool = board_model.loaded()
	var board_tex: Texture2D = null
	board_lift = 0.0
	if model:
		# The photo's rectangles no longer match the replica's positions.
		board_root.add_child(board_model.board_mesh(Vector3(origin.x, 0, origin.z), MM,
			BOARD_TOP + 0.0016, Color(0.07, 0.26, 0.13)))
		board_root.add_child(board_model.pads_node(Vector3(origin.x, 0, origin.z), MM, BOARD_TOP + 0.0016))
		var cu: Node3D = board_model.copper_node(Vector3(origin.x, 0, origin.z), MM, BOARD_TOP + 0.0016)
		if cu != null:
			board_root.add_child(cu)
		var o0 := Vector3(origin.x, 0, origin.z)
		board_root.add_child(BoardWear.dirt_node(
			board_model.face_mesh(o0, MM, BOARD_TOP + 0.0016 + BoardWear.LIFT),
			board_model.face_mesh(o0, MM, BOARD_TOP - BoardWear.LIFT),
			dirt, size_mm.x / size_mm.y, cleaning))
		for i in dirt.spills.size():
			var s: Dictionary = dirt.spills[i]
			board_root.add_child(BoardWear.stain_node(s.kind,
				o0 + Vector3(s.at.x * MM, BOARD_TOP + 0.0016, s.at.y * MM), Vector2(s.size, s.size) * MM,
				dirt_seed + i, cleaning))
		part_dust = BoardWear.part_material(dirt, size_mm.x / size_mm.y, cleaning)
	else:
		_box(board_root, Vector3(size_mm.x * MM, 0.0016, size_mm.y * MM),
			Vector3(0, BOARD_TOP + 0.0008, 0), Color(0.1, 0.35, 0.18))
		board_tex = part_textures.board_texture()
		if board_tex != null:
			board_root.add_child(PartTextures.top_quad(board_tex, size_mm * MM, BOARD_TOP + 0.0016, 0.0))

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
		if d.begins_with("VR"):
			h = 0.012
		var cap := PartTextures.electrolytic(c, MM) if PartTextures.is_electrolytic(c) else {}
		if not cap.is_empty():
			h = cap.height
		var conn := {}
		if Connectors.handles(d):
			conn = Connectors.build(d, sz, board_model.pad_offsets(d, pos + sz / 2.0), MM)
			h = conn.height
		elif c.inside != "":
			conn = Modulator.part(c, MM)
			h = conn.height
			if model:
				board_model.footprints[d] = Modulator.footprint(c)
		elif d == "KB1":
			conn = Keyboard.build(d, sz * MM, KEYBOARD_DROP)
			h = conn.height
			key_nodes = conn.keys
		var center := origin + Vector3((pos.x + sz.x / 2.0) * MM, 0.0016 + h / 2.0,
			(pos.y + sz.y / 2.0) * MM)
		# One node per part place: the body comes and goes, the place stays
		# clickable and labelled.
		var place := Node3D.new()
		place.position = Vector3(center.x, BOARD_TOP + 0.0016, center.z)
		var off_board: bool = c.get("off_board", false)
		(offboard_root if off_board else board_root).add_child(place)
		if not off_board:
			board_lift = maxf(board_lift, h)
		var mi: MeshInstance3D
		if not conn.is_empty():
			mi = conn.body
			if d == "KB1":
				keyboard_home = place.transform
			place.add_child(mi)
			mi.set_meta("pick", conn.get("pick", AABB()))
			if conn.has("clips"):
				place.add_child(conn.clips)
		elif cap.is_empty():
			mi = _box(place, Vector3(sz.x * MM, h, sz.y * MM), Vector3(0, h / 2.0, 0), col)
		else:
			mi = cap.body
			mi.position = Vector3(0, h / 2.0, 0)
			place.add_child(mi)
		mi.set_meta("designator", d)
		component_nodes[d] = mi
		if model and not off_board and d != "F1" and c.inside == "":  # the fuse is clear glass
			_dust(mi)
		var tex := part_textures.texture_for(c)
		var q: MeshInstance3D = null
		if not cap.is_empty():
			q = cap.top  # drawn can: same with or without photos
		elif not conn.is_empty():
			pass  # drawn from all sides
		elif tex != null:
			q = PartTextures.top_quad(tex, Vector2(sz.x, sz.y) * MM, h / 2.0,
				part_textures.rotation_for(d, sz))
		elif board_tex != null and not c.get("off_board", false) and not c.get("unreadable", false):
			# Its top as the board photo shows it.
			q = PartTextures.board_quad(board_tex, pos, sz, size_mm, MM, h / 2.0)
		if q != null:
			q.visible = not thermal_on
			if q.get_parent() == null:
				mi.add_child(q)
			if model and not off_board:
				_dust(q)
			photo_nodes[d] = q
		# Empty holes after desoldering, or a socket once one is fitted. With
		# the board model the real pads and holes are always there; "pads"
		# only marks the empty place then.
		var pads: MeshInstance3D
		if model:
			pads = MeshInstance3D.new()
			place.add_child(pads)
		else:
			pads = _box(place, Vector3(sz.x * MM, 0.0004, sz.y * MM), Vector3(0, 0.0002, 0),
				Color(0.42, 0.41, 0.38))
		var sock := _box(place, Vector3(sz.x * MM, 0.003, sz.y * MM), Vector3(0, 0.0015, 0),
			Color(0.16, 0.16, 0.17))
		pads.visible = false
		sock.visible = false
		var leads: Node3D = board_model.leads_node(d, place.position, origin, MM, h) if model else Node3D.new()
		place.add_child(leads)
		footprint_nodes[d] = {"pads": pads, "socket": sock, "leads": leads}

		var body := StaticBody3D.new()
		body.set_meta("designator", d)
		body.position = Vector3(0, h / 2.0, 0)
		var shape := CollisionShape3D.new()
		var bs := BoxShape3D.new()
		bs.size = Vector3(sz.x * MM, h, sz.y * MM)
		shape.shape = bs
		if not conn.is_empty():
			bs.size = conn.pick.size
			body.position = conn.pick.get_center()
		body.add_child(shape)
		place.add_child(body)

		var label := Label3D.new()
		label.text = d
		label.pixel_size = 0.00025
		label.font_size = 48
		label.rotation_degrees = Vector3(-90, 0, 0)
		label.position = Vector3(0, h + 0.0005, 0)
		label.modulate = Color(0.9, 0.9, 0.9)
		if model:
			# Silkscreen size, beside the part like on the real board.
			label.pixel_size = 0.00009
			label.outline_size = 4
			label.position = Vector3(0, 0.0003, (sz.y / 2.0 + 1.2) * MM) if sz.x >= sz.y \
				else Vector3((sz.x / 2.0 + 1.2) * MM, 0.0003, 0)
			if d == "CN6":
				label.position.z += 0.0095  # in front of its two rows of legs
			elif not conn.is_empty() and pos.x + sz.x > size_mm.x - 5.0:
				label.position.x *= -1.0  # ports on the right edge: inboard
			if c.inside != "":
				# Close together in the can: small, without the "M1-".
				label.text = d.trim_prefix("M1-")
				label.pixel_size = 0.00004
				label.position = Vector3(0, (Modulator.PCB + 0.2) * MM, (sz.y / 2.0 + 0.8) * MM)
			if sz.x < sz.y:
				label.rotation_degrees = Vector3(-90, 90, 0)
		elif (photo_nodes.has(d) or not cap.is_empty()) and board_tex != null:
			# The board photo has its own silkscreen; hovering names the part.
			label.visible = false
		elif photo_nodes.has(d):
			# Like silkscreen: next to the part, so the photo stays readable.
			label.position = Vector3(0, 0.0003, (sz.y / 2.0 + 1.5) * MM) if sz.x >= sz.y \
				else Vector3((sz.x / 2.0 + 1.5) * MM, 0.0003, 0)
			if sz.x < sz.y:
				label.rotation_degrees = Vector3(-90, 90, 0)
		place.add_child(label)
		_show_place(d)

	# Power LED at the front right of the case area
	power_led = MeshInstance3D.new()
	var s := SphereMesh.new()
	s.radius = 0.004
	s.height = 0.008
	power_led.mesh = s
	power_led.position = origin + Vector3(size_mm.x * MM - 0.02, 0.006, size_mm.y * MM + 0.01)
	led_home = power_led.position
	offboard_root.add_child(power_led)

	if model:
		board_model.pick_bodies(board_root, Vector3(origin.x, 0, origin.z), MM, BOARD_TOP + 0.0016,
			component_data)
	_show_lid()
	for d in ["PSU", "KB1"]:
		if component_nodes.has(d):
			item_home[d] = component_nodes[d].get_parent().position
	if item_home.has("KB1"):
		keyboard_home.origin = _spot("KB1")
	_set_case(false, false)
	_place_board()
	_place_keyboard_cable()
	_place_power_cable()
	_update_stains()


# #133: the RF modulator with its lid on or off. The parts in it are always
# there; under the lid they are hidden and no click reaches them.

func _covered(d: String) -> bool:
	return component_data[d].inside != "" and (board_flipped or not bench.lid_off())


func _show_lid() -> void:
	if not component_nodes.has("M1"):
		return
	var place: Node3D = component_nodes.M1.get_parent()
	var open: bool = bench.lid_off()
	var sz: Vector2 = component_data.M1.size_mm
	if open and not place.has_node("Tray"):
		var tray := Modulator.tray(sz, component_data.values().filter(func(c): return c.inside == "M1"),
			component_data.M1.pos_mm + sz / 2.0, MM)
		tray.name = "Tray"
		place.add_child(tray)
	if place.has_node("Tray"):
		place.get_node("Tray").visible = open
	var board: bool = bench.alternative("M1") != ""
	if board and not place.has_node("AvBoard"):
		var av := Modulator.av_board(sz, MM)
		av.name = "AvBoard"
		place.add_child(av)
	if place.has_node("AvBoard"):
		place.get_node("AvBoard").visible = board
	component_nodes.M1.visible = not open and not board
	for body in board_root.find_children("*", "StaticBody3D", true, false):
		var d: String = body.get_meta("designator", "")
		if not component_data.has(d):
			continue
		if component_data[d].inside != "":
			body.collision_layer = 0 if _covered(d) else 1
			component_nodes[d].get_parent().visible = open
		elif d == "M1" and not body.has_meta("pin"):
			var pick: AABB = component_nodes.M1.get_meta("pick")
			if board:
				pick = AABB(Vector3(-sz.x / 2.0 + 3.0, 0, sz.y / 2.0 - 15.0) * MM, Vector3(sz.x - 6.0, 5.0, 14.0) * MM)
			elif open:
				pick = Modulator.tray_pick(sz, MM)
			body.get_child(0).shape.size = pick.size
			body.position = pick.get_center()


func _on_lid(off: bool) -> void:
	var err: String = bench.set_lid(off)
	if err != "":
		ui.log.text = err
		return
	if not off:
		for d in component_data:
			if component_data[d].inside != "":
				_unhook_part(d)
		if selected != "" and _covered(selected):
			_select("M1")
	_show_lid()
	ui.log.text = "The lid is off: the amplifier for the TV signal is in here." if off else "The lid is back on."
	_refresh()


## The coat of dust on a part's body and everything built onto it.
func _dust(node: Node) -> void:
	if node is MeshInstance3D:
		node.material_overlay = part_dust
	for c in node.get_children():
		_dust(c)


## Paint what the bench says is visible at a glance: soot stays on the board
## once a part has cooked; electrolyte goes with the leaking capacitor.
func _update_stains() -> void:
	if component_nodes.has("F1"):
		Connectors.show_blown(component_nodes["F1"], bench.is_blown_fuse("F1"))
	if not board_model.loaded():
		return
	var now: Dictionary = bench.glance()
	for d in stains.keys():
		if stains[d].get_meta("kind") == "residue" and not now.has(d):
			stains[d].queue_free()
			stains.erase(d)
	for d in now:
		if stains.has(d) or not component_nodes.has(d):
			continue
		var place: Node3D = component_nodes[d].get_parent()
		var st := BoardWear.stain_node(now[d], place.position, component_data[d].size_mm * MM,
			(case_id + d).hash(), cleaning)
		cleaning.new_stain(_board_mm(place.position), maxf(component_data[d].size_mm.x, component_data[d].size_mm.y))
		board_root.add_child(st)
		stains[d] = st


## Board side up (component side) or turned over to the solder side; it then
## rests on its tallest parts.
func _place_board() -> void:
	if board_flipped:
		var pivot := BOARD_TOP + 0.0008
		board_root.basis = Basis(Vector3.RIGHT, PI)
		board_root.position = Vector3(0, 2.0 * pivot + board_lift, 0)
	else:
		board_root.transform = Transform3D.IDENTITY
	if part_dust != null:
		part_dust.set_shader_parameter("to_board", board_root.transform.affine_inverse())


func _on_flip(on: bool) -> void:
	if on and case_closed:
		ui.flip.set_pressed_no_signal(false)
		ui.log.text = "Take the case off first."
		return
	board_flipped = on
	_show_lid()
	_place_board()
	_place_probes()
	_place_leads()
	_place_drive_cable()
	_place_deck_cable()
	_place_joystick_cable()
	_place_keyboard_cable()
	_place_power_cable()


## #134: a chip's place with a modern part in it is a small coloured board.
const ALTERNATIVE_COLORS := {"U9": Color(0.03, 0.22, 0.42), "U7": Color(0.05, 0.3, 0.12), "U4": Color(0.32, 0.04, 0.06)}


func _show_alternative(d: String) -> void:
	if not ALTERNATIVE_COLORS.has(d):
		return
	var other: bool = bench.alternative(d) != ""
	var m: StandardMaterial3D = component_nodes[d].material_override
	if not m.has_meta("chip_color"):
		m.set_meta("chip_color", m.get_meta("base_color", m.albedo_color))
	m.albedo_color = ALTERNATIVE_COLORS[d] if other else m.get_meta("chip_color")
	m.set_meta("base_color", m.albedo_color)
	if photo_nodes.has(d):
		photo_nodes[d].visible = not other and not thermal_on


func _alternatives_menu(pos: Vector2, d: String) -> void:
	var items: Array[Dictionary] = []
	for a in bench.alternatives(d):
		items.append(RadialMenu.item(a.name, a.cost, a.about, _on_alternative.bind(d, a),
			"Switch the power off first." if bench.is_powered() else ""))
	_show_menu(pos, d + ": something else instead", items)


func _on_alternative(d: String, a: Dictionary) -> void:
	var err: String = bench.fit_alternative(d, a.id)
	if err != "":
		ui.log.text = err
		return
	ui.log.text = "%s is in the place of %s. %s" % [a.name, d, a.about]
	if d == "M1":
		for part in component_data:
			if component_data[part].inside != "":
				_unhook_part(part)
				_show_place(part)
	_select(d)
	_after_part_change(d)
	if d == "M1":
		_show_lid()


## Show the part, its empty holes, or its socket, as the bench says.
func _show_place(d: String) -> void:
	if not component_nodes.has(d):
		return
	var out: bool = bench.is_removed(d)
	var sock: bool = bench.is_socketed(d)
	var off: bool = component_data[d].get("off_board", false)
	component_nodes[d].visible = not out or off  # an unplugged brick stays there
	_show_alternative(d)
	_sync_table(d)
	footprint_nodes[d].socket.visible = sock and not off
	footprint_nodes[d].leads.visible = not out or d == "F1"  # the clips stay soldered in
	var pads: MeshInstance3D = footprint_nodes[d].pads
	pads.visible = out and not sock and not off
	if pads.visible and pads.get_child_count() == 0 and not board_model.loaded():
		# Drawn once, the first time the part comes out.
		var sz: Vector2 = component_data[d].size_mm
		pads.add_child(PartTextures.top_quad(
			PartTextures.footprint_texture(sz, component_data[d].get("leads", 0)),
			sz * MM, 0.0002, 90.0 if sz.y > sz.x else 0.0))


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
	camera.h_offset = _view_center_offset()
	workshop.look_from(camera.global_position, cam_target)


## Sideways camera shift (camera-local X, metres at the target distance) that
## puts cam_target in the middle of the part of the window not covered by the
## left panel instead of the middle of the whole window (#23).
func _view_center_offset() -> float:
	var vp := get_viewport()
	if vp == null or not ui.has("panel"):
		return 0.0
	var view: Vector2 = vp.get_visible_rect().size
	var covered: float = ui.panel.size.x if ui.panel.visible else 0.0
	if ui.has("tools_panel") and ui.tools_panel.visible:
		covered -= ui.tools_panel.size.x
	if view.y <= 0.0 or is_zero_approx(covered):
		return 0.0
	# fov is vertical (KEEP_HEIGHT): metres per canvas unit at cam_dist.
	var per_unit := 2.0 * cam_dist * tan(deg_to_rad(camera.fov) * 0.5) / view.y
	return -0.5 * covered * per_unit


# ------------------------------------------------------------------- UI ----
# Left panel, top to bottom in the order of a repair: the job (customer story
# and effort budget), the machine (power and visible symptoms), the selected
# part (documentation, replacement), the instruments, and the work log.

const PANEL_W := 400
const ACCENT := Color("e0a040")
const KIND_TAG := {
	"datasheet": "DATASHEET", "reference": "REF", "schematic": "SCHEMATIC",
	"manual": "MANUAL", "measurements": "SCOPE",
}

var costs := {}
var readings: Array[String] = []


func _build_ui() -> void:
	costs = RepairBench.action_costs()
	var layer := CanvasLayer.new()
	add_child(layer)
	var bg := PanelContainer.new()
	bg.anchor_bottom = 1.0
	bg.offset_right = PANEL_W + 16
	var sb := StyleBoxFlat.new()
	sb.bg_color = Color(0.08, 0.08, 0.1, 0.92)
	sb.set_content_margin_all(8)
	bg.add_theme_stylebox_override("panel", sb)
	layer.add_child(bg)
	ui.panel = bg
	var scroll := ScrollContainer.new()
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	bg.add_child(scroll)
	var v := VBoxContainer.new()
	v.custom_minimum_size = Vector2(PANEL_W, 0)
	v.add_theme_constant_override("separation", 8)
	scroll.add_child(v)

	# 1. Job
	var job := _section(v, "JOB")
	var new_row := HBoxContainer.new()
	job.add_child(new_row)
	ui.difficulty = OptionButton.new()
	var names: PackedStringArray = RepairBench.difficulty_names()
	for i in names.size():
		ui.difficulty.add_item("%d %s" % [i + 1, names[i]], i + 1)
	ui.difficulty.tooltip_text = "Difficulty of the next random job."
	ui.difficulty.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	new_row.add_child(ui.difficulty)
	ui.new_repair = Button.new()
	ui.new_repair.text = "New Repair"
	ui.new_repair.tooltip_text = ("A random job of the chosen difficulty. You only get the "
		+ "customer's story; the fault is revealed when the machine is fixed.")
	ui.new_repair.pressed.connect(_on_new_repair)
	new_row.add_child(ui.new_repair)
	ui.case_select = OptionButton.new()
	ui.case_select.tooltip_text = "Pick a known case (practice)."
	ui.case_select.item_selected.connect(func(i): _load_case(ui.case_select.get_item_metadata(i)))
	job.add_child(ui.case_select)
	ui.solved = _label(job, "")
	ui.solved.tooltip_text = "Your progress and the job on the bench are saved as you work."
	ui.solved.mouse_filter = Control.MOUSE_FILTER_STOP
	ui.solved.add_theme_color_override("font_color", Color(0.6, 0.6, 0.6))
	ui.title = _label(job, "", 20)
	ui.customer = _wrap(_label(job, ""))
	ui.customer.add_theme_color_override("font_color", Color(0.8, 0.8, 0.75))
	ui.effort_bar = ProgressBar.new()
	ui.effort_bar.show_percentage = false
	ui.effort_bar.custom_minimum_size = Vector2(0, 10)
	job.add_child(ui.effort_bar)
	ui.effort = _label(job, "")
	ui.effort.tooltip_text = ("Every action costs effort points (1 point = about a minute "
		+ "at the bench).\nThe budget is generous: about twice what a careful technician "
		+ "needs.\nGoing over budget never fails the job, it only lowers the rating:\n"
		+ "3 stars within 60 % of the budget, 2 within budget, 1 over budget.\n"
		+ "Reading documentation is free.")
	ui.effort.mouse_filter = Control.MOUSE_FILTER_STOP

	# 2. Machine
	var machine := _section(v, "MACHINE")
	ui.power = Button.new()
	ui.power.toggle_mode = true
	ui.power.text = "Power: OFF"
	ui.power.toggled.connect(_on_power)
	machine.add_child(ui.power)
	ui.wait = Button.new()
	ui.wait.text = "Wait 30 s  ·1"
	ui.wait.tooltip_text = "Let half a minute pass: parts warm up (power on) or cool down (off)."
	ui.wait.pressed.connect(_on_wait)
	machine.add_child(ui.wait)
	var sym := GridContainer.new()
	sym.columns = 2
	machine.add_child(sym)
	_label(sym, "TV")
	ui.sym_tv = _label(sym, "")
	_label(sym, "Sound")
	ui.sym_audio = _label(sym, "")
	_label(sym, "Power LED")
	ui.sym_led = _label(sym, "")
	_label(sym, "Keyboard")
	ui.sym_kbd = _label(sym, "")
	_label(sym, "Disk drive")
	ui.sym_disk = _label(sym, "")
	_label(sym, "Tape motor")
	ui.sym_tape = _label(sym, "")

	# 3. Selected part
	var part := _section(v, "PART")
	ui.selected = _wrap(_label(part, "Click a part on the board.", 18))
	ui.verified = _wrap(_label(part, ""))
	ui.docs_box = VBoxContainer.new()
	ui.docs_box.add_theme_constant_override("separation", 0)
	part.add_child(ui.docs_box)
	_label(part, "Right click a part, a pin or the board: what you can do with it.", 12) \
		.add_theme_color_override("font_color", Color(0.6, 0.6, 0.6))

	# 4. Instruments
	var meas := _section(v, "INSTRUMENTS")
	ui.pin_select = OptionButton.new()
	ui.pin_select.fit_to_longest_item = false
	ui.pin_select.item_selected.connect(func(i: int) -> void:
		_pin_chosen(ui.pin_select.get_item_id(i)))
	meas.add_child(ui.pin_select)
	# Black probe: on GND unless clipped to a pin, for Ω and diode readings
	# between two points (red = the selected pin).
	ui.black = _label(meas, "")
	_show_black()
	_label(meas, "Use an instrument on the table.").add_theme_color_override("font_color", Color(0.6, 0.6, 0.6))
	ui.reading = _label(meas, "—", 22)
	ui.reading.add_theme_color_override("font_color", Color("9fe870"))
	ui.history = _wrap(_label(meas, ""))
	ui.history.add_theme_color_override("font_color", Color(0.6, 0.6, 0.6))

	# 5. Work log
	var work := _section(v, "WORK LOG")
	ui.log = _wrap(_label(work, ""))
	ui.log.add_theme_color_override("font_color", ACCENT)
	ui.worklog = _wrap(_label(work, ""))
	ui.worklog.add_theme_color_override("font_color", Color(0.7, 0.7, 0.7))

	# 6. Board documentation
	ui.board_docs = _section(v, "BOARD DOCUMENTATION")

	var help := _label(layer, ("Click: select   Drag: move view or thing   WASD: move   "
		+ "Right click: actions   Right drag: orbit   Wheel: zoom   Home: reset"))
	help.anchor_top = 1.0
	help.anchor_bottom = 1.0
	help.offset_top = -28
	help.offset_left = PANEL_W + 32

	_build_tools_panel(layer)
	_build_screen_panel(layer)
	_build_loupe(layer)
	for name in TOOL_SPOTS:
		if name != "nose":
			_tool_state(name).toggled.connect(func(_on: bool) -> void: _show_tools())
	_build_scope_panel(layer)
	_build_meter_panel(layer)
	_build_phone_panel(layer)
	ui.menu = RadialMenu.new()
	ui.menu.choosing.connect(_menu_start)
	ui.menu.chosen.connect(_menu_done)
	ui.menu_result = _label(layer, "")
	ui.menu_result.mouse_filter = Control.MOUSE_FILTER_IGNORE
	ui.menu_result.visible = false
	ui.hover_label = Label.new()
	ui.hover_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var hsb := StyleBoxFlat.new()
	hsb.bg_color = Color(0.08, 0.08, 0.1, 0.85)
	hsb.set_corner_radius_all(3)
	hsb.set_content_margin_all(4)
	ui.hover_label.add_theme_stylebox_override("normal", hsb)
	ui.menu_result.add_theme_stylebox_override("normal", hsb)
	ui.hover_label.visible = false
	layer.add_child(ui.hover_label)
	# What the tool in use has to say, bottom left over the scene.
	var notes := VBoxContainer.new()
	notes.mouse_filter = Control.MOUSE_FILTER_IGNORE
	notes.set_anchors_preset(Control.PRESET_BOTTOM_LEFT)
	notes.grow_vertical = Control.GROW_DIRECTION_BEGIN
	notes.position = Vector2(PANEL_W + 40, -48)
	layer.add_child(notes)
	ui.clean_state = _label(notes, "")
	ui.clean_state.add_theme_stylebox_override("normal", hsb)
	ui.clean_state.visible = false
	ui.smells = RichTextLabel.new()
	ui.smells.bbcode_enabled = true
	ui.smells.fit_content = true
	ui.smells.autowrap_mode = TextServer.AUTOWRAP_OFF
	ui.smells.mouse_filter = Control.MOUSE_FILTER_IGNORE
	ui.smells.add_theme_stylebox_override("normal", hsb)
	ui.smells.visible = false
	notes.add_child(ui.smells)
	ui.typing_note = _label(notes, "You are typing on the C64. Escape: stop.")
	ui.typing_note.add_theme_stylebox_override("normal", hsb)
	ui.typing_note.visible = false
	ui.stick_note = _label(notes, "The joystick is in your hand: %s. Escape: let go." % JOYSTICK_KEYS)
	ui.stick_note.add_theme_stylebox_override("normal", hsb)
	ui.stick_note.visible = false
	_build_hand_view(layer)
	ui.settings = RomSettings.new()
	layer.add_child(ui.settings)
	_add_window(ui.settings)
	ui.settings.changed.connect(_on_roms_changed)
	ui.settings.workspace_reset.connect(_reset_workspace)
	ui.cart_dialog = CartridgeDialog.new()
	layer.add_child(ui.cart_dialog)
	ui.cart_dialog.file_chosen.connect(_plug_cart_file)
	ui.cart_dialog.ours_chosen.connect(func(kind: String) -> void:
		ui.cart_dialog.hide()
		_on_cart(true, kind))
	ui.cart_dialog.folder_wanted.connect(ui.settings.choose_carts)
	ui.cart_dialog.visibility_changed.connect(_show_typing)
	ui.settings.carts_changed.connect(func(problem: String) -> void:
		if ui.cart_dialog.visible:
			ui.cart_dialog.set_folder(ui.settings.carts_folder())
			if problem != "":
				ui.cart_dialog.show_problem(problem))
	layer.add_child(ui.menu)  # over everything


# --------------------------------------------------------- part in hand ----
# A removed part is held up to the light: its own small 3D world in a panel
# on the right. Left drag rotates it, the wheel brings it closer.

# ---------------------------------------------------------------- tools ----
# Right panel: every tool the game has, also the ones a job does not need, so
# the player picks the right one instead of being told which. The multimeter,
# the scope, the logic probe and the hand tools lie on the table instead (#79):
# the groups in ON_TABLE have no buttons to see, only their on/off state.
# Tools that are not in the game yet are listed greyed out.
const TOOLS_W := 180
const TOOL_GROUPS := [
	["SENSES", [["Touch", "touch", "measure"], ["nose", "", ""], ["magnifier", "", ""]]],
	["CAMERAS", [["thermal", "", ""]]],
	["CLEANING", [["cleaning", "", ""]]],
	["CARTRIDGES", [["cart", "", ""], ["harness", "", ""]]],
	["VIEW", [["screen_panel", "", ""], ["type", "", ""], ["flip", "", ""], ["settings", "", ""]]],
]


const ON_TABLE := ["SENSES", "CAMERAS", "CLEANING"]


func _build_tools_panel(layer: CanvasLayer) -> void:
	var bg := PanelContainer.new()
	bg.anchor_left = 1.0
	bg.anchor_right = 1.0
	bg.anchor_bottom = 1.0
	bg.offset_left = -TOOLS_W - 16
	var sb := StyleBoxFlat.new()
	sb.bg_color = Color(0.08, 0.08, 0.1, 0.92)
	sb.set_content_margin_all(8)
	bg.add_theme_stylebox_override("panel", sb)
	layer.add_child(bg)
	ui.tools_panel = bg
	var scroll := ScrollContainer.new()
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	bg.add_child(scroll)
	var v := VBoxContainer.new()
	v.custom_minimum_size = Vector2(TOOLS_W, 0)
	v.add_theme_constant_override("separation", 8)
	scroll.add_child(v)
	ui.tool_buttons = {}
	for g in TOOL_GROUPS:
		var box: Control = _section(v, g[0]) if not g[0] in ON_TABLE else VBoxContainer.new()
		if g[0] in ON_TABLE:
			box.visible = false
			v.add_child(box)
		for t in g[1]:
			if t[0] == "harness":
				ui.harness = Button.new()
				ui.harness.toggle_mode = true
				ui.harness.size_flags_horizontal = Control.SIZE_EXPAND_FILL
				ui.harness.tooltip_text = ("Our loopback plugs for the keyboard connector and the user port.\n"
					+ "With the diag cart the port tests run (rows KEYBOARD / USER PORT).\n"
					+ "Plug it in with the machine off. %d effort point(s)." % costs.get("cartridge", 0))
				ui.harness.toggled.connect(_on_harness)
				box.add_child(ui.harness)
				ui.tool_buttons["Test harness"] = ui.harness
				continue
			if t[0] == "cleaning":
				_build_cleaning_buttons(box)
				continue
			if t[0] == "magnifier":
				ui.magnifier = Button.new()
				ui.magnifier.toggle_mode = true
				ui.magnifier.text = "Magnifier  ·%d" % costs.get("measure", 1)
				ui.magnifier.size_flags_horizontal = Control.SIZE_EXPAND_FILL
				ui.magnifier.tooltip_text = ("A loupe follows the mouse. Click a part to look for visible\n"
					+ "damage: cracked joints, bulging capacitors, scorch marks.")
				ui.magnifier.toggled.connect(_on_magnifier)
				box.add_child(ui.magnifier)
				ui.tool_buttons["Magnifier"] = ui.magnifier
				continue
			if t[0] == "screen_panel":
				ui.screen_toggle = Button.new()
				ui.screen_toggle.toggle_mode = true
				ui.screen_toggle.text = "Screen panel (F9)"
				ui.screen_toggle.size_flags_horizontal = Control.SIZE_EXPAND_FILL
				ui.screen_toggle.tooltip_text = "A floating panel with the TV picture, straight on. Drag it by its title."
				ui.screen_toggle.toggled.connect(_show_screen_panel)
				box.add_child(ui.screen_toggle)
				continue
			if t[0] == "flip":
				ui.flip = Button.new()
				ui.flip.toggle_mode = true
				ui.flip.text = "Turn board over"
				ui.flip.size_flags_horizontal = Control.SIZE_EXPAND_FILL
				ui.flip.tooltip_text = ("Solder side up: the joints under every pin. Click a joint\n"
					+ "or a leg to pick that pin for the meters.")
				ui.flip.toggled.connect(_on_flip)
				box.add_child(ui.flip)
				continue
			if t[0] == "nose":
				var b := Button.new()
				b.text = "Nose  ·%d" % costs.get("measure", 1)
				b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
				b.tooltip_text = ("Lean over the board: for %d seconds clouds show where it smells\n"
					+ "and of what. To smell at one part, right click it.") % int(SmellMap.SECONDS)
				b.pressed.connect(_sniff_board)
				box.add_child(b)
				ui.tool_buttons["Nose"] = b
				continue
			if t[0] == "settings":
				var b := Button.new()
				b.text = "Settings"
				b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
				b.tooltip_text = "Your own ROM images, disk and folder with cartridges; put the things on the table back in place."
				b.pressed.connect(func() -> void: ui.settings.visible = true)
				box.add_child(b)
				continue
			if t[0] == "type":
				ui.type_toggle = Button.new()
				ui.type_toggle.toggle_mode = true
				ui.type_toggle.text = "Type on the C64 (F10)"
				ui.type_toggle.size_flags_horizontal = Control.SIZE_EXPAND_FILL
				ui.type_toggle.tooltip_text = ("Your keyboard becomes the C64 keyboard. Camera keys are off meanwhile.\n"
					+ "Tab: RUN/STOP   Page Up: RESTORE   Left Alt: C=   F1-F8: as on the C64\n"
					+ "F10 or Escape to stop.")
				ui.type_toggle.toggled.connect(_on_typing)
				box.add_child(ui.type_toggle)
				continue
			if t[0] == "thermal":
				ui.thermal = Button.new()
				ui.thermal.toggle_mode = true
				ui.thermal.text = "Thermal camera  ·%d" % costs.get("measure", 1)
				ui.thermal.size_flags_horizontal = Control.SIZE_EXPAND_FILL
				ui.thermal.tooltip_text = ("Colours every part by its temperature: blue cold, red hot,\n"
					+ "white too hot to touch. Parts warm up over seconds to a minute.")
				ui.thermal.toggled.connect(_on_thermal)
				box.add_child(ui.thermal)
				ui.tool_buttons["Thermal camera"] = ui.thermal
				continue
			if t[0] == "cart":
				ui.cart = _cart_button(box, "diag", "Diag cart",
					"Our own diagnostic cartridge (like a Dead Test): it runs on the\n"
					+ "board's real CPU without KERNAL ROM and tests RAM, colour RAM, CIAs,\n"
					+ "reads back the SID (OSC3/ENV3) and plays a sound test.")
				ui.own_cart = _cart_button(box, "own", "Own cart",
					"Your own cartridge: pick a .crt file from the folder chosen in Settings.")
				ui.sid_cart = _cart_button(box, "sid", "SID test cart",
					"Our own SID test program: a scale on every voice and waveform,\n"
					+ "then a volume sweep. Needs working RAM: run the diag cart first.")
				continue
			var b := Button.new()
			b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
			if t[1] == "":
				b.text = t[0]
				b.disabled = true
				b.tooltip_text = "Not in the game yet."
			else:
				b.text = "%s  ·%d" % [t[0], costs.get(t[2], 0)]
				b.tooltip_text = "Costs %d effort point(s) per reading." % costs.get(t[2], 0)
				b.pressed.connect(_measure.bind(t[1]))
			box.add_child(b)
			ui.tool_buttons[t[0]] = b


const HAND_W := 420


func _build_hand_view(layer: CanvasLayer) -> void:
	var panel := PanelContainer.new()
	panel.anchor_left = 1.0
	panel.anchor_right = 1.0
	panel.offset_left = -HAND_W - 16 - TOOLS_W - 24
	panel.offset_right = -TOOLS_W - 24
	panel.offset_top = 8
	var sb := StyleBoxFlat.new()
	sb.bg_color = Color(0.08, 0.08, 0.1, 0.92)
	sb.set_corner_radius_all(4)
	sb.set_content_margin_all(8)
	panel.add_theme_stylebox_override("panel", sb)
	layer.add_child(panel)
	var box := VBoxContainer.new()
	panel.add_child(box)
	ui.hand_title = _label(box, "", 16)
	ui.hand_title.clip_text = true
	ui.hand_title.custom_minimum_size = Vector2(HAND_W, 0)
	ui.hand_title.add_theme_color_override("font_color", ACCENT)
	hand_view = SubViewportContainer.new()
	hand_view.stretch = true
	hand_view.custom_minimum_size = Vector2(HAND_W, HAND_W * 0.75)
	hand_view.mouse_filter = Control.MOUSE_FILTER_STOP
	hand_view.gui_input.connect(_on_hand_input)
	box.add_child(hand_view)
	var down := Button.new()
	down.text = "Put it down on the table"
	down.pressed.connect(_show_in_hand.bind(""))
	box.add_child(down)
	var help := _label(box, "Left drag: turn the part   Wheel: closer / further")
	help.add_theme_color_override("font_color", Color(0.6, 0.6, 0.6))
	ui.hand_panel = panel

	var vp := SubViewport.new()
	vp.own_world_3d = true
	vp.msaa_3d = Viewport.MSAA_4X
	hand_view.add_child(vp)
	var env := WorldEnvironment.new()
	var e := Environment.new()
	e.background_mode = Environment.BG_COLOR
	e.background_color = Color(0.18, 0.18, 0.2)
	e.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	e.ambient_light_color = Color(0.6, 0.6, 0.65)
	e.ambient_light_energy = 0.5
	env.environment = e
	vp.add_child(env)
	var key := DirectionalLight3D.new()
	key.rotation_degrees = Vector3(-50, 35, 0)
	vp.add_child(key)
	var rim := DirectionalLight3D.new()
	rim.rotation_degrees = Vector3(-20, 200, 0)
	rim.light_energy = 0.4
	vp.add_child(rim)
	hand_cam = Camera3D.new()
	hand_cam.fov = 35
	vp.add_child(hand_cam)
	hand_root = Node3D.new()
	vp.add_child(hand_root)
	panel.visible = false
	_add_window(panel, ui.hand_title)


## Take a part from the table into the inspection view, or put it back down.
func _show_in_hand(d: String) -> void:
	if table_parts.has(hand_part):
		table_parts[hand_part].node.visible = true
	hand_part = d
	if table_parts.has(d):
		table_parts[d].node.visible = false
	ui.hand_panel.visible = d != ""
	for c in hand_root.get_children():
		c.queue_free()
	if d == "":
		return
	var c: Dictionary = component_data[d]
	ui.hand_title.text = "%s  %s  (in hand)" % [d, c_part(d)]
	var biggest: float = _part_model(hand_root, d).span
	# Top towards the viewer, slightly turned so the legs show.
	hand_root.rotation = Vector3(0.9, -0.35, 0)
	hand_dist = biggest * 1.5
	_update_hand_cam()


## The loose part, centred on `parent`: {body, span, rest}: its main mesh, its
## biggest dimension and how high its centre is when it lies on the table (m).
func _part_model(parent: Node3D, d: String) -> Dictionary:
	var c: Dictionary = component_data[d]
	var sz: Vector2 = c.size_mm
	var span := maxf(sz.x, sz.y) * MM
	if c.get("leads", 0) > 0:
		var other: bool = bench.alternative(d) != ""
		var chip := _build_dip_model(parent, c, null if other else _hand_top(c, span, minf(sz.x, sz.y) * MM))
		if other and ALTERNATIVE_COLORS.has(d):
			chip.material_override.albedo_color = ALTERNATIVE_COLORS[d]
		return {"body": chip, "span": span, "rest": DIP_REST}
	if c.inside != "":
		var small := Modulator.part(c, MM)
		parent.add_child(small.body)
		small.body.position.y -= small.height / 2.0
		return {"body": small.body, "span": maxf(span, small.height), "rest": small.height / 2.0}
	if Connectors.handles(d):
		var conn := Connectors.build(d, sz, [], MM)
		parent.add_child(conn.body)
		if conn.has("loose_rest"):
			conn.clips.free()  # they stay on the board
			conn.body.position = Vector3.ZERO
			Connectors.show_blown(conn.body, bench.is_blown_fuse(d))
			return {"body": conn.body, "span": span, "rest": conn.loose_rest}
		conn.body.position.y -= conn.height / 2.0
		return {"body": conn.body, "span": maxf(span, conn.height), "rest": conn.height / 2.0}
	if PartTextures.is_electrolytic(c):
		var cap := PartTextures.electrolytic(c, MM)
		parent.add_child(cap.body)
		return {"body": cap.body, "span": maxf(span, cap.height), "rest": cap.height / 2.0}
	var h := minf(sz.x, sz.y) * MM * 0.6
	var body := _box(parent, Vector3(sz.x * MM, h, sz.y * MM), Vector3.ZERO, Color(0.12, 0.12, 0.12))
	_marking(body, "%s\n%s" % [c_part(d), d], h / 2.0 + 0.0002, span)
	return {"body": body, "span": maxf(span, h), "rest": h / 2.0}


# ------------------------------------------------------- parts on the table ----
# A part that comes out of the board is laid down in front of it (#88), so
# several can be out at once. A click on it there takes it in hand.

## Keep the table in step with the bench for one part.
func _sync_table(d: String) -> void:
	var out: bool = bench.is_removed(d) and not component_data[d].get("off_board", false)
	if not out:
		if table_parts.has(d):
			table_parts[d].node.queue_free()
			table_parts.erase(d)
		return
	if table_parts.has(d):
		return
	var node := Node3D.new()
	var model := _part_model(node, d)
	var sz: Vector2 = component_data[d].size_mm * MM
	# Put down as it comes (#101): anywhere behind the board, at any angle.
	# DIP models have their long side along X.
	var size := Vector2(maxf(sz.x, sz.y), minf(sz.x, sz.y)) \
		if component_data[d].get("leads", 0) > 0 else sz
	node.rotation.y = randf_range(-PI, PI)
	var spot := _free_spot(size, node.rotation.y)
	var on_mat := Rect2(-MAT / 2.0, MAT).intersects(spot)
	var at := spot.get_center()
	node.position = Vector3(at.x, (0.042 if on_mat else 0.04) + model.rest, at.y)
	offboard_root.add_child(node)

	var body := StaticBody3D.new()
	body.set_meta("designator", d)
	body.set_meta("table", true)
	var shape := CollisionShape3D.new()
	var bs := BoxShape3D.new()
	# In the turned frame of the node; small parts get a finger-sized box.
	bs.size = Vector3(maxf(size.x, 0.008), model.rest * 2.0, maxf(size.y, 0.008))
	shape.shape = bs
	body.add_child(shape)
	node.add_child(body)

	var label := Label3D.new()
	label.text = d
	label.pixel_size = 0.00012
	label.font_size = 48
	label.outline_size = 6
	label.top_level = true
	label.rotation_degrees = Vector3(-90, 0, 0)
	label.position = Vector3(at.x, 0.0425, spot.end.y + 0.004)
	node.add_child(label)
	table_parts[d] = {"node": node, "body": model.body, "spot": spot, "label": label}


## A free place (x, z in metres) for a part of this size turned by `angle`:
## dropped at random behind the board, beside the TV when it gets crowded.
func _free_spot(size: Vector2, angle: float) -> Rect2:
	var turned := Vector2(size.x * absf(cos(angle)) + size.y * absf(sin(angle)),
		size.x * absf(sin(angle)) + size.y * absf(cos(angle)))
	var taken := _taken("")
	var r := Rect2(Vector2.ZERO, turned)
	for area in [TABLE_BEHIND, TABLE_BACK]:
		for i in 80:
			r.position = Vector2(randf_range(area.position.x, area.end.x - turned.x),
				randf_range(area.position.y, area.end.y - turned.y))
			# Room for the label and the fingers.
			if not taken.any(func(t: Rect2) -> bool: return t.grow(0.008).intersects(r)):
				return r
	return r  # full: on the pile


## The photo top for a part in hand (long side along X), or null: its own
## photo, else its rectangle of the board photo.
func _hand_top(c: Dictionary, length: float, width: float) -> MeshInstance3D:
	var y := 0.0035 / 2.0
	var tex := part_textures.texture_for(c)
	if tex != null:
		return PartTextures.top_quad(tex, Vector2(length, width), y, 0.0)
	var board_tex := part_textures.board_texture()
	if board_tex == null or c.get("off_board", false) or c.get("unreadable", false):
		return null
	var sz: Vector2 = c.size_mm
	var q := PartTextures.board_quad(board_tex, c.pos_mm, sz, bench.board_size_mm(), MM, y)
	if sz.y > sz.x:
		q.rotation_degrees = Vector3(0, 90, 0)
	return q


## A DIP chip: plastic body, two rows of legs bent down, notch at pin 1 end.
## With a photo the top is the photo and the drawn notch, dot and print go.
## Returns the plastic body.
func _build_dip_model(parent: Node3D, c: Dictionary, photo: MeshInstance3D = null) -> MeshInstance3D:
	var sz: Vector2 = c.size_mm
	var length := maxf(sz.x, sz.y) * MM
	var width := minf(sz.x, sz.y) * MM
	var h := 0.0035
	var body := _box(parent, Vector3(length, h, width), Vector3.ZERO, Color(0.07, 0.07, 0.08))
	var per_side: int = c.leads / 2
	var pitch := length / float(per_side)
	var leg_mat := _mat(Color(0.78, 0.78, 0.74))
	leg_mat.metallic = 0.8
	leg_mat.roughness = 0.35
	for side in [-1, 1]:
		for i in per_side:
			var x := -length / 2.0 + pitch * (i + 0.5)
			# Shoulder out of the body, then the leg down.
			var sh := _box(parent, Vector3(0.0012, 0.0003, 0.0008),
				Vector3(x, -h * 0.1, side * (width / 2.0 + 0.0004)), Color.WHITE)
			sh.material_override = leg_mat
			var leg := _box(parent, Vector3(0.0005, 0.0045, 0.00025),
				Vector3(x, -h * 0.1 - 0.00225, side * (width / 2.0 + 0.0008)), Color.WHITE)
			leg.material_override = leg_mat
	# Notch at the pin 1 end and the pin 1 dot.
	var notch := MeshInstance3D.new()
	var cyl := CylinderMesh.new()
	cyl.top_radius = 0.0012
	cyl.bottom_radius = 0.0012
	cyl.height = 0.0004
	notch.mesh = cyl
	notch.position = Vector3(-length / 2.0 + 0.0006, h / 2.0, 0)
	notch.material_override = _mat(Color(0.02, 0.02, 0.02))
	parent.add_child(notch)
	var dot := MeshInstance3D.new()
	var dm := CylinderMesh.new()
	dm.top_radius = 0.0006
	dm.bottom_radius = 0.0006
	dm.height = 0.0002
	dot.mesh = dm
	dot.position = Vector3(-length / 2.0 + 0.0025, h / 2.0, width / 2.0 - 0.0018)
	dot.material_override = _mat(Color(0.03, 0.03, 0.03))
	parent.add_child(dot)
	if photo != null:
		notch.visible = false
		dot.visible = false
		body.add_child(photo)
		return body
	_marking(body, "%s\n%s" % [c_part(c.designator), c.designator], h / 2.0 + 0.0002, length)
	return body


## White print on top of a part.
func _marking(body: Node3D, text: String, y: float, span: float) -> void:
	var l := Label3D.new()
	l.text = text
	l.font_size = 64
	l.pixel_size = span / 900.0
	l.rotation_degrees = Vector3(-90, 0, 0)
	l.position = Vector3(0, y, 0)
	l.modulate = Color(0.85, 0.85, 0.8)
	l.outline_size = 0
	body.add_child(l)


func _update_hand_cam() -> void:
	hand_cam.position = Vector3(0, 0, hand_dist)
	hand_cam.look_at(Vector3.ZERO, Vector3.UP)


func _on_hand_input(event: InputEvent) -> void:
	if event is InputEventMouseMotion and event.button_mask & MOUSE_BUTTON_MASK_LEFT:
		# Turn about the view's axes, like a part held between the fingers.
		hand_root.rotate(Vector3.UP, event.relative.x * 0.01)
		hand_root.rotate(Vector3.RIGHT, event.relative.y * 0.01)
		hand_view.accept_event()
	elif event is InputEventMouseButton and event.pressed:
		var min_d := 0.02
		match event.button_index:
			MOUSE_BUTTON_WHEEL_UP:
				hand_dist = maxf(min_d, hand_dist * 0.9)
			MOUSE_BUTTON_WHEEL_DOWN:
				hand_dist = minf(0.6, hand_dist * 1.1)
			_:
				return
		_update_hand_cam()
		hand_view.accept_event()


## Titled block of the left panel; returns the box to put content in.
func _section(parent: Node, title: String) -> VBoxContainer:
	var panel := PanelContainer.new()
	var sb := StyleBoxFlat.new()
	sb.bg_color = Color(0.14, 0.14, 0.17)
	sb.set_corner_radius_all(4)
	sb.set_content_margin_all(8)
	panel.add_theme_stylebox_override("panel", sb)
	parent.add_child(panel)
	var box := VBoxContainer.new()
	box.add_theme_constant_override("separation", 4)
	panel.add_child(box)
	var head := _label(box, title, 13)
	head.add_theme_color_override("font_color", ACCENT)
	return box


func _label(parent: Node, text: String, size := 0) -> Label:
	var l := Label.new()
	l.text = text
	if size > 0:
		l.add_theme_font_size_override("font_size", size)
	parent.add_child(l)
	return l


func _wrap(l: Label) -> Label:
	l.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	l.custom_minimum_size = Vector2(PANEL_W - 24, 0)
	return l


## Clickable documentation links: opened in the system browser.
func _fill_links(box: Control, links: Array, keep_first := 0) -> void:
	var kids := box.get_children()
	for i in range(keep_first, kids.size()):
		kids[i].queue_free()
	for l in links:
		var b := Button.new()
		b.flat = true
		b.text = "↗ [%s] %s" % [KIND_TAG.get(l.kind, l.kind.to_upper()), l.title]
		b.tooltip_text = l.url
		b.alignment = HORIZONTAL_ALIGNMENT_LEFT
		b.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		b.add_theme_color_override("font_color", Color("80b8ff"))
		b.add_theme_color_override("font_hover_color", Color("b0d4ff"))
		b.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		b.pressed.connect(OS.shell_open.bind(l.url))
		b.custom_minimum_size = Vector2(PANEL_W - 24, 0)
		box.add_child(b)


func _on_new_repair() -> void:
	var level: int = ui.difficulty.get_selected_id()
	var pool: PackedStringArray = RepairBench.case_ids_for_difficulty(level)
	if pool.is_empty():
		ui.log.text = "No jobs available."
		return
	var current: String = bench.case_info().get("id", "")
	if pool.size() > 1 and pool.has(current):
		pool.remove_at(pool.find(current))
	job_number += 1
	_load_case(pool[randi() % pool.size()], true)
	var got: int = bench.case_info().get("difficulty", level)
	if got != level:
		ui.log.text = "No %s job in the shop right now, you got a %s one." % [
			ui.difficulty.get_item_text(ui.difficulty.get_item_index(level)),
			ui.difficulty.get_item_text(ui.difficulty.get_item_index(got))]


func _load_case(id: String, hidden := false) -> void:
	if not bench.load_case(id):
		push_error("unknown case " + id)
		return
	dirt_seed = randi()
	customer_name = Phone.NAMES.pick_random()
	_show_job(hidden)


## Set the bench up for the job that `bench` has just loaded.
func _show_job(hidden: bool) -> void:
	case_id = bench.case_info().get("id", "")
	job_hidden = hidden
	var info: Dictionary = bench.case_info()
	if hidden:
		ui.case_select.select(-1)
		ui.title.text = "Repair job #%d" % job_number
	else:
		ui.title.text = info.get("title", "")
	ui.customer.text = "\"%s\"" % info.get("customer", "")
	ui.power.set_pressed_no_signal(false)
	ui.power.text = "Power: OFF"
	_close_power_screen()
	_show_carts()
	ui.reading.text = "—"
	readings.clear()
	ui.history.text = ""
	ui.log.text = ""
	ui.petr_says.text = ""
	_show_phone(false)
	selected = ""
	_show_in_hand("")
	_fill_links(ui.board_docs, bench.board_docs(), 1)
	_build_board()
	_place_drive_cable()
	_show_drive()
	_place_deck_cable()
	_show_deck(0.0)
	_plug_joystick("")
	_hold_joystick(false)
	_select("")
	_refresh()


func _select(d: String) -> void:
	if d != "":
		_hold_joystick(false)
	var old := selected
	selected = d
	pin_chosen = false
	_glow(old)
	_show_typing()
	ui.pin_select.clear()
	if d == "":
		ui.selected.text = "Click a part on the board."
		ui.verified.text = ""
		_fill_links(ui.docs_box, [])
		_check_hand()
		return
	var c: Dictionary = component_data[d]
	_glow(d)
	ui.selected.text = "%s  %s" % [d, c.part if not c.unreadable else "(marking unreadable)"]
	if c.unreadable:
		ui.verified.text = "? Marking worn off: identify it from the schematic and its place."
		ui.verified.add_theme_color_override("font_color", Color("e8c070"))
	elif c.verified:
		ui.verified.text = "✔ verified, %d sources" % c.sources.size()
		ui.verified.add_theme_color_override("font_color", Color("9fe870"))
	else:
		ui.verified.text = "⚠ not verified yet"
		ui.verified.add_theme_color_override("font_color", Color("e8c070"))
	ui.verified.tooltip_text = "" if c.unreadable else "\n".join(c.sources)
	ui.verified.mouse_filter = Control.MOUSE_FILTER_STOP
	_fill_links(ui.docs_box, bench.docs(d))
	_check_hand()
	for p in c.pins:
		var mark := "" if p.sourced else "  (unsourced)"
		ui.pin_select.add_item("pin %s  %s%s" % [_pin_label(d, p.number), p.name, mark], p.number)
	if c.pins.is_empty():
		ui.pin_select.add_item("(no pins modelled yet)", -1)


## A part that is back in the board, or another one selected, leaves the hand.
func _check_hand() -> void:
	if hand_part != "" and (hand_part != selected or not bench.is_removed(selected)):
		_show_in_hand("")


## Short part name, as printed on the chip: "MOS 8565 VIC-II (PAL, ...)" -> "MOS 8565 VIC-II".
func c_part(d: String) -> String:
	if not component_data.has(d):
		return d
	var other: String = bench.alternative(d)
	if other != "":
		return other
	return String(component_data[d].part).get_slice("(", 0).strip_edges()


## The pin's name in the simulation ("DB4"), or "".
func _pin_name(d: String, pin: int) -> String:
	if not component_data.has(d):
		return ""
	for p in component_data[d].pins:
		if p.number == pin:
			return p.name
	return ""


## The pin as printed on the board: its number, or the contact's letter on
## the edge connectors ("C" on the user port).
func _pin_label(d: String, pin: int) -> String:
	for p in component_data.get(d, {}).get("pins", []):
		if p.number == pin and p.get("pad", "") != "":
			return p.pad
	return str(pin)


func _on_remove() -> void:
	if selected == "":
		return
	var err: String = bench.remove(selected)
	if err == "":
		err = "%s is unplugged." % ("The power supply" if selected == "PSU" else "The keyboard") \
			if component_data[selected].get("plugged", false) \
			else "%s is out of the board and lies on the table. Click it there to take a closer look." % selected
	ui.log.text = err
	_after_part_change(selected)


func _on_install(new_part: bool, fit_socket := false) -> void:
	if selected == "":
		return
	var err: String = bench.install(selected, new_part, fit_socket)
	if err == "":
		err = "%s %s." % [selected, "replaced with a known good part" if new_part else "is back in the board"]
	ui.log.text = err
	_after_part_change(selected)


func _after_part_change(d: String) -> void:
	if bench.is_removed(d):
		_unhook_part(d)
	_show_place(d)
	_place_keyboard_cable()
	_place_power_cable()
	_update_stains()
	_check_hand()
	_refresh()


## A paid reading on the chosen pin (from the menus).
func _measure(tool: String) -> void:
	if selected == "" or ui.pin_select.item_count == 0:
		ui.reading.text = "Select a part and a pin first."
		return
	var pin: int = ui.pin_select.get_item_id(ui.pin_select.selected)
	if _measure_at(tool, selected, pin) and MeterFace.MODES.any(func(m: Array) -> bool: return m[0] == tool):
		# The meter on the table was used for it: it shows the same.
		meter_mode = tool
		_put_lead("red", selected, pin)
		_meter_paid = _meter_state()
		_show_meter()


## Take a reading with the red probe (or another tool) on a pin and charge it.
## False if there was nothing to read; the reading line says why.
func _measure_at(tool: String, d: String, pin: int) -> bool:
	if bench.is_removed(d):
		ui.reading.text = "%s is out of the board: nothing to measure." % d
		return false
	if pin < 0:
		ui.reading.text = "No pins modelled for this part yet."
		return false
	var pl := _pin_label(d, pin)
	var r := ""
	var to := "" if leads.black.part == "" else " to " + _black_name()
	match tool:
		"dc":
			r = "%s pin %s%s: %.2f V DC" % [d, pl, to, _volts(tool, d, pin, bench.measure_dc(d, pin))]
		"ac":
			r = "%s pin %s%s: %.2f V AC" % [d, pl, to, _volts(tool, d, pin, bench.measure_ac(d, pin))]
		"ohm":
			if bench.is_powered():
				ui.reading.text = "Switch the power off before measuring resistance."
				return false
			if leads.black.part == "":
				r = "%s pin %s to GND: %s" % [d, pl, _ohms_text(bench.measure_ohms(d, pin))]
			else:
				r = "%s pin %s to %s: %s" % [d, pl, _black_name(), _ohms_text(
					bench.measure_ohms_between(d, pin, leads.black.part, leads.black.pin))]
		"diode":
			if bench.is_powered():
				ui.reading.text = "Switch the power off before the diode test."
				return false
			if leads.black.part == "":
				var v: PackedFloat64Array = bench.measure_diode(d, pin)
				r = "%s pin %s diode: red on pin %s, red on GND %s" % [d, pl, _diode_text(v[0]), _diode_text(v[1])]
			else:
				var v: PackedFloat64Array = bench.measure_diode_between(d, pin, leads.black.part, leads.black.pin)
				r = "%s pin %s / %s diode: red on %s pin %s %s, red on %s %s" % [d, pl,
					_black_name(), d, pl, _diode_text(v[0]), _black_name(), _diode_text(v[1])]
		"logic":
			r = "%s pin %s: %s" % [d, pl, bench.probe_logic(d, pin).to_upper()]
		"amp":
			var a: float = bench.measure_current(d, pin)
			if is_nan(a):
				ui.reading.text = "The ammeter goes in series with a supply lead: select PSU and its +5 V pin."
				return false
			r = "%s pin %s: %.3f A DC" % [d, pl, a]
		"touch":
			r = "%s feels %s" % [d, _feel(bench.touch(d))]
		"nose":
			r = _smell_text(d, bench.sniff(d))
	ui.reading.text = r
	var state := "on" if bench.is_powered() else "off"
	readings.push_front("%s  (power %s)" % [r, state])
	readings.resize(mini(readings.size(), 6))
	ui.history.text = "\n".join(readings.slice(1))
	_refresh()
	return true


## A voltage measured against GND, or against the black probe where it is.
func _volts(mode: String, d: String, pin: int, to_gnd: float) -> float:
	return to_gnd if leads.black.part == "" \
		else bench.meter(mode, d, pin, leads.black.part, leads.black.pin)


# A fingertip on the part: no number, just how it feels.
const SMELLS := {
	"nothing": "nothing unusual",
	"warm_dust": "warm dust and old flux",
	"hot_plastic": "hot plastic, something runs very hot",
	"electrolyte": "fishy: leaked electrolyte",
	"burnt": "acrid, burnt",
}


var smell_map: SmellMap  # what is in the air now, or null


## Lean over the board (#82): clouds over it for a few seconds.
func _sniff_board() -> void:
	_clear_smells()
	var found: Dictionary = bench.sniff_board()
	var sources := []
	for d in found:
		sources.append([found[d], _board_mm(component_nodes[d].get_parent().position), (case_id + d).hash()])
	smell_map = SmellMap.new(sources, bench.board_size_mm())
	if not sources.is_empty():
		var layer := smell_map.build(bench.board_size_mm() * MM)
		layer.position.y = BOARD_TOP + 0.012
		board_root.add_child(layer)
	_show_smells()
	readings.push_front("Nose: %s  (power %s)" % [
		", ".join(smell_map.kinds.map(func(k: String) -> String: return SmellMap.KINDS[k][2])) if not sources.is_empty()
		else SMELLS.nothing, "on" if bench.is_powered() else "off"])
	ui.reading.text = readings[0]
	readings.resize(mini(readings.size(), 6))
	ui.history.text = "\n".join(readings.slice(1))
	_refresh()


func _show_smells() -> void:
	ui.smells.visible = smell_map != null
	if smell_map == null:
		return
	if smell_map.kinds.is_empty():
		ui.smells.text = "You smell nothing unusual."
		return
	var lines: Array[String] = ["[b]You smell[/b]  %d s" % ceili(smell_map.left)]
	for k in smell_map.kinds:
		lines.append("[color=#%s]⬤[/color]  %s" % [SmellMap.KINDS[k][0].to_html(false), SmellMap.KINDS[k][2]])
	ui.smells.text = "\n".join(lines)


func _clear_smells() -> void:
	if smell_map != null and smell_map.node != null:
		smell_map.node.queue_free()
	smell_map = null
	_show_smells()


func _smell_text(d: String, s: Dictionary) -> String:
	var what: String = SMELLS.get(s.get("smell", "nothing"), "nothing unusual")
	if s.get("smell", "nothing") == "nothing":
		return "Near %s: %s" % [d, what]
	if s.get("strong", false):
		return "%s smells %s" % [d, what]
	return "Near %s, faintly: %s (from a neighbour)" % [d, what]


func _feel(celsius: float) -> String:
	if celsius < 32.0:
		return "cold"
	if celsius < 45.0:
		return "lukewarm"
	if celsius < 60.0:
		return "warm"
	if celsius < 75.0:
		return "hot"
	return "too hot to touch: you pull your finger back"


func _black_name() -> String:
	return "GND" if leads.black.part == "" else "%s pin %s" % [leads.black.part,
		_pin_label(leads.black.part, leads.black.pin)]


func _show_black() -> void:
	ui.black.text = "Black probe: " + _black_name()
	if leads.black.part == "" and not leads.black.ground.is_empty():
		ui.black.text += ", " + leads.black.ground.name


func _set_black_here() -> void:
	if selected == "" or ui.pin_select.item_count == 0:
		ui.reading.text = "Select a part and a pin first."
		return
	var pin: int = ui.pin_select.get_item_id(ui.pin_select.selected)
	if pin < 0:
		ui.reading.text = "No pins modelled for this part yet."
		return
	_put_lead("black", selected, pin)
	_meter_take()
	ui.reading.text = "The black probe is on %s." % _black_name()


func _set_black_gnd() -> void:
	leads.black.ground = {}
	_put_lead("black", "")
	_meter_take()


func _diode_text(v: float) -> String:
	if is_inf(v):
		return "OL"
	return "%.3f V" % v


func _ohms_text(ohms: float) -> String:
	if is_inf(ohms):
		return "OL"
	if ohms >= 1.0e6:
		return "%.2f MΩ" % (ohms / 1.0e6)
	if ohms >= 1.0e3:
		return "%.2f kΩ" % (ohms / 1.0e3)
	return "%.1f Ω" % ohms


func _on_power(on: bool) -> void:
	if on and bench.is_removed("PSU"):
		# The MACHINE panel does not bother the player with the cable (#110).
		bench.install("PSU", false, false)
		_after_part_change("PSU")
		ui.log.text = "The power supply is plugged in again."
	bench.set_power(on)
	_screen_seen = ""
	if on:
		if not ui.screen_panel.visible:
			var was := focused_window
			_show_screen_panel(true)  # #112
			_focus_window(was)  # opened by itself: the keys stay where they were
			_screen_by_power = true
	else:
		_close_power_screen()
	_update_stains()  # a fuse may have blown
	ui.power.text = "Power: ON" if on else "Power: OFF"
	_refresh()


func _on_harness(on: bool) -> void:
	var err: String = "Take the case off first." if on and case_closed else bench.set_harness(on)
	_place_keyboard_cable()
	ui.log.text = err if err != "" else ("Test harness plugged in." if on else "Test harness removed.")
	_show_carts()
	_refresh()


func _cart_button(box: Node, kind: String, label: String, tip: String) -> Button:
	var b := Button.new()
	b.toggle_mode = true
	b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	b.tooltip_text = tip + "\nPlug it in with the machine off. %d effort point(s)." % costs.get("cartridge", 0)
	b.toggled.connect(_on_cart.bind(kind))
	b.set_meta("label", label)
	b.set_meta("tip", b.tooltip_text)
	box.add_child(b)
	return b


func _on_cart(plug: bool, kind := "diag") -> void:
	if plug and kind == "own":
		_show_carts()  # not in yet: first choose which one
		_choose_cart()
		return
	var err: String = bench.insert_cart(kind) if plug else bench.remove_cart()
	if err != "":
		ui.log.text = err
	else:
		ui.log.text = ("%s plugged in." % _cart_label(kind)) if plug else "Cartridge removed."
	_show_carts()
	_refresh()


## Plug in a .crt file from the player's folder (#119).
func _plug_cart_file(path: String) -> void:
	var file := path.get_file()
	var f := FileAccess.open(path, FileAccess.READ)
	var err := "cannot read it"
	if f != null:
		err = "it is too big for a cartridge" if f.get_length() > RomSettings.MAX_FILE \
			else str(bench.insert_cart_file(file, f.get_buffer(f.get_length())))
	ui.log.text = "%s: %s" % [file, err] if err != "" else "%s plugged in." % file
	if err != "":
		ui.cart_dialog.show_problem(ui.log.text)
	else:
		ui.cart_dialog.hide()
	_show_carts()
	_refresh()


## Choose the cartridge to plug in: the player's files and our two.
func _choose_cart() -> void:
	ui.cart_dialog.open(ui.settings.carts_folder(), "Switch the power off first." if bench.is_powered() else "",
		costs.get("cartridge", 1), bench.cart_name())


## The buttons on a freezer cartridge; nothing without one in the port.
func _freezer_items() -> Array[Dictionary]:
	var items: Array[Dictionary] = []
	if bench.cart_is_freezer():
		var off := "" if bench.is_powered() else "Switch the power on first."
		items.append(RadialMenu.item("Freeze", 0, "The cartridge's button: stop the program and open the freezer's menu.",
			_on_freeze, off))
		items.append(RadialMenu.item("Reset", 0, "The cartridge's button: restart the C64, its memory stays.",
			_on_reset_button, off))
	return items


func _on_freeze() -> void:
	bench.freeze_button(true)
	ui.log.text = "Freeze pressed."
	await get_tree().create_timer(0.15).timeout  # a finger's press
	bench.freeze_button(false)


func _on_reset_button() -> void:
	bench.reset_button()
	ui.log.text = "Reset pressed."


func _cart_label(kind: String) -> String:
	return {"diag": ui.cart, "sid": ui.sid_cart, "own": ui.own_cart}[kind].get_meta("label")


## One expansion port: the buttons show which cartridge is in.
func _show_carts() -> void:
	var inside: String = bench.cart_kind()
	for pair in [[ui.cart, "diag"], [ui.sid_cart, "sid"], [ui.own_cart, "own"]]:
		var b: Button = pair[0]
		b.set_pressed_no_signal(inside == pair[1])
		b.text = "%s: %s" % [b.get_meta("label"), "IN" if inside == pair[1] else "out"]
	ui.own_cart.tooltip_text = ui.own_cart.get_meta("tip") + ("\nIn the port: " + bench.cart_name() if inside == "own" else "")
	if ui.has("harness"):
		var h: bool = bench.has_harness()
		ui.harness.set_pressed_no_signal(h)
		ui.harness.text = "Test harness: %s" % ("IN" if h else "out")


func _on_reflow() -> void:
	if selected == "" or ui.pin_select.item_count == 0:
		ui.log.text = "Select a part and a pin first."
		return
	var pin: int = ui.pin_select.get_item_id(ui.pin_select.selected)
	var err: String = bench.reflow(selected, pin)
	ui.log.text = err if err != "" else "%s pin %s resoldered." % [selected, _pin_label(selected, pin)]
	_refresh()


func _on_bridge() -> void:
	if selected == "" or ui.pin_select.item_count == 0:
		ui.log.text = "Select a part and a pin first."
		return
	var pin: int = ui.pin_select.get_item_id(ui.pin_select.selected)
	var err: String = bench.bridge(selected, pin)
	ui.log.text = err if err != "" else "Wire bridge soldered from %s pin %s to its net." % [selected, _pin_label(selected, pin)]
	_refresh()


func _on_replace() -> void:
	if selected == "":
		ui.log.text = "Select a part to replace."
		return
	var err: String = bench.replace(selected)
	ui.log.text = err if err != "" else "%s replaced." % selected
	_after_part_change(selected)


func _reveal_job() -> void:
	var info: Dictionary = bench.case_info()
	ui.title.text = info.get("title", "")
	ui.log.text += "\nIt was case %s: \"%s\"." % [info.get("id", ""), info.get("title", "")]
	_pick_in_list(case_id)
	job_hidden = false


# ---------------------------------------------------------------- progress ----
# #135: the job on the bench is written down a moment after every change, so
# nobody has to think of saving. The machine comes back switched off.
const SAVE_AFTER := 1.0  # s; a burst of changes is written once
var _save_in := 0.0  # s until the next save, 0 = nothing new


func _save_soon() -> void:
	if _save_in <= 0.0:
		_save_in = SAVE_AFTER


func _notification(what: int) -> void:
	# A browser or a phone may never let us close properly.
	if what in [NOTIFICATION_WM_CLOSE_REQUEST, NOTIFICATION_APPLICATION_PAUSED,
			NOTIFICATION_APPLICATION_FOCUS_OUT] and _save_in > 0.0:
		_save_progress()


func _save_progress() -> void:
	_save_in = 0.0
	var masks: Array[PackedByteArray] = []
	for m in cleaning.masks:
		masks.append(m.save_png_to_buffer())
	progress.job = {
		"bench": bench.save_job(),
		"hidden": job_hidden,
		"number": job_number,
		"dirt_seed": dirt_seed,
		"clean_top": masks[0],
		"clean_bottom": masks[1],
		"readings": PackedStringArray(readings),
		"petr": ui.petr_says.text,
		"caller": customer_name,
	}
	if not progress.save():
		push_warning("cannot save the progress to " + save_path)


## Put the saved job back on the bench. False if there is none to carry on.
func _restore_job() -> bool:
	if not bench.restore_job(progress.get_job("bench", "")):
		return false
	job_number = progress.get_job("number", 0)
	dirt_seed = progress.get_job("dirt_seed", 0)
	_show_job(progress.get_job("hidden", false))
	if not job_hidden:
		_pick_in_list(case_id)
	cleaning.restore([progress.get_job("clean_top", PackedByteArray()),
		progress.get_job("clean_bottom", PackedByteArray())])
	readings.assign(progress.get_job("readings", PackedStringArray()))
	ui.history.text = "\n".join(readings)
	ui.petr_says.text = progress.get_job("petr", "")
	customer_name = progress.get_job("caller", customer_name)
	_phone_page("")
	if not bench.effort_log().is_empty():
		ui.log.text = "The job is as you left it. The machine is switched off."
	return true


func _pick_in_list(id: String) -> void:
	for i in ui.case_select.item_count:
		if ui.case_select.get_item_metadata(i) == id:
			ui.case_select.select(i)


## The list of cases with the stars earned.
func _show_stars() -> void:
	var solved := 0
	for i in ui.case_select.item_count:
		var id: String = ui.case_select.get_item_metadata(i)
		var n: int = progress.stars.get(id, 0)
		ui.case_select.set_item_text(i, id if n == 0 else "%s  %s" % [id, "★".repeat(n)])
		solved += int(n > 0)
	ui.solved.text = "Solved: %d of %d cases" % [solved, ui.case_select.item_count]


# The flip phone (#150): its display and address book in a view over the
# table. Petr knows the next step (#80), the customer comes for the machine.
const PHONE_POS := Vector3(-0.43, 0.04, 0.205)
const ANSWER_AFTER := 0.7  # s of ringing
var customer_name := "Dana"  # rolled with every job
var _phone_tween: Tween
var _ringing: Tween


func _build_phone_panel(layer: CanvasLayer) -> void:
	var panel := PanelContainer.new()
	var shell := StyleBoxFlat.new()
	shell.bg_color = Phone.BODY
	shell.border_color = Phone.TRIM
	shell.set_border_width_all(2)
	shell.set_corner_radius_all(22)
	shell.set_content_margin_all(16)
	panel.add_theme_stylebox_override("panel", shell)
	panel.custom_minimum_size.x = 330
	panel.visible = false
	layer.add_child(panel)
	var box := VBoxContainer.new()
	box.add_theme_constant_override("separation", 12)
	panel.add_child(box)
	var lcd := PanelContainer.new()
	var glass := StyleBoxFlat.new()
	glass.bg_color = Phone.LCD
	glass.set_corner_radius_all(6)
	glass.set_content_margin_all(12)
	lcd.add_theme_stylebox_override("panel", glass)
	lcd.custom_minimum_size.y = 230
	box.add_child(lcd)
	var page := VBoxContainer.new()
	page.add_theme_constant_override("separation", 8)
	lcd.add_child(page)
	ui.phone_title = _wrap(_label(page, "", 20))
	ui.petr = _contact(page, _on_petr)
	ui.petr.text = "Petr (expert)  −%d" % costs.get("hint", 0)
	ui.petr.tooltip_text = ("Stuck? Petr is a clever guy and tells you the next step.\n"
		+ "His time is precious: it costs as much as replacing four chips.\n"
		+ "Repeating what he already said is free.")
	ui.call_customer = _contact(page, _on_evaluate)
	ui.call_customer.tooltip_text = ("The machine is ready to be picked up. If it is not fixed, "
		+ "the customer brings it back: %d points." % costs.get("return_unfixed", 0))
	ui.petr_says = _wrap(_label(page, ""))
	ui.customer_says = _wrap(_label(page, ""))
	for l: Label in [ui.phone_title, ui.petr_says, ui.customer_says]:
		l.add_theme_color_override("font_color", Color(0.03, 0.05, 0.12))
	var keys := HBoxContainer.new()
	keys.alignment = BoxContainer.ALIGNMENT_CENTER
	keys.add_theme_constant_override("separation", 24)
	box.add_child(keys)
	for key in [["Contacts", Color(0.1, 0.45, 0.18), func() -> void: _phone_page("")],
			["Hang up", Color(0.6, 0.1, 0.08), func() -> void: _show_phone(false)]]:
		var b := Button.new()
		b.text = key[0]
		b.custom_minimum_size.x = 110
		var cap := StyleBoxFlat.new()
		cap.bg_color = key[1]
		cap.set_corner_radius_all(12)
		cap.set_content_margin_all(6)
		for state in ["normal", "hover", "pressed"]:
			b.add_theme_stylebox_override(state, cap)
		b.pressed.connect(key[2])
		keys.add_child(b)
	ui.phone_panel = panel
	_add_window(panel)


func _contact(page: Control, call: Callable) -> Button:
	var b := Button.new()
	b.alignment = HORIZONTAL_ALIGNMENT_LEFT
	var flat := StyleBoxFlat.new()
	flat.bg_color = Phone.LCD.darkened(0.12)
	flat.set_content_margin_all(6)
	var lit := flat.duplicate()
	lit.bg_color = Color(0.1, 0.2, 0.45)
	b.add_theme_stylebox_override("normal", flat)
	b.add_theme_stylebox_override("hover", lit)
	b.add_theme_stylebox_override("pressed", lit)
	b.add_theme_color_override("font_color", Color(0.03, 0.05, 0.12))
	b.pressed.connect(call)
	page.add_child(b)
	return b


## Flip the phone open with its address book, or fold it.
func _show_phone(open: bool) -> void:
	if open:
		_phone_page("")
		_open_beside(ui.phone_panel, ui.scope_panel)
	elif not ui.phone_panel.visible:
		return
	ui.phone_panel.visible = open
	if _phone_tween:
		_phone_tween.kill()
	_phone_tween = create_tween()
	_phone_tween.tween_method(_fold_phone, 0.0 if open else 1.0, 1.0 if open else 0.0, 0.25)


func _fold_phone(open: float) -> void:
	Phone.show_state(instruments.phone, open, _phone_words())


func _phone_words() -> String:
	return ui.phone_title.text.replace(" ", "\n")


## The display: the address book (""), or a call to `who`. After a moment of
## ringing they answer.
func _phone_page(who: String) -> void:
	var book := who == ""
	ui.phone_title.text = "Contacts" if book else "Calling %s" % who
	ui.call_customer.text = "%s (customer)" % customer_name
	ui.petr.visible = book
	ui.call_customer.visible = book
	ui.petr_says.visible = ui.petr_says.text != "" and (book or who == "Petr")
	ui.customer_says.visible = not book and who != "Petr"
	instruments.phone.get_node("Lid/Words").text = _phone_words()
	if _ringing:
		_ringing.kill()
	for l: Label in [ui.petr_says, ui.customer_says]:
		l.modulate.a = 1.0
		if l.visible and not book:
			l.modulate.a = 0.0
			_ringing = create_tween()
			_ringing.tween_interval(ANSWER_AFTER)
			_ringing.tween_property(l, "modulate:a", 1.0, 0.2)


func _on_petr() -> void:
	ui.petr_says.text = "Petr: \"%s\"" % bench.call_petr()
	_phone_page("Petr")
	_refresh()


## What is still in pieces (#151), "" = the computer can go home. Dust and
## dirt do not matter.
func _in_pieces() -> String:
	if bench.is_removed("KB1"):
		return "The keyboard isn't even plugged in!"
	if bench.has_harness():
		return "Your test plugs are still in it!"
	if bench.lid_off():
		return "There's a metal lid lying next to it!"
	if not case_closed:
		return "It has no case on!"
	return ""


## Call the customer to come for the machine; the verdict is on the display.
func _on_evaluate() -> void:
	var pieces := _in_pieces()
	if pieces != "":
		ui.log.text = "Customer: \"%s I'll come when it is in one piece.\"" % pieces
	else:
		_hand_back()
	ui.customer_says.text = ui.log.text
	_phone_page(customer_name)


func _hand_back() -> void:
	var was_closed: bool = bench.effort().get("closed", false)
	var result: String = bench.hand_back()
	var e: Dictionary = bench.effort()
	match result:
		"fixed":
			var stars := "★".repeat(e.stars) + "☆".repeat(3 - e.stars)
			ui.log.text = "Case closed! The customer is happy.\n%s   %d of %d effort points" % [
				stars, e.spent, e.budget]
			progress.earned(case_id, e.stars)
			_show_stars()
			if job_hidden:
				_reveal_job()
			if was_closed:
				ui.log.text += "\n(Already closed: pick another case.)"
		"partially_fixed":
			ui.log.text = ("It boots, but the customer says something is still wrong:\n%s (+%d)"
				% [ui.customer.text, costs.return_unfixed])
		_:
			ui.log.text = "Customer: \"It still doesn't work.\" (+%d)" % costs.return_unfixed
	_refresh()


## Green for a healthy symptom, red for a broken one, default otherwise (off).
func _symptom_color(l: Label, good: bool, bad: bool) -> void:
	if good:
		l.add_theme_color_override("font_color", Color(0.45, 0.85, 0.45))
	elif bad:
		l.add_theme_color_override("font_color", Color(1.0, 0.35, 0.3))
	else:
		l.remove_theme_color_override("font_color")


func _show_tv_symptom(screen: String) -> void:
	ui.sym_tv.text = screen.replace("_", " ")
	var grey: bool = screen not in ["off", "no_signal", "black"] and not bench.colour()
	if grey:
		ui.sym_tv.text += ", NO COLOUR"
	_symptom_color(ui.sym_tv, screen == "ready" and not grey, grey or screen in ["no_signal", "black", "garbage"])


func _refresh() -> void:
	var screen: String = bench.screen()
	var audio: String = bench.audio()
	_show_tv_symptom(screen)
	ui.sym_audio.text = audio
	ui.sym_led.text = "on" if bench.power_led() else "off"
	# A silent SID next to a READY screen is easy to miss (#25): say it loudly.
	if audio == "silent":
		ui.sym_audio.text = "SILENT (no sound at all)"
	elif audio == "filter":
		ui.sym_audio.text = "THIN (SID filter not working)"
	elif audio == "garbled":
		ui.sym_audio.text = "WRONG (notes off key, odd sounds)"
	_symptom_color(ui.sym_audio, audio == "ok", audio in ["silent", "filter", "garbled"])
	var kbd: String = bench.keyboard()
	ui.sym_kbd.text = {"ok": "ok", "dead_keys": "SOME KEYS DEAD", "off": "—"}.get(kbd, kbd)
	_symptom_color(ui.sym_kbd, kbd == "ok", kbd == "dead_keys")
	var disk: String = bench.disk()
	ui.sym_disk.text = {"ok": "ok", "no_answer": "DEVICE NOT PRESENT", "off": "—"}.get(disk, disk)
	_symptom_color(ui.sym_disk, disk == "ok", disk == "no_answer")
	var tape: String = bench.tape()
	ui.sym_tape.text = {"ok": "ok", "dead": "DOES NOT TURN", "always_on": "NEVER STOPS", "off": "—"}.get(tape, tape)
	_symptom_color(ui.sym_tape, tape == "ok", tape in ["dead", "always_on"])
	_refresh_effort()
	var led_mat := _mat(Color(0.25, 0.02, 0.02))
	if bench.power_led():
		led_mat.emission_enabled = true
		led_mat.emission = Color(1, 0.1, 0.05)
		led_mat.emission_energy_multiplier = 3.0
	if power_led:
		power_led.material_override = led_mat
	var m: StandardMaterial3D = tv_screen.material_override
	tv_label.text = ""
	m.albedo_texture = null
	if bench.is_running() and screen != "no_signal":
		# The picture comes from the emulated VIC-II; `screen` only judges it.
		m.albedo_color = Color.WHITE
		_update_tv_picture()
		m.albedo_texture = tv_texture
		return
	match screen:
		"off":
			m.albedo_color = Color(0.05, 0.06, 0.05)
		"black":
			m.albedo_color = Color.BLACK
		"no_signal":
			m.albedo_color = Color(0.5, 0.5, 0.5)


func _refresh_effort() -> void:
	var e: Dictionary = bench.effort()
	if e.is_empty():
		return
	_save_soon()
	ui.effort_bar.max_value = e.budget
	ui.effort_bar.value = mini(e.spent, e.budget)
	var over: bool = e.remaining < 0
	var fill := StyleBoxFlat.new()
	var ratio := float(e.spent) / float(e.budget)
	fill.bg_color = Color("70c050") if ratio <= 0.6 else (Color("e0a040") if not over else Color("e05040"))
	ui.effort_bar.add_theme_stylebox_override("fill", fill)
	if over:
		ui.effort.text = "Effort: %d / %d points   (%d over budget)" % [e.spent, e.budget, -e.remaining]
	else:
		ui.effort.text = "Effort: %d / %d points   (%d left)" % [e.spent, e.budget, e.remaining]
	var lines: Array[String] = []
	var log: Array = bench.effort_log()
	for i in range(log.size() - 1, maxi(-1, log.size() - 9), -1):
		lines.append("%3d  %s" % [log[i].cost, log[i].action])
	ui.worklog.text = "\n".join(lines)


## Copy the emulated picture from the core onto the TV.
func _update_tv_picture() -> void:
	var size: Vector2i = RepairBench.frame_size()
	var data: PackedByteArray = bench.frame_rgba()
	if data.size() != size.x * size.y * 4:
		return
	var img := Image.create_from_data(size.x, size.y, false, Image.FORMAT_RGBA8, data)
	if tv_texture == null or tv_texture.get_size() != Vector2(size):
		tv_texture = ImageTexture.create_from_image(img)
	else:
		tv_texture.update(img)


var _cpu_seen := false  # the CPU ran when _process last looked
var _screen_seen := ""


func _process(delta: float) -> void:
	if bench:
		# Time runs on the bench (parts warm up and cool down); the 6510 runs
		# in real time when clocked, at most a few frames per redraw.
		_emu_t += delta
		var n := 0
		while _emu_t >= EMU_FRAME and n < 4:
			bench.run_frame()
			_emu_t -= EMU_FRAME
			n += 1
		_emu_t = minf(_emu_t, EMU_FRAME)
		_thermal_t += n * EMU_FRAME
		if cleaning != null:
			if cleaning.wet_left > 0.0:
				cleaning.dry(n * EMU_FRAME)
				_show_clean_state()
			cleaning.upload()
		_scope_t += n * EMU_FRAME
		if _scope_t >= 0.2 and ui.scope_panel.visible:
			_scope_t = 0.0
			_capture_scope()
		_meter_t += n * EMU_FRAME
		if _meter_t >= 0.25:
			_meter_t = 0.0
			_meter_tick()
		if n > 0:
			_show_drive()
			_show_deck(n * EMU_FRAME)
		_glance_t += n * EMU_FRAME
		if _glance_t >= 1.0:
			_glance_t = 0.0
			_update_stains()
		if thermal_on and _thermal_t >= 0.25:
			_thermal_t = 0.0
			_paint_thermal()
		if bench.is_running() != _cpu_seen:
			_cpu_seen = not _cpu_seen
			_refresh()  # out of the power-on reset
		if n > 0 and bench.is_running():
			_push_audio()
			if bench.screen() != "no_signal":  # else lost in the modulator
				_update_tv_picture()
				tv_screen.material_override.albedo_texture = tv_texture
			_tv_judge_t += n * EMU_FRAME
			if _tv_judge_t > 0.5:  # what the TV shows changes as it boots
				_tv_judge_t = 0.0
				var seen: String = bench.screen()
				if seen != _screen_seen:
					_screen_seen = seen
					_refresh()  # booted: the keyboard and the drive answer now
	if _save_in > 0.0:
		_save_in -= delta
		if _save_in <= 0.0:
			_save_progress()
	_sync_screen_panel()
	if smell_map != null:
		if smell_map.tick(delta):
			_show_smells()
		else:
			_clear_smells()
	if bench and bench.screen() == "no_signal":
		_noise_t += delta
		if _noise_t > 0.05:
			_noise_t = 0.0
			var g := randf_range(0.3, 0.7)
			tv_screen.material_override.albedo_color = Color(g, g, g)


# ---------------------------------------------------------------- input ----

## Escape (#103): stop typing, else put down every tool in use. What is plugged
## into the machine (carts, harness) stays. False if there was nothing to do.
func _put_tools_away() -> bool:
	if not ui.has("type_toggle"):
		return false
	for dialog: Control in [ui.cart_dialog, ui.settings]:
		if dialog.visible:
			dialog.visible = false
			return true
	if ui.type_toggle.button_pressed:
		ui.type_toggle.button_pressed = false
		return true
	var used := false
	for b: Button in [ui.magnifier, ui.thermal]:
		if b.button_pressed:
			b.button_pressed = false
			used = true
	if clean_tool != "":
		ui.tool_buttons[Cleaning.TOOLS[clean_tool].name].button_pressed = false
		used = true
	if ui.phone_panel.visible:
		_show_phone(false)
		used = true
	for panel: Control in [ui.scope_panel, ui.meter_panel]:
		if panel.visible:
			panel.visible = false
			used = true
	if lead_held != "":
		_hold_lead("")
		used = true
	return used


func _input(event: InputEvent) -> void:
	if event is InputEventMouseButton and event.pressed:
		_focus_at(event.position)
		return
	if not (event is InputEventKey):
		return
	if event.echo:
		if _stick_held.has(event.physical_keycode if event.physical_keycode != 0 else event.keycode):
			get_viewport().set_input_as_handled()
		return
	if ui.has("type_toggle") and _stick_key(event):
		get_viewport().set_input_as_handled()
		return
	if event.pressed and event.keycode == KEY_F10 and ui.has("type_toggle"):
		ui.type_toggle.button_pressed = not ui.type_toggle.button_pressed
		get_viewport().set_input_as_handled()
		return
	if event.pressed and event.keycode == KEY_ESCAPE and _let_go_of_keys():
		get_viewport().set_input_as_handled()
		return
	if event.pressed and event.keycode == KEY_ESCAPE and (ui.type_toggle.button_pressed or selected != "KB1"
			or ui.settings.visible or ui.cart_dialog.visible) and _put_tools_away():
		get_viewport().set_input_as_handled()
		return
	if not _typing():
		return
	if event.keycode == KEY_F9:  # the screen panel, also while typing
		return
	if not ui.type_toggle.button_pressed:  # by the selected keyboard only
		if event.pressed and event.keycode == KEY_ESCAPE:
			_select("")
			get_viewport().set_input_as_handled()
			return
	_type_key(event)
	get_viewport().set_input_as_handled()


## The PC keyboard types on the C64: switched on with F10, while the C64's
## keyboard is the selected part (#111) or the TV SCREEN has the focus (#154).
func _typing() -> bool:
	if not ui.has("type_toggle"):
		return false
	if ui.cart_dialog.visible:  # its search takes the keys
		return false
	if ui.type_toggle.button_pressed or _on_tv():
		return true
	return selected == "KB1" and not ui.settings.visible


# The floating windows (#154): the last one opened or clicked has the focus, is
# in front and has a bright frame. Those that cover everything are not among them.
const FRAME_OFF := Color(0.3, 0.3, 0.33)
var windows: Array[Control] = []
var focused_window: Control


## Make `panel` a window; `title` is dimmed while it is not in focus.
func _add_window(panel: Control, title: Label = null) -> void:
	var sb: StyleBoxFlat = panel.get_theme_stylebox("panel")
	sb.set_border_width_all(2)
	sb.border_color = FRAME_OFF
	windows.append(panel)
	if title != null:
		panel.set_meta("title", title)
	_frame_window(panel)
	panel.visibility_changed.connect(func() -> void:
		if panel.visible:
			_focus_window(panel)
		elif focused_window == panel:
			_focus_window(null))


func _frame_window(panel: Control) -> void:
	var on := panel == focused_window
	var sb: StyleBoxFlat = panel.get_theme_stylebox("panel")
	sb.border_color = ACCENT if on else FRAME_OFF
	sb.shadow_color = Color(ACCENT, 0.35)
	sb.shadow_size = 6 if on else 0
	if panel.has_meta("title"):
		panel.get_meta("title").add_theme_color_override("font_color", ACCENT if on else Color(0.6, 0.6, 0.6))


## Give a window the focus, or take it from all of them (null).
func _focus_window(panel: Control) -> void:
	if panel == focused_window:
		return
	focused_window = panel
	for w in windows:
		_frame_window(w)
	if panel != null:
		panel.move_to_front()
		for over in ["cart_dialog", "menu"]:
			if ui.has(over):
				ui[over].move_to_front()
		_hold_joystick(false)
	if _on_tv():
		get_viewport().gui_release_focus()
	_show_typing()


## A mouse button goes down: the window there gets the focus, the scene takes
## it away. The panels at the sides do neither.
func _focus_at(pos: Vector2) -> void:
	if not ui.has("menu") or ui.menu.visible or ui.cart_dialog.visible:
		return
	var from_top := windows.duplicate()
	from_top.sort_custom(func(a: Control, b: Control) -> bool: return a.get_index() > b.get_index())
	for w: Control in from_top:
		if w.visible and w.get_global_rect().has_point(pos):
			_focus_window(w)
			return
	for side: Control in [ui.panel, ui.tools_panel]:
		if side.visible and side.get_global_rect().has_point(pos):
			return
	_focus_window(null)


func _on_tv() -> bool:
	return ui.has("screen_panel") and focused_window == ui.screen_panel


## Escape first ends what holds the keys: the joystick or the TV SCREEN.
func _let_go_of_keys() -> bool:
	if ui.menu.visible or ui.cart_dialog.visible or ui.type_toggle.button_pressed:
		return false
	if not joystick_held and not _on_tv():
		return false
	_hold_joystick(false)
	if _on_tv():
		_focus_window(null)
	if selected == "KB1":
		_select("")
	return true


## Say that the keys go to the C64; when they no longer do, let go of all.
func _show_typing() -> void:
	if not ui.has("typing_note"):
		return
	var on := _typing()
	ui.typing_note.visible = on
	if not on:
		_release_typed()


var _keys_down := {}  # PC key -> the C64 matrix positions it holds


func _type_key(event: InputEventKey) -> void:
	var code: int = event.physical_keycode if event.physical_keycode != 0 else event.keycode
	if code == KEY_PAGEUP:
		_press_key(Keyboard.RESTORE, event.pressed)
		return
	for k in _keys_down.get(code, []):
		_keys_down.erase(code)
		# Another PC key may hold the same one (SHIFT most of all).
		if not _keys_down.values().any(func(held: Array) -> bool: return held.has(k)):
			_press_key(k, false)
	if event.pressed:
		_keys_down[code] = C64Keys.positions(event)
		for k in _keys_down[code]:
			_press_key(k, true)


func _release_typed() -> void:
	for held in _keys_down.values():
		for k in held:
			_press_key(k, false)
	_keys_down.clear()
	bench.restore_key(false)


## Typing starts or stops: no key stays down behind the player's back.
func _on_typing(on: bool) -> void:
	if on:
		_hold_joystick(false)
	_release_typed()
	if not on and selected == "KB1":
		_select("")  # else the selected keyboard would go on typing
	_show_typing()
	if on and not bench.has_basic():
		ui.log.text = "The board runs our own small KERNAL without BASIC. Choose your ROM images in Settings to get READY for real."


# The keyboard on the table or in the case (#10): click its keys. SHIFT, CTRL
# and C= stay down until the next key, SHIFT LOCK until its next click.
const KEYBOARD_DROP := BOARD_TOP + 0.0016 - 0.04  # its place node over the table
var key_nodes := {}  # "column,row" -> the key's nodes
var keyboard_home := Transform3D.IDENTITY  # its place on the table
var keyboard_cable: Node3D
var _mouse_key := []  # the key under the pressed mouse button
var _key_selected := false  # it was that press that selected the keyboard
var _held_keys := []  # held by a click, until the next key
var _shift_lock := false


func _press_key(k: Array, down: bool) -> void:
	if k == Keyboard.RESTORE:
		bench.restore_key(down)
	else:
		if not down and _shift_lock and k == Keyboard.SHIFT_L:
			return
		bench.key(k[0], k[1], down)
	Keyboard.press(key_nodes, k[0], k[1], down)


## A mouse press on a key types it. Tools in hand come first.
func _key_click(pos: Vector2) -> bool:
	if lead_held != "" or clean_tool != "" or ui.magnifier.button_pressed:
		return false
	var hit := _hit_at(pos)
	if not hit.has("key"):
		return false
	_key_selected = selected != "KB1"
	if _key_selected:
		_select("KB1")
	var k: Array = hit.key
	if hit.lock:
		_shift_lock = not _shift_lock
		_press_key(k, _shift_lock)
	elif k in Keyboard.HOLD:
		if k in _held_keys:
			_held_keys.erase(k)
			_press_key(k, false)
		else:
			_held_keys.append(k)
			_press_key(k, true)
	else:
		_mouse_key = k
		_press_key(k, true)
	return true


func _release_key() -> void:
	_press_key(_mouse_key, false)
	_mouse_key = []
	for k in _held_keys:
		_press_key(k, false)
	_held_keys.clear()


## Contact cleaner on a part (#146), from the can or from the menu.
func _on_clean_contacts(d: String) -> void:
	var err: String = bench.clean_contacts(d)
	ui.log.text = err if err != "" else "The contacts of %s are clean. Switch on and see whether it helped." % d
	_refresh()


func _on_clean_keys() -> void:
	var problem: String = bench.clean_keyboard()
	ui.log.text = problem if problem != "" else "The keyboard's contacts are clean."
	_refresh()


## The ribbon between the keyboard and CN1, when it is plugged in.
func _place_keyboard_cable() -> void:
	if keyboard_cable != null:
		keyboard_cable.queue_free()
		keyboard_cable = null
	if case_closed or bench.has_harness() or bench.is_removed("KB1") or not component_nodes.has("CN1") \
			or not component_nodes.has("KB1"):
		return
	var plug: Vector3 = board_root.global_transform * component_nodes.CN1.get_parent().position
	keyboard_cable = Keyboard.cable(keyboard_home.origin + Vector3(0.1, 0.0, -0.053),
		plug + board_root.basis.y * 0.0115, board_root.basis.z)
	add_child(keyboard_cable)


# The C64C case (#10): its shells lie right of the mat, or closed around the
# board with the keyboard in the upper one.
const CASE_HOME := Vector3(0, 0.042, 0)
const CASE_OFF := Vector3(0.55, 0.04, -0.03)
const CASE_TURN := Basis(Vector3(0, 0, 1), Vector3(0, 1, 0), Vector3(-1, 0, 0))  # its back to the right
const SCREWS_POS := Vector3(0.36, 0.04, 0.12)
const TOOLS_ASIDE := Vector3(0, 0, 0.1)  # the hand tools make room for the front
var case_closed := false
var case_lower: Node3D
var case_upper: Node3D
var case_screws: Node3D
var _case_tween: Tween


func _case_item() -> Dictionary:
	var why := "Switch the power off first." if bench.is_powered() else ""
	if case_closed:
		return RadialMenu.item("Take the case off", -1, "Three screws, then lift the keyboard off and unplug it.",
			_on_case.bind(false), why)
	if why == "" and bench.has_harness():
		why = "Unplug the test harness first."
	if why == "" and bench.is_removed("KB1"):
		why = "Plug the keyboard in first."
	return RadialMenu.item("Put the case on", -1, "Board, keyboard and light into the C64C case, three screws.",
		_on_case.bind(true), why)


func _on_case(closed: bool) -> void:
	if closed:
		_put_tools_away()
		_unhook_all()
		for l in leads:
			_put_lead(l, "")
		if board_flipped:
			ui.flip.button_pressed = false
	_set_case(closed, true)
	ui.log.text = "The computer is in its case." if closed else "The case is off."


func _set_case(closed: bool, animate: bool) -> void:
	if _case_tween:
		_case_tween.kill()
	case_closed = closed
	_place_keyboard_cable()
	case_screws.visible = not closed
	case_screws.get_child(-1).process_mode = PROCESS_MODE_DISABLED if closed else PROCESS_MODE_INHERIT
	var off := Transform3D(CASE_TURN, _spot("case"))
	var on := Transform3D(Basis.IDENTITY, CASE_HOME)
	var shell := on if closed else off
	var key_top := Keyboard.KEY_TOP - KEYBOARD_DROP
	var keys_in := on * C64Case.keyboard_at(key_top)
	var keys := keys_in if closed else keyboard_home
	var kb: Node3D = component_nodes.KB1.get_parent() if component_nodes.has("KB1") else null
	var led := CASE_HOME + C64Case.LED + Vector3(0, C64Case.surface(C64Case.LED.z), 0) if closed else led_home
	_lay_out()
	if not animate or kb == null:
		case_lower.transform = shell
		case_upper.transform = shell
		if kb != null:
			kb.transform = keys
		power_led.position = led
		return
	# Up, across, down: the board is lifted while the lower shell slides under.
	var up := Transform3D(Basis.IDENTITY, Vector3(0, 0.16, 0))
	var t := create_tween().set_trans(Tween.TRANS_SINE).set_ease(Tween.EASE_IN_OUT)
	_case_tween = t
	var lift := func(h: float) -> void:
		board_root.position.y = h
		_place_power_cable()
	if closed:
		t.tween_property(case_upper, "transform", up * case_upper.transform, 0.3)
		t.parallel().tween_property(kb, "transform", up * kb.transform, 0.3)
		t.parallel().tween_method(lift, 0.0, 0.08, 0.3)
		t.tween_property(case_lower, "transform", on, 0.5)
		t.parallel().tween_property(case_upper, "transform", up * on, 0.6)
		t.parallel().tween_property(kb, "transform", up * keys, 0.6)
		t.tween_method(lift, 0.08, 0.0, 0.3)
		t.tween_property(case_upper, "transform", on, 0.4)
		t.parallel().tween_property(kb, "transform", keys, 0.4)
	else:
		t.tween_property(case_upper, "transform", up * on, 0.4)
		t.parallel().tween_property(kb, "transform", up * keys_in, 0.4)
		t.tween_method(lift, 0.0, 0.08, 0.3)
		t.parallel().tween_property(case_upper, "transform", up * off, 0.6)
		t.parallel().tween_property(kb, "transform", keys, 0.6)
		t.tween_property(case_lower, "transform", off, 0.5)
		t.tween_method(lift, 0.08, 0.0, 0.3)
		t.parallel().tween_property(case_upper, "transform", off, 0.3)
	t.parallel().tween_property(power_led, "position", led, 0.3)


# ---------------------------------------------------------- workspace ----
# #113: a left drag on a thing on the table moves it, on anything else it
# moves the view. The computer, the supply, the drive and the TV stay where
# they are (Workspace.FIXED). An item is an
# instrument's name, "PSU", "KB1" or "part:" and a designator for a loose part;
# all but the loose parts are remembered (workspace.gd).
var workspace := Workspace.new()
var item_home := {}  # item -> its place (Vector3) until the player moves it
var _item_rects := {}  # item -> its footprint relative to its place
var _moving := {}  # the item being dragged: {name, height, offset, taken, had, bounds}


func _item_node(name: String) -> Node3D:
	if name.begins_with("part:"):
		return table_parts[name.trim_prefix("part:")].node
	match name:
		"tv": return tv_node
		"drive": return floppy
		"datasette": return datasette
		"case": return case_lower
		"screws": return case_screws
		"PSU", "KB1": return component_nodes[name].get_parent()
	return instruments[name]


## The movable item a ray hit (see _hit_at), or "".
func _item_of(hit: Dictionary) -> String:
	var name: String = hit.get("instrument", "")
	var d: String = hit.get("d", "")
	if name in ["drive_cable", "datasette_cable", "joystick_cable"]:
		return ""
	if name.begins_with("scope_"):
		name = "scope"
	if hit.get("table", false):
		return "part:" + d
	if d != "" and component_data[d].get("off_board", false):
		name = d
	if name in ["case", "KB1"] and (case_closed or (_case_tween != null and _case_tween.is_running())):
		return ""  # that is the computer
	return "" if name in Workspace.FIXED else name


## An item's footprint when it lies at `at`. Items never turn, so it is
## measured once.
func _item_rect(name: String, at: Vector2) -> Rect2:
	if not _item_rects.has(name):
		var node := _item_node(name)
		var r := Workspace.footprint(node)
		r.position -= Vector2(node.global_position.x, node.global_position.z)
		if name.begins_with("part:"):  # may be another part next time
			return Rect2(r.position + at, r.size)
		_item_rects[name] = r
	return Rect2(_item_rects[name].position + at, _item_rects[name].size)


## Where an item belongs now: where the player put it, or its home. What lies
## in the way of the closed case makes room for it.
func _spot(name: String) -> Vector3:
	var home: Vector3 = item_home[name]
	if not workspace.places.has(name):
		var aside: bool = case_closed and (name == "logic" or (TOOL_SPOTS.has(name) and home.z > 0.1))
		return home + (TOOLS_ASIDE if aside else Vector3.ZERO)
	var at: Vector2 = workspace.places[name]
	var r := _item_rect(name, at)
	if case_closed and not name in ["case", "KB1"]:
		var closed := _computer_rect()
		if r.intersects(closed):
			at.y += closed.end.y - r.position.y if at.y > 0.0 else closed.position.y - r.end.y
			r = _item_rect(name, at)
	var home_on_mat := is_equal_approx(home.y, 0.042)
	var on_mat := r.intersects(Rect2(-MAT / 2.0, MAT))
	return Vector3(at.x, home.y + (0.002 if on_mat else 0.0) - (0.002 if home_on_mat else 0.0), at.y)


## The table under the board, or under the closed case.
func _computer_rect() -> Rect2:
	if case_closed:
		return Rect2(-C64Case.X, C64Case.BACK, 2.0 * C64Case.X, C64Case.FRONT - C64Case.BACK).grow(0.004)
	var size: Vector2 = bench.board_size_mm() * MM
	return Rect2(-size / 2.0, size).grow(0.01)


## Footprints of everything on the table but `name`.
func _taken(name: String) -> Array[Rect2]:
	var all: Array[Rect2] = []
	for other: String in item_home:
		if other == name or (other in ["KB1", "screws"] and case_closed):
			continue
		var at := _spot(other)
		all.append(_item_rect(other, Vector2(at.x, at.z)))
	for d in table_parts:
		if "part:" + d != name:
			all.append(table_parts[d].spot)
	return all


## Put every item where it belongs; the keyboard and the case are _set_case's.
func _lay_out() -> void:
	for name in item_home:
		if not name in ["case", "KB1"]:
			_put_item(name, _spot(name))


func _put_item(name: String, at: Vector3) -> void:
	_item_node(name).position = at
	match name:
		"case":
			case_upper.position = at
		"KB1":
			keyboard_home.origin = at
			_place_keyboard_cable()
		"PSU":
			_place_power_cable()
		"drive":
			_place_drive_cable()
		"datasette":
			_place_deck_cable()
		"scope":
			_place_probes()
		"joystick":
			_place_joystick_cable()


## A drag starts at `pos`: take hold of the item there, if any.
func _grab_item(pos: Vector2) -> void:
	_moving = {}
	var hit := _hit_at(pos)
	var name := _item_of(hit)
	if name == "":
		return
	var node := _item_node(name)
	var at := Vector2(node.position.x, node.position.z)
	var r := _item_rect(name, at)
	var taken := _taken(name)
	taken.append(_computer_rect())
	# The height of the point grabbed: it stays under the cursor.
	_moving = {"name": name, "height": hit.pos.y, "offset": at - Vector2(hit.pos.x, hit.pos.z), "taken": taken,
		"had": Workspace.overlaps(r, taken), "bounds": Workspace.TABLE.merge(r)}
	_hover("")


func _move_item(pos: Vector2) -> void:
	var from := camera.project_ray_origin(pos)
	var p: Variant = Plane(Vector3.UP, _moving.height).intersects_ray(from, camera.project_ray_normal(pos))
	if p == null or from.distance_to(p) > DRAG_REACH:
		return
	var name: String = _moving.name
	var node := _item_node(name)
	var at := Vector2(node.position.x, node.position.z)
	var by := Workspace.step(_item_rect(name, at), Vector2(p.x, p.z) + _moving.offset - at, _moving.bounds,
		_moving.taken, _moving.had)
	if by == Vector2.ZERO:
		return
	if not name.begins_with("part:"):
		workspace.places[name] = at + by
		_put_item(name, _spot(name))
		return
	var part: Dictionary = table_parts[name.trim_prefix("part:")]
	var was_on_mat := Rect2(-MAT / 2.0, MAT).intersects(part.spot)
	part.spot.position += by
	var on_mat := Rect2(-MAT / 2.0, MAT).intersects(part.spot)
	node.position += Vector3(by.x, 0.002 * (int(on_mat) - int(was_on_mat)), by.y)
	part.label.position += Vector3(by.x, 0, by.y)


func _drop_item() -> void:
	if _moving.is_empty():
		return
	if not _moving.name.begins_with("part:"):
		workspace.save()
	_moving = {}


## What the player had put where a fixed thing stands now goes home: settings
## from when those could be moved, or from before the datasette moved (#155).
func _clear_fixed_spots() -> void:
	var crowded := workspace.had_fixed
	for name: String in workspace.places.keys():
		var r := _item_rect(name, workspace.places[name])
		for fixed: String in Workspace.FIXED:
			var home: Vector3 = item_home[fixed]
			if r.intersects(_item_rect(fixed, Vector2(home.x, home.z))):
				workspace.places.erase(name)
				crowded = true
				break
	if not crowded:
		return
	workspace.save()
	keyboard_home.origin = _spot("KB1")
	_set_case(case_closed, false)


## Settings: everything back to where it was in a new game; loose parts are
## laid behind the board again.
func _reset_workspace() -> void:
	workspace.reset()
	_show_in_hand("")
	keyboard_home.origin = _spot("KB1")
	_set_case(case_closed, false)
	_place_keyboard_cable()
	for d in table_parts.keys():
		table_parts[d].node.queue_free()
		table_parts.erase(d)
		_sync_table(d)


# The supply's cable (#110): in CN7, or its plug lies beside the brick.
var power_cable: Node3D


func _place_power_cable() -> void:
	if power_cable != null:
		power_cable.queue_free()
		power_cable = null
	if not component_nodes.has("PSU") or not component_nodes.has("CN7"):
		return
	var brick: Vector3 = component_nodes.PSU.get_parent().position
	var depth: float = component_data.PSU.size_mm.y * MM / 2.0
	var from := brick + Vector3(0, 0.008, depth)
	if bench.is_removed("PSU"):
		power_cable = PowerCable.build(from, Vector3(brick.x + 0.045, 0.042 + PowerCable.PLUG_R, brick.z - 0.03),
			Vector3(0, 0, 1), "PSU")
	else:
		var port: Transform3D = component_nodes.CN7.global_transform
		var out := port.basis.x.normalized()
		power_cable = PowerCable.build(from, port.origin + out * 0.0135, out, "CN7")
	add_child(power_cable)


## New ROM images from the settings; returns what is wrong.
func _on_roms_changed() -> void:
	var s: RomSettings = ui.settings
	var problems: Array[String] = [bench.set_roms(s.data.basic, s.data.kernal, s.data.chargen)]
	if s.data.disk != _own_disk:  # else what was saved on it would be lost
		_own_disk = s.data.disk
		problems.append(bench.set_own_disk(_own_disk))
	if s.data.tape != _own_tape:  # else the cassette would be rewound
		_own_tape = s.data.tape
		problems.append(bench.set_own_tape(s.paths.tape.get_file(), _own_tape))
		_show_deck(0.0)
	s.show_result(problems, bench.has_basic(), bench.is_powered())


func _unhandled_input(event: InputEvent) -> void:
	# The left panel lets wheel events through when it has nothing to scroll;
	# nothing over it may move the camera or pick parts behind it.
	if event is InputEventMouse and not _left_down and not _wiping and _over_panel(event.position):
		_hover("")
		if clean_node != null:
			clean_node.visible = false
		if ui.has("loupe"):
			ui.loupe.visible = false
		return
	if event is InputEventMouseMotion:
		if _left_down and not event.button_mask & MOUSE_BUTTON_MASK_LEFT:
			_left_down = false  # let go over a panel, which kept the event
			_drop_item()
		if _wiping and not event.button_mask & MOUSE_BUTTON_MASK_LEFT:
			_stop_wiping()
		if not _mouse_key.is_empty() and not event.button_mask & MOUSE_BUTTON_MASK_LEFT:
			_release_key()
		if not _mouse_key.is_empty() and event.position.distance_to(_left_from) >= KEY_DRAG_START \
				and _item_of({"d": "KB1"}) != "":
			# Not typing but moving the keyboard.
			_release_key()
			if _key_selected:
				_select("")
			_left_down = true
			_dragging = false
		if clean_tool != "":
			_clean_move(event.position)
		_carry_lead(event.position)
		if _left_down:
			_drag_to(event.position)
		var over := _hit_at(event.position) if event.button_mask == 0 else {}
		hovered_pin = over.get("pin", -1)
		hovered_pad = over.get("pad", "")
		_hover(over.get("d", ""), event.position)
		_hover_instrument(over.get("instrument", ""), event.position)
		_move_loupe(event.position)
		var pan: bool = event.button_mask & MOUSE_BUTTON_MASK_MIDDLE or (
			event.button_mask & MOUSE_BUTTON_MASK_RIGHT and event.shift_pressed)
		if pan:
			_pan(-event.relative * cam_dist * 0.0015)
		elif event.button_mask & MOUSE_BUTTON_MASK_RIGHT and _right_moved(event.position):
			cam_yaw -= event.relative.x * 0.005
			cam_pitch = clampf(cam_pitch - event.relative.y * 0.005, CAM_PITCH_TOP, -0.2)
			_update_camera()
	elif event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT:
		if event.pressed:
			if clean_tool != "" and _clean_press(event.position):
				return
			_left_from = event.position
			if _key_click(event.position):
				return
			_left_down = true
			_left_double = event.double_click
			_dragging = false
		elif _wiping:
			_stop_wiping()
		elif not _mouse_key.is_empty():
			_release_key()
		elif _left_down:
			_left_down = false
			_drop_item()
			if not _dragging:
				_click(_left_from, _left_double)
	elif event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_RIGHT:
		if event.pressed:
			_right_from = event.position
			_right_click = true
		elif _right_click and not event.shift_pressed:
			_right_click = false
			_open_menu(event.position)
	elif event is InputEventMouseButton and event.pressed:
		match event.button_index:
			MOUSE_BUTTON_WHEEL_UP:
				cam_dist = maxf(CAM_DIST_MIN, cam_dist * 0.9)
				_update_camera()
			MOUSE_BUTTON_WHEEL_DOWN:
				cam_dist = minf(CAM_DIST_MAX, cam_dist * 1.1)
				_update_camera()
	elif event is InputEventKey and event.pressed and event.keycode == KEY_F9:
		_show_screen_panel(not ui.screen_panel.visible)
	elif event is InputEventKey and event.pressed and event.keycode == KEY_HOME:
		cam_target = CAM_TARGET_HOME
		_update_camera()


# ----------------------------------------------------- context menu ----
# #99: a right click opens a ring of actions for what is under the mouse: a
# pin, a part or the board; a right drag still turns the view.
var _right_from := Vector2.ZERO
var _right_click := false  # pressed and not moved yet
var _menu_before := ["", ""]  # log and reading before the action
var _menu_shown := 0


## The right button is dragging, not clicking (then there is no menu).
func _right_moved(pos: Vector2) -> bool:
	if _right_click and pos.distance_to(_right_from) >= DRAG_START:
		_right_click = false
	return not _right_click


func _open_menu(pos: Vector2) -> void:
	_hover("")
	var hit := _hit_at(pos)
	var d: String = hit.get("d", "")
	if hit.has("instrument"):
		# The menu of the joystick is that of its plug.
		_use_instrument("joystick_cable" if hit.instrument == "joystick" else hit.instrument)
		return
	if d == "":
		_board_menu(pos)
		return
	_select(d)
	if hit.get("pin", -1) >= 0 and not bench.is_removed(d):
		_select_pin(hit.pin)
		_pin_menu(pos, d, hit.pin)
	else:
		_part_menu(pos, d)


func _show_menu(pos: Vector2, title: String, items: Array[Dictionary]) -> void:
	ui.menu_result.visible = false
	ui.menu.open(pos, title, items)


## Actions on a part: in the board, on the table, or its empty place.
func _part_menu(pos: Vector2, d: String) -> void:
	var items: Array[Dictionary] = []
	var live := "Switch the power off first." if bench.is_powered() else ""
	var plugged: bool = component_data[d].get("plugged", false)
	if d == "KB1" and case_closed:
		live = "Take the case off first."
	var look: int = costs.get("measure", 1)
	if bench.is_removed(d):
		var cost: int = bench.install_cost(d, false)
		items.append(RadialMenu.item("Plug it in" if plugged else "Put it back", cost,
			"The same part again (a faulty one stays faulty).", _on_install.bind(false), live))
		items.append(RadialMenu.item("Fit a good one", cost,
			"A tested part from the spares drawer.", _on_install.bind(true), live))
		if component_data[d].get("takes_socket", false) and not bench.is_socketed(d):
			var with_socket: int = bench.install_cost(d, true)
			var hint := "Solder a socket in first: next time the chip comes out for %d." % costs.get("socket_swap", 1)
			items.append(RadialMenu.item("Put back in a socket", with_socket, hint, _on_install.bind(false, true), live))
			items.append(RadialMenu.item("Good one in a socket", with_socket, hint, _on_install.bind(true, true), live))
		if component_data[d].get("takes_socket", false):
			items.append(_try_item(d, ""))
		if not plugged:
			items.append(RadialMenu.item("Take in hand", -1, "Look at it from all sides.", _show_in_hand.bind(d)))
	else:
		if not component_data[d].get("connector", false):
			var verb := "Desolder"
			if plugged:
				verb = "Unplug"
			elif bench.is_socketed(d) or d == "F1":
				verb = "Pull out"
			items.append(RadialMenu.item(verb, bench.remove_cost(d),
				"Take it out to look at it, or to try the board without it.", _on_remove, live))
			items.append(RadialMenu.item("Replace", bench.replace_cost(d),
				"Take it out and fit a known good part in one go.", _on_replace, live))
		if component_data[d].get("takes_socket", false):
			items.append(_try_item(d, live))
		items.append(RadialMenu.item("Touch", look, "How warm is it?", _measure.bind("touch")))
		items.append(RadialMenu.item("Smell", look, "Burnt? Leaking?", _measure.bind("nose")))
		items.append(RadialMenu.item("Magnifier", look, "Look for visible damage.", _magnify.bind(d)))
		if bench.is_socketed(d) or component_data[d].get("connector", false):
			items.append(RadialMenu.item("Contact cleaner", costs.get("clean_contacts", 2),
				"Spray the contacts and work it in: takes oxide off.", _on_clean_contacts.bind(d), live))
	if not bench.alternatives(d).is_empty():
		items.append(RadialMenu.item("Something else", -1, "Modern and odd parts that go in here, just for fun.",
			func() -> void: _alternatives_menu.call_deferred(pos, d)))
	if d == "M1" and bench.alternative("M1") == "":
		var open: bool = bench.lid_off()
		items.push_front(RadialMenu.item("Put the lid on" if open else "Take the lid off",
			-1 if open else costs.get("lid", 2), "The amplifier for the TV signal is in the can.",
			_on_lid.bind(not open), live if live != "" or not board_flipped else "Turn the board over first."))
	if d == "CN4":
		items.append(_drive_item())
	if d in JOYSTICK_PORTS:
		items.append(_joystick_item(d))
	if d == "CN3":
		items.append(_deck_item())
	if d == "CN6":
		items.append_array(_freezer_items())
		if bench.has_cart():
			items.append(RadialMenu.item("Pull the cartridge", -1, bench.cart_name(), _on_cart.bind(false), live))
		items.append(RadialMenu.item("Another cartridge" if bench.has_cart() else "Plug in a cartridge", -1,
			"Choose one of your .crt files or of our test cartridges.", _choose_cart))
	if d == "CN1":
		var kb_in: bool = not bench.is_removed("KB1")
		items.append(RadialMenu.item("Unplug the keyboard" if kb_in else "Plug in the keyboard",
			bench.remove_cost("KB1") if kb_in else bench.install_cost("KB1", false),
			"The keyboard's ribbon cable.", _on_cable.bind("KB1", not kb_in),
			"Take the case off first." if case_closed else live))
	if d == "SW1" and not bench.is_removed("SW1"):
		items.push_front(_power_item())
	if d == "CN7":
		items.append(_power_item())
		var plugged_in: bool = not bench.is_removed("PSU")
		items.append(RadialMenu.item("Unplug the supply" if plugged_in else "Plug in the supply",
			bench.remove_cost("PSU") if plugged_in else bench.install_cost("PSU", false),
			"The cable from the power supply.", _on_cable.bind("PSU", not plugged_in), live))
	if d == "KB1":
		items.append(RadialMenu.item("Clean contacts", costs.get("clean_keys", 4),
			"Open the keyboard and clean the pads under the keys: brings single dead keys back.", _on_clean_keys, live))
		items.append(_case_item())
	items.append(RadialMenu.item("Zoom in", -1, "Look straight down at it.", focus_on.bind(d)))
	_show_menu(pos, d, items)


## The machine's switch, at SW1 (#122) and at the supply's plug (#110).
func _power_item() -> Dictionary:
	var on: bool = bench.is_powered()
	return RadialMenu.item("Power off" if on else "Power on", 0 if on else costs.get("power_on", 1),
		"Switch the C64 %s." % ("off" if on else "on"),
		func() -> void: ui.power.button_pressed = not on,
		"Plug the power supply's cable in first." if bench.is_removed("PSU") else "")


## Plug in or pull the cable of the supply or the keyboard, at its connector.
func _on_cable(d: String, plug: bool) -> void:
	_select(d)
	if plug:
		_on_install(false)
	else:
		_on_remove()


func _try_item(d: String, why: String) -> Dictionary:
	return RadialMenu.item("Try in another C64", bench.try_chip_cost(d),
		"Does a working C64 still work with this chip? It comes back afterwards.", _on_try_chip.bind(d), why)


## #87: the chip visits a working C64; say how that one behaved.
func _on_try_chip(d: String) -> void:
	var r: Dictionary = bench.try_chip(d)
	if r.has("error"):
		ui.log.text = r.error
		return
	var tv: String = {"ready": "READY on the TV", "black": "black screen", "garbage": "garbage on the screen",
		"no_signal": "no picture at all"}.get(r.screen, r.screen)
	var sound: String = {"ok": "sound fine", "silent": "no sound", "filter": "thin sound, no filter",
		"garbled": "wrong notes"}.get(r.audio, r.audio)
	var keys: String = {"ok": ", keyboard fine", "dead_keys": ", some keys dead"}.get(r.keyboard, "")
	if r.disk == "no_answer":
		keys += ", disk drive not found"
	ui.log.text = "The other C64 with this %s: %s, %s%s.\n%s" % [d, tv, sound, keys,
		"The chip is good, look elsewhere." if r.good else "The chip is bad."]
	_after_part_change(d)


## Actions on one pin; it is the selected one by now.
func _pin_menu(pos: Vector2, d: String, pin: int) -> void:
	var m: int = costs.get("measure", 1)
	var off := "Switch the power off first." if bench.is_powered() else ""
	var to := "against " + _black_name()
	var items: Array[Dictionary] = [
		RadialMenu.item("DC V", m, "Voltage %s." % to, _measure.bind("dc")),
		RadialMenu.item("AC V", m, "AC voltage %s." % to, _measure.bind("ac")),
		RadialMenu.item("Logic probe", costs.get("probe", 1), "Low, high, pulsing or floating.", _measure.bind("logic")),
		RadialMenu.item("Scope", costs.get("probe", 1), "Hook the active scope probe here.", _on_scope),
		RadialMenu.item("Ω", m, "Resistance %s." % to, _measure.bind("ohm"), off),
		RadialMenu.item("Diode", m, "Diode test %s." % to, _measure.bind("diode"), off),
		RadialMenu.item("Resolder", costs.get("reflow", 2), "Fresh solder: mends a cold or cracked joint.", _on_reflow, off),
		RadialMenu.item("Wire bridge", costs.get("bridge", 4), "A wire to its net: mends a broken trace.", _on_bridge, off),
	]
	if leads.black.part == d and leads.black.pin == pin:
		items.append(RadialMenu.item("Black to GND", -1, "Put the black probe back on GND.", _set_black_gnd))
	else:
		items.append(RadialMenu.item("Black probe", -1, "Leave the meter's black probe here instead of on GND.", _set_black_here))
	items.append(RadialMenu.item("Whole %s" % d, -1, "Actions on the part.", _part_menu.bind(pos, d)))
	_show_menu(pos, "%s pin %s\n%s" % [d, _pin_label(d, pin), _pin_name(d, pin)], items)


## Actions on the whole machine: a click beside the parts.
func _board_menu(pos: Vector2) -> void:
	var on: bool = bench.is_powered()
	var live := "Switch the power off first." if on else ""
	var flip := func(b: Button) -> void: b.button_pressed = not b.button_pressed
	var m: int = costs.get("measure", 1)
	var cart: int = costs.get("cartridge", 1)
	var items: Array[Dictionary] = [
		RadialMenu.item("Power off" if on else "Power on", 0 if on else costs.get("power_on", 1), "The machine's switch.",
			flip.bind(ui.power)),
		RadialMenu.item("Multimeter", -1, "Open the meter from the table.", _use_instrument.bind("meter")),
		RadialMenu.item("Tools away", -1, "Put everything in your hands back on the table. Also Escape.", _put_tools_away),
		RadialMenu.item("Turn over", -1, "Solder side up, or back.", flip.bind(ui.flip)),
		RadialMenu.item("Thermal camera", 0 if thermal_on else m, "Colours by temperature.", flip.bind(ui.thermal)),
		RadialMenu.item("Wait 30 s", 1, "Parts warm up or cool down.", _on_wait),
		RadialMenu.item("Diag cart", 0 if ui.cart.button_pressed else cart, "Plug it in or out.", flip.bind(ui.cart), live),
		RadialMenu.item("SID test cart", 0 if ui.sid_cart.button_pressed else cart, "Plug it in or out.",
			flip.bind(ui.sid_cart), live),
		RadialMenu.item("Test harness", 0 if ui.harness.button_pressed else cart, "Plug it in or out.",
			flip.bind(ui.harness), live),
		_case_item(),
	]
	_show_menu(pos, "Board", items)


## Empty the two texts, so that _menu_done sees which one the action wrote.
func _menu_start() -> void:
	_menu_before = [ui.log.text, ui.reading.text]
	ui.log.text = ""
	ui.reading.text = ""


## Show what an action said right there: the panel may be scrolled away.
func _menu_done(at: Vector2) -> void:
	var text: String = ui.reading.text if ui.reading.text != "" else ui.log.text
	if ui.log.text == "":
		ui.log.text = _menu_before[0]
	if ui.reading.text == "":
		ui.reading.text = _menu_before[1]
	if text != "" and not ui.menu.visible:
		_show_result(text, at)


## A line of text by the mouse for a few seconds.
func _show_result(text: String, at: Vector2) -> void:
	ui.menu_result.text = text
	ui.menu_result.reset_size()
	var room := get_viewport().get_visible_rect().size
	ui.menu_result.position = Vector2(clampf(at.x - ui.menu_result.size.x / 2.0, 8.0,
		maxf(8.0, room.x - ui.menu_result.size.x - 8.0)), at.y - 60.0)
	ui.menu_result.visible = true
	_menu_shown += 1
	var mine := _menu_shown
	get_tree().create_timer(4.0).timeout.connect(func() -> void:
		if mine == _menu_shown:
			ui.menu_result.visible = false)


# Left button in the 3D view (#94): a click picks, on release; moving further
# than DRAG_START with the button down slides the scene instead.
const DRAG_START := 6.0  # canvas units a shaky click may move
const KEY_DRAG_START := 20.0  # the same on a key of the keyboard: a wobbly press still types
const DRAG_REACH := 3.0  # metres: grabbing the table further off gets wild
var _left_down := false
var _left_double := false
var _left_from := Vector2.ZERO
var _dragging := false
var _drag_last := Vector2.ZERO


func _click(pos: Vector2, double: bool) -> void:
	var hit := _hit_at(pos)
	if hit.get("instrument", "") != "joystick":
		_hold_joystick(false)
	if hit.has("instrument"):
		_use_instrument(hit.instrument)
		return
	var d := _pick_hit(hit)
	if d == "" and selected == "KB1":
		_select("")  # a click beside the keyboard stops typing on it
	var ground := _ground_under(pos, hit) if lead_held == "black" else {}
	if not ground.is_empty():
		_clip_ground(ground.name, ground.spot)
	elif hit.get("pad", "") != "":
		_pin_clicked(hit)
	elif lead_held != "":
		hit = _pin_near(pos)
		if not hit.is_empty():
			_pick_hit(hit)
			_pin_clicked(hit)
	if double and lead_held == "" and d != "" and d != hand_part:
		focus_on(d)


## Drag the thing grabbed, or the scene, so that the point grabbed stays under
## the cursor.
func _drag_to(pos: Vector2) -> void:
	if not _dragging:
		if pos.distance_to(_left_from) < DRAG_START:
			return
		_dragging = true
		_drag_last = _left_from
		if _focus_tween:
			_focus_tween.kill()
		_grab_item(_left_from)
	if not _moving.is_empty():
		_move_item(pos)
		return
	var from: Variant = _bench_point(_drag_last)
	var to: Variant = _bench_point(pos)
	if from != null and to != null:
		_move_target(from - to)
	else:
		_pan((_drag_last - pos) * cam_dist * 0.0015)
	_drag_last = pos


## Where the mouse points on the plane of the board; null near the horizon.
func _bench_point(pos: Vector2) -> Variant:
	var from := camera.project_ray_origin(pos)
	var p: Variant = Plane(Vector3.UP, BOARD_TOP).intersects_ray(from, camera.project_ray_normal(pos))
	return p if p != null and from.distance_to(p) < DRAG_REACH else null


func _over_panel(pos: Vector2) -> bool:
	for key in ["panel", "hand_panel", "tools_panel", "screen_panel", "scope_panel", "phone_panel"]:
		if ui.has(key) and ui[key].visible and ui[key].get_global_rect().has_point(pos):
			return true
	return false


## Slide the camera over the table: x = to the right, y = away from the viewer
## (in screen terms), in metres.
func _pan(d: Vector2) -> void:
	var right := camera.global_basis.x
	right.y = 0
	var fwd := -camera.global_basis.z
	fwd.y = 0
	if fwd.length() < 0.01:
		fwd = -camera.global_basis.y  # looking straight down
		fwd.y = 0
	_move_target(right.normalized() * d.x - fwd.normalized() * d.y)


func _move_target(by: Vector3) -> void:
	cam_target += by
	cam_target.x = clampf(cam_target.x, -0.6, 0.6)
	cam_target.z = clampf(cam_target.z, -0.6, 0.4)
	_update_camera()


## WASD panning, held keys; ignored while a text field has focus.
func _physics_process(delta: float) -> void:
	if get_viewport().gui_get_focus_owner() is LineEdit:
		return
	if _typing() or joystick_held:
		return
	var d := Vector2.ZERO
	if Input.is_physical_key_pressed(KEY_A): d.x -= 1
	if Input.is_physical_key_pressed(KEY_D): d.x += 1
	if Input.is_physical_key_pressed(KEY_W): d.y += 1
	if Input.is_physical_key_pressed(KEY_S): d.y -= 1
	if d != Vector2.ZERO:
		_pan(d.normalized() * cam_dist * PAN_KEY_SPEED * delta)


## Select the part under the cursor; returns its designator or "".
func _pick(screen_pos: Vector2) -> String:
	return _pick_hit(_hit_at(screen_pos))


## Select what a ray hit (see _hit_at): the part, and the pin when it was a
## leg, pad or joint.
func _pick_hit(hit: Dictionary) -> String:
	var d: String = hit.get("d", "")
	if d != "":
		_select(d)
		if hit.get("pin", -1) >= 0:
			_select_pin(hit.pin)
		if hit.get("table", false):
			_show_in_hand(d)
		if ui.magnifier.button_pressed:
			_magnify(d)
	return d


## The part under the mouse, or "".
func _part_at(screen_pos: Vector2) -> String:
	return _hit_at(screen_pos).get("d", "")


## What is under the mouse: {} or {d, pin, pad}; pin = -1 when the hit is the
## body or a pad whose pin the simulation does not model.
func _hit_at(screen_pos: Vector2) -> Dictionary:
	var from := camera.project_ray_origin(screen_pos)
	return _hit_ray(from, from + camera.project_ray_normal(screen_pos) * 5.0)


func _hit_ray(from: Vector3, to: Vector3) -> Dictionary:
	var hit := get_world_3d().direct_space_state.intersect_ray(
		PhysicsRayQueryParameters3D.create(from, to))
	if hit and hit.collider.has_meta("designator"):
		var c: Object = hit.collider
		var found := {"d": c.get_meta("designator"), "pin": c.get_meta("pin", -1), "pad": c.get_meta("pad", ""),
			"table": c.get_meta("table", false), "pos": hit.position}
		if c.has_meta("key"):
			found.key = c.get_meta("key")
			found.lock = c.get_meta("lock")
		return found
	if hit and hit.collider.has_meta("instrument"):
		return {"instrument": hit.collider.get_meta("instrument"), "pos": hit.position}
	return {}


## Choose a pin in the PART section's pin list (after _select).
func _select_pin(pin: int) -> void:
	for i in ui.pin_select.item_count:
		if ui.pin_select.get_item_id(i) == pin:
			ui.pin_select.select(i)
			pin_chosen = pin >= 0
			return


## The player chose a pin in the list: the probe in use follows.
func _pin_chosen(pin: int) -> void:
	pin_chosen = pin >= 0
	if pin_chosen:
		_pin_clicked({"d": selected, "pin": pin, "pad": str(pin), "pos": Vector3.INF})


## A pin was picked: the probe in the player's hand goes there.
func _pin_clicked(hit: Dictionary) -> void:
	if lead_held != "":
		_lead_click(hit)
	elif ui.scope_panel.visible:
		_scope_click(hit)


# ---------------------------------------------------------- oscilloscope ----
# Roadmap step 4: a floating scope screen, 10 x 8 divisions, live traces
# of the two pins the probes hang on (#95). While it is open, clicking a pin
# moves the active probe there.
const SCOPE_W := 400
const SCOPE_H := 320
const TIMEBASES := [["100 ms", 100e-3], ["10 ms", 10e-3], ["1 ms", 1e-3], ["100 µs", 100e-6], ["10 µs", 10e-6],
	["1 µs", 1e-6], ["100 ns", 100e-9]]
const VOLTS_DIV := [0.5, 1.0, 2.0, 5.0, 10.0]
const CH_COLORS := [Color(1.0, 0.85, 0.15), Color(0.3, 0.6, 1.0)]
const PROBE_COLORS := [Color(0.95, 0.72, 0.02), Color(0.05, 0.22, 0.85)]  # under the bench lamp
const CH_NAMES := ["Yellow", "Blue"]
## Channels: part "" = probe not hooked; spot = where it hangs, in the frame
## of board_root; node = the probe in the scene.
var scope_ch: Array[Dictionary] = [_new_channel(), _new_channel()]
var scope_active := 0
var probe_root: Node3D
var pin_chosen := false  # the pin in the list is the player's choice, not just the first one
var _scope_t := 0.0


func _build_scope_panel(layer: CanvasLayer) -> void:
	var panel := PanelContainer.new()
	var sb := StyleBoxFlat.new()
	sb.bg_color = Color(0.08, 0.08, 0.1, 0.95)
	sb.set_corner_radius_all(4)
	sb.set_content_margin_all(6)
	panel.add_theme_stylebox_override("panel", sb)
	panel.visible = false
	layer.add_child(panel)
	var box := VBoxContainer.new()
	panel.add_child(box)
	var head := HBoxContainer.new()
	box.add_child(head)
	var title := _label(head, "OSCILLOSCOPE", 13)
	title.add_theme_color_override("font_color", ACCENT)
	title.mouse_filter = Control.MOUSE_FILTER_STOP
	title.mouse_default_cursor_shape = Control.CURSOR_MOVE
	title.gui_input.connect(func(e: InputEvent) -> void:
		if e is InputEventMouseMotion and e.button_mask & MOUSE_BUTTON_MASK_LEFT:
			panel.position += e.relative)
	title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	ui.timebase = OptionButton.new()
	for tb in TIMEBASES:
		ui.timebase.add_item(tb[0] + "/div")
	ui.timebase.select(2)
	ui.timebase.item_selected.connect(func(_i: int) -> void: _capture_scope())
	head.add_child(ui.timebase)
	var close := Button.new()
	close.text = "✕"
	close.pressed.connect(func() -> void: panel.visible = false)
	head.add_child(close)
	var screen := Control.new()
	screen.custom_minimum_size = Vector2(SCOPE_W, SCOPE_H)
	screen.draw.connect(_draw_scope.bind(screen))
	box.add_child(screen)
	# One row per probe: the button says which one the next click moves.
	var group := ButtonGroup.new()
	ui.scope_probe = []
	ui.scope_info = []
	for i in 2:
		var row := HBoxContainer.new()
		box.add_child(row)
		var b := Button.new()
		b.toggle_mode = true
		b.button_group = group
		b.button_pressed = i == scope_active
		b.text = CH_NAMES[i]
		b.custom_minimum_size.x = 76
		b.tooltip_text = "Click a pin to hook the %s probe on it." % CH_NAMES[i].to_lower()
		for state in ["font_color", "font_hover_color", "font_pressed_color", "font_hover_pressed_color"]:
			b.add_theme_color_override(state, CH_COLORS[i])
		b.pressed.connect(func() -> void:
			scope_active = i
			_hold_lead(""))
		row.add_child(b)
		ui.scope_probe.append(b)
		ui.scope_info.append(_label(row, ""))
	ui.scope_hint = _label(box, "", 12)
	panel.visibility_changed.connect(func() -> void: probe_root.visible = panel.visible)
	probe_root.visible = false
	ui.scope_panel = panel
	_add_window(panel, title)
	ui.scope_screen = screen


static func _new_channel() -> Dictionary:
	return {"part": "", "pin": 0, "trace": PackedVector2Array(), "vdiv": 2.0,
		"zero": 4.0, "spot": Vector3.ZERO, "node": null}


## Open the scope; a pin the player had already chosen gets the active probe.
func _on_scope() -> void:
	_hold_lead("")
	if not ui.scope_panel.visible:
		_open_beside(ui.scope_panel, ui.meter_panel)
	ui.scope_hint.text = "Click a pin to hook the chosen probe on it."
	if pin_chosen and selected != "":
		_scope_hook(selected, ui.pin_select.get_item_id(ui.pin_select.selected))
	_capture_scope()


## A click on an input of the scope (#149): its probe is the one to move.
func _take_scope_probe(i: int) -> void:
	scope_active = i
	ui.scope_probe[i].button_pressed = true
	_hold_lead("")
	if not ui.scope_panel.visible:
		_open_beside(ui.scope_panel, ui.meter_panel)
	ui.scope_hint.text = "Click a pin to hook the %s probe on it." % CH_NAMES[i].to_lower()
	_capture_scope()


## A click on a leg, pad or joint while the scope is open.
func _scope_click(hit: Dictionary) -> void:
	if hit.get("pin", -1) < 0:
		ui.scope_hint.text = "%s pin %s is not simulated yet." % [hit.d, hit.pad]
		return
	_scope_hook(hit.d, hit.pin, hit.pos)


## Hang the active probe on a pin. Only a move to another pin costs effort.
## near = the point clicked: a pin with more pads takes the closest one.
func _scope_hook(d: String, pin: int, near := Vector3.INF) -> void:
	if d == "" or pin < 0:
		return
	if bench.is_removed(d):
		ui.scope_hint.text = "%s is out of the board: nothing to measure." % d
		return
	var ch := scope_ch[scope_active]
	if ch.part != d or ch.pin != pin:
		bench.use_scope(d, pin)
		ch.part = d
		ch.pin = pin
		_refresh()
	elif near == Vector3.INF:
		return
	ch.spot = _pin_spot(d, pin, near)
	ui.scope_hint.text = "Click a pin to hook the chosen probe on it."
	_place_probes()
	_capture_scope()


func _unhook_part(d: String) -> void:
	for i in 2:
		if scope_ch[i].part == d:
			if scope_ch[i].node != null:
				scope_ch[i].node.queue_free()
			scope_ch[i] = _new_channel()
	_capture_scope()
	for lead in leads:
		if leads[lead].part == d:
			_put_lead(lead, "")


func _unhook_all() -> void:
	for ch in scope_ch:
		if ch.part != "":
			_unhook_part(ch.part)
	leads.black.ground = {}
	for lead in leads:
		_put_lead(lead, "")
	_meter_paid = []


## Where a probe grabs this pin, in the frame of board_root: the pad (the one
## closest to `near` if there are more), else the middle of the part. In world
## space for parts off the board.
func _pin_spot(d: String, pin: int, near: Vector3) -> Vector3:
	var best := Vector3.INF
	var to_board := board_root.global_transform.affine_inverse()
	var half: Vector2 = bench.board_size_mm() * 0.5
	for p in board_model.footprints.get(d, {}).get("pads", []):
		if BoardModel.pin_for(component_data[d], p.n) != pin:
			continue
		var at := Vector3((p.x - half.x) * MM, BOARD_TOP + BoardModel.THICK / 2.0, (p.y - half.y) * MM)
		if best == Vector3.INF:
			best = at
		if near == Vector3.INF:
			break
		if at.distance_to(to_board * near) < best.distance_to(to_board * near):
			best = at
	if best != Vector3.INF:
		return best
	# The PSU's plug and the few parts the replica does not have.
	var mi: MeshInstance3D = component_nodes[d]
	var top := mi.global_transform * Vector3(0, mi.mesh.get_aabb().end.y, 0)
	return top if component_data[d].get("off_board", false) else to_board * top


## Where a probe on this spot (see _pin_spot) touches now and how it leans:
## away from the body of the part, and by `side` so that two do not cross.
func _tip_at(d: String, on: Vector3, side: float) -> Dictionary:
	var off_board: bool = component_data[d].get("off_board", false)
	var spot: Vector3 = on if off_board else board_root.global_transform * on
	if not off_board and board_model.footprints.has(d):
		# On the leg above the board, or on the joint when turned over.
		spot.y += BoardModel.THICK / 2.0 + (0.0008 if board_flipped else 0.0022)
	var out: Vector3 = spot - component_nodes[d].global_position
	var sz: Vector2 = component_data[d].size_mm * MM
	var lean := Vector3(signf(out.x) * 0.5, 1, 0) if absf(out.x) * sz.y > absf(out.z) * sz.x \
		else Vector3(0, 1, signf(out.z) * 0.5)
	lean.x += side
	return {"spot": spot, "lean": lean.normalized()}


## Draw both probes where they hang now (the board may have been turned over).
func _place_probes() -> void:
	for i in 2:
		var ch := scope_ch[i]
		if ch.node != null:
			ch.node.queue_free()
			ch.node = null
		if ch.part == "":
			continue
		var tip := _tip_at(ch.part, ch.spot, -0.25 if i == 0 else 0.25)
		ch.node = Probes.build(PROBE_COLORS[i], tip.spot, tip.lean,
			instruments.scope.global_transform * Instruments.input_at(i))
		probe_root.add_child(ch.node)


func _capture_scope() -> void:
	if not ui.has("scope_panel"):
		return
	var window: float = TIMEBASES[ui.timebase.selected][1] * 10.0
	for i in 2:
		var ch := scope_ch[i]
		if ch.part == "":
			ui.scope_info[i].text = "not hooked"
			continue
		# Yellow triggers for both, so that they show the same moment.
		var trig := scope_ch[0] if scope_ch[0].part != "" and not bench.is_removed(scope_ch[0].part) else ch
		ch.trace = bench.scope_triggered(trig.part, trig.pin, ch.part, ch.pin, window, SCOPE_W)
		_autoset(ch, i)
		ui.scope_info[i].text = "%s pin %s  %s   %s V/div" % [ch.part, _pin_label(ch.part, ch.pin),
			_pin_name(ch.part, ch.pin), str(ch.vdiv)]
	ui.scope_screen.queue_redraw()
	_redraw_view("scope")


## Pick V/div and the place of 0 V (in divisions from the top) so that the
## trace fits: one probe has the whole screen with 0 V in the middle, two
## share it, yellow above blue, so that equal signals do not hide each other.
func _autoset(ch: Dictionary, i: int) -> void:
	var low := 0.0
	var high := 0.0
	for c in ch.trace:
		low = minf(low, c.x)
		high = maxf(high, c.y)
	var room := 3.8  # divisions for the larger peak
	ch.zero = 4.0
	if scope_ch[1 - i].part != "":
		var swings := low < -0.3  # below GND as well: 0 V in the middle of its half
		room = 1.8 if swings else 3.2
		ch.zero = (2.0 if swings else 3.6) + 4.0 * i
	ch.vdiv = VOLTS_DIV[-1]
	for v in VOLTS_DIV:
		if maxf(high, -low) <= v * room:
			ch.vdiv = v
			break


func _draw_scope(c: Control) -> void:
	c.draw_rect(Rect2(Vector2.ZERO, c.size), Color(0.02, 0.06, 0.04))
	var grid := Color(0.15, 0.3, 0.2)
	for i in range(11):
		var x := c.size.x * i / 10.0
		c.draw_line(Vector2(x, 0), Vector2(x, c.size.y), grid)
	for i in range(9):
		var y := c.size.y * i / 8.0
		c.draw_line(Vector2(0, y), Vector2(c.size.x, y), grid if i != 4 else Color(0.25, 0.5, 0.35))
	# The active probe's trace on top.
	for i in [1 - scope_active, scope_active]:
		if scope_ch[i].part != "":
			_draw_trace(c, scope_ch[i], CH_COLORS[i])


func _draw_trace(c: Control, ch: Dictionary, color: Color) -> void:
	var px_per_v: float = c.size.y / 8.0 / ch.vdiv
	var mid: float = c.size.y / 8.0 * ch.zero  # 0 V, marked at the left edge
	c.draw_colored_polygon([Vector2(0, mid - 5), Vector2(8, mid), Vector2(0, mid + 5)], color)
	var prev := Vector2.INF
	var n: int = ch.trace.size()
	for i in n:
		var x := (i + 0.5) * c.size.x / n
		var y_lo := clampf(mid - ch.trace[i].x * px_per_v, 0, c.size.y)
		var y_hi := clampf(mid - ch.trace[i].y * px_per_v, 0, c.size.y)
		c.draw_line(Vector2(x, y_lo), Vector2(x, y_hi + 0.01), color, 1.5)
		if prev != Vector2.INF:
			c.draw_line(prev, Vector2(x, y_lo), color, 1.0)
		prev = Vector2(x, y_hi)


# ---------------------------------------------------------- instruments ----
# #79: the multimeter, the scope and the logic probe stand on the table. A
# click opens the meter's or the scope's view, or picks the logic probe up.
# In the meter's view the player turns the switch and takes a lead; the next
# clicks on pins put that probe there. A reading costs 1 point when a probe or
# the switch moved; the display then stays live for free.
const METER_POS := Vector3(-0.305, 0.04, 0.175)
const SCOPE_POS := Vector3(-0.3, 0.04, -0.33)
const PEN_POS := Vector3(0.115, 0.042, 0.108)
const INSTRUMENT_TIPS := {
	"meter": "Multimeter: click to use it",
	"scope": "Oscilloscope: click to use it",
	"scope_yellow": "Yellow input: click to take its probe",
	"scope_blue": "Blue input: click to take its probe",
	"phone": "Phone: call Petr for advice or the customer to pick the machine up",
	"joystick": "Joystick: click to take it in hand (WASD or arrows, space bar fires), right click for its ports",
	"joystick_cable": "Plug of the joystick",
	"logic": "Logic probe: click to pick it up",
	"tv": "TV",
	"lamp": "Bench lamp",
	"mug": "Coffee, cold by now",
	"notepad": "Notes from earlier repairs",
	"solder": "Solder",
	"screws": "Screws of the case",
	"drive": "1541-II disk drive",
	"case": "C64C case: click to put it on or take it off",
	"datasette": "1530 datasette: click for its keys",
	"datasette_cable": "Cable of the datasette: click to plug it into the C64",
	"drive_cable": "Serial cable of the disk drive: click to plug it into the C64",
	"magnifier": "Magnifier: click to pick it up, then click parts",
	"thermal": "Thermal camera: click to look through it",
	"nose": "Nose: click to smell the whole board",
	"air": "Compressed air: blows loose dust off",
	"alcohol": "Isopropyl alcohol: spray it on before the brush or the swabs",
	"contact": "Contact cleaner: spray it on a connector or into a chip's socket",
	"brush": "Toothbrush: scrubs dirt off where it is wet with alcohol",
	"swab": "Cotton swabs: small and thorough, where it is wet with alcohol",
}
## Hand tools: where they lie and how they are turned.
const TOOL_SPOTS := {
	"magnifier": [Vector3(-0.2, 0.042, 0.115), -0.15],
	"brush": [Vector3(-0.13, 0.042, 0.158), 0.03],
	"thermal": [Vector3(-0.03, 0.042, 0.115), 1.35],
	"swab": [Vector3(0.21, 0.042, 0.105), 0.0],
	"nose": [Vector3(0.215, 0.042, 0.15), -0.15],
	"air": [Vector3(0.285, 0.04, 0.005), 0.0],
	"alcohol": [Vector3(0.29, 0.04, 0.07), -0.7],
	"contact": [Vector3(0.33, 0.04, 0.04), 0.4],
}
## Not for work, but a bench without them looks unused (#153).
const TABLE_THINGS := {
	"mug": [Vector3(-0.60, 0.04, 0.16), 0.7],
	"notepad": [Vector3(0.605, 0.04, 0.358), -0.2],
	"solder": [Vector3(0.49, 0.04, 0.225), 0.3],
}
var instruments := {}  # name -> its node on the table
var instrument_views := {}  # name -> SubViewport drawing its screen
var leads := {"red": _new_lead(), "black": _new_lead(), "logic": _new_lead()}
var lead_held := ""  # key of `leads` that the next click on a pin moves
var meter_mode := "off"
var _meter_paid := []  # the _meter_state() of the last charged reading
var _meter_t := 0.0
const PIN_REACH := 9.0  # canvas units a click with a probe may miss a pin by
## Parts whose body is bare grounded steel: the black probe clips onto them.
const GROUND_METAL := {
	"CN6": "the shield of the cartridge port",
	"M1": "the can of the RF modulator",
	"CN4": "the shield of the serial port",
	"CN5": "the shield of the A/V port",
}
var _carried: Node3D  # the probe at the mouse until it touches a pin


static func _new_lead() -> Dictionary:
	return {"part": "", "pin": 0, "spot": Vector3.ZERO, "node": null, "level": "", "ground": {}}


func _build_instruments() -> void:
	case_lower = C64Case.lower()
	case_upper = C64Case.upper()
	case_screws = C64Case.screws()
	case_screws.position = SCREWS_POS
	for n in [case_lower, case_upper, case_screws]:
		add_child(n)
	case_lower.transform = Transform3D(CASE_TURN, CASE_OFF)
	floppy = Floppy.build()
	floppy.position = DRIVE_POS
	add_child(floppy)
	datasette = Datasette.build()
	datasette.position = DECK_POS
	add_child(datasette)
	var face := MeterFace.new()
	ui.meter_top = face
	instruments.meter = Instruments.meter(_instrument_view("meter", face, MeterFace.FACE))
	instruments.meter.position = METER_POS
	instruments.meter.rotation.y = 0.06
	var picture := Control.new()
	picture.size = Vector2(SCOPE_W, SCOPE_H)
	picture.draw.connect(_draw_scope.bind(picture))
	instruments.scope = Instruments.scope(_instrument_view("scope", picture, picture.size))
	instruments.scope.position = SCOPE_POS
	instruments.scope.rotation.y = 0.25
	instruments.logic = Instruments.pen_on_table()
	instruments.logic.position = PEN_POS
	instruments.logic.rotation.y = 0.12
	for name in TOOL_SPOTS:
		instruments[name] = Instruments.tool(name)
		instruments[name].position = TOOL_SPOTS[name][0]
		instruments[name].rotation.y = TOOL_SPOTS[name][1]
	instruments.phone = Phone.build()
	instruments.phone.position = PHONE_POS
	instruments.phone.rotation.y = 0.2
	instruments.joystick = Joystick.build()
	instruments.joystick.position = JOYSTICK_POS
	instruments.joystick.rotation.y = -0.15
	for name in TABLE_THINGS:
		instruments[name] = Workshop.table_thing(name)
		instruments[name].position = TABLE_THINGS[name][0]
		instruments[name].rotation.y = TABLE_THINGS[name][1]
	instruments.lamp = Workshop.lamp_foot()
	for name in instruments:
		add_child(instruments[name])
		item_home[name] = instruments[name].position
	item_home.merge({"tv": TV_POS, "drive": DRIVE_POS, "datasette": DECK_POS, "case": CASE_OFF, "screws": SCREWS_POS})


## A control drawn into a texture for a screen in the scene.
func _instrument_view(name: String, content: Control, size: Vector2) -> Texture2D:
	var view := SubViewport.new()
	view.size = Vector2i(size) * 2
	view.size_2d_override = Vector2i(size)
	view.size_2d_override_stretch = true
	view.disable_3d = true
	view.gui_disable_input = true
	view.render_target_update_mode = SubViewport.UPDATE_ONCE
	view.add_child(content)
	add_child(view)
	instrument_views[name] = view
	return view.get_texture()


func _redraw_view(name: String) -> void:
	instrument_views[name].get_child(0).queue_redraw()
	instrument_views[name].render_target_update_mode = SubViewport.UPDATE_ONCE


func _build_meter_panel(layer: CanvasLayer) -> void:
	var panel := PanelContainer.new()
	var sb := StyleBoxFlat.new()
	sb.bg_color = Color(0.08, 0.08, 0.1, 0.95)
	sb.set_corner_radius_all(4)
	sb.set_content_margin_all(6)
	panel.add_theme_stylebox_override("panel", sb)
	panel.visible = false
	layer.add_child(panel)
	var box := VBoxContainer.new()
	panel.add_child(box)
	var head := HBoxContainer.new()
	box.add_child(head)
	var title := _label(head, "MULTIMETER  ·%d" % costs.get("measure", 1), 13)
	title.add_theme_color_override("font_color", ACCENT)
	title.tooltip_text = "%d point for a reading after you move a probe or the switch." % costs.get("measure", 1)
	title.mouse_filter = Control.MOUSE_FILTER_STOP
	title.mouse_default_cursor_shape = Control.CURSOR_MOVE
	title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	title.gui_input.connect(func(e: InputEvent) -> void:
		if e is InputEventMouseMotion and e.button_mask & MOUSE_BUTTON_MASK_LEFT:
			panel.position += e.relative)
	var close := Button.new()
	close.text = "✕"
	close.pressed.connect(func() -> void: panel.visible = false)
	head.add_child(close)
	ui.meter_face = MeterFace.new()
	ui.meter_face.mode_picked.connect(_set_meter_mode)
	ui.meter_face.lead_picked.connect(_pick_lead)
	box.add_child(ui.meter_face)
	ui.meter_hint = _wrap(_label(box, "", 12))
	ui.meter_hint.custom_minimum_size = Vector2(MeterFace.FACE.x, 34)
	panel.visibility_changed.connect(func() -> void:
		if not panel.visible and lead_held in ["red", "black"]:
			_hold_lead("")
		_place_leads())
	ui.meter_panel = panel
	_add_window(panel, title)


func _use_instrument(name: String) -> void:
	match name:
		"scope":
			_on_scope()
		"scope_yellow":
			_take_scope_probe(0)
		"scope_blue":
			_take_scope_probe(1)
		"phone":
			_show_phone(not ui.phone_panel.visible)
		"joystick":
			_hold_joystick(true)
		"joystick_cable":
			_show_menu(get_viewport().get_mouse_position(), "Joystick\n" + JOYSTICK_KEYS, _joystick_items())
		"meter":
			if not ui.meter_panel.visible:
				_open_beside(ui.meter_panel, ui.scope_panel)
			_meter_take()
		"logic":
			_hold_lead("logic")
		"nose":
			_sniff_board()
		"tv", "screws", "lamp", "mug", "notepad", "solder":
			pass  # only to be moved, or not even that
		"drive":
			_drive_menu(get_viewport().get_mouse_position())
		"case":
			var only: Array[Dictionary] = [_case_item()]
			_show_menu(get_viewport().get_mouse_position(), "C64C case", only)
		"drive_cable":
			_on_drive(not bench.drive_state().connected)
		"datasette":
			_deck_menu(get_viewport().get_mouse_position())
		"datasette_cable":
			_on_deck(not bench.deck_state().connected)
		_:
			_tool_state(name).button_pressed = true


# The 1541-II (#106) stands left of the board. Its cable goes into the serial
# port; that switches it on.
const DRIVE_POS := Vector3(-0.375, 0.04, -0.06)
var floppy: Node3D
var _own_disk := PackedByteArray()  # the .d64 from the settings, as last read


func _on_drive(on: bool) -> void:
	var problem: String = bench.connect_drive(on)
	if problem != "":
		ui.log.text = problem
	elif not on:
		ui.log.text = "The disk drive is unplugged."
	elif bench.has_basic():
		ui.log.text = "The disk drive is plugged in and on. Type LOAD\"$\",8 and LIST, or LOAD\"DEMO*\",8,1 and RUN."
	else:
		ui.log.text = "The disk drive is plugged in and on. LOAD needs a real BASIC: choose your ROM images in Settings."
	_place_drive_cable()
	_show_drive()
	_refresh_effort()


## Actions on the drive, also from the serial port it plugs into.
func _drive_item() -> Dictionary:
	if bench.drive_state().connected:
		return RadialMenu.item("Unplug the drive", -1, "Pull its cable out of the serial port.", _on_drive.bind(false))
	return RadialMenu.item("Plug in the drive", costs.get("cartridge", 1),
		"Its cable goes into the serial port. That switches it on.", _on_drive.bind(true))


func _drive_menu(pos: Vector2) -> void:
	var s: Dictionary = bench.drive_state()
	var title := "1541-II\n%s, %d files" % [s.disk, s.files]
	if s.connected:
		title += "\n" + s.status
	var items: Array[Dictionary] = [_drive_item(),
		RadialMenu.item("Other disk", -1, "Choose a .d64 image in the settings.",
			func() -> void: ui.settings.visible = true)]
	_show_menu(pos, title, items)


func _show_drive() -> void:
	var s: Dictionary = bench.drive_state()
	Floppy.show_lights(floppy, s.connected, s.light)


## The cable hangs into the serial port or lies by the drive.
func _place_drive_cable() -> void:
	var port: Variant = null
	if bench.drive_state().connected and component_nodes.has("CN4"):
		port = component_nodes.CN4.global_transform
	Floppy.lay_cable(floppy, port)


# The joystick (#152) goes into control port 1 or 2. A click takes it in hand
# (#157): then WASD, the arrows and the space bar are its own. Not in hand, the
# arrow keys move it while nobody types; the numeric keypad always does.
const JOYSTICK_POS := Vector3(0.36, 0.04, 0.245)
const JOYSTICK_PORTS := {"CN9": 1, "CN8": 2}
const JOYSTICK_KEYS := "WASD or arrows, space bar fires"
const STICK_KEYS := {KEY_UP: Joystick.UP, KEY_DOWN: Joystick.DOWN, KEY_LEFT: Joystick.LEFT, KEY_RIGHT: Joystick.RIGHT}
const HELD_KEYS := {KEY_W: Joystick.UP, KEY_S: Joystick.DOWN, KEY_A: Joystick.LEFT, KEY_D: Joystick.RIGHT, KEY_SPACE: Joystick.FIRE}
const PAD_KEYS := {KEY_KP_8: Joystick.UP, KEY_KP_2: Joystick.DOWN, KEY_KP_4: Joystick.LEFT, KEY_KP_6: Joystick.RIGHT,
	KEY_KP_7: Joystick.UP | Joystick.LEFT, KEY_KP_9: Joystick.UP | Joystick.RIGHT,
	KEY_KP_1: Joystick.DOWN | Joystick.LEFT, KEY_KP_3: Joystick.DOWN | Joystick.RIGHT,
	KEY_KP_0: Joystick.FIRE, KEY_KP_5: Joystick.FIRE}
var joystick_in := ""  # the connector it is plugged into
var joystick_held := false  # in the player's hand: the keys are its own
var _stick_held := {}  # PC key -> its bits


## Take the joystick in hand or let go of it. An unplugged one goes into port 2,
## where most games want it.
func _hold_joystick(on: bool) -> void:
	if on == joystick_held:
		return
	joystick_held = on
	instruments.joystick.get_node("Held").visible = on
	ui.stick_note.visible = on
	if not on:
		_stick_held.clear()
		_move_stick()
		return
	ui.type_toggle.button_pressed = false
	if selected == "KB1":
		_select("")
	_focus_window(null)
	if joystick_in == "":
		_on_joystick("CN8")


func _plug_joystick(d: String) -> void:
	_stick_held.clear()
	_move_stick()
	joystick_in = d
	_place_joystick_cable()


func _on_joystick(d: String) -> void:
	_plug_joystick(d)
	if d == "":
		_hold_joystick(false)
		ui.log.text = "The joystick is unplugged."
	else:
		ui.log.text = "The joystick is in port %d. Click it to take it in hand: %s." % [JOYSTICK_PORTS[d], JOYSTICK_KEYS]


func _joystick_item(d: String) -> Dictionary:
	var n: int = JOYSTICK_PORTS[d]
	if joystick_in == d:
		return RadialMenu.item("Unplug the joystick", -1, "Out of control port %d." % n, _on_joystick.bind(""))
	return RadialMenu.item("Joystick into port %d" % n, -1, "Then click the joystick: %s." % JOYSTICK_KEYS, _on_joystick.bind(d))


func _joystick_items() -> Array[Dictionary]:
	return [_joystick_item("CN9"), _joystick_item("CN8")]


## A PC key that moves the joystick. False if the key is not for it.
func _stick_key(event: InputEventKey) -> bool:
	var code: int = event.physical_keycode if event.physical_keycode != 0 else event.keycode
	if not event.pressed:
		if not _stick_held.erase(code):
			return false
		_move_stick()
		return true
	if joystick_in == "" or ui.cart_dialog.visible or ui.settings.visible:
		return false
	var bits: int = PAD_KEYS.get(code, 0)
	if bits == 0 and joystick_held:
		bits = HELD_KEYS.get(code, 0)
	if bits == 0 and not _typing():
		bits = STICK_KEYS.get(code, 0)
		if code == KEY_CTRL and event.location == KEY_LOCATION_RIGHT:
			bits = Joystick.FIRE
	if bits == 0:
		return false
	_stick_held[code] = bits
	_move_stick()
	return true


func _move_stick() -> void:
	var bits := 0
	for b: int in _stick_held.values():
		bits |= b
	if joystick_in != "":
		bench.joystick(JOYSTICK_PORTS[joystick_in], bits)
	Joystick.show_state(instruments.joystick, bits)


func _place_joystick_cable() -> void:
	var port: Variant = null
	if component_nodes.has(joystick_in):
		port = component_nodes[joystick_in].global_transform.orthonormalized()
		port.origin += port.basis * Vector3(component_data[joystick_in].size_mm.x / 2.0 + 0.6, 0, 0) * MM
	Joystick.lay_cable(instruments.joystick, port)


# The 1530 (#139) stands left of the disk drive (#155). PLAY and the computer turn the
# tape together: the KERNAL sees the key and switches the motor on.
const DECK_POS := Vector3(-0.58, 0.04, -0.008)  # its front in line with the drive's
var datasette: Node3D
var _own_tape := PackedByteArray()  # the .tap from the settings, as last read


func _on_deck(on: bool) -> void:
	var problem: String = bench.connect_deck(on)
	if problem != "":
		ui.log.text = problem
	elif not on:
		ui.log.text = "The datasette is unplugged."
	elif bench.has_basic():
		ui.log.text = "The datasette is plugged in. Type LOAD and press RETURN, then PLAY on the datasette."
	else:
		ui.log.text = "The datasette is plugged in. PLAY should turn the tape. LOAD needs a real BASIC: choose your ROM images in Settings."
	_place_deck_cable()
	_show_deck(0.0)
	_refresh_effort()


## Actions on the datasette, also from the cassette port it plugs into.
func _deck_item() -> Dictionary:
	if bench.deck_state().connected:
		return RadialMenu.item("Unplug the datasette", -1, "Pull its plug off the cassette port.", _on_deck.bind(false))
	return RadialMenu.item("Plug in the datasette", costs.get("cartridge", 1),
		"Its plug goes onto the cassette port.", _on_deck.bind(true))


func _deck_menu(pos: Vector2) -> void:
	var s: Dictionary = bench.deck_state()
	var items: Array[Dictionary] = [_deck_item()]
	if s.connected:
		if s.play:
			items.append(RadialMenu.item("Stop", -1, "Let the PLAY key up.", _on_deck_key.bind("stop")))
		else:
			items.append(RadialMenu.item("Play", -1, "The tape turns when the computer switches the motor on.",
				_on_deck_key.bind("play")))
		items.append(RadialMenu.item("Rewind", -1, "Back to the start of the tape.", _on_deck_key.bind("rewind")))
	items.append(RadialMenu.item("Other cassette", -1, "Choose a .tap image in the settings.",
		func() -> void: ui.settings.visible = true))
	var at := int(s.position * s.seconds)
	_show_menu(pos, "1530 datasette\n%s, %d:%02d of %d:%02d" % [s.tape, at / 60, at % 60,
		int(s.seconds) / 60, int(s.seconds) % 60], items)


func _on_deck_key(key: String) -> void:
	bench.deck_key(key)
	_show_deck(0.0)


func _show_deck(delta: float) -> void:
	Datasette.show_state(datasette, bench.deck_state(), delta)


## The plug sits on the edge of the board or lies by the datasette.
func _place_deck_cable() -> void:
	var port: Variant = null
	if bench.deck_state().connected and component_nodes.has("CN3"):
		port = component_nodes.CN3.global_transform.orthonormalized()
	Datasette.lay_cable(datasette, port)


## The on/off state of a hand tool.
func _tool_state(name: String) -> Button:
	match name:
		"magnifier": return ui.magnifier
		"thermal": return ui.thermal
	return ui.tool_buttons[Cleaning.TOOLS[name].name]


## A tool in use is in the player's hand, not on the table.
func _show_tools() -> void:
	for name in TOOL_SPOTS:
		if name != "nose":
			var here: bool = not _tool_state(name).button_pressed
			instruments[name].visible = here
			# A hidden body would still catch the mouse.
			instruments[name].get_child(-1).process_mode = PROCESS_MODE_INHERIT if here else PROCESS_MODE_DISABLED


## Open a view over the TV, where it leaves the board free, or beside the other
## one if that is open.
func _open_beside(panel: Control, other: Control) -> void:
	panel.position = Vector2(PANEL_W + 40, 10)
	panel.visible = true
	panel.move_to_front()
	_clear_of(panel, [other, ui.screen_panel])


## Slide a view to the right until it covers none of the others; where there is
## no room for that only the first one counts.
func _clear_of(panel: Control, others: Array) -> void:
	var r := Rect2(panel.position, panel.get_combined_minimum_size())
	var room: float = get_viewport().get_visible_rect().size.x - (ui.tools_panel.size.x if ui.tools_panel.visible else 0.0)
	for again in others.size():
		for other: Control in others:
			if other.visible and other.get_rect().intersects(r):
				r.position.x = other.get_rect().end.x + 8.0
	if r.end.x > room:
		r.position = panel.position
		if others[0].visible and others[0].get_rect().intersects(r):
			r.position.x = others[0].get_rect().end.x + 8.0
	panel.position = r.position


## A click on a lead in the view: take it; the black one once more goes to GND.
func _pick_lead(lead: String) -> void:
	if lead_held != lead:
		_hold_lead(lead)
	else:
		_hold_lead("")
		if lead == "black":
			_set_black_gnd()


## Take a probe in hand ("" = none).
func _hold_lead(lead: String) -> void:
	if lead_held == lead:
		return
	lead_held = lead
	if _carried != null:
		_carried.queue_free()
		_carried = null
	if lead != "":
		if clean_tool != "":
			ui.tool_buttons[Cleaning.TOOLS[clean_tool].name].button_pressed = false
		# On a pin already, the probe stays there until the next pin.
		if leads[lead].part == "":
			_carried = _lead_model(lead)
			_carried.visible = false
			add_child(_carried)
	if lead != "logic":
		_put_lead("logic", "")
	instruments.logic.visible = lead != "logic"
	_show_meter()


func _lead_model(lead: String) -> Node3D:
	return Instruments.logic_pen(leads.logic.level) if lead == "logic" \
		else Instruments.test_probe(MeterFace.LEAD_COLOR[lead])


## The probe in hand follows the mouse until it is on a pin.
func _carry_lead(pos: Vector2) -> void:
	if _carried == null:
		return
	var at: Variant = _hit_at(pos).get("pos", _bench_point(pos))
	_carried.visible = at != null
	if at != null:
		_carried.position = at
		_carried.basis = Basis(Quaternion(Vector3.UP, Vector3(0.35, 1, 0.25).normalized()))


## Put a probe on a pin; part "" takes it off (the black one back to GND).
func _put_lead(lead: String, d: String, pin := 0, near := Vector3.INF) -> void:
	var l: Dictionary = leads[lead]
	l.part = d
	l.pin = pin
	l.level = ""
	if d != "":
		l.spot = _pin_spot(d, pin, near)
		if lead == lead_held and _carried != null:
			_carried.queue_free()
			_carried = null
	_place_leads()
	_show_black()
	_show_meter()


## Draw the probes that touch something (the board may have been turned over).
func _place_leads() -> void:
	for lead in leads:
		var l: Dictionary = leads[lead]
		if l.node != null:
			l.node.queue_free()
			l.node = null
		var shown: bool = lead_held == "logic" if lead == "logic" else ui.has("meter_panel") and ui.meter_panel.visible
		if lead == "black" and l.part == "":
			if shown and _carried == null:
				_draw_ground_clip()
			continue
		# The black probe left on a pin counts for the readings from the menus too.
		if not (shown or lead == "black") or l.part == "":
			continue
		var tip := _tip_at(l.part, l.spot, 0.2 if lead == "red" else -0.2)
		l.node = _lead_model(lead)
		l.node.transform = Transform3D(Basis(Quaternion(Vector3.UP, tip.lean)), tip.spot)
		add_child(l.node)


## The black probe on the chassis: where the player clipped it, else on the
## shield of the cartridge port, its usual place.
func _draw_ground_clip() -> void:
	var g: Dictionary = leads.black.ground
	if g.is_empty():
		if not component_nodes.has("CN6") or board_flipped:
			return
		var box: AABB = component_nodes.CN6.get_meta("pick")
		g = {"flipped": false, "spot": component_nodes.CN6.get_parent().position
			+ Vector3(box.position.x + 0.004, box.end.y, box.end.z - 0.004)}
	if case_closed or g.flipped != board_flipped:
		return
	var l: Dictionary = leads.black
	l.node = _lead_model("black")
	l.node.transform = Transform3D(Basis(Quaternion(Vector3.UP, Vector3(-0.4, 1, -0.2).normalized())),
		board_root.global_transform * g.spot)
	add_child(l.node)


## Clip the black probe to bare grounded metal; spot = world.
func _clip_ground(name: String, spot: Vector3) -> void:
	leads.black.ground = {"name": name, "spot": board_root.global_transform.affine_inverse() * spot, "flipped": board_flipped}
	if _carried != null:
		_carried.queue_free()
		_carried = null
	_put_lead("black", "")
	_meter_take()
	_say("The black probe is on GND, %s." % name)


## Bare grounded metal under the mouse, {name, spot} or {}: the steel of the
## modulator and the ports, the pads at the screw holes, the vias of GND.
func _ground_under(pos: Vector2, hit: Dictionary) -> Dictionary:
	var d: String = hit.get("d", "")
	if d != "":
		if GROUND_METAL.has(d) and hit.pad == "" and not board_flipped and bench.alternative(d) == "":
			return {"name": GROUND_METAL[d], "spot": hit.pos}
		return {}
	var at: Variant = _board_hit(pos)
	if at == null or hit.has("instrument"):
		return {}
	var mm := _board_mm(board_root.global_transform.affine_inverse() * at)
	for g in board_model.ground_spots:
		if mm.distance_to(Vector2(g[0], g[1])) <= g[2]:
			return {"name": g[3], "spot": at}
	return {}


## The pin closest to a click that missed, within a finger's width on the
## screen: like a hit on it, or {}.
func _pin_near(pos: Vector2) -> Dictionary:
	var best := {}
	var least := PIN_REACH
	var half: Vector2 = bench.board_size_mm() * 0.5
	for d in board_model.footprints:
		if not component_data.has(d) or _covered(d):
			continue
		for p in board_model.footprints[d].pads:
			var pin := BoardModel.pin_for(component_data[d], p.n)
			if pin < 0:
				continue
			var at: Vector3 = board_root.global_transform * Vector3((p.x - half.x) * MM,
				BOARD_TOP + (0.0 if board_flipped else BoardModel.THICK), (p.y - half.y) * MM)
			if camera.is_position_behind(at):
				continue
			var off := camera.unproject_position(at).distance_to(pos)
			if off < least:
				least = off
				best = {"d": d, "pin": pin, "pad": p.n, "table": false, "pos": at}
	return best


## A click on a leg, pad or joint with a probe in hand.
func _lead_click(hit: Dictionary) -> void:
	if hit.get("pin", -1) < 0:
		_say("%s pin %s is not simulated yet." % [hit.d, hit.pad])
		return
	if bench.is_removed(hit.d):
		_say("%s is out of the board: nothing to measure." % hit.d)
		return
	var l: Dictionary = leads[lead_held]
	var moved: bool = l.part != hit.d or l.pin != hit.pin
	_put_lead(lead_held, hit.d, hit.pin, hit.pos)
	if lead_held != "logic":
		_meter_take()
		return
	if moved:
		_measure_at("logic", hit.d, hit.pin)
	_logic_light()
	_say(ui.reading.text)


## The logic probe's light follows the pin it touches.
func _logic_light() -> void:
	var l: Dictionary = leads.logic
	if l.part == "":
		return
	var level: String = bench.logic_level(l.part, l.pin)
	if level != l.level:
		l.level = level
		_place_leads()


## Tell the player something in the meter's view, else at the mouse.
func _say(text: String) -> void:
	if lead_held != "logic" and ui.meter_panel.visible:
		ui.meter_hint.text = text
		return
	_show_result(text, get_viewport().get_mouse_position())


func _set_meter_mode(mode: String) -> void:
	meter_mode = mode
	_meter_take()


func _meter_state() -> Array:
	return [meter_mode, leads.red.part, leads.red.pin, leads.black.part, leads.black.pin]


func _meter_value() -> float:
	return bench.meter(meter_mode, leads.red.part, leads.red.pin, leads.black.part, leads.black.pin)


## Read the meter: charged when a probe or the switch moved since last time.
## With its view closed nobody looks at it.
func _meter_take() -> void:
	if ui.meter_panel.visible and meter_mode != "off" and leads.red.part != "" and _meter_state() != _meter_paid \
			and not is_nan(_meter_value()) and _measure_at(meter_mode, leads.red.part, leads.red.pin):
		_meter_paid = _meter_state()
	_show_meter()


## Live display and light, a few times a second.
func _meter_tick() -> void:
	if ui.meter_panel.visible:
		_meter_take()
	_logic_light()


func _show_meter() -> void:
	if not ui.has("meter_face"):
		return
	var red: String = leads.red.part
	var shown := ["", ""]
	var hint := ""
	if meter_mode == "off":
		hint = "Turn the switch to what you want to measure."
	elif red == "":
		shown = MeterFace.format(meter_mode, INF if meter_mode in ["ohm", "diode"] else 0.0)
		hint = "Click a pin to put the red probe there." if lead_held == "red" else "Take the red lead, then click a pin."
	else:
		shown = MeterFace.format(meter_mode, _meter_value())
		if shown[0] == "----":
			hint = "In series with a supply lead only: the PSU's +5 V pin." if meter_mode == "amp" \
				else "Switch the power off first."
		elif lead_held in ["red", "black"]:
			hint = "Click a pin to move the %s probe." % lead_held
	if lead_held == "black" and leads.black.part == "":
		hint = "Click a pin, or bare metal for GND: the cartridge port's shield, the modulator, a screw hole."
	var where := {"red": "", "black": "on GND" if leads.black.part == "" and not leads.black.ground.is_empty() else _black_name()}
	if red != "":
		where.red = "%s pin %s" % [red, _pin_label(red, leads.red.pin)]
	ui.meter_hint.text = hint
	var changed := false
	for face in [ui.meter_face, ui.meter_top]:
		var now := [meter_mode, shown[0], shown[1], lead_held, where]
		if [face.mode, face.reading, face.unit, face.held, face.where] == now:
			continue
		face.mode = meter_mode
		face.reading = shown[0]
		face.unit = shown[1]
		face.held = lead_held
		face.where = where
		face.queue_redraw()
		changed = true
	if changed:
		_redraw_view("meter")


func _hover_instrument(name: String, pos: Vector2) -> void:
	if name == "":
		return
	ui.hover_label.text = INSTRUMENT_TIPS[name]
	ui.hover_label.position = pos + Vector2(16, 12)
	ui.hover_label.visible = true


# ------------------------------------------------------------ magnifier ----
# #39: a loupe window at the mouse with a narrow camera along the same ray,
# and a close look at the selected part for visible damage.
const LOUPE_PX := 220
const LOUPE_ZOOM := 4.0  # magnification against the main view
var loupe_cam: Camera3D


func _build_loupe(layer: CanvasLayer) -> void:
	var frame := PanelContainer.new()
	var sb := StyleBoxFlat.new()
	sb.bg_color = Color(0.05, 0.05, 0.05)
	sb.set_corner_radius_all(LOUPE_PX / 2)
	sb.set_border_width_all(4)
	sb.border_color = Color(0.25, 0.25, 0.28)
	sb.set_content_margin_all(4)
	frame.add_theme_stylebox_override("panel", sb)
	frame.mouse_filter = Control.MOUSE_FILTER_IGNORE
	frame.visible = false
	frame.clip_children = CanvasItem.CLIP_CHILDREN_AND_DRAW
	layer.add_child(frame)
	var view := SubViewportContainer.new()
	view.stretch = true
	view.custom_minimum_size = Vector2(LOUPE_PX, LOUPE_PX)
	view.mouse_filter = Control.MOUSE_FILTER_IGNORE
	frame.add_child(view)
	var vp := SubViewport.new()
	vp.world_3d = get_world_3d()
	view.add_child(vp)
	loupe_cam = Camera3D.new()
	vp.add_child(loupe_cam)
	ui.loupe = frame


func _on_magnifier(on: bool) -> void:
	ui.loupe.visible = false
	if on and selected != "":
		_magnify(selected)


func _move_loupe(pos: Vector2) -> void:
	if not ui.magnifier.button_pressed:
		return
	ui.loupe.visible = true
	ui.loupe.position = pos - Vector2(LOUPE_PX, LOUPE_PX) * 0.5 - Vector2(4, 4)
	loupe_cam.fov = _loupe_fov()
	var origin := camera.project_ray_origin(pos)
	var dir := camera.project_ray_normal(pos)
	loupe_cam.global_transform = Transform3D(Basis.looking_at(dir, camera.global_basis.y), origin)


## Vertical fov that shows LOUPE_PX of the main view's pixels LOUPE_ZOOM times larger.
func _loupe_fov() -> float:
	var view_h: float = maxf(get_viewport().get_visible_rect().size.y, 1.0)
	var half := tan(deg_to_rad(camera.fov) * 0.5) * LOUPE_PX / view_h / LOUPE_ZOOM
	return rad_to_deg(2.0 * atan(half))


func _magnify(d: String) -> void:
	var lines: PackedStringArray = bench.inspect(d)
	var r := "%s under the loupe: %s" % [d, "nothing unusual" if lines.is_empty() else "; ".join(lines)]
	ui.reading.text = r
	readings.push_front(r)
	readings.resize(mini(readings.size(), 6))
	ui.history.text = "\n".join(readings.slice(1))
	_refresh()


# --------------------------------------------------------- screen panel ----
# #27: the TV picture straight on, in a floating panel that can be dragged.
const SCREEN_SCALE := 1.25
var screen_zoom := SCREEN_SCALE
var _screen_by_power := false  # switching on opened the panel, so switching off closes it (#121)


func _build_screen_panel(layer: CanvasLayer) -> void:
	var panel := PanelContainer.new()
	var sb := StyleBoxFlat.new()
	sb.bg_color = Color(0.08, 0.08, 0.1, 0.95)
	sb.set_corner_radius_all(4)
	sb.set_content_margin_all(6)
	panel.add_theme_stylebox_override("panel", sb)
	panel.position = Vector2(PANEL_W + 40, 60)
	panel.visible = false
	layer.add_child(panel)
	var box := VBoxContainer.new()
	panel.add_child(box)
	var head := HBoxContainer.new()
	box.add_child(head)
	var title := _label(head, "TV SCREEN   (drag to move)", 13)
	title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var close := Button.new()
	close.text = "✕"
	close.tooltip_text = "Close (F9)"
	close.focus_mode = Control.FOCUS_NONE
	close.pressed.connect(func() -> void: _show_screen_panel(false))
	head.add_child(close)
	title.mouse_filter = Control.MOUSE_FILTER_STOP
	title.mouse_default_cursor_shape = Control.CURSOR_MOVE
	title.gui_input.connect(_on_screen_drag)
	var bg := ColorRect.new()
	bg.clip_contents = true
	bg.color = Color.BLACK
	box.add_child(bg)
	var pic := TextureRect.new()
	pic.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	pic.stretch_mode = TextureRect.STRETCH_SCALE
	pic.texture_filter = CanvasItem.TEXTURE_FILTER_NEAREST
	pic.mouse_filter = Control.MOUSE_FILTER_IGNORE
	bg.add_child(pic)
	bg.gui_input.connect(_on_screen_picture_drag)
	for c: Control in [panel, title, bg]:
		c.gui_input.connect(_on_screen_right_click)
	bg.tooltip_text = "Click: the PC keyboard types on the C64. Right click: zoom and volume"
	ui.screen_panel = panel
	ui.screen_bg = bg
	ui.screen_pic = pic
	ui.screen_close = close
	_add_window(panel, title)
	_set_screen_zoom(SCREEN_SCALE)


func _on_screen_right_click(event: InputEvent) -> void:
	if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_RIGHT:
		_screen_menu(event.global_position)
		get_viewport().set_input_as_handled()


## #112: zoom and sound of the TV; a freezer's buttons are at hand here too.
func _screen_menu(pos: Vector2) -> void:
	var items := _freezer_items()
	for z in [2.0, 4.0]:
		var now: bool = screen_zoom == z
		items.append(RadialMenu.item("Normal size" if now else "Zoom %dx" % z, -1,
			"The picture as before." if now else "The picture %d times its size. Drag it when it does not fit." % z,
			_set_screen_zoom.bind(SCREEN_SCALE if now else z)))
	items.append(RadialMenu.item("Volume +", -1, "Louder.", _turn_volume.bind(VOLUME_STEP, pos),
		"It is as loud as it gets." if volume >= 1.0 and not muted else ""))
	items.append(RadialMenu.item("Volume −", -1, "Quieter.", _turn_volume.bind(-VOLUME_STEP, pos),
		"It is silent already." if volume <= 0.0 else ""))
	items.append(RadialMenu.item("Unmute" if muted else "Mute", -1, "The TV's sound on or off.", func() -> void:
		muted = not muted
		_set_volume(volume)))
	_show_menu(pos, "TV\n%s" % ("muted" if muted else "volume %d %%" % roundi(volume * 100.0)), items)


## One step on the knob; the menu stays open for the next one.
func _turn_volume(by: float, pos: Vector2) -> void:
	muted = false
	_set_volume(volume + by)
	_screen_menu(pos)


## The picture at `zoom` times the VIC-II's frame. What does not fit between
## the side panels is cut off; dragging the picture shows the rest.
func _set_screen_zoom(zoom: float) -> void:
	screen_zoom = zoom
	var frame := Vector2(RepairBench.frame_size())
	var view := get_viewport().get_visible_rect().size
	var left := PANEL_W + 24.0
	var room := Vector2(view.x - left - TOOLS_W - 48.0, view.y - 56.0).max(frame * SCREEN_SCALE)
	var full := frame * zoom
	var shown := full.min(room)
	ui.screen_bg.custom_minimum_size = shown
	ui.screen_pic.size = full
	ui.screen_pic.position = (shown - full) / 2.0
	ui.screen_panel.reset_size()
	if zoom != SCREEN_SCALE:
		var free: Vector2 = view - ui.screen_panel.get_combined_minimum_size() - Vector2(TOOLS_W + 20.0, 4.0)
		ui.screen_panel.position = ui.screen_panel.position.min(free).max(Vector2(left, 4.0))


func _on_screen_picture_drag(event: InputEvent) -> void:
	if event is InputEventMouseMotion and event.button_mask & MOUSE_BUTTON_MASK_LEFT:
		var least: Vector2 = ui.screen_bg.custom_minimum_size - ui.screen_pic.size
		ui.screen_pic.position = (ui.screen_pic.position + event.relative).clamp(least, Vector2.ZERO)


func _on_screen_drag(event: InputEvent) -> void:
	if event is InputEventMouseMotion and event.button_mask & MOUSE_BUTTON_MASK_LEFT:
		ui.screen_panel.position += event.relative


func _show_screen_panel(on: bool) -> void:
	if on and not ui.screen_panel.visible:
		_clear_of(ui.screen_panel, [ui.scope_panel, ui.meter_panel])
	ui.screen_panel.visible = on
	_screen_by_power = false
	ui.screen_toggle.set_pressed_no_signal(on)
	_sync_screen_panel()


## The machine is off: the panel that opened by itself goes too (#121).
func _close_power_screen() -> void:
	if _screen_by_power:
		_show_screen_panel(false)


## Same picture as the TV in the scene: the emulated frame, or its colour.
func _sync_screen_panel() -> void:
	if not ui.has("screen_panel") or not ui.screen_panel.visible:
		return
	var m: StandardMaterial3D = tv_screen.material_override
	ui.screen_pic.texture = m.albedo_texture
	ui.screen_bg.color = Color.BLACK if m.albedo_texture else m.albedo_color


# -------------------------------------------------------------- thermal ----
# #22: the thermal camera paints the board in false colours.
var thermal_on := false
var _thermal_t := 0.0
var temps := {}


func _on_wait() -> void:
	bench.wait(30.0)
	cleaning.dry(30.0)
	_show_clean_state()
	ui.log.text = "Half a minute later."
	if thermal_on:
		_paint_thermal()
	_refresh()


func _on_thermal(on: bool) -> void:
	thermal_on = on
	if part_dust != null:  # dust would tint the false colours
		part_dust.set_shader_parameter("level", 0.0 if on else dirt.dust)
	for d in photo_nodes:
		photo_nodes[d].visible = not on
	if on:
		bench.use_thermal_camera()
		_paint_thermal()
	else:
		temps = {}
		for d in component_nodes:
			var m: StandardMaterial3D = component_nodes[d].material_override
			if m.has_meta("base_color"):
				m.albedo_color = m.get_meta("base_color")
			if m.has_meta("base_tex"):
				m.albedo_texture = m.get_meta("base_tex")
	_refresh()


func _paint_thermal() -> void:
	temps = bench.temperatures()
	for d in component_nodes:
		var m: StandardMaterial3D = component_nodes[d].material_override
		if m.has_meta("ghost"):
			continue
		if not m.has_meta("base_color"):
			m.set_meta("base_color", m.albedo_color)
		if m.albedo_texture != null:  # drawn sleeve: false colour only
			m.set_meta("base_tex", m.albedo_texture)
			m.albedo_texture = null
		m.albedo_color = heat_color(temps.get(d, 25.0))


## False colour: 25 °C dark blue ... 45 cyan ... 65 yellow ... 90 red ... 120+ white.
static func heat_color(celsius: float) -> Color:
	var stops := [[25.0, Color(0.05, 0.05, 0.35)], [45.0, Color(0.1, 0.7, 0.9)],
		[65.0, Color(0.95, 0.9, 0.1)], [90.0, Color(0.95, 0.15, 0.05)], [120.0, Color(1, 1, 1)]]
	if celsius <= stops[0][0]:
		return stops[0][1]
	for i in range(1, stops.size()):
		if celsius <= stops[i][0]:
			var f: float = (celsius - stops[i - 1][0]) / (stops[i][0] - stops[i - 1][0])
			return (stops[i - 1][1] as Color).lerp(stops[i][1], f)
	return stops[-1][1]


# ------------------------------------------------------------- cleaning ----
# #97: with a cleaning tool in hand the left button wipes the board instead of
# moving the view (on the bare table it still does). The masks and what each
# tool does are in cleaning.gd.
var cleaning: Cleaning
var part_dust: ShaderMaterial
var clean_tool := ""  # key of Cleaning.TOOLS, "" = hands free
var clean_node: Node3D  # the tool in the scene
var _clean_paid := false  # charged with the first stroke after picking it up
var _wiping := false
var _wipe_at := Vector2.ZERO  # board mm
var _clean_hint := ""


func _build_cleaning_buttons(box: Node) -> void:
	var group := ButtonGroup.new()
	group.allow_unpress = true
	var tips := {
		"air": "Blows the loose dust off the board and the parts. Grease and soot stay.",
		"alcohol": "Spray it on: for %d seconds the brush and the swabs can work there.\nMachine off." % Cleaning.WET_S,
		"contact": "Takes the oxide off the contacts of a connector or a chip's socket.\nClick the part. Machine off.",
		"brush": "Scrubs grime, soot and dried electrolyte off. Only on a spot wet with alcohol.\nLeaves a thin film. Machine off.",
		"swab": "Small and thorough, takes the last film off. Only on a spot wet with alcohol.\nMachine off.",
	}
	for key in Cleaning.TOOLS:
		var b := Button.new()
		b.toggle_mode = true
		b.button_group = group
		b.text = "%s  ·%d" % [Cleaning.TOOLS[key].name, costs.get("clean_contacts" if key == "contact" else "measure", 1)]
		b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		b.tooltip_text = tips[key] + "\nHold the left button and move over the board."
		b.toggled.connect(func(on: bool) -> void:
			if on or clean_tool == key:
				_take_clean_tool(key if on else ""))
		box.add_child(b)
		ui.tool_buttons[Cleaning.TOOLS[key].name] = b


func _take_clean_tool(key: String) -> void:
	if key != "":
		_hold_lead("")
	clean_tool = key
	_clean_paid = false
	_clean_hint = ""
	_wiping = false
	if clean_node != null:
		clean_node.queue_free()
		clean_node = null
	if key != "":
		clean_node = Cleaning.model(key)
		clean_node.visible = false
		add_child(clean_node)
	_show_clean_state()


## The hint and the countdown under the cleaning tools.
func _show_clean_state() -> void:
	var lines: Array[String] = []
	if _clean_hint != "":
		lines.append(_clean_hint)
	if cleaning != null and cleaning.wet_left > 0.0:
		lines.append("Alcohol dries in %d s" % ceili(cleaning.wet_left))
	ui.clean_state.text = "\n".join(lines)
	ui.clean_state.visible = not lines.is_empty()


## A point in the frame of board_root as board mm.
func _board_mm(p: Vector3) -> Vector2:
	return Vector2(p.x, p.z) / MM + bench.board_size_mm() * 0.5


## Where the mouse touches the board or a part on it (world), or null.
func _board_hit(pos: Vector2) -> Variant:
	var hit := _hit_at(pos)
	var p: Variant = null
	if hit.get("d", "") != "":
		if hit.table or component_data[hit.d].get("off_board", false):
			return null
		p = hit.pos
	else:
		var y := BOARD_TOP + BoardModel.THICK + (board_lift if board_flipped else 0.0)
		p = Plane(Vector3.UP, y).intersects_ray(camera.project_ray_origin(pos), camera.project_ray_normal(pos))
	if p == null:
		return null
	var mm := _board_mm(board_root.global_transform.affine_inverse() * p)
	return p if Rect2(Vector2.ZERO, bench.board_size_mm()).has_point(mm) else null


## Left button down with a tool in hand; false = not over the board.
func _clean_press(pos: Vector2) -> bool:
	var p: Variant = _board_hit(pos)
	if p == null:
		return false
	if clean_tool != "air" and bench.is_powered():
		_clean_hint = "Switch the power off first."
		_show_clean_state()
		return true
	if clean_tool == "contact":
		var d: String = _hit_at(pos).get("d", "")
		if d == "":
			_clean_hint = "Spray it on a connector or on a chip in a socket."
			_show_clean_state()
			return true
		_on_clean_contacts(d)
		_show_result(ui.log.text, pos)
	elif not _clean_paid:
		_clean_paid = true
		bench.use_cleaning_tool(Cleaning.TOOLS[clean_tool].name)
		_refresh()
	_wiping = true
	_wipe_at = _board_mm(board_root.global_transform.affine_inverse() * p)
	if clean_node.has_node("Mist"):
		clean_node.get_node("Mist").emitting = true
	_clean_move(pos)
	return true


## The tool follows the mouse; with the button down it works.
func _clean_move(pos: Vector2) -> void:
	var p: Variant = _board_hit(pos)
	clean_node.visible = p != null
	if p == null:
		return
	clean_node.position = p
	# Smaller in a close view, where a life-size can would hide the work.
	clean_node.scale = Vector3.ONE * clampf(cam_dist / 0.5, 0.35, 1.0)
	if not _wiping:
		return
	var at := _board_mm(board_root.global_transform.affine_inverse() * p)
	var worked := cleaning.stroke(clean_tool, 1 if board_flipped else 0, _wipe_at, at)
	_wipe_at = at
	_save_soon()
	_clean_hint = "" if worked else "It is dry here: spray alcohol first."
	_show_clean_state()


func _stop_wiping() -> void:
	_wiping = false
	if clean_node != null and clean_node.has_node("Mist"):
		clean_node.get_node("Mist").emitting = false


# ---------------------------------------------------------------- hover ----
# #42: the part under the mouse lights up softly and names itself.
var hovered := ""


func _hover(d: String, pos := Vector2.ZERO) -> void:
	if d != hovered:
		var old := hovered
		hovered = d
		_glow(old)
		_glow(d)
	if not ui.has("hover_label"):
		return
	ui.hover_label.visible = d != ""
	if d != "":
		var part := c_part(d)
		ui.hover_label.text = d if part == "" else "%s  %s" % [d, part]
		if hovered_pin >= 0:
			ui.hover_label.text = "%s pin %s %s" % [d, _pin_label(d, hovered_pin), _pin_name(d, hovered_pin)]
		elif hovered_pad != "" and component_data[d].get("connector", false):
			# A contact the simulation has no net for: still say what it is.
			ui.hover_label.text = "%s pin %s %s (not simulated)" % [d, hovered_pad,
				board_model.pad_signal(d, hovered_pad)]
		if thermal_on and temps.has(d):
			ui.hover_label.text += "   %.0f °C" % temps[d]
		ui.hover_label.position = pos + Vector2(16, 12)


## Emission of a part's body: selected = amber, under the mouse = soft.
func _glow(d: String) -> void:
	if d == "" or not component_nodes.has(d):
		return
	var mats: Array[StandardMaterial3D] = [component_nodes[d].material_override]
	if photo_nodes.has(d):
		mats.append(photo_nodes[d].material_override)
	if table_parts.has(d):
		mats.append(table_parts[d].body.material_override)
	for m in mats:
		if m.has_meta("ghost"):
			m.albedo_color.a = 0.35 if d == selected or d == hovered else 0.0
		if d == selected:
			m.emission_enabled = true
			m.emission = Color(0.9, 0.6, 0.1)
			m.emission_energy_multiplier = 0.6
		elif d == hovered:
			m.emission_enabled = true
			m.emission = Color(0.6, 0.8, 1.0)
			m.emission_energy_multiplier = 0.25
		else:
			m.emission_enabled = false


## Double click (#38): glide the camera so it looks straight down at the part,
## centred in the free part of the view and filling about 40 % of its height.
func focus_on(d: String) -> void:
	if not component_nodes.has(d):
		return
	var mi: MeshInstance3D = component_nodes[d]
	var size: Vector3 = (Transform3D(mi.basis) * mi.mesh.get_aabb()).size  # cans are cylinders, some lie down
	var goal_target := mi.global_position
	var view_h := 2.0 * tan(deg_to_rad(camera.fov) * 0.5)  # per metre of distance
	var goal_dist := clampf(maxf(size.x, size.z) / (view_h * 0.4), CAM_DIST_MIN, CAM_DIST_MAX)
	var from_target := cam_target
	var from_pitch := cam_pitch
	var from_dist := cam_dist
	if _focus_tween:
		_focus_tween.kill()
	_focus_tween = create_tween().set_trans(Tween.TRANS_SINE).set_ease(Tween.EASE_IN_OUT)
	_focus_tween.tween_method(func(t: float) -> void:
		cam_target = from_target.lerp(goal_target, t)
		cam_pitch = lerpf(from_pitch, CAM_PITCH_TOP, t)
		cam_dist = lerpf(from_dist, goal_dist, t)
		_update_camera(), 0.0, 1.0, FOCUS_TIME)
