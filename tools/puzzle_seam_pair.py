"""Two small maps joined by a jumping puzzle that is one open seamless seam
(`--preset puzzle-seam`).
Governing doc: `content/dev/maps/puzzle-seam.README.md`.

* The seam is the whole way through: a hallway, a bend, a room of ledges over a
  pit, a bend, a hallway. It has no door. It stands in one solid block, the same
  at the same coordinates in both maps.
* Two fins split the room into an S. Neither mouth shows from past the middle of
  the first jump, so the maps may change while a player is in the air.
* The ledges are fixed. The pit is too deep to jump out of and harms nobody. One
  flight of steps leads up from it to the first ledge.
* Each map has its own rooms before its mouth, with a speed bump by the mouth: in
  A a low wall to hop, in B a deck to climb over.
* Past the far mouth stands a small closed stub with a shut door painted on it. A
  player who turns back after the maps changed comes out there: once they have
  left the seam, going in again leads back.

Both maps are laid out here west of the seam, facing east; B is then turned half
round. Everything is in map units, Quake axes, Z up, with no randomness.
"""

from dataclasses import dataclass

from stress_seam_pair import (Side, add_light, add_seam_space, add_solids, shell, turned_box,
                              turned_point)

# --- The seam block: identical in both maps ---------------------------------
SEAM_NAME = "puzzle_seam"
BLOCK = (-608, -384, -224, 608, 384, 320)
PIT = -160                     # the pit's floor; the ledges and hallways are near 0
ROOF = 256
HALL_H = 128
MOUTH_WEST = (-608, 192, 0, -416, 320, HALL_H)
NOOK_WEST = (-416, 192, 0, -256, 320, ROOF)
MOUTH_EAST = (416, -320, 0, 608, -192, HALL_H)
NOOK_EAST = (256, -320, 0, 416, -192, ROOF)
# The pit in walking order from the west, less the two fins between its parts.
PIT_WEST = (-416, -320, PIT, -256, 192, ROOF)
GAP_WEST = (-256, -320, PIT, -192, -128, ROOF)
PIT_MIDDLE = (-192, -320, PIT, 192, 320, ROOF)
GAP_EAST = (192, 128, PIT, 256, 320, ROOF)
PIT_EAST = (256, -192, PIT, 416, 320, ROOF)
OPENS = (MOUTH_WEST, NOOK_WEST, PIT_WEST, GAP_WEST, PIT_MIDDLE, GAP_EAST, PIT_EAST, NOOK_EAST,
         MOUTH_EAST)

# What a player stands on, in order from the west: each ledge's brushes. The first
# and last run along a wall and turn a corner.
LEDGES = (
    ((-416, -320, -32, -336, 40, 0), (-336, -320, -32, -272, -208, 0)),
    ((-112, -320, -16, 16, -192, 16),),
    ((-64, -64, 0, 64, 64, 32),),
    ((-16, 192, -16, 112, 320, 16),),
    ((336, -40, -32, 416, 320, 0), (272, 208, -32, 336, 320, 0)),
)
# The way back up: steps against the west fin, up to the end of the first ledge.
RISER = 16                     # under the 0.5 m a player steps up
TREAD = 24
STEPS_X = (-336, -256)
STEPS_Y0 = -200

# Eyes in these see neither mouth.
BLIND = ((-416, -320, PIT, -256, 80, ROOF), GAP_WEST, PIT_MIDDLE, GAP_EAST,
         (256, -80, PIT, 416, 320, ROOF))

# `(point, colour, falloff, intensity)`.
_LAMP, _PIT_GLOW = (225, 235, 235), (255, 90, 50)
SEAM_LIGHTS = (
    ((-512, 256, 104), _LAMP, 256, 140),
    ((-336, 96, 208), _LAMP, 384, 200),
    ((-32, -176, 208), _LAMP, 384, 200),
    ((32, 176, 208), _LAMP, 384, 200),
    ((336, -96, 208), _LAMP, 384, 200),
    ((512, -256, 104), _LAMP, 256, 140),
    ((-128, 64, -104), _PIT_GLOW, 288, 180),
    ((128, -64, -104), _PIT_GLOW, 288, 180),
    ((-360, -268, -88), _PIT_GLOW, 288, 220),  # at the foot of the way back up
)

