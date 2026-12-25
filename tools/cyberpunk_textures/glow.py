"""The glowing pieces: neon strip, sign, status panel and lamp face.

Every lit texel is placed by hand here. No noise, hash or random choice decides
what glows or how brightly.
"""

from .canvas import Canvas
from .palette import (CONCRETE, GLOW_GREEN, GLOW_MAGENTA, GLOW_ORANGE, GLOW_PINK_HOT,
                      GLOW_RED, GLOW_TEAL, GLOW_TEAL_HOT, HAZARD, PALE, RUST, STEEL, TAR, TEAL)


def _scale(colour, share):
    return tuple(int(value * share + 0.5) for value in colour)


def neon_strip():
    c = Canvas("metal_neon_strip", 64, 16, TAR, 2, tiles="u", spec=60, glows=True, depth=False)
    c.rect(0, 0, 64, 1, ramp=STEEL, step=5, rise=0, spec=150)
    c.rect(0, 1, 64, 2, ramp=STEEL, step=3, rise=0, spec=120)
    c.rect(0, 13, 64, 2, ramp=STEEL, step=2, rise=0, spec=120)
    c.rect(0, 15, 64, 1, ramp=STEEL, step=1, rise=-1, spec=40)
    # Reflector trough, then the tube in it.
    c.rect(0, 3, 64, 10, rise=-1.5)
    c.rect(0, 3, 64, 1, step=0)
    for row, (step, rise, glow) in enumerate((
            (3, -0.5, _scale(GLOW_TEAL, 0.55)), (4, 0.3, GLOW_TEAL), (5, 0.8, GLOW_TEAL_HOT),
            (5, 0.8, GLOW_TEAL_HOT), (4, 0.3, GLOW_TEAL), (2, -0.5, _scale(GLOW_TEAL, 0.55)))):
        c.rect(0, 5 + row, 64, 1, ramp=TEAL, step=step, rise=rise, spec=200, glow=glow)
    # Light spilled onto the trough.
    for y, share in ((3, 0.07), (4, 0.2), (11, 0.2), (12, 0.07)):
        c.rect(0, y, 64, 1, glow=_scale(GLOW_TEAL, share))
    # Clips holding the tube.
    for x in (6, 38):
        c.bevel(x, 3, 4, 10, ramp=STEEL, step=3, rise=1.5, spec=140, glow=(0, 0, 0))
        c.set(x + 1, 1, shade=2)
        c.set(x + 1, 14, shade=2)
    return c


# Invented pictograms on a 9 x 13 grid. They are not letters of any script.
MARKS = (
    ["....#....", "...###...", "..#####..", "...###...", "....#....", ".........", "..#####..",
     ".#.....#.", "#.......#", "#..###..#", "#..###..#", "#..###..#", "........."],
    ["....#....", "...#.#...", "..#...#..", ".#.....#.", "#...#...#", "...#.#...", "..#...#..",
     ".#.....#.", "....#....", "...#.#...", "..#...#..", ".........", "...###..."],
    ["..#####..", ".#.....#.", "#........", "#......##", "#.....###", "#......##", "#..##....",
     "#..##....", "#.......#", "#.......#", "#.......#", ".#.....#.", "..#####.."],
    ["#########", ".#.....#.", "..#...#..", "...#.#...", "....#....", ".........", "###.#.###",
     ".........", "....#....", "...#.#...", "..#...#..", ".#..#..#.", "####.####"],
)


def _tube(c, texels, colour, hot):
    """Light a set of texels as glass tubing, with a dim halo on the board."""
    lit = set(texels)
    for x, y in lit:
        for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            if (x + dx, y + dy) not in lit:
                c.set(x + dx, y + dy, glow=_scale(colour, 0.16))
    ramp = TEAL if colour is GLOW_TEAL else RUST
    for x, y in lit:
        core = (x - 1, y) in lit and (x, y - 1) in lit
        c.set(x, y, ramp=ramp, step=4, rise=1, spec=180, glow=hot if core else colour)


def x_mid_offset(y):
    """Half width of the sign's hexagon badge at row `y`."""
    from_end = min(y - 12, 51 - y)
    return min(11.0, 4.5 + from_end * 0.65)


