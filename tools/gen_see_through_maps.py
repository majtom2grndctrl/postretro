#!/usr/bin/env python3
"""Generate the see-through maps to walk, the measurement maps and their scenes.

Writes into `content/dev/maps/`, with capture scenes in its `test-fixtures/`:

* `see-through-playtest.map`: one walk east through eight rooms of fences,
  grates and glass. `see-through-playtest.README.md` lists the stations.
* `see-through-floors.map`: the features of both walks one to a floor, with
  plain rooms to compare them against. `see-through-floors.README.md` lists the
  floors.
* `see-through-movers.map`: one walk through seven rooms of gates, grate lifts
  and glass doors that move. `see-through-movers.README.md` lists the stations.
* `see-through-perf.map`: a view that eight fence layers and a glass wall each
  fill.
* `see-through-units.map`: a view of two hundred sorted units, glass faces and
  water planes mixed.
* `see-through-movers-perf.map`: a view of four gates and two glass doors, each
  overlapping the next.
* `see-through-perf-opaque.map`, `see-through-units-opaque.map`,
  `see-through-movers-perf-opaque.map`: the same brushes with every fence and
  pane in an opaque texture.
* One `<map>.scene.json` for each of those six. A pair shares its pose.

`see-through-perf.README.md` has the measurement runs, which
`measure_see_through.py` drives. The see-through textures come from
`gen_see_through_fixtures.py`.

Positions are map units, Z up. Every brush is a box. Each room carries its own
16-unit shell, and two neighbouring shells touch with their doorways aligned,
so opaque brushes seal every map. Standard library only, no randomness: the
same bytes on every run.

`see_through_brushes.py` has the brush and entity helpers. Each map to walk has
its own module: `see_through_playtest.py`, `see_through_floors.py` and
`see_through_movers.py`.
"""

import argparse
import json
import os
import sys
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from see_through_brushes import (  # noqa: E402
    CYCLE,
    FENCE,
    GLASS,
    QUICK_BAKE,
    at,
    box,
    entity,
    light,
    mover,
    room,
    see_through,
    wall,
    water,
)
from see_through_floors import floors  # noqa: E402
from see_through_movers import movers  # noqa: E402
from see_through_playtest import playtest  # noqa: E402

DEFAULT_OUT = Path(__file__).resolve().parent.parent / "content/dev/maps"
SCENE_DIR = "test-fixtures"
UNIT_M = 0.0254

# What the measurement maps' opaque twins wear.
OPAQUE_TWIN = {
    FENCE: "DebugTextures/debug_wall_yellow",
    GLASS: "DebugTextures/debug_wall_blue",
}

# The perf view: every layer fills the frame from here.
PERF_ROOM = (0, 1024, 0, 512, 0, 256)
PERF_EYE = (48, 256, 128)
PERF_FENCE_X = [192 + 64 * layer for layer in range(8)]
PERF_GLASS_X = 736

# The units view: five layers of four columns and three rows, hung clear of the
# room and of each other. The eye is level with the middle row and between the
# middle columns, so a pane shows three faces, or two in the middle row. Each
# water block is one volume and shows six planes.
UNITS_ROOM = (0, 768, 0, 512, 0, 256)
UNITS_EYE = (64, 256, 128)
UNITS_LAYER_X = [256, 336, 416, 496, 576]
UNITS_COLUMN_Y = [112, 208, 304, 400]
UNITS_ROW_Z = [64, 128, 192]
# (layer, column, row) of each water block; the other places hold panes.
UNITS_WATER = {
    (0, 0, 0), (0, 1, 1), (0, 2, 2),
    (1, 1, 0), (1, 2, 1), (1, 3, 2),
    (3, 2, 0), (3, 3, 1), (3, 0, 2),
    (4, 3, 0), (4, 0, 1), (4, 1, 2),
}  # fmt: skip

# The movers view: (name, texture, x, y0, y1, z0, z1), nearest first. Each hangs
# in its own plane clear of the room and of the rest, covers about a third of
# the frame's width, and stands half behind the one before it on screen. So
# every one shows some of itself even when all six are opaque.
MOVERS_ROOM = (0, 640, 0, 1152, 0, 512)
MOVERS_EYE = (48, 576, 256)
MOVERS_IN_VIEW = [
    ("gate_1", FENCE, 176, 624, 712, 192, 320),
    ("gate_2", FENCE, 240, 592, 728, 160, 352),
    ("door_1", GLASS, 304, 520, 704, 128, 384),
    ("gate_3", FENCE, 368, 416, 648, 112, 400),
    ("gate_4", FENCE, 432, 272, 552, 80, 432),
    ("door_2", GLASS, 496, 96, 416, 48, 464),
]


