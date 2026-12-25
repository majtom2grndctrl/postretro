#!/usr/bin/env python3
"""Generate the see-through maps to walk, the measurement maps and their scenes.

Writes into `content/dev/maps/`, with capture scenes in its `test-fixtures/`:

* `see-through-playtest.map`: one walk east through eight rooms of fences,
  grates and glass. `see-through-playtest.README.md` lists the stations.
* `see-through-floors.map`: the same features one to a floor, with plain rooms
  to compare them against. `see-through-floors.README.md` lists the floors.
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
# The two places a doorway stands, as (y0, y1).
LANE = (192, 320)
SOUTH_LANE = (64, 192)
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

# Opaque textures with height maps, for comparing Surface Depth Off and On. The
# name before the first `_` picks the material and so how far the relief is drawn:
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

# The stacked floors. Four rooms share one shape so that they can be compared.
PLAIN_ROOM = (0, 1024, 0, 512, 0, 192)
LONG_ROOM = (0, 5888, 0, 512, 0, 192)
# Between one floor's ceiling and the next one's floor: past the furthest light
# (900) and past how far ahead of the camera baked light loads (32 m, 1260).
FLOOR_GAP = 1312
LIFT_DEPTH = 128
# The compiler gives live shadows only to static lights at least half as bright
# as the map's brightest, which is the static floor's.
STATIC_INTENSITY = 700
BAKED_INTENSITY = 300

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

# A mover that runs from the start and turns back at each end, and one that waits
# at rest for a switch or a trigger.
CYCLE = dict(move_mode="ping_pong", start_on_spawn=1, block_policy="displace")
ON_CALL = dict(move_mode="once", start_on_spawn=0, block_policy="displace")
# An opaque mover changes the baked light round it. Its two ends and no bounce
# are enough here, and keep the bake short.
QUICK_BAKE = dict(light_poses=2, light_bounces=0)

# A wall that a gate or a door slides into: two leaves with a slot between.
SLOT_WALL = 32
LEAF = 10
POCKET = 136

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


def mover(name, brushes, travel, ends=("shut", "open"), **keys):
    """A mover and its two waypoints. It rests as drawn, at `<name>_<ends[0]>`,
    and goes `travel` = (dx, dy, dz) to the other end. The first waypoint is the
    middle of all its brushes."""
    spans = list(zip(*(b["bounds"] for b in brushes)))
    middle = tuple((min(spans[axis]) + max(spans[axis + 1])) // 2 for axis in (0, 2, 4))
    start, stop = (f"{name}_{end}" for end in ends)
    return [
        entity("kinematic_mover", brushes, name=name, path=start, **keys),
        entity("kinematic_waypoint", name=start, next=stop, origin=at(middle)),
        entity("kinematic_waypoint", name=stop, origin=at(m + d for m, d in zip(middle, travel))),
    ]


def slider(name, bounds, travel, **mover_keys):
    """A small opaque mover going `travel` = (dx, dy, dz) and back."""
    keys = mover_keys | CYCLE
    return mover(name, [box(name, bounds, METAL)], travel, ends=("west", "east"), **keys)


def lamp(name, bounds, travel, speed, light_class, light_drop, **light_keys):
    """A `slider` going `travel` units along +x, and the dynamic light it
    carries, placed `light_drop` = (dx, dy, dz) from its middle."""
    x0, x1, y0, y1, z0, z1 = bounds
    middle = ((x0 + x1) // 2, (y0 + y1) // 2, (z0 + z1) // 2)
    return slider(name, bounds, (travel, 0, 0), speed=speed, wait_ms=500) + [
        entity(
            light_class,
            carrier=name,
            origin=at(m + d for m, d in zip(middle, light_drop)),
            **light_keys,
        ),
    ]


def grate_lane():
    """(brushes, entities) of room 2 of the walk."""
    # A lane between two grate walls, each before a lit recess.
    brushes = room(
        "gallery", (864, 1376, 96, 416, 0, 144), "grey", west=LANE, east=LANE, ends={"s": "blue", "n": "green"}
    )
    brushes += [
        see_through("gallery flat grate", (864, 1376, 160, 164, 0, 144), FENCE),
        see_through("gallery height-mapped grate", (864, 1376, 348, 356, 0, 144), DEEP_GRATE),
    ]
    entities = [light((x, y, 104), 180, 400) for y in (128, 386) for x in (992, 1248)]
    entities += [light((1120, 256, 128), 120, 400)]
    return brushes, entities


def cracked_room(with_lamp=True):
    """(brushes, entities) of room 3. The lamp is its one dynamic light."""
    # Cracked glass, and a light that slides along it.
    brushes = room("cracked", (1408, 1920, 0, 512, 0, 192), "grey", west=LANE, east=LANE, ends={"n": "purple"})
    brushes += [see_through("cracked pane", (1472, 1856, 352, 356, 0, 128), CRACKED)]
    entities = [light((1664, 96, 160), 120, 500), light((1664, 448, 160), 90, 400)]
    if with_lamp:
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
    return brushes, entities


def tinted_room():
    """(brushes, entities) of room 5."""
    # Two tints in line along x, and a glass tank half full of water.
    brushes = room("tints", (2496, 3008, 0, 512, 0, 192), "grey", west=LANE, east=LANE)
    brushes += [
        see_through("teal pane", (2656, 2660, 352, 480, 0, 112), GLASS),
        see_through("amber pane", (2752, 2756, 352, 480, 0, 112), AMBER),
        see_through("tank west pane", (2688, 2692, 48, 144, 0, 80), GLASS),
        see_through("tank east pane", (2812, 2816, 48, 144, 0, 80), GLASS),
        see_through("tank south pane", (2692, 2812, 48, 52, 0, 80), GLASS),
        see_through("tank north pane", (2692, 2812, 140, 144, 0, 80), GLASS),
    ]
    entities = [
        light((2560, 256, 160), 300, 600),
        light((2944, 256, 160), 300, 600),
        water("the tank's water", (2692, 2812, 52, 140, 0, 48)),
    ]
    return brushes, entities


def pool_room():
    """(brushes, entities) of room 6."""
    # A glass railing across a pool. North of the bridge its foot is level
    # with the water, south of it the foot hangs clear.
    brushes = room("pool", (3040, 3936, -192, 704, -128, 224), "grey", west=LANE, east=SOUTH_LANE)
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
    entities = [light((x, y, 192), 450, 800) for y in (0, 512) for x in (3264, 3680)]
    entities += [water("the pool", (3168, 3776, -192, 704, -128, -16))]
    return brushes, entities


def arena():
    """(brushes, entities) of room 8."""
    # A baffle hides the fight until the player steps out; the
    # divider is part fence, part glass, with a way round its north end.
    brushes = room("arena", (4608, 5888, 0, 896, 0, 256), "grey", west=SOUTH_LANE, ends={"n": "red"})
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
    entities = [light((x, y, 224), 600, 900) for y in (224, 672) for x in (4928, 5568)]
    entities += [trooper((5696, 160, 4), 180), trooper((5728, 448, 4), 180), trooper((5696, 736, 4), 180)]
    return brushes, entities


def playtest():
    """(brushes, entities) of the walk, west to east."""
    brushes, entities = [], []

    def extend(scene):
        brushes.extend(scene[0])
        entities.extend(scene[1])

    # 1: a grate catwalk over a lit room, with stairs back up from below.
    brushes += room("catwalk", (0, 832, 0, 512, -224, 192), "grey", east=LANE)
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

    # 2: see `grate_lane`.
    extend(grate_lane())

    # 3: see `cracked_room`.
    extend(cracked_room())

    # 4: a sliding shadow light behind a fence and an opaque wall of its size.
    brushes += room("shadow", (1952, 2464, 0, 656, 0, 192), "grey", west=LANE, east=LANE)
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

    # 5: see `tinted_room`.
    extend(tinted_room())

    # 6: see `pool_room`.
    extend(pool_room())

    # 7: two shut booths, a trooper in each: one behind glass that stops shots,
    # one behind glass that passes them. The wing hides the second trooper from
    # anyone standing at the first pane.
    brushes += room("booths", (3968, 4576, 0, 640, 0, 192), "grey", west=SOUTH_LANE, east=SOUTH_LANE)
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

    # 8: see `arena`.
    extend(arena())
    return brushes, entities


def shifted(scene, dx, dz, dy=0):
    """`scene` moved. Keep each distance a multiple of 32, a lattice's cell, or
    its bars land elsewhere on the brush."""
    assert dx % 32 == dy % 32 == dz % 32 == 0, (dx, dy, dz)
    step = (dx, dy, dz)

    def moved(brushes):
        return [dict(b, bounds=tuple(v + step[i // 2] for i, v in enumerate(b["bounds"]))) for b in brushes]

    brushes, entities = scene
    placed = []
    for item in entities:
        keys = dict(item["keys"])
        if "origin" in keys:
            keys["origin"] = at(int(v) + d for v, d in zip(keys["origin"].split(), step))
        placed.append(dict(item, keys=keys, brushes=moved(item["brushes"])))
    return moved(brushes), placed


def plain_room(name, intensity, east=None, relief=False):
    """(brushes, entities) of a flat, opaque room with a small sliding block.
    `intensity` is each light's: at `STATIC_INTENSITY` the block earns the light
    live shadows, at `BAKED_INTENSITY` the light is baked and no more. `relief`
    puts height maps on the long walls."""
    brushes = room(name, PLAIN_ROOM, "grey", west=LANE, east=east)
    if relief:
        wear(brushes, f"{name} north wall", "s", FINE, FINE_SCALE)
        wear(brushes, f"{name} south wall", "n", CHUNKY, CHUNKY_SCALE)
    entities = [light((x, y, 160), intensity, 700) for y in (128, 384) for x in (256, 768)]
    entities += slider(f"{name}_block", (448, 464, 96, 112, 140, 156), (128, 0, 0), speed=1, wait_ms=500)
    return brushes, entities


def long_room():
    """(brushes, entities) of a room long enough to see each Surface Depth
    level give out: height maps on both long walls and the east end."""
    brushes = room("long", LONG_ROOM, "grey", west=LANE, east=SOUTH_LANE)
    wear(brushes, "long north wall", "s", FINE, FINE_SCALE)
    wear(brushes, "long south wall", "n", CHUNKY, CHUNKY_SCALE)
    for part in ("south of the door", "north of the door"):
        wear(brushes, f"long east wall, {part}", "w", CHUNKY, CHUNKY_SCALE)
    return brushes, [light((x, 256, 160), 300, 600) for x in range(320, LONG_ROOM[1], 656)]


def lift(name, wall_x, side, lane, low, high):
    """(brushes, entities) of a tube outside two rooms' walls, whose inner faces
    share `wall_x`, with a lift between their doorways at floors `low` and
    `high`. `side` is 1 east of the rooms, -1 west. A sight line cannot leave a
    room eastward and come back, so neither floor sees the other."""
    y0, y1 = lane
    top = high + DOOR_TOP + SHELL
    base = low - SHELL

    def part(label, u0, u1, ya, yb, z0, z1, texture=METAL, **faces):
        """A box from `u0` to `u1` units out of the wall."""
        xs = sorted((wall_x + side * u0, wall_x + side * u1))
        return box(f"{name} {label}", (*xs, ya, yb, z0, z1), texture, **faces)

    near, inside, far, out = SHELL, 2 * SHELL, 2 * SHELL + LIFT_DEPTH, 3 * SHELL + LIFT_DEPTH
    brushes = [
        part("tube floor", near, out, y0 - SHELL, y1 + SHELL, base - SHELL, base),
        part("tube ceiling", near, out, y0 - SHELL, y1 + SHELL, top, top + SHELL),
        part("tube south wall", near, out, y0 - SHELL, y0, base, top),
        part("tube north wall", near, out, y1, y1 + SHELL, base, top),
        part("tube far wall", far, out, y0, y1, base, top),
        part("tube sill, low", near, inside, y0, y1, base, low, top=FLOOR),
        part("tube wall between the doors", near, inside, y0, y1, low + DOOR_TOP, high, top=FLOOR),
        part("tube wall over the high door", near, inside, y0, y1, high + DOOR_TOP, top),
    ]
    middle = wall_x + side * (inside + LIFT_DEPTH // 2)
    half = LIFT_DEPTH // 2 - 2
    deck = (middle - half, middle + half, y0 + 2, y1 - 2, low - 12, low)
    # Two poses and no bounce: the tube's own light is all its deck needs.
    entities = slider(name, deck, (0, 0, high - low), speed=10, wait_ms=4000, light_poses=2, light_bounces=0)
    entities += [light((middle, (y0 + y1) // 2, floor + 96), 60, 300) for floor in (low, high)]
    return brushes, entities


def floor_plan():
    """The stacked floors, bottom to top: (name, scene, dx, dy, dz), where dx, dy
    and dz move the scene from its own coordinates."""
    dynamic = plain_room("dynamic", STATIC_INTENSITY, east=LANE)
    dynamic[1].extend(
        entity("light_dynamic", origin=at((x, y, 120)), light=200, _color="255 255 255", _falloff_range=500)
        for y in (200, 328)
        for x in (352, 512, 672)
    )
    # Name, scene, its west and east wall, how far it goes below its doorways
    # and how high above them, and how far north to move it.
    rooms = [
        ("control", plain_room("control", BAKED_INTENSITY), 0, 1024, 0, 192, 0),
        ("static", plain_room("static", STATIC_INTENSITY, east=LANE), 0, 1024, 0, 192, 0),
        ("dynamic", dynamic, 0, 1024, 0, 192, 0),
        ("relief", plain_room("relief", STATIC_INTENSITY, east=LANE, relief=True), 0, 1024, 0, 192, 0),
        ("grates", grate_lane(), 864, 1376, 0, 144, 0),
        ("cracked", cracked_room(with_lamp=False), 1408, 1920, 0, 192, 0),
        ("tints", tinted_room(), 2496, 3008, 0, 192, 0),
        ("long", long_room(), 0, LONG_ROOM[1], 0, 192, 0),
        ("pool", pool_room(), 3040, 3936, 128, 224, 0),
        ("fights", arena(), 4608, 5888, 0, 256, 128),
    ]
    plan, wall_x, ceiling = [], 0, None
    for index, (name, scene, west, east, depth, height, dy) in enumerate(rooms):
        # Lifts 0, 2, 4... stand at west walls, the rest at east ones.
        arrives_west = index % 2 == 1
        dx = wall_x - (west if arrives_west else east) if index else 0
        dz = 0 if ceiling is None else -(-(ceiling + FLOOR_GAP + depth) // 32) * 32
        plan.append((name, scene, dx, dy, dz))
        wall_x = dx + (east if arrives_west else west)
        ceiling = dz + height
    return plan


def floors():
    """(brushes, entities) of the stacked floors and the lifts between them."""
    brushes, entities = [], [entity("player_spawn", origin="64 128 24", angles="0 0 0")]
    plan = floor_plan()
    for name, scene, dx, dy, dz in plan:
        room_brushes, room_entities = shifted(scene, dx, dz, dy)
        brushes += room_brushes
        entities += room_entities
    # Which wall each lift stands at, and its doorways' lane.
    west_walls = {"control": 0, "dynamic": 0, "grates": 864, "tints": 2496, "pool": 3040}
    east_walls = {"static": 1024, "relief": 1024, "cracked": 1920, "long": LONG_ROOM[1]}
    for (name, _, dx, _, low), (_, _, _, _, high) in zip(plan, plan[1:]):
        side, wall = (-1, west_walls[name]) if name in west_walls else (1, east_walls[name])
        lane = SOUTH_LANE if name == "long" else LANE
        tube_brushes, tube_entities = lift(f"lift_from_{name}", wall + dx, side, lane, low, high)
        brushes += tube_brushes
        entities += tube_entities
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


def slot_wall(name, x0, air, opening, slides):
    """A wall `SLOT_WALL` thick across a room from x `x0`, with a doorway at
    `opening`, `DOOR_TOP` high. The slot a door goes into is over the doorway
    when it `slides` "up", or north of it when it slides "north"."""
    _, _, y0, y1, z0, z1 = air
    d0, d1 = opening
    x1 = x0 + SLOT_WALL
    leaves = ((x0, x0 + LEAF), (x1 - LEAF, x1))
    brushes = [box(f"{name}, south of the door", (x0, x1, y0, d0, z0, z1), STONE)]
    if slides == "up":
        brushes += [box(f"{name}, north of the door", (x0, x1, d1, y1, z0, z1), STONE)]
        brushes += [box(f"{name}, leaf over the door", (a, b, d0, d1, DOOR_TOP, z1), STONE) for a, b in leaves]
        return brushes
    pocket = d1 + POCKET
    brushes += [
        box(f"{name}, north of the pocket", (x0, x1, pocket, y1, z0, z1), STONE),
        box(f"{name}, over the door", (x0, x1, d0, pocket, DOOR_TOP, z1), STONE),
    ]
    return brushes + [box(f"{name}, leaf of the pocket", (a, b, d1, pocket, z0, DOOR_TOP), STONE) for a, b in leaves]


def pedestal(name, corner, color, mover_name, node):
    """A switch that sends `mover_name` to its waypoint `node`."""
    x, y = corner
    return entity(
        "switch",
        [box(name, (x, x + 16, y, y + 16, 0, 40), wall(color))],
        name=name,
        target_tag=mover_name,
        command="go_to_path_node",
        command_arg=f"{mover_name}_{node}",
        fire_mode="multiple",
        rearm_ms=250,
        enabled_on_spawn=1,
        use_reach=24,
    )


def portcullis_room():
    """(brushes, entities) of room 1 of the movers' walk."""
    # A baffle keeps the trooper off the player until they step out.
    air = (0, 960, 0, 512, 0, 240)
    brushes = room("portcullis", air, "grey", east=LANE)
    brushes += slot_wall("portcullis wall", 480, air, LANE, "up")
    brushes += [
        box("portcullis baffle", (160, 176, 144, 368, 0, 240), STONE),
        box("portcullis target", (864, 928, 400, 464, 0, 96), wall("red")),
    ]
    entities = [
        entity("player_spawn", origin="64 256 24", angles="0 0 0"),
        light((256, 416, 200), 300, 600),
        light((720, 256, 200), 300, 600),
        trooper((832, 96, 4), 180),
    ]
    edges = {side: METAL for side in "ns"}
    gate = box("portcullis", (494, 498, *LANE, 0, DOOR_TOP), FENCE, SEE_THROUGH_SCALE, top=METAL, sides=edges)
    entities += mover(
        "portcullis", [gate], (0, 0, DOOR_TOP), speed=0.4, wait_ms=0, auto_close_ms=0, **ON_CALL, _tags="portcullis"
    )
    for side, x in (("west", 416), ("east", 576)):
        entities += [
            pedestal(f"portcullis_raise_{side}", (x, 336), "green", "portcullis", "open"),
            pedestal(f"portcullis_lower_{side}", (x, 416), "red", "portcullis", "shut"),
        ]
    return brushes, entities


