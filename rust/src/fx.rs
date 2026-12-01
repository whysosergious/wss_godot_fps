//! Consequences of shooting: debris, dust that hangs in the air, bullet holes,
//! and a room haze that thickens with every shot and settles slowly.
//!
//! One `Dust` node per level (the player adds it if the level has none).
//! Everything is camera-facing sprites: they shoot straight out of the impact, brake
//! hard, hang in the air, then sink and fade. The only fog involved is the level's
//! global volumetric density, nudged up as the room fills (no per-impact volumes).

use std::collections::VecDeque;

use godot::classes::{
    base_material_3d, cpu_particles_3d, decal, geometry_instance_3d::ShadowCastingSetting,
    gradient_texture_2d, AudioStreamPlayer3D, AudioStreamWav,
    CpuParticles3D, Curve, Decal, Environment, FogMaterial, FogVolume, Gradient,
    FastNoiseLite, GradientTexture2D, INode3D, Mesh, Node, Node3D, NoiseTexture2D, QuadMesh,
    Shader, ShaderMaterial, StandardMaterial3D, WorldEnvironment,
};
use godot::prelude::*;
use godot::tools::try_load;

use crate::audio;

pub const GROUP: &str = "dust";
pub const NEON_HAZE_GROUP: &str = "neon_haze";

struct Burst {
    mesh: Gd<Mesh>,
    amount: i32,
    life: f32,
    spread: f32,
    speed: (f32, f32),
    damping: (f32, f32),
    gravity: f32,
    scale: (f32, f32),
    spin: f32,
    grow: Option<(f32, f32, f32)>,
    ramp: Gd<Gradient>,
    /// After the burst: slow drift out along the burst direction and down (m/s),
    /// and how fast the whole cloud keeps swelling (scale per second).
    drift_out: f32,
    drift_down: f32,
    swell: f32,
}

struct Emitter {
    node: Gd<CpuParticles3D>,
    origin: Vector3,
    dir: Vector3,
    drift_out: f32,
    drift_down: f32,
    swell: f32,
}

/// Everything one shot or impact threw into the air. Clouds are the unit of the
/// per-region budget: when a spot gets crowded the oldest ones fade out.
struct Cloud {
    pos: Vector3,
    born: f32,
    expires: f32,
    /// Time the fade-out started, if it's making room.
    fading: Option<f32>,
    emitters: Vec<Emitter>,
}

const FADE_TIME: f32 = 1.2;
/// Slow drift eases out over roughly this many seconds.
const DRIFT_TAU: f32 = 5.0;

#[derive(GodotClass)]
#[class(base=Node3D)]
pub struct Dust {
    base: Base<Node3D>,

    #[export]
    max_holes: i32,
    /// How long impact dust hangs in the air (seconds).
    #[export]
    hang_time: f32,
    /// Room haze added per shot / per impact (0..1 scale).
    #[export]
    haze_per_shot: f32,
    #[export]
    haze_per_impact: f32,
    /// Extra global fog density at full haze.
    #[export]
    haze_max_density: f32,
    /// Seconds for the haze to settle to half.
    #[export]
    haze_half_life: f32,
    #[export]
    dust_color: Color,
    /// Multiplier on particle counts. 1 = overly dramatic; lower it if the frame rate suffers.
    #[export]
    drama: f32,
    /// The big soft "fog" puffs in impact clouds. Off: the cloud is built from many
    /// small particles instead (far less overdraw when you walk through it).
    #[export]
    fog_puffs: bool,
    /// Most dust clouds allowed within `region_radius` of each other; older ones fade.
    #[export]
    max_clouds_per_region: i32,
    #[export]
    region_radius: f32,
    /// Hard cap on clouds in the whole level.
    #[export]
    max_clouds: i32,

    haze: f32,
    time: f32,
    holes: VecDeque<Gd<Decal>>,
    clouds: Vec<Cloud>,
    building: Option<Cloud>,
    env: Option<Gd<Environment>>,
    base_fog_density: f32,
    base_ambient_inject: f32,
    neon_timer: f32,

