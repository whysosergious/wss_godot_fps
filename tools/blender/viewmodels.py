# Builds the first-person viewmodels (revolver, right glove, left glove) and exports
# them as .glb into godot/assets/viewmodel/.
#
#   blender -b -P tools/blender/viewmodels.py                 # export
#   blender -b -P tools/blender/viewmodels.py -- --preview DIR  # export + preview renders
#
# Blender axes: +X right, +Y forward (down the barrel), +Z up. The glTF exporter turns
# that into Godot's -Z forward / +Y up. Units are metres. Everything is chunky,
# smooth-shaded primitives: the look comes from the toon/pixel shader in Godot.

import math
import os
import sys

import bmesh
import bpy
from mathutils import Euler, Matrix, Vector

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
OUT = os.path.join(ROOT, "godot", "assets", "viewmodel")

# ── materials ────────────────────────────────────────────────────────────────

PALETTE = {
    # name: (base colour, emission colour or None, emission strength)
    "gunmetal": ((0.12, 0.125, 0.14), None, 0),
    "gun_dark": ((0.045, 0.047, 0.055), None, 0),
    "gun_steel": ((0.34, 0.35, 0.38), None, 0),
    "gun_grip": ((0.36, 0.17, 0.07), None, 0),
    "brass": ((0.66, 0.48, 0.17), None, 0),
    "bore": ((0.0, 0.0, 0.0), None, 0),
    "neon_gun": ((0.0, 0.0, 0.0), (1.0, 0.18, 0.55), 2.0),
    # fingerless glove: dark brown leather, darker seams, bone snap, bare fingers
    "glove": ((0.15, 0.078, 0.042), None, 0),
    "glove_seam": ((0.06, 0.032, 0.018), None, 0),
    "glove_snap": ((0.75, 0.72, 0.66), None, 0),
    "skin": ((0.8, 0.65, 0.56), None, 0),
    "sleeve": ((0.8, 0.8, 0.83), None, 0),
}
_mats = {}


def mat(name):
    if name in _mats and _mats[name].name in bpy.data.materials:
        return _mats[name]
    base, emit, strength = PALETTE[name]
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    bsdf = m.node_tree.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = (*base, 1.0)
    bsdf.inputs["Roughness"].default_value = 0.55
    if emit:
        bsdf.inputs["Emission Color"].default_value = (*emit, 1.0)
        bsdf.inputs["Emission Strength"].default_value = strength
    _mats[name] = m
    return m


# ── primitives ───────────────────────────────────────────────────────────────
# Everything is smooth: hard-surface parts are flat faces with rounded (bevelled,
# hardened-normal) edges; organic parts are skin-modifier tubes under subdivision.

_parts = []


def _activate(o):
    bpy.ops.object.select_all(action="DESELECT")
    o.select_set(True)
    bpy.context.view_layer.objects.active = o


def _finish(obj, material, angle=35.0):
    obj.data.materials.clear()
    obj.data.materials.append(mat(material))
    if len(obj.data.polygons):
        _activate(obj)
        bpy.ops.object.shade_smooth_by_angle(angle=math.radians(angle))
    _parts.append(obj)
    return obj


def _bevel(o, width, segs=3, limit="ANGLE"):
    m = o.modifiers.new("bevel", "BEVEL")
    m.width = width
    m.segments = segs
    m.limit_method = limit
    m.angle_limit = math.radians(30)
    m.harden_normals = True
    return m


def _link(name, verts, edges, faces):
    me = bpy.data.meshes.new(name)
    me.from_pydata([tuple(v) for v in verts], edges, faces)
    me.update()
    o = bpy.data.objects.new(name, me)
    bpy.context.collection.objects.link(o)
    return o


def rbox(center, size, rot=(0, 0, 0), material="gunmetal", bevel=0.002, segs=3, basis=None):
    """Box with rounded edges. `rot` in degrees (XYZ), or pass a 3x3 `basis`."""
    bpy.ops.mesh.primitive_cube_add(size=1.0, location=center)
    o = bpy.context.object
    o.scale = size
    o.rotation_euler = basis.to_euler() if basis is not None else Euler([math.radians(a) for a in rot])
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    if bevel > 0:
        _bevel(o, min(bevel, min(size) * 0.45), segs, "NONE")
    return _finish(o, material)


