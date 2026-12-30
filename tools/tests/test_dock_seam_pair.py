"""Tests for the dock seam pair (`gen_stress_map.py --preset dock-seam`)."""

import math
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from seam_pair_checks import (GENERATOR, MAPS, CommandLineChecks, SeamPairChecks,  # noqa: E402
                              blocked, check_shut_doors_hide, contains, of_class, origin,
                              overlap, quietly, samples)

PAIR = GENERATOR.dock_seam_pair
M = GENERATOR.stress_seam_pair.UNIT_M
HEAD = 80                      # a standing player's height in map units, rounded up


class DockSeamTests(SeamPairChecks, unittest.TestCase):
    PRESET, STEM, PAIR = "dock-seam", "dock-seam", PAIR
    OUTSIDE_LIGHTS = 5

    @classmethod
    def generated_sides(cls):
        return quietly(PAIR.generate, ["dock-seam-a", "dock-seam-b"],
                       GENERATOR.box_brush, GENERATOR.light_entity)

    def seam_light_count(self):
        return 1

    def test_the_blind_part_of_the_seam_sees_neither_mouth(self):
        for entities in self.maps:
            solids = [box for box, _ in entities[0][1] if overlap(box, PAIR.BLOCK)]
            movers = {keys["name"]: (keys, boxes[0][0])
                      for keys, boxes in of_class(entities, "kinematic_mover")}
            shut = [movers[name][1] for name in PAIR.DOOR_NAMES]
            self.assertEqual(shut, list(PAIR.DOORS))
            for name in PAIR.DOOR_NAMES:
                self.assertEqual(movers[name][0]["start_on_spawn"], "0")
            check_shut_doors_hide(self, solids, shut, samples(PAIR.CHAMBER, (7, 5, 3)))

    def test_the_doors_and_the_platform_are_the_same_in_both_maps(self):
        a, b = ([(keys, boxes) for keys, boxes in entities
                 if keys["classname"] == "kinematic_mover"] for entities in self.maps)
        self.assertEqual(a, b)
        self.assertEqual(len(a), 3)
        a, b = ([origin(keys) for keys, _ in of_class(entities, "kinematic_waypoint")]
                for entities in self.maps)
        self.assertEqual(a[:6], b, "the doors' ways, and the platform's place at the dock")
        self.assertEqual(len(a), 4 + len(PAIR.RIDE))

    def test_the_platform_starts_each_map_at_the_dock_and_waits(self):
        for entities in self.maps:
            (keys, boxes), = [(k, b) for k, b in of_class(entities, "kinematic_mover")
                              if k["name"] == PAIR.PLATFORM_NAME]
            self.assertEqual((keys["path"], keys["start_on_spawn"], keys["auto_close_ms"]),
                             ("dock_ride_dock", "0", "0"))
            low, high = boxes[0][0][:3], boxes[0][0][3:]
            chamber = PAIR.CHAMBER
            self.assertTrue(all(chamber[k] <= low[k] and high[k] <= chamber[k + 3]
                                for k in range(3)), "it stands clear of both doors")
            # Nobody slips down beside it.
            for k in (0, 1):
                self.assertLess((low[k] - chamber[k]) * M, 2 * 0.25)
            self.assertLess(high[2] * M, 0.5, "and one steps off it")

    def test_the_ride_meets_nothing_on_its_way(self):
        offsets = [offset for _, offset in PAIR.RIDE]
        # The west door stands open while the platform moves.
        solids = self.sides[0].boxes
        for a, b in zip(offsets, offsets[1:]):
            count = int(math.dist(a, b) // 8)
            for n in range(count + 1):
                move = [a[k] + (b[k] - a[k]) * n / count for k in range(3)]
                x0, y0, z0, x1, y1, z1 = PAIR.PLATFORM
                swept = (x0 + move[0], y0 + move[1], z0 + move[2],
                         x1 + move[0], y1 + move[1], z1 + move[2] + HEAD)
                self.assertFalse(any(overlap(swept, box) for box in solids), move)

    def test_the_ride_ends_level_beside_the_landing(self):
        (_, foot), (_, landing) = PAIR.RIDE[-2:]
        self.assertEqual(foot[2], landing[2], "it meets nobody from above")
        deck = PAIR.PLATFORM[5] + landing[2]
        self.assertLess((deck - PAIR.FOOT) * M, 0.5, "one steps up onto it")
        (_, boxes), = of_class(self.maps[0], "switch")
        console = boxes[0][0]
        slab = [PAIR.PLATFORM[k] + landing[k % 3] for k in range(6)]
        self.assertTrue(slab[0] < console[0] and console[3] < slab[3])
        self.assertLessEqual(console[1] - (slab[1] + slab[4]) / 2, PAIR.CONSOLE_REACH,
                             "in reach from the middle of the deck")

    def test_the_shaft_is_no_open_hall(self):
        # From the dock's door the landing is out of sight, and so is the way in.
        solids = self.sides[0].boxes
        dock = (PAIR.BLOCK[0] - 1, 0, 60)
        landing = (PAIR.RIDE[-1][1][0], 0, PAIR.FOOT + 60)
        self.assertTrue(blocked(dock, landing, solids))
        for name in ("shaft dock", "shaft turn", "shaft landing"):
            box = PAIR.A_SPACES[name]
            self.assertLess(min(box[3] - box[0], box[4] - box[1]) * M, 10, name)

    def test_a_player_who_starts_in_a_calls_the_platform_once(self):
        (keys, boxes), = of_class(self.maps[0], "trigger_volume")
        self.assertEqual((keys["activation"], keys["on_fire"], keys["fire_mode"]),
                         ("touch", "dock.call", "once"))
        (spawn, _), = of_class(self.maps[0], "player_spawn")
        self.assertTrue(contains(boxes[0][0], origin(spawn)))
        (console, _), = of_class(self.maps[0], "switch")
        self.assertEqual((console["on_fire"], console["fire_mode"]), ("dock.ride", "multiple"))

    def test_in_b_the_door_to_its_rooms_opens_from_either_side(self):
        (keys, boxes), = of_class(self.maps[1], "trigger_volume")
        self.assertEqual((keys["activation"], keys["target_tag"], keys["fire_mode"]),
                         ("touch", PAIR.DOOR_NAMES[1], "multiple"))
        box, door = boxes[0][0], PAIR.DOORS[1]
        self.assertTrue(box[0] < door[0] and box[3] > door[3])
        self.assertTrue(overlap(box, self.sides[1].spaces["hall"]))
        self.assertFalse(contains(box, (0, 0, 32)))

    def test_each_map_runs_the_script_with_its_own_reaction_for_an_arrival(self):
        for entities, script in zip(self.maps, ("dock-seam.ts", "dock-seam.luau")):
            path = entities[0][0]["data_script"]
            self.assertEqual(path, f"../scripts/{script}")
            text = (MAPS / path).resolve().read_text()
            named = {value for keys, _ in entities for key, value in keys.items()
                     if key in ("on_arrive", "on_fire", "close_event")}
            self.assertGreaterEqual(len(named), 2)
            for reaction in named:
                self.assertIn(f'defineReaction("{reaction}"', text)

    def test_each_map_starts_the_player_in_its_first_room(self):
        for entities, side in zip(self.maps, self.sides):
            (spawn, _), = of_class(entities, "player_spawn")
            self.assertTrue(contains(side.spaces["start"], origin(spawn)))

    def test_no_brush_overlaps_another(self):
        for side in self.sides:
            for i, a in enumerate(side.boxes):
                for b in side.boxes[i + 1:]:
                    self.assertFalse(overlap(a, b), f"{side.suffix}: {a} and {b}")


class CommandLineTests(CommandLineChecks, unittest.TestCase):
    def test_the_other_presets_knobs_are_refused(self):
        self.assertIn("--enemies", self.refusal(
            "--preset", "dock-seam", "-o", "@pair", "--enemies", "9"))
        self.assertIn("seam-pair", self.refusal(
            "--preset", "dock-seam", "-o", "@pair", "--hall-bays", "8", "8"))


if __name__ == "__main__":
    unittest.main()
