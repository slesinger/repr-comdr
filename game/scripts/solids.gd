extends RefCounted
## Collects many small shapes into one mesh, one surface per material, so that
## a shelf full of clutter costs a few draw calls instead of hundreds. Colours
## go into the vertices. Preloaded, not class_name (see main.gd). Metres.

const OAK_SIZE := Vector2(1.4, 0.9)  # what the oak texture covers
const STAVE := 0.15  # one board of it

const FACES := [
	[Vector3.RIGHT, Vector3.UP, Vector3.BACK], [Vector3.LEFT, Vector3.BACK, Vector3.UP],
	[Vector3.UP, Vector3.BACK, Vector3.RIGHT], [Vector3.DOWN, Vector3.RIGHT, Vector3.BACK],
	[Vector3.BACK, Vector3.RIGHT, Vector3.UP], [Vector3.FORWARD, Vector3.UP, Vector3.RIGHT],
]

static var _materials := {}

var at := Transform3D.IDENTITY  # where the next shapes go: the frame of a thing
var rng := RandomNumberGenerator.new()
var _surfaces := {}  # material -> {v, n, uv, c, i}


func _init(random_seed := 1) -> void:
	rng.seed = random_seed


static func material(kind: String) -> StandardMaterial3D:
	if _materials.has(kind):
		return _materials[kind]
	var m := StandardMaterial3D.new()
	m.vertex_color_use_as_albedo = true
	m.vertex_color_is_srgb = true
	m.roughness = 0.85
	match kind:
		"wood":
			m.albedo_texture = _picture("res://textures/room/oak.jpg")
			m.texture_filter = BaseMaterial3D.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS_ANISOTROPIC
			m.roughness = 0.6
		"plaster":
			m.albedo_texture = _picture("res://textures/room/plaster.png")
		"gloss":
			m.roughness = 0.35
		"metal":
			m.roughness = 0.35
			m.metallic = 0.35
		"glass":
			m.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
			m.roughness = 0.15
		"sheet":  # thin things seen from both sides
			m.cull_mode = BaseMaterial3D.CULL_DISABLED
		"light":
			m.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	_materials[kind] = m
	return m


## Straight from the file, not from Godot's import cache (the .import files say
## "keep"): a game started right after `git pull` has its textures too.
static func _picture(path: String) -> ImageTexture:
	var bytes := FileAccess.get_file_as_bytes(path)
	var image := Image.new()
	var problem := image.load_jpg_from_buffer(bytes) if path.ends_with(".jpg") else image.load_png_from_buffer(bytes)
	if problem != OK:
		push_error("cannot read %s: %s" % [path, error_string(problem)])
		return null
	image.generate_mipmaps()
	return ImageTexture.create_from_image(image)


## Any mesh of one surface.
func add(mesh: Mesh, xf: Transform3D, color: Color, kind := "matte") -> void:
	var a := mesh.surface_get_arrays(0)
	var uv: PackedVector2Array = a[Mesh.ARRAY_TEX_UV] if a[Mesh.ARRAY_TEX_UV] != null else PackedVector2Array()
	_append(xf, a[Mesh.ARRAY_VERTEX], a[Mesh.ARRAY_NORMAL], uv, a[Mesh.ARRAY_INDEX], color, kind)


func box(size: Vector3, pos: Vector3, color: Color, kind := "matte", turn := Basis.IDENTITY) -> void:
	_cuboid(size, Transform3D(turn, pos), color, kind, func(p: Vector3, f: Array) -> Vector2:
		return Vector2(p.dot(f[1]), p.dot(f[2])))


## A piece of wood, the grain along its longest side.
func wood(size: Vector3, pos: Vector3, tint := Color.WHITE, turn := Basis.IDENTITY) -> void:
	var axis := size.max_axis_index()
	var off := Vector2(rng.randf(), (rng.randi_range(0, 5) + 0.5) * STAVE / OAK_SIZE.y)
	_cuboid(size, Transform3D(turn, pos), tint, "wood", func(p: Vector3, f: Array) -> Vector2:
		var normal: int = f[0].abs().max_axis_index()
		var across := 3 - axis - normal
		if normal == axis:  # the sawn end
			return Vector2(p[(axis + 1) % 3] * 0.2, p[(axis + 2) % 3]) / OAK_SIZE + off
		return Vector2(p[axis], p[across]) / OAK_SIZE + off)


