extends RefCounted
## Instruments and hand tools that lie on the bench (issue #79), built from
## code: the multimeter, the oscilloscope, the logic probe, the meter's test
## probes, magnifier, thermal camera, cleaning tools and a nose.
## Every body has a collider with the meta "instrument". Preloaded, not
## class_name (see main.gd). All sizes in metres.

const METER_SIZE := Vector3(0.078, 0.03, 0.138)
const SCOPE_SIZE := Vector3(0.21, 0.13, 0.09)
const PEN_LEN := 0.14
const LED_COLORS := {"high": Color(1.0, 0.12, 0.05), "low": Color(0.1, 0.9, 0.2), "pulsing": Color(1.0, 0.75, 0.05)}
const KNOB := Color(0.45, 0.45, 0.47)


## The multimeter lying on its back; `face` is the texture of its front.
static func meter(face: Texture2D) -> Node3D:
	var root := Node3D.new()
	_box(root, METER_SIZE, Vector3(0, METER_SIZE.y / 2.0, 0), Color(0.86, 0.42, 0.08))
	_screen(root, Vector2(METER_SIZE.x, METER_SIZE.z), Transform3D(Basis(Vector3.RIGHT, -PI / 2.0),
		Vector3(0, METER_SIZE.y + 0.0003, 0)), face)
	_pick(root, "meter", METER_SIZE, METER_SIZE.y / 2.0)
	return root


## The oscilloscope standing on the table, its front to +Z.
static func scope(picture: Texture2D) -> Node3D:
	var root := Node3D.new()
	var s := SCOPE_SIZE
	_box(root, s, Vector3(0, s.y / 2.0 + 0.006, 0), Color(0.3, 0.31, 0.32))
	for x in [-0.08, 0.08]:
		_box(root, Vector3(0.02, 0.006, 0.07), Vector3(x, 0.003, 0), Color(0.1, 0.1, 0.1))
	var front := s.z / 2.0
	_box(root, Vector3(0.132, 0.108, 0.002), Vector3(-0.032, 0.073, front), Color(0.08, 0.08, 0.09))
	_screen(root, Vector2(0.12, 0.096), Transform3D(Basis.IDENTITY, Vector3(-0.032, 0.073, front + 0.0013)), picture)
	for y in [0.112, 0.082]:
		for x in [0.055, 0.084]:
			_knob(root, Vector3(x, y, front), 0.009, KNOB)
	# The two inputs, in the colours of their probes.
	for i in 2:
		var at := input_at(i)
		_knob(root, Vector3(at.x, at.y, front), 0.0085, [Color(0.95, 0.72, 0.02), Color(0.05, 0.22, 0.85)][i])
		_knob(root, Vector3(at.x, at.y, front + 0.004), 0.0055, KNOB)
	_pick(root, "scope", s, s.y / 2.0 + 0.006)
	for i in 2:
		var at := input_at(i)
		_pick(root, ["scope_yellow", "scope_blue"][i], Vector3(0.022, 0.022, 0.016), at.y, at.x, front + 0.008)
	return root


## Where the cable of probe i leaves the scope, in the scope's frame.
static func input_at(i: int) -> Vector3:
	return Vector3(0.055 + 0.029 * i, 0.04, SCOPE_SIZE.z / 2.0 + 0.012)


## A pointed probe with its tip at the origin and the grip up along +Y.
static func test_probe(color: Color) -> Node3D:
	var root := Node3D.new()
	_cone(root, 0.0002, 0.0009, 0.0, 0.004, Color(0.8, 0.8, 0.82), 0.8)
	_cone(root, 0.0009, 0.0009, 0.004, 0.017, Color(0.8, 0.8, 0.82), 0.8)
	_cone(root, 0.0022, 0.0032, 0.017, 0.032, color)
	_cone(root, 0.0052, 0.0052, 0.032, 0.0345, color)
	_cone(root, 0.0034, 0.0042, 0.0345, 0.095, color)
	_cone(root, 0.003, 0.0016, 0.095, 0.106, color.darkened(0.4))
	return root


