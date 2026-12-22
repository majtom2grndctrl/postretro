#!/usr/bin/env python3
"""Generate the exact-value dev fixture textures for see-through surfaces.

Writes 8-bit RGBA diffuse PNGs into `content/dev/textures/test/` (or `--out`).
prl-build classes a texture by its diffuse alpha: one texel of 127 or less
makes it a cutout.

* `metal_fence_cutout`: a 16 x 16 square lattice, diffuse only. Bars are three
  texels wide on the low edges of each 8 x 8 cell (x % 8 < 3 or y % 8 < 3),
  orange (sRGB 236 112 20) at alpha 255. Holes are 5 x 5 texels at alpha 0,
  holding the bars' colour so filtering at an edge pulls in no other hue. No
  `_h`, so the bars are flat. The map that shows it is
  `content/dev/maps/see-through-fence.map`.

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

FENCE_CELL = 8
FENCE_BAR = 3
FENCE_RGB = (236, 112, 20)


def fence_rgba(x, y):
    """`metal_fence_cutout`'s texel: an opaque bar or a clear hole."""
    bar = x % FENCE_CELL < FENCE_BAR or y % FENCE_CELL < FENCE_BAR
    return FENCE_RGB + ((255,) if bar else (0,))


def fixtures():
    """Every fixture file: name to rows of RGBA texels."""
    return {
        "metal_fence_cutout.png": [
            [fence_rgba(x, y) for x in range(SIZE)] for y in range(SIZE)
        ],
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
