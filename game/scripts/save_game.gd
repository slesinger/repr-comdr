extends RefCounted
## The player's progress (#135): the job on the bench as it was left, and the
## stars earned so far. It lives in user://, which in a browser is the page's
## own storage. Preloaded, not class_name (see main.gd).

const JOB := "job"
const STARS := "stars"

var stars := {}  # case id -> best rating so far
var job := {}  # what main.gd wants back, {} = nothing on the bench
var _file := ""


## Take the progress of the last run. A missing or damaged file is no progress.
func load_from(file: String) -> void:
	_file = file
	stars.clear()
	job.clear()
	var cfg := ConfigFile.new()
	if cfg.load(file) != OK:
		return
	if cfg.has_section(STARS):
		for id in cfg.get_section_keys(STARS):
			var n: Variant = cfg.get_value(STARS, id)
			if n is int:
				stars[id] = clampi(n, 1, 3)
	if cfg.has_section(JOB):
		for key in cfg.get_section_keys(JOB):
			job[key] = cfg.get_value(JOB, key)


## Written beside the old file first, so that a crash in the middle leaves
## one of them whole.
func save() -> bool:
	if _file == "":
		return false
	var cfg := ConfigFile.new()
	for id in stars:
		cfg.set_value(STARS, id, stars[id])
	for key in job:
		cfg.set_value(JOB, key, job[key])
	var fresh := _file + ".new"
	return cfg.save(fresh) == OK and DirAccess.rename_absolute(fresh, _file) == OK


## A case closed with this many stars: only the best rating counts.
func earned(id: String, n: int) -> void:
	stars[id] = maxi(n, stars.get(id, 0))


## A value of the saved job, or `other` if it is missing or of another type.
func get_job(key: String, other: Variant) -> Variant:
	var v: Variant = job.get(key, other)
	return v if typeof(v) == typeof(other) else other
