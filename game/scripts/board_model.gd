extends RefCounted
## The bare board drawn from the KiCad replica of the 250469 (bwack,
## CERN OHL v1.2): outline, pads with their holes on both sides, legs and
## solder joints of every part, and one pick box per pad so a click on a leg
## or a joint selects that pin. Data: res://board/250469/pads.json, written by
## tools/kicad_board.py. Without that file the game falls back to a plain box.
## Preloaded, not class_name (see main.gd).

const PATH := "res://board/250469/pads.json"
const COPPER_PATH := "res://board/250469/copper.json"
## Copper under the green solder mask: a lighter, yellower green.
const TRACE_COLOR := Color(0.12, 0.37, 0.15)
const TRACE_LIFT := 0.000025  # over the board face, under the pads' tin
const VIA := "a via of the ground plane"
const THICK := 0.0016  # board thickness, m
const COPPER := 0.00004  # pad height over the mask, m

var size_mm := Vector2.ZERO
var outline: Array = []  # loops of [x, y] mm; [0] = the board edge
var footprints := {}  # ref -> {ref, side, x, y, rot, body, pads: [...]}
var copper_path := ""
var ground_spots: Array = []  # bare GND metal between the parts: [x, y, reach (mm), what it is]


func _init(path := PATH, cu_path := COPPER_PATH) -> void:
	copper_path = cu_path
	if not FileAccess.file_exists(path):
		return
	var d = JSON.parse_string(FileAccess.get_file_as_string(path))
	if typeof(d) != TYPE_DICTIONARY:
		push_warning("board model: cannot read " + path)
		return
	size_mm = Vector2(d.size_mm[0], d.size_mm[1])
	outline = d.outline
	for f in d.footprints:
		if f.ref != "" and not f.ref.begins_with("REF"):
			footprints[f.ref] = f
		else:
			for p in f.pads:
				if p.net == "GND":
					ground_spots.append([p.x, p.y, p.w / 2.0 + 0.5, "a bare ground pad"])


func loaded() -> bool:
	return not footprints.is_empty()


## The pin number of the simulation for a pad: same number, else the same
## contact letter or name (transistor pads are named E/B/C), else -1 (pin not modelled).
static func pin_for(c: Dictionary, pad: String) -> int:
	for p in c.get("pins", []):
		if p.get("pad", "") == pad and pad != "":
			return p.number
	for p in c.get("pins", []):
		if str(p.number) == pad and p.get("pad", "") == "":
			return p.number
	for p in c.get("pins", []):
		if p.name == pad:
			return p.number
	return -1


## Pad centres of a part relative to `center` (both in board mm).
func pad_offsets(ref: String, center: Vector2) -> Array:
	return footprints.get(ref, {}).get("pads", []).map(
		func(p: Dictionary) -> Vector2: return Vector2(p.x, p.y) - center)


## The signal on a pad as the replica names its net: "/~{IRQ}" -> "/IRQ".
func pad_signal(ref: String, pad: String) -> String:
	for p in footprints.get(ref, {}).get("pads", []):
		if p.n == pad:
			if p.net == "":
				return "not connected"
			if p.net.begins_with("Net-("):
				return ""
			return p.net.trim_prefix("/").replace("{slash}", "/").replace("~{", "/").replace("}", "")
	return ""


## The board: the outline extruded to 1.6 mm, top face at y_top (m).
## origin = scene position of the board's (0, 0) mm corner.
func board_mesh(origin: Vector3, mm: float, y_top: float, color: Color) -> MeshInstance3D:
	var poly := PackedVector2Array()
	for p in outline[0]:
		poly.append(Vector2(p[0], p[1]) * mm)
	if Geometry2D.is_polygon_clockwise(poly):
		poly.reverse()
	var idx := Geometry2D.triangulate_polygon(poly)
	var st := SurfaceTool.new()
	st.begin(Mesh.PRIMITIVE_TRIANGLES)
	var yb := y_top - THICK
	# Top face looks up (+y): x right, z = board y towards the viewer.
	for i in range(0, idx.size(), 3):
		for k in [0, 1, 2]:
			var v := poly[idx[i + k]]
			st.set_normal(Vector3.UP)
			st.add_vertex(Vector3(v.x, y_top, v.y))
		for k in [0, 2, 1]:
			var v := poly[idx[i + k]]
			st.set_normal(Vector3.DOWN)
			st.add_vertex(Vector3(v.x, yb, v.y))
	for i in poly.size():
		var a := poly[i]
		var b := poly[(i + 1) % poly.size()]
		var n := Vector3(b.y - a.y, 0, -(b.x - a.x)).normalized()
		for v in [Vector3(a.x, y_top, a.y), Vector3(b.x, yb, b.y), Vector3(b.x, y_top, b.y),
				Vector3(a.x, y_top, a.y), Vector3(a.x, yb, a.y), Vector3(b.x, yb, b.y)]:
			st.set_normal(n)
			st.add_vertex(v)
	var mi := MeshInstance3D.new()
	mi.mesh = st.commit()
	mi.position = origin
	var m := StandardMaterial3D.new()
	m.albedo_color = color
	m.roughness = 0.55
	m.cull_mode = BaseMaterial3D.CULL_DISABLED
	mi.material_override = m
	return mi


