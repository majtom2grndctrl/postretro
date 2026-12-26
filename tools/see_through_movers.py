"""The movers' walk of `gen_see_through_maps.py`: seven rooms of gates, grate
lifts and glass doors that move. `see-through-movers.README.md` lists the
stations.
"""

from see_through_brushes import (
    AMBER,
    CEILING,
    CYCLE,
    DOOR_TOP,
    FENCE,
    FLOOR,
    GLASS,
    LANE,
    METAL,
    ON_CALL,
    QUICK_BAKE,
    SEE_THROUGH_SCALE,
    STONE,
    box,
    entity,
    light,
    mover,
    room,
    see_through,
    trooper,
    wall,
    water,
)

# A wall that a gate or a door slides into: two leaves with a slot between.
SLOT_WALL = 32
LEAF = 10
POCKET = 136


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


def portcullis_room(west=None):
    """(brushes, entities) of room 1 of the movers' walk. The player spawns at
    its west end, or comes in there by the doorway `west`."""
    # A baffle keeps the trooper off the player until they step out.
    air = (0, 960, 0, 512, 0, 240)
    brushes = room("portcullis", air, "grey", west=west, east=LANE)
    brushes += slot_wall("portcullis wall", 480, air, LANE, "up")
    brushes += [
        box("portcullis baffle", (160, 176, 144, 368, 0, 240), STONE),
        box("portcullis target", (864, 928, 400, 464, 0, 96), wall("red")),
    ]
    entities = [] if west else [entity("player_spawn", origin="64 256 24", angles="0 0 0")]
    entities += [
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
