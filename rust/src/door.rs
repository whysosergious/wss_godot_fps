//! Physics doors and gates: a rigid leaf on a hinge joint.
//!
//! The node sits on the hinge line, at floor level. The leaf extends along local +X
//! (−X when `mirror`), so a pair of mirrored doors makes a double door. Walking into it
//! pushes it open slowly (the player applies impulses, see `Player::push_bodies`);
//! sprinting slams it open; bullets knock it too. It bounces off its stops with a bang.

use godot::classes::geometry_instance_3d::GiMode;
use godot::classes::hinge_joint_3d::{Flag, Param};
use godot::classes::mesh::PrimitiveType;
use godot::classes::{
    ArrayMesh, AudioStreamPlayer3D, AudioStreamWav, BoxMesh, BoxShape3D, CollisionShape3D, Engine,
    HingeJoint3D, INode3D, Material, Mesh, MeshInstance3D, PhysicsMaterial, RigidBody3D,
    SurfaceTool,
};
use godot::prelude::*;

use crate::helpers::f32_lerp;

use godot::classes::{base_material_3d, StandardMaterial3D};

use crate::kit::{base_material, stripe_material, trim_material, PieceSurface};

/// The kit metal, adapted for something that moves and is lit only by probes:
/// texture locked to the leaf (not world space), less metallic so it catches diffuse
/// light, and a faint tint of the door's neon so it never goes fully black.
fn leaf_material(color: Color) -> Gd<Material> {
    let src = base_material(PieceSurface::Metal);
    let Ok(m) = src.clone().try_cast::<StandardMaterial3D>() else { return src };
    let Some(dup) = m.duplicate() else { return src };
    let Ok(mut mat) = dup.try_cast::<StandardMaterial3D>() else { return src };
    mat.set_flag(base_material_3d::Flags::UV1_USE_WORLD_TRIPLANAR, false);
    mat.set_albedo(Color::from_rgb(0.95, 0.96, 1.0));
    mat.set_metallic(0.25);
    mat.set_roughness(0.5);
    mat.set_feature(base_material_3d::Feature::RIM, true);
    mat.set_rim(0.35);
    mat.set_rim_tint(0.6);
    mat.set_feature(base_material_3d::Feature::EMISSION, true);
    mat.set_emission(Color::from_rgb(
        0.05 + color.r * 0.1,
        0.05 + color.g * 0.1,
        0.06 + color.b * 0.1,
    ));
    mat.set_emission_energy_multiplier(0.5);
    mat.upcast()
}

#[derive(GodotClass)]
#[class(tool, base=Node3D)]
pub struct Door {
    base: Base<Node3D>,

    // ── layout (per door, not in the tuning file) ──
    #[export]
    width: f32,
    #[export]
    height: f32,
    #[export]
    thickness: f32,
    /// Waist-high gate with bars instead of a solid door.
    #[export]
    gate: bool,
    /// Leaf extends along −X (the other half of a double door).
    #[export]
    mirror: bool,
    /// Swing limits (degrees around +Y). −a..+a swings both ways.
    #[export]
    min_angle: f32,
    #[export]
    max_angle: f32,
    #[export]
    color: Color,

    // ── feel (tuning file: [Door] / [Gate]) ──
    #[export]
    mass: f32,
    /// Hinge friction: how quickly a swing dies out.
    #[export]
    damping: f32,
    /// Bounce off the stops (0 = dead stop, 1 = full rebound).
    #[export]
    restitution: f32,
    /// Self-closing spring (N·m per radian). 0 = stays where you leave it.
    #[export]
    return_spring: f32,
    /// Hinge speed (rad/s) needed for a bang when it hits a stop.
    #[export]
    bang_speed: f32,
    #[export]
    bang_volume_db: f32,
    /// Door closer: seconds after the last push before it starts swinging shut (0 = off).
    #[export]
    close_delay: f32,
    /// Closer sweep speed (degrees per second) for most of the way.
    #[export]
    close_speed: f32,
    /// Slower speed for the last stretch before it latches (degrees per second).
    #[export]
    close_latch_speed: f32,
    /// How firmly the closer holds its speed against the door's momentum.
    #[export]
    close_grip: f32,

    leaf: Option<Gd<RigidBody3D>>,
    sound: Option<Gd<AudioStreamPlayer3D>>,
    sounds: Vec<Gd<AudioStreamWav>>,
    built: Option<[f32; 8]>,
    synced: [f32; 2],
    prev_w: f32,
    bang_cooldown: f32,
    /// Seconds since something last pushed it.
    idle: f32,
    latched: bool,
}

