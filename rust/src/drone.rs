//! Enemy combat drone: a quad-ducted hover drone that patrols, spots the player,
//! strafes at range and fires telegraphed bursts of real (dodgeable) rounds.
//!
//! Everything is animated procedurally on the physics tick (smooth with physics
//! interpolation): the hull leans into its acceleration and bobs, rotors spin with
//! thrust, the gun pod tracks its target and recoils, the eye glows by state. A
//! non-fatal hit knocks it off its line and sets it wobbling on a spring while it
//! stabilises; a fatal one blows it apart into a tumbling, smoking physics wreck.
//!
//! The model (`assets/enemies/drone.glb`, built by `tools/blender/drone.py`) has the
//! moving parts as separate nodes: Eye, Rotor0..3, Gun (+ Muzzle).

use godot::classes::{
    base_material_3d, character_body_3d::MotionMode, cpu_particles_3d, light_3d, AudioStream,
    AudioStreamPlayer3D, BoxShape3D, CharacterBody3D, CollisionShape3D, CpuParticles3D,
    ICharacterBody3D, INode3D, Material, MeshInstance3D, Node, Node3D, OmniLight3D, PackedScene,
    PhysicsRayQueryParameters3D, QuadMesh, RigidBody3D, SphereMesh, SphereShape3D, SpotLight3D,
    StandardMaterial3D,
};
use godot::prelude::*;

use crate::bullet::{make_glow_mesh, Bullet, BulletParams};
use crate::helpers::{damp, f32_lerp, smoothstep, spring_step};

const MODEL: &str = "res://assets/enemies/drone.glb";
/// The model is built at real quadcopter size; scaled up so it reads at fighting range.
const SCALE: f32 = 1.8;

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Patrol,
    Combat,
}

#[derive(GodotClass)]
#[class(base=CharacterBody3D)]
pub struct Drone {
    base: Base<CharacterBody3D>,

    // ── tuning ──────────────────────────────────────────────────
    #[export]
    max_health: f32,
    /// Height it holds above whatever floor is under it (m).
    #[export]
    hover_height: f32,
    #[export]
    patrol_radius: f32,
    #[export]
    patrol_speed: f32,
    /// Spots the player within this range with a clear line of sight (m).
    #[export]
    sight_range: f32,
    /// Distance it tries to keep from the player while fighting (m).
    #[export]
    preferred_range: f32,
    #[export]
    combat_speed: f32,
    #[export]
    acceleration: f32,
    /// Seconds between bursts.
    #[export]
    fire_interval: f32,
    #[export]
    burst_count: i32,
    #[export]
    burst_gap: f32,
    /// Telegraph before each burst: the eye flares red and the gun whines up (s).
    #[export]
    charge_time: f32,
    /// Random cone the rounds leave in (degrees): enough to miss, and to whiz past.
    #[export]
    spread_degrees: f32,
    #[export]
    bullet_speed: f32,
    #[export]
    bullet_damage: f32,

    // ── state ───────────────────────────────────────────────────
    health: f32,
    state: State,
    home: Vector3,
    wander: Vector3,
    wander_t: f32,
    player: Option<Gd<CharacterBody3D>>,
    player_head: Option<Gd<Node3D>>,
    sees: bool,
    look_t: f32,
    last_seen: Vector3,
    lost_t: f32,
    strafe: f32,
    strafe_t: f32,
    fire_t: f32,
    charge: f32,
    burst_left: i32,
    burst_t: f32,
    stun: f32,
    floor_y: f32,
    thrust: f32,

    // ── animation ───────────────────────────────────────────────
    model: Option<Gd<Node3D>>,
    rotors: Vec<Gd<Node3D>>,
    rotor_angle: f32,
    gun: Option<Gd<Node3D>>,
    muzzle: Option<Gd<Node3D>>,
    gun_pitch: f32,
    gun_kick: f32,
    eye_mats: Vec<Gd<StandardMaterial3D>>,
    eye_light: Option<Gd<OmniLight3D>>,
    muzzle_light: Option<Gd<OmniLight3D>>,
    muzzle_flash: f32,
    eye_flash: f32,
    eye_color: Color,
    eye_energy: f32,
    tilt: Vector2,
    /// Hit wobble (pitch, yaw, roll degrees) on an underdamped spring.
    wobble: Vector3,
    wobble_vel: Vector3,
    yaw: f32,
    time: f32,

    // ── audio / fx ──────────────────────────────────────────────
    hum: Option<Gd<AudioStreamPlayer3D>>,
    voice: Option<Gd<AudioStreamPlayer3D>>,
    gun_audio: Option<Gd<AudioStreamPlayer3D>>,
    shot_sounds: Vec<Gd<AudioStream>>,
    hit_sounds: Vec<Gd<AudioStream>>,
    charge_sound: Option<Gd<AudioStream>>,
    bullets: Option<BulletParams>,
    spark_mesh: Option<Gd<godot::classes::Mesh>>,
}

