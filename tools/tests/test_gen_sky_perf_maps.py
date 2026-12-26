"""Tests for gen_sky_perf_maps.py: the committed files, and the view they promise.

Run with `python3 -m unittest discover -s tools/tests -p test_gen_sky_perf_maps.py`.
"""

import importlib.util
import json
import math
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
SPEC = importlib.util.spec_from_file_location("gen_sky_perf_maps", ROOT / "tools/gen_sky_perf_maps.py")
GENERATOR = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(GENERATOR)


class SkyPerfMaps(unittest.TestCase):
    def test_committed_files_equal_a_fresh_run(self):
        for name, data in GENERATOR.outputs().items():
            self.assertEqual((ROOT / "content/dev" / name).read_bytes(), data, name)

    def test_maps_differ_only_in_the_measured_face(self):
        def lines(name):
            return GENERATOR.outputs()[f"maps/{name}.map"].decode().splitlines()

        pairs = zip(lines(GENERATOR.SKY_MAP), lines(GENERATOR.BRICK_MAP), strict=True)
        changed = [(a, b) for a, b in pairs if a != b and not a.startswith("//")]
        self.assertEqual(len(changed), 1)
        self.assertEqual(changed[0][0].replace(GENERATOR.SKY, GENERATOR.BRICK), changed[0][1])

    def test_water_scene_looks_level_from_the_shore_to_the_foot_of_the_sky(self):
        scene = json.loads(GENERATOR.scene_text(GENERATOR.WATER_MAP, GENERATOR.WATER_EYE, 0.0))
        _, x1, y0, y1, z0, z1 = GENERATOR.WATER_ROOM
        x, y, z = GENERATOR.WATER_EYE
        half = math.tan(math.radians(scene["camera"]["fov_deg"]) / 2)
        self.assertTrue(x < GENERATOR.SHORE < x1 and z0 < 0 < z)
        self.assertTrue(y0 < y - half * (x1 - x) and y + half * (x1 - x) < y1)
        # The mirrored wall reaches past the frame's bottom edge.
        self.assertGreater((z + z1) / (x1 - x), half * 9 / 16)

    def test_measured_wall_fills_the_frame(self):
        scene = json.loads(GENERATOR.scene_text(GENERATOR.SKY_MAP))
        width, height = scene["resolution"]
        half = math.tan(math.radians(scene["camera"]["fov_deg"]) / 2)
        pitch = math.radians(scene["camera"]["pitch_deg"])
        x, y, z = GENERATOR.EYE
        _, x1, y0, y1, z0, z1 = GENERATOR.ROOM
        for side in (-half, half):
            for up in (-half * height / width, half * height / width):
                forward = math.cos(pitch) - up * math.sin(pitch)
                reach = (x1 - x) / forward
                self.assertGreater(forward, 0)
                self.assertTrue(y0 < y + side * reach < y1)
                self.assertTrue(z0 < z + (math.sin(pitch) + up * math.cos(pitch)) * reach < z1)


if __name__ == "__main__":
    unittest.main()
