//! The data node: a ~2 m tall pedestal with a striped neon sphere on top.
//! Brightest point in its room. Later: the thing drones come for.

use godot::classes::{
    base_material_3d, geometry_instance_3d::ShadowCastingSetting, light_3d, CollisionShape3D,
    CylinderMesh, CylinderShape3D, INode3D, Material, Mesh, MeshInstance3D, Node3D,
    OmniLight3D, SphereMesh, StandardMaterial3D, StaticBody3D, TorusMesh,
};
use godot::prelude::*;
use godot::tools::try_load;

#[derive(GodotClass)]
#[class(tool, base=Node3D)]
pub struct DataNode {
    base: Base<Node3D>,

    #[export]
    color: Color,
    #[export]
    stripe_energy: f32,
    #[export]
    light_energy: f32,
    #[export]
    light_range: f32,
    #[export]
    light_shadows: bool,
    /// Degrees per second for the outer rings.
    #[export]
    spin_speed: f32,
    #[export]
    pulse_amount: f32,

    rings: Option<Gd<Node3D>>,
    light: Option<Gd<OmniLight3D>>,
    stripe_mat: Option<Gd<StandardMaterial3D>>,
    time: f32,
    built_key: Option<(Color, bool)>,
    generated: Vec<Gd<Node3D>>,
}

const SPHERE_R: f32 = 0.45;
const SPHERE_Y: f32 = 1.55;

#[godot_api]
impl INode3D for DataNode {
    fn init(base: Base<Node3D>) -> Self {
        Self {
            base,
            color: Color::from_rgb(0.25, 0.9, 1.0),
            stripe_energy: 9.0,
            light_energy: 5.0,
            light_range: 22.0,
            light_shadows: true,
            spin_speed: 18.0,
            pulse_amount: 0.12,
            rings: None,
            light: None,
            stripe_mat: None,
            time: 0.0,
            built_key: None,
            generated: Vec::new(),
        }
    }

    fn ready(&mut self) {
        self.rebuild();
    }

    fn process(&mut self, delta: f64) {
        if self.built_key != Some((self.color, self.light_shadows)) {
            self.rebuild();
        }
        let dt = delta as f32;
        self.time += dt;

        let spin = self.spin_speed;
        if let Some(rings) = self.rings.as_mut() {
            rings.rotate_y((spin * dt).to_radians());
        }

        // slow "breathing" so it reads as alive
        let pulse = 1.0 + self.pulse_amount * (self.time * 1.7).sin();
        let (stripe_energy, light_energy, range) =
            (self.stripe_energy, self.light_energy, self.light_range);
        if let Some(mat) = self.stripe_mat.as_mut() {
            mat.set_emission_energy_multiplier(stripe_energy * pulse);
        }
        if let Some(light) = self.light.as_mut() {
            light.set_param(light_3d::Param::ENERGY, light_energy * pulse);
            light.set_param(light_3d::Param::RANGE, range);
        }
    }
}

