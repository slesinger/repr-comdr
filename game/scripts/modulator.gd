extends RefCounted
## What is under the lid of the RF modulator (#133): the open can, its little
## board and the parts of the video amplifier on it. Drawn from code; where the
## parts sit is made up (see the board file). Frames like in connectors.gd.
## Preloaded, not class_name (see main.gd).

const Connectors = preload("res://scripts/connectors.gd")

const PCB := 0.8  # mm, top of the can's board above the main board
const WALL := 9.0  # mm, height of the can without its lid
const RF_DEPTH := 11.0  # mm at the rear taken by the shielded RF part
const BANDS := {0: Color(0.03, 0.03, 0.03), 1: Color(0.3, 0.14, 0.05), 2: Color(0.65, 0.05, 0.04),
	3: Color(0.8, 0.3, 0.04), 4: Color(0.8, 0.7, 0.08), 5: Color(0.08, 0.4, 0.12),
	6: Color(0.08, 0.15, 0.6), 7: Color(0.35, 0.12, 0.5), 8: Color(0.4, 0.4, 0.4), 9: Color(0.85, 0.85, 0.85)}


## The pads of a part in the can, like a footprint in pads.json.
static func footprint(c: Dictionary) -> Dictionary:
	var at: Vector2 = c.pos_mm
	var sz: Vector2 = c.size_mm
	var mid := at + sz / 2.0
	var pads := []
	var n: int = c.pins.size()
	for i in n:
		var p := mid + (Vector2((-2.7 if i == 0 else 2.7), 0) if n == 2 else Vector2((i - 1) * 2.0, 1.4))
		pads.append({"n": str(c.pins[i].number), "x": p.x, "y": p.y, "w": 1.5, "h": 1.5, "rot": 0.0,
			"shape": "circle", "drill": 0.0, "type": "smd", "side": "both", "net": ""})
	return {"ref": c.designator, "side": "top", "x": mid.x, "y": mid.y, "rot": 0.0,
		"body": [at.x, at.y, sz.x, sz.y], "pads": pads}


## The can without its lid; origin like the body of M1. `inner` = the parts in
## it, `center` = the middle of M1 on the board, mm.
static func tray(sz: Vector2, inner: Array, center: Vector2, mm: float) -> MeshInstance3D:
	var body := Connectors._block(Vector3(sz.x - 1.0, PCB, sz.y - 6.0), Vector3(0, PCB / 2.0, -2.5),
		Color(0.45, 0.33, 0.16), mm)
	var steel := Connectors.STEEL
	for s in [-1.0, 1.0]:
		Connectors._part(body, Connectors._box(Vector3(0.5, WALL, sz.y)),
			Vector3(s * (sz.x - 0.5) / 2.0, WALL / 2.0, 0), steel, mm, true)
		Connectors._part(body, Connectors._box(Vector3(sz.x, WALL, 0.5)),
			Vector3(0, WALL / 2.0, s * (sz.y - 0.5) / 2.0), steel, mm, true)
	# The RF part keeps its own shield.
	var z := -sz.y / 2.0 + RF_DEPTH / 2.0
	Connectors._part(body, Connectors._box(Vector3(sz.x - 2.0, 13.0, RF_DEPTH - 1.0)), Vector3(0, 6.5, z), steel, mm, true)
	Connectors._part(body, Connectors._disc(1.8, 0.2), Vector3(-16.0, 13.0, z), Connectors.HOLE, mm)
	for c in inner:
		for p in footprint(c).pads:
			Connectors._part(body, Connectors._disc(0.75, 0.3), Vector3(p.x - center.x, PCB, p.y - center.y),
				Color(0.75, 0.75, 0.72), mm, true)
	return body


## The small A/V board that goes in instead of the can (#134).
static func av_board(sz: Vector2, mm: float) -> MeshInstance3D:
	var body := Connectors._block(Vector3(sz.x - 6.0, 1.2, 14.0), Vector3(0, 3.0, sz.y / 2.0 - 8.0),
		Color(0.25, 0.05, 0.35), mm)
	var z := sz.y / 2.0 - 8.0
	for x in [-15.0, -11.0, 11.0]:
		Connectors._part(body, Connectors._box(Vector3(3.0, 1.2, 2.6)), Vector3(x, 4.2, z), Connectors.BLACK, mm)
	for i in 7:
		Connectors._part(body, Connectors._box(Vector3(1.6, 0.6, 0.8)), Vector3(-6.0 + 2.2 * i, 3.9, z - 3.0),
			Connectors.PIN, mm, true)
	# The trimmer for the sharpness.
	Connectors._part(body, Connectors._disc(2.2, 1.6), Vector3(17.0, 4.3, z), Color(0.1, 0.45, 0.2), mm)
	for x in [-19.0, -17.0, 17.0, 19.0]:
		Connectors._part(body, Connectors._box(Vector3(0.6, 3.0, 0.6)), Vector3(x, 1.5, z + 5.0), Connectors.PIN, mm, true)
	return body


