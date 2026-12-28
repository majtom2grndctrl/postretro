#!/usr/bin/env python3
"""Generate the particle gallery, the level where particle effects are judged.

Writes `content/dev/maps/particle-gallery.map`, and under `content/dev/textures/`
the signs that name its stations and the dirt of one panel. Its effects are
`content/dev/scripts/particle-gallery-effects.ts`, its level script
`particle-gallery.ts`, and `particle-gallery.README.md` says where to stand.

A walkway runs east along the south side. Eleven bays open off it to the north,
then a sunny court, and concrete closes the walkway at both ends to fire rockets
at. Every sign faces south, the way a texture reads unmirrored.

Positions are map units, Z up, +X east. Every brush is a box. Standard library
only, no randomness: the same bytes on every run.
"""

import argparse
import sys
from pathlib import Path

import particle_gallery_signs as signs
from gen_see_through_maps import map_text
from see_through_brushes import CEILING, GLASS, METAL, box, entity, light, see_through

DEFAULT_OUT = Path(__file__).resolve().parent.parent / "content/dev"

PITCH = 384
WALL = 16
WALKWAY = 192
NORTH = 576
CEILING_Z = 192
SKY_Z = 384
BAYS = 11
COURT_WEST = BAYS * PITCH
EAST = COURT_WEST + 2 * PITCH
# How far down the lintel over each bay's mouth hangs, for its sign.
LINTEL = 160
# The middle of a station, and a light's reach that ends short of the next one's.
STATION_Y = 416
REACH = 288

SKY = "sky/rooftop"
CONCRETE = "50-free-textures/concrete_stone_021"
FLOOR = "50-free-textures/concrete_pavement_036"
CLADDING = "cyberpunk/metal_cladding_dark"
WOOD = "50-free-textures/wood_bark_046"
UNCLAIMED = "DebugTextures/debug_wall_grey"
MIRROR = "test/metal_mirror_tinted"
WATER = "fluids/water_128"

# West to east. The last two stand in the court.
STATIONS = (
    ("light_behind", "1 LIGHT", "BEHIND"),
    ("light_in_front", "2 LIGHT", "IN FRONT"),
    ("surfaces", "3 SURFACES", "SHOOT THEM"),
    ("bodies", "4 BODIES", "SHOOT THEM"),
    ("pixel_look", "5 PIXEL", "LOOK"),
    ("streaks", "6 STREAKS"),
    ("collide", "7 COLLIDE"),
    ("fog", "8 FOG"),
    ("glossy", "9 GLOSSY", "FLOOR"),
    ("water", "10 WATER", "AND GLASS"),
    ("crowd", "11 CROWD", "CAST LIMIT"),
    ("sunny", "12 SUNNY", "COURT"),
    ("rocket", "13 ROCKET", "FIRE EAST"),
)
LABELS = (
    "METAL", "STONE", "WOOD", "DIRT", "PLAIN", "ON", "OFF", "STREAK", "STILL",
    "DIE", "STICK", "BOUNCE", "ADD", "CUTOUT", "START", "STOP", "AMMO",
)  # fmt: skip
# What each panel of the surfaces bay wears, west to east, by its label.
PANELS = (
    ("METAL", METAL),
    ("STONE", CONCRETE),
    ("WOOD", WOOD),
    ("DIRT", signs.DIRT),
    ("PLAIN", UNCLAIMED),
)

# The bay with a pool, and the pool: (x0, x1, y0, y1) from the bay's west edge.
POOL_BAY = 9
POOL = (48, 176, 288, 512)
POOL_DEPTH = 64
POOL_FLOOR = 16


def sign_texture(name):
    return f"{signs.FOLDER}/metal_sign_{name.lower()}"


def sign_textures():
    """Texture name to size and lines, for every sign and label."""
    out = {sign_texture(name): (signs.SIGN, lines) for name, *lines in STATIONS}
    return out | {sign_texture(f"label_{word}"): (signs.LABEL, [word]) for word in LABELS}


def plate(name, x, y, z, size, texture):
    """A sign facing south from the plane `y`. Its texels line up with `x` and
    `z` only on multiples of its own width and height."""
    width, height = size
    assert x % width == 0 and z % height == 0, (name, x, z)
    return box(name, (x, x + width, y, y + 4, z, z + height), CLADDING, sides={"s": texture})


