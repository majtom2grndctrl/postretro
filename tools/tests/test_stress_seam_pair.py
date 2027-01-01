"""Tests for the stress seam pair (`gen_stress_map.py --preset seam-pair`)."""

import re
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from seam_pair_checks import (GENERATOR, ROOT, CommandLineChecks, SeamPairChecks,  # noqa: E402
                              blocked, of_class, origin, overlap, parse_map, quietly, samples)

PAIR = GENERATOR.stress_seam_pair


def sides(bays):
    return quietly(PAIR.generate, bays, ["stress-seam-a", "stress-seam-b"],
                   GENERATOR.box_brush, GENERATOR.light_entity)


class SeamPairTests(SeamPairChecks, unittest.TestCase):
    PRESET, STEM, PAIR = "seam-pair", "stress-seam", PAIR
    ARGS = ("--hall-bays", "6", "4")
    BLIND = PAIR.HALLWAY[PAIR.BLIND_LEG]

    @classmethod
    def generated_sides(cls):
        return sides((6, 4))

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

    def test_no_brush_overlaps_another_but_the_halls_own(self):
        for side in self.sides:
            hall = side.spaces["hall"]
            boxes = [b for b in side.boxes if not overlap(b, hall)]
            for i, a in enumerate(boxes):
                for b in boxes[i + 1:]:
                    self.assertFalse(overlap(a, b), f"{side.suffix}: {a} and {b}")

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
        texts = self.written_pair()
        for entities in map(parse_map, texts):
            lights = [keys for keys, _ in entities if "light" in keys]
            animated = [keys for keys in lights if "brightness_curve" in keys]
            self.assertGreaterEqual(len(animated), 10)
            self.assertGreaterEqual(len(lights) - len(animated), 80)

    def test_pulsing_lights_reach_no_wall_floor_or_ceiling(self):
        # Each large surface one touches loads whole with the level, which the
        # seam's window cannot shrink.
        full = map(parse_map, self.written_pair())
        for entities, pair in ((self.maps, self.sides), (full, sides(PAIR.DEFAULT_BAYS))):
            for level, side in zip(entities, pair):
                hall = side.spaces["hall"]
                pulsing = [keys for keys, _ in level if "brightness_curve" in keys]
                self.assertTrue(pulsing)
                for keys in pulsing:
                    at = origin(keys)
                    gap = min(min(at[k] - hall[k], hall[k + 3] - at[k]) for k in range(3))
                    self.assertGreater(gap, int(keys["_falloff_range"]), at)


class CommandLineTests(CommandLineChecks, unittest.TestCase):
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
