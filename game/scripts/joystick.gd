extends RefCounted
## A joystick in the style of the Competition Pro (issues #152, #156): rough
## black base, a smooth plate with four red arrows, red shaft and ball, two big
## red buttons. Built from code after a photo; the measures are estimates and
## there is no logo. Preloaded, not
## class_name (see main.gd). Metres; the origin is on the table.

const Floppy = preload("res://scripts/floppy.gd")
const Probes = preload("res://scripts/probes.gd")
const Solids = preload("res://scripts/solids.gd")
const BLACK := Color(0.05, 0.05, 0.055)
const RED := Color(0.75, 0.03, 0.03)
const BASE := Vector3(0.092, 0.034, 0.1)
const PLATE := 0.054  # the square under the stick
const STICK_Z := 0.017
const BUTTON_Z := -0.0285
const BUTTON_UP := BASE.y + 0.0045
const TILT := 0.24  # rad, stick against the switch
# Bits as on the port: up, down, left, right, fire.
const UP := 1
const DOWN := 2
const LEFT := 4
const RIGHT := 8
const FIRE := 16


static func build() -> Node3D:
	var root := Node3D.new()
	var b := BASE
	for x in [-0.036, 0.036]:
		for z in [-0.04, 0.04]:
			_round(root, 0.006, 0.004, Vector3(x, 0.002, z), BLACK.lightened(0.1))  # suction feet
	# The base: rough plastic, all its edges bevelled.
	var body := MeshInstance3D.new()
	body.mesh = _base(PackedVector3Array([Vector3(b.x - 0.010, 0.004, b.z - 0.010), Vector3(b.x, 0.009, b.z), Vector3(b.x, 0.020, b.z),
		Vector3(b.x - 0.004, 0.027, b.z - 0.004), Vector3(b.x - 0.014, b.y, b.z - 0.014)]))
	body.material_override = Floppy._mat(BLACK.lightened(0.06))
	body.material_override.roughness = 0.95
	root.add_child(body)
	var top := b.y
	# The smooth plate under the stick, a red arrow in the middle of each side.
	var plate := MeshInstance3D.new()
	plate.mesh = _base(PackedVector3Array([Vector3(PLATE + 0.002, top - 0.001, PLATE + 0.002), Vector3(PLATE + 0.002, top + 0.003, PLATE + 0.002),
		Vector3(PLATE - 0.002, top + 0.005, PLATE - 0.002)]), 0.004)
	plate.position.z = STICK_Z
	plate.material_override = _gloss(BLACK)
	root.add_child(plate)
	for i in 4:
		var arrow := PrismMesh.new()
		arrow.size = Vector3(0.013, 0.0075, 0.0008)
		var a := Floppy._add(root, arrow, Vector3.ZERO, RED)
		a.basis = Basis(Vector3.UP, i * PI / 2.0) * Basis(Vector3.RIGHT, -PI / 2.0)
		a.position = Vector3(0, top + 0.0052, STICK_Z) + Basis(Vector3.UP, i * PI / 2.0) * Vector3(0, 0, -PLATE / 2.0 + 0.0065)
	# Two big buttons in their black rims, slightly domed.
	for side in [["FireL", -0.0245], ["FireR", 0.0245]]:
		var rim := _turned(root, [[0.0175, 0.0], [0.0175, 0.004], [0.0165, 0.0055], [0.0150, 0.0055], [0.0148, 0.002]], BLACK.lightened(0.02))
		rim.position = Vector3(side[1], top - 0.001, BUTTON_Z)
		var cap := _turned(root, [[0.0143, -0.004], [0.0143, 0.0022], [0.0132, 0.0036], [0.0105, 0.0042], [0.0098, 0.0036], [0.0, 0.0038]], RED)
		cap.position = Vector3(side[1], BUTTON_UP, BUTTON_Z)
		cap.name = side[0]
	# The collar in two steps, the shaft that widens into the ball.
	_turned(root, [[0.0158, 0.0], [0.0158, 0.009], [0.0146, 0.011], [0.0130, 0.011], [0.0130, 0.017], [0.0118, 0.019], [0.0080, 0.019], [0.0075, 0.014]],
		BLACK).position = Vector3(0, top + 0.0045, STICK_Z)
	var stick := Node3D.new()
	stick.name = "Stick"
	stick.position = Vector3(0, top + 0.012, STICK_Z)
	root.add_child(stick)
	_turned(stick, [[0.0072, 0.0], [0.0068, 0.012], [0.0055, 0.026], [0.0052, 0.034], [0.0062, 0.041], [0.0085, 0.046]], RED)
	var ball := SphereMesh.new()
	ball.radius = 0.0175
	ball.height = 0.035
	Floppy._add(stick, ball, Vector3(0, 0.058, 0), RED).material_override = _gloss(RED)
	# The outline that says: the keys move it now.
	var held := Floppy._box(root, Vector3(b.x + 0.012, 0.0012, b.z + 0.012), Vector3(0, 0.0006, 0), Color("e0a040"))
	held.material_override.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	held.name = "Held"
	held.visible = false
	Floppy._pick(root, "joystick", Vector3(b.x, 0.095, b.z), Vector3(0, 0.0475, 0))
	var cable := Node3D.new()
	cable.name = "Cable"
	root.add_child(cable)
	lay_cable(root, null)
	return root


