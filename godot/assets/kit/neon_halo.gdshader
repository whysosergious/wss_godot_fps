// Soft glow band painted on the surface around a neon strip.
// Vertex colour = strip colour, alpha = intensity. UV.y runs across the band (0..1).
shader_type spatial;
render_mode blend_add, unshaded, depth_draw_never, cull_disabled, shadows_disabled, fog_disabled;

uniform float falloff = 2.6;

void fragment() {
	float d = abs(UV.y * 2.0 - 1.0);
	float band = pow(clamp(1.0 - d, 0.0, 1.0), falloff); // clamp: pow of a negative is NaN
	float ends = smoothstep(0.0, 0.015, UV.x) * smoothstep(1.0, 0.985, UV.x);
	ALBEDO = COLOR.rgb * band * ends * COLOR.a;
}