#[godot_api]
impl ICharacterBody3D for Drone {
    fn init(base: Base<CharacterBody3D>) -> Self {
        Self {
            base,
            max_health: 100.0,
            hover_height: 2.4,
            patrol_radius: 3.0,
            patrol_speed: 1.3,
            sight_range: 28.0,
            preferred_range: 7.5,
            combat_speed: 3.4,
            acceleration: 7.0,
            fire_interval: 2.3,
            burst_count: 3,
            burst_gap: 0.14,
            charge_time: 0.55,
            spread_degrees: 3.6,
            bullet_speed: 34.0,
            bullet_damage: 9.0,
            health: 100.0,
            state: State::Patrol,
            home: Vector3::ZERO,
            wander: Vector3::ZERO,
            wander_t: 0.0,
            player: None,
            player_head: None,
            sees: false,
            look_t: 0.0,
            last_seen: Vector3::ZERO,
            lost_t: 0.0,
            strafe: 1.0,
            strafe_t: 2.0,
            fire_t: 1.5,
            charge: -1.0,
            burst_left: 0,
            burst_t: 0.0,
            stun: 0.0,
            floor_y: 0.0,
            thrust: 0.0,
            model: None,
            rotors: Vec::new(),
            rotor_angle: 0.0,
            gun: None,
            muzzle: None,
            gun_pitch: 0.0,
            gun_kick: 0.0,
            eye_mats: Vec::new(),
            eye_light: None,
            muzzle_light: None,
            muzzle_flash: 0.0,
            eye_flash: 0.0,
            eye_color: Color::from_rgb(0.2, 0.8, 1.0),
            eye_energy: 2.0,
            tilt: Vector2::ZERO,
            wobble: Vector3::ZERO,
            wobble_vel: Vector3::ZERO,
            yaw: 0.0,
            time: 0.0,
            hum: None,
            voice: None,
            gun_audio: None,
            shot_sounds: Vec::new(),
            hit_sounds: Vec::new(),
            charge_sound: None,
            bullets: None,
            spark_mesh: None,
        }
    }

    fn ready(&mut self) {
        crate::dev::register(&mut self.to_gd().upcast(), Some("Drone"), &[]);
        self.health = self.max_health;
        self.home = self.base().get_global_position();
        self.wander = self.home;
        self.yaw = self.base().get_rotation().y;
        self.time = godot::global::randf_range(0.0, 10.0) as f32;
        self.base_mut().set_motion_mode(MotionMode::FLOATING);

        // body collision: covers hull + ducts so rounds can't slip between them
        let mut shape = BoxShape3D::new_gd();
        shape.set_size(Vector3::new(0.86, 0.28, 0.62) * SCALE);
        let mut col = CollisionShape3D::new_alloc();
        col.set_shape(&shape);
        self.base_mut().add_child(&col);

        if let Ok(scene) = try_load::<PackedScene>(MODEL) {
            if let Some(model) = scene.instantiate() {
                let mut model = model.cast::<Node3D>();
                model.set_name("Model");
                model.set_scale(Vector3::ONE * SCALE);
                self.base_mut().add_child(&model);
                let find = |n: &str| model.find_child_ex(n).owned(false).done().and_then(|c| c.try_cast::<Node3D>().ok());
                self.rotors = (0..4).filter_map(|i| find(&format!("Rotor{i}"))).collect();
                self.gun = find("Gun");
                self.muzzle = find("Muzzle");
                if let Some(eye) = find("Eye").and_then(|e| e.try_cast::<MeshInstance3D>().ok()) {
                    self.eye_mats = own_emissive_materials(eye);
                }
                self.model = Some(model);
            }
        } else {
            godot_warn!("drone model missing: {MODEL}");
        }

        let mut eye_light = OmniLight3D::new_alloc();
        eye_light.set_param(light_3d::Param::RANGE, 3.5);
        eye_light.set_shadow(false);
        eye_light.set_position(Vector3::new(0.0, 0.0, -0.34));
        if let Some(m) = self.model.as_mut() {
            m.add_child(&eye_light);
        }
        self.eye_light = Some(eye_light);
        // soft fill near the hull: the room is baked, so without it a moving
        // drone only gets the dim ambient and reads as a silhouette
        let mut fill = OmniLight3D::new_alloc();
        fill.set_color(Color::from_rgb(0.75, 0.8, 0.9));
        fill.set_param(light_3d::Param::RANGE, 1.8);
        fill.set_param(light_3d::Param::ENERGY, 0.6);
        fill.set_param(light_3d::Param::ATTENUATION, 2.0);
        fill.set_shadow(false);
        // below and ahead: you mostly see it from underneath, looking up
        fill.set_position(Vector3::new(0.2, -0.55, -0.55));
        if let Some(m) = self.model.as_mut() {
            m.add_child(&fill);
        }
        // searchlight under the gun: sweeps the floor on patrol, follows the aim in a fight
        let mut search = SpotLight3D::new_alloc();
        search.set_color(Color::from_rgb(1.0, 0.92, 0.8));
        search.set_param(light_3d::Param::RANGE, 16.0);
        search.set_param(light_3d::Param::ENERGY, 3.0);
        search.set_param(light_3d::Param::SPOT_ANGLE, 16.0);
        search.set_param(light_3d::Param::SPOT_ATTENUATION, 0.8);
        search.set_shadow(false);
        search.set_position(Vector3::new(0.0, 0.0, -0.1));
        if let Some(g) = self.gun.as_mut() {
            g.add_child(&search);
        }
        let mut ml = OmniLight3D::new_alloc();
        ml.set_color(Color::from_rgb(1.0, 0.35, 0.2));
        ml.set_param(light_3d::Param::RANGE, 4.0);
        ml.set_param(light_3d::Param::ENERGY, 0.0);
        ml.set_shadow(false);
        if let Some(m) = self.muzzle.as_mut() {
            m.add_child(&ml);
        }
        self.muzzle_light = Some(ml);

        // audio: a looping rotor hum, a voice for clanks / charge, the gun
        let mk = |db: f32, unit: f32| {
            let mut a = AudioStreamPlayer3D::new_alloc();
            a.set_volume_db(db);
            a.set_unit_size(unit);
            a.set_max_distance(40.0);
            a
        };
        let mut hum = mk(-6.0, 2.5);
        hum.set_stream(&crate::audio::drone_hum());
        hum.set_autoplay(true);
        self.base_mut().add_child(&hum);
        self.hum = Some(hum);
        let voice = mk(0.0, 4.0);
        self.base_mut().add_child(&voice);
        self.voice = Some(voice);
        let gun_audio = mk(2.0, 6.0);
        self.base_mut().add_child(&gun_audio);
        self.gun_audio = Some(gun_audio);
        let seed = self.base().instance_id().to_i64() as u32;
        self.shot_sounds = (0..3).map(|i| crate::audio::drone_shot(seed + i * 7).upcast()).collect();
        self.hit_sounds = (0..3).map(|i| crate::audio::metal_hit(seed + 101 + i * 13).upcast()).collect();
        self.charge_sound = Some(crate::audio::drone_charge().upcast());

        let tracer = Color::from_rgb(1.0, 0.25, 0.12);
        let spark = make_glow_mesh(Vector3::new(0.012, 0.012, 0.05), Color::from_rgb(1.0, 0.6, 0.25), 8.0);
        self.spark_mesh = Some(spark.clone());
        self.bullets = Some(BulletParams {
            speed: self.bullet_speed,
            gravity: 0.0,
            impulse: 2.0,
            lifetime: 3.0,
            tracer_mesh: make_glow_mesh(Vector3::new(0.016, 0.016, 1.0), tracer, 7.0),
            tracer_max_length: 2.4,
            light_color: tracer,
            light_energy: 1.4,
            spark_mesh: spark,
            damage: self.bullet_damage,
            hostile: true,
        });
    }

