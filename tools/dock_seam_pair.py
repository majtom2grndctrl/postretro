"""Two small maps joined by the dock a moving platform rides into
(`--preset dock-seam`).
Governing doc: `content/dev/maps/dock-seam.README.md`.

* The seam is a small dock with a door at each end and a platform on its floor.
  It stands in one solid block, the same at the same coordinates in both maps,
  doors and platform too. In B the platform only ever waits.
* Map A's side is a tall shaft that turns twice round a pillar. The platform runs
  from the dock at its head down to a landing on its floor, and back.
* The platform starts each map at the dock, under whoever arrives there. In A a
  player who starts the level calls it down as they set out.
* A console at the landing sends it up. Docked, it shuts the shaft's door behind
  it. In B the other door opens for whoever arrives, and at a touch later.
* Behind the door a map does not use is a small closed stub, never seen on a
  crossing.

The maps' script works the doors and the platform. Both maps are laid out here
west of the seam, facing east; B is then turned half round. Everything is in map
units, Quake axes, Z up, with no randomness.
"""

from dataclasses import dataclass

from stress_seam_pair import (Side, add_light, add_seam_space, add_solids, brush_entity,
                              mover_entities, path_mover_entities, shell, turned_box,
                              turned_point)

# --- The seam block: identical in both maps ---------------------------------
SEAM_NAME = "dock_seam"
FOOT = -416                    # the shaft's floor; the dock's is at 0
BLOCK = (-160, -144, FOOT - 64, 160, 144, 320)
CHAMBER = (-96, -72, 0, 96, 72, 160)
DOOR_H = 128
DOORS = ((-160, -64, 0, -96, 64, DOOR_H), (96, -64, 0, 160, 64, DOOR_H))
DOOR_NAMES = ("dock_door_west", "dock_door_east")
# The west door waits for the script; the east one shuts itself.
DOOR_KEYS = ((("auto_close_ms", "0"), ("block_policy", "displace")),
             (("auto_close_ms", "1500"), ("block_policy", "reverse")))

PLATFORM_NAME = "dock_ride"
PLATFORM = (-80, -56, 2, 80, 56, 16)
PLATFORM_SPEED = 6             # m/s
# Offsets from the dock. The last leg runs level, so the platform meets nobody
# from above at the landing.
RIDE = (("dock", (0, 0, 0)), ("head", (-352, 0, 0)), ("turn", (-352, -384, -128)),
        ("foot", (-816, -384, FOOT)), ("landing", (-816, 0, FOOT)))
RIDE_LIGHT_POSES = 16          # the most the build places by itself, one each 2.9 m

SEAM_LIGHT = ((0, 0, 144), (235, 235, 225), 256, 200)

_CY = "cyberpunk/"
SEAM_TEX = (_CY + "metal_cladding_dark", _CY + "concrete_floor_corridor",
            _CY + "concrete_ceiling_services")
DOOR_TEX = _CY + "metal_hvac_corrugated"
PLATFORM_TEX = _CY + "metal_duct_lagged"

# --- One side, as map A lays it out: west of the seam, facing east ----------
STUB = (BLOCK[3], -160, 0, BLOCK[3] + 256, 160, 192)

# The shaft's three arms, from the dock to the landing.
SHAFT_ROOF = 256
SHAFT_DOCK = (-544, -512, FOOT, BLOCK[0], 128, SHAFT_ROOF)
SHAFT_TURN = (-672, -512, FOOT, -544, -256, SHAFT_ROOF)
SHAFT_LANDING = (-960, -512, FOOT, -672, 128, SHAFT_ROOF)
A_SPACES = {
    "start": (-1632, 288, FOOT, -1184, 640, FOOT + 192),
    "way out": (-1472, 128, FOOT, -1344, 288, FOOT + 144),
    "pump room": (-1536, -256, FOOT, -1152, 128, FOOT + 192),
    "approach": (-1152, -64, FOOT, -960, 64, FOOT + 144),
    "shaft landing": SHAFT_LANDING,
    "shaft turn": SHAFT_TURN,
    "shaft dock": SHAFT_DOCK,
}
B_SPACES = {
    "start": (-1376, -384, 0, -960, 64, 208),
    "way out": (-960, -256, 0, -800, -128, 144),
    "hall": (-800, -320, 0, BLOCK[0], 192, 240),
}
# Pipes across the shaft, clear over a rider's head.
SHAFT_BEAMS = ((-544, -216, 128, BLOCK[0], -184, 160), (-624, -512, -48, -592, -256, -16),
               (-960, -256, 32, -672, -224, 64))
