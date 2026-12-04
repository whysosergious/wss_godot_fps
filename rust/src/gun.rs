use godot::classes::{light_3d, INode3D, Node3D, OmniLight3D};
use godot::prelude::*;

use crate::audio;
use crate::bullet::{make_glow_mesh, Bullet, BulletParams};
use crate::fx::Dust;
use godot::classes::{AudioStream, AudioStreamPlayer};
use crate::helpers::{damp, spring_step};

/// Six-shot revolver: spawns physical bullets, kicks, flashes, spins the cylinder.
/// Camera recoil lives in the Player.
#[derive(GodotClass)]
#[class(base=Node3D)]
pub struct Gun {
    base: Base<Node3D>,

    // ── ballistics ──────────────────────────────────────────────
    /// Muzzle velocity in m/s. Low enough to see the bullet fly; real .357 is ~400.
    #[export]
    bullet_speed: f32,
    #[export]
    bullet_gravity: f32,
    #[export]
    bullet_impulse: f32,
    #[export]
    bullet_lifetime: f32,
    #[export]
    tracer_length: f32,
    #[export]
    tracer_color: Color,
    /// Small moving light on each bullet so it lights up walls as it passes. 0 = off.
    #[export]
    bullet_light_energy: f32,

    // ── revolver ────────────────────────────────────────────────
    #[export]
    capacity: i32,
    #[export]
    reload_time: f32,
    ammo: i32,
    reload_timer: f32,
    cylinder: Option<Gd<Node3D>>,
    /// Damage per round (drones have 100 health).
    #[export]
    damage: f32,
    /// Swing-out arm carrying the cylinder (pivots along the barrel axis, out to the left).
    crane: Option<Gd<Node3D>>,
    crane_open: f32,
    /// How far the cylinder swings out for a reload (degrees).
    #[export]
    crane_swing_degrees: f32,
    cylinder_angle: f32,
    cylinder_target: f32,

    // ── visual kick ─────────────────────────────────────────────
    #[export]
    kick_back: f32,
    #[export]
    kick_rot_degrees: f32,
    #[export]
    kick_stiffness: f32,
    #[export]
    kick_damping: f32,

    // ── muzzle flash ────────────────────────────────────────────
    /// Used if the model has no "Muzzle" node.
    #[export]
    muzzle_offset: Vector3,
    #[export]
    flash_energy: f32,
    #[export]
    flash_range: f32,
    #[export]
    flash_color: Color,

    muzzle: Option<Gd<Node3D>>,
    base_transform: Transform3D,
    kick: f32,
    kick_vel: f32,
    roll: f32,
    reload_pose: f32,
    flash: Option<Gd<OmniLight3D>>,
    flash_t: f32,
    bullet_params: Option<BulletParams>,
    shot_sounds: Vec<Gd<AudioStream>>,
    click_sound: Option<Gd<AudioStream>>,
    audio: Option<Gd<AudioStreamPlayer>>,
    shot_index: usize,
}

#[godot_api]
impl INode3D for Gun {
    fn init(base: Base<Node3D>) -> Self {
        Self {
            base,
            bullet_speed: 140.0,
            bullet_gravity: 9.8,
            bullet_impulse: 9.0,
            bullet_lifetime: 3.0,
            tracer_length: 1.2,
            tracer_color: Color::from_rgb(1.0, 0.7, 0.35),
            bullet_light_energy: 0.6,

            capacity: 6,
            reload_time: 2.2,
            ammo: 6,
            reload_timer: 0.0,
            cylinder: None,
            damage: 38.0,
            crane: None,
            crane_open: 0.0,
            crane_swing_degrees: 78.0,
            cylinder_angle: 0.0,
            cylinder_target: 0.0,

            kick_back: 0.06,
            kick_rot_degrees: 12.0,
            kick_stiffness: 150.0,
            kick_damping: 0.35,

            muzzle_offset: Vector3::new(0.0, 0.047, -0.2),
            flash_energy: 9.0,
            flash_range: 6.0,
            flash_color: Color::from_rgb(1.0, 0.72, 0.4),

            muzzle: None,
            base_transform: Transform3D::IDENTITY,
            kick: 0.0,
            kick_vel: 0.0,
            roll: 0.0,
            reload_pose: 0.0,
            flash: None,
            flash_t: 0.0,
            bullet_params: None,
            shot_sounds: Vec::new(),
            click_sound: None,
            audio: None,
            shot_index: 0,
        }
    }