    fn physics_process(&mut self, delta: f64) {
        let dt = delta as f32;
        self.time += dt;
        if self.player.is_none() {
            self.player = self
                .base()
                .get_tree()
                .and_then(|mut t| t.get_first_node_in_group("player"))
                .and_then(|p| p.try_cast::<CharacterBody3D>().ok());
            self.player_head = self.player.as_ref().and_then(|p| p.try_get_node_as::<Node3D>("Head/Camera"));
        }
        self.perceive(dt);
        let desired = self.steer(dt);
        self.fly(desired, dt);
        self.combat(dt);
        self.animate(dt);
    }
}

#[godot_api]
impl Drone {
    /// A round hit the drone: knock it off its line, set it wobbling, flash, clank.
    #[func]
    fn take_hit(&mut self, damage: f32, point: Vector3, dir: Vector3) {
        if self.health <= 0.0 {
            return;
        }
        self.health -= damage;
        let dir = dir.normalized_or_zero();
        let k = (damage / 38.0).clamp(0.3, 2.0);

        // shove + spin: an off-centre hit twists it about the axis (offset × dir)
        let xf = self.base().get_global_transform();
        let offset = point - xf.origin;
        let axis = xf.basis.transposed() * offset.cross(dir);
        self.wobble_vel += Vector3::new(axis.x, axis.y, axis.z) * 900.0 * k
            + Vector3::new(
                godot::global::randf_range(-60.0, 60.0) as f32,
                godot::global::randf_range(-40.0, 40.0) as f32,
                godot::global::randf_range(-60.0, 60.0) as f32,
            ) * k;
        let mut v = self.base().get_velocity();
        v += Vector3::new(dir.x, 0.0, dir.z) * 2.6 * k + Vector3::UP * 0.4 * k;
        self.base_mut().set_velocity(v);

        // a hit spoils the shot and rattles it for a moment; it now knows where you are
        self.eye_flash = 1.0;
        self.stun = 0.45;
        self.charge = -1.0;
        self.burst_left = 0;
        self.fire_t = self.fire_t.max(0.8);
        self.state = State::Combat;
        if let Some(p) = self.player.as_ref() {
            self.last_seen = p.get_global_position();
        }
        self.strafe = -self.strafe;
        self.play_voice_hit();
        self.hit_sparks(point, -dir);

        if self.health <= 0.0 {
            self.die(dir);
        }
    }
}

impl Drone {
    fn ray(&self, from: Vector3, to: Vector3) -> Option<(Vector3, Gd<Object>)> {
        let mut q = PhysicsRayQueryParameters3D::create(from, to)?;
        let mut ex = Array::new();
        ex.push(self.base().get_rid());
        q.set_exclude(&ex);
        let mut space = self.base().get_world_3d()?.get_direct_space_state()?;
        let hit = space.intersect_ray(&q);
        let pos = hit.get("position")?.try_to::<Vector3>().ok()?;
        let col = hit.get("collider")?.try_to::<Gd<Object>>().ok()?;
        Some((pos, col))
    }

    fn eye_pos(&self) -> Vector3 {
        self.base().get_global_transform() * Vector3::new(0.0, 0.0, -0.3 * SCALE)
    }

    /// Line of sight to the player's head, a few times a second.
    fn perceive(&mut self, dt: f32) {
        self.look_t -= dt;
        if self.look_t > 0.0 {
            if !self.sees {
                self.lost_t += dt;
            }
            return;
        }
        self.look_t = 0.12;
        let (Some(player), Some(head)) = (self.player.clone(), self.player_head.clone()) else { return };
        let target = head.get_global_position() - Vector3::UP * 0.25;
        let eye = self.eye_pos();
        let dead = player.clone().call("health_frac", &[]).try_to::<f32>().map(|h| h <= 0.0).unwrap_or(false);
        let in_range = eye.distance_to(target) < self.sight_range;
        let clear = in_range
            && match self.ray(eye, target) {
                None => true,
                Some((_, c)) => c.instance_id() == player.instance_id(),
            };
        self.sees = clear && !dead;
        if self.sees {
            self.last_seen = player.get_global_position();
            self.lost_t = 0.0;
            self.state = State::Combat;
        } else {
            self.lost_t += 0.12;
            if self.state == State::Combat && self.lost_t > 7.0 {
                self.state = State::Patrol;
            }
        }
    }

