extends RefCounted
## The things that lie about in the workshop (#153). Each function adds one
## thing to a Solids; it stands on the origin of `s.at`, its front to +Z.
## Nothing here can be clicked. No real labels or logos. Metres.

const Solids = preload("res://scripts/solids.gd")
const Probes = preload("res://scripts/probes.gd")

const CARD := Color(0.70, 0.53, 0.35)
const BEIGE := Color(0.76, 0.71, 0.60)
const BROWN := Color(0.27, 0.21, 0.17)
const BLACK := Color(0.07, 0.07, 0.075)
const STEEL := Color(0.62, 0.63, 0.65)
const PAPER := Color(0.92, 0.89, 0.80)
const SPINES := [Color(0.55, 0.16, 0.13), Color(0.13, 0.26, 0.42), Color(0.76, 0.60, 0.28), Color(0.20, 0.36, 0.25),
	Color(0.88, 0.84, 0.74), Color(0.36, 0.24, 0.38), Color(0.75, 0.39, 0.16), Color(0.24, 0.25, 0.28)]


## Books and manuals side by side over `width`; the last one leans.
static func books(s: Solids, width: float, tall := 0.25) -> void:
	var x := 0.0
	while true:
		var t := s.rng.randf_range(0.012, 0.038)
		var h := tall * s.rng.randf_range(0.74, 1.0)
		var d := s.rng.randf_range(0.13, 0.17)
		var c: Color = SPINES[s.rng.randi() % SPINES.size()]
		var last := x + t + 0.10 > width
		var turn := Basis(Vector3.BACK, 0.28) if last else Basis.IDENTITY
		var foot := Vector3(x + (t * cos(0.28) + h * sin(0.28) if last else 0.0), 0, s.rng.randf_range(-0.012, 0.012))
		var put := func(size: Vector3, at: Vector3, color: Color) -> void:
			var from := Vector3(-t if last else 0.0, 0, 0)
			s.box(size, foot + turn * (from + at), color, "matte", turn)
		put.call(Vector3(t, h, d), Vector3(t / 2.0, h / 2.0, 0), c)
		put.call(Vector3(t - 0.004, 0.0005, d - 0.004), Vector3(t / 2.0, h, 0), PAPER)
		var mark := c.lightened(0.55) if c.get_luminance() < 0.5 else c.darkened(0.6)
		put.call(Vector3(t * 0.7, h * 0.22, 0.0006), Vector3(t / 2.0, h * 0.72, d / 2.0), mark)
		put.call(Vector3(t, 0.003, 0.0006), Vector3(t / 2.0, h * 0.12, d / 2.0), mark)
		if last:
			return
		x += t + 0.001


## A pile of magazines and loose schematics.
static func papers(s: Solids, count: int) -> void:
	var y := 0.0
	for i in count:
		var t := s.rng.randf_range(0.002, 0.009)
		var c: Color = PAPER.darkened(s.rng.randf_range(0.0, 0.12)) if s.rng.randf() < 0.6 \
			else SPINES[s.rng.randi() % SPINES.size()]
		s.box(Vector3(0.21, t, 0.29), Vector3(s.rng.randf_range(-0.012, 0.012), y + t / 2.0, s.rng.randf_range(-0.01, 0.01)),
			c, "matte", Basis(Vector3.UP, s.rng.randf_range(-0.16, 0.16)))
		y += t


