"""Tests for tools/gen_model_material_maps.py: relief follows drawn linework whole."""
import sys
import unittest
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import gen_model_material_maps as maps  # noqa: E402


def sheet(value: int, size: int = 32) -> np.ndarray:
    rgba = np.full((size, size, 4), 255, dtype=np.uint8)
    rgba[..., :3] = value
    return rgba


def ring(rgba: np.ndarray, value: int, radius: float = 6.0) -> np.ndarray:
    size = rgba.shape[0]
    yy, xx = np.mgrid[:size, :size]
    distance = np.hypot(yy - size / 2 + 0.5, xx - size / 2 + 0.5)
    on_ring = np.abs(distance - radius) < 0.5
    rgba[on_ring, :3] = value
    return on_ring


def tilted(rgba: np.ndarray) -> np.ndarray:
    normals = maps.panel_normal(rgba, maps.classify(rgba))
    return np.degrees(np.arccos(np.clip(normals[..., 2], -1.0, 1.0))) > 0.5


class DrawnLineRelief(unittest.TestCase):
    def test_a_faint_ring_takes_relief_all_the_way_round(self):
        # Regression: a ring whose contrast sat at the hard-seam step took a
        # groove on the few texels above it and none on the rest, which drew
        # stray highlight texels in place of a ring.
        rgba = sheet(235)
        on_ring = ring(rgba, 195)
        self.assertLess((235 - 195) / 255.0, maps.SEAM_STEP)
        relief = tilted(rgba)
        beside = np.zeros_like(on_ring)
        for dy, dx in ((0, 1), (0, -1), (1, 0), (-1, 0)):
            beside |= np.roll(on_ring, (dy, dx), axis=(0, 1))
        beside &= ~on_ring
        self.assertGreater(int(beside.sum()), 40)
        self.assertTrue(relief[beside].all(), "every texel beside the ring tilts")

    def test_grain_and_gradients_take_no_relief(self):
        rng = np.random.default_rng(7)
        rgba = sheet(200)
        rgba[..., :3] = (200 + rng.integers(-8, 9, size=(32, 32, 1))).astype(np.uint8)
        self.assertFalse(tilted(rgba).any(), "grain below the line step is flat")
        ramp = sheet(0)
        ramp[..., :3] = np.linspace(60, 240, 32).astype(np.uint8)[None, :, None]
        self.assertFalse(tilted(ramp).any(), "a painted gradient is flat")

    def test_a_short_fragment_is_grain(self):
        rgba = sheet(235)
        rgba[16, 15:17, :3] = 195
        self.assertLess(2, maps.LINE_MIN_TEXELS)
        self.assertFalse(tilted(rgba).any())

    def test_a_line_on_the_border_has_no_wrapped_neighbour(self):
        # Neighbours are found by rolling the image, which wraps. A border
        # row or column has one neighbour across it, so it is never a line.
        mapped = np.ones((32, 32), dtype=bool)
        for edge in (0, -1):
            for border in (np.s_[4:28, edge], np.s_[edge, 4:28]):
                rgb = np.full((32, 32, 3), 235 / 255.0, dtype=np.float32)
                rgb[border] = 195 / 255.0
                self.assertFalse(maps.line_texels(rgb, mapped).any(), str(border))


class SeamDistance(unittest.TestCase):
    def test_relaxation_matches_the_converged_chamfer_within_the_groove(self):
        # distance_to_seam stops after a fixed number of rounds. Inside the
        # groove's half width it must equal the chamfer run to convergence.
        half = maps.GROOVE_WIDTH / 2.0
        for seed in range(8):
            rng = np.random.default_rng(seed)
            step_x = rng.random((16, 15)) < 0.2
            step_y = rng.random((15, 16)) < 0.2
            fast = maps.distance_to_seam(step_x, step_y, (16, 16))
            exact = converged_chamfer(step_x, step_y, (16, 16))
            np.testing.assert_array_equal(np.minimum(fast, half), np.minimum(exact, half))


def converged_chamfer(step_x: np.ndarray, step_y: np.ndarray, shape) -> np.ndarray:
    """Reference: the same seeds and weights as distance_to_seam, relaxed
    until nothing changes."""
    ss = maps.SS
    th, tw = shape
    seam = np.zeros((th * ss, tw * ss), dtype=bool)
    for y, x in zip(*np.nonzero(step_x)):
        seam[y * ss:(y + 1) * ss, x * ss + ss - 1:x * ss + ss + 1] = True
    for y, x in zip(*np.nonzero(step_y)):
        seam[y * ss + ss - 1:y * ss + ss + 1, x * ss:(x + 1) * ss] = True
    dist = np.where(seam, np.float32(0.5), np.float32(1e6))
    while True:
        padded = np.pad(dist, 1, constant_values=1e6)
        orth = np.minimum.reduce([
            padded[:-2, 1:-1], padded[2:, 1:-1], padded[1:-1, :-2], padded[1:-1, 2:],
        ]) + np.float32(1.0)
        diag = np.minimum.reduce([
            padded[:-2, :-2], padded[:-2, 2:], padded[2:, :-2], padded[2:, 2:],
        ]) + np.float32(1.4142)
        relaxed = np.minimum.reduce([dist, orth, diag])
        if np.array_equal(relaxed, dist):
            return dist / ss
        dist = relaxed


class Glow(unittest.TestCase):
    def test_a_large_bright_region_is_paint_not_light(self):
        rgba = sheet(20, 64)
        rgba[4:40, 4:40, :3] = (0, 230, 40)      # a painted panel
        rgba[50:53, 50:53, :3] = (0, 230, 40)    # an indicator light
        cls = maps.classify(rgba)
        glow = maps.glow_mask(rgba, cls, [maps.GREEN, maps.BLUE], maps.GLOW_MAX_AREA)
        self.assertEqual(int(glow.sum()), 9)
        self.assertTrue(glow[51, 51])


if __name__ == "__main__":
    unittest.main()