    puff_mesh: Option<Gd<Mesh>>,
    smoke_mesh: Option<Gd<Mesh>>,
    speck_mesh: Option<Gd<Mesh>>,
    hole_tex: Option<Gd<GradientTexture2D>>,
    impact_sounds: Vec<Gd<AudioStreamWav>>,
    players: Vec<Gd<AudioStreamPlayer3D>>,
    next_player: usize,
}

#[godot_api]
impl INode3D for Dust {
    fn init(base: Base<Node3D>) -> Self {
        Self {
            base,
            max_holes: 96,
            hang_time: 14.0,
            haze_per_shot: 0.035,
            haze_per_impact: 0.05,
            haze_max_density: 0.03,
            haze_half_life: 120.0,
            dust_color: Color::from_rgb(0.62, 0.6, 0.56),
            drama: 1.0,
            fog_puffs: false,
            max_clouds_per_region: 10,
            region_radius: 4.0,
            max_clouds: 40,
            haze: 0.0,
            time: 0.0,
            holes: VecDeque::new(),
            clouds: Vec::new(),
            building: None,
            env: None,
            base_fog_density: 0.0,
            base_ambient_inject: 0.0,
            neon_timer: 0.0,
            puff_mesh: None,
            smoke_mesh: None,
            speck_mesh: None,
            hole_tex: None,
            impact_sounds: Vec::new(),
            players: Vec::new(),
            next_player: 0,
        }
    }

    fn ready(&mut self) {
        self.base_mut().add_to_group(GROUP);
        crate::dev::register(&mut self.to_gd().upcast(), None, &[]);

        // Global haze rides on the level's volumetric fog.
        if let Some(tree) = self.base().get_tree() {
            if let Some(scene) = tree.get_current_scene() {
                let envs = scene
                    .find_children_ex("*")
                    .type_("WorldEnvironment")
                    .owned(false)
                    .done();
                if let Some(we) = envs.iter_shared().next() {
                    if let Ok(we) = we.try_cast::<WorldEnvironment>() {
                        if let Some(env) = we.get_environment() {
                            self.base_fog_density = env.get_volumetric_fog_density();
                            self.base_ambient_inject = env.get_volumetric_fog_ambient_inject();
                            self.env = Some(env);
                        }
                    }
                }
            }
        }

        let noise = cloud_noise();
        // Dust in a dark room only reads if it catches light; the self-glow stands in
        // for the scattered light a baked scene can't give it.
        self.puff_mesh = Some(sprite_mesh(&noise, 1.0, 0.3, 1.0));
        self.smoke_mesh = Some(sprite_mesh(&noise, 1.0, 0.28, 1.0));
        // tiny hot specks: plain soft dots
        self.speck_mesh = Some(sprite_mesh(&noise, 0.03, 1.4, 0.0));

        self.hole_tex = Some(hole_texture());
        self.impact_sounds = (0..4).map(|i| audio::impact(1234 + i * 77)).collect();
        for _ in 0..6 {
            let mut p = AudioStreamPlayer3D::new_alloc();
            p.set_unit_size(3.0);
            p.set_max_distance(60.0);
            p.set_volume_db(-4.0);
            self.base_mut().add_child(&p);
            self.players.push(p);
        }
    }

