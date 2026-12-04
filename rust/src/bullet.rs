use godot::classes::{
    cpu_particles_3d, light_3d, BoxMesh, CpuParticles3D, INode3D, Mesh, MeshInstance3D, Node,
    Node3D, OmniLight3D, PhysicsRayQueryParameters3D, RigidBody3D, StandardMaterial3D,
};
use godot::prelude::*;

/// Everything a bullet needs, shared between all bullets from one gun.
#[derive(Clone)]
pub struct BulletParams {
    pub speed: f32,
    pub gravity: f32,
    pub impulse: f32,
    pub lifetime: f32,
    pub tracer_mesh: Gd<Mesh>,
    pub tracer_max_length: f32,
    pub light_color: Color,
    pub light_energy: f32,
    pub spark_mesh: Gd<Mesh>,
    /// Damage dealt to anything with a `take_hit(damage, point, dir)` method.
    pub damage: f32,
    /// Fired by an enemy: can hurt the player and whizzes past their head.
    pub hostile: bool,
}

/// How close (m) to the head an enemy round must pass to count as a near miss.
const NEAR_MISS: f32 = 1.1;

/// A physical projectile: travels with real speed and drop, swept with a ray
/// every physics tick so it can't tunnel through thin walls.
/// Uses the scaled physics delta, so bullet time slows it down too.
#[derive(GodotClass)]
#[class(base=Node3D, no_init)]
pub struct Bullet {
    base: Base<Node3D>,
    velocity: Vector3,
    gravity: f32,
    impulse: f32,
    life: f32,
    traveled: f32,
    /// Where the next sweep starts. On the first tick this is the camera,
    /// so a muzzle poking through a wall can't shoot past it.
    sweep_from: Vector3,
    exclude: Array<Rid>,
    tracer: Gd<MeshInstance3D>,
    tracer_max_length: f32,
    spark_mesh: Gd<Mesh>,
    light_color: Color,
    damage: f32,
    /// Enemy rounds: the player (for the near-miss call) and their head (camera).
    target: Option<(Gd<Node>, Gd<Node3D>)>,
    whizzed: bool,
}

impl Bullet {
    pub fn spawn(
        parent: &mut Gd<Node>,
        params: &BulletParams,
        muzzle: Vector3,
        sweep_origin: Vector3,
        direction: Vector3,
        exclude: Rid,
    ) {
        let mut tracer = MeshInstance3D::new_alloc();
        tracer.set_mesh(&params.tracer_mesh);
        tracer.set_cast_shadows_setting(
            godot::classes::geometry_instance_3d::ShadowCastingSetting::OFF,
        );
        tracer.set_scale(Vector3::new(1.0, 1.0, 0.001));

        let mut exclude_arr = Array::new();
        exclude_arr.push(exclude);
        let target = if params.hostile {
            parent
                .get_tree()
                .and_then(|mut t| t.get_first_node_in_group("player"))
                .and_then(|p| {
                    let head = p.try_get_node_as::<Node3D>("Head/Camera")?;
                    Some((p, head))
                })
        } else {
            None
        };

        let mut bullet = Gd::from_init_fn(|base| Bullet {
            base,
            velocity: direction.normalized() * params.speed,
            gravity: params.gravity,
            impulse: params.impulse,
            life: params.lifetime,
            traveled: 0.0,
            sweep_from: sweep_origin,
            exclude: exclude_arr,
            tracer: tracer.clone(),
            tracer_max_length: params.tracer_max_length,
            spark_mesh: params.spark_mesh.clone(),
            light_color: params.light_color,
            damage: params.damage,
            target,
            whizzed: false,
        });
        bullet.set_name("Bullet");
        bullet.add_child(&tracer);

        if params.light_energy > 0.0 {
            let mut light = OmniLight3D::new_alloc();
            light.set_color(params.light_color);
            light.set_param(light_3d::Param::RANGE, 1.8);
            light.set_param(light_3d::Param::ENERGY, params.light_energy);
            light.set_shadow(false);
            bullet.add_child(&light);
        }

        parent.add_child(&bullet);
        bullet.set_global_transform(Transform3D::new(
            Basis::looking_at(direction, safe_up(direction), false),
            muzzle,
        ));
        bullet.reset_physics_interpolation();
    }

    /// Enemy round passing the player's head this tick: tell them how close it came.
    fn check_near_miss(&mut self, from: Vector3, to: Vector3) {
        if self.whizzed {
            return;
        }
        let Some((player, head)) = self.target.clone() else { return };
        let h = head.get_global_position();
        let seg = to - from;
        let len2 = seg.length_squared().max(1e-6);
        let k = ((h - from).dot(seg) / len2).clamp(0.0, 1.0);
        let closest = from + seg * k;
        let d = closest.distance_to(h);
        if d < NEAR_MISS && k > 0.0 && k < 1.0 {
            self.whizzed = true;
            let strength = 1.0 - d / NEAR_MISS;
            let mut p = player;
            p.call("near_miss", &[strength.to_variant(), closest.to_variant()]);
        }
    }

    fn sweep(&self, from: Vector3, to: Vector3) -> Option<(Vector3, Vector3, Gd<Object>)> {
        let mut query = PhysicsRayQueryParameters3D::create(from, to)?;
        query.set_exclude(&self.exclude);
        let mut space = self.base().get_world_3d()?.get_direct_space_state()?;
        let hit = space.intersect_ray(&query);
        let pos = hit.get("position")?.try_to::<Vector3>().ok()?;
        let normal = hit.get("normal")?.try_to::<Vector3>().ok()?;
        let collider = hit.get("collider")?.try_to::<Gd<Object>>().ok()?;
        Some((pos, normal, collider))
    }
}

