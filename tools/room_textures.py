#!/usr/bin/env python3
"""Draw the textures of the workshop's furniture (issue #153).

    python3 tools/room_textures.py [game/textures/room]

oak.jpg      a glued oak board, 1.4 x 0.9 m, six staves, grain along the
             long side; every wooden thing in the room is cut from it
plaster.png  bumps of a plastered wall, grey, repeats

Everything is computed here, no photo is used: own work, MIT. The result is
the same on every run. Needs numpy and Pillow.
"""
import sys
from pathlib import Path

import numpy as np
from PIL import Image

W, H = 3072, 1976  # pixels
SIZE = 1.4, 0.9  # metres
STAVES = 6
rng = np.random.default_rng(153)


def noise(w, h, nx, ny):
    """Smooth noise around 0, about 1 at most, with nx x ny blobs."""
    grid = rng.normal(0, 0.4, (max(ny, 2), max(nx, 2))).astype(np.float32)
    return np.asarray(Image.fromarray(grid).resize((w, h), Image.BICUBIC))


def stave(w, h):
    """One board: brightness 0 (dark late wood, pores) to 1."""
    x = np.linspace(0, SIZE[0], w, dtype=np.float32)[None, :]
    y = np.linspace(0, SIZE[1] / STAVES, h, dtype=np.float32)[:, None]
    # Sawn through a trunk whose rings are cones around a wavy pith: where the
    # cut runs along a ring, the grain draws the flames of a flat-sawn board.
    heart = rng.uniform(-0.03, 0.18)
    depth = rng.uniform(0.012, 0.05) + rng.uniform(-0.03, 0.03) * x
    wave = 0.012 * noise(w, h, 5, 2) + 0.0022 * noise(w, h, 22, 6) + 0.0005 * noise(w, h, 60, 40)
    r = np.hypot(y - heart + wave, depth + 0.010 * noise(w, h, 4, 2))
    ring = (r / rng.uniform(0.0042, 0.0062) + 0.35 * noise(w, h, 3, 4)) % 1.0
    early = np.exp(-((ring - 0.12) / 0.13) ** 2)  # the porous start of a year
    tone = 0.74 - 0.20 * early - 0.09 * ring
    # Pores: dark dashes along the grain, most of them in the early wood.
    dashes = noise(w, h, w // 16, h)
    tone -= (0.05 + 0.30 * early) * np.clip(dashes * 2.2 - 0.35, 0, 1)
    # Fibres, silky ray flecks, slow changes of colour.
    tone += 0.045 * noise(w, h, w // 60, h // 2)
    tone += 0.10 * np.clip(noise(w, h, w // 22, h // 7) - 0.75, 0, 1)
    tone += 0.05 * noise(w, h, 6, 3)
    return tone + rng.uniform(-0.055, 0.055)


def oak():
    edges = np.linspace(0, H, STAVES + 1).astype(int)
    tone = np.concatenate([stave(W, b - a) for a, b in zip(edges, edges[1:])])
    warm = np.concatenate([np.full((b - a, 1), rng.uniform(-1, 1)) for a, b in zip(edges, edges[1:])])
    for e in edges[1:-1]:  # the glue lines
        tone[e - 1:e + 1] -= 0.16
    t = np.clip(tone, 0, 1)[..., None]
    dark, light = np.array([82, 50, 26.0]), np.array([222, 176, 118.0])
    rgb = dark + (light - dark) * t + warm[..., None] * np.array([3.0, 0.0, -4.0])
    return Image.fromarray(np.clip(rgb, 0, 255).astype(np.uint8))


def plaster(n=512):
    """Sum of waves that fit the tile, so that it repeats without a seam."""
    f = np.fft.fft2(rng.normal(size=(n, n)))
    k = np.hypot(np.fft.fftfreq(n)[:, None], np.fft.fftfreq(n)[None, :]) * n
    a = np.real(np.fft.ifft2(f / (1 + (k / 14) ** 1.2)))
    a = (a - a.mean()) / a.std()
    return Image.fromarray(np.clip(236 + 3.5 * a, 0, 255).astype(np.uint8))


if __name__ == "__main__":
    out = Path(sys.argv[1] if len(sys.argv) > 1 else "game/textures/room")
    out.mkdir(parents=True, exist_ok=True)
    oak().save(out / "oak.jpg", quality=86)
    plaster().save(out / "plaster.png")
