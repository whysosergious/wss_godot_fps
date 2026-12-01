//! Modular level kit: one `KitPiece` node = one wall / floor / stairs / ... piece.
//! Geometry, neon strips and collision are generated from the exported settings,
//! live in the editor (tool class), so levels are built by placing and tweaking nodes.
//!
//! Lighting is meant to be baked (LightmapGI):
//! - In the editor the generated meshes are owned by the scene, get lightmap UVs
//!   and are saved with it, so the bake stays valid at runtime.
//! - Each neon strip can spawn a row of soft, bake-only lights (`spawn_bake_lights`)
//!   that exist just for the bake. The kit_tools editor plugin does this for you.
//!
//! Conventions (2 m grid):
//! - Wall / HalfWall / Doorway / Railing: run along local +X from the origin,
//!   centred on z = 0 (they sit on grid lines). "Front" is the +Z face.
//! - Floor / Ceiling / Block / Stairs: fill +X (length) and +Z (depth) from the origin.
//!   Floor's walking surface is at y = 0; Ceiling's underside is at y = 0.
//! - Stairs rise towards +Z.
//! - Pillar: centred on the origin.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use godot::classes::{
    base_material_3d, geometry_instance_3d::ShadowCastingSetting, light_3d, mesh::PrimitiveType,
    ArrayMesh, BoxMesh, BoxShape3D, CollisionShape3D, Engine, FogMaterial, FogVolume, INode3D, Material, Mesh,
    MeshInstance3D, Node, Node3D, OmniLight3D, Os, StandardMaterial3D, StaticBody3D, SurfaceTool,
};
use godot::prelude::*;
use godot::tools::try_load;

#[derive(GodotConvert, Var, Export, Clone, Copy, PartialEq, Eq, Debug)]
#[godot(via = i64)]
pub enum PieceKind {
    Wall,
    HalfWall,
    Doorway,
    Floor,
    Ceiling,
    Block,
    Pillar,
    Stairs,
    Railing,
}

#[derive(GodotConvert, Var, Export, Clone, Copy, PartialEq, Eq, Debug)]
#[godot(via = i64)]
pub enum PieceSurface {
    Concrete,
    Metal,
}

#[derive(GodotConvert, Var, Export, Clone, Copy, PartialEq, Eq, Debug)]
#[godot(via = i64)]
pub enum StripeFaces {
    Both,
    Front,
    Back,
}

#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Base,
    Trim,
    StripeA,
    StripeB,
}

struct BoxSpec {
    xform: Transform3D,
    size: Vector3,
    slot: Slot,
}

/// A neon strip, remembered so bake lights can be placed along it.
struct StripeSeg {
    center: Vector3,
    /// Point on the mounting surface under the strip.
    surface: Vector3,
    normal: Vector3,
    axis: Vector3,
    length: f32,
    slot: Slot,
    range_scale: f32,
    energy_scale: f32,
    /// Extra nudge for the bake lights (e.g. out from under a stair nosing).
    light_offset: Vector3,
}

#[derive(Default)]
struct Build {
    boxes: Vec<BoxSpec>,
    colliders: Vec<(Transform3D, Vector3)>,
    stripes: Vec<StripeSeg>,
}

/// Recessed panel depth and the seam between panels.
const PANEL_DEPTH: f32 = 0.03;
const SEAM: f32 = 0.018;
/// Neon channel (dark metal housing) and the diffuser inside it.
const CHANNEL_DEPTH: f32 = 0.028;
const CHANNEL_LIP: f32 = 0.018;
const DIFFUSER_DEPTH: f32 = 0.02;

impl Build {
    fn add_xf(&mut self, xform: Transform3D, size: Vector3, slot: Slot) {
        self.boxes.push(BoxSpec { xform, size, slot });
    }
    fn add(&mut self, center: Vector3, size: Vector3, slot: Slot) {
        self.add_xf(Transform3D::new(Basis::IDENTITY, center), size, slot);
    }
    fn solid(&mut self, center: Vector3, size: Vector3, slot: Slot) {
        self.add(center, size, slot);
        self.collide(center, size);
    }
    fn collide(&mut self, center: Vector3, size: Vector3) {
        self.colliders
            .push((Transform3D::new(Basis::IDENTITY, center), size));
    }

