"""Tests for gen_see_through_maps.py: the committed maps, read back from their text.

The committed files must equal a fresh run. The rest reads those `.map` files
with its own parser: opaque brushes seal each map, nothing overlaps, entities
stand in the open, the walk is walkable, and each measurement view shows what
its README says it does.

Run with `python3 -m unittest discover -s tools/tests -p test_gen_see_through_maps.py`.
"""

import importlib.util
import json
import math
import re
import struct
import unittest
import zlib
from bisect import bisect_left
from collections import deque
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
MAPS = ROOT / "content/dev/maps"
TEXTURES = ROOT / "content/dev/textures"
SPEC = importlib.util.spec_from_file_location(
    "gen_see_through_maps", ROOT / "tools/gen_see_through_maps.py"
)
GENERATOR = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(GENERATOR)
import see_through_floors as TOWER  # noqa: E402  (the generator puts tools/ on the path)

PLAYTEST = "see-through-playtest"
FLOORS = "see-through-floors"
MOVERS = "see-through-movers"
MOVERS_VIEW = "see-through-movers-perf"
PAIRS = [
    ("see-through-perf", "see-through-perf-opaque"),
    ("see-through-units", "see-through-units-opaque"),
    (MOVERS_VIEW, "see-through-movers-perf-opaque"),
]
LEVELS = [PLAYTEST, FLOORS, MOVERS] + [name for pair in PAIRS for name in pair]

FENCES = {"test/metal_fence_cutout", "test/grate_deep_cutout"}
PANES = {"test/glass_tank", "test/glass_amber", "test/glass_cracked", "test/glass_shots_pass"}
SEE_THROUGH = FENCES | PANES

# The opaque textures with height maps, and the eyes the README compares Surface
# Depth Off and On from: 60 units above the floor.
CHUNKY = "test/concrete_carved_gloss"
FINE = "Level Eleven Games Sci-Fi Texture Pack v1/CorrugatedMetalPanel-01V_64"
CATWALK_EYE = (128, 256, 60)
SHADOW_ROOM_EYE = (2000, 256, 60)
ARENA_EYE = (4624, 640, 60)

# Descriptor classes the mod declares, absent from the FGD.
MOD_CLASS_KEYS = {"rifle_trooper": {"origin", "angles", "_tags"}}

# The player's box about a spawn origin, and a trooper's about its feet.
PLAYER_BOX = (-16, 16, -16, 16, -24, 55)
TROOPER_BOX = (-16, 16, -16, 16, 0, 72)
STEP = 19
STANDING = 79

# How far ahead of the camera baked light loads: 32 m, in map units.
LOAD_AHEAD = 32 / 0.0254


class Brush:
    """An axis-aligned box: its bounds and the texture of each side, as the
    file orders them: -x, +x, -y, +y, -z, +z."""

    def __init__(self, lines, owner):
        planes = [re.findall(r"\( (\S+) (\S+) (\S+) \)", line) for line in lines]
        assert len(planes) == 6 and all(len(points) == 3 for points in planes), lines
        self.bounds = []
        for side, points in enumerate(planes):
            a, b, c = (tuple(int(value) for value in point) for point in points)
            axis = side // 2
            assert a[axis] == b[axis] == c[axis], lines[side]
            # The outward normal is (c - a) x (b - a).
            u = [q - p for p, q in zip(a, c)]
            v = [q - p for p, q in zip(a, b)]
            normal = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ]
            assert (normal[axis] > 0) == (side % 2 == 1), lines[side]
            self.bounds.append(a[axis])
        # A name with spaces is quoted.
        fields = [re.match(r'\s*(?:"([^"]*)"|(\S+)) 0 0 0 (\d+) \3$', line.rsplit(")", 1)[1]) for line in lines]
        self.textures = [field[1] or field[2] for field in fields]
        self.scales = [int(field[3]) for field in fields]
        self.owner = owner
        assert all(lo < hi for lo, hi in self.spans()), self.bounds

    def spans(self):
        return list(zip(self.bounds[::2], self.bounds[1::2]))

    def see_through(self):
        return any(texture in SEE_THROUGH for texture in self.textures)

    def meets(self, bounds):
        """Whether the two boxes share volume."""
        other = zip(bounds[::2], bounds[1::2])
        return all(lo < hi2 and lo2 < hi for (lo, hi), (lo2, hi2) in zip(self.spans(), other))


class Level:
    def __init__(self, name):
        self.text = (MAPS / f"{name}.map").read_bytes().decode("utf-8")
        self.entities, brush = [], None
        depth = 0
        for line in self.text.splitlines():
            if line.startswith("//"):
                continue
            if line == "{":
                depth += 1
                if depth == 1:
                    self.entities.append(({}, []))
                else:
                    brush = []
            elif line == "}":
                if depth == 2:
                    keys, brushes = self.entities[-1]
                    brushes.append(Brush(brush, keys["classname"]))
                depth -= 1
            elif depth == 2:
                brush.append(line)
            else:
                key, value = re.fullmatch(r'"([^"]*)" "([^"]*)"', line).groups()
                assert key not in self.entities[-1][0], line
                self.entities[-1][0][key] = value
        assert depth == 0
        self.world = self.entities[0][1]
        self.opaque = [b for b in self.world if not b.see_through()]
        self.clear = [b for b in self.world if b.see_through()]

    def of(self, classname):
        return [keys for keys, _ in self.entities if keys["classname"] == classname]

    def brushes_of(self, classname):
        return [b for keys, brushes in self.entities if keys["classname"] == classname for b in brushes]


def origin(keys):
    return tuple(int(value) for value in keys["origin"].split())