## The logic probe: a pen with one light, tip at the origin, grip along +Y.
static func logic_pen(level := "") -> Node3D:
	var root := Node3D.new()
	_cone(root, 0.0002, 0.0009, 0.0, 0.004, Color(0.8, 0.8, 0.82), 0.8)
	_cone(root, 0.0009, 0.0009, 0.004, 0.014, Color(0.8, 0.8, 0.82), 0.8)
	_cone(root, 0.002, 0.0062, 0.014, 0.03, Color(0.12, 0.13, 0.16))
	_cone(root, 0.0062, 0.0062, 0.03, 0.128, Color(0.2, 0.35, 0.6))
	_cone(root, 0.0062, 0.004, 0.128, PEN_LEN, Color(0.12, 0.13, 0.16))
	var lit := LED_COLORS.has(level)
	_cone(root, 0.0068, 0.0068, 0.034, 0.041, LED_COLORS.get(level, Color(0.25, 0.25, 0.25)))
	if lit:
		var m: StandardMaterial3D = root.get_child(-1).material_override
		m.emission_enabled = true
		m.emission = LED_COLORS[level]
		m.emission_energy_multiplier = 2.0
	return root


## A collider that says which instrument a click hit.
static func _pick(root: Node3D, name: String, size: Vector3, y: float, x := 0.0, z := 0.0) -> void:
	var body := StaticBody3D.new()
	body.set_meta("instrument", name)
	body.position = Vector3(x, y, z)
	var shape := CollisionShape3D.new()
	var bs := BoxShape3D.new()
	bs.size = size
	shape.shape = bs
	body.add_child(shape)
	root.add_child(body)


## The pen lying on the table along X, with a finger-sized collider.
static func pen_on_table() -> Node3D:
	var root := Node3D.new()
	var pen := logic_pen()
	pen.rotation.z = -PI / 2.0
	pen.position = Vector3(-PEN_LEN / 2.0, 0.0068, 0)
	root.add_child(pen)
	_pick(root, "logic", Vector3(PEN_LEN, 0.016, 0.018), 0.008)
	return root


