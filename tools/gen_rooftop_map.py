#!/usr/bin/env python3
"""Generate the rooftop map, the level that shows the living sky off.

Writes `content/dev/maps/rooftop.map`: brushes and entities only, no image. Its
level script is `content/dev/scripts/rooftop.ts`, and `rooftop.README.md` says
where to stand. Positions are map units, Z up, +X east. Every brush is a box.
Standard library only, no randomness: the same bytes on every run.

A sky's bearings are TrenchBroom angles, so the tower of the example sky, at
bearing 343, stands a little right of east, ahead of the spawn.
"""

import argparse
import sys
from pathlib import Path

from gen_see_through_maps import map_text
from see_through_brushes import box, entity, light

DEFAULT_OUT = Path(__file__).resolve().parent.parent / "content/dev/maps"

SKY = "sky/rooftop"
DRY = "cyberpunk/concrete_roof_membrane"
WET = "cyberpunk/concrete_roof_membrane_wet"
WATER = "fluids/water_128"
PARAPET = "cyberpunk/concrete_parapet"
COPING = "cyberpunk/concrete_coping"
UNDERSIDE = "cyberpunk/concrete_ceiling_services"
CLADDING = "cyberpunk/metal_cladding_dark"
PIPES = "cyberpunk/metal_pipe_wall"
HVAC = "cyberpunk/metal_hvac_corrugated"
FAN = "cyberpunk/metal_fan_grille"
NEON = "cyberpunk/metal_neon_strip"
ACTION = "cyberpunk/metal_junction_panel"
RESTORE = "cyberpunk/metal_status_panel"

# The roof inside its sky walls, and how high the sky closes it.
EAST, NORTH, TOP = 1536, 1024, 384
SLAB = 32
WALL = 16
PARAPET_TOP = 40
PARAPET_DEPTH = 16
# A pool is a shallow recess: still water from here up to the roof.
POOL_FLOOR = -16

# (x0, x1, y0, y1)
OPEN_POOL = (640, 1024, 128, 384)
LOW_POOL = (896, 1088, 768, 960)
HIGH_POOL = (576, 768, 768, 960)
POOLS = (OPEN_POOL, LOW_POOL, HIGH_POOL)
WET_GROUND = ((512, 1152, 64, 448), (512, 1152, 704, NORTH))

# The roofed bays, side by side and open to the south: the high one, then the low.
# The high one is west so that from the console it stands clear of the signs.
LOW_ROOF = (832, 1152, 704, NORTH, 112, 128)
HIGH_ROOF = (512, 832, 704, NORTH, 288, 304)

# The switches, from the north end of the console to the south.
SWITCHES = (
    ("blackout", "rooftop.blackout", ACTION),
    ("power_back", "rooftop.powerBack", RESTORE),
    ("collapse", "rooftop.towerFalls", ACTION),
    ("tower_back", "rooftop.towerBack", RESTORE),
    ("lightning", "rooftop.lightning", ACTION),
    ("storm", "rooftop.stormBuilds", ACTION),
    ("storm_passes", "rooftop.stormPasses", RESTORE),
)
CONSOLE_X = 264
SWITCH_PITCH = 56


def within(rect, x, y):
    x0, x1, y0, y1 = rect
    return x0 <= x < x1 and y0 <= y < y1


def roof():
    """The roof slab round the pools, wet round the water and dry elsewhere."""
    xs = sorted({0, EAST, *(edge for rect in POOLS + WET_GROUND for edge in rect[:2])})
    ys = sorted({0, NORTH, *(edge for rect in POOLS + WET_GROUND for edge in rect[2:])})
    brushes = []
    for y0, y1 in zip(ys, ys[1:]):
        cells = []
        for x0, x1 in zip(xs, xs[1:]):
            pool = any(within(rect, x0, y0) for rect in POOLS)
            wet = pool or any(within(rect, x0, y0) for rect in WET_GROUND)
            look = (PARAPET if pool else WET if wet else DRY, POOL_FLOOR if pool else 0)
            if cells and cells[-1][2] == look:
                cells[-1] = (cells[-1][0], x1, look)
            else:
                cells.append((x0, x1, look))
        for x0, x1, (texture, top) in cells:
            brushes.append(box(
                f"roof at {x0} {y0}", (x0, x1, y0, y1, -SLAB, top), texture,
                # A pool's walls and floor lie under water, where no reflection probe can stand.
                sides={side: PARAPET for side in "wesn"}))
    return brushes


