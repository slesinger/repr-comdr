extends RefCounted
## The flip phone on the bench (issues #150, #161): a rounded golden shell with
## a stub antenna. The lid shows the date and time outside and the address book
## inside. Preloaded, not class_name (see main.gd). Metres; the origin is on the
## table, the keys face the player.

const Floppy = preload("res://scripts/floppy.gd")
const Solids = preload("res://scripts/solids.gd")
const SIZE := Vector3(0.05, 0.011, 0.094)  # each half
const BODY := Color(0.74, 0.58, 0.2)
const TRIM := Color(0.27, 0.29, 0.34)
const BLACK := Color(0.025, 0.025, 0.03)
const LCD := Color(0.42, 0.62, 0.85)
const LED := Color(1.0, 0.16, 0.1)
const STRIPES := [Color(0.8, 0.1, 0.1), Color(0.9, 0.45, 0.08), Color(0.9, 0.78, 0.12), Color(0.15, 0.6, 0.2),
	Color(0.12, 0.35, 0.8)]
const OPEN := 2.75  # rad between the halves
const NAMES := ["Alex", "Dana", "Eva", "Ivana", "Jana", "Karel", "Lucie", "Marek", "Martin", "Nina", "Robin",
	"Sam", "Tomas", "Vera"]
## Lit segments of each digit: top, right upper and lower, bottom, left lower
## and upper, middle.
const SEGMENTS := ["1111110", "0110000", "1101101", "1111001", "0110011", "1011011", "1011111", "1110000",
	"1111111", "1111011"]


static func build() -> Node3D:
	var root := Node3D.new()
	var s := SIZE
	var base := Solids.new()
	base.add(Solids.slab(s, 0.008, 0.016, 0.004, 0.0015), Transform3D.IDENTITY, BODY, "metal")
	base.add(Solids.slab(Vector3(s.x - 0.005, 0.0006, s.z - 0.012), 0.006, 0.0135, 0.0002, 0.0002),
		Transform3D(Basis.IDENTITY, Vector3(0, s.y - 0.0002, 0.003)), BLACK, "gloss")
	# The hinge: a dark barrel with bright ends.
	var axis := Vector3(0, s.y + 0.0005, -s.z / 2.0)
	base.bar(axis - Vector3(0.0215, 0, 0), axis + Vector3(0.0215, 0, 0), 0.0062, BLACK, "gloss", 24)
	for side: float in [-1.0, 1.0]:
		base.bar(axis + Vector3(side * 0.0215, 0, 0), axis + Vector3(side * 0.0238, 0, 0), 0.0066,
			Color(0.7, 0.7, 0.72), "metal", 24)
	# The antenna, a stub that leans outwards.
	var foot := Vector3(0.0185, 0.0062, -s.z / 2.0)
	var way := Vector3(0.1, 0.0, -1.0).normalized()
	var along := Basis(Quaternion(Vector3.UP, way))
	base.rod(0.0046, 0.0042, 0.011, foot, BLACK, "gloss", along)
	base.rod(0.0038, 0.0029, 0.02, foot + way * 0.011, BLACK, "gloss", along)
	base.ball(0.0029, foot + way * 0.031, BLACK, "gloss")
	for row in 5:
		for col in 3:
			var color := TRIM
			if row == 0 and col != 1:
				color = Color(0.1, 0.6, 0.2) if col == 0 else Color(0.75, 0.1, 0.08)
			var at := Vector3((col - 1) * 0.0142, s.y + 0.0003, -0.027 + row * 0.0142)
			base.add(Solids.slab(Vector3(0.0115, 0.0014, 0.0085), 0.0025, 0.0025, 0.0002, 0.0005),
				Transform3D(Basis.IDENTITY, at), color, "gloss")
			if row > 0:
				_text(root, "123456789*0#"[(row - 1) * 3 + col], Transform3D(Basis(Vector3.RIGHT, -PI / 2.0),
					at + Vector3(0, 0.0016, 0)), Color.WHITE)
	root.add_child(base.commit("Base"))
	var lid := Node3D.new()
	lid.name = "Lid"
	lid.position = Vector3(0, s.y + 0.001, -s.z / 2.0)
	root.add_child(lid)
	_lid_shell(lid)
	var glass := Floppy._box(lid, Vector3(0.04, 0.0006, 0.054), Vector3(0, 0.0008, 0.048), LCD)
	glass.name = "Glass"
	glass.material_override.emission = LCD
	glass.material_override.emission_energy_multiplier = 0.12
	# Written on the inner side, its upper edge away from the hinge.
	var words := _text(lid, "", Transform3D(Basis(Vector3.RIGHT, Vector3.BACK, Vector3.DOWN), Vector3(0, 0.0004, 0.048)),
		Color(0.03, 0.05, 0.12))
	words.name = "Words"
	Floppy._pick(root, "phone", Vector3(s.x, s.y * 2.0 + 0.002, s.z), Vector3(0, s.y + 0.001, 0))
	show_state(root, 0.0, "")
	return root