def perf():
    """(brushes, entities) of the eight-fence view."""
    x0, x1, y0, y1, z0, z1 = PERF_ROOM
    brushes = room("perf", PERF_ROOM, "grey")
    brushes += [
        see_through(f"fence layer {i + 1}", (x, x + 4, y0, y1, z0, z1), FENCE)
        for i, x in enumerate(PERF_FENCE_X)
    ]
    brushes += [
        see_through("glass wall", (PERF_GLASS_X, PERF_GLASS_X + 4, y0, y1, z0, z1), GLASS),
        box("red block", (848, 912, 128, 192, 0, 160), wall("red")),
        box("green block", (912, 976, 288, 352, 0, 224), wall("green")),
    ]
    entities = [
        entity("player_spawn", origin="48 256 24", angles="0 0 0"),
        light((96, 256, 224), 400, 900),
        light((416, 256, 224), 400, 900),
        light((880, 256, 224), 400, 900),
    ]
    return brushes, entities


def movers_perf():
    """(brushes, entities) of the view of four gates and two glass doors. A
    plain wall is all that stands behind them."""
    entities = [
        entity("player_spawn", origin="48 576 24", angles="0 0 0"),
        light((96, 576, 480), 400, 1200),
        light((336, 576, 480), 400, 1200),
        light((592, 576, 480), 400, 1200),
    ]
    for name, texture, x, *across in MOVERS_IN_VIEW:
        travel = (0, 0, 32) if texture == FENCE else (0, 32, 0)
        panel = see_through(name, (x, x + 4, *across), texture)
        entities += mover(name, [panel], travel, speed=0.5, wait_ms=1000, **QUICK_BAKE, **CYCLE)
    return room("movers", MOVERS_ROOM, "grey"), entities


def units():
    """(brushes, entities) of the two-hundred-unit view."""
    brushes = room("units", UNITS_ROOM, "grey")
    entities = [
        entity("player_spawn", origin="64 256 24", angles="0 0 0"),
        light((128, 256, 232), 400, 900),
        light((640, 256, 232), 400, 900),
    ]
    for layer, x in enumerate(UNITS_LAYER_X):
        for column, y in enumerate(UNITS_COLUMN_Y):
            for row, z in enumerate(UNITS_ROW_Z):
                name = f"layer {layer + 1} column {column + 1} row {row + 1}"
                across = (y - 40, y + 40, z - 24, z + 24)
                if (layer, column, row) in UNITS_WATER:
                    entities.append(water(f"water, {name}", (x, x + 24) + across))
                else:
                    brushes.append(see_through(f"pane, {name}", (x, x + 4) + across, GLASS))
    return brushes, entities


def brush_text(brush, swap):
    x0, x1, y0, y1, z0, z1 = brush["bounds"]
    planes = [
        f"( {x0} 0 0 ) ( {x0} 1 0 ) ( {x0} 0 1 )",
        f"( {x1} 0 0 ) ( {x1} 0 1 ) ( {x1} 1 0 )",
        f"( 0 {y0} 0 ) ( 0 {y0} 1 ) ( 1 {y0} 0 )",
        f"( 0 {y1} 0 ) ( 1 {y1} 0 ) ( 0 {y1} 1 )",
        f"( 0 0 {z0} ) ( 1 0 {z0} ) ( 0 1 {z0} )",
        f"( 0 0 {z1} ) ( 0 1 {z1} ) ( 1 0 {z1} )",
    ]
    lines = [f"// {brush['name']}", "{"]
    for plane, texture, scale in zip(planes, brush["faces"], brush["scales"]):
        texture = swap.get(texture, texture)
        # A name with spaces is quoted, as TrenchBroom writes it.
        name = f'"{texture}"' if " " in texture else texture
        lines.append(f"{plane} {name} 0 0 0 {scale} {scale}")
    return lines + ["}"]


