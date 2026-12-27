"""Tests for gen_impact_sprites.py: the committed art, and a fresh run of it.

The PNGs are decoded by a reader independent of the generator's writer.

Run with `python3 -m unittest discover -s tools/tests -p test_gen_impact_sprites.py`.
"""

import struct
import sys
import tempfile
import unittest
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
COMMITTED = ROOT / "core/textures/impact"
sys.path.insert(0, str(ROOT / "tools"))

import gen_impact_sprites  # noqa: E402

# Each collection's edge in texels and its frame count.
SHAPES = {"spark": (4, 2), "dust": (16, 4), "chip": (8, 4), "blood": (8, 4)}


def texels(path):
    """An 8-bit RGBA PNG's rows of texels. The generator filters no row."""
    data = path.read_bytes()
    width, height = struct.unpack(">II", data[16:24])
    offset, packed = 8, b""
    while offset < len(data):
        (length,) = struct.unpack(">I", data[offset : offset + 4])
        if data[offset + 4 : offset + 8] == b"IDAT":
            packed += data[offset + 8 : offset + 8 + length]
        offset += length + 12
    raw = zlib.decompress(packed)
    stride = 1 + width * 4
    rows = [raw[row * stride : (row + 1) * stride] for row in range(height)]
    assert all(row[0] == 0 for row in rows)
    return [[tuple(row[i : i + 4]) for i in range(1, stride, 4)] for row in rows]


class ImpactSpriteTests(unittest.TestCase):
    def test_a_fresh_run_writes_the_committed_art(self):
        with tempfile.TemporaryDirectory() as folder:
            gen_impact_sprites.write_collections(Path(folder))
            fresh = {p.relative_to(folder): texels(p) for p in Path(folder).rglob("*.png")}
        committed = {p.relative_to(COMMITTED): texels(p) for p in COMMITTED.rglob("*.png")}
        self.assertEqual(fresh, committed)

    def test_every_frame_is_grey_and_the_bits_have_hard_edges(self):
        for name, (edge, count) in SHAPES.items():
            frames = sorted((COMMITTED / name).glob(f"{name}_*.png"))
            self.assertEqual(len(frames), count, name)
            for frame in frames:
                rows = texels(frame)
                self.assertEqual((len(rows), len(rows[0])), (edge, edge), frame.name)
                flat = [texel for row in rows for texel in row]
                self.assertTrue(all(r == g == b for r, g, b, _ in flat), frame.name)
                self.assertTrue(any(a > 0 for *_, a in flat), frame.name)
                if name in ("chip", "blood"):
                    self.assertTrue(all(a in (0, 255) for *_, a in flat), frame.name)
                    lit = [
                        (x, y)
                        for y, row in enumerate(rows)
                        for x, texel in enumerate(row)
                        if texel[3]
                    ]
                    for axis in (0, 1):
                        across = [spot[axis] for spot in lit]
                        self.assertLessEqual(max(across) - min(across) + 1, 5, frame.name)


if __name__ == "__main__":
    unittest.main()
