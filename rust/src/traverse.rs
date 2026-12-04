//! Vaulting, mantling and climbing: ledge detection plus the hand-authored motion
//! curves (body path, camera pitch/roll, gun drop, left-hand plant) for each move.
//!
//! - Vault: thin obstacle up to chest height → hop over it and land on the far side.
//! - Mantle: deep obstacle up to chest height → step up onto it.
//! - Climb: higher ledge (up to ~2.45 m) → jump, hang on the left hand, pull up and over.
//!
//! The player's collision is off for the duration; the body follows these curves.

use godot::prelude::*;

use crate::helpers::{f32_lerp, smoothstep, vec3_lerp};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Vault,
    Mantle,
    Climb,
}

#[derive(Clone, Debug)]
pub struct Traverse {
    pub kind: Kind,
    /// Normalised progress 0..1.
    pub t: f32,
    pub duration: f32,
    /// Feet position when the move started.
    pub start: Vector3,
    /// Point on the top surface, right at the near face.
    pub edge: Vector3,
    /// Horizontal direction from the player into the obstacle.
    pub inward: Vector3,
    /// Feet position at the end.
    pub end: Vector3,
    /// Top of the obstacle above the starting feet.
    pub height: f32,
    /// Left hand plants on the edge (waist height and up).
    pub plant: bool,
    /// Not enough headroom on top to stand.
    pub crouch: bool,
    /// Going over it backwards / sideways: no hand plant, no glance at it.
    pub blind: bool,
    /// Body velocity (m/s) when the move started: the path leaves along it.
    pub entry_vel: Vector3,
    /// Horizontal speed (m/s) the move hands back at the end, along `inward`.
    pub exit_speed: f32,
    /// How far the head drops in a crouch: a climb lands in one.
    pub crouch_drop: f32,
}

/// What the move wants this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pose {
    pub feet: Vector3,
    /// Extra camera pitch / roll (degrees).
    pub cam_pitch: f32,
    pub cam_roll: f32,
    /// Extra head offset in the body's local space.
    pub head: Vector3,
    /// 0 = gun up, 1 = gun dropped out of the way.
    pub gun_drop: f32,
    /// 0..1 weight of the left hand planted on the edge.
    pub hand: f32,
}

pub const MIN_HEIGHT: f32 = 0.45;
pub const VAULT_MAX: f32 = 1.35;
pub const CLIMB_MAX: f32 = 2.45;
/// From about waist height the left hand reaches out and plants on the top.
pub const PLANT_MIN: f32 = 0.7;
/// Highest thing you can hop onto / over without facing it.
pub const BLIND_MAX: f32 = 1.05;
/// Half the player's box width.
const HALF: f32 = 0.3;

type Ray<'a> = dyn FnMut(Vector3, Vector3) -> Option<(Vector3, Vector3)> + 'a;

fn flat(v: Vector3) -> Vector3 {
    Vector3::new(v.x, 0.0, v.z)
}

/// Smooth path through timed keys (Catmull-Rom tangents inside, given velocities at the
/// ends, all in m/s). `duration` turns m/s into per-unit-t tangents. Velocity never jumps,
/// so the body flows from one phase into the next instead of stopping at each key.
/// Keys are (t, position, ease): ease < 1 slows the body through that key (a beat).
fn spline(keys: &[(f32, Vector3, f32)], v_start: Vector3, v_end: Vector3, duration: f32, t: f32) -> Vector3 {
    let n = keys.len();
    let tangent = |i: usize| -> Vector3 {
        if i == 0 {
            v_start * duration
        } else if i == n - 1 {
            v_end * duration
        } else {
            (keys[i + 1].1 - keys[i - 1].1) / (keys[i + 1].0 - keys[i - 1].0) * keys[i].2
        }
    };
    let mut i = 0;
    while i + 2 < n && t > keys[i + 1].0 {
        i += 1;
    }
    let (t0, p0, _) = keys[i];
    let (t1, p1, _) = keys[i + 1];
    let h = (t1 - t0).max(1e-4);
    let s = ((t - t0) / h).clamp(0.0, 1.0);
    let (m0, m1) = (tangent(i) * h, tangent(i + 1) * h);
    let s2 = s * s;
    let s3 = s2 * s;
    p0 * (2.0 * s3 - 3.0 * s2 + 1.0) + m0 * (s3 - 2.0 * s2 + s) + p1 * (-2.0 * s3 + 3.0 * s2) + m1 * (s3 - s2)
}

