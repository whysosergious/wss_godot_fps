# Generates godot/levels/test_room.tscn (unbaked). Then bake:
#   KIT_AUTOBAKE=res://levels/test_room.tscn godot -e --path godot
# usage: python3 tools/levels/gen_test_room.py godot/levels/test_room.tscn
import math, sys
out = sys.argv[1]
nodes = []
KIND = dict(Wall=0, HalfWall=1, Doorway=2, Floor=3, Ceiling=4, Block=5, Pillar=6, Stairs=7, Railing=8)
SURF = dict(Concrete=0, Metal=1)
FACES = dict(Both=0, Front=1, Back=2)

def col(c): return "Color(%g, %g, %g, 1)" % c
def xf(pos, yaw=0):
    a = math.radians(yaw); c, s = round(math.cos(a), 6), round(math.sin(a), 6)
    # rows of R_y
    return "Transform3D(%g, 0, %g, 0, 1, 0, %g, 0, %g, %g, %g, %g)" % (c, s, -s, c, *pos)

def piece(name, parent, kind, pos, yaw=0, **p):
    lines = ['[node name="%s" type="KitPiece" parent="%s"]' % (name, parent), "transform = " + xf(pos, yaw), "kind = %d" % KIND[kind]]
    for k, v in p.items():
        if k == "surface": v = SURF[v]
        if k == "stripe_faces": v = FACES[v]
        if isinstance(v, bool): v = "true" if v else "false"
        elif isinstance(v, tuple): v = col(v)
        lines.append("%s = %s" % (k, v))
    nodes.append("\n".join(lines))

def group(name, parent="."):
    nodes.append('[node name="%s" type="Node3D" parent="%s"]' % (name, parent))
    return name if parent == "." else parent + "/" + name

def light(name, parent, pos, color, energy, rng, shadow=False):
    nodes.append('\n'.join(['[node name="%s" type="OmniLight3D" parent="%s"]' % (name, parent),
        "transform = " + xf(pos), "light_color = " + col(color), "light_energy = %g" % energy,
        "omni_range = %g" % rng, "omni_attenuation = 1.6", "shadow_enabled = %s" % ("true" if shadow else "false")]))

CYAN = (0.1, 0.85, 1.0); MAGENTA = (1.0, 0.15, 0.7); ORANGE = (1.0, 0.45, 0.1); WHITE = (0.75, 0.85, 1.0); VIOLET = (0.55, 0.25, 1.0)
YELLOW = (1.0, 0.8, 0.15); GREEN = (0.2, 1.0, 0.5)

R, H = 40, 9          # room size, room height
CZ0, CZ1 = 18, 22     # corridor opening along z
CL, CH = 12, 4        # corridor length/height

# ── room shell ─────────────────────────
g = group("Room")
piece("Floor", g, "Floor", (0, 0, 0), length=R, depth=R, stripe_count=0)
piece("Ceiling", g, "Ceiling", (0, H, 0), length=R, depth=R, stripe_count=6, stripe_color=WHITE, stripe_color_b=WHITE, stripe_energy=2.0, stripe_width=0.1, stripe_from=0.08, stripe_to=0.92, bake_light_energy=1.4)
wall = dict(height=H, stripe_count=2, stripe_color=CYAN, stripe_color_b=VIOLET, stripe_from=0.0, stripe_to=0.7, base_glow=True)
piece("WallNorth", g, "Wall", (0, 0, 0), length=R, stripe_faces="Front", **wall)
piece("WallSouth", g, "Wall", (0, 0, R), length=R, stripe_faces="Back", **wall)
for side, x, face in (("West", 0, "Back"), ("East", R, "Front")):
    piece("Wall%sA" % side, g, "Wall", (x, 0, 0), -90, length=CZ0, stripe_faces=face, **wall)
    piece("Wall%sB" % side, g, "Wall", (x, 0, CZ1), -90, length=R - CZ1, stripe_faces=face, **wall)
    piece("Wall%sLintel" % side, g, "Wall", (x, CH, CZ0), -90, length=CZ1 - CZ0, height=H - CH, stripe_count=0, panel_height=2.0)
    for z in (CZ0, CZ1):
        piece("Frame%s%d" % (side, z), g, "Pillar", (x, 0, z), height=CH, thickness=0.4, surface="Metal", stripe_count=1, stripe_vertical=True, stripe_color=ORANGE, stripe_color_b=ORANGE, stripe_energy=3.0)
