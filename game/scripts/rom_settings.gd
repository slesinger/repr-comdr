extends PanelContainer
## Settings (issue #104): the player picks their own ROM images, like in other
## C64 emulators. The game ships none of Commodore's. Only the paths are kept.
## Also the folder with cartridge images (#119).
## Preloaded, not class_name (see main.gd).

signal changed
signal workspace_reset
signal carts_changed(problem: String)  # folder or files; or why not

const Cartridges = preload("res://scripts/cartridges.gd")

const SLOTS := [
	["basic", "BASIC", "8 KB, or the 16 KB BASIC+KERNAL ROM of the C64C (251913)"],
	["kernal", "KERNAL", "8 KB, or the same 16 KB file"],
	["chargen", "Characters", "4 KB"],
	["disk", "Disk in the 1541-II", ".d64; without one, the disk with our test programs. Your file is never changed"],
	["tape", "Cassette in the datasette", ".tap; without one, the cassette with our test programs"],
]
const GOOD := Color("9fe870")
const BAD := Color("e05040")
const DIM := Color(0.6, 0.6, 0.6)
const MAX_FILE := 8 << 20  # an EasyFlash image has 1 MB, the .tap of a full tape a few
const CARTS := "carts"  # what is being picked: not a slot but the folder

var data := {}  # slot -> PackedByteArray, empty = not chosen
var paths := {}
var cart_dir := ""  # chosen folder, "" = the default one
var _file := ""
var _notes := {}
var _names := {}
var _result: Label
var _dialog: FileDialog
var _cart_name: Label
var _cart_note: Label
var _picking := ""


func _init() -> void:
	visible = false
	set_anchors_and_offsets_preset(PRESET_CENTER)
	grow_horizontal = GROW_DIRECTION_BOTH
	grow_vertical = GROW_DIRECTION_BOTH
	var sb := StyleBoxFlat.new()
	sb.bg_color = Color(0.08, 0.08, 0.1, 0.98)
	sb.set_corner_radius_all(6)
	sb.set_content_margin_all(16)
	add_theme_stylebox_override("panel", sb)
	var box := VBoxContainer.new()
	box.add_theme_constant_override("separation", 10)
	add_child(box)
	var head := HBoxContainer.new()
	box.add_child(head)
	var title := _text(head, "SETTINGS", Color("e0a040"))
	title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_button(head, "✕", func() -> void: visible = false)
	var intro := _text(box, "The C64's ROMs belong to their owners, so the game does not include them. "
		+ "Choose the images dumped from your own machine; without them the board runs our small KERNAL without BASIC.", DIM)
	intro.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	intro.custom_minimum_size.x = 640
	var grid := GridContainer.new()
	grid.columns = 4
	grid.add_theme_constant_override("h_separation", 12)
	grid.add_theme_constant_override("v_separation", 8)
	box.add_child(grid)
	for s in SLOTS:
		data[s[0]] = PackedByteArray()
		paths[s[0]] = ""
		_text(grid, s[1], Color.WHITE)
		var column := VBoxContainer.new()
		column.add_theme_constant_override("separation", 0)
		column.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		grid.add_child(column)
		_names[s[0]] = _text(column, "not chosen", DIM)
		_names[s[0]].clip_text = true
		_names[s[0]].mouse_filter = Control.MOUSE_FILTER_STOP  # for the tooltip
		_notes[s[0]] = _text(column, s[2], DIM, 12)
		_button(grid, "Choose…", _choose.bind(s[0]))
		_button(grid, "Clear", func() -> void: set_path(s[0], ""))
	_text(grid, "Cartridges", Color.WHITE)
	var carts := VBoxContainer.new()
	carts.add_theme_constant_override("separation", 0)
	grid.add_child(carts)
	_cart_name = _text(carts, "", Color.WHITE)
	_cart_name.clip_text = true
	_cart_name.mouse_filter = Control.MOUSE_FILTER_STOP
	_cart_note = _text(carts, "", DIM, 12)
	if OS.has_feature("web"):
		_button(grid, "Add…", choose_carts)
		_button(grid, "Clear", clear_web_carts)
	else:
		_button(grid, "Folder…", choose_carts)
		_button(grid, "Default", func() -> void: set_cart_dir(""))
	visibility_changed.connect(show_carts)
	_result = _text(box, "", DIM)
	_result.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	box.add_child(HSeparator.new())
	var table := HBoxContainer.new()
	box.add_child(table)
	var about := _text(table, "Drag the tools on the table where you want them; the game remembers.", DIM)
	about.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_button(table, "Reset workspace", func() -> void: workspace_reset.emit())


## Take the paths of the last run and read the files.
func load_from(file: String) -> void:
	_file = file
	var cfg := ConfigFile.new()
	if cfg.load(file) == OK:
		for s in SLOTS:
			_read(s[0], cfg.get_value("roms", s[0], ""))
		cart_dir = cfg.get_value("cartridges", "folder", "")
	show_carts()
	changed.emit()


## Choose a file for a slot ("" = none), remember it and tell the bench.
func set_path(slot: String, path: String) -> void:
	_read(slot, path)
	var cfg := ConfigFile.new()
	cfg.load(_file)  # keep what others wrote there
	for s in SLOTS:
		cfg.set_value("roms", s[0], paths[s[0]])
	cfg.save(_file)
	changed.emit()


## The folder the cartridge port offers.
func carts_folder() -> String:
	return cart_dir if cart_dir != "" else Cartridges.default_dir()


## Another folder with cartridges ("" = the default one), remembered.
func set_cart_dir(dir: String) -> void:
	cart_dir = dir
	var cfg := ConfigFile.new()
	cfg.load(_file)
	cfg.set_value("cartridges", "folder", dir)
	cfg.save(_file)
	show_carts()
	carts_changed.emit("")


