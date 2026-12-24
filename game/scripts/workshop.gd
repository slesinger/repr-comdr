extends Node3D
## The room around the bench (#153): the oak table, shelves on the left, a
## cabinet on the right, shelves on the wall behind the table, the lamp clamped
## to the table, and all the clutter. Scenery only: nothing here has a collider.
## The table top is at y = 0.04, the floor at FLOOR. Preloaded, not class_name
## (see main.gd). Metres.

const Solids = preload("res://scripts/solids.gd")
const Clutter = preload("res://scripts/clutter.gd")
const Probes = preload("res://scripts/probes.gd")

const TABLE := Vector3(1.4, 0.04, 0.9)
const FLOOR := -0.72
const WALL_Z := -0.53  # the wall behind the table
const ROOM := Rect2(-3.0, WALL_Z, 6.0, 3.5)
const ROOM_TOP := 1.95
## Empty wall beside the shelves, for posters (#137): x and y, up to A2 upright.
const POSTER_SPOTS: Array[Rect2] = [Rect2(-0.88, 0.36, 0.44, 0.62), Rect2(0.44, 0.36, 0.44, 0.62)]

const OAK_LEG := Color(0.93, 0.90, 0.86)
const WALNUT := Color(0.60, 0.44, 0.34)
const PINE := Color(1.0, 0.96, 0.84)

## The light: the room gives 70 % of it, the lamp 30 % (measured on a grey card
## on the ESD mat under the lamp).
const ROOM_LIGHT := Color(1.0, 0.96, 0.90)
const AMBIENT := 0.58
const FILL := 0.42
const LAMP_LIGHT := Color(1.0, 0.87, 0.68)
const LAMP_ENERGY := 0.43
const LAMP_ENERGY_GL := 0.042  # OpenGL and the browser add a light with shadows in sRGB
const LAMP_FOOT := Vector3(0.62, 0.04, -0.425)
const LAMP_ELBOW := Vector3(0.665, 0.46, -0.37)
const LAMP_HEAD := Vector3(0.36, 0.62, -0.20)
const LAMP_AIM := Vector3(0.0, 0.045, 0.02)
const LAMP_ANGLE := 40.0  # half of the cone, degrees
const SHADE := Vector2(0.088, 0.165)  # radius of the mouth, length

const LAMP_GREY := Color(0.20, 0.21, 0.225)

var pieces := {}  # name -> node; one that comes before the camera is hidden
var spot: SpotLight3D
var _bounds := {}  # name -> AABB
var _lamp_solid: Array[MeshInstance3D] = []
var _lamp_shadows := {}  # node -> its cast_shadow
var _beam: MeshInstance3D


func _init() -> void:
	name = "Workshop"
	_room()
	_table()
	_left_shelves()
	_cabinet()
	_wall_shelves()
	_under_table()
	_lamp()


## The camera moves freely: what gets between it and what it looks at goes
## away. The lamp keeps shining.
func look_from(eye: Vector3, target: Vector3) -> void:
	for n: String in pieces:
		pieces[n].visible = not _in_the_way(_bounds[n], eye, target)
	var hidden := _in_the_way(_lamp_solid[1].get_aabb().grow(-0.04), eye, target)  # its head; the arm is thin
	for m in _lamp_solid:
		var shadow: int = _lamp_shadows[m]
		m.visible = not (hidden and shadow == GeometryInstance3D.SHADOW_CASTING_SETTING_OFF)
		m.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_SHADOWS_ONLY if hidden else shadow
	_beam.visible = not hidden


static func _in_the_way(b: AABB, eye: Vector3, target: Vector3) -> bool:
	var near := b.grow(0.06)
	return near.has_point(eye) or near.intersects_segment(eye, target) != null


func _finish(s: Solids, piece: String, shadows := false) -> MeshInstance3D:
	var mi := s.commit(piece)
	if not shadows:
		mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	add_child(mi)
	return mi


func _furniture(s: Solids, piece: String) -> MeshInstance3D:
	var mi := _finish(s, piece)
	pieces[piece] = mi
	_bounds[piece] = mi.get_aabb()
	return mi


static func _put(s: Solids, at: Vector3, turn := 0.0) -> void:
	s.at = Transform3D(Basis(Vector3.UP, turn), at)


## Handwriting on a box or a jar.
static func _written(parent: Node3D, text: String, on: Transform3D, at: Vector3, size := 0.0008, tilt := 0.0) -> void:
	var l := Label3D.new()
	l.text = text
	l.font_size = 40
	l.pixel_size = size
	l.outline_size = 0
	l.modulate = Color(0.10, 0.08, 0.07)
	l.double_sided = false
	l.shaded = true
	l.transform = on * Transform3D(Basis(Vector3.BACK, tilt), at)
	parent.add_child(l)