## A block with cut corners; each level is (width, height, depth) of its outline.
static func _base(levels: PackedVector3Array, cut := 0.012) -> ArrayMesh:
	var rings: Array[PackedVector3Array] = []
	for l in levels:
		var x := l.x / 2.0
		var z := l.z / 2.0
		rings.append(PackedVector3Array([Vector3(x - cut, l.y, -z), Vector3(x, l.y, -z + cut), Vector3(x, l.y, z - cut), Vector3(x - cut, l.y, z),
			Vector3(-x + cut, l.y, z), Vector3(-x, l.y, z - cut), Vector3(-x, l.y, -z + cut), Vector3(-x + cut, l.y, -z)]))
	var st := SurfaceTool.new()
	st.begin(Mesh.PRIMITIVE_TRIANGLES)
	st.set_smooth_group(-1)  # flat faces
	for i in rings.size() - 1:
		for k in 8:
			var k2 := (k + 1) % 8
			for v: Vector3 in [rings[i][k], rings[i + 1][k2], rings[i + 1][k], rings[i][k], rings[i][k2], rings[i + 1][k2]]:
				st.add_vertex(v)
	var last := rings[-1]
	for k in range(1, 7):
		for v: Vector3 in [last[0], last[k], last[k + 1]]:
			st.add_vertex(v)
	st.generate_normals()
	return st.commit()


## A turned part; `profile` = [radius, height] from the outside in, bottom up.
static func _turned(parent: Node3D, profile: Array, color: Color) -> MeshInstance3D:
	var points := PackedVector2Array()
	for i in range(profile.size() - 1, -1, -1):
		points.append(Vector2(profile[i][0], profile[i][1]))
	var mi := Floppy._add(parent, Solids.turned(points, 36), Vector3.ZERO, color)
	mi.material_override = _gloss(color)
	return mi


static func _gloss(color: Color) -> StandardMaterial3D:
	var m := Floppy._mat(color)
	m.roughness = 0.3
	return m


## Lean the stick and press the buttons.
static func show_state(root: Node3D, bits: int) -> void:
	var stick: Node3D = root.get_node("Stick")
	stick.rotation = Vector3(TILT * (int(bits & DOWN != 0) - int(bits & UP != 0)), 0,
		TILT * (int(bits & LEFT != 0) - int(bits & RIGHT != 0)))
	for n in ["FireL", "FireR"]:
		root.get_node(n).position.y = BUTTON_UP - (0.0025 if bits & FIRE else 0.0)


## Into a control port (`port` = the face of its plug: the socket looks along
## +X), or with the plug on the table behind the joystick (`port` = null).
static func lay_cable(root: Node3D, port: Variant) -> void:
	var cable: Node3D = root.get_node("Cable")
	for c in cable.get_children():
		cable.remove_child(c)
		c.queue_free()
	var from := Vector3(0, 0.012, -BASE.z / 2.0)
	var plug := Transform3D(Basis(Vector3.UP, 0.5), Vector3(-0.075, 0.0065, -0.06))
	if port != null:
		plug = root.transform.affine_inverse() * port
	var node := Node3D.new()
	node.transform = plug
	cable.add_child(node)
	Floppy._box(node, Vector3(0.006, 0.0105, 0.018), Vector3(0.003, 0, 0), Color(0.6, 0.6, 0.62))
	Floppy._box(node, Vector3(0.028, 0.013, 0.031), Vector3(0.019, 0, 0), BLACK.lightened(0.03))
	Floppy._pick(node, "joystick_cable", Vector3(0.036, 0.016, 0.034), Vector3(0.018, 0, 0))
	var end := plug * Vector3(0.033, 0, 0)
	var out := plug.basis.x.normalized()
	var wire := MeshInstance3D.new()
	wire.mesh = Probes.tube(from, from + Vector3(0, -0.005, -0.05), end + out * 0.05, end, 0.0022)
	wire.material_override = Floppy._mat(BLACK)
	cable.add_child(wire)


static func _round(parent: Node3D, r: float, h: float, at: Vector3, color: Color) -> MeshInstance3D:
	var m := CylinderMesh.new()
	m.top_radius = r
	m.bottom_radius = r
	m.height = h
	m.radial_segments = 32
	return Floppy._add(parent, m, at, color)
