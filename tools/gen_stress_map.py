#!/usr/bin/env python3
"""Generate a dense, multi-layer "warren" stress map for Postretro.

Purpose
-------
The runtime currently walks the whole geometry/BVH every frame. To find out
whether that is a real bottleneck (and to later validate BVH node-visibility
masks) we need a map that pushes the *room/node count* as high as possible
while staying inside the engine's real size envelope. On top of that raw stress
skeleton the generator can layer *gameplay* content -- arenas, enemies, weapon
pickups, doors, lifts, and animated lights -- so a single map also exercises the
entity, mover, trigger, and animated-lighting paths under load.
The `env-volumes` preset adds test zones (stress_zones.py) plus fluid/gravity
volumes and particle emitters (stress_environment.py). The `street` preset is
not a warren: it writes the occluder classifier's street map (stress_street.py,
stress-street.README.md). Nor are the seam presets: each writes two maps joined by
one seamless level seam. `seam-pair` (stress_seam_pair.py, stress-seam.README.md),
`horde-seam` and `oversized-seam` are for measuring; `airlock-seam`,
`puzzle-seam` and `dock-seam` are for walking and copying. Each of those five has
its module, <name>_seam_pair.py, and its <name>-seam.README.md.

The binding engine constraint
-----------------------------
prl-build rejects any map with more than 131072 geometry-bearing BSP leaves
(`MAX_CELL_ID_EXCLUSIVE` in `bvh_build.rs`): the runtime visible-cell bitmask
is a fixed 131072-bit structure. This -- not coordinates or buffer widths -- is
what caps room count. Every doorway and shaft fragments the empty space into
extra leaves, so the trade-off is direct: more connectivity per room => fewer
rooms fit under the 131072 cap. `--door-prob` / `--shaft-prob` expose that knob.
Watch the "geometry leaves" line prl-build prints and keep it under 131072.
Arenas also spend leaves (an arena is an open multi-storey volume with a
mezzanine ledge and stairs), so a map with `--arenas` needs a smaller grid.

Design (why it compiles and does not leak)
------------------------------------------
* A uniform axis-aligned 3D lattice of isolated room footprints separated by
  reserved corridor bands. Axis-aligned grids are the best case for the brush
  BSP splitter (clean axis-aligned cuts, almost no spanning brushes), so the
  tree stays shallow well under the MAX_RECURSION_DEPTH=256 guard in
  `partition/brush_bsp.rs`.
* Coordinates stay inside the classic Quake +/-16384-unit envelope. Input is
  parsed as f32 (`parse.rs`), whose integers are exact to 16.7M, so every
  vertex here is represented exactly.
* No static `light` entities *by default*. With zero baked lights the lightmap
  is a placeholder (no 8192^2 atlas cap, no multi-hour bake), so the per-frame
  geometry/BVH walk is the dominant cost -- exactly what we want to measure.
  Lights are opt-in (`--lights`); enabling them opts the map into the bake.
* The complex is fully sealed: solid edge walls and solid top/bottom slabs
  wrap the whole grid, so the exterior flood-fill (leaf culling) cannot reach
  the interior and delete geometry. Arenas keep their footprint fully interior
  (never on the grid edge) so every one of their four entryways opens into a
  neighbouring room rather than the void.

Reserved corridor layout
------------------------
Every ordinary lattice cell is one room. Adjacent room footprints have a 384 u
band of dedicated, sealed corridor airspace between them; the corridor floor
and low roof are emitted separately from room floors and walls. A chosen maze
edge opens matching doorways from both rooms into that band, never directly
from one room into another. Corridor-grid intersections provide corners, and
sparse diagonal guide fins add an angled treatment entirely within allocated
junction space. Arenas are the deliberate multi-cell exception and consume the
bands inside their own footprint. Vertical shafts punch holes through interior
room slabs to portal-connect the stacked layers; the shaft pattern shifts every
layer so shafts never stack into a vertical sightline.

All coordinates are emitted in Quake units (Z-up); prl-build applies the
1 unit = 0.0254 m scale and the Z-up -> Y-up swizzle.

Gameplay content (opt-in)
-------------------------
The stress skeleton doubles as a gameplay playground. All of the following are
off by default so the bare `stress-warren.map` stays a pure geometry/BVH probe;
`--preset warren` turns the whole set on at a conservative grid size for a
feature-heavy map.

* `--arenas N` carves N large open-area rooms. Each arena is a multi-cell block
  sized so its interior is never smaller than a regulation NFL football field
  (360 ft x 160 ft incl. end zones == 4320 x 1920 world units; at the stock
  PITCH_XY that is a 4x2-cell footprint -- see `arena_cell_span`), two storeys
  tall, with solid perimeter walls holding four ground-level entryways (one per
  side, into the neighbouring rooms), a walkable staircase from the floor up to
  a mezzanine ledge, and a wide central gap in that ledge the player can jump
  down through to the lower floor. Arena cells are reserved out of the maze
  lattice, so they replace rooms rather than adding to them.
* `--enemies N` pre-places N `reference_enemy` AI enemies (globally registered
  by the dev mod) across the rooms. Placed and closet-spawned enemies carry the
  `enemy` tag, which the dev mod's death and damage-number policy matches.
* `--weapons N` pre-places N wieldable weapon pickups (the dev mod's reference
  pistol/shotgun and the two fixture wieldables), touchable world items.
* `--doors N` upgrades N maze doorways to automatic sliding `kinematic_mover`
  doors. `--door-activation use` makes their `trigger_volume`s require the
  action button; `auto_close_ms` shuts them afterwards.
* `--monster-closets N` adds sealed closet pods. Their one-shot touch trigger
  starts the door and calls a generated data-script reaction that fires only
  that pod's `entity_spawner`.
* `--lifts N` replaces the jump-stairs in N shafts with a ping-pong lift
  platform that carries the player between the two layers.
* Animated lights. When lights are on, a fraction (`--animated-frac`) of the
  scattered baked lights animate: half are KVP-driven (an authored
  `brightness_curve`, baked entirely at compile time) and half are
  script-driven (tagged `warren_script_pulse` and pulsed by the companion data
  script `content/dev/scripts/stress-warren.ts` via `setLightAnimation`). The
  total is capped at `ANIMATED_LIGHT_CAP` to keep the animated-chunk bake small;
  any `--lightmap-density` compiles.
* Static room-lighting contract. When room lights are enabled, the normal
  contract is four baked spotlights plus one dim bake-only point light per room.
  `--preset warren` uses that contract and deterministically consumes the six-light
  animation budget so the fixture exercises both indirect and direct animated SH
  deltas. Animated coverage lights remain promotable because a script must be able
  to address them. Dynamic lighting remains available through the explicit
  `--lights dynamic` / `mixed` stress modes; lift-car lights are always dynamic
  because they move with their carrier.
* `--env-volumes N` / `--emitters N` layer environment-resolution stress content
  from `stress_environment.py`: fluid and gravity volumes in every room and
  across doorways, and particle emitters that drift particles through them.
  Each draws from its own RNG stream and is appended after every other entity,
  so `--env-volumes 0` yields the same map minus the volumes (`--preset
  env-volumes` is the fixture; see stress-env-volumes.README.md).

Usage
-----
    python3 tools/gen_stress_map.py            # committed default, fits the cap
    python3 tools/gen_stress_map.py --grid 8 8 4 --door-prob 0.2
    python3 tools/gen_stress_map.py --preset warren   # full gameplay showcase
    python3 tools/gen_stress_map.py --preset street \
        -o content/dev/maps/stress-street.map         # occluder street map
    # crate stacks (shadow-casting occluders) + spot-heavy dynamic lights:
    python3 tools/gen_stress_map.py --grid 7 6 3 --lights dynamic \
        --crates 2 --spot-frac 0.5

Then compile with a COARSE SH probe spacing (the SH irradiance volume bakes a
probe grid over the whole world AABB regardless of lights; at the default 1.0 m
spacing a map this large would bake millions of probes and gigabytes):

    prl-build content/dev/maps/stress-warren.map \\
        -o content/dev/maps/stress-warren.prl --sh-probe-spacing 10.0 --no-cache

Push the room count up by enlarging the grid and/or lowering --door-prob, and
watch both compile cost and the 131072 BSP-leaf cap (see below).

Lightmap-array overflow preset
------------------------------
`--preset overflow` sets a known-good knob combination whose bake spills the
lightmap atlas into >=2 `texture_2d_array` layers at BOUNDED memory, so the
multi-layer atlas path can be exercised and crate shadows verified across
layers. How it works:

  prl-build charts EVERY world face into the lightmap atlas (chart size
  ~= face_size_m / density texels/side), then packs charts per BVH leaf. The
  per-layer atlas square is sized to fit the LARGEST single leaf; a leaf that
  no longer fits the current layer rolls onto a NEW array layer. So overflow is
  driven by TOTAL surface area, while the per-layer dimension (and thus the
  bake's peak memory -- one full-res float layer is ~1.9 GB at 8192^2) is driven
  by the largest single leaf.

  The cheap, memory-safe way to overflow is therefore: MANY small crate brushes
  + a MODEST grid at a MODERATE density. Lots of separate crates => lots of
  small per-leaf charts => the largest leaf stays small (small per-layer dim,
  low memory) while the combined chart area still spills past one layer. Do NOT
  crank density fine -- that inflates one huge layer and OOMs.

The preset sets: --grid 4 4 2, --crates 4, --lights static, --spot-frac 0.3,
--lights-per-room 3, --light-every 1, --door-prob 0.4, --shaft-prob 1.0.

Navigability. The map is meant to be WALKED to inspect lighting on the upper
layers, so the preset is tuned to be traversable, not just dense:
  * STAIRS. Every shaft gets a spiral of jumpable platforms threaded up through
    the ceiling gap (see emit_shaft_stairs). A bare shaft is only a hole, and
    with ~20 u of auto-step a 384 u storey cannot be climbed; the spiral both
    makes the gap reachable on foot and visibly MARKS it so it is not missed.
  * SCATTERED LIGHTS. Each room gets 3 lights jittered across the room (not one
    central fixture), so coverage is even and you are never wandering a dim
    SH-only space looking for the way up.
  * MORE DOORS. --door-prob 0.4 braids the maze with loop doors so a shaft is
    not buried at the end of a long dead-end branch.

The light mix is a POINT+SPOT BLEND (coverage + crate shadows): ~70% point
(`light`) and ~30% spot (`light_spot`). WHY the blend -- point lights are
omnidirectional, so they fully light each room AND directly light crate faces on
EVERY atlas layer, the clean confirmation that the multi-layer atlas renders
direct light correctly. Spotlights are narrow cones that leave faces angled away
from the cone dark, so a pure-spot map reads as broken; we keep ~30% spots only
because static spots (`_shadow_type static_light_map`) are what bake crate
SHADOWS into the lightmap, which we still want to verify. Crate count -- not
light type -- drives the atlas overflow. Every preset value is overridable.

  Recommended bake (writes the .prl to /tmp; do NOT commit it):

    python3 tools/gen_stress_map.py --preset overflow \\
        -o content/dev/maps/stress-warren-overflow.map
    RUST_LOG=info ./target/release/prl-build --no-cache \\
        --lightmap-density 0.06 --sh-probe-spacing 10.0 \\
        content/dev/maps/stress-warren-overflow.map -o /tmp/stress-overflow.prl

  Look for `[PRL] Lightmap: WxH atlas, N layer(s)` with N >= 2. With only 4
  crates/room the chart area is lower than the old 10-crate preset, so the bake
  density is dropped to 0.06 to keep the overflow; if N == 1, lower it another
  notch (0.05) or raise --crates. If the bake OOMs or reports a layer overflow,
  RAISE the density (coarser) so the charts need fewer layers.
"""

import argparse
import math
import os
import random
import sys

# Sibling content module; the directory is added so the import also resolves
# when this file is loaded by path (the tests do) rather than run as a script.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import airlock_seam_pair  # noqa: E402
import dock_seam_pair  # noqa: E402
import horde_seam_pair  # noqa: E402
import oversized_seam_pair  # noqa: E402
import puzzle_seam_pair  # noqa: E402
import stress_environment  # noqa: E402
import stress_seam_pair  # noqa: E402
import stress_street  # noqa: E402
import stress_zones  # noqa: E402

# --- Lattice geometry (Quake units) ---------------------------------------
PITCH_XY = 1280   # isolated room outer width/depth; interior = 1024 x 1024
WALL_T = 256      # wall thickness -> horizontal room interior 1024 x 1024 (>= 1024)
# A lattice step deliberately includes a dedicated band of corridor airspace.
# Rooms never occupy this band: a doorway now joins a room wall to a corridor,
# rather than cutting a shared wall between two room interiors.
CORRIDOR_BAND = 384
LATTICE_PITCH_XY = PITCH_XY + CORRIDOR_BAND
STORY_H = 256     # one navigable storey (6.50 m at the map's inch scale)
ROOM_STORIES = 2  # lattice rooms are deliberately at least two storeys tall
SLAB_T = 128      # floor/ceiling slab thickness
PITCH_Z = STORY_H * ROOM_STORIES + SLAB_T  # room interior = 512 u / 13.0 m

DOOR_W = 256      # doorway opening width
DOOR_H = STORY_H  # doorway/hall clearance; rooms remain open above it
# Half-depth of a door's touch trigger along the passage normal. The shut leaf
# occupies +/-WALL_T/2 (128 u) of the wall, so the trigger must reach well past
# that into BOTH rooms or only one approach touches it. 384 leaves ~256 u of
# touch zone inside each room -- comfortably less than the 1024 u interior, so it
# never crosses to the far wall -- and the player opens the door from either side.
DOOR_TRIGGER_REACH = 384
SHAFT = 384       # vertical shaft opening (square hole in interior slabs)

# Every room is a tall, two-storey volume. The reserved corridor grid occupies
# only the lower storey, with its own floor and low roof. Its intersections are
# where routes turn; small diagonal guide fins give selected junctions an angled
# treatment without ever entering a room footprint.
CORRIDOR_CEIL_T = 32
CORRIDOR_GUIDE_T = 40
CORRIDOR_GUIDE_LEN = 176
HALLWAY_SPOT_SPACING = 768   # ~19.5 m: at least one baked spot every 20 m
HALLWAY_SPOT_FALLOFF = 1024
HALLWAY_SPOT_INTENSITY = 180

# Textures from the bundled "50-free-textures" collection. Each diffuse has a
# `_n` (normal) and `_s` (specular) sibling, which prl-build auto-resolves into
# the per-texture .prm bundle (build_pipeline.md §Texture name resolution), so
# these maps also stress the normal-map + specular material pipeline. Using
# several per surface class spreads geometry across more material buckets => more
# indirect draw calls per frame, another axis of realistic stress.
_C = "50-free-textures/"
WALL_TEX = [_C + n for n in (
    "concrete_stone_021", "concrete_stone_023", "concrete_stone_025",
    "concrete_stone_027", "concrete_stone_029")]
FLOOR_TEX = [_C + n for n in (
    "concrete_pavement_036", "concrete_pavement_038", "concrete_pavement_040",
    "concrete_pavement_042")]
CEIL_TEX = [_C + n for n in (
    "concrete_stone_031", "concrete_stone_033", "concrete_stone_035")]
CRATE_TEX = [_C + n for n in ("wood_bark_046", "wood_bark_047", "wood_bark_048")]
# Movers (doors/lifts) reuse the concrete-stone pool so they always resolve to a
# real .prm; a distinct index keeps them visually separable from the walls.
MOVER_TEX = _C + "concrete_stone_022"


def pick(pool, key):
    """Deterministically pick a texture from a pool by an integer key."""
    return pool[key % len(pool)]

# Crate stacks: small solid box-brushes piled on the room floor. They are world
# geometry, so they (a) add to the per-frame geometry/BVH walk, (b) cast real
# dynamic shadows under both dynamic light types (the spot-shadow depth pass and
# the point cube-shadow face passes both rasterize cone-culled world geometry --
# see rendering_pipeline.md §4, §7.1), and (c) carve the room's empty leaf into
# several BSP leaves, so they spend the BSP-leaf budget and lower room count.
CRATE_EDGE = 112      # crate cube edge (Quake units, ~2.8 m)
CRATE_MARGIN = 192    # keep stacks this far from interior walls (clear of doors)

# Cyberpunk-ish palette (0-255 RGB) so lights vary in color.
LIGHT_COLORS = [
    (0, 255, 200), (255, 0, 200), (255, 160, 40), (40, 160, 255),
    (180, 0, 255), (0, 255, 120), (255, 60, 60), (120, 220, 255),
]

# Tag the script-driven animated lights carry; the companion data script
# (content/dev/scripts/stress-warren.ts) queries this tag and drives a pulse.
SCRIPT_LIGHT_TAG = "warren_script_pulse"
SCRIPT_DATA_SCRIPT = "content/dev/scripts/stress-warren.ts"

