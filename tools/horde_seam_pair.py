"""Two maps joined by one open seamless seam, with a horde behind it
(`--preset horde-seam`).
Governing doc: `content/dev/maps/horde-seam.README.md`.

The swap's cost here is entity count: map B places every NPC, map A none. It
also carries the lighting a real combat space changes in play: flickering and
pulsing lights in the seam, a lift by the near mouth and a light that casts its
shadow. The seam has no door, so its shape alone hides what lies past it:

* The seam is a Z of hallway inside one solid block, the same code at the same
  coordinates in both maps. From the middle of its long leg neither mouth shows.
* The approach room before the near mouth holds the speed bump: in A two cover
  walls to weave between, in B a deck to climb over.
* Past it, square rooms join in a snake, so a room's place in the line is also
  its place by walking distance. A has a few, empty; B has many, full of NPCs.
* Past the far mouth stands a small closed stub, never seen on a crossing.

Both maps are laid out here west of the seam, facing east; B is then turned half
round. Everything is in map units, Quake axes, Z up, with no randomness.
"""

import math
from dataclasses import dataclass

from stress_seam_pair import (_C, T, UNIT_M, Side, add_light, add_seam, add_solids,
                              mover_entities, shell, turned_box, turned_point)

# --- The seam block: identical in both maps ---------------------------------
SEAM_NAME = "horde_seam"
BLOCK = (-448, -448, -64, 448, 448, 384)
HALL_H = 160                   # hallway clear height
# Plan rects of the hallway, west mouth to east mouth.
HALLWAY = (
    (-448, 256, -64, 384),
    (-64, -384, 64, 384),
    (64, -384, 448, -256),
)
# The part of the long leg that sees neither mouth, wall to wall.
BLIND = (-64, -160, 64, 160)
HALLWAY_LIGHTS = ((-320, 320), (0, 256), (0, 0), (0, -256), (320, -320))
HALLWAY_LIGHT_Z = 112
HALLWAY_FALLOFF = 288
# `(x, y, keys)` of the lights that change in play. They stand in the blind part
# of the long leg and animate the same way in both maps.
HALLWAY_ANIMATED = ((0, 128, {"style": 1}), (0, -128, {"animate": "kvp"}))

# --- One side, as map A lays it out: west of the seam, facing east ----------
STUB = (448, -448, 0, 832, -192, 192)        # past the far mouth
ROOM_H = 256
APPROACH = (-1472, -320, 0, -448, 448, ROOM_H)
APPROACH_DOOR = (-1472 - T, 192, 0, -1472, 384, 160)
START = (-1472, 512, 0, -1024, 896, 192)     # B's start, off the approach room
START_DOOR = (-1408, 448, 0, -1216, 512, 160)

WALL_H = 160                   # too high to vault
COVER_WALLS = ((-752, -320, 0, -704, 256, WALL_H), (-1216, -128, 0, -1168, 448, WALL_H))

# A lift against the approach's north wall, in view through the near mouth.
LIFT = (-672, 352, 0, -576, 448, 32)
LIFT_TRAVEL = 96
# The compiler gives a moving body's shadow to a steady runtime light of 4 m
# reach or more and at least half the brightest such light's intensity. This one
# stands over the lift and the near NPCs, and stops short of the seam.
LIFT_LIGHT = (-832, 352, 224)
LIFT_LIGHT_FALLOFF = 352

DECK = (-1152, -320, 0, -768, 448, 120)
DECK_STEPS_Y = (-320, -160)
RISER = 12                     # well under the 0.5 m an NPC or player steps up
TREAD = 28

# The snake of rooms, column by column away from the seam.
ROOM = 832                     # inside edge
PITCH = ROOM + T
ROOMS_X1 = APPROACH_DOOR[0]
ROOMS_Y0 = -384
DOOR_W = 192
DOOR_OFF = 240                 # doors stand off centre, on alternating sides
DOOR_H = 160
PILLAR = 128

# NPC places in a room: a 5 x 5 grid less the two pillars.
SLOT = 144
SLOT_MARGIN = 128
SLOTS = 5
PILLAR_SLOTS = ((1, 3), (3, 1))
LIGHT_SLOTS = ((1, 1), (3, 3))
NPC_Z = 16
# An NPC's idle patrol goes 6 m along each axis from its place. None may start
# close enough to the seam to walk into it.
PATROL_M = 6.0 * math.sqrt(2)
APPROACH_NPCS = ((-960, -32, DECK[5]), (-960, 96, DECK[5]), (-960, 224, DECK[5]),
                 (-960, 352, DECK[5]), (-1312, 0, 0), (-1312, 128, 0))

