#!/usr/bin/env python3
"""Generate the see-through playtest map, the two measurement maps and their scenes.

Writes into `content/dev/maps/`, with capture scenes in its `test-fixtures/`:

* `see-through-playtest.map`: one walk east through eight rooms of fences,
  grates and glass. `see-through-playtest.README.md` lists the stations.
* `see-through-perf.map`: a view that eight fence layers and a glass wall each
  fill.
* `see-through-units.map`: a view of two hundred sorted units, glass faces and
  water planes mixed.
* `see-through-perf-opaque.map`, `see-through-units-opaque.map`: the same
  brushes with every fence and pane in an opaque texture.
* One `<map>.scene.json` for each of those four. A pair shares its pose.

`see-through-perf.README.md` has the measurement runs, which
`measure_see_through.py` drives. The see-through textures come from
`gen_see_through_fixtures.py`.

Positions are map units, Z up. Every brush is a box. Each room carries its own
16-unit shell, and two neighbouring shells touch with their doorways aligned,
so opaque brushes seal every map. Standard library only, no randomness: the
same bytes on every run.
"""

import argparse
import json
import sys
from pathlib import Path

DEFAULT_OUT = Path(__file__).resolve().parent.parent / "content/dev/maps"
SCENE_DIR = "test-fixtures"
UNIT_M = 0.0254

SHELL = 16
DOOR_TOP = 112
# See-through textures are 16 texels square; at 4 a bar is 12 units, a hole 20.
SEE_THROUGH_SCALE = 4

FLOOR = "DebugTextures/debug_floor_grey"
CEILING = "DebugTextures/debug_ceiling_grey"
STONE = "50-free-textures/concrete_stone_021"
METAL = "metal/metal_rough_046a"
FLUID = "DebugTextures/debug_floor_blue"

FENCE = "test/metal_fence_cutout"
DEEP_GRATE = "test/grate_deep_cutout"
GLASS = "test/glass_tank"
AMBER = "test/glass_amber"
CRACKED = "test/glass_cracked"
SHOT_GLASS = "test/glass_shots_pass"

# Opaque textures with height maps, for comparing Surface Depth levels. The name
# before the first `_` picks the material and so how far the relief is drawn:
# `concrete` reaches further than CorrugatedMetalPanel, which gets the default.
# A scale this coarse keeps the texels big enough on screen that distance, not
# their size, is what flattens them.
CHUNKY = "test/concrete_carved_gloss"
CHUNKY_SCALE = 8
FINE = "Level Eleven Games Sci-Fi Texture Pack v1/CorrugatedMetalPanel-01V_64"
FINE_SCALE = 4
# Where the far wall changes from fine to chunky: both halves show through the
# doorways.
FAR_WALL_SPLIT_Y = 272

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


def wall(color):
    return f"DebugTextures/debug_wall_{color}"


def box(name, bounds, texture, scale=1, top=None, sides=None):
    """One brush. `top` and `sides` (keyed w e s n) override faces, which then
    draw at scale 1: `scale` is for `texture` alone."""
    x0, x1, y0, y1, z0, z1 = bounds
    assert x0 < x1 and y0 < y1 and z0 < z1, (name, bounds)
    faces = [(sides or {}).get(side, texture) for side in "wesn"] + [texture, top or texture]
    return {
        "name": name,
        "bounds": bounds,
        "faces": faces,
        "scales": [scale if face == texture else 1 for face in faces],
    }


def wear(brushes, name, side, texture, scale):
    """Retexture one side (w e s n) of the brush called `name`."""
    (brush,) = [b for b in brushes if b["name"] == name]
    face = "wesn".index(side)
    brush["faces"][face] = texture
    brush["scales"][face] = scale


def split_at_y(brushes, name, y):
    """Cut the brush called `name` in two, named for their ends."""
    (index,) = [i for i, b in enumerate(brushes) if b["name"] == name]
    brush = brushes[index]
    x0, x1, y0, y1, z0, z1 = brush["bounds"]
    assert y0 < y < y1, (name, y)
    brushes[index : index + 1] = [
        dict(brush, name=f"{name}, {end} part", bounds=bounds, faces=list(brush["faces"]), scales=list(brush["scales"]))
        for end, bounds in (("south", (x0, x1, y0, y, z0, z1)), ("north", (x0, x1, y, y1, z0, z1)))
    ]


def see_through(name, bounds, texture, trim=None):
    """`trim`, an opaque texture, covers the top and the west and east ends."""
    return box(name, bounds, texture, SEE_THROUGH_SCALE, top=trim, sides=trim and {"w": trim, "e": trim})