#[godot_api]
impl INode3D for Door {
    fn init(base: Base<Node3D>) -> Self {
        Self {
            base,
            width: 1.14,
            height: 2.25,
            thickness: 0.06,
            gate: false,
            mirror: false,
            min_angle: -92.0,
            max_angle: 92.0,
            color: Color::from_rgb(0.1, 0.85, 1.0),
            mass: 30.0,
            damping: 1.4,
            restitution: 0.3,
            return_spring: 0.0,
            bang_speed: 1.6,
            bang_volume_db: 0.0,
            close_delay: 1.6,
            close_speed: 75.0,
            close_latch_speed: 30.0,
            close_grip: 6.0,
            leaf: None,
            sound: None,
            sounds: Vec::new(),
            built: None,
            synced: [0.0; 2],
            prev_w: 0.0,
            bang_cooldown: 0.0,
            idle: 0.0,
            latched: true,
        }
    }

    fn ready(&mut self) {
        let editor = Engine::singleton().is_editor_hint();
        if !editor {
            // gates are lighter and swing shut on their own
            if self.gate {
                self.mass = 12.0;
                self.damping = 1.0;
                self.return_spring = 18.0;
                self.restitution = 0.45;
                // the spring already swings it back
                self.close_delay = 0.0;
            }
            let section = if self.gate { "Gate" } else { "Door" };
            crate::dev::register(
                &mut self.to_gd().upcast(),
                Some(section),
                &["width", "height", "thickness", "gate", "mirror", "min_angle", "max_angle", "color"],
            );
        }
        self.build();
        self.base_mut().set_process(editor);
        self.base_mut().set_physics_process(!editor);
    }

    fn process(&mut self, _delta: f64) {
        // editor preview follows inspector edits
        if self.built != Some(self.layout()) {
            self.build();
        }
    }

    fn physics_process(&mut self, delta: f64) {
        let dt = delta as f32;
        self.bang_cooldown -= dt;
        let Some(mut leaf) = self.leaf.clone() else { return };
        if self.synced != [self.mass, self.damping] {
            self.synced = [self.mass, self.damping];
            leaf.set_mass(self.mass.max(0.5));
            leaf.set_angular_damp(self.damping);
        }

        let up = self.base().get_global_basis().col_b().normalized();
        let theta = self.angle();
        let av = leaf.get_angular_velocity();
        let w = av.dot(up);

        if self.return_spring > 0.0 && (theta.abs() > 0.01 || w.abs() > 0.01) {
            leaf.apply_torque(up * (-self.return_spring * theta));
        }

        // Closer: once nobody has pushed it for a moment, it eases shut and latches.
        // A shove that isn't the closer's doing (player, bullet) restarts the wait.
        if (w - self.prev_w).abs() > 0.6 {
            self.idle = 0.0;
            self.latched = false;
        }
        self.idle += dt;
        if self.latched && self.close_delay > 0.0 {
            // latched shut: hold it there (a real shove unlatches it above)
            let hold = -theta * 10.0;
            leaf.set_angular_velocity(av - up * (w - hold));
        } else if self.close_delay > 0.0 && self.idle > self.close_delay {
            // ramp in over half a second so it doesn't jerk into motion
            let ramp = ((self.idle - self.close_delay) / 0.5).min(1.0);
            // steady sweep, easing to latch speed over the last ~20°
            let near = (theta.abs() / 0.35).min(1.0);
            let speed = f32_lerp(self.close_latch_speed, self.close_speed, near).to_radians() * ramp;
            let target = -theta.signum() * speed;
            let inertia = self.mass * self.width * self.width / 3.0;
            // also cancels the hinge damping so the speed actually holds
            let torque = inertia * (self.close_grip * (target - w) + self.damping * w);
            leaf.apply_torque(up * torque);
            if theta.abs() < 0.03 {
                leaf.set_angular_velocity(av - up * w);
                self.latched = true;
                self.bang_soft();
            }
        }

        // Stops: bounce back instead of grinding into the joint limit.
        let (lo, hi) = (self.min_angle.to_radians(), self.max_angle.to_radians());
        if (theta >= hi && w > 0.0) || (theta <= lo && w < 0.0) {
            let speed = w.abs();
            leaf.set_angular_velocity(av - up * (w * (1.0 + self.restitution)));
            if speed > self.bang_speed {
                self.bang(speed);
            }
        }
        // a sudden shove (slammed by the player) also makes a noise
        if (w - self.prev_w).abs() > 3.5 {
            self.bang((w - self.prev_w).abs() * 0.6);
        }
        self.prev_w = w;
    }
}

