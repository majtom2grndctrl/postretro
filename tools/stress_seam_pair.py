"""Two maps joined by one seamless seam (`--preset seam-pair`).
Governing doc: `content/dev/maps/stress-seam.README.md`.

`gen_stress_map.py` owns the warren; this module lays out a pair of levels that
are too big to hold at once at full size and fit at the seam's window size:

* The seam is a cranked hallway inside one solid block, emitted by the same
  code at the same coordinates in both maps. The crank at each end hides both
  mouths from the straight middle leg.
* A court with a still pool stands before the hallway's near mouth. A loft over
  the pool's far side is what the water reflects while the eye looks down at it.
* A zigzag approach leads from the court to the dense hall. It is long enough,
  and turns often enough, that nothing within the seam's prefetch reach and
  streaming lead sees or touches the hall.
* The dense hall is one open sightline full of thin columns or beams and
  overlapping lights, so its one worst cell asks for nearly all of the map.
* Past the far mouth stands a small closed stub, never seen on a crossing.

Map B is map A's ground plan turned half round about the seam, with another
hall, other materials and other lights, so a crossing reads as the next room.

Everything is in map units (1 u = 0.0254 m), Quake axes, Z up. Nothing here
draws randomness: the maps are a pure function of this file and the hall's bays.
`horde_seam_pair.py` lays out another pair with this module's carving and
placing helpers.
"""

import math
from dataclasses import dataclass, field

UNIT_M = 0.0254
T = 64                         # shell thickness round every space

# What the compiler reaches from a seam by itself, mirrored from
# crates/level-compiler/src/seam_windows.rs (sustained speed x the provisional
# dispatch-to-ready time) and the default streaming lead. Update with them.
PREFETCH_M = 15.0 * 4.1
LEAD_M = 16.0

# --- The seam block: identical in both maps ---------------------------------
SEAM_NAME = "stress_seam"
BLOCK = (-704, -448, -64, 704, 448, 512)
HALL_H = 128                   # hallway clear height
# Plan rects of the hallway, west mouth to east mouth: a mouth leg, a crank,
# the blind middle leg, a crank, a mouth leg.
HALLWAY = (
    (-704, 192, -448, 320),
    (-448, -64, -320, 320),
    (-320, -64, 320, 64),
    (320, -320, 448, 64),
    (448, -320, 704, -192),
)
BLIND_LEG = 2                  # the middle leg's place in HALLWAY
HALLWAY_LIGHTS = ((-576, 256), (-384, 128), (-176, 0), (176, 0), (384, -128), (576, -256))
HALLWAY_LIGHT_Z = 112
HALLWAY_FALLOFF = 288

# --- One side, as map A lays it out: west of the seam, facing east ----------
COURT = (-1600, -448, 0, -704, 448, 448)
POOL = (-1344, -192, -64, -960, 192, 0)
POOL_SURFACE = -12
LOFT = (-1344, 448, 224, -960, 704, 416)   # opens on the court over the pool
STUB = (704, -384, 0, 960, -128, 192)      # past the far mouth

CORRIDOR = 160                 # approach width and height
LEG_HALF = 320                 # a leg runs y -LEG_HALF..LEG_HALF
LEG_STEP = 352                 # leg to leg, centre to centre
LEGS = 7

HALL_Z = 640
BAY = 208                      # column pitch
COLUMN = 44                    # under the classifier's 1.2 m floor on both plan axes
BEAM = 36
DEFAULT_BAYS = (18, 15)
MIN_BAYS = (6, 4)              # the approach must open between two columns
MAX_EXTENT = 16384             # the classic Quake coordinate bound

LIGHTMAP_DENSITY = "0.02"
WORLDSPAWN = (("_lightmap_density", LIGHTMAP_DENSITY), ("_sh_coarsen", "0"))

_C = "50-free-textures/"
WATER_TEX = "fluids/water_64"
SEAM_TEX = (_C + "concrete_stone_022", _C + "concrete_pavement_042",
            _C + "concrete_stone_022")


@dataclass(frozen=True)
class Style:
    """What tells one side from the other. Textures are (wall, floor, ceiling)."""
    suffix: str
    turned: bool
    hall: str                  # "columns" or "beams"
    textures: tuple
    pillar_tex: str
    hall_light: tuple
    pulse_light: tuple
    court_light: tuple


