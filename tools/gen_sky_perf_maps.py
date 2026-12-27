#!/usr/bin/env python3
"""Generate the sky measurement map, its brick twin, their scenes and textures.

Writes into `content/dev/`:

* `maps/sky-perf.map`: one sealed room whose east wall wears the example sky.
  The view of its scene is that wall alone, edge to edge.
* `maps/sky-perf-brick.map`: the same brushes with that face in brick, the lit
  wall a sky's cost is held against.
* `maps/sky-water.map`: a wider room, still water from the shore to a wall in the
  example sky, for looking at the mirrored sky.
* `maps/test-fixtures/<map>.scene.json`: one scene a map. The measured two share
  their pose.
* `textures/sky/rooftop.png`: the texture whose faces wear the example sky. The
  engine never shows it there; an editor does.
* `textures/test/concrete_brick_flat.png`, `_n`, `_s`: brick with normals and
  specular, and no height, glow or gloss, so its cost is a plain lit wall's.

`sky-perf.README.md` has the measurement and the stills, which `measure_sky.py` runs. Standard
library only, no randomness: the same bytes on every run.
"""

import argparse
import json
import sys
from pathlib import Path

from gen_see_through_fixtures import png_bytes
from gen_see_through_maps import UNIT_M, map_text
from see_through_brushes import FLOOR, box, entity, light, room, water, wear

DEFAULT_OUT = Path(__file__).resolve().parent.parent / "content/dev"

SKY = "sky/rooftop"
BRICK = "test/concrete_brick_flat"
SKY_MAP = "sky-perf"
BRICK_MAP = "sky-perf-brick"
WATER_MAP = "sky-water"

ROOM = (0, 1024, 0, 1536, 0, 768)
# Close under a wall far taller and wider than the frame, looking up at it.
EYE = (896, 768, 200)
# Up far enough that both decks and both skylines share most of the frame.
PITCH_DEG = 25.0
FOV_DEG = 100.0

# The water's surface is at 0. The eye stands on the shore and looks level, so the
# sky's mirror image fills the frame below the wall's foot.
WATER_ROOM = (0, 1024, 0, 2560, -64, 768)
SHORE = 128
WATER_EYE = (64, 1280, 64)

BRICK_TEXELS = 64
BRICK_LONG = 16
BRICK_TALL = 8


def scene():
    """(brushes, entities) of the room."""
    brushes = room("sky", ROOM, "grey")
    wear(brushes, "sky east wall", "w", SKY, 1)
    entities = [
        entity("player_spawn", origin="512 768 24", angles="0 0 0"),
        light((512, 768, 600), 900, 2000),
    ]
    return brushes, entities


def water_scene():
    """(brushes, entities) of the wider room, flooded from the shore to the sky."""
    x0, x1, y0, y1, z0, _ = WATER_ROOM
    brushes = room("water", WATER_ROOM, "grey")
    wear(brushes, "water east wall", "w", SKY, 1)
    brushes.append(box("shore", (x0, SHORE, y0, y1, z0, 0), FLOOR))
    entities = [
        entity("player_spawn", origin=f"64 {WATER_EYE[1]} 24", angles="0 0 0"),
        light((512, WATER_EYE[1], 600), 900, 2000),
        water("still water", (SHORE, x1, y0, y1, z0, 0)),
    ]
    return brushes, entities