#[godot_api]
impl Door {
    /// Current swing angle (radians, around +Y; 0 = closed).
    #[func]
    pub fn angle(&self) -> f32 {
        let Some(leaf) = self.leaf.as_ref() else { return 0.0 };
        let rel = self.base().get_global_basis().inverse() * leaf.get_global_basis();
        let x = rel.col_a();
        (-x.z).atan2(x.x)
    }
}

impl Door {
    fn layout(&self) -> [f32; 8] {
        [
            self.width,
            self.height,
            self.thickness,
            self.gate as i32 as f32,
            self.mirror as i32 as f32,
            self.min_angle,
            self.max_angle,
            self.color.r + self.color.g * 3.0 + self.color.b * 7.0,
        ]
    }

    /// Latch click as the closer shuts it.
    fn bang_soft(&mut self) {
        if self.sounds.is_empty() {
            return;
        }
        let s = self.sounds[0].clone();
        let pos = self.leaf.as_ref().map(|l| l.get_global_position());
        if let Some(p) = self.sound.as_mut() {
            if let Some(pos) = pos {
                p.set_global_position(pos);
            }
            p.set_stream(&s);
            p.set_volume_db(self.bang_volume_db - 20.0);
            p.set_pitch_scale(1.35);
            p.play();
        }
    }

    /// Something (the player) is pushing it: hold the closer off.
    pub fn touched(&mut self) {
        self.idle = 0.0;
        self.latched = false;
    }

    fn bang(&mut self, speed: f32) {
        if self.bang_cooldown > 0.0 || self.sounds.is_empty() {
            return;
        }
        self.bang_cooldown = 0.12;
        let i = (godot::global::randi() as usize) % self.sounds.len();
        let loud = ((speed - self.bang_speed * 0.5) / 6.0).clamp(0.0, 1.0);
        let vol = self.bang_volume_db - 18.0 * (1.0 - loud);
        let s = self.sounds[i].clone();
        let pos = self.leaf.as_ref().map(|l| l.get_global_position());
        if let Some(p) = self.sound.as_mut() {
            if let Some(pos) = pos {
                p.set_global_position(pos);
            }
            p.set_stream(&s);
            p.set_volume_db(vol);
            p.set_pitch_scale(godot::global::randf_range(0.92, 1.08) as f32);
            p.play();
        }
    }

    fn build(&mut self) {
        for mut c in self.base().get_children().iter_shared() {
            if c.get_name().to_string().starts_with('_') {
                self.base_mut().remove_child(&c);
                c.queue_free();
            }
        }
        self.leaf = None;
        self.built = Some(self.layout());

        let (w, h, t) = (self.width.max(0.2), self.height.max(0.3), self.thickness.max(0.02));
        let sx = if self.mirror { -1.0 } else { 1.0 };
        let bottom = if self.gate { 0.08 } else { 0.02 };
        let center = Vector3::new(sx * w / 2.0, bottom + h / 2.0, 0.0);

        let mut leaf = RigidBody3D::new_alloc();
        leaf.set_name("_Leaf");
        leaf.set_mass(self.mass.max(0.5));
        leaf.set_angular_damp(self.damping);
        leaf.set_linear_damp(0.5);
        leaf.set_use_continuous_collision_detection(true);
        let mut pm = PhysicsMaterial::new_gd();
        pm.set_friction(0.3);
        pm.set_bounce(0.0);
        leaf.set_physics_material_override(&pm);

        let mut shape = BoxShape3D::new_gd();
        shape.set_size(Vector3::new(w, h, t));
        let mut cs = CollisionShape3D::new_alloc();
        cs.set_shape(&shape);
        cs.set_position(center);
        leaf.add_child(&cs);

        let mut mi = MeshInstance3D::new_alloc();
        mi.set_mesh(&self.leaf_mesh(w, h, t, sx, bottom));
        // moves, so it's lit by the lightmap probes instead of baked
        mi.set_gi_mode(GiMode::DYNAMIC);
        leaf.add_child(&mi);
        self.base_mut().add_child(&leaf);
        self.synced = [self.mass, self.damping];

        if !Engine::singleton().is_editor_hint() {
            let mut joint = HingeJoint3D::new_alloc();
            joint.set_name("_Hinge");
            // the hinge turns around the joint's Z: point it up
            joint.set_basis(Basis::from_axis_angle(Vector3::RIGHT, -std::f32::consts::FRAC_PI_2));
            joint.set_flag(Flag::USE_LIMIT, true);
            joint.set_param(Param::LIMIT_UPPER, (self.max_angle + 4.0).to_radians());
            joint.set_param(Param::LIMIT_LOWER, (self.min_angle - 4.0).to_radians());
            self.base_mut().add_child(&joint);
            joint.set_node_a(&NodePath::from("../_Leaf"));

            let mut sound = AudioStreamPlayer3D::new_alloc();
            sound.set_name("_Sound");
            sound.set_unit_size(4.0);
            sound.set_max_polyphony(2);
            self.base_mut().add_child(&sound);
            self.sound = Some(sound);
            let metal = if self.gate { 1.0 } else { 0.0 };
            self.sounds = (0..3).map(|i| crate::audio::door_slam(900 + i * 31, metal)).collect();
        }
        self.leaf = Some(leaf);
    }