    /// Where it wants to go this tick (velocity).
    fn steer(&mut self, dt: f32) -> Vector3 {
        let pos = self.base().get_global_position();
        // keep station above the floor below
        if let Some((p, _)) = self.ray(pos, pos - Vector3::UP * 12.0) {
            self.floor_y = p.y;
        }
        let hover = self.floor_y + self.hover_height + 0.12 * (self.time * 1.3).sin();
        let mut flat = match self.state {
            State::Patrol => {
                self.wander_t -= dt;
                let to = Vector3::new(self.wander.x - pos.x, 0.0, self.wander.z - pos.z);
                if self.wander_t <= 0.0 || to.length() < 0.4 {
                    let a = godot::global::randf_range(0.0, std::f64::consts::TAU) as f32;
                    let r = godot::global::randf_range(0.3, 1.0) as f32 * self.patrol_radius;
                    self.wander = self.home + Vector3::new(a.cos() * r, 0.0, a.sin() * r);
                    self.wander_t = godot::global::randf_range(3.0, 5.5) as f32;
                }
                // arrive: slow down as it gets there
                let d = to.length();
                to.normalized_or_zero() * self.patrol_speed * smoothstep(0.0, 1.2, d)
            }
            State::Combat => {
                let goal = if self.sees {
                    self.player.as_ref().map(|p| p.get_global_position()).unwrap_or(self.last_seen)
                } else {
                    self.last_seen
                };
                let to = Vector3::new(goal.x - pos.x, 0.0, goal.z - pos.z);
                let d = to.length();
                let dir = to.normalized_or_zero();
                if self.sees {
                    // hold range, circle the player, change direction every few seconds
                    self.strafe_t -= dt;
                    if self.strafe_t <= 0.0 {
                        self.strafe = if godot::global::randf() < 0.5 { -1.0 } else { 1.0 };
                        self.strafe_t = godot::global::randf_range(1.8, 3.8) as f32;
                    }
                    let side = Vector3::UP.cross(dir) * self.strafe;
                    // don't strafe into walls
                    if self.ray(pos, pos + side * 1.4).is_some() {
                        self.strafe = -self.strafe;
                        self.strafe_t = 1.5;
                    }
                    let radial = ((d - self.preferred_range) * 0.7).clamp(-1.0, 1.0);
                    let slow = if self.charge > 0.0 || self.burst_left > 0 { 0.45 } else { 1.0 };
                    (dir * radial + side * 0.75 * slow).limit_length(Some(1.0)) * self.combat_speed
                } else {
                    // go and look where it last saw you
                    dir * self.combat_speed * 0.8 * smoothstep(0.3, 2.0, d)
                }
            }
        };
        if self.stun > 0.0 {
            flat *= 0.3;
        }
        Vector3::new(flat.x, ((hover - pos.y) * 2.2).clamp(-2.0, 2.0), flat.z)
    }

    fn fly(&mut self, desired: Vector3, dt: f32) {
        let mut v = self.base().get_velocity();
        let before = v;
        v = v.move_toward(desired, self.acceleration * dt);
        // light air drag so knock-backs die away
        v *= (-0.6 * dt).exp();
        self.base_mut().set_velocity(v);
        self.base_mut().move_and_slide();
        let accel = (v - before) / dt.max(1e-4);
        self.thrust = damp(self.thrust, (accel.length() / self.acceleration).min(1.5), 6.0, dt);

        // turn to face: the player in a fight, the way it's flying on patrol
        let pos = self.base().get_global_position();
        let look = match (self.state, self.player.as_ref()) {
            (State::Combat, Some(p)) if self.sees => p.get_global_position() - pos,
            (State::Combat, _) => self.last_seen - pos,
            _ => Vector3::new(v.x, 0.0, v.z),
        };
        if Vector3::new(look.x, 0.0, look.z).length() > 0.2 {
            let target = (-look.x).atan2(-look.z);
            let mut d = target - self.yaw;
            while d > std::f32::consts::PI {
                d -= std::f32::consts::TAU;
            }
            while d < -std::f32::consts::PI {
                d += std::f32::consts::TAU;
            }
            let rate = if self.state == State::Combat { 3.5 } else { 1.8 };
            self.yaw += d * (1.0 - (-rate * dt).exp());
        }
        let yaw = self.yaw;
        self.base_mut().set_rotation(Vector3::new(0.0, yaw, 0.0));
    }

    fn combat(&mut self, dt: f32) {
        self.stun = (self.stun - dt).max(0.0);
        let engaged = self.state == State::Combat && self.sees && self.stun <= 0.0;
        if !engaged {
            if self.charge > 0.0 {
                self.charge = -1.0;
            }
            self.burst_left = 0;
            self.fire_t = self.fire_t.max(0.6);
            return;
        }
        if self.burst_left > 0 {
            self.burst_t -= dt;
            if self.burst_t <= 0.0 {
                self.shoot();
                self.burst_left -= 1;
                self.burst_t = self.burst_gap;
                if self.burst_left == 0 {
                    self.fire_t = self.fire_interval * godot::global::randf_range(0.8, 1.25) as f32;
                }
            }
            return;
        }
        if self.charge > 0.0 {
            self.charge -= dt;
            if self.charge <= 0.0 {
                self.charge = -1.0;
                self.burst_left = self.burst_count;
                self.burst_t = 0.0;
            }
            return;
        }
        self.fire_t -= dt;
        if self.fire_t <= 0.0 {
            self.charge = self.charge_time;
            if let (Some(v), Some(s)) = (self.voice.as_mut(), self.charge_sound.as_ref()) {
                v.set_stream(s);
                v.set_pitch_scale(1.0);
                v.play();
            }
        }
    }