_CY = "cyberpunk/"
SEAM_TEX = (_CY + "concrete_canal_wall", _CY + "concrete_paving_quay",
            _CY + "concrete_ceiling_services")
LEDGE_TEX = (_CY + "metal_hvac_corrugated",) * 3

# --- One side, as map A lays it out: west of the seam, facing east ----------
STUB = (BLOCK[3], -384, 0, BLOCK[3] + 320, -128, 192)
STUB_DOOR = (STUB[3] - 8, MOUTH_EAST[1], 0, STUB[3], MOUTH_EAST[4], HALL_H)
DOOR_TEX = _CY + "metal_door_bulkhead"
A_SPACES = {
    "start": (-1760, 256, 0, -1280, 608, 192),
    "way out": (-1568, 96, 0, -1440, 256, 144),
    "gallery": (-1664, -416, 0, -1344, 96, 208),
    "passage": (-1344, -32, 0, -1184, 96, 144),
    "bay": (-1184, -64, 0, BLOCK[0], 448, 224),
}
B_SPACES = {
    "start": (-1824, -352, 0, -1376, 64, 224),
    "way out": (-1696, 64, 0, -1568, 224, 144),
    "gallery": (-1760, 224, 0, -1280, 576, 208),
    "passage": (-1280, 416, 0, -1120, 544, 144),
    "bay": (-1120, 0, 0, BLOCK[0], 576, 288),
}
# Too high to step over, and an easy hop.
HOP_WALL = (-928, -64, 0, -896, 448, 40)
DECK = (-928, 0, 0, -800, 576, 72)
DECK_RISER, DECK_TREAD = 12, 28
DECK_STEPS = ((64, 224), (352, 512))           # the seam's side, then the far side

LIGHTMAP_DENSITY = "0.04"
WORLDSPAWN = (("_lightmap_density", LIGHTMAP_DENSITY),)


@dataclass(frozen=True)
class Style:
    """What tells one side from the other. Textures are (wall, floor, ceiling)."""
    suffix: str
    turned: bool
    spaces: dict
    bump: str                  # "hop" or "deck"
    textures: tuple
    bump_tex: str
    light: tuple
    accent: tuple
    lamps: tuple               # `(space, point, falloff, intensity, accented)`


STYLES = (
    Style("a", False, A_SPACES, "hop",
          (_CY + "concrete_parapet", _CY + "concrete_floor_corridor",
           _CY + "concrete_ceiling_services"),
          _CY + "metal_pipe_wall", (120, 200, 255), (90, 255, 200),
          (("bay", (-1040, 192, 176), 384, 220, False),
           ("bay", (-800, 0, 176), 256, 180, False),
           ("bay", (-752, 400, 176), 160, 160, True),
           ("passage", (-1264, 32, 120), 208, 110, True),
           ("gallery", (-1504, -240, 168), 352, 200, False),
           ("gallery", (-1440, 0, 168), 256, 140, True),
           ("start", (-1520, 432, 160), 400, 200, False))),
    Style("b", True, B_SPACES, "deck",
          (_CY + "wood_shopfront_boards", _CY + "concrete_roof_membrane",
           _CY + "metal_cladding_dark"),
          _CY + "metal_cladding_dark", (255, 180, 100), (255, 80, 150),
          (("bay", (-1040, 448, 240), 400, 240, False),
           ("bay", (-1024, 96, 240), 384, 200, True),
           ("bay", (-720, 512, 184), 224, 280, False),
           ("bay", (-720, 48, 184), 184, 280, False),
           ("bay", (-756, 288, 88), 144, 240, False),
           ("passage", (-1200, 480, 120), 208, 110, True),
           ("gallery", (-1520, 400, 168), 384, 200, False),
           ("start", (-1600, -144, 176), 400, 220, False))),
)


