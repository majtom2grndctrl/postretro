"""Two small maps joined by a seamless airlock (`--preset airlock-seam`).
Governing doc: `content/dev/maps/airlock-seam.README.md`.

The ideal seam: a chamber with a door at each end, few cells and few lights.

* The airlock stands in one solid block, the same brushes, lights and doors at
  the same coordinates in both maps. With both doors shut the eye sees nothing
  past it.
* Each map has one room to play in, off one door: A's to the west, B's to the
  east. Only that door has a trigger, so a player enters by it in one map and
  leaves by the other door once the next map is in.
* Behind the other door is a small closed stub, never seen on a crossing.

Both maps are laid out here west of the seam, facing east; B is then turned half
round. Everything is in map units, Quake axes, Z up, with no randomness.
"""

from dataclasses import dataclass

from stress_seam_pair import (_C, Side, add_light, add_seam, add_solids, brush_entity,
                              mover_entities, shell, turned_box, turned_point)

# --- The seam block: identical in both maps ---------------------------------
SEAM_NAME = "airlock_seam"
LANDMARK = "airlock_landmark"  # a destination at the chamber's floor, unturned
BLOCK = (-256, -192, -64, 256, 192, 320)
CHAMBER = (-192, -128, 192, 128, 160)  # plan rect and clear height
DOOR_H = 128
# West then east, each filling its doorway through the block's end wall.
DOORS = ((-256, -64, 0, -192, 64, DOOR_H), (192, -64, 0, 256, 64, DOOR_H))
DOOR_NAMES = ("airlock_door_west", "airlock_door_east")
DOOR_TEX = _C + "concrete_pavement_042"
# How far a door's trigger reaches from its faces.
ROOM_REACH = 96
CHAMBER_REACH = 64
# Tagged for a script to drive while the seam waits.
LAMPS = ((-96, 0, 128), (96, 0, 128))
LAMP_FALLOFF = 256
LAMP_COLOR = (235, 235, 225)

# --- One side, as map A lays it out: west of the seam, facing east ----------
ROOM = 896                     # the room's inside edge
STUB = (256, -160, 0, 576, 160, 192)

LIGHTMAP_DENSITY = "0.04"
WORLDSPAWN = (("_lightmap_density", LIGHTMAP_DENSITY),)


@dataclass(frozen=True)
class Style:
    """What tells one side from the other. Textures are (wall, floor, ceiling)."""
    suffix: str
    turned: bool
    bump: str                  # "wall" or "pillars"
    room_h: int
    textures: tuple
    bump_tex: str
    light: tuple


STYLES = (
    Style("a", False, "wall", 256,
          (_C + "concrete_stone_025", _C + "concrete_pavement_036", _C + "concrete_stone_025"),
          _C + "wood_bark_047", (130, 180, 255)),
    Style("b", True, "pillars", 320,
          (_C + "wood_bark_047", _C + "concrete_pavement_040", _C + "concrete_stone_033"),
          _C + "concrete_stone_029", (255, 170, 90)),
)


def seam_rects():
    """The block's open space as plan rects with their clear heights."""
    return (CHAMBER, *((x0, y0, x1, y1, z1) for x0, y0, _, x1, y1, z1 in DOORS))


def room_box(style):
    return (BLOCK[0] - ROOM, -ROOM // 2, 0, BLOCK[0], ROOM // 2, style.room_h)


def bump_solids(style):
    """The speed bump between the start and the door."""
    end = BLOCK[0]
    if style.bump == "wall":
        return [(end - 448, -256, 0, end - 384, 128, 160)]
    return [(end - 448, -64, 0, end - 320, 64, style.room_h),
            (end - 256, 192, 0, end - 128, 320, style.room_h)]


def build_side(style, target, box_brush, light_entity):
    side = Side(style.suffix)
    turned = style.turned

    def at(point):
        return turned_point(point, turned)

    def light(kind, point, color, falloff, intensity, **keys):
        add_light(side, light_entity, kind, point, color, falloff, intensity, **keys)

    add_seam(side, SEAM_NAME, target, BLOCK, seam_rects(), CHAMBER[4], box_brush)
    side.entities[-1].insert(-1 - len(seam_rects()), f'"landmark" "{LANDMARK}"')
    side.entities[-1].insert(-1 - len(seam_rects()), '"_tags" "airlock"')
    side.entities.append(["{", '"classname" "teleport_destination"', f'"name" "{LANDMARK}"',
                          '"origin" "0 0 0"', '"angles" "0 0 0"', "}"])
    for name, box in zip(DOOR_NAMES, DOORS):
        side.entities += mover_entities(
            name, box, DOOR_H, DOOR_TEX, box_brush,
            [("speed", "4"), ("move_mode", "once"), ("start_on_spawn", "0"),
             ("auto_close_ms", "1500"), ("block_policy", "reverse"), ("_tags", name)])
    for point in LAMPS:
        light("seam", point, LAMP_COLOR, LAMP_FALLOFF, 180)
        side.entities[-1].insert(-1, '"_tags" "airlock_lamp"')

    # This map's way through: the west door in A, the east one in B.
    name, door = DOOR_NAMES[turned], DOORS[0]
    reach = (door[0] - ROOM_REACH, door[1], 0, door[3] + CHAMBER_REACH, door[4], DOOR_H)
    side.entities.append(brush_entity(
        [("classname", "trigger_volume"), ("activation", "touch"), ("target_tag", name),
         ("command", "start"), ("fire_mode", "multiple"), ("rearm_ms", "500")],
        turned_box(reach, turned), DOOR_TEX, box_brush))

    # Everything else, laid out as map A and turned for map B.
    spaces = {"room": room_box(style), "stub": STUB}
    side.spaces = {name: turned_box(box, turned) for name, box in spaces.items()}
    add_solids(side, shell(list(side.spaces.values()),
                           keep_out=(BLOCK[0], BLOCK[1], BLOCK[3], BLOCK[4])),
               style.textures, box_brush)
    add_solids(side, [turned_box(b, turned) for b in bump_solids(style)],
               (style.bump_tex,) * 3, box_brush)

    # None of these reaches the block.
    end = BLOCK[0]
    for y in (-256, 256):
        light("room", at((end - 416, y, 208)), style.light, 400, 220, bake_only=y > 0)
    light("room", at((end - 736, 0, 208)), style.light, 480, 200, bake_only=True)
    light("stub", at((480, -96, 144)), style.light, 192, 120, bake_only=True)

    facing = 180 if turned else 0
    start = (end - ROOM + 128, 0)
    side.spawn = at((*start, 32))
    side.spawn_angle = facing
    side.poses = [
        ("start", at((*start, 0)), facing),
        ("at the way in", at((end - 128, 0, 0)), facing),
        # As a crossing into this map arrives: facing the door to its room.
        ("arrival", (0, 0, 0), facing + 180),
    ]
    return side


def generate(names, box_brush, light_entity):
    """Both sides of the pair. `names` are the maps' catalog ids, A then B;
    `box_brush` and `light_entity` are gen_stress_map's emitters."""
    return [build_side(style, target, box_brush, light_entity)
            for style, target in zip(STYLES, reversed(names))]