# ------------------------------------------------------------- the room ----

func _room() -> void:
	var s := Solids.new(1)
	var mid := ROOM.get_center()
	# Floorboards, in rows of random oak.
	var rows := 22
	for i in rows:
		var w := ROOM.size.y / rows
		var x := ROOM.position.x + s.rng.randf_range(-1.4, 0.0)
		while x < ROOM.end.x:
			s.wood(Vector3(1.398, 0.02, w - 0.002), Vector3(x + 0.7, FLOOR - 0.01, ROOM.position.y + (i + 0.5) * w),
				Color(0.66, 0.52, 0.42).lightened(s.rng.randf_range(0.0, 0.14)))
			x += 1.4
	# Four walls seen from inside only: from behind one looks through them.
	var paint := Color(0.84, 0.76, 0.63)
	var tall := ROOM_TOP - FLOOR
	for w: Array in [[Vector3(mid.x, 0, ROOM.position.y), 0.0, ROOM.size.x], [Vector3(mid.x, 0, ROOM.end.y), PI, ROOM.size.x],
			[Vector3(ROOM.position.x, 0, mid.y), PI / 2.0, ROOM.size.y], [Vector3(ROOM.end.x, 0, mid.y), -PI / 2.0, ROOM.size.y]]:
		var q := PlaneMesh.new()
		q.orientation = PlaneMesh.FACE_Z
		q.size = Vector2(w[2], tall)
		var turn := Basis(Vector3.UP, w[1])
		var a := q.surface_get_arrays(0)
		var uv: PackedVector2Array = a[Mesh.ARRAY_TEX_UV]
		for i in uv.size():
			uv[i] *= q.size / 0.8
		s._append(Transform3D(turn, w[0] + Vector3(0, FLOOR + tall / 2.0, 0)), a[Mesh.ARRAY_VERTEX], a[Mesh.ARRAY_NORMAL], uv,
			a[Mesh.ARRAY_INDEX], paint, "plaster")
	s.wood(Vector3(ROOM.size.x, 0.09, 0.015), Vector3(mid.x, FLOOR + 0.045, WALL_Z + 0.008), WALNUT)
	# A socket strip on the wall behind the table, with what is plugged in.
	_put(s, Vector3(-0.62, 0.14, WALL_Z + 0.02))
	s.box(Vector3(0.30, 0.05, 0.04), Vector3.ZERO, Color(0.86, 0.84, 0.78))
	for i in 4:
		s.rod(0.018, 0.018, 0.002, Vector3(-0.105 + 0.07 * i, 0, 0.02), Color(0.70, 0.68, 0.62), "matte", Basis(Vector3.RIGHT, PI / 2.0))
	for i: int in [0, 1, 3]:
		var x := -0.105 + 0.07 * i
		s.box(Vector3(0.032, 0.034, 0.030), Vector3(x, 0, 0.036), Clutter.BLACK)
		s.add(Probes.tube(Vector3(x, 0, 0.05), Vector3(x, -0.03, 0.09), Vector3(x + 0.03, -0.1, 0.03), Vector3(x + 0.05, -0.30, 0.035), 0.0035),
			Transform3D.IDENTITY, Clutter.BLACK)
	_finish(s, "Room")


func _table() -> void:
	var s := Solids.new(3)
	s.oak_top(TABLE, Vector3(0, 0.02, 0))
	# Four legs, and a stiffening board under the edge of the top all round.
	var leg := 0.07
	var x := TABLE.x / 2.0 - 0.05 - leg / 2.0
	var z := TABLE.z / 2.0 - 0.04 - leg / 2.0
	for sx: int in [-1, 1]:
		for sz: int in [-1, 1]:
			s.wood(Vector3(leg, -FLOOR, leg), Vector3(sx * x, FLOOR / 2.0, sz * z), OAK_LEG)
		s.wood(Vector3(0.024, 0.10, 2.0 * z - leg), Vector3(sx * x, -0.05, 0), OAK_LEG.darkened(0.05))
	for sz: int in [-1, 1]:
		s.wood(Vector3(2.0 * x - leg, 0.10, 0.024), Vector3(0, -0.05, sz * z), OAK_LEG.darkened(0.05))
	# Years of work: rings of coffee cups and burns of the iron.
	for r: Array in [[-0.625, 0.265, 0.036], [-0.60, 0.215, 0.036], [0.15, 0.40, 0.034]]:
		s.ring(r[2], r[2] + 0.004, Vector3(r[0], 0.0402, r[1]), Color(0.20, 0.10, 0.04, 0.28), "glass", Basis.from_scale(Vector3(1, 0.05, 1)))
	for b: Array in [[0.42, 0.395, 0.4], [0.455, 0.405, 0.9], [-0.18, 0.42, 0.5]]:
		s.ball(0.009, Vector3(b[0], 0.0402, b[1]), Color(0.08, 0.04, 0.02, 0.6), "glass", Vector3(b[2], 0.02, 1.0))
	_finish(s, "Table", true)


