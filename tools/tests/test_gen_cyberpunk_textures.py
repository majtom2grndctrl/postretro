"""Tests for gen_cyberpunk_textures.py and the committed cyberpunk surfaces.

PNGs are decoded by a reader independent of the generator's writer. The channel
rules are those of context/lib/resource_management.md §4.

Run with `python3 -m unittest discover -s tools/tests -p test_gen_cyberpunk_textures.py`.
"""

import importlib.util
import math
import struct
import unittest
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
COMMITTED = ROOT / "content/dev/textures/cyberpunk"
SPEC = importlib.util.spec_from_file_location(
    "gen_cyberpunk_textures", ROOT / "tools/gen_cyberpunk_textures.py"
)
GENERATOR = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(GENERATOR)

# Name: (width, height, tiling axes, sibling suffixes beyond `_n`, `_s`, `_p` and `_t`).
SURFACES = {
    "concrete_parapet": (128, 64, "uv", "h"),
    "concrete_coping": (64, 16, "u", "h"),
    "concrete_brick_city": (64, 64, "uv", "h"),
    "concrete_stairwell_wall": (64, 128, "u", "h"),
    "concrete_tile_glazed": (128, 64, "uv", "h"),
    "metal_cladding_dark": (128, 64, "uv", "h"),
    "concrete_roof_membrane": (128, 128, "uv", "h"),
    "concrete_roof_membrane_wet": (128, 128, "uv", "h"),
    "concrete_floor_corridor": (128, 128, "uv", "h"),
    "grate_walkway": (64, 64, "uv", "h"),
    "metal_hvac_corrugated": (64, 64, "uv", "h"),
    "metal_duct_lagged": (128, 64, "uv", "h"),
    "metal_vent_louver": (64, 64, "uv", "h"),
    "metal_fan_grille": (64, 64, "", "h"),
    "metal_pipe_wall": (128, 64, "uv", "h"),
    "metal_cable_tray": (128, 32, "u", "h"),
    "concrete_ceiling_services": (128, 64, "uv", "h"),
    "metal_meter_bank": (64, 64, "", "h"),
    "metal_junction_panel": (64, 64, "", "h"),
    "metal_door_bulkhead": (64, 128, "", "h"),
    "metal_neon_strip": (64, 16, "u", "e"),
    "glass_sign_marks": (128, 64, "", "e"),
    "metal_status_panel": (32, 32, "", "eh"),
    "metal_lamp_caged": (32, 32, "", "e"),
    "glass_sign_lightbox": (64, 32, "", "e"),
    "glass_sign_tall": (32, 128, "", "e"),
    "concrete_paving_quay": (128, 128, "uv", "h"),
    "concrete_paving_quay_wet": (128, 128, "uv", "h"),
    "concrete_canal_wall": (64, 128, "u", "h"),
    "metal_shutter_rolled": (128, 128, "", "h"),
    "wood_shopfront_boards": (64, 64, "uv", "h"),
    "cloth_awning_patched": (64, 64, "uv", ""),
    "metal_ac_unit": (64, 64, "", "h"),
    "concrete_posters_pasted": (128, 64, "u", "h"),
}
# Every face wearing one of these takes a reflection probe. Name: the least and
# greatest share of its texels that may be glossy enough to reflect.
REFLECTING = {
    "concrete_roof_membrane_wet": (0.08, 0.3),   # puddles
    "concrete_paving_quay_wet": (0.08, 0.3),     # puddles
    "concrete_floor_corridor": (0.08, 0.45),     # puddles and surviving wax
    "concrete_tile_glazed": (0.4, 0.9),          # glaze, not grout or grime
   "glass_sign_marks": (0.6, 0.95),             # the pane
    "glass_sign_lightbox": (0.6, 0.95),          # the panel
    "glass_sign_tall": (0.5, 0.95),              # the panels between their frames
}
FLOORS = ("concrete_roof_membrane", "concrete_roof_membrane_wet", "concrete_floor_corridor",
          "concrete_paving_quay", "concrete_paving_quay_wet", "grate_walkway")