def cyl(p0, p1, r, material="gunmetal", verts=32, r1=None, smooth=True, cap_bevel=0.0):
    p0, p1 = Vector(p0), Vector(p1)
    d = p1 - p0
    bpy.ops.mesh.primitive_cone_add(vertices=verts, radius1=r, radius2=r if r1 is None else r1,
                                    depth=d.length, location=(p0 + p1) / 2)
    o = bpy.context.object
    o.rotation_euler = d.to_track_quat("Z", "Y").to_euler()
    if cap_bevel > 0:
        _bevel(o, cap_bevel, 3)
    return _finish(o, material, 50 if smooth else 1)


def ball(c, r, material="glove", scale=(1, 1, 1)):
    bpy.ops.mesh.primitive_uv_sphere_add(segments=20, ring_count=12, radius=r, location=c)
    o = bpy.context.object
    o.scale = scale
    return _finish(o, material, 80)


def capsule(p0, p1, r0, r1=None, material="glove"):
    r1 = r0 if r1 is None else r1
    cyl(p0, p1, r0, material, verts=20, r1=r1)
    ball(p0, r0, material)
    ball(p1, r1, material)


def profile(pts, half, material="gunmetal", x=0.0, bevel=0.003, segs=3, limit="ANGLE", to3d=None):
    """Extrude a side outline (list of (y, z) in Blender's side plane) to ±half along X,
    then round its edges. `to3d(a, b)` can map 2D points into another plane."""
    to3d = to3d or (lambda a, b: Vector((0, a, b)))
    n = len(pts)
    base = [to3d(a, b) for a, b in pts]
    verts = [v + Vector((x - half, 0, 0)) for v in base] + [v + Vector((x + half, 0, 0)) for v in base]
    faces = [list(range(n))[::-1], list(range(n, 2 * n))]
    faces += [[i, (i + 1) % n, n + (i + 1) % n, n + i] for i in range(n)]
    o = _link("profile", verts, [], faces)
    bm = bmesh.new()
    bm.from_mesh(o.data)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bm.to_mesh(o.data)
    bm.free()
    if bevel > 0:
        _bevel(o, bevel, segs, limit)
    return _finish(o, material)


def tube(points, r, material="gunmetal"):
    """Smooth round tube along a curve through `points`."""
    cu = bpy.data.curves.new("tube", "CURVE")
    cu.dimensions = "3D"
    cu.resolution_u = 10
    cu.bevel_depth = r
    cu.bevel_resolution = 4
    cu.use_fill_caps = True
    sp = cu.splines.new("BEZIER")
    sp.bezier_points.add(len(points) - 1)
    for bp, p in zip(sp.bezier_points, points):
        bp.co = Vector(p)
        bp.handle_left_type = bp.handle_right_type = "AUTO"
    o = bpy.data.objects.new("tube", cu)
    bpy.context.collection.objects.link(o)
    _activate(o)
    bpy.ops.object.convert(target="MESH")
    o = bpy.context.object
    return _finish(o, material, 60)


def skin(chains, material, subdiv=2):
    """Organic tubes: each chain is [(point, radius), ...]; joints blend smoothly."""
    verts, edges, radii, roots = [], [], [], set()
    for chain in chains:
        b = len(verts)
        roots.add(b)
        for i, (pt, r) in enumerate(chain):
            verts.append(Vector(pt))
            radii.append(r)
            if i:
                edges.append((b + i - 1, b + i))
    o = _link("skin", verts, edges, [])
    sk = o.modifiers.new("skin", "SKIN")
    sk.use_smooth_shade = True
    for i, sv in enumerate(o.data.skin_vertices[0].data):
        sv.radius = (radii[i], radii[i])
        sv.use_root = i in roots
    sub = o.modifiers.new("sub", "SUBSURF")
    sub.levels = sub.render_levels = subdiv
    o.data.materials.append(mat(material))
    _parts.append(o)
    return o


