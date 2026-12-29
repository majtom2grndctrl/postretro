"""What both generated seam pairs promise, and the map reading their tests share.
Not a test file: `test_stress_seam_pair.py` and `test_horde_seam_pair.py` mix
these in."""

import contextlib
import importlib.util
import io
import math
import tempfile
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


def quietly(call, *args):
    with contextlib.redirect_stdout(io.StringIO()):
        return call(*args)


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


def check_shut_doors_hide(test, solids, doors, eyes):
    """Fails unless the doors, shut in their doorways, keep every eye from seeing
    out of either end. Each door's doorway runs along X."""
    for door in doors:
        x = door[0] - 1 if door[0] < 0 else door[3] + 1
        mouth = samples((x - 1, door[1], 0, x + 1, door[4], door[5]), (2, 5, 3), inset=1)
        head_on = ((door[0] + door[3]) / 2 + (192 if door[0] < 0 else -192),
                   (door[1] + door[4]) / 2, 40)
        test.assertFalse(all(blocked(head_on, p, solids) for p in mouth), "the check can fail")
        for eye in eyes:
            for point in mouth:
                test.assertTrue(blocked(eye, point, solids + doors), f"{eye} sees {point}")


class SeamPairChecks:
    """A test case mixes this in and names its preset, its layout module, its
    maps' stem, the arguments its checks run with, and the plan rect inside the
    seam that must see neither mouth."""
    PRESET = STEM = PAIR = BLIND = None
    ARGS = ()
    OUTSIDE_LIGHTS = 10        # more than this many stand outside the seam

    @classmethod
    def written_pair(cls, *args):
        """The text of both maps, freshly generated."""
        with tempfile.TemporaryDirectory() as tmp:
            quietly(GENERATOR.main,
                    ["--preset", cls.PRESET, "-o", str(Path(tmp) / cls.STEM), *args])
            return [(Path(tmp) / f"{cls.STEM}-{s}.map").read_text() for s in "ab"]

    @classmethod
    def generated_sides(cls):
        raise NotImplementedError

    @classmethod
    def setUpClass(cls):
        cls.texts = cls.written_pair(*cls.ARGS)
        cls.maps = [parse_map(text) for text in cls.texts]
        cls.sides = cls.generated_sides()

    def seam_block_box(self):
        return self.PAIR.BLOCK

    def seam_light_count(self):
        return len(self.PAIR.HALLWAY_LIGHTS)

    def seam_space(self, entities):
        """All that stands in the seam block, measured from the seam's own
        bounds centre: its solids, its seam brushes, and every light in it."""
        (keys, seam), = of_class(entities, "level_seam")
        low = [min(box[k] for box, _ in seam) for k in range(3)]
        high = [max(box[k + 3] for box, _ in seam) for k in range(3)]
        centre = [(a + b) / 2 for a, b in zip(low, high)]

        def relative(box):
            return tuple(v - centre[k % 3] for k, v in enumerate(box))

        block = self.seam_block_box()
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
        self.assertGreater(len(solids_a), 5)
        self.assertEqual(len(lights_a), self.seam_light_count())

    def test_the_seam_covers_the_whole_hallway_and_nothing_else(self):
        for entities in self.maps:
            (_, seam), = of_class(entities, "level_seam")
            brushes = [box for box, _ in seam]
            block = self.seam_block_box()
            solids = [box for box, _ in entities[0][1] if overlap(box, block)]
            for box in solids:
                self.assertFalse(any(overlap(box, brush) for brush in brushes), box)

            def volume(box):
                return math.prod(box[k + 3] - box[k] for k in range(3))

            # Neither the solids nor the seam's brushes overlap, so the two
            # filling the block means every open unit of it is seam.
            self.assertEqual(sum(map(volume, solids + brushes)), volume(block))

    def test_the_blind_part_of_the_seam_sees_neither_mouth(self):
        pair = self.PAIR
        solids = [box for box, _ in self.maps[0][0][1] if overlap(box, pair.BLOCK)]
        x0, y0, x1, y1 = self.BLIND
        eyes = samples((x0, y0, 0, x1, y1, pair.HALL_H), (9, 5, 3))
        for x, rect in ((pair.BLOCK[0], pair.HALLWAY[0]), (pair.BLOCK[3], pair.HALLWAY[-1])):
            mouth = samples((x - 1, rect[1], 0, x + 1, rect[3], pair.HALL_H), (2, 7, 3), inset=1)
            leg = ((rect[0] + rect[2]) / 2, (rect[1] + rect[3]) / 2, 40)
            self.assertFalse(all(blocked(leg, point, solids) for point in mouth),
                             "the check can fail")
            for eye in eyes:
                for point in mouth:
                    self.assertTrue(blocked(eye, point, solids), f"{eye} sees {point}")

    def test_each_seam_targets_the_other_map_in_the_catalog(self):
        catalog = (ROOT / "content/dev/scripts/frontend-menu.ts").read_text()
        for entities, own, other in zip(self.maps, "ab", "ba"):
            (keys, _), = of_class(entities, "level_seam")
            self.assertEqual(keys["target"], f"{self.STEM}-{other}")
            self.assertEqual(keys["mode"], "seamless")
            self.assertEqual(keys["name"], self.PAIR.SEAM_NAME)
            self.assertIn(f'id: "{self.STEM}-{own}",\n    path: "maps/{self.STEM}-{own}.prl"',
                          catalog)

    def test_no_light_outside_the_seam_reaches_into_it(self):
        # A light that reached in would light the two copies differently.
        for entities in self.maps:
            (_, seam), = of_class(entities, "level_seam")
            outside = [keys for keys, _ in entities
                       if "light" in keys and not contains(self.seam_block_box(), origin(keys))]
            self.assertGreater(len(outside), self.OUTSIDE_LIGHTS)
            for keys in outside:
                gap = min(distance(origin(keys), box) for box, _ in seam)
                self.assertGreater(gap, int(keys["_falloff_range"]), keys["origin"])

    def test_each_map_is_sealed_and_reaches_every_space_from_the_start(self):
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

    def test_lights_and_the_player_start_stand_in_open_air(self):
        for side in self.sides:
            for point in [side.spawn] + [at for _, at, _ in side.lights]:
                self.assertFalse(any(contains(box, point) for box in side.boxes), point)

    def test_the_two_maps_differ_outside_the_seam(self):
        block = self.seam_block_box()
        a, b = ({box for box, _ in entities[0][1] if not overlap(box, block)}
                for entities in self.maps)
        self.assertGreater(len(a - b), len(a) // 2)

    def test_same_arguments_give_the_same_bytes(self):
        self.assertEqual(self.texts, self.written_pair(*self.ARGS))

    def test_committed_maps_match_the_generator(self):
        for text, side in zip(self.written_pair(), "ab"):
            committed = (MAPS / f"{self.STEM}-{side}.map").read_text()
            self.assertTrue(committed == text,
                            f"{self.STEM}-{side}.map is stale: regenerate it")


class CommandLineChecks:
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
