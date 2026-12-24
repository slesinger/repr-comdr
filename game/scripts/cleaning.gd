extends RefCounted
## Cleaning the board (#97): compressed air, isopropyl alcohol, a toothbrush
## and cotton swabs wipe the dirt drawn by board_wear.gd. Each face of the
## board has a mask of what is left on it (1 mm per texel) and a map of how
## long the alcohol there stays wet. The brush and the swabs only work where
## it is wet. Preloaded, not class_name (see main.gd).

const WET_S := 30.0  # the alcohol is gone after this
const WET_CELL := 2.0  # mm per texel of the wet map
const WET_TICK := 0.25  # s between updates of the wet map

## radius mm; per pass how much of [dust, grime, stain] goes, and what is left
## at best. Air only moves dust, the brush smears a thin film, the swabs are
## small but take everything.
const TOOLS := {
	"air": {"name": "Compressed air", "radius": 16.0, "needs_wet": false,
		"takes": [0.6, 0.0, 0.0], "leaves": [0.08, 1.0, 1.0]},
	"alcohol": {"name": "Isopropyl alcohol", "radius": 13.0, "needs_wet": false,
		"takes": [0.0, 0.0, 0.0], "leaves": [1.0, 1.0, 1.0]},
	"brush": {"name": "Toothbrush", "radius": 7.0, "needs_wet": true,
		"takes": [0.6, 0.35, 0.3], "leaves": [0.0, 0.2, 0.25]},
	"swab": {"name": "Cotton swabs", "radius": 3.0, "needs_wet": true,
		"takes": [0.7, 0.6, 0.6], "leaves": [0.0, 0.0, 0.0]},
	# For connectors and sockets (#146); it works on the part under it.
	"contact": {"name": "Contact cleaner", "radius": 6.0, "needs_wet": false,
		"takes": [0.4, 0.2, 0.0], "leaves": [0.3, 0.5, 1.0]},
}

var size_mm: Vector2
var masks: Array[Image] = []  # [top, bottom]: r dust, g grime, b stain left
var mask_tex: Array[ImageTexture] = []
var wet: Array[Image] = []  # seconds until dry
var wet_tex: Array[ImageTexture] = []
var wet_left := 0.0  # s until the last wet spot is dry
var _tick := 0.0
var _dirty := [false, false]


func _init(board_mm: Vector2) -> void:
	size_mm = board_mm
	for side in 2:
		var m := Image.create(ceili(board_mm.x), ceili(board_mm.y), false, Image.FORMAT_RGB8)
		m.fill(Color.WHITE)
		masks.append(m)
		mask_tex.append(ImageTexture.create_from_image(m))
		var w := Image.create(ceili(board_mm.x / WET_CELL), ceili(board_mm.y / WET_CELL), false, Image.FORMAT_RF)
		wet.append(w)
		wet_tex.append(ImageTexture.create_from_image(w))


## Work with a tool from a to b (board mm) on one face (0 top, 1 bottom).
## Returns false when it needs alcohol and the end of the stroke is dry.
func stroke(tool: String, side: int, a: Vector2, b: Vector2) -> bool:
	var t: Dictionary = TOOLS[tool]
	var steps := maxi(1, ceili(a.distance_to(b) / (t.radius * 0.5)))
	for i in range(1, steps + 1):
		var at := a.lerp(b, float(i) / steps)
		if tool == "alcohol":
			_spray(side, at, t.radius)
		else:
			_wipe(t, side, at)
	return not t.needs_wet or is_wet(side, b)


func is_wet(side: int, at: Vector2) -> bool:
	var p := Vector2i((at / WET_CELL).floor())
	return Rect2i(Vector2i.ZERO, wet[side].get_size()).has_point(p) and wet[side].get_pixelv(p).r > 0.0


## What is left at a place: Color(dust, grime, stain), 1 = as it came in.
func left_at(side: int, at: Vector2) -> Color:
	return masks[side].get_pixelv(Vector2i(at.floor()).clamp(Vector2i.ZERO, masks[side].get_size() - Vector2i.ONE))


## A part has just stained the board (top face, both for soot): undo the
## cleaning of old stains there.
func new_stain(at: Vector2, radius: float) -> void:
	for side in 2:
		for p in _texels(masks[side], at, radius):
			var c := masks[side].get_pixelv(p)
			c.b = 1.0
			masks[side].set_pixelv(p, c)
		_dirty[side] = true


## Take back the masks of a saved job, as PNG; one that does not fit is left out.
func restore(pngs: Array[PackedByteArray]) -> void:
	for side in 2:
		var img := Image.new()
		if pngs[side].is_empty() or img.load_png_from_buffer(pngs[side]) != OK \
				or img.get_size() != masks[side].get_size():
			continue
		img.convert(Image.FORMAT_RGB8)
		masks[side] = img
		_dirty[side] = true


## Time passes on the bench: the alcohol dries.
func dry(seconds: float) -> void:
	if wet_left <= 0.0:
		return
	_tick += seconds
	if _tick < WET_TICK:
		return
	wet_left = maxf(0.0, wet_left - _tick)
	for side in 2:
		var img := wet[side]
		for y in img.get_height():
			for x in img.get_width():
				var s := img.get_pixel(x, y).r
				if s > 0.0:
					img.set_pixel(x, y, Color(maxf(0.0, s - _tick), 0, 0))
		wet_tex[side].update(img)
	_tick = 0.0


## Send the changed masks to the GPU; once per frame is enough.
func upload() -> void:
	for side in 2:
		if _dirty[side]:
			_dirty[side] = false
			mask_tex[side].update(masks[side])
			wet_tex[side].update(wet[side])


