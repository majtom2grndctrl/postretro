"""Tests for the stress seam pair (`gen_stress_map.py --preset seam-pair`)."""

import contextlib
import importlib.util
import io
import math
import re
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).parents[2]
MAPS = ROOT / "content" / "dev" / "maps"


def load_generator_module():
    script = ROOT / "tools" / "gen_stress_map.py"
    spec = importlib.util.spec_from_file_location("gen_stress_map_seam_test", script)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


GENERATOR = load_generator_module()
PAIR = GENERATOR.stress_seam_pair
SMALL = ["--hall-bays", "6", "4"]


def run(*args):
    with contextlib.redirect_stdout(io.StringIO()):
        GENERATOR.main(["--preset", "seam-pair", *args])


def written_pair(*args):
    """The text of both maps, freshly generated."""
    with tempfile.TemporaryDirectory() as tmp:
        run("-o", str(Path(tmp) / "stress-seam"), *args)
        return [(Path(tmp) / f"stress-seam-{s}.map").read_text() for s in "ab"]


def parse_map(text):
    """Entities as `(keys, boxes)`; a box carries its face lines too, so two
    brushes compare by geometry and by texture."""
    entities, keys, boxes, faces, depth = [], {}, [], [], 0
    for line in text.splitlines():
        if line == "{":
            depth += 1
            if depth == 1:
                keys, boxes = {}, []
            else:
                faces = []
        elif line == "}":
            depth -= 1
            if depth == 0:
                entities.append((keys, boxes))
            else:
                boxes.append(box_of(faces))
        elif line.startswith('"'):
            key, value = line[1:-1].split('" "')
            keys[key] = value
        elif line.startswith("("):
            faces.append(line)
    return entities


def box_of(faces):
    points, textures = [], []
    for face in faces:
        parts = face.replace("(", " ").replace(")", " ").split()
        nums = [int(v) for v in parts[:9]]
        points += [nums[0:3], nums[3:6], nums[6:9]]
        textures.append(tuple(parts[9:]))
    low = tuple(min(p[k] for p in points) for k in range(3))
    high = tuple(max(p[k] for p in points) for k in range(3))
    return low + high, tuple(textures)


def origin(keys):
    return tuple(int(v) for v in keys["origin"].split())


def of_class(entities, classname):
    return [(keys, boxes) for keys, boxes in entities if keys["classname"] == classname]


def overlap(a, b):
    return all(a[k] < b[k + 3] and b[k] < a[k + 3] for k in range(3))


def contains(box, point):
    return all(box[k] < point[k] < box[k + 3] for k in range(3))


def distance(point, box):
    return math.sqrt(sum(max(box[k] - point[k], 0, point[k] - box[k + 3]) ** 2
                         for k in range(3)))


def blocked(a, b, solids):
    """True when the segment a-b passes through the inside of a solid box."""
    for box in solids:
        enter, leave = 0.0, 1.0
        for k in range(3):
            d = b[k] - a[k]
            if d == 0:
                if not box[k] < a[k] < box[k + 3]:
                    break
                continue
            t0, t1 = sorted(((box[k] - a[k]) / d, (box[k + 3] - a[k]) / d))
            enter, leave = max(enter, t0), min(leave, t1)
        else:
            if leave - enter > 1e-9:
                return True
    return False


def samples(box, counts, inset=2):
    """Points spread over a box, its corners included, just inside its faces."""
    axes = []
    for k, n in enumerate(counts):
        lo, hi = box[k] + inset, box[k + 3] - inset
        axes.append([lo + (hi - lo) * i / (n - 1) for i in range(n)])
    return [(x, y, z) for x in axes[0] for y in axes[1] for z in axes[2]]


class SeamPairTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.texts = written_pair(*SMALL)
        cls.maps = [parse_map(text) for text in cls.texts]
        with contextlib.redirect_stdout(io.StringIO()):
            cls.sides = PAIR.generate((6, 4), ["stress-seam-a", "stress-seam-b"],
                                      GENERATOR.box_brush, GENERATOR.light_entity)

    def seam_space(self, entities):
        """All that stands in the seam block, measured from the seam's own
        bounds centre: its solids, its seam brushes, and every light in it."""
        (keys, seam), = of_class(entities, "level_seam")
        low = [min(box[k] for box, _ in seam) for k in range(3)]
        high = [max(box[k + 3] for box, _ in seam) for k in range(3)]
        centre = [(a + b) / 2 for a, b in zip(low, high)]

        def relative(box):
            return tuple(v - centre[k % 3] for k, v in enumerate(box))

        block = PAIR.BLOCK
        solids = [(relative(box), textures) for box, textures in entities[0][1]
                  if overlap(box, block)]
        lights = [({**keys, "origin": relative(origin(keys))}) for keys, _ in entities
                  if "light" in keys and contains(block, origin(keys))]
        return solids, [(relative(box), t) for box, t in seam], lights

    def test_the_seam_space_is_the_same_brush_for_brush_in_both_maps(self):
        (solids_a, seam_a, lights_a), (solids_b, seam_b, lights_b) = map(
            self.seam_space, self.maps)
        self.assertEqual(solids_a, solids_b)
        self.assertEqual(seam_a, seam_b)
        self.assertEqual(lights_a, lights_b)
        self.assertGreater(len(solids_a), 10)
        self.assertEqual(len(lights_a), len(PAIR.HALLWAY_LIGHTS))

    def test_the_seam_covers_the_whole_hallway_and_nothing_else(self):
        for entities in self.maps:
            (_, seam), = of_class(entities, "level_seam")
            brushes = [box for box, _ in seam]
            solids = [box for box, _ in entities[0][1] if overlap(box, PAIR.BLOCK)]
            for box in solids:
                self.assertFalse(any(overlap(box, brush) for brush in brushes), box)

            def volume(box):
                return math.prod(box[k + 3] - box[k] for k in range(3))

            # Neither the solids nor the seam's brushes overlap, so the two
            # filling the block means every open unit of it is seam.
            self.assertEqual(sum(map(volume, solids + brushes)), volume(PAIR.BLOCK))

    def test_each_seam_targets_the_other_map_in_the_catalog(self):
        catalog = (ROOT / "content/dev/scripts/frontend-menu.ts").read_text()
        for entities, own, other in zip(self.maps, "ab", "ba"):
            (keys, _), = of_class(entities, "level_seam")
            self.assertEqual(keys["target"], f"stress-seam-{other}")
            self.assertEqual(keys["mode"], "seamless")
            self.assertEqual(keys["name"], PAIR.SEAM_NAME)
            self.assertIn(f'id: "stress-seam-{own}",\n    path: "maps/stress-seam-{own}.prl"',
                          catalog)

    def test_no_light_outside_the_seam_reaches_into_it(self):
        # A light that reached in would light the two copies differently.
        for entities in self.maps:
            (_, seam), = of_class(entities, "level_seam")
            outside = [keys for keys, _ in entities
                       if "light" in keys and not contains(PAIR.BLOCK, origin(keys))]
            self.assertGreater(len(outside), 10)
            for keys in outside:
                gap = min(distance(origin(keys), box) for box, _ in seam)
                self.assertGreater(gap, int(keys["_falloff_range"]), keys["origin"])

    def test_the_middle_leg_sees_neither_mouth(self):
        solids = PAIR.seam_block()
        x0, y0, x1, y1 = PAIR.HALLWAY[PAIR.BLIND_LEG]
        eyes = samples((x0, y0, 0, x1, y1, PAIR.HALL_H), (9, 5, 3))
        for x, rect in ((PAIR.BLOCK[0], PAIR.HALLWAY[0]), (PAIR.BLOCK[3], PAIR.HALLWAY[-1])):
            mouth = samples((x - 1, rect[1], 0, x + 1, rect[3], PAIR.HALL_H), (2, 7, 3), inset=1)
            for eye in eyes:
                for point in mouth:
                    self.assertTrue(blocked(eye, point, solids), f"{eye} sees {point}")

    def test_nothing_near_the_seam_sees_the_dense_hall(self):
        # The hall opens only at the last link's end, so sight of the hall is
        # sight of that opening. The last leg is left out: it lies past every
        # reach, which the next test holds.
        way_in, last = f"link{PAIR.LEGS}", f"leg{PAIR.LEGS - 1}"
        for side in self.sides:
            hall = side.spaces["hall"]
            solids = [box for box in side.boxes if not overlap(box, hall)]
            link = side.spaces[way_in]
            x = hall[3] if hall[3] == link[0] else hall[0]
            self.assertIn(x, (link[0], link[3]), "the last link touches the hall")
            opening = samples((x - 1, *link[1:3], x + 1, *link[4:6]), (2, 5, 3), inset=1)

            def sees(name):
                return any(not blocked(eye, point, solids)
                           for eye in samples(side.spaces[name], (4, 4, 2))
                           for point in opening)

            self.assertTrue(sees(way_in), "the check can fail")
            near = [name for name in side.spaces if name not in ("hall", last, way_in)]
            self.assertIn("court", near)
            for name in near:
                self.assertFalse(sees(name), f"{side.suffix}: {name} sees the hall")

    def test_the_approach_outruns_the_prefetch_reach_and_the_lead(self):
        self.assertGreater(PAIR.path_length_m(), PAIR.needed_path_m())
        source = (ROOT / "crates/level-compiler/src/seam_windows.rs").read_text()

        def constant(name):
            return float(re.search(rf"const {name}: f64 = ([\d.]+);", source).group(1))

        self.assertAlmostEqual(
            PAIR.PREFETCH_M,
            constant("SUSTAINED_SPEED_METERS_PER_SECOND") * constant("DISPATCH_TO_READY_SECONDS"))

    def test_each_map_is_sealed_and_walks_from_the_hall_to_the_far_stub(self):
        for side in self.sides:
            axes = [sorted({b[k] for b in side.boxes} | {b[k + 3] for b in side.boxes})
                    for k in range(3)]
            index = [{v: i for i, v in enumerate(axis)} for axis in axes]
            solid = set()
            for box in side.boxes:
                spans = [range(index[k][box[k]], index[k][box[k + 3]]) for k in range(3)]
                cells = {(i, j, n) for i in spans[0] for j in spans[1] for n in spans[2]}
                solid |= cells

            def cell(point):
                return tuple(max(i for i, v in enumerate(axes[k]) if v <= point[k])
                             for k in range(3))

            start = cell(side.spawn)
            seen, stack = {start}, [start]
            while stack:
                at = stack.pop()
                for k in range(3):
                    for step in (-1, 1):
                        to = at[:k] + (at[k] + step,) + at[k + 1:]
                        self.assertTrue(0 <= to[k] < len(axes[k]) - 1,
                                        f"{side.suffix} leaks at {at}")
                        if to not in solid and to not in seen:
                            seen.add(to)
                            stack.append(to)
            for name, box in side.spaces.items():
                # A corner, where no column stands.
                corner = tuple(box[k] + 1 for k in range(3))
                self.assertTrue(cell(corner) in seen, f"{side.suffix}: {name} is cut off")

    def test_no_brush_overlaps_another_but_the_halls_own(self):
        for side in self.sides:
            hall = side.spaces["hall"]
            boxes = [b for b in side.boxes if not overlap(b, hall)]
            for i, a in enumerate(boxes):
                for b in boxes[i + 1:]:
                    self.assertFalse(overlap(a, b), f"{side.suffix}: {a} and {b}")

    def test_lights_and_the_player_start_stand_in_open_air(self):
        for side in self.sides:
            for point in [side.spawn] + [at for _, at, _ in side.lights]:
                self.assertFalse(any(contains(box, point) for box in side.boxes), point)

    def test_the_pool_lies_in_the_court_floor_with_the_loft_above_it(self):
        for entities, side in zip(self.maps, self.sides):
            (keys, ((water, _),)), = of_class(entities, "fluid_volume")
            self.assertEqual(keys["fluid"], "water")
            pool = side.spaces["pool"]
            self.assertEqual(water[:5], pool[:5])
            self.assertLess(water[5], pool[5])
            loft = side.spaces["loft"]
            self.assertGreater(loft[2], 0)
            self.assertEqual((loft[0], loft[3]), (pool[0], pool[3]))

    def test_the_halls_hold_static_and_animated_lights(self):
        texts = written_pair()
        for entities in map(parse_map, texts):
            lights = [keys for keys, _ in entities if "light" in keys]
            animated = [keys for keys in lights if "brightness_curve" in keys]
            self.assertGreaterEqual(len(animated), 10)
            self.assertGreaterEqual(len(lights) - len(animated), 80)

    def test_pulsing_lights_reach_no_wall_floor_or_ceiling(self):
        # Each large surface one touches loads whole with the level, which the
        # seam's window cannot shrink.
        with contextlib.redirect_stdout(io.StringIO()):
            full = PAIR.generate(PAIR.DEFAULT_BAYS, ["stress-seam-a", "stress-seam-b"],
                                 GENERATOR.box_brush, GENERATOR.light_entity)
        for entities, sides in ((self.maps, self.sides), (map(parse_map, written_pair()), full)):
            for level, side in zip(entities, sides):
                hall = side.spaces["hall"]
                pulsing = [keys for keys, _ in level if "brightness_curve" in keys]
                self.assertTrue(pulsing)
                for keys in pulsing:
                    at = origin(keys)
                    gap = min(min(at[k] - hall[k], hall[k + 3] - at[k]) for k in range(3))
                    self.assertGreater(gap, int(keys["_falloff_range"]), at)

    def test_the_two_maps_differ_outside_the_seam(self):
        a, b = ({box for box, _ in entities[0][1]} for entities in self.maps)
        self.assertGreater(len(a - b), 50)

    def test_same_arguments_give_the_same_bytes(self):
        self.assertEqual(self.texts, written_pair(*SMALL))

    def test_committed_maps_match_the_generator(self):
        for text, side in zip(written_pair(), "ab"):
            committed = (MAPS / f"stress-seam-{side}.map").read_text()
            self.assertTrue(committed == text,
                            f"stress-seam-{side}.map is stale: regenerate it")