## A cardboard box; an open one has its flaps out and cables looking out.
static func carton(s: Solids, size: Vector3, open := false) -> void:
	var tint := CARD.darkened(s.rng.randf_range(0.0, 0.18))
	var tape := Color(0.80, 0.68, 0.46)
	if not open:
		s.box(size, Vector3(0, size.y / 2.0, 0), tint)
		s.box(Vector3(size.x + 0.001, 0.0008, 0.05), Vector3(0, size.y, 0), tape, "gloss")
		s.box(Vector3(0.0008, size.y * 0.25, 0.05), Vector3(-size.x / 2.0, size.y * 0.875, 0), tape, "gloss")
		s.box(Vector3(0.0008, size.y * 0.25, 0.05), Vector3(size.x / 2.0, size.y * 0.875, 0), tape, "gloss")
		return
	var w := 0.004
	for side: int in [-1, 1]:
		s.box(Vector3(w, size.y, size.z), Vector3(side * size.x / 2.0, size.y / 2.0, 0), tint)
		s.box(Vector3(size.x, size.y, w), Vector3(0, size.y / 2.0, side * size.z / 2.0), tint.darkened(0.04))
		var flap := size.z * 0.42
		var lean := Basis(Vector3.BACK, side * -s.rng.randf_range(0.5, 1.1))
		s.box(Vector3(w, flap, size.z), Vector3(side * size.x / 2.0, size.y, 0) + lean * Vector3(0, flap / 2.0, 0),
			tint.lightened(0.05), "matte", lean)
		var front := Basis(Vector3.RIGHT, side * s.rng.randf_range(0.6, 2.2))
		s.box(Vector3(size.x, flap, w), Vector3(0, size.y, side * size.z / 2.0) + front * Vector3(0, flap / 2.0, 0),
			tint.lightened(0.03), "matte", front)
	s.box(Vector3(size.x, 0.004, size.z), Vector3(0, size.y * 0.6, 0), tint.darkened(0.6))
	for i in 7:
		var a := Vector3(s.rng.randf_range(-0.4, 0.4) * size.x, size.y * 0.6, s.rng.randf_range(-0.4, 0.4) * size.z)
		var b := Vector3(s.rng.randf_range(-0.4, 0.4) * size.x, size.y * 0.6, s.rng.randf_range(-0.4, 0.4) * size.z)
		var up := Vector3(0, size.y * s.rng.randf_range(0.4, 0.9), 0)
		var c: Color = [BLACK, BLACK, Color(0.6, 0.6, 0.58), Color(0.5, 0.1, 0.08), Color(0.12, 0.2, 0.45)][s.rng.randi() % 5]
		s.add(Probes.tube(a, a + up, b + up, b, 0.0035), Transform3D.IDENTITY, c, "gloss")


## The old "breadbin" computer, waiting for parts.
static func breadbin(s: Solids, color := BEIGE) -> void:
	s.box(Vector3(0.404, 0.034, 0.216), Vector3(0, 0.017, 0), color.darkened(0.05))
	var top := Basis(Vector3.RIGHT, 0.13)
	s.box(Vector3(0.400, 0.030, 0.205), Vector3(0, 0.044, -0.002), color, "matte", top)
	s.box(Vector3(0.33, 0.012, 0.095), Vector3(-0.025, 0.053, 0.045), BROWN.darkened(0.2), "matte", top)
	for row in 4:
		for i in 16:
			s.box(Vector3(0.0165, 0.012, 0.0165), Vector3(-0.172 + 0.0192 * i + 0.004 * (row % 2), 0.0665 - 0.0026 * row,
				0.013 + 0.0195 * row), BROWN, "matte", top)
	for i in 4:
		s.box(Vector3(0.024, 0.012, 0.0165), Vector3(0.172, 0.0665 - 0.0026 * i, 0.013 + 0.0195 * i),
			Color(0.45, 0.38, 0.30), "matte", top)
	for i in 9:
		s.box(Vector3(0.11, 0.001, 0.003), Vector3(0.11, 0.0716 - 0.001 * i, -0.09 + 0.008 * i), color.darkened(0.5), "matte", top)


## An older disk drive, the long one.
static func old_drive(s: Solids, color := BEIGE) -> void:
	s.box(Vector3(0.20, 0.090, 0.30), Vector3(0, 0.049, 0), color)
	s.box(Vector3(0.196, 0.05, 0.004), Vector3(0, 0.045, 0.151), BLACK)
	s.box(Vector3(0.14, 0.004, 0.003), Vector3(0, 0.047, 0.154), Color(0.02, 0.02, 0.02))
	s.box(Vector3(0.032, 0.02, 0.012), Vector3(0, 0.05, 0.157), Color(0.13, 0.13, 0.13))
	s.ball(0.003, Vector3(-0.08, 0.032, 0.153), Color(0.4, 0.05, 0.04), "gloss")
	for x: float in [-0.085, 0.085]:
		s.box(Vector3(0.02, 0.005, 0.24), Vector3(x, 0.0025, 0), BLACK)


