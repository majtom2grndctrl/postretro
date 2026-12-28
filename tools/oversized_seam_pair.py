"""Two maps joined by a seamless seam far too big for its prefetch region
(`--preset oversized-seam`).
Governing doc: `content/dev/maps/oversized-seam.README.md`.

The pair is a designer's mistake, built on purpose. The seam is not a hallway
but a large lit hall, so the next level's settle set is thousands of SH probe
blocks, and the authored `level_seam_prefetch` brush starts the load a few steps
from the door:

* The hall stands in one solid block with a door at each end, emitted by the
  same code at the same coordinates in both maps: static lights that cast moving
  shadows, pulsing lights, a lift. With both doors shut the eye sees nothing
  past it.
* The approach room before the near door holds the speed bump: in A a cover
  wall, in B two pillars.
* Past the far door stands a small closed stub.

Both maps are laid out here west of the seam, facing east; B is then turned half
round. Everything is in map units, Quake axes, Z up, with no randomness.
"""

from dataclasses import dataclass

from stress_seam_pair import (_C, MAX_EXTENT, T, UNIT_M, Side, add_light, add_seam, add_solids,
                              brush_entity, mover_entities, shell, turned_box, turned_point)

# --- The seam block: identical in both maps ---------------------------------
SEAM_NAME = "oversized_seam"
BAY = 384                      # the hall is sized in bays; a light every other one
DEFAULT_BAYS = (10, 10)
MIN_BAYS = (4, 4)              # the doors and the lift need the room
HALL_Z = 800
DOOR_Y = BAY                   # the near door's middle; the far one mirrors it
DOOR_HALF = 96
DOOR_H = 160
LIFT = (480, 480, 0, 672, 672, 32)   # between the hall's columns of lights
LIFT_TRAVEL = 256

HALL_COLOR = (235, 235, 225)
PULSE_COLOR = (255, 180, 110)
HALL_Z_LIGHT = 256
HALL_FALLOFF = 512
FILL_Z = 640                   # bake-only lights under the roof
FILL_FALLOFF = 768
PULSE_Z = 200
PULSE_FALLOFF = 288
SPOT_Z = 384
# No key makes a static light cast moving shadows. The compiler picks each
# steady runtime point or spot light of 4 m reach or more and at least half the
# brightest one's intensity, so every hall light below shares one intensity.
CASTING_INTENSITY = 240

# --- One side, as map A lays it out: west of the seam, facing east ----------
PASSAGE = 192                  # from a door to the room behind it
ROOM = 896                     # the approach room's inside edge
STUB_EDGE = 384

# Coarse lightmaps: a short bake, and room for two of these hall-sized windows.
LIGHTMAP_DENSITY = "0.08"
WORLDSPAWN = (("_lightmap_density", LIGHTMAP_DENSITY), ("_sh_coarsen", "0"))


@dataclass(frozen=True)
class Style:
    """What tells one side from the other. Textures are (wall, floor, ceiling)."""
    suffix: str
    turned: bool
    bump: str                  # "wall" or "pillars"
    room_h: int                # the approach room's clear height
    textures: tuple
    bump_tex: str
    light: tuple


STYLES = (
    Style("a", False, "wall", 256,
          (_C + "concrete_stone_025", _C + "concrete_pavement_036", _C + "concrete_stone_025"),
          _C + "wood_bark_047", (190, 215, 255)),
    Style("b", True, "pillars", 320,
          (_C + "concrete_stone_033", _C + "concrete_pavement_040", _C + "concrete_stone_033"),
          _C + "concrete_stone_029", (255, 215, 170)),
)
DOOR_TEX = _C + "concrete_pavement_042"


def half_hall(bays):
    return bays[0] * BAY // 2, bays[1] * BAY // 2


def block(bays):
    hx, hy = half_hall(bays)
    return (-hx - T, -hy - T, -T, hx + T, hy + T, HALL_Z + T)


def door_boxes(bays):
    """The two doorways through the block's end walls, near (west) then far."""
    hx, _ = half_hall(bays)
    return ((-hx - T, DOOR_Y - DOOR_HALF, 0, -hx, DOOR_Y + DOOR_HALF, DOOR_H),
            (hx, -DOOR_Y - DOOR_HALF, 0, hx + T, -DOOR_Y + DOOR_HALF, DOOR_H))