def label(word, x, y, z):
    return plate(f"label {word} at {x}", x, y, z, signs.LABEL, sign_texture(f"label_{word}"))


def emitter(effect, x, y, z, **keys):
    return entity("billboard_emitter", origin=f"{x} {y} {z}", particles=effect, **keys)


def shell():
    brushes = [
        box("walkway floor", (0, EAST, 0, WALKWAY, -WALL, 0), FLOOR),
        box("hall south wall", (0, COURT_WEST, -WALL, 0, 0, CEILING_Z), CONCRETE),
        box("hall north wall", (0, COURT_WEST, NORTH, NORTH + WALL, 0, CEILING_Z), CONCRETE),
        # Concrete across the whole walkway: the dark end to fire a rocket at.
        box("west wall", (-WALL, 0, -WALL, NORTH + WALL, -WALL, CEILING_Z), CONCRETE),
        box(
            "hall ceiling",
            (-WALL, COURT_WEST, -WALL, NORTH + WALL, CEILING_Z, CEILING_Z + WALL),
            CEILING,
        ),
    ]
    for bay in range(BAYS + 1):
        x = bay * PITCH
        brushes.append(
            box(f"partition {bay}", (x, x + WALL, WALKWAY, NORTH, 0, CEILING_Z), CONCRETE)
        )
    for bay in range(BAYS):
        x = bay * PITCH
        brushes.append(
            box(
                f"lintel {bay + 1}",
                (x + WALL, x + PITCH, WALKWAY, WALKWAY + 8, LINTEL, CEILING_Z),
                CONCRETE,
            )
        )
        name = STATIONS[bay][0]
        brushes.append(
            plate(f"sign {name}", x + 128, WALKWAY - 4, LINTEL, signs.SIGN, sign_texture(name))
        )
        if bay != POOL_BAY:
            texture, scale = (MIRROR, 2) if STATIONS[bay][0] == "glossy" else (FLOOR, 1)
            brushes.append(
                box(f"floor {bay + 1}", (x, x + PITCH, WALKWAY, NORTH, -WALL, 0), texture, scale)
            )
    return brushes


def court():
    """The open end: sky on every side the sun or the eye can reach past concrete."""
    x0, x1, y0, y1 = COURT_WEST, EAST, 0, NORTH
    outside = {side: CLADDING for side in "wesn"}
    brushes = [
        box("court floor", (x0, x1, WALKWAY, y1, -WALL, 0), FLOOR),
        box("sky, south", (x0, x1, y0 - WALL, y0, -WALL, SKY_Z), CLADDING, sides={"n": SKY}),
        box("sky, north", (x0, x1, y1, y1 + WALL, -WALL, SKY_Z), CLADDING, sides={"s": SKY}),
        box(
            "sky, east",
            (x1, x1 + WALL, y0 - WALL, y1 + WALL, -WALL, SKY_Z),
            CLADDING,
            sides={"w": SKY},
        ),
        box(
            "sky, over the hall",
            (x0 - WALL, x0, y0 - WALL, y1 + WALL, CEILING_Z + WALL, SKY_Z),
            CLADDING,
            sides={"e": SKY},
        ),
        box(
            "sky, overhead",
            (x0 - WALL, x1 + WALL, y0 - WALL, y1 + WALL, SKY_Z, SKY_Z + WALL),
            SKY,
            top=CLADDING,
            sides=outside,
        ),
        box("court south parapet", (x0, x1 - WALL, y0, y0 + WALL, 0, 96), CONCRETE),
        box("court north parapet", (x0 + WALL, x1 - WALL, y1 - WALL, y1, 0, 96), CONCRETE),
        box("rocket backstop", (x1 - WALL, x1, y0, y1, 0, 192), CONCRETE),
    ]
    for (name, *_), x in zip(STATIONS[BAYS:], (x0 + 128, x0 + PITCH + 128)):
        brushes.append(plate(f"sign {name}", x, y1 - WALL - 4, 64, signs.SIGN, sign_texture(name)))
    middle = x0 + 192
    entities = [
        # In over the hall's roof and down to the east, on the backstop's face.
        entity(
            "light_sun",
            origin=f"{x0 + PITCH} {NORTH // 2} 320",
            angles="-40 20 0",
            light=300,
            _color="255 236 204",
        ),
        emitter("gallery_smoke", middle - 64, STATION_Y, 16),
        emitter("gallery_soot", middle + 64, STATION_Y, 16),
        emitter("gallery_bounce", middle + 224, STATION_Y, 16),
        emitter("gallery_gore", middle + 320, STATION_Y, 16),
    ]
    return brushes, entities