## A colour monitor with a dark picture tube.
static func monitor(s: Solids) -> void:
	var shell := BEIGE.darkened(0.12)
	s.box(Vector3(0.36, 0.30, 0.13), Vector3(0, 0.155, 0.055), shell)
	s.box(Vector3(0.30, 0.24, 0.14), Vector3(0, 0.14, -0.07), shell.darkened(0.1))
	s.box(Vector3(0.325, 0.225, 0.004), Vector3(0, 0.178, 0.121), BROWN.darkened(0.45))
	s.box(Vector3(0.275, 0.195, 0.004), Vector3(0, 0.180, 0.124), Color(0.06, 0.08, 0.075), "gloss")
	s.box(Vector3(0.325, 0.034, 0.003), Vector3(0, 0.032, 0.121), shell.darkened(0.3))
	for i in 5:
		s.rod(0.007, 0.006, 0.008, Vector3(-0.13 + 0.03 * i, 0.032, 0.121), BLACK, "gloss", Basis(Vector3.RIGHT, PI / 2.0))


## A wooden radio with an aerial: what plays in a workshop all day.
static func radio(s: Solids) -> void:
	s.wood(Vector3(0.27, 0.15, 0.09), Vector3(0, 0.08, 0), Color(0.62, 0.40, 0.26))
	s.box(Vector3(0.13, 0.12, 0.003), Vector3(-0.06, 0.08, 0.046), Color(0.52, 0.45, 0.34))
	for i in 11:
		s.box(Vector3(0.13, 0.002, 0.002), Vector3(-0.06, 0.028 + 0.0104 * i, 0.048), BROWN)
	s.box(Vector3(0.10, 0.045, 0.003), Vector3(0.072, 0.118, 0.046), Color(0.95, 0.80, 0.50), "gloss")
	s.box(Vector3(0.0015, 0.04, 0.002), Vector3(0.09, 0.118, 0.048), Color(0.7, 0.1, 0.05))
	for x: float in [0.045, 0.10]:
		s.rod(0.016, 0.014, 0.014, Vector3(x, 0.05, 0.045), Color(0.85, 0.78, 0.62), "gloss", Basis(Vector3.RIGHT, PI / 2.0))
	s.bar(Vector3(0.12, 0.155, -0.03), Vector3(0.21, 0.40, -0.035), 0.0016, STEEL, "metal", 6)


## A cabinet of small drawers for resistors and chips; some are pulled out.
static func drawers(s: Solids, cols: int, rows: int) -> void:
	var cell := Vector2(0.056, 0.038)
	var size := Vector3(cols * cell.x + 0.008, rows * cell.y + 0.008, 0.15)
	s.box(size, Vector3(0, size.y / 2.0, 0), Color(0.17, 0.27, 0.38))
	for r in rows:
		for c in cols:
			var out := 0.045 if s.rng.randf() < 0.12 else 0.0
			var p := Vector3((c - (cols - 1) / 2.0) * cell.x, 0.004 + (r + 0.5) * cell.y, 0.075)
			s.box(Vector3(cell.x - 0.005, cell.y - 0.005, 0.006), p + Vector3(0, 0, 0.003 + out), Color(0.78, 0.76, 0.68), "gloss")
			s.box(Vector3(0.014, 0.005, 0.008), p + Vector3(0, -0.006, 0.009 + out), Color(0.60, 0.58, 0.52))
			s.box(Vector3(0.026, 0.010, 0.0006), p + Vector3(0, 0.007, 0.0064 + out), PAPER)
			if out > 0.0:
				s.box(Vector3(cell.x - 0.010, cell.y - 0.014, out), p + Vector3(0, -0.004, out / 2.0), Color(0.62, 0.60, 0.54))


