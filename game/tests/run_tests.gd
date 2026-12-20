extends SceneTree
## Headless integration tests: the GDExtension loads, the Rust core answers
## through it, and the main scene builds without script errors.
## Run: godot --headless --path game -s res://tests/run_tests.gd

var failures := 0


func check(cond: bool, what: String) -> void:
	if cond:
		print("  ok   ", what)
	else:
		failures += 1
		printerr("  FAIL ", what)


func _initialize() -> void:
	print("repr-comdr integration tests")
	check(ClassDB.class_exists("RepairBench"), "RepairBench class registered by the extension")

	var ids: PackedStringArray = RepairBench.case_ids()
	check(ids.has("001_dead_pla"), "built-in case 001_dead_pla present")

	var b := RepairBench.new()
	check(b.load_case("001_dead_pla"), "load case")
	check(not b.load_case("nope"), "unknown case rejected")
	b.load_case("001_dead_pla")
	check(b.screen() == "off", "screen off before power")
	b.set_power(true)
	check(b.power_led(), "power LED on")
	check(b.screen() == "black", "dead PLA gives black screen")
	check(b.probe_logic("U4", 22) == "floating", "KERNAL /CS floating")
	check(absf(b.measure_dc("U6", 6) - 5.05) < 0.01, "CPU VCC 5.05 V")
	check(is_nan(b.measure_dc("U8", 99)), "unmodelled pin gives NAN")
	check(b.replace("U8") != "", "replace refused while powered")
	b.set_power(false)
	check(b.replace("U8") == "", "replace U8 powered off")
	b.set_power(true)
	check(b.screen() == "ready", "READY after replacing PLA")
	check(b.evaluate() == "fixed", "case evaluates as fixed")

	b.load_case("002_blown_fuse")
	b.set_power(true)
	check(b.screen() == "ready" and b.audio() == "silent", "blown fuse: picture ok, no sound")

	# Main scene builds and runs a few frames.
	var scene: Node = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	await process_frame
	await process_frame
	check(scene.component_nodes.has("U8"), "main scene built the board")
	scene._select("U6")
	check(scene.ui.selected.text.contains("verified"), "selection shows verification state")
	scene.ui.power.button_pressed = true
	scene._measure("dc")
	check(scene.ui.reading.text.contains("V DC"), "UI measurement shows a reading: " + scene.ui.reading.text)

	print("%d failure(s)" % failures)
	quit(1 if failures > 0 else 0)
