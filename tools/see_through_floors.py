"""The stacked floors of `gen_see_through_maps.py`: one feature a floor, joined
by lifts. `see-through-floors.README.md` lists the floors.

The floors are far apart, and each lift is reached by bent passages, so that the
engine can drop one floor's baked light while the camera is on another. For each
cell of air the compiler lists the cells whose light must be loaded:

* every cell within 32 m of it, through the openings between cells;
* every cell that any of those can see, from anywhere inside it;
* every cell next to one of those.

Distance alone is not enough. A shaft that opened straight into two rooms would
see into both from its own two ends, and so load one from the other however long
it was. From the shaft here, sight gives out in a passage's second run. The next
cell along is its third, and the room is beyond that.
"""

from collections import namedtuple

from see_through_brushes import (
    CHUNKY,
    CHUNKY_SCALE,
    DOOR_TOP,
    FINE,
    FINE_SCALE,
    FLOOR,
    LANE,
    METAL,
    SHELL,
    SOUTH_LANE,
    at,
    box,
    entity,
    light,
    room,
    slider,
    wear,
)
from see_through_movers import (
    crossing_room,
    framed_door_room,
    glass_fight_room,
    lift_room,
    pool_movers_room,
    portcullis_room,
    shadow_movers_room,
)
from see_through_playtest import arena, cracked_room, grate_lane, pool_room, tinted_room

# Four rooms share one shape so that they can be compared.
PLAIN_ROOM = (0, 1024, 0, 512, 0, 192)
LONG_ROOM = (0, 5888, 0, 512, 0, 192)
# Between one floor's ceiling and the next one's floor: past the furthest light
# (900) and past the 32 m (1260) above.
FLOOR_GAP = 1312
# The compiler gives live shadows only to static lights at least half as bright
# as the map's brightest, which is the static floor's.
STATIC_INTENSITY = 700
BAKED_INTENSITY = 300

# A passage and its shaft in plan: units out from the inner face of the rooms'
# wall, and units north of the doorway's south side. Every run is as wide as the
# doorway. The two that lead north and south stand far enough apart that a line
# from the shaft round the first bend meets the north wall before the second.
#
#   400 +-----+-------------+-----+
#       |  B     across           |     A and B are the passage's lights.
#   272 |     +-------------+     |
#       | by  |             | by  |
#       | the |  (outside)  | the |
#       | room|             |shaft|
#   128 +     |             + - - +
#    doorway  |             |  A  |     the lift's shaft
#     0 +-----+             +-----+
#      32    160           320   448
RUN = LANE[1] - LANE[0]
NEAR = 2 * SHELL
CROSS_START = NEAR + RUN
CROSS_END = CROSS_START + 160
OUT = CROSS_END + RUN
BEND = 272
NORTH = BEND + RUN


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


def mirrored(scene):
    """`scene` with west and east swapped, about x 0."""

    def flipped(brushes):
        turned = []
        for b in brushes:
            x0, x1, *rest = b["bounds"]
            sides = {key: [b[key][1], b[key][0], *b[key][2:]] for key in ("faces", "scales")}
            turned.append(dict(b, bounds=(-x1, -x0, *rest), **sides))
        return turned

    brushes, entities = scene
    placed = []
    for item in entities:
        keys = dict(item["keys"])
        if "origin" in keys:
            x, y, z = keys["origin"].split()
            keys["origin"] = at((-int(x), y, z))
        if "angles" in keys:
            pitch, yaw, roll = keys["angles"].split()
            keys["angles"] = at((pitch, (180 - int(yaw)) % 360, roll))
        placed.append(dict(item, keys=keys, brushes=flipped(item["brushes"])))
    return flipped(brushes), placed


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


def outside(wall_x, side, lane):
    """A function from (u0, u1, v0, v1, z0, z1) in the plan above to map bounds.
    `wall_x` is the inner face of the rooms' wall, `lane` the doorway, and `side`
    1 for an east wall, -1 for a west one."""

    def bounds(u0, u1, v0, v1, z0, z1):
        return (*sorted((wall_x + side * u0, wall_x + side * u1)), lane[0] + v0, lane[0] + v1, z0, z1)

    return bounds