#[godot_api]
impl INode3D for Bullet {
    fn physics_process(&mut self, delta: f64) {
        let dt = delta as f32;
        self.life -= dt;
        if self.life <= 0.0 {
            self.base_mut().queue_free();
            return;
        }

        self.velocity.y -= self.gravity * dt;
        let from = self.sweep_from;
        let to = self.base().get_global_position() + self.velocity * dt;

        if let Some((pos, normal, collider)) = self.sweep(from, to) {
            let dir = self.velocity.normalized();
            let mut hittable = collider.clone();
            let damageable = hittable.has_method("take_hit");
            if damageable {
                hittable.call("take_hit", &[self.damage.to_variant(), pos.to_variant(), dir.to_variant()]);
            }
            let hit_player = self.target.as_ref().map(|(p, _)| p.instance_id() == collider.instance_id()).unwrap_or(false);
            if !hit_player {
                self.check_near_miss(from, pos);
            }
            if let Ok(mut body) = collider.try_cast::<RigidBody3D>() {
                let local = pos - body.get_global_position();
                body.apply_impulse_ex(self.velocity.normalized() * self.impulse)
                    .position(local)
                    .done();
            }
            if let Some(mut parent) = self.base().get_parent() {
                Impact::spawn(&mut parent, pos, normal, self.light_color, &self.spark_mesh);
            }
            if !damageable {
                if let Some(mut dust) = crate::fx::Dust::find(&self.base().clone().upcast()) {
                    dust.bind_mut().on_impact(pos, normal);
                }
            }
            self.base_mut().queue_free();
            return;
        }
        self.check_near_miss(from, to);

        self.traveled += from.distance_to(to);
        self.sweep_from = to;
        let dir = self.velocity.normalized();
        self.base_mut().set_global_transform(Transform3D::new(
            Basis::looking_at(dir, safe_up(dir), false),
            to,
        ));

        // Streak trails behind the bullet; never longer than the distance flown.
        let length = (self.velocity.length() * dt * 1.5)
            .min(self.tracer_max_length)
            .min(self.traveled)
            .max(0.001);
        self.tracer.set_scale(Vector3::new(1.0, 1.0, length));
        self.tracer.set_position(Vector3::new(0.0, 0.0, length / 2.0));
    }
}

fn safe_up(dir: Vector3) -> Vector3 {
    if dir.normalized().dot(Vector3::UP).abs() > 0.99 {
        Vector3::BACK
    } else {
        Vector3::UP
    }
}

/// Short flash + sparks where a bullet lands.
#[derive(GodotClass)]
#[class(base=Node3D, no_init)]
pub struct Impact {
    base: Base<Node3D>,
    light: Gd<OmniLight3D>,
    t: f32,
}

impl Impact {
    pub fn spawn(parent: &mut Gd<Node>, pos: Vector3, normal: Vector3, color: Color, spark: &Gd<Mesh>) {
        let mut light = OmniLight3D::new_alloc();
        light.set_color(color);
        light.set_param(light_3d::Param::RANGE, 6.0);
        light.set_param(light_3d::Param::ENERGY, 9.0);
        light.set_shadow(false);
        light.set_position(Vector3::new(0.0, 0.0, -0.08));

        let mut sparks = CpuParticles3D::new_alloc();
        sparks.set_mesh(spark);
        sparks.set_amount(40);
        sparks.set_lifetime(0.35);
        sparks.set_one_shot(true);
        sparks.set_explosiveness_ratio(1.0);
        sparks.set_direction(Vector3::FORWARD);
        sparks.set_spread(55.0);
        sparks.set_gravity(Vector3::new(0.0, -9.8, 0.0));
        sparks.set_param_min(cpu_particles_3d::Parameter::INITIAL_LINEAR_VELOCITY, 2.0);
        sparks.set_param_max(cpu_particles_3d::Parameter::INITIAL_LINEAR_VELOCITY, 6.0);
        sparks.set_param_min(cpu_particles_3d::Parameter::SCALE, 0.5);
        sparks.set_param_max(cpu_particles_3d::Parameter::SCALE, 1.2);
        sparks.set_emitting(true);

        let mut impact = Gd::from_init_fn(|base| Impact {
            base,
            light: light.clone(),
            t: 1.0,
        });
        impact.set_name("Impact");
        impact.add_child(&light);
        impact.add_child(&sparks);
        parent.add_child(&impact);

        // -Z faces out of the surface, so sparks fly back toward the shooter's side.
        let out = normal.normalized();
        impact.set_global_transform(Transform3D::new(
            Basis::looking_at(out, safe_up(out), false),
            pos,
        ));
        impact.reset_physics_interpolation();
    }
}

#[godot_api]
impl INode3D for Impact {
    fn physics_process(&mut self, delta: f64) {
        self.t -= delta as f32 * 7.0;
        let e = self.t.max(0.0);
        self.light.set_param(light_3d::Param::ENERGY, 9.0 * e * e);
        if self.t <= -3.0 {
            // light gone, sparks finished (≈0.45s)
            self.base_mut().queue_free();
        }
    }
}

/// Builds the shared tracer/spark meshes for a gun.
pub fn make_glow_mesh(size: Vector3, color: Color, energy: f32) -> Gd<Mesh> {
    let mut mat = StandardMaterial3D::new_gd();
    mat.set_albedo(Color::from_rgb(0.0, 0.0, 0.0));
    mat.set_feature(godot::classes::base_material_3d::Feature::EMISSION, true);
    mat.set_emission(color);
    mat.set_emission_energy_multiplier(energy);
    let mut mesh = BoxMesh::new_gd();
    mesh.set_size(size);
    mesh.set_material(&mat);
    mesh.upcast()
}