class CommandLineTests(unittest.TestCase):
    def refusal(self, *args):
        """The message of a refused command, which must write nothing."""
        with tempfile.TemporaryDirectory() as tmp:
            errors = io.StringIO()
            args = [str(Path(tmp) / a[1:]) if a.startswith("@") else a for a in args]
            with contextlib.redirect_stderr(errors), \
                    contextlib.redirect_stdout(io.StringIO()), \
                    self.assertRaises(SystemExit) as caught:
                GENERATOR.main(args)
            self.assertNotEqual(caught.exception.code, 0)
            self.assertEqual(list(Path(tmp).iterdir()), [])
        return errors.getvalue().splitlines()[-1]

    def test_a_hall_too_small_or_past_the_coordinate_bound_is_refused(self):
        pair = ("--preset", "seam-pair", "-o", "@pair", "--hall-bays")
        self.assertIn("at least 6 x 4", self.refusal(*pair, "5", "4"))
        self.assertIn("at least 6 x 4", self.refusal(*pair, "6", "3"))
        self.assertIn("coordinate bound", self.refusal(*pair, "80", "15"))
        self.assertIn("coordinate bound", self.refusal(*pair, "18", "200"))

    def test_an_output_that_cannot_name_two_maps_is_refused(self):
        self.assertIn("a stem", self.refusal("--preset", "seam-pair", "-o", "@pair.map"))
        self.assertIn("no folder", self.refusal("--preset", "seam-pair", "-o", "@none/pair"))

    def test_the_warrens_knobs_are_refused(self):
        message = self.refusal("--preset", "seam-pair", "-o", "@pair", "--seed", "2",
                               "--crates", "3", "--no-stairs")
        for flag in ("--seed", "--crates", "--no-stairs"):
            self.assertIn(flag, message)

    def test_hall_bays_belong_to_the_pair_alone(self):
        self.assertIn("--preset seam-pair",
                      self.refusal("--hall-bays", "8", "8", "-o", "@warren.map"))


if __name__ == "__main__":
    unittest.main()
