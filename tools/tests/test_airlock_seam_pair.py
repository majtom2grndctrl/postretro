"""Tests for the airlock seam pair (`gen_stress_map.py --preset airlock-seam`)."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from seam_pair_checks import (GENERATOR, MAPS, CommandLineChecks, SeamPairChecks,  # noqa: E402
                              blocked, check_shut_doors_hide, contains, of_class, origin,
                              overlap, quietly, samples)

PAIR = GENERATOR.airlock_seam_pair
UNIT_M = GENERATOR.stress_seam_pair.UNIT_M


class AirlockSeamTests(SeamPairChecks, unittest.TestCase):
    PRESET, STEM, PAIR = "airlock-seam", "airlock-seam", PAIR
    OUTSIDE_LIGHTS = 3

    @classmethod
    def generated_sides(cls):
        return quietly(PAIR.generate, ["airlock-seam-a", "airlock-seam-b"],
                       GENERATOR.box_brush, GENERATOR.light_entity, GENERATOR.enemy_entity)

    def seam_light_count(self):
        return len(PAIR.LAMPS)

    def test_the_blind_part_of_the_seam_sees_neither_mouth(self):
        for entities in self.maps:
            solids = [box for box, _ in entities[0][1] if overlap(box, PAIR.BLOCK)]
            movers = {keys["name"]: (keys, boxes[0][0])
                      for keys, boxes in of_class(entities, "kinematic_mover")}
            shut = [movers[name][1] for name in PAIR.DOOR_NAMES]
            self.assertEqual(shut, list(PAIR.DOORS))
            for name in PAIR.DOOR_NAMES:
                self.assertEqual(movers[name][0]["start_on_spawn"], "0")
            check_shut_doors_hide(self, solids, shut,
                                  samples(PAIR.CHAMBER, (7, 5, 3)))

    def test_both_maps_name_one_landmark_at_one_place(self):
        places = []
        for entities in self.maps:
            (seam, _), = of_class(entities, "level_seam")
            (landmark, _), = of_class(entities, "teleport_destination")
            self.assertEqual(seam["landmark"], landmark["name"])
            self.assertEqual(seam["_tags"], "airlock")
            places.append((landmark["name"], landmark["origin"], landmark["angles"]))
        self.assertEqual(*places)

    def test_the_seams_movers_and_lamps_are_the_same_in_both_maps(self):
        a, b = ([(keys, boxes) for keys, boxes in entities
                 if (keys["classname"].startswith("kinematic")
                     and not keys["name"].startswith(PAIR.COVER_NAME))
                 or keys.get("_tags") == "airlock_lamp"]
                for entities in self.maps)
        self.assertEqual(a, b)
        self.assertEqual(len(a), 2 + 4 + 2)

    def test_only_the_door_to_a_maps_rooms_opens(self):
        for entities, side, name in zip(self.maps, self.sides, PAIR.DOOR_NAMES):
            (keys, boxes), = of_class(entities, "trigger_volume")
            self.assertEqual((keys["activation"], keys["target_tag"]), ("touch", name))
            box = boxes[0][0]
            door = PAIR.DOORS[PAIR.DOOR_NAMES.index(name)]
            inside = box[3] > door[3] if door[0] < 0 else box[0] < door[0]
            self.assertTrue(inside, "from inside the airlock its door always opens")
            # In A a button opens it from the room.
            self.assertEqual(overlap(box, side.spaces["room"]), side.suffix == "b")
            self.assertFalse(overlap(box, side.spaces["stub"]))
            self.assertFalse(contains(box, (0, 0, 32)), "the chamber's middle holds no door")

    def test_the_cover_keeps_a_body_off_the_button_and_clears_it_when_open(self):
        (keys, boxes), = of_class(self.maps[0], "switch")
        button, reach = boxes[0][0], int(keys["use_reach"])
        self.assertEqual((keys["target_tag"], keys["command"], keys["fire_mode"]),
                         (PAIR.DOOR_NAMES[0], "start", "multiple"))
        movers = {keys["name"]: (keys, boxes[0][0])
                  for keys, boxes in of_class(self.maps[0], "kinematic_mover")}
        cover_keys, cover = movers[PAIR.COVER_NAME]
        self.assertEqual((cover_keys["start_on_spawn"], cover_keys["auto_close_ms"]), ("0", "0"))
        # The reach ends at the plate's back, so a body before its face is out of it.
        self.assertEqual(button[0] - reach, cover[3])
        self.assertGreaterEqual(cover[3] - cover[0], 8)
        solids = self.sides[0].boxes
        ways_in = samples((cover[0] - 200, cover[1] - 60, 0, cover[0] - 1, cover[4] + 60, 90),
                          (4, 6, 4), inset=0)
        target = (button[0] - 1, (button[1] + button[4]) / 2, (button[2] + button[5]) / 2)
        self.assertTrue(all(blocked(eye, target, solids + [cover]) for eye in ways_in))
        self.assertFalse(all(blocked(eye, target, solids) for eye in ways_in))
        high = {keys["name"]: origin(keys)
                for keys, _ in of_class(self.maps[0], "kinematic_waypoint")}
        rise = high[f"{PAIR.COVER_NAME}_high"][2] - high[f"{PAIR.COVER_NAME}_low"][2]
        self.assertGreaterEqual(cover[2] + rise, PAIR.BOOTH_OPEN[5], "up, it clears the booth")

    def test_the_guards_stand_in_the_fight_and_never_in_the_seam(self):
        guards = of_class(self.maps[0], "reference_enemy")
        self.assertEqual(len(guards), len(PAIR.GUARDS))
        clear = 1.0 / UNIT_M
        for keys, _ in guards:
            self.assertEqual(keys["_tags"].split(), ["enemy", PAIR.GUARD_TAG])
            x, y, z = origin(keys)
            self.assertTrue(contains(PAIR.FIGHT, (x, y, z)))
            body = (x - clear, y - clear, 0, x + clear, y + clear, 80)
            solids = self.sides[0].boxes
            self.assertFalse(any(overlap(body, box) for box in solids if box[5] > 0), keys)
        (stop, boxes), = of_class(self.maps[0], "blocking_volume")
        self.assertEqual(stop["blocks"], "npcs")
        door = PAIR.DOORS[0]
        self.assertEqual((boxes[0][0][3], *boxes[0][0][1:3], *boxes[0][0][4:]),
                         (door[0], *door[1:3], *door[4:]), "it fills the doorway's mouth")
        self.assertEqual(of_class(self.maps[1], "reference_enemy"), [])

    def test_the_next_map_loads_from_the_way_in_to_the_fight(self):
        (keys, boxes), = of_class(self.maps[0], "level_seam_prefetch")
        self.assertEqual(keys["seam"], PAIR.SEAM_NAME)
        self.assertEqual([box for box, _ in boxes], [PAIR.FIGHT_WAY_IN, PAIR.FIGHT])
        self.assertFalse(contains(PAIR.FIGHT, origin(of_class(self.maps[0], "player_spawn")[0][0])))

    def test_each_map_runs_the_script_with_its_own_reaction_for_an_arrival(self):
        for entities, script in zip(self.maps, ("airlock-seam.ts", "airlock-seam.luau")):
            path = entities[0][0]["data_script"]
            text = (MAPS / path).resolve().read_text()
            self.assertEqual(path, f"../scripts/{script}")
            (seam, _), = of_class(entities, "level_seam")
            self.assertIn(f'defineReaction("{seam["on_arrive"]}"', text)

    def test_the_screen_hides_the_airlock_from_the_way_in(self):
        way_in, door = PAIR.FIGHT_WAY_IN, PAIR.DOORS[0]
        eyes = samples((way_in[0], way_in[1], 30, way_in[3], way_in[4], 80), (3, 5, 2))
        for eye in eyes:
            self.assertTrue(blocked(eye, (door[0] - 1, 0, 64), self.sides[0].boxes), eye)

    def test_each_map_starts_the_player_in_its_first_room(self):
        for entities, side in zip(self.maps, self.sides):
            (spawn, _), = of_class(entities, "player_spawn")
            first = "start" if "start" in side.spaces else "room"
            self.assertTrue(contains(side.spaces[first], origin(spawn)))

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
