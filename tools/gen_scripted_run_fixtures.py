#!/usr/bin/env python3
"""Generate the content of the scripted-run capture fixtures.

Writes `content/dev/maps/scripted-run-*.map`, the models in
`content/dev/models/scripted-run/`, the textures in
`content/dev/textures/scripted-run/` and the sprites in
`content/dev/textures/scripted_run_*/`. The scripts in
`content/dev/scripts/scripted-run/` are written by hand.
`content/dev/maps/scripted-run.README.md` says what the content is for.

`scripted_run_assets.py` holds the models and textures, `scripted_run_maps.py`
and `scripted_run_slow_maps.py` the maps, and `scripted_run_brushwork.py` what
the maps are built of.

The output is committed; the tests load it and never run this script. Do not
edit the output by hand.

Usage
-----
    python3 tools/gen_scripted_run_fixtures.py
    python3 tools/gen_scripted_run_fixtures.py --out <another content root>

Needs Pillow (tools/requirements.txt). The same input gives the same maps and
models byte for byte, and the same pixels; PNG bytes can differ between zlib
builds. Its test runs with
`python3 -m unittest discover -s tools/tests -p test_gen_scripted_run_fixtures.py`.
"""

import argparse
from pathlib import Path

from scripted_run_assets import MODELS, write_model, write_textures
from scripted_run_maps import MAPS
from scripted_run_slow_maps import MAPS as SLOW_MAPS

REPO = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--out", type=Path, default=REPO / "content" / "dev", help="content root to write into")
    content = parser.parse_args().out
    write_textures(content)
    for name, model in MODELS.items():
        write_model(content, name, **model)
    for build in (*MAPS, *SLOW_MAPS):
        build().write(content)


if __name__ == "__main__":
    main()