    fn process(&mut self, delta: f64) {
        let dt = delta as f32;
        self.time += dt;

        // haze settles slowly
        let decay = 0.5f32.powf(dt / self.haze_half_life.max(1.0));
        self.haze *= decay;
        let haze = self.haze;
        let (base_density, base_inject, max_density) =
            (self.base_fog_density, self.base_ambient_inject, self.haze_max_density);
        if let Some(env) = self.env.as_mut() {
            env.set_volumetric_fog_density(base_density + haze * max_density);
            // thicker air catches more of the ambient light: greyer, more claustrophobic
            env.set_volumetric_fog_ambient_inject(base_inject + haze * 0.8);
            // the air itself turns into a faint grey veil as it fills with dust
            let e = haze * 0.02;
            env.set_volumetric_fog_emission(Color::from_rgb(e, e * 1.02, e * 1.08));
        }

        // neon glow in the air scales with how much dust there is
        self.neon_timer -= dt;
        if self.neon_timer <= 0.0 {
            self.neon_timer = 0.2;
            self.update_neon_haze();
        }

        let now = self.time;
        self.clouds.retain_mut(|c| {
            let fade = match c.fading {
                Some(t0) => 1.0 - (now - t0) / FADE_TIME,
                None => 1.0,
            };
            if now >= c.expires || fade <= 0.0 {
                for e in c.emitters.iter_mut() {
                    if e.node.is_instance_valid() {
                        e.node.queue_free();
                    }
                }
                return false;
            }
            let age = now - c.born;
            // eases from moving at full drift speed to (almost) still
            let eased = DRIFT_TAU * (1.0 - (-age / DRIFT_TAU).exp());
            for e in c.emitters.iter_mut() {
                if !e.node.is_instance_valid() {
                    continue;
                }
                let pos = e.origin + e.dir * (e.drift_out * eased) + Vector3::DOWN * (e.drift_down * age);
                let s = 1.0 + e.swell * age;
                let basis = Basis::looking_at(e.dir, safe_up(e.dir), false).scaled(Vector3::splat(s));
                e.node.set_global_transform(Transform3D::new(basis, pos));
                if c.fading.is_some() {
                    e.node.set_instance_shader_parameter("fade", &(fade * fade).to_variant());
                }
            }
            true
        });
    }
}

#[godot_api]
impl Dust {
    /// Trigger an impact effect from script (tests, scripted events).
    #[func]
    fn impact(&mut self, pos: Vector3, normal: Vector3) {
        self.on_impact(pos, normal);
    }

    #[func]
    fn get_haze(&self) -> f32 {
        self.haze
    }

    /// One-line state dump for debugging.
    #[func]
    fn debug_info(&self) -> GString {
        format!(
            "haze {:.3} holes {} emitters {}",
            self.haze,
            self.holes.len(),
            self.clouds.len()
        )
        .as_str()
        .into()
    }
}

impl Dust {
    /// Finds the level's dust system.
    pub fn find(from: &Gd<Node>) -> Option<Gd<Dust>> {
        from.get_tree()?
            .get_first_node_in_group(GROUP)?
            .try_cast::<Dust>()
            .ok()
    }

    pub fn haze(&self) -> f32 {
        self.haze
    }

    pub fn on_shot(&mut self, muzzle: Vector3, dir: Vector3) {
        self.haze = (self.haze + self.haze_per_shot).min(1.0);
        let Some(mesh) = self.smoke_mesh.clone() else {
            return;
        };
        self.begin_cloud(muzzle);
        // gun smoke: blown forward out of the barrel, stops, hangs, drifts up a touch
        let smoke = Color::from_rgb(0.72, 0.72, 0.74);
        self.burst(
            &Burst {
                mesh,
                amount: self.count(16.0),
                life: 6.0,
                spread: 14.0,
                speed: (2.0, 9.0),
                damping: (30.0, 55.0),
                gravity: 0.0,
                scale: (0.16, 0.36),
                spin: 4.0,
                grow: Some((0.7, 0.08, 3.0)),
                ramp: hang_ramp(smoke, smoke, 0.3, 6.0),
                drift_out: 0.12,
                drift_down: -0.01,
                swell: 0.05,
            },
            muzzle,
            dir,
        );
        self.end_cloud();
    }