def light_behind(x):
    """The lamp stands past the smoke, seen from the walkway."""
    return [], [
        emitter("gallery_smoke", x + 192, STATION_Y, 16),
        light((x + 192, 536, 88), 260, REACH, "255 214 160"),
    ]


def light_in_front(x):
    """The lamp hangs at the bay's mouth, behind the head of whoever looks in."""
    return [], [
        emitter("gallery_smoke", x + 192, STATION_Y + 32, 16),
        light((x + 192, 216, 144), 260, REACH, "255 214 160"),
    ]


def surfaces(x):
    brushes = []
    for place, (word, texture) in enumerate(PANELS):
        x0 = x + 64 * (place + 1)
        brushes += [
            box(f"panel {word}", (x0, x0 + 64, NORTH - 8, NORTH, 0, 128), texture),
            label(word, x0, NORTH - 4, 128),
        ]
    brushes.append(box("ammo console", (x + 48, x + 144, 248, 264, 0, 56), CLADDING))
    refill = button("AMMO", x + 64, "ammo_refill", "particleGallery.refillAmmo")
    return brushes, [lamp(x, 400), refill]


def button(word, x, name, reaction):
    """A labelled switch on the south face of a console at a bay's mouth."""
    face = plate(f"switch {word}", x, 244, 32, signs.LABEL, sign_texture(f"label_{word}"))
    keys = dict(use_reach=48, fire_mode="multiple", rearm_ms=500, enabled_on_spawn=1)
    return entity("switch", [face], name=name, on_fire=reaction, **keys)


def bodies(x):
    dummies = [
        entity("target_dummy", origin=f"{x + dx} {STATION_Y} 16", angles="0 270 0", _tags="dummy")
        for dx in (128, 256)
    ]
    return [], [lamp(x, 288), *dummies]


def lamp(x, y):
    """The plain light of a bay, under its ceiling."""
    return light((x + 192, y, 168), 260, REACH)


def pair(x, words, effects, z=16):
    """Two things to compare, side by side, each under its label."""
    brushes, entities = [], [lamp(x, 304)]
    for word, stack, dx in zip(words, effects, (64, 256)):
        brushes.append(label(word, x + dx, NORTH - 4, 128))
        entities += [emitter(effect, x + dx + 32, y, z) for effect, y in stack]
    return brushes, entities


def pixel_look(x):
    stacks = [
        ((f"gallery_smoke{end}", 480), (f"gallery_scrap{end}", 384)) for end in ("", "_smooth")
    ]
    return pair(x, ("ON", "OFF"), stacks)


def streaks(x):
    stacks = [((name, STATION_Y),) for name in ("gallery_sparks", "gallery_sparks_still")]
    return pair(x, ("STREAK", "STILL"), stacks)


def collide(x):
    """Each falls on a step and off its edge to the floor."""
    brushes = [box("collide step", (x + 32, x + 368, 448, 512, 0, 32), CONCRETE)]
    entities = [lamp(x, 304)]
    for word, dx in (("DIE", 64), ("STICK", 128), ("BOUNCE", 256)):
        brushes.append(label(word, x + dx, NORTH - 4, 128))
        entities.append(emitter(f"gallery_{word.lower()}", x + dx + 32, 464, 40))
    return brushes, entities


def blends(x, y):
    """The additive blend west and the cutout one east."""
    stacks = [(("gallery_smoke", y),), (("gallery_soot", y), ("gallery_gore", y - 48))]
    return pair(x, ("ADD", "CUTOUT"), stacks)


def fog(x):
    brushes, entities = blends(x, STATION_Y)
    haze = box("haze", (x + 24, x + 376, 232, 568, 0, 176), UNCLAIMED)
    keys = dict(density=0.6, glow=0.5, falloff=1, scatter_bias=40)
    return brushes, [*entities, entity("fog_volume", [haze], **keys)]


