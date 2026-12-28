"""Tests for the oversized seam pair (`gen_stress_map.py --preset oversized-seam`)."""

import math
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from seam_pair_checks import (GENERATOR, CommandLineChecks, SeamPairChecks,  # noqa: E402
                              blocked, contains, distance, of_class, origin, overlap, quietly,
                              samples)

PAIR = GENERATOR.oversized_seam_pair
STRESS_PAIR = GENERATOR.stress_seam_pair
M = PAIR.UNIT_M
BAYS = PAIR.DEFAULT_BAYS


def kinds(side, kind):
    return [(point, falloff) for k, point, falloff in side.lights if k == kind]


class OversizedSeamTests(SeamPairChecks, unittest.TestCase):
    PRESET, STEM, PAIR = "oversized-seam", "oversized-seam", PAIR
    OUTSIDE_LIGHTS = 3

    @classmethod
    def generated_sides(cls):
        return quietly(PAIR.generate, BAYS, ["oversized-seam-a", "oversized-seam-b"],
                       GENERATOR.box_brush, GENERATOR.light_entity)

    def seam_block_box(self):
        return PAIR.block(BAYS)

    def seam_light_count(self):
        return len(PAIR.hall_lights(BAYS))

    def movers(self, entities):
        return {keys["name"]: (keys, boxes[0][0])
                for keys, boxes in of_class(entities, "kinematic_mover")}

    def test_the_blind_part_of_the_seam_sees_neither_mouth(self):
        # Both doors shut, each filling its doorway: nothing in the hall sees out.
        hx, hy = PAIR.half_hall(BAYS)
        for entities in self.maps:
            solids = [box for box, _ in entities[0][1] if overlap(box, PAIR.block(BAYS))]
            movers = self.movers(entities)
            shut = [movers[name][1] for name in ("seam_door_near", "seam_door_far")]
            self.assertEqual(shut, list(PAIR.door_boxes(BAYS)))
            eyes = samples((-hx, -hy, 0, hx, hy, PAIR.HALL_Z), (5, 5, 3))
            for door in shut:
                x = door[0] - 1 if door[0] < 0 else door[3] + 1
                mouth = samples((x - 1, door[1], 0, x + 1, door[4], door[5]), (2, 5, 3), inset=1)
                head_on = ((door[0] + door[3]) / 2 + (256 if door[0] < 0 else -256),
                           (door[1] + door[4]) / 2, 40)
                self.assertFalse(all(blocked(head_on, p, solids) for p in mouth),
                                 "the check can fail")
                for eye in eyes:
                    for point in mouth:
                        self.assertTrue(blocked(eye, point, solids + shut),
                                        f"{eye} sees {point}")

    def test_the_doors_spawn_shut_and_open_on_use(self):
        for entities in self.maps:
            movers = self.movers(entities)
            triggers = {keys["target_tag"]: (keys, boxes[0][0])
                        for keys, boxes in of_class(entities, "trigger_volume")}
            self.assertEqual(set(triggers), {"seam_door_near", "seam_door_far"})
            for name, (keys, box) in triggers.items():
                door, shut = movers[name]
                self.assertEqual((door["start_on_spawn"], door["_tags"]), ("0", name))
                self.assertEqual(keys["activation"], "use")
                self.assertTrue(box[0] < shut[0] and box[3] > shut[3])

    def test_the_movers_are_the_same_in_both_maps(self):
        a, b = ([(keys, boxes) for keys, boxes in entities
                 if keys["classname"] in ("kinematic_mover", "kinematic_waypoint",
                                          "trigger_volume")]
                for entities in self.maps)
        self.assertEqual(a, b)
        self.assertEqual(len(a), 3 + 6 + 2)

    def test_the_hall_holds_thousands_of_probe_blocks(self):
        self.assertGreaterEqual(PAIR.hall_bricks(BAYS), 3000)

    def test_the_hall_has_casting_and_changing_lights_and_a_clear_lift(self):
        for entities, side in zip(self.maps, self.sides):
            _, seam = of_class(entities, "level_seam")[0]
            lights = [keys for keys, _ in of_class(entities, "light")
                      if any(contains(box, origin(keys)) for box, _ in seam)]
            brightest = max(int(k["light"]) for k, _ in of_class(entities, "light")
                            if k["_bake_only"] == "0")
            changing = [k for k in lights
                        if k["style"] != "0" or "brightness_curve" in k]
            casting = [k for k in of_class(entities, "light") + of_class(entities, "light_spot")
                       if k[0] not in changing and k[0]["_bake_only"] == "0"
                       and any(contains(box, origin(k[0])) for box, _ in seam)]
            self.assertGreaterEqual(len(changing), 8)
            self.assertGreaterEqual(len(casting), 20)
            for keys, _ in casting:
                self.assertGreaterEqual(int(keys["light"]), brightest / 2)
                self.assertGreaterEqual(int(keys["_falloff_range"]) * M, 4.0)
            x0, y0, z0, x1, y1, z1 = PAIR.LIFT
            swept = (x0, y0, z0, x1, y1, z1 + PAIR.LIFT_TRAVEL)
            for box in side.boxes:
                self.assertFalse(overlap(swept, box), box)
            for _, point, _ in side.lights:
                self.assertFalse(contains(swept, point), point)
            self.assertTrue(any(distance(point, swept) < falloff
                                for point, falloff in kinds(side, "hall")))

    def test_the_prefetch_region_is_a_slab_by_the_near_door(self):
        for entities, side, style in zip(self.maps, self.sides, PAIR.STYLES):
            (keys, boxes), = of_class(entities, "level_seam_prefetch")
            self.assertEqual(keys["seam"], PAIR.SEAM_NAME)
            box = boxes[0][0]
            self.assertFalse(overlap(box, PAIR.block(BAYS)))
            vestibule = side.spaces["vestibule"]
            self.assertTrue(all(vestibule[k] <= box[k] and box[k + 3] <= vestibule[k + 3]
                                for k in range(3)))
            x = -box[0] if style.turned else box[3]
            self.assertLess((PAIR.block(BAYS)[0] - x) * M, 4.0)

    def test_the_bump_blocks_the_straight_walk_to_the_door(self):
        for side, style in zip(self.sides, PAIR.STYLES):
            start = STRESS_PAIR.turned_point(side.spawn, False)
            door = STRESS_PAIR.turned_point((PAIR.block(BAYS)[0] - 1, PAIR.DOOR_Y, 40),
                                            style.turned)
            self.assertTrue(blocked((start[0], start[1], 40), door, side.boxes), side.suffix)

    def test_no_brush_overlaps_another(self):
        for side in self.sides:
            for i, a in enumerate(side.boxes):
                for b in side.boxes[i + 1:]:
                    self.assertFalse(overlap(a, b), f"{side.suffix}: {a} and {b}")

    def test_the_hall_can_be_sized(self):
        small = self.written_pair("--hall-bays", "4", "5")
        self.assertNotEqual(small, self.texts)
        self.assertLess(PAIR.hall_bricks((4, 5)), PAIR.hall_bricks(BAYS))


class CommandLineTests(CommandLineChecks, unittest.TestCase):
    def test_a_hall_too_small_or_too_large_is_refused(self):
        for bays in (("3", "8"), ("8", "200")):
            message = self.refusal("--preset", "oversized-seam", "-o", "@pair",
                                   "--hall-bays", *bays)
            self.assertIn("hall", message)

    def test_the_other_presets_knobs_are_refused(self):
        self.assertIn("--enemies", self.refusal(
            "--preset", "oversized-seam", "-o", "@pair", "--enemies", "9"))


if __name__ == "__main__":
    unittest.main()
