"""The glowing pieces: tube strip, sign, status panel and lamp face.

Every lit texel is placed by hand here. No noise, hash or random choice decides
what glows or how brightly.
"""

from .canvas import Canvas
from .palette import (ENAMEL, GLOW_CORAL, GLOW_CORAL_HOT, GLOW_GREEN, GLOW_ORANGE,
                      GLOW_TEAL, GLOW_TEAL_HOT, HAZARD, JADE, NICOTINE, PALE, RUST, STEEL, TAR,
                      VERMILION)
from .stuff import FADED, GALVANISED, GLAZE, PAINT, PANE, RUBBER, VOID, WORN

DARK = (0, 0, 0)


def _scale(colour, share):
    return tuple(int(value * share + 0.5) for value in colour)


def tube_strip():
    c = Canvas("metal_neon_strip", 64, 16, TAR, 2, tiles="u", stuff=RUBBER, glows=True,
               depth=False)
    c.rect(0, 0, 64, 1, ramp=STEEL, step=5, stuff=WORN)
    c.rect(0, 1, 64, 2, ramp=STEEL, step=3, stuff=GALVANISED)
    c.rect(0, 13, 64, 2, ramp=STEEL, step=2, stuff=GALVANISED)
    c.rect(0, 15, 64, 1, ramp=STEEL, step=1, rise=-1, stuff=VOID)
    # Reflector trough, then the tube in it.
    c.rect(0, 3, 64, 10, rise=-1.5, ramp=ENAMEL, step=1, stuff=FADED)
    c.rect(0, 3, 64, 1, step=0)
    for row, (step, rise, glow) in enumerate((
            (2, -0.5, _scale(GLOW_TEAL, 0.5)), (3, 0.3, GLOW_TEAL), (4, 0.8, GLOW_TEAL_HOT),
            (4, 0.8, GLOW_TEAL_HOT), (3, 0.3, GLOW_TEAL), (1, -0.5, _scale(GLOW_TEAL, 0.5)))):
        c.rect(0, 5 + row, 64, 1, ramp=JADE, step=step, rise=rise, stuff=GLAZE, glow=glow)
    # Light spilled onto the trough.
    for y, share in ((3, 0.07), (4, 0.2), (11, 0.2), (12, 0.07)):
        c.rect(0, y, 64, 1, glow=_scale(GLOW_TEAL, share))
    # The tube has browned at its ends, where it meets a holder.
    for x, share in ((57, 0.75), (58, 0.5), (59, 0.25), (3, 0.25), (4, 0.5), (5, 0.75)):
        c.rect(x, 5, 1, 6, ramp=NICOTINE, step=4, glow=_scale(GLOW_TEAL, share))
    c.bevel(60, 3, 7, 10, ramp=PALE, step=1, rise=1.5, stuff=PAINT, glow=DARK)
    c.rect(63, 3, 1, 10, shade=-1)
    c.bevel(30, 4, 2, 8, ramp=STEEL, step=3, rise=1.5, stuff=GALVANISED, glow=DARK)
    for x in (12, 44):
        c.set(x, 1, shade=2, stuff=WORN)
        c.set(x, 14, shade=2, stuff=WORN)
    return c


# Invented pictograms on a 9 x 13 grid. They are not letters of any script.
MARKS = (
    ["....#....", "...#.#...", "..#...#..", ".#..#..#.", "#..###..#", "....#....", "#########",
     "....#....", ".#..#..#.", "..#.#.#..", "...###...", ".........", "..#####.."],
    ["#########", ".........", "...###...", "..#...#..", ".#..#..#.", "#..###..#", ".#..#..#.",
     "..#...#..", "...###...", ".........", "#########", ".........", "..#...#.."],
    ["#...#...#", "##.###.##", ".#######.", "..#####..", "...###...", ".........", "..#...#..",
     ".#.#.#.#.", "#..#.#..#", ".#.#.#.#.", "..#...#..", ".........", ".#######."],
    ["..#####..", ".#.....#.", "#..###..#", ".#.....#.", "..#...#..", "...#.#...", "....#....",
     ".........", "#.#.#.#.#", ".........", "....#....", "....#....", ".#######."],
)
# The third mark's tube has failed: glass and holders, no light.
DEAD_MARK = 2


