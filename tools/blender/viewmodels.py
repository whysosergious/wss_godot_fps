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

import bpy
from mathutils import Euler, Matrix, Vector

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
OUT = os.path.join(ROOT, "godot", "assets", "viewmodel")

# ── materials ────────────────────────────────────────────────────────────────

PALETTE = {
    # name: (base colour, emission colour or None, emission strength)
    "gunmetal": ((0.20, 0.21, 0.24), None, 0),
    "gun_dark": ((0.07, 0.075, 0.085), None, 0),
    "gun_grip": ((0.11, 0.07, 0.06), None, 0),
    "bore": ((0.0, 0.0, 0.0), None, 0),
    "neon_gun": ((0.0, 0.0, 0.0), (1.0, 0.18, 0.55), 2.0),
    "glove": ((0.045, 0.045, 0.055), None, 0),
    "glove_pad": ((0.16, 0.13, 0.11), None, 0),
    "glove_plate": ((0.42, 0.43, 0.48), None, 0),
    "skin": ((0.62, 0.43, 0.34), None, 0),
    "sleeve": ((0.10, 0.06, 0.13), None, 0),
    "sleeve_trim": ((0.05, 0.05, 0.06), None, 0),
    "neon_cuff": ((0.0, 0.0, 0.0), (0.15, 0.9, 1.0), 1.5),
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
    bsdf.inputs["Roughness"].default_value = 0.6
    if emit:
        bsdf.inputs["Emission Color"].default_value = (*emit, 1.0)
        bsdf.inputs["Emission Strength"].default_value = strength
    _mats[name] = m
    return m


# ── primitives ───────────────────────────────────────────────────────────────

_parts = []


def _finish(obj, material, smooth=True):
    obj.data.materials.clear()
    obj.data.materials.append(mat(material))
    if smooth:
        for p in obj.data.polygons:
            p.use_smooth = True
    _parts.append(obj)
    return obj


def rbox(center, size, rot=(0, 0, 0), material="gunmetal", bevel=0.002, segs=2, basis=None):
    """Rounded box. `rot` in degrees (XYZ), or pass a 3x3 `basis`."""
    bpy.ops.mesh.primitive_cube_add(size=1.0, location=center)
    o = bpy.context.object
    o.scale = size
    if basis is not None:
        o.rotation_euler = basis.to_euler()
    else:
        o.rotation_euler = Euler([math.radians(a) for a in rot])
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    if bevel > 0:
        m = o.modifiers.new("bevel", "BEVEL")
        m.width = min(bevel, min(size) * 0.45)
        m.segments = segs
        m.limit_method = "NONE"
    return _finish(o, material)


def cyl(p0, p1, r, material="gunmetal", verts=10, r1=None, smooth=True, cap_bevel=0.0):
    p0, p1 = Vector(p0), Vector(p1)
    d = p1 - p0
    bpy.ops.mesh.primitive_cone_add(
        vertices=verts, radius1=r, radius2=r if r1 is None else r1, depth=d.length,
        location=(p0 + p1) / 2,
    )
    o = bpy.context.object
    o.rotation_euler = d.to_track_quat("Z", "Y").to_euler()
    if cap_bevel > 0:
        m = o.modifiers.new("bevel", "BEVEL")
        m.width = cap_bevel
        m.segments = 2
        m.limit_method = "ANGLE"
    return _finish(o, material, smooth)


def ball(c, r, material="glove", scale=(1, 1, 1)):
    bpy.ops.mesh.primitive_uv_sphere_add(segments=10, ring_count=7, radius=r, location=c)
    o = bpy.context.object
    o.scale = scale
    return _finish(o, material)


def capsule(p0, p1, r0, r1=None, material="glove"):
    r1 = r0 if r1 is None else r1
    cyl(p0, p1, r0, material, verts=10, r1=r1)
    ball(p0, r0, material)
    ball(p1, r1, material)


def chain(points, radii, materials):
    for i in range(len(points) - 1):
        capsule(points[i], points[i + 1], radii[i], radii[i + 1], materials[i])


def join(name, parts=None, origin=None):
    parts = parts if parts is not None else list(_parts)
    bpy.ops.object.select_all(action="DESELECT")
    for p in parts:
        p.select_set(True)
    bpy.context.view_layer.objects.active = parts[0]
    for p in parts:
        bpy.context.view_layer.objects.active = p
        for m in list(p.modifiers):
            bpy.ops.object.modifier_apply(modifier=m.name)
    bpy.context.view_layer.objects.active = parts[0]
    bpy.ops.object.join()
    o = bpy.context.object
    o.name = name
    o.data.name = name
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    if origin is not None:
        # move the origin without moving the geometry
        off = Vector(origin)
        o.data.transform(Matrix.Translation(-off))
        o.location = off
    for p in parts:
        if p in _parts:
            _parts.remove(p)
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
# Bore axis: z = 0.046, muzzle at y = 0.205. Cylinder axis at (0, 0.012, 0.036).

BORE_Z = 0.046
CYL_C = Vector((0, 0.012, 0.036))
GRIP_TILT = -18.0  # degrees about X: the top of the grip leans forward
GRIP_C = Vector((0, -0.047, -0.024))


def grip_frame():
    """(up, fwd, right) axes of the grip."""
    rot = Matrix.Rotation(math.radians(GRIP_TILT), 3, "X")
    return rot @ Vector((0, 0, 1)), rot @ Vector((0, 1, 0)), Vector((1, 0, 0))


def build_revolver():
    body = []

    def keep(o):
        body.append(o)
        return o

    # frame + top strap
    # open-sided frame: a window around the cylinder
    keep(rbox((0, -0.03, 0.03), (0.027, 0.03, 0.044), bevel=0.004))       # rear (behind the cylinder)
    keep(rbox((0, 0.04, 0.03), (0.024, 0.016, 0.044), bevel=0.004))       # front (holds the barrel)
    keep(rbox((0, 0.008, 0.0115), (0.026, 0.07, 0.013), bevel=0.004))     # bottom bar under the cylinder
    keep(rbox((0, 0.004, 0.0615), (0.019, 0.09, 0.009), bevel=0.003))     # top strap
    # rear sight notch blocks
    for x in (-0.0055, 0.0055):
        keep(rbox((x, -0.036, 0.067), (0.005, 0.008, 0.006), material="gun_dark", bevel=0.001))
    # heavy slab-sided barrel shroud with a full underlug
    keep(rbox((0, 0.125, BORE_Z + 0.002), (0.025, 0.16, 0.026), bevel=0.004))
    keep(rbox((0, 0.12, 0.022), (0.019, 0.15, 0.02), bevel=0.004))
    # vent cuts on top of the shroud
    for i in range(5):
        keep(rbox((0, 0.07 + i * 0.026, BORE_Z + 0.0145), (0.016, 0.012, 0.003), material="gun_dark", bevel=0.001))
    # side recess panels + neon strips
    for x in (-0.0128, 0.0128):
        keep(rbox((x, 0.125, 0.034), (0.002, 0.13, 0.012), material="gun_dark", bevel=0.0008))
        keep(rbox((x * 1.04, 0.125, 0.034), (0.0016, 0.115, 0.0028), material="neon_gun", bevel=0.0))
    # muzzle face + bore
    keep(rbox((0, 0.2045, BORE_Z + 0.002), (0.022, 0.004, 0.022), material="gun_dark", bevel=0.002))
    keep(cyl((0, 0.199, BORE_Z), (0, 0.2075, BORE_Z), 0.0058, material="bore", verts=12, smooth=False))
    # front sight with a neon insert
    keep(rbox((0, 0.19, BORE_Z + 0.019), (0.005, 0.012, 0.01), bevel=0.0015))
    keep(rbox((0, 0.1855, BORE_Z + 0.022), (0.0052, 0.002, 0.0025), material="neon_gun", bevel=0.0))
    # ejector rod housing under the shroud's front
    keep(cyl((0, 0.04, 0.019), (0, 0.19, 0.019), 0.005, material="gun_dark", verts=10))
    # recoil shield behind the cylinder, cylinder window frame
    keep(rbox((0, -0.0135, 0.036), (0.025, 0.005, 0.04), material="gun_dark", bevel=0.002))
    # trigger guard: a loop of short capsules
    pts = [(0, 0.022, 0.009), (0, 0.026, -0.006), (0, 0.016, -0.018), (0, -0.002, -0.02), (0, -0.016, -0.012), (0, -0.02, 0.006)]
    for a, b in zip(pts, pts[1:]):
        keep(cyl(a, b, 0.0032, material="gunmetal", verts=8))
        ball(b, 0.0032, "gunmetal")
        body.append(_parts[-1])
    # trigger: curved blade
    keep(rbox((0, 0.006, -0.002), (0.005, 0.005, 0.014), rot=(-15, 0, 0), material="gun_dark", bevel=0.0015))
    keep(rbox((0, 0.0085, -0.01), (0.005, 0.005, 0.008), rot=(-45, 0, 0), material="gun_dark", bevel=0.0015))
    # grip: angled, with panels, a finger-groove front strap and a butt cap
    up, fwd, right = grip_frame()
    gb = Matrix((right, fwd, up)).transposed()
    keep(rbox(GRIP_C, (0.026, 0.034, 0.092), basis=gb, material="gun_dark", bevel=0.006, segs=3))
    for x in (-0.0135, 0.0135):
        keep(rbox(GRIP_C + right * x + up * -0.004, (0.003, 0.026, 0.07), basis=gb, material="gun_grip", bevel=0.0012))
    for i in range(3):
        c = GRIP_C + fwd * 0.016 + up * (0.012 - i * 0.022)
        keep(rbox(c, (0.022, 0.008, 0.012), basis=gb, material="gun_grip", bevel=0.003))
    keep(rbox(GRIP_C + up * -0.048, (0.028, 0.038, 0.008), basis=gb, material="gunmetal", bevel=0.003))
    keep(rbox(GRIP_C + up * -0.048 + fwd * -0.0, (0.0016, 0.03, 0.0026), basis=gb, material="neon_gun", bevel=0.0))
    # backstrap up to the hammer
    keep(rbox((0, -0.038, 0.036), (0.022, 0.016, 0.03), rot=(GRIP_TILT, 0, 0), bevel=0.004))
    frame = join("Frame", body)

    # cylinder: its own object, origin on the axis so Godot can spin it about Z
    cp = []
    cp.append(cyl(CYL_C + Vector((0, -0.021, 0)), CYL_C + Vector((0, 0.021, 0)), 0.021, verts=18, cap_bevel=0.003))
    for i in range(6):
        a = math.radians(i * 60 + 30)
        d = Vector((math.cos(a), 0, math.sin(a)))
        # flutes
        cp.append(rbox(CYL_C + d * 0.0195 + Vector((0, 0.002, 0)), (0.006, 0.026, 0.006),
                       rot=(0, -math.degrees(a), 0), material="gun_dark", bevel=0.002))
        # chamber mouths on the front face
        a2 = math.radians(i * 60)
        d2 = Vector((math.cos(a2), 0, math.sin(a2)))
        cp.append(cyl(CYL_C + d2 * 0.012 + Vector((0, 0.0205, 0)), CYL_C + d2 * 0.012 + Vector((0, 0.0225, 0)),
                      0.0042, material="bore", verts=8, smooth=False))
    cp.append(cyl(CYL_C + Vector((0, -0.0225, 0)), CYL_C + Vector((0, 0.0225, 0)), 0.0046, material="gun_dark", verts=10))
    cylinder = join("Cylinder", cp, origin=CYL_C)

    hp = []
    hp.append(rbox((0, -0.041, 0.064), (0.007, 0.012, 0.02), rot=(-30, 0, 0), bevel=0.002))
    hp.append(rbox((0, -0.048, 0.073), (0.009, 0.01, 0.006), rot=(-30, 0, 0), material="gun_dark", bevel=0.0015))
    hammer = join("Hammer", hp, origin=(0, -0.036, 0.05))

    bpy.ops.object.empty_add(type="PLAIN_AXES", location=(0, 0.208, BORE_Z))
    muzzle = bpy.context.object
    muzzle.name = "Muzzle"
    return [frame, cylinder, hammer, muzzle]


# ── right glove, wrapped around the grip ─────────────────────────────────────

def build_right_hand():
    up, fwd, right = grip_frame()
    c = GRIP_C
    parts = []

    def P(r_, f_, u_, base=None):
        b = c if base is None else Vector(base)
        return b + right * r_ + fwd * f_ + up * u_

    # palm: sits on the right/back of the grip, back of the hand facing right-back
    n = (right * 0.78 - fwd * 0.62).normalized()            # back-of-hand normal
    d = up.cross(n).normalized()                             # wrist → knuckles
    if d.dot(fwd) < 0:
        d = -d
    w = n.cross(d).normalized()
    palm_c = P(0.021, -0.022, 0.006)
    pb = Matrix((n, d, w)).transposed()
    rbox(palm_c, (0.026, 0.07, 0.088), basis=pb, material="glove", bevel=0.011, segs=3)
    # armoured plate on the back of the hand + knuckle guard + a status LED
    rbox(palm_c + n * 0.0125 + d * 0.004, (0.006, 0.036, 0.05), basis=pb, material="glove_plate", bevel=0.005, segs=3)
    for i in range(4):
        rbox(palm_c + n * 0.011 + d * 0.034 + w * (0.03 - i * 0.02), (0.008, 0.012, 0.016), basis=pb,
             material="glove_pad", bevel=0.004, segs=2)
    rbox(palm_c + n * 0.0165 + d * -0.012 + w * 0.02, (0.002, 0.008, 0.008), basis=pb, material="neon_cuff", bevel=0.0)

    # fingers: arcs around the grip in its cross-section (θ from +right toward +fwd)
    ax, af = 0.0135 + 0.009, 0.017 + 0.009

    def around(theta, u_, extra=0.0):
        t = math.radians(theta)
        return P((ax + extra) * math.cos(t), (af + extra) * math.sin(t), u_)

    fingers = [  # height along grip, radius scale, end angle
        (0.019, 1.0, 168),
        (-0.003, 0.97, 165),
        (-0.025, 0.85, 150),
    ]
    for u_, s, end in fingers:
        knuckle = P(0.028, 0.004, u_ + 0.002)
        a1, a2 = 62, 118
        pts = [knuckle, around(a1 * 0.55, u_, 0.002), around(a2, u_), around(end, u_ - 0.002)]
        chain(pts, [0.0098 * s, 0.0094 * s, 0.0088 * s, 0.0082 * s], ["glove", "glove", "skin"])

    # index finger: along the frame and curled onto the trigger
    k = P(0.027, 0.006, 0.043)
    pts = [k, Vector((0.022, 0.012, 0.004)), Vector((0.012, 0.022, -0.004)), Vector((0.0015, 0.016, -0.011))]
    chain(pts, [0.0096, 0.0092, 0.0086, 0.008], ["glove", "glove", "skin"])

    # thumb: from the heel of the palm, over the back strap, along the left side of the frame
    t0 = P(0.017, -0.04, 0.03)
    t1 = Vector((0.004, -0.047, 0.03))
    t2 = Vector((-0.019, -0.03, 0.026))
    t3 = Vector((-0.021, -0.006, 0.024))
    chain([t0, t1, t2, t3], [0.013, 0.0115, 0.0102, 0.0092], ["glove", "glove", "skin"])
    # web between thumb and index
    capsule(P(0.02, -0.022, 0.04), t1, 0.011, 0.01, "glove")

    # wrist, cuff, sleeve: back toward the camera and down-right to the elbow
    wrist = palm_c - d * 0.05 + n * -0.002
    elbow = wrist + Vector((0.07, -0.29, -0.2))
    arm = (elbow - wrist).normalized()
    capsule(palm_c - d * 0.02, wrist, 0.022, 0.024, "glove")
    cyl(wrist - arm * 0.004, wrist + arm * 0.03, 0.03, "glove_pad", verts=14, cap_bevel=0.004)
    cyl(wrist + arm * 0.014, wrist + arm * 0.019, 0.0312, "neon_cuff", verts=14, smooth=False)
    cyl(wrist + arm * 0.028, elbow, 0.034, "sleeve", verts=14, r1=0.046)
    cyl(wrist + arm * 0.026, wrist + arm * 0.05, 0.037, "sleeve_trim", verts=14, cap_bevel=0.004)
    return join("RightGlove")


# ── left glove supporting the grip (thumbs-forward two-hand hold) ────────────

def build_support_hand():
    up, fwd, right = grip_frame()
    c = GRIP_C
    # outside the right hand's fingers
    ax, af = 0.0225 + 0.0185, 0.026 + 0.0185

    def around(theta, u_):
        t = math.radians(theta)
        return c + right * (ax * math.cos(t)) + fwd * (af * math.sin(t)) + up * u_

    n = -right                                      # back of the hand faces left
    d = (fwd * 0.95 - up * 0.3).normalized()        # wrist -> knuckles
    w = n.cross(d).normalized()
    if w.dot(up) < 0:
        w = -w
    palm_c = c - right * 0.043 - fwd * 0.012 - up * 0.008
    pb = Matrix((n, d, w)).transposed()
    rbox(palm_c, (0.028, 0.075, 0.086), basis=pb, material="glove", bevel=0.013, segs=3)
    rbox(palm_c + n * 0.0135, (0.006, 0.04, 0.046), basis=pb, material="glove_plate", bevel=0.005, segs=3)
    rbox(palm_c + n * 0.017 + d * -0.014 + w * -0.02, (0.002, 0.008, 0.008), basis=pb, material="neon_cuff", bevel=0.0)
    for i, (off, s_, end) in enumerate([(0.026, 1.0, 20), (0.007, 1.0, 15), (-0.012, 0.96, 18), (-0.03, 0.85, 35)]):
        k = palm_c + d * 0.034 + w * off
        u_ = (k - c).dot(up)
        rbox(k + n * 0.011, (0.009, 0.012, 0.016), basis=pb, material="glove_pad", bevel=0.004)
        pts = [k, around(118, u_), around(68, u_ - 0.002), around(end, u_ - 0.004)]
        chain(pts, [0.0098 * s_, 0.0094 * s_, 0.0088 * s_, 0.0082 * s_], ["glove", "glove", "skin"])
    # thumb forward along the left of the frame, under the right thumb
    t0 = palm_c + w * 0.03 - d * 0.012 + right * 0.012
    chain([t0, Vector((-0.026, -0.022, 0.006)), Vector((-0.025, 0.002, 0.009)), Vector((-0.023, 0.022, 0.011))],
          [0.0128, 0.0112, 0.0099, 0.009], ["glove", "glove", "skin"])
    wrist = palm_c - d * 0.052
    elbow = wrist + Vector((-0.17, -0.25, -0.17))
    arm = (elbow - wrist).normalized()
    capsule(palm_c - d * 0.022, wrist, 0.022, 0.024, "glove")
    cyl(wrist - arm * 0.004, wrist + arm * 0.03, 0.03, "glove_pad", verts=14, cap_bevel=0.004)
    cyl(wrist + arm * 0.014, wrist + arm * 0.019, 0.0312, "neon_cuff", verts=14, smooth=False)
    cyl(wrist + arm * 0.028, elbow, 0.034, "sleeve", verts=14, r1=0.046)
    cyl(wrist + arm * 0.026, wrist + arm * 0.05, 0.037, "sleeve_trim", verts=14, cap_bevel=0.004)
    hand = join("Support")

    # anchor in the free left hand's convention (fingers +Z, palm facing +Y) so the
    # free hand can blend out of this pose when it reaches for a wall
    z = d
    y = right
    x = y.cross(z).normalized()
    bpy.ops.object.empty_add(type="PLAIN_AXES", location=palm_c)
    anchor = bpy.context.object
    anchor.name = "SupportAnchor"
    anchor.rotation_euler = Matrix((x, y, z)).transposed().to_euler()
    return [hand, anchor]


# ── left glove: open (planted on walls) and relaxed variants on one forearm ──
# Local frame: origin at the palm centre, fingers along +Z, palm facing +Y,
# thumb toward +X. Forearm runs down (-Z) and back (-Y).

FINGERS_L = [  # x, base height, segment lengths, radius
    (0.026, 0.044, (0.040, 0.026, 0.021), 0.0095),
    (0.008, 0.047, (0.045, 0.028, 0.022), 0.0098),
    (-0.01, 0.045, (0.042, 0.026, 0.021), 0.0094),
    (-0.027, 0.04, (0.033, 0.021, 0.018), 0.0084),
]


def left_hand(curl, spread, thumb_dir, thumb_curl):
    parts_before = len(_parts)
    rbox((0, 0, 0), (0.084, 0.03, 0.09), material="glove", bevel=0.013, segs=3)
    rbox((0, -0.0135, 0.0), (0.048, 0.006, 0.042), material="glove_plate", bevel=0.005, segs=3)
    for x, _, _, _ in FINGERS_L:
        rbox((x, -0.012, 0.04), (0.016, 0.009, 0.012), material="glove_pad", bevel=0.004)
    rbox((-0.022, -0.0165, -0.014), (0.008, 0.002, 0.008), material="neon_cuff", bevel=0.0)
    rbox((0, 0.012, -0.005), (0.06, 0.006, 0.06), material="glove_pad", bevel=0.004)  # palm pad
    for i, (x, h, lens, r) in enumerate(FINGERS_L):
        p = Vector((x, 0.0, h))
        dir_ = Vector((spread * (x / 0.03), 0, 1)).normalized()
        pts = [p]
        ang = 0.0
        for j, L in enumerate(lens):
            ang += math.radians(curl[j])
            dj = Matrix.Rotation(-ang, 3, "X") @ dir_
            p = p + dj * L
            pts.append(p)
        chain(pts, [r, r * 0.96, r * 0.92, r * 0.86], ["glove", "glove", "skin"])
    # thumb
    t0 = Vector((0.036, 0.008, -0.022))
    td = Vector(thumb_dir).normalized()
    t1 = t0 + td * 0.034
    td2 = (Matrix.Rotation(math.radians(thumb_curl), 3, Vector((0, 0, 1)).cross(td).normalized()) @ td) if thumb_curl else td
    t2 = t1 + td2 * 0.028
    td3 = (Matrix.Rotation(math.radians(thumb_curl * 0.7), 3, Vector((0, 0, 1)).cross(td).normalized()) @ td2) if thumb_curl else td2
    t3 = t2 + td3 * 0.022
    chain([t0, t1, t2, t3], [0.0125, 0.011, 0.0098, 0.009], ["glove", "glove", "skin"])
    return list(_parts[parts_before:])


def build_left_hand():
    open_parts = left_hand(curl=(6, 6, 4), spread=0.18, thumb_dir=(0.55, 0.3, 0.75), thumb_curl=8)
    open_obj = join("Open", open_parts)
    fist_parts = left_hand(curl=(55, 75, 55), spread=0.05, thumb_dir=(-0.25, 0.75, 0.6), thumb_curl=25)
    fist_obj = join("Relaxed", fist_parts)

    wrist = Vector((0, -0.004, -0.058))
    elbow = Vector((-0.02, -0.17, -0.3))
    arm = (elbow - wrist).normalized()
    capsule(Vector((0, 0, -0.03)), wrist, 0.022, 0.024, "glove")
    cyl(wrist - arm * 0.004, wrist + arm * 0.03, 0.03, "glove_pad", verts=14, cap_bevel=0.004)
    cyl(wrist + arm * 0.014, wrist + arm * 0.019, 0.0312, "neon_cuff", verts=14, smooth=False)
    cyl(wrist + arm * 0.028, elbow, 0.034, "sleeve", verts=14, r1=0.046)
    cyl(wrist + arm * 0.026, wrist + arm * 0.05, 0.037, "sleeve_trim", verts=14, cap_bevel=0.004)
    arm_obj = join("Arm")
    return [arm_obj, open_obj, fist_obj]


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
        left[1].hide_render = True
        preview(left, os.path.join(prev, "vm_left_relaxed.png"), (0.05, -0.35, 0.05), (0, 0, 0.0))
        left[1].hide_render = False
        left[2].hide_render = True
        preview(left, os.path.join(prev, "vm_left_open.png"), (0.05, -0.35, 0.05), (0, 0, 0.0))


main()