    pub fn on_impact(&mut self, pos: Vector3, normal: Vector3) {
        self.haze = (self.haze + self.haze_per_impact).min(1.0);
        let n = normal.normalized();
        let dust = self.dust_color;
        let hang = self.hang_time.max(2.0);
        self.begin_cloud(pos);

        // Everything moves in straight lines: fired out of the impact, braking hard
        // (linear damping), then hanging with only a whisper of gravity.
        if let Some(mesh) = self.speck_mesh.clone() {
            // hot grit: fast, tight, glowing, cools to dust colour
            self.burst(
                &Burst {
                    mesh,
                    amount: self.count(if self.fog_puffs { 170.0 } else { 240.0 }),
                    life: 5.0,
                    spread: 60.0,
                    speed: (8.0, 26.0),
                    damping: (90.0, 170.0),
                    gravity: 0.0,
                    scale: (0.5, 1.4),
                    spin: 0.0,
                    grow: None,
                    ramp: hang_ramp(Color::from_rgb(1.0, 0.7, 0.4), dust, 0.95, 5.0),
                    // heavier grit: sinks noticeably
                    drift_out: 0.05,
                    drift_down: 0.12,
                    swell: 0.0,
                },
                pos + n * 0.02,
                n,
            );
        }
        if let (false, Some(mesh)) = (self.fog_puffs, self.puff_mesh.clone()) {
            // the blast as fine grit: lots of small puffs punched out, stopping dead
            self.burst(
                &Burst {
                    mesh: mesh.clone(),
                    amount: self.count(320.0),
                    life: hang,
                    spread: 72.0,
                    speed: (3.0, 19.0),
                    damping: (75.0, 135.0),
                    gravity: 0.0,
                    scale: (0.035, 0.13),
                    spin: 3.0,
                    grow: Some((0.8, 0.07, 1.8)),
                    ramp: hang_ramp(dust, dust, 0.42, hang),
                    drift_out: 0.16,
                    drift_down: 0.06,
                    swell: 0.03,
                },
                pos + n * 0.04,
                n,
            );
            // a looser layer of slightly bigger puffs gives the cloud its body
            self.burst(
                &Burst {
                    mesh: mesh.clone(),
                    amount: self.count(110.0),
                    life: hang * 1.2,
                    spread: 55.0,
                    speed: (1.0, 8.0),
                    damping: (35.0, 60.0),
                    gravity: 0.0,
                    scale: (0.12, 0.3),
                    spin: 2.0,
                    grow: Some((0.75, 0.1, 2.0)),
                    ramp: hang_ramp(dust, dust, 0.16, hang * 1.2),
                    drift_out: 0.1,
                    drift_down: 0.03,
                    swell: 0.035,
                },
                pos + n * 0.1,
                n,
            );
        }
        if let Some(mesh) = self.speck_mesh.clone() {
            // chips: heavier bits that arc out and fall to the floor
            let chip = Color::from_rgb(dust.r * 0.55, dust.g * 0.55, dust.b * 0.55);
            self.burst(
                &Burst {
                    mesh,
                    amount: self.count(40.0),
                    life: 1.5,
                    spread: 70.0,
                    speed: (2.5, 8.0),
                    damping: (1.5, 4.0),
                    gravity: -9.8,
                    scale: (1.4, 3.2),
                    spin: 0.0,
                    grow: None,
                    ramp: hang_ramp(chip, chip, 1.0, 1.5),
                    drift_out: 0.0,
                    drift_down: 0.0,
                    swell: 0.0,
                },
                pos + n * 0.03,
                n,
            );
        }
        if let (true, Some(mesh)) = (self.fog_puffs, self.puff_mesh.clone()) {
            // the blast: punches straight out, stops dead, swells and hangs
            self.burst(
                &Burst {
                    mesh: mesh.clone(),
                    amount: self.count(100.0),
                    life: hang,
                    spread: 75.0,
                    speed: (6.0, 17.0),
                    damping: (80.0, 125.0),
                    gravity: 0.0,
                    scale: (0.7, 1.7),
                    spin: 3.0,
                    grow: Some((0.85, 0.07, 2.1)),
                    ramp: hang_ramp(dust, dust, 0.55, hang),
                    drift_out: 0.16,
                    drift_down: 0.035,
                    swell: 0.035,
                },
                pos + n * 0.05,
                n,
            );
            // the body: slower, bigger puffs filling in behind the blast
            self.burst(
                &Burst {
                    mesh,
                    amount: self.count(36.0),
                    life: hang * 1.3,
                    spread: 50.0,
                    speed: (2.0, 6.5),
                    damping: (30.0, 50.0),
                    gravity: 0.0,
                    scale: (1.4, 2.6),
                    spin: 2.0,
                    grow: Some((0.8, 0.1, 2.3)),
                    ramp: hang_ramp(dust, dust, 0.38, hang * 1.3),
                    drift_out: 0.1,
                    drift_down: 0.025,
                    swell: 0.04,
                },
                pos + n * 0.15,
                n,
            );
        }
        self.end_cloud();
        self.add_hole(pos, n);
        self.play_impact(pos);
    }

