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
pub const PLANT_MIN: f32 = 0.85;
/// Highest thing you can hop onto / over without facing it.
pub const BLIND_MAX: f32 = 1.05;
/// Half the player's box width.
const HALF: f32 = 0.3;

type Ray<'a> = dyn FnMut(Vector3, Vector3) -> Option<(Vector3, Vector3)> + 'a;

fn flat(v: Vector3) -> Vector3 {
    Vector3::new(v.x, 0.0, v.z)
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
        duration: 0.42 + 0.2 * height,
        start: feet,
        edge,
        inward,
        end: Vector3::new(stand.x, top, stand.z),
        height,
        plant,
        crouch: headroom < 1.8,
        blind: false,
    };

    if height > VAULT_MAX {
        t.kind = Kind::Climb;
        t.duration = 1.15 + 0.12 * (height - VAULT_MAX);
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
                    0.38 + 0.12 * height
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
        // up quickly, float over, then drop like a fall
        let y = if t < 0.35 {
            f32_lerp(self.start.y, peak, smoothstep(0.0, 0.35, t))
        } else if t < 0.55 {
            peak
        } else {
            let f = (t - 0.55) / 0.45;
            f32_lerp(peak, self.end.y, f * f)
        };
        // forward motion starts slow so the feet clear the top before the body arrives
        let g = smoothstep(0.08, 1.0, t) * 0.75 + t * 0.25;
        let xz = vec3_lerp(self.start, self.end, g);
        // The legs tuck up under you, so the eyes rise much less than the feet:
        // a railing is a hop *over*, not a jump up. Chest-high ones lift you more.
        let ground = f32_lerp(self.start.y, self.end.y, g);
        let lift = (y - ground).max(0.0);
        let eye_frac = if low {
            0.28
        } else {
            f32_lerp(0.4, 0.65, smoothstep(PLANT_MIN, VAULT_MAX, self.height))
        };
        let over = bell(t, 0.05, 0.25, 0.45, 0.85);
        let (pitch, roll) = if self.blind {
            (2.0, 1.5)
        } else if low {
            // eyes stay on where you're going
            (-5.0, -2.5)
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
        let against = self.edge - self.inward * (HALF + 0.03);
        let start_d = (flat(self.start) - flat(self.edge)).dot(self.inward);
        let approach = if start_d < -(HALF + 0.03) {
            vec3_lerp(self.start, against, smoothstep(0.0, 0.35, t))
        } else {
            self.start
        };
        let xz = vec3_lerp(approach, self.end, smoothstep(0.4, 1.0, t));
        let y = f32_lerp(self.start.y, self.end.y, smoothstep(0.0, 0.62, t));
        let push = bell(t, 0.1, 0.4, 0.65, 1.0);
        let (pitch, roll) = if self.blind { (3.0, 1.5) } else { (-15.0, -3.0) };
        Pose {
            feet: Vector3::new(xz.x, y, xz.z),
            cam_pitch: pitch * push,
            cam_roll: roll * push,
            head: Vector3::new(-0.04 * push, -0.08 * push, 0.0),
            gun_drop: 0.6 * bell(t, 0.0, 0.2, 0.7, 1.0),
            hand: if self.plant { bell(t, 0.04, 0.16, 0.66, 0.84) } else { 0.0 },
        }
    }

    fn climb(&self) -> Pose {
        let t = self.t;
        let top = self.edge.y;
        let hang_y = self.start.y.max(top - 1.72);
        let wall = self.edge - self.inward * (HALF + 0.04);
        let (xz, y);
        if t < 0.22 {
            // jump and grab
            let k = smoothstep(0.0, 0.22, t);
            xz = vec3_lerp(self.start, wall, k);
            y = f32_lerp(self.start.y, hang_y + 0.07, k);
        } else if t < 0.42 {
            // hang: the weight settles onto the arm
            xz = wall;
            y = f32_lerp(hang_y + 0.07, hang_y, smoothstep(0.22, 0.42, t));
        } else if t < 0.82 {
            // pull up
            let k = smoothstep(0.42, 0.82, t);
            xz = vec3_lerp(wall, self.edge - self.inward * (HALF - 0.08), k);
            y = f32_lerp(hang_y, top + 0.06, k);
        } else {
            // and over
            let k = smoothstep(0.82, 1.0, t);
            xz = vec3_lerp(self.edge - self.inward * (HALF - 0.08), self.end, k);
            y = f32_lerp(top + 0.06, top, k);
        }
        let hang = bell(t, 0.08, 0.25, 0.42, 0.6);
        let pull = bell(t, 0.5, 0.78, 0.88, 1.0);
        Pose {
            feet: Vector3::new(xz.x, y, xz.z),
            cam_pitch: 9.0 * hang - 16.0 * pull,
            cam_roll: -5.0 * hang + 2.5 * pull,
            head: Vector3::new(-0.06 * hang - 0.03 * pull, -0.06 * pull, 0.0),
            gun_drop: bell(t, 0.0, 0.14, 0.86, 1.0),
            hand: bell(t, 0.07, 0.14, 0.84, 0.95),
        }
    }
}