## The table top: the whole oak texture, once.
func oak_top(size: Vector3, pos: Vector3) -> void:
	_cuboid(size, Transform3D(Basis.IDENTITY, pos), Color.WHITE, "wood", func(p: Vector3, f: Array) -> Vector2:
		var down := p.z + (p.y if f[0].z != 0.0 else 0.0)
		return Vector2(p.x + (p.y if f[0].x != 0.0 else 0.0), down) / OAK_SIZE + Vector2(0.5, 0.5))


## A cylinder or cone standing on `pos`, along the Y of `turn`.
func rod(r0: float, r1: float, height: float, pos: Vector3, color: Color, kind := "matte", turn := Basis.IDENTITY,
		segments := 16, caps := true) -> void:
	var m := CylinderMesh.new()
	m.bottom_radius = r0
	m.top_radius = r1
	m.height = height
	m.radial_segments = segments
	m.rings = 1
	m.cap_top = caps
	m.cap_bottom = caps
	add(m, Transform3D(turn, pos + turn * Vector3(0, height / 2.0, 0)), color, kind)


## A straight round bar between two points.
func bar(from: Vector3, to: Vector3, r: float, color: Color, kind := "matte", segments := 10) -> void:
	rod(r, r, from.distance_to(to), from, color, kind, Basis(Quaternion(Vector3.UP, (to - from).normalized())), segments)


func ball(r: float, pos: Vector3, color: Color, kind := "matte", squash := Vector3.ONE) -> void:
	var m := SphereMesh.new()
	m.radius = r
	m.height = 2.0 * r
	m.radial_segments = 12
	m.rings = 6
	add(m, Transform3D(Basis.from_scale(squash), pos), color, kind)


## A ring lying flat.
func ring(r_in: float, r_out: float, pos: Vector3, color: Color, kind := "matte", turn := Basis.IDENTITY) -> void:
	var m := TorusMesh.new()
	m.inner_radius = r_in
	m.outer_radius = r_out
	m.rings = 24
	m.ring_segments = 8
	add(m, Transform3D(turn, pos), color, kind)


## A turned shape around Y: `profile` holds (radius, height) from the top down.
## With `inside` it is seen from within.
static func turned(profile: PackedVector2Array, segments := 40, inside := false) -> ArrayMesh:
	var v := PackedVector3Array()
	var n := PackedVector3Array()
	var idx := PackedInt32Array()
	var row := segments + 1
	for i in profile.size():
		var way := profile[mini(i + 1, profile.size() - 1)] - profile[maxi(i - 1, 0)]
		var out := Vector2(-way.y, way.x).normalized() * (-1.0 if inside else 1.0)
		for k in row:
			var a := TAU * k / segments
			v.append(Vector3(cos(a) * profile[i].x, profile[i].y, sin(a) * profile[i].x))
			n.append(Vector3(cos(a) * out.x, out.y, sin(a) * out.x))
	for i in profile.size() - 1:
		for k in segments:
			var q := [i * row + k, i * row + k + 1, (i + 1) * row + k, (i + 1) * row + k + 1]
			for c: int in ([0, 1, 2, 1, 3, 2] if inside else [0, 2, 1, 1, 2, 3]):
				idx.append(q[c])
	var a := []
	a.resize(Mesh.ARRAY_MAX)
	a[Mesh.ARRAY_VERTEX] = v
	a[Mesh.ARRAY_NORMAL] = n
	a[Mesh.ARRAY_INDEX] = idx
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, a)
	return mesh