    fn count(&self, base: f32) -> i32 {
        ((base * self.drama.max(0.05)).round() as i32).max(1)
    }

    fn burst(&mut self, b: &Burst, pos: Vector3, dir: Vector3) {
        let mut p = CpuParticles3D::new_alloc();
        p.set_mesh(&b.mesh);
        p.set_amount(b.amount);
        p.set_lifetime(b.life as f64);
        p.set_lifetime_randomness(0.3);
        p.set_one_shot(true);
        p.set_explosiveness_ratio(0.97);
        p.set_direction(Vector3::FORWARD);
        p.set_spread(b.spread);
        p.set_param_min(cpu_particles_3d::Parameter::INITIAL_LINEAR_VELOCITY, b.speed.0);
        p.set_param_max(cpu_particles_3d::Parameter::INITIAL_LINEAR_VELOCITY, b.speed.1);
        p.set_param_min(cpu_particles_3d::Parameter::DAMPING, b.damping.0);
        p.set_param_max(cpu_particles_3d::Parameter::DAMPING, b.damping.1);
        let d = dir.normalized();
        let basis = Basis::looking_at(d, safe_up(d), false);
        // particles live in the emitter's (rotated) space: express "down" in it
        p.set_gravity(basis.transposed() * Vector3::new(0.0, b.gravity, 0.0));
        p.set_param_min(cpu_particles_3d::Parameter::SCALE, b.scale.0);
        p.set_param_max(cpu_particles_3d::Parameter::SCALE, b.scale.1);
        p.set_param_min(cpu_particles_3d::Parameter::ANGLE, 0.0);
        p.set_param_max(cpu_particles_3d::Parameter::ANGLE, 360.0);
        p.set_param_min(cpu_particles_3d::Parameter::ANGULAR_VELOCITY, -b.spin);
        p.set_param_max(cpu_particles_3d::Parameter::ANGULAR_VELOCITY, b.spin);
        if let Some((start, full_after, end)) = b.grow {
            // full size after `full_after` seconds whatever the lifetime, then a slow spread
            p.set_param_curve(
                cpu_particles_3d::Parameter::SCALE,
                &grow_curve(start, end, full_after / b.life),
            );
        }
        p.set_color_ramp(&b.ramp);
        // particles live in the emitter's space, so moving/scaling the emitter
        // drifts and swells the whole cloud for the price of one transform
        p.set_use_local_coordinates(true);
        p.set_visibility_aabb(Aabb::new(Vector3::splat(-8.0), Vector3::splat(16.0)));
        p.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        self.base_mut().add_child(&p);
        p.set_global_transform(Transform3D::new(basis, pos));
        // start only once it's placed, or the burst is emitted at the origin
        p.restart();
        p.set_emitting(true);
        let expires = self.time + b.life * 1.35 + 0.5;
        if let Some(c) = self.building.as_mut() {
            c.expires = c.expires.max(expires);
            c.emitters.push(Emitter {
                node: p,
                origin: pos,
                dir: d,
                drift_out: b.drift_out,
                drift_down: b.drift_down,
                swell: b.swell,
            });
        }
    }