for i, (x, z) in enumerate(((0, 0), (R, 0), (0, R), (R, R))):
    piece("Corner%d" % i, g, "Pillar", (x, 0, z), height=H, thickness=0.9, surface="Metal", stripe_count=0)

# ── platform (climbable from the west and east faces; stairs north and south) ──
P0, P1, PH = 15, 25, 2
g = group("Platform")
piece("Base", g, "Block", (P0, 0, P0), length=P1 - P0, depth=P1 - P0, height=PH, surface="Metal", panel_width=2.0, panel_height=0, stripe_count=0, edge_glow=True, base_glow=True, stripe_color=CYAN, stripe_color_b=CYAN, stripe_energy=3.0)
piece("Deck", g, "Floor", (P0, PH, P0), length=P1 - P0, depth=P1 - P0, thickness=0.08, surface="Metal", panel_width=1.0, stripe_count=0)
stairs = dict(length=2, depth=4, height=PH, surface="Metal", stripe_count=2, stripe_color=CYAN, stripe_color_b=CYAN, stripe_energy=2.5)
piece("StairsNorth", g, "Stairs", (19, 0, P0 - 4), **stairs)
piece("StairsSouth", g, "Stairs", (21, 0, P1 + 4), 180, **stairs)
rail = dict(surface="Metal", stripe_count=0)
piece("RailN1", g, "Railing", (P0, PH, P0 + 0.08), length=4, **rail)
piece("RailN2", g, "Railing", (21, PH, P0 + 0.08), length=4, **rail)
piece("RailS1", g, "Railing", (P0, PH, P1 - 0.08), length=4, **rail)
piece("RailS2", g, "Railing", (21, PH, P1 - 0.08), length=4, **rail)
# a step crate on the west face: mantle the crate, then climb the deck
piece("StepWest", g, "Block", (P0 - 1.2, 0, 19), length=1.2, depth=2, height=1.0, surface="Metal", panel_width=0, stripe_count=0, edge_glow=True, stripe_color=YELLOW, stripe_color_b=YELLOW, stripe_energy=2.0, bake_light_energy=0.6)
nodes.append('[node name="DataNode" type="DataNode" parent="Platform"]\ntransform = ' + xf((20, PH, 20)))

# ── obstacle course: a loop of lanes around the platform ─────────────
# barrier(x, z, height, along): thin wall across the lane (vault).
# box(x, z, lx, lz, height): solid block (mantle / climb).
g = group("Course")
n = [0]
def nm(k):
    n[0] += 1
    return "%s%02d" % (k, n[0])
def barrier(x, z, h, along_z, length=4, color=MAGENTA):
    # runs along the lane's cross direction so you have to go over it
    piece(nm("Bar"), g, "HalfWall", (x, 0, z), -90 if along_z else 0, length=length, height=h, thickness=0.3, surface="Metal",
          panel_width=0, panel_height=0, stripe_count=0, edge_glow=True, stripe_color=color, stripe_color_b=color, stripe_energy=2.2, bake_light_energy=0.6)
def box(x, z, lx, lz, h, color=CYAN, surface="Concrete"):
    piece(nm("Box"), g, "Block", (x, 0, z), length=lx, depth=lz, height=h, surface=surface, panel_width=0, panel_height=0,
          stripe_count=0, edge_glow=True, stripe_color=color, stripe_color_b=color, stripe_energy=2.0, bake_light_energy=0.6)

# north lane (z 4..8), west → east
barrier(6, 4, 0.6, True)              # knee high: hop over
barrier(10, 4, 1.0, True)             # waist: vault with a hand plant
box(13.5, 4, 2, 4, 1.2, ORANGE)       # mantle on, walk across, drop
box(18, 4, 1.6, 4, 1.8, CYAN)         # climb
box(19.6, 4, 1.6, 4, 1.2, CYAN)       #  …step down
barrier(24, 4, 1.3, True, color=ORANGE)  # chest high vault
box(28, 4, 2, 4, 2.4, VIOLET)         # the tall one
barrier(33, 4, 0.9, True)
# east lane (x 32..36), north → south (corridor gap at z 17..23)
barrier(32, 11, 1.1, False, color=GREEN)
box(32, 13.5, 4, 2.5, 1.5, GREEN)     # climb onto a long ledge
box(32, 25, 4, 2, 2.0, VIOLET)
barrier(32, 30, 0.8, False, color=GREEN)
barrier(32, 32.5, 1.2, False, color=GREEN)
# south lane (z 32..36), east → west
box(26, 32, 2, 4, 0.9, YELLOW)        # waist-high crate: mantle
barrier(22, 32, 1.1, True, color=YELLOW)
box(16, 32, 3, 4, 2.2, ORANGE)
barrier(11, 32, 0.6, True, color=YELLOW)
box(6.5, 32, 1.5, 4, 1.6, CYAN)
# west lane (x 4..8), south → north (corridor gap at z 17..23)
barrier(4, 27, 1.0, False)
box(4, 24.5, 4, 0.6, 1.3, MAGENTA)   # thin box: vaultable from either side
box(4, 12, 4, 2, 1.8, MAGENTA)
barrier(4, 9, 1.2, False)

