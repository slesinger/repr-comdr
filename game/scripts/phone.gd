extends RefCounted
## The flip phone on the bench (issue #150), our own design: base with the
## keys, a lid with the display on a hinge. Preloaded, not class_name (see
## main.gd). Metres; the origin is on the table, the keys face the player.

const Floppy = preload("res://scripts/floppy.gd")
const SIZE := Vector3(0.05, 0.011, 0.094)  # each half
const BODY := Color(0.16, 0.18, 0.23)
const TRIM := Color(0.27, 0.29, 0.34)
const LCD := Color(0.42, 0.62, 0.85)
const OPEN := 2.75  # rad between the halves
const NAMES := ["Alex", "Dana", "Eva", "Ivana", "Jana", "Karel", "Lucie", "Marek", "Martin", "Nina", "Robin",
	"Sam", "Tomas", "Vera"]


static func build() -> Node3D:
	var root := Node3D.new()
	var s := SIZE
	Floppy._box(root, s, Vector3(0, s.y / 2.0, 0), BODY)
	Floppy._box(root, Vector3(s.x - 0.006, 0.0006, s.z - 0.012), Vector3(0, s.y + 0.0002, 0.001), BODY.lightened(0.12))
	for row in 5:
		for col in 3:
			var color := TRIM
			if row == 0 and col != 1:
				color = Color(0.1, 0.6, 0.2) if col == 0 else Color(0.75, 0.1, 0.08)
			var at := Vector3((col - 1) * 0.0142, s.y + 0.001, -0.029 + row * 0.0145)
			Floppy._box(root, Vector3(0.0115, 0.0014, 0.0085), at, color)
			if row > 0:
				_text(root, "123456789*0#"[(row - 1) * 3 + col], Transform3D(Basis(Vector3.RIGHT, -PI / 2.0),
					at + Vector3(0, 0.0009, 0)), Color.WHITE)
	var lid := Node3D.new()
	lid.name = "Lid"
	lid.position = Vector3(0, s.y + 0.001, -s.z / 2.0)
	root.add_child(lid)
	Floppy._box(lid, s, Vector3(0, s.y / 2.0 + 0.001, s.z / 2.0), BODY)
	Floppy._box(lid, Vector3(0.02, 0.0006, 0.012), Vector3(0, s.y + 0.0012, 0.064), LCD.darkened(0.7))
	var glass := Floppy._box(lid, Vector3(0.04, 0.0006, 0.054), Vector3(0, 0.0008, 0.048), LCD)
	glass.name = "Glass"
	glass.material_override.emission = LCD
	glass.material_override.emission_energy_multiplier = 0.12
	# Written on the inner side, its upper edge away from the hinge.
	var words := _text(lid, "", Transform3D(Basis(Vector3.RIGHT, Vector3.BACK, Vector3.DOWN), Vector3(0, 0.0004, 0.048)),
		Color(0.03, 0.05, 0.12))
	words.name = "Words"
	Floppy._pick(root, "phone", Vector3(s.x, s.y * 2.0 + 0.002, s.z), Vector3(0, s.y + 0.001, 0))
	show_state(root, 0.0, "")
	return root


## `open` from 0 (folded) to 1; `text` on the display.
static func show_state(root: Node3D, open: float, text: String) -> void:
	var lid: Node3D = root.get_node("Lid")
	lid.rotation.x = -OPEN * open
	lid.get_node("Words").text = text
	lid.get_node("Glass").material_override.emission_enabled = open > 0.0


static func _text(parent: Node3D, text: String, at: Transform3D, color: Color) -> Label3D:
	var l := Label3D.new()
	l.text = text
	l.font_size = 32
	l.pixel_size = 0.00018
	l.outline_size = 0
	l.modulate = color
	l.transform = at
	parent.add_child(l)
	return l