    fn ready(&mut self) {
        crate::dev::register(&mut self.to_gd().upcast(), None, &[]);
        self.base_transform = self.base().get_transform();
        self.ammo = self.capacity;

        self.muzzle = self
            .base()
            .find_child_ex("Muzzle")
            .owned(false)
            .done()
            .and_then(|n| n.try_cast::<Node3D>().ok());
        self.cylinder = self
            .base()
            .find_child_ex("Cylinder")
            .owned(false)
            .done()
            .and_then(|n| n.try_cast::<Node3D>().ok());

        self.crane = self
            .base()
            .find_child_ex("Crane")
            .owned(false)
            .done()
            .and_then(|n| n.try_cast::<Node3D>().ok());

        let mut light = OmniLight3D::new_alloc();
        light.set_name("MuzzleFlash");
        light.set_color(self.flash_color);
        light.set_param(light_3d::Param::RANGE, self.flash_range);
        light.set_param(light_3d::Param::ENERGY, 0.0);
        light.set_shadow(false);
        light.set_visible(false);
        self.base_mut().add_child(&light);
        if let Some(muzzle) = self.muzzle.as_ref() {
            light.set_global_position(muzzle.get_global_position());
        } else {
            light.set_position(self.muzzle_offset);
        }
        self.flash = Some(light);

        // Synthesised until there are real recordings; a few variants so shots don't repeat.
        self.shot_sounds = (0..3).map(|i| audio::gunshot(9001 + i * 31).upcast()).collect();
        self.click_sound = Some(audio::dry_click().upcast());
        let mut player = AudioStreamPlayer::new_alloc();
        player.set_max_polyphony(4);
        player.set_volume_db(-2.0);
        self.base_mut().add_child(&player);
        self.audio = Some(player);

        self.bullet_params = Some(BulletParams {
            speed: self.bullet_speed,
            gravity: self.bullet_gravity,
            impulse: self.bullet_impulse,
            lifetime: self.bullet_lifetime,
            tracer_mesh: make_glow_mesh(Vector3::new(0.008, 0.008, 1.0), self.tracer_color, 6.0),
            tracer_max_length: self.tracer_length,
            light_color: self.tracer_color,
            light_energy: self.bullet_light_energy,
            spark_mesh: make_glow_mesh(Vector3::new(0.01, 0.01, 0.04), self.tracer_color, 8.0),
            damage: self.damage,
            hostile: false,
        });
    }