GREY_SLOTS = ("s", "h", "p", "t")
ALWAYS = ("n", "s", "p", "t")
# Where a drawn joint or frame edge sits on the wrap itself, so the step there is
# meant to be the strongest in the image.
JOINT_ON_WRAP = {
    ("concrete_parapet", "v"),            # pour joint along the top row
    ("concrete_roof_membrane", "v"),      # strip lap
    ("concrete_roof_membrane_wet", "v"),  # strip lap
    ("metal_hvac_corrugated", "v"),       # casing flange
    ("metal_vent_louver", "u"),           # each tile is one framed louvre
    ("metal_vent_louver", "v"),
    ("concrete_ceiling_services", "v"),   # pour joint
}


def decode(data):
    """(rows, colour type, chunk tags) of an unfiltered 8-bit grey or RGB PNG."""
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    at, tags, idat, header = 8, [], b"", None
    while at < len(data):
        (length,) = struct.unpack(">I", data[at : at + 4])
        tag, body = data[at + 4 : at + 8], data[at + 8 : at + 8 + length]
        (crc,) = struct.unpack(">I", data[at + 8 + length : at + 12 + length])
        assert crc == zlib.crc32(tag + body) & 0xFFFFFFFF
        tags.append(tag)
        if tag == b"IHDR":
            header = struct.unpack(">IIBBBBB", body)
        elif tag == b"IDAT":
            idat += body
        at += 12 + length
    width, height, depth, colour_type = header[:4]
    assert depth == 8 and colour_type in (0, 2)
    size = 1 if colour_type == 0 else 3
    raw, stride, rows = zlib.decompress(idat), 1 + size * width, []
    assert len(raw) == stride * height
    for y in range(height):
        line = raw[y * stride : (y + 1) * stride]
        assert line[0] == 0
        rows.append([tuple(line[1 + size * x : 1 + size * (x + 1)]) for x in range(width)])
    return rows, colour_type, tags


def load(name):
    return decode((COMMITTED / name).read_bytes())[0]


def seam_step(rows):
    """Mean change across the left-right wrap, and the largest between neighbours."""

    def between(a, b):
        return sum(abs(p - q) for row in rows for p, q in zip(row[a], row[b])) / len(rows)

    width = len(rows[0])
    return between(width - 1, 0), max(between(x, x + 1) for x in range(width - 1))