## A jam jar with screws and nuts.
static func jar(s: Solids, fill := 0.6) -> void:
	var tall := s.rng.randf_range(0.085, 0.12)
	var c: Color = [Color(0.45, 0.44, 0.42), Color(0.60, 0.47, 0.22), Color(0.33, 0.33, 0.35)][s.rng.randi() % 3]
	s.rod(0.031, 0.031, tall * fill, Vector3(0, 0.003, 0), c.darkened(0.3))
	for i in 16:
		var p := Vector3(s.rng.randf_range(-0.018, 0.018), tall * fill + 0.003, s.rng.randf_range(-0.018, 0.018))
		var turn := Basis.from_euler(Vector3(s.rng.randf() * TAU, s.rng.randf() * TAU, 0))
		s.rod(0.002, 0.002, 0.012, p, c.lightened(0.25), "metal", turn, 6)
		s.rod(0.004, 0.004, 0.002, p, c.lightened(0.35), "metal", turn, 6)
	s.rod(0.034, 0.034, tall, Vector3.ZERO, Color(0.80, 0.92, 0.92, 0.32), "glass")
	s.rod(0.035, 0.035, 0.014, Vector3(0, tall, 0), [Color(0.62, 0.12, 0.10), Color(0.80, 0.66, 0.30), STEEL][s.rng.randi() % 3], "gloss")


static func mug(s: Solids, color: Color, coffee := true) -> void:
	s.rod(0.036, 0.040, 0.092, Vector3.ZERO, color, "gloss", Basis.IDENTITY, 28)
	s.rod(0.0365, 0.0365, 0.0006, Vector3(0, 0.092, 0), color.darkened(0.35), "gloss", Basis.IDENTITY, 28)
	s.rod(0.0350, 0.0350, 0.0006, Vector3(0, 0.0925, 0), Color(0.13, 0.065, 0.03) if coffee else color.darkened(0.6), "gloss", Basis.IDENTITY, 28)
	s.ring(0.0365, 0.0412, Vector3(0, 0.092, 0), color.lightened(0.1), "gloss")
	s.ring(0.019, 0.027, Vector3(0.050, 0.048, 0), color, "gloss", Basis(Vector3.RIGHT, PI / 2.0))


## A reel of solder or wire standing on its side wall.
static func reel(s: Solids, wire := Color(0.72, 0.73, 0.75), r := 0.030, h := 0.045) -> void:
	for y: float in [0.0, h - 0.004]:
		s.rod(r, r, 0.004, Vector3(0, y, 0), Color(0.13, 0.22, 0.42) if wire.s < 0.2 else BLACK, "gloss", Basis.IDENTITY, 24)
	for i in 8:
		s.ring(r * 0.45, r * 0.86, Vector3(0, 0.0045 + (h - 0.009) * (i + 0.5) / 8.0, 0), wire, "metal", Basis.from_scale(Vector3(1, 0.55, 1)))


## A cable wound up and thrown there.
static func coil(s: Solids, color: Color, r := 0.055) -> void:
	for i in 6:
		var turn := Basis.from_euler(Vector3(s.rng.randf_range(-0.12, 0.12), 0, s.rng.randf_range(-0.12, 0.12)))
		s.ring(r - 0.004, r + 0.004, Vector3(s.rng.randf_range(-0.009, 0.009), 0.007 + 0.0055 * i, s.rng.randf_range(-0.009, 0.009)),
			color, "gloss", turn)
	s.add(Probes.tube(Vector3(r, 0.03, 0), Vector3(r + 0.02, 0.05, 0.05), Vector3(r + 0.05, 0.0, 0.05), Vector3(r + 0.04, 0.006, 0.09), 0.004),
		Transform3D.IDENTITY, color, "gloss")
	s.box(Vector3(0.02, 0.012, 0.03), Vector3(r + 0.04, 0.007, 0.10), color.lightened(0.05))


## A pot plant whose shoots hang over the edge.
static func plant(s: Solids, shoots := 11, hang := 0.20) -> void:
	s.rod(0.045, 0.060, 0.095, Vector3.ZERO, Color(0.66, 0.33, 0.20), "matte", Basis.IDENTITY, 20)
	s.rod(0.064, 0.064, 0.018, Vector3(0, 0.085, 0), Color(0.70, 0.36, 0.22), "matte", Basis.IDENTITY, 20)
	s.rod(0.056, 0.056, 0.002, Vector3(0, 0.103, 0), Color(0.13, 0.09, 0.06), "matte", Basis.IDENTITY, 20)
	for i in shoots:
		var a := TAU * i / shoots + s.rng.randf_range(-0.2, 0.2)
		var out := Vector3(cos(a), 0, sin(a))
		if out.z < -0.3:
			out.z = -0.3  # the wall
		var reach := s.rng.randf_range(0.09, 0.15)
		var drop := hang * s.rng.randf_range(0.2, 1.0) if out.z > 0.2 else -0.08
		var p0 := Vector3(0, 0.10, 0)
		var p1 := p0 + Vector3(0, 0.11, 0) + out * 0.04
		var p2 := p0 + out * reach + Vector3(0, 0.08, 0)
		var p3 := out * reach + Vector3(0, 0.09 - drop, 0)
		s.add(Probes.tube(p0, p1, p2, p3, 0.0013), Transform3D.IDENTITY, Color(0.25, 0.38, 0.14))
		for k in 8:
			var t := 0.22 + 0.78 * k / 7.0
			var p := p0.bezier_interpolate(p1, p2, p3, t)
			var dir := (p0.bezier_derivative(p1, p2, p3, t).normalized() + out * 0.3).normalized()
			_leaf(s, p, dir, s.rng.randf_range(0.024, 0.040), k % 2 * 2 - 1)


