extends RefCounted
## The folder with the player's cartridge images (#119): "cartridges" beside
## the game, or one chosen in Settings.
## Preloaded, not class_name (see main.gd).

const WEB_DIR := "user://cartridges"  # a page sees no folders, only files given to it


static func default_dir() -> String:
	if OS.has_feature("web"):
		return WEB_DIR
	if OS.has_feature("editor"):  # run from the sources
		return ProjectSettings.globalize_path("res://cartridges")
	return beside(OS.get_executable_path())


## The folder next to the program; on a Mac next to the .app, not inside it.
static func beside(program: String) -> String:
	var dir := program.get_base_dir()
	if dir.ends_with(".app/Contents/MacOS"):
		dir = dir.get_base_dir().get_base_dir().get_base_dir()
	return dir.path_join("cartridges")


## Names of the .crt files in a folder, sorted; empty if there is no folder.
static func list(dir: String) -> Array[String]:
	var found: Array[String] = []
	if DirAccess.dir_exists_absolute(dir):
		for f in DirAccess.get_files_at(dir):
			if f.get_extension().to_lower() == "crt":
				found.append(f)
	found.sort_custom(func(a: String, b: String) -> bool: return a.naturalnocasecmp_to(b) < 0)
	return found


## Names of the folders in a folder, sorted, without the hidden ones.
static func folders(dir: String) -> Array[String]:
	var found: Array[String] = []
	if DirAccess.dir_exists_absolute(dir):
		for d in DirAccess.get_directories_at(dir):
			if not d.begins_with("."):
				found.append(d)
	found.sort_custom(func(a: String, b: String) -> bool: return a.naturalnocasecmp_to(b) < 0)
	return found


## CRT hardware types as the list names them. What can be plugged in is up to
## Mapper::from_crt in cartridge.rs; this only tells the player beforehand.
const TYPES := {0: "Plain ROM", 5: "Ocean", 7: "Fun Play", 8: "Super Games", 15: "C64 Game System",
	17: "Dinamic", 19: "Magic Desk", 32: "EasyFlash"}
const FREEZERS := [1, 3, 9, 20, 36]


## {type, size, known} of a .crt file, from its header alone.
static func about(path: String) -> Dictionary:
	var f := FileAccess.open(path, FileAccess.READ)
	if f == null:
		return {"type": "Cannot be read", "size": 0, "known": false}
	var head := f.get_buffer(0x18)
	var info := {"type": "Not a cartridge image", "size": f.get_length(), "known": false}
	if head.size() == 0x18 and head.slice(0, 16).get_string_from_ascii() == "C64 CARTRIDGE   ":
		var type := head[0x16] << 8 | head[0x17]
		info.known = TYPES.has(type)
		info.type = TYPES.get(type, "Freezer, not supported" if type in FREEZERS else "CRT type %d, not supported" % type)
	return info