def sky():
    """Walls and a lid that wear the sky on the side the roof sees."""
    low, high = -SLAB, TOP
    walls = (
        ("west", (-WALL, 0, -WALL, NORTH + WALL), "e"),
        ("east", (EAST, EAST + WALL, -WALL, NORTH + WALL), "w"),
        ("south", (0, EAST, -WALL, 0), "n"),
        ("north", (0, EAST, NORTH, NORTH + WALL), "s"),
    )
    brushes = [
        box(f"sky, {name}", (*at, low, high), CLADDING, sides={side: SKY})
        for name, at, side in walls
    ]
    outside = {side: CLADDING for side in "wesn"}
    lid = (-WALL, EAST + WALL, -WALL, NORTH + WALL, TOP, TOP + WALL)
    brushes.append(box("sky, overhead", lid, SKY, top=CLADDING, sides=outside))
    return brushes


def parapets():
    d = PARAPET_DEPTH
    runs = (
        ("west", (0, d, 0, NORTH)),
        ("east", (EAST - d, EAST, 0, NORTH)),
        ("south", (d, EAST - d, 0, d)),
        ("north", (d, EAST - d, NORTH - d, NORTH)),
    )
    return [
        box(f"parapet, {name}", (*at, 0, PARAPET_TOP), PARAPET, top=COPING)
        for name, at in runs
    ]


def shelter():
    brushes = []
    for name, roofed in (("low roof", LOW_ROOF), ("high roof", HIGH_ROOF)):
        x0, x1, y0, y1, z0, z1 = roofed
        brushes.append(box(name, roofed, UNDERSIDE, top=CLADDING))
        for x in (x0, x1 - 16):
            brushes.append(box(f"{name} post at {x}", (x, x + 16, y0, y0 + 16, 0, z0), PIPES))
    x0, x1, y0, _, z0, _ = LOW_ROOF
    brushes.append(box("neon under the low roof", (x0 + 64, x1 - 64, y0, y0 + 4, z0 - 16, z0), NEON))
    return brushes


def plant():
    """Roof plant to walk round, and something for the moonlight to shade."""
    brushes = [
        box("air handler", (1216, 1344, 96, 256, 0, 72), HVAC, top=FAN),
        box("lift head", (1248, 1408, 736, 912, 0, 144), CLADDING, top=COPING),
        box("duct run", (320, 480, 64, 128, 0, 40), HVAC),
    ]
    return brushes


def console():
    """A waist-high bank facing the spawn, and the block each switch stands on."""
    count = len(SWITCHES)
    south = NORTH // 2 - count * SWITCH_PITCH // 2
    bank = box(
        "console",
        (CONSOLE_X, CONSOLE_X + 32, south, south + count * SWITCH_PITCH, 0, 48),
        CLADDING,
        top=COPING,
    )
    switches = []
    for place, (name, reaction, texture) in enumerate(SWITCHES):
        y0 = south + (count - 1 - place) * SWITCH_PITCH + 16
        face = box(f"switch {name}", (CONSOLE_X - 8, CONSOLE_X, y0, y0 + 24, 20, 44), texture)
        switches.append(
            entity(
                "switch",
                [face],
                name=name,
                on_fire=reaction,
                use_reach=32,
                fire_mode="multiple",
                rearm_ms=1000,
                enabled_on_spawn=1,
            )
        )
    return bank, switches


def scene():
    """(brushes, entities) of the roof."""
    bank, switches = console()
    brushes = roof() + sky() + parapets() + shelter() + plant() + [bank]
    entities = [
        entity("player_spawn", origin=f"128 {NORTH // 2} 24", angles="0 0 0"),
        # The moon: where the sky puts it, and in by the sky faces alone.
        entity(
            "light_sun",
            origin="768 512 320",
            angles="-40 200 0",
            light=90,
            _color="140 180 190",
        ),
        light((160, 512, 128), 140, 320, "255 170 90"),
        light((672, 896, 88), 150, 320, "90 220 255"),
        light((992, 896, 248), 180, 480, "255 150 70"),
        light((1180, 400, 120), 110, 360, "255 130 60"),
    ]
    entities += switches
    for name, (x0, x1, y0, y1) in (
        ("open water", OPEN_POOL),
        ("water under the low roof", LOW_POOL),
        ("water under the high roof", HIGH_POOL),
    ):
        pool = box(name, (x0, x1, y0, y1, POOL_FLOOR, 0), WATER)
        entities.append(entity("fluid_volume", [pool], fluid="water"))
    return brushes, entities


def outputs():
    """Every file: path under the maps folder to text."""
    summary = [
        "rooftop: a roof under the rooftop sky, with switches that move its controls.",
        "rooftop.README.md says where to stand.",
    ]
    text = map_text(summary, scene(), tool=Path(__file__).name)
    script = '"wad" ""\n"data_script" "../scripts/rooftop.ts"\n'
    return {"rooftop.map": text.replace('"wad" ""\n', script, 1)}


def write(out_dir):
    out_dir.mkdir(parents=True, exist_ok=True)
    for name, text in outputs().items():
        (out_dir / name).write_bytes(text.encode("utf-8"))


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT)
    args = parser.parse_args(argv)
    write(args.out)
    print(f"wrote {len(outputs())} file(s) under {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
