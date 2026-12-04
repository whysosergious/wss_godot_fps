// Screen-space finish: lens flare ghosts + halo, anamorphic streaks, chromatic
// aberration (pulses on each shot), lifted blacks, vignette and grain.
// Works on the final (tonemapped) image, so it's cheap: a handful of low-mip taps.
shader_type canvas_item;

uniform sampler2D screen : hint_screen_texture, filter_linear_mipmap, repeat_disable;
uniform sampler2D screen_px : hint_screen_texture, filter_nearest, repeat_disable;

// Retro finish: chunky pixels, a limited number of tones per channel and an
// ordered (Bayer) dither so gradients break into a pattern instead of banding.
uniform float pixel_size = 2.0;      // screen pixels per "game" pixel
uniform float color_levels = 28.0;   // tones per channel
uniform float dither = 1.0;

uniform float flare_threshold : hint_range(0.0, 1.0) = 0.7;
uniform float ghost_intensity = 0.22;
uniform float halo_intensity = 0.12;
uniform float streak_intensity = 0.28;
uniform vec3 streak_tint : source_color = vec3(0.55, 0.75, 1.0);
uniform float aberration = 0.0012;
uniform float lift = 0.018;          // raises the blacks a touch: dark, but readable
uniform vec3 lift_tint : source_color = vec3(0.45, 0.55, 0.7);
uniform float vignette = 0.32;
uniform float grain = 0.035;

// modern lens: dirt that lights up around bright sources, red halation, grading
uniform float dirt_intensity = 0.35;
uniform float halation = 0.12;
uniform vec3 shadow_tint : source_color = vec3(0.35, 0.55, 0.62);
uniform vec3 highlight_tint : source_color = vec3(1.0, 0.82, 0.7);
uniform float split_tone = 0.18;
uniform float contrast = 1.05;
uniform float saturation = 1.12;

uniform float pulse = 0.0;           // 1 on a shot, decays (set by the player)
uniform float haze = 0.0;            // room dust 0..1 (set by the player)
uniform float blur = 0.0;            // near miss: radial smear + aberration 0..1 (player)
uniform float hurt = 0.0;            // just got hit: red at the edges 0..1 (player)
uniform float low_health = 0.0;      // hurt badly: pulsing red, drained colour 0..1 (player)

vec3 bright(vec2 uv, float lod) {
	vec3 c = textureLod(screen, clamp(uv, vec2(0.001), vec2(0.999)), lod).rgb;
	float l = max(c.r, max(c.g, c.b));
	return c * max(l - flare_threshold, 0.0) / max(1.0 - flare_threshold, 0.001);
}

float hash(vec2 p) {
	return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453);
}

float vnoise(vec2 p) {
	vec2 i = floor(p), f = fract(p);
	f = f * f * (3.0 - 2.0 * f);
	return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y);
}

// smudges, specks and a couple of wipe streaks; static, like a dirty lens
float lens_dirt(vec2 uv, float aspect) {
	vec2 p = uv * vec2(aspect, 1.0);
	float smudge = vnoise(p * 3.0) * 0.6 + vnoise(p * 7.0) * 0.4;
	smudge = smoothstep(0.45, 0.9, smudge);
	float specks = step(0.985, hash(floor(p * 90.0))) * vnoise(p * 20.0);
	float wipe = smoothstep(0.55, 1.0, vnoise(vec2(p.x * 1.5 + p.y * 3.0, p.y * 0.4) * 2.0));
	return smudge * 0.7 + specks * 1.5 + wipe * 0.4;
}

float bayer4(vec2 p) {
	ivec2 i = ivec2(mod(p, 4.0));
	int idx = i.x + i.y * 4;
	int m[16] = int[](0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5);
	return (float(m[idx]) + 0.5) / 16.0;
}

