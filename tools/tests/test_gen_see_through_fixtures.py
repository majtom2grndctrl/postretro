"""Tests for gen_see_through_fixtures.py: every texel of every fixture.

The expected lattice is spelled out here, not read from the generator, and the
PNGs are decoded by a reader independent of its writer. Both the committed
files under content/dev/textures/test/ and a fresh run are checked.

Run with `python3 -m unittest discover -s tools/tests -p test_gen_see_through_fixtures.py`.
"""

import importlib.util
import struct
import tempfile
import unittest
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
COMMITTED = ROOT / "content/dev/textures/test"
SPEC = importlib.util.spec_from_file_location(
    "gen_see_through_fixtures", ROOT / "tools/gen_see_through_fixtures.py"
)
GENERATOR = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(GENERATOR)

# Every fixture's lattice but the cracked pane's: B bar, . hole. Whole glass is
# one tint across both.
BAR_ROW = "BBBBBBBBBBBBBBBB"
HOLE_ROW = "BBB.....BBB....."
LATTICE = ([BAR_ROW] * 3 + [HOLE_ROW] * 5) * 2
# The cracked pane's: B crack, . pane.
CRACKED = [
    "B...........B...",
    "BB.........BB...",
    ".BB.......BB....",
    "..BB.....BB.....",
    "...BB...BB......",
    "....BB.BB.......",
    ".....BBB........",
    ".....BBB........",
    "....BB.BB.......",
    "...BB...BBB.....",
    "..BB......BB....",
    ".BB........BB...",
    "BB..........BB..",
    "B............BB.",
    "..............BB",
    "...............B",
]
PATTERNS = {"glass_cracked.png": CRACKED, "glass_cracked_h.png": CRACKED}
# Each file's bar texel and hole texel.
FIXTURES = {
    "metal_fence_cutout.png": ((236, 112, 20, 255), (236, 112, 20, 0)),
    "grate_deep_cutout.png": ((236, 112, 20, 255), (236, 112, 20, 0)),
    "grate_deep_cutout_h.png": ((160, 160, 160, 255), (128, 128, 128, 255)),
    "light_lattice_cutout.png": ((90, 90, 90, 255), (90, 90, 90, 0)),
    "light_lattice_cutout_e.png": ((40, 255, 90, 255), (0, 0, 0, 255)),
    "glass_tank.png": ((60, 200, 190, 96), (60, 200, 190, 96)),
    "glass_amber.png": ((230, 140, 40, 96), (230, 140, 40, 96)),
    "glass_shots_pass.png": ((150, 235, 110, 80), (150, 235, 110, 80)),
    "glass_cracked.png": ((235, 245, 250, 200), (190, 215, 230, 64)),
    "glass_cracked_h.png": ((0, 0, 0, 255), (128, 128, 128, 255)),
}


def decode_rgba(data):
    """Rows of RGBA texels from an unfiltered 8-bit RGBA PNG."""
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    at, tags, idat, header = 8, [], b"", None
    while at < len(data):
        (length,) = struct.unpack(">I", data[at : at + 4])
        tag, body = data[at + 4 : at + 8], data[at + 8 : at + 8 + length]
        tags.append(tag)
        if tag == b"IHDR":
            header = struct.unpack(">IIBBBBB", body)
        elif tag == b"IDAT":
            idat += body
        at += 12 + length
    assert tags == [b"IHDR", b"IDAT", b"IEND"], tags
    width, height, depth, color_type = header[:4]
    assert (depth, color_type) == (8, 6)
    raw, stride, rows = zlib.decompress(idat), 1 + 4 * width, []
    for y in range(height):
        line = raw[y * stride : (y + 1) * stride]
        assert line[0] == 0
        rows.append([tuple(line[1 + 4 * x : 5 + 4 * x]) for x in range(width)])
    return rows


class SeeThroughFixtures(unittest.TestCase):
    def assert_fixtures(self, folder):
        for name, (bar, hole) in FIXTURES.items():
            with self.subTest(name):
                rows = decode_rgba((folder / name).read_bytes())
                pattern = PATTERNS.get(name, LATTICE)
                expected = [[bar if c == "B" else hole for c in row] for row in pattern]
                self.assertEqual(rows, expected)

    def test_committed_fixtures_match_the_lattice(self):
        self.assert_fixtures(COMMITTED)

    def test_fresh_run_writes_the_fixtures_alone(self):
        with tempfile.TemporaryDirectory() as out:
            GENERATOR.write_fixtures(Path(out))
            self.assertEqual({p.name for p in Path(out).iterdir()}, set(FIXTURES))
            self.assert_fixtures(Path(out))


if __name__ == "__main__":
    unittest.main()
