extends RefCounted
## The Commodore 1530 datasette on the bench (issue #139), built from code
## after its outer dimensions (195 x 50 x 150 mm): case, the window with the
## cassette, six keys, counter and the cable. Preloaded, not class_name (see
## main.gd). Metres; the origin is on the table, the keys look to +Z.

const Floppy = preload("res://scripts/floppy.gd")
const Probes = preload("res://scripts/probes.gd")
const SIZE := Vector3(0.195, 0.05, 0.15)
const CASE := Color(0.46, 0.42, 0.34)
const KEY := Color(0.17, 0.13, 0.1)
const DARK := Color(0.045, 0.045, 0.05)
const TAPE := Color(0.13, 0.07, 0.045)
const KEYS := ["RECORD", "PLAY", "REWIND", "F.FWD", "STOP", "EJECT"]
const DOOR := Vector3(-0.024, 0.0, -0.022)  # the middle of the cassette
const HUB_R := 0.0105
const PACK_R := 0.0185  # a short tape, all of it on one spool
const KEY_DOWN := 0.004


static func build() -> Node3D:
	var root := Node3D.new()
	var s := SIZE
	Floppy._box(root, Vector3(s.x, 0.034, s.z - 0.012), Vector3(0, 0.02, -0.006), CASE.darkened(0.08))
	Floppy._box(root, Vector3(s.x - 0.006, 0.011, s.z - 0.034), Vector3(0, 0.0425, -0.014), CASE)
	for x in [-0.08, 0.08]:
		for z in [-0.06, 0.05]:
			Floppy._box(root, Vector3(0.014, 0.003, 0.014), Vector3(x, 0.0015, z), DARK)
	# The cassette in its well, seen through the window.
	var top := 0.048
	Floppy._box(root, Vector3(0.118, 0.001, 0.08), Vector3(DOOR.x, top + 0.0002, DOOR.z), DARK)
	Floppy._box(root, Vector3(0.1, 0.0008, 0.0625), Vector3(DOOR.x, top + 0.0011, DOOR.z), Color(0.72, 0.7, 0.64))
	Floppy._box(root, Vector3(0.086, 0.0008, 0.04), Vector3(DOOR.x, top + 0.0013, DOOR.z - 0.002), Color(0.3, 0.3, 0.3))
	for side in [["SpoolL", -0.02125], ["SpoolR", 0.02125]]:
		var spool := Node3D.new()
		spool.name = side[0]
		spool.position = Vector3(DOOR.x + side[1], top + 0.0019, DOOR.z - 0.002)
		root.add_child(spool)
		_disc(spool, 1.0, 0.0006, TAPE).name = "Pack"
		var hub := _disc(spool, HUB_R, 0.001, Color(0.85, 0.84, 0.8))
		hub.position.y = 0.0003
		_disc(spool, 0.0045, 0.0014, DARK).position.y = 0.0003
		for i in 6:
			var tooth := Floppy._box(spool, Vector3(0.0022, 0.0004, 0.0011), Vector3.ZERO, Color(0.85, 0.84, 0.8))
			tooth.position = Vector3(0.0036, 0.0011, 0).rotated(Vector3.UP, i * TAU / 6.0)
			tooth.rotation.y = i * TAU / 6.0
	var glass := Floppy._box(root, Vector3(0.118, 0.0012, 0.08), Vector3(DOOR.x, top + 0.0045, DOOR.z), Color(0.7, 0.75, 0.8, 0.14))
	glass.material_override.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	glass.material_override.roughness = 0.1
	# Right of the window: counter and the SAVE light.
	Floppy._box(root, Vector3(0.024, 0.002, 0.013), Vector3(0.068, top + 0.0005, -0.002), DARK)
	_text(root, "000", Vector3(0.068, top + 0.0017, -0.002), 0.0003, Color(0.9, 0.9, 0.88)).name = "Counter"
	Floppy._box(root, Vector3(0.004, 0.002, 0.004), Vector3(0.068, top + 0.0004, -0.022), Color(0.25, 0.03, 0.03))
	_text(root, "SAVE", Vector3(0.068, top + 0.0003, -0.03), 0.0001, KEY)
	_text(root, "COMMODORE", Vector3(0.068, top + 0.0003, -0.052), 0.00012, KEY)
	for i in KEYS.size():
		var x := -0.0775 + i * 0.031
		var key := Floppy._box(root, Vector3(0.029, 0.014, 0.024), Vector3(x, 0.04, s.z / 2.0 - 0.012), KEY)
		key.name = KEYS[i].replace(".", "")
		_text(root, KEYS[i], Vector3(x, top + 0.0003, 0.038), 0.00009, KEY)
	Floppy._pick(root, "datasette", s, Vector3(0, s.y / 2.0, 0))
	var cable := Node3D.new()
	cable.name = "Cable"
	root.add_child(cable)
	lay_cable(root, null)
	show_state(root, {"play": false, "turning": false, "position": 0.0, "seconds": 0.0}, 0.0)
	return root


