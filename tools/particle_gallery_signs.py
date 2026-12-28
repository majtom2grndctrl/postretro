"""The signs and the packed dirt of the particle gallery, as texels.

`gen_particle_gallery_map.py` writes them and hangs them. A sign is glowing
letters on a dark plate, drawn to read at scale 1 on a brush of its own size.
"""

from gen_see_through_fixtures import png_bytes

FOLDER = "gallery"
DIRT = f"{FOLDER}/dirt_packed"

SIGN = (128, 32)
LABEL = (64, 16)

# Lit ivory letters in a jade enamel plate: texels of cyberpunk_textures/palette.py.
PLATE = (16, 30, 26, 255)
EDGE = (108, 126, 113, 255)
LETTER = (255, 214, 156, 255)
DARK = (0, 0, 0, 255)

# 5 x 7 capitals and digits, one row of five texels per group.
FONT = {
    "A": ".###. #...# #...# ##### #...# #...# #...#",
    "B": "####. #...# #...# ####. #...# #...# ####.",
    "C": ".#### #.... #.... #.... #.... #.... .####",
    "D": "####. #...# #...# #...# #...# #...# ####.",
    "E": "##### #.... #.... ####. #.... #.... #####",
    "F": "##### #.... #.... ####. #.... #.... #....",
    "G": ".#### #.... #.... #..## #...# #...# .####",
    "H": "#...# #...# #...# ##### #...# #...# #...#",
    "I": "##### ..#.. ..#.. ..#.. ..#.. ..#.. #####",
    "K": "#...# #..#. #.#.. ##... #.#.. #..#. #...#",
    "L": "#.... #.... #.... #.... #.... #.... #####",
    "M": "#...# ##.## #.#.# #.#.# #...# #...# #...#",
    "N": "#...# ##..# ##..# #.#.# #..## #..## #...#",
    "O": ".###. #...# #...# #...# #...# #...# .###.",
    "P": "####. #...# #...# ####. #.... #.... #....",
    "R": "####. #...# #...# ####. #.#.. #..#. #...#",
    "S": ".#### #.... #.... .###. ....# ....# ####.",
    "T": "##### ..#.. ..#.. ..#.. ..#.. ..#.. ..#..",
    "U": "#...# #...# #...# #...# #...# #...# .###.",
    "W": "#...# #...# #...# #.#.# #.#.# ##.## #...#",
    "X": "#...# #...# .#.#. ..#.. .#.#. #...# #...#",
    "Y": "#...# #...# .#.#. ..#.. ..#.. ..#.. ..#..",
    "0": ".###. #...# #..## #.#.# ##..# #...# .###.",
    "1": "..#.. .##.. ..#.. ..#.. ..#.. ..#.. .###.",
    "2": ".###. #...# ....# ...#. ..#.. .#... #####",
    "3": "####. ....# ....# .###. ....# ....# ####.",
    "4": "#..#. #..#. #..#. ##### ...#. ...#. ...#.",
    "5": "##### #.... ####. ....# ....# ....# ####.",
    "6": ".###. #.... #.... ####. #...# #...# .###.",
    "7": "##### ....# ...#. ...#. ..#.. ..#.. ..#..",
    "8": ".###. #...# #...# .###. #...# #...# .###.",
    "9": ".###. #...# #...# .#### ....# ....# .###.",
}
ADVANCE = 6
RISE = 7


def sign(size, lines):
    """The diffuse and glow rows of `lines`, centred, each as large as fits."""
    width, height = size
    lit = set()
    band = height // len(lines)
    for row, line in enumerate(lines):
        texels = len(line) * ADVANCE - 1
        scale = min(2, (width - 4) // texels)
        assert scale, f"{line!r} is too long for {width} texels"
        left = (width - texels * scale) // 2
        top = row * band + (band - RISE * scale + 1) // 2
        for place, letter in enumerate(line):
            if letter == " ":
                continue
            for y, cells in enumerate(FONT[letter].split()):
                for x, cell in enumerate(cells):
                    if cell == "#":
                        x0 = left + (place * ADVANCE + x) * scale
                        y0 = top + y * scale
                        lit |= {(x0 + i, y0 + j) for i in range(scale) for j in range(scale)}

    def texel(x, y):
        if (x, y) in lit:
            return LETTER
        on_edge = x in (0, width - 1) or y in (0, height - 1)
        return EDGE if on_edge else PLATE

    diffuse = [[texel(x, y) for x in range(width)] for y in range(height)]
    glow = [[LETTER if (x, y) in lit else DARK for x in range(width)] for y in range(height)]
    return diffuse, glow


def dirt():
    """64 x 64 of trodden earth in five browns. It repeats both ways."""
    size = 64
    browns = ((58, 41, 29), (72, 52, 36), (86, 63, 43), (101, 75, 51), (122, 95, 67))

    def grain(x, y, cell, salt):
        cx, cy = (x % size) // cell, (y % size) // cell
        mixed = (cx * 374761393 + cy * 668265263 + salt * 2147483647) & 0xFFFFFFFF
        mixed = ((mixed ^ (mixed >> 13)) * 1274126177) & 0xFFFFFFFF
        return ((mixed ^ (mixed >> 16)) & 0xFFFF) / 0xFFFF

    def texel(x, y):
        # Clods four texels across, broken up by single grains.
        height = 0.6 * grain(x + (y // 4 % 2) * 2, y, 4, 1) + 0.4 * grain(x, y, 1, 2)
        return (*browns[min(int(height * 5), 4)], 255)

    return [[texel(x, y) for x in range(size)] for y in range(size)]


def files(signs):
    """Path under the textures folder to bytes, of every sign and of the dirt.
    `signs` maps a texture name to its size and lines."""
    out = {f"{DIRT}.png": png_bytes(dirt())}
    for name, (size, lines) in signs.items():
        diffuse, glow = sign(size, lines)
        out[f"{name}.png"] = png_bytes(diffuse)
        out[f"{name}_e.png"] = png_bytes(glow)
    return out