#!/usr/bin/env python3
"""Generate the dev mod's particle sprites.

Writes these collections of 8-bit RGBA frames into `content/dev/textures/` (or
`--out`), each in a folder of its own name. 32 texels are a metre.

* `fire_puff`: 32 x 32, six frames, once through. A white-hot ball that swells,
  breaks into tongues and gutters out in dull red rags. The hue is painted in.
* `soot_puff`: 32 x 32, four billows of smoke lit from the top left, in greys.
  Alpha is 0 or 255, with a rim that crumbles on a 4 x 4 grid.
* `glow_puff`: 32 x 32, one frame. A round glow in five dithered alpha steps.
* `spark`: 4 x 4, one frame. A bright head over a dimmer tail, to be stretched.
* `molten_drop`: 8 x 8, four drops of metal 3 to 5 texels across, in greys.
  Alpha is 0 or 255.
* `bolt_scrap`: 8 x 8, a bolt, a nut, a bent plate and a shard, in greys, each
  with a normal map, so they glint. Alpha is 0 or 255.

A grey collection takes its hue from the layer's `color`. Clear texels hold a
colour near their neighbours', so filtering at an edge pulls in no black.
Standard library only, no randomness: the same texels on every run.
"""

import argparse
import math
import sys
from pathlib import Path

from gen_impact_sprites import BAYER, drawn
from gen_see_through_fixtures import png_bytes

DEFAULT_OUT = Path(__file__).resolve().parent.parent / "content/dev/textures"

PUFF_SIZE = 32
MIDDLE = (PUFF_SIZE - 1) / 2

FIRE_FRAMES = 6
# Coolest to hottest.
FIRE_COLORS = (
    (92, 18, 14),
    (168, 38, 16),
    (226, 84, 22),
    (250, 146, 40),
    (255, 208, 92),
    (255, 246, 206),
)

# Billows of each soot frame: (x, y, radius) from the middle, front one last.
SOOT_BILLOWS = (
    ((-5, 5, 8), (6, 4, 8), (-6, -4, 7), (5, -6, 7), (0, 0, 8)),
    ((6, 6, 7), (-6, 6, 7), (7, -3, 7), (-3, -7, 7), (-3, 0, 8)),
    ((0, 7, 8), (-7, 1, 7), (7, 2, 7), (4, -7, 6), (-3, -5, 7), (2, 1, 6)),
    ((-6, 7, 6), (5, 7, 7), (-7, -2, 7), (7, -4, 6), (0, -7, 7), (1, 1, 7)),
)
SOOT_GREYS = (92, 124, 158, 194, 230)

GLOW_ALPHAS = (0, 40, 88, 144, 200, 248)

SPARK = """
.99.
9999
.76.
.54.
"""

DROPS = [
    """
    ........
    ...88...
    ..8998..
    ..8987..
    ..7876..
    ...66...
    ........
    ........
    """,
    """
    ........
    ........
    ..898...
    .89987..
    .78876..
    ..766...
    ........
    ........
    """,
    """
    ........
    ...8....
    ...98...
    ..8987..
    ..7876..
    ...66...
    ........
    ........
    """,
    """
    ........
    ........
    ........
    ...88...
    ..8976..
    ...66...
    ........
    ........
    """,
]

SCRAP = [
    # A bolt: its head, then the thread.
    """
    ........
    .898....
    .8987...
    .77876..
    ....876.
    .....865
    ......5.
    ........
    """,
    # A nut round its hole.
    """
    ........
    ..8998..
    .897787.
    .87..76.
    .87..65.
    .777655.
    ..6655..
    ........
    """,
    # A plate bent along its middle.
    """
    ........
    .9988...
    .99887..
    ..98876.
    ..54556.
    ...4455.
    ....45..
    ........
    """,
    # A shard.
    """
    ........
    ......9.
    ....998.
    ...9887.
    ..8876..
    .7765...
    .65.....
    ........
    """,
]

# How far a scrap's normal leans for each step of grey between neighbours.
SCRAP_RELIEF = 0.45


def lattice(x, y, salt):
    """A number from 0 to 1 that stays the same for one lattice point."""
    mixed = (x * 374761393 + y * 668265263 + salt * 2147483647) & 0xFFFFFFFF
    mixed = ((mixed ^ (mixed >> 13)) * 1274126177) & 0xFFFFFFFF
    return ((mixed ^ (mixed >> 16)) & 0xFFFF) / 0xFFFF


def noise(x, y, salt):
    """`lattice`, smoothed between its points."""
    left, top = math.floor(x), math.floor(y)
    across, down = x - left, y - top
    across, down = (t * t * (3 - 2 * t) for t in (across, down))
    rows = [
        lattice(left, row, salt) * (1 - across) + lattice(left + 1, row, salt) * across
        for row in (top, top + 1)
    ]
    return rows[0] * (1 - down) + rows[1] * down


