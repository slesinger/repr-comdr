extends RefCounted
## Dirt and damage painted on the board (#81, phase 3): a layer of dust and
## grime on both faces and on the parts plus spills, rolled anew for every job
## that comes in (#145), and decals for damage the
## simulation reports as visible at a glance (RepairBench.glance): soot around
## a part that got very hot, dried electrolyte around a leaking capacitor.
## The masks of cleaning.gd (#97) take it off again.
## All procedural (shaders + noise), own work. Preloaded, not class_name.

const DIRT_SHADER := """
shader_type spatial;
render_mode blend_mix, depth_draw_never, cull_disabled;
uniform sampler2D dust_noise;
uniform sampler2D grime_noise;
uniform float level = 0.5;
uniform float grime_level = 0.5;
uniform vec2 aspect = vec2(2.9, 1.0);
uniform sampler2D left_mask : hint_default_white;  // r dust, g grime: 0 = cleaned off
uniform sampler2D wet_map : hint_default_black;  // seconds until the alcohol is dry
void fragment() {
	vec2 uv = UV;
	vec4 left = texture(left_mask, uv);
	float wet = smoothstep(0.0, 10.0, texture(wet_map, uv).r);
	float dust = texture(dust_noise, uv * aspect * 5.0).r;
	float grime = texture(grime_noise, uv * aspect * 1.2).r;
	// Dust settles thicker towards the edges and corners.
	vec2 e = min(uv, 1.0 - uv) * aspect;
	float edge = 1.0 - smoothstep(0.0, 0.25, min(e.x, e.y));
	float a_dust = (smoothstep(0.45, 0.9, dust) * 0.35 + edge * 0.3) * level * left.r;
	float a_grime = smoothstep(0.6, 0.9, grime) * grime_level * 0.5 * left.g;
	float a = clamp(a_dust + a_grime, 0.0, 0.8);
	ALBEDO = mix(vec3(0.6, 0.58, 0.53), vec3(0.16, 0.12, 0.07), a_grime / (a_dust + a_grime + 0.0001));
	// Wet dirt is darker, wet board shines.
	ALBEDO *= 1.0 - 0.6 * wet;
	ALPHA = max(a, 0.22 * wet);
	ROUGHNESS = 1.0 - 0.92 * wet;
}
"""

## Dust on the parts: the same dirt and masks, looked up from above.
const PART_SHADER := """
shader_type spatial;
render_mode blend_mix, depth_draw_never;
uniform sampler2D dust_noise;
uniform sampler2D left_mask : hint_default_white;
uniform sampler2D wet_map : hint_default_black;
uniform float level = 0.5;
uniform vec2 aspect = vec2(2.9, 1.0);
uniform vec2 size_m = vec2(0.39, 0.136);
uniform mat4 to_board;
varying vec3 at;
varying float up;
void vertex() {
	at = (to_board * MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	up = normalize(mat3(to_board) * mat3(MODEL_MATRIX) * NORMAL).y;
}
void fragment() {
	vec2 uv = at.xz / size_m + 0.5;
	float left = texture(left_mask, uv).r;
	float wet = smoothstep(0.0, 10.0, texture(wet_map, uv).r) * smoothstep(0.2, 0.9, up);
	float dust = texture(dust_noise, uv * aspect * 5.0).r;
	float a = (0.3 + smoothstep(0.3, 0.9, dust) * 0.3) * level * left;
	a *= mix(0.25, 1.0, smoothstep(0.2, 0.9, up));
	ALBEDO = vec3(0.6, 0.58, 0.53) * (1.0 - 0.6 * wet);
	ALPHA = max(a, 0.15 * wet);
	ROUGHNESS = 1.0 - 0.92 * wet;
}
"""