## The lid from outside: a black window in the shell with our name, colour
## stripes and the clock.
static func _lid_shell(lid: Node3D) -> void:
	var s := SIZE
	var shell := Solids.new()
	shell.add(Solids.slab(s, 0.008, 0.016, 0.0015, 0.005), Transform3D(Basis.IDENTITY, Vector3(0, 0.0008, s.z / 2.0)),
		BODY, "metal")
	var top := s.y + 0.0008
	shell.add(Solids.slab(Vector3(0.0385, 0.0006, 0.066), 0.003, 0.009, 0.0002, 0.0003),
		Transform3D(Basis.IDENTITY, Vector3(0, top - 0.0002, 0.0395)), BLACK, "gloss")
	top += 0.0004
	for i in STRIPES.size():
		for side: float in [-1.0, 1.0]:
			shell.box(Vector3(0.0045, 0.0002, 0.0017), Vector3(side * 0.0168, top, 0.033 + i * 0.0024), STRIPES[i],
				"gloss")
	shell.box(Vector3(0.0275, 0.0003, 0.027), Vector3(0, top, 0.038), Color(0.09, 0.075, 0.08), "gloss")
	lid.add_child(shell.commit("Shell"))
	_text(lid, "repr-comdr", Transform3D(Basis(Vector3.RIGHT, -PI / 2.0), Vector3(0, top + 0.0002, 0.0155)),
		Color(0.8, 0.5, 0.25)).pixel_size = 0.00015
	var clock := MeshInstance3D.new()
	clock.name = "Clock"
	clock.position = Vector3(0, top + 0.0002, 0.038)
	lid.add_child(clock)
	_tick(clock)
	var timer := Timer.new()
	timer.autostart = true  # every second
	timer.timeout.connect(_tick.bind(clock))
	clock.add_child(timer)


static func _tick(clock: MeshInstance3D) -> void:
	var now := Time.get_datetime_dict_from_system()
	show_clock(clock, "%02d-%02d" % [now.day, now.month], "%02d:%02d" % [now.hour, now.minute])


## Two rows of red digits on the lid, five characters each.
static func show_clock(clock: MeshInstance3D, date: String, time: String) -> void:
	var shown := date + " " + time
	if clock.get_meta("shown", "") == shown:
		return
	clock.set_meta("shown", shown)
	var lit := Solids.new()
	for side: float in [-1.0, 1.0]:  # signal and battery
		lit.box(Vector3(0.0036, 0.0001, 0.0014), Vector3(side * 0.0105, 0, -0.0112), LED, "light")
	_digits(lit, date, -0.0035)
	_digits(lit, time, 0.0065)
	clock.mesh = lit.commit("Digits").mesh


static func _digits(to: Solids, text: String, z: float) -> void:
	const W := 0.0031
	const H := 0.0030  # half of a digit
	const T := 0.0006
	const SLANT := 0.12
	const COLUMNS := [-0.0098, -0.0048, 0.0, 0.0048, 0.0098]
	for i in text.length():
		var x: float = COLUMNS[i]
		if text[i] == "-":
			to.box(Vector3(0.0022, 0.0001, T), Vector3(x, 0, z), LED, "light")
			continue
		if text[i] == ":":
			for side: float in [-1.0, 1.0]:
				to.box(Vector3(T, 0.0001, T), Vector3(x - side * SLANT * H / 2.0, 0, z + side * H / 2.0), LED, "light")
			continue
		var spots := [Vector2(0, -H), Vector2(W / 2.0, -H / 2.0), Vector2(W / 2.0, H / 2.0), Vector2(0, H),
			Vector2(-W / 2.0, H / 2.0), Vector2(-W / 2.0, -H / 2.0), Vector2.ZERO]
		for k in spots.size():
			if SEGMENTS[text[i].to_int()][k] == "0":
				continue
			var flat: bool = k in [0, 3, 6]
			var size := Vector3(W - T, 0.0001, T) if flat else Vector3(T, 0.0001, H - T)
			var turn := Basis.IDENTITY if flat else Basis(Vector3.UP, -atan(SLANT))
			to.box(size, Vector3(x + spots[k].x - spots[k].y * SLANT, 0, z + spots[k].y), LED, "light", turn)


## `open` from 0 (folded) to 1; `text` on the display.
static func show_state(root: Node3D, open: float, text: String) -> void:
	var lid: Node3D = root.get_node("Lid")
	lid.rotation.x = -OPEN * open
	lid.get_node("Words").text = text
	lid.get_node("Glass").material_override.emission_enabled = open > 0.0


static func _text(parent: Node3D, text: String, at: Transform3D, color: Color) -> Label3D:
	var l := Label3D.new()
	l.text = text
	l.font_size = 32
	l.pixel_size = 0.00018
	l.outline_size = 0
	l.modulate = color
	l.transform = at
	parent.add_child(l)
	return l