fn bell(t: f32, a: f32, b: f32, c: f32, d: f32) -> f32 {
    smoothstep(a, b, t) * (1.0 - smoothstep(c, d, t))
}

/// Looks for something to get over in front of the player.
/// `ray(from, to)` returns (position, normal) of the first hit.
/// `dir` is the way the player is moving (not necessarily facing); `max_height` caps
/// what counts (lower when going backwards / sideways).
pub fn detect(feet: Vector3, dir: Vector3, max_height: f32, ray: &mut Ray) -> Option<Traverse> {
    let fwd = flat(dir).try_normalized()?;
    let up = Vector3::UP;

    // 1. a wall in front, at any height we could get over
    let mut wall = None;
    for i in 0..8 {
        let from = feet + up * (0.25 + i as f32 * 0.3);
        if let Some((p, n)) = ray(from, from + fwd * (HALF + 0.65)) {
            if n.y.abs() < 0.35 {
                wall = Some((p, n));
                break;
            }
        }
    }
    let (wall_p, wall_n) = wall?;
    let inward = (-flat(wall_n)).try_normalized()?;
    if inward.dot(fwd) < 0.45 {
        return None;
    }

    // 2. its top, just behind the face. A ray starting inside a taller wall reports nothing.
    // Thin things (gate rails, door leaves) are retried right at the face.
    let mut found = None;
    for depth in [0.2, 0.025] {
        let col = flat(wall_p) + inward * depth;
        let from = Vector3::new(col.x, feet.y + CLIMB_MAX + 0.4, col.z);
        let to = Vector3::new(col.x, feet.y + MIN_HEIGHT - 0.1, col.z);
        if let Some((p, n)) = ray(from, to) {
            if n.y >= 0.7 {
                found = Some(p);
                break;
            }
        }
    }
    let top = found?.y;
    let height = top - feet.y;
    if !(MIN_HEIGHT..=CLIMB_MAX.min(max_height)).contains(&height) {
        return None;
    }

    // 3. exact edge line at the top
    let probe = Vector3::new(feet.x, top - 0.06, feet.z) - inward * 0.1;
    let edge_xz = ray(probe, probe + inward * (HALF + 1.1))
        .map(|(p, _)| p)
        .unwrap_or(wall_p);
    let edge = Vector3::new(edge_xz.x, top, edge_xz.z);
    if flat(edge - feet).length() > HALF + 0.8 {
        return None;
    }

    // 4. room on top
    let stand = edge + inward * (HALF + 0.2);
    let headroom = ray(stand + up * 0.05, stand + up * 1.85)
        .map(|(p, _)| p.y - top)
        .unwrap_or(2.0);
    if headroom < 1.0 {
        return None;
    }
    // nothing in the way of the head on the way up
    let eye = feet + up * 1.6;
    if height > VAULT_MAX && ray(eye, Vector3::new(eye.x, top + 0.4, eye.z)).is_some() {
        return None;
    }

    let plant = height >= PLANT_MIN;
    let mut t = Traverse {
        kind: Kind::Mantle,
        t: 0.0,
        // knee-high is a quick step up; waist-high and up takes a proper hop
        duration: 0.24 + 0.3 * height,
        start: feet,
        edge,
        inward,
        end: Vector3::new(stand.x, top, stand.z),
        height,
        plant,
        crouch: headroom < 1.8,
        blind: false,
        entry_vel: Vector3::ZERO,
        exit_speed: 0.0,
        crouch_drop: 0.0,
    };

    if height > VAULT_MAX {
        t.kind = Kind::Climb;
        t.duration = 0.82 + 0.1 * (height - VAULT_MAX);
        return Some(t);
    }

    // 5. thin enough to vault? the top must end within ~0.7 m and there must be floor beyond
    let deep_at = edge + inward * 0.75;
    let deep = ray(deep_at + up * 0.3, deep_at - up * 0.3).is_some();
    if !deep && headroom >= 1.8 {
        let land_at = edge + inward * 1.3;
        let land = ray(land_at + up * 0.3, land_at - up * (height + 1.0));
        let path_from = edge - inward * 0.1 + up * 0.45;
        let blocked = ray(path_from, path_from + inward * 1.7).is_some();
        if let (Some((lp, ln)), false) = (land, blocked) {
            if ln.y > 0.7 {
                t.kind = Kind::Vault;
                // low hops are quick, chest-high ones take a moment
                t.duration = if height < PLANT_MIN {
                    0.24 + 0.2 * height
                } else {
                    0.5 + 0.12 * height
                };
                t.end = lp;
            }
        }
    }
    Some(t)
}