# -------------------------------------------------------- left: shelves ----

func _left_shelves() -> void:
	var s := Solids.new(11)
	var x0 := -1.78
	var x1 := -0.93
	var mid := (x0 + x1) / 2.0
	var deep := 0.34
	var z := WALL_Z + 0.01 + deep / 2.0
	var top := 1.0
	for x: float in [x0 + 0.012, x1 - 0.012]:
		s.wood(Vector3(0.024, top - FLOOR, deep), Vector3(x, (top + FLOOR) / 2.0, z), WALNUT)
	var levels: Array[float] = [-0.64, -0.29, 0.05, 0.42, 0.72, top - 0.012]
	for y in levels:
		s.wood(Vector3(x1 - x0 - 0.05, 0.024, deep - 0.004), Vector3(mid, y, z), WALNUT.lightened(0.06))
	for y: float in [-0.46, 0.86]:
		s.wood(Vector3(x1 - x0 - 0.05, 0.09, 0.012), Vector3(mid, y, WALL_Z + 0.02), WALNUT.darkened(0.1))
	var on := func(level: int, x: float, dz := 0.0, turn := 0.0) -> void:
		_put(s, Vector3(mid + x, levels[level] + 0.012, z + dz), turn)

	on.call(0, -0.20, 0.0, 0.05)
	Clutter.toolbox(s)
	on.call(0, 0.23, 0.0, -0.08)
	var cables := s.at
	Clutter.carton(s, Vector3(0.27, 0.20, 0.25), true)
	for i in 3:  # three dead computers in a pile
		on.call(1, -0.18 + 0.012 * (i % 2), 0.02, [0.03, -0.05, 0.08][i])
		s.at.origin.y += 0.078 * i
		Clutter.breadbin(s, [Clutter.BEIGE, Color(0.70, 0.62, 0.46), Clutter.BEIGE.lightened(0.08)][i])
	for i in 2:
		on.call(1, 0.23, 0.0, [0.0, -0.09][i])
		s.at.origin.y += 0.094 * i
		Clutter.old_drive(s, [Clutter.BEIGE, Color(0.72, 0.65, 0.50)][i])
	on.call(2, -0.18, 0.0, 0.10)
	Clutter.monitor(s)
	on.call(2, 0.20, 0.02, -0.12)
	Clutter.radio(s)
	s.at.origin.y += 0.155
	s.at.origin.x -= 0.05
	Clutter.disk_box(s)
	on.call(3, -0.22, 0.0)
	Clutter.drawers(s, 6, 6)
	for i in 4:
		on.call(3, 0.03 + 0.078 * i, 0.03 * (i % 2) + 0.05)
		Clutter.jar(s, [0.7, 0.35, 0.55, 0.8][i])
	on.call(3, 0.10, -0.09, 0.3)
	Clutter.bottle(s, Color(0.15, 0.32, 0.55))
	on.call(3, 0.20, -0.09)
	Clutter.bottle(s, Color(0.75, 0.55, 0.12), 0.03, 0.17)
	on.call(3, 0.33, -0.08)
	Clutter.reel(s, Color(0.70, 0.30, 0.12), 0.045, 0.06)
	on.call(4, -0.38)
	Clutter.books(s, 0.46)
	on.call(4, 0.22, 0.0, 0.2)
	Clutter.papers(s, 14)
	on.call(4, 0.22, 0.02)
	s.at.origin.y += 0.085
	Clutter.coil(s, Clutter.BLACK)
	on.call(5, -0.24, 0.0, 0.07)
	var supplies := s.at
	Clutter.carton(s, Vector3(0.34, 0.24, 0.28))
	on.call(5, 0.055, 0.0, -0.10)
	var keycaps := s.at
	Clutter.carton(s, Vector3(0.24, 0.16, 0.26))
	on.call(5, 0.25, 0.06)
	Clutter.plant(s, 13, 0.34)
	var node := _furniture(s, "Shelves")
	_written(node, "PSU\n(dead?)", supplies, Vector3(0, 0.12, 0.141), 0.0011, 0.05)
	_written(node, "KEYCAPS", keycaps, Vector3(0, 0.08, 0.131), 0.0009, -0.04)
	_written(node, "CABLES", cables, Vector3(0, 0.05, 0.128), 0.0009, 0.03)