## The outline as a flat face at height y (for overlays such as dirt), UV
## 0..1 over the board's rectangle.
func face_mesh(origin: Vector3, mm: float, y: float) -> ArrayMesh:
	var poly := PackedVector2Array()
	for p in outline[0]:
		poly.append(Vector2(p[0], p[1]))
	var idx := Geometry2D.triangulate_polygon(poly)
	var verts := PackedVector3Array()
	var uvs := PackedVector2Array()
	var normals := PackedVector3Array()
	for i in idx:
		var v := poly[i]
		verts.append(origin + Vector3(v.x * mm, y, v.y * mm))
		uvs.append(v / size_mm)
		normals.append(Vector3.UP)
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = verts
	arrays[Mesh.ARRAY_NORMAL] = normals
	arrays[Mesh.ARRAY_TEX_UV] = uvs
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return mesh


## All pads of the board on both faces plus their holes, as a few multimeshes
## under one node. Pads stay when a part is pulled: the holes show then.
func pads_node(origin: Vector3, mm: float, y_top: float) -> Node3D:
	var root := Node3D.new()
	root.name = "Pads"
	root.position = origin
	var round_t: Array[Transform3D] = []
	var rect_t: Array[Transform3D] = []
	var hole_t: Array[Transform3D] = []
	var gold_t: Array[Transform3D] = []  # contacts of the edge connectors
	var yb := y_top - THICK
	for f in footprints.values():
		for p in f.pads:
			var at := Vector3(p.x * mm, 0, p.y * mm)
			var basis := Basis(Vector3.UP, deg_to_rad(p.rot))
			var size := Vector3(p.w * mm, COPPER, p.h * mm)
			var faces: Array = [y_top + COPPER / 2.0, yb - COPPER / 2.0]
			if p.side == "top":
				faces = [y_top + COPPER / 2.0]
			elif p.side == "bottom":
				faces = [yb - COPPER / 2.0]
			for y in faces:
				var t := Transform3D(basis.scaled_local(size), at + Vector3(0, y, 0))
				if f.lib.contains("EDGE_CON"):
					gold_t.append(t)
				elif p.shape == "rect" or p.shape == "roundrect":
					rect_t.append(t)
				else:
					round_t.append(t)
			if p.drill > 0.0:
				var hd: float = p.drill * mm
				# A dark disc a hair above each face: the hole seen from outside.
				for y in [y_top + COPPER * 1.5, yb - COPPER * 1.5]:
					hole_t.append(Transform3D(Basis.from_scale(Vector3(hd, COPPER, hd)),
						at + Vector3(0, y, 0)))
	var tin := Color(0.74, 0.74, 0.72)
	root.add_child(_multi(_cyl(), round_t, tin, 0.35, 0.8))
	root.add_child(_multi(BoxMesh.new(), rect_t, tin, 0.35, 0.8))
	root.add_child(_multi(BoxMesh.new(), gold_t, Color(0.83, 0.66, 0.28), 0.3, 0.7))
	root.add_child(_multi(_cyl(), hole_t, Color(0.03, 0.03, 0.03), 0.9, 0.0))
	return root


