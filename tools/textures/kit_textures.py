"""Pixel-art kit textures: 64x64 px per 2 m tile (32 px/m), limited palettes,
plus matching normal maps from a height field. Writes into godot/assets/kit/tex/.

    python3 tools/textures/kit_textures.py
"""
import os

import numpy as np
from PIL import Image

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
OUT = os.path.join(ROOT, "godot", "assets", "kit", "tex")
N = 64
rng = np.random.default_rng(7)


def quantise(img, palette):
    """Snap a 0..1 float image onto a palette (list of RGB 0..255) by luminance rank."""
    pal = np.array(palette, dtype=np.float32)
    idx = np.clip((img * len(pal)).astype(int), 0, len(pal) - 1)
    return pal[idx].astype(np.uint8)


def value_noise(scale, octaves=3):
    out = np.zeros((N, N))
    amp, tot = 1.0, 0.0
    for o in range(octaves):
        s = scale * 2 ** o
        g = rng.random((s, s))
        # tileable nearest-upscale with a little smoothing
        up = np.kron(g, np.ones((N // s, N // s)))
        up = (up + np.roll(up, 1, 0) + np.roll(up, 1, 1) + np.roll(np.roll(up, 1, 0), 1, 1)) / 4
        out += up * amp
        tot += amp
        amp *= 0.5
    return out / tot


def normal_from_height(h, strength=2.0):
    dx = (np.roll(h, -1, 1) - np.roll(h, 1, 1)) * strength
    dy = (np.roll(h, -1, 0) - np.roll(h, 1, 0)) * strength
    n = np.dstack([-dx, dy, np.ones_like(h)])
    n /= np.linalg.norm(n, axis=2, keepdims=True)
    return ((n * 0.5 + 0.5) * 255).astype(np.uint8)


def save(name, rgb, height, strength):
    os.makedirs(OUT, exist_ok=True)
    Image.fromarray(rgb, "RGB").save(os.path.join(OUT, name + ".png"))
    Image.fromarray(normal_from_height(height, strength), "RGB").save(os.path.join(OUT, name + "_n.png"))
    print("wrote", name)


def concrete_blocks():
    """Cast blocks, 0.5 x 0.25 m (16 x 8 px), running bond, dark mortar, stains."""
    tone = np.zeros((N, N))
    h = np.ones((N, N))
    for row in range(N // 8):
        off = 8 if row % 2 else 0
        for col in range(N // 16):
            x0, y0 = (col * 16 + off) % N, row * 8
            t = 0.45 + rng.random() * 0.25
            for y in range(y0, y0 + 8):
                for x in range(x0, x0 + 16):
                    tone[y % N, x % N] = t
            # mortar on the top and left edge
            for x in range(x0, x0 + 16):
                h[y0 % N, x % N] = 0.0
            for y in range(y0, y0 + 8):
                h[y % N, x0 % N] = 0.0
            # lit top-left bevel, shaded bottom-right
            for x in range(x0 + 1, x0 + 16):
                tone[(y0 + 1) % N, x % N] += 0.08
            for x in range(x0 + 1, x0 + 16):
                tone[(y0 + 7) % N, x % N] -= 0.08
    grit = value_noise(8, 3)
    speck = rng.random((N, N))
    stain = np.clip(value_noise(2, 2) * 1.6 - 0.6, 0, 1)  # big dark water stains
    drips = np.zeros((N, N))
    for _ in range(7):
        x = rng.integers(0, N)
        y = rng.integers(0, N)
        L = rng.integers(6, 22)
        for k in range(L):
            drips[(y + k) % N, x] = max(drips[(y + k) % N, x], 1 - k / L)
    v = tone * (0.75 + grit * 0.5) - stain * 0.22 - drips * 0.18
    v = np.where(speck > 0.94, v - 0.12, v)
    v = np.where(speck < 0.03, v + 0.1, v)
    v = np.where(h == 0, 0.08 + grit * 0.08, v)
    pal = [(14, 14, 18), (24, 24, 29), (33, 33, 39), (42, 42, 48), (52, 51, 57), (62, 60, 66), (74, 71, 75), (88, 84, 86)]
    rgb = quantise(np.clip(v, 0, 0.999), pal)
    height = h * (0.7 + grit * 0.3)
    save("concrete", rgb, height, 3.0)


def metal_panels():
    """1 m panels (32 px) with seams, corner rivets, a ribbed band and scratches."""
    v = np.zeros((N, N))
    h = np.ones((N, N)) * 0.6
    grit = value_noise(8, 2)
    for py in range(2):
        for px in range(2):
            t = 0.5 + rng.random() * 0.15
            v[py * 32:(py + 1) * 32, px * 32:(px + 1) * 32] = t
    v += (grit - 0.5) * 0.18
    # seams
    for k in (0, 32):
        v[k, :] = 0.05
        v[:, k] = 0.05
        h[k, :] = 0.0
        h[:, k] = 0.0
        v[(k + 1) % N, :] += 0.12
        v[:, (k + 1) % N] += 0.1
    # ribbed band across the middle of each panel
    for py in range(2):
        for r in range(4):
            y = py * 32 + 12 + r * 3
            v[y, :] = np.where(np.arange(N) % 32 > 1, v[y, :] + 0.16, v[y, :])
            v[y + 1, :] -= 0.1
            h[y, :] = 1.0
    # rivets
    for py in range(2):
        for px in range(2):
            for dy, dx in ((3, 3), (3, 28), (28, 3), (28, 28)):
                y, x = py * 32 + dy, px * 32 + dx
                v[y, x] += 0.28
                v[y + 1, x] -= 0.12
                h[y, x] = 1.0
    # scratches
    for _ in range(18):
        x, y = rng.integers(0, N, 2)
        L = rng.integers(3, 9)
        d = rng.choice([-1, 1])
        for k in range(L):
            v[(y + k) % N, (x + k * d) % N] += 0.14
    pal = [(10, 11, 14), (18, 20, 24), (26, 28, 33), (34, 37, 43), (44, 47, 54), (56, 60, 68), (72, 76, 86), (96, 100, 110)]
    rgb = quantise(np.clip(v, 0, 0.999), pal)
    save("metal", rgb, h, 2.5)


def trim():
    """Dark trim: fine grain with small scuffs, 32 px tile."""
    grit = value_noise(8, 3)
    speck = rng.random((N, N))
    v = 0.3 + grit * 0.3 + np.where(speck > 0.95, 0.15, 0)
    pal = [(8, 8, 10), (13, 13, 16), (18, 18, 22), (24, 24, 29), (32, 32, 38)]
    rgb = quantise(np.clip(v, 0, 0.999), pal)
    save("trim", rgb, grit, 1.5)


def floor_slabs():
    """Poured slabs, 1 m (32 px) with expansion joints, cracks, grime and a
    roughness map with puddles (dark = glossy) so neon reflects in the wet patches."""
    grit = value_noise(8, 3)
    big = value_noise(2, 2)
    speck = rng.random((N, N))
    v = np.zeros((N, N))
    h = np.ones((N, N)) * 0.7
    for py in range(2):
        for px in range(2):
            v[py * 32:(py + 1) * 32, px * 32:(px + 1) * 32] = 0.5 + rng.random() * 0.12
    v += (grit - 0.5) * 0.25
    for k in (0, 32):
        v[k, :] = 0.06
        v[:, k] = 0.06
        h[k, :] = 0.0
        h[:, k] = 0.0
        v[(k + 1) % N, :] -= 0.06
    # cracks: random walks
    for _ in range(5):
        x, y = rng.integers(0, N, 2)
        for _ in range(rng.integers(10, 26)):
            v[y % N, x % N] = 0.1
            h[y % N, x % N] = 0.2
            x += rng.choice([-1, 0, 1, 1])
            y += rng.choice([0, 1])
    # painted hazard line along one edge of each slab row
    for py in range(2):
        y = py * 32 + 29
        stripe = ((np.arange(N) // 3) % 2 == 0)
        v[y, :] = np.where(stripe, 0.95, v[y, :])
    v -= np.clip(big * 1.4 - 0.75, 0, 1) * 0.3  # grime
    v = np.where(speck > 0.95, v - 0.1, v)
    pal = [(12, 12, 15), (20, 20, 24), (28, 28, 33), (36, 36, 42), (45, 45, 51), (55, 54, 60), (66, 64, 70), (150, 120, 40)]
    rgb = quantise(np.clip(v, 0, 0.999), pal)
    save("floor", rgb, h, 2.5)
    # roughness: puddles low, joints high
    yy, xx = np.mgrid[0:N, 0:N]
    wet = np.zeros((N, N))
    for _ in range(6):  # tileable blobby puddles
        cx, cy = rng.random(2) * N
        rx, ry = rng.uniform(4, 11, 2)
        dx = np.minimum(abs(xx - cx), N - abs(xx - cx)) / rx
        dy = np.minimum(abs(yy - cy), N - abs(yy - cy)) / ry
        wet = np.maximum(wet, 1 - (dx * dx + dy * dy))
    wet = np.clip((wet + (grit - 0.5) * 0.6) * 2.5, 0, 1)
    rough = 0.85 - wet * 0.75
    rough = np.where(h == 0, 0.95, rough)
    rough = np.round(rough * 4) / 4  # stepped, pixel-art puddle edges
    Image.fromarray((rough * 255).astype(np.uint8), "L").save(os.path.join(OUT, "floor_r.png"))


concrete_blocks()
metal_panels()
trim()
floor_slabs()
