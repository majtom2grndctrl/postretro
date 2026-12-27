#!/usr/bin/env python3
"""Generate the dev mod's cyberpunk level surface textures.

Writes each surface of the `cyberpunk_textures` package beside this script, with
its sibling maps, into `content/dev/textures/cyberpunk/` (or `--out`):
`<name>.png`, `_n` (normal, from the drawn height), `_s` (specular), `_p`
(smoothness), `_t` (highlight tint: bare metal only), `_h` (height) where the
piece has relief and `_e` (glow) on the lit pieces. Only the surfaces drawn with
`reflects` are smooth enough to reflect their room. Level surfaces only: no sky
image, no order map, and no building facade with lit or unlit windows.

Standard library only. The same bytes on every run and every machine.

    python3 tools/gen_cyberpunk_textures.py
"""

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import cyberpunk_textures  # noqa: E402
from cyberpunk_textures.png import png_bytes  # noqa: E402

DEFAULT_OUT = Path(__file__).resolve().parent.parent / "content/dev/textures/cyberpunk"


def files():
    """Every file the generator writes: name to PNG bytes."""
    out = {}
    for surface in cyberpunk_textures.surfaces():
        for name, (rows, colour_type) in surface.maps().items():
            out[name] = png_bytes(rows, colour_type)
    return out


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT)
    args = parser.parse_args(argv)
    args.out.mkdir(parents=True, exist_ok=True)
    written = files()
    for name, data in written.items():
        (args.out / name).write_bytes(data)
    print(f"wrote {len(written)} PNG(s) to {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