def shadow_movers_room():
    """(brushes, entities) of room 2 of the movers' walk."""
    # A gate and a plate of one size bob before one spotlight.
    brushes = room("shadows", (992, 1504, 0, 656, 0, 192), "grey", west=LANE, east=LANE)
    entities = [
        light((1248, 256, 176), 90, 600),
        entity(
            "light_dynamic_spot",
            origin="1248 588 140",
            light=1200,
            _color="255 255 255",
            _falloff_range=1000,
            _cone=45,
            _cone2=55,
            angles="-12 270 0",
        ),
    ]
    bob = dict(speed=0.5, wait_ms=1000)
    gate = see_through("shadow gate", (1056, 1216, 336, 340, 0, 112), FENCE, trim=METAL)
    plate = box("shadow plate", (1280, 1440, 336, 340, 0, 112), METAL)
    entities += mover("shadow_gate", [gate], (0, 0, 48), ends=("low", "high"), **bob, **CYCLE)
    entities += mover("shadow_plate", [plate], (0, 0, 48), ends=("low", "high"), **bob, **QUICK_BAKE, **CYCLE)
    return brushes, entities


def lift_room():
    """(brushes, entities) of room 3 of the movers' walk."""
    # The lift rises from the floor to a ledge, over a lit trench that stairs
    # lead down into. The deck hangs high enough over the trench to walk under.
    brushes = room("lift", (1536, 2336, 0, 512, -96, 320), "grey", west=LANE, east=LANE)
    brushes += [
        box("lift floor, west", (1536, 1680, 0, 512, -96, 0), STONE, top=FLOOR),
        box("lift floor, east", (1952, 2336, 0, 512, -96, 0), STONE, top=FLOOR),
        box("lift floor, north of the trench", (1680, 1952, 160, 512, -96, 0), STONE, top=FLOOR),
        box("lift floor, south of the trench", (1680, 1952, 0, 32, -96, 0), STONE, top=FLOOR),
        box("lift ledge", (1952, 2336, 0, 160, 0, 160), STONE, top=FLOOR),
        box("red block under the lift", (1840, 1872, 48, 80, -96, -64), wall("red")),
        box("blue block under the lift", (1904, 1936, 112, 144, -96, -64), wall("blue")),
    ]
    brushes += [
        box(
            f"trench stair {step + 1}",
            (1680 + 24 * step, 1704 + 24 * step, 32, 160, -96, -16 - 16 * step),
            STONE,
            top=FLOOR,
        )
        for step in range(5)
    ]
    entities = [
        light((1696, 352, 280), 300, 700),
        light((2176, 352, 280), 300, 700),
        light((1888, 96, -40), 150, 300, "255 190 120"),
    ]
    sides = {side: METAL for side in "wesn"}
    deck = box("grate lift", (1826, 1950, 34, 158, -8, 0), FENCE, SEE_THROUGH_SCALE, sides=sides)
    entities += mover("grate_lift", [deck], (0, 0, 160), ends=("low", "high"), speed=1, wait_ms=4000, **CYCLE)
    return brushes, entities