## Where a click hits the open can: the RF shield at the rear.
static func tray_pick(sz: Vector2, mm: float) -> AABB:
	return AABB(Vector3(-sz.x / 2.0, 0, -sz.y / 2.0) * mm, Vector3(sz.x, 13.0, RF_DEPTH) * mm)


## The body of a part, {body, height, pick} like Connectors.build.
static func part(c: Dictionary, mm: float) -> Dictionary:
	var sz: Vector2 = c.size_mm
	var kind: String = str(c.designator).trim_prefix("M1-").left(1)
	var y := PCB + 1.3
	var h := y + 1.1
	var body: MeshInstance3D
	match kind:
		"Q":
			# TO-92, flat side to the front, its legs bent forward.
			h = PCB + 5.5
			body = Connectors._block(Vector3(4.6, 4.5, 2.4), Vector3(0, PCB + 3.2, -0.6), Connectors.BLACK, mm)
			for i in 3:
				Connectors._part(body, Connectors._box(Vector3(0.45, 1.4, 0.45)), Vector3((i - 1) * 2.0, PCB + 0.6, 1.0),
					Connectors.PIN, mm, true)
		"C":
			h = PCB + 5.0
			body = Connectors._block(Vector3(4.2, 4.0, 1.4), Vector3(0, PCB + 3.0, 0), Color(0.6, 0.33, 0.1), mm)
			_wires(body, 0.9, mm)
		_:
			var look: Color = {"R": Color(0.68, 0.54, 0.36), "L": Color(0.2, 0.42, 0.3)}.get(kind, Color(0.55, 0.16, 0.06))
			body = Connectors._block(Vector3(3.4, 1.5, 1.5), Vector3(0, y, 0), look, mm)
			_wires(body, y, mm)
			if kind == "R":
				var marks := _bands(c.part)
				for i in marks.size():
					_ring(body, -1.2 + 0.7 * i, y, marks[i], mm)
				_ring(body, 1.3, y, Color(0.7, 0.52, 0.12), mm)
			elif kind == "D":
				_ring(body, 1.2, y, Connectors.BLACK, mm)  # the cathode, pin 2
	return {"body": body, "height": h * mm,
		"pick": AABB(Vector3(-1.8, 0, -sz.y / 2.0) * mm, Vector3(3.6, h, sz.y * (0.55 if kind == "Q" else 1.0)) * mm)}


static func _wires(body: MeshInstance3D, y: float, mm: float) -> void:
	for s in [-1.0, 1.0]:
		Connectors._part(body, Connectors._box(Vector3(1.2, 0.4, 0.4)), Vector3(s * 2.2, y, 0), Connectors.PIN, mm, true)
		Connectors._part(body, Connectors._box(Vector3(0.4, maxf(y - PCB, 0.3), 0.4)),
			Vector3(s * 2.7, (y + PCB) / 2.0, 0), Connectors.PIN, mm, true)


static func _ring(body: MeshInstance3D, x: float, y: float, color: Color, mm: float) -> void:
	Connectors._part(body, Connectors._box(Vector3(0.35, 1.56, 1.56)), Vector3(x, y, 0), color, mm)


## Colour code of "Resistor 5.6 k, ...": two digits and the zeros.
static func _bands(text: String) -> Array[Color]:
	var out: Array[Color] = []
	var words := text.get_slice(",", 0).split(" ")
	if words.size() < 2 or not words[1].is_valid_float():
		return out
	var ohms := roundi(words[1].to_float() * (1000.0 if words.size() > 2 and words[2] == "k" else 1.0))
	var digits := str(ohms)
	for i in [int(digits[0]), int(digits[1]), digits.length() - 2]:
		out.append(BANDS[i])
	return out