def billowing(x, y, salt):
    """Two octaves of `noise`, coarse over fine."""
    return 0.68 * noise(x / 6, y / 6, salt) + 0.32 * noise(x / 3, y / 3, salt + 7)


def puff(texel):
    return [[texel(x, y) for x in range(PUFF_SIZE)] for y in range(PUFF_SIZE)]


def fire(frame):
    """One frame of the fireball: `frame` 0 is white-hot, the last nearly out."""
    age = frame / (FIRE_FRAMES - 1)
    radius = 9.5 + 6.5 * math.sqrt(age)
    # Older fire is cooler and more torn.
    heat = 1.5 - 1.15 * age
    torn = 0.55 + 1.05 * age
    hottest = len(FIRE_COLORS) - 1 - round(3 * age)

    def texel(x, y):
        out = math.hypot(x - MIDDLE, y - MIDDLE) / radius
        # The billows hold their shape and climb a little as the fire ages.
        lump = billowing(x, y + 4 * age, 3) - 0.5
        warmth = heat * (1 - out * out) + torn * lump
        if out >= 1 or warmth <= 0.12:
            return FIRE_COLORS[0] + (0,)
        level = warmth * len(FIRE_COLORS) + (BAYER[y % 4][x % 4] - 7.5) / 32
        return FIRE_COLORS[max(0, min(hottest, int(level)))] + (255,)

    return puff(texel)


def soot(frame):
    """One puff of smoke, as overlapping balls lit from the top left."""

    def texel(x, y):
        shade, cover = None, 0.0
        for bx, by, radius in SOOT_BILLOWS[frame]:
            across = (x - MIDDLE - bx) / radius
            down = (y - MIDDLE - by) / radius
            depth = 1 - across * across - down * down
            if depth <= 0:
                continue
            cover = max(cover, depth)
            shade = 0.45 * math.sqrt(depth) - 0.35 * across - 0.5 * down + 0.2
        grain = (BAYER[y % 4][x % 4] + 0.5) / 16
        # The outermost texels thin out instead of ending in a clean ring.
        if shade is None or cover < 0.3 * grain:
            return (SOOT_GREYS[1],) * 3 + (0,)
        level = shade * (len(SOOT_GREYS) - 1) + (grain - 0.5) * 0.6
        return (SOOT_GREYS[max(0, min(len(SOOT_GREYS) - 1, round(level)))],) * 3 + (255,)

    return puff(texel)


def glow():
    def texel(x, y):
        out = math.hypot(x - MIDDLE, y - MIDDLE) / 15.5
        level = max(0.0, 1 - out) ** 1.4 * (len(GLOW_ALPHAS) - 1)
        # Nothing past the rim, so no lone texel stands off it.
        step = int(level + (BAYER[y % 4][x % 4] + 0.5) / 16) if level > 0.2 else 0
        return (255, 255, 255, GLOW_ALPHAS[min(step, len(GLOW_ALPHAS) - 1)])

    return puff(texel)


def relief(rows):
    """The normal map of a drawn frame, its greys read as height."""

    def height(x, y):
        inside = 0 <= y < len(rows) and 0 <= x < len(rows[0]) and rows[y][x][3]
        return rows[y][x][0] / 28 if inside else 0

    def texel(x, y):
        if not rows[y][x][3]:
            return (128, 128, 255, 255)
        # Green points up the image.
        lean = [
            max(-1.0, min(1.0, SCRAP_RELIEF * step / 2))
            for step in (height(x - 1, y) - height(x + 1, y), height(x, y + 1) - height(x, y - 1))
        ]
        length = math.sqrt(lean[0] ** 2 + lean[1] ** 2 + 1)
        return tuple(round(127.5 + 127.5 * axis / length) for axis in (*lean, 1)) + (255,)

    return [[texel(x, y) for x in range(len(rows[0]))] for y in range(len(rows))]


def collections():
    """Every collection: its name to its frames, as rows of RGBA texels."""
    return {
        "fire_puff": [fire(frame) for frame in range(FIRE_FRAMES)],
        "soot_puff": [soot(frame) for frame in range(len(SOOT_BILLOWS))],
        "glow_puff": [glow()],
        "spark": [drawn(SPARK, 198)],
        "molten_drop": [drawn(art, 198) for art in DROPS],
        "bolt_scrap": [drawn(art, 170) for art in SCRAP],
    }


def write_collections(out_dir):
    """Write every frame as `<name>/<name>_NN.png`, the scrap's with its normal
    map beside it; returns how many files."""
    written = 0
    for name, frames in collections().items():
        folder = out_dir / name
        folder.mkdir(parents=True, exist_ok=True)
        for index, rows in enumerate(frames):
            images = {"": rows}
            if name == "bolt_scrap":
                images["_normal"] = relief(rows)
            for suffix, texels in images.items():
                (folder / f"{name}_{index:02}{suffix}.png").write_bytes(png_bytes(texels))
                written += 1
    return written


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT)
    args = parser.parse_args(argv)
    print(f"wrote {write_collections(args.out)} file(s) under {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
