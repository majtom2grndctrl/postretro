#!/usr/bin/env python3
"""Generate the engine's own impact sprites.

Writes four collections of 8-bit RGBA frames into `core/textures/impact/` (or
`--out`). Every texel is a grey, so a layer's `color` alone gives its hue, and
32 texels are a metre.

* `spark`: 4 x 4, two frames. A hot dot, then a cooler one.
* `dust`: 16 x 16, four frames. A soft-edged puff that spreads and thins, in
  four alpha steps dithered on a 4 x 4 grid.
* `chip`: 8 x 8, four bits of rubble 2 to 5 texels across, lit from the top
  left. Alpha is 0 or 255.
* `blood`: 8 x 8, four drops 2 to 5 texels across with a wet glint. Alpha is 0
  or 255.

Clear texels hold a grey near their neighbours', so filtering at an edge pulls
in no black. Standard library only, no randomness: the same texels on every run.
"""

import argparse
import math
import sys
from pathlib import Path

from gen_see_through_fixtures import png_bytes

DEFAULT_OUT = Path(__file__).resolve().parent.parent / "core/textures/impact"

# A mark's grey: "1" the darkest, "9" white. "." is clear.
GREYS = {str(step): 255 * step // 9 for step in range(1, 10)}

SPARKS = [
    """
    .77.
    7997
    7997
    .77.
    """,
    """
    ....
    .97.
    .75.
    ....
    """,
]

CHIPS = [
    """
    ........
    ........
    ..988...
    .98876..
    .88765..
    ..7655..
    ........
    ........
    """,
    """
    ........
    ....9...
    ...98...
    ...87...
    ...76...
    ...5....
    ........
    ........
    """,
    """
    ........
    ........
    ...98...
    ..9886..
    ..8865..
    ...55...
    ........
    ........
    """,
    """
    ........
    ........
    ........
    ...987..
    ...65...
    ........
    ........
    ........
    """,
]

DROPS = [
    """
    ........
    ........
    ..777...
    .79876..
    .78776..
    .77765..
    ..655...
    ........
    """,
    """
    ........
    ....7...
    ...77...
    ..7976..
    ..7765..
    ...55...
    ........
    ........
    """,
    """
    ........
    ........
    ...77...
    ..7976..
    ...65...
    ........
    ........
    ........
    """,
    """
    ........
    ........
    ........
    ...97...
    ...76...
    ........
    ........
    ........
    """,
]

DUST_SIZE = 16
DUST_FRAMES = 4
DUST_ALPHAS = (0, 80, 160, 240)
# The order a 4 x 4 grid of texels fills in.
BAYER = ((0, 8, 2, 10), (12, 4, 14, 6), (3, 11, 1, 9), (15, 7, 13, 5))


def drawn(art, clear):
    """Rows of RGBA texels from an ASCII drawing; clear texels hold `clear`."""
    return [
        [(clear,) * 3 + (0,) if mark == "." else (GREYS[mark],) * 3 + (255,) for mark in line]
        for line in art.split()
    ]


def dust(frame):
    """One frame of the puff: `frame` 0 is dense and small, the last is thin."""
    age = frame / (DUST_FRAMES - 1)
    radius = 7.0 + 1.6 * age
    density = 1.0 - 0.6 * age
    middle = (DUST_SIZE - 1) / 2

    def texel(x, y):
        across, down = x - middle, y - middle
        turn = math.atan2(down, across)
        # Two slow waves round the rim make it a lump and not a disc.
        rim = radius * (0.9 + 0.1 * math.sin(3 * turn + 1.7 * frame) * math.cos(2 * turn - frame))
        cover = max(0.0, 1.0 - math.hypot(across, down) / rim)
        level = min(1.0, 1.6 * cover) * density * (len(DUST_ALPHAS) - 1)
        step = int(level + (BAYER[y % 4][x % 4] + 0.5) / 16)
        # Lit from above: a shade darker below the middle.
        grey = 225 if down < 0.35 * across else 195
        return (grey,) * 3 + (DUST_ALPHAS[step],)

    return [[texel(x, y) for x in range(DUST_SIZE)] for y in range(DUST_SIZE)]


def collections():
    """Every collection: its name to its frames, as rows of RGBA texels."""
    return {
        "spark": [drawn(art, 198) for art in SPARKS],
        "dust": [dust(frame) for frame in range(DUST_FRAMES)],
        "chip": [drawn(art, 170) for art in CHIPS],
        "blood": [drawn(art, 170) for art in DROPS],
    }


def write_collections(out_dir):
    """Write every frame as `<name>/<name>_NN.png`; returns how many."""
    written = 0
    for name, frames in collections().items():
        folder = out_dir / name
        folder.mkdir(parents=True, exist_ok=True)
        for index, rows in enumerate(frames):
            (folder / f"{name}_{index:02}.png").write_bytes(png_bytes(rows))
            written += 1
    return written


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT)
    args = parser.parse_args(argv)
    print(f"wrote {write_collections(args.out)} frame(s) to {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
