# Builds the enemy combat drone and exports it to godot/assets/enemies/drone.glb.
#
#   blender -b -P tools/blender/drone.py                  # export
#   blender -b -P tools/blender/drone.py -- --preview DIR   # export + preview renders
#
# Quad-ducted hover drone: smooth egg hull with an armoured top shell, a single eye in
# a dark visor, four arms out to shrouded rotors, an underslung twin-barrel gun pod.
# Animated in code (rust/src/drone.rs), so the parts that move are separate objects:
#   Body            hull, arms, ducts (everything rigid)
#   Eye             emissive lens (its glow is driven per state)
#   Rotor0..Rotor3  blades, origin on the duct axis (spin about local up)
#   Gun             pod, origin on its pivot (pitches to aim) → child empty "Muzzle"
# Blender +Y is the drone's front (Godot -Z after export).

import math
import os
import sys

import bpy
from mathutils import Euler, Matrix, Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import viewmodels as vm  # noqa: E402  (shared smooth-modelling helpers)

OUT = os.path.join(vm.ROOT, "godot", "assets", "enemies")

vm.PALETTE.update({
    "hull": ((0.68, 0.7, 0.73), None, 0),
    "hull_dark": ((0.07, 0.075, 0.085), None, 0),
    "hull_mid": ((0.2, 0.21, 0.24), None, 0),
    "accent": ((0.92, 0.36, 0.06), (1.0, 0.42, 0.08), 0.7),
    "glass": ((0.015, 0.02, 0.03), None, 0),
    "eye": ((0.0, 0.0, 0.0), (1.0, 0.12, 0.2), 6.0),
    "thrust": ((0.0, 0.0, 0.0), (0.2, 0.85, 1.0), 4.0),
    "nav_r": ((0.0, 0.0, 0.0), (1.0, 0.1, 0.1), 4.0),
    "nav_g": ((0.0, 0.0, 0.0), (0.1, 1.0, 0.35), 4.0),
    "metal": ((0.34, 0.35, 0.38), None, 0),
})

DUCTS = [Vector((x * 0.3, y * 0.22, 0.03)) for y in (1, -1) for x in (-1, 1)]
DUCT_R = 0.105
GUN_PIVOT = Vector((0.0, 0.07, -0.105))


def torus(center, major, minor, material, scale_z=1.0):
    bpy.ops.mesh.primitive_torus_add(major_radius=major, minor_radius=minor, major_segments=56,
                                     minor_segments=18, location=center)
    o = bpy.context.object
    o.scale = (1, 1, scale_z)
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    return vm._finish(o, material, 70)


def shell(center, size_front, size_back, z0, z1, material, bevel):
    """Rounded armour shell: a box cage narrower at the front, bevelled + subdivided."""
    c = Vector(center)
    (wf, yf), (wb, yb) = size_front, size_back
    v = []
    for y, w in ((-yb, wb), (yf, wf)):
        for x in (-w, w):
            for z in (z0, z1):
                v.append(c + Vector((x, y, z)))
    # vm.blob wants corner order: (sd, sw, sn) nested like the hand palm
    order = [v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]]
    return vm.blob(order, material, bevel)