    fn shoot(&mut self) {
        let (Some(player), Some(params)) = (self.player.clone(), self.bullets.clone()) else { return };
        let muzzle = self
            .muzzle
            .as_ref()
            .map(|m| m.get_global_position())
            .unwrap_or_else(|| self.eye_pos());
        // aim at the chest with a touch of lead, then scatter inside the cone
        let chest = player.get_global_position() + Vector3::UP * 1.2;
        let travel = muzzle.distance_to(chest) / self.bullet_speed.max(1.0);
        let aim = chest + player.get_velocity() * travel * 0.6;
        let dir = (aim - muzzle).normalized_or_zero();
        let side = dir.cross(Vector3::UP).normalized_or_zero();
        let up = side.cross(dir);
        let spread = self.spread_degrees.to_radians();
        let a = godot::global::randf_range(0.0, std::f64::consts::TAU) as f32;
        let r = (godot::global::randf() as f32).sqrt() * spread;
        let dir = (dir + (side * a.cos() + up * a.sin()) * r.tan()).normalized();
        if let Some(mut scene) = self.base().get_tree().and_then(|t| t.get_current_scene()) {
            Bullet::spawn(&mut scene, &params, muzzle, muzzle, dir, self.base().get_rid());
        }
        self.gun_kick = 1.0;
        self.muzzle_flash = 1.0;
        self.wobble_vel += Vector3::new(55.0, 0.0, godot::global::randf_range(-20.0, 20.0) as f32);
        if !self.shot_sounds.is_empty() {
            let i = (godot::global::randi() as usize) % self.shot_sounds.len();
            let s = self.shot_sounds[i].clone();
            if let Some(g) = self.gun_audio.as_mut() {
                g.set_stream(&s);
                g.set_pitch_scale(0.95 + 0.1 * godot::global::randf() as f32);
                g.play();
            }
        }
    }

    fn animate(&mut self, dt: f32) {
        // lean into acceleration like a real quad, plus a slow hover bob
        let xf = self.base().get_global_transform();
        let local_v = xf.basis.transposed() * self.base().get_velocity();
        let target = Vector2::new(local_v.z * 5.0, -local_v.x * 6.0);
        self.tilt = Vector2::new(damp(self.tilt.x, target.x, 4.0, dt), damp(self.tilt.y, target.y, 4.0, dt));
        let mut w = self.wobble;
        let mut wv = self.wobble_vel;
        spring_step(&mut w.x, &mut wv.x, 0.0, 55.0, 0.28, dt);
        spring_step(&mut w.y, &mut wv.y, 0.0, 40.0, 0.35, dt);
        spring_step(&mut w.z, &mut wv.z, 0.0, 55.0, 0.28, dt);
        self.wobble = w;
        self.wobble_vel = wv;
        let bob = Vector3::new(
            (self.time * 0.9).sin() * 0.015,
            (self.time * 1.7).sin() * 0.035,
            0.0,
        );
        let t = self.time;
        let idle_sway = Vector3::new((t * 1.1).sin() * 1.5, (t * 0.7).sin() * 2.0, (t * 1.3 + 1.0).sin() * 2.0);
        if let Some(m) = self.model.as_mut() {
            m.set_position(bob);
            m.set_rotation(Vector3::new(
                (self.tilt.x + w.x + idle_sway.x).to_radians(),
                (w.y + idle_sway.y).to_radians(),
                (self.tilt.y + w.z + idle_sway.z).to_radians(),
            ));
        }

        // rotors: fast, harder under thrust; neighbours counter-rotate
        let speed = 38.0 * (1.0 + 0.6 * self.thrust);
        self.rotor_angle += speed * dt;
        let ra = self.rotor_angle;
        for (i, r) in self.rotors.iter_mut().enumerate() {
            let sign = if i == 0 || i == 3 { 1.0 } else { -1.0 };
            r.set_rotation(Vector3::new(0.0, ra * sign + i as f32, 0.0));
        }
        if let Some(h) = self.hum.as_mut() {
            h.set_pitch_scale(0.92 + 0.22 * self.thrust + 0.03 * (t * 2.1).sin());
        }

        // gun pod pitches toward the player, recoils on each round
        let want = match (self.player_head.as_ref(), self.gun.as_ref(), self.state) {
            (Some(head), Some(gun), State::Combat) => {
                let to = head.get_global_position() - Vector3::UP * 0.45 - gun.get_global_position();
                let local = xf.basis.transposed() * to;
                local.y.atan2(-local.z).clamp(-1.1, 0.35)
            }
            // patrol: the searchlight sweeps the floor ahead
            _ => -0.5 + 0.18 * (self.time * 0.55).sin(),
        };
        self.gun_pitch = damp(self.gun_pitch, want, 6.0, dt);
        self.gun_kick *= (-14.0 * dt).exp();
        let (gp, gk) = (self.gun_pitch, self.gun_kick);
        if let Some(g) = self.gun.as_mut() {
            g.set_rotation(Vector3::new(gp + 0.12 * gk, 0.0, 0.0));
        }

        // eye: calm cyan on patrol, amber when it has you, flaring red while charging,
        // white flicker when hit
        let (mut color, mut energy) = match self.state {
            State::Patrol => (Color::from_rgb(0.15, 0.8, 1.0), 2.5),
            State::Combat => (Color::from_rgb(1.0, 0.42, 0.08), 3.5),
        };
        if self.charge > 0.0 {
            let k = 1.0 - self.charge / self.charge_time.max(0.01);
            color = Color::from_rgb(1.0, 0.1, 0.12);
            energy = 4.0 + 10.0 * k * k + 2.0 * (t * 40.0).sin().abs() * k;
        }
        self.eye_flash *= (-9.0 * dt).exp();
        if self.eye_flash > 0.05 {
            let flick = if (t * 55.0).sin() > 0.0 { 1.0 } else { 0.25 };
            color = color.lerp(Color::from_rgb(1.0, 1.0, 1.0), self.eye_flash as f64);
            energy *= f32_lerp(1.0, 2.5 * flick, self.eye_flash);
        }
        self.eye_color = self.eye_color.lerp(color, (1.0 - (-12.0 * dt).exp()) as f64);
        self.eye_energy = damp(self.eye_energy, energy, 12.0, dt);
        let (c, e) = (self.eye_color, self.eye_energy);
        for m in self.eye_mats.iter_mut() {
            m.set_emission(c);
            m.set_emission_energy_multiplier(e);
        }
        if let Some(l) = self.eye_light.as_mut() {
            l.set_color(c);
            l.set_param(light_3d::Param::ENERGY, e * 0.35);
        }
        self.muzzle_flash *= (-25.0 * dt).exp();
        let mf = self.muzzle_flash;
        if let Some(l) = self.muzzle_light.as_mut() {
            l.set_param(light_3d::Param::ENERGY, 9.0 * mf * mf);
        }
    }

