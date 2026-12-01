// Billboarded dust/smoke puff: noisy soft edges, soft intersection with geometry,
// lit by the scene plus a faint self-glow so it reads in the dark.
shader_type spatial;
render_mode blend_mix, depth_draw_never, cull_disabled, shadows_disabled, specular_disabled, diffuse_lambert_wrap;

uniform sampler2D noise_tex : hint_default_white, filter_linear_mipmap, repeat_enable;
uniform sampler2D depth_tex : hint_depth_texture, filter_linear_mipmap;
uniform float softness = 1.5;
uniform float proximity_fade = 0.6;
uniform float self_glow = 0.06;
uniform float noise_scale = 0.8;
uniform float noise_amount = 1.0;   // 0 = plain soft dot (specks)
instance uniform float fade = 1.0;  // per-emitter fade-out (old clouds making room)
// Sprites shrink away as the camera gets close (relative to their size), so walking
// through a cloud never fills the screen with layers of transparency.
uniform float near_fade_dist = 0.55;   // metres: always gone this close
uniform float near_fade_size = 1.3;    // sizes: start shrinking within this many puff-widths

varying vec2 noise_offset;

void vertex() {
	// particle billboard with per-particle rotation (INSTANCE_CUSTOM.x)
	mat4 mat_world = mat4(normalize(INV_VIEW_MATRIX[0]), normalize(INV_VIEW_MATRIX[1]), normalize(INV_VIEW_MATRIX[2]), MODEL_MATRIX[3]);
	float a = INSTANCE_CUSTOM.x;
	mat_world = mat_world * mat4(vec4(cos(a), -sin(a), 0.0, 0.0), vec4(sin(a), cos(a), 0.0, 0.0), vec4(0.0, 0.0, 1.0, 0.0), vec4(0.0, 0.0, 0.0, 1.0));
	MODELVIEW_MATRIX = VIEW_MATRIX * mat_world;
	float size = length(MODEL_MATRIX[0].xyz);
	float dist = -(VIEW_MATRIX * vec4(MODEL_MATRIX[3].xyz, 1.0)).z;
	float near = smoothstep(near_fade_dist * 0.5, near_fade_dist, dist)
		* smoothstep(near_fade_size * 0.45, near_fade_size, dist / max(size, 0.01));
	// zero size = zero pixels drawn
	size *= near;
	MODELVIEW_MATRIX = MODELVIEW_MATRIX * mat4(vec4(size, 0.0, 0.0, 0.0), vec4(0.0, size, 0.0, 0.0), vec4(0.0, 0.0, size, 0.0), vec4(0.0, 0.0, 0.0, 1.0));
	MODELVIEW_NORMAL_MATRIX = mat3(MODELVIEW_MATRIX);
	// each puff samples a different patch of noise, drifting slowly as it ages
	noise_offset = MODEL_MATRIX[3].xz * 0.37 + vec2(INSTANCE_CUSTOM.y * 0.15, MODEL_MATRIX[3].y * 0.21);
}

void fragment() {
	float r = length(UV - 0.5) * 2.0;
	float n = texture(noise_tex, UV * noise_scale + noise_offset).r;
	float n2 = texture(noise_tex, UV * noise_scale * 2.3 - noise_offset * 1.7).r;
	float detail = n * 0.65 + n2 * 0.35;
	// noise wobbles the edge instead of punching holes in the middle
	float edge = r + (detail - 0.5) * 0.8 * noise_amount;
	float mask = pow(clamp(1.0 - edge, 0.0, 1.0), softness);
	float cloud = mix(1.0, mix(0.45, 1.0, smoothstep(0.15, 0.85, detail)), noise_amount);

	float depth = textureLod(depth_tex, SCREEN_UV, 0.0).r;
	vec4 scene = INV_PROJECTION_MATRIX * vec4(SCREEN_UV * 2.0 - 1.0, depth, 1.0);
	scene.xyz /= scene.w;
	float soft = clamp(1.0 - smoothstep(scene.z + proximity_fade, scene.z, VERTEX.z), 0.0, 1.0);

	ALBEDO = COLOR.rgb * mix(1.0, mix(0.85, 1.1, detail), noise_amount);
	ALPHA = COLOR.a * mask * cloud * soft * fade;
	ROUGHNESS = 1.0;
	EMISSION = COLOR.rgb * self_glow;
}