    /// Leaf geometry in the leaf body's space (hinge at the origin).
    fn leaf_mesh(&self, w: f32, h: f32, t: f32, sx: f32, bottom: f32) -> Gd<ArrayMesh> {
        let mut base = Vec::new();
        let mut trim = Vec::new();
        let mut neon = Vec::new();
        let at = |x: f32, y: f32| Vector3::new(sx * x, bottom + y, 0.0);
        if self.gate {
            let r = 0.06;
            base.push((at(w / 2.0, h - r / 2.0), Vector3::new(w, r, t)));
            base.push((at(w / 2.0, r / 2.0 + 0.1), Vector3::new(w, r, t)));
            base.push((at(r / 2.0, h / 2.0), Vector3::new(r, h, t)));
            base.push((at(w - r / 2.0, h / 2.0), Vector3::new(r, h, t)));
            let bars = ((w - 2.0 * r) / 0.13).floor().max(1.0) as i32;
            for i in 1..=bars {
                let x = r + (w - 2.0 * r) * i as f32 / (bars + 1) as f32;
                trim.push((at(x, h / 2.0), Vector3::new(0.03, h - 0.02, 0.03)));
            }
            // glowing top rail so it reads in the dark
            neon.push((at(w / 2.0, h + 0.008), Vector3::new(w - 0.06, 0.016, t * 0.5)));
        } else {
            base.push((at(w / 2.0, h / 2.0), Vector3::new(w, h, t)));
            // kick plates and edge banding
            trim.push((at(w / 2.0, 0.14), Vector3::new(w - 0.04, 0.26, t + 0.01)));
            trim.push((at(w - 0.012, h / 2.0), Vector3::new(0.024, h, t + 0.004)));
            trim.push((at(0.012, h / 2.0), Vector3::new(0.024, h, t + 0.004)));
            // push plates / handles, both faces
            for f in [1.0f32, -1.0] {
                let z = f * (t / 2.0 + 0.02);
                trim.push((at(w - 0.14, 1.02) + Vector3::new(0.0, 0.0, z), Vector3::new(0.05, 0.3, 0.03)));
            }
            // neon strip near the latch edge, both faces
            neon.push((at(w - 0.07, h * 0.55), Vector3::new(0.022, h * 0.62, t + 0.012)));
        }

        let mut mesh = ArrayMesh::new_gd();
        let mats: [(&[(Vector3, Vector3)], Gd<Material>); 3] = [
            (&base, leaf_material(self.color)),
            // gate bars are the leaf metal too; dark trim vanishes against the room
            (&trim, if self.gate { leaf_material(self.color) } else { trim_material() }),
            (&neon, stripe_material(self.color, 2.6)),
        ];
        for (boxes, mat) in mats {
            if boxes.is_empty() {
                continue;
            }
            let mut st = SurfaceTool::new_gd();
            st.begin(PrimitiveType::TRIANGLES);
            for (c, s) in boxes {
                let mut bm = BoxMesh::new_gd();
                bm.set_size(*s);
                st.append_from(&bm.upcast::<Mesh>(), 0, Transform3D::new(Basis::IDENTITY, *c));
            }
            st.commit_ex().existing(&mesh).done();
            let idx = mesh.get_surface_count() - 1;
            mesh.surface_set_material(idx, &mat);
        }
        mesh
    }
}