## Keys, spools and counter; `delta` seconds of tape have passed.
static func show_state(root: Node3D, s: Dictionary, delta: float) -> void:
	root.get_node("PLAY").position.y = 0.04 - (KEY_DOWN if s.play else 0.0)
	for side in [["SpoolL", 1.0 - s.position], ["SpoolR", s.position]]:
		var spool: Node3D = root.get_node(side[0])
		var r := sqrt(lerpf(HUB_R * HUB_R, PACK_R * PACK_R, side[1]))
		spool.get_node("Pack").scale = Vector3(r, 1, r)
		if s.turning:
			spool.rotation.y += delta * 0.0476 / r  # 4.76 cm/s
	# Roughly one count per turn of the take-up spool.
	var counter: Label3D = root.get_node("Counter")
	counter.text = "%03d" % (int(s.position * s.seconds * 0.5) % 1000)


## Onto the cassette port (`port` = its edge: origin in the middle of the
## contacts, -Z out of the computer), or with the plug on the table behind
## the datasette (`port` = null).
static func lay_cable(root: Node3D, port: Variant) -> void:
	var cable: Node3D = root.get_node("Cable")
	for c in cable.get_children():
		cable.remove_child(c)
		c.queue_free()
	var from := Vector3(0.07, 0.02, -SIZE.z / 2.0)
	var plug := Transform3D(Basis(Vector3.UP, -1.3), Vector3(-0.02, 0.007, -0.115))  # behind it
	if port != null:
		plug = root.transform.affine_inverse() * port
	var node := Node3D.new()
	node.transform = plug
	cable.add_child(node)
	# The plug lies along its Z axis, the slot towards +Z.
	Floppy._box(node, Vector3(0.03, 0.012, 0.024), Vector3(0, 0, -0.012), DARK.lightened(0.03))
	Floppy._pick(node, "datasette_cable", Vector3(0.034, 0.02, 0.034), Vector3(0, 0, -0.014))
	var end := plug * Vector3(0, 0, -0.023)
	var back := plug.basis * Vector3(0, 0, -1)
	var reach := 0.07 if port != null else 0.04
	var wire := MeshInstance3D.new()
	wire.mesh = Probes.tube(from, from + Vector3(0, -0.01, -reach), end + back * reach + Vector3(0, -0.015 if port != null else 0.0, 0),
		end, 0.0024)
	wire.material_override = Floppy._mat(DARK)
	cable.add_child(wire)


static func _disc(parent: Node3D, r: float, h: float, color: Color) -> MeshInstance3D:
	var m := CylinderMesh.new()
	m.top_radius = r
	m.bottom_radius = r
	m.height = h
	m.radial_segments = 32
	return Floppy._add(parent, m, Vector3.ZERO, color)


static func _text(parent: Node3D, text: String, at: Vector3, pixel: float, color: Color) -> Label3D:
	var l := Label3D.new()
	l.text = text
	l.font_size = 40
	l.pixel_size = pixel
	l.outline_size = 0
	l.modulate = color
	l.position = at
	l.rotation.x = -PI / 2.0
	parent.add_child(l)
	return l