def glossy(x):
    brushes, entities = blends(x, STATION_Y)
    probe = box("probe", (x + WALL, x + PITCH, WALKWAY, NORTH, 0, CEILING_Z), UNCLAIMED)
    return brushes, [*entities, entity("reflection_volume", [probe])]


def water(x):
    """A still pool west with gore above and beneath it. East, a pane with gore
    before it and behind."""
    px0, px1, py0, py1 = (edge + base for edge, base in zip(POOL, (x, x, 0, 0)))
    low = -POOL_DEPTH
    brushes = [
        box("pool south bank", (x, x + PITCH, WALKWAY, py0, low, 0), FLOOR),
        box("pool north bank", (x, x + PITCH, py1, NORTH, low, 0), FLOOR),
        box("pool west bank", (x, px0, py0, py1, low, 0), FLOOR),
        box("pool east bank", (px1, x + PITCH, py0, py1, low, 0), FLOOR),
        box("pool bottom", (px0, px1, py0, py1, low, low + POOL_FLOOR), CONCRETE),
        see_through("pane", (x + 216, x + 360, 400, 404, 0, 128), GLASS),
    ]
    pool = box("pool water", (px0, px1, py0, py1, low + POOL_FLOOR, 0), WATER)
    middle = (px0 + px1) // 2
    entities = [
        lamp(x, 304),
        entity("fluid_volume", [pool], fluid="water"),
        emitter("gallery_gore_fall", middle, 352, 104),
        emitter("gallery_smoke", middle, 456, 8),
        emitter("gallery_gore_drift", middle, 400, -24),
        emitter("gallery_gore", x + 256, 352, 16),
        emitter("gallery_gore", x + 320, 456, 16),
        emitter("gallery_smoke", x + 256, 488, 16),
    ]
    return brushes, entities


def crowd(x):
    """Four emitters that START and STOP turn on and off."""
    brushes = [box("console", (x + 48, x + 208, 248, 264, 0, 56), CLADDING)]
    entities = [lamp(x, 304)]
    for word, x0 in (("START", x + 64), ("STOP", x + 128)):
        reaction = f"particleGallery.crowd{word.capitalize()}"
        entities.append(button(word, x0, f"crowd_{word.lower()}", reaction))
    entities += [
        emitter("gallery_crowd", x + dx, y, 96, rate_scale=0, _tags="gallery_crowd")
        for dx in (128, 256)
        for y in (384, 480)
    ]
    return brushes, entities


BUILDERS = (
    light_behind, light_in_front, surfaces, bodies, pixel_look, streaks,
    collide, fog, glossy, water, crowd,
)  # fmt: skip


def scene():
    """(brushes, entities) of the whole gallery."""
    assert [build.__name__ for build in BUILDERS] == [name for name, *_ in STATIONS[:BAYS]]
    brushes, entities = shell(), [
        entity("player_spawn", origin="96 96 24", angles="0 0 0"),
        # Dim, and short of every station, so each keeps its own light.
        *(light((bay * PITCH + 192, 48, 168), 90, 224) for bay in range(BAYS)),
    ]
    for bay, build in enumerate(BUILDERS):
        more_brushes, more_entities = build(bay * PITCH)
        brushes += more_brushes
        entities += more_entities
    more_brushes, more_entities = court()
    return brushes + more_brushes, entities + more_entities


def outputs():
    """Every file: path under the dev mod to bytes."""
    summary = [
        "particle-gallery: a walk past what particle effects can do, for judging them.",
        "particle-gallery.README.md says where to stand.",
    ]
    text = map_text(summary, scene(), tool=Path(__file__).name)
    script = '"wad" ""\n"data_script" "../scripts/particle-gallery.ts"\n'
    text = text.replace('"wad" ""\n', script, 1)
    # Coarser than the walks: nothing here turns on a shadow's edge.
    text = text.replace('"_lightmap_density" "0.05"', '"_lightmap_density" "0.1"', 1)
    files = {"maps/particle-gallery.map": text.encode("utf-8")}
    for name, data in signs.files(sign_textures()).items():
        files[f"textures/{name}"] = data
    return files


def write(out_dir):
    for name, data in outputs().items():
        path = out_dir / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT, help="the dev mod's folder")
    args = parser.parse_args(argv)
    write(args.out)
    print(f"wrote {len(outputs())} file(s) under {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())