    fn physics_process(&mut self, delta: f64) {
        let dt = delta as f32;

        if self.reload_timer > 0.0 {
            self.reload_timer -= dt;
            // spin the cylinder once it has swung out
            if self.crane_open > 0.8 {
                self.cylinder_target += 720.0 * dt;
            }
            if self.reload_timer <= 0.0 {
                self.reload_timer = 0.0;
                self.ammo = self.capacity;
                self.cylinder_target = (self.cylinder_target / 60.0).round() * 60.0;
            }
        }
        // crane: flicked open as the reload starts, snapped shut just before it ends
        let open = if self.reload_timer > 0.35 && self.reload_timer < self.reload_time - 0.12 { 1.0 } else { 0.0 };
        self.crane_open = damp(self.crane_open, open, if open > 0.5 { 14.0 } else { 22.0 }, dt);
        let swing = self.crane_open * self.crane_swing_degrees;
        if let Some(crane) = self.crane.as_mut() {
            let mut r = crane.get_rotation();
            r.z = swing.to_radians();
            crane.set_rotation(r);
        }
        let reloading = if self.reload_timer > 0.15 { 1.0 } else { 0.0 };
        self.reload_pose = damp(self.reload_pose, reloading, 9.0, dt);

        self.cylinder_angle = damp(self.cylinder_angle, self.cylinder_target, 25.0, dt);
        let cyl = self.cylinder_angle;
        if let Some(cylinder) = self.cylinder.as_mut() {
            let mut r = cylinder.get_rotation();
            r.z = cyl.to_radians();
            cylinder.set_rotation(r);
        }

        spring_step(
            &mut self.kick,
            &mut self.kick_vel,
            0.0,
            self.kick_stiffness,
            self.kick_damping,
            dt,
        );
        self.roll *= (-10.0 * dt).exp();

        // Gun points down -Z: slide back along +Z, muzzle up around +X.
        // Reload pose: drop and cant the gun to the left.
        let pose = self.reload_pose;
        let offset = Transform3D::new(
            Basis::from_euler(
                EulerOrder::YXZ,
                Vector3::new(
                    (self.kick * self.kick_rot_degrees + pose * 25.0).to_radians(),
                    (pose * 15.0).to_radians(),
                    (self.roll + pose * 50.0).to_radians(),
                ),
            ),
            Vector3::new(-0.03 * pose, -0.06 * pose, self.kick * self.kick_back),
        );
        let t = self.base_transform * offset;
        self.base_mut().set_transform(t);

        if self.flash_t > 0.0 {
            self.flash_t = (self.flash_t - dt * 20.0).max(0.0);
            let energy = self.flash_energy * self.flash_t * self.flash_t;
            if let Some(light) = self.flash.as_mut() {
                light.set_param(light_3d::Param::ENERGY, energy);
                light.set_visible(self.flash_t > 0.0);
            }
        }
    }
}

impl Gun {
    /// 0..1, how far into the reload pose the gun is.
    pub fn reload_pose(&self) -> f32 {
        self.reload_pose
    }

    pub fn can_fire(&self) -> bool {
        self.ammo > 0 && self.reload_timer <= 0.0
    }

    /// Fires a bullet from the muzzle toward `target` (the crosshair hit point).
    /// `sweep_origin` is the camera: the bullet's first collision sweep starts there.
    pub fn fire(
        &mut self,
        target: Vector3,
        fallback_dir: Vector3,
        sweep_origin: Vector3,
        shooter: Rid,
    ) -> bool {
        if !self.can_fire() {
            // dry fire: tiny twitch so it doesn't feel dead
            self.kick_vel += 4.0;
            if let (Some(p), Some(s)) = (self.audio.as_mut(), self.click_sound.as_ref()) {
                p.set_stream(s);
                p.set_pitch_scale(1.0);
                p.play();
            }
            return false;
        }
        self.ammo -= 1;
        self.cylinder_target += 60.0;

        let muzzle = match self.muzzle.as_ref() {
            Some(m) => m.get_global_position(),
            None => self.base().get_global_transform() * self.muzzle_offset,
        };
        // Converge on the crosshair point; if it's too close, just fire along the aim.
        let dir = if target.distance_to(muzzle) > 1.0 {
            (target - muzzle).normalized()
        } else {
            fallback_dir
        };

        if let (Some(params), Some(mut parent)) = (
            self.bullet_params.as_ref(),
            self.base()
                .get_tree()
                .and_then(|t| t.get_current_scene()),
        ) {
            Bullet::spawn(&mut parent, params, muzzle, sweep_origin, dir, shooter);
        }
        if let Some(mut dust) = Dust::find(&self.base().clone().upcast()) {
            dust.bind_mut().on_shot(muzzle, dir);
        }
        if !self.shot_sounds.is_empty() {
            let s = self.shot_sounds[self.shot_index % self.shot_sounds.len()].clone();
            self.shot_index += 1;
            if let Some(p) = self.audio.as_mut() {
                p.set_stream(&s);
                p.set_pitch_scale(0.94 + 0.12 * godot::global::randf() as f32);
                p.play();
            }
        }

        self.kick = 1.0;
        self.kick_vel = 0.0;
        self.roll = godot::global::randf_range(-6.0, 6.0) as f32;
        self.flash_t = 1.0;
        if let Some(light) = self.flash.as_mut() {
            light.set_visible(true);
        }
        true
    }

    pub fn reload(&mut self) {
        if self.reload_timer <= 0.0 && self.ammo < self.capacity {
            self.reload_timer = self.reload_time;
        }
    }
}
