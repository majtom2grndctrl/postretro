"""Print a sealed 128 m room holding COUNT free-standing walls, as Quake map text.

usage: gen_map.py COUNT CLASS HALF_THICKNESS

CLASS is `blocking_volume`, another brush class, or `worldspawn` for walls drawn
as level geometry. HALF_THICKNESS is in map units.
"""

import sys

TEXTURE = "50-free-textures/concrete_stone_021 0 0 0 1 1"
HALF, TALL, SPACING, COLUMNS = 2520, 256, 108, 45


def brush(low, high):
    (x0, y0, z0), (x1, y1, z1) = low, high
    planes = [
        f"( {x0} 0 0 ) ( {x0} 1 0 ) ( {x0} 0 1 )",
        f"( {x1} 0 0 ) ( {x1} 0 1 ) ( {x1} 1 0 )",
        f"( 0 {y0} 0 ) ( 0 {y0} 1 ) ( 1 {y0} 0 )",
        f"( 0 {y1} 0 ) ( 1 {y1} 0 ) ( 0 {y1} 1 )",
        f"( 0 0 {z0} ) ( 1 0 {z0} ) ( 0 1 {z0} )",
        f"( 0 0 {z1} ) ( 0 1 {z1} ) ( 1 0 {z1} )",
    ]
    return "{\n" + "".join(f"{plane} {TEXTURE}\n" for plane in planes) + "}\n"


def entity(classname, keys, brushes):
    pairs = "".join(f'"{key}" "{value}"\n' for key, value in keys)
    return f'{{\n"classname" "{classname}"\n{pairs}{"".join(brushes)}}}\n'


def main():
    count, classname, half_thickness = int(sys.argv[1]), sys.argv[2], int(sys.argv[3])
    outer = HALF + 16
    room = [
        brush((-outer, -outer, -16), (outer, outer, 0)),
        brush((-outer, -outer, TALL), (outer, outer, TALL + 16)),
        brush((-outer, -outer, 0), (-HALF, outer, TALL)),
        brush((HALF, -outer, 0), (outer, outer, TALL)),
        brush((-HALF, -outer, 0), (HALF, -HALF, TALL)),
        brush((-HALF, HALF, 0), (HALF, outer, TALL)),
    ]
    walls = []
    for index in range(count):
        x = (index // COLUMNS - COLUMNS // 2) * SPACING
        y = (index % COLUMNS - COLUMNS // 2) * SPACING
        walls.append(brush((x - half_thickness, y - 30, 0), (x + half_thickness, y + 30, 120)))
    drawn = classname == "worldspawn"
    out = entity("worldspawn", [], room + (walls if drawn else []))
    out += entity("player_spawn", [("origin", "0 54 32")], [])
    if not drawn:
        out += "".join(entity(classname, [], [wall]) for wall in walls)
    sys.stdout.write(out)


main()