# ------------------------------------------------------ right: a cabinet ----

func _cabinet() -> void:
	var s := Solids.new(23)
	var x0 := 0.93
	var x1 := 1.75
	var mid := (x0 + x1) / 2.0
	var deep := 0.40
	var back := WALL_Z + 0.01
	var z := back + deep / 2.0
	var front := back + deep
	var top := 0.96
	var foot := FLOOR + 0.07
	var t := 0.022
	for x: float in [x0 + t / 2.0, x1 - t / 2.0]:
		s.wood(Vector3(t, top - foot, deep), Vector3(x, (top + foot) / 2.0, z), PINE)
	s.wood(Vector3(x1 - x0 - 2.0 * t, top - foot, 0.008), Vector3(mid, (top + foot) / 2.0, back + 0.004), PINE.darkened(0.45))
	s.wood(Vector3(x1 - x0 + 0.04, 0.028, deep + 0.03), Vector3(mid, top + 0.014, z + 0.008), PINE.darkened(0.08))
	s.wood(Vector3(x1 - x0, 0.07, deep - 0.05), Vector3(mid, FLOOR + 0.035, z - 0.02), PINE.darkened(0.3))
	var levels: Array[float] = [foot + 0.011, 0.02, 0.20, 0.47, 0.72]
	for y in levels:
		s.wood(Vector3(x1 - x0 - 2.0 * t, 0.02, deep - 0.02), Vector3(mid, y, z - 0.006), PINE.darkened(0.05))
	var knob := Color(0.72, 0.56, 0.26)
	# Below: two closed doors.
	var half := (x1 - x0) / 2.0
	var lower := 0.02 - foot
	for side: int in [-1, 1]:
		_door(s, Transform3D(Basis.IDENTITY, Vector3(mid + side * half / 2.0, foot + lower / 2.0, front)), Vector2(half - 0.004, lower - 0.004),
			-side * (half / 2.0 - 0.035), knob)
	# Between: three drawers, the middle one left open with cables in it.
	var w := (x1 - x0) / 3.0
	for i in 3:
		var out := [0.0, 0.13, 0.015][i] as float
		var c := Vector3(x0 + (i + 0.5) * w, 0.11, front + 0.010 + out)
		s.at = Transform3D.IDENTITY
		s.wood(Vector3(w - 0.006, 0.162, 0.02), c, PINE)
		s.ball(0.013, c + Vector3(0, 0, 0.02), knob, "metal")
		if out > 0.1:
			for sx: int in [-1, 1]:
				s.wood(Vector3(0.012, 0.12, out), c + Vector3(sx * (w / 2.0 - 0.02), 0.0, -out / 2.0), PINE.darkened(0.12))
			s.wood(Vector3(w - 0.04, 0.008, out), c + Vector3(0, -0.055, -out / 2.0), PINE.darkened(0.2))
			for k in 6:
				var a := c + Vector3(s.rng.randf_range(-0.09, 0.09), -0.03, s.rng.randf_range(-0.11, -0.03))
				var b := c + Vector3(s.rng.randf_range(-0.09, 0.09), -0.03, s.rng.randf_range(-0.11, -0.03))
				var up := Vector3(0, s.rng.randf_range(0.10, 0.18), 0)
				s.add(Probes.tube(a, a + up, b + up, b, 0.0035), Transform3D.IDENTITY,
					[Clutter.BLACK, Color(0.55, 0.10, 0.08), Color(0.62, 0.60, 0.55)][k % 3], "gloss")
			var over := c + Vector3(0.05, 0.02, -0.03)
			s.add(Probes.tube(over, over + Vector3(0, 0.12, 0.02), over + Vector3(0.01, 0.12, 0.07), over + Vector3(0.015, -0.16, 0.055), 0.0035),
				Transform3D.IDENTITY, Clutter.BLACK, "gloss")
	# Above: the left door is shut, the right one stands wide open.
	var upper := top - 0.20
	_door(s, Transform3D(Basis.IDENTITY, Vector3(mid - half / 2.0, 0.20 + upper / 2.0, front)), Vector2(half - 0.004, upper - 0.004), half / 2.0 - 0.035, knob)
	var wide := Basis(Vector3.UP, 1.95)
	_door(s, Transform3D(wide, Vector3(x1, 0.20 + upper / 2.0, front + 0.01) - wide * Vector3(half / 2.0, 0, 0)), Vector2(half - 0.004, upper - 0.004),
		-(half / 2.0 - 0.035), knob)
	var inside := mid + half / 2.0
	var on := func(level: int, x: float, dz := 0.0, turn := 0.0) -> void:
		_put(s, Vector3(inside + x, levels[level] + 0.010, z + dz), turn)
	on.call(2, -0.07, 0.03, 0.1)
	Clutter.soldering(s)
	on.call(2, 0.13, -0.08)
	Clutter.reel(s, Color(0.72, 0.73, 0.75), 0.034, 0.05)
	on.call(2, 0.13, -0.08)
	s.at.origin.y += 0.05
	Clutter.reel(s, Color(0.70, 0.30, 0.12), 0.034, 0.05)
	on.call(3, -0.18, 0.02)
	Clutter.books(s, 0.24, 0.21)
	on.call(3, 0.13, 0.03)
	Clutter.tool_tin(s)
	on.call(4, -0.08, 0.02, 0.08)
	var chips := s.at
	Clutter.carton(s, Vector3(0.20, 0.13, 0.22))
	on.call(4, 0.12, 0.05)
	Clutter.jar(s, 0.5)
	on.call(4, 0.12, -0.06)
	Clutter.jar(s, 0.8)
	var on_top := top + 0.028
	_put(s, Vector3(mid - 0.22, on_top, z), 0.12)
	Clutter.breadbin(s, Color(0.70, 0.63, 0.48))
	_put(s, Vector3(mid - 0.20, on_top + 0.075, z - 0.02), -0.25)
	Clutter.bare_board(s, Vector2(0.30, 0.12))
	_put(s, Vector3(mid + 0.13, on_top, z), -0.06)
	Clutter.carton(s, Vector3(0.25, 0.17, 0.27), true)
	_put(s, Vector3(mid + 0.345, on_top, z - 0.05))
	Clutter.rolls(s)
	var node := _furniture(s, "Cabinet")
	_written(node, "SID / VIC", chips, Vector3(0, 0.065, 0.111), 0.0008, 0.03)


