"""Tests for gen_dev_particle_sprites.py: the committed art, and a fresh run of it.

Run with `python3 -m unittest discover -s tools/tests -p test_gen_dev_particle_sprites.py`.
"""

import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
COMMITTED = ROOT / "content/dev/textures"
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools/tests"))

import gen_dev_particle_sprites  # noqa: E402
from test_gen_impact_sprites import texels  # noqa: E402

# Each collection's edge in texels and its frame count.
SHAPES = {
    "fire_puff": (32, 6),
    "soot_puff": (32, 4),
    "glow_puff": (32, 1),
    "spark": (4, 1),
    "molten_drop": (8, 4),
    "bolt_scrap": (8, 4),
}
HARD_EDGED = {"fire_puff", "soot_puff", "spark", "molten_drop", "bolt_scrap"}


class DevParticleSpriteTests(unittest.TestCase):
    def test_a_fresh_run_writes_the_committed_art(self):
        with tempfile.TemporaryDirectory() as folder:
            gen_dev_particle_sprites.write_collections(Path(folder))
            fresh = {p.relative_to(folder): texels(p) for p in Path(folder).rglob("*.png")}
        committed = {
            p.relative_to(COMMITTED): texels(p)
            for name in SHAPES
            for p in (COMMITTED / name).glob("*.png")
        }
        self.assertEqual(fresh, committed)

    def test_each_collection_has_its_frames_and_hard_edges_where_it_covers(self):
        self.assertEqual(gen_dev_particle_sprites.collections().keys(), SHAPES.keys())
        for name, (edge, count) in SHAPES.items():
            frames = sorted((COMMITTED / name).glob(f"{name}_[0-9][0-9].png"))
            self.assertEqual(len(frames), count, name)
            for frame in frames:
                rows = texels(frame)
                self.assertEqual((len(rows), len(rows[0])), (edge, edge), frame.name)
                flat = [texel for row in rows for texel in row]
                self.assertTrue(any(a for *_, a in flat), frame.name)
                if name in HARD_EDGED:
                    self.assertTrue(all(a in (0, 255) for *_, a in flat), frame.name)
                if name != "fire_puff":
                    self.assertTrue(all(r == g == b for r, g, b, _ in flat), frame.name)

    def test_the_fire_cools_and_every_scrap_has_its_normal_map(self):
        def hottest(frame):
            rows = texels(COMMITTED / f"fire_puff/fire_puff_{frame:02}.png")
            return max(r + g + b for row in rows for r, g, b, a in row if a)

        self.assertGreater(hottest(0), hottest(5))
        for index in range(SHAPES["bolt_scrap"][1]):
            normal = texels(COMMITTED / f"bolt_scrap/bolt_scrap_{index:02}_normal.png")
            self.assertTrue(all(b >= 128 for row in normal for _, _, b, _ in row))


if __name__ == "__main__":
    unittest.main()
