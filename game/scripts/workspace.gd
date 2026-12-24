extends RefCounted
## Where the player put the things on the table (issue #113). Places are kept
## in the settings file, so they outlive the game. Preloaded, not class_name
## (see main.gd). All in metres, x and z of the table as a Vector2.

const TABLE := Rect2(-0.7, -0.45, 1.4, 0.9)
const SECTION := "workspace"
const FIXED := ["tv", "drive", "datasette", "PSU", "lamp"]  # these stay at home, like the computer

var places := {}  # item -> Vector2; an item that is not here lies at home
var had_fixed := false  # the file had places of FIXED things: from when they could move
var _file := ""


func load_from(file: String) -> void:
	_file = file
	places.clear()
	had_fixed = false
	var cfg := ConfigFile.new()
	if cfg.load(file) != OK or not cfg.has_section(SECTION):
		return
	for name in cfg.get_section_keys(SECTION):
		if name in FIXED:
			had_fixed = true
			continue
		var at: Variant = cfg.get_value(SECTION, name)
		if at is Vector2 and at.is_finite():
			places[name] = at.clamp(TABLE.position, TABLE.end)


func save() -> void:
	var cfg := ConfigFile.new()
	cfg.load(_file)  # keep what others wrote there
	if cfg.has_section(SECTION):
		cfg.erase_section(SECTION)
	for name in places:
		cfg.set_value(SECTION, name, places[name])
	cfg.save(_file)


func reset() -> void:
	places.clear()
	save()


## The part of the table under a thing: around all its colliders. The drive's
## cable does not count, it bends out of the way.
static func footprint(node: Node3D) -> Rect2:
	var points := PackedVector2Array()
	_corners(node, points)
	if points.is_empty():
		return Rect2(node.global_position.x, node.global_position.z, 0, 0)
	var r := Rect2(points[0], Vector2.ZERO)
	for p in points:
		r = r.expand(p)
	return r


static func _corners(node: Node, points: PackedVector2Array) -> void:
	if node.get_meta("instrument", "") == "drive_cable":
		return
	if node is CollisionShape3D and node.shape is BoxShape3D:
		var half: Vector3 = node.shape.size / 2.0
		for x in [-1, 1]:
			for y in [-1, 1]:
				for z in [-1, 1]:
					var p: Vector3 = node.global_transform * (half * Vector3(x, y, z))
					points.append(Vector2(p.x, p.z))
	for c in node.get_children():
		_corners(c, points)


## How much `r` covers each of the others.
static func overlaps(r: Rect2, taken: Array[Rect2]) -> Array[float]:
	var areas: Array[float] = []
	for t in taken:
		areas.append(r.intersection(t).get_area())
	return areas


## How far `r` may go of the way `by`: all of it, else along one axis, else
## nowhere. It stays inside `bounds` and off `taken`, except for what it
## covered of each of them from the start (`had`).
static func step(r: Rect2, by: Vector2, bounds: Rect2, taken: Array[Rect2], had: Array[float]) -> Vector2:
	by = (r.position + by).clamp(bounds.position, bounds.end - r.size) - r.position
	for way: Vector2 in [by, Vector2(by.x, 0), Vector2(0, by.y)]:
		var now := overlaps(Rect2(r.position + way, r.size), taken)
		if range(now.size()).all(func(i: int) -> bool: return now[i] <= had[i] + 1e-7):
			return way
	return Vector2.ZERO