def _tube(c, texels, colour, hot, ramp):
    """Bend a set of texels as glass tubing over the board. No `colour`: unlit."""
    bent = set(texels)
    for x, y in bent:
        for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            if (x + dx, y + dy) not in bent:
                c.set(x + dx, y + dy, shade=-1 if dy == 1 or dx == 1 else 0,
                      glow=_scale(colour, 0.16) if colour else None)
    for x, y in bent:
        core = (x - 1, y) in bent and (x, y - 1) in bent
        c.set(x, y, ramp=ramp, step=2 if core else 1, rise=1, stuff=PANE,
              glow=(hot if core else colour) if colour else None)


def sign():
    """Tubing behind a pane in a weathered case: four marks and a maker's roundel."""
    c = Canvas("glass_sign_marks", 128, 64, TAR, 2, tiles="", stuff=PANE, reflects=True,
               glows=True, depth=False)
    c.bevel(0, 0, 128, 64, ramp=ENAMEL, step=3, rise=1, light=1, dark=-2, stuff=FADED)
    # A backing board yellowed behind the tubes, darker low down where damp got in.
    c.rect(4, 4, 120, 56, ramp=NICOTINE, step=1, rise=-1, stuff=PANE)
    for x, y, v in c.clumps(131, 16):
        if 4 <= x < 124 and 4 <= y < 60:
            if v * 40 > 72 - y:
                c.set(x, y, step=0)
            elif v > 0.66:
                c.set(x, y, shade=1)
    c.rect(3, 3, 122, 1, ramp=TAR, step=0, stuff=VOID)
    c.rect(3, 3, 1, 58, ramp=TAR, step=0, stuff=VOID)
    c.rect(34, 4, 1, 56, ramp=TAR, step=0, stuff=VOID)
    c.rect(35, 4, 1, 56, ramp=NICOTINE, step=2)
    for x in (1, 62, 125):
        for y in (1, 60):
            c.bolt(x, y, rise=1.5, stuff=WORN)
    # The roundel: two broken rings about a stepped bar.
    ring = []
    for y in range(64):
        for x in range(34):
            u, v = abs(x - 18.5), abs(y - 31.5)
            d = u * u + v * v
            if (110 <= d < 156 and v > 3) or (36 <= d < 62 and u > 2):
                ring.append((x, y))
    ring += [(x, y + (2 if x > 18 else 0)) for x in range(15, 23) for y in (30, 31)]
    _tube(c, ring, GLOW_TEAL, GLOW_TEAL_HOT, JADE)
    for n, mark in enumerate(MARKS):
        left, top = 38 + n * 22, 10
        texels = [
            (left + col * 2 + dx, top + row * 2 + dy)
            for row, line in enumerate(mark) for col, cell in enumerate(line) if cell == "#"
            for dx in (0, 1) for dy in (0, 1)
        ]
        lit = n != DEAD_MARK
        _tube(c, texels, GLOW_CORAL if lit else None, GLOW_CORAL_HOT,
              VERMILION if lit else NICOTINE)
    _tube(c, [(x, y) for x in range(39, 121) for y in (43, 44) if x % 28 not in (20, 21, 22)],
          GLOW_TEAL, GLOW_TEAL_HOT, JADE)
    # A painted line below, for the hours: strokes, not characters.
    for x, width in ((40, 7), (49, 3), (54, 9), (66, 5), (74, 2), (79, 11), (94, 4), (100, 8)):
        c.rect(x, 51, width, 2, ramp=PALE, step=0, rise=-1)
    # Rain on the case.
    for n, x in enumerate((9, 47, 88, 116)):
        c.bleed(x, 61, 3, ramp=RUST, width=2)
    return c


def _lamp(c, cx, cy, colour, hot, lit):
    c.disc(cx, cy, 3.6, ramp=STEEL, step=5, rise=1, stuff=WORN)
    if lit:
        c.disc(cx, cy, 3.6, inner=2.4, glow=_scale(colour, 0.14))
        c.disc(cx, cy, 2.4, ramp=PALE, step=1, rise=1.5, stuff=GLAZE, glow=colour)
    else:
        c.disc(cx, cy, 2.4, ramp=VERMILION, step=0, rise=1.5, stuff=GLAZE)
    c.rect(int(cx) - 1, int(cy) - 1, 1, 1, ramp=PALE, step=3 if lit else 0,
           glow=hot if lit else None)