func _wipe(t: Dictionary, side: int, at: Vector2) -> void:
	var img := masks[side]
	for p in _texels(img, at, t.radius):
		if t.needs_wet and not is_wet(side, Vector2(p) + Vector2(0.5, 0.5)):
			continue
		var c := img.get_pixelv(p)
		# Softer towards the rim, so that strokes blend.
		var k := 1.0 - smoothstep(0.6, 1.0, (Vector2(p) + Vector2(0.5, 0.5)).distance_to(at) / t.radius)
		for ch in 3:
			c[ch] = minf(c[ch], maxf(t.leaves[ch], c[ch] * (1.0 - t.takes[ch] * k)))
		img.set_pixelv(p, c)
	_dirty[side] = true


func _spray(side: int, at: Vector2, radius: float) -> void:
	for p in _texels(wet[side], at / WET_CELL, radius / WET_CELL):
		wet[side].set_pixelv(p, Color(WET_S + _tick, 0, 0))
	wet_left = WET_S + _tick
	_dirty[side] = true


static func _texels(img: Image, at: Vector2, radius: float) -> Array[Vector2i]:
	var out: Array[Vector2i] = []
	var lo := Vector2i((at - Vector2(radius, radius)).floor()).max(Vector2i.ZERO)
	var hi := Vector2i((at + Vector2(radius, radius)).floor()).min(img.get_size() - Vector2i.ONE)
	for y in range(lo.y, hi.y + 1):
		for x in range(lo.x, hi.x + 1):
			if (Vector2(x, y) + Vector2(0.5, 0.5)).distance_to(at) <= radius:
				out.append(Vector2i(x, y))
	return out


# ------------------------------------------------------- the tools in 3D ----

## The tool as it hangs over the board, its working end at the origin.
static func model(tool: String) -> Node3D:
	var root := Node3D.new()
	var held := Node3D.new()  # tilted like in a right hand
	held.rotation = Vector3(0.45, 0, -0.55)
	root.add_child(held)
	match tool:
		"air":
			held.position.y = 0.02
			_rod(held, 0.0008, 0.0008, 0.0, 0.05, Color(0.6, 0.06, 0.04))  # straw
			_rod(held, 0.006, 0.006, 0.05, 0.062, Color(0.5, 0.5, 0.5))
			_rod(held, 0.021, 0.021, 0.064, 0.18, Color(0.05, 0.16, 0.42))
		"contact":
			held.position.y = 0.02
			_rod(held, 0.0008, 0.0008, 0.0, 0.05, Color(0.6, 0.06, 0.04))  # straw
			_rod(held, 0.005, 0.005, 0.05, 0.062, Color(0.75, 0.75, 0.72))
			_rod(held, 0.016, 0.016, 0.064, 0.15, Color(0.75, 0.6, 0.05))
		"alcohol":
			held.position.y = 0.035
			_rod(held, 0.003, 0.006, 0.0, 0.012, Color(0.5, 0.5, 0.5))
			_rod(held, 0.009, 0.015, 0.012, 0.03, Color(0.55, 0.06, 0.04))
			_rod(held, 0.02, 0.02, 0.03, 0.13, Color(0.38, 0.45, 0.5))
		"brush":
			var head := MeshInstance3D.new()
			var bristles := BoxMesh.new()
			bristles.size = Vector3(0.010, 0.010, 0.024)
			head.mesh = bristles
			head.position = Vector3(0, 0.005, 0)
			head.material_override = _mat(Color(0.5, 0.52, 0.55))
			held.rotation = Vector3(0.12, 0, 0)
			held.add_child(head)
			var handle := MeshInstance3D.new()
			var bar := BoxMesh.new()
			bar.size = Vector3(0.011, 0.005, 0.17)
			handle.mesh = bar
			handle.position = Vector3(0, 0.0125, 0.07)
			handle.material_override = _mat(Color(0.02, 0.28, 0.26))
			held.add_child(handle)
		"swab":
			_rod(held, 0.0015, 0.0024, 0.0, 0.005, Color(0.58, 0.58, 0.56))
			_rod(held, 0.0024, 0.0011, 0.005, 0.013, Color(0.58, 0.58, 0.56))
			_rod(held, 0.0011, 0.0011, 0.013, 0.07, Color(0.12, 0.3, 0.5))
	if tool in ["air", "alcohol", "contact"]:
		root.add_child(_mist(held, tool))
	return root


## What comes out of the can while the button is down.
static func _mist(held: Node3D, tool: String) -> CPUParticles3D:
	var p := CPUParticles3D.new()
	p.name = "Mist"
	p.emitting = false
	p.position = held.position
	p.direction = Vector3.DOWN
	p.gravity = Vector3.ZERO
	p.amount = 60
	p.lifetime = 0.18 if tool == "alcohol" else 0.1
	p.spread = 20.0
	p.initial_velocity_min = 0.2
	p.initial_velocity_max = 0.3
	var q := QuadMesh.new()
	q.size = Vector2(0.0016, 0.0016)
	var m := StandardMaterial3D.new()
	m.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	m.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	m.billboard_mode = BaseMaterial3D.BILLBOARD_ENABLED
	m.albedo_color = Color(0.9, 0.96, 1.0, 0.35)
	q.material = m
	p.mesh = q
	return p


static func _rod(parent: Node3D, r0: float, r1: float, y0: float, y1: float, color: Color) -> void:
	var mi := MeshInstance3D.new()
	var m := CylinderMesh.new()
	m.bottom_radius = r0
	m.top_radius = r1
	m.height = y1 - y0
	m.radial_segments = 24
	mi.mesh = m
	mi.position.y = (y0 + y1) / 2.0
	mi.material_override = _mat(color)
	parent.add_child(mi)


static func _mat(color: Color) -> StandardMaterial3D:
	var m := StandardMaterial3D.new()
	m.albedo_color = color
	m.roughness = 0.5
	return m