impl Traverse {
    /// Where the left hand goes: palm flat on the top, fingers pointing over it,
    /// a little left of centre.
    pub fn hand_transform(&self) -> Transform3D {
        let right = self.inward.cross(Vector3::UP).normalized();
        if self.kind == Kind::Climb {
            // hanging: curled fingers hooked over the edge, palm on the corner
            let palm = (self.inward + Vector3::DOWN).normalized();
            let fingers = (Vector3::UP + self.inward).normalized();
            let pos = self.edge - self.inward * 0.03 - right * 0.14 + Vector3::UP * 0.012;
            return Transform3D::new(Basis::looking_at(palm, fingers, false), pos);
        }
        let side = match self.kind {
            Kind::Climb => 0.14,
            _ => 0.2,
        };
        let pos = self.edge + self.inward * 0.07 - right * side + Vector3::UP * 0.016;
        let fingers = (self.inward + right * 0.25).normalized();
        // hand model: palm faces -Z, fingers along +Y
        Transform3D::new(Basis::looking_at(Vector3::DOWN, fingers, false), pos)
    }

    /// Curled (hooking) grip instead of a flat palm.
    pub fn hand_hooked(&self) -> bool {
        self.kind == Kind::Climb
    }

    pub fn advance(&mut self, dt: f32) -> bool {
        self.t = (self.t + dt / self.duration.max(0.05)).min(1.0);
        self.t >= 1.0
    }

    pub fn pose(&self) -> Pose {
        match self.kind {
            Kind::Vault => self.vault(),
            Kind::Mantle => self.mantle(),
            Kind::Climb => self.climb(),
        }
    }

