// World-space triplanar for concrete kit pieces: up/down faces get floor slabs
// (with glossy puddles), vertical faces get cast blocks. Pixel textures, nearest filter.
shader_type spatial;

uniform sampler2D top_albedo : source_color, filter_nearest_mipmap_anisotropic, repeat_enable;
uniform sampler2D top_normal : hint_normal, filter_nearest_mipmap_anisotropic, repeat_enable;
uniform sampler2D top_rough : hint_default_white, filter_nearest_mipmap_anisotropic, repeat_enable;
uniform sampler2D side_albedo : source_color, filter_nearest_mipmap_anisotropic, repeat_enable;
uniform sampler2D side_normal : hint_normal, filter_nearest_mipmap_anisotropic, repeat_enable;
uniform vec3 top_tint : source_color = vec3(0.8);
uniform vec3 side_tint : source_color = vec3(0.55);
uniform float scale = 0.5;            // tiles per metre (one texture = 2 m)
uniform float normal_strength = 0.8;
uniform float side_roughness = 0.9;

varying vec3 wpos;
varying vec3 wnrm;

void vertex() {
	wpos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	wnrm = normalize((MODEL_MATRIX * vec4(NORMAL, 0.0)).xyz);
}

void fragment() {
	vec3 an = abs(wnrm);
	vec3 n_ws;
	if (wnrm.y > 0.7) {
		vec2 uv = wpos.xz * scale;
		ALBEDO = texture(top_albedo, uv).rgb * top_tint;
		ROUGHNESS = texture(top_rough, uv).r;
		vec3 t = texture(top_normal, uv).rgb * 2.0 - 1.0;
		t.xy *= normal_strength;
		n_ws = normalize(vec3(t.x, t.z, t.y));
	} else {
		bool xface = an.x > an.z;
		vec2 uv = (xface ? vec2(wpos.z * -sign(wnrm.x), -wpos.y) : vec2(wpos.x * sign(wnrm.z), -wpos.y)) * scale;
		ALBEDO = texture(side_albedo, uv).rgb * side_tint;
		ROUGHNESS = side_roughness;
		vec3 t = texture(side_normal, uv).rgb * 2.0 - 1.0;
		t.xy *= normal_strength;
		n_ws = xface
			? normalize(vec3(t.z * sign(wnrm.x), -t.y, t.x * -sign(wnrm.x)))
			: normalize(vec3(t.x * sign(wnrm.z), -t.y, t.z * sign(wnrm.z)));
	}
	NORMAL = normalize((VIEW_MATRIX * vec4(n_ws, 0.0)).xyz);
	SPECULAR = 0.5;
}