def blob(verts8, material, bevel, subdiv=2):
    """Rounded cage: 8 corner verts (a deformed box) → bevel → subdivision."""
    faces = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]]
    o = _link("blob", verts8, [], faces)
    bm = bmesh.new()
    bm.from_mesh(o.data)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bm.to_mesh(o.data)
    bm.free()
    m = o.modifiers.new("bevel", "BEVEL")
    m.width = bevel
    m.segments = 1
    sub = o.modifiers.new("sub", "SUBSURF")
    sub.levels = sub.render_levels = subdiv
    o.data.materials.append(mat(material))
    for p in o.data.polygons:
        p.use_smooth = True
    _parts.append(o)
    return o


def join(name, parts=None, origin=None):
    parts = parts if parts is not None else list(_parts)
    for p in parts:
        _activate(p)
        for m in list(p.modifiers):
            bpy.ops.object.modifier_apply(modifier=m.name)
    bpy.ops.object.select_all(action="DESELECT")
    for p in parts:
        p.select_set(True)
    bpy.context.view_layer.objects.active = parts[0]
    bpy.ops.object.join()
    o = bpy.context.object
    o.name = name
    o.data.name = name
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    if origin is not None:
        off = Vector(origin)
        o.data.transform(Matrix.Translation(-off))
        o.location = off
    _parts.clear()
    return o


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    _mats.clear()
    _parts.clear()


def export(name, objects):
    os.makedirs(OUT, exist_ok=True)
    bpy.ops.object.select_all(action="DESELECT")
    for o in objects:
        o.select_set(True)
    path = os.path.join(OUT, name + ".glb")
    bpy.ops.export_scene.gltf(
        filepath=path, export_format="GLB", use_selection=True, export_apply=True,
        export_yup=True, export_materials="EXPORT", export_lights=False, export_cameras=False,
    )
    print("exported", path)


# ── revolver ─────────────────────────────────────────────────────────────────
# Side outline traced from the reference (modern skeletonised-barrel revolver):
# rail-topped slab barrel with raked slots, holed underlug, slim bar below, tall
# ramped front sight at the muzzle, big plain drum, rounded guard, wooden target grip.
# Bore axis z = BORE_Z, muzzle y = 0.208, drum axis at CYL_C.

BORE_Z = 0.047
SIGHT_Z = 0.0715       # floor of the rear notch
SIGHT_TOP = 0.0775     # top of the rear blade == top of the front post
DOT_Z = 0.0745         # the three dots sit on one line (player.rs SIGHT_DOT_Y)
REAR_NOTCH_W = 0.011
REAR_WING_W = 0.006
FRONT_POST_W = 0.0065
CYL_C = Vector((0, 0.012, 0.036))
CYL_R = 0.0235
GRIP_TILT = -20.0  # degrees about X: the top of the grip leans forward
GRIP_C = Vector((0, -0.047, -0.026))


def grip_frame():
    """(up, fwd, right) axes of the grip."""
    rot = Matrix.Rotation(math.radians(GRIP_TILT), 3, "X")
    return rot @ Vector((0, 0, 1)), rot @ Vector((0, 1, 0)), Vector((1, 0, 0))