LIGHTMAP_DENSITY = "0.04"
WORLDSPAWN = (("_lightmap_density", LIGHTMAP_DENSITY),)
# Metres. At the generator's 1 m a deck step is lost between two cells.
NAV_CELL_SIZE = "0.5"


@dataclass(frozen=True)
class Style:
    """What tells one side from the other. Textures are (wall, floor, ceiling)."""
    suffix: str
    turned: bool
    grid: tuple                # the snake's columns and rows
    horde: bool                # NPCs, and a start of its own off the approach
    bump: str                  # "walls" or "deck"
    textures: tuple
    bump_tex: str
    light: tuple


STYLES = (
    Style("a", False, (2, 2), False, "walls",
          (_C + "concrete_stone_025", _C + "concrete_pavement_036", _C + "concrete_stone_025"),
          _C + "wood_bark_047", (190, 215, 255)),
    Style("b", True, (4, 3), True, "deck",
          (_C + "concrete_stone_033", _C + "concrete_pavement_040", _C + "concrete_stone_033"),
          _C + "concrete_stone_029", (255, 215, 170)),
)


def rooms(grid):
    """The snake's rooms, nearest the seam first."""
    columns, rows = grid
    boxes = []
    for c in range(columns):
        x1 = ROOMS_X1 - c * PITCH
        for r in range(rows) if c % 2 == 0 else reversed(range(rows)):
            y0 = ROOMS_Y0 + r * PITCH
            boxes.append((x1 - ROOM, y0, 0, x1, y0 + ROOM, ROOM_H))
    return boxes


