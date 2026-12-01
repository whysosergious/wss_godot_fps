// Inverted-hull outline: back faces pushed out along the normal by a constant
// on-screen width, drawn in near-black. Used as next_pass of the viewmodel material.
shader_type spatial;
render_mode unshaded, cull_front, shadows_disabled;

uniform vec3 color : source_color = vec3(0.012, 0.01, 0.014);
uniform float width = 0.008;

void vertex() {
	vec4 v = MODELVIEW_MATRIX * vec4(VERTEX, 1.0);
	vec3 n = normalize((MODELVIEW_MATRIX * vec4(NORMAL, 0.0)).xyz);
	v.xyz += n * width * -v.z;
	POSITION = PROJECTION_MATRIX * v;
}

void fragment() {
	ALBEDO = color;
}