def build_revolver():
    body = []

    def keep(o):
        body.append(o)
        return o

    # ── frame (rounded slabs) ──
    keep(profile([(-0.012, 0.067), (-0.03, 0.068), (-0.044, 0.066), (-0.054, 0.059), (-0.059, 0.047),
                  (-0.058, 0.034), (-0.052, 0.024), (-0.036, 0.013), (-0.02, 0.003), (-0.012, 0.0)],
                 0.0128, bevel=0.0045, segs=4))
    keep(profile([(-0.014, 0.058), (0.047, 0.058), (0.047, 0.068), (-0.014, 0.068)], 0.0105, bevel=0.003))
    keep(profile([(-0.014, 0.0), (0.032, 0.0), (0.046, 0.006), (0.05, 0.016), (-0.014, 0.016)], 0.0125, bevel=0.0035))
    keep(profile([(0.036, 0.004), (0.05, 0.004), (0.05, 0.068), (0.036, 0.068)], 0.012, bevel=0.0035))
    keep(cyl((0, -0.0135, 0.036), (0, -0.011, 0.036), 0.0222, material="gun_dark", verts=40))
    keep(cyl((-0.0128, -0.026, 0.044), (-0.0168, -0.026, 0.044), 0.0052, material="gun_steel", cap_bevel=0.0012))
    for (y, z) in ((-0.045, 0.03), (-0.026, 0.012), (0.03, 0.009)):
        for x in (-1, 1):
            keep(cyl((x * 0.0126, y, z), (x * 0.0138, y, z), 0.0021, material="gun_steel", verts=16, cap_bevel=0.0004))
    # rear sight: blade with a square notch, a dot either side
    for x in (-1, 1):
        cx = x * (REAR_NOTCH_W / 2 + REAR_WING_W / 2)
        keep(profile([(-0.038, 0.066), (-0.03, 0.066), (-0.03, SIGHT_TOP), (-0.038, SIGHT_TOP)],
                     REAR_WING_W / 2, "gun_dark", x=cx, bevel=0.001))
        keep(rbox((cx, -0.0384, DOT_Z), (0.0034, 0.0006, 0.0034), material="neon_gun", bevel=0.0))
    keep(profile([(-0.038, 0.066), (-0.03, 0.066), (-0.03, SIGHT_Z), (-0.038, SIGHT_Z)],
                 REAR_NOTCH_W / 2 + 0.001, "gun_dark", bevel=0.0006))

    # ── barrel ──
    keep(profile([(0.046, 0.04), (0.198, 0.04), (0.204, 0.044), (0.205, 0.058), (0.2, 0.064), (0.046, 0.064)],
                 0.0112, bevel=0.003))
    for i in range(6):   # raked through-slots above the bore
        y = 0.062 + i * 0.022
        keep(profile([(y, 0.0555), (y + 0.016, 0.0555), (y + 0.021, 0.0605), (y + 0.005, 0.0605)],
                     0.0118, "bore", bevel=0.0))
    keep(profile([(0.046, 0.024), (0.2, 0.024), (0.203, 0.028), (0.203, 0.04), (0.046, 0.04)], 0.0095, bevel=0.003))
    keep(profile([(0.048, 0.0393), (0.199, 0.0393), (0.199, 0.0407), (0.048, 0.0407)], 0.0114, "gun_dark", bevel=0.0))
    for i in range(5):
        y = 0.08 + i * 0.025
        keep(cyl((-0.0102, y, 0.032), (0.0102, y, 0.032), 0.0028, material="bore", verts=20, smooth=False))
    keep(cyl((0, 0.05, 0.0155), (0, 0.203, 0.0155), 0.0048, verts=24, cap_bevel=0.002))
    for y in (0.07, 0.13, 0.19):
        keep(rbox((0, y, 0.021), (0.005, 0.008, 0.008), bevel=0.0015))
    # top rail + ramped front sight at the muzzle
    keep(profile([(0.05, 0.064), (0.165, 0.064), (0.165, 0.066), (0.05, 0.066)], 0.0062, "gun_dark", bevel=0.0004))
    for i in range(11):
        keep(rbox((0, 0.054 + i * 0.0104, 0.0672), (0.0155, 0.0048, 0.0028), material="gun_dark", bevel=0.0007))
    keep(profile([(0.158, 0.064), (0.204, 0.064), (0.204, 0.068), (0.196, SIGHT_TOP), (0.186, SIGHT_TOP),
                  (0.184, 0.0705), (0.17, 0.0675)], FRONT_POST_W / 2, bevel=0.0008))
    keep(rbox((0, 0.1838, DOT_Z), (0.005, 0.0008, 0.005), material="neon_gun", bevel=0.0))
    keep(cyl((0, 0.2045, BORE_Z), (0, 0.206, BORE_Z), 0.0085, material="gun_dark", verts=32))
    keep(cyl((0, 0.199, BORE_Z), (0, 0.2075, BORE_Z), 0.0058, material="bore", verts=24, smooth=False))

    # ── trigger guard + trigger ──
    keep(tube([(0, 0.033, 0.002), (0, 0.035, -0.012), (0, 0.022, -0.025), (0, 0.003, -0.027),
               (0, -0.012, -0.019), (0, -0.016, 0.004)], 0.0034))
    keep(profile([(0.002, 0.004), (0.008, 0.003), (0.011, -0.006), (0.009, -0.015), (0.006, -0.016),
                  (0.007, -0.007), (0.003, -0.001)], 0.0026, "gun_steel", bevel=0.0012))

    # ── wooden target grip: finger grooves up front, palm swell, flared heel ──
    up, fwd, right = grip_frame()
    to_grip = lambda f, u: GRIP_C + fwd * f + up * u
    grip = [(0.018, 0.048), (0.02, 0.034), (0.0172, 0.022), (0.0222, 0.009), (0.0172, -0.003), (0.0222, -0.015),
            (0.0172, -0.027), (0.0218, -0.039), (0.0205, -0.052), (0.028, -0.061), (0.027, -0.069),
            (-0.031, -0.069), (-0.035, -0.06), (-0.029, -0.036), (-0.031, -0.01), (-0.028, 0.022), (-0.023, 0.05)]
    keep(profile(grip, 0.0148, "gun_grip", bevel=0.009, segs=5, limit="NONE", to3d=to_grip))
    for x in (-1, 1):
        g = to_grip(-0.004, -0.012)
        keep(cyl((x * 0.0145, g.y, g.z), (x * 0.0158, g.y, g.z), 0.0028, material="gun_steel", verts=16, cap_bevel=0.0005))
    frame = join("Frame", body)

    # ── drum on a swing-out crane ──
    L0, L1 = -0.0105, 0.0325
    cyl(CYL_C + Vector((0, L0, 0)), CYL_C + Vector((0, L1, 0)), CYL_R, verts=48, cap_bevel=0.0028)
    for i in range(6):
        a2 = math.radians(i * 60)
        d2 = Vector((math.cos(a2), 0, math.sin(a2)))
        a3 = math.radians(i * 60 + 30)
        d3 = Vector((math.cos(a3), 0, math.sin(a3)))
        rbox(CYL_C + d3 * (CYL_R - 0.0004) + Vector((0, 0.0, 0)), (0.0036, 0.005, 0.0016),
             rot=(0, -math.degrees(a3) + 90, 0), material="gun_dark", bevel=0.0005)
        cyl(CYL_C + d2 * 0.0128 + Vector((0, L1 - 0.001, 0)), CYL_C + d2 * 0.0128 + Vector((0, L1 + 0.0004, 0)),
            0.0049, material="bore", verts=20, smooth=False)
        cyl(CYL_C + d2 * 0.0128 + Vector((0, L0 - 0.0012, 0)), CYL_C + d2 * 0.0128 + Vector((0, L0 + 0.0004, 0)),
            0.0056, material="brass", verts=20, cap_bevel=0.0005)
        cyl(CYL_C + d2 * 0.0128 + Vector((0, L0 - 0.0016, 0)), CYL_C + d2 * 0.0128 + Vector((0, L0 - 0.0011, 0)),
            0.0018, material="gun_steel", verts=12, smooth=False)
    cyl(CYL_C + Vector((0, L0 - 0.001, 0)), CYL_C + Vector((0, L1 + 0.006, 0)), 0.004, material="gun_dark", verts=20)
    cylinder = join("Cylinder", origin=CYL_C)

    pivot = Vector((-0.0105, 0.0, 0.0165))
    cyl(pivot + Vector((0, -0.006, 0)), pivot + Vector((0, 0.04, 0)), 0.0042, material="gun_dark", verts=20)
    yoke_b = CYL_C + Vector((0, L1 + 0.0035, 0))
    capsule(pivot + Vector((0, L1 + 0.0035, 0)), yoke_b, 0.0042, 0.0046, "gunmetal")
    cyl(yoke_b, yoke_b + Vector((0, 0.008, 0)), 0.0034, material="gun_steel", verts=20)
    crane = join("Crane", origin=pivot)
    # drum hangs off the crane: local offset from the pivot, so turning the crane about
    # the barrel axis swings it out to the left
    cylinder.parent = crane
    cylinder.matrix_parent_inverse = Matrix.Identity(4)
    cylinder.location = CYL_C - pivot

    profile([(-0.04, 0.048), (-0.036, 0.058), (-0.042, 0.066), (-0.054, 0.0705), (-0.062, 0.0688),
             (-0.06, 0.0652), (-0.05, 0.062), (-0.046, 0.05)], 0.0045, bevel=0.0015)
    hammer = join("Hammer", origin=(0, -0.036, 0.05))

    bpy.ops.object.empty_add(type="PLAIN_AXES", location=(0, 0.208, BORE_Z))
    muzzle = bpy.context.object
    muzzle.name = "Muzzle"
    return [frame, crane, cylinder, hammer, muzzle]