    /// Starts collecting bursts into one cloud; makes room in the region first.
    fn begin_cloud(&mut self, pos: Vector3) {
        let now = self.time;
        let r2 = self.region_radius * self.region_radius;
        let per_region = self.max_clouds_per_region.max(1) as usize;
        // oldest first (clouds are pushed in order), skip ones already fading
        let mut near: Vec<usize> = self
            .clouds
            .iter()
            .enumerate()
            .filter(|(_, c)| c.fading.is_none() && c.pos.distance_squared_to(pos) < r2)
            .map(|(i, _)| i)
            .collect();
        while near.len() >= per_region {
            let i = near.remove(0);
            self.clouds[i].fading = Some(now);
        }
        let mut live: Vec<usize> = self
            .clouds
            .iter()
            .enumerate()
            .filter(|(_, c)| c.fading.is_none())
            .map(|(i, _)| i)
            .collect();
        while live.len() >= self.max_clouds.max(1) as usize {
            let i = live.remove(0);
            self.clouds[i].fading = Some(now);
        }
        self.building = Some(Cloud {
            pos,
            born: now,
            expires: now,
            fading: None,
            emitters: Vec::new(),
        });
    }

    fn end_cloud(&mut self) {
        if let Some(c) = self.building.take() {
            if !c.emitters.is_empty() {
                self.clouds.push(c);
            }
        }
    }

    fn add_hole(&mut self, pos: Vector3, n: Vector3) {
        let Some(tex) = self.hole_tex.clone() else {
            return;
        };
        let mut d = Decal::new_alloc();
        let s = 0.07 + 0.04 * godot::global::randf() as f32;
        d.set_size(Vector3::new(s, 0.12, s));
        d.set_texture(decal::DecalTexture::ALBEDO, &tex);
        d.set_upper_fade(0.2);
        d.set_lower_fade(0.2);
        d.set_normal_fade(0.3);
        d.set_enable_distance_fade(true);
        d.set_distance_fade_begin(25.0);
        d.set_distance_fade_length(10.0);
        self.base_mut().add_child(&d);
        // Decals project along -Y: Y = surface normal, random spin around it.
        let spin = Basis::from_axis_angle(Vector3::UP, (godot::global::randf() as f32) * std::f32::consts::TAU);
        let x = safe_up(n).cross(n).normalized();
        let z = x.cross(n);
        let basis = Basis::from_cols(x, n, z) * spin;
        d.set_global_transform(Transform3D::new(basis, pos));
        self.holes.push_back(d);
        while self.holes.len() as i32 > self.max_holes {
            if let Some(mut old) = self.holes.pop_front() {
                old.queue_free();
            }
        }
    }

    fn play_impact(&mut self, pos: Vector3) {
        if self.players.is_empty() || self.impact_sounds.is_empty() {
            return;
        }
        let idx = self.next_player % self.players.len();
        self.next_player += 1;
        let stream = self.impact_sounds[idx % self.impact_sounds.len()].clone();
        let p = &mut self.players[idx];
        p.set_global_position(pos);
        p.set_stream(&stream);
        p.set_pitch_scale(0.85 + 0.3 * godot::global::randf() as f32);
        p.play();
    }

    fn update_neon_haze(&mut self) {
        let Some(mut tree) = self.base().get_tree() else {
            return;
        };
        // Fog emission only shows where there's density: dust in the air is what
        // makes the neon glow visible, so the glow volumes thicken with the haze.
        let k = 0.6 + self.haze * 1.2;
        let density = 0.01 + self.haze * 0.12;
        for node in tree.get_nodes_in_group(NEON_HAZE_GROUP).iter_shared() {
            let Ok(vol) = node.try_cast::<FogVolume>() else {
                continue;
            };
            if let Some(mat) = vol.get_material() {
                if let Ok(mut fm) = mat.try_cast::<FogMaterial>() {
                    fm.set_density(density);
                    if vol.has_meta("base_emission") {
                        if let Ok(c) = vol.get_meta("base_emission").try_to::<Color>() {
                            fm.set_emission(Color::from_rgb(c.r * k, c.g * k, c.b * k));
                        }
                    }
                }
            }
        }
    }
}

fn safe_up(dir: Vector3) -> Vector3 {
    if dir.normalized().dot(Vector3::UP).abs() > 0.99 {
        Vector3::BACK
    } else {
        Vector3::UP
    }
}