def build_drone():
    # every part made before the join below belongs to the rigid body
    keep = lambda o: o

    # ── hull ──
    keep(vm.ball((0, 0, 0), 1.0, "hull_mid", scale=(0.17, 0.25, 0.12)))
    keep(shell((0, 0.0, 0), (0.1, 0.2), (0.15, 0.2), 0.035, 0.125, "hull", 0.035))      # top armour
    keep(shell((0, 0.0, 0), (0.09, 0.18), (0.13, 0.19), -0.125, -0.05, "hull", 0.03))  # belly armour
    # accent stripes + panel seams on the top shell
    for x in (-0.05, 0.05):
        keep(vm.rbox((x, -0.02, 0.127), (0.012, 0.26, 0.004), material="accent", bevel=0.0015))
    keep(vm.rbox((0, 0.06, 0.128), (0.16, 0.002, 0.003), material="hull_dark", bevel=0.0))
    keep(vm.rbox((0, -0.09, 0.128), (0.2, 0.002, 0.003), material="hull_dark", bevel=0.0))
    # visor recess around the eye
    keep(vm.cyl((0, 0.205, 0.005), (0, 0.245, 0.005), 0.082, material="hull_dark", r1=0.07, verts=48, cap_bevel=0.006))
    torus((0, 0.244, 0.005), 0.07, 0.007, "hull").rotation_euler = (math.radians(90), 0, 0)
    # rear thrusters
    for x in (-0.065, 0.065):
        keep(vm.cyl((x, -0.24, 0.0), (x, -0.27, 0.0), 0.034, material="hull_dark", r1=0.03, verts=32, cap_bevel=0.004))
        keep(vm.cyl((x, -0.268, 0.0), (x, -0.273, 0.0), 0.022, material="thrust", verts=32))
    # belly sensor dome
    keep(vm.ball((0, 0.13, -0.095), 0.04, "glass", scale=(1, 1, 0.8)))
    # antennas
    for x, h in ((0.06, 0.13), (0.085, 0.09)):
        keep(vm.cyl((x, -0.12, 0.11), (x + 0.02, -0.16, 0.11 + h), 0.0032, material="metal", verts=10))
    keep(vm.ball((0.08, -0.16, 0.24), 0.007, "nav_r"))

    # ── arms + ducts ──
    for i, d in enumerate(DUCTS):
        root = Vector((math.copysign(0.11, d.x), math.copysign(0.09, d.y), 0.02))
        tip = d - Vector((math.copysign(DUCT_R - 0.01, d.x), 0, 0)) * 0.9
        keep(vm.cyl(root, tip, 0.024, material="hull_mid", r1=0.018, verts=24))
        keep(vm.ball(root, 0.03, "hull_mid"))
        # arm fairing on top
        vm.capsule(root + Vector((0, 0, 0.012)), tip + Vector((0, 0, 0.01)), 0.016, 0.012, "hull")
        # shroud: a tall rounded ring, accent lip on top, thrust glow underneath
        keep(torus(d, DUCT_R, 0.017, "hull", scale_z=2.0))
        keep(torus(d + Vector((0, 0, 0.034)), DUCT_R, 0.006, "accent"))
        keep(torus(d + Vector((0, 0, -0.034)), DUCT_R - 0.004, 0.004, "thrust"))
        # motor pod on two struts
        keep(vm.cyl(d + Vector((0, 0, -0.03)), d + Vector((0, 0, 0.0)), 0.022, material="hull_dark", r1=0.018, verts=24))
        for a in (0, 90):
            r = Matrix.Rotation(math.radians(a), 3, "Z") @ Vector((DUCT_R, 0, 0))
            keep(vm.cyl(d - r + Vector((0, 0, -0.02)), d + r + Vector((0, 0, -0.02)), 0.0045, material="hull_dark", verts=10))
        # nav light on the outer rim: red left, green right
        out = Vector((math.copysign(1, d.x), 0, 0))
        keep(vm.ball(d + out * (DUCT_R + 0.017), 0.008, "nav_r" if d.x < 0 else "nav_g"))

    body_obj = vm.join("Body")

    # ── eye ──
    vm.cyl((0, 0.236, 0.005), (0, 0.247, 0.005), 0.042, material="glass", verts=40, cap_bevel=0.003)
    vm.cyl((0, 0.245, 0.005), (0, 0.249, 0.005), 0.024, material="eye", verts=40)
    torus((0, 0.246, 0.005), 0.034, 0.003, "eye")
    vm._parts[-1].rotation_euler = (math.radians(90), 0, 0)
    eye = vm.join("Eye")

    # ── rotors ──
    rotors = []
    for i, d in enumerate(DUCTS):
        vm.cyl(d + Vector((0, 0, -0.004)), d + Vector((0, 0, 0.012)), 0.02, material="metal", verts=24, cap_bevel=0.003)
        for k in range(3):
            a = math.radians(k * 120)
            r = Vector((math.cos(a), math.sin(a), 0))
            c = d + r * (DUCT_R * 0.52) + Vector((0, 0, 0.004))
            vm.rbox(c, (0.07, 0.02, 0.0035), basis=(Matrix.Rotation(a, 3, "Z") @ Matrix.Rotation(math.radians(18), 3, "X")),
                    material="hull_dark", bevel=0.0015)
        rotors.append(vm.join("Rotor%d" % i, origin=d))

    # ── gun pod ──
    p = GUN_PIVOT
    vm.rbox(p + Vector((0, -0.01, 0.025)), (0.05, 0.05, 0.03), material="hull_dark", bevel=0.01)      # yoke
    vm.ball(p, 0.03, "hull_mid")
    vm.capsule(p + Vector((0, 0.005, -0.01)), p + Vector((0, 0.13, -0.012)), 0.034, 0.03, "hull")
    vm.rbox(p + Vector((0, 0.07, -0.01)), (0.072, 0.07, 0.012), material="accent", bevel=0.004)
    for x in (-0.014, 0.014):
        vm.cyl(p + Vector((x, 0.12, -0.012)), p + Vector((x, 0.235, -0.012)), 0.0095, material="metal", verts=20)
        vm.cyl(p + Vector((x, 0.215, -0.012)), p + Vector((x, 0.238, -0.012)), 0.0125, material="hull_dark", verts=20, cap_bevel=0.002)
        vm.cyl(p + Vector((x, 0.236, -0.012)), p + Vector((x, 0.2395, -0.012)), 0.006, material="glass", verts=16)
    gun = vm.join("Gun", origin=p)
    bpy.ops.object.empty_add(type="PLAIN_AXES", location=p + Vector((0, 0.245, -0.012)))
    muzzle = bpy.context.object
    muzzle.name = "Muzzle"
    muzzle.parent = gun
    muzzle.matrix_parent_inverse = Matrix.Identity(4)
    muzzle.location = Vector((0, 0.245, -0.012))
    return [body_obj, eye, gun, muzzle] + rotors


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    prev = argv[argv.index("--preview") + 1] if "--preview" in argv else None
    vm.reset()
    parts = build_drone()
    os.makedirs(OUT, exist_ok=True)
    bpy.ops.object.select_all(action="DESELECT")
    for o in parts:
        o.select_set(True)
    path = os.path.join(OUT, "drone.glb")
    bpy.ops.export_scene.gltf(filepath=path, export_format="GLB", use_selection=True, export_apply=True,
                              export_yup=True, export_materials="EXPORT", export_lights=False, export_cameras=False)
    print("exported", path)
    if prev:
        vm.preview(parts, os.path.join(prev, "drone_34.png"), (0.75, 0.95, 0.5), (0, 0, 0), lens=40)
        vm.preview(parts, os.path.join(prev, "drone_side.png"), (1.15, 0.0, 0.08), (0, 0, 0), lens=40)
        vm.preview(parts, os.path.join(prev, "drone_back.png"), (-0.6, -1.0, 0.55), (0, 0, 0), lens=40)


if __name__ == "__main__":
    main()