# Budget on the number of ANIMATED baked lights per map. Any count compiles, but
# the compiler splits a face into animated chunks until each carries at most
# four lights, so heavily overlapping influence spheres drive that subdivision
# down to its one-texel floor: a 4x4x2 warren with 96 animated lights bakes
# ~242k chunks at 0.5 m/texel. Bounding the set keeps generated maps cheap to
# bake and makes `--preset warren` (animated_frac=1.0) a fixed six.
# `--animated-frac` still chooses *which* baked lights animate, but never more
# than this many total.
ANIMATED_LIGHT_CAP = 6

# Wieldable pickups the dev mod registers globally (start-script.ts). Placing
# these classnames directly spawns touchable weapon world-items at level load.
WEAPON_CLASSES = [
    "reference_pistol", "reference_shotgun",
    "wieldable_fixture_auto", "wieldable_fixture_press",
]
# AI enemy archetype the dev mod registers globally; directly map-placeable
# because it carries health + mesh components (sdk/behaviors/reference/entities).
ENEMY_CLASS = "reference_enemy"
# The dev mod's death and damage-number policy matches this tag, so every
# placed or closet-spawned enemy carries it.
ENEMY_TAG = "enemy"

# Enemy and pickup placement. The standing capsule is 0.4 m (~16 u) in radius,
# so SPAWN_SPACING between centres leaves a body diameter of floor between two.
SPAWN_SPACING = 64
SPAWN_TRIES = 8          # shared-stream tries an arena placement spends (see floor_point)
SPAWN_RETRY_TRIES = 32   # dedicated-stream tries for a spot clear of earlier ones
SPAWN_STREAM = 0x5BA3E   # dedicated placement stream salt (XORed with the seed)


def box_brush(x0, y0, z0, x1, y1, z1, tex_side, tex_top, tex_bottom):
    """An axis-aligned solid box as a 6-plane Standard-format brush.

    Winding/point order mirrors a known-good box from occlusion-test.map so the
    plane normals face outward (interior behind each plane).
    """
    s = lambda t: f"{t} 0 0 0 1 1"
    return (
        "{\n"
        f"( {x0} {y1} {z0} ) ( {x0} {y0} {z1} ) ( {x0} {y0} {z0} ) {s(tex_side)}\n"   # -X
        f"( {x0} {y0} {z0} ) ( {x1} {y0} {z1} ) ( {x1} {y0} {z0} ) {s(tex_side)}\n"   # -Y
        f"( {x0} {y0} {z0} ) ( {x1} {y1} {z0} ) ( {x0} {y1} {z0} ) {s(tex_bottom)}\n" # -Z
        f"( {x0} {y1} {z1} ) ( {x1} {y0} {z1} ) ( {x0} {y0} {z1} ) {s(tex_top)}\n"     # +Z
        f"( {x1} {y1} {z0} ) ( {x0} {y1} {z1} ) ( {x0} {y1} {z0} ) {s(tex_side)}\n"   # +Y
        f"( {x1} {y0} {z0} ) ( {x1} {y1} {z1} ) ( {x1} {y1} {z0} ) {s(tex_side)}\n"   # +X
        "}\n"
    )


def oriented_box_brush(cx, cy, dx, dy, length, width, z0, z1,
                       tex_side, tex_top, tex_bottom):
    """An XY-rotated rectangular prism using Standard-map brush planes.

    ``(dx, dy)`` is the longitudinal direction.  Keeping the prism convex lets
    corridor legs be diagonal without changing the BSP-facing source format.
    """
    norm = math.hypot(dx, dy)
    if norm == 0:
        raise ValueError("oriented box direction must be non-zero")
    ux, uy = dx / norm, dy / norm
    vx, vy = -uy, ux
    half_l, half_w = length / 2, width / 2

    def point(s, t, z):
        return (cx + ux * s + vx * t, cy + uy * s + vy * t, z)

    def fmt(point):
        return "( {:.3f} {:.3f} {:.3f} )".format(*point)

    p = point
    s = lambda t: f"{t} 0 0 0 1 1"
    return (
        "{\n"
        f"{fmt(p(-half_l, half_w, z0))} {fmt(p(-half_l, -half_w, z1))} {fmt(p(-half_l, -half_w, z0))} {s(tex_side)}\n"
        f"{fmt(p(-half_l, -half_w, z0))} {fmt(p(half_l, -half_w, z1))} {fmt(p(half_l, -half_w, z0))} {s(tex_side)}\n"
        f"{fmt(p(-half_l, -half_w, z0))} {fmt(p(half_l, half_w, z0))} {fmt(p(-half_l, half_w, z0))} {s(tex_bottom)}\n"
        f"{fmt(p(-half_l, half_w, z1))} {fmt(p(half_l, -half_w, z1))} {fmt(p(-half_l, -half_w, z1))} {s(tex_top)}\n"
        f"{fmt(p(half_l, half_w, z0))} {fmt(p(-half_l, half_w, z1))} {fmt(p(-half_l, half_w, z0))} {s(tex_side)}\n"
        f"{fmt(p(half_l, -half_w, z0))} {fmt(p(half_l, half_w, z1))} {fmt(p(half_l, half_w, z0))} {s(tex_side)}\n"
        "}\n"
    )


def room_bounds(starts, index):
    """Return the solid outer span of one room on a lattice axis."""
    return starts[index], starts[index] + PITCH_XY


def emit_reserved_corridor_grid(brushes, x0s, y0s, zf, tex, junction_seed,
                                arena_at=None, hallway_lights=None):
    """Emit the one-storey corridor network that occupies reserved XY bands.

    The vertical bands span a whole map row; horizontal bands fill only the
    room columns, so their floor/roof brushes meet at faces rather than overlap
    at every junction.  Room walls bound these bands on both sides.  Therefore
    every door opens from a room into allocated corridor airspace, never into a
    neighbouring room or a wall that the corridor also occupies.
    """
    nx, ny = len(x0s), len(y0s)
    arena_at = arena_at or (lambda _i, _j: False)
    z0, z1 = zf - SLAB_T // 2, zf + SLAB_T // 2
    roof0 = zf + STORY_H
    # The playable corridor remains one-storey high (its visible underside is
    # roof0), but the solid roof continues through the unused upper-storey band
    # and overlaps the next room slab. That makes each reserved band a true
    # solid separator above the hallway rather than a thin ceiling merely
    # touching tall-room walls at T-junctions.
    roof1 = zf + PITCH_Z
    def has_guide_fin(i, j):
        """Whether cross-junction (i, j) carries a diagonal guide fin."""
        return ((i * 11 + j * 7 + junction_seed) % 3 == 0
                and not all(arena_at(ii, jj)
                            for ii in (i, i + 1) for jj in (j, j + 1)))

    def floor_and_roof(ax0, ay0, ax1, ay1, finned_junction=False):
        brushes.append(box_brush(ax0, ay0, z0, ax1, ay1, z1, tex, tex, tex))
        brushes.append(box_brush(ax0, ay0, roof0, ax1, ay1, roof1, tex, tex, tex))
        if hallway_lights is None:
            return
        # Spots run down the band's long axis and stay centred across its
        # width. Spacing both axes by the same fraction walked them diagonally
        # off the centre line and buried some in walls.
        along_x = (ax1 - ax0) >= (ay1 - ay0)
        length = (ax1 - ax0) if along_x else (ay1 - ay0)
        count = max(1, math.ceil(length / HALLWAY_SPOT_SPACING))
        mid_x, mid_y = (ax0 + ax1) / 2, (ay0 + ay1) / 2
        for n in range(count):
            fraction = (n + 0.5) / count
            px = round(ax0 + (ax1 - ax0) * fraction) if along_x else round(mid_x)
            py = round(mid_y) if along_x else round(ay0 + (ay1 - ay0) * fraction)
            if finned_junction:
                # The fin is a full-height 45-degree slab through the junction
                # centre. A quarter-band step along x puts the spot about 68 u
                # from the fin's centre line, clear of its half thickness
                # either way the fin leans.
                px += CORRIDOR_BAND // 4
            hallway_lights.append(light_entity(
                "static", (px, py, roof0 - 24), (255, 244, 214),
                HALLWAY_SPOT_FALLOFF, HALLWAY_SPOT_INTENSITY, True, None,
                bake_only=False))

    # Split the north/south bands at every room/gap boundary. An arena consumes
    # a band only when it occupies both cells on the two sides; a band bordering
    # an arena is still a real corridor serving that arena's perimeter doorway.
    for i in range(nx - 1):
        for j in range(ny):
            if not (arena_at(i, j) and arena_at(i + 1, j)):
                floor_and_roof(x0s[i] + PITCH_XY, y0s[j],
                               x0s[i + 1], y0s[j] + PITCH_XY)
        for j in range(ny - 1):
            if not all(arena_at(ii, jj)
                       for ii in (i, i + 1) for jj in (j, j + 1)):
                floor_and_roof(x0s[i] + PITCH_XY, y0s[j] + PITCH_XY,
                               x0s[i + 1], y0s[j + 1],
                               finned_junction=has_guide_fin(i, j))
    # East/west bands only fill room columns, avoiding coplanar overlap with
    # north/south bands while retaining connected cross-junction airspace.
    for j in range(ny - 1):
        for i in range(nx):
            if not (arena_at(i, j) and arena_at(i, j + 1)):
                floor_and_roof(x0s[i], y0s[j] + PITCH_XY,
                               x0s[i] + PITCH_XY, y0s[j + 1])

    # A sparse 45-degree guide fin makes selected cross-junctions visibly
    # angled. It stays entirely inside the reserved intersection and leaves
    # generous passage on both sides, so it cannot cut into a room or seal the
    # corridor network.
    for j in range(ny - 1):
        for i in range(nx - 1):
            if not has_guide_fin(i, j):
                continue
            cx = (x0s[i] + PITCH_XY + x0s[i + 1]) / 2
            cy = (y0s[j] + PITCH_XY + y0s[j + 1]) / 2
            brushes.append(oriented_box_brush(
                cx, cy, 1, 1 if (i + j + junction_seed) % 2 else -1,
                CORRIDOR_GUIDE_LEN, CORRIDOR_GUIDE_T, zf, roof0,
                tex, tex, tex))


def wall_box(brushes, x0, y0, x1, y1, zf, zc, tex):
    """Solid wall slab spanning [x0,x1]x[y0,y1] over interior height [zf,zc]."""
    if x1 - x0 < 1 or y1 - y0 < 1:
        return
    brushes.append(box_brush(x0, y0, zf, x1, y1, zc, tex, tex, tex))


DOOR_SLOT_MARGIN = 96   # solid jamb kept at the wall ends when a door hugs a slot


def slot_center(lo, hi, slot):
    """Doorway center for one of two disjoint end-slots of a wall segment.

    slot 0 hugs the `lo` end, slot 1 hugs the `hi` end. The two slots never
    overlap (for our 1280-unit walls the openings are ~580 units apart), so if
    a room's two opposite-wall doorways use different slots there is no straight
    line of sight through that room. Maze edges alternate slots (see generate),
    which keeps any straight sightline to at most the two rooms a single doorway
    joins -- never a third.
    """
    off = DOOR_W // 2 + DOOR_SLOT_MARGIN
    if hi - lo <= 2 * off:                 # too short to offset: fall back to center
        return (lo + hi) // 2
    return lo + off if slot == 0 else hi - off


def uf_find(parent, a):
    """Union-find root with path compression (used to build the per-layer maze)."""
    while parent[a] != a:
        parent[a] = parent[parent[a]]
        a = parent[a]
    return a


def emit_wall(brushes, axis, line, lo, hi, zf, zc, dcenter, tex):
    """Emit a wall on an interior/edge boundary.

    `dcenter` is None for a solid wall, or the coordinate along [lo,hi] where a
    doorway opening is cut. axis 'x': wall on plane X=line, spanning Y in
    [lo,hi]. axis 'y': wall on plane Y=line, spanning X in [lo,hi]. The wall is
    WALL_T thick, centered on `line`. Interior height [zf,zc].
    """
    h = WALL_T // 2
    if dcenter is None:
        if axis == "x":
            wall_box(brushes, line - h, lo, line + h, hi, zf, zc, tex)
        else:
            wall_box(brushes, lo, line - h, hi, line + h, zf, zc, tex)
        return

    # Full-thickness doorway at `dcenter`: split into two jambs + a lintel.
    d0, d1 = dcenter - DOOR_W // 2, dcenter + DOOR_W // 2
    ztop = zf + DOOR_H
    if axis == "x":
        wall_box(brushes, line - h, lo, line + h, d0, zf, zc, tex)       # jamb low
        wall_box(brushes, line - h, d1, line + h, hi, zf, zc, tex)       # jamb high
        wall_box(brushes, line - h, d0, line + h, d1, ztop, zc, tex)     # lintel
    else:
        wall_box(brushes, lo, line - h, d0, line + h, zf, zc, tex)
        wall_box(brushes, d1, line - h, hi, line + h, zf, zc, tex)
        wall_box(brushes, d0, line - h, d1, line + h, ztop, zc, tex)


def emit_slab(brushes, x0, y0, x1, y1, zc, holed, ftex, ctex):
    """Horizontal slab centered on Z=zc over footprint [x0,x1]x[y0,y1].

    When `holed`, a centered square shaft is carved (slab split into 4 rims)
    to portal-connect the room below to the room above.
    """
    h = SLAB_T // 2
    z0, z1 = zc - h, zc + h
    if not holed:
        brushes.append(box_brush(x0, y0, z0, x1, y1, z1, ftex, ftex, ctex))
        return
    cx, cy = (x0 + x1) // 2, (y0 + y1) // 2
    a0, a1 = cx - SHAFT // 2, cx + SHAFT // 2
    b0, b1 = cy - SHAFT // 2, cy + SHAFT // 2
    # four rims around the hole
    brushes.append(box_brush(x0, y0, z0, x1, b0, z1, ftex, ftex, ctex))
    brushes.append(box_brush(x0, b1, z0, x1, y1, z1, ftex, ftex, ctex))
    brushes.append(box_brush(x0, b0, z0, a0, b1, z1, ftex, ftex, ctex))
    brushes.append(box_brush(a1, b0, z0, x1, b1, z1, ftex, ftex, ctex))


def tile_layer(nx, ny, rng, blocked):
    """Assign one isolated room footprint to every unblocked lattice cell.

    The old 1x1..2x2 greedy tiling merged cells. That is incompatible with
    reserved corridor bands: a merged room would either consume a band or leave
    a corridor passing through its interior. Ordinary rooms are consequently
    uniform here; arenas remain the intentional multi-cell room type.
    """
    room = {}
    rid = 0
    for j in range(ny):
        for i in range(nx):
            if (i, j) in blocked:
                continue
            room[(i, j)] = rid
            rid += 1
    return room


