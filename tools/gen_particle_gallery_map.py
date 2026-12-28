#!/usr/bin/env python3
"""Generate the particle gallery, the level where particle effects are judged.

Writes `content/dev/maps/particle-gallery.map`, and under `content/dev/textures/`
the signs that name its stations and the dirt of one panel. Its effects are
`content/dev/scripts/particle-gallery-effects.ts`, its level script
`particle-gallery.ts`, and `particle-gallery.README.md` says where to stand.

A walkway runs east beside a canal. Eleven bays open off it to the north, then a
moonlit court, and concrete closes the walkway at both ends to fire rockets at.
The place itself is `particle_gallery_quay.py`; the stations are here. Every sign
faces south, the way a texture reads unmirrored.

Positions are map units, Z up, +X east. Every brush is a box. Standard library
only, no randomness: the same bytes on every run.
"""

import argparse
import sys
from pathlib import Path

import particle_gallery_quay as quay
import particle_gallery_signs as signs
from gen_see_through_maps import map_text
from particle_gallery_quay import BAYS, CEILING_Z, COURT_WEST, LINTEL, NORTH, PITCH, WALKWAY, WALL
from see_through_brushes import GLASS, box, entity, light, see_through

DEFAULT_OUT = Path(__file__).resolve().parent.parent / "content/dev"

# The middle of a station, and a light's reach that ends short of the next one's.
STATION_Y = 416
REACH = 288
# Near white, so a station's colours read as authored.
PLAIN = "255 240 220"
# The brushes of a volume: never drawn.
UNSEEN = "DebugTextures/debug_wall_grey"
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
    ("moonlit", "12 MOONLIT", "COURT"),
    ("rocket", "13 ROCKET", "FIRE EAST"),
)
LABELS = (
    "METAL", "STONE", "WOOD", "DIRT", "PLAIN", "ON", "OFF", "STREAK", "STILL",
    "DIE", "STICK", "BOUNCE", "ADD", "CUTOUT", "START", "STOP", "AMMO",
)  # fmt: skip
# What each panel of the surfaces bay wears, west to east, by its label. Cloth is
# the plain one: no surface claims it.
PANELS = (
    ("METAL", quay.CLADDING),
    ("STONE", quay.PARAPET),
    ("WOOD", quay.WOOD),
    ("DIRT", signs.DIRT),
    ("PLAIN", quay.CLOTH),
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
    return box(name, (x, x + width, y, y + 4, z, z + height), quay.CLADDING, sides={"s": texture})


def label(word, x, y, z):
    return plate(f"label {word} at {x}", x, y, z, signs.LABEL, sign_texture(f"label_{word}"))


def emitter(effect, x, y, z, **keys):
    return entity("billboard_emitter", origin=f"{x} {y} {z}", particles=effect, **keys)


def station_signs():
    """Over each bay's mouth, then on the court's parapet."""
    brushes = [
        plate(f"sign {name}", bay * PITCH + 128, WALKWAY - 4, LINTEL, signs.SIGN, sign_texture(name))
        for bay, (name, *_) in enumerate(STATIONS[:BAYS])
    ]
    for (name, *_), x in zip(STATIONS[BAYS:], (COURT_WEST + 128, COURT_WEST + PITCH + 128)):
        brushes.append(plate(f"sign {name}", x, NORTH - WALL - 4, 64, signs.SIGN, sign_texture(name)))
    return brushes


def moonlit():
    middle = COURT_WEST + 192
    return [
        emitter("gallery_smoke", middle - 64, STATION_Y, 16),
        emitter("gallery_soot", middle + 64, STATION_Y, 16),
        emitter("gallery_bounce", middle + 224, STATION_Y, 16),
        emitter("gallery_gore", middle + 320, STATION_Y, 16),
    ]


def light_behind(x):
    """The lamp stands past the smoke, seen from the walkway."""
    return [], [
        emitter("gallery_smoke", x + 192, STATION_Y, 16),
        light((x + 192, 536, 88), 260, REACH, quay.TUNGSTEN),
    ]


def light_in_front(x):
    """The lamp hangs at the bay's mouth, behind the head of whoever looks in."""
    return [], [
        emitter("gallery_smoke", x + 192, STATION_Y + 32, 16),
        light((x + 192, 216, 144), 260, REACH, quay.TUNGSTEN),
    ]


def surfaces(x):
    brushes = []
    for place, (word, texture) in enumerate(PANELS):
        x0 = x + 64 * (place + 1)
        brushes += [
            box(f"panel {word}", (x0, x0 + 64, NORTH - 8, NORTH, 0, 128), texture),
            label(word, x0, NORTH - 4, 128),
        ]
    brushes.append(box("ammo console", (x + 48, x + 144, 248, 264, 0, 56), quay.HVAC))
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
    """The plain light of a bay, under its ceiling, as far as its back wall."""
    return light((x + 192, y, 168), 600, 312, PLAIN)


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
    brushes = [box("collide step", (x + 32, x + 368, 448, 512, 0, 32), quay.PARAPET)]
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
    haze = box("haze", (x + 24, x + 376, 232, 568, 0, 176), UNSEEN)
    keys = dict(density=0.6, glow=0.5, falloff=1, scatter_bias=40)
    return brushes, [*entities, entity("fog_volume", [haze], **keys)]


def glossy(x):
    brushes, entities = blends(x, STATION_Y)
    probe = box("probe", (x + WALL, x + PITCH, WALKWAY, NORTH, 0, CEILING_Z), UNSEEN)
    return brushes, [*entities, entity("reflection_volume", [probe])]


def water(x):
    """A still pool west with gore above and beneath it. East, a pane with gore
    before it and behind."""
    px0, px1, py0, py1 = (edge + base for edge, base in zip(POOL, (x, x, 0, 0)))
    low = -POOL_DEPTH
    brushes = [
        box("pool south bank", (x, x + PITCH, WALKWAY, py0, low, 0), quay.PAVING),
        box("pool north bank", (x, x + PITCH, py1, NORTH, low, 0), quay.PAVING),
        box("pool west bank", (x, px0, py0, py1, low, 0), quay.PAVING),
        box("pool east bank", (px1, x + PITCH, py0, py1, low, 0), quay.PAVING),
        box("pool bottom", (px0, px1, py0, py1, low, low + POOL_FLOOR), quay.PARAPET),
        see_through("pane", (x + 216, x + 360, 400, 404, 0, 128), GLASS),
    ]
    pool = box("pool water", (px0, px1, py0, py1, low + POOL_FLOOR, 0), quay.WATER)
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
    brushes = [box("console", (x + 48, x + 208, 248, 264, 0, 56), quay.HVAC)]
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
    dry = [bay != POOL_BAY for bay in range(BAYS)]
    brushes, entities = quay.setting([name for name, *_ in STATIONS[:BAYS]], dry)
    brushes += station_signs()
    entities = [entity("player_spawn", origin="96 96 24", angles="0 0 0"), *entities, *moonlit()]
    for bay, build in enumerate(BUILDERS):
        more_brushes, more_entities = build(bay * PITCH)
        brushes += more_brushes
        entities += more_entities
        for item in more_entities:
            # A lamp near the ceiling hangs from it in a cage.
            if item["classname"] == "light" and int(item["keys"]["origin"].split()[2]) >= 144:
                x, y, _ = (int(value) for value in item["keys"]["origin"].split())
                brushes.append(quay.fixture(x, y))
    return brushes, entities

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