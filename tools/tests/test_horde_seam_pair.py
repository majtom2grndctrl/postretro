"""Tests for the horde seam pair (`gen_stress_map.py --preset horde-seam`)."""

import math
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from seam_pair_checks import (GENERATOR, CommandLineChecks, SeamPairChecks,  # noqa: E402
                              blocked, contains, distance, of_class, origin, overlap, quietly)

PAIR = GENERATOR.horde_seam_pair
STRESS_PAIR = GENERATOR.stress_seam_pair
M = PAIR.UNIT_M
STYLE_B = PAIR.STYLES[1]


def npcs(entities):
    return [keys for keys, _ in of_class(entities, "reference_enemy")]


class HordeSeamTests(SeamPairChecks, unittest.TestCase):
    PRESET, STEM, PAIR = "horde-seam", "horde-seam", PAIR
    BLIND = PAIR.BLIND

    @classmethod
    def generated_sides(cls):
        return quietly(PAIR.generate, ["horde-seam-a", "horde-seam-b"], GENERATOR.box_brush,
                       GENERATOR.light_entity, GENERATOR.enemy_entity)

    def seam_light_count(self):
        return len(PAIR.HALLWAY_LIGHTS) + len(PAIR.HALLWAY_ANIMATED)

    def test_the_seam_is_open(self):
        for entities in self.maps:
            classes = {keys["classname"] for keys, _ in entities}
            self.assertLessEqual(classes, {"worldspawn", "player_spawn", "level_seam", "light",
                                           "reference_enemy", "kinematic_mover",
                                           "kinematic_waypoint"})
            for _, boxes in of_class(entities, "kinematic_mover"):
                for box, _ in boxes:
                    self.assertFalse(overlap(box, PAIR.BLOCK), box)

    def test_the_seam_holds_two_lights_that_change_in_play(self):
        for entities in self.maps:
            changing = [keys for keys, _ in of_class(entities, "light")
                        if keys["style"] != "0" or "brightness_curve" in keys]
            self.assertEqual(len(changing), 2)
            (_, seam), = of_class(entities, "level_seam")
            for keys in changing:
                self.assertEqual(keys["_bake_only"], "0")
                self.assertTrue(any(contains(box, origin(keys)) for box, _ in seam))

    def test_the_lift_moves_in_clear_air_by_the_near_mouth(self):
        for side, style in zip(self.sides, PAIR.STYLES):
            x0, y0, z0, x1, y1, z1 = PAIR.LIFT
            swept = STRESS_PAIR.turned_box((x0, y0, z0, x1, y1, z1 + PAIR.LIFT_TRAVEL),
                                           style.turned)
            for box in side.boxes:
                self.assertFalse(overlap(swept, box), f"{side.suffix}: {box}")
        # From just inside the near mouth, facing out.
        eye = (-384, 320, 63)
        lift = tuple((PAIR.LIFT[k] + PAIR.LIFT[k + 3]) / 2 for k in range(3))
        aim = (lift[0], lift[1], lift[2] + PAIR.LIFT_TRAVEL / 2)
        for side, style in zip(self.sides, PAIR.STYLES):
            turn = STRESS_PAIR.turned_point
            self.assertFalse(blocked(turn(eye, style.turned), turn(aim, style.turned),
                                     side.boxes), side.suffix)

    def test_the_lift_stands_under_a_light_the_compiler_picks_to_cast_shadows(self):
        for entities, side, style in zip(self.maps, self.sides, PAIR.STYLES):
            turn = STRESS_PAIR.turned_point
            light = turn(PAIR.LIFT_LIGHT, style.turned)
            (keys,) = [k for k, _ in of_class(entities, "light") if origin(k) == light]
            # What entity-shadow selection asks of a static light.
            self.assertEqual((keys["_bake_only"], keys["_shadow_type"], keys["style"]),
                             ("0", "static_light_map", "0"))
            self.assertNotIn("brightness_curve", keys)
            self.assertGreaterEqual(int(keys["_falloff_range"]) * M, 4.0)
            brightest = max(int(k["light"]) for k, _ in of_class(entities, "light")
                            if k["_bake_only"] == "0")
            self.assertGreaterEqual(int(keys["light"]), brightest / 2)
            (_, boxes), = of_class(entities, "kinematic_mover")
            self.assertLess(distance(light, boxes[0][0]), PAIR.LIFT_LIGHT_FALLOFF)
            self.assertFalse(blocked(light, turn((-624, 400, 80), style.turned), side.boxes))
        reached = [keys for keys in npcs(self.maps[1])
                   if distance(origin(keys), (*STRESS_PAIR.turned_point(
                       PAIR.LIFT_LIGHT, True), *STRESS_PAIR.turned_point(
                       PAIR.LIFT_LIGHT, True))) < PAIR.LIFT_LIGHT_FALLOFF]
        self.assertGreater(len(reached), 0)

    def test_b_places_at_least_256_npcs_and_a_none(self):
        a, b = map(npcs, self.maps)
        self.assertEqual(len(a), 0)
        self.assertGreaterEqual(len(b), 256)
        self.assertEqual(len({keys["origin"] for keys in b}), len(b))
        for keys in b:
            self.assertEqual(keys["_tags"], "enemy")

    def test_no_npc_stands_in_the_seam_or_patrols_into_it(self):
        for entities in self.maps:
            (_, seam), = of_class(entities, "level_seam")
            for keys in npcs(entities):
                gap = min(distance(origin(keys), box) for box, _ in seam) * M
                self.assertGreater(gap, PAIR.PATROL_M, keys["origin"])

    def test_every_npc_stands_on_open_floor(self):
        clear = 1.0 / M        # past the capsule and the navmesh's own margin
        for entities in self.maps:
            solids = [box for box, _ in entities[0][1]]
            for keys in npcs(entities):
                x, y, z = origin(keys)
                floor = z - PAIR.NPC_Z
                body = (x - clear, y - clear, floor, x + clear, y + clear, floor + 1.9 / M)
                self.assertFalse(any(overlap(body, box) for box in solids), keys["origin"])
                self.assertTrue(any(box[5] == floor and box[0] <= x <= box[3]
                                    and box[1] <= y <= box[4] for box in solids), keys["origin"])

    def test_the_horde_spreads_from_beside_the_seam_to_far_away(self):
        walks = PAIR.npc_walks_m(STYLE_B)
        self.assertEqual(len(walks), len(npcs(self.maps[1])))
        near = [walk for walk in walks if walk < 27]
        self.assertTrue(4 <= len(near) <= 12, len(near))
        reach = STRESS_PAIR.PREFETCH_M
        self.assertGreater(sum(walk > reach for walk in walks), 0.8 * len(walks))
        self.assertGreater(max(walks), 4 * reach)
        places = {room for room, _ in PAIR.horde_places(STYLE_B)}
        self.assertGreaterEqual(len(places), 12)
        ways = PAIR.walk_to_rooms_m(STYLE_B)
        self.assertEqual(ways, sorted(ways))

    def test_the_rooms_join_in_the_order_of_the_walk(self):
        for style in PAIR.STYLES:
            boxes = PAIR.rooms(style.grid)
            doors = PAIR.room_doors(boxes)
            self.assertEqual(len(doors), len(boxes))
            for door, a, b in zip(doors, [PAIR.APPROACH, *boxes], boxes):
                for box in (a, b):     # a face shared over the door's whole width
                    x = door[0] == box[3] or door[3] == box[0]
                    y = door[1] == box[4] or door[4] == box[1]
                    self.assertNotEqual(x, y, (door, box))
                    k = 1 if x else 0
                    self.assertTrue(box[k] <= door[k] and door[k + 3] <= box[k + 3], (door, box))

    def test_the_speed_bump_blocks_the_straight_run_and_stands_before_the_seam(self):
        eye = 40
        door, mouth = PAIR.APPROACH_DOOR, PAIR.HALLWAY[0]
        for side, style in zip(self.sides, PAIR.STYLES):
            ends = [STRESS_PAIR.turned_point(p, style.turned) for p in (
                (door[3], (door[1] + door[4]) / 2, eye),
                (mouth[0], (mouth[1] + mouth[3]) / 2, eye))]
            self.assertTrue(blocked(*ends, side.boxes), side.suffix)
            for box in side.boxes[side.seam_brush_count:]:
                self.assertFalse(overlap(box, PAIR.BLOCK), box)
        depth = (PAIR.BLOCK[0] - PAIR.APPROACH[0]) * M
        self.assertLess(depth, STRESS_PAIR.PREFETCH_M)

    def test_the_deck_steps_are_ones_a_body_and_the_navmesh_can_take(self):
        self.assertLess(PAIR.RISER * M, 0.5)
        self.assertGreater(PAIR.TREAD * M, float(PAIR.NAV_CELL_SIZE))
        steps = sorted((box for box in PAIR.deck_solids() if box[0] >= PAIR.DECK[3]),
                       key=lambda box: box[5])
        tops = [0, *(box[5] for box in steps), PAIR.DECK[5]]
        self.assertEqual({b - a for a, b in zip(tops, tops[1:])}, {PAIR.RISER})
        self.assertLess(steps[0][3], PAIR.BLOCK[0])

    def test_a_starts_the_player_outside_the_prefetch_reach(self):
        # The approach's walls stop short of its roof, so the compiler's
        # distance runs straight over them, as this one does.
        x, y, _ = self.sides[0].spawn
        last_door = PAIR.room_doors(PAIR.rooms(PAIR.STYLES[0].grid))[-1]
        walk = (PAIR.walk_to_rooms_m(PAIR.STYLES[0])[-1]
                + math.dist((x, y), PAIR.middle(last_door)) * M)
        self.assertGreater(walk, 1.3 * STRESS_PAIR.PREFETCH_M)

    def test_no_brush_overlaps_another(self):
        for side in self.sides:
            for i, a in enumerate(side.boxes):
                for b in side.boxes[i + 1:]:
                    self.assertFalse(overlap(a, b), f"{side.suffix}: {a} and {b}")


class CommandLineTests(CommandLineChecks, unittest.TestCase):
    def test_an_output_that_cannot_name_two_maps_is_refused(self):
        self.assertIn("a stem", self.refusal("--preset", "horde-seam", "-o", "@pair.map"))
        self.assertIn("no folder", self.refusal("--preset", "horde-seam", "-o", "@none/pair"))

    def test_the_other_presets_knobs_are_refused(self):
        self.assertIn("--enemies",
                      self.refusal("--preset", "horde-seam", "-o", "@pair", "--enemies", "9"))
        self.assertIn("--preset seam-pair", self.refusal(
            "--preset", "horde-seam", "-o", "@pair", "--hall-bays", "8", "8"))


if __name__ == "__main__":
    unittest.main()
