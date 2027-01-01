"""Two small maps joined by a seamless airlock (`--preset airlock-seam`).
Governing doc: `content/dev/maps/airlock-seam.README.md`.

A chamber with a door at each end, few cells and few lights.

* The airlock stands in one solid block, the same brushes, lights and doors at
  the same coordinates in both maps. With both doors shut the eye sees nothing
  past it.
* Each map has its rooms off one door: A's to the west, B's to the east.
* In A the room before that door is a fight. A button opens the door, and a
  cover plate shuts the button in its booth until the last guard is dead. From
  inside the airlock the same door opens at a touch.
* In B the door opens at a touch from either side.
* Behind the other door is a small closed stub, never seen on a crossing.

The maps' script moves the plate, opens the door ahead of an arriving player and
works the lamps. Both maps are laid out here west of the seam, facing east; B is
then turned half round. Everything is in map units, Quake axes, Z up, with no
randomness.
"""

from dataclasses import dataclass

from stress_seam_pair import (_C, Side, add_light, add_seam_space, add_solids, brush_entity,
                              mover_entities, shell, turned_box, turned_point)

# --- The seam block: identical in both maps ---------------------------------
SEAM_NAME = "airlock_seam"
LANDMARK = "airlock_landmark"  # a destination at the chamber's floor, unturned
BLOCK = (-256, -192, -64, 256, 192, 320)
CHAMBER = (-192, -128, 0, 192, 128, 160)
DOOR_H = 128
# West then east, each filling its doorway through the block's end wall.
DOORS = ((-256, -64, 0, -192, 64, DOOR_H), (192, -64, 0, 256, 64, DOOR_H))
DOOR_NAMES = ("airlock_door_west", "airlock_door_east")
_CY = "cyberpunk/"
SEAM_TEX = (_CY + "metal_cladding_dark", _CY + "concrete_floor_corridor",
            _CY + "concrete_ceiling_services")
DOOR_TEX = _CY + "metal_door_bulkhead"
# How far a door's trigger reaches from its faces.
ROOM_REACH = 96
CHAMBER_REACH = 64
# Tagged for the script to drive while the seam waits.
LAMPS = ((-96, 0, 128), (96, 0, 128))
LAMP_FALLOFF = 256
LAMP_COLOR = (235, 235, 225)

# --- One side, as map A lays it out: west of the seam, facing east ----------
STUB = (256, -160, 0, 576, 160, 192)

# A's rooms, from its start to the fight.
FIGHT = (-1024, -320, 0, BLOCK[0], 320, 256)
FIGHT_WAY_IN = (-1216, -304, 0, -1024, -176, 144)
A_SPACES = {
    "start": (-1664, 272, 0, -1216, 656, 192),
    "stair hall": (-1504, 80, 0, -1376, 272, 144),
    "landing": (-1600, -304, 0, -1216, 80, 192),
    "way in": FIGHT_WAY_IN,
    "room": FIGHT,
}
# The next map starts to load as a player turns in to the fight.
PREFETCH = (FIGHT_WAY_IN, FIGHT)
SCREEN = (-848, -240, 0, -800, 160, 160)       # hides the airlock from the way in
LOW_COVERS = ((-608, -224, 0, -560, -96, 56), (-608, 64, 0, -560, 192, 56))
GUARD_TAG = "airlock_guard"
GUARDS = ((-688, 0), (-448, -208), (-448, 72))
NPC_Z = 16
# Keeps a guard out of the doorway: a living NPC in a seam holds the door.
GUARD_STOP = (BLOCK[0] - 32, -64, 0, BLOCK[0], 64, DOOR_H)

# The button's booth stands against the block, clear of the door.
BOOTH = (-320, 128, 0, BLOCK[0], 224, 256)
BOOTH_OPEN = (-320, 144, 0, BLOCK[0], 208, 96)
BUTTON = (-264, 160, 32, BLOCK[0], 192, 64)
BUTTON_TEX = _CY + "metal_status_panel"
# The build stops a switch's reach at a mover's authored place, so the plate
# stands at the full reach: open, the button works from the booth's mouth, and
# shut, no body gets near enough.
BUTTON_REACH = 40
COVER = (BUTTON[0] - BUTTON_REACH - 8, 144, 0, BUTTON[0] - BUTTON_REACH, 208, 96)
COVER_NAME = "airlock_cover"
COVER_TEX = _CY + "metal_hvac_corrugated"

# B's one room.
ROOM = 896                     # its inside edge