def passage_air(wall_x, side, lane, floor):
    """The air of the passage at height `floor`, by run."""
    bounds = outside(wall_x, side, lane)
    span = (floor, floor + DOOR_TOP)
    return {
        "doorway": bounds(0, NEAR, 0, RUN, *span),
        "by the room": bounds(NEAR, CROSS_START, 0, NORTH, *span),
        "across": bounds(CROSS_START, CROSS_END, BEND, NORTH, *span),
        "by the shaft": bounds(CROSS_END, OUT, RUN, NORTH, *span),
    }


def shaft_air(wall_x, side, lane, low, high):
    """The air of the shaft between passages at floors `low` and `high`."""
    return outside(wall_x, side, lane)(CROSS_END, OUT, 0, RUN, low - SHELL, high + DOOR_TOP)


def passage(name, wall_x, side, lane, floor):
    """(brushes, entities) of the shell and lights of one passage and of the
    shaft beside it. The shaft is left open above and below."""
    bounds = outside(wall_x, side, lane)
    ceiling = floor + DOOR_TOP

    def part(label, *plan, z=(floor - SHELL, ceiling + SHELL), **faces):
        return box(f"{name} {label}", bounds(*plan, *z), METAL, **faces)

    # Thin walls round an open middle: the compiler divides the air along a
    # wall's faces only when the wall is thinner than it is long and tall.
    brushes = [
        part("room wall", SHELL, NEAR, RUN, NORTH + SHELL),
        part("doorway south wall", SHELL, CROSS_START + SHELL, -SHELL, 0),
        part("inner wall by the room", CROSS_START, CROSS_START + SHELL, 0, BEND),
        part("inner wall across", CROSS_START + SHELL, CROSS_END - SHELL, BEND - SHELL, BEND),
        part("inner wall by the shaft", CROSS_END - SHELL, CROSS_END, 0, BEND),
        part("north wall", NEAR, OUT + SHELL, NORTH, NORTH + SHELL),
        part("outer wall", OUT, OUT + SHELL, 0, NORTH),
        part("shaft south wall", CROSS_END - SHELL, OUT + SHELL, -SHELL, 0),
    ]
    for label, *plan in (
        ("doorway", SHELL, NEAR, 0, RUN),
        ("by the room", NEAR, CROSS_START, 0, NORTH),
        ("across", CROSS_START, CROSS_END, BEND, NORTH),
        ("by the shaft", CROSS_END, OUT, RUN, NORTH),
    ):
        brushes += [
            part(f"floor, {label}", *plan, z=(floor - SHELL, floor), top=FLOOR),
            part(f"ceiling, {label}", *plan, z=(ceiling, ceiling + SHELL)),
        ]
    # Neither light reaches through the doorway into the room.
    spots = ((CROSS_END + RUN // 2, RUN // 2), (NEAR + RUN // 2, NORTH - 32))
    entities = []
    for u, v in spots:
        x, _, y, *_ = bounds(u, u, v, v, 0, 0)
        entities.append(light((x, y, floor + 96), 60, 300))
    return brushes, entities


def lift(name, wall_x, side, lane, low, high):
    """(brushes, entities) of a lift between two rooms' doorways at floors `low`
    and `high`, with a bent passage to each. It all stands outside the rooms,
    whose walls' inner faces share `wall_x`."""
    bounds = outside(wall_x, side, lane)

    def part(label, *plan):
        return box(f"{name} {label}", bounds(*plan), METAL)

    brushes, entities = [], []
    for end, floor in (("low", low), ("high", high)):
        end_brushes, end_entities = passage(f"{name} {end} passage", wall_x, side, lane, floor)
        brushes += end_brushes
        entities += end_entities
    bottom, top = low - SHELL, high + DOOR_TOP
    between = (low + DOOR_TOP + SHELL, high - SHELL)
    brushes += [
        part("shaft floor", CROSS_END - SHELL, OUT + SHELL, -SHELL, RUN + SHELL, bottom - SHELL, bottom),
        part("shaft ceiling", CROSS_END, OUT, 0, RUN, top, top + SHELL),
        part("shaft inner wall", CROSS_END - SHELL, CROSS_END, 0, RUN, *between),
        part("shaft outer wall", OUT, OUT + SHELL, 0, RUN, *between),
        part("shaft south wall", CROSS_END - SHELL, OUT + SHELL, -SHELL, 0, *between),
        part("shaft north wall", CROSS_END - SHELL, OUT + SHELL, RUN, RUN + SHELL, *between),
    ]
    deck = bounds(CROSS_END + 2, OUT - 2, 2, RUN - 2, low - 12, low)
    # Two poses and no bounce: the shaft's own light is all its deck needs.
    entities = slider(name, deck, (0, 0, high - low), speed=10, wait_ms=4000, light_poses=2, light_bounces=0) + entities
    return brushes, entities


# One floor in place: its scene in its own coordinates, how far that moves, and
# in the map the inner faces of its west and east walls, its height, how far it
# goes below that and how high above, and the doorway to the lift going up.
Floor = namedtuple("Floor", "name scene dx dy dz west east depth height lane")


def floor_plan():
    """The stacked floors, bottom to top."""
    dynamic = plain_room("dynamic", STATIC_INTENSITY, east=LANE)
    dynamic[1].extend(
        entity("light_dynamic", origin=at((x, y, 120)), light=200, _color="255 255 255", _falloff_range=500)
        for y in (200, 328)
        for x in (352, 512, 672)
    )
    # Name, scene, its west and east wall, how far it goes below its doorways
    # and how high above them, and how far north to move it. The rooms with a
    # trooper kept behind a door are mirrored where the lift arrives from the
    # east, so that it still arrives on the player's side.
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
        ("fights", arena(east=SOUTH_LANE), 4608, 5888, 0, 256, 128),
        ("portcullis", mirrored(portcullis_room(west=LANE)), -960, 0, 0, 240, 0),
        ("shadow_movers", shadow_movers_room(), 992, 1504, 0, 192, 0),
        ("grate_lift", lift_room(), 1536, 2336, 96, 320, 0),
        ("framed_door", framed_door_room(), 2368, 3008, 0, 192, 0),
        ("crossing", crossing_room(), 3040, 3552, 0, 192, 0),
        ("pool_movers", pool_movers_room(), 3584, 4352, 128, 224, 0),
        ("glass_fight", mirrored(glass_fight_room()), -5344, -4384, 0, 240, 0),
    ]
    plan, wall_x, ceiling = [], 0, None
    for index, (name, scene, west, east, depth, height, dy) in enumerate(rooms):
        # Lifts 0, 2, 4... stand at west walls, the rest at east ones.
        arrives_west = index % 2 == 1
        dx = wall_x - (west if arrives_west else east) if index else 0
        dz = 0 if ceiling is None else -(-(ceiling + FLOOR_GAP + depth) // 32) * 32
        lane = SOUTH_LANE if name == "long" else LANE
        plan.append(Floor(name, scene, dx, dy, dz, west + dx, east + dx, depth, height, lane))
        wall_x = dx + (east if arrives_west else west)
        ceiling = dz + height
    return plan


def lift_plan():
    """What `lift` takes for each lift, bottom to top."""
    plan = floor_plan()
    for index, (below, above) in enumerate(zip(plan, plan[1:])):
        side, wall_x = (1, below.east) if index % 2 else (-1, below.west)
        yield f"lift_from_{below.name}", wall_x, side, below.lane, below.dz, above.dz


def floors():
    """(brushes, entities) of the stacked floors and the lifts between them."""
    brushes, entities = [], [entity("player_spawn", origin="64 128 24", angles="0 0 0")]
    scenes = [shifted(floor.scene, floor.dx, floor.dz, floor.dy) for floor in floor_plan()]
    scenes += [lift(*place) for place in lift_plan()]
    for scene_brushes, scene_entities in scenes:
        brushes += scene_brushes
        entities += scene_entities
    return brushes, entities