## Copper of both layers: tracks and filled zones merged into one mesh per
## face, vias as multimeshes (tinned ring, hole). null without copper.json.
func copper_node(origin: Vector3, mm: float, y_top: float) -> Node3D:
	if not FileAccess.file_exists(copper_path):
		return null
	var cu = JSON.parse_string(FileAccess.get_file_as_string(copper_path))
	if typeof(cu) != TYPE_DICTIONARY:
		push_warning("board model: cannot read " + copper_path)
		return null
	var root := Node3D.new()
	root.name = "Copper"
	root.position = origin
	var m := StandardMaterial3D.new()
	m.albedo_color = TRACE_COLOR
	m.roughness = 0.45
	m.cull_mode = BaseMaterial3D.CULL_DISABLED
	for side in ["F.Cu", "B.Cu"]:
		var top: bool = side == "F.Cu"
		var y := y_top + TRACE_LIFT if top else y_top - THICK - TRACE_LIFT
		var mi := MeshInstance3D.new()
		mi.name = "Top" if top else "Bottom"
		mi.mesh = _copper_mesh(cu.layers[side], mm, y, top)
		mi.material_override = m
		root.add_child(mi)
	var ring: Array[Transform3D] = []
	var hole: Array[Transform3D] = []
	var known := ground_spots.any(func(g: Array) -> bool: return g[3] == VIA)
	for v in cu.vias:
		if not known and cu.nets[int(v[4])] == "GND":
			ground_spots.append([v[0], v[1], v[2] / 2.0 + 0.4, VIA])
		var at := Vector3(v[0] * mm, 0, v[1] * mm)
		for y in [y_top + COPPER / 2.0, y_top - THICK - COPPER / 2.0]:
			ring.append(Transform3D(Basis.from_scale(Vector3(v[2] * mm, COPPER, v[2] * mm)), at + Vector3(0, y, 0)))
		for y in [y_top + COPPER * 1.5, y_top - THICK - COPPER * 1.5]:
			hole.append(Transform3D(Basis.from_scale(Vector3(v[3] * mm, COPPER, v[3] * mm)), at + Vector3(0, y, 0)))
	root.add_child(_multi(_cyl(), ring, Color(0.74, 0.74, 0.72), 0.35, 0.8))
	root.add_child(_multi(_cyl(), hole, Color(0.03, 0.03, 0.03), 0.9, 0.0))
	return root


## One face of copper: every track a quad with round-ish ends (an octagon at
## each end, so bends close up), every zone fill triangulated.
static func _copper_mesh(layer: Dictionary, mm: float, y: float, top: bool) -> ArrayMesh:
	var verts := PackedVector3Array()
	var n := Vector3.UP if top else Vector3.DOWN
	var oct: Array[Vector2] = []
	for k in 8:
		oct.append(Vector2.from_angle(TAU * k / 8.0))
	for t in layer.tracks:
		var a := Vector2(t[0], t[1]) * mm
		var b := Vector2(t[2], t[3]) * mm
		var r: float = t[4] * mm / 2.0
		var d := b - a
		var side := (Vector2(-d.y, d.x).normalized() if d.length() > 1e-9 else Vector2.RIGHT) * r
		_tri(verts, a + side, b + side, b - side, y, top)
		_tri(verts, a + side, b - side, a - side, y, top)
		for c in [a, b]:
			for k in 8:
				_tri(verts, c, c + oct[k] * r, c + oct[(k + 1) % 8] * r, y, top)
	for z in layer.zones:
		var flat: Array = z[0]
		var poly := PackedVector2Array()
		for i in range(0, flat.size(), 2):
			poly.append(Vector2(flat[i], flat[i + 1]) * mm)
		var idx := Geometry2D.triangulate_polygon(poly)
		for i in range(0, idx.size(), 3):
			_tri(verts, poly[idx[i]], poly[idx[i + 1]], poly[idx[i + 2]], y, top)
	var normals := PackedVector3Array()
	normals.resize(verts.size())
	normals.fill(n)
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = verts
	arrays[Mesh.ARRAY_NORMAL] = normals
	var mesh := ArrayMesh.new()
	if not verts.is_empty():
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return mesh


## A triangle facing up (top) or down, whatever order the corners come in.
static func _tri(verts: PackedVector3Array, a: Vector2, b: Vector2, c: Vector2, y: float, top: bool) -> void:
	var cross := (b - a).cross(c - a)
	# Godot front faces are clockwise seen from the front; seen from above
	# (+y, z towards the viewer) that is a positive cross product in x/z.
	if (cross < 0.0) == top:
		var s := b
		b = c
		c = s
	verts.append(Vector3(a.x, y, a.y))
	verts.append(Vector3(b.x, y, b.y))
	verts.append(Vector3(c.x, y, c.y))