# ── gloves ───────────────────────────────────────────────────────────────────
# Fingerless dark-brown leather: smooth palm, leather sleeves halfway up the first
# finger bones, bare fingers as continuous skin tubes, strap + snap at the wrist,
# short white sleeve cuff. No forearm.

def hand(palm_c, n, d, w, knuckles, fingers, thumb, wrist, arm_dir, palm=(0.027, 0.084, 0.082, 0.066)):
    """knuckles: base point of each finger; fingers: list of joint lists (knuckle → tip);
    thumb: joint list from the heel of the palm. n = back of hand, d = wrist → knuckles."""
    palm_c, n, d, w = Vector(palm_c), Vector(n), Vector(d), Vector(w)
    th, ln, wk, ww = palm
    corners = []
    for sd in (-1, 1):
        width = wk if sd > 0 else ww
        t_ = th if sd > 0 else th * 0.85
        for sw in (-1, 1):
            for sn in (-1, 1):
                corners.append(palm_c + d * (sd * ln / 2) + w * (sw * width / 2) + n * (sn * t_ / 2))
    blob(corners, "glove", th * 0.28)

    bare, sleeves = [], []
    for joints in fingers + [thumb]:
        j = [Vector(p) for p in joints]
        r = 0.0098 if joints is not thumb else 0.0125
        into = j[0] - (j[1] - j[0]).normalized() * 0.014
        tip = j[-1] + (j[-1] - j[-2]).normalized() * r * 0.45
        radii = [r * 1.05, r, r * 0.95, r * 0.9, r * 0.8]
        bare.append(list(zip([into] + j[:-1] + [tip], radii)))
        cover = 0.45 if joints is not thumb else 1.4
        k = int(cover)
        end = j[k].lerp(j[k + 1], cover - k)
        sleeves.append([(into, r * 1.32), (j[0], r * 1.26)] + [(p, r * 1.22) for p in j[1:k + 1]] + [(end, r * 1.18)])
    skin(bare, "skin")
    skin(sleeves, "glove")

    # stitched seams on the back, wrist strap with a snap, leather wrist, sleeve cuff
    back = palm_c + n * (th / 2 + 0.0004)
    basis = Matrix((n, d, w)).transposed()
    for off in (-0.014, 0.014):
        rbox(back + w * off, (0.0012, ln * 0.6, 0.0016), basis=basis, material="glove_seam", bevel=0.0)
    wrist, arm = Vector(wrist), Vector(arm_dir).normalized()
    heel = palm_c - d * (ln / 2 - 0.01)
    skin([[(heel, 0.022), (wrist, 0.0215), (wrist + arm * 0.012, 0.022)]], "glove")
    strap = heel - d * 0.012
    cyl(strap - d * 0.0065, strap + d * 0.0065, 0.0262, "glove", verts=32, cap_bevel=0.002)
    cyl(strap + d * 0.0066, strap + d * 0.0078, 0.0266, "glove_seam", verts=32)
    rbox(strap + n * 0.0262 - w * 0.012, (0.003, 0.009, 0.011), basis=basis, material="glove_snap", bevel=0.0014)
    cyl(wrist + arm * 0.006, wrist + arm * 0.036, 0.0265, "sleeve", r1=0.028, verts=32, cap_bevel=0.003)
    cyl(wrist + arm * 0.004, wrist + arm * 0.011, 0.0285, "sleeve", verts=32, cap_bevel=0.002)