## A framed door in the XY plane; `knob_x` from its middle.
static func _door(s: Solids, at: Transform3D, size: Vector2, knob_x: float, knob: Color) -> void:
	s.at = at
	var f := 0.055
	s.wood(Vector3(size.x - 2.0 * f, size.y - 2.0 * f, 0.010), Vector3(0, 0, 0.008), PINE.darkened(0.10))
	for side: int in [-1, 1]:
		s.wood(Vector3(f, size.y, 0.020), Vector3(side * (size.x - f) / 2.0, 0, 0.010), PINE)
		s.wood(Vector3(size.x - 2.0 * f, f, 0.020), Vector3(0, side * (size.y - f) / 2.0, 0.010), PINE)
	s.ball(0.013, Vector3(knob_x, 0, 0.030), knob, "metal")
	s.at = Transform3D.IDENTITY


# ------------------------------------------------- shelves on the wall ----

func _wall_shelves() -> void:
	var s := Solids.new(37)
	var deep := 0.19
	var z := WALL_Z + deep / 2.0 + 0.001
	var levels: Array[float] = [0.50, 0.84]
	for y in levels:
		s.at = Transform3D.IDENTITY
		s.wood(Vector3(0.82, 0.024, deep), Vector3(0, y, z), OAK_LEG)
		for x: float in [-0.32, 0.32]:
			s.box(Vector3(0.022, 0.13, 0.005), Vector3(x, y - 0.077, WALL_Z + 0.004), Clutter.BLACK)
			s.box(Vector3(0.022, 0.005, 0.15), Vector3(x, y - 0.0145, z - 0.015), Clutter.BLACK)
			s.bar(Vector3(x, y - 0.125, WALL_Z + 0.006), Vector3(x, y - 0.016, WALL_Z + 0.13), 0.004, Clutter.BLACK)
	var on := func(level: int, x: float, dz := 0.0, turn := 0.0) -> void:
		_put(s, Vector3(x, levels[level] + 0.012, z + dz), turn)
	on.call(0, -0.39)
	Clutter.books(s, 0.36)
	on.call(0, 0.03, 0.03, 0.2)
	Clutter.clock(s)
	for i in 3:
		on.call(0, 0.125 + 0.077 * i, 0.035 - 0.02 * (i % 2))
		Clutter.jar(s, [0.45, 0.75, 0.6][i])
	on.call(0, 0.35, 0.0, -0.4)
	Clutter.mug(s, Color(0.20, 0.36, 0.48), false)
	on.call(1, -0.27, 0.02)
	Clutter.plant(s, 11, 0.24)
	on.call(1, -0.11, 0.0, 0.08)
	Clutter.disk_box(s)
	on.call(1, 0.08, 0.0, PI / 2.0 + 0.07)
	Clutter.papers(s, 9)
	on.call(1, 0.08, 0.02)
	s.at.origin.y += 0.055
	Clutter.reel(s, Color(0.70, 0.30, 0.12), 0.036, 0.05)
	on.call(1, 0.31, 0.0, -0.05)
	var fuses := s.at
	Clutter.carton(s, Vector3(0.19, 0.13, 0.15))
	var node := _furniture(s, "WallShelves")
	_written(node, "FUSES", fuses, Vector3(0, 0.065, 0.076), 0.0008, -0.04)