static func _leaf(s: Solids, p: Vector3, dir: Vector3, size: float, side: int) -> void:
	var across := dir.cross(Vector3.UP)
	across = Vector3.RIGHT if across.length() < 0.05 else across.normalized()
	var way := (dir * 0.6 + across * side).normalized()
	var wide := way.cross(Vector3.UP).normalized() * size * 0.36
	var tip := p + way * size - Vector3(0, size * 0.25, 0)
	var mid := p + way * size * 0.45
	var v := PackedVector3Array([p, mid + wide, mid - wide, tip])
	var n := (Vector3.UP * 0.8 + way * 0.3).normalized()
	s._append(Transform3D.IDENTITY, v, PackedVector3Array([n, n, n, n]), PackedVector2Array(),
		PackedInt32Array([0, 1, 2, 1, 3, 2]), Color(0.24, 0.44, 0.17).lightened(s.rng.randf_range(0.0, 0.18)), "sheet")


## A temperature-controlled soldering station; its iron sits in the stand.
static func soldering(s: Solids) -> void:
	s.box(Vector3(0.11, 0.085, 0.13), Vector3(0, 0.0425, 0), Color(0.22, 0.30, 0.42))
	s.box(Vector3(0.10, 0.07, 0.003), Vector3(0, 0.045, 0.066), Color(0.80, 0.78, 0.72))
	s.box(Vector3(0.045, 0.02, 0.002), Vector3(-0.02, 0.06, 0.068), Color(0.10, 0.02, 0.02), "gloss")
	s.rod(0.012, 0.010, 0.012, Vector3(0.028, 0.045, 0.067), BLACK, "gloss", Basis(Vector3.RIGHT, PI / 2.0))
	s.box(Vector3(0.07, 0.012, 0.11), Vector3(0.115, 0.006, 0.01), BLACK)
	var lean := Basis(Vector3.RIGHT, 0.75)
	for i in 9:
		s.ring(0.0115, 0.0145, Vector3(0.115, 0.03, -0.005) + lean * Vector3(0, 0.0065 * i, 0), STEEL, "metal", lean)
	s.rod(0.007, 0.010, 0.10, Vector3(0.115, 0.03, -0.005) + lean * Vector3(0, 0.055, 0), Color(0.12, 0.30, 0.55), "gloss", lean)
	s.add(Probes.tube(Vector3(0.115, 0.143, 0.10), Vector3(0.115, 0.20, 0.16), Vector3(0.05, 0.0, 0.17), Vector3(0.03, 0.02, 0.066), 0.003),
		Transform3D.IDENTITY, BLACK)


static func toolbox(s: Solids) -> void:
	var red := Color(0.60, 0.11, 0.08)
	s.box(Vector3(0.40, 0.13, 0.19), Vector3(0, 0.065, 0), red, "gloss")
	s.box(Vector3(0.405, 0.045, 0.195), Vector3(0, 0.155, 0), red.lightened(0.05), "gloss")
	for x: float in [-0.12, 0.12]:
		s.box(Vector3(0.03, 0.045, 0.006), Vector3(x, 0.135, 0.099), STEEL, "metal")
		s.bar(Vector3(x * 0.6, 0.175, 0), Vector3(x * 0.6, 0.21, 0), 0.005, STEEL, "metal")
	s.bar(Vector3(-0.08, 0.21, 0), Vector3(0.08, 0.21, 0), 0.010, BLACK)