def build_right_hand():
    up, fwd, right = grip_frame()
    c = GRIP_C

    def P(r_, f_, u_):
        return c + right * r_ + fwd * f_ + up * u_

    n = (right * 0.78 - fwd * 0.62).normalized()
    d = up.cross(n).normalized()
    if d.dot(fwd) < 0:
        d = -d
    w = n.cross(d).normalized()
    palm_c = P(0.023, -0.024, 0.006)
    ax, af = 0.0148 + 0.0095, 0.0215 + 0.0095

    def around(theta, u_, extra=0.0):
        t = math.radians(theta)
        return P((ax + extra) * math.cos(t), (af + extra) * math.sin(t), u_)

    fingers = []
    for u_, s_, end in [(0.019, 1.0, 168), (-0.003, 0.97, 165), (-0.025, 0.88, 152)]:
        fingers.append([P(0.03, 0.004, u_ + 0.002), around(38, u_, 0.002), around(116, u_), around(end, u_ - 0.002)])
    # index along the frame, curled onto the trigger
    fingers.insert(0, [P(0.029, 0.006, 0.043), Vector((0.022, 0.013, 0.006)), Vector((0.012, 0.022, -0.003)),
                       Vector((0.0035, 0.015, -0.01))])
    thumb = [P(0.018, -0.04, 0.03), Vector((0.004, -0.05, 0.032)), Vector((-0.019, -0.033, 0.028)),
             Vector((-0.022, -0.009, 0.026))]
    wrist = palm_c - d * 0.054 - n * 0.002
    elbow = wrist + Vector((0.07, -0.29, -0.2))
    hand(palm_c, n, d, w, None, fingers, thumb, wrist, elbow - wrist)
    return join("RightGlove")


