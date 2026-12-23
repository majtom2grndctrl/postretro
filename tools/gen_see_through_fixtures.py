#!/usr/bin/env python3
"""Generate the exact-value dev fixture textures for see-through surfaces.

Writes 8-bit RGBA PNGs, each 16 x 16, into `content/dev/textures/test/` (or `--out`).
prl-build classes a texture by its diffuse alpha: one texel of 127 or less
makes it a cutout, unless `materials.toml` names it translucent. Every cutout
is one 16 x 16 square lattice: bars three
texels wide on the low edges of each 8 x 8 cell (x % 8 < 3 or y % 8 < 3) at
alpha 255, holes of 5 x 5 texels at alpha 0. A hole holds its bars' colour, so
filtering at an edge pulls in no other hue.

* `metal_fence_cutout`: orange bars (sRGB 236 112 20). No `_h`, so they are
  flat. Worn in `content/dev/maps/see-through-fence.map` and
  `see-through-cutouts.map`.
* `grate_deep_cutout`: the same bars in relief. `_h` puts them a quarter up
  (160) and the holes at mid-gray (128): the build sinks a hole's texels to full
  depth whatever `_h` says. Worn in `see-through-cutouts.map`.
* `light_lattice_cutout`: grey bars (90 90 90) that glow green (`_e` 40 255 90)
  around dark holes, for a `light_area` panel. Worn in
  `see-through-cutouts.map`.
* `glass_tank`: one tint (60 200 190) at alpha 96, translucent by its
  `materials.toml` entry, as is all glass here. Worn in
  `see-through-cutouts.map` and the maps `gen_see_through_maps.py` writes.
* `glass_amber`: a second tint (230 140 40) at alpha 96.
* `glass_shots_pass`: a third (150 235 110) at alpha 80. Its entry lets shots
  through.
* `glass_cracked`: a pale tint (190 215 230) at alpha 64 under frosted cracks
  (235 245 250) at alpha 200. `_h` puts the pane at mid-gray (128) and the
  cracks at full depth (0).

The last three are worn in `see-through-playtest.map`.

Rows run top to bottom and columns left to right, as PNG stores them. Standard
library only, no randomness: the same bytes on every run.
"""

import argparse
import struct
import sys
import zlib
from pathlib import Path

SIZE = 16
DEFAULT_OUT = Path(__file__).resolve().parent.parent / "content/dev/textures/test"

CELL = 8
BAR = 3
FENCE_RGB = (236, 112, 20)
LIGHT_RGB = (90, 90, 90)
GLOW_RGB = (40, 255, 90)
BAR_HEIGHT = 160
HOLE_HEIGHT = 128
GLASS_RGBA = (60, 200, 190, 96)
AMBER_RGBA = (230, 140, 40, 96)
SHOTS_PASS_RGBA = (150, 235, 110, 80)
PANE_RGBA = (190, 215, 230, 64)
CRACK_RGBA = (235, 245, 250, 200)
PANE_HEIGHT = 128
CRACK_HEIGHT = 0
# Where the pane is cracked. The lines meet across the tile's edges.
CRACKS = [
    "#...........#...",
    "##.........##...",
    ".##.......##....",
    "..##.....##.....",
    "...##...##......",
    "....##.##.......",
    ".....###........",
    ".....###........",
    "....##.##.......",
    "...##...###.....",
    "..##......##....",
    ".##........##...",
    "##..........##..",
    "#............##.",
    "..............##",
    "...............#",
]


def lattice(bar, hole):
    """Rows of the lattice: `bar` on its bars, `hole` in its holes."""
    return [
        [bar if x % CELL < BAR or y % CELL < BAR else hole for x in range(SIZE)]
        for y in range(SIZE)
    ]


def cracks(pane, crack):
    """Rows of the cracked pane: `crack` on its cracks, `pane` elsewhere."""
    return [[crack if mark == "#" else pane for mark in row] for row in CRACKS]


def cutout(rgb):
    """The lattice in `rgb`, clear in its holes."""
    return lattice(rgb + (255,), rgb + (0,))


def fixtures():
    """Every fixture file: name to rows of RGBA texels."""
    return {
        "metal_fence_cutout.png": cutout(FENCE_RGB),
        "grate_deep_cutout.png": cutout(FENCE_RGB),
        "grate_deep_cutout_h.png": lattice(
            (BAR_HEIGHT,) * 3 + (255,), (HOLE_HEIGHT,) * 3 + (255,)
        ),
        "light_lattice_cutout.png": cutout(LIGHT_RGB),
        "light_lattice_cutout_e.png": lattice(GLOW_RGB + (255,), (0, 0, 0, 255)),
        "glass_tank.png": lattice(GLASS_RGBA, GLASS_RGBA),
        "glass_amber.png": lattice(AMBER_RGBA, AMBER_RGBA),
        "glass_shots_pass.png": lattice(SHOTS_PASS_RGBA, SHOTS_PASS_RGBA),
        "glass_cracked.png": cracks(PANE_RGBA, CRACK_RGBA),
        "glass_cracked_h.png": cracks((PANE_HEIGHT,) * 3 + (255,), (CRACK_HEIGHT,) * 3 + (255,)),
    }


def png_bytes(rows):
    """`rows` of 8-bit RGBA texels as a PNG with no colour-space chunk."""

    def chunk(tag, data):
        body = tag + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    raw = b"".join(b"\x00" + bytes(value for texel in row for value in texel) for row in rows)
    header = struct.pack(">IIBBBBB", len(rows[0]), len(rows), 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def write_fixtures(out_dir):
    out_dir.mkdir(parents=True, exist_ok=True)
    for name, rows in fixtures().items():
        (out_dir / name).write_bytes(png_bytes(rows))


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT)
    args = parser.parse_args(argv)
    write_fixtures(args.out)
    print(f"wrote {len(fixtures())} fixture(s) to {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