    fn play_voice_hit(&mut self) {
        if self.hit_sounds.is_empty() {
            return;
        }
        let i = (godot::global::randi() as usize) % self.hit_sounds.len();
        let s = self.hit_sounds[i].clone();
        if let Some(v) = self.voice.as_mut() {
            v.set_stream(&s);
            v.set_pitch_scale(0.9 + 0.2 * godot::global::randf() as f32);
            v.play();
        }
    }

    /// Extra spray of hot sparks off the armour where a round landed.
    fn hit_sparks(&mut self, point: Vector3, out: Vector3) {
        let (Some(mesh), Some(mut scene)) = (self.spark_mesh.clone(), self.base().get_tree().and_then(|t| t.get_current_scene())) else {
            return;
        };
        let mut p = sparks(&mesh, 36, 0.5, 3.0, 9.0, 70.0);
        scene.add_child(&p);
        p.set_global_transform(Transform3D::new(Basis::looking_at(out, safe_up(out), false), point));
        p.set_emitting(true);
        let mut life = Lifetime::new_alloc();
        life.bind_mut().left = 1.2;
        p.add_child(&life);
    }

    /// Blow apart: flash, fireball, debris, and hand the model to a tumbling wreck.
    fn die(&mut self, dir: Vector3) {
        let xf = self.base().get_global_transform();
        let Some(mut scene) = self.base().get_tree().and_then(|t| t.get_current_scene()) else { return };
        Explosion::spawn(&mut scene, xf.origin, self.spark_mesh.clone());

        let mut wreck = RigidBody3D::new_alloc();
        wreck.set_name("DroneWreck");
        wreck.set_mass(7.0);
        wreck.set_angular_damp(0.4);
        let mut shape = SphereShape3D::new_gd();
        shape.set_radius(0.3 * SCALE);
        let mut col = CollisionShape3D::new_alloc();
        col.set_shape(&shape);
        wreck.add_child(&col);
        scene.add_child(&wreck);
        wreck.set_global_transform(xf);
        if let Some(mut model) = self.model.take() {
            let gxf = model.get_global_transform();
            model.reparent(&wreck);
            model.set_global_transform(gxf);
        }
        // eye goes dark
        for m in self.eye_mats.iter_mut() {
            m.set_emission_energy_multiplier(0.0);
        }
        if let Some(mut l) = self.eye_light.take() {
            l.set_visible(false);
        }
        let v = self.base().get_velocity();
        wreck.set_linear_velocity(v + Vector3::new(dir.x, 0.0, dir.z) * 3.5 + Vector3::UP * 2.2);
        let r = |a: f64| godot::global::randf_range(-a, a) as f32;
        wreck.set_angular_velocity(Vector3::new(r(7.0), r(9.0), r(7.0)));
        // trailing smoke + a crackle of sparks while it falls
        let mut smoke = smoke_trail();
        wreck.add_child(&smoke);
        smoke.set_emitting(true);
        if let Some(mesh) = self.spark_mesh.clone() {
            let mut crackle = sparks(&mesh, 14, 0.4, 1.0, 4.0, 180.0);
            crackle.set_one_shot(false);
            crackle.set_explosiveness_ratio(0.0);
            crackle.set_emitting(true);
            wreck.add_child(&crackle);
            let mut life = Lifetime::new_alloc();
            life.bind_mut().left = 2.5;
            life.bind_mut().stop_only = true;
            crackle.add_child(&life);
        }
        let mut stop = Lifetime::new_alloc();
        stop.bind_mut().left = 6.0;
        stop.bind_mut().stop_only = true;
        smoke.add_child(&stop);
        self.base_mut().queue_free();
    }
}

/// Takes the surface materials of a mesh that glow and gives this instance its own
/// copies, so the eye's colour can be driven without touching other drones.
fn own_emissive_materials(mut mesh: Gd<MeshInstance3D>) -> Vec<Gd<StandardMaterial3D>> {
    let mut out = Vec::new();
    let Some(m) = mesh.get_mesh() else { return out };
    for i in 0..m.get_surface_count() {
        let Some(src) = m.surface_get_material(i) else { continue };
        let Ok(std) = src.try_cast::<StandardMaterial3D>() else { continue };
        if !std.get_feature(base_material_3d::Feature::EMISSION) {
            continue;
        }
        let Some(dup) = std.duplicate() else { continue };
        let Ok(dup) = dup.try_cast::<StandardMaterial3D>() else { continue };
        mesh.set_surface_override_material(i, &dup.clone().upcast::<Material>());
        out.push(dup);
    }
    out
}

fn safe_up(dir: Vector3) -> Vector3 {
    if dir.normalized_or_zero().dot(Vector3::UP).abs() > 0.99 {
        Vector3::BACK
    } else {
        Vector3::UP
    }
}