    /// A neon strip lying on a surface. `center` is on the surface, `normal` points out
    /// of it, `axis` is the strip's long direction. With `channel` the diffuser sits in a
    /// dark metal housing; without, it's a flush inlay (floors).
    #[allow(clippy::too_many_arguments)]
    fn neon(
        &mut self,
        center: Vector3,
        normal: Vector3,
        axis: Vector3,
        length: f32,
        width: f32,
        slot: Slot,
        channel: bool,
    ) {
        self.neon_ex(center, normal, axis, length, width, slot, channel, 1.0, 1.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn neon_ex(
        &mut self,
        center: Vector3,
        normal: Vector3,
        axis: Vector3,
        length: f32,
        width: f32,
        slot: Slot,
        channel: bool,
        range_scale: f32,
        energy_scale: f32,
    ) {
        if length <= 0.01 {
            return;
        }
        let n = normal.normalized();
        let a = axis.normalized();
        let wdir = n.cross(a);
        let basis = Basis::from_cols(a, wdir, n);
        let (diff_depth, top) = if channel {
            // Two dark lips either side; the diffuser sits recessed between them.
            for side in [-1.0f32, 1.0] {
                let off = wdir * (side * (width / 2.0 + CHANNEL_LIP / 2.0));
                self.add_xf(
                    Transform3D::new(basis, center + off + n * (CHANNEL_DEPTH / 2.0)),
                    Vector3::new(length + 0.02, CHANNEL_LIP, CHANNEL_DEPTH),
                    Slot::Trim,
                );
            }
            (DIFFUSER_DEPTH, DIFFUSER_DEPTH)
        } else {
            (0.006, 0.006)
        };
        self.add_xf(
            Transform3D::new(basis, center + n * (diff_depth / 2.0)),
            Vector3::new(length, width, diff_depth),
            slot,
        );
        self.stripes.push(StripeSeg {
            center: center + n * top,
            surface: center + n * 0.004,
            normal: n,
            axis: a,
            length,
            slot,
            range_scale,
            energy_scale,
            light_offset: Vector3::ZERO,
        });
    }

    /// Covers one face with panels separated by seams. The face's outer surface is at
    /// `face_center`; panels are `PANEL_DEPTH` thick going inward. `u × v` must equal `n`.
    #[allow(clippy::too_many_arguments)]
    fn panels(
        &mut self,
        face_center: Vector3,
        u: Vector3,
        v: Vector3,
        n: Vector3,
        u_len: f32,
        v_len: f32,
        panel_w: f32,
        panel_h: f32,
        slot: Slot,
    ) {
        let basis = Basis::from_cols(u, v, n);
        for (u0, u1) in cells(u_len, panel_w) {
            for (v0, v1) in cells(v_len, panel_h) {
                let uc = (u0 + u1) / 2.0 - u_len / 2.0;
                let vc = (v0 + v1) / 2.0 - v_len / 2.0;
                let c = face_center + u * uc + v * vc - n * (PANEL_DEPTH / 2.0);
                self.add_xf(
                    Transform3D::new(basis, c),
                    Vector3::new(
                        (u1 - u0 - SEAM).max(0.01),
                        (v1 - v0 - SEAM).max(0.01),
                        PANEL_DEPTH,
                    ),
                    slot,
                );
            }
        }
    }
}

/// Splits `len` into cells of `size` (last one may be shorter), centred on the span.
fn cells(len: f32, size: f32) -> Vec<(f32, f32)> {
    if size <= 0.01 || len <= size * 1.05 {
        return vec![(0.0, len)];
    }
    let n = (len / size).round().max(1.0) as i32;
    let step = len / n as f32;
    (0..n).map(|i| (i as f32 * step, (i + 1) as f32 * step)).collect()
}

/// Everything that affects the generated result.
#[derive(PartialEq, Clone, Debug)]
struct Settings {
    kind: PieceKind,
    surface: PieceSurface,
    length: f32,
    depth: f32,
    height: f32,
    thickness: f32,
    opening_width: f32,
    opening_height: f32,
    panel_width: f32,
    panel_height: f32,
    stripe_count: i32,
    stripe_vertical: bool,
    stripe_faces: StripeFaces,
    stripe_from: f32,
    stripe_to: f32,
    stripe_width: f32,
    stripe_color: Color,
    stripe_color_b: Color,
    stripe_energy: f32,
    edge_glow: bool,
    base_glow: bool,
    halo_width: f32,
    halo_intensity: f32,
    collision: bool,
}

impl Settings {
    fn hash(&self) -> i64 {
        let mut h = DefaultHasher::new();
        format!("{self:?}").hash(&mut h);
        h.finish() as i64
    }
}

#[derive(GodotClass)]
#[class(tool, base=Node3D)]
pub struct KitPiece {
    base: Base<Node3D>,

    #[export]
    kind: PieceKind,
    #[export]
    surface: PieceSurface,
    /// Along local X, metres.
    #[export]
    length: f32,
    /// Along local Z (floors, ceilings, blocks, stairs), metres.
    #[export]
    depth: f32,
    /// 0 = default for the kind (wall 4, half wall 1.1, stairs 2, railing 1.05 …).
    #[export]
    height: f32,
    /// 0 = default for the kind (wall 0.3, slab 0.2, pillar 0.6).
    #[export]
    thickness: f32,
    #[export]
    opening_width: f32,
    #[export]
    opening_height: f32,
    /// Panel / tile size; 0 = one flat surface.
    #[export]
    panel_width: f32,
    #[export]
    panel_height: f32,

    // ── neon ──
    #[export]
    stripe_count: i32,
    /// Vertical strips on walls/blocks/pillars; on floors/ceilings: run along Z instead of X.
    #[export]
    stripe_vertical: bool,
    #[export]
    stripe_faces: StripeFaces,
    /// Strips are spread evenly between these fractions of the height (or length).
    #[export(range = (0.0, 1.0))]
    stripe_from: f32,
    #[export(range = (0.0, 1.0))]
    stripe_to: f32,
    #[export]
    stripe_width: f32,
    #[export]
    stripe_color: Color,
    /// Every second strip uses this colour.
    #[export]
    stripe_color_b: Color,
    /// Brightness of the strip itself.
    #[export]
    stripe_energy: f32,
    /// Glowing lip along the top edge (walls, half walls, blocks).
    #[export]
    edge_glow: bool,
    /// Glowing kick strip along the bottom edge (walls, half walls, blocks).
    #[export]
    base_glow: bool,
    /// Width (m) of the soft glow painted on the surface around each strip. 0 = none.
    #[export]
    halo_width: f32,
    #[export]
    halo_intensity: f32,
    /// How much light the strips throw onto their surroundings in the bake.
    #[export]
    bake_light_energy: f32,
    #[export]
    bake_light_range: f32,

    #[export]
    collision: bool,
    /// Runtime glow in the air around strips (volumetric fog emission). Brightens with dust.
    #[export]
    air_glow: bool,
    #[export]
    air_glow_energy: f32,

    built: Option<Settings>,
    generated: Vec<Gd<Node>>,
}

const GEN_PREFIXES: [&str; 4] = ["_solid", "_neon", "_halo", "_body"];
const BAKE_LIGHT: &str = "_bakelight";

#[godot_api]
impl INode3D for KitPiece {
    fn init(base: Base<Node3D>) -> Self {
        let cyan = Color::from_rgb(0.1, 0.85, 1.0);
        Self {
            base,
            kind: PieceKind::Wall,
            surface: PieceSurface::Concrete,
            length: 2.0,
            depth: 2.0,
            height: 0.0,
            thickness: 0.0,
            opening_width: 1.6,
            opening_height: 2.6,
            panel_width: 2.0,
            panel_height: 2.0,
            stripe_count: 1,
            stripe_vertical: false,
            stripe_faces: StripeFaces::Both,
            stripe_from: 0.0,
            stripe_to: 1.0,
            stripe_width: 0.04,
            stripe_color: cyan,
            stripe_color_b: cyan,
            stripe_energy: 2.5,
            edge_glow: false,
            base_glow: false,
            halo_width: 0.5,
            halo_intensity: 0.45,
            bake_light_energy: 1.0,
            bake_light_range: 1.0,
            collision: true,
            air_glow: false,
            air_glow_energy: 1.0,
            built: None,
            generated: Vec::new(),
        }
    }

    fn ready(&mut self) {
        let editor = Engine::singleton().is_editor_hint();
        self.remove_named(&[BAKE_LIGHT]);

        // Reuse saved geometry (keeps the lightmap valid) unless settings changed.
        let existing = self.find_generated();
        let settings = self.settings();
        let saved_hash = if self.base().has_meta("kit_hash") {
            self.base().get_meta("kit_hash").try_to::<i64>().ok()
        } else {
            None
        };
        if !existing.is_empty() && (!editor || saved_hash == Some(settings.hash())) {
            self.generated = existing;
            self.built = Some(settings);
        } else {
            self.rebuild();
        }
        self.base_mut().set_process(editor);
        if !editor && self.air_glow {
            self.spawn_air_glow();
        }
    }

    fn process(&mut self, _delta: f64) {
        if self.built.as_ref() != Some(&self.settings()) {
            self.rebuild();
        }
    }
}

#[godot_api]
impl KitPiece {
    /// Rows of soft, bake-only lights along every strip. Not saved, not used at runtime.
    #[func]
    pub fn spawn_bake_lights(&mut self) {
        self.remove_named(&[BAKE_LIGHT]);
        let s = self.settings();
        let build = generate(&s);
        let energy = self.bake_light_energy;
        let range = self.bake_light_range;
        for seg in &build.stripes {
            let color = if seg.slot == Slot::StripeB {
                s.stripe_color_b
            } else {
                s.stripe_color
            };
            // Closer spacing and more stand-off than the strip width blends the
            // individual lights into one continuous wash.
            let spacing = 0.6;
            // Keep lights away from strip ends, which usually butt into another surface.
            let inset = (0.45f32).min(seg.length / 4.0);
            let span = seg.length - 2.0 * inset;
            let count = (span / spacing).round().max(1.0) as i32;
            let step = span / count as f32;
            let strip_energy = (s.stripe_energy / 2.5).clamp(0.2, 4.0);
            for k in 0..count {
                let idx = self.base().get_child_count();
                let along = -span / 2.0 + step * (k as f32 + 0.5);
                let mut pos = seg.center
                    + seg.axis * along
                    + seg.normal * (0.4 * seg.range_scale.min(1.0))
                    + seg.light_offset;
                // A light touching a surface bakes a blown-out spot; keep clear of the floor.
                if s.kind != PieceKind::Ceiling && s.kind != PieceKind::Stairs {
                    pos.y = pos.y.max(0.35);
                }
                let mut light = OmniLight3D::new_alloc();
                // Unique names: Godot renames duplicates to "@OmniLight3D@…", which
                // would hide them from cleanup.
                light.set_name(&format!("{BAKE_LIGHT}_{idx}"));
                light.set_meta("kit_bake_light", &true.to_variant());
                light.set_color(color);
                light.set_bake_mode(light_3d::BakeMode::STATIC);
                light.set_param(
                    light_3d::Param::ENERGY,
                    0.5 * energy * strip_energy * seg.energy_scale * (step / spacing),
                );
                light.set_param(light_3d::Param::RANGE, 3.5 * range * seg.range_scale);
                light.set_param(light_3d::Param::SIZE, 0.12 * seg.range_scale.min(1.0));
                light.set_param(light_3d::Param::ATTENUATION, 1.6);
                light.set_shadow(true);
                light.set_position(pos);
                self.base_mut().add_child(&light);
                // The lightmapper skips ownerless nodes; owned only for the bake,
                // the plugin clears them again before the scene is saved.
                if let Some(owner) = self.scene_owner() {
                    light.set_owner(&owner);
                }
            }
        }
    }

    #[func]
    pub fn clear_bake_lights(&mut self) {
        self.remove_named(&[BAKE_LIGHT]);
    }

    /// Force regeneration (e.g. after editing the kit materials).
    #[func]
    pub fn regenerate(&mut self) {
        self.rebuild();
    }
}

impl KitPiece {
    /// A soft emissive fog box hugging each strip, so the neon glows in the air.
    fn spawn_air_glow(&mut self) {
        let s = self.settings();
        let build = generate(&s);
        for seg in &build.stripes {
            let color = if seg.slot == Slot::StripeB {
                s.stripe_color_b
            } else {
                s.stripe_color
            };
            let k = 0.6
                * self.air_glow_energy
                * seg.energy_scale
                * (s.stripe_energy / 2.5).clamp(0.2, 3.0);
            let base = Color::from_rgb(color.r * k, color.g * k, color.b * k);
            let width = (s.halo_width * 1.8).max(0.4) * seg.range_scale.min(1.0).max(0.4);
            let depth = 0.7 * seg.range_scale.min(1.0).max(0.4);

            let mut mat = FogMaterial::new_gd();
            mat.set_density(0.01);
            mat.set_albedo(color);
            mat.set_emission(base);
            mat.set_edge_fade(1.0);
            let mut vol = FogVolume::new_alloc();
            vol.set_name("_airglow");
            vol.set_size(Vector3::new(seg.length + 0.3, width, depth));
            vol.set_material(&mat);
            vol.set_meta("base_emission", &base.to_variant());
            vol.add_to_group(crate::fx::NEON_HAZE_GROUP);
            let wdir = seg.normal.cross(seg.axis);
            vol.set_transform(Transform3D::new(
                Basis::from_cols(seg.axis, wdir, seg.normal),
                seg.surface + seg.normal * (depth / 2.0),
            ));
            self.base_mut().add_child(&vol);
        }
    }

    fn settings(&self) -> Settings {
        Settings {
            kind: self.kind,
            surface: self.surface,
            length: self.length,
            depth: self.depth,
            height: self.height,
            thickness: self.thickness,
            opening_width: self.opening_width,
            opening_height: self.opening_height,
            panel_width: self.panel_width,
            panel_height: self.panel_height,
            stripe_count: self.stripe_count,
            stripe_vertical: self.stripe_vertical,
            stripe_faces: self.stripe_faces,
            stripe_from: self.stripe_from,
            stripe_to: self.stripe_to,
            stripe_width: self.stripe_width,
            stripe_color: self.stripe_color,
            stripe_color_b: self.stripe_color_b,
            stripe_energy: self.stripe_energy,
            edge_glow: self.edge_glow,
            base_glow: self.base_glow,
            halo_width: self.halo_width,
            halo_intensity: self.halo_intensity,
            collision: self.collision,
        }
    }

    fn find_generated(&self) -> Vec<Gd<Node>> {
        self.base()
            .get_children()
            .iter_shared()
            .filter(|c| {
                let name = c.get_name().to_string();
                GEN_PREFIXES.iter().any(|p| name.starts_with(p))
            })
            .collect()
    }

    fn remove_named(&mut self, prefixes: &[&str]) {
        for mut child in self.base().get_children().iter_shared() {
            let name = child.get_name().to_string();
            let tagged = prefixes.contains(&BAKE_LIGHT) && child.has_meta("kit_bake_light");
            if tagged || prefixes.iter().any(|p| name.starts_with(p)) {
                self.base_mut().remove_child(&child);
                child.queue_free();
            }
        }
    }

    fn rebuild(&mut self) {
        self.generated.clear();
        self.remove_named(&GEN_PREFIXES);
        let s = self.settings();
        let build = generate(&s);
        self.spawn(&s, &build);
        let hash = s.hash();
        self.base_mut().set_meta("kit_hash", &hash.to_variant());
        self.built = Some(s);
    }

    fn spawn(&mut self, s: &Settings, build: &Build) {
        let base_mat = base_material(s.surface);
        let trim_mat = trim_material();
        let stripe_a = stripe_material(s.stripe_color, s.stripe_energy);
        let stripe_b = if s.stripe_color_b == s.stripe_color {
            stripe_a.clone()
        } else {
            stripe_material(s.stripe_color_b, s.stripe_energy)
        };

        // Lightmap UVs can only be generated in the editor; saved meshes keep them.
        let unwrap = Os::singleton().has_feature("editor");

        let solid = build_mesh(
            &build.boxes,
            &[(Slot::Base, base_mat), (Slot::Trim, trim_mat)],
            unwrap,
        );
        let neon = build_mesh(
            &build.boxes,
            &[(Slot::StripeA, stripe_a), (Slot::StripeB, stripe_b)],
            unwrap,
        );

        if let Some(mesh) = solid {
            let mut mi = MeshInstance3D::new_alloc();
            mi.set_name("_solid");
            mi.set_mesh(&mesh);
            self.adopt(mi.upcast());
        }
        if let Some(mesh) = neon {
            let mut mi = MeshInstance3D::new_alloc();
            mi.set_name("_neon");
            mi.set_mesh(&mesh);
            mi.set_cast_shadows_setting(ShadowCastingSetting::OFF);
            self.adopt(mi.upcast());
        }

        if s.halo_width > 0.01 && s.halo_intensity > 0.0 {
            if let Some(mesh) = build_halo(s, &build.stripes) {
                let mut mi = MeshInstance3D::new_alloc();
                mi.set_name("_halo");
                mi.set_mesh(&mesh);
                mi.set_material_override(&load_or("res://assets/kit/neon_halo.tres", s.stripe_color));
                mi.set_cast_shadows_setting(ShadowCastingSetting::OFF);
                // Pure glow: not part of the bake.
                mi.set_gi_mode(godot::classes::geometry_instance_3d::GiMode::DISABLED);
                self.adopt(mi.upcast());
            }
        }

        if s.collision && !build.colliders.is_empty() {
            let mut body = StaticBody3D::new_alloc();
            body.set_name("_body");
            let mut shapes = Vec::new();
            for (xform, size) in &build.colliders {
                let mut shape = BoxShape3D::new_gd();
                shape.set_size(*size);
                let mut cs = CollisionShape3D::new_alloc();
                cs.set_shape(&shape);
                cs.set_transform(*xform);
                body.add_child(&cs);
                shapes.push(cs);
            }
            self.adopt(body.clone().upcast());
            if let Some(owner) = self.scene_owner() {
                for mut cs in shapes {
                    cs.set_owner(&owner);
                }
            }
        }
    }

    /// In the editor, generated nodes are owned by the scene so they're saved with it.
    fn scene_owner(&self) -> Option<Gd<Node>> {
        if !Engine::singleton().is_editor_hint() {
            return None;
        }
        self.base().get_owner()
    }

    fn adopt(&mut self, node: Gd<Node>) {
        self.base_mut().add_child(&node);
        if let Some(owner) = self.scene_owner() {
            let mut n = node.clone();
            n.set_owner(&owner);
        }
        self.generated.push(node);
    }
}

fn build_mesh(
    boxes: &[BoxSpec],
    slots: &[(Slot, Gd<Material>)],
    unwrap: bool,
) -> Option<Gd<ArrayMesh>> {
    let mut mesh = ArrayMesh::new_gd();
    for (slot, mat) in slots {
        let mine: Vec<&BoxSpec> = boxes.iter().filter(|b| b.slot == *slot).collect();
        if mine.is_empty() {
            continue;
        }
        let mut st = SurfaceTool::new_gd();
        st.begin(PrimitiveType::TRIANGLES);
        for b in mine {
            let mut bm = BoxMesh::new_gd();
            bm.set_size(b.size);
            st.append_from(&bm.upcast::<Mesh>(), 0, b.xform);
        }
        st.commit_ex().existing(&mesh).done();
        let idx = mesh.get_surface_count() - 1;
        mesh.surface_set_material(idx, mat);
    }
    if mesh.get_surface_count() == 0 {
        return None;
    }
    if unwrap {
        // ~8 texels per metre; LightmapGI's texel_scale tunes it further.
        mesh.lightmap_unwrap(Transform3D::IDENTITY, 0.125);
    }
    Some(mesh)
}

/// Flat quads on the surface around each strip; UV.y across, vertex colour = strip colour.
fn build_halo(s: &Settings, stripes: &[StripeSeg]) -> Option<Gd<ArrayMesh>> {
    if stripes.is_empty() {
        return None;
    }
    let mut st = SurfaceTool::new_gd();
    st.begin(PrimitiveType::TRIANGLES);
    for seg in stripes {
        let color = if seg.slot == Slot::StripeB {
            s.stripe_color_b
        } else {
            s.stripe_color
        };
        let width = s.halo_width * seg.range_scale.min(1.0);
        let alpha = s.halo_intensity * seg.energy_scale * (s.stripe_energy / 2.5).clamp(0.2, 3.0);
        let wdir = seg.normal.cross(seg.axis);
        // Painted just off the surface the strip is mounted on.
        let base = seg.surface;
        let half_l = seg.axis * (seg.length / 2.0 + width * 0.25);
        let half_w = wdir * (width / 2.0);
        let corners = [
            (base - half_l - half_w, Vector2::new(0.0, 0.0)),
            (base + half_l - half_w, Vector2::new(1.0, 0.0)),
            (base + half_l + half_w, Vector2::new(1.0, 1.0)),
            (base - half_l + half_w, Vector2::new(0.0, 1.0)),
        ];
        // Wind so the quad faces along the strip's normal.
        let order: [usize; 6] = if (corners[1].0 - corners[0].0)
            .cross(corners[2].0 - corners[0].0)
            .dot(seg.normal)
            > 0.0
        {
            [0, 2, 1, 0, 3, 2]
        } else {
            [0, 1, 2, 0, 2, 3]
        };
        for i in order {
            st.set_color(Color::from_rgba(color.r, color.g, color.b, alpha));
            st.set_normal(seg.normal);
            st.set_uv(corners[i].1);
            st.add_vertex(corners[i].0);
        }
    }
    st.commit()
}

pub(crate) fn load_or(path: &str, fallback: Color) -> Gd<Material> {
    // Loaded resources are cached by Godot, so every piece shares one material.
    if let Ok(mat) = try_load::<Material>(path) {
        return mat;
    }
    let mut mat = StandardMaterial3D::new_gd();
    mat.set_albedo(fallback);
    mat.upcast()
}

pub(crate) fn base_material(surface: PieceSurface) -> Gd<Material> {
    match surface {
        PieceSurface::Concrete => load_or(
            "res://assets/kit/kit_concrete.tres",
            Color::from_rgb(0.12, 0.12, 0.12),
        ),
        PieceSurface::Metal => load_or(
            "res://assets/kit/kit_metal.tres",
            Color::from_rgb(0.1, 0.1, 0.11),
        ),
    }
}

pub(crate) fn trim_material() -> Gd<Material> {
    load_or(
        "res://assets/kit/kit_trim.tres",
        Color::from_rgb(0.03, 0.03, 0.035),
    )
}

pub(crate) fn stripe_material(color: Color, energy: f32) -> Gd<Material> {
    let mut mat = StandardMaterial3D::new_gd();
    // Faint body colour so the diffuser reads as a frosted tube, not a hole.
    mat.set_albedo(Color::from_rgb(color.r * 0.3, color.g * 0.3, color.b * 0.3));
    mat.set_roughness(0.4);
    mat.set_feature(base_material_3d::Feature::EMISSION, true);
    mat.set_emission(color);
    mat.set_emission_energy_multiplier(energy);
    mat.upcast()
}

/// Evenly spread `n` positions between `from` and `to` (exclusive ends).
fn spread(n: i32, from: f32, to: f32) -> Vec<f32> {
    (0..n.max(0))
        .map(|i| from + (to - from) * (i as f32 + 1.0) / (n as f32 + 1.0))
        .collect()
}

fn stripe_slot(i: usize) -> Slot {
    if i % 2 == 0 {
        Slot::StripeA
    } else {
        Slot::StripeB
    }
}

const X: Vector3 = Vector3::RIGHT;
const Y: Vector3 = Vector3::UP;
const Z: Vector3 = Vector3::BACK;

fn generate(s: &Settings) -> Build {
    let mut b = Build::default();
    let l = s.length.max(0.05);
    let d = s.depth.max(0.05);
    let w = s.stripe_width.max(0.005);
    let paneled = s.panel_width > 0.01;

    match s.kind {
        PieceKind::Wall | PieceKind::HalfWall | PieceKind::Doorway => {
            let h = if s.height > 0.0 {
                s.height
            } else if s.kind == PieceKind::HalfWall {
                1.1
            } else {
                4.0
            };
            let t = if s.thickness > 0.0 { s.thickness } else { 0.3 };
            let doorway = s.kind == PieceKind::Doorway;

            let (ow, oh) = (
                s.opening_width.min(l - 0.1).max(0.1),
                s.opening_height.min(h),
            );
            let gap = ((l - ow) / 2.0, (l + ow) / 2.0);
            let spans_at = |y: f32| -> Vec<(f32, f32)> {
                if doorway && y < oh {
                    vec![(0.0, gap.0), (gap.1, l)]
                } else {
                    vec![(0.0, l)]
                }
            };

            let mut faces = Vec::new();
            if s.stripe_faces != StripeFaces::Back {
                faces.push(1.0f32);
            }
            if s.stripe_faces != StripeFaces::Front {
                faces.push(-1.0f32);
            }

            if doorway {
                for (x0, x1) in [(0.0, gap.0), (gap.1, l)] {
                    b.solid(
                        Vector3::new((x0 + x1) / 2.0, h / 2.0, 0.0),
                        Vector3::new(x1 - x0, h, t),
                        Slot::Base,
                    );
                }
                if h > oh {
                    b.solid(
                        Vector3::new(l / 2.0, (oh + h) / 2.0, 0.0),
                        Vector3::new(ow, h - oh, t),
                        Slot::Base,
                    );
                }
                // glowing frame around the opening
                if s.stripe_count > 0 {
                    for f in &faces {
                        let z = f * t / 2.0;
                        let n = Z * *f;
                        for x in [gap.0 - 0.05, gap.1 + 0.05] {
                            b.neon(Vector3::new(x, oh / 2.0, z), n, Y, oh, w, Slot::StripeA, true);
                        }
                        b.neon(Vector3::new(l / 2.0, oh + 0.05, z), n, X, ow + 0.1 + w, w, Slot::StripeA, true);
                    }
                }
            } else if paneled {
                // dark core, panels on both faces
                b.add(
                    Vector3::new(l / 2.0, h / 2.0, 0.0),
                    Vector3::new(l, h, t - 2.0 * PANEL_DEPTH + 0.002),
                    Slot::Trim,
                );
                b.collide(Vector3::new(l / 2.0, h / 2.0, 0.0), Vector3::new(l, h, t));
                b.panels(Vector3::new(l / 2.0, h / 2.0, t / 2.0), X, Y, Z, l, h, s.panel_width, s.panel_height, Slot::Base);
                b.panels(Vector3::new(l / 2.0, h / 2.0, -t / 2.0), -X, Y, -Z, l, h, s.panel_width, s.panel_height, Slot::Base);
                // cap the top so the core doesn't show
                b.add(
                    Vector3::new(l / 2.0, h - 0.01, 0.0),
                    Vector3::new(l, 0.02, t),
                    Slot::Base,
                );
            } else {
                b.solid(
                    Vector3::new(l / 2.0, h / 2.0, 0.0),
                    Vector3::new(l, h, t),
                    Slot::Base,
                );
            }

            if !doorway {
                if s.stripe_vertical {
                    for (i, x) in spread(s.stripe_count, s.stripe_from * l, s.stripe_to * l)
                        .into_iter()
                        .enumerate()
                    {
                        for f in &faces {
                            b.neon(Vector3::new(x, h / 2.0, f * t / 2.0), Z * *f, Y, h - 0.1, w, stripe_slot(i), true);
                        }
                    }
                } else {
                    for (i, y) in spread(s.stripe_count, s.stripe_from * h, s.stripe_to * h)
                        .into_iter()
                        .enumerate()
                    {
                        for (x0, x1) in spans_at(y) {
                            for f in &faces {
                                b.neon(
                                    Vector3::new((x0 + x1) / 2.0, y, f * t / 2.0),
                                    Z * *f,
                                    X,
                                    x1 - x0 - 0.06,
                                    w,
                                    stripe_slot(i),
                                    true,
                                );
                            }
                        }
                    }
                }
            }
            for f in &faces {
                if s.edge_glow {
                    b.neon(Vector3::new(l / 2.0, h - 0.07, f * t / 2.0), Z * *f, X, l - 0.06, w, Slot::StripeA, true);
                }
                if s.base_glow {
                    for (x0, x1) in spans_at(0.05) {
                        b.neon(Vector3::new((x0 + x1) / 2.0, 0.07, f * t / 2.0), Z * *f, X, x1 - x0 - 0.06, w, Slot::StripeB, true);
                    }
                }
            }
        }

        PieceKind::Floor | PieceKind::Ceiling => {
            let t = if s.thickness > 0.0 { s.thickness } else { 0.2 };
            let floor = s.kind == PieceKind::Floor;
            let up = if floor { 1.0 } else { -1.0 };
            let n = Y * up;
            // Collision: full slab with its surface at y = 0.
            b.collide(Vector3::new(l / 2.0, -up * t / 2.0, d / 2.0), Vector3::new(l, t, d));
            if paneled && t > PANEL_DEPTH * 2.0 {
                b.add(
                    Vector3::new(l / 2.0, -up * (t + PANEL_DEPTH) / 2.0, d / 2.0),
                    Vector3::new(l, t - PANEL_DEPTH, d),
                    Slot::Trim,
                );
                // tiles: u = X, v = -Z for floor (X × -Z = Y), v = Z for ceiling (X × Z = -Y)
                let v = if floor { -Z } else { Z };
                b.panels(Vector3::new(l / 2.0, 0.0, d / 2.0), X, v, n, l, d, s.panel_width, s.panel_width, Slot::Base);
            } else {
                b.add(Vector3::new(l / 2.0, -up * t / 2.0, d / 2.0), Vector3::new(l, t, d), Slot::Base);
            }
            // Floors get flush inlays, ceilings get light fixtures in housings.
            let channel = !floor;
            if s.stripe_vertical {
                for (i, x) in spread(s.stripe_count, s.stripe_from * l, s.stripe_to * l)
                    .into_iter()
                    .enumerate()
                {
                    b.neon_ex(Vector3::new(x, 0.0, d / 2.0), n, Z, d - 0.1, w, stripe_slot(i), channel, if floor { 0.6 } else { 1.6 }, 1.0);
                }
            } else {
                for (i, z) in spread(s.stripe_count, s.stripe_from * d, s.stripe_to * d)
                    .into_iter()
                    .enumerate()
                {
                    b.neon_ex(Vector3::new(l / 2.0, 0.0, z), n, X, l - 0.1, w, stripe_slot(i), channel, if floor { 0.6 } else { 1.6 }, 1.0);
                }
            }
        }

        PieceKind::Block => {
            let h = if s.height > 0.0 { s.height } else { 2.0 };
            b.collide(Vector3::new(l / 2.0, h / 2.0, d / 2.0), Vector3::new(l, h, d));
            // (face centre, u, normal, face width)
            let sides = [
                (Vector3::new(l / 2.0, h / 2.0, d), X, Z, l),
                (Vector3::new(l / 2.0, h / 2.0, 0.0), -X, -Z, l),
                (Vector3::new(l, h / 2.0, d / 2.0), -Z, X, d),
                (Vector3::new(0.0, h / 2.0, d / 2.0), Z, -X, d),
            ];
            if paneled {
                b.add(
                    Vector3::new(l / 2.0, h / 2.0, d / 2.0),
                    Vector3::new(l - 2.0 * PANEL_DEPTH + 0.002, h, d - 2.0 * PANEL_DEPTH + 0.002),
                    Slot::Trim,
                );
                for (c, u, n, fw) in sides {
                    b.panels(c, u, Y, n, fw, h, s.panel_width, s.panel_height, Slot::Base);
                }
            } else {
                b.add(Vector3::new(l / 2.0, h / 2.0, d / 2.0), Vector3::new(l, h, d), Slot::Base);
            }
            for (c, u, n, fw) in sides {
                let along = u.abs();
                if s.stripe_vertical {
                    for (i, p) in spread(s.stripe_count, -fw / 2.0 + s.stripe_from * fw, -fw / 2.0 + s.stripe_to * fw)
                        .into_iter()
                        .enumerate()
                    {
                        b.neon(c + along * p, n, Y, h - 0.1, w, stripe_slot(i), true);
                    }
                } else {
                    for (i, y) in spread(s.stripe_count, s.stripe_from * h, s.stripe_to * h)
                        .into_iter()
                        .enumerate()
                    {
                        b.neon(Vector3::new(c.x, y, c.z), n, along, fw - 0.06, w, stripe_slot(i), true);
                    }
                }
                if s.edge_glow {
                    b.neon(Vector3::new(c.x, h - 0.07, c.z), n, along, fw - 0.06, w, Slot::StripeA, true);
                }
                if s.base_glow {
                    b.neon(Vector3::new(c.x, 0.07, c.z), n, along, fw - 0.06, w, Slot::StripeB, true);
                }
            }
        }

        PieceKind::Pillar => {
            let h = if s.height > 0.0 { s.height } else { 4.0 };
            let p = if s.thickness > 0.0 { s.thickness } else { 0.6 };
            b.solid(Vector3::new(0.0, h / 2.0, 0.0), Vector3::new(p, h, p), Slot::Base);
            // metal foot and cap
            for y in [0.06, h - 0.06] {
                b.add(Vector3::new(0.0, y, 0.0), Vector3::new(p + 0.06, 0.12, p + 0.06), Slot::Trim);
            }
            let e = p / 2.0;
            let sides = [(Z, X), (-Z, -X), (X, -Z), (-X, Z)];
            for (n, u) in sides {
                if s.stripe_vertical {
                    for (i, o) in spread(s.stripe_count, -p / 2.0, p / 2.0).into_iter().enumerate() {
                        b.neon(n * e + u * o + Y * (h / 2.0), n, Y, h - 0.4, w, stripe_slot(i), true);
                    }
                } else {
                    for (i, y) in spread(s.stripe_count, s.stripe_from * h, s.stripe_to * h)
                        .into_iter()
                        .enumerate()
                    {
                        b.neon(n * e + Y * y, n, u, p - 0.04, w, stripe_slot(i), true);
                    }
                }
            }
        }

        PieceKind::Stairs => {
            let h = if s.height > 0.0 { s.height } else { 2.0 };
            let steps = ((h / 0.18).round() as i32).max(1);
            let sh = h / steps as f32;
            let sd = d / steps as f32;
            let st = 0.07; // stringer thickness
            let inner = (l - 2.0 * st).max(0.2);
            let slope = h.atan2(d);
            let run = (d * d + h * h).sqrt();
            let basis = Basis::from_axis_angle(X, -slope);
            let slope_dir = basis * Z;
            let slope_up = basis * Y;

            for i in 0..steps {
                let top = (i + 1) as f32 * sh;
                let front = i as f32 * sd;
                // tread with a nosing that overhangs the riser
                b.add(
                    Vector3::new(l / 2.0, top - 0.025, front + sd / 2.0 - 0.02),
                    Vector3::new(inner, 0.05, sd + 0.04),
                    Slot::Base,
                );
                // riser, set back under the nosing
                let riser_h = sh - 0.05;
                b.add(
                    Vector3::new(l / 2.0, top - 0.05 - riser_h / 2.0, front + 0.05),
                    Vector3::new(inner, riser_h, 0.025),
                    Slot::Trim,
                );
                // soft light tucked under the nosing, washing down the riser
                if s.stripe_count > 0 {
                    b.neon_ex(
                        Vector3::new(l / 2.0, top - 0.05, front + 0.0),
                        -Y,
                        X,
                        inner - 0.12,
                        0.012,
                        stripe_slot(0),
                        false,
                        0.35,
                        0.35,
                    );
                    if let Some(seg) = b.stripes.last_mut() {
                        seg.light_offset = -Z * 0.2;
                    }
                }
            }

            // Side stringers following the slope, with a strip along their outer face.
            let line_mid = Vector3::new(0.0, h / 2.0 + sh * 0.5, d / 2.0);
            for x in [st / 2.0, l - st / 2.0] {
                let c = Vector3::new(x, line_mid.y, line_mid.z);
                b.add_xf(Transform3D::new(basis, c), Vector3::new(st, 0.34, run - 0.05), Slot::Trim);
                if s.stripe_count > 1 {
                    let out = if x < l / 2.0 { -X } else { X };
                    b.neon(c + out * (st / 2.0) + slope_up * 0.05, out, slope_dir, run - 0.4, 0.02, Slot::StripeB, true);
                }
            }
            // Underside plate, so it reads as a floating stair from the side.
            b.add_xf(
                Transform3D::new(basis, Vector3::new(l / 2.0, h / 2.0, d / 2.0) - slope_up * 0.09),
                Vector3::new(inner, 0.03, run - 0.1),
                Slot::Trim,
            );

            // Walk on a smooth ramp through the back edges of the treads.
            let thick = 0.12;
            let center = Vector3::new(l / 2.0, h / 2.0, d / 2.0) - slope_up * (thick / 2.0);
            b.colliders
                .push((Transform3D::new(basis, center), Vector3::new(l, thick, run)));
        }

        PieceKind::Railing => {
            let h = if s.height > 0.0 { s.height } else { 1.05 };
            let posts = (l / 1.2).ceil().max(1.0) as i32;
            for k in 0..=posts {
                let x = ((k as f32 / posts as f32) * l).clamp(0.03, l - 0.03);
                b.add(Vector3::new(x, h / 2.0, 0.0), Vector3::new(0.045, h, 0.045), Slot::Trim);
            }
            b.add(Vector3::new(l / 2.0, h, 0.0), Vector3::new(l, 0.045, 0.07), Slot::Base);
            b.add(Vector3::new(l / 2.0, h * 0.55, 0.0), Vector3::new(l, 0.025, 0.025), Slot::Trim);
            b.add(Vector3::new(l / 2.0, 0.12, 0.0), Vector3::new(l, 0.025, 0.025), Slot::Trim);
            for i in 0..s.stripe_count.clamp(0, 1) {
                b.neon(Vector3::new(l / 2.0, h - 0.0225, 0.0), -Y, X, l - 0.05, 0.015, stripe_slot(i as usize), false);
            }
            b.collide(Vector3::new(l / 2.0, h / 2.0, 0.0), Vector3::new(l, h, 0.1));
        }
    }
    b
}