const STAIN_SHADER := """
shader_type spatial;
render_mode blend_mix, depth_draw_never, cull_disabled;
uniform sampler2D noise;
uniform vec3 inner : source_color = vec3(0.03, 0.02, 0.01);
uniform vec3 outer : source_color = vec3(0.3, 0.18, 0.06);
uniform float strength = 0.9;
uniform float ring = 0.0;  // 1 = dried from the outside in, like a coffee cup's
uniform float offset = 0.0;
uniform float stays = 0.0;  // part of the stain no cleaning removes
uniform sampler2D left_mask : hint_default_white;
uniform vec2 size_m = vec2(0.39, 0.136);
uniform vec2 center;  // of the decal on the board, m
varying vec2 at;
void vertex() {
	at = VERTEX.xz + center;
}
void fragment() {
	vec2 p = (UV - 0.5) * 2.0;
	float n = texture(noise, UV * 1.5 + vec2(offset)).r;
	float r = length(p) + (n - 0.5) * 0.6;
	ALBEDO = mix(inner, outer, smoothstep(0.0, 0.8, r));
	ALPHA = (1.0 - smoothstep(0.45, 1.0, r)) * strength;
	float rim = length(p) + (n - 0.5) * 0.12;
	float cup = smoothstep(0.7, 0.8, rim) * (1.0 - smoothstep(0.84, 0.92, rim)) + 0.15 * (1.0 - step(0.8, rim));
	ALPHA = mix(ALPHA, cup * (0.4 + n) * strength, ring);
	ALPHA *= mix(stays, 1.0, texture(left_mask, at / size_m + 0.5).b);
	ROUGHNESS = 1.0;
}
"""

const LIFT := 0.00007  # over the tin of the pads (0.04 mm)

static var _dirt_shader: Shader
static var _stain_shader: Shader
static var _part_shader: Shader


## The dirt of one job (#145): {seed, dust, grime, spills}. Most boards are
## moderately dirty, some nearly clean, a few come straight from a barn. The
## amount says nothing about the fault. The same seed gives the same dirt.
## spills = [{kind, at (mm), size (mm)}], old accidents that only look bad.
static func roll(seed: int, board_mm: Vector2) -> Dictionary:
	var rng := RandomNumberGenerator.new()
	rng.seed = seed
	var spills: Array[Dictionary] = []
	var rings := maxi(0, rng.randi_range(-1, 2))
	for i in rings:
		spills.append(_spill(rng, "coffee", rng.randf_range(26.0, 40.0), board_mm))
	for i in maxi(0, rng.randi_range(-2, 10)):
		spills.append(_spill(rng, "drop", rng.randf_range(2.5, 9.0), board_mm))
	return {
		"seed": seed,
		"dust": 0.05 + 1.55 * pow(rng.randf(), 1.3),
		"grime": 1.5 * pow(rng.randf(), 1.4),
		"spills": spills,
	}


static func _spill(rng: RandomNumberGenerator, kind: String, size: float, board_mm: Vector2) -> Dictionary:
	var room := board_mm - Vector2(size, size) * 1.4
	return {"kind": kind, "size": size,
		"at": Vector2(rng.randf(), rng.randf()) * room + Vector2(size, size) * 0.7}


static func _noise(seed: int, freq: float, size: int) -> NoiseTexture2D:
	var fn := FastNoiseLite.new()
	fn.seed = seed
	fn.frequency = freq
	fn.fractal_octaves = 4
	var t := NoiseTexture2D.new()
	t.noise = fn
	t.width = size
	t.height = size
	t.seamless = true
	return t