def room(name, air, color, west=None, east=None, ends=None):
    """The shell round `air`. `west` and `east` are doorways, as (y0, y1): from
    z 0, `DOOR_TOP` high. `ends` recolours the walls keyed `s` and `n`."""
    x0, x1, y0, y1, z0, z1 = air
    ox0, ox1, oy0, oy1 = x0 - SHELL, x1 + SHELL, y0 - SHELL, y1 + SHELL
    ends = ends or {}
    brushes = [
        box(f"{name} floor", (ox0, ox1, oy0, oy1, z0 - SHELL, z0), FLOOR),
        box(f"{name} ceiling", (ox0, ox1, oy0, oy1, z1, z1 + SHELL), CEILING),
        box(f"{name} south wall", (x0, x1, oy0, y0, z0, z1), wall(ends.get("s", color))),
        box(f"{name} north wall", (x0, x1, y1, oy1, z0, z1), wall(ends.get("n", color))),
    ]
    for side, wx0, wx1, door in (("west", ox0, x0, west), ("east", x1, ox1, east)):
        if door is None:
            brushes.append(box(f"{name} {side} wall", (wx0, wx1, oy0, oy1, z0, z1), wall(color)))
            continue
        d0, d1 = door
        brushes += [
            box(f"{name} {side} wall, south of the door", (wx0, wx1, oy0, d0, z0, z1), wall(color)),
            box(f"{name} {side} wall, north of the door", (wx0, wx1, d1, oy1, z0, z1), wall(color)),
            box(f"{name} {side} wall, over the door", (wx0, wx1, d0, d1, DOOR_TOP, z1), wall(color)),
        ]
        if z0 < 0:
            brushes.append(
                box(f"{name} {side} wall, under the door", (wx0, wx1, d0, d1, z0, 0), wall(color), top=FLOOR)
            )
    return brushes


def entity(classname, brushes=(), **keys):
    return {"classname": classname, "keys": keys, "brushes": list(brushes)}


def at(point):
    return " ".join(str(value) for value in point)


def light(origin, intensity, reach, color="255 255 255"):
    return entity("light", origin=at(origin), light=intensity, _color=color, _falloff_range=reach)


def trooper(origin, yaw):
    return entity("rifle_trooper", origin=at(origin), angles=f"0 {yaw} 0", _tags="enemy rifle_trooper")


def water(name, bounds):
    return entity("fluid_volume", [box(name, bounds, FLUID)], fluid="water")