def brick_place(x, y):
    """(course, which brick of it, texels in from its left, down from its top)."""
    course = y // BRICK_TALL
    along = (x + course % 2 * BRICK_LONG // 2) % BRICK_TEXELS
    return course, along // BRICK_LONG, along % BRICK_LONG, y % BRICK_TALL


def brick(texel):
    """Rows of `texel(shade, left, top)`: `shade` 0 to 6 differs brick to brick."""

    def at(x, y):
        course, which, left, top = brick_place(x, y)
        return texel((course * 5 + which * 3) % 7, left, top) + (255,)

    return [[at(x, y) for x in range(BRICK_TEXELS)] for y in range(BRICK_TEXELS)]


def in_mortar(left, top):
    return left == 0 or top == 0


def brick_colour(shade, left, top):
    if in_mortar(left, top):
        return (92, 88, 84)
    return (112 + shade * 6, 60 + shade * 4, 48 + shade * 3)


def brick_normal(_shade, left, top):
    """Bevelled one texel in from the mortar, flat elsewhere."""
    if in_mortar(left, top):
        return (128, 128, 255)
    across = {1: 84, BRICK_LONG - 1: 172}.get(left, 128)
    down = {1: 172, BRICK_TALL - 1: 84}.get(top, 128)
    return (across, down, 240 if (across, down) != (128, 128) else 255)


def brick_shine(shade, left, top):
    return (20,) * 3 if in_mortar(left, top) else (60 + shade * 8,) * 3


def placeholder():
    """What an editor shows on a sky face: dusk over a dark skyline."""
    roofs = (11, 11, 9, 9, 9, 12, 12, 7, 7, 7, 10, 10, 12, 8, 8, 11)
    dusk = [(10 + y * 5, 18 + y * 3, 34 + y * 2, 255) for y in range(16)]
    return [[(8, 10, 14, 255) if y >= roof else dusk[y] for roof in roofs] for y in range(16)]


def scene_text(name, eye=EYE, pitch=PITCH_DEG, warmup=120, samples=1200, **keys):
    """The capture scene of `<name>.prl`, looking along +x from `eye`: every sky
    control at its start. `keys` are the scene's other fields."""
    x, y, z = eye
    return (
        json.dumps(
            {
                "map": f"content/dev/maps/{name}.prl",
                "camera": {
                    "position": [round(value * UNIT_M, 4) for value in (-y, z, -x)],
                    "yaw_deg": 0.0,
                    "pitch_deg": pitch,
                    "fov_deg": FOV_DEG,
                },
                "resolution": [1920, 1080],
                **keys,
                "output": f"target/captures/{name}.png",
                "measurement": {
                    "report": f"target/captures/{name}.measure.json",
                    "warmup_frames": warmup,
                    "sample_frames": samples,
                },
            },
            indent=2,
        )
        + "\n"
    )


def outputs():
    """Every file: path under the content folder to bytes."""
    view = "one wall of a sealed room fills the scene's view, in "
    note = "sky-perf.README.md has the measurement."
    tool = Path(__file__).name
    files = {
        f"maps/{SKY_MAP}.map": map_text([f"{SKY_MAP}: {view}the example sky.", note], scene(), tool=tool),
        f"maps/{BRICK_MAP}.map": map_text(
            [f"{BRICK_MAP}: {view}lit brick.", note], scene(), {SKY: BRICK}, tool=tool
        ),
        f"maps/{WATER_MAP}.map": map_text(
            [f"{WATER_MAP}: still water before a wall in the example sky.", note], water_scene(), tool=tool
        ),
    }
    for name in (SKY_MAP, BRICK_MAP):
        files[f"maps/test-fixtures/{name}.scene.json"] = scene_text(name)
    # The planar mirror runs from this tier up.
    files[f"maps/test-fixtures/{WATER_MAP}.scene.json"] = scene_text(
        WATER_MAP, WATER_EYE, 0.0, reflection_quality="very_high"
    )
    files = {name: text.encode("utf-8") for name, text in files.items()}
    files[f"textures/{SKY}.png"] = png_bytes(placeholder())
    for suffix, texel in (("", brick_colour), ("_n", brick_normal), ("_s", brick_shine)):
        files[f"textures/{BRICK}{suffix}.png"] = png_bytes(brick(texel))
    return files


def write(out_dir):
    for name, data in outputs().items():
        path = out_dir / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT)
    args = parser.parse_args(argv)
    write(args.out)
    print(f"wrote {len(outputs())} file(s) under {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