## Pliers, screwdrivers and brushes in an old tin.
static func tool_tin(s: Solids) -> void:
	s.rod(0.038, 0.038, 0.10, Vector3.ZERO, Color(0.55, 0.60, 0.58), "metal", Basis.IDENTITY, 20)
	s.rod(0.0385, 0.0385, 0.055, Vector3(0, 0.02, 0), Color(0.75, 0.30, 0.16), "matte", Basis.IDENTITY, 20)
	for i in 8:
		var a := TAU * i / 8.0
		var foot := Vector3(cos(a), 0, sin(a)) * 0.012 + Vector3(0, 0.02, 0)
		var top := Vector3(cos(a) * 0.05, s.rng.randf_range(0.15, 0.20), sin(a) * 0.035)
		var c: Color = [Color(0.75, 0.12, 0.08), Color(0.90, 0.68, 0.10), Color(0.12, 0.30, 0.60), Color(0.55, 0.36, 0.20)][i % 4]
		var neck := foot.lerp(top, 0.58)
		s.bar(foot, neck, 0.0028, STEEL, "metal", 6)
		s.bar(neck, top, 0.0085, c, "gloss", 8)


## Floppy disks in a box with its lid open.
static func disk_box(s: Solids) -> void:
	s.box(Vector3(0.155, 0.075, 0.12), Vector3(0, 0.0375, 0), Color(0.80, 0.76, 0.66))
	for i in 13:
		var lean := Basis(Vector3.RIGHT, -0.16)
		var c: Color = PAPER if i % 3 else SPINES[i % SPINES.size()]
		s.box(Vector3(0.133, 0.133, 0.0016), Vector3(s.rng.randf_range(-0.004, 0.004), 0.072, 0.045 - 0.0072 * i), c, "matte", lean)
	var lid := Basis(Vector3.RIGHT, -0.5)
	s.box(Vector3(0.155, 0.10, 0.004), Vector3(0, 0.075, -0.06) + lid * Vector3(0, 0.05, 0), Color(0.45, 0.35, 0.26, 0.6), "glass", lid)


static func bottle(s: Solids, color: Color, r := 0.027, h := 0.15) -> void:
	s.rod(r, r, h, Vector3.ZERO, color, "gloss", Basis.IDENTITY, 20)
	s.rod(r * 1.01, r * 1.01, h * 0.45, Vector3(0, h * 0.22, 0), PAPER, "matte", Basis.IDENTITY, 20)
	s.rod(r, r * 0.4, 0.018, Vector3(0, h, 0), color, "gloss", Basis.IDENTITY, 20)
	s.rod(r * 0.42, r * 0.42, 0.022, Vector3(0, h + 0.018, 0), BLACK, "matte", Basis.IDENTITY, 14)


## A bare circuit board nobody finished; lies flat or leans on something.
static func bare_board(s: Solids, size := Vector2(0.24, 0.11)) -> void:
	s.box(Vector3(size.x, 0.0016, size.y), Vector3(0, 0.003, 0), Color(0.10, 0.34, 0.16), "gloss")
	for i in 9:
		var p := Vector3(s.rng.randf_range(-0.42, 0.42) * size.x, 0.0065, s.rng.randf_range(-0.36, 0.36) * size.y)
		s.box(Vector3(0.012, 0.005, 0.036) if i % 2 else Vector3(0.034, 0.005, 0.012), p, BLACK, "matte")
	for i in 4:
		s.rod(0.005, 0.005, 0.016, Vector3(s.rng.randf_range(-0.45, 0.45) * size.x, 0.004, (i % 2 - 0.5) * size.y * 0.8), Color(0.15, 0.2, 0.42), "gloss")


## Rolled-up schematics standing in a tube.
static func rolls(s: Solids) -> void:
	s.rod(0.065, 0.065, 0.26, Vector3.ZERO, CARD.darkened(0.25), "matte", Basis.IDENTITY, 20)
	for i in 5:
		var a := TAU * i / 5.0
		var foot := Vector3(cos(a), 0, sin(a)) * 0.025 + Vector3(0, 0.05, 0)
		var top := Vector3(cos(a) * 0.055, s.rng.randf_range(0.36, 0.48), sin(a) * 0.045)
		s.bar(foot, top, 0.015, PAPER.darkened(0.06 * i), "matte", 14)
		s.bar(foot, top + (top - foot).normalized() * 0.0005, 0.011, BROWN, "matte", 12)