    fn vault(&self) -> Pose {
        let t = self.t;
        let low = self.height < PLANT_MIN;
        let peak = self.edge.y + if low { 0.06 } else { 0.12 };
        // knee-high (0) .. waist-high (1)
        let k = smoothstep(MIN_HEIGHT, PLANT_MIN, self.height);
        // Forward motion never stops: it leaves at the speed you came in at and lands at
        // the exit speed (a Hermite pace along the path), so a sprint flows straight over.
        let span = flat(self.end - self.start);
        let d = span.length().max(0.01);
        let dir = span / d;
        let v_in = flat(self.entry_vel).dot(dir).max(0.0);
        let m0 = (v_in * self.duration / d).min(2.5);
        let m1 = (self.exit_speed * self.duration / d).min(2.5);
        let (t2, t3) = (t * t, t * t * t);
        let g = (t3 - 2.0 * t2 + t) * m0 + (-2.0 * t3 + 3.0 * t2) + (t3 - t2) * m1;
        let xz = vec3_lerp(self.start, self.end, g);
        // one arc over the top; the higher it is, the earlier the peak (feet clear first)
        let u = t.powf(if low { 1.0 } else { 0.8 });
        let mid = f32_lerp(self.start.y, self.end.y, g);
        let y = mid + (peak - f32_lerp(self.start.y, self.end.y, 0.5)) * (std::f32::consts::PI * u).sin();
        // The legs tuck up under you, so the eyes rise much less than the feet:
        // a railing is a hop *over*, not a jump up. Chest-high ones lift you more.
        let ground = f32_lerp(self.start.y, self.end.y, g);
        let lift = (y - ground).max(0.0);
        let eye_frac = if low {
            f32_lerp(0.15, 0.28, k)
        } else {
            f32_lerp(0.4, 0.65, smoothstep(PLANT_MIN, VAULT_MAX, self.height))
        };
        let over = bell(t, 0.05, 0.25, 0.45, 0.85);
        let (pitch, roll) = if self.blind {
            (2.0, 1.5)
        } else if low {
            // a hop: a dip of the eyes toward the obstacle and a lean as you swing over
            (-7.0, -3.5)
        } else {
            // glance down at the hand on the obstacle
            (-16.0, -5.0)
        };
        Pose {
            feet: Vector3::new(xz.x, y, xz.z),
            cam_pitch: pitch * over,
            cam_roll: roll * over,
            head: Vector3::new(-0.05 * over, -0.06 * over - lift * (1.0 - eye_frac), 0.0),
            gun_drop: if low { 0.25 } else { 0.45 } * bell(t, 0.05, 0.25, 0.6, 0.95),
            hand: if self.plant { bell(t, 0.06, 0.18, 0.55, 0.72) } else { 0.0 },
        }
    }

    fn mantle(&self) -> Pose {
        let t = self.t;
        // A jump up onto it, not a heave: forward speed carries straight through (in at
        // your speed, out at the exit speed) while the body rises in one smooth S
        // and eases onto the top.
        let span = flat(self.end - self.start);
        let d = span.length().max(0.01);
        let dir = span / d;
        let v_in = flat(self.entry_vel).dot(dir).max(0.0);
        let m0 = (v_in * self.duration / d).min(2.5);
        let m1 = (self.exit_speed * self.duration / d).min(2.5);
        let (t2, t3) = (t * t, t * t * t);
        let g = (t3 - 2.0 * t2 + t) * m0 + (-2.0 * t3 + 3.0 * t2) + (t3 - t2) * m1;
        let xz = self.start + (self.end - self.start) * g;
        // Rise on its own smooth S (Hermite): it starts from the vertical speed you
        // already had (no launch), builds through the middle and eases onto the top a
        // little before the end, while the forward pace above carries on regardless.
        // Together that's one up-and-forward curve rather than up, then forward.
        const TOP_AT: f32 = 0.85;
        let h = self.end.y - self.start.y;
        let ry = (t / TOP_AT).min(1.0);
        let vy0 = self.entry_vel.y.clamp(0.8, 3.0);
        let m0 = (vy0 * self.duration * TOP_AT / h.max(0.1)).min(2.4);
        let (r2, r3) = (ry * ry, ry * ry * ry);
        let e = (r3 - 2.0 * r2 + ry) * m0 + (-2.0 * r3 + 3.0 * r2);
        let y = f32_lerp(self.start.y, self.end.y, e);
        // knee-high (0) .. waist-high (1)
        let k = smoothstep(MIN_HEIGHT, PLANT_MIN, self.height);
        // a vault-like lean through the middle: a slight dip of the eyes and a tilt
        let lean = bell(t, 0.08, 0.4, 0.55, 0.95);
        let s = f32_lerp(0.6, 1.0, k);
        let (pitch, roll) = if self.blind { (2.0 * lean, 1.2 * lean) } else { (-5.0 * lean * s, -3.5 * lean * s) };
        Pose {
            feet: Vector3::new(xz.x, y, xz.z),
            cam_pitch: pitch,
            cam_roll: roll,
            head: Vector3::new(-0.03 * lean * s, 0.0, 0.0),
            gun_drop: 0.35 * bell(t, 0.0, 0.2, 0.55, 0.9) * f32_lerp(0.4, 1.0, k),
            hand: if self.plant { bell(t, 0.04, 0.16, 0.5, 0.7) } else { 0.0 },
        }
    }