LIGHTMAP_DENSITY = "0.04"
NAV_CELL_SIZE = "0.5"          # metres


@dataclass(frozen=True)
class Style:
    """What tells one side from the other. Textures are (wall, floor, ceiling)."""
    suffix: str
    turned: bool
    fight: bool                # guards, a button and its cover, or a plain room
    script: str
    on_arrive: str             # the script's reaction for an arriving player
    textures: tuple
    bump_tex: str
    light: tuple


STYLES = (
    Style("a", False, True, "../scripts/airlock-seam.ts", "airlock.letOut",
          (_CY + "concrete_brick_city", _CY + "concrete_floor_corridor",
           _CY + "concrete_ceiling_services"),
          _CY + "metal_pipe_wall", (130, 180, 255)),
    Style("b", True, False, "../scripts/airlock-seam.luau", "airlock.openAhead",
          (_C + "wood_bark_047", _C + "concrete_pavement_040", _C + "concrete_stone_033"),
          _C + "concrete_stone_029", (255, 170, 90)),
)


def worldspawn(style):
    return (("_lightmap_density", LIGHTMAP_DENSITY), ("data_script", style.script))


def side_spaces(style):
    """Every open space of a side outside the seam block, by name."""
    if style.fight:
        return {**A_SPACES, "stub": STUB}
    return {"room": (BLOCK[0] - ROOM, -ROOM // 2, 0, BLOCK[0], ROOM // 2, 320), "stub": STUB}


def bump_solids(style):
    """What stands between the way in and the door."""
    if style.fight:
        return [SCREEN, *LOW_COVERS]
    end = BLOCK[0]
    return [(end - 448, -64, 0, end - 320, 64, 320), (end - 256, 192, 0, end - 128, 320, 320)]


def booth_solids():
    """The booth's two cheeks and the head the plate rises into."""
    x0, y0, z0, x1, y1, z1 = BOOTH
    _, open_y0, _, _, open_y1, open_z1 = BOOTH_OPEN
    return [(x0, y0, z0, x1, open_y0, z1), (x0, open_y1, z0, x1, y1, z1),
            (x0, open_y0, open_z1, x1, open_y1, z1)]


def add_airlock(side, target, on_arrive, box_brush, light_entity):
    """All that stands in the seam: the same in both maps but for the seam's
    `target` and `on_arrive`."""
    add_seam_space(side, SEAM_NAME, target, BLOCK, (CHAMBER, *DOORS), box_brush, SEAM_TEX,
                   (("landmark", LANDMARK), ("_tags", "airlock"), ("on_arrive", on_arrive)))
    side.entities.append(["{", '"classname" "teleport_destination"', f'"name" "{LANDMARK}"',
                          '"origin" "0 0 0"', '"angles" "0 0 0"', "}"])
    for name, box in zip(DOOR_NAMES, DOORS):
        side.entities += mover_entities(
            name, box, DOOR_H, DOOR_TEX, box_brush,
            [("speed", "4"), ("move_mode", "once"), ("start_on_spawn", "0"),
             ("auto_close_ms", "1500"), ("block_policy", "reverse"), ("_tags", name)])
    for point in LAMPS:
        add_light(side, light_entity, "seam", point, LAMP_COLOR, LAMP_FALLOFF, 180)
        side.entities[-1].insert(-1, '"_tags" "airlock_lamp"')


def add_fight(side, box_brush, light_entity, enemy_entity):
    """Map A's guards, and the covered button that lets a player in after them."""
    button = [("classname", "switch"), ("use_reach", str(BUTTON_REACH)),
              ("target_tag", DOOR_NAMES[0]), ("command", "start"), ("fire_mode", "multiple"),
              ("rearm_ms", "500")]
    side.entities.append(brush_entity(button, BUTTON, BUTTON_TEX, box_brush))
    side.entities += mover_entities(
        COVER_NAME, COVER, COVER[5], COVER_TEX, box_brush,
        [("speed", "2"), ("move_mode", "once"), ("start_on_spawn", "0"),
         ("auto_close_ms", "0"), ("_tags", COVER_NAME)])
    side.entities.append(brush_entity([("classname", "blocking_volume"), ("blocks", "npcs")],
                                      GUARD_STOP, DOOR_TEX, box_brush))
    prefetch = brush_entity([("classname", "level_seam_prefetch"), ("seam", SEAM_NAME)],
                            PREFETCH[0], DOOR_TEX, box_brush)
    prefetch.insert(-1, box_brush(*PREFETCH[1], *(DOOR_TEX,) * 3).rstrip("\n"))
    side.entities.append(prefetch)
    for x, y in GUARDS:
        side.entities.append(enemy_entity((x, y, NPC_Z), 180, GUARD_TAG))


def add_lights(side, style, light_entity):
    """The side's lights. None reaches the block."""
    def light(kind, point, color, falloff, intensity, **keys):
        add_light(side, light_entity, kind, turned_point(point, style.turned), color, falloff,
                  intensity, **keys)

    if style.fight:
        for y in (-192, 192):
            light("room", (-720, y, 208), style.light, 400, 220, bake_only=y > 0)
        light("room", (-944, 0, 208), style.light, 384, 180, bake_only=True)
        light("room", (-416, -224, 192), style.light, 208, 160, bake_only=True)
        light("room", (-432, 0, 216), style.light, 192, 360, bake_only=True)
        light("room", (-312, -168, 176), style.light, 120, 360, bake_only=True)
        light("button", (-364, 176, 136), (255, 150, 70), 152, 420, bake_only=True)
        light("way in", (-1120, -240, 120), style.light, 224, 120, bake_only=True)
        light("landing", (-1408, -112, 160), (255, 190, 120), 352, 180, bake_only=True)
        light("start", (-1440, 464, 160), style.light, 384, 180, bake_only=True)
    else:
        end = BLOCK[0]
        for y in (-256, 256):
            light("room", (end - 416, y, 208), style.light, 400, 220, bake_only=y > 0)
        light("room", (end - 736, 0, 208), style.light, 480, 200, bake_only=True)
        light("room", (end - 224, -200, 240), style.light, 272, 240, bake_only=True)
    light("stub", (480, -96, 144), style.light, 192, 120, bake_only=True)


def build_side(style, target, box_brush, light_entity, enemy_entity):
    side = Side(style.suffix)
    turned = style.turned
    add_airlock(side, target, style.on_arrive, box_brush, light_entity)

    # This map's way through: the west door in A, the east one in B. Where a
    # button opens it from the room, only the chamber's side has the touch.
    door = DOORS[0]
    room_side = door[0] if style.fight else door[0] - ROOM_REACH
    reach = (room_side, door[1], 0, door[3] + CHAMBER_REACH, door[4], DOOR_H)
    side.entities.append(brush_entity(
        [("classname", "trigger_volume"), ("activation", "touch"),
         ("target_tag", DOOR_NAMES[turned]), ("command", "start"), ("fire_mode", "multiple"),
         ("rearm_ms", "500")], turned_box(reach, turned), DOOR_TEX, box_brush))

    # Everything else, laid out as map A and turned for map B.
    side.spaces = {name: turned_box(box, turned) for name, box in side_spaces(style).items()}
    add_solids(side, shell(list(side.spaces.values()),
                           keep_out=(BLOCK[0], BLOCK[1], BLOCK[3], BLOCK[4])),
               style.textures, box_brush)
    add_solids(side, [turned_box(b, turned) for b in bump_solids(style)],
               (style.bump_tex,) * 3, box_brush)
    if style.fight:
        add_solids(side, booth_solids(), SEAM_TEX, box_brush)
        add_fight(side, box_brush, light_entity, enemy_entity)
    add_lights(side, style, light_entity)

    def at(x, y, z=0):
        return turned_point((x, y, z), turned)

    facing = 180 if turned else 0
    if style.fight:
        start, start_facing = (-1440, 464), 270
        side.poses = [
            ("start", at(*start), start_facing),
            ("the fight", at(-992, -240), facing),
            ("the button", at(-384, 176), facing),
        ]
    else:
        start, start_facing = (BLOCK[0] - ROOM + 128, 0), facing
        side.poses = [("start", at(*start), start_facing)]
    side.spawn = at(*start, 32)
    side.spawn_angle = start_facing
    side.poses += [
        ("at the way in", at(BLOCK[0] - 128, 0), facing),
        # As a crossing into this map arrives: facing the door to its room.
        ("arrival", (0, 0, 0), facing + 180),
    ]
    return side


def generate(names, box_brush, light_entity, enemy_entity):
    """Both sides of the pair. `names` are the maps' catalog ids, A then B; the
    rest are gen_stress_map's emitters."""
    return [build_side(style, target, box_brush, light_entity, enemy_entity)
            for style, target in zip(STYLES, reversed(names))]