STYLES = (
    Style("a", False, "columns",
          (_C + "concrete_stone_025", _C + "concrete_pavement_036", _C + "concrete_stone_025"),
          _C + "concrete_stone_027", (150, 190, 255), (0, 255, 220), (190, 215, 255)),
    Style("b", True, "beams",
          (_C + "concrete_stone_033", _C + "concrete_pavement_040", _C + "concrete_stone_033"),
          _C + "concrete_stone_029", (255, 190, 120), (255, 60, 160), (255, 215, 170)),
)


@dataclass
class Side:
    suffix: str
    brushes: list = field(default_factory=list)     # worldspawn brush text
    boxes: list = field(default_factory=list)       # the same brushes as boxes
    seam_brush_count: int = 0                       # leading brushes that are the seam block
    entities: list = field(default_factory=list)
    lights: list = field(default_factory=list)      # (kind, origin, falloff)
    spaces: dict = field(default_factory=dict)      # name -> open box
    spawn: tuple = (0, 0, 0)
    spawn_angle: int = 0
    poses: list = field(default_factory=list)       # (name, floor point, facing degrees)


def approach_spaces():
    """The zigzag from the court to the hall, in walking order from the court.

    Legs run across the hall's axis; links join them at alternating ends, so no
    two links line up and no straight line passes more than one full leg."""
    spaces = []
    x = COURT[0]
    for k in range(LEGS + 1):
        link_y = (-LEG_HALF, -LEG_HALF + CORRIDOR) if k % 2 == 0 else (
            LEG_HALF - CORRIDOR, LEG_HALF)
        x0 = x - (LEG_STEP - CORRIDOR)
        spaces.append((f"link{k}", (x0, link_y[0], 0, x, link_y[1], CORRIDOR)))
        if k == LEGS:
            break
        x = x0 - CORRIDOR
        spaces.append((f"leg{k}", (x, -LEG_HALF, 0, x0, LEG_HALF, CORRIDOR)))
    return spaces


def hall_box(bays):
    x1 = approach_spaces()[-1][1][0]
    half = bays[1] * BAY // 2
    return (x1 - bays[0] * BAY, -half, 0, x1, half, HALL_Z)


def side_spaces(bays):
    """Every open space of a side outside the seam block, by name."""
    spaces = {"court": COURT, "pool": POOL, "loft": LOFT, "stub": STUB}
    spaces.update(approach_spaces())
    spaces["hall"] = hall_box(bays)
    return spaces


def check_bays(bays):
    """Raises ValueError for a hall the layout cannot hold."""
    nx, ny = bays
    if nx < MIN_BAYS[0] or ny < MIN_BAYS[1]:
        raise ValueError(f"the hall needs at least {MIN_BAYS[0]} x {MIN_BAYS[1]} bays "
                         f"(got {nx} x {ny})")
    x0, y0, _, _, y1, _ = hall_box(bays)
    if max(-x0, -y0, y1) + T > MAX_EXTENT:
        raise ValueError(f"a {nx} x {ny} bay hall leaves the +/-{MAX_EXTENT} unit "
                         "coordinate bound")


# --- Carving ----------------------------------------------------------------

def _inside(rect, x, y):
    return rect[0] < x < rect[2] and rect[1] < y < rect[3]


def _solid_spans(opens, z0, z1):
    """What is left of z0..z1 outside the `opens` spans."""
    spans, at = [], z0
    for lo, hi in sorted(opens):
        if lo > at:
            spans.append((at, lo))
        at = max(at, hi)
    if at < z1:
        spans.append((at, z1))
    return spans


def _merged(cells):
    """Merges grid cells `(i, j)` into rects, along i first."""
    left, rects = set(cells), []
    for i, j in sorted(cells, key=lambda c: (c[1], c[0])):
        if (i, j) not in left:
            continue
        i1 = i
        while (i1 + 1, j) in left:
            i1 += 1
        j1 = j
        while all((n, j1 + 1) in left for n in range(i, i1 + 1)):
            j1 += 1
        left.difference_update((n, m) for n in range(i, i1 + 1) for m in range(j, j1 + 1))
        rects.append((i, j, i1, j1))
    return rects