def build_support_hand():
    up, fwd, right = grip_frame()
    c = GRIP_C
    ax, af = 0.0243 + 0.0192, 0.0307 + 0.0192

    def around(theta, u_):
        t = math.radians(theta)
        return c + right * (ax * math.cos(t)) + fwd * (af * math.sin(t)) + up * u_

    n = -right
    d = (fwd * 0.95 - up * 0.3).normalized()
    w = n.cross(d).normalized()
    if w.dot(up) < 0:
        w = -w
    palm_c = c - right * 0.046 - fwd * 0.012 - up * 0.008
    fingers = []
    for off, end in [(0.027, 20), (0.008, 15), (-0.011, 18), (-0.029, 35)]:
        k = palm_c + d * 0.036 + w * off
        u_ = (k - c).dot(up)
        fingers.append([k, around(118, u_), around(68, u_ - 0.002), around(end, u_ - 0.004)])
    t0 = palm_c + w * 0.03 - d * 0.012 + right * 0.012
    thumb = [t0, Vector((-0.028, -0.022, 0.006)), Vector((-0.027, 0.002, 0.009)), Vector((-0.025, 0.022, 0.011))]
    wrist = palm_c - d * 0.056
    elbow = wrist + Vector((-0.17, -0.25, -0.17))
    hand(palm_c, n, d, w, None, fingers, thumb, wrist, elbow - wrist)
    h = join("Support")

    # anchor in the free left hand's convention (fingers +Z, palm facing +Y)
    z = d
    y = right
    x = y.cross(z).normalized()
    bpy.ops.object.empty_add(type="PLAIN_AXES", location=palm_c)
    anchor = bpy.context.object
    anchor.name = "SupportAnchor"
    anchor.rotation_euler = Matrix((x, y, z)).transposed().to_euler()
    return [h, anchor]


# ── left glove poses (wall / ledge / running) sharing one wrist + sleeve ─────
# Local frame: origin at the palm centre, fingers along +Z, palm facing +Y,
# thumb toward +X. Wrist down (-Z), forearm runs down and back (-Y).

FINGERS_L = [  # x, base height, segment lengths
    (0.027, 0.041, (0.041, 0.025, 0.02)),
    (0.009, 0.044, (0.045, 0.028, 0.021)),
    (-0.009, 0.042, (0.042, 0.026, 0.02)),
    (-0.026, 0.037, (0.033, 0.021, 0.017)),
]
WRIST_L = Vector((0, -0.003, -0.062))
ARM_L = Vector((-0.02, -0.17, -0.3)) - WRIST_L


