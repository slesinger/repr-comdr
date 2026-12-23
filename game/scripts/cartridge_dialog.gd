extends ColorRect
## The dialog that picks a cartridge like a file: the player's .crt files and
## folders, and our two test cartridges. A dialog of our own, not FileDialog,
## because it also works in a browser, says what each cartridge is and offers
## ours. It covers the window, so nothing behind it takes the mouse.
## Preloaded, not class_name (see main.gd).

signal file_chosen(path: String)
signal ours_chosen(kind: String)
signal folder_wanted  # another folder, or in a browser more files

const Cartridges = preload("res://scripts/cartridges.gd")

const OURS := [
	["diag", "Diag cart", "Our diagnostic cartridge"],
	["sid", "SID test cart", "Our SID test program"],
]
const GOLD := Color("e0a040")
const BAD := Color("e05040")
const DIM := Color(0.6, 0.6, 0.6)

var tree: Tree
var filter: LineEdit
var plug: Button
var _where: Label
var _note: Label
var _up: Button
var _root := ""
var _sub := ""  # folder inside _root being shown
var _why_not := ""
var _inserted := ""  # name of the cartridge in the port
var _last := ""  # path or kind chosen last time


func _init() -> void:
	visible = false
	color = Color(0, 0, 0, 0.45)
	set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	var center := CenterContainer.new()
	center.set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	add_child(center)
	var panel := PanelContainer.new()
	var sb := StyleBoxFlat.new()
	sb.bg_color = Color(0.08, 0.08, 0.1, 0.98)
	sb.set_corner_radius_all(6)
	sb.set_content_margin_all(16)
	panel.add_theme_stylebox_override("panel", sb)
	center.add_child(panel)
	var box := VBoxContainer.new()
	box.add_theme_constant_override("separation", 10)
	panel.add_child(box)

	var head := HBoxContainer.new()
	box.add_child(head)
	var title := _text(head, "PLUG IN A CARTRIDGE", GOLD)
	title.size_flags_horizontal = SIZE_EXPAND_FILL
	_button(head, "✕", hide)

	var bar := HBoxContainer.new()
	box.add_child(bar)
	_up = _button(bar, "Up", go_up)
	_where = _text(bar, "", DIM)
	_where.size_flags_horizontal = SIZE_EXPAND_FILL
	_where.clip_text = true
	_where.mouse_filter = MOUSE_FILTER_STOP  # for the tooltip
	var web := OS.has_feature("web")
	_button(bar, "Add file…" if web else "Other folder…", func() -> void: folder_wanted.emit())

	filter = LineEdit.new()
	filter.placeholder_text = "Search by name"
	filter.clear_button_enabled = true
	filter.text_changed.connect(func(_t: String) -> void: refresh())
	filter.text_submitted.connect(func(_t: String) -> void: confirm())
	box.add_child(filter)

	tree = Tree.new()
	tree.custom_minimum_size = Vector2(680, 340)
	tree.columns = 3
	tree.hide_root = true
	tree.select_mode = Tree.SELECT_ROW
	tree.column_titles_visible = true
	for c in 3:
		tree.set_column_title(c, ["Name", "Type", "Size"][c])
		tree.set_column_title_alignment(c, HORIZONTAL_ALIGNMENT_LEFT)
		tree.set_column_clip_content(c, true)
		tree.set_column_expand(c, c == 0)
	tree.set_column_custom_minimum_width(1, 210)
	tree.set_column_custom_minimum_width(2, 80)
	tree.item_selected.connect(_show_state)
	tree.item_activated.connect(confirm)
	box.add_child(tree)

	var foot := HBoxContainer.new()
	box.add_child(foot)
	_note = _text(foot, "", DIM)
	_note.size_flags_horizontal = SIZE_EXPAND_FILL
	_note.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_button(foot, "Cancel", hide)
	plug = _button(foot, "Plug in", confirm)


## Show the folder; `why_not` = why nothing can be plugged in now, "" = it can.
func open(folder: String, why_not: String, cost: int, inserted: String) -> void:
	_why_not = why_not
	_inserted = inserted
	plug.tooltip_text = "%d effort point(s)." % cost
	filter.text = ""
	visible = true
	set_folder(folder)
	tree.grab_focus()