def framed_door_room():
    """(brushes, entities) of room 4 of the movers' walk."""
    # One door of five opaque frame brushes, a cutout panel and a glass panel.
    air = (2368, 3008, 0, 512, 0, 192)
    brushes = room("framed", air, "grey", west=LANE, east=LANE)
    brushes += slot_wall("framed wall", 2672, air, LANE, "north")
    entities = [light((2528, 256, 168), 300, 500), light((2848, 256, 168), 300, 500)]
    x0, x1 = 2684, 2692
    door = [
        box("framed door, bottom rail", (x0, x1, 192, 320, 0, 8), METAL),
        box("framed door, top rail", (x0, x1, 192, 320, 104, 112), METAL),
        box("framed door, south stile", (x0, x1, 192, 200, 8, 104), METAL),
        box("framed door, middle stile", (x0, x1, 252, 260, 8, 104), METAL),
        box("framed door, north stile", (x0, x1, 312, 320, 8, 104), METAL),
        see_through("framed door, cutout panel", (2686, 2690, 200, 252, 8, 104), FENCE),
        see_through("framed door, glass panel", (2686, 2690, 260, 312, 8, 104), GLASS),
    ]
    entities += mover(
        "framed_door",
        door,
        (0, 128, 0),
        speed=1,
        wait_ms=0,
        auto_close_ms=4000,
        **QUICK_BAKE,
        **ON_CALL,
        _tags="framed_door",
    )
    entities += [
        pedestal(f"framed_door_open_{side}", (x, 128), "green", "framed_door", "open")
        for side, x in (("west", 2608), ("east", 2752))
    ]
    return brushes, entities