fn hole_texture() -> Gd<GradientTexture2D> {
    let mut g = Gradient::new_gd();
    g.set_offsets(&PackedFloat32Array::from(&[0.0, 0.18, 0.3, 0.6, 1.0][..]));
    g.set_colors(&PackedColorArray::from(
        &[
            Color::from_rgba(0.0, 0.0, 0.0, 1.0),
            Color::from_rgba(0.01, 0.01, 0.01, 1.0),
            Color::from_rgba(0.05, 0.045, 0.04, 0.85),
            Color::from_rgba(0.09, 0.085, 0.08, 0.35),
            Color::from_rgba(0.1, 0.1, 0.1, 0.0),
        ][..],
    ));
    let mut t = GradientTexture2D::new_gd();
    t.set_gradient(&g);
    t.set_fill(gradient_texture_2d::Fill::RADIAL);
    t.set_fill_from(Vector2::new(0.5, 0.5));
    t.set_fill_to(Vector2::new(1.0, 0.5));
    t.set_width(64);
    t.set_height(64);
    t
}

fn cloud_noise() -> Gd<NoiseTexture2D> {
    let mut noise = FastNoiseLite::new_gd();
    noise.set_frequency(0.02);
    noise.set_fractal_octaves(4);
    let mut tex = NoiseTexture2D::new_gd();
    tex.set_width(128);
    tex.set_height(128);
    tex.set_seamless(true);
    tex.set_generate_mipmaps(true);
    tex.set_noise(&noise);
    tex
}

/// Lit, soft, camera-facing sprite (dust_particle.gdshader). `noise_amount` 0 = plain dot.
fn sprite_mesh(noise: &Gd<NoiseTexture2D>, size: f32, self_glow: f32, noise_amount: f32) -> Gd<Mesh> {
    let mut quad = QuadMesh::new_gd();
    quad.set_size(Vector2::new(size, size));
    if let Ok(shader) = try_load::<Shader>("res://assets/post/dust_particle.gdshader") {
        let mut mat = ShaderMaterial::new_gd();
        mat.set_shader(&shader);
        mat.set_shader_parameter("noise_tex", &noise.to_variant());
        mat.set_shader_parameter("self_glow", &self_glow.to_variant());
        mat.set_shader_parameter("noise_amount", &noise_amount.to_variant());
        quad.set_material(&mat);
    } else {
        let mut mat = StandardMaterial3D::new_gd();
        mat.set_transparency(base_material_3d::Transparency::ALPHA);
        mat.set_billboard_mode(base_material_3d::BillboardMode::PARTICLES);
        mat.set_flag(base_material_3d::Flags::ALBEDO_FROM_VERTEX_COLOR, true);
        quad.set_material(&mat);
    }
    quad.upcast()
}

/// Scale over lifetime: starts at `start`, swells to 1, keeps growing slowly to `end`.
fn grow_curve(start: f32, end: f32, full_at: f32) -> Gd<Curve> {
    let mut c = Curve::new_gd();
    c.set_max_value(end.max(1.0));
    c.add_point(Vector2::new(0.0, start));
    c.add_point(Vector2::new(full_at.clamp(0.0005, 0.5), 1.0));
    c.add_point(Vector2::new(1.0, end));
    c
}

/// Colour/alpha over life: pops in within ~0.05 s (starting as `hot`), cools to `cold`,
/// hangs, then fades out over the last half.
fn hang_ramp(hot: Color, cold: Color, alpha: f32, life: f32) -> Gd<Gradient> {
    let pop = (0.015 / life).min(0.1);
    let cool = (0.35 / life).clamp(pop + 0.001, 0.4);
    let mut g = Gradient::new_gd();
    g.set_offsets(&PackedFloat32Array::from(&[0.0, pop, cool, 0.5, 1.0][..]));
    let c = |col: Color, a: f32| Color::from_rgba(col.r, col.g, col.b, a);
    g.set_colors(&PackedColorArray::from(
        &[c(hot, 0.0), c(hot, alpha), c(cold, alpha * 0.85), c(cold, alpha * 0.6), c(cold, 0.0)][..],
    ));
    g
}