## The dirt layer: the board outline face a hair over each side.
## face_top / face_bottom = flat meshes of the outline with UV 0..1 over the
## board's rectangle (from BoardModel.face_mesh).
static func dirt_node(face_top: Mesh, face_bottom: Mesh, dirt: Dictionary, aspect: float, cleaning: RefCounted) -> Node3D:
	if _dirt_shader == null:
		_dirt_shader = Shader.new()
		_dirt_shader.code = DIRT_SHADER
	var root := Node3D.new()
	root.name = "Dirt"
	var seed: int = dirt.seed
	for side in [[face_top, 1.0, 0], [face_bottom, 0.7, 1]]:
		var m := ShaderMaterial.new()
		m.shader = _dirt_shader
		m.set_shader_parameter("dust_noise", _noise(seed, 0.05, 256))
		m.set_shader_parameter("grime_noise", _noise(seed + 1, 0.01, 256))
		m.set_shader_parameter("level", dirt.dust * side[1])
		m.set_shader_parameter("grime_level", dirt.grime * side[1])
		m.set_shader_parameter("aspect", Vector2(aspect, 1.0))
		m.set_shader_parameter("left_mask", cleaning.mask_tex[side[2]])
		m.set_shader_parameter("wet_map", cleaning.wet_tex[side[2]])
		var mi := MeshInstance3D.new()
		mi.mesh = side[0]
		mi.material_override = m
		mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		root.add_child(mi)
	return root


## The coat of dust on the parts, one material for all of them
## (material_overlay). "to_board" follows the board when it is turned.
static func part_material(dirt: Dictionary, aspect: float, cleaning: RefCounted) -> ShaderMaterial:
	if _part_shader == null:
		_part_shader = Shader.new()
		_part_shader.code = PART_SHADER
	var m := ShaderMaterial.new()
	m.shader = _part_shader
	m.set_shader_parameter("dust_noise", _noise(dirt.seed, 0.05, 256))
	m.set_shader_parameter("level", dirt.dust)
	m.set_shader_parameter("aspect", Vector2(aspect, 1.0))
	m.set_shader_parameter("size_m", cleaning.size_mm * 0.001)
	m.set_shader_parameter("left_mask", cleaning.mask_tex[0])
	m.set_shader_parameter("wet_map", cleaning.wet_tex[0])
	return m


## A stain on the board around a part: "scorch" (soot, both faces: the
## laminate browns through) or "residue" (electrolyte crust, top only);
## "coffee" and "drop" are harmless spills on the top face.
## center = the part's place on the top face; size = its footprint, m.
static func stain_node(kind: String, center: Vector3, size: Vector2, seed: int, cleaning: RefCounted) -> Node3D:
	if _stain_shader == null:
		_stain_shader = Shader.new()
		_stain_shader.code = STAIN_SHADER
	var root := Node3D.new()
	root.name = "Stain_" + kind
	root.set_meta("kind", kind)
	var residue := kind == "residue"
	var spill := kind in ["coffee", "drop"]
	var faces := [LIFT] if residue or spill else [LIFT, -0.0016 - LIFT]
	for i in faces.size():
		var m := ShaderMaterial.new()
		m.shader = _stain_shader
		m.set_shader_parameter("noise", _noise(seed, 0.03, 128))
		m.set_shader_parameter("offset", float(seed % 97) / 97.0)
		m.set_shader_parameter("left_mask", cleaning.mask_tex[i])
		m.set_shader_parameter("size_m", cleaning.size_mm * 0.001)
		m.set_shader_parameter("center", Vector2(center.x, center.z))
		if residue:
			m.set_shader_parameter("inner", Color(0.32, 0.2, 0.07))
			m.set_shader_parameter("outer", Color(0.55, 0.38, 0.15))
			m.set_shader_parameter("strength", 0.85)
		elif spill:
			m.set_shader_parameter("inner", Color(0.2, 0.11, 0.04))
			m.set_shader_parameter("outer", Color(0.16, 0.08, 0.03))
			m.set_shader_parameter("strength", 0.6 if kind == "coffee" else 0.45)
			m.set_shader_parameter("ring", 1.0 if kind == "coffee" else 0.0)
		else:
			m.set_shader_parameter("stays", 0.35)  # the laminate itself is brown
		var pm := PlaneMesh.new()
		pm.size = size if spill else size * 1.3 + (Vector2(0.004, 0.004) if residue else Vector2(0.008, 0.008))
		var mi := MeshInstance3D.new()
		mi.mesh = pm
		mi.material_override = m
		mi.position = center + Vector3(0, faces[i], 0)
		mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		root.add_child(mi)
	return root