    fn climb(&self) -> Pose {
        let t = self.t;
        let top = self.edge.y;
        let hang_y = self.start.y.max(top - 1.72);
        let wall = self.edge - self.inward * (HALF + 0.04);
        const CATCH: f32 = 0.22;
        let catch = Vector3::new(wall.x, hang_y + 0.03, wall.z);
        // the arms start pulling straight away: leave the catch already rising a little
        let catch_vel = Vector3::UP * 1.1;
        let feet = if t < CATCH {
            // jump → catch: leave along the run-up, but only as fast as reaches the
            // catch point on time (more would overshoot the wall and sag back)
            let span = CATCH * self.duration;
            let reach = flat(wall - self.start).dot(self.inward).max(0.0);
            let h_in = flat(self.entry_vel).dot(self.inward).clamp(0.0, 1.3 * reach / span);
            let rise = (catch.y - self.start.y).max(0.0);
            let entry = self.inward * h_in + Vector3::UP * (1.25 * rise / span);
            let keys = [(0.0, self.start, 1.0), (CATCH, catch, 1.0)];
            spline(&keys, entry, catch_vel, self.duration, t)
        } else {
            // Pull-up as one arc (Bezier): straight up the wall, bending forward as the
            // chest clears the lip, rolling over the top and out into the run. The pace
            // along it eases in from the catch and hands the exit speed straight back,
            // so there's no "up, then forward" corner.
            let rise = top + 0.12 - catch.y;
            let p0 = catch;
            let p1 = catch + Vector3::UP * (rise * 0.8);
            let p2 = Vector3::new(self.edge.x, top + 0.14, self.edge.z) - self.inward * 0.04;
            let p3 = self.end;
            let seg = (1.0 - CATCH) * self.duration;
            let m0 = catch_vel.length() * seg / (3.0 * (p1 - p0).length().max(0.01));
            let m1 = (self.exit_speed * seg / (3.0 * (p3 - p2).length().max(0.01))).min(2.5);
            let u = ((t - CATCH) / (1.0 - CATCH)).clamp(0.0, 1.0);
            let (u2, u3) = (u * u, u * u * u);
            let s = (u3 - 2.0 * u2 + u) * m0 + (-2.0 * u3 + 3.0 * u2) + (u3 - u2) * m1;
            let k = 1.0 - s;
            p0 * (k * k * k) + p1 * (3.0 * k * k * s) + p2 * (3.0 * k * s * s) + p3 * (s * s * s)
        };
        // The eyes follow their own single curve from the catch to standing on top: they
        // keep rising the whole way (no dip, no second push), trailing the body as it
        // rolls over the lip, which reads as coming up out of a crouch.
        let eye_drop = if t < CATCH {
            0.0
        } else {
            let seg = (1.0 - CATCH) * self.duration;
            let u = ((t - CATCH) / (1.0 - CATCH)).clamp(0.0, 1.0);
            let (u2, u3) = (u * u, u * u * u);
            let (a, b) = (catch.y, self.end.y);
            let m0 = catch_vel.y * seg;
            let e = a * (2.0 * u3 - 3.0 * u2 + 1.0) + m0 * (u3 - 2.0 * u2 + u) + b * (-2.0 * u3 + 3.0 * u2);
            (e - feet.y).min(0.0)
        };
        let hang = bell(t, 0.06, 0.18, 0.22, 0.38);
        // one smooth look down over the lip and back up, no hold-and-snap
        let pull = bell(t, 0.3, 0.62, 0.62, 1.0);
        Pose {
            feet,
            cam_pitch: 8.0 * hang - 13.0 * pull,
            cam_roll: -4.0 * hang + 2.0 * pull,
            head: Vector3::new(-0.05 * hang - 0.03 * pull, eye_drop, 0.0),
            gun_drop: bell(t, 0.0, 0.14, 0.86, 1.0),
            hand: bell(t, 0.07, 0.14, 0.84, 0.95),
        }
    }
}
