use godot::prelude::Vector3;

pub fn vec3_lerp(a: Vector3, b: Vector3, t: f32) -> Vector3 {
    a + (b - a) * t
}

pub fn f32_lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Frame-rate independent exponential smoothing factor for `lerp(a, b, t)`.
/// `rate` is roughly "how many times per second it closes the gap".
pub fn damp_t(rate: f32, dt: f32) -> f32 {
    1.0 - (-rate * dt).exp()
}

pub fn damp(a: f32, b: f32, rate: f32, dt: f32) -> f32 {
    f32_lerp(a, b, damp_t(rate, dt))
}

pub fn damp_v3(a: Vector3, b: Vector3, rate: f32, dt: f32) -> Vector3 {
    vec3_lerp(a, b, damp_t(rate, dt))
}

pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Damped spring (semi-implicit Euler). `damping_ratio < 1` overshoots a little,
/// which is what gives turns and recoil their weight.
pub fn spring_step(
    pos: &mut f32,
    vel: &mut f32,
    target: f32,
    stiffness: f32,
    damping_ratio: f32,
    dt: f32,
) {
    let damping = 2.0 * damping_ratio * stiffness.sqrt();
    let accel = stiffness * (target - *pos) - damping * *vel;
    *vel += accel * dt;
    *pos += *vel * dt;
}