def lamp(name, bounds, travel, speed, light_class, light_drop, **light_keys):
    """A small opaque mover sliding `travel` units along +x and back, and the
    dynamic light it carries, placed `light_drop` = (dx, dy, dz) from its middle."""
    x0, x1, y0, y1, z0, z1 = bounds
    middle = ((x0 + x1) // 2, (y0 + y1) // 2, (z0 + z1) // 2)
    end = (middle[0] + travel, middle[1], middle[2])
    return [
        entity(
            "kinematic_mover",
            [box(name, bounds, METAL)],
            name=name,
            path=f"{name}_west",
            speed=speed,
            wait_ms=500,
            move_mode="ping_pong",
            start_on_spawn=1,
            block_policy="displace",
        ),
        entity("kinematic_waypoint", name=f"{name}_west", next=f"{name}_east", origin=at(middle)),
        entity("kinematic_waypoint", name=f"{name}_east", origin=at(end)),
        entity(
            light_class,
            carrier=name,
            origin=at(m + d for m, d in zip(middle, light_drop)),
            **light_keys,
        ),
    ]


def playtest():
    """(brushes, entities) of the walk, west to east."""
    lane = (192, 320)
    south_lane = (64, 192)
    brushes, entities = [], []

    # 1: a grate catwalk over a lit room, with stairs back up from below.
    brushes += room("catwalk", (0, 832, 0, 512, -224, 192), "grey", east=lane)
    brushes += [
        box("catwalk west ledge", (0, 128, 0, 512, -224, 0), STONE, top=FLOOR),
        box("catwalk east ledge", (704, 832, 0, 512, -224, 0), STONE, top=FLOOR),
        see_through("catwalk, flat half", (128, 416, 192, 320, -8, 0), FENCE),
        see_through("catwalk, height-mapped half", (416, 704, 192, 320, -8, 0), DEEP_GRATE),
        # Four units thick, a rail's top and ends show a sliver of the lattice.
        # The north rail trims them and runs on to x 716 to end on a bar. The
        # south rail does neither, to show why: its top falls on the holes.
        see_through("catwalk south rail, left untrimmed to compare", (128, 704, 192, 196, 0, 32), FENCE),
        see_through("catwalk north rail, trimmed", (128, 716, 316, 320, 0, 32), FENCE, trim=METAL),
        box("block under the flat half", (240, 304, 224, 288, -224, -160), wall("red")),
        box("block under the height-mapped half", (528, 592, 224, 288, -224, -160), wall("blue")),
    ]
    brushes += [
        box(
            f"stair {step + 1}",
            (128 + 24 * step, 152 + 24 * step, 0, 64, -224, -16 - 16 * step),
            STONE,
            top=FLOOR,
        )
        for step in range(13)
    ]
    entities += [
        entity("player_spawn", origin="64 256 24", angles="0 0 0"),
        light((416, 256, 160), 700, 700),
        light((240, 416, -72), 250, 420, "255 190 120"),
        light((592, 416, -72), 250, 420, "120 190 255"),
    ]

    # 2: a lane between two grate walls, each before a lit recess.
    brushes += room(
        "gallery", (864, 1376, 96, 416, 0, 144), "grey", west=lane, east=lane, ends={"s": "blue", "n": "green"}
    )
    brushes += [
        see_through("gallery flat grate", (864, 1376, 160, 164, 0, 144), FENCE),
        see_through("gallery height-mapped grate", (864, 1376, 348, 356, 0, 144), DEEP_GRATE),
    ]
    entities += [light((x, y, 104), 180, 400) for y in (128, 386) for x in (992, 1248)]
    entities += [light((1120, 256, 128), 120, 400)]

    # 3: cracked glass, and a light that slides along it.
    brushes += room("cracked", (1408, 1920, 0, 512, 0, 192), "grey", west=lane, east=lane, ends={"n": "purple"})
    brushes += [see_through("cracked pane", (1472, 1856, 352, 356, 0, 128), CRACKED)]
    entities += [light((1664, 96, 160), 120, 500), light((1664, 448, 160), 90, 400)]
    entities += lamp(
        "cracked_lamp",
        (1480, 1496, 304, 320, 140, 156),
        352,
        1,
        "light_dynamic",
        (0, 0, -20),
        light=500,
        _color="255 220 170",
        _falloff_range=400,
    )

    # 4: a sliding shadow light behind a fence and an opaque wall of its size.
    brushes += room("shadow", (1952, 2464, 0, 656, 0, 192), "grey", west=lane, east=lane)
    brushes += [
        see_through("shadow fence", (2016, 2176, 336, 344, 0, 112), FENCE),
        box("shadow wall", (2240, 2400, 336, 344, 0, 112), METAL),
    ]
    entities += [light((2208, 256, 176), 90, 600)]
    entities += lamp(
        "shadow_lamp",
        (2136, 2152, 612, 628, 132, 148),
        128,
        1,
        "light_dynamic_spot",
        (0, -24, 0),
        light=1200,
        _color="255 255 255",
        _falloff_range=1000,
        _cone=45,
        _cone2=55,
        angles="-12 270 0",
    )

    # 5: two tints in line along x, and a glass tank half full of water.
    brushes += room("tints", (2496, 3008, 0, 512, 0, 192), "grey", west=lane, east=lane)
    brushes += [
        see_through("teal pane", (2656, 2660, 352, 480, 0, 112), GLASS),
        see_through("amber pane", (2752, 2756, 352, 480, 0, 112), AMBER),
        see_through("tank west pane", (2688, 2692, 48, 144, 0, 80), GLASS),
        see_through("tank east pane", (2812, 2816, 48, 144, 0, 80), GLASS),
        see_through("tank south pane", (2692, 2812, 48, 52, 0, 80), GLASS),
        see_through("tank north pane", (2692, 2812, 140, 144, 0, 80), GLASS),
    ]
    entities += [
        light((2560, 256, 160), 300, 600),
        light((2944, 256, 160), 300, 600),
        water("the tank's water", (2692, 2812, 52, 140, 0, 48)),
    ]

    # 6: a glass railing across a pool. North of the bridge its foot is level
    # with the water, south of it the foot hangs clear.
    brushes += room("pool", (3040, 3936, -192, 704, -128, 224), "grey", west=lane, east=south_lane)
    # Its east wall north of the door is the furthest thing seen from the west
    # end of the walk.
    far_wall = "pool east wall, north of the door"
    split_at_y(brushes, far_wall, FAR_WALL_SPLIT_Y)
    wear(brushes, f"{far_wall}, south part", "w", FINE, FINE_SCALE)
    wear(brushes, f"{far_wall}, north part", "w", CHUNKY, CHUNKY_SCALE)
    brushes += [
        box("pool near bank", (3040, 3168, -192, 704, -128, 0), STONE, top=FLOOR),
        box("pool far bank", (3776, 3936, -192, 704, -128, 0), STONE, top=FLOOR),
        box("pool bridge", (3168, 3776, 192, 320, -12, 0), STONE, top=FLOOR),
        box("pool north balcony", (3168, 3312, 320, 448, -12, 0), STONE, top=FLOOR),
        box("pool south balcony", (3168, 3312, 64, 192, -12, 0), STONE, top=FLOOR),
        see_through("pool north railing", (3440, 3444, 320, 704, -16, 48), GLASS),
        see_through("pool south railing", (3440, 3444, -192, 192, -4, 48), GLASS),
    ]
    entities += [light((x, y, 192), 450, 800) for y in (0, 512) for x in (3264, 3680)]
    entities += [water("the pool", (3168, 3776, -192, 704, -128, -16))]

    # 7: two shut booths, a trooper in each: one behind glass that stops shots,
    # one behind glass that passes them. The wing hides the second trooper from
    # anyone standing at the first pane.
    brushes += room("booths", (3968, 4576, 0, 640, 0, 192), "grey", west=south_lane, east=south_lane)
    brushes += [
        see_through("booth glass, stops shots", (3968, 4256, 448, 452, 0, 192), GLASS),
        box("booth wing", (4256, 4288, 256, 640, 0, 192), STONE),
        see_through("booth glass, passes shots", (4288, 4576, 448, 452, 0, 192), SHOT_GLASS),
    ]
    entities += [
        light((4112, 160, 168), 300, 600),
        light((4432, 160, 168), 300, 600),
        light((4112, 600, 168), 200, 400),
        light((4432, 600, 168), 200, 400),
        trooper((4112, 560, 4), 270),
        trooper((4432, 560, 4), 270),
    ]

    # 8: the arena. A baffle hides the fight until the player steps out; the
    # divider is part fence, part glass, with a way round its north end.
    brushes += room("arena", (4608, 5888, 0, 896, 0, 256), "grey", west=south_lane, ends={"n": "red"})
    # The longest wall of the walk that can be seen along its own length.
    wear(brushes, "arena north wall", "s", FINE, FINE_SCALE)
    brushes += [
        box("arena baffle", (4736, 4752, 0, 288, 0, 256), STONE),
        see_through("arena fence", (5248, 5252, 0, 440, 0, 128), FENCE),
        box("arena middle post", (5240, 5260, 440, 456, 0, 136), METAL),
        see_through("arena glass", (5248, 5252, 456, 736, 0, 128), GLASS),
        box("arena end post", (5240, 5260, 736, 752, 0, 136), METAL),
        box("arena west cover, south", (4928, 4992, 192, 256, 0, 40), STONE),
        box("arena west cover, north", (4992, 5056, 576, 640, 0, 40), STONE),
        box("arena east cover, south", (5568, 5632, 192, 256, 0, 40), STONE),
        box("arena east cover, north", (5504, 5568, 576, 640, 0, 40), STONE),
    ]
    entities += [light((x, y, 224), 600, 900) for y in (224, 672) for x in (4928, 5568)]
    entities += [trooper((5696, 160, 4), 180), trooper((5728, 448, 4), 180), trooper((5696, 736, 4), 180)]
    return brushes, entities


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


def map_text(summary, scene, swap=None):
    """A Standard-format `.map`: `summary` lines, then worldspawn and the rest."""
    brushes, entities = scene
    lines = ["// Game: Generic", "// Format: Standard"]
    lines += [f"// {line}" for line in summary]
    lines += ["// Written by tools/gen_see_through_maps.py; edit that, not this."]
    world = entity("worldspawn", brushes, wad="", _lightmap_density="0.05")
    for index, item in enumerate([world] + entities):
        lines += [f"// entity {index}", "{", f'"classname" "{item["classname"]}"']
        lines += [f'"{key}" "{value}"' for key, value in item["keys"].items()]
        for brush in item["brushes"]:
            lines += brush_text(brush, swap or {})
        lines += ["}"]
    return "\n".join(lines) + "\n"


def scene_text(name, eye, warmup=120, samples=960):
    """The capture scene of `<name>.prl`, looking along +x from `eye`."""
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
    twin_note = ["The opaque twin: every fence and pane wears an opaque texture."]
    files = {
        "see-through-playtest.map": map_text(
            [
                "see-through-playtest: one walk east through eight rooms of fences, grates",
                "and glass. see-through-playtest.README.md lists the stations.",
            ],
            playtest(),
        )
    }
    for name, summary, scene, eye in (
        ("see-through-perf", perf_summary, perf(), PERF_EYE),
        ("see-through-units", units_summary, units(), UNITS_EYE),
    ):
        twin = f"{name}-opaque"
        files[f"{name}.map"] = map_text([f"{name}: {summary[0]}"] + summary[1:], scene)
        files[f"{twin}.map"] = map_text([f"{twin}: {summary[0]}"] + summary[1:] + twin_note, scene, OPAQUE_TWIN)
        for level in (name, twin):
            files[f"{SCENE_DIR}/{level}.scene.json"] = scene_text(level, eye)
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