def middle(box):
    return ((box[0] + box[3]) // 2, (box[1] + box[4]) // 2)


def room_doors(boxes):
    """The way into each room, in the same order. No two doors of one room face
    each other, so a straight line crosses few rooms."""
    doors, side = [APPROACH_DOOR], -1
    for a, b in zip(boxes, boxes[1:]):
        half = DOOR_W // 2
        cx, cy = middle(a)
        if a[0] == b[0]:       # the next room of the same column
            x = cx + side * DOOR_OFF
            side = -side
            y0 = min(a[4], b[4])
            doors.append((x - half, y0, 0, x + half, y0 + T, DOOR_H))
        else:                  # the next column, away from the way in
            y = cy + (DOOR_OFF if doors[-1][1] < cy else -DOOR_OFF)
            doors.append((b[3], y - half, 0, a[0], y + half, DOOR_H))
    return doors


def side_spaces(style):
    """Every open space of a side outside the seam block, by name."""
    spaces = {"approach": APPROACH, "stub": STUB}
    boxes = rooms(style.grid)
    for k, (box, door) in enumerate(zip(boxes, room_doors(boxes))):
        spaces[f"room{k}"] = box
        spaces[f"door{k}"] = door
    if style.horde:
        spaces.update(start=START, start_door=START_DOOR)
    return spaces


def slot_point(box, i, j):
    return (box[0] + SLOT_MARGIN + i * SLOT, box[1] + SLOT_MARGIN + j * SLOT)


def pillars(box):
    half = PILLAR // 2
    return [(x - half, y - half, box[2], x + half, y + half, box[5])
            for x, y in (slot_point(box, i, j) for i, j in PILLAR_SLOTS)]


def deck_solids():
    """A deck from wall to wall, with steps up to it on both sides."""
    solids = [DECK]
    y0, y1 = DECK_STEPS_Y
    count = DECK[5] // RISER - 1           # the last riser lands on the deck
    for n in range(count):
        top = DECK[5] - RISER * (n + 1)
        near, far = DECK[3] + n * TREAD, DECK[0] - n * TREAD
        solids.append((near, y0, 0, near + TREAD, y1, top))
        solids.append((far - TREAD, y0, 0, far, y1, top))
    return solids


def horde_places(style):
    """`(room, floor point)` of every NPC, nearest room first; the approach is
    room -1. The first room holds half its places, the rest all of theirs."""
    if not style.horde:
        return []
    places = [(-1, point) for point in APPROACH_NPCS]
    for k, box in enumerate(rooms(style.grid)):
        for i in range(SLOTS):
            for j in range(SLOTS):
                if (i, j) in PILLAR_SLOTS or (k == 0 and (i + j) % 2):
                    continue
                places.append((k, (*slot_point(box, i, j), 0)))
    return places


def build_side(style, target, box_brush, light_entity, enemy_entity):
    side = Side(style.suffix)
    turned = style.turned

    def at(point):
        return turned_point(point, turned)

    def light(kind, point, falloff, intensity, **keys):
        add_light(side, light_entity, kind, at(point), style.light, falloff, intensity, **keys)

    add_seam(side, SEAM_NAME, target, BLOCK, HALLWAY, HALL_H, box_brush)
    for x, y in HALLWAY_LIGHTS:
        add_light(side, light_entity, "seam", (x, y, HALLWAY_LIGHT_Z), (235, 235, 225),
                  HALLWAY_FALLOFF, 160, bake_only=True)
    for x, y, keys in HALLWAY_ANIMATED:
        add_light(side, light_entity, "flicker", (x, y, HALLWAY_LIGHT_Z), (255, 180, 110),
                  HALLWAY_FALLOFF, 140, **keys)

    side.spaces = {name: turned_box(box, turned) for name, box in side_spaces(style).items()}
    add_solids(side, shell(list(side.spaces.values()),
                           keep_out=(BLOCK[0], BLOCK[1], BLOCK[3], BLOCK[4])),
               style.textures, box_brush)
    boxes = rooms(style.grid)
    bump = COVER_WALLS if style.bump == "walls" else deck_solids()
    add_solids(side, [turned_box(b, turned) for b in bump], (style.bump_tex,) * 3, box_brush)
    add_solids(side, [turned_box(b, turned) for box in boxes for b in pillars(box)],
               (style.bump_tex,) * 3, box_brush)

    # Only two lights here cast moving shadows, this one and the lift's. Every
    # NPC such a light reaches is drawn each frame, seen or not, so the rooms'
    # lights are baked only, and the horde is not drawn from the seam.
    light("approach", (-1344, 64, 208), 480, 220)
    light("approach", (-960, 256, 208), 448, 200, bake_only=True)
    light("approach", (-960, -160, 208), 448, 200, bake_only=True)
    light("approach", (-584, -160, 208), 416, 180, bake_only=True)
    light("lift", LIFT_LIGHT, LIFT_LIGHT_FALLOFF, 220)
    light("stub", (736, -320, 144), 256, 140, bake_only=True)
    for box in boxes:
        for slot in LIGHT_SLOTS:
            light("room", (*slot_point(box, *slot), 200), 480, 220, bake_only=True)
    if style.horde:
        light("start", (*middle(START), 144), 320, 160, bake_only=True)

    side.entities += mover_entities(
        "horde_lift", turned_box(LIFT, turned), LIFT_TRAVEL, style.bump_tex, box_brush,
        [("speed", "1"), ("wait_ms", "1000"), ("move_mode", "ping_pong"),
         ("start_on_spawn", "1"), ("block_policy", "reverse")])

    facing = 180 if turned else 0
    for n, (_, (x, y, z)) in enumerate(horde_places(style)):
        side.entities.append(enemy_entity(at((x, y, z + NPC_Z)), n * 135 % 360))

    if style.horde:
        start, start_facing = middle(START), facing + 270
    else:
        start, start_facing = middle(boxes[-1]), facing + 90
    side.spawn = at((*start, 32))
    side.spawn_angle = start_facing % 360
    side.poses = [
        ("start", at((*start, 0)), start_facing),
        ("speed bump", at((-1408, 288, 0)), facing),
        ("seam mouth", at((-544, 320, 0)), facing),
        ("blind leg", (0, 0, 0), facing + 270),
        ("way out", at((-384, 320, 0)), facing + 180),
    ]
    if style.horde:
        door = room_doors(boxes)[len(boxes) // 2]
        side.poses.append(("mid horde", at((*middle(door), 0)), facing + 180))
    return side


def generate(names, box_brush, light_entity, enemy_entity):
    """Both sides of the pair. `names` are the maps' catalog ids, A then B; the
    rest are gen_stress_map's emitters."""
    return [build_side(style, target, box_brush, light_entity, enemy_entity)
            for style, target in zip(STYLES, reversed(names))]


# --- What the layout promises -----------------------------------------------

def walk_to_rooms_m(style):
    """The straight walk from the near mouth to each room's way in, door to
    door. The speed bump makes the first stretch longer."""
    at = (BLOCK[0], (HALLWAY[0][1] + HALLWAY[0][3]) / 2)
    total, walks = 0.0, []
    for door in room_doors(rooms(style.grid)):
        total += math.dist(at, middle(door)) * UNIT_M
        at = middle(door)
        walks.append(total)
    return walks


def npc_walks_m(style):
    """Each NPC's walk from the near mouth, in map order."""
    boxes = rooms(style.grid)
    doors, walks = room_doors(boxes), walk_to_rooms_m(style)
    mouth = (BLOCK[0], (HALLWAY[0][1] + HALLWAY[0][3]) / 2)
    return [math.dist(mouth, point[:2]) * UNIT_M if k < 0
            else walks[k] + math.dist(middle(doors[k]), point[:2]) * UNIT_M
            for k, point in horde_places(style)]
