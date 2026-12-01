// First-person hands and guns: flat albedo + chunky object-space "pixel" texture,
// light quantised into a few hard bands, and a small self-lit floor so the hands
// stay readable in the dark. The outline is a separate pass (viewmodel_outline).
shader_type spatial;
render_mode specular_disabled;

uniform vec3 albedo : source_color = vec3(0.5);
uniform vec3 emission : source_color = vec3(0.0);
uniform float emission_energy = 0.0;
// texels per metre in object space: ~6-7 screen pixels per texel at arm's length
uniform float texel_density = 240.0;
uniform float texture_amount = 0.85;
uniform float light_steps = 3.0;
uniform float self_light = 0.1;
uniform float rim = 0.25;

varying vec3 obj_pos;
varying vec3 obj_nrm;

void vertex() {
	obj_pos = VERTEX;
	obj_nrm = NORMAL;
}

float hash3(vec3 p) {
	p = fract(p * 0.3183099 + 0.1);
	p *= 17.0;
	return fract(p.x * p.y * p.z * (p.x + p.y + p.z));
}

void fragment() {
	vec3 an = abs(obj_nrm);
	float axis;
	vec2 uv;
	if (an.x > an.y && an.x > an.z) { uv = obj_pos.yz; axis = 0.0; }
	else if (an.y > an.z) { uv = obj_pos.xz; axis = 1.0; }
	else { uv = obj_pos.xy; axis = 2.0; }
	vec2 cell = floor(uv * texel_density);
	float fine = hash3(vec3(cell, axis + 1.0));
	float coarse = hash3(vec3(floor(cell / 3.0), axis + 7.0));
	float scuff = step(0.93, hash3(vec3(floor(cell / 2.0), axis + 13.0)));
	float v = 1.0 + ((fine - 0.5) * 0.5 + (coarse - 0.5) * 0.6) * texture_amount;
	v = floor(v * 6.0 + 0.5) / 6.0;          // posterised, like a hand-painted texture
	v += scuff * 0.35 * texture_amount;      // light nicks and wear
	vec3 base = albedo * v;
	ALBEDO = base;
	ROUGHNESS = 0.9;
	float fres = pow(1.0 - clamp(dot(NORMAL, VIEW), 0.0, 1.0), 3.0);
	EMISSION = emission * emission_energy + base * self_light + base * step(0.55, fres) * rim * 0.2;
}

void light() {
	float ndl = clamp(dot(NORMAL, LIGHT), 0.0, 1.0);
	float l = ndl * ATTENUATION;
	float lum = max(LIGHT_COLOR.r, max(LIGHT_COLOR.g, LIGHT_COLOR.b));
	float e = l * lum;
	// hard bands: dark / mid / lit, the brightest band keeps growing for hot lights
	float q = e < 1.0 ? floor(e * light_steps + 0.35) / light_steps : e;
	DIFFUSE_LIGHT += (LIGHT_COLOR / max(lum, 1e-4)) * q / PI;
}