func _under_table() -> void:
	var s := Solids.new(41)
	_put(s, Vector3(-0.38, FLOOR, -0.22), 0.14)
	Clutter.carton(s, Vector3(0.36, 0.27, 0.30), true)
	_put(s, Vector3(0.02, FLOOR, -0.28), -0.1)
	Clutter.carton(s, Vector3(0.30, 0.20, 0.26))
	_put(s, Vector3(0.03, FLOOR + 0.20, -0.27), 0.12)
	Clutter.old_drive(s, Color(0.72, 0.65, 0.50))
	_put(s, Vector3(0.42, FLOOR, 0.06))
	Clutter.bin(s)
	_finish(s, "UnderTable")


## Things on the table the player may push about; they do nothing.
static func table_thing(thing: String) -> Node3D:
	var s := Solids.new(7)
	var size := Vector3(0.09, 0.095, 0.085)
	var middle := Vector3(0.008, 0, 0)
	match thing:
		"mug":
			Clutter.mug(s, Color(0.70, 0.27, 0.16))
		"notepad":
			Clutter.notepad(s)
			size = Vector3(0.13, 0.014, 0.15)
		"solder":
			Clutter.reel(s)
			s.add(Probes.tube(Vector3(0.02, 0.03, 0.015), Vector3(0.05, 0.05, 0.02), Vector3(0.04, 0.0, 0.05), Vector3(0.065, 0.0015, 0.04), 0.0007),
				Transform3D.IDENTITY, Clutter.STEEL, "metal")
			size = Vector3(0.064, 0.045, 0.062)
			middle = Vector3.ZERO
	var root := Node3D.new()
	root.add_child(s.commit("Model"))
	root.add_child(_grip(thing, size, middle))
	return root


static func _grip(thing: String, size: Vector3, middle: Vector3) -> StaticBody3D:
	var body := StaticBody3D.new()
	body.set_meta("instrument", thing)
	var shape := CollisionShape3D.new()
	var bs := BoxShape3D.new()
	bs.size = size
	shape.shape = bs
	shape.position = middle + Vector3(0, size.y / 2.0, 0)
	body.add_child(shape)
	return body


# ------------------------------------------------------------- the lamp ----

## What the clamp takes of the table: a fixed thing in the workspace.
static func lamp_foot() -> Node3D:
	var root := Node3D.new()
	root.position = LAMP_FOOT
	root.add_child(_grip("lamp", Vector3(0.055, 0.06, 0.05), Vector3.ZERO))
	return root