fn sparks(mesh: &Gd<godot::classes::Mesh>, amount: i32, life: f64, vmin: f32, vmax: f32, spread: f32) -> Gd<CpuParticles3D> {
    let mut p = CpuParticles3D::new_alloc();
    p.set_mesh(mesh);
    p.set_amount(amount);
    p.set_lifetime(life);
    p.set_one_shot(true);
    p.set_explosiveness_ratio(1.0);
    p.set_direction(Vector3::FORWARD);
    p.set_spread(spread);
    p.set_gravity(Vector3::new(0.0, -9.8, 0.0));
    p.set_param_min(cpu_particles_3d::Parameter::INITIAL_LINEAR_VELOCITY, vmin);
    p.set_param_max(cpu_particles_3d::Parameter::INITIAL_LINEAR_VELOCITY, vmax);
    p.set_param_min(cpu_particles_3d::Parameter::SCALE, 0.5);
    p.set_param_max(cpu_particles_3d::Parameter::SCALE, 1.3);
    p.set_particle_flag(cpu_particles_3d::ParticleFlags::ALIGN_Y_TO_VELOCITY, true);
    p.set_use_local_coordinates(false);
    p
}

/// Soft sprite material for smoke / fire (billboarded, unlit, alpha).
fn puff_mesh(color: Color, emission: f32, size: f32) -> Gd<QuadMesh> {
    let mut mat = StandardMaterial3D::new_gd();
    mat.set_transparency(base_material_3d::Transparency::ALPHA);
    mat.set_shading_mode(base_material_3d::ShadingMode::UNSHADED);
    mat.set_billboard_mode(base_material_3d::BillboardMode::PARTICLES);
    mat.set_flag(base_material_3d::Flags::ALBEDO_FROM_VERTEX_COLOR, true);
    mat.set_albedo(color);
    if emission > 0.0 {
        mat.set_feature(base_material_3d::Feature::EMISSION, true);
        mat.set_emission(Color::from_rgb(color.r, color.g, color.b));
        mat.set_emission_energy_multiplier(emission);
    }
    // round soft puff from a radial texture-free trick: proximity fade + distance fade
    mat.set_proximity_fade_enabled(true);
    mat.set_proximity_fade_distance(0.4);
    let mut q = QuadMesh::new_gd();
    q.set_size(Vector2::new(size, size));
    q.set_material(&mat);
    q
}

fn smoke_trail() -> Gd<CpuParticles3D> {
    let mut p = CpuParticles3D::new_alloc();
    let mut s = SphereMesh::new_gd();
    s.set_radius(0.12);
    s.set_height(0.24);
    s.set_radial_segments(10);
    s.set_rings(6);
    let mut mat = StandardMaterial3D::new_gd();
    mat.set_transparency(base_material_3d::Transparency::ALPHA);
    mat.set_flag(base_material_3d::Flags::ALBEDO_FROM_VERTEX_COLOR, true);
    mat.set_albedo(Color::from_rgba(0.12, 0.12, 0.13, 0.55));
    mat.set_shading_mode(base_material_3d::ShadingMode::UNSHADED);
    s.set_material(&mat);
    p.set_mesh(&s);
    p.set_amount(60);
    p.set_lifetime(2.2);
    p.set_use_local_coordinates(false);
    p.set_direction(Vector3::UP);
    p.set_spread(25.0);
    p.set_gravity(Vector3::new(0.0, 1.2, 0.0));
    p.set_param_min(cpu_particles_3d::Parameter::INITIAL_LINEAR_VELOCITY, 0.2);
    p.set_param_max(cpu_particles_3d::Parameter::INITIAL_LINEAR_VELOCITY, 0.8);
    p.set_param_min(cpu_particles_3d::Parameter::DAMPING, 0.5);
    p.set_param_max(cpu_particles_3d::Parameter::DAMPING, 1.0);
    p.set_param_min(cpu_particles_3d::Parameter::SCALE, 0.6);
    p.set_param_max(cpu_particles_3d::Parameter::SCALE, 1.3);
    let mut curve = godot::classes::Curve::new_gd();
    curve.add_point(Vector2::new(0.0, 0.4));
    curve.add_point(Vector2::new(0.3, 1.0));
    curve.add_point(Vector2::new(1.0, 2.2));
    curve.set_max_value(2.5);
    p.set_param_curve(cpu_particles_3d::Parameter::SCALE, &curve);
    let mut grad = godot::classes::Gradient::new_gd();
    grad.set_color(0, Color::from_rgba(0.35, 0.3, 0.28, 0.0));
    grad.set_color(1, Color::from_rgba(0.1, 0.1, 0.11, 0.0));
    grad.add_point(0.08, Color::from_rgba(0.3, 0.27, 0.25, 0.6));
    grad.add_point(0.6, Color::from_rgba(0.13, 0.13, 0.14, 0.4));
    p.set_color_ramp(&grad);
    p
}

/// Frees (or just stops) its parent after `left` seconds.
#[derive(GodotClass)]
#[class(base=Node, init)]
struct Lifetime {
    base: Base<Node>,
    left: f32,
    stop_only: bool,
}

#[godot_api]
impl godot::classes::INode for Lifetime {
    fn process(&mut self, delta: f64) {
        self.left -= delta as f32;
        if self.left > 0.0 {
            return;
        }
        if let Some(parent) = self.base().get_parent() {
            if self.stop_only {
                if let Ok(mut p) = parent.try_cast::<CpuParticles3D>() {
                    p.set_emitting(false);
                }
                self.base_mut().queue_free();
            } else {
                parent.clone().queue_free();
            }
        }
    }
}

/// Drone blowing up: a hot flash, a rolling fireball, smoke, sparks and dark debris.
#[derive(GodotClass)]
#[class(base=Node3D, no_init)]
pub struct Explosion {
    base: Base<Node3D>,
    light: Gd<OmniLight3D>,
    t: f32,
}