def left_pose(name, curl, spread, thumb_dir, thumb_curl, finger_scale=(1, 1, 1, 1)):
    fingers = []
    for i, (x, h, lens) in enumerate(FINGERS_L):
        p = Vector((x, 0.0, h))
        dir_ = Vector((spread * (x / 0.03), 0, 1)).normalized()
        pts = [p]
        ang = 0.0
        for j, L in enumerate(lens):
            ang += math.radians(curl[j] * finger_scale[i])
            p = p + (Matrix.Rotation(-ang, 3, "X") @ dir_) * L
            pts.append(p)
        fingers.append(pts)
    t0 = Vector((0.032, 0.006, -0.022))
    td = Vector(thumb_dir).normalized()
    axis = Vector((0, 0, 1)).cross(td).normalized()
    t1 = t0 + td * 0.034
    td2 = Matrix.Rotation(math.radians(thumb_curl), 3, axis) @ td
    t2 = t1 + td2 * 0.028
    t3 = t2 + (Matrix.Rotation(math.radians(thumb_curl * 0.7), 3, axis) @ td2) * 0.022
    hand((0, 0, 0), Vector((0, -1, 0)), Vector((0, 0, 1)), Vector((1, 0, 0)), None, fingers, [t0, t1, t2, t3],
         WRIST_L, ARM_L)
    return join(name)


def build_left_hand():
    open_obj = left_pose("Open", curl=(6, 8, 5), spread=0.2, thumb_dir=(0.55, 0.3, 0.75), thumb_curl=8)
    fist_obj = left_pose("Relaxed", curl=(72, 92, 62), spread=0.03, thumb_dir=(-0.2, 0.8, 0.55),
                         thumb_curl=30, finger_scale=(0.9, 1.0, 1.05, 1.1))
    hook_obj = left_pose("Hook", curl=(30, 85, 25), spread=0.08, thumb_dir=(0.25, 0.55, 0.8), thumb_curl=20)
    # the poses carry their own wrist + cuff; "Arm" stays as an empty so the scene keeps its node
    bpy.ops.object.empty_add(type="PLAIN_AXES", location=(0, 0, 0))
    arm = bpy.context.object
    arm.name = "Arm"
    return [arm, open_obj, fist_obj, hook_obj]


# ── preview ──────────────────────────────────────────────────────────────────

def preview(objs, path, cam_loc, target, lens=40):
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.samples = 16
    scene.cycles.device = "CPU"
    scene.render.resolution_x = 640
    scene.render.resolution_y = 480
    world = bpy.data.worlds.new("w")
    world.use_nodes = True
    world.node_tree.nodes["Background"].inputs[0].default_value = (0.25, 0.25, 0.3, 1)
    scene.world = world
    bpy.ops.object.light_add(type="SUN", location=(0, 0, 1))
    sun = bpy.context.object
    sun.rotation_euler = Euler((math.radians(40), math.radians(30), math.radians(20)))
    sun.data.energy = 4
    bpy.ops.object.camera_add(location=cam_loc)
    cam = bpy.context.object
    cam.data.lens = lens
    cam.data.clip_start = 0.005
    d = Vector(target) - Vector(cam_loc)
    cam.rotation_euler = d.to_track_quat("-Z", "Y").to_euler()
    scene.camera = cam
    scene.render.filepath = path
    bpy.ops.render.render(write_still=True)


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    prev = argv[argv.index("--preview") + 1] if "--preview" in argv else None

    reset()
    gun = build_revolver()
    export("revolver", gun)
    if prev:
        preview(gun, os.path.join(prev, "vm_gun_side.png"), (0.5, 0.07, 0.03), (0.0, 0.07, 0.02))
    hand = build_right_hand()
    support = build_support_hand()
    export("hand_r", [hand] + support)
    if prev:
        hand = [hand] + support
        preview(gun + hand, os.path.join(prev, "vm_right_fp.png"), (0.07, -0.33, 0.17), (0.0, 0.05, 0.02))
        preview(gun + hand, os.path.join(prev, "vm_right_side.png"), (0.38, 0.03, 0.06), (0.0, 0.03, 0.01))
        preview(gun + hand, os.path.join(prev, "vm_left_side.png"), (-0.38, 0.03, 0.06), (0.0, 0.03, 0.01))

    reset()
    left = build_left_hand()
    export("hand_l", left)
    if prev:
        for i, name in ((1, "open"), (2, "fist"), (3, "hook")):
            for j in (1, 2, 3):
                left[j].hide_render = j != i
            preview(left, os.path.join(prev, "vm_left_%s.png" % name), (0.12, -0.3, 0.08), (0, 0, 0.01))


if __name__ == "__main__":
    main()