for i, (x, z) in enumerate(((10, 10), (30, 10), (10, 30), (30, 30))):
    piece("Cover%d" % i, g, "HalfWall", (x - 1.5, 0, z), 0, length=3, surface="Metal", panel_width=1.5, panel_height=0, stripe_count=0, edge_glow=True, stripe_color=MAGENTA, stripe_color_b=MAGENTA, stripe_energy=2.0, bake_light_energy=0.7)

# ── corridors ──────────────────────────
for side, x0, color in (("West", -CL, MAGENTA), ("East", R, ORANGE)):
    g = group("Corridor" + side)
    piece("Floor", g, "Floor", (x0, 0, CZ0), length=CL, depth=CZ1 - CZ0, stripe_count=0)
    piece("Ceiling", g, "Ceiling", (x0, CH, CZ0), length=CL, depth=CZ1 - CZ0, stripe_count=1, stripe_color=WHITE, stripe_color_b=WHITE, stripe_energy=1.8, stripe_width=0.08)
    cw = dict(height=CH, stripe_count=1, stripe_color=color, stripe_color_b=color, stripe_from=0.0, stripe_to=0.5, base_glow=True, stripe_energy=2.5)
    piece("WallLeft", g, "Wall", (x0, 0, CZ0), length=CL, stripe_faces="Front", **cw)
    piece("WallRight", g, "Wall", (x0, 0, CZ1), length=CL, stripe_faces="Back", **cw)
    end_x = x0 if side == "West" else x0 + CL
    piece("EndWall", g, "Wall", (end_x, 0, CZ0), -90, length=CZ1 - CZ0, height=CH, stripe_count=3, stripe_vertical=True, stripe_from=0.2, stripe_to=0.8, stripe_color=color, stripe_color_b=color, stripe_energy=3.0)
    piece("Cover", g, "HalfWall", (x0 + 5, 0, CZ0 + 0.2), -90, length=1.8, surface="Metal", panel_width=0, stripe_count=0, edge_glow=True, stripe_color=color, stripe_color_b=color, stripe_energy=2.0, bake_light_energy=0.7)

# ── doors & gates (physics; see rust/src/door.rs) ──────────────
def door(name, parent, pos, yaw=0, **p):
    lines = ['[node name="%s" type="Door" parent="%s"]' % (name, parent), "transform = " + xf(pos, yaw)]
    for k, v in p.items():
        if isinstance(v, bool): v = "true" if v else "false"
        elif isinstance(v, tuple): v = col(v)
        lines.append("%s = %s" % (k, v))
    nodes.append("\n".join(lines))

g = group("Doors")
# Hinges sit 5 cm off the jamb, on the wall's centre line; with 0.3 m walls the
# leaf clears the jamb up to ~95°, hence the ±92° swing (Door default).
# west corridor: a single swing door between the spawn and the room
DX = -3.5
piece("DoorwayWest", g, "Doorway", (DX, 0, CZ0), -90, length=CZ1 - CZ0, height=CH, opening_width=1.2, opening_height=2.3,
      stripe_count=1, stripe_color=MAGENTA, stripe_color_b=MAGENTA, stripe_energy=2.5, panel_height=0, bake_light_energy=0.7)
door("DoorWest", g, (DX, 0, 19.45), -90, width=1.12, height=2.25, color=MAGENTA)
# east corridor: double doors
EX = 46
piece("DoorwayEast", g, "Doorway", (EX, 0, CZ0), -90, length=CZ1 - CZ0, height=CH, opening_width=2.0, opening_height=2.3,
      stripe_count=1, stripe_color=ORANGE, stripe_color_b=ORANGE, stripe_energy=2.5, panel_height=0, bake_light_energy=0.7)
