extends RefCounted
## A joystick in the style of the Competition Pro (issue #152): black base,
## red ball on the stick, two round red buttons. Built from code after its
## look, the measures are estimates and there is no logo. Preloaded, not
## class_name (see main.gd). Metres; the origin is on the table.

const Floppy = preload("res://scripts/floppy.gd")
const Probes = preload("res://scripts/probes.gd")
const BLACK := Color(0.05, 0.05, 0.055)
const RED := Color(0.75, 0.03, 0.03)
const BASE := Vector3(0.092, 0.034, 0.1)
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
	Floppy._box(root, Vector3(b.x - 0.01, 0.012, b.z - 0.01), Vector3(0, 0.01, 0), BLACK)
	Floppy._box(root, Vector3(b.x, 0.016, b.z), Vector3(0, 0.023, 0), BLACK.lightened(0.03))
	Floppy._box(root, Vector3(b.x - 0.007, 0.004, b.z - 0.007), Vector3(0, b.y - 0.001, 0), BLACK.lightened(0.05))
	var top := b.y + 0.001
	for side in [["FireL", -0.029], ["FireR", 0.029]]:
		_round(root, 0.0135, 0.002, Vector3(side[1], top + 0.001, -0.031), BLACK)
		_round(root, 0.0115, 0.007, Vector3(side[1], top + 0.0035, -0.031), RED).name = side[0]
	var stick := Node3D.new()
	stick.name = "Stick"
	stick.position = Vector3(0, top, 0.008)
	root.add_child(stick)
	_round(stick, 0.015, 0.004, Vector3(0, 0.002, 0), BLACK.lightened(0.1))
	_round(stick, 0.0055, 0.05, Vector3(0, 0.026, 0), RED)
	var ball := SphereMesh.new()
	ball.radius = 0.0165
	ball.height = 0.033
	Floppy._add(stick, ball, Vector3(0, 0.06, 0), RED)
	Floppy._pick(root, "joystick", Vector3(b.x, 0.085, b.z), Vector3(0, 0.0425, 0))
	var cable := Node3D.new()
	cable.name = "Cable"
	root.add_child(cable)
	lay_cable(root, null)
	return root


## Lean the stick and press the buttons.
static func show_state(root: Node3D, bits: int) -> void:
	var stick: Node3D = root.get_node("Stick")
	stick.rotation = Vector3(TILT * (int(bits & DOWN != 0) - int(bits & UP != 0)), 0,
		TILT * (int(bits & LEFT != 0) - int(bits & RIGHT != 0)))
	for n in ["FireL", "FireR"]:
		root.get_node(n).position.y = BASE.y + (0.0025 if bits & FIRE else 0.0045)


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
