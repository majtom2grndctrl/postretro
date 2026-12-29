"""Tests for the airlock seam pair (`gen_stress_map.py --preset airlock-seam`)."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from seam_pair_checks import (GENERATOR, CommandLineChecks, SeamPairChecks,  # noqa: E402
                              check_shut_doors_hide, contains, of_class, origin, overlap,
                              quietly, samples)

PAIR = GENERATOR.airlock_seam_pair


class AirlockSeamTests(SeamPairChecks, unittest.TestCase):
    PRESET, STEM, PAIR = "airlock-seam", "airlock-seam", PAIR
    OUTSIDE_LIGHTS = 3

    @classmethod
    def generated_sides(cls):
        return quietly(PAIR.generate, ["airlock-seam-a", "airlock-seam-b"],
                       GENERATOR.box_brush, GENERATOR.light_entity)

    def seam_light_count(self):
        return len(PAIR.LAMPS)

    def test_the_blind_part_of_the_seam_sees_neither_mouth(self):
        x0, y0, x1, y1, height = PAIR.CHAMBER
        for entities in self.maps:
            solids = [box for box, _ in entities[0][1] if overlap(box, PAIR.BLOCK)]
            movers = {keys["name"]: (keys, boxes[0][0])
                      for keys, boxes in of_class(entities, "kinematic_mover")}
            shut = [movers[name][1] for name in PAIR.DOOR_NAMES]
            self.assertEqual(shut, list(PAIR.DOORS))
            for name in PAIR.DOOR_NAMES:
                self.assertEqual(movers[name][0]["start_on_spawn"], "0")
            check_shut_doors_hide(self, solids, shut,
                                  samples((x0, y0, 0, x1, y1, height), (7, 5, 3)))

    def test_both_maps_name_one_landmark_at_one_place(self):
        places = []
        for entities in self.maps:
            (seam, _), = of_class(entities, "level_seam")
            (landmark, _), = of_class(entities, "teleport_destination")
            self.assertEqual(seam["landmark"], landmark["name"])
            self.assertEqual(seam["_tags"], "airlock")
            places.append((landmark["name"], landmark["origin"], landmark["angles"]))
        self.assertEqual(*places)

    def test_the_movers_and_lamps_are_the_same_in_both_maps(self):
        a, b = ([(keys, boxes) for keys, boxes in entities
                 if keys["classname"].startswith("kinematic")
                 or keys.get("_tags") == "airlock_lamp"]
                for entities in self.maps)
        self.assertEqual(a, b)
        self.assertEqual(len(a), 2 + 4 + 2)

    def test_only_the_door_to_a_maps_room_opens(self):
        for entities, side, name in zip(self.maps, self.sides, PAIR.DOOR_NAMES):
            (keys, boxes), = of_class(entities, "trigger_volume")
            self.assertEqual((keys["activation"], keys["target_tag"]), ("touch", name))
            box = boxes[0][0]
            door = PAIR.DOORS[PAIR.DOOR_NAMES.index(name)]
            self.assertTrue(box[0] < door[0] and box[3] > door[3])
            self.assertTrue(overlap(box, side.spaces["room"]))
            self.assertFalse(overlap(box, side.spaces["stub"]))
            self.assertFalse(contains(box, (0, 0, 32)), "the chamber's middle holds no door")

    def test_each_map_starts_the_player_in_its_room(self):
        for entities, side in zip(self.maps, self.sides):
            (spawn, _), = of_class(entities, "player_spawn")
            self.assertTrue(contains(side.spaces["room"], origin(spawn)))

    def test_no_brush_overlaps_another(self):
        for side in self.sides:
            for i, a in enumerate(side.boxes):
                for b in side.boxes[i + 1:]:
                    self.assertFalse(overlap(a, b), f"{side.suffix}: {a} and {b}")


class CommandLineTests(CommandLineChecks, unittest.TestCase):
    def test_the_other_presets_knobs_are_refused(self):
        self.assertIn("--enemies", self.refusal(
            "--preset", "airlock-seam", "-o", "@pair", "--enemies", "9"))
        self.assertIn("seam-pair", self.refusal(
            "--preset", "airlock-seam", "-o", "@pair", "--hall-bays", "8", "8"))


if __name__ == "__main__":
    unittest.main()