door("DoorEastA", g, (EX, 0, 19.05), -90, width=0.93, height=2.25, color=ORANGE)
door("DoorEastB", g, (EX, 0, 20.95), -90, width=0.93, height=2.25, mirror=True, color=ORANGE)
# west lane: a single waist-high gate between two stubs
stub = dict(height=1.0, surface="Metal", panel_width=0, panel_height=0, stripe_count=0, edge_glow=True, stripe_energy=2.0, bake_light_energy=0.5)
piece("GateWestL", g, "HalfWall", (4, 0, 16), 0, length=1.4, stripe_color=GREEN, stripe_color_b=GREEN, **stub)
piece("GateWestR", g, "HalfWall", (6.6, 0, 16), 0, length=1.4, stripe_color=GREEN, stripe_color_b=GREEN, **stub)
door("GateWest", g, (5.45, 0, 16), 0, width=1.12, height=0.9, gate=True, color=GREEN)
# east lane: a double gate
piece("GateEastL", g, "HalfWall", (32, 0, 20), 0, length=1.0, stripe_color=YELLOW, stripe_color_b=YELLOW, **stub)
piece("GateEastR", g, "HalfWall", (35, 0, 20), 0, length=1.0, stripe_color=YELLOW, stripe_color_b=YELLOW, **stub)
door("GateEastA", g, (33.05, 0, 20), 0, width=0.93, height=0.9, gate=True, color=YELLOW)
door("GateEastB", g, (34.95, 0, 20), 0, width=0.93, height=0.9, gate=True, mirror=True, color=YELLOW)

nodes.append('''[node name="LightmapGI" type="LightmapGI" parent="."]
quality = 0
bounces = 4
texel_scale = 0.8
use_denoiser = true
environment_mode = 0
generate_probes_subdiv = 2''')
nodes.append('''[node name="RoomProbe" type="ReflectionProbe" parent="."]
position = Vector3(20, 4, 20)
update_mode = 0
size = Vector3(40, 9, 40)
origin_offset = Vector3(0, -2.5, 0)
box_projection = true
interior = true
enable_shadows = false
ambient_mode = 0''')

header = '''[gd_scene format=3]

[ext_resource type="PackedScene" path="res://player.tscn" id="player"]

[sub_resource type="Environment" id="Env"]
background_mode = 1
background_color = Color(0.004, 0.005, 0.008, 1)
ambient_light_source = 2
ambient_light_color = Color(0.07, 0.08, 0.11, 1)
ambient_light_energy = 0.35
tonemap_mode = 4
tonemap_exposure = 1.35
glow_enabled = true
glow_levels/2 = 0.3
glow_levels/3 = 0.7
glow_levels/4 = 1.0
glow_levels/5 = 1.0
glow_levels/6 = 0.6
glow_intensity = 0.7
glow_bloom = 0.04
glow_hdr_threshold = 0.9
ssao_enabled = true
ssao_radius = 1.4
ssao_intensity = 2.5
ssao_power = 1.6
ssao_detail = 0.6
ssr_enabled = true
ssr_max_steps = 40
ssr_fade_in = 0.1
ssr_fade_out = 1.5
ssr_depth_tolerance = 0.4
volumetric_fog_enabled = true
volumetric_fog_density = 0.012
volumetric_fog_albedo = Color(0.8, 0.82, 0.86, 1)
volumetric_fog_anisotropy = 0.4
volumetric_fog_length = 48.0
volumetric_fog_ambient_inject = 0.5

[node name="TestRoom" type="Node3D"]

[node name="WorldEnvironment" type="WorldEnvironment" parent="."]
environment = SubResource("Env")
'''
# enemies: two combat drones, one either side of the central platform
drones = "\n\n".join('[node name="%s" type="Drone" parent="."]\ntransform = %s' % (n, xf(p, yaw))
                      for n, p, yaw in (("DroneA", (11.5, 2.6, 21), -90), ("DroneB", (29, 2.6, 15), 90)))
nodes.append(drones)
player = '''[node name="Player" parent="." instance=ExtResource("player")]
transform = ''' + xf((-10, 0.05, 20), -90)
open(out, "w").write(header + "\n" + "\n\n".join(nodes) + "\n\n" + player + "\n")
print(len(nodes), "nodes")