PUMPS = ((-1344, -96, FOOT, -1248, 0, FOOT + 160), (-1536, -112, FOOT, -1440, -32, FOOT + 96))
HALL_WALLS = ((-608, -128, 0, -560, 192, 160), (-400, -320, 0, -352, 16, 160))

# The landing's console, on the wall beside the platform, in reach from its middle.
CONSOLE = (-832, 120, FOOT + 32, -800, 128, FOOT + 64)
CONSOLE_REACH = 128
CONSOLE_TEX = _CY + "metal_status_panel"

ROOM_REACH = 96                # B's door trigger, from the door's faces
CHAMBER_REACH = 40
LAMP_TAG = "dock_lamp"         # the lamps the script colours

LIGHTMAP_DENSITY = "0.04"


@dataclass(frozen=True)
class Style:
    """What tells one side from the other. Textures are (wall, floor, ceiling)."""
    suffix: str
    turned: bool
    ride: bool                 # the shaft the platform runs in, or a plain hall
    script: str
    on_arrive: str             # the script's reaction for an arriving player
    spaces: dict
    solids: tuple
    textures: tuple
    solid_tex: str
    light: tuple
    accent: tuple
    lamps: tuple               # `(space, point, falloff, intensity, accented)`


STYLES = (
    Style("a", False, True, "../scripts/dock-seam.ts", "dock.rideDown", A_SPACES,
          SHAFT_BEAMS + PUMPS,
          (_CY + "concrete_canal_wall", _CY + "concrete_roof_membrane",
           _CY + "metal_cladding_dark"),
          _CY + "metal_pipe_wall", (120, 190, 255), (255, 160, 70),
          (("shaft", (-420, 64, 208), 256, 220, False),
           ("shaft", (-248, -224, 208), 192, 400, False),
           ("shaft", (-296, 96, 224), 168, 400, False),
           ("shaft", (-816, -448, 192), 480, 260, False),
           ("shaft", (-448, -432, 192), 336, 220, False),
           ("shaft", (-352, -448, -240), 384, 220, False),
           ("shaft", (-352, 48, -320), 304, 180, True),
           ("shaft", (-608, -464, -288), 320, 180, True),
           ("shaft", (-816, 64, 128), 448, 220, False),
           ("shaft", (-816, 96, -272), 320, 240, True),
           ("approach", (-1056, 0, FOOT + 120), 224, 110, True),
           ("pump room", (-1216, -192, FOOT + 160), 336, 180, False),
           ("pump room", (-1408, 48, FOOT + 160), 304, 160, True),
           ("start", (-1408, 464, FOOT + 160), 400, 200, False))),
    Style("b", True, False, "../scripts/dock-seam.luau", "dock.openAhead", B_SPACES,
          HALL_WALLS,
          (_CY + "concrete_stairwell_wall", _CY + "concrete_paving_quay",
           _CY + "concrete_ceiling_services"),
          _CY + "metal_meter_bank", (255, 190, 120), (255, 90, 140),
          (("hall", (-688, -64, 200), 448, 220, False),
           ("hall", (-464, 96, 200), 288, 200, False),
           ("hall", (-272, -256, 176), 176, 180, True),
           ("hall", (-304, -130, 96), 152, 220, False),
           ("way out", (-880, -192, 120), 208, 110, True),
           ("start", (-1168, -160, 176), 400, 220, False))),
)


def worldspawn(style):
    return (("_lightmap_density", LIGHTMAP_DENSITY), ("data_script", style.script))