def step_solids():
    """The flight up from the pit, each step solid down to the pit's floor."""
    x0, x1 = STEPS_X
    return [(x0, STEPS_Y0 + n * TREAD, PIT, x1, STEPS_Y0 + (n + 1) * TREAD,
             PIT + (n + 1) * RISER) for n in range(-PIT // RISER)]


def seam_fittings():
    """The ledges and steps that stand in the seam's open space."""
    return [box for ledge in LEDGES for box in ledge] + step_solids()


def bump_solids(style):
    """The speed bump before the mouth."""
    if style.bump == "hop":
        return [HOP_WALL]
    solids = [DECK]
    (near_y0, near_y1), (far_y0, far_y1) = DECK_STEPS
    for n in range(DECK[5] // DECK_RISER - 1):  # the last riser lands on the deck
        top = DECK[5] - DECK_RISER * (n + 1)
        near, far = DECK[3] + n * DECK_TREAD, DECK[0] - n * DECK_TREAD
        solids.append((near, near_y0, 0, near + DECK_TREAD, near_y1, top))
        solids.append((far - DECK_TREAD, far_y0, 0, far, far_y1, top))
    return solids


def build_side(style, target, box_brush, light_entity):
    side = Side(style.suffix)
    turned = style.turned

    def at(point):
        return turned_point(point, turned)

    add_seam_space(side, SEAM_NAME, target, BLOCK, OPENS, box_brush, SEAM_TEX)
    add_solids(side, seam_fittings(), LEDGE_TEX, box_brush)
    side.seam_brush_count = len(side.boxes)
    for point, color, falloff, intensity in SEAM_LIGHTS:
        add_light(side, light_entity, "seam", point, color, falloff, intensity, bake_only=True)

    # Everything else, laid out as map A and turned for map B.
    spaces = {**style.spaces, "stub": STUB}
    side.spaces = {name: turned_box(box, turned) for name, box in spaces.items()}
    add_solids(side, shell(list(side.spaces.values()),
                           keep_out=(BLOCK[0], BLOCK[1], BLOCK[3], BLOCK[4])),
               style.textures, box_brush)
    add_solids(side, [turned_box(b, turned) for b in bump_solids(style)],
               (style.bump_tex,) * 3, box_brush)

    add_solids(side, [turned_box(STUB_DOOR, turned)], (DOOR_TEX,) * 3, box_brush)

    # None of these reaches the seam.
    for n, (space, point, falloff, intensity, accented) in enumerate(style.lamps):
        add_light(side, light_entity, space, at(point),
                  style.accent if accented else style.light, falloff, intensity,
                  bake_only=n > 1)
    add_light(side, light_entity, "stub", at((BLOCK[3] + 224, -256, 144)), style.light, 192, 120,
              bake_only=True)

    facing = 180 if turned else 0
    x0, y0, _, x1, y1, _ = style.spaces["start"]
    start = ((x0 + x1) // 2, (y0 + y1) // 2)
    start_facing = facing + (90 if turned else 270)
    side.spawn = at((*start, 32))
    side.spawn_angle = start_facing % 360
    first = LEDGES[0][0]
    side.poses = [
        ("start", at((*start, 0)), start_facing),
        ("speed bump", at((-1056, 256, 0)), facing),
        ("mouth", at((BLOCK[0] - 64, 256, 0)), facing),
        ("first jump", (-336, 216, 0), 270),
        ("first ledge", (-376, first[4] - 24, 0), 270),
        ("middle", (0, 0, LEDGES[2][0][5]), 90),
        ("pit", (-100, 100, PIT), 225),
    ]
    return side


def generate(names, box_brush, light_entity):
    """Both sides of the pair. `names` are the maps' catalog ids, A then B;
    `box_brush` and `light_entity` are gen_stress_map's emitters."""
    return [build_side(style, target, box_brush, light_entity)
            for style, target in zip(STYLES, reversed(names))]