def emit_crate_stack(brushes, x0i, y0i, x1i, y1i, zf, zc, tex, rng):
    """Pile crate cubes on the floor inside the room interior rect.

    The base is placed clear of the walls by CRATE_MARGIN; upper crates jitter
    slightly for a messy-pile silhouette (better shadow shapes). Stack height is
    capped so the top crate stays under the ceiling `zc` -- otherwise a tall
    stack pokes through the ceiling slab and can engulf the ceiling light (which
    then bakes "inside a solid leaf"). Boxes are solid world brushes; minor
    overlaps between stacked crates are harmless (the BSP unions solids).
    """
    e = CRATE_EDGE
    # interior rect the base may occupy (so the whole crate stays off the walls)
    bx0, bx1 = x0i + CRATE_MARGIN, x1i - CRATE_MARGIN - e
    by0, by1 = y0i + CRATE_MARGIN, y1i - CRATE_MARGIN - e
    if bx1 <= bx0 or by1 <= by0:
        return
    px = rng.randint(bx0, bx1)
    py = rng.randint(by0, by1)
    max_h = max(1, (zc - zf - 32) // e)             # fit under the ceiling
    height = rng.randint(1, min(3, max_h))
    for n in range(height):
        jx = rng.randint(-e // 4, e // 4) if n else 0
        jy = rng.randint(-e // 4, e // 4) if n else 0
        cx0 = max(x0i + 8, min(px + jx, x1i - e - 8))
        cy0 = max(y0i + 8, min(py + jy, y1i - e - 8))
        cz0 = zf + n * e
        brushes.append(box_brush(cx0, cy0, cz0, cx0 + e, cy0 + e, cz0 + e,
                                 tex, tex, tex))
    return (px, py)                                 # base xy, for light avoidance


# --- Vertical traversal: jump-stair spirals through shafts -----------------
# A shaft is only a HOLE in the slab. With the player's ~20-unit auto-step
# (stepHeight 0.5 m) against a 384-unit floor-to-floor rise, a bare hole cannot
# be climbed -- you can fall DOWN one but never up. There is no ladder entity in
# the engine, so vertical traversal has to be geometric: we thread a compact
# spiral of *jumpable* platforms up through each shaft (or, with `--lifts`, a
# ping-pong lift platform -- see emit_lift). Each step rises STAIR_RISE < the
# player's jump apex, so it is reachable in one hop, and the rising spiral is a
# visible structure that MARKS the otherwise easy-to-miss ceiling gap. The
# shaft's centre column is kept clear so the air portal that connects the two
# layers (and stops the flood-fill from sealing the upper layer) stays open.
STAIR_RISE = 48      # vertical gain per step (Quake u). Jump apex ~= 60 u
# (jump_velocity 5.5 m/s vs g 9.81 m/s^2), so 48 u clears
                     # with margin while still climbing a 640 u layer in 14 hops.
STAIR_R = 96         # spiral ring radius (platform centre from shaft centre)
STAIR_HALF = 56      # platform half-extent -> 112 u square (player dia ~= 31 u)
STAIR_THICK = 24     # platform slab thickness


def emit_shaft_stairs(brushes, cx, cy, zf_low, climb, tex):
    """Spiral of jumpable platforms climbing `climb` units from floor `zf_low`,
    threaded up through a shaft hole centred at (cx, cy). Cycles the four sides
    of the hole (+X, +Y, -X, -Y) so the player corkscrews up; a final landing
    bridges the top step out to the solid upper-floor rim. Returns step count.
    """
    n = max(1, climb // STAIR_RISE)                 # 384 / 48 = 8 steps / storey
    ring = [(STAIR_R, 0), (0, STAIR_R), (-STAIR_R, 0), (0, -STAIR_R)]
    last_side = 0
    for s in range(n):
        last_side = s % 4
        dx, dy = ring[last_side]
        px, py = cx + dx, cy + dy
        ztop = zf_low + (s + 1) * STAIR_RISE
        brushes.append(box_brush(px - STAIR_HALF, py - STAIR_HALF, ztop - STAIR_THICK,
                                 px + STAIR_HALF, py + STAIR_HALF, ztop, tex, tex, tex))
    # Landing at the top, flush with the upper floor, bridging the last step out
    # past the hole rim (half-width SHAFT//2 = 192) so the player can step off.
    ztop = zf_low + climb
    inner = STAIR_R - STAIR_HALF                     # last step's inner edge
    reach = SHAFT // 2 + 28                          # just past the rim
    dx, dy = ring[last_side]
    if dx:                                           # +/-X side: extend along X
        x_lo, x_hi = (cx + inner, cx + reach) if dx > 0 else (cx - reach, cx - inner)
        brushes.append(box_brush(x_lo, cy - 80, ztop - STAIR_THICK,
                                 x_hi, cy + 80, ztop, tex, tex, tex))
    else:                                            # +/-Y side: extend along Y
        y_lo, y_hi = (cy + inner, cy + reach) if dy > 0 else (cy - reach, cy - inner)
        brushes.append(box_brush(cx - 80, y_lo, ztop - STAIR_THICK,
                                 cx + 80, y_hi, ztop, tex, tex, tex))
    return n


# --- Walkable staircases (arenas) ------------------------------------------
# A run of solid stepped boxes climbing `climb` units. Every riser is under the
# player's step height, so the run is WALKED (no jumping), which is what an
# arena's "stairway to move between levels" needs. Each step is a full-height
# block from the floor to its own top, so the run reads as a real staircase.
STAIR_WALK_RISE = 12   # tallest riser; the dev player's stepHeight is 0.5 m ~= 19.7 u
STAIR_WALK_DEPTH = 28  # tread depth per step


def walk_stair_steps(climb):
    """Fewest steps that climb `climb` with no riser over STAIR_WALK_RISE."""
    return max(1, math.ceil(climb / STAIR_WALK_RISE))


def emit_walk_stairs(brushes, base_x, base_y, axis, sign, cross_half, zf, climb, tex):
    """Straight walkable staircase from floor `zf` climbing `climb`.

    Ascends along `axis` ('x'/'y') in direction `sign` (+1/-1) starting at
    (base_x, base_y); each tread is `2*cross_half` wide across the run. The top
    tread lands on exactly `zf + climb`: a climb STAIR_WALK_RISE does not divide
    is spread over the risers in whole units, never left as a lip at the top.
    """
    n = walk_stair_steps(climb)
    for s in range(n):
        z_top = zf + climb * (s + 1) // n
        if axis == "x":
            a0 = base_x + sign * s * STAIR_WALK_DEPTH
            a1 = a0 + sign * STAIR_WALK_DEPTH
            x0, x1 = (a0, a1) if sign > 0 else (a1, a0)
            brushes.append(box_brush(x0, base_y - cross_half, zf,
                                     x1, base_y + cross_half, z_top, tex, tex, tex))
        else:
            a0 = base_y + sign * s * STAIR_WALK_DEPTH
            a1 = a0 + sign * STAIR_WALK_DEPTH
            y0, y1 = (a0, a1) if sign > 0 else (a1, a0)
            brushes.append(box_brush(base_x - cross_half, y0, zf,
                                     base_x + cross_half, y1, z_top, tex, tex, tex))


# --- Arenas ----------------------------------------------------------------
ARENA_MEZZ_WALK = 384   # width of the mezzanine walkway ring around the gap
ARENA_STAIR_HALF = 128  # half-width of the arena staircase run

# Arena minimum footprint: a regulation NFL football field. The engine's world
# unit is one inch (1 map unit = 0.0254 m, exact; build_pipeline.md "Unit
# scale"), and this generator emits map/Quake units, so 1 emitted unit == 1 inch.
# An NFL field including both end zones is 360 ft x 160 ft (120 yd x 53.33 yd)
# == 4320 in x 1920 in. An arena must be no smaller than that; we measure the
# floor on the arena's INTERIOR (playable) footprint -- the walkable area inside
# the perimeter walls -- so the player really does get a field-sized space.
NFL_FIELD_LONG_U = 360 * 12    # 4320 world units (inches): length incl. end zones
NFL_FIELD_SHORT_U = 160 * 12   # 1920 world units (inches): width


def arena_cell_span():
    """(aw, ah) cells an arena must span so its INTERIOR clears an NFL field.

    An arena consumes the corridor bands inside its own footprint, so its outer
    extent is `span * LATTICE_PITCH_XY - CORRIDOR_BAND`. Subtracting WALL_T for
    the perimeter walls gives its playable interior. Solving that expression
    against the field dimensions gives the minimum span. At the stock sizes this
    is still 4 x 2 cells, comfortably above 4320 x 1920 u. The floor of 2 keeps
    the two-storey mezzanine/staircase geometry well-formed.
    """
    def span_for(length):
        return math.ceil((length + WALL_T + CORRIDOR_BAND) / LATTICE_PITCH_XY)

    aw = max(2, span_for(NFL_FIELD_LONG_U))
    ah = max(2, span_for(NFL_FIELD_SHORT_U))
    return aw, ah


def plan_arenas(nx, ny, nz, n_arenas, spawn_cell):
    """Reserve up to `n_arenas` non-overlapping arena footprints.

    Each footprint is `aw x ah` cells (see `arena_cell_span`) sized so the
    arena interior is never smaller than a regulation NFL football field. Every
    arena stays fully interior (its footprint and a one-cell frame around it are
    inside the grid) so all four side walls face a neighbouring room -- never
    the exterior -- and never covers the player spawn cell. A lattice cell is
    already two storeys tall, so arenas occupy one such cell layer. Returns a
    list of arena dicts. Grids too small to seat one
    field-sized arena (plus its frame) yield an empty list -- the caller warns.
    """
    if n_arenas <= 0:
        return []
    aw, ah = arena_cell_span()
    alayers = 1
    arenas = []
    reserved = set()
    # Candidate lower-left corners keeping the aw x ah footprint one cell off
    # every grid edge (interior neighbours on all four sides).
    cands = [(i0, j0)
             for j0 in range(1, ny - ah)
             for i0 in range(1, nx - aw)]
    rng = random.Random(0x5710 + nx * 131 + ny)
    rng.shuffle(cands)
    for (i0, j0) in cands:
        if len(arenas) >= n_arenas:
            break
        i1, j1 = i0 + aw, j0 + ah
        cells = {(i, j) for j in range(j0, j1) for i in range(i0, i1)}
        # Keep arenas apart (a one-cell gap) and clear of the spawn column.
        halo = {(i, j) for j in range(j0 - 1, j1 + 1) for i in range(i0 - 1, i1 + 1)}
        if halo & reserved:
            continue
        if (spawn_cell[0], spawn_cell[1]) in cells:
            continue
        reserved |= cells
        arenas.append(dict(i0=i0, j0=j0, i1=i1, j1=j1, k0=0, k1=alayers))
    return arenas


def emit_arena(brushes, X, X_END, Y, Y_END, Z, arena, rng):
    """Emit one arena's shell + mezzanine + staircase and return placement info.

    Geometry: four full-height perimeter walls each holding one ground-level
    entryway, a solid floor and ceiling, one mezzanine ledge (footprint minus a
    wide central gap) at the interior layer boundary, and a walkable staircase
    from the floor up to that ledge. Interior vertical walls and the interior
    slab are omitted, so the whole block is one open two-storey volume.

    Returns a dict describing the arena's lightable/placeable space (interior
    rect, floor and ceiling Z, mezzanine top Z) for the content phase.
    """
    i0, j0, i1, j1 = arena["i0"], arena["j0"], arena["i1"], arena["j1"]
    k0, k1 = arena["k0"], arena["k1"]
    # An arena is the intentional exception to ordinary one-cell rooms: it
    # consumes the bands inside its reserved multi-cell footprint, leaving its
    # outer perimeter walls facing the surrounding corridor grid.
    x0, x1 = X[i0], X_END[i1 - 1]
    y0, y1 = Y[j0], Y_END[j1 - 1]
    zf = Z[k0] + SLAB_T // 2             # interior floor top
    zc = Z[k1] - SLAB_T // 2             # interior ceiling bottom
    wtex = pick(WALL_TEX, i0 + j0)
    ftex = pick(FLOOR_TEX, i0 + j0)
    ctex = pick(CEIL_TEX, i0 + j0)

    # Perimeter walls, each with a single ground-level entryway at its midpoint.
    emit_wall(brushes, "x", x0, y0, y1, zf, zc, (y0 + y1) // 2, wtex)   # -X side
    emit_wall(brushes, "x", x1, y0, y1, zf, zc, (y0 + y1) // 2, wtex)   # +X side
    emit_wall(brushes, "y", y0, x0, x1, zf, zc, (x0 + x1) // 2, wtex)   # -Y side
    emit_wall(brushes, "y", y1, x0, x1, zf, zc, (x0 + x1) // 2, wtex)   # +Y side

    # Solid floor and ceiling over the whole footprint (the shell's seal).
    zfl = Z[k0]
    brushes.append(box_brush(x0, y0, zfl - SLAB_T // 2, x1, y1, zfl + SLAB_T // 2,
                             ftex, ftex, ctex))
    zcl = Z[k1]
    brushes.append(box_brush(x0, y0, zcl - SLAB_T // 2, x1, y1, zcl + SLAB_T // 2,
                             ftex, ftex, ctex))

    # Mezzanine at the first-storey height: footprint minus a wide centred gap,
    # so an upper-level player can jump down through it.  A lattice cell now
    # contains both storeys, rather than borrowing a neighbouring cell layer.
    zm = zf + STORY_H
    mz0, mz1 = zm - SLAB_T // 2, zm + SLAB_T // 2
    g0x, g1x = x0 + ARENA_MEZZ_WALK, x1 - ARENA_MEZZ_WALK
    g0y, g1y = y0 + ARENA_MEZZ_WALK, y1 - ARENA_MEZZ_WALK
    brushes.append(box_brush(x0, y0, mz0, x1, g0y, mz1, ftex, ftex, ctex))       # -Y rim
    brushes.append(box_brush(x0, g1y, mz0, x1, y1, mz1, ftex, ftex, ctex))       # +Y rim
    brushes.append(box_brush(x0, g0y, mz0, g0x, g1y, mz1, ftex, ftex, ctex))     # -X rim
    brushes.append(box_brush(g1x, g0y, mz0, x1, g1y, mz1, ftex, ftex, ctex))     # +X rim

    # Walkable staircase from the floor up to the mezzanine top. It stands in
    # the open gap, in the corner of the +Y and -X rims, so only the arena
    # ceiling is above it: a run under a rim slab ends with the player's head
    # against its underside. It ascends in -X with one side against the +Y rim
    # and its level top tread against the -X rim, so the player steps off ahead
    # or sideways. The +Y corner is also clear of the pools the committed
    # `--preset env-volumes` map scatters in its arena; the -Y one is not.
    mtop = mz1                                       # mezzanine walking surface
    climb = mtop - zf
    base_x = g0x + walk_stair_steps(climb) * STAIR_WALK_DEPTH
    emit_walk_stairs(brushes, base_x, g1y - ARENA_STAIR_HALF, "x", -1,
                     ARENA_STAIR_HALF, zf, climb, wtex)

    return dict(
        x0i=x0 + WALL_T // 2, x1i=x1 - WALL_T // 2,
        y0i=y0 + WALL_T // 2, y1i=y1 - WALL_T // 2,
        floor_z=zf, ceil_z=zc, mezz_z=mtop,
        gap=(g0x, g0y, g1x, g1y),
    )


ARENA_SPAWN_CLEARANCE = 64   # arena spawns keep this far off the walls and the gap


def arena_floor_strips(x0i, x1i, y0i, y1i, gap):
    """Arena floor boxes `(x0, x1, y0, y1)` a spawn may use.

    The floor under the mezzanine ring, clear of the drop gap's footprint (the
    staircase stands in it): the +Y strip and the two side strips. The -Y strip
    stays unused so committed maps keep their arena spawns.
    """
    g0x, g0y, g1x, g1y = gap
    c = ARENA_SPAWN_CLEARANCE
    boxes = [(x0i + c, x1i - c, g1y + c, y1i - c),      # +Y, full width
             (x0i + c, g0x - c, g0y + c, g1y - c),      # -X side
             (g1x + c, x1i - c, g0y + c, g1y - c)]      # +X side
    return [b for b in boxes if b[0] <= b[1] and b[2] <= b[3]]


def sample_floor_box(boxes, zf, rng):
    """A uniform point over the union of disjoint boxes, at floor height `zf`."""
    areas = [(x1 - x0 + 1) * (y1 - y0 + 1) for x0, x1, y0, y1 in boxes]
    x0, x1, y0, y1 = rng.choices(boxes, weights=areas)[0]
    return rng.randint(x0, x1), rng.randint(y0, y1), zf


# --- Scattered ceiling lights ----------------------------------------------
LIGHT_MARGIN = 192          # keep scattered lights this far off the interior walls
LIGHT_CRATE_CLEARANCE = 200 # keep a light at least this far (manhattan) from a crate

# Per-room cap on *promotable* baked lights -- lights kept as runtime entities
# (`_bake_only 0`) rather than folded into the lightmap (`_bake_only 1`). The
# normal room contract has none; only explicit animated coverage lights are
# promotable, so the small cap prevents that opt-in from turning into a runtime
# lighting load.
MAX_PROMOTABLE_PER_ROOM = 3

# Every normally lit room has four bright baked spots and one intentionally dim
# bake-only point fill. The point prevents completely black corners without
# becoming a fifth dominant fixture.
DIM_POINT_INTENSITY = 80
SPOT_INTENSITY = 220


def scatter_light_xy(lx0, lx1, ly0, ly1, crate_bases, rng):
    """Pick a ceiling-light xy inside the inset rect, biased away from crate
    stacks so a spotlight does not bake itself 'inside' a crate. Falls back to
    the rect centre when it is too small to scatter."""
    if lx1 <= lx0 or ly1 <= ly0:
        return (lx0 + lx1) // 2, (ly0 + ly1) // 2
    best = None
    for _ in range(8):
        px = rng.randint(lx0, lx1)
        py = rng.randint(ly0, ly1)
        clear = min((abs(px - bx) + abs(py - by) for bx, by in crate_bases),
                    default=10 ** 9)
        if best is None or clear > best[0]:
            best = (clear, px, py)
        if clear >= LIGHT_CRATE_CLEARANCE:
            break
    return best[1], best[2]


def light_entity(mode, origin, color, falloff, intensity, spot, rng,
                 animate=None, bake_only=False, carrier=None, style=0):
    """Return a light entity block (list of "key value" lines + classname).

    mode: 'dynamic' -> light_dynamic / light_dynamic_spot (runtime, unbaked:
          stresses the per-frame forward light loop + shadow pools, no bake).
    mode: 'static'  -> light (baked: stresses the lightmap + SH bake).

    `animate` (static lights only) selects an animation:
      'kvp'    -> an authored `brightness_curve` pulse, baked at compile time.
      'script' -> tagged `warren_script_pulse`; the data script drives the pulse
                  at runtime via setLightAnimation (which reserves the animated
                  bake automatically).
    `bake_only` marks a `_bake_only 1` fixture (bakes, no runtime entity).
    `carrier` attaches a dynamic light to a named kinematic mover.
    `style` picks a Quake flicker or pulse preset; 0 is steady.
    """
    cr, cg, cb = color
    if carrier and mode != "dynamic":
        raise ValueError("only dynamic lights can be carried by movers")
    if mode == "static":
        cls = "light"
        # `_light_size` is the bake-only emitter radius (metres) that drives the
        # soft-shadow penumbra. The default 0.25 m is sub-texel at our coarse
        # lightmap density, so shadows bake hard; 0.75 m gives a visibly soft
        # penumbra and exercises the (expensive) soft-shadow bake path.
        extra = ['"_bake_only" "1"' if bake_only else '"_bake_only" "0"',
                 '"_shadow_type" "static_light_map"',
                 '"_light_size" "0.75"']
    else:
        cls = "light_dynamic_spot" if spot else "light_dynamic"
        extra = []
    if spot:
        cls = "light_spot" if mode == "static" else "light_dynamic_spot"
        extra += ['"_cone" "30"', '"_cone2" "48"', '"angles" "-90 0 0"']
    # Animation is a baked-light feature; runtime (dynamic) lights ignore it.
    if mode == "static" and animate == "kvp":
        # A one-period brightness pulse resampled by the compiler at 32 Hz.
        extra += ['"brightness_curve" "[0, 1.0] [800, 0.25] [1600, 1.0]"',
                  '"period_ms" "1600"']
    if mode == "static" and animate == "script":
        extra += [f'"_tags" "{SCRIPT_LIGHT_TAG}"']
    out = ["{", f'"classname" "{cls}"',
           f'"origin" "{origin[0]} {origin[1]} {origin[2]}"',
           f'"light" "{intensity}"', f'"_color" "{cr} {cg} {cb}"',
           f'"_falloff_range" "{falloff}"', '"delay" "0"', f'"style" "{style}"']
    out += extra
    if carrier:
        out.append(f'"carrier" "{carrier}"')
    out.append("}")
    return out


# --- Gameplay entities: enemies, weapon pickups, doors, lifts ---------------

def enemy_entity(origin, yaw, *tags):
    """A pre-placed reference AI enemy (health + mesh + behavior graph).
    `tags` join the tag every enemy carries."""
    return ["{", f'"classname" "{ENEMY_CLASS}"',
            f'"origin" "{origin[0]} {origin[1]} {origin[2]}"',
            f'"angles" "0 {yaw} 0"', f'"_tags" "{" ".join((ENEMY_TAG, *tags))}"', "}"]


def weapon_entity(origin, cls):
    """A pre-placed wieldable weapon pickup (touchable world item).

    Its model faces its TrenchBroom arrow; 180 keeps the facing the committed
    stress baselines were measured with.
    """
    return ["{", f'"classname" "{cls}"',
            f'"origin" "{origin[0]} {origin[1]} {origin[2]}"',
            '"angles" "0 180 0"', "}"]


def door_entities(idx, axis, line, dcenter, zf, tag, activation):
    """A sliding automatic door filling a maze doorway.

    Returns a list of entity blocks: the `kinematic_mover` door leaf (authored
    shut, sliding up out of the opening), its two waypoints, and a
    `trigger_volume` in the passage that opens it (`auto_close_ms` shuts it).
    `activation` is either `touch` or `use`; the latter requires the player's
    action button while they overlap the same two-sided passage volume.
    axis 'x' => wall on X=line, opening in Y at dcenter; 'y' => the transpose.
    """
    h = WALL_T // 2
    d0, d1 = dcenter - DOOR_W // 2, dcenter + DOOR_W // 2
    r = DOOR_TRIGGER_REACH
    if axis == "x":
        bx0, by0, bx1, by1 = line - h, d0, line + h, d1
        tx0, ty0, tx1, ty1 = line - r, d0, line + r, d1
    else:
        bx0, by0, bx1, by1 = d0, line - h, d1, line + h
        tx0, ty0, tx1, ty1 = d0, line - r, d1, line + r
    cz = zf + DOOR_H // 2
    cx, cy = (bx0 + bx1) // 2, (by0 + by1) // 2
    shut = f"warren_door_{idx}_shut"
    opn = f"warren_door_{idx}_open"

    mover = ["{", '"classname" "kinematic_mover"', f'"path" "{shut}"',
             '"speed" "4"', '"move_mode" "once"', '"start_on_spawn" "0"',
             '"auto_close_ms" "2500"', '"block_policy" "reverse"',
             f'"_tags" "{tag}"']
    mover += box_brush(bx0, by0, zf, bx1, by1, zf + DOOR_H,
                       MOVER_TEX, MOVER_TEX, MOVER_TEX).rstrip("\n").split("\n")
    mover.append("}")

    wp_shut = ["{", '"classname" "kinematic_waypoint"', f'"name" "{shut}"',
               f'"next" "{opn}"', f'"origin" "{cx} {cy} {cz}"', "}"]
    wp_open = ["{", '"classname" "kinematic_waypoint"', f'"name" "{opn}"',
               f'"origin" "{cx} {cy} {cz + DOOR_H}"', "}"]

    trig = ["{", '"classname" "trigger_volume"', f'"activation" "{activation}"',
            f'"target_tag" "{tag}"', '"command" "start"',
            '"fire_mode" "multiple"', '"rearm_ms" "3000"']
    trig += box_brush(tx0, ty0, zf, tx1, ty1, zf + DOOR_H,
                      MOVER_TEX, MOVER_TEX, MOVER_TEX).rstrip("\n").split("\n")
    trig.append("}")
    return [mover, wp_shut, wp_open, trig]


# A closet is a small, sealed pod built inside an existing tall room. Its door
# pulls out into the parent room rather than up through the closet lintel, so
# the mover never intersects static brushwork at either waypoint.
CLOSET_W = 512
CLOSET_D = 384
CLOSET_WALL_T = 40
CLOSET_TRIGGER_REACH = 256
CLOSET_ENEMY_COUNT = 2


def move_lights_out_of_closet(lights, cx, front_y, zf, zc):
    """Move room lights that landed inside a closet pod out to its front.

    Room lights are scattered before closets are chosen, so one can sit in a
    pod wall (buried in solid: the compiler drops it) or in the sealed pod.
    Lights are moved after the fact, without drawing from the room RNG, so
    every other entity in the map stays where it was.
    """
    x0, x1 = cx - CLOSET_W // 2, cx + CLOSET_W // 2
    y0, y1 = front_y, front_y + CLOSET_D
    for light in lights:
        for n, line in enumerate(light):
            if not line.startswith('"origin" '):
                continue
            tx, ty, tz = line.split('"')[3].split()
            px, py, pz = float(tx), float(ty), float(tz)
            if x0 <= px <= x1 and y0 <= py <= y1 and zf <= pz <= zc:
                # LIGHT_MARGIN in front of the pod still clears the room's
                # front wall by the same scatter margin. x and z keep their
                # source text so the output stays byte-stable.
                light[n] = f'"origin" "{tx} {y0 - (CLOSET_TRIGGER_REACH - LIGHT_MARGIN)} {tz}"'


def monster_closet_entities(idx, cx, front_y, zf, zc):
    """Return (static_brushes, entities) for one touch-activated monster closet.

    The trigger simultaneously starts the tagged door directly and fires a
    uniquely named data-script reaction, which in turn activates only this
    closet's `entity_spawner`.  The once-only trigger makes the reveal and
    spawn deterministic even if a player revisits the doorway.
    """
    x0, x1 = cx - CLOSET_W // 2, cx + CLOSET_W // 2
    y0, y1 = front_y, front_y + CLOSET_D
    d0, d1 = cx - DOOR_W // 2, cx + DOOR_W // 2
    ztop = zf + DOOR_H
    tex = MOVER_TEX
    brushes = [
        box_brush(x0, y0, zf, x0 + CLOSET_WALL_T, y1, zc, tex, tex, tex),
        box_brush(x1 - CLOSET_WALL_T, y0, zf, x1, y1, zc, tex, tex, tex),
        box_brush(x0, y1 - CLOSET_WALL_T, zf, x1, y1, zc, tex, tex, tex),
        box_brush(x0 + CLOSET_WALL_T, y0, ztop,
                  x1 - CLOSET_WALL_T, y0 + CLOSET_WALL_T, zc, tex, tex, tex),
        box_brush(x0 + CLOSET_WALL_T, y0, zf, d0, y0 + CLOSET_WALL_T, ztop,
                  tex, tex, tex),
        box_brush(d1, y0, zf, x1 - CLOSET_WALL_T, y0 + CLOSET_WALL_T, ztop,
                  tex, tex, tex),
    ]
    tag = f"warren_closet_door_{idx}"
    spawner_tag = f"warren_closet_spawner_{idx}"
    shut = f"warren_closet_{idx}_shut"
    opn = f"warren_closet_{idx}_open"
    door_cy = y0 + CLOSET_WALL_T // 2
    door_cz = zf + DOOR_H // 2
    mover = ["{", '"classname" "kinematic_mover"', f'"path" "{shut}"',
             '"speed" "4"', '"move_mode" "once"', '"start_on_spawn" "0"',
             '"block_policy" "reverse"', f'"_tags" "{tag}"']
    mover += box_brush(d0, y0, zf, d1, y0 + CLOSET_WALL_T, ztop,
                       tex, tex, tex).rstrip("\n").split("\n")
    mover.append("}")
    trigger = ["{", '"classname" "trigger_volume"',
               f'"name" "warren_closet_trigger_{idx}"', '"activation" "touch"',
               f'"target_tag" "{tag}"', '"command" "start"',
               f'"on_fire" "warren.closet.{idx}.spawn"',
               '"fire_mode" "once"', '"enabled_on_spawn" "1"']
    trigger += box_brush(d0, y0 - CLOSET_TRIGGER_REACH, zf,
                         d1, y0 + CLOSET_WALL_T, ztop,
                         tex, tex, tex).rstrip("\n").split("\n")
    trigger.append("}")
    # Spawned enemies face the spawner's TrenchBroom arrow and fan out beside
    # it; 0 keeps the facing and fan side the committed stress baselines were
    # measured with.
    spawner = ["{", '"classname" "entity_spawner"',
               f'"origin" "{cx} {y1 - 96} {zf + 16}"', '"angles" "0 0 0"',
               f'"archetype" "{ENEMY_CLASS}"', f'"count" "{CLOSET_ENEMY_COUNT}"',
               f'"_tags" "{spawner_tag}"', f'"spawned_tags" "{ENEMY_TAG}"', "}"]
    return brushes, [mover,
                      ["{", '"classname" "kinematic_waypoint"', f'"name" "{shut}"',
                       f'"next" "{opn}"', f'"origin" "{cx} {door_cy} {door_cz}"', "}"],
                      ["{", '"classname" "kinematic_waypoint"', f'"name" "{opn}"',
                       f'"origin" "{cx} {door_cy - DOOR_W - 32} {door_cz}"', "}"],
                      trigger, spawner]


LIFT_HALF = 168      # car half-extent (< SHAFT//2 = 192, fits the hole)
LIFT_FLOOR_T = 24
LIFT_WALL_T = 40
LIFT_CAR_H = STORY_H
LIFT_CEIL_T = 24


def lift_entities(idx, cx, cy, zf_low, climb, tag, carry_light=None):
    """A multi-brush, ping-pong elevator car between two room layers.

    The floor, three cabin walls, and ceiling belong to one `kinematic_mover`,
    which is the engine's supported moving-group form.  Every other car gets a
    carried dynamic cabin light to exercise the mover/light binding path;
    `carry_light` overrides that (the zoned map lights every car).
    """
    z0 = zf_low
    z1 = z0 + LIFT_FLOOR_T
    cz = z0 + LIFT_FLOOR_T // 2
    low = f"warren_lift_{idx}_low"
    high = f"warren_lift_{idx}_high"
    name = f"warren_lift_{idx}"
    mover = ["{", '"classname" "kinematic_mover"', f'"name" "{name}"',
             f'"path" "{low}"',
             '"speed" "6"', '"wait_ms" "1400"', '"move_mode" "ping_pong"',
             '"start_on_spawn" "1"', '"block_policy" "reverse"',
             f'"_tags" "{tag}"']
    mover += box_brush(cx - LIFT_HALF, cy - LIFT_HALF, z0,
                       cx + LIFT_HALF, cy + LIFT_HALF, z1,
                       MOVER_TEX, MOVER_TEX, MOVER_TEX).rstrip("\n").split("\n")
    # Three walls leave the -Y face open for boarding from the shaft stair.
    wall_z1 = z0 + LIFT_CAR_H
    for x0, y0, x1, y1 in (
        (cx - LIFT_HALF, cy + LIFT_HALF - LIFT_WALL_T,
         cx + LIFT_HALF, cy + LIFT_HALF),
        (cx - LIFT_HALF, cy - LIFT_HALF,
         cx - LIFT_HALF + LIFT_WALL_T, cy + LIFT_HALF),
        (cx + LIFT_HALF - LIFT_WALL_T, cy - LIFT_HALF,
         cx + LIFT_HALF, cy + LIFT_HALF),
    ):
        mover += box_brush(x0, y0, z1, x1, y1, wall_z1,
                           MOVER_TEX, MOVER_TEX, MOVER_TEX).rstrip("\n").split("\n")
    mover += box_brush(cx - LIFT_HALF, cy - LIFT_HALF,
                       wall_z1, cx + LIFT_HALF, cy + LIFT_HALF,
                       wall_z1 + LIFT_CEIL_T,
                       MOVER_TEX, MOVER_TEX, MOVER_TEX).rstrip("\n").split("\n")
    mover.append("}")
    wp_low = ["{", '"classname" "kinematic_waypoint"', f'"name" "{low}"',
              f'"next" "{high}"', f'"origin" "{cx} {cy} {cz}"', "}"]
    wp_high = ["{", '"classname" "kinematic_waypoint"', f'"name" "{high}"',
               f'"origin" "{cx} {cy} {cz + climb}"', "}"]
    entities = [mover, wp_low, wp_high]
    if carry_light if carry_light is not None else idx % 2 == 0:
        entities.append(light_entity(
            "dynamic", (cx, cy, wall_z1 - 32), (140, 217, 255),
            600, 420, False, None, carrier=name))
    return entities


def generate(nx, ny, nz, seed, braid_prob, shaft_prob, lights_mode, light_every,
             crates_per_room, spot_frac, static_frac, lights_per_room, stairs,
             n_arenas, n_enemies, n_weapons, n_doors, door_activation, n_lifts,
             n_closets, animated_frac, n_env_volumes=0, n_emitters=0,
             emitter_rate_scale=1.0, zoned=False):
    rng = random.Random(seed)
    spot_stride = max(1, round(1.0 / spot_frac)) if spot_frac > 0 else 0
    # center the grid near origin
    ox = -(nx * LATTICE_PITCH_XY - CORRIDOR_BAND) // 2
    oy = -(ny * LATTICE_PITCH_XY - CORRIDOR_BAND) // 2
    oz = 0
    # X/Y hold room starts, not shared cell boundaries. Each following start is
    # separated by a real corridor band; X_END/Y_END hold the opposite room
    # walls. This distinction is the core reserved-airspace invariant.
    X = [ox + i * LATTICE_PITCH_XY for i in range(nx)]
    Y = [oy + j * LATTICE_PITCH_XY for j in range(ny)]
    X_END = [x + PITCH_XY for x in X]
    Y_END = [y + PITCH_XY for y in Y]
    Z = [oz + k * PITCH_Z for k in range(nz + 1)]

    # Player spawn cell (kept clear of arenas): interior of (min(1,nx-1), min(1,ny-1), 0).
    si, sj = min(1, nx - 1), min(1, ny - 1)

    # --- Reserve arenas out of the lattice ---------------------------------
    arenas = plan_arenas(nx, ny, nz, n_arenas, (si, sj))
    arena_cells = set()
    for a in arenas:
        for k in range(a["k0"], a["k1"]):
            for j in range(a["j0"], a["j1"]):
                for i in range(a["i0"], a["i1"]):
                    arena_cells.add((i, j, k))
    is_arena = lambda i, j, k: (i, j, k) in arena_cells
    # Boundaries (slabs) an arena owns: floor, mezzanine(s), ceiling.
    arena_slab_cells = set()
    for a in arenas:
        for k in range(a["k0"], a["k1"] + 1):
            for j in range(a["j0"], a["j1"]):
                for i in range(a["i0"], a["i1"]):
                    arena_slab_cells.add((k, i, j))

    # room id per cell, unique across layers (arena cells excluded)
    layers = []
    next_base = 0
    for k in range(nz):
        blocked = {(i, j) for (i, j, kk) in arena_cells if kk == k}
        rmap = tile_layer(nx, ny, rng, blocked)
        nrooms = (max(rmap.values()) + 1) if rmap else 0
        layers.append({c: next_base + r for c, r in rmap.items()})
        next_base += nrooms
    room_of = lambda i, j, k: layers[k][(i, j)]
    total_rooms = next_base

    # --- Connectivity planning: maze doors + staggered shafts --------------
    # Per layer, connect rooms with a randomized spanning tree (a "perfect"
    # maze) plus a few extra `braid_prob` loop doors, instead of dooring every
    # shared wall at random. This removes the long straight corridors the old
    # per-wall coin flip produced.
    #
    # Every doorway hugs one of two disjoint end-slots of its wall (slot_center).
    # To kill straight sightlines we alternate slots PER GRID LINE: the x-doors
    # sharing a grid row are walked left-to-right and assigned 0,1,0,1...; the
    # y-doors sharing a grid column likewise. Because rooms are at most two cells
    # wide, two consecutive doors in a row always flank a single shared room, so
    # that room's entry and exit doors land in disjoint slots -- a straight line
    # of sight can never cross a third room (you can still see through one
    # doorway into the single adjacent room). The two axes are independent
    # (x-doors slot along Y, y-doors along X), so no constraint couples them.
    # doors[(k, axis, i, j)] -> doorway center along the wall (absent => solid).
    # Boundaries touching an arena cell are skipped here (the arena owns its
    # perimeter walls and their entryways).
    doors = {}
    for k in range(nz):
        pair_bounds = {}   # (loRoom, hiRoom) -> [(boundary_key, lo, hi), ...]
        for j in range(ny):
            for i in range(nx):
                if is_arena(i, j, k):
                    continue
                r = layers[k][(i, j)]
                if i > 0 and not is_arena(i - 1, j, k) and layers[k][(i - 1, j)] != r:
                    p = tuple(sorted((r, layers[k][(i - 1, j)])))
                    pair_bounds.setdefault(p, []).append(
                        ((k, "x", i, j), Y[j], Y_END[j]))
                if j > 0 and not is_arena(i, j - 1, k) and layers[k][(i, j - 1)] != r:
                    p = tuple(sorted((r, layers[k][(i, j - 1)])))
                    pair_bounds.setdefault(p, []).append(
                        ((k, "y", i, j), X[i], X_END[i]))
        rooms_k = {layers[k][(i, j)]
                   for j in range(ny) for i in range(nx) if not is_arena(i, j, k)}
        # Randomized Kruskal: shuffle adjacencies; keep an edge if it joins two
        # components (a tree edge), else keep it only with braid_prob (a loop).
        parent = {r: r for r in rooms_k}
        chosen = []        # (key, lo, hi) for every door this layer (tree + braid)
        adj = list(pair_bounds.keys())
        rng.shuffle(adj)
        for a, b in adj:
            ra, rb = uf_find(parent, a), uf_find(parent, b)
            if ra != rb:
                parent[ra] = rb
            elif rng.random() >= braid_prob:
                continue
            chosen.append(rng.choice(pair_bounds[(a, b)]))

        # Slot every door by alternating along its grid line: x-doors (key axis
        # 'x') alternate down their row j by ascending i; y-doors alternate along
        # their column i by ascending j. Consecutive doors on a line flank one
        # shared room, so its two doors get opposite slots and never see through.
        x_by_row = {}
        y_by_col = {}
        for key, lo, hi in chosen:
            _, axis, i, j = key
            if axis == "x":
                x_by_row.setdefault(j, []).append((i, key, lo, hi))
            else:
                y_by_col.setdefault(i, []).append((j, key, lo, hi))
        for j, row in x_by_row.items():
            for n, (i, key, lo, hi) in enumerate(sorted(row)):
                doors[key] = slot_center(lo, hi, n & 1)
        for i, col in y_by_col.items():
            for n, (j, key, lo, hi) in enumerate(sorted(col)):
                doors[key] = slot_center(lo, hi, n & 1)

    # Vertical shafts: holes through interior slabs that portal-connect stacked
    # layers. The candidate cell pattern is shifted every layer (i+k, j+2k) so
    # holes never stack vertically -- no straight shaft-of-sight through a room
    # -- and at least one shaft per interior slab keeps the complex traversable.
    # Candidate cells inside an arena footprint are skipped (an arena has its own
    # vertical connection through the mezzanine gap).
    shafts = set()
    for k in range(1, nz):
        cands = [(i, j) for j in range(ny) for i in range(nx)
                 if (i + k) % 3 == 1 and (j + 2 * k) % 3 == 1
                 and not is_arena(i, j, k) and not is_arena(i, j, k - 1)]
        chosen = [c for c in cands if rng.random() < shaft_prob]
        if cands and not chosen:
            chosen = [rng.choice(cands)]
        for (i, j) in chosen:
            shafts.add((k, i, j))
    lift_shafts = set(sorted(shafts)[:max(0, n_lifts)])

    # Zoned layout (`--preset env-volumes`): every cell gets a zone whose
    # policy gates the placements below. Without zoning every cell is "mixed",
    # whose policy is never consulted, so un-zoned maps are unchanged.
    zone_of = {}
    if zoned:
        lift_cells = {(i, j, kk) for (k, i, j) in lift_shafts for kk in (k - 1, k)}
        zone_of = stress_zones.assign_zones(nx, ny, nz, arena_cells, lift_cells)
        # The maze may leave the doors zone no doorway a door can fill. Cut one
        # (no draw, so nothing else moves); door placement serves it first.
        force_door_zone_doorways(doors, zone_of, nx, ny, X, X_END, Y, Y_END)

    brushes = []
    # Hallway lights are static whenever the map uses a baked-light mode. The
    # explicit dynamic-only mode remains bake-free for renderer stress tests.
    corridor_lights = [] if lights_mode in ("static", "mixed") else None

    # Vertical room walls. Every ordinary room owns four walls; a selected maze
    # edge cuts matching door openings in the two room-to-corridor interfaces.
    # No room wall is shared with another room, so corridor airspace cannot cut
    # through either a room interior or a shared wall.
    for k in range(nz):
        zf = Z[k] + SLAB_T // 2
        zc = Z[k + 1] - SLAB_T // 2
        for j in range(ny):
            for i in range(nx):
                if is_arena(i, j, k):
                    continue
                r = room_of(i, j, k)
                wt = pick(WALL_TEX, r)               # wall texture varies by room
                emit_wall(brushes, "x", X[i], Y[j], Y_END[j], zf, zc,
                          doors.get((k, "x", i, j)) if i > 0 else None, wt)
                emit_wall(brushes, "x", X_END[i], Y[j], Y_END[j], zf, zc,
                          doors.get((k, "x", i + 1, j)) if i < nx - 1 else None, wt)
                emit_wall(brushes, "y", Y[j], X[i], X_END[i], zf, zc,
                          doors.get((k, "y", i, j)) if j > 0 else None, wt)
                emit_wall(brushes, "y", Y_END[j], X[i], X_END[i], zf, zc,
                          doors.get((k, "y", i, j + 1)) if j < ny - 1 else None, wt)

        # Ordinary rooms seal the exterior along their own spans. Bridge the
        # reserved corridor gaps on the four outer edges as well; without these
        # short pieces the corridor network would be open to the exterior at
        # every perimeter junction.
        for j in range(ny - 1):
            emit_wall(brushes, "x", X[0], Y_END[j], Y[j + 1], zf, zc, None,
                      pick(WALL_TEX, k + j))
            emit_wall(brushes, "x", X_END[-1], Y_END[j], Y[j + 1], zf, zc,
                      None, pick(WALL_TEX, k + j + nx))
        for i in range(nx - 1):
            emit_wall(brushes, "y", Y[0], X_END[i], X[i + 1], zf, zc, None,
                      pick(WALL_TEX, k + i))
            emit_wall(brushes, "y", Y_END[-1], X_END[i], X[i + 1], zf, zc,
                      None, pick(WALL_TEX, k + i + ny))

    # Room floor/ceiling slabs. Dedicated corridor floors/low roofs are emitted
    # separately below, filling every gap between these footprints without
    # overlapping them. Top and bottom boundaries are solid; interior room slabs
    # get sparse shafts so layers remain portal-connected.
    for k in range(nz + 1):
        for j in range(ny):
            for i in range(nx):
                if (k, i, j) in arena_slab_cells:
                    continue
                holed = (k, i, j) in shafts
                emit_slab(brushes, X[i], Y[j], X_END[i], Y_END[j], Z[k], holed,
                          pick(FLOOR_TEX, i + j), pick(CEIL_TEX, i + j + k))

    # The corridor grid is a sealed, lower-storey network in the reserved bands
    # between rooms. Cross-junctions naturally provide corners; sparse diagonal
    # guide fins provide angled treatment without entering room space.
    for k in range(nz):
        emit_reserved_corridor_grid(
            brushes, X, Y, Z[k] + SLAB_T // 2, pick(WALL_TEX, k), seed + k,
            lambda i, j, k=k: is_arena(i, j, k), corridor_lights)

    # Arenas: open two-storey volumes with entryways, a mezzanine ledge + gap,
    # and a walkable staircase. Placed after the lattice so they overwrite the
    # (skipped) cells they reserve.
    arena_rooms = []
    for a in arenas:
        arena_rooms.append(emit_arena(brushes, X, X_END, Y, Y_END, Z, a, rng))

    # Vertical traversal: thread a climbable jump-stair spiral up through every
    # shaft so the upper layers are reachable on foot (and the rising spiral
    # makes the easy-to-miss ceiling gap visible). Off by default? No -- a map
    # with unreachable upper layers is broken; --no-stairs opts out only if the
    # extra step brushes threaten a large grid's BSP-leaf budget. Shafts
    # chosen as lifts get a platform instead of stairs (below).
    nstairs = 0
    if stairs:
        for (k, i, j) in sorted(shafts):
            if (k, i, j) in lift_shafts:
                continue
            scx = (X[i] + X_END[i]) // 2
            scy = (Y[j] + Y_END[j]) // 2
            zf_low = Z[k - 1] + SLAB_T // 2
            stex = pick(WALL_TEX, k + i + j)
            nstairs += emit_shaft_stairs(brushes, scx, scy, zf_low, PITCH_Z, stex)

    spx = (X[si] + X_END[si]) // 2
    spy = (Y[sj] + Y_END[sj]) // 2
    spz = Z[0] + SLAB_T // 2 + 32

    # --- Per-room props: crate stacks + lights -----------------------------
    # Both need the room's interior rect, so invert cell -> room once (rooms are
    # single-layer). Arena cells are excluded (arenas are lit separately below).
    entities = []          # gameplay + light entity blocks (list-of-lines each)
    lights = corridor_lights or []  # kept separate only for the summary line
    n_script_lights = 0
    ncrates = 0
    room_rects = []        # (floor_z, ceil_z, x0i, x1i, y0i, y1i) for content placement
    # Shared animation budget (one-element list so callees can decrement it);
    # caps total animated baked lights at ANIMATED_LIGHT_CAP (see the const).
    anim_budget = [ANIMATED_LIGHT_CAP if animated_frac > 0 else 0]
    underwater_lights = bool(anim_budget[0]) and "animated" in zone_of.values()
    if underwater_lights:
        # The animated zone's underwater lights draw on the same budget.
        anim_budget[0] -= stress_zones.UNDERWATER_LIGHTS
    room_zones = []        # zone per room_rects entry (zoned maps)
    room_cell_of = []      # lattice cell per room_rects entry
    room_crates = []       # crate base xy per room_rects entry
    # Zoned maps always need the room bookkeeping: zone policy lights and
    # crates every room, and lifts and the zone index look rooms up by cell.
    if (zoned or lights_mode != "none" or crates_per_room > 0 or n_enemies
            or n_weapons or n_closets or n_env_volumes or n_emitters):
        room_cells = {}
        for k in range(nz):
            for (i, j), r in layers[k].items():
                room_cells.setdefault(r, (k, []))[1].append((i, j))
        nlit = len(lights)
        for r in sorted(room_cells):
            k, cells = room_cells[r]
            i0 = min(c[0] for c in cells); i1 = max(c[0] for c in cells)
            j0 = min(c[1] for c in cells); j1 = max(c[1] for c in cells)
            x0i, x1i = X[i0] + WALL_T // 2, X_END[i1] - WALL_T // 2
            y0i, y1i = Y[j0] + WALL_T // 2, Y_END[j1] - WALL_T // 2
            zf = Z[k] + SLAB_T // 2                  # interior floor
            zc = Z[k + 1] - SLAB_T // 2              # interior ceiling
            room_rects.append((zf, zc, x0i, x1i, y0i, y1i))
            zone = zone_of.get((i0, j0, k), "mixed")
            room_zones.append(zone)
            room_cell_of.append((i0, j0, k))
            room_crates.append([])
            if zoned:
                room_crates_n = stress_zones.policy(zone, "crates")
                room_lights = stress_zones.policy(zone, "lights")
                room_anim = animated_frac if stress_zones.policy(zone, "animated") else 0.0
                spot_mix = stress_zones.policy(zone, "spot_mix")
            else:
                room_crates_n, room_lights, room_anim = (crates_per_room, lights_mode,
                                                         animated_frac)
                spot_mix = False

            # crate stacks (one wood texture per room so abutting stacks match).
            # Remember each stack's base xy so lights can be scattered clear of
            # them (a spot directly over a crate bakes shadow onto its own floor).
            crate_tex = pick(CRATE_TEX, r)
            crate_bases = []
            for _ in range(room_crates_n):
                base = emit_crate_stack(brushes, x0i, y0i, x1i, y1i, zf, zc,
                                        crate_tex, rng)
                if base is not None:
                    crate_bases.append(base)
                    room_crates[-1].append(base)
                    ncrates += 1

            if room_lights != "none" and r % max(1, light_every) == 0:
                added, ns = emit_room_lights(
                    lights, x0i, x1i, y0i, y1i, zf, zc, crate_bases, rng,
                    room_lights, lights_per_room, spot_stride, static_frac,
                    room_anim, nlit, anim_budget, spot_mix=spot_mix)
                nlit += added
                n_script_lights += ns

    # Arenas get their own lights (bright bake-only fixture + scattered coverage)
    # near the ceiling, clear of the central gap.
    arena_lights = stress_zones.policy("arena", "lights") if zoned else lights_mode
    for ar in arena_rooms:
        if arena_lights == "none":
            continue
        added, ns = emit_room_lights(
            lights, ar["x0i"], ar["x1i"], ar["y0i"], ar["y1i"], ar["floor_z"],
            ar["ceil_z"], [], rng, arena_lights, max(3, lights_per_room),
            spot_stride, static_frac, 0.0 if zoned else animated_frac, len(lights),
            anim_budget)
        n_script_lights += ns

    entities.extend(lights)

    # --- Gameplay: enemies + weapon pickups distributed across rooms -------
    place_rects = []
    for n, (zf, zc, x0i, x1i, y0i, y1i) in enumerate(room_rects):
        if zoned and not stress_zones.policy(room_zones[n], "enemies"):
            continue
        place_rects.append(("room", zf, x0i, x1i, y0i, y1i, None))
    for ar in arena_rooms:
        place_rects.append(("arena", ar["floor_z"], ar["x0i"], ar["x1i"],
                            ar["y0i"], ar["y1i"], ar["gap"]))
    prng = random.Random(seed ^ 0xA11CE)
    # Spacing retries and arena spots draw here, never on `prng`, so a retry
    # cannot move any later placement.
    spawn_rng = random.Random(seed ^ SPAWN_STREAM)
    enemy_rooms = {}       # (zf, x0i, x1i, y0i, y1i) -> enemies placed there
    placed = []            # (x, y, floor_z) of every enemy and pickup so far
    prng.shuffle(place_rects)

    def nearest_placed(point):
        x, y, z = point
        return min((math.hypot(x - px, y - py) for px, py, pz in placed if pz == z),
                   default=math.inf)

    def floor_point(rect, inset=256):
        _, zf, x0i, x1i, y0i, y1i, gap = rect

        def shared_try():
            return (prng.randint(x0i + inset, max(x0i + inset, x1i - inset)),
                    prng.randint(y0i + inset, max(y0i + inset, y1i - inset)), zf)

        if gap is None:
            boxes = [(x0i + inset, max(x0i + inset, x1i - inset),
                      y0i + inset, max(y0i + inset, y1i - inset))]
            candidate = shared_try()     # one try's draws, whatever it lands on
        else:
            # That inset box lies wholly inside an arena's drop gap, so every
            # shared try misses there. Spend the same full try budget anyway:
            # room placements keep the seed-stable spots committed warren maps
            # have. The arena spot comes from its floor strips instead.
            for _ in range(SPAWN_TRIES):
                shared_try()
            boxes = arena_floor_strips(x0i, x1i, y0i, y1i, gap)
            candidate = sample_floor_box(boxes, zf, spawn_rng)
        best, best_gap = candidate, nearest_placed(candidate)
        for _ in range(SPAWN_RETRY_TRIES):
            if best_gap >= SPAWN_SPACING:
                break
            candidate = sample_floor_box(boxes, zf, spawn_rng)
            gap_to = nearest_placed(candidate)
            if gap_to > best_gap:
                best, best_gap = candidate, gap_to
        # A floor too crowded for full spacing keeps its least-crowded try.
        placed.append(best)
        return best

    if place_rects:
        arena_rects = [p for p in place_rects if p[0] == "arena"]
        room_place = [p for p in place_rects if p[0] == "room"] or place_rects
        for e in range(max(0, n_enemies)):
            if zoned and arena_rects and e < stress_zones.ARENA_ENEMIES:
                # The arena zone's share; the rest are the mixed zone's horde.
                rect = arena_rects[e % len(arena_rects)]
            elif zoned:
                rect = room_place[e % len(room_place)]
            else:
                rect = place_rects[e % len(place_rects)]
            enemy_rooms[rect[1:6]] = enemy_rooms.get(rect[1:6], 0) + 1
            px, py, zf = floor_point(rect)
            # An enemy faces its TrenchBroom arrow. Emitting 180 minus the draw
            # keeps every committed stress map's enemy facings, the ones its
            # perf and AI baselines were measured with, and the RNG stream.
            yaw = (180 - prng.randint(0, 359)) % 360
            entities.append(enemy_entity((px, py, zf + 16), yaw))
        for w in range(max(0, n_weapons)):
            if zoned and arena_rects and w % 2 == 0:
                # Half the pickups lie among the arena's pools.
                rect = arena_rects[(w // 2) % len(arena_rects)]
            else:
                rect = place_rects[(w + 3) % len(place_rects)]
            px, py, zf = floor_point(rect)
            entities.append(weapon_entity((px, py, zf + 16),
                                          WEAPON_CLASSES[w % len(WEAPON_CLASSES)]))

    # --- Gameplay: sliding doors over maze doorways ------------------------
    door_keys = list(doors.keys())
    random.Random(seed ^ 0xD0084).shuffle(door_keys)
    if zoned:
        # Doors only between mover-permitting zones; the doors zone's own
        # doorways (one is always cut, above) take the first doors.
        def door_zones(key):
            return [zone_of[cell] for cell in door_cells(key)]
        door_keys = [key for key in door_keys
                     if all(z in DOOR_ZONES for z in door_zones(key))]
        door_keys.sort(key=lambda key: "doors" not in door_zones(key))
    door_tags = {}         # (i, j, k) -> door tags on that cell's walls
    ndoors = 0
    for key in door_keys[:max(0, n_doors)]:
        k, axis, i, j = key
        dcenter = doors[key]
        zf = Z[k] + SLAB_T // 2
        # The mover occupies the lower-index room's interface with the
        # corridor; its trigger reaches across the dedicated band and into that
        # room, never through another room's interior.
        line = X[i] if axis == "x" else Y[j]
        entities.extend(door_entities(ndoors, axis, line, dcenter, zf,
                                      f"warren_door_{ndoors}", door_activation))
        for cell in door_cells(key):
            door_tags.setdefault(cell, []).append(f"warren_door_{ndoors}")
        ndoors += 1

    # --- Gameplay: sealed monster-closet pods ------------------------------
    # Spread pods over regular rooms (not arenas) and keep their pull-out doors
    # on the room's +Y half.  A minimum lattice room is 1024 u wide/deep, so the
    # 512 x 384 pod plus its 256 u trigger approach stays inside that room.
    requested_closets = max(0, n_closets)
    nclosets = 0
    closet_rects = [rect for n, rect in enumerate(room_rects)
                    if not zoned or stress_zones.policy(room_zones[n], "closets")]
    random.Random(seed ^ 0xC105E7).shuffle(closet_rects)
    for zf, zc, x0i, x1i, y0i, y1i in closet_rects[:requested_closets]:
        if x1i - x0i < CLOSET_W or y1i - y0i < CLOSET_D + CLOSET_TRIGGER_REACH:
            continue
        closet_brushes, closet_entities = monster_closet_entities(
            nclosets, (x0i + x1i) // 2, y0i + CLOSET_TRIGGER_REACH, zf, zc)
        brushes.extend(closet_brushes)
        entities.extend(closet_entities)
        move_lights_out_of_closet(lights, (x0i + x1i) // 2,
                                  y0i + CLOSET_TRIGGER_REACH, zf, zc)
        nclosets += 1

    # --- Gameplay: lifts in the reserved shafts ----------------------------
    nlifts = 0
    for (k, i, j) in sorted(lift_shafts):
        scx = (X[i] + X_END[i]) // 2
        scy = (Y[j] + Y_END[j]) // 2
        zf_low = Z[k - 1] + SLAB_T // 2
        entities.extend(lift_entities(nlifts, scx, scy, zf_low, PITCH_Z,
                                     f"warren_lift_{nlifts}",
                                     carry_light=True if zoned else None))
        nlifts += 1

    # --- Environment stress: features, emitters, then environment volumes --
    # Each draws from its own RNG stream over the already-fixed rooms and
    # doorways, and they are appended last (volumes very last), so a
    # zero-volume map is exactly the volume map minus its trailing volume
    # entities -- the stress run's baseline. Volumes may depend on features
    # (anchors), never the reverse.
    env_rooms = [(room_zones[n], rect) for n, rect in enumerate(room_rects)]
    env_rooms += [("arena" if zoned else "mixed",
                   (ar["floor_z"], ar["ceil_z"], ar["x0i"], ar["x1i"], ar["y0i"], ar["y1i"]))
                  for ar in arena_rooms]
    anchors = {}           # env_rooms index -> [anchor]
    zone_index = []        # (zone, cell, rect, missing) per dedicated / lift / arena room
    if zoned:
        room_door_tags = {n: door_tags.get(cell, [])
                          for n, cell in enumerate(room_cell_of)}
        feature_entities, feature_anchors, zone_script_lights = (
            stress_zones.zone_feature_entities(seed, env_rooms, room_door_tags,
                                               light_entity, underwater_lights))
        entities.extend(feature_entities)
        n_script_lights += zone_script_lights
        for n, anchor in feature_anchors:
            anchors.setdefault(n, []).append(anchor)
        # Lifts: one car settles into a pool, the next rises through a block,
        # both in the lower room of their shaft.
        for idx, (k, i, j) in enumerate(sorted(lift_shafts)):
            n = room_cell_of.index((i, j, k - 1))
            tag = "lift_pool" if idx % 2 == 0 else "lift_block"
            anchors.setdefault(n, []).append(
                (tag, (X[i] + X_END[i]) // 2, (Y[j] + Y_END[j]) // 2, room_rects[n][0]))
        for n, bases in enumerate(room_crates):
            if room_zones[n] == "crates":
                for bx, by in bases:
                    anchors.setdefault(n, []).append(
                        ("crate", bx + CRATE_EDGE // 2, by + CRATE_EDGE // 2, room_rects[n][0]))

    # Emitters: the particle zone's few first (their anchors pull volumes
    # round them), then the mixed zone's stress load.
    emitter_sets = [(n_emitters, [n for n, (z, _) in enumerate(env_rooms) if z == "mixed"], 0)]
    if zoned:
        particle_rooms = [n for n, (z, _) in enumerate(env_rooms) if z == "particles"]
        n_particle = min(n_emitters, stress_zones.PARTICLE_ZONE_EMITTERS) if particle_rooms else 0
        emitter_sets = [(n_particle, particle_rooms, 1),
                        (n_emitters - n_particle, emitter_sets[0][1], 0)]
    for count, room_ids, salt in emitter_sets:
        emitted, emitter_anchors = stress_environment.emitter_entities(
            count, seed, [env_rooms[n][1] for n in room_ids],
            emitter_rate_scale, salt)
        entities.extend(emitted)
        for local, anchor in emitter_anchors:
            n = room_ids[local]
            if env_rooms[n][0] == "particles":
                anchors.setdefault(n, []).append(anchor)

    # Doorways touching a water-only or doors room always get a spanning
    # volume; other mixed-zone doorways share the random doorway budget.
    def doorway_zones(key):
        return {zone_of[cell] for cell in door_cells(key)} if zoned else {"mixed"}
    zone_doors = {key: c for key, c in doors.items()
                  if doorway_zones(key) & {"water", "doors"}}
    mixed_doors = {key: c for key, c in doors.items()
                   if key not in zone_doors and "mixed" in doorway_zones(key)}
    entities.extend(stress_environment.env_volume_entities(
        n_env_volumes, seed,
        [(zone, rect, anchors.get(n, [])) for n, (zone, rect) in enumerate(env_rooms)],
        doorway_boxes(mixed_doors, X, X_END, Y, Y_END, Z),
        doorway_boxes(zone_doors, X, X_END, Y, Y_END, Z)))

    if zoned:
        switches = {kvp_value(e, "name") for e in entities
                    if e[1] == '"classname" "switch"'}
        for n, (zone, rect) in enumerate(env_rooms):
            if zone != "mixed":
                cell = room_cell_of[n] if n < len(room_cell_of) else "arena"
                zone_index.append((zone, cell, rect,
                                   missing_zone_features(zone, n, rect, room_door_tags,
                                                         switches, room_crates, lights)))
        # The mixed zone's measurement room: the one holding the most enemies
        # and emitters (ties to the lowest room index).
        emitter_points = [tuple(int(v) for v in e[2].split('"')[3].split())
                          for e in entities if e[1] == '"classname" "billboard_emitter"']

        def load(n):
            zf, zc, x0, x1, y0, y1 = env_rooms[n][1]
            emit = sum(1 for (x, y, z) in emitter_points
                       if x0 <= x <= x1 and y0 <= y <= y1 and zf <= z <= zc)
            return enemy_rooms.get((zf, x0, x1, y0, y1), 0) + emit

        mixed_rooms = [n for n, (zone, _) in enumerate(env_rooms)
                       if zone == "mixed" and n < len(room_cell_of)]
        if mixed_rooms:
            best = max(mixed_rooms, key=lambda n: (load(n), -n))
            zone_index.append(("mixed", room_cell_of[best], env_rooms[best][1], []))

    return (brushes, (spx, spy, spz), total_rooms, entities, lights, ncrates,
            nstairs, len(arena_rooms), ndoors, nlifts, nclosets, n_script_lights,
            zone_index)


DOOR_ZONES = ("doors", "mixed")   # zones a maze door may join


def kvp_value(entity, key):
    prefix = f'"{key}" "'
    return next((line[len(prefix):-1] for line in entity if line.startswith(prefix)), None)


def missing_zone_features(zone, n, rect, room_door_tags, switches, room_crates, lights):
    """The guaranteed features a zone room lacks (empty when satisfied).

    Doors rooms need a door and its switch; crates rooms a crate stack plus a
    baked and a runtime spot. A room only lacks one when the layout leaves no
    place for it (no door-permitting neighbour, `--doors 0`, crates that
    cannot fit)."""
    missing = []
    if zone == "doors":
        if not room_door_tags.get(n):
            missing.append("door")
        if f"env_switch_{n}" not in switches:
            missing.append("switch")
    elif zone == "crates":
        zf, zc, x0, x1, y0, y1 = rect
        spots = set()
        for light in lights:
            x, y, z = (float(v) for v in kvp_value(light, "origin").split())
            if x0 <= x <= x1 and y0 <= y <= y1 and zf <= z <= zc:
                spots.add(light[1])
        if not room_crates[n]:
            missing.append("crate stack")
        if '"classname" "light_spot"' not in spots:
            missing.append("baked spot")
        if '"classname" "light_dynamic_spot"' not in spots:
            missing.append("runtime spot")
    return missing


def force_door_zone_doorways(doors, zone_of, nx, ny, X, X_END, Y, Y_END):
    """Cut a doorway for each doors-zone cell the maze left without one into a
    door-permitting neighbour. Takes the first candidate boundary in key order
    and the wall slot its grid-line neighbours leave free, so no straight
    sightline crosses a shared room."""
    for cell, zone in sorted(zone_of.items()):
        if zone != "doors":
            continue
        i, j, k = cell
        cands = []
        if i > 0:
            cands.append((k, "x", i, j))
        if i < nx - 1:
            cands.append((k, "x", i + 1, j))
        if j > 0:
            cands.append((k, "y", i, j))
        if j < ny - 1:
            cands.append((k, "y", i, j + 1))
        cands = [key for key in cands
                 if all(zone_of[c] in DOOR_ZONES for c in door_cells(key))]
        if not cands or any(key in doors for key in cands):
            continue
        key = min(cands)
        _, axis, ki, kj = key
        if axis == "x":
            lo, hi = Y[kj], Y_END[kj]
            line = [(k, "x", ki - 1, kj), (k, "x", ki + 1, kj)]
        else:
            lo, hi = X[ki], X_END[ki]
            line = [(k, "y", ki, kj - 1), (k, "y", ki, kj + 1)]
        taken = {0 if doors[n] == slot_center(lo, hi, 0) else 1
                 for n in line if n in doors}
        doors[key] = slot_center(lo, hi, 1 if taken == {0} else 0)


def door_cells(key):
    """The two lattice cells a maze door key `(k, axis, i, j)` joins."""
    k, axis, i, j = key
    return (i, j, k), ((i - 1, j, k) if axis == "x" else (i, j - 1, k))


DOORWAY_VOLUME_REACH = 192   # how far a doorway-spanning volume enters each room


def doorway_boxes(doors, X, X_END, Y, Y_END, Z):
    """Opening boxes (x0, y0, x1, y1, zf, ztop) for every maze doorway.

    A maze door cuts both room walls on either side of a corridor band; the box
    runs through both walls and the band and DOORWAY_VOLUME_REACH into each
    room, slightly wider than the opening so it also overlaps the jambs.
    """
    h = WALL_T // 2
    r = DOORWAY_VOLUME_REACH
    half = DOOR_W // 2 + 32
    out = []
    for (k, axis, i, j), dcenter in sorted(doors.items()):
        zf = Z[k] + SLAB_T // 2
        ztop = zf + DOOR_H - 32
        if axis == "x":
            out.append((X_END[i - 1] - h - r, dcenter - half,
                        X[i] + h + r, dcenter + half, zf, ztop))
        else:
            out.append((dcenter - half, Y_END[j - 1] - h - r,
                        dcenter + half, Y[j] + h + r, zf, ztop))
    return out


def emit_room_lights(out, x0i, x1i, y0i, y1i, zf, zc, crate_bases, rng, lights_mode,
                     lights_per_room, spot_stride, static_frac, animated_frac,
                     global_idx, anim_budget, spot_mix=False):
    """Append one room's lights to `out`; return (count, script_light_count).

    Lights near the ceiling, SCATTERED across the room rather than one central
    fixture, so coverage is even and crate faces are lit (and shadowed) from
    several directions. Every Nth light (by GLOBAL count, so spot_frac holds
    across the whole map) is a downward spotlight. When lights are baked
    (static/mixed), a share (`animated_frac`) of the scattered lights animate --
    half via an authored `brightness_curve` (KVP-driven) and half via the
    `warren_script_pulse` tag the data script pulses (script-driven).

    Static room contract. Every static/mixed room receives one dim bake-only
    point fill and `lights_per_room` coverage lights. The normal settings use
    four static spots. Steady static coverage is also bake-only; animation is an
    explicit opt-in that promotes only the selected coverage lights so a script
    can address them. Dynamic and mixed modes remain deliberate stress overrides.

    `spot_mix` (mixed mode only) makes every coverage light a spot and, when
    the draws left the room one-sided, flips the last one so the room holds
    both a baked and a runtime spot (a one-light room gets a runtime one). In
    a room without animation the flip changes no draw.
    """
    cz = zc - 24
    lx0, lx1 = x0i + LIGHT_MARGIN, x1i - LIGHT_MARGIN
    ly0, ly1 = y0i + LIGHT_MARGIN, y1i - LIGHT_MARGIN
    n_script = 0
    nlit = global_idx
    added = 0
    promotable = 0    # runtime-present (`_bake_only 0`) baked lights this room
    spot_modes = set()  # light modes of this room's spots (`spot_mix`)

    # One dim bake-only point fill per room. Its range reaches the far floor
    # corner, including the room's vertical distance, so it remains useful in
    # large arenas rather than only brightening their centre.
    if lights_mode in ("static", "mixed"):
        bx, by = (x0i + x1i) // 2, (y0i + y1i) // 2
        dim_falloff = math.ceil(math.sqrt(
            ((x1i - x0i) / 2) ** 2 + ((y1i - y0i) / 2) ** 2 + (cz - zf) ** 2
        ) + LIGHT_MARGIN)
        out.append(light_entity("static", (bx, by, cz), (255, 244, 214),
                                dim_falloff, DIM_POINT_INTENSITY, False, rng, animate=None,
                                bake_only=True))
        added += 1
    per = max(1, lights_per_room)
    for s in range(per):
        px, py = scatter_light_xy(lx0, lx1, ly0, ly1, crate_bases, rng)
        color = LIGHT_COLORS[nlit % len(LIGHT_COLORS)]
        spot = (spot_stride > 0 and nlit % spot_stride == 0)
        falloff = 1600 if spot else 1400
        intensity = SPOT_INTENSITY if spot else DIM_POINT_INTENSITY
        if lights_mode == "mixed":
            this_mode = "static" if rng.random() < static_frac else "dynamic"
        else:
            this_mode = lights_mode
        if spot_mix and lights_mode == "mixed":
            if not spot:
                spot, falloff, intensity = True, 1600, SPOT_INTENSITY
            if s == per - 1:
                if "dynamic" not in spot_modes:
                    this_mode = "dynamic"
                elif "static" not in spot_modes:
                    this_mode = "static"
            spot_modes.add(this_mode)
        # Baked coverage lights: steady ones are BAKE-ONLY; an animated one is
        # PROMOTABLE (it keeps a runtime entity) but only while under the
        # promotable cap. Animation is a baked-light feature bounded by the
        # shared animation budget (see ANIMATED_LIGHT_CAP). Dynamic lights are
        # runtime already;
        # `_bake_only` does not apply to them (light_entity ignores it).
        animate = None
        bake_only = False
        if this_mode == "static":
            want_animate = (animated_frac > 0 and anim_budget[0] > 0
                            and rng.random() < animated_frac)
            if want_animate and promotable < MAX_PROMOTABLE_PER_ROOM:
                anim_budget[0] -= 1
                # Alternate KVP/script across the animated set (by consumed
                # count, not nlit parity) so a map with >= 2 animated lights
                # always has both a KVP-driven and a script-driven one.
                used = ANIMATED_LIGHT_CAP - anim_budget[0]
                if used % 2 == 1:
                    animate = "kvp"
                else:
                    animate = "script"
                    n_script += 1
                promotable += 1       # animated coverage light is runtime-present
            else:
                bake_only = True      # steady (or cap-reached) coverage: bake only
        out.append(light_entity(this_mode, (px, py, cz), color, falloff,
                                intensity, spot, rng, animate=animate,
                                bake_only=bake_only))
        nlit += 1
        added += 1
    # Only animated coverage lights are promotable. Pure `--lights dynamic`
    # bakes nothing, so the baked-promotable rule is moot.
    if lights_mode in ("static", "mixed"):
        assert 0 <= promotable <= MAX_PROMOTABLE_PER_ROOM
    return added, n_script


def write_map(path, brushes, spawn, generated_by, entities, data_script,
              worldspawn=(), spawn_angle=0, nav_cell_size="1.0"):
    """`generated_by` is the knob summary the header names (never a path, so a
    map written elsewhere stays byte-identical to the committed one).
    `worldspawn` holds extra `(key, value)` pairs."""
    lines = []
    lines.append("// Game: Postretro")
    lines.append("// Format: Standard")
    lines.append(f"// Generated by gen_stress_map.py {generated_by}")
    lines.append("// entity 0")
    lines.append("{")
    lines.append('"classname" "worldspawn"')
    lines.append('"ambient_color" "64 64 72"')
    # The navmesh bake is unconditional and scales with footprint/cell_size^2; at
    # the default 0.25 m it dominates compile time for a map this large (minutes).
    # Most of these maps are render/visibility stress tests, not pathfinding
    # tests, so they bake it coarse.
    lines.append(f'"nav_cell_size" "{nav_cell_size}"')
    lines.append('"wad" ""')
    lines.append('"_tb_mod" "dev"')
    if data_script:
        # Data script drives the script-animated lights; path is relative to the
        # .map directory.
        rel = os.path.relpath(data_script, os.path.dirname(os.path.abspath(path)))
        lines.append(f'"data_script" "{rel}"')
    lines += [f'"{key}" "{value}"' for key, value in worldspawn]
    for n, b in enumerate(brushes):
        lines.append(f"// brush {n}")
        lines.append(b.rstrip("\n"))
    lines.append("}")
    n = 1
    lines.append(f"// entity {n}")
    lines.append("{")
    lines.append('"classname" "player_spawn"')
    lines.append(f'"origin" "{spawn[0]} {spawn[1]} {spawn[2]}"')
    lines.append(f'"angle" "{spawn_angle}"')
    lines.append("}")
    for ent in entities:
        n += 1
        lines.append(f"// entity {n}")
        lines.extend(ent)
    with open(path, "w") as f:
        f.write("\n".join(lines) + "\n")


def write_generated_data_script(path, script_lights, closet_count):
    """Write the per-map reactions required by generated gameplay entities.

    `entity_spawner` deliberately has no map-KVP target field.  Each closet
    therefore owns a named reaction over its own spawner members so it cannot
    accidentally release every other closet in the map.  The sidecar is written next to the generated map
    and referenced by a relative worldspawn `data_script` path.
    """
    lines = [
        "// Generated by tools/gen_stress_map.py; do not hand-edit.",
        'import { defineReaction, getMapEntities } from "postretro";',
        "",
        "export function setupLevel(_ctx: unknown) {",
    ]
    if script_lights:
        lines.append(
            '  const lights = getMapEntities("light", { tag: "warren_script_pulse" });'
        )
    lines.append("  const reactions = [")
    if script_lights:
        lines += [
            '    defineReaction("levelLoad", {',
            "      sequence: lights.flatMap((light) =>",
            "        light.pulse({ min: 0.2, max: 1.0, periodMs: 1400 }),",
            "      ),",
            "    }),",
        ]
    for idx in range(closet_count):
        lines += [
            f'    defineReaction("warren.closet.{idx}.spawn", {{',
            f'      sequence: getMapEntities("spawner", {{ tag: "warren_closet_spawner_{idx}" }})',
            "        .flatMap((closet) => closet.fire()),",
            "    }),",
        ]
    lines += ["  ];", "  return { reactions };", "}", ""]
    with open(path, "w") as f:
        f.write("\n".join(lines))


def write_street(args):
    """Write the street preset's map and data-script sidecar (stress_street.py)."""
    street = stress_street.generate(box_brush, SCRIPT_LIGHT_TAG)
    data_script = os.path.abspath(args.data_script) if args.data_script else (
        os.path.splitext(os.path.abspath(args.out))[0] + ".generated.ts")
    write_generated_data_script(data_script, street.script_lights > 0, 0)
    write_map(args.out, street.brushes, street.spawn, "--preset street",
              street.entities, data_script)
    roles = [r.role for r in street.roles]
    print(f"street: {len(street.brushes)} world brushes ({roles.count('facade_strip')} "
          f"facade strips over {len(street.frontages)} frontages, "
          f"{roles.count('free_strip')} free-standing strips, {roles.count('block')} blocks)")
    print(f"decks: {roles.count('lower_deck')} elevated-street + {roles.count('upper_deck')} "
          f"upper-deck slabs; {len(street.side_streets)} side streets, each with a barrier "
          f"and a deck guard; {len(street.lamps)} linked-group lamp posts; "
          f"{street.script_lights} script-pulsed lights; data_script {data_script}")
    for name, point, facing in stress_street.POSES:
        print(f"pose {name:<15} --start-pose={stress_street.engine_pose(point, facing)}")
    print(f"wrote {args.out}")


def pair_paths(args, parser, styles):
    """The two maps' paths and catalog ids, from the stem in --out."""
    stem = args.out
    if stem.endswith((".map", "/", os.sep)):
        parser.error(f"--preset {args.preset} writes two maps: give --out a stem, such as "
                     "content/dev/maps/stress-seam")
    if not os.path.isdir(os.path.dirname(os.path.abspath(stem))):
        parser.error(f"--out: no folder {os.path.dirname(stem)}")
    paths = [f"{stem}-{style.suffix}.map" for style in styles]
    return paths, [os.path.splitext(os.path.basename(path))[0] for path in paths]


def write_side(path, side, generated_by, contents, **write_args):
    """Write one map of a pair and print what it holds and where to stand."""
    write_map(path, side.brushes, side.spawn, generated_by, side.entities, None,
              spawn_angle=side.spawn_angle, **write_args)
    print(f"side {side.suffix}: {len(side.brushes)} world brushes "
          f"({side.seam_brush_count} in the shared seam block); {contents}")
    for name, point, facing in side.poses:
        print(f"pose {name:<11} --start-pose={stress_seam_pair.engine_pose(point, facing)}")
    print(f"wrote {path}")


def write_seam_pair(args, parser):
    """Write both maps of the seam-pair preset (stress_seam_pair.py)."""
    bays = tuple(args.hall_bays or stress_seam_pair.DEFAULT_BAYS)
    paths, names = pair_paths(args, parser, stress_seam_pair.STYLES)
    try:
        sides = stress_seam_pair.generate(bays, names, box_brush, light_entity)
    except ValueError as error:
        parser.error(str(error))
    for path, side in zip(paths, sides):
        kinds = [kind for kind, _, _ in side.lights]
        write_side(path, side, f"--preset seam-pair --hall-bays {bays[0]} {bays[1]}",
                   f"{len(kinds)} baked lights ({kinds.count('hall')} in the hall, "
                   f"{kinds.count('pulse')} pulsing)",
                   worldspawn=stress_seam_pair.WORLDSPAWN)
    print(f"seam to hall: {stress_seam_pair.path_length_m():.0f} m of approach "
          f"({stress_seam_pair.needed_path_m():.0f} m needed)")


def write_horde_seam(args, parser):
    """Write both maps of the horde-seam preset (horde_seam_pair.py)."""
    paths, names = pair_paths(args, parser, horde_seam_pair.STYLES)
    sides = horde_seam_pair.generate(names, box_brush, light_entity, enemy_entity)
    for path, side, style in zip(paths, sides, horde_seam_pair.STYLES):
        walks = horde_seam_pair.npc_walks_m(style)
        reach = f", {min(walks):.0f} to {max(walks):.0f} m from the seam" if walks else ""
        write_side(path, side, "--preset horde-seam",
                   f"{len(side.lights)} baked lights; {len(walks)} NPCs{reach}",
                   worldspawn=horde_seam_pair.WORLDSPAWN,
                   nav_cell_size=horde_seam_pair.NAV_CELL_SIZE)


def write_oversized_seam(args, parser):
    """Write both maps of the oversized-seam preset (oversized_seam_pair.py)."""
    bays = tuple(args.hall_bays or oversized_seam_pair.DEFAULT_BAYS)
    paths, names = pair_paths(args, parser, oversized_seam_pair.STYLES)
    try:
        sides = oversized_seam_pair.generate(bays, names, box_brush, light_entity)
    except ValueError as error:
        parser.error(str(error))
    for path, side in zip(paths, sides):
        kinds = [kind for kind, _, _ in side.lights]
        write_side(path, side, f"--preset oversized-seam --hall-bays {bays[0]} {bays[1]}",
                   f"{len(kinds)} baked lights ({kinds.count('hall') + kinds.count('spot')} "
                   f"casting in the hall, {kinds.count('pulse')} pulsing)",
                   worldspawn=oversized_seam_pair.WORLDSPAWN)
    print(f"hall: about {oversized_seam_pair.hall_bricks(bays):.0f} SH probe blocks")


def write_airlock_seam(args, parser):
    """Write both maps of the airlock-seam preset (airlock_seam_pair.py)."""
    paths, names = pair_paths(args, parser, airlock_seam_pair.STYLES)
    sides = airlock_seam_pair.generate(names, box_brush, light_entity, enemy_entity)
    for path, side, style in zip(paths, sides, airlock_seam_pair.STYLES):
        write_side(path, side, "--preset airlock-seam", f"{len(side.lights)} baked lights",
                   worldspawn=airlock_seam_pair.worldspawn(style),
                   nav_cell_size=airlock_seam_pair.NAV_CELL_SIZE)


def write_puzzle_seam(args, parser):
    """Write both maps of the puzzle-seam preset (puzzle_seam_pair.py)."""
    paths, names = pair_paths(args, parser, puzzle_seam_pair.STYLES)
    for path, side in zip(paths, puzzle_seam_pair.generate(names, box_brush, light_entity)):
        write_side(path, side, "--preset puzzle-seam", f"{len(side.lights)} baked lights",
                   worldspawn=puzzle_seam_pair.WORLDSPAWN)


def write_dock_seam(args, parser):
    """Write both maps of the dock-seam preset (dock_seam_pair.py)."""
    paths, names = pair_paths(args, parser, dock_seam_pair.STYLES)
    sides = dock_seam_pair.generate(names, box_brush, light_entity)
    for path, side, style in zip(paths, sides, dock_seam_pair.STYLES):
        write_side(path, side, "--preset dock-seam", f"{len(side.lights)} baked lights",
                   worldspawn=dock_seam_pair.worldspawn(style))


def refuse_unused_knobs(args, parser, used):
    """A fixed layout ignores the warren's knobs, so naming one is a mistake."""
    unused = [f"--{name.replace('_', '-')}" for name, value in vars(args).items()
              if name not in used and value != parser.get_default(name)]
    if unused:
        parser.error(f"--preset {args.preset} does not take {', '.join(unused)}")


def main(argv):
    # Presets set a known-good bundle of knobs. Each preset value is applied
    # ONLY where the user did not pass that flag explicitly (we default the
    # flags to None and resolve below), so a preset never overrides the CLI.
    #
    # overflow: bake spills the lightmap atlas into >=2 texture_2d_array layers
    #           at bounded memory (many small crates + modest grid + moderate
    #           density). Lights are a point+spot BLEND (spot_frac=0.3): mostly
    #           bright point lights for room coverage + direct light on all atlas
    #           layers (navigable), plus ~30% spots to bake crate shadows. Crate
    #           count -- not light type -- drives the overflow. Recommended bake
    #           density: 0.08 m/texel. See the module docstring "Lightmap-array
    #           overflow preset" for the full rationale.
    #
    # warren:   the full gameplay showcase -- arenas, enemies, weapon pickups,
    #           sliding doors, lifts, and animated lights (KVP + script) on a
    #           conservative feature-heavy grid. Bake it at
    #           --lightmap-density 0.25, the lit maps' sharpness/bake-time
    #           default; 0.5 also compiles and bakes ~4x faster.
    PRESETS = {
        "overflow": dict(
            grid=[4, 4, 2], crates=4, lights="static", spot_frac=0.3,
            light_every=1, door_prob=0.4, shaft_prob=1.0, lights_per_room=3,
        ),
        "warren": dict(
            # 6x5x3: nx >= aw+2 and ny >= ah+2 so one NFL-field arena (4x2 cells
            # at the stock pitch, see arena_cell_span) plus its one-cell frame
            # fits interior with room for the feature-heavy layout.
            grid=[6, 5, 3], lights="static", spot_frac=1.0, light_every=1,
            door_prob=0.3, shaft_prob=0.6, lights_per_room=4, crates=1,
            arenas=1, enemies=12, weapons=6, doors=6, door_activation="use",
            # The hard cap keeps this at six lights; a 1.0 fraction makes the
            # committed torture fixture deterministic rather than seed-lucky.
            lifts=2, monster_closets=3, animated_frac=1.0,
        ),
        # env-volumes: the environment-resolution stress fixture -- ~1000
        #           fluid/gravity volumes, 64 AI agents and ~10,000 live
        #           particles (40 emitters x 250) on a statically lit
        #           grid whose bake is deliberately long (about a minute; see
        #           the fixture README). `--env-volumes 0` gives its baseline.
        "env-volumes": dict(
            # The warren showcase's feature set, zoned (stress_zones.py) so
            # water is checked alone, beside each feature, and all together.
            # 8x6x3: the NFL arena plus its frame, two lifts (shaft_prob 1.0
            # guarantees both shafts), the eight single-room zones along the top
            # layer's first row, and two full storeys of mixed stress rooms.
            grid=[8, 6, 3], lights="static", spot_frac=1.0, light_every=1,
            door_prob=0.3, shaft_prob=1.0, lights_per_room=4, arenas=1,
            enemies=64, weapons=8, doors=6, door_activation="use", lifts=2,
            monster_closets=3, animated_frac=1.0, zones=True,
            env_volumes=1000, emitters=40,
        ),
        # street:   the occluder classifier's proving ground (stress_street.py): a
        #           street canyon snaking round two corners, a promenade under an
        #           elevated street and an opposite-direction upper deck, strip
        #           facades, barred side streets and linked-group lamp posts. A
        #           fixed layout: the warren knobs do not apply. See
        #           stress-street.README.md.
        "street": dict(street=True, out="content/dev/maps/stress-street.map"),
        # seam-pair: two maps joined by one seamless seam (stress_seam_pair.py),
        #           each with a dense hall well away from it: too big to hold
        #           both at full size, and small enough at the seam's window. A
        #           fixed layout but for --hall-bays. See stress-seam.README.md.
        "seam-pair": dict(seam_pair=True, out="content/dev/maps/stress-seam"),
        # horde-seam: two maps joined by one open seamless seam
        #           (horde_seam_pair.py), the second full of NPCs. A fixed
        #           layout. See horde-seam.README.md.
        "horde-seam": dict(horde_seam=True, out="content/dev/maps/horde-seam"),
        # oversized-seam: two maps whose seamless seam is a large lit hall, with
        #           a prefetch region far too small for it
        #           (oversized_seam_pair.py). A fixed layout but for
        #           --hall-bays. See oversized-seam.README.md.
        "oversized-seam": dict(oversized_seam=True, out="content/dev/maps/oversized-seam"),
        # airlock-seam: two small maps joined by a seamless airlock with a door
        #           at each end (airlock_seam_pair.py). A fixed layout. See
        #           airlock-seam.README.md.
        "airlock-seam": dict(airlock_seam=True, out="content/dev/maps/airlock-seam"),
        # puzzle-seam: two small maps joined by a jumping puzzle, an open
        #           seamless seam (puzzle_seam_pair.py). A fixed layout. See
        #           puzzle-seam.README.md.
        "puzzle-seam": dict(puzzle_seam=True, out="content/dev/maps/puzzle-seam"),
        # dock-seam: two small maps joined by the dock a platform rides into, a
        #           seamless seam (dock_seam_pair.py). A fixed layout. See
        #           dock-seam.README.md.
        "dock-seam": dict(dock_seam=True, out="content/dev/maps/dock-seam"),
    }

    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--preset", choices=sorted(PRESETS),
                    help="apply a named bundle of known-good knob values "
                         "(overridable per-flag on the CLI). 'overflow' => a map "
                         "whose bake overflows the lightmap atlas into >=2 array "
                         "layers at bounded memory; bake it at "
                         "--lightmap-density 0.06. 'warren' => the full gameplay "
                         "showcase (arenas, enemies, weapons, use doors, closets, lifts, "
                         "animated lights) on a conservative feature-heavy grid; bake it at "
                         "--lightmap-density 0.25. 'env-volumes' => the environment-"
                         "resolution stress fixture (1000 fluid/gravity volumes, 64 "
                         "enemies, ~10,000 live particles); add --env-volumes 0 for "
                         "its baseline. 'street' => the occluder classifier's street "
                         "map (fixed layout; the warren knobs do not apply). "
                         "'seam-pair' => two maps joined by a seamless level seam; "
                         "takes only --out and --hall-bays. 'horde-seam' => two maps "
                         "joined by an open seamless seam, the second full of NPCs; "
                         "takes only --out. 'airlock-seam', 'puzzle-seam' and "
                         "'dock-seam' => two small maps joined by an airlock, a "
                         "jumping puzzle or a platform's dock; each takes only --out.")
    ap.add_argument("--grid", nargs=3, type=int, default=None,
                    metavar=("NX", "NY", "NZ"),
                    help="cells along X, Y, and vertical layers (default 7 6 3, "
                         "a conservative size for the added corridor shells)")
    ap.add_argument("-o", "--out", default=None,
                    help="map to write (default content/dev/maps/stress-warren.map; "
                         "the street preset defaults to stress-street.map). The "
                         "seam presets take a stem and write <stem>-a.map and <stem>-b.map "
                         "(default content/dev/maps/ and the preset's name, stress-seam "
                         "for seam-pair)")
    ap.add_argument("--hall-bays", nargs=2, type=int, default=None, metavar=("NX", "NY"),
                    help="the seam pairs' hall size in bays. seam-pair: bays of "
                         f"{stress_seam_pair.BAY} units (default "
                         f"{stress_seam_pair.DEFAULT_BAYS[0]} {stress_seam_pair.DEFAULT_BAYS[1]}). "
                         f"oversized-seam: bays of {oversized_seam_pair.BAY} units (default "
                         f"{oversized_seam_pair.DEFAULT_BAYS[0]} "
                         f"{oversized_seam_pair.DEFAULT_BAYS[1]})")
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--data-script", default=None, metavar="PATH",
                    help="where to write (and reference) the generated data-script "
                         "sidecar; defaults to <out-stem>.generated.ts. A baseline "
                         "variant points at its full map's sidecar so the two maps "
                         "differ only in their volume entities.")
    ap.add_argument("--door-prob", type=float, default=None,
                    help="maze braid factor: rooms are first connected by a "
                         "spanning-tree maze (one door per tree edge), then each "
                         "*extra* adjacency gets a loop door with this "
                         "probability. 0 = a perfect maze (one path between any "
                         "two rooms); higher = more loops and shortcuts. Tree "
                         "doors alternate wall slots so they never open a "
                         "straight sightline through a third room; braid doors "
                         "may occasionally, so keep this low. (default 0.15)")
    ap.add_argument("--shaft-prob", type=float, default=None,
                    help="fraction of candidate cells that get a vertical shaft "
                         "connecting layers (at least one is forced per interior "
                         "slab so the complex stays traversable; the candidate "
                         "pattern shifts each layer so shafts never stack into a "
                         "vertical sightline). (default 0.5)")
    ap.add_argument("--lights", choices=["none", "dynamic", "static", "mixed"],
                    default=None,
                    help="add lights per room. 'dynamic' = light_dynamic "
                         "(runtime, no bake; stresses the per-frame forward "
                         "light loop + the 48-slot spot / 6-slot cube shadow "
                         "pools). 'static' = light (baked; stresses the lightmap "
                         "+ SH bake -- much slower compile). 'mixed' = a per-room "
                         "blend of both (see --static-frac), stressing the bake "
                         "AND the runtime path in one scene. Static/mixed rooms "
                         "also get one dim bake-only point fill. (default "
                         "none)")
    ap.add_argument("--static-frac", type=float, default=0.5,
                    help="in --lights mixed, fraction of lights that are baked "
                         "(static); the rest are dynamic. (default 0.5)")
    ap.add_argument("--light-every", type=int, default=None, metavar="N",
                    help="place lights in every Nth room (default 1 = all)")
    ap.add_argument("--crates", type=int, default=None, metavar="N",
                    help="crate stacks per room (solid box-brushes on the floor; "
                         "cast spot-light shadows and add to the geometry walk, "
                         "but each spends BSP leaves so room count must drop). "
                         "(default 0)")
    ap.add_argument("--spot-frac", type=float, default=None,
                    help="fraction of lights that are spotlights. Only spots "
                         "cast shadows from world geometry (crates), so raise "
                         "this to stress shadow-map rendering. (default 1.0)")
    ap.add_argument("--lights-per-room", type=int, default=None, metavar="N",
                    help="number of scattered coverage lights per lit room "
                         "(default 4; on top of the per-room dim bake-only point). "
                         "Lights are jittered clear of crate stacks.")
    ap.add_argument("--animated-frac", type=float, default=None,
                    help="fraction of baked (static) coverage lights that "
                         "animate; half get a KVP brightness_curve and half are "
                         "script-driven (tagged, pulsed by the companion data "
                         "script). Only baked lights animate. (default 0.0)")
    ap.add_argument("--arenas", type=int, default=None, metavar="N",
                    help="number of arenas: large open two-storey rooms with "
                         "four entryways, a walkable staircase to a mezzanine "
                         "ledge, and a wide central gap the player can jump down "
                         "through. Each is sized so its interior is never smaller "
                         "than a regulation NFL field (360x160 ft = 4320x1920 u; "
                         "a 4x2-cell block at the stock pitch), reserved out of "
                         "the maze lattice. Arenas spend BSP leaves and need a "
                         "grid with room for the footprint plus a one-cell frame, "
                         "so a map with arenas needs a larger grid than the "
                         "footprint but fewer free rooms. (default 0)")
    ap.add_argument("--enemies", type=int, default=None, metavar="N",
                    help="number of reference_enemy AI enemies pre-placed across "
                         "the rooms (default 0)")
    ap.add_argument("--weapons", type=int, default=None, metavar="N",
                    help="number of wieldable weapon pickups pre-placed across "
                         "the rooms (default 0)")
    ap.add_argument("--doors", type=int, default=None, metavar="N",
                    help="number of maze doorways upgraded to automatic sliding "
                         "kinematic_mover doors (auto-close). "
                         "(default 0)")
    ap.add_argument("--door-activation", choices=["touch", "use"], default=None,
                    help="how generated maze-door triggers activate: 'touch' opens "
                         "on overlap; 'use' requires the action button while the "
                         "player overlaps the doorway trigger. (default touch; the "
                         "warren preset uses action-button doors)")
    ap.add_argument("--monster-closets", type=int, default=None, metavar="N",
                    help="number of sealed one-storey closet pods placed in regular "
                         "rooms. Each touch trigger opens its door and fires only its "
                         "own two-enemy entity_spawner through a generated data-script "
                         "reaction. (default 0)")
    ap.add_argument("--lifts", type=int, default=None, metavar="N",
                    help="number of shafts whose jump-stairs are replaced with a "
                         "ping-pong multi-brush elevator car between layers. "
                         "(default 0)")
    ap.add_argument("--zones", action="store_const", const=True, default=None,
                    help="lay the map out in test zones (stress_zones.py): water-only "
                         "rooms, one room per water+feature pairing, and a mixed "
                         "stress zone. Per-zone policy overrides --lights / --crates "
                         "and confines enemies, doors and closets to their zones. "
                         "(default off; on in the env-volumes preset)")
    ap.add_argument("--env-volumes", type=int, default=None, metavar="N",
                    help="number of fluid_volume / gravity_volume brush entities "
                         "layered into the rooms (pools, floating blocks, room-wide "
                         "gravity, overlaps, doorway spans, non-AABB hulls, "
                         "multi-brush). Drawn from a dedicated RNG stream and "
                         "appended last, so 0 gives the identical map without them. "
                         "(default 0)")
    ap.add_argument("--emitters", type=int, default=None, metavar="N",
                    help="number of billboard_emitter particle emitters near room "
                         "centres, alternating rising and falling. (default 0)")
    ap.add_argument("--emitter-rate-scale", type=float, default=None, metavar="S",
                    help="multiplies the rate of every emitter's effect, which "
                         f"holds {stress_environment.EMITTER_LIVE_PARTICLES} live "
                         "particles at 1; the product must stay within the "
                         f"{stress_environment.MAX_SPRITES_PER_EMITTER} per-emitter "
                         "cap. (default 1)")
    ap.add_argument("--no-stairs", action="store_true",
                    help="do NOT thread jump-stair spirals up through shafts. By "
                         "default every shaft gets a compact spiral of jumpable "
                         "platforms so upper layers are reachable on foot (a bare "
                         "shaft hole cannot be climbed) and the rising spiral "
                         "marks the ceiling gap. Disable only if the extra step "
                         "brushes make a large grid expensive to build.")
    args = ap.parse_args(argv)
    if args.hall_bays and args.preset not in ("seam-pair", "oversized-seam"):
        ap.error("--hall-bays needs --preset seam-pair or oversized-seam")

    # Resolve each knob: explicit CLI value wins; else the preset's value (if a
    # preset was named and sets it); else the original committed default.
    preset = PRESETS.get(args.preset, {})
    if args.out is None:
        args.out = preset.get("out", "content/dev/maps/stress-warren.map")
    if preset.get("street"):
        write_street(args)
        return
    if preset.get("seam_pair"):
        refuse_unused_knobs(args, ap, used=("preset", "out", "hall_bays"))
        write_seam_pair(args, ap)
        return
    if preset.get("horde_seam"):
        refuse_unused_knobs(args, ap, used=("preset", "out"))
        write_horde_seam(args, ap)
        return
    if preset.get("airlock_seam"):
        refuse_unused_knobs(args, ap, used=("preset", "out"))
        write_airlock_seam(args, ap)
        return
    if preset.get("puzzle_seam"):
        refuse_unused_knobs(args, ap, used=("preset", "out"))
        write_puzzle_seam(args, ap)
        return
    if preset.get("dock_seam"):
        refuse_unused_knobs(args, ap, used=("preset", "out"))
        write_dock_seam(args, ap)
        return
    if preset.get("oversized_seam"):
        refuse_unused_knobs(args, ap, used=("preset", "out", "hall_bays"))
        write_oversized_seam(args, ap)
        return
    _DEFAULTS = dict(grid=[7, 6, 3], door_prob=0.15, shaft_prob=0.5,
                     lights="none", light_every=1, crates=0, spot_frac=1.0,
                     lights_per_room=4, animated_frac=0.0, arenas=0, enemies=0,
                     weapons=0, doors=0, door_activation="touch", lifts=0,
                     monster_closets=0, zones=False, env_volumes=0, emitters=0,
                     emitter_rate_scale=1.0)

    def resolve(name):
        if getattr(args, name) is not None:
            return getattr(args, name)
        if name in preset:
            return preset[name]
        return _DEFAULTS[name]

    args.grid = resolve("grid")
    args.door_prob = resolve("door_prob")
    args.shaft_prob = resolve("shaft_prob")
    args.lights = resolve("lights")
    args.light_every = resolve("light_every")
    args.crates = resolve("crates")
    args.spot_frac = resolve("spot_frac")
    args.lights_per_room = resolve("lights_per_room")
    args.animated_frac = resolve("animated_frac")
    args.arenas = resolve("arenas")
    args.enemies = resolve("enemies")
    args.weapons = resolve("weapons")
    args.doors = resolve("doors")
    args.door_activation = resolve("door_activation")
    args.lifts = resolve("lifts")
    args.monster_closets = resolve("monster_closets")
    args.zones = resolve("zones")
    args.env_volumes = resolve("env_volumes")
    args.emitters = resolve("emitters")
    args.emitter_rate_scale = resolve("emitter_rate_scale")
    stairs = not args.no_stairs
    if not math.isfinite(args.emitter_rate_scale) or args.emitter_rate_scale < 0:
        ap.error("--emitter-rate-scale must be a finite number >= 0 "
                 f"(got {args.emitter_rate_scale:g})")
    per_emitter = stress_environment.EMITTER_LIVE_PARTICLES * args.emitter_rate_scale
    if args.emitters and per_emitter > stress_environment.MAX_SPRITES_PER_EMITTER:
        ap.error(f"--emitter-rate-scale holds {per_emitter:g} particles, over the "
                 f"{stress_environment.MAX_SPRITES_PER_EMITTER}-particle per-emitter cap")

    nx, ny, nz = args.grid
    if min(nx, ny, nz) < 1:
        ap.error("grid dimensions must be >= 1")

    # Envelope sanity check against the +/-16384-unit Quake bound.
    half_x = (nx * LATTICE_PITCH_XY - CORRIDOR_BAND) // 2
    half_y = (ny * LATTICE_PITCH_XY - CORRIDOR_BAND) // 2
    if max(half_x, half_y) > 16384:
        print(f"warning: grid spans +/-{max(half_x, half_y)} units, beyond the "
              f"classic +/-16384 envelope (still f32-exact, but unusually large)",
              file=sys.stderr)

    (brushes, spawn, rooms, entities, lights, ncrates, nstairs, narenas,
     ndoors, nlifts, nclosets, n_script_lights, zone_index) = generate(
        nx, ny, nz, args.seed, args.door_prob, args.shaft_prob,
        args.lights, args.light_every, args.crates, args.spot_frac,
        args.static_frac, args.lights_per_room, stairs,
        args.arenas, args.enemies, args.weapons, args.doors, args.door_activation,
        args.lifts, args.monster_closets, args.animated_frac,
        args.env_volumes, args.emitters, args.emitter_rate_scale,
        args.zones)
    data_script = None
    if n_script_lights or nclosets:
        data_script = os.path.abspath(args.data_script) if args.data_script else (
            os.path.splitext(os.path.abspath(args.out))[0] + ".generated.ts")
        write_generated_data_script(data_script, n_script_lights > 0, nclosets)
    write_map(args.out, brushes, spawn, f"--grid {nx} {ny} {nz}", entities, data_script)
    if args.arenas > 0 and narenas < args.arenas:
        print(f"warning: requested {args.arenas} arena(s) but only seated "
              f"{narenas}; grid {nx}x{ny}x{nz} is too small to fit an NFL-field "
              f"arena ({'x'.join(map(str, arena_cell_span()))} cells) plus its "
              f"one-cell frame. Enlarge --grid.", file=sys.stderr)
    nspot = sum(1 for L in lights if "spot" in L[1])
    ndyn = sum(1 for L in lights if "dynamic" in L[1])
    nstat = len(lights) - ndyn
    nbake_only = sum(1 for L in lights if '"_bake_only" "1"' in L)
    npromote = sum(1 for L in lights if '"_bake_only" "0"' in L)
    nanim = sum(1 for L in lights
                if any("brightness_curve" in ln or SCRIPT_LIGHT_TAG in ln for ln in L))
    nenem = sum(1 for e in entities if e[1] == f'"classname" "{ENEMY_CLASS}"')
    nweap = sum(1 for e in entities
                if any(e[1] == f'"classname" "{c}"' for c in WEAPON_CLASSES))
    print(f"grid {nx}x{ny}x{nz} = {nx*ny*nz} cells -> {rooms} rooms, "
          f"{narenas} arenas, {len(brushes)} brushes ({ncrates} crates, "
          f"{nstairs} stair steps)")
    print(f"lights: {len(lights)} {args.lights} "
          f"({nstat} static, {ndyn} dynamic; {nspot} spot, {len(lights)-nspot} point; "
          f"{npromote} promotable, {nbake_only} bake-only, {nanim} animated)")
    print(f"gameplay: {nenem} enemies, {nweap} weapons, {ndoors} {args.door_activation} doors, "
          f"{nclosets} monster closets, {nlifts} lifts"
          + (f"; data_script {data_script}" if data_script else ""))
    classes = [e[1] for e in entities]
    nfluid = classes.count('"classname" "fluid_volume"')
    ngrav = classes.count('"classname" "gravity_volume"')
    nemit = classes.count('"classname" "billboard_emitter"')
    print(f"environment: {nfluid + ngrav} volumes ({nfluid} fluid, {ngrav} gravity); "
          f"{nemit} emitters (~{nemit * per_emitter:g} live particles)")
    for zone, cell, rect, missing in zone_index:
        note = stress_zones.ZONE_LABELS[zone]
        if missing:
            note = f"UNMET {zone} zone: no {', no '.join(missing)}"
            print(f"warning: zone {zone} cell {cell} lacks its {', '.join(missing)}",
                  file=sys.stderr)
        print(f"zone {zone:<9} cell {cell}: --start-pose={stress_zones.engine_pose(rect)}"
              f"  # {note}")
    print(f"extent: X/Y +/-{max(half_x, half_y)} u, Z {nz*PITCH_Z} u tall")
    print(f"wrote {args.out}")


if __name__ == "__main__":
    main(sys.argv[1:])