def add_dock(side, style, target, box_brush, light_entity):
    """All that stands in the seam: the same in both maps but for the seam's
    `target` and `on_arrive`, and where the platform can go."""
    add_seam_space(side, SEAM_NAME, target, BLOCK, (CHAMBER, *DOORS), box_brush, SEAM_TEX,
                   (("on_arrive", style.on_arrive),))
    for name, box, keys in zip(DOOR_NAMES, DOORS, DOOR_KEYS):
        side.entities += mover_entities(
            name, box, DOOR_H, DOOR_TEX, box_brush,
            [("speed", "4"), ("move_mode", "once"), ("start_on_spawn", "0"), *keys,
             ("_tags", name)])
    side.entities += path_mover_entities(
        PLATFORM_NAME, PLATFORM, RIDE if style.ride else RIDE[:2], PLATFORM_TEX, box_brush,
        [("speed", str(PLATFORM_SPEED)), ("move_mode", "once"), ("start_on_spawn", "0"),
         ("auto_close_ms", "0"), ("block_policy", "displace"), ("close_event", "dock.docked"),
         ("light_poses", str(RIDE_LIGHT_POSES)), ("_tags", PLATFORM_NAME)])
    point, color, falloff, intensity = SEAM_LIGHT
    add_light(side, light_entity, "seam", point, color, falloff, intensity)


def add_controls(side, style, box_brush):
    """How a player works the ride in A, and the door to the hall in B."""
    if style.ride:
        side.entities.append(brush_entity(
            [("classname", "trigger_volume"), ("activation", "touch"), ("on_fire", "dock.call"),
             ("fire_mode", "once")], style.spaces["start"], DOOR_TEX, box_brush))
        side.entities.append(brush_entity(
            [("classname", "switch"), ("use_reach", str(CONSOLE_REACH)), ("on_fire", "dock.ride"),
             ("fire_mode", "multiple"), ("rearm_ms", "2000")], CONSOLE, CONSOLE_TEX, box_brush))
        return
    door = DOORS[0]
    reach = (door[0] - ROOM_REACH, door[1], 0, door[3] + CHAMBER_REACH, door[4], DOOR_H)
    side.entities.append(brush_entity(
        [("classname", "trigger_volume"), ("activation", "touch"),
         ("target_tag", DOOR_NAMES[style.turned]), ("command", "start"),
         ("fire_mode", "multiple"), ("rearm_ms", "500")],
        turned_box(reach, style.turned), DOOR_TEX, box_brush))


def build_side(style, target, box_brush, light_entity):
    side = Side(style.suffix)
    turned = style.turned
    add_dock(side, style, target, box_brush, light_entity)
    add_controls(side, style, box_brush)

    # Everything else, laid out as map A and turned for map B.
    spaces = {**style.spaces, "stub": STUB}
    side.spaces = {name: turned_box(box, turned) for name, box in spaces.items()}
    add_solids(side, shell(list(side.spaces.values()),
                           keep_out=(BLOCK[0], BLOCK[1], BLOCK[3], BLOCK[4])),
               style.textures, box_brush)
    add_solids(side, [turned_box(b, turned) for b in style.solids],
               (style.solid_tex,) * 3, box_brush)

    def at(point):
        return turned_point(point, turned)

    # None of these reaches the seam. The first two are the ones a script can find:
    # the maps' script colours them by the count the pair shares.
    for n, (space, point, falloff, intensity, accented) in enumerate(style.lamps):
        add_light(side, light_entity, space, at(point),
                  style.accent if accented else style.light, falloff, intensity,
                  bake_only=n > 1)
        if n <= 1:
            side.entities[-1].insert(-1, f'"_tags" "{LAMP_TAG}"')
    add_light(side, light_entity, "stub", at((BLOCK[3] + 192, -96, 144)), style.light, 176, 120,
              bake_only=True)

    facing = 180 if turned else 0
    x0, y0, z0, x1, y1, _ = style.spaces["start"]
    start = ((x0 + x1) // 2, (y0 + y1) // 2, z0)
    start_facing = facing if turned else 270
    side.spawn = at((*start[:2], z0 + 32))
    side.spawn_angle = start_facing
    side.poses = [("start", at(start), start_facing)]
    deck = PLATFORM[5]
    if style.ride:
        landing = RIDE[-1][1]
        side.poses += [
            ("landing", (landing[0] - 112, landing[1], FOOT), 270),
            ("ride's end", (-352, 0, deck), 0),
        ]
    else:
        side.poses.append(("at the way in", at((BLOCK[0] - 128, 0, 0)), facing))
    # As a crossing into this map arrives: facing the door to its rooms.
    side.poses.append(("arrival", (0, 0, deck), facing + 180))
    return side


def generate(names, box_brush, light_entity):
    """Both sides of the pair. `names` are the maps' catalog ids, A then B;
    `box_brush` and `light_entity` are gen_stress_map's emitters."""
    return [build_side(style, target, box_brush, light_entity)
            for style, target in zip(STYLES, reversed(names))]