def shell(spaces, keep_out=None):
    """Solid boxes that seal `spaces` in a shell T thick, floors and roofs
    included. Nothing is emitted inside the plan rect `keep_out`."""
    xs, ys = set(), set()
    for x0, y0, _, x1, y1, _ in spaces:
        xs.update((x0 - T, x0, x1, x1 + T))
        ys.update((y0 - T, y0, y1, y1 + T))
    if keep_out:
        xs.update((keep_out[0], keep_out[2]))
        ys.update((keep_out[1], keep_out[3]))
    xs, ys = sorted(xs), sorted(ys)
    by_span = {}
    for i in range(len(xs) - 1):
        for j in range(len(ys) - 1):
            x, y = (xs[i] + xs[i + 1]) / 2, (ys[j] + ys[j + 1]) / 2
            if keep_out and _inside(keep_out, x, y):
                continue
            near = [s for s in spaces if _inside((s[0] - T, s[1] - T, s[3] + T, s[4] + T), x, y)]
            if not near:
                continue
            opens = [(s[2], s[5]) for s in near if _inside((s[0], s[1], s[3], s[4]), x, y)]
            z0, z1 = min(s[2] for s in near) - T, max(s[5] for s in near) + T
            for span in _solid_spans(opens, z0, z1):
                by_span.setdefault(span, set()).add((i, j))
    boxes = []
    for (z0, z1), cells in sorted(by_span.items()):
        for i0, j0, i1, j1 in _merged(cells):
            boxes.append((xs[i0], ys[j0], z0, xs[i1 + 1], ys[j1 + 1], z1))
    return boxes


def open_boxes(hallway, height):
    """A hallway's plan rects as open boxes from the floor at 0. A rect may carry
    a fifth value, its own clear height."""
    return [(x0, y0, 0, x1, y1, own[0] if own else height)
            for x0, y0, x1, y1, *own in hallway]


def carve(block, opens):
    """The solids left of `block` once the `opens` boxes are cut out of it."""
    x0, y0, z0, x1, y1, z1 = block
    xs = sorted({x0, x1} | {v for b in opens for v in (b[0], b[3])})
    ys = sorted({y0, y1} | {v for b in opens for v in (b[1], b[4])})
    by_span = {}
    for i in range(len(xs) - 1):
        for j in range(len(ys) - 1):
            x, y = (xs[i] + xs[i + 1]) / 2, (ys[j] + ys[j + 1]) / 2
            spans = [(b[2], b[5]) for b in opens if _inside((b[0], b[1], b[3], b[4]), x, y)]
            for span in _solid_spans(spans, z0, z1):
                by_span.setdefault(span, set()).add((i, j))
    return [(xs[a], ys[b], lo, xs[c + 1], ys[d + 1], hi)
            for (lo, hi), cells in sorted(by_span.items())
            for a, b, c, d in _merged(cells)]


def seam_block(block=BLOCK, hallway=HALLWAY, height=HALL_H):
    """The seam block's solids: `block` less the hallway, whose floor is at 0."""
    return carve(block, open_boxes(hallway, height))


# --- Placing a side ---------------------------------------------------------

def turned_box(box, turned):
    x0, y0, z0, x1, y1, z1 = box
    return (-x1, -y1, z0, -x0, -y0, z1) if turned else box


def turned_point(point, turned):
    return (-point[0], -point[1], point[2]) if turned else tuple(point)


def engine_pose(point, facing_deg):
    """A `--start-pose` for a player standing at floor `point` (map units),
    facing `facing_deg` counterclockwise from +X. Map (x, y, z) is engine
    (-y, z, -x), and engine yaw 0 faces -Z."""
    x, y, z = point
    yaw = (facing_deg + 180) % 360 - 180
    return f"{-y * UNIT_M:.2f},{(z + 32) * UNIT_M:.2f},{-x * UNIT_M:.2f},{yaw:.0f},0"


def add_solids(side, boxes, textures, box_brush):
    """World brushes. `textures` are (wall, floor, ceiling)."""
    for box in boxes:
        side.boxes.append(box)
        side.brushes.append(box_brush(*box, *textures))


def add_light(side, light_entity, kind, point, color, falloff, intensity, **keys):
    side.lights.append((kind, tuple(point), falloff))
    spot = keys.pop("spot", False)     # aimed straight down
    side.entities.append(light_entity("static", point, color, falloff, intensity,
                                      spot, None, **keys))