def seam_rects(bays):
    """The block's open space as plan rects with their clear heights."""
    hx, hy = half_hall(bays)
    return ((-hx, -hy, hx, hy, HALL_Z),
            *((x0, y0, x1, y1, z1) for x0, y0, _, x1, y1, z1 in door_boxes(bays)))


def hall_bricks(bays):
    """The hall's volume in SH probe blocks: 4 x 4 x 4 probes at the compiler's
    1 m default spacing."""
    hx, hy = half_hall(bays)
    return 4 * hx * hy * HALL_Z * UNIT_M ** 3 / 4 ** 3


def check_bays(bays):
    """Raises ValueError for a hall the layout cannot hold."""
    nx, ny = bays
    if nx < MIN_BAYS[0] or ny < MIN_BAYS[1]:
        raise ValueError(f"the hall needs at least {MIN_BAYS[0]} x {MIN_BAYS[1]} bays "
                         f"(got {nx} x {ny})")
    hx, hy = half_hall(bays)
    if max(hx + T + PASSAGE + ROOM, hy) + T > MAX_EXTENT:
        raise ValueError(f"a {nx} x {ny} bay hall leaves the +/-{MAX_EXTENT} unit "
                         "coordinate bound")


def hall_lights(bays):
    """`(kind, point, color, falloff, intensity, keys)` of every light in the hall."""
    hx, hy = half_hall(bays)

    def grid(first, z):
        return [(-hx + BAY * i, -hy + BAY * j, z)
                for i in range(first, bays[0], 2) for j in range(first, bays[1], 2)]

    lights = [("hall", p, HALL_COLOR, HALL_FALLOFF, CASTING_INTENSITY, {})
              for p in grid(1, HALL_Z_LIGHT)]
    lights += [("fill", p, HALL_COLOR, FILL_FALLOFF, 200, {"bake_only": True})
               for p in grid(2, FILL_Z)]
    # Half pulse along a curve and half flicker; low enough to light the floor.
    lights += [("pulse", p, PULSE_COLOR, PULSE_FALLOFF, 260,
                {"animate": "kvp"} if n % 2 == 0 else {"style": 1})
               for n, p in enumerate(grid(2, PULSE_Z))]
    # Spots aimed down, inside each door and either side of the lift.
    lift_x = (LIFT[0] + LIFT[3]) // 2
    lights += [("spot", (x, y, SPOT_Z), HALL_COLOR, HALL_FALLOFF, CASTING_INTENSITY,
                {"spot": True})
               for x, y in ((-hx + BAY, DOOR_Y), (hx - BAY, -DOOR_Y),
                            (lift_x, DOOR_Y + BAY // 2), (lift_x, -DOOR_Y))]
    return lights


def side_spaces(style, bays):
    """Every open space of a side outside the seam block, by name."""
    edge = block(bays)[3]
    near, far = -edge - PASSAGE, edge + PASSAGE
    return {
        "vestibule": (near, DOOR_Y - DOOR_HALF, 0, -edge, DOOR_Y + DOOR_HALF, DOOR_H),
        "approach": (near - ROOM, DOOR_Y - ROOM // 2, 0, near, DOOR_Y + ROOM // 2, style.room_h),
        "passage": (edge, -DOOR_Y - DOOR_HALF, 0, far, -DOOR_Y + DOOR_HALF, DOOR_H),
        "stub": (far, -DOOR_Y - STUB_EDGE // 2, 0,
                 far + STUB_EDGE, -DOOR_Y + STUB_EDGE // 2, 192),
    }


def bump_solids(style, bays):
    """The speed bump between the start and the near door."""
    end = side_spaces(style, bays)["approach"][3]
    if style.bump == "wall":
        return [(end - 512, DOOR_Y - ROOM // 2, 0, end - 448, DOOR_Y + DOOR_HALF * 2, DOOR_H)]
    return [(end - 512, DOOR_Y - 64, 0, end - 384, DOOR_Y + 64, style.room_h),
            (end - 192, DOOR_Y - 320, 0, end - 64, DOOR_Y - 192, style.room_h)]


def prefetch_box(style, bays):
    """The authored prefetch region: a slab in the vestibule, so the next level
    starts loading only as the player reaches the door."""
    x0, y0, z0, _, y1, z1 = side_spaces(style, bays)["vestibule"]
    return (x0, y0, z0, x0 + 64, y1, z1)


def door_entities(name, box, box_brush):
    """A door that fills its doorway, shut at spawn, and the use trigger on both
    faces that opens it. Shut, it seals the portal for the blind check."""
    mover = mover_entities(
        name, box, DOOR_H, DOOR_TEX, box_brush,
        [("speed", "4"), ("move_mode", "once"), ("start_on_spawn", "0"),
         ("auto_close_ms", "2500"), ("block_policy", "reverse"), ("light_bounces", "0"),
         ("_tags", name)])
    reach = (box[0] - 64, box[1], box[2], box[3] + 64, box[4], box[5])
    trigger = brush_entity(
        [("classname", "trigger_volume"), ("activation", "use"), ("target_tag", name),
         ("command", "start"), ("fire_mode", "multiple"), ("rearm_ms", "3000")],
        reach, DOOR_TEX, box_brush)
    return mover + [trigger]


def build_side(style, target, bays, box_brush, light_entity):
    side = Side(style.suffix)
    turned = style.turned

    def at(point):
        return turned_point(point, turned)

    def light(kind, point, color, falloff, intensity, **keys):
        add_light(side, light_entity, kind, point, color, falloff, intensity, **keys)

    add_seam(side, SEAM_NAME, target, block(bays), seam_rects(bays), HALL_Z, box_brush)
    for name, box in zip(("seam_door_near", "seam_door_far"), door_boxes(bays)):
        side.entities += door_entities(name, box, box_brush)
    side.entities += mover_entities(
        "seam_lift", LIFT, LIFT_TRAVEL, DOOR_TEX, box_brush,
        [("speed", "1"), ("wait_ms", "1000"), ("move_mode", "ping_pong"),
         ("start_on_spawn", "1"), ("block_policy", "reverse"), ("light_bounces", "0")])
    for kind, point, color, falloff, intensity, keys in hall_lights(bays):
        light(kind, point, color, falloff, intensity, **keys)

    # Everything else, laid out as map A and turned for map B.
    spaces = side_spaces(style, bays)
    seam = block(bays)
    side.spaces = {name: turned_box(box, turned) for name, box in spaces.items()}
    add_solids(side, shell(list(side.spaces.values()),
                           keep_out=(seam[0], seam[1], seam[3], seam[4])),
               style.textures, box_brush)
    add_solids(side, [turned_box(b, turned) for b in bump_solids(style, bays)],
               (style.bump_tex,) * 3, box_brush)

    side.entities.append(brush_entity(
        [("classname", "level_seam_prefetch"), ("seam", SEAM_NAME)],
        turned_box(prefetch_box(style, bays), turned), DOOR_TEX, box_brush))

    # None of these reaches the block.
    end = spaces["approach"][3]
    light("approach", at((end - 320, DOOR_Y - 256, 208)), style.light, 448, 220)
    light("approach", at((end - 320, DOOR_Y + 256, 208)), style.light, 448, 200,
          bake_only=True)
    light("approach", at((end - 704, DOOR_Y, 208)), style.light, 480, 200, bake_only=True)
    far = spaces["stub"][0]
    light("stub", at((far + 288, -DOOR_Y - 128, 144)), style.light, 256, 140, bake_only=True)

    facing = 180 if turned else 0
    start = (spaces["approach"][0] + 160, DOOR_Y)
    side.spawn = at((*start, 32))
    side.spawn_angle = facing
    hx, _ = half_hall(bays)
    side.poses = [
        ("start", at((*start, 0)), facing),
        ("near door", at((-seam[3] - 96, DOOR_Y, 0)), facing),
        ("hall door", at((-hx + 256, DOOR_Y, 0)), facing),
        ("middle", (0, 0, 0), facing),
        ("lift", (0, DOOR_Y, 0), 0),
    ]
    return side


def generate(bays, names, box_brush, light_entity):
    """Both sides of the pair. `names` are the maps' catalog ids, A then B;
    `box_brush` and `light_entity` are gen_stress_map's emitters."""
    check_bays(bays)
    return [build_side(style, target, bays, box_brush, light_entity)
            for style, target in zip(STYLES, reversed(names))]
