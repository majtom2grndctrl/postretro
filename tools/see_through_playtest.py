"""The playtest walk of `gen_see_through_maps.py`: eight rooms of fences, grates
and glass. `see-through-playtest.README.md` lists the stations.
"""

from see_through_brushes import (
    AMBER,
    CHUNKY,
    CHUNKY_SCALE,
    CRACKED,
    DEEP_GRATE,
    FENCE,
    FINE,
    FINE_SCALE,
    FLOOR,
    GLASS,
    LANE,
    METAL,
    SHOT_GLASS,
    SOUTH_LANE,
    STONE,
    box,
    entity,
    lamp,
    light,
    room,
    see_through,
    split_at_y,
    trooper,
    wall,
    water,
    wear,
)

# Where the far wall changes from fine to chunky: both halves show through the
# doorways.
FAR_WALL_SPLIT_Y = 272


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


def arena(east=None):
    """(brushes, entities) of room 8. `east` is a doorway in its east wall."""
    # A baffle hides the fight until the player steps out; the
    # divider is part fence, part glass, with a way round its north end.
    brushes = room("arena", (4608, 5888, 0, 896, 0, 256), "grey", west=SOUTH_LANE, east=east, ends={"n": "red"})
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