def crossing_room():
    """(brushes, entities) of room 5 of the movers' walk."""
    # A short teal door slides along a long amber pane, 8 units west of it.
    brushes = room("crossing", (3040, 3552, 0, 512, 0, 192), "grey", west=LANE, east=LANE)
    brushes += [
        see_through("long amber pane", (3296, 3300, 96, 416, 0, 112), AMBER),
        box("crossing west block", (3104, 3136, 128, 160, 0, 64), wall("red")),
        box("crossing east block", (3440, 3472, 352, 384, 0, 64), wall("green")),
    ]
    entities = [light((3136, 256, 168), 300, 500), light((3456, 256, 168), 300, 500)]
    door = see_through("short teal door", (3284, 3288, 112, 208, 0, 112), GLASS)
    entities += mover("crossing_door", [door], (0, 192, 0), ends=("south", "north"), speed=1, wait_ms=1500, **CYCLE)
    return brushes, entities


def pool_movers_room():
    """(brushes, entities) of room 6 of the movers' walk."""
    # South of the bridge a gate rises from just over the water; north of it a
    # glass door slides under a beam. Both cross the middle of the pool.
    brushes = room("pool", (3584, 4352, 0, 512, -128, 224), "grey", west=LANE, east=LANE)
    brushes += [
        box("pool near bank", (3584, 3712, 0, 512, -128, 0), STONE, top=FLOOR),
        box("pool far bank", (4224, 4352, 0, 512, -128, 0), STONE, top=FLOOR),
        box("pool bridge", (3712, 4224, 192, 320, -12, 0), STONE, top=FLOOR),
        box("pool door beam", (3964, 3976, 320, 512, 88, 96), METAL),
    ]
    entities = [light((x, 256, 192), 400, 700) for x in (3744, 4192)]
    entities += [water("the pool", (3712, 4224, 0, 512, -128, -16))]
    slow = dict(speed=0.5, wait_ms=2000)
    gate = box("pool gate", (3968, 3972, 0, 192, -12, 84), FENCE, SEE_THROUGH_SCALE, top=METAL)
    door = see_through("pool door", (3968, 3972, 320, 416, -12, 84), GLASS)
    entities += mover("pool_gate", [gate], (0, 0, 96), **slow, **CYCLE)
    entities += mover("pool_door", [door], (0, 96, 0), **slow, **CYCLE)
    return brushes, entities