## A flat body with rounded corners and edges, standing on y = 0. Radii of the
## corners at -Z (`r_back`) and +Z (`r_front`), of the edges below and above.
static func slab(size: Vector3, r_back: float, r_front: float, below: float, above: float) -> ArrayMesh:
	const STEPS := 6
	var rows := []  # inset, height, slope of the normal
	for i in STEPS + 1:
		var a := PI / 2.0 * (1.0 - float(i) / STEPS)
		rows.append([below * (1.0 - cos(a)), below * (1.0 - sin(a)), -a])
	for i in STEPS + 1:
		var a := PI / 2.0 * i / STEPS
		rows.append([above * (1.0 - cos(a)), size.y - above * (1.0 - sin(a)), a])
	var v := PackedVector3Array()
	var n := PackedVector3Array()
	var idx := PackedInt32Array()
	for row: Array in rows:
		for corner in 4:  # +X +Z, -X +Z, -X -Z, +X -Z
			var r := r_front if corner < 2 else r_back
			var middle := Vector3((size.x / 2.0 - r) * (1.0 if corner in [0, 3] else -1.0), row[1],
				(size.z / 2.0 - r) * (1.0 if corner < 2 else -1.0))
			for i in STEPS + 1:
				var a := PI / 2.0 * (corner + float(i) / STEPS)
				var out := Vector3(cos(a), 0, sin(a))
				v.append(middle + out * (r - row[0]))
				n.append(out * cos(row[2]) + Vector3.UP * sin(row[2]))
	var around := 4 * (STEPS + 1)
	for row in rows.size() - 1:
		for i in around:
			var next := (i + 1) % around
			var q := [row * around + i, row * around + next, (row + 1) * around + i, (row + 1) * around + next]
			for c: int in [0, 1, 2, 1, 3, 2]:
				idx.append(q[c])
	var top := (rows.size() - 1) * around
	for i in range(1, around - 1):
		idx.append_array([0, i + 1, i, top, top + i, top + i + 1])
	var a := []
	a.resize(Mesh.ARRAY_MAX)
	a[Mesh.ARRAY_VERTEX] = v
	a[Mesh.ARRAY_NORMAL] = n
	a[Mesh.ARRAY_INDEX] = idx
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, a)
	return mesh


## Everything collected so far as one node.
func commit(name: String) -> MeshInstance3D:
	var mesh := ArrayMesh.new()
	for kind: String in _surfaces:
		var s: Dictionary = _surfaces[kind]
		var a := []
		a.resize(Mesh.ARRAY_MAX)
		a[Mesh.ARRAY_VERTEX] = s.v
		a[Mesh.ARRAY_NORMAL] = s.n
		a[Mesh.ARRAY_TEX_UV] = s.uv
		a[Mesh.ARRAY_COLOR] = s.c
		a[Mesh.ARRAY_INDEX] = s.i
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, a)
		mesh.surface_set_material(mesh.get_surface_count() - 1, material(kind))
	var mi := MeshInstance3D.new()
	mi.name = name
	mi.mesh = mesh
	return mi


func _cuboid(size: Vector3, xf: Transform3D, color: Color, kind: String, uv_of: Callable) -> void:
	var v := PackedVector3Array()
	var n := PackedVector3Array()
	var uv := PackedVector2Array()
	var idx := PackedInt32Array()
	for f: Array in FACES:
		var first := v.size()
		for corner: Vector2 in [Vector2(-1, -1), Vector2(1, -1), Vector2(1, 1), Vector2(-1, 1)]:
			var p: Vector3 = (f[0] + f[1] * corner.x + f[2] * corner.y) * size / 2.0
			v.append(p)
			n.append(f[0])
			uv.append(uv_of.call(p, f))
		for i: int in [0, 2, 1, 0, 3, 2]:
			idx.append(first + i)
	_append(xf, v, n, uv, idx, color, kind)


func _append(xf: Transform3D, v: PackedVector3Array, n: PackedVector3Array, uv: PackedVector2Array,
		idx: PackedInt32Array, color: Color, kind: String) -> void:
	if not _surfaces.has(kind):
		_surfaces[kind] = {"v": PackedVector3Array(), "n": PackedVector3Array(), "uv": PackedVector2Array(),
			"c": PackedColorArray(), "i": PackedInt32Array()}
	var s: Dictionary = _surfaces[kind]
	var first: int = s.v.size()
	var full := at * xf
	s.v.append_array(full * v)
	var turned := Transform3D(full.basis.inverse().transposed(), Vector3.ZERO) * n
	for i in turned.size():
		turned[i] = turned[i].normalized()
	s.n.append_array(turned)
	if uv.size() != v.size():
		uv = PackedVector2Array()
		uv.resize(v.size())
	s.uv.append_array(uv)
	var c := PackedColorArray()
	c.resize(v.size())
	c.fill(color)
	s.c.append_array(c)
	var moved := PackedInt32Array()
	moved.resize(idx.size())
	for i in idx.size():
		moved[i] = idx[i] + first
	s.i.append_array(moved)
