"""The brushes, entities and textures that the see-through map generators share.

`gen_see_through_maps.py` and the other `see_through_*.py` build from these.
"""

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

# A mover that runs from the start and turns back at each end, and one that waits
# at rest for a switch or a trigger.
CYCLE = dict(move_mode="ping_pong", start_on_spawn=1, block_policy="displace")
ON_CALL = dict(move_mode="once", start_on_spawn=0, block_policy="displace")
# An opaque mover changes the baked light round it. Its two ends and no bounce
# are enough here, and keep the bake short.
QUICK_BAKE = dict(light_poses=2, light_bounces=0)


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