def add_seam_space(side, name, target, block, opens, box_brush, textures=SEAM_TEX, keys=()):
    """The seam's own space: its solids, then the seamless `level_seam` that
    fills its open boxes, with further `(key, value)` pairs `keys`. Call it
    first, so both files open with the same brushes."""
    add_solids(side, carve(block, opens), textures, box_brush)
    side.seam_brush_count = len(side.boxes)
    side.entities.append(
        ["{", '"classname" "level_seam"', f'"name" "{name}"', f'"target" "{target}"',
         '"mode" "seamless"', *(f'"{key}" "{value}"' for key, value in keys),
         *(box_brush(*box, *textures).rstrip("\n") for box in opens), "}"])


def add_seam(side, name, target, block, hallway, height, box_brush):
    """`add_seam_space` for a hallway of plan rects."""
    add_seam_space(side, name, target, block, open_boxes(hallway, height), box_brush)


def brush_entity(keys, box, texture, box_brush):
    """A one-brush entity with `(key, value)` pairs."""
    brush = box_brush(*box, texture, texture, texture).rstrip("\n")
    return ["{", *(f'"{key}" "{value}"' for key, value in keys), brush, "}"]


def path_mover_entities(name, box, path, texture, box_brush, keys):
    """A `kinematic_mover` of one brush and its waypoints. `path` holds each
    waypoint's `(suffix, offset from the brush's place)`, the first at rest."""
    centre = [(box[k] + box[k + 3]) // 2 for k in range(3)]
    names = [f"{name}_{suffix}" for suffix, _ in path]
    mover = brush_entity([("classname", "kinematic_mover"), ("name", name), ("path", names[0]),
                          *keys], box, texture, box_brush)
    waypoints = []
    for n, (_, offset) in enumerate(path):
        x, y, z = (centre[k] + offset[k] for k in range(3))
        onward = [f'"next" "{names[n + 1]}"'] if n + 1 < len(names) else []
        waypoints.append(["{", '"classname" "kinematic_waypoint"', f'"name" "{names[n]}"',
                          *onward, f'"origin" "{x} {y} {z}"', "}"])
    return [mover, *waypoints]


def mover_entities(name, box, travel, texture, box_brush, keys):
    """A mover that rises `travel` units from `box`. `keys` are its further
    `(key, value)` pairs."""
    return path_mover_entities(name, box, (("low", (0, 0, 0)), ("high", (0, 0, travel))),
                               texture, box_brush, keys)


def hall_solids(style, box, bays):
    """The hall's thin solids: columns, or columns and two tiers of beams.
    Each stays under the classifier's floor on two axes, so none cuts the
    hall's one sightline into occluded pockets."""
    x0, y0, z0, x1, y1, z1 = box
    half = COLUMN // 2
    step = 1 if style.hall == "columns" else 2
    solids = []
    for i in range(step, bays[0], step):
        for j in range(step, bays[1], step):
            x, y = x0 + i * BAY, y0 + j * BAY
            solids.append((x - half, y - half, z0, x + half, y + half, z1))
    if style.hall == "beams":
        half = BEAM // 2
        for z in (z0 + 256, z0 + 448):
            for j in range(1, bays[1]):
                y = y0 + j * BAY
                solids.append((x0, y - half, z, x1, y + half, z + BEAM))
    return solids


def hall_lights(box, bays):
    """`(point, pulses)` of the hall's lights, each in the middle of a bay
    where no column stands: a static light in every second bay both ways, and a
    pulsing one in every fourth, at mid-height and clear of the walls. A level
    holds the whole animated lightmap whatever its seam window, and every
    surface a pulsing light touches is in it whole: a 26 m piece of floor costs
    a page of its own, so these reach only columns and beams."""
    x0, y0, z0 = box[:3]

    def middle(i, j, z):
        return (x0 + i * BAY + BAY // 2, y0 + j * BAY + BAY // 2, z0 + z)

    static = [middle(i, j, 352) for i in range(1, bays[0], 2) for j in range(1, bays[1], 2)]
    pulsing = [middle(i, j, HALL_Z // 2)
               for i in range(2, bays[0] - 1, 4) for j in range(2, bays[1] - 1, 4)]
    return static, pulsing


HALL_FALLOFF = 416
PULSE_FALLOFF = 144


def build_side(style, target, bays, box_brush, light_entity):
    side = Side(style.suffix)

    def light(*args, **keys):
        add_light(side, light_entity, *args, **keys)

    add_seam(side, SEAM_NAME, target, BLOCK, HALLWAY, HALL_H, box_brush)
    for x, y in HALLWAY_LIGHTS:
        light("seam", (x, y, HALLWAY_LIGHT_Z), (235, 235, 225), HALLWAY_FALLOFF, 160,
              bake_only=True)

    # Everything else, laid out as map A and turned for map B.
    turned = style.turned
    side.spaces = {name: turned_box(box, turned) for name, box in side_spaces(bays).items()}
    add_solids(side, shell(list(side.spaces.values()),
                           keep_out=(BLOCK[0], BLOCK[1], BLOCK[3], BLOCK[4])),
               style.textures, box_brush)
    hall = hall_box(bays)
    add_solids(side, [turned_box(b, turned) for b in hall_solids(style, hall, bays)],
               (style.pillar_tex,) * 3, box_brush)

    def at(point):
        return turned_point(point, turned)

    for point in ((-1472, -256, 320), (-1472, 288, 320), (-1056, -304, 320)):
        light("court", at(point), style.court_light, 480, 220)
    light("loft", at((-1152, 640, 384)), style.pulse_light, 352, 260)
    light("stub", at((896, -256, 144)), style.court_light, 176, 120, bake_only=True)
    for name, box in approach_spaces():
        x = (box[0] + box[3]) // 2
        ys = (-192, 192) if name.startswith("leg") else ()
        for y in ys:
            light("approach", at((x, y, 136)), style.court_light, 320, 140, bake_only=True)
    static, pulsing = hall_lights(hall, bays)
    for point in static:
        light("hall", at(point), style.hall_light, HALL_FALLOFF, 260)
    for point in pulsing:
        light("pulse", at(point), style.pulse_light, PULSE_FALLOFF, 300, animate="kvp")

    x0, y0, z0, x1, y1, _ = turned_box(POOL, turned)
    side.entities.append(["{", '"classname" "fluid_volume"', '"fluid" "water"',
                          box_brush(x0, y0, z0, x1, y1, POOL_SURFACE,
                                    WATER_TEX, WATER_TEX, WATER_TEX).rstrip("\n"), "}"])

    facing = 180 if turned else 0
    way_out = approach_spaces()[-1][1]
    link_y = (way_out[1] + way_out[4]) // 2
    side.spawn = at((hall[0] + BAY // 2, link_y, 32))
    side.spawn_angle = facing
    middle = (hall[0] + (bays[0] // 2) * BAY + BAY // 2,
              hall[1] + (bays[1] // 2) * BAY + BAY // 2, 0)
    leg = dict(approach_spaces())["leg2"]
    side.poses = [
        ("dense hall", at(middle), facing),
        ("approach", at(((leg[0] + leg[3]) // 2, 0, 0)), facing + 90),
        ("pool", at((-1408, -96, 0)), facing + 30),
        ("seam mouth", at((-800, 256, 0)), facing),
        ("blind leg", (0, 0, 0), facing),
    ]
    return side


def generate(bays, names, box_brush, light_entity):
    """Both sides of the pair. `names` are the maps' catalog ids, A then B;
    `box_brush` and `light_entity` are gen_stress_map's emitters."""
    check_bays(bays)
    return [build_side(style, target, bays, box_brush, light_entity)
            for style, target in zip(STYLES, reversed(names))]


# --- What the layout promises -----------------------------------------------

def path_length_m():
    """Shortest walk from the near mouth to the hall, along space centres."""
    points = [((BLOCK[0]), (HALLWAY[0][1] + HALLWAY[0][3]) / 2)]
    for name, box in approach_spaces():
        y = (box[1] + box[4]) / 2
        if name.startswith("link"):
            points += [(box[3], y), (box[0], y)]
    return sum(math.dist(a, b) for a, b in zip(points, points[1:])) * UNIT_M


def needed_path_m():
    """What the walk must exceed. The compiler measures between openings, so
    each reach can overshoot by a leg: the prefetch region, one opening past it,
    the lead from there, the leg seen from there, and one opening past that."""
    leg = 2 * LEG_HALF * UNIT_M
    return PREFETCH_M + LEAD_M + 4 * leg
