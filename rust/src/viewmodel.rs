//! Restyles imported first-person models (hands, guns): every surface's
//! StandardMaterial3D is swapped for the toon/pixel viewmodel shader with an
//! inverted-hull outline pass. Colours and emission come from the imported material,
//! so models stay authored in Blender with plain flat colours.

use std::collections::HashMap;

use godot::classes::{base_material_3d, Material, MeshInstance3D, Node, Shader, ShaderMaterial, StandardMaterial3D};
use godot::prelude::*;

const SHADER: &str = "res://assets/viewmodel/viewmodel.gdshader";
const OUTLINE: &str = "res://assets/viewmodel/viewmodel_outline.gdshader";

pub fn stylize(root: &Gd<Node>) {
    let (Some(shader), Some(outline_shader)) = (try_load::<Shader>(SHADER).ok(), try_load::<Shader>(OUTLINE).ok()) else {
        godot_warn!("viewmodel shaders missing");
        return;
    };
    let mut outline = ShaderMaterial::new_gd();
    outline.set_shader(&outline_shader);
    let mut cache: HashMap<i64, Gd<ShaderMaterial>> = HashMap::new();
    walk(root.clone(), &shader, &outline.upcast(), &mut cache);
}

fn walk(node: Gd<Node>, shader: &Gd<Shader>, outline: &Gd<Material>, cache: &mut HashMap<i64, Gd<ShaderMaterial>>) {
    if let Ok(mut mi) = node.clone().try_cast::<MeshInstance3D>() {
        mi.set_cast_shadows_setting(godot::classes::geometry_instance_3d::ShadowCastingSetting::OFF);
        if let Some(mesh) = mi.get_mesh() {
            for i in 0..mesh.get_surface_count() {
                let Some(src) = mesh.surface_get_material(i) else { continue };
                let key = src.instance_id().to_i64();
                let m = cache
                    .entry(key)
                    .or_insert_with(|| convert(&src, shader, outline))
                    .clone();
                mi.set_surface_override_material(i, &m);
            }
        }
    }
    for child in node.get_children().iter_shared() {
        walk(child, shader, outline, cache);
    }
}

fn convert(src: &Gd<Material>, shader: &Gd<Shader>, outline: &Gd<Material>) -> Gd<ShaderMaterial> {
    let mut m = ShaderMaterial::new_gd();
    m.set_shader(shader);
    if let Ok(std) = src.clone().try_cast::<StandardMaterial3D>() {
        let a = std.get_albedo();
        m.set_shader_parameter("albedo", &Vector3::new(a.r, a.g, a.b).to_variant());
        if std.get_feature(base_material_3d::Feature::EMISSION) {
            let e = std.get_emission();
            let energy = std.get_emission_energy_multiplier();
            m.set_shader_parameter("emission", &Vector3::new(e.r, e.g, e.b).to_variant());
            m.set_shader_parameter("emission_energy", &energy.max(1.0).to_variant());
            m.set_shader_parameter("texture_amount", &0.0f32.to_variant());
        }
    }
    m.set_next_pass(outline);
    m
}