## Legs above the board and solder joints under it for one part, in the
## frame of its place node (centre of its body, on the top face of the board).
## DIP chips get bent legs from the plastic out to the row of holes.
func leads_node(ref: String, center: Vector3, origin: Vector3, mm: float, body_h: float) -> Node3D:
	var root := Node3D.new()
	root.name = "Leads"
	if not footprints.has(ref):
		return root
	var f: Dictionary = footprints[ref]
	var legs: Array[Transform3D] = []
	var joints: Array[Transform3D] = []
	var dip: bool = ref.begins_with("U") and f.pads.size() >= 4
	var bx: float = (f.body[0] + f.body[2] / 2.0) * mm
	var bz: float = (f.body[1] + f.body[3] / 2.0) * mm
	var half := Vector2(f.body[2], f.body[3]) * mm / 2.0
	var leg_y := minf(body_h * 0.45, 0.0018)
	for p in f.pads:
		if p.drill <= 0.0:
			continue
		var at := Vector3(origin.x + p.x * mm - center.x, 0, origin.z + p.y * mm - center.z)
		if dip:
			# Shoulder from the plastic edge to the hole, then down into it.
			var out := at - Vector3(origin.x + bx - center.x, 0, origin.z + bz - center.z)
			var along_x: bool = half.x < half.y
			var edge := half.x if along_x else half.y
			var dist := absf(out.x if along_x else out.z)
			var len := maxf(dist - edge, 0.0003) + 0.0004
			var mid := at - (Vector3(signf(out.x), 0, 0) if along_x else Vector3(0, 0, signf(out.z))) * (len / 2.0 - 0.0002)
			var s := Vector3(len, 0.00025, 0.0005) if along_x else Vector3(0.0005, 0.00025, len)
			legs.append(Transform3D(Basis.from_scale(s), mid + Vector3(0, leg_y, 0)))
			legs.append(Transform3D(Basis.from_scale(Vector3(0.0005, leg_y + 0.0006, 0.00025 if along_x else 0.0005)),
				at + Vector3(0, leg_y / 2.0 - 0.0003, 0)))
		else:
			# A short wire stub where the lead enters the board.
			legs.append(Transform3D(Basis.from_scale(Vector3(0.0006, 0.0015, 0.0006)),
				at + Vector3(0, 0.00075, 0)))
		# Under the board: a cone of solder with the clipped lead in it.
		var r: float = minf(p.w, p.h) * mm * 0.9
		joints.append(Transform3D(Basis.from_scale(Vector3(r, 0.0011, r)),
			at + Vector3(0, -THICK - 0.00055, 0)))
		legs.append(Transform3D(Basis.from_scale(Vector3(0.0005, 0.0014, 0.0005)),
			at + Vector3(0, -THICK - 0.0007, 0)))
	var cone := _cyl()
	cone.top_radius = 0.15
	cone.bottom_radius = 0.5
	root.add_child(_multi(BoxMesh.new(), legs, Color(0.78, 0.78, 0.76), 0.3, 0.9))
	var j := _multi(cone, joints, Color(0.8, 0.8, 0.78), 0.25, 0.9)
	_flip_cones(j)  # tip down, away from the board
	root.add_child(j)
	return root


## Cone instances point down: mirror each about y.
static func _flip_cones(mmi: MultiMeshInstance3D) -> void:
	var mm := mmi.multimesh
	for i in mm.instance_count:
		var t := mm.get_instance_transform(i)
		t.basis = t.basis * Basis(Vector3.RIGHT, PI)
		mm.set_instance_transform(i, t)


## One pick box per pad: through the board, up over the legs and down over
## the joint. Meta designator + pin (simulation pin, -1 if not modelled) + pad.
func pick_bodies(parent: Node3D, origin: Vector3, mm: float, y_top: float, components: Dictionary) -> void:
	for f in footprints.values():
		if not components.has(f.ref):
			continue
		var c: Dictionary = components[f.ref]
		for p in f.pads:
			var body := StaticBody3D.new()
			body.set_meta("designator", f.ref)
			body.set_meta("pin", pin_for(c, p.n))
			body.set_meta("pad", p.n)
			body.position = origin + Vector3(p.x * mm, y_top - THICK / 2.0 + 0.0005, p.y * mm)
			body.rotation.y = deg_to_rad(p.rot)
			var shape := CollisionShape3D.new()
			var bs := BoxShape3D.new()
			bs.size = Vector3(maxf(p.w, 1.2) * mm, THICK + 0.005, maxf(p.h, 1.2) * mm)
			if p.side != "both":
				# Edge contacts: another one lies on the other face.
				bs.size.y = THICK / 2.0 + 0.001
				body.position.y = y_top - THICK / 2.0 + (0.5 if p.side == "top" else -0.5) * bs.size.y
			shape.shape = bs
			body.add_child(shape)
			parent.add_child(body)


## Unit cylinder: 1 wide, 1 high, so instance scales are sizes in metres.
static func _cyl() -> CylinderMesh:
	var c := CylinderMesh.new()
	c.top_radius = 0.5
	c.bottom_radius = 0.5
	c.height = 1.0
	c.radial_segments = 16
	c.rings = 1
	return c


static func _multi(mesh: Mesh, ts: Array[Transform3D], color: Color, rough: float, metal: float) -> MultiMeshInstance3D:
	var mm := MultiMesh.new()
	mm.transform_format = MultiMesh.TRANSFORM_3D
	mm.mesh = mesh
	mm.instance_count = ts.size()
	for i in ts.size():
		mm.set_instance_transform(i, ts[i])
	var mmi := MultiMeshInstance3D.new()
	mmi.multimesh = mm
	var m := StandardMaterial3D.new()
	m.albedo_color = color
	m.roughness = rough
	m.metallic = metal
	mmi.material_override = m
	return mmi