def map_text(summary, scene, swap=None, tool="gen_see_through_maps.py"):
    """A Standard-format `.map`: `summary` lines, then worldspawn and the rest.
    `tool` is the script that writes it."""
    brushes, entities = scene
    lines = ["// Game: Generic", "// Format: Standard"]
    lines += [f"// {line}" for line in summary]
    lines += [f"// Written by tools/{tool}; edit that, not this."]
    world = entity("worldspawn", brushes, wad="", _lightmap_density="0.05")
    for index, item in enumerate([world] + entities):
        lines += [f"// entity {index}", "{", f'"classname" "{item["classname"]}"']
        lines += [f'"{key}" "{value}"' for key, value in item["keys"].items()]
        for brush in item["brushes"]:
            lines += brush_text(brush, swap or {})
        lines += ["}"]
    return "\n".join(lines) + "\n"


def scene_text(name, eye, warmup=120, samples=960, movers=()):
    """The capture scene of `<name>.prl`, looking along +x from `eye`. `movers`
    names those held at rest, at the first end of their travel."""
    x, y, z = eye
    scene = {
        "map": f"content/dev/maps/{name}.prl",
        "camera": {
            "position": [round(value * UNIT_M, 4) for value in (-y, z, -x)],
            "yaw_deg": 0.0,
            "pitch_deg": 0.0,
            "fov_deg": 100.0,
        },
        "resolution": [1920, 1080],
        "reflection_quality": "high",
        "output": f"target/captures/{name}.png",
        "measurement": {
            "report": f"target/captures/{name}.measure.json",
            "warmup_frames": warmup,
            "sample_frames": samples,
        },
    }
    if movers:
        scene["force_movers"] = [{"name": mover_name, "t": 0.0} for mover_name in movers]
    return json.dumps(scene, indent=2) + "\n"


def outputs():
    """Every file: path under the maps folder to text."""
    perf_summary = [
        "eight fence layers and a glass wall, each filling the view from",
        f"{at(PERF_EYE)} along +x, in one sealed room.",
    ]
    units_summary = [
        "two hundred sorted units in view from",
        f"{at(UNITS_EYE)} along +x: 128 pane faces and the 72 planes of twelve",
        "water blocks, hung in one sealed room.",
    ]
    movers_summary = [
        "four gates and two glass doors in view from",
        f"{at(MOVERS_EYE)} along +x, each half behind the one before it, in one",
        "sealed room.",
    ]
    twin_note = ["The opaque twin: every fence and pane wears an opaque texture."]
    files = {
        "see-through-playtest.map": map_text(
            [
                "see-through-playtest: one walk east through eight rooms of fences, grates",
                "and glass. see-through-playtest.README.md lists the stations.",
            ],
            playtest(),
        ),
        "see-through-floors.map": map_text(
            [
                "see-through-floors: one feature a floor, joined by lifts, for finding what a",
                "frame's time goes on. see-through-floors.README.md lists the floors.",
            ],
            floors(),
        ),
        "see-through-movers.map": map_text(
            [
                "see-through-movers: one walk east through seven rooms of gates, grate lifts",
                "and glass doors that move. see-through-movers.README.md lists the stations.",
            ],
            movers(),
        ),
    }
    in_view = [name for name, *_ in MOVERS_IN_VIEW]
    for name, summary, scene, eye, held in (
        ("see-through-perf", perf_summary, perf(), PERF_EYE, ()),
        ("see-through-units", units_summary, units(), UNITS_EYE, ()),
        ("see-through-movers-perf", movers_summary, movers_perf(), MOVERS_EYE, in_view),
    ):
        twin = f"{name}-opaque"
        files[f"{name}.map"] = map_text([f"{name}: {summary[0]}"] + summary[1:], scene)
        files[f"{twin}.map"] = map_text([f"{twin}: {summary[0]}"] + summary[1:] + twin_note, scene, OPAQUE_TWIN)
        for level in (name, twin):
            files[f"{SCENE_DIR}/{level}.scene.json"] = scene_text(level, eye, movers=held)
    return files


def write_maps(out_dir):
    for name, text in outputs().items():
        path = out_dir / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(text.encode("utf-8"))


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT)
    args = parser.parse_args(argv)
    write_maps(args.out)
    print(f"wrote {len(outputs())} file(s) under {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