def around(point, reach):
    return [point[i // 2] + offset for i, offset in enumerate(reach)]


def seals(brushes, start):
    """Whether `brushes` shut `start` in: a flood over the grid of their planes."""
    planes = [sorted({v for b in brushes for v in b.spans()[axis]}) for axis in range(3)]
    size = [len(axis) + 1 for axis in planes]
    solid = set()
    for b in brushes:
        spans = [
            range(planes[axis].index(lo) + 1, planes[axis].index(hi) + 1)
            for axis, (lo, hi) in enumerate(b.spans())
        ]
        solid.update((x, y, z) for x in spans[0] for y in spans[1] for z in spans[2])
    cell = tuple(bisect_left(planes[axis], start[axis]) for axis in range(3))
    seen, queue = {cell}, deque([cell])
    while queue:
        cell = queue.popleft()
        if any(index in (0, size[axis] - 1) for axis, index in enumerate(cell)):
            return False
        for axis in range(3):
            for step in (-1, 1):
                near = cell[:axis] + (cell[axis] + step,) + cell[axis + 1 :]
                if near not in seen and near not in solid:
                    seen.add(near)
                    queue.append(near)
    return True


def walkable(solids, start, grid=16, half=16):
    """Every (x, y, z) a player's box reaches from `start` by stepping, on a
    grid: up or down a step, never a fall or a jump."""

    def floors(x, y):
        square = (x - half, x + half, y - half, y + half)
        near = [b.spans() for b in solids if b.meets(square + (-(10**6), 10**6))]
        for top in {spans[2][1] for spans in near}:
            if not any(spans[2][0] < top + STANDING and spans[2][1] > top for spans in near):
                yield top

    known = {}
    seen, queue = {start}, deque([start])
    while queue:
        x, y, z = queue.popleft()
        for dx, dy in ((grid, 0), (-grid, 0), (0, grid), (0, -grid)):
            spot = (x + dx, y + dy)
            if spot not in known:
                known[spot] = list(floors(*spot))
            for floor in known[spot]:
                if abs(floor - z) <= STEP and spot + (floor,) not in seen:
                    seen.add(spot + (floor,))
                    queue.append(spot + (floor,))
    return seen


def crosses(brush, start, end):
    """Whether the segment from `start` to `end` passes through `brush`."""
    enter, leave = 0.0, 1.0
    for (lo, hi), a, b in zip(brush.spans(), start, end):
        if a == b:
            if not lo < a < hi:
                return False
            continue
        near, far = sorted(((lo - a) / (b - a), (hi - a) / (b - a)))
        enter, leave = max(enter, near), min(leave, far)
    return enter < leave


def solid_box(bounds):
    """A bare `Brush`, for its geometry alone."""
    brush = Brush.__new__(Brush)
    brush.bounds = list(bounds)
    return brush


def spread(lo, hi, count):
    """`count` whole numbers from `lo` to `hi`, both ends included."""
    return [lo + (hi - lo) * step // (count - 1) for step in range(count)]


def grid_points(bounds, counts):
    """A grid of points over `bounds`, a unit inside each face: a line along a
    face can slip through the joint of two brushes that touch there."""
    axes = [spread(lo + 1, hi - 1, count) for lo, hi, count in zip(bounds[::2], bounds[1::2], counts)]
    return [(x, y, z) for x in axes[0] for y in axes[1] for z in axes[2]]


def metres(start, end):
    return math.dist(start, end) * 0.0254


def fgd_keys():
    """Classname to the keys the FGD gives it, its bases' included."""
    text = (ROOT / "sdk/TrenchBroom/postretro.fgd").read_text(encoding="utf-8")
    classes = {}
    heads = list(re.finditer(r"^@(?:Point|Solid|Base)Class([^\[]*?)=\s*(\w+)", text, re.M))
    for head, following in zip(heads, heads[1:] + [None]):
        body = text[head.end() : following.start() if following else len(text)]
        bases = [b.strip() for group in re.findall(r"base\(([^)]*)\)", head[1]) for b in group.split(",")]
        classes[head[2]] = (bases, set(re.findall(r"^\s*(\w+)\((?:\w+)\)", body, re.M)))

    def keys(name):
        bases, own = classes[name]
        return own.union(*(keys(base) for base in bases))

    return {name: keys(name) for name in classes}


def alphas(path):
    """Every texel's alpha in an unfiltered RGBA PNG."""
    data = path.read_bytes()
    at, idat, width = 8, b"", 0
    while at < len(data):
        (length,) = struct.unpack(">I", data[at : at + 4])
        body = data[at + 8 : at + 8 + length]
        if data[at + 4 : at + 8] == b"IHDR":
            (width,) = struct.unpack(">I", body[:4])
        elif data[at + 4 : at + 8] == b"IDAT":
            idat += body
        at += 12 + length
    raw, stride = zlib.decompress(idat), 1 + 4 * width
    return [value for row in range(0, len(raw), stride) for value in raw[row + 4 : row + stride : 4]]


class SeeThroughMaps(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.levels = {name: Level(name) for name in LEVELS}

    def test_committed_files_match_a_fresh_run(self):
        for name, text in GENERATOR.outputs().items():
            with self.subTest(name):
                data = (MAPS / name).read_bytes()
                self.assertNotIn(b"\r", data)
                self.assertEqual(data, text.encode("utf-8"))

    def test_textures_exist_with_the_class_the_maps_rely_on(self):
        for name, level in self.levels.items():
            used = {t for _, brushes in level.entities for b in brushes for t in b.textures}
            for texture in used:
                self.assertTrue((TEXTURES / f"{texture}.png").is_file(), (name, texture))
        declared = (ROOT / "content/dev/materials.toml").read_text(encoding="utf-8")
        for texture in FENCES:
            self.assertEqual(min(alphas(TEXTURES / f"{texture}.png")), 0)
            self.assertNotIn(f'["{texture}"]', declared)
        for texture in PANES:
            self.assertIn(f'["{texture}"]\nsurface = "translucent"\n', declared)
        self.assertEqual(declared.count('shots = "pass"'), 1)
        self.assertIn('["test/glass_shots_pass"]\nsurface = "translucent"\nshots = "pass"', declared)

    def test_entity_keys_are_ones_their_class_takes(self):
        known = {**fgd_keys(), **MOD_CLASS_KEYS}
        for name, level in self.levels.items():
            for keys, _ in level.entities:
                extra = set(keys) - known[keys["classname"]] - {"classname", "wad", "origin"}
                self.assertEqual(extra, set(), (name, keys))

    def test_opaque_brushes_alone_seal_every_map(self):
        for name, level in self.levels.items():
            start = origin(level.of("player_spawn")[0])
            self.assertTrue(seals(level.opaque, start), name)
            # The flood does find a way out once one shell brush is gone.
            self.assertFalse(seals(level.opaque[1:], start), name)

    def test_brushes_share_no_volume(self):
        for name, level in self.levels.items():
            brushes = [b for _, group in level.entities for b in group]
            for i, one in enumerate(brushes):
                for other in brushes[:i]:
                    self.assertFalse(one.meets(other.bounds), (name, one.bounds, other.bounds))

    def test_see_through_faces_share_no_plane_with_an_opaque_face_facing_the_same_way(self):
        for name, level in self.levels.items():
            for pane in level.clear:
                for solid in level.opaque:
                    for side in range(6):
                        if pane.bounds[side] != solid.bounds[side]:
                            continue
                        across = [
                            min(p[1], s[1]) - max(p[0], s[0])
                            for axis, (p, s) in enumerate(zip(pane.spans(), solid.spans()))
                            if axis != side // 2
                        ]
                        self.assertFalse(min(across) > 0, (name, pane.bounds, solid.bounds, side))

    def test_point_entities_stand_in_the_open(self):
        for name, level in self.levels.items():
            solids = [b for keys, group in level.entities for b in group if keys["classname"] != "fluid_volume"]
            for keys, brushes in level.entities:
                # A waypoint marks the middle of its own mover.
                if brushes or keys["classname"] in ("worldspawn", "kinematic_waypoint"):
                    continue
                reach = {"player_spawn": PLAYER_BOX, "rifle_trooper": TROOPER_BOX}.get(
                    keys["classname"], (-4, 4) * 3
                )
                place = around(origin(keys), reach)
                for solid in solids:
                    self.assertFalse(solid.meets(place), (name, keys, solid.bounds))

    def test_entity_names_are_unique_over_each_map(self):
        for name, level in self.levels.items():
            names = [keys["name"] for keys, _ in level.entities if "name" in keys]
            self.assertEqual(sorted(names), sorted(set(names)), name)
            tags = [keys["_tags"] for keys in level.of("kinematic_mover") if "_tags" in keys]
            self.assertEqual(sorted(tags), sorted(set(tags)), name)

    def test_movers_wear_nothing_see_through_but_in_the_movers_maps(self):
        for name, level in self.levels.items():
            if name in (FLOORS, MOVERS, MOVERS_VIEW):
                continue
            for brush in level.brushes_of("kinematic_mover"):
                self.assertFalse(brush.see_through(), name)
        # In the floors map, only the movers' own rooms have such movers.
        for keys, brushes in self.levels[FLOORS].entities:
            if keys.get("name", "").startswith("lift_from_") or keys.get("name", "").endswith("_block"):
                self.assertFalse(any(brush.see_through() for brush in brushes), keys)

    def test_the_trimmed_catwalk_rail_ends_on_bars_and_the_untrimmed_one_does_not(self):
        level = self.levels[PLAYTEST]
        fence = "test/metal_fence_cutout"
        rails = {b.bounds[2]: b for b in level.clear if b.bounds[0] == 128 and b.bounds[4:] == [0, 32]}
        south, north = rails[192], rails[316]
        # At scale 4 a cell is 32 units: a bar over the first 12, then a hole.
        self.assertTrue(0 < north.bounds[1] % 32 <= 12)
        self.assertEqual([t in SEE_THROUGH for t in north.textures], [False, False, True, True, True, False])
        self.assertEqual(south.bounds[1] % 32, 0)
        self.assertEqual(set(south.textures), {fence})
        # Its top draws at v = -y / 4, which lies in a hole's rows.
        self.assertTrue(all(-y % 32 >= 12 for y in range(south.bounds[2] + 1, south.bounds[3])))

    def wearing(self, texture):
        """(brush, side) of every face of the playtest map in `texture`."""
        level = self.levels[PLAYTEST]
        return [(b, side) for b in level.world for side, worn in enumerate(b.textures) if worn == texture]

    def assert_in_sight(self, eye, spot):
        """Nothing, see-through brushes included, stands between `eye` and `spot`."""
        level = self.levels[PLAYTEST]
        solids = [b for keys, group in level.entities for b in group if keys["classname"] != "fluid_volume"]
        short = tuple(a + 0.999 * (b - a) for a, b in zip(eye, spot))
        for brush in solids:
            self.assertFalse(crosses(brush, eye, short), (eye, spot, brush.bounds))

    def test_height_mapped_textures_wear_only_the_faces_the_readme_compares(self):
        for texture in (CHUNKY, FINE):
            self.assertTrue((TEXTURES / f"{texture}_h.png").is_file(), texture)
        # West face of the far wall's north half, scale 8.
        ((chunky, side),) = self.wearing(CHUNKY)
        self.assertEqual((chunky.bounds, side, chunky.scales[side]), ([3936, 3952, 272, 720, -128, 224], 0, 8))
        # West face of its south half, and the south face of the arena's north wall.
        fine = sorted((b.bounds, side, b.scales[side]) for b, side in self.wearing(FINE))
        self.assertEqual(
            fine,
            [([3936, 3952, 192, 272, -128, 224], 0, 4), ([4608, 5888, 896, 912, 0, 256], 2, 4)],
        )

    def test_the_far_wall_shows_both_textures_through_the_doorways(self):
        for eye, least in ((CATWALK_EYE, 96), (SHADOW_ROOM_EYE, 45)):
            for y in (224, 320):
                spot = (3936, y, 64)
                self.assert_in_sight(eye, spot)
                self.assertGreater(metres(eye, spot), least)
        # The nearer eye is inside High's reach for the fine texture, 75 m at full.
        self.assertLess(metres(SHADOW_ROOM_EYE, (3936, 224, 64)), 75)

    def test_the_arena_wall_runs_in_sight_past_low_reach_for_the_fine_texture(self):
        for x in (5000, 5472, 5872):
            self.assert_in_sight(ARENA_EYE, (x, 896, 128))
        self.assertGreater(metres(ARENA_EYE, (5872, 896, 128)), 30)

    def test_carried_lamps_travel_in_the_open_from_their_first_waypoint(self):
        level = self.levels[PLAYTEST]
        points = {keys["name"]: keys for keys in level.of("kinematic_waypoint")}
        names = {keys["name"] for keys in level.of("kinematic_mover")}
        carried = level.of("light_dynamic") + level.of("light_dynamic_spot")
        self.assertEqual({keys["carrier"] for keys in carried}, names)
        movers = [entity for entity in level.entities if entity[0]["classname"] == "kinematic_mover"]
        for keys, (brush,) in movers:
            first = points[keys["path"]]
            last = points[first["next"]]
            middle = tuple((lo + hi) // 2 for lo, hi in brush.spans())
            self.assertEqual(origin(first), middle)
            swept = list(brush.bounds)
            swept[1] += origin(last)[0] - origin(first)[0]
            for solid in level.world:
                self.assertFalse(solid.meets(swept), solid.bounds)

    def test_playtest_walk_reaches_every_station_and_neither_booth(self):
        level = self.levels[PLAYTEST]
        x, y, z = origin(level.of("player_spawn")[0])
        reached = walkable(level.world, (x, y, z - 24))
        stations = {
            "the catwalk's flat half": (272, 256, 0),
            "the catwalk's height-mapped half": (560, 256, 0),
            "the room under the catwalk": (416, 416, -224),
            "the gallery lane": (1120, 256, 0),
            "in front of the cracked pane": (1664, 320, 0),
            "behind the cracked pane": (1664, 448, 0),
            "between the shadow panels and the wall": (2208, 160, 0),
            "the lamp's side of the shadow panels": (2208, 480, 0),
            "in line with the tinted panes": (2560, 416, 0),
            "beside the tank": (2752, 192, 0),
            "the balcony over the pool": (3264, 384, 0),
            "the far bank": (3856, 512, 0),
            "at the first booth": (4112, 416, 0),
            "at the second booth": (4432, 416, 0),
            "the arena, west of the fence": (5120, 224, 0),
            "the arena, east of the fence": (5376, 224, 0),
        }
        for eye in (CATWALK_EYE, SHADOW_ROOM_EYE, ARENA_EYE):
            stations[f"the comparing spot at x {eye[0]}"] = (eye[0], eye[1], 0)
        for name, spot in stations.items():
            self.assertIn(spot, reached, name)
        troopers = [origin(keys) for keys in level.of("rifle_trooper")]
        in_arena = [(x // 16 * 16, y, 0) in reached for x, y, _ in troopers]
        self.assertEqual(in_arena, [False, False, True, True, True])

    def deck(self, place):
        """The deck of a `lift_plan` entry's lift, at its low end."""
        name, *_ = place
        ((_, (brush,)),) = [e for e in self.levels[FLOORS].entities if e[0].get("name") == name]
        return brush

    def spot_on(self, deck, height):
        (x0, x1), (y0, y1), _ = deck.spans()
        return ((x0 + x1) // 2 // 16 * 16, (y0 + y1) // 2 // 16 * 16, height)

    def test_every_floor_opens_onto_its_lifts(self):
        """Each lift rests flush in both its passages, and each floor's walk
        reaches the lift below it from the one above, and its own room."""
        level = self.levels[FLOORS]
        heights = [floor.dz for floor in TOWER.floor_plan()]
        self.assertEqual(heights, sorted(heights))
        points = {keys["name"]: origin(keys) for keys in level.of("kinematic_waypoint")}
        lifts = [place[0] for place in TOWER.lift_plan()]
        self.assertEqual(
            lifts, [k["name"] for k in level.of("kinematic_mover") if k["name"].startswith("lift_from_")]
        )
        self.assertEqual(len(lifts), len(heights) - 1)
        decks = {height: [] for height in heights}
        for place, low, high in zip(TOWER.lift_plan(), heights, heights[1:]):
            name, brush = place[0], self.deck(place)
            rise = points[f"{name}_east"][2] - points[f"{name}_west"][2]
            self.assertEqual((brush.bounds[5], brush.bounds[5] + rise), (low, high))
            for height in (low, high):
                decks[height].append(solid_box(brush.bounds[:4] + [height - 12, height]))
            swept = brush.bounds[:5] + [high]
            for solid in level.world:
                self.assertFalse(solid.meets(swept), (name, solid.bounds))
        # Every door open.
        fixed = level.world + level.brushes_of("switch")
        for height, here in decks.items():
            spots = [self.spot_on(deck, height) for deck in here]
            near = [b for b in fixed if height - 256 < b.bounds[5] and b.bounds[4] < height + 512]
            reached = walkable(near + here, spots[0])
            self.assertTrue(set(spots) <= reached, height)
            self.assertGreater(len(reached), 1000)

    def test_every_tube_stands_outside_the_rooms(self):
        rooms = [
            self.reaching(*(b["bounds"] for b in TOWER.shifted(f.scene, f.dx, f.dz, f.dy)[0]))
            for f in TOWER.floor_plan()
        ]
        tubes = [self.reaching(*(b["bounds"] for b in TOWER.lift(*place)[0])) for place in TOWER.lift_plan()]
        for index, tube in enumerate(tubes):
            for other in rooms + tubes[:index]:
                self.assertFalse(solid_box(tube).meets(other), (tube, other))

    # For each cell the camera can be in, the engine loads the baked light of
    # every cell within 32 m, of every cell any of those can see from anywhere
    # inside it, and of every cell next to one of those. The next three tests
    # show that no floor loads another that way. From a room, the far end of a
    # tube is past 32 m, so its shaft is the most that is near enough. The shaft
    # sees no further than the second run of a passage. The next cell is then
    # the third run, never the room.

    def tubes(self):
        """`lift_plan`'s entries, each with the floors its lift joins."""
        plan = TOWER.floor_plan()
        return list(zip(TOWER.lift_plan(), plan, plan[1:]))

    def test_the_far_end_of_every_tube_is_past_the_light_loading_distance(self):
        self.assertEqual(len(self.tubes()), 16)
        for (name, *_, low, high), _, _ in self.tubes():
            # The shaft alone, from the top of one opening to the foot of the other.
            self.assertGreater(high - (low + 112), LOAD_AHEAD, name)

    def test_every_passage_has_three_runs_of_clear_air(self):
        level = self.levels[FLOORS]
        for (name, wall_x, side, lane, *_), *joined in self.tubes():
            for floor in joined:
                runs = TOWER.passage_air(wall_x, side, lane, floor.dz)
                for run in runs.values():
                    self.assertFalse(any(b.meets(run) for b in level.world), (name, run))
                # A cell may take in the doorway with part of the room. The
                # second run stands well clear of it.
                self.assertGreaterEqual(runs["across"][2] - runs["doorway"][3], 128)

    def test_no_shaft_sees_the_last_run_of_a_passage_or_a_room(self):
        level = self.levels[FLOORS]
        for (name, wall_x, side, lane, low, high), *joined in self.tubes():
            # Eyes over the whole shaft, and closer together level with a passage.
            shaft = TOWER.shaft_air(wall_x, side, lane, low, high)
            eyes = grid_points(shaft, (3, 3, 5))
            eyes += [eye for z in (low, high) for eye in grid_points((*shaft[:4], z, z + 112), (3, 3, 3))]
            for floor in joined:
                runs = TOWER.passage_air(wall_x, side, lane, floor.dz)
                # Up to 32 units of the second run may fall in the third's cell.
                last = list(runs["by the room"])
                last[0 if side < 0 else 1] += 32 * side
                # The room, and closely the part of it that faces the doorway.
                facing = (*sorted((wall_x, wall_x - side * 256)), *lane, floor.dz, floor.dz + 112)
                targets = grid_points(last, (5, 5, 3)) + grid_points(facing, (3, 3, 2))
                targets += grid_points(self.room_air(floor), (5, 5, 3))
                tube = self.reaching(shaft, *runs.values())
                shell = [v + (32 if index % 2 else -32) for index, v in enumerate(tube)]
                solids = [b for b in level.opaque if b.meets(shell)]
                for eye in eyes:
                    for spot in targets:
                        blocker = next((b for b in solids if crosses(b, eye, spot)), None)
                        self.assertIsNotNone(blocker, (name, eye, spot))
                        # The next line likely meets the same brush first.
                        solids.remove(blocker)
                        solids.insert(0, blocker)

    def room_air(self, floor):
        """The box inside a floor's shell."""
        brushes, _ = TOWER.shifted(floor.scene, floor.dx, floor.dz, floor.dy)
        shell = self.reaching(*(b["bounds"] for b in brushes))
        return [v + (-16 if side % 2 else 16) for side, v in enumerate(shell)]

    def reaching(self, *boxes):
        """The box round `boxes`."""
        return [(min if side % 2 == 0 else max)(values) for side, values in enumerate(zip(*boxes))]

    def test_no_light_reaches_another_floor(self):
        level = self.levels[FLOORS]
        plan = TOWER.floor_plan()
        for keys, _ in level.entities:
            if not keys["classname"].startswith("light"):
                continue
            z, reach = origin(keys)[2], int(keys["_falloff_range"])
            touched = [f.name for f in plan if z - reach < f.dz + f.height and z + reach > f.dz - f.depth]
            self.assertEqual(len(touched), 1, keys)

    def test_passage_lights_reach_no_room(self):
        """Nothing of a room is both in reach and in sight of a passage light."""
        level = self.levels[FLOORS]
        for place, *joined in self.tubes():
            name, wall_x, side, lane, *_ = place
            _, entities = TOWER.lift(*place)
            lights = [origin(e["keys"]) for e in entities if e["classname"] == "light"]
            self.assertEqual(len(lights), 4)
            for floor in joined:
                beside = sorted((wall_x, wall_x - side * 128))
                room = [*beside, lane[0] - 384, lane[1] + 384, floor.dz, floor.dz + 112]
                solids = [b for b in level.opaque if b.meets(self.reaching(room, around(lights[0], (-512, 512) * 3)))]
                for lamp in lights:
                    for spot in grid_points(room, (9, 57, 4)):
                        if math.dist(lamp, spot) < 300:
                            self.assertTrue(any(crosses(b, lamp, spot) for b in solids), (name, lamp, spot))

    def way_onto(self, name):
        """A floor, the wall its lift from below stands at, which side of the
        rooms that is, the doorway's lane, and the brush of the floor's door."""
        plan = TOWER.floor_plan()
        ((floor, place),) = [(f, p) for f, p in zip(plan[1:], TOWER.lift_plan()) if f.name == name]
        door_name = {"portcullis": "portcullis", "glass_fight": "fight_door"}[name]
        ((_, (door,)),) = [e for e in self.levels[FLOORS].entities if e[0].get("name") == door_name]
        _, wall_x, side, lane, _, _ = place
        return floor, wall_x, side, lane, door

    def test_a_shut_door_keeps_a_trooper_from_the_lift_that_brings_the_player(self):
        level = self.levels[FLOORS]
        for name in ("portcullis", "glass_fight"):
            floor, wall_x, side, lane, door = self.way_onto(name)
            low, high = floor.dz, floor.dz + floor.height
            ((x, y, _),) = [origin(k) for k in level.of("rifle_trooper") if low <= origin(k)[2] < high]
            solids = [b for b in level.world + level.brushes_of("switch") if low < b.bounds[5] and b.bounds[4] < high]
            solids += [b for b in level.world if b.bounds[5] == low]
            start = (x // 16 * 16, y, low)
            doorway = (wall_x + side * 16, sum(lane) // 2, low)
            self.assertIn(doorway, walkable(solids, start), name)
            self.assertNotIn(doorway, walkable(solids + [door], start), name)

    def test_the_portcullis_baffle_hides_the_way_in(self):
        """No line through the gate's opening reaches the doorway the player
        comes in by."""
        floor, wall_x, side, lane, door = self.way_onto("portcullis")
        height = (floor.dz, floor.dz + 112)
        baffle_x = sorted((wall_x - side * 160, wall_x - side * 176))
        (baffle,) = [b for b in self.levels[FLOORS].opaque if b.bounds[:2] == baffle_x and b.bounds[4] == floor.dz]
        opening = grid_points((*door.bounds[:2], *lane, *height), (2, 5, 5))
        doorway = grid_points((*sorted((wall_x, wall_x + side * 16)), *lane, *height), (2, 5, 5))
        for eye in opening:
            for spot in doorway:
                self.assertTrue(crosses(baffle, eye, spot), (eye, spot))

    def test_the_fight_starts_once_the_player_is_in_its_room(self):
        floor, wall_x, side, _, door = self.way_onto("glass_fight")
        (trigger,) = self.levels[FLOORS].brushes_of("trigger_volume")
        way = [side * x for x in (door.bounds[0], *trigger.bounds[:2], wall_x)]
        self.assertEqual(way, sorted(way))
        self.assertEqual(trigger.bounds[2:], [0, 512, floor.dz, floor.dz + 112])

    def test_the_plain_floors_differ_in_one_thing_each(self):
        plan = {floor.name: floor.scene for floor in TOWER.floor_plan()}

        def shape(name):
            return [b["bounds"] for b in plan[name][0]]

        def lights(name, classname="light"):
            return [e["keys"] for e in plan[name][1] if e["classname"] == classname]

        # One doorway more on every floor but the first.
        self.assertEqual(shape("static"), shape("dynamic"))
        self.assertEqual(shape("static"), shape("relief"))
        self.assertEqual(lights("static"), lights("dynamic"))
        self.assertEqual(lights("static"), lights("relief"))
        self.assertEqual(
            [dict(keys, light=0) for keys in lights("control")], [dict(keys, light=0) for keys in lights("static")]
        )
        # Live shadows go to static lights at least half as bright as the brightest.
        brightest = max(int(keys["light"]) for keys in self.levels[FLOORS].of("light"))
        self.assertEqual({keys["light"] for keys in lights("static")}, {brightest})
        self.assertTrue(all(keys["light"] < brightest / 2 for keys in lights("control")))
        self.assertEqual(len(lights("dynamic", "light_dynamic")), 6)
        # The one other dynamic light is the shadow movers' own.
        self.assertEqual(len(self.levels[FLOORS].of("light_dynamic_spot")), 1)
        self.assertEqual(len(self.levels[FLOORS].of("light_dynamic")), 6)

    def test_the_long_floor_outruns_both_surface_depth_levels(self):
        x0, x1 = TOWER.LONG_ROOM[:2]
        # High draws carved concrete to 14 m x 10.
        self.assertGreater((x1 - x0) * 0.0254, 140)

    def test_opaque_twin_differs_from_its_map_in_textures_alone(self):
        for name, twin in PAIRS:
            with self.subTest(name):
                first, second = self.levels[name], self.levels[twin]
                self.assertEqual(second.clear, [])
                self.assertEqual(len(first.entities), len(second.entities))
                for (keys, brushes), (twin_keys, twin_brushes) in zip(first.entities, second.entities):
                    self.assertEqual(keys, twin_keys)
                    self.assertEqual([b.bounds for b in brushes], [b.bounds for b in twin_brushes])
                    for brush, twin_brush in zip(brushes, twin_brushes):
                        kept = [t for t in brush.textures if t not in SEE_THROUGH]
                        if kept:
                            self.assertEqual(brush.textures, twin_brush.textures)

    def scene(self, name):
        return json.loads((MAPS / f"test-fixtures/{name}.scene.json").read_text(encoding="utf-8"))

    def eye(self, scene):
        """The scene's eye in map units, from engine metres."""
        x, y, z = scene["camera"]["position"]
        return tuple(round(v / 0.0254) for v in (-z, -x, y))

    def test_scene_pairs_share_a_pose_in_the_open(self):
        for name, twin in PAIRS:
            with self.subTest(name):
                scene, other = self.scene(name), self.scene(twin)
                self.assertEqual(scene["map"], f"content/dev/maps/{name}.prl")
                self.assertEqual(other["map"], f"content/dev/maps/{twin}.prl")
                for key in ("camera", "resolution", "reflection_quality"):
                    self.assertEqual(scene[key], other[key])
                self.assertNotEqual(scene["output"], other["output"])
                self.assertNotEqual(scene["measurement"]["report"], other["measurement"]["report"])
                place = around(self.eye(scene), (-4, 4) * 3)
                for _, brushes in self.levels[name].entities:
                    for brush in brushes:
                        self.assertFalse(brush.meets(place), brush.bounds)

    def view(self, name):
        """The eye and the half-extents of its frame one unit ahead, along +x."""
        scene = self.scene(name)
        self.assertEqual((scene["camera"]["yaw_deg"], scene["camera"]["pitch_deg"]), (0.0, 0.0))
        across = math.tan(math.radians(scene["camera"]["fov_deg"]) / 2)
        width, height = scene["resolution"]
        return self.eye(scene), across, across * height / width

    def test_perf_view_is_filled_by_eight_fences_then_a_glass_wall(self):
        level = self.levels["see-through-perf"]
        eye, across, up = self.view("see-through-perf")
        layers = sorted(level.clear, key=lambda b: b.bounds[0])
        self.assertEqual([b.textures[0] for b in layers], ["test/metal_fence_cutout"] * 8 + ["test/glass_tank"])
        room = [(0, 512), (0, 256)]
        self.assertTrue(all(b.spans()[1:] == room for b in layers))
        # The nearest layer fills the frame, so each layer crosses every line
        # of sight that leaves it.
        ahead = layers[0].bounds[0] - eye[0]
        for (lo, hi), middle, half in zip(room, eye[1:], (across, up)):
            self.assertLess(lo, middle - half * ahead)
            self.assertGreater(hi, middle + half * ahead)
        opaque = [b for b in level.opaque if b.meets((eye[0], 740, 0, 512, 0, 256))]
        self.assertEqual(opaque, [])

    def test_units_view_holds_two_hundred_sorted_units(self):
        level = self.levels["see-through-units"]
        eye, across, up = self.view("see-through-units")

        def in_view(brush):
            (x0, _), y_span, z_span = brush.spans()
            return all(
                abs(edge - middle) < half * (x0 - eye[0])
                for span, middle, half in ((y_span, eye[1], across), (z_span, eye[2], up))
                for edge in span
            )

        panes, blocks = level.clear, level.brushes_of("fluid_volume")
        self.assertTrue(all(in_view(b) for b in panes + blocks))
        # A pane draws the faces turned to the eye, water every plane.
        facing = sum(
            (eye[axis] < lo) + (eye[axis] > hi) for b in panes for axis, (lo, hi) in enumerate(b.spans())
        )
        self.assertEqual((facing, 6 * len(blocks)), (128, 72))
        self.assertEqual(len(level.of("fluid_volume")), len(blocks))
        # Nothing touches a pane or a block, so no face is clipped away.
        for brush in panes + blocks:
            grown = [v + (1 if side % 2 else -1) for side, v in enumerate(brush.bounds)]
            others = [b for b in level.world + blocks if b is not brush]
            self.assertFalse(any(other.meets(grown) for other in others), brush.bounds)

    def paths(self, name):
        """Mover name to (keys, brushes, where its first waypoint is, how far
        its last one is from there), every path followed by name."""
        level = self.levels[name]
        waypoints = level.of("kinematic_waypoint")
        points = {keys["name"]: keys for keys in waypoints}
        self.assertEqual(len(points), len(waypoints), name)
        paths = {}
        for keys, brushes in level.entities:
            if keys["classname"] != "kinematic_mover":
                continue
            first = points.pop(keys["path"])
            last = points.pop(first["next"])
            self.assertNotIn("next", last)
            travel = tuple(b - a for a, b in zip(origin(first), origin(last)))
            self.assertNotIn(keys["name"], paths)
            paths[keys["name"]] = (keys, brushes, origin(first), travel)
        self.assertEqual(points, {}, "a waypoint no mover uses")
        return paths

    def test_every_mover_starts_at_its_first_waypoint_and_travels_in_the_open(self):
        for name in (FLOORS, MOVERS, MOVERS_VIEW, f"{MOVERS_VIEW}-opaque"):
            level = self.levels[name]
            paths = self.paths(name)
            fixed = level.world + level.brushes_of("switch")
            swept = {}
            for mover, (_, brushes, start, travel) in paths.items():
                self.assertEqual(sum(step != 0 for step in travel), 1, mover)
                spans = [[b.spans()[axis] for b in brushes] for axis in range(3)]
                middle = tuple((min(lo for lo, _ in s) + max(hi for _, hi in s)) / 2 for s in spans)
                self.assertEqual(start, middle, mover)
                swept[mover] = [
                    [v + (min if side % 2 == 0 else max)(0, travel[side // 2]) for side, v in enumerate(b.bounds)]
                    for b in brushes
                ]
                for bounds in swept[mover]:
                    for solid in fixed:
                        self.assertFalse(solid.meets(bounds), (name, mover, solid.bounds))
            for mover, group in swept.items():
                others = [b for other, (_, brushes, _, _) in paths.items() if other != mover for b in brushes]
                self.assertFalse(any(b.meets(bounds) for b in others for bounds in group), (name, mover))

    def test_switches_and_triggers_name_movers_and_waypoints_that_exist(self):
        for name in (FLOORS, MOVERS):
            with self.subTest(name):
                self.check_switches(name)

    def check_switches(self, name):
        paths = self.paths(name)
        level = self.levels[name]
        nodes = {keys["name"] for keys in level.of("kinematic_waypoint")}
        driven = set()
        for keys in level.of("switch") + level.of("trigger_volume"):
            driven.add(keys["target_tag"])
            self.assertEqual(paths[keys["target_tag"]][0]["_tags"], keys["target_tag"])
            if keys["command"] == "go_to_path_node":
                self.assertIn(keys["command_arg"], nodes)
                self.assertTrue(keys["command_arg"].startswith(f"{keys['target_tag']}_"))
        waiting = {mover for mover, (keys, *_) in paths.items() if keys["start_on_spawn"] == "0"}
        self.assertEqual(driven, waiting)
        # No spot is in reach of two switches: each reaches 24 units, and a
        # player's own radius is 8.
        spots = level.brushes_of("switch")
        for i, one in enumerate(spots):
            for other in spots[:i]:
                grown = [v + (32 if side % 2 else -32) for side, v in enumerate(one.bounds)]
                reach = [v + (24 if side % 2 else -24) for side, v in enumerate(other.bounds)]
                near = Brush.__new__(Brush)
                near.bounds = reach
                self.assertFalse(near.meets(grown), (one.bounds, other.bounds))

    def test_the_movers_walk_holds_each_kind_of_mover(self):
        def worn(brush):
            kinds = {"cutout" if t in FENCES else "glass" for t in brush.textures if t in SEE_THROUGH}
            return kinds.pop() if kinds else "opaque"

        paths = self.paths(MOVERS)
        self.assertEqual(
            {mover: sorted({worn(b) for b in brushes}) for mover, (_, brushes, _, _) in paths.items()},
            {
                "portcullis": ["cutout"],
                "shadow_gate": ["cutout"],
                "shadow_plate": ["opaque"],
                "grate_lift": ["cutout"],
                "framed_door": ["cutout", "glass", "opaque"],
                "crossing_door": ["glass"],
                "pool_gate": ["cutout"],
                "pool_door": ["glass"],
                "fight_door": ["glass"],
            },
        )
        # The frame's own brushes are opaque on every side.
        self.assertEqual(sum(worn(b) == "opaque" for b in paths["framed_door"][1]), 5)
        # Slow enough to shoot through: over five seconds from end to end.
        keys, _, _, travel = paths["portcullis"]
        self.assertGreater(travel[2] * 0.0254 / float(keys["speed"]), 5)
        # The two shadow panels are one size and share the light evenly.
        (gate,), (plate,) = paths["shadow_gate"][1], paths["shadow_plate"][1]
        self.assertEqual([hi - lo for lo, hi in gate.spans()], [hi - lo for lo, hi in plate.spans()])
        (lamp,) = self.levels[MOVERS].of("light_dynamic_spot")
        self.assertEqual(origin(lamp)[0] - gate.bounds[1], plate.bounds[0] - origin(lamp)[0])

    def closed_doorways(self):
        """The doorway each door of the walk shuts, its frame and slot aside."""
        for mover in ("portcullis", "framed_door", "fight_door"):
            _, brushes, _, _ = self.paths(MOVERS)[mover]
            spans = [[b.spans()[axis] for b in brushes] for axis in (1, 2)]
            yield mover, [(min(lo for lo, _ in s), max(hi for _, hi in s)) for s in spans]

    def test_doors_fill_their_doorways_when_shut(self):
        for mover, spans in self.closed_doorways():
            self.assertEqual(spans, [(192, 320), (0, 112)], mover)

    def test_movers_walk_reaches_every_station(self):
        level = self.levels[MOVERS]
        paths = self.paths(MOVERS)
        x, y, z = origin(level.of("player_spawn")[0])
        fixed = level.world + level.brushes_of("switch")

        def posed(at_far_end):
            """Every mover's brushes, those named in `at_far_end` moved there."""
            solids = []
            for mover, (_, brushes, _, travel) in paths.items():
                step = travel if mover in at_far_end else (0, 0, 0)
                for brush in brushes:
                    moved = Brush.__new__(Brush)
                    moved.bounds = [v + step[side // 2] for side, v in enumerate(brush.bounds)]
                    solids.append(moved)
            return solids

        doors = {"portcullis", "framed_door", "fight_door"}
        stations = {
            "at the raise switch": (400, 336, 0),
            "beyond the portcullis": (720, 256, 0),
            "between the shadow panels and the wall": (1248, 160, 0),
            "the light's side of the shadow panels": (1248, 480, 0),
            "on the lift, down": (1888, 96, 0),
            "under the lift": (1888, 96, -96),
            "at the framed door's near switch": (2592, 128, 0),
            "beyond the framed door": (2848, 256, 0),
            "west of the crossing panes": (3200, 256, 0),
            "east of the crossing panes": (3392, 256, 0),
            "the pool's near bank": (3648, 256, 0),
            "the pool's far bank": (4288, 256, 0),
            "west of the fight door": (4640, 256, 0),
            "east of the fight door": (5216, 256, 0),
        }
        reached = walkable(fixed + posed(doors), (x, y, z - 24))
        for name, spot in stations.items():
            self.assertIn(spot, reached, name)
        # Shut, the portcullis ends the walk; the lift alone reaches the ledge.
        shut = walkable(fixed + posed(set()), (x, y, z - 24))
        self.assertNotIn(stations["beyond the portcullis"], shut)
        self.assertNotIn((2144, 96, 160), reached)
        lifted = walkable(fixed + posed(doors | {"grate_lift"}), (1888, 96, 160))
        self.assertIn((2144, 96, 160), lifted)

    def test_troopers_wait_behind_shut_doors(self):
        level = self.levels[MOVERS]
        troopers = [origin(keys) for keys in level.of("rifle_trooper")]
        doors = [self.paths(MOVERS)[mover][2][0] for mover in ("portcullis", "fight_door")]
        rooms = [(480, 960), (4864, 5344)]
        self.assertEqual(len(troopers), 2)
        for (x, _, _), door, (lo, hi) in zip(troopers, doors, rooms):
            self.assertTrue(lo < door < x < hi)
        # The fight's door starts only once the player is in its room.
        (trigger,) = level.brushes_of("trigger_volume")
        self.assertEqual(trigger.spans()[1], (0, 512))
        self.assertTrue(4384 < trigger.bounds[0] < trigger.bounds[1] < doors[1])

    def test_pool_movers_hang_just_clear_of_the_water(self):
        level = self.levels[MOVERS]
        (pool,) = level.brushes_of("fluid_volume")
        for mover in ("pool_gate", "pool_door"):
            _, (brush,), _, _ = self.paths(MOVERS)[mover]
            (x0, x1), (y0, y1), (z0, _) = brush.spans()
            self.assertTrue(pool.bounds[0] < x0 and x1 < pool.bounds[1])
            self.assertTrue(pool.bounds[2] <= y0 and y1 <= pool.bounds[3])
            self.assertEqual(z0 - pool.bounds[5], 4, mover)

    def test_movers_view_holds_four_gates_and_two_glass_doors_overlapping(self):
        level = self.levels[MOVERS_VIEW]
        eye, across, up = self.view(MOVERS_VIEW)
        paths = self.paths(MOVERS_VIEW)
        for name in (MOVERS_VIEW, f"{MOVERS_VIEW}-opaque"):
            held = self.scene(name)["force_movers"]
            self.assertEqual(held, [{"name": mover, "t": 0.0} for mover in paths])
        panels = sorted((brush for _, (brush,), _, _ in paths.values()), key=lambda b: b.bounds[0])
        self.assertEqual(
            [b.textures[0] for b in panels],
            ["test/metal_fence_cutout"] * 2
            + ["test/glass_tank"]
            + ["test/metal_fence_cutout"] * 2
            + ["test/glass_tank"],
        )
        # The near faces on screen, in fractions of the half frame.
        faces = []
        for brush in panels:
            (x0, _), y_span, z_span = brush.spans()
            ahead = x0 - eye[0]
            wide = [(v - eye[1]) / (across * ahead) for v in y_span]
            tall = [(v - eye[2]) / (up * ahead) for v in z_span]
            self.assertTrue(all(abs(v) < 1 for v in wide + tall), brush.bounds)
            faces.append((*wide, *tall))
        grid = [((i + 0.5) / 100 - 1, (j + 0.5) / 100 - 1) for i in range(200) for j in range(200)]
        cover = [{p for p in grid if a < p[0] < b and c < p[1] < d} for a, b, c, d in faces]
        for near, far in zip(cover, cover[1:]):
            self.assertGreater(len(near & far) / len(far), 0.35)
        # Opaque, each still shows a good part of itself.
        for index, face in enumerate(cover):
            shown = face - set().union(*cover[:index])
            self.assertGreater(len(shown) / len(face), 0.3, index)
        self.assertGreater(len(set().union(*cover)) / len(grid), 0.4)
        # Nothing but the room's own six slabs stands behind them, and no
        # panel touches the room or another panel.
        self.assertEqual((len(level.opaque), level.clear), (6, []))
        for brush in panels:
            grown = [v + (1 if side % 2 else -1) for side, v in enumerate(brush.bounds)]
            others = [b for b in level.world + panels if b is not brush]
            self.assertFalse(any(other.meets(grown) for other in others), brush.bounds)


if __name__ == "__main__":
    unittest.main()