static func clock(s: Solids) -> void:
	var front := Basis(Vector3.RIGHT, PI / 2.0)
	s.rod(0.052, 0.052, 0.045, Vector3(0, 0.066, -0.022), Color(0.62, 0.14, 0.10), "gloss", front, 28)
	s.rod(0.045, 0.045, 0.001, Vector3(0, 0.066, 0.0232), PAPER, "matte", front, 28)
	for i in 12:
		var a := TAU * i / 12.0
		s.box(Vector3(0.002, 0.007, 0.0006), Vector3(sin(a) * 0.038, 0.066 + cos(a) * 0.038, 0.0246), BLACK, "matte", Basis(Vector3.BACK, -a))
	s.bar(Vector3(0, 0.066, 0.0252), Vector3(-0.018, 0.081, 0.0252), 0.0014, BLACK, "matte", 6)
	s.bar(Vector3(0, 0.066, 0.0258), Vector3(0.018, 0.094, 0.0258), 0.001, BLACK, "matte", 6)
	for x: float in [-0.03, 0.03]:
		s.bar(Vector3(x, 0.03, 0), Vector3(x * 1.4, 0, 0.008), 0.004, STEEL, "metal")
		s.ball(0.02, Vector3(x, 0.122, 0), STEEL, "metal", Vector3(1, 0.7, 1))


## A bin with crumpled schematics, some beside it.
static func bin(s: Solids) -> void:
	s.rod(0.10, 0.13, 0.28, Vector3.ZERO, Color(0.25, 0.27, 0.29), "matte", Basis.IDENTITY, 20)
	s.rod(0.122, 0.122, 0.002, Vector3(0, 0.279, 0), Color(0.08, 0.08, 0.08), "matte", Basis.IDENTITY, 20)
	for i in 11:
		var p := Vector3(s.rng.randf_range(-0.07, 0.07), s.rng.randf_range(0.28, 0.32), s.rng.randf_range(-0.07, 0.07))
		if i > 7:
			p = Vector3(s.rng.randf_range(0.17, 0.32), 0.025, s.rng.randf_range(-0.1, 0.18))
		var m := SphereMesh.new()  # few faces: a crumpled sheet
		m.radius = 0.034
		m.height = 0.06
		m.radial_segments = 5
		m.rings = 2
		s.add(m, Transform3D(Basis.from_euler(Vector3(s.rng.randf() * TAU, s.rng.randf() * TAU, 0)), p),
			PAPER.darkened(s.rng.randf_range(0.0, 0.15)))


## A notepad with a schematic scribbled on it, and a pencil.
static func notepad(s: Solids) -> void:
	s.box(Vector3(0.105, 0.007, 0.148), Vector3(0, 0.0035, 0), PAPER)
	s.box(Vector3(0.105, 0.0075, 0.012), Vector3(0, 0.00375, -0.069), Color(0.55, 0.16, 0.13))
	var ink := Color(0.16, 0.20, 0.42)
	for i in 6:
		s.box(Vector3(s.rng.randf_range(0.03, 0.08), 0.0003, 0.0012), Vector3(-0.012 + s.rng.randf_range(-0.004, 0.004), 0.0072, -0.045 + 0.011 * i), ink)
	for l: Array in [[0.05, 0.001, 0.0, 0.028], [0.05, 0.001, 0.0, 0.056], [0.001, 0.028, -0.025, 0.042], [0.001, 0.028, 0.025, 0.042], [0.016, 0.007, 0.0, 0.028]]:
		s.box(Vector3(l[0], 0.0003, l[1]), Vector3(l[2], 0.0072, l[3]), ink)
	var way := Basis(Vector3.UP, 0.5) * Basis(Vector3.RIGHT, -PI / 2.0)
	var foot := Vector3(0.055, 0.0105, 0.055)
	s.rod(0.0035, 0.0035, 0.13, foot, Color(0.90, 0.66, 0.12), "gloss", way, 6)
	s.rod(0.0035, 0.0006, 0.013, foot + way * Vector3(0, 0.13, 0), Color(0.82, 0.66, 0.46), "matte", way, 6)