void fragment() {
	vec2 screen_size = 1.0 / SCREEN_PIXEL_SIZE;
	vec2 px = floor(FRAGCOORD.xy / pixel_size);
	vec2 uv = (px + 0.5) * pixel_size / screen_size;
	vec2 from_center = uv - 0.5;

	// chromatic aberration, stronger at the edges and on each shot
	float ca = aberration * (1.0 + pulse * 5.0 + blur * 9.0 + hurt * 3.0);
	vec3 col;
	col.r = texture(screen_px, uv + from_center * ca * 2.0).r;
	col.g = texture(screen_px, uv).g;
	col.b = texture(screen_px, uv - from_center * ca * 2.0).b;

	// near miss: the view smears outward from the centre for a moment (cheap: a few
	// soft mip taps marching toward the middle), strongest at the edges
	if (blur > 0.002) {
		vec3 smear = vec3(0.0);
		for (int i = 0; i < 6; i++) {
			float k = float(i) / 5.0;
			vec2 suv = mix(uv, vec2(0.5), k * 0.09 * blur);
			smear += textureLod(screen, suv, 1.0 + blur * 2.5).rgb;
		}
		smear /= 6.0;
		float edge = smoothstep(0.05, 0.55, length(from_center));
		col = mix(col, smear, clamp(blur * (0.45 + 0.55 * edge), 0.0, 0.9));
	}

	// lens ghosts: bright spots mirrored through the centre
	vec2 g_uv = vec2(1.0) - uv;
	vec2 g_step = (vec2(0.5) - g_uv) * 0.42;
	vec3 ghosts = vec3(0.0);
	for (int i = 0; i < 5; i++) {
		vec2 s = g_uv + g_step * float(i);
		float w = pow(max(1.0 - length(vec2(0.5) - s) / 0.7071, 0.0), 6.0);
		vec3 tint = mix(vec3(1.0, 0.55, 0.35), vec3(0.35, 0.65, 1.0), float(i) / 4.0);
		ghosts += bright(s, 5.0) * w * tint;
	}
	// halo ring
	vec2 h_dir = normalize(g_step + vec2(1e-5)) * 0.38;
	vec2 h_uv = g_uv + h_dir;
	float h_w = pow(max(1.0 - length(vec2(0.5) - h_uv) / 0.7071, 0.0), 5.0);
	vec3 halo = bright(h_uv, 5.0) * h_w;

	// anamorphic streak: wide horizontal smear of the brightest bits
	vec3 streak = vec3(0.0);
	for (int i = -7; i <= 7; i++) {
		float o = float(i) * 0.03;
		float w = 1.0 - abs(float(i)) / 8.0;
		streak += bright(uv + vec2(o, 0.0), 3.0) * w * w;
	}
	streak *= streak_tint / 6.0;

	// dust in the air spreads light: flares get stronger as the room fills up
	float dust_boost = 1.0 + haze * 1.5;
	col += (ghosts * ghost_intensity + halo * halo_intensity + streak * streak_intensity) * dust_boost;

	// lens dirt lit by whatever is bright nearby (big blur), plus red halation
	vec3 wide = bright(uv, 6.5) + bright(uv + vec2(0.06, 0.0), 6.0) * 0.5 + bright(uv - vec2(0.06, 0.0), 6.0) * 0.5;
	float aspect = screen_size.x / screen_size.y;
	col += wide * lens_dirt(SCREEN_UV, aspect) * dirt_intensity * dust_boost;
	col += bright(uv, 3.5) * vec3(1.0, 0.28, 0.18) * halation;

	// muzzle flash: brief lift of the whole frame
	col += vec3(1.0, 0.85, 0.65) * pulse * pulse * 0.06;

	// grade: gentle S-curve, a little extra saturation, teal shadows / warm highlights
	float luma = dot(col, vec3(0.2126, 0.7152, 0.0722));
	col = mix(vec3(luma), col, saturation);
	col = clamp((col - 0.5) * contrast + 0.5, vec3(0.0), vec3(4.0));
	luma = clamp(dot(col, vec3(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
	col *= mix(mix(vec3(1.0), shadow_tint * 1.6, split_tone * (1.0 - luma)),
	           mix(vec3(1.0), highlight_tint * 1.15, split_tone * luma), luma);

	// dark but readable: a faint tinted floor under the blacks, thicker with dust
	float l = lift * (1.0 + haze * 1.5);
	col = col * (1.0 - l) + lift_tint * l;

	// vignette, a little heavier as the air gets thick
	float v = smoothstep(0.85, 0.2, length(from_center * vec2(1.1, 1.0)));
	col *= mix(1.0 - vignette - haze * 0.15, 1.0, v);

	// damage: a red bloom in from the edges on a hit; low health pulses, drains colour
	float beat = 0.65 + 0.35 * sin(TIME * 5.5);
	float red = clamp(hurt * 0.9 + low_health * 0.55 * beat, 0.0, 1.0) * (1.0 - v * 0.85);
	float grey = dot(col, vec3(0.2126, 0.7152, 0.0722));
	col = mix(col, vec3(grey), low_health * 0.6);
	col = mix(col, vec3(0.55, 0.015, 0.03) * (0.6 + grey), red * 0.85);

	// grain
	float n = hash(px + fract(TIME) * 37.0) - 0.5;
	col += n * grain;

	// quantise with an ordered dither on the game-pixel grid
	float b = (bayer4(px) - 0.5) * dither;
	col = floor(max(col, 0.0) * color_levels + 0.5 + b) / color_levels;

	COLOR = vec4(col, 1.0);
}