## A hand tool resting on the table: "magnifier", "thermal", "nose", or one of
## Cleaning.TOOLS.
static func tool(name: String) -> Node3D:
	var root := Node3D.new()
	match name:
		"magnifier":
			var ring := MeshInstance3D.new()
			var torus := TorusMesh.new()
			torus.inner_radius = 0.026
			torus.outer_radius = 0.031
			ring.mesh = torus
			ring.position.y = 0.004
			ring.material_override = _mat(Color(0.3, 0.3, 0.32), 0.6)
			root.add_child(ring)
			var lens := MeshInstance3D.new()
			var disc := CylinderMesh.new()
			disc.top_radius = 0.027
			disc.bottom_radius = 0.027
			disc.height = 0.002
			lens.mesh = disc
			lens.position.y = 0.004
			var glass := _mat(Color(0.7, 0.85, 0.9, 0.3), 0.0)
			glass.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
			glass.roughness = 0.05
			lens.material_override = glass
			root.add_child(lens)
			var grip := Node3D.new()
			grip.rotation.z = -PI / 2.0
			grip.position = Vector3(0.03, 0.005, 0)
			root.add_child(grip)
			_cone(grip, 0.003, 0.003, 0.0, 0.012, Color(0.3, 0.3, 0.32), 0.6)
			_cone(grip, 0.005, 0.006, 0.012, 0.08, Color(0.12, 0.07, 0.04))
			_pick(root, name, Vector3(0.15, 0.014, 0.064), 0.007, 0.038)
		"thermal":
			_box(root, Vector3(0.062, 0.034, 0.04), Vector3(0, 0.017, 0), Color(0.1, 0.1, 0.11))
			_box(root, Vector3(0.064, 0.008, 0.042), Vector3(0, 0.017, 0), Color(0.75, 0.32, 0.03))
			_box(root, Vector3(0.022, 0.022, 0.06), Vector3(0, 0.012, 0.045), Color(0.1, 0.1, 0.11))
			_screen(root, Vector2(0.046, 0.03), Transform3D(Basis(Vector3.RIGHT, -PI / 2.0),
				Vector3(0, 0.0343, 0)), _heat_picture())
			_pick(root, name, Vector3(0.066, 0.036, 0.1), 0.018, 0.0, 0.026)
		"nose":
			var skin := Color(0.62, 0.36, 0.27)
			# A plaster cast: a patch of face with the nose on it.
			_box(root, Vector3(0.052, 0.004, 0.062), Vector3(0, 0.002, -0.004), Color(0.16, 0.13, 0.11))
			var cast := MeshInstance3D.new()
			cast.mesh = _nose_mesh()
			cast.position.y = 0.0045
			cast.material_override = _mat(skin, 0.0)
			root.add_child(cast)
			for x in [-0.0045, 0.0045]:
				_ball(root, Vector3(x, 0.011, 0.0092), Vector3(0.0024, 0.002, 0.0022), Color(0.1, 0.04, 0.03))
			_pick(root, name, Vector3(0.045, 0.028, 0.06), 0.014, 0.0, -0.01)
		"air":
			_cone(root, 0.021, 0.021, 0.0, 0.116, Color(0.05, 0.16, 0.42))
			_cone(root, 0.021, 0.007, 0.116, 0.124, Color(0.4, 0.4, 0.42), 0.6)
			_cone(root, 0.006, 0.006, 0.124, 0.138, Color(0.5, 0.05, 0.03))
			_cone(root, 0.0212, 0.0212, 0.045, 0.085, Color(0.55, 0.55, 0.55))
			_pick(root, name, Vector3(0.044, 0.14, 0.044), 0.07)
		"contact":
			_cone(root, 0.016, 0.016, 0.0, 0.088, Color(0.75, 0.6, 0.05))
			_cone(root, 0.016, 0.006, 0.088, 0.095, Color(0.4, 0.4, 0.42), 0.6)
			_cone(root, 0.005, 0.005, 0.095, 0.108, Color(0.75, 0.75, 0.72))
			_cone(root, 0.0162, 0.0162, 0.03, 0.066, Color(0.1, 0.1, 0.12))
			_pick(root, name, Vector3(0.034, 0.11, 0.034), 0.055)
		"alcohol":
			_cone(root, 0.02, 0.02, 0.0, 0.08, Color(0.38, 0.45, 0.5))
			_cone(root, 0.02, 0.009, 0.08, 0.098, Color(0.38, 0.45, 0.5))
			_cone(root, 0.01, 0.01, 0.098, 0.112, Color(0.55, 0.06, 0.04))
			_box(root, Vector3(0.014, 0.012, 0.036), Vector3(0, 0.118, 0.008), Color(0.55, 0.06, 0.04))
			_cone(root, 0.0202, 0.0202, 0.02, 0.06, Color(0.6, 0.6, 0.58))
			_pick(root, name, Vector3(0.042, 0.126, 0.05), 0.063)
		"brush":
			_box(root, Vector3(0.17, 0.005, 0.011), Vector3(0.012, 0.0035, 0), Color(0.02, 0.28, 0.26))
			_box(root, Vector3(0.024, 0.01, 0.01), Vector3(-0.06, 0.011, 0), Color(0.5, 0.52, 0.55))
			_pick(root, name, Vector3(0.175, 0.018, 0.022), 0.009, 0.012)
		"swab":
			# A tub of them.
			_cone(root, 0.017, 0.019, 0.0, 0.034, Color(0.2, 0.3, 0.42))
			for i in 9:
				var stick := Node3D.new()
				var out := Vector2.from_angle(i * 2.4) * (0.003 + 0.001 * i)
				stick.position = Vector3(out.x, 0.012, out.y)
				stick.rotation = Vector3(out.y * 18.0, 0, -out.x * 18.0)
				root.add_child(stick)
				_cone(stick, 0.0011, 0.0011, 0.0, 0.04, Color(0.12, 0.3, 0.5))
				_cone(stick, 0.0022, 0.0018, 0.04, 0.052, Color(0.58, 0.58, 0.56))
			_pick(root, name, Vector3(0.042, 0.064, 0.042), 0.032)
	return root