func _lamp() -> void:
	var steel := Color(0.60, 0.61, 0.62)
	var s := Solids.new(5)
	# The clamp holds the edge of the table; its screw is under it.
	var f := LAMP_FOOT
	s.box(Vector3(0.05, 0.012, 0.05), f + Vector3(0, 0.006, 0), LAMP_GREY, "gloss")
	s.box(Vector3(0.05, 0.10, 0.012), f + Vector3(0, -0.038, -0.031), LAMP_GREY, "gloss")
	s.box(Vector3(0.05, 0.012, 0.05), f + Vector3(0, -0.082, -0.006), LAMP_GREY, "gloss")
	s.bar(f + Vector3(0, -0.105, 0.005), f + Vector3(0, -0.045, 0.005), 0.005, steel, "metal")
	s.rod(0.014, 0.014, 0.004, f + Vector3(0, -0.044, 0.005), steel, "metal")
	s.bar(f + Vector3(-0.022, -0.105, 0.005), f + Vector3(0.022, -0.105, 0.005), 0.004, steel, "metal")
	s.rod(0.013, 0.013, 0.045, f + Vector3(0, 0.012, 0), LAMP_GREY, "gloss")
	# Two arms of twin rods with springs, joints with thumb screws.
	var root := f + Vector3(0, 0.065, 0)
	var neck := LAMP_HEAD
	for arm: Array in [[root, LAMP_ELBOW], [LAMP_ELBOW, neck]]:
		var from: Vector3 = arm[0]
		var to: Vector3 = arm[1]
		var way := (to - from).normalized()
		var side := way.cross(Vector3.BACK if absf(way.z) < 0.6 else Vector3.UP).normalized() * 0.011
		s.bar(from + side, to + side, 0.0042, LAMP_GREY, "gloss")
		s.bar(from - side, to - side, 0.0042, LAMP_GREY, "gloss")
		for k: int in [-1, 1]:
			var low := from + way * 0.02 + side * 1.9 + Vector3(0, 0, 0.012 * k)
			var high := from + way * 0.19 + Vector3(0, 0, 0.012 * k)
			var along := (high - low).normalized()
			s.bar(low, high, 0.0013, steel, "metal", 6)
			for i in 22:
				s.ring(0.0026, 0.0048, low + along * (0.03 + 0.0042 * i), Color(0.66, 0.60, 0.52), "metal", Basis(Quaternion(Vector3.UP, along)))
	for j: Vector3 in [root, LAMP_ELBOW, neck]:
		s.bar(j - Vector3(0, 0, 0.016), j + Vector3(0, 0, 0.016), 0.017, LAMP_GREY, "gloss", 18)
		s.bar(j + Vector3(0, 0, 0.016), j + Vector3(0, 0, 0.026), 0.008, Clutter.BLACK, "gloss", 12)
	# The cable runs along the arms and loops at the elbow.
	var over := (neck - LAMP_ELBOW).normalized()
	var under := (root - LAMP_ELBOW).normalized()
	s.add(Probes.tube(LAMP_ELBOW + over * 0.06 + Vector3(0, 0.012, 0), LAMP_ELBOW + Vector3(0.0, 0.07, 0), LAMP_ELBOW + Vector3(0.09, 0.02, 0),
		LAMP_ELBOW + under * 0.07 + Vector3(0.012, 0, 0), 0.003), Transform3D.IDENTITY, Clutter.BLACK)
	s.add(Probes.tube(root + Vector3(0, 0, -0.02), root + Vector3(0, 0.05, -0.06), f + Vector3(0.02, 0.0, -0.09), f + Vector3(0.03, -0.45, -0.08), 0.003),
		Transform3D.IDENTITY, Clutter.BLACK)
	_lamp_solid.append(_finish(s, "LampArm", true))

	# The shade: a bell under a slotted housing, white and lit inside.
	var aim := (LAMP_AIM - neck).normalized()
	var frame := Transform3D(Basis(Quaternion(Vector3.DOWN, aim)), neck + aim * -0.045 + Vector3(-0.034, -0.012, 0.0))
	var h := Solids.new(6)
	h.at = frame
	var bell := PackedVector2Array([Vector2(0.001, 0.0), Vector2(0.022, -0.001), Vector2(0.030, -0.006), Vector2(0.031, -0.020), Vector2(0.034, -0.068),
		Vector2(0.046, -0.078), Vector2(0.062, -0.094), Vector2(0.075, -0.116), Vector2(0.083, -0.140), Vector2(SHADE.x, -SHADE.y)])
	h.add(Solids.turned(bell), Transform3D.IDENTITY, LAMP_GREY)
	var lining := bell.slice(4)
	for i in lining.size():
		lining[i].x -= 0.0015
	h.add(Solids.turned(lining, 40, true), Transform3D.IDENTITY, Color(1.0, 0.93, 0.78), "light")
	h.ring(SHADE.x - 0.002, SHADE.x + 0.0005, Vector3(0, -SHADE.y, 0), LAMP_GREY)
	for i in 14:
		var around := Basis(Vector3.UP, TAU * i / 14.0)
		h.box(Vector3(0.004, 0.026, 0.0012), around * Vector3(0, -0.043, 0.0325), Color(0.03, 0.03, 0.03), "matte", around * Basis(Vector3.RIGHT, -0.06))
	h.rod(0.0045, 0.0045, 0.016, Vector3.ZERO, Clutter.BLACK)
	h.ball(0.030, Vector3(0, -0.118, 0), Color(1.0, 0.97, 0.86), "light")
	# The knuckle between the arm and the housing, and the loop of the cable.
	h.at = Transform3D.IDENTITY
	h.bar(neck, frame * Vector3(0.0, -0.055, 0), 0.006, steel, "metal")
	var cap := frame * Vector3(0, 0.014, 0)
	h.add(Probes.tube(cap, cap - aim * 0.07, neck + Vector3(0.05, 0.10, 0), neck + Vector3(0.02, 0.012, 0), 0.003), Transform3D.IDENTITY, Clutter.BLACK)
	_lamp_solid.append(_finish(h, "LampHead"))  # no shadow: the bulb is inside
	for m in _lamp_solid:
		_lamp_shadows[m] = m.cast_shadow

	var bulb := frame * Vector3(0, -0.118, 0)
	spot = SpotLight3D.new()
	spot.position = bulb
	spot.basis = Basis.looking_at(aim, Vector3.UP)
	spot.light_color = LAMP_LIGHT
	spot.light_energy = LAMP_ENERGY_GL if RenderingServer.get_current_rendering_method() == "gl_compatibility" else LAMP_ENERGY
	spot.spot_range = 2.2
	spot.spot_attenuation = 0.8
	spot.spot_angle = LAMP_ANGLE
	spot.spot_angle_attenuation = 0.6
	spot.shadow_enabled = true
	spot.shadow_bias = 0.02
	spot.shadow_normal_bias = 0.6
	spot.shadow_blur = 1.6
	spot.light_size = 0.02
	add_child(spot)
	_beam = _light_cone(frame, (LAMP_AIM - bulb).length())
	add_child(_beam)