def glass_fight_room():
    """(brushes, entities) of room 7 of the movers' walk."""
    # The door stays shut, and so keeps the trooper in, until someone walks in.
    air = (4384, 5344, 0, 512, 0, 240)
    brushes = room("fight", air, "grey", west=LANE)
    brushes += slot_wall("fight wall", 4864, air, LANE, "north")
    brushes += [
        box("fight west cover", (4704, 4768, 80, 144, 0, 40), STONE),
        box("fight east cover", (5056, 5120, 368, 432, 0, 40), STONE),
    ]
    entities = [
        light((4624, 256, 200), 300, 600),
        light((5104, 256, 200), 300, 600),
        trooper((5216, 96, 4), 180),
    ]
    door = see_through("fight door", (4878, 4882, *LANE, 0, DOOR_TOP), GLASS)
    cycle = CYCLE | dict(start_on_spawn=0)
    entities += mover("fight_door", [door], (0, 128, 0), speed=1, wait_ms=5000, **cycle, _tags="fight_door")
    entities += [
        entity(
            "trigger_volume",
            [box("fight start", (4480, 4512, 0, 512, 0, 112), CEILING)],
            name="fight_start",
            activation="touch",
            target_tag="fight_door",
            command="start",
            fire_mode="once",
            enabled_on_spawn=1,
        )
    ]
    return brushes, entities


def movers():
    """(brushes, entities) of the movers' walk, west to east."""
    rooms = (
        portcullis_room,
        shadow_movers_room,
        lift_room,
        framed_door_room,
        crossing_room,
        pool_movers_room,
        glass_fight_room,
    )
    scenes = [build() for build in rooms]
    return [b for brushes, _ in scenes for b in brushes], [e for _, entities in scenes for e in entities]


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
