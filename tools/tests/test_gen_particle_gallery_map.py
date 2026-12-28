"""Tests for gen_particle_gallery_map.py: the committed map and its signs.

Run with `python3 -m unittest discover -s tools/tests -p test_gen_particle_gallery_map.py`.
"""

import re
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DEV = ROOT / "content/dev"
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools/tests"))

import gen_particle_gallery_map as gallery  # noqa: E402
import particle_gallery_quay as quay  # noqa: E402
import particle_gallery_signs as signs  # noqa: E402
from test_gen_impact_sprites import texels  # noqa: E402
from test_gen_see_through_maps import (  # noqa: E402
    PLAYER_BOX,
    Level,
    around,
    origin,
    seals,
    walkable,
)

EFFECTS = (DEV / "scripts/particle-gallery-effects.ts").read_text(encoding="utf-8")
SCRIPT = (DEV / "scripts/particle-gallery.ts").read_text(encoding="utf-8")


class ParticleGalleryTests(unittest.TestCase):
    def setUp(self):
        self.level = Level("particle-gallery")

    def test_a_fresh_run_writes_the_committed_map_and_signs(self):
        for name, data in gallery.outputs().items():
            committed = DEV / name
            if committed.suffix == ".png":
                rows = texels(committed)
                self.assertEqual(signs.png_bytes(rows), signs.png_bytes(fresh_rows(name)), name)
            else:
                self.assertEqual(committed.read_bytes(), data, name)

    def test_opaque_brushes_seal_it_and_none_overlap(self):
        (spawn,) = self.level.of("player_spawn")
        self.assertTrue(seals(self.level.opaque, origin(spawn)))
        for index, brush in enumerate(self.level.world):
            for other in self.level.world[index + 1 :]:
                self.assertFalse(brush.meets(other.bounds), (brush.bounds, other.bounds))

    def test_the_player_walks_to_every_station(self):
        (spawn,) = self.level.of("player_spawn")
        at = origin(spawn)
        room = around(at, PLAYER_BOX)
        self.assertFalse(any(brush.meets(room) for brush in self.level.world))
        solids = self.level.world + self.level.brushes_of("switch")
        reached = walkable(solids, (at[0], at[1], 0))
        for bay in range(len(gallery.STATIONS)):
            before_it = (bay * gallery.PITCH + 192, 224, 0)
            self.assertIn(before_it, reached, gallery.STATIONS[bay][0])
        # By steps alone, so out of the canal as well as in.
        self.assertIn((192, -112, quay.BED), reached)

    def test_every_sign_reads_unmirrored_and_whole(self):
        size = {name: size for name, (size, _) in gallery.sign_textures().items()}
        hung = set()
        for brush in self.level.world + self.level.brushes_of("switch"):
            for side, texture in enumerate(brush.textures):
                if texture not in size:
                    continue
                # The south side, whose texels run east and down from the origin.
                self.assertEqual((side, brush.scales[side]), (2, 1), texture)
                (x0, x1), _, (z0, z1) = brush.spans()
                self.assertEqual((x1 - x0, z1 - z0), size[texture], texture)
                self.assertEqual((x0 % (x1 - x0), z0 % (z1 - z0)), (0, 0), texture)
                hung.add(texture)
        self.assertEqual(hung, size.keys())

    def test_no_baked_lamp_reaches_another_bays_particles(self):
        """A particle takes a lamp's direction through walls, so reach is what
        keeps the light at each station its own."""
        court = gallery.COURT_WEST
        for lamp in self.level.of("light"):
            at, reach = origin(lamp), int(lamp["_falloff_range"])
            for emitter in self.level.of("billboard_emitter"):
                spot = origin(emitter)
                if spot[0] < court and spot[0] // gallery.PITCH != at[0] // gallery.PITCH:
                    apart = sum((a - b) ** 2 for a, b in zip(at, spot)) ** 0.5
                    self.assertGreaterEqual(apart, reach, (at, spot))

    def test_its_effects_and_reactions_exist_and_every_effect_is_shown(self):
        shown = {emitter["particles"] for emitter in self.level.of("billboard_emitter")}
        self.assertEqual(shown, set(re.findall(r'defineParticles\("(\w+)"', EFFECTS)))
        fired = {switch["on_fire"] for switch in self.level.of("switch")}
        self.assertEqual(fired, set(re.findall(r'defineReaction\("([\w.]+)"', SCRIPT)))


def fresh_rows(name):
    texture = name.removeprefix("textures/").removesuffix(".png")
    if texture == signs.DIRT:
        return signs.dirt()
    drawn = gallery.sign_textures()
    glow = texture not in drawn
    size, lines = drawn[texture.removesuffix("_e") if glow else texture]
    return signs.sign(size, lines)[glow]


if __name__ == "__main__":
    unittest.main()