## The lit air under the lamp: a hollow cone that glows a little, less at its
## edges, far from the lamp and near the eye.
func _light_cone(frame: Transform3D, reach: float) -> MeshInstance3D:
	var m := CylinderMesh.new()
	m.top_radius = SHADE.x * 0.97
	m.height = reach - (SHADE.y - 0.118)
	m.bottom_radius = m.top_radius + m.height * tan(deg_to_rad(LAMP_ANGLE * 0.8))
	m.cap_top = false
	m.cap_bottom = false
	m.radial_segments = 64
	m.rings = 1
	var shader := Shader.new()
	shader.code = """
shader_type spatial;
render_mode unshaded, blend_add, cull_disabled, depth_draw_never, shadows_disabled, fog_disabled;
uniform vec3 glow : source_color;
uniform float strength;
uniform float tall;
varying float down;
void vertex() {
	down = 0.5 - VERTEX.y / tall;
}
void fragment() {
	float edge = abs(dot(normalize(NORMAL), normalize(VIEW)));
	float near = smoothstep(0.08, 0.55, -VERTEX.z);
	ALBEDO = glow;
	ALPHA = strength * edge * edge * pow(clamp(1.0 - down, 0.0, 1.0), 2.0) * near;
}
"""
	var mat := ShaderMaterial.new()
	mat.shader = shader
	mat.set_shader_parameter("glow", LAMP_LIGHT)
	mat.set_shader_parameter("strength", 0.32)
	mat.set_shader_parameter("tall", m.height)
	var mi := MeshInstance3D.new()
	mi.name = "LightCone"
	mi.mesh = m
	mi.material_override = mat
	mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	mi.transform = frame * Transform3D(Basis.IDENTITY, Vector3(0, -SHADE.y - m.height / 2.0, 0))
	return mi


# ---------------------------------------------------------- the daylight ----

## The even light of the room: ambient, and two soft lights without shadows
## so that things keep their shape.
static func room_light(parent: Node3D) -> void:
	var env := WorldEnvironment.new()
	var e := Environment.new()
	e.background_mode = Environment.BG_COLOR
	e.background_color = Color(0.10, 0.08, 0.07)
	e.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	e.ambient_light_color = ROOM_LIGHT
	e.ambient_light_energy = AMBIENT
	e.ssao_enabled = true  # dark corners on the shelves; not in the browser
	e.ssao_radius = 0.25
	e.ssao_intensity = 0.7 if RenderingServer.get_current_rendering_method() == "gl_compatibility" else 1.6
	env.environment = e
	parent.add_child(env)
	for l: Array in [[Vector3(-55, -35, 0), 1.0], [Vector3(-35, 60, 0), 0.45]]:
		var fill := DirectionalLight3D.new()
		fill.rotation_degrees = l[0]
		fill.light_color = ROOM_LIGHT
		fill.light_energy = FILL * l[1]
		fill.light_specular = 0.3
		parent.add_child(fill)