def status_panel():
    c = Canvas("metal_status_panel", 32, 32, ENAMEL, 2, tiles="", stuff=FADED, glows=True)
    c.bevel(0, 0, 32, 32, rise=0, light=2, dark=-2)
    c.bevel(2, 2, 28, 28, step=3, rise=1, light=1, dark=-1)
    c.mottle(140, cell=8, low=0.36, high=0.8)
    for x, y in ((3, 3), (27, 3), (3, 26), (27, 26)):
        c.bolt(x, y, rise=1.5, stuff=WORN)
    _lamp(c, 9.5, 9.5, GLOW_GREEN, (210, 255, 220), True)
    _lamp(c, 17.5, 9.5, GLOW_ORANGE, (255, 224, 170), True)
    _lamp(c, 25, 9.5, GLOW_CORAL, GLOW_CORAL_HOT, False)
    # A bar gauge, three of its five segments lit.
    c.rect(6, 15, 20, 6, ramp=TAR, step=0, rise=0, stuff=VOID)
    for n in range(5):
        lit = n < 3
        c.rect(7 + n * 4, 16, 2, 4, ramp=JADE, step=4 if lit else 1,
               glow=GLOW_TEAL if lit else DARK, stuff=GLAZE)
    # Toggle switches, and a tape label over whatever was printed there.
    for x in (8, 15):
        c.rect(x, 23, 3, 5, ramp=TAR, step=2, rise=1, stuff=RUBBER)
        c.rect(x, 23, 3, 2, ramp=STEEL, step=6, rise=2, stuff=WORN)
    c.rect(20, 24, 6, 3, ramp=HAZARD, step=3, rise=1, stuff=FADED)
    c.rect(21, 25, 3, 1, ramp=TAR, step=2)
    c.bleed(4, 28, 3, ramp=RUST)
    # Set back a texel, so the toggles' tips stand two clear of the plate.
    c.set_back(1)
    for x in (8, 15):
        c.rect(x, 23, 3, 2, rise=2)
    return c


def lamp_fixture():
    """A caged bulkhead lamp in the rooftop's teal."""
    c = Canvas("metal_lamp_caged", 32, 32, ENAMEL, 2, tiles="", stuff=FADED, glows=True,
               depth=False)
    c.bevel(0, 0, 32, 32, rise=0, light=2, dark=-2)
    c.mottle(139, cell=8, low=0.4, high=0.8)
    for x, y in ((2, 2), (28, 2), (2, 27), (28, 27)):
        c.bolt(x, y, rise=1, stuff=WORN)
    c.disc(16, 16, 14, ramp=STEEL, step=4, rise=1.5, stuff=GALVANISED)
    c.disc(16, 16, 11.5, ramp=TAR, step=2, rise=0, stuff=RUBBER, glow=_scale(GLOW_TEAL, 0.12))
    for radius, step, rise, glow in (
            (10.5, 2, 0.5, _scale(GLOW_TEAL, 0.5)), (8.5, 3, 1.2, _scale(GLOW_TEAL, 0.85)),
            (5.5, 4, 1.8, (110, 244, 222)), (3, 4, 2.0, GLOW_TEAL_HOT)):
        c.disc(16, 16, radius, ramp=JADE, step=step, rise=rise, stuff=GLAZE, glow=glow)
    # Ribs pressed into the glass, and dead flies in the bottom of it.
    for y in (9, 13, 19, 23):
        for x in range(7, 25):
            if (y + 0.5 - 16) ** 2 + (x + 0.5 - 16) ** 2 <= 72:
                i = c.index(x, y)
                c.set(x, y, shade=-1, lift=-0.4, glow=_scale(c.glow[i], 0.62))
    for x in (13, 15, 18, 19):
        c.set(x, 24, ramp=NICOTINE, step=1, glow=_scale(GLOW_TEAL, 0.1))
    # Guard cage.
    for x in (11, 20):
        for y in range(4, 28):
            if (y + 0.5 - 16) ** 2 + (x + 0.5 - 16) ** 2 <= 132:
                c.set(x, y, ramp=STEEL, step=3, rise=2.5, stuff=GALVANISED, glow=DARK)
    c.rect(3, 15, 26, 2, ramp=STEEL, step=3, rise=3, stuff=GALVANISED, glow=DARK)
    c.rect(3, 15, 26, 1, step=5, stuff=WORN)
    for x in (3, 27):
        c.bevel(x, 13, 2, 6, ramp=STEEL, step=4, rise=3, stuff=GALVANISED)
    c.bleed(3, 30, 2, ramp=RUST)
    return c