## Relief of a nose, its tip towards +Z: a ridge that rises and widens from
## between the eyes to the tip, and two wings.
static func _nose_mesh() -> ArrayMesh:
	const W := 40
	const H := 52
	var height := func(p: Vector2) -> float:  # millimetres
		var along := clampf((p.y + 24.0) / 33.0, 0.0, 1.0)  # 0 at the bridge, 1 at the tip
		var wide := lerpf(3.6, 6.2, along)
		var ridge := lerpf(3.0, 17.0, pow(along, 1.3)) * exp(-pow(p.x / wide, 2.0))
		ridge *= 1.0 - smoothstep(9.0, 16.5, p.y)
		ridge *= smoothstep(-30.0, -20.0, p.y)
		var wings := 0.0
		for side in [-1.0, 1.0]:
			wings += 6.5 * exp(-(pow((p.x - side * 8.0) / 3.4, 2.0) + pow((p.y - 9.0) / 4.6, 2.0)))
		var cheek := 3.0 * (1.0 - smoothstep(0.55, 1.0, Vector2(p.x / 25.0, p.y / 30.0).length()))
		return cheek + maxf(ridge, wings) + 0.35 * minf(ridge, wings)
	var st := SurfaceTool.new()
	st.begin(Mesh.PRIMITIVE_TRIANGLES)
	for r in H + 1:
		for c in W + 1:
			var p := Vector2(lerpf(-25.0, 25.0, float(c) / W), lerpf(-30.0, 30.0, float(r) / H))
			st.add_vertex(Vector3(p.x, height.call(p), p.y - 4.0) * 0.001)
	for r in H:
		for c in W:
			var a := r * (W + 1) + c
			for v in [a, a + 1, a + W + 1, a + 1, a + W + 2, a + W + 1]:
				st.add_index(v)
	st.generate_normals()
	return st.commit()


## What the thermal camera's display shows at rest: a warm spot.
static func _heat_picture() -> Texture2D:
	var g := Gradient.new()
	g.offsets = [0.0, 0.35, 0.7, 1.0]
	g.colors = [Color(0.95, 0.8, 0.2), Color(0.8, 0.2, 0.1), Color(0.25, 0.05, 0.4), Color(0.03, 0.03, 0.2)]
	var t := GradientTexture2D.new()
	t.gradient = g
	t.fill = GradientTexture2D.FILL_RADIAL
	t.fill_from = Vector2(0.6, 0.45)
	t.fill_to = Vector2(1.0, 1.0)
	return t


static func _ball(parent: Node3D, at: Vector3, radii: Vector3, color: Color) -> void:
	var mi := MeshInstance3D.new()
	var s := SphereMesh.new()
	s.radius = 1.0
	s.height = 2.0
	mi.mesh = s
	mi.scale = radii
	mi.position = at
	mi.material_override = _mat(color, 0.0)
	parent.add_child(mi)


static func _screen(parent: Node3D, size: Vector2, at: Transform3D, tex: Texture2D) -> void:
	var mi := MeshInstance3D.new()
	var q := QuadMesh.new()
	q.size = size
	mi.mesh = q
	mi.transform = at
	var m := StandardMaterial3D.new()
	m.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	m.albedo_texture = tex
	m.texture_filter = BaseMaterial3D.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS
	mi.material_override = m
	parent.add_child(mi)


static func _box(parent: Node3D, size: Vector3, at: Vector3, color: Color) -> void:
	var mi := MeshInstance3D.new()
	var b := BoxMesh.new()
	b.size = size
	mi.mesh = b
	mi.position = at
	mi.material_override = _mat(color, 0.0)
	parent.add_child(mi)


static func _knob(parent: Node3D, at: Vector3, r: float, color: Color) -> void:
	var mi := MeshInstance3D.new()
	var m := CylinderMesh.new()
	m.top_radius = r * 0.9
	m.bottom_radius = r
	m.height = 0.012
	mi.mesh = m
	mi.position = at + Vector3(0, 0, 0.004)
	mi.rotation.x = PI / 2.0
	mi.material_override = _mat(color, 0.0)
	parent.add_child(mi)


static func _cone(parent: Node3D, r0: float, r1: float, y0: float, y1: float, color: Color, metal := 0.0) -> void:
	var mi := MeshInstance3D.new()
	var m := CylinderMesh.new()
	m.bottom_radius = r0
	m.top_radius = r1
	m.height = y1 - y0
	m.radial_segments = 20
	mi.mesh = m
	mi.position.y = (y0 + y1) / 2.0
	mi.material_override = _mat(color, metal)
	parent.add_child(mi)


static func _mat(color: Color, metal: float) -> StandardMaterial3D:
	var m := StandardMaterial3D.new()
	m.albedo_color = color
	m.metallic = metal
	m.roughness = 0.3 if metal > 0.0 else 0.55
	return m