impl DataNode {
    fn rebuild(&mut self) {
        for mut n in self.generated.drain(..) {
            if n.is_instance_valid() {
                n.queue_free();
            }
        }
        for mut child in self.base().get_children().iter_shared() {
            if child.get_name().to_string().starts_with("_gen") {
                self.base_mut().remove_child(&child);
                child.queue_free();
            }
        }

        let metal: Gd<Material> = try_load::<Material>("res://assets/kit/kit_metal.tres")
            .unwrap_or_else(|_| StandardMaterial3D::new_gd().upcast());

        let mut stripe = StandardMaterial3D::new_gd();
        stripe.set_albedo(Color::from_rgb(0.0, 0.0, 0.0));
        stripe.set_feature(base_material_3d::Feature::EMISSION, true);
        stripe.set_emission(self.color);
        stripe.set_emission_energy_multiplier(self.stripe_energy);
        let stripe_m: Gd<Material> = stripe.clone().upcast();

        let mut root = Node3D::new_alloc();
        root.set_name("_gen");

        // pedestal
        let mut ped = CylinderMesh::new_gd();
        ped.set_top_radius(0.5);
        ped.set_bottom_radius(0.65);
        ped.set_height(0.3);
        ped.set_radial_segments(8);
        add_mesh(&mut root, ped.upcast(), &metal, Vector3::new(0.0, 0.15, 0.0), Basis::IDENTITY, true);

        // column
        let mut col = CylinderMesh::new_gd();
        col.set_top_radius(0.12);
        col.set_bottom_radius(0.18);
        col.set_height(0.95);
        col.set_radial_segments(8);
        add_mesh(&mut root, col.upcast(), &metal, Vector3::new(0.0, 0.775, 0.0), Basis::IDENTITY, true);

        // glowing collars on pedestal and column
        for (y, r) in [(0.31, 0.5), (0.75, 0.17), (1.08, 0.15)] {
            add_mesh(&mut root, torus(r, 0.012), &stripe_m, Vector3::new(0.0, y, 0.0), Basis::IDENTITY, false);
        }

        // sphere: no shadows, the light lives inside it
        let mut sphere = SphereMesh::new_gd();
        sphere.set_radius(SPHERE_R);
        sphere.set_height(SPHERE_R * 2.0);
        sphere.set_radial_segments(24);
        sphere.set_rings(12);
        add_mesh(&mut root, sphere.upcast(), &metal, Vector3::new(0.0, SPHERE_Y, 0.0), Basis::IDENTITY, false);

        // latitude stripes hugging the sphere
        for lat in [-40.0f32, -15.0, 15.0, 40.0] {
            let a = lat.to_radians();
            let r = SPHERE_R * a.cos() + 0.004;
            let y = SPHERE_Y + SPHERE_R * a.sin();
            add_mesh(&mut root, torus(r, 0.008), &stripe_m, Vector3::new(0.0, y, 0.0), Basis::IDENTITY, false);
        }
        // equator band, a bit wider
        add_mesh(&mut root, torus(SPHERE_R + 0.01, 0.014), &stripe_m, Vector3::new(0.0, SPHERE_Y, 0.0), Basis::IDENTITY, false);

        // spinning outer rings (meridians)
        let mut rings = Node3D::new_alloc();
        rings.set_name("Rings");
        rings.set_position(Vector3::new(0.0, SPHERE_Y, 0.0));
        for yaw in [0.0f32, 60.0, 120.0] {
            let basis = Basis::from_axis_angle(Vector3::UP, yaw.to_radians())
                * Basis::from_axis_angle(Vector3::RIGHT, 90.0f32.to_radians());
            add_mesh(&mut rings, torus(SPHERE_R + 0.07, 0.006), &stripe_m, Vector3::ZERO, basis, false);
        }
        root.add_child(&rings);

        let mut light = OmniLight3D::new_alloc();
        light.set_color(self.color);
        light.set_param(light_3d::Param::ENERGY, self.light_energy);
        light.set_param(light_3d::Param::RANGE, self.light_range);
        light.set_param(light_3d::Param::ATTENUATION, 1.4);
        light.set_shadow(self.light_shadows);
        light.set_position(Vector3::new(0.0, SPHERE_Y, 0.0));
        root.add_child(&light);

        let mut body = StaticBody3D::new_alloc();
        let mut shape = CylinderShape3D::new_gd();
        shape.set_radius(0.6);
        shape.set_height(2.0);
        let mut cs = CollisionShape3D::new_alloc();
        cs.set_shape(&shape);
        cs.set_position(Vector3::new(0.0, 1.0, 0.0));
        body.add_child(&cs);
        root.add_child(&body);

        self.base_mut().add_child(&root);
        self.generated.push(root);
        self.rings = Some(rings);
        self.light = Some(light);
        self.stripe_mat = Some(stripe);
        self.built_key = Some((self.color, self.light_shadows));
        self.time = 0.0;
    }
}

fn torus(radius: f32, tube: f32) -> Gd<Mesh> {
    let mut t = TorusMesh::new_gd();
    t.set_inner_radius(radius - tube);
    t.set_outer_radius(radius + tube);
    t.set_rings(32);
    t.set_ring_segments(6);
    t.upcast()
}

fn add_mesh(
    parent: &mut Gd<Node3D>,
    mesh: Gd<Mesh>,
    mat: &Gd<Material>,
    pos: Vector3,
    basis: Basis,
    shadows: bool,
) {
    let mut mi = MeshInstance3D::new_alloc();
    mi.set_mesh(&mesh);
    mi.set_material_override(mat);
    mi.set_transform(Transform3D::new(basis, pos));
    // Regenerated at runtime, so it can't hold a lightmap: lit by probes + its own light.
    mi.set_gi_mode(godot::classes::geometry_instance_3d::GiMode::DISABLED);
    if !shadows {
        mi.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    }
    parent.add_child(&mi);
}