## Another folder; the same one again keeps the place in it.
func set_folder(folder: String) -> void:
	if folder != _root:
		_root = folder
		_sub = ""
	refresh()


func go_up() -> void:
	var from := _sub
	_sub = _sub.get_base_dir()
	filter.text = ""
	_last = _root.path_join(from)
	refresh()


func refresh() -> void:
	if not DirAccess.dir_exists_absolute(_root.path_join(_sub)):
		_sub = ""
	var dir := _root.path_join(_sub)
	_up.disabled = _sub == ""
	_where.text = ("In this browser" if OS.has_feature("web") else dir)
	_where.tooltip_text = _where.text
	tree.clear()
	tree.create_item()
	if _sub == "":
		for o in OURS:
			_row(o[1], o[2], "", {"ours": o[0]}, "file")
	for d in Cartridges.folders(dir):
		_row(d, "Folder", "", {"dir": _sub.path_join(d), "path": dir.path_join(d)}, "folder")
	for f in Cartridges.list(dir):
		var about := Cartridges.about(dir.path_join(f))
		var row := _row(f, about.type, String.humanize_size(about.size), {"path": dir.path_join(f)}, "file")
		if row != null and not about.known:
			for c in 3:
				row.set_custom_color(c, DIM)
	if tree.get_selected() == null and tree.get_root().get_child_count() > 0:
		tree.get_root().get_child(0).select(0)
	if tree.get_selected() != null:
		tree.scroll_to_item(tree.get_selected())
	_show_state()


## Plug in what is selected, or go into the folder.
func confirm() -> void:
	var row := tree.get_selected()
	if row == null:
		return
	var what: Dictionary = row.get_metadata(0)
	if what.has("dir"):
		_sub = what.dir
		filter.text = ""
		refresh()
	elif _why_not == "":
		_last = what.get("ours", what.get("path", ""))
		if what.has("ours"):
			ours_chosen.emit(what.ours)
		else:
			file_chosen.emit(what.path)


## Why it did not work; the dialog stays, so that another one can be picked.
func show_problem(text: String) -> void:
	_note.text = text
	_note.add_theme_color_override("font_color", BAD)


func note() -> String:
	return _note.text


func names() -> Array:
	return tree.get_root().get_children().map(func(r: TreeItem) -> String: return r.get_text(0))


func select_name(text: String) -> void:
	for row in tree.get_root().get_children():
		if row.get_text(0) == text:
			row.select(0)


## A line of the list, null if the search hides it.
func _row(text: String, type: String, size_text: String, what: Dictionary, icon: String) -> TreeItem:
	if filter.text != "" and not text.containsn(filter.text.strip_edges()):
		return null
	var row := tree.create_item()
	row.set_text(0, text)
	row.set_tooltip_text(0, text)
	row.set_text(1, type)
	row.set_text(2, size_text)
	row.set_metadata(0, what)
	row.set_icon(0, get_theme_icon(icon, "FileDialog"))
	if icon == "folder":
		row.set_icon_modulate(0, GOLD)
	if _last != "" and _last == what.get("ours", what.get("path", "")):
		row.select(0)
	return row


func _show_state() -> void:
	var row := tree.get_selected()
	var folder: bool = row != null and row.get_metadata(0).has("dir")
	plug.text = "Open" if folder else "Plug in"
	plug.disabled = row == null or (_why_not != "" and not folder)
	_note.add_theme_color_override("font_color", GOLD if _why_not != "" else DIM)
	if _why_not != "":
		_note.text = _why_not
	elif row == null:
		_note.text = "Nothing here has that name." if filter.text != "" else "No .crt files in this folder."
	elif _inserted != "":
		_note.text = "In the port now: %s. It will be pulled out." % _inserted
	elif _sub == "" and filter.text == "" and tree.get_root().get_child_count() == OURS.size():
		_note.text = "No .crt files of yours here yet."
	else:
		_note.text = ""


func _text(parent: Node, text: String, font_color: Color) -> Label:
	var l := Label.new()
	l.text = text
	l.add_theme_color_override("font_color", font_color)
	parent.add_child(l)
	return l


func _button(parent: Node, text: String, run: Callable) -> Button:
	var b := Button.new()
	b.text = text
	b.pressed.connect(run)
	parent.add_child(b)
	return b