impl Explosion {
    pub fn spawn(parent: &mut Gd<Node>, pos: Vector3, spark: Option<Gd<godot::classes::Mesh>>) {
        let mut light = OmniLight3D::new_alloc();
        light.set_color(Color::from_rgb(1.0, 0.55, 0.2));
        light.set_param(light_3d::Param::RANGE, 11.0);
        light.set_param(light_3d::Param::ENERGY, 16.0);
        light.set_shadow(false);

        let mut ex = Gd::from_init_fn(|base| Explosion { base, light: light.clone(), t: 0.0 });
        ex.set_name("Explosion");
        ex.add_child(&light);

        // fireball: glowing puffs bursting out and fading through orange to smoke
        let mut fire = CpuParticles3D::new_alloc();
        fire.set_mesh(&puff_mesh(Color::from_rgba(1.0, 0.6, 0.25, 1.0), 5.0, 0.55));
        fire.set_amount(28);
        fire.set_lifetime(0.7);
        fire.set_one_shot(true);
        fire.set_explosiveness_ratio(0.95);
        fire.set_emission_shape(cpu_particles_3d::EmissionShape::SPHERE);
        fire.set_emission_sphere_radius(0.25);
        fire.set_direction(Vector3::UP);
        fire.set_spread(180.0);
        fire.set_gravity(Vector3::new(0.0, 1.5, 0.0));
        fire.set_param_min(cpu_particles_3d::Parameter::INITIAL_LINEAR_VELOCITY, 1.5);
        fire.set_param_max(cpu_particles_3d::Parameter::INITIAL_LINEAR_VELOCITY, 4.0);
        fire.set_param_min(cpu_particles_3d::Parameter::DAMPING, 4.0);
        fire.set_param_max(cpu_particles_3d::Parameter::DAMPING, 7.0);
        fire.set_param_min(cpu_particles_3d::Parameter::SCALE, 0.7);
        fire.set_param_max(cpu_particles_3d::Parameter::SCALE, 1.6);
        let mut grad = godot::classes::Gradient::new_gd();
        grad.set_color(0, Color::from_rgba(1.0, 0.95, 0.7, 1.0));
        grad.set_color(1, Color::from_rgba(0.1, 0.08, 0.08, 0.0));
        grad.add_point(0.25, Color::from_rgba(1.0, 0.45, 0.12, 0.9));
        grad.add_point(0.6, Color::from_rgba(0.25, 0.12, 0.08, 0.5));
        fire.set_color_ramp(&grad);
        fire.set_use_local_coordinates(false);
        ex.add_child(&fire);
        fire.set_emitting(true);

        // smoke left hanging
        let mut smoke = smoke_trail();
        smoke.set_amount(26);
        smoke.set_one_shot(true);
        smoke.set_explosiveness_ratio(0.8);
        smoke.set_emission_shape(cpu_particles_3d::EmissionShape::SPHERE);
        smoke.set_emission_sphere_radius(0.35);
        smoke.set_spread(180.0);
        smoke.set_lifetime(3.0);
        ex.add_child(&smoke);
        smoke.set_emitting(true);

        if let Some(mesh) = spark {
            let mut s = sparks(&mesh, 70, 0.9, 3.0, 11.0, 180.0);
            ex.add_child(&s);
            s.set_emitting(true);
        }
        // dark chunks of shell
        let mut debris = CpuParticles3D::new_alloc();
        let mut chunk = godot::classes::BoxMesh::new_gd();
        chunk.set_size(Vector3::new(0.05, 0.02, 0.07));
        let mut dm = StandardMaterial3D::new_gd();
        dm.set_albedo(Color::from_rgb(0.15, 0.16, 0.18));
        chunk.set_material(&dm);
        debris.set_mesh(&chunk);
        debris.set_amount(18);
        debris.set_lifetime(1.6);
        debris.set_one_shot(true);
        debris.set_explosiveness_ratio(1.0);
        debris.set_direction(Vector3::UP);
        debris.set_spread(120.0);
        debris.set_gravity(Vector3::new(0.0, -9.8, 0.0));
        debris.set_param_min(cpu_particles_3d::Parameter::INITIAL_LINEAR_VELOCITY, 2.5);
        debris.set_param_max(cpu_particles_3d::Parameter::INITIAL_LINEAR_VELOCITY, 6.5);
        debris.set_param_min(cpu_particles_3d::Parameter::ANGULAR_VELOCITY, -720.0);
        debris.set_param_max(cpu_particles_3d::Parameter::ANGULAR_VELOCITY, 720.0);
        debris.set_param_min(cpu_particles_3d::Parameter::SCALE, 0.6);
        debris.set_param_max(cpu_particles_3d::Parameter::SCALE, 1.5);
        debris.set_use_local_coordinates(false);
        ex.add_child(&debris);
        debris.set_emitting(true);

        let mut boom = AudioStreamPlayer3D::new_alloc();
        boom.set_stream(&crate::audio::explosion(godot::global::randi() as u32));
        boom.set_unit_size(8.0);
        boom.set_volume_db(4.0);
        boom.set_max_distance(80.0);
        ex.add_child(&boom);

        parent.add_child(&ex);
        ex.set_global_position(pos);
        ex.reset_physics_interpolation();
        boom.play();

        // the shockwave rattles the player in proportion to how close they are
        if let Some(p) = parent.get_tree().and_then(|mut t| t.get_first_node_in_group("player")) {
            if let Ok(p3) = p.clone().try_cast::<Node3D>() {
                let d = p3.get_global_position().distance_to(pos);
                let s = (1.0 - d / 14.0).clamp(0.0, 1.0);
                if s > 0.0 {
                    let mut p = p;
                    p.call("shockwave", &[s.to_variant()]);
                }
            }
        }
    }
}

#[godot_api]
impl INode3D for Explosion {
    fn physics_process(&mut self, delta: f64) {
        self.t += delta as f32;
        let k = (-self.t * 6.0).exp();
        let flicker = 0.85 + 0.15 * (self.t * 70.0).sin();
        self.light.set_param(light_3d::Param::ENERGY, 16.0 * k * flicker);
        if self.t > 4.0 {
            self.base_mut().queue_free();
        }
    }
}
