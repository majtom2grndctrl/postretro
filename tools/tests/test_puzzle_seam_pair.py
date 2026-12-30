"""Tests for the puzzle seam pair (`gen_stress_map.py --preset puzzle-seam`)."""

import math
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from seam_pair_checks import (GENERATOR, CommandLineChecks, SeamPairChecks,  # noqa: E402
                              blocked, contains, of_class, origin, overlap, quietly, samples)

PAIR = GENERATOR.puzzle_seam_pair
M = GENERATOR.stress_seam_pair.UNIT_M

# The dev mod's player, in metres: a walking jump's reach and rise, a hop over a
# vaulted edge, and a step.
WALK_JUMP, JUMP_RISE, VAULT, STEP = 7.0 * 0.675, 1.16, 1.6, 0.5
BODY = 0.4


def gap(a, b):
    """The flat distance between two ledges' nearest edges."""
    return min(math.hypot(max(p[0] - q[3], q[0] - p[3], 0), max(p[1] - q[4], q[1] - p[4], 0))
               for p in a for q in b)


class PuzzleSeamTests(SeamPairChecks, unittest.TestCase):
    PRESET, STEM, PAIR = "puzzle-seam", "puzzle-seam", PAIR
    OUTSIDE_LIGHTS = 6

    @classmethod
    def generated_sides(cls):
        return quietly(PAIR.generate, ["puzzle-seam-a", "puzzle-seam-b"],
                       GENERATOR.box_brush, GENERATOR.light_entity)

    def seam_light_count(self):
        return len(PAIR.SEAM_LIGHTS)

    def test_the_seam_covers_the_whole_hallway_and_nothing_else(self):
        fittings = set(PAIR.seam_fittings())
        for entities in self.maps:
            (_, seam), = of_class(entities, "level_seam")
            brushes = [box for box, _ in seam]
            solids = [box for box, _ in entities[0][1] if overlap(box, PAIR.BLOCK)]
            self.assertLess(fittings, set(solids))
            walls = [box for box in solids if box not in fittings]
            for box in walls:
                self.assertFalse(any(overlap(box, brush) for brush in brushes), box)

            def volume(box):
                return math.prod(box[k + 3] - box[k] for k in range(3))

            self.assertEqual(sum(map(volume, walls + brushes)), volume(PAIR.BLOCK))
            for box in fittings:       # the ledges and steps stand in the seam
                self.assertFalse(any(overlap(box, wall) for wall in walls), box)

    def test_the_blind_part_of_the_seam_sees_neither_mouth(self):
        solids = [box for box, _ in self.maps[0][0][1] if overlap(box, PAIR.BLOCK)]
        for mouth_box, nook in ((PAIR.MOUTH_WEST, PAIR.NOOK_WEST),
                                (PAIR.MOUTH_EAST, PAIR.NOOK_EAST)):
            x = mouth_box[0] if mouth_box[0] < 0 else mouth_box[3]
            mouth = samples((x - 1, mouth_box[1], 0, x + 1, mouth_box[4], mouth_box[5]),
                            (2, 5, 3), inset=1)
            step_in = ((nook[0] + nook[3]) / 2, (nook[1] + nook[4]) / 2, 40)
            self.assertFalse(all(blocked(step_in, p, solids) for p in mouth),
                             "the check can fail")
            for box in PAIR.BLIND:
                for eye in samples(box, (5, 7, 4)):
                    if any(contains(solid, eye) for solid in solids):
                        continue
                    for point in mouth:
                        self.assertTrue(blocked(eye, point, solids), f"{eye} sees {point}")

    def test_the_maps_may_change_from_the_first_jump_on(self):
        # The blind part begins in the air between the nook and the first ledge,
        # from either side.
        for nook, ledge, blind in ((PAIR.NOOK_WEST, PAIR.LEDGES[0], PAIR.BLIND[0]),
                                   (PAIR.NOOK_EAST, PAIR.LEDGES[-1], PAIR.BLIND[-1])):
            if nook is PAIR.NOOK_WEST:
                edge, start, landing = blind[4], nook[1], max(box[4] for box in ledge)
            else:
                edge, start, landing = -blind[1], -nook[4], -min(box[1] for box in ledge)
            self.assertTrue(landing < edge < start, (landing, edge, start))

    def test_every_jump_is_one_a_walking_player_makes(self):
        stands = [(PAIR.NOOK_WEST[:5] + (0,),), *PAIR.LEDGES, (PAIR.NOOK_EAST[:5] + (0,),)]
        for a, b in zip(stands, stands[1:]):
            reach = gap(a, b) * M
            self.assertGreater(reach, 2.0, "it takes a jump")
            self.assertLess(reach, WALK_JUMP - 2 * BODY / 2, (a, b))
            self.assertLessEqual(abs(b[0][5] - a[0][5]) * M, JUMP_RISE / 2)

    def test_nobody_climbs_out_of_the_pit_but_by_the_steps(self):
        steps = PAIR.step_solids()
        for ledge in PAIR.LEDGES:
            for box in ledge:
                self.assertGreater((box[5] - PAIR.PIT) * M, JUMP_RISE + VAULT)
                self.assertGreater((box[2] - PAIR.PIT) * M, 2.0 + BODY, "and one walks under it")
        self.assertGreater(-PAIR.PIT * M, JUMP_RISE + VAULT)
        # A step in the way through the fin is too low to reach the next ledge.
        walls = [box for box in self.sides[0].boxes if overlap(box, PAIR.BLOCK)]
        nearby = 0
        for step in steps:
            for ledge in PAIR.LEDGES[1:]:
                x, y, z = (step[3] - 1, (step[1] + step[4]) / 2, step[5] + 60)
                to = (ledge[0][0] + 1, max(ledge[0][1], min(y, ledge[0][4])), ledge[0][5] + 60)
                if gap((step,), ledge) * M > WALK_JUMP or blocked((x, y, z), to, walls):
                    continue
                nearby += 1
                self.assertGreater((ledge[0][5] - step[5]) * M, JUMP_RISE + VAULT, (step, ledge))
        self.assertGreater(nearby, 0, "the check can fail")

    def test_the_steps_lead_from_the_pit_to_the_first_ledge(self):
        steps = PAIR.step_solids()
        self.assertLess(PAIR.RISER * M, STEP)
        tops = [PAIR.PIT, *(box[5] for box in steps)]
        self.assertEqual({b - a for a, b in zip(tops, tops[1:])}, {PAIR.RISER})
        strip = PAIR.LEDGES[0][0]
        self.assertEqual((steps[-1][5], steps[-1][0], steps[-1][4]), (strip[5], strip[3], strip[4]))
        # Whoever falls anywhere in the pit walks to the steps' foot.
        grid = 16
        walls = [box for box in self.sides[0].boxes if overlap(box, PAIR.BLOCK)]

        def free(i, j):
            x, y = i * grid, j * grid
            body = (x - 8, y - 8, PAIR.PIT + 20, x + 8, y + 8, PAIR.PIT + 79)
            return not any(overlap(body, box) for box in walls)

        def floor(i, j):
            return any(box[0] <= i * grid <= box[3] and box[1] <= j * grid <= box[4]
                       for box in (PAIR.PIT_WEST, PAIR.GAP_WEST, PAIR.PIT_MIDDLE, PAIR.GAP_EAST,
                                   PAIR.PIT_EAST))

        places = {(i, j) for i in range(-27, 28) for j in range(-21, 22)
                  if floor(i, j) and free(i, j)}
        foot = ((PAIR.STEPS_X[0] + PAIR.STEPS_X[1]) // 2 // grid, (PAIR.STEPS_Y0 - 16) // grid)
        seen, stack = {foot}, [foot]
        self.assertIn(foot, places)
        while stack:
            i, j = stack.pop()
            for to in ((i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)):
                if to in places and to not in seen:
                    seen.add(to)
                    stack.append(to)
        self.assertEqual(places - seen, set())
        self.assertGreater(len(places), 300)

    def test_the_seam_is_open_and_nothing_in_it_moves(self):
        for entities in self.maps:
            classes = {keys["classname"] for keys, _ in entities}
            self.assertEqual(classes, {"worldspawn", "player_spawn", "level_seam", "light"})

    def test_the_speed_bump_stands_before_the_mouth_and_is_no_barrier(self):
        for side, style in zip(self.sides, PAIR.STYLES):
            for box in side.boxes[side.seam_brush_count:]:
                self.assertFalse(overlap(box, PAIR.BLOCK), box)
        wall = PAIR.HOP_WALL
        self.assertTrue(STEP < wall[5] * M < JUMP_RISE)
        self.assertEqual((wall[1], wall[4]), (PAIR.A_SPACES["bay"][1], PAIR.A_SPACES["bay"][4]))
        tops = sorted({box[5] for box in PAIR.bump_solids(PAIR.STYLES[1])})
        self.assertEqual(tops, list(range(PAIR.DECK_RISER, PAIR.DECK[5] + 1, PAIR.DECK_RISER)))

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
            "--preset", "puzzle-seam", "-o", "@pair", "--enemies", "9"))
        self.assertIn("seam-pair", self.refusal(
            "--preset", "puzzle-seam", "-o", "@pair", "--hall-bays", "8", "8"))


if __name__ == "__main__":
    unittest.main()