class CyberpunkTextures(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.files = GENERATOR.files()
        cls.surfaces = {s.name: s for s in GENERATOR.cyberpunk_textures.surfaces()}

    def bytes_of(self, name, slot):
        return [t[0] for row in load(f"{name}_{slot}.png") for t in row]

    def test_fresh_run_matches_the_committed_bytes(self):
        self.assertEqual(sorted(p.name for p in COMMITTED.iterdir()), sorted(self.files))
        for name, data in self.files.items():
            with self.subTest(name):
                self.assertEqual((COMMITTED / name).read_bytes(), data)

    def test_second_run_writes_the_same_bytes(self):
        self.assertEqual(GENERATOR.files(), self.files)

    def test_each_surface_has_its_siblings_at_one_size(self):
        expected = set()
        for name, (width, height, _, extra) in SURFACES.items():
            for slot in ["", *ALWAYS, *extra]:
                file = f"{name}_{slot}.png" if slot else f"{name}.png"
                expected.add(file)
                with self.subTest(file):
                    rows, colour_type, tags = decode(self.files[file])
                    self.assertEqual((len(rows[0]), len(rows)), (width, height))
                    self.assertEqual(colour_type, 0 if slot in GREY_SLOTS else 2)
                    # No sRGB, gAMA, iCCP or time chunk: data maps must be linear.
                    self.assertEqual(tags, [b"IHDR", b"IDAT", b"IEND"])
        self.assertEqual(set(self.files), expected)

    def test_tiling_surfaces_have_no_step_at_the_wrap_beyond_their_own_detail(self):
        for name, (_, _, tiles, extra) in SURFACES.items():
            for slot in ["", *ALWAYS, *extra]:
                file = f"{name}_{slot}.png" if slot else f"{name}.png"
                rows = load(file)
                axes = []
                if "u" in tiles:
                    axes.append(("u", rows))
                if "v" in tiles:
                    axes.append(("v", [list(column) for column in zip(*rows)]))
                for axis, turned in axes:
                    if (name, axis) in JOINT_ON_WRAP:
                        continue
                    with self.subTest(file=file, axis=axis):
                        across, inside = seam_step(turned)
                        self.assertLessEqual(across, inside)

    def test_every_colour_texel_comes_from_the_shared_palette(self):
        shared = {c for ramp in GENERATOR.cyberpunk_textures.palette.RAMPS for c in ramp}
        for name in SURFACES:
            with self.subTest(name):
                self.assertLessEqual({t for row in load(f"{name}.png") for t in row}, shared)

    def test_drawing_and_weathering_wrap_on_tiling_axes_only(self):
        canvas = GENERATOR.cyberpunk_textures.floors.Canvas
        both = canvas("metal_probe", 32, 16, ((0, 0, 0),) * 8, 0)
        both.rect(30, 14, 4, 4, step=5)
        lit = {(x, y) for y in range(16) for x in range(32) if both.step[y * 32 + x] == 5}
        self.assertEqual(lit, {(x % 32, y % 16) for x in range(30, 34) for y in range(14, 18)})
        single = canvas("metal_probe", 32, 16, ((0, 0, 0),) * 8, 0, tiles="")
        single.rect(30, 14, 4, 4, step=5)
        self.assertEqual(sum(step == 5 for step in single.step), 4)
        for x, y in ((0, 0), (5, 9), (31, 15)):
            self.assertAlmostEqual(both._noise(7, x, y, 8), both._noise(7, x + 32, y + 16, 8))

    def test_normals_are_unit_length_and_face_out(self):
        for name in SURFACES:
            with self.subTest(name):
                for row in load(f"{name}_n.png"):
                    for texel in row:
                        n = [value / 255.0 * 2.0 - 1.0 for value in texel]
                        self.assertGreater(n[2], 0.0)
                        self.assertAlmostEqual(math.sqrt(sum(c * c for c in n)), 1.0, delta=0.02)

    def test_normals_follow_the_height_with_green_down_the_image(self):
        # Decided from the drawn height, not the generator's normal code: where
        # height rises to the right the normal leans left (red low), and where it
        # rises down the image the normal leans up it (green low).
        for name, surface in self.surfaces.items():
            normals = load(f"{name}_n.png")
            width, height = surface.width, surface.height
            for y in range(height):
                for x in range(width):
                    if not (0 < x < width - 1 and 0 < y < height - 1) and surface.tiles != "uv":
                        continue
                    at = lambda dx, dy: surface.rise[((y + dy) % height) * width + (x + dx) % width]
                    for channel, slope in ((0, at(1, 0) - at(-1, 0)), (1, at(0, 1) - at(0, -1))):
                        lean = normals[y][x][channel] - 128
                        if lean == 0 and abs(slope) < 0.02:
                            continue  # under half a byte of lean
                        sign = (slope > 0) - (slope < 0)
                        self.assertEqual((lean < 0) - (lean > 0), sign, (name, x, y, channel))

    def test_height_is_mid_grey_on_the_true_surface_and_scaled_by_prefix(self):
        depth = {"concrete": 6, "metal": 2, "grate": 3, "wood": 2}
        for name, (_, _, _, extra) in SURFACES.items():
            if "h" not in extra:
                continue
            with self.subTest(name):
                reach = depth[name.split("_")[0]]
                rise = self.surfaces[name].rise
                stored = [t[0] for row in load(f"{name}_h.png") for t in row]
                for value, h in zip(stored, rise):
                    self.assertEqual(value, max(0, min(255, math.floor(128.5 + h * 128 / reach))))
                self.assertLess(min(stored), 128)

    def test_only_the_chosen_surfaces_are_glossy_enough_to_reflect(self):
        # A texel reflects with `_s` above 0 and a `_p` byte of 85 or more.
        for name in SURFACES:
            with self.subTest(name):
                smooth, spec = self.bytes_of(name, "p"), self.bytes_of(name, "s")
                share = sum(p >= 85 and s > 0 for p, s in zip(smooth, spec)) / len(smooth)
                low, high = REFLECTING.get(name, (0.0, 0.0))
                self.assertTrue(low <= share <= high, share)

    def test_standing_water_is_the_smoothest_thing_on_a_floor_and_lies_flat(self):
        water = GENERATOR.cyberpunk_textures.stuff.WATER
        for name in ("concrete_roof_membrane_wet", "concrete_paving_quay_wet",
                     "concrete_floor_corridor"):
            with self.subTest(name):
                stuff, smooth = self.surfaces[name].stuff, self.bytes_of(name, "p")
                dry = max(p for p, s in zip(smooth, stuff) if s is not water)
                self.assertGreater(min(p for p, s in zip(smooth, stuff) if s is water), dry)
                normals = load(f"{name}_n.png")
                inside = [
                    (x, y) for y in range(128) for x in range(128)
                    if all(stuff[((y + dy) % 128) * 128 + (x + dx) % 128] is water
                           for dx, dy in ((0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)))
                ]
                self.assertTrue(inside)
                self.assertTrue(all(normals[y][x] == (128, 128, 255) for x, y in inside))

    def test_only_bare_metal_takes_its_own_colour_into_the_highlight(self):
        kinds = GENERATOR.cyberpunk_textures.stuff
        metal = (kinds.GALVANISED, kinds.FOIL, kinds.WORN)
        glassy = (kinds.GLAZE, kinds.PANE, kinds.WATER)
        for name, surface in self.surfaces.items():
            with self.subTest(name):
                for stuff, dirt, tint in zip(surface.stuff, surface.dirt, self.bytes_of(name, "t")):
                    if stuff not in metal and stuff not in glassy:
                        self.assertEqual(tint, 0)
                    elif stuff in glassy:
                        self.assertLess(tint, 64)
                    elif dirt <= 0:
                        self.assertGreater(tint, 192)

    def test_paint_rust_and_stone_glint_less_and_wider_than_clean_metal(self):
        kinds = GENERATOR.cyberpunk_textures.stuff
        dull = (kinds.STONE, kinds.MEMBRANE, kinds.BRICKWORK, kinds.CLOTH, kinds.RUSTED,
                kinds.RUBBER, kinds.FADED, kinds.PAINT, kinds.PAPER, kinds.TIMBER)
        for metal in (kinds.GALVANISED, kinds.WORN, kinds.FOIL):
            for other in dull:
                self.assertGreater(metal.spec, other.spec)
                self.assertGreater(metal.smooth, other.smooth)
        for name in SURFACES:
            with self.subTest(name):
                self.assertGreater(len(set(self.bytes_of(name, "p"))), 3)

    def test_floors_never_stand_above_the_true_surface(self):
        for name in FLOORS:
            with self.subTest(name):
                self.assertLessEqual(max(self.surfaces[name].rise), 0.0)
                self.assertLessEqual(max(self.bytes_of(name, "h")), 128)
    def test_glow_maps_are_mostly_black_with_lit_texels(self):
        for name, (_, _, _, extra) in SURFACES.items():
            if "e" not in extra:
                continue
            with self.subTest(name):
                texels = [t for row in load(f"{name}_e.png") for t in row]
                self.assertGreater(max(max(t) for t in texels), 200)
                self.assertGreater(sum(t == (0, 0, 0) for t in texels) / len(texels), 0.25)

    def test_each_glowing_piece_sets_its_strength(self):
        entries = (ROOT / "content/dev/materials.toml").read_text(encoding="utf-8")
        for name, (_, _, _, extra) in SURFACES.items():
            with self.subTest(name):
                self.assertEqual(f'["cyberpunk/{name}"]' in entries, "e" in extra)


if __name__ == "__main__":
    unittest.main()