def sign():
    c = Canvas("glass_sign_glyphs", 128, 64, TAR, 2, tiles="", spec=90, glows=True, depth=False)
    c.mottle(131, cell=16, low=0.3, high=0.74)
    c.bevel(0, 0, 128, 64, ramp=STEEL, step=3, rise=1, light=2, dark=-2)
    c.rect(3, 3, 122, 58, ramp=TAR, step=1, rise=-1)
    c.rect(3, 3, 122, 1, step=0)
    for x in (1, 62, 125):
        for y in (1, 60):
            c.bolt(x, y, rise=1.5)
    for y in (13, 49):
        c.rect(4, y, 120, 1, ramp=STEEL, step=1, rise=-0.5)
    # A hexagon badge at the left, in sodium orange.
    badge = []
    for y in range(12, 52):
        across = abs(x_mid_offset(y))
        for x in range(8, 31):
            off = abs(x + 0.5 - 19.5)
            if off <= across and (off > across - 2.5 or y in (12, 13, 50, 51)):
                badge.append((x, y))
    badge += [(x, y) for x in range(17, 22) for y in range(29, 35)]
    badge += [(x, y) for x in range(19, 21) for y in range(18, 25)]
    badge += [(x, y) for x in range(19, 21) for y in range(39, 46)]
    _tube(c, badge, GLOW_ORANGE, (255, 206, 120))
    for n, mark in enumerate(MARKS):
        left, top = 38 + n * 22, 12
        texels = [
            (left + col * 2 + dx, top + row * 2 + dy)
            for row, line in enumerate(mark) for col, cell in enumerate(line) if cell == "#"
            for dx in (0, 1) for dy in (0, 1)
        ]
        _tube(c, texels, GLOW_MAGENTA, GLOW_PINK_HOT)
    _tube(c, [(x, y) for x in range(39, 121) for y in (44, 45) if x % 28 not in (20, 21, 22)],
          GLOW_TEAL, GLOW_TEAL_HOT)
    _tube(c, [(x, y) for x in range(100, 121) for y in (53, 54)], GLOW_TEAL, GLOW_TEAL_HOT)
    return c


def _lamp(c, cx, cy, colour, hot, lit):
    c.disc(cx, cy, 3.6, ramp=STEEL, step=5, rise=1, spec=180)
    if lit:
        c.disc(cx, cy, 3.6, inner=2.4, glow=_scale(colour, 0.14))
        c.disc(cx, cy, 2.4, ramp=PALE, step=1, rise=1.5, spec=200, glow=colour)
    else:
        c.disc(cx, cy, 2.4, ramp=TAR, step=3, rise=1.5, spec=200)
    c.rect(int(cx) - 1, int(cy) - 1, 1, 1, ramp=PALE, step=3 if lit else 0,
           glow=hot if lit else None)


def status_panel():
    c = Canvas("metal_status_panel", 32, 32, STEEL, 2, tiles="", spec=90, glows=True,
               depth=False)
    c.bevel(0, 0, 32, 32, rise=0, light=2, dark=-2)
    c.bevel(2, 2, 28, 28, step=3, rise=1, light=1, dark=-1)
    for x, y in ((3, 3), (27, 3), (3, 26), (27, 26)):
        c.bolt(x, y, rise=1.5)
    _lamp(c, 9.5, 9.5, GLOW_GREEN, (210, 255, 220), True)
    _lamp(c, 17.5, 9.5, GLOW_ORANGE, (255, 224, 170), True)
    _lamp(c, 25, 9.5, GLOW_RED, (255, 180, 170), False)
    # A bar gauge, three of its five segments lit.
    c.rect(6, 15, 20, 6, ramp=TAR, step=0, rise=0, spec=30)
    for n in range(5):
        lit = n < 3
        c.rect(7 + n * 4, 16, 2, 4, ramp=TEAL, step=4 if lit else 1,
               glow=GLOW_TEAL if lit else (0, 0, 0), spec=160)
    # Toggle switches.
    for x in (8, 15):
        c.rect(x, 23, 3, 5, ramp=TAR, step=2, rise=1)
        c.rect(x, 23, 3, 2, ramp=CONCRETE, step=6, rise=2, spec=200)
    c.rect(21, 24, 5, 3, ramp=HAZARD, step=2, rise=1)
    return c


def lamp_fixture():
    """A caged bulkhead lamp in the rooftop's teal."""
    c = Canvas("metal_lamp_caged", 32, 32, STEEL, 2, tiles="", spec=110, glows=True,
               depth=False)
    c.bevel(0, 0, 32, 32, rise=0, light=2, dark=-2)
    for x, y in ((2, 2), (28, 2), (2, 27), (28, 27)):
        c.bolt(x, y, rise=1)
    c.disc(16, 16, 14, ramp=STEEL, step=4, rise=1.5, spec=160)
    c.disc(16, 16, 11.5, ramp=TAR, step=2, rise=0, glow=_scale(GLOW_TEAL, 0.12))
    for radius, step, rise, glow in (
            (10.5, 3, 0.5, _scale(GLOW_TEAL, 0.6)), (8.5, 4, 1.2, GLOW_TEAL),
            (5.5, 5, 1.8, (110, 248, 230)), (3, 5, 2.0, GLOW_TEAL_HOT)):
        c.disc(16, 16, radius, ramp=TEAL, step=step, rise=rise, spec=220, glow=glow)
    # Guard cage.
    for x in (11, 20):
        for y in range(4, 28):
            if (y + 0.5 - 16) ** 2 + (x + 0.5 - 16) ** 2 <= 132:
                c.set(x, y, ramp=STEEL, step=3, rise=2.5, spec=170, glow=(0, 0, 0))
    c.rect(3, 15, 26, 2, ramp=STEEL, step=3, rise=3, spec=170, glow=(0, 0, 0))
    c.rect(3, 15, 26, 1, shade=2)
    for x in (3, 27):
        c.bevel(x, 13, 2, 6, ramp=STEEL, step=4, rise=3, spec=170)
    return c