func show_carts() -> void:
	var dir := carts_folder()
	var n := Cartridges.list(dir).size()
	var web := OS.has_feature("web")
	_cart_name.text = "in this browser" if web else dir
	_cart_name.tooltip_text = "" if web else dir
	_cart_note.text = ("%d .crt file(s); " % n if n > 0 else "no .crt files yet; ") \
		+ "plug one in with a right click on the cartridge port"


func clear_web_carts() -> void:
	for f in Cartridges.list(Cartridges.WEB_DIR):
		DirAccess.remove_absolute(Cartridges.WEB_DIR.path_join(f))
	show_carts()


## What the bench said to the images ("" = fine).
func show_result(problems: Array[String], basic: bool, powered: bool) -> void:
	var bad: Array[String] = []
	for problem in problems:
		if problem != "":
			bad.append(problem)
	for s in SLOTS:
		if paths[s[0]] != "" and data[s[0]].is_empty():
			bad.append("%s: cannot read %s" % [s[1], paths[s[0]].get_file()])
	if not bad.is_empty():
		_result.text = "\n".join(bad)
		_result.add_theme_color_override("font_color", BAD)
		return
	_result.add_theme_color_override("font_color", GOOD if basic else DIM)
	_result.text = "Your KERNAL and BASIC are in the board." if basic else "The board runs our own KERNAL, without BASIC."
	if powered:
		_result.text += " Changes take effect at the next power on."


func result_text() -> String:
	return _result.text


func _read(slot: String, path: String) -> void:
	paths[slot] = path
	data[slot] = PackedByteArray()
	if path != "":
		var f := FileAccess.open(path, FileAccess.READ)
		if f != null and f.get_length() <= MAX_FILE:
			data[slot] = f.get_buffer(f.get_length())
	_names[slot].text = path.get_file() if path != "" else "not chosen"
	_names[slot].tooltip_text = path
	_names[slot].add_theme_color_override("font_color", Color.WHITE if path != "" else DIM)


## In a browser the page has to ask for the file. It arrives as base64 and is
## kept in the browser's own storage (user://), nothing is uploaded.
const WEB_PICKER := """
(() => {
	const input = document.createElement('input');
	input.type = 'file';
	input.onchange = () => {
		const file = input.files[0];
		if (!file) return;
		const reader = new FileReader();
		reader.onload = () => window.reprComdrFile(file.name, file.size, reader.result.split(',')[1] || '');
		reader.readAsDataURL(file);
	};
	input.click();
})()
"""
var _web_callback: JavaScriptObject  # must outlive the picker


func _choose_in_browser() -> void:
	if _web_callback == null:
		_web_callback = JavaScriptBridge.create_callback(func(args: Array) -> void:
			web_file(args[0], int(args[1]), args[2]))
		JavaScriptBridge.get_interface("window").reprComdrFile = _web_callback
	JavaScriptBridge.eval(WEB_PICKER, true)


## A file from the browser for the slot being chosen.
func web_file(file_name: String, size: int, base64: String) -> void:
	if size > MAX_FILE:
		_refuse("%s is too big." % file_name)
		return
	var carts := _picking == CARTS
	if carts and file_name.get_extension().to_lower() != "crt":
		_refuse("%s is not a .crt file." % file_name)
		return
	var folder := Cartridges.WEB_DIR if carts else "user://roms/" + _picking
	DirAccess.make_dir_recursive_absolute(folder)
	if not carts:  # one file for a slot, but any number of cartridges
		for old in DirAccess.get_files_at(folder):
			DirAccess.remove_absolute(folder.path_join(old))
	var path := folder.path_join(file_name.get_file().validate_filename())
	var f := FileAccess.open(path, FileAccess.WRITE)
	if f != null:
		f.store_buffer(Marshalls.base64_to_raw(base64))
		f.close()
	if carts:
		show_carts()
		carts_changed.emit("")
	else:
		set_path(_picking, path)


func _refuse(problem: String) -> void:
	_result.text = problem
	_result.add_theme_color_override("font_color", BAD)
	if _picking == CARTS:
		carts_changed.emit(problem)


## Ask for the folder with cartridges, in a browser for a file to add.
func choose_carts() -> void:
	_choose(CARTS)


func _choose(slot: String) -> void:
	_picking = slot
	if OS.has_feature("web"):
		_choose_in_browser()
		return
	if _dialog == null:
		_dialog = FileDialog.new()
		_dialog.access = FileDialog.ACCESS_FILESYSTEM
		_dialog.use_native_dialog = true
		_dialog.file_selected.connect(func(path: String) -> void: set_path(_picking, path))
		_dialog.dir_selected.connect(set_cart_dir)
		add_child(_dialog)
	if slot == CARTS:
		_dialog.file_mode = FileDialog.FILE_MODE_OPEN_DIR
		_dialog.title = "Choose the folder with cartridges"
		if DirAccess.dir_exists_absolute(carts_folder()):
			_dialog.current_dir = carts_folder()
	else:
		_dialog.file_mode = FileDialog.FILE_MODE_OPEN_FILE
		_dialog.title = "Choose the image: " + slot
		for s in SLOTS:
			if paths[s[0]] != "":
				_dialog.current_dir = paths[s[0]].get_base_dir()
	_dialog.popup_centered(Vector2i(900, 600))


func _text(parent: Node, text: String, color: Color, size := 0) -> Label:
	var l := Label.new()
	l.text = text
	l.add_theme_color_override("font_color", color)
	if size > 0:
		l.add_theme_font_size_override("font_size", size)
	parent.add_child(l)
	return l


func _button(parent: Node, text: String, run: Callable) -> void:
	var b := Button.new()
	b.text = text
	b.pressed.connect(run)
	parent.add_child(b)
