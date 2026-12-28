"""The canal-side market: embankment, shutter, stall boards, awning and condenser."""

import math

from .canvas import Canvas, lattice
from .palette import (CONCRETE, DAMP, ENAMEL, HAZARD, IVORY, JADE, NICOTINE, PALE, RUST,
                      STEEL, TAR, TIMBER as WOOD, VERMILION)
from .stuff import (CLOTH, FADED, FOIL, GALVANISED, PAINT, PAPER, RUBBER, RUSTED, STONE, TIMBER,
                    VOID, WORN)

MINERAL = (CONCRETE, DAMP, NICOTINE)

# Invented shop marks: things a stall might sell, never a character.
FISH = ["....#####.....", "..#########..#", ".##.#######.##", "##############",
        ".##########.##", "..#########..#", "....#####....."]
WAVES = ["..##....##....##..", "##..####..####..##"]


def canal_wall():
    """Embankment blocks under a cast beam, from dry at the top to drowned at the foot."""
    c = Canvas("concrete_canal_wall", 64, 128, CONCRETE, 4, tiles="u")
    for course in range(7):
        top, offset = 24 + course * 15, 8 + 16 * (course % 2)
        for n in range(2):
            step = 3 + (lattice(231, course, n) > 0.5)
            c.bevel(offset + n * 32 + 1, top + 1, 31, 14, step=step, rise=0)
            c.rect(offset + n * 32, top, 1, 15, step=1, rise=-2, stuff=VOID)
        c.rect(0, top, 64, 1, step=1, rise=-2, stuff=VOID)
    # The beam, its drip lip and the shadow it throws.
    c.rect(0, 0, 64, 22, step=5, rise=1)
    c.rect(0, 0, 64, 1, shade=1)
    c.rect(0, 21, 64, 1, step=3, rise=1)
    c.rect(0, 22, 64, 2, step=1, rise=-1, stuff=VOID)
    c.rect(0, 25, 64, 2, shade=-1)
    c.mottle(232, cell=16, low=0.36, high=0.74)
    c.stain(233, 16, 0.6, NICOTINE, (CONCRETE,), bottom=60)
    c.specks(234, 0.06, -1)
    for n, (x, length, width) in enumerate(((5, 40, 5), (24, 18, 3), (37, 52, 6), (55, 26, 4))):
        c.run(235 + n * 3, x, 1, length, width, over=MINERAL, ramp=DAMP, edge=NICOTINE)
    # Lime weeping from the joints above the highest tide.
    for x, y, length in ((13, 39, 15), (15, 39, 9), (47, 40, 18), (31, 54, 9), (58, 55, 7)):
        for t in range(length):
            if lattice(247, x, y + t) < 1.15 - t / length:
                c.set(x + (t > 6), y + t, ramp=PALE, step=2 if t * 2 < length else 1, stuff=STONE)
    # Tides: each reach has soaked the wall longer than the one above it.
    for x, y, v in c.clumps(248, 8):
        reach = y + (v - 0.5) * 9.0
        over = c.rise[c.index(x, y)] > -1.0
        if reach > 108:
            c.set(x, y, ramp=TAR if v < 0.62 else JADE, step=(1 if v < 0.45 else 2) if over else 0,
                  rain=True)
        elif reach > 90:
            c.set(x, y, ramp=JADE, step=(1 + (v > 0.42)) if over else 0, rain=v > 0.5)
        elif reach > 76:
            c.set(x, y, ramp=JADE if v > 0.52 else DAMP, shade=-1, dirt=1, rain=v > 0.6)
        elif reach > 62:
            c.set(x, y, ramp=DAMP, shade=-1 if v < 0.5 else 0, dirt=1)
        if 60.5 < reach <= 62 or 74.5 < reach <= 76:
            c.set(x, y, ramp=PALE if v > 0.5 else NICOTINE, step=1 if v > 0.5 else 3, dirt=1)
    # Weed hanging from the lower joints, and shells crusted at the old waterline.
    for x in range(64):
        for joint in (84, 99, 114):
            for t in range(int(lattice(249, x // 2, joint) * 8) - 2):
                c.set(x, joint + t, ramp=JADE, step=2 if t < 2 else 1, rise=0, stuff=STONE, rain=True)
    for x, y, v in c.clumps(250, 8):
        if 88 < y < 98 and v > 0.5 and lattice(251, x, y) < 0.14:
            c.set(x, y, ramp=PALE, step=1, stuff=STONE)
    # A clay weep pipe, and what it has let down the wall.
    c.run(252, 27, 67, 58, 9, over=(*MINERAL, JADE, TAR, PALE), ramp=TAR, shade=0, rain=True)
    c.disc(31.5, 61.5, 6.5, shade=-2)
    c.disc(31, 61, 6, ramp=NICOTINE, step=4, rise=1.5, stuff=STONE)
    c.disc(31, 61, 6, inner=5, step=5)
    c.disc(31, 61, 4, ramp=TAR, step=0, rise=-4, stuff=VOID)
    c.rect(29, 64, 4, 3, ramp=JADE, step=2, rise=0.5, stuff=STONE, rain=True)
    c.bleed(34, 67, 13, ramp=RUST)
    return c


def shutter():
    """A stall shut for good: rolled slats in their guides, a mark painted across them."""
    c = Canvas("metal_shutter_rolled", 128, 128, ENAMEL, 3, tiles="", stuff=FADED)
    # Slats six texels deep: a lit roll, its face, then the groove it folds at.
    for y in range(18, 118):
        step, rise = ((4, 1), (3, 1), (3, 0.7), (2, 0.3), (1, -0.3), (0, -1.5))[(y - 18) % 6]
        c.rect(8, y, 112, 1, step=step, rise=rise, stuff=FADED if step else VOID)
    c.mottle(261, cell=16, low=0.38, high=0.72)
    # The mark: a fish over two lines of water, one row of it to a slat, scoured off
    # wherever the slat stands proud.
    for left, top, rows, wide in ((30, 36, FISH, 5), (28, 84, WAVES, 4)):
        for r, row in enumerate(rows):
            for col, mark in enumerate(row):
                if mark != "#":
                    continue
                for t in range(wide * 5):
                    x, y = left + col * wide + t % wide, top + r * 6 + t // wide
                    ridge = (y - 18) % 6 == 0
                    if c.rise[c.index(x, y)] > -1 and lattice(262, x, y) > (0.4 if ridge else 0.07) \
                            and c._noise(263, x, y, 8) > 0.2:
                        under = (y - 18) % 6 > 3
                        c.set(x, y, ramp=PALE if rows is FISH else VERMILION,
                              step=(1 if rows is FISH else 0) + (not under), stuff=FADED)
    # Dents: slats pushed in, catching light on their lower rim.
    for cx, cy, rx, ry in ((94, 99, 15, 9), (24, 71, 9, 12), (72, 30, 12, 6)):
        for y in range(cy - ry, cy + ry + 1):
            for x in range(cx - rx, cx + rx + 1):
                u, v = (x - cx) / rx, (y - cy) / ry
                d = u * u + v * v
                if d < 1.0:
                    c.set(x, y, shade=-1 if u + v < -0.25 else 1 if u + v > 0.55 else 0,
                          lift=-0.9 * (1.0 - d))
    # Bare metal where hands and boots have been.
    for x, y, v in c.clumps(264, 8):
        if 104 < y < 118 and 8 <= x < 120 and v > 0.62 and c.rise[c.index(x, y)] > -1:
            c.set(x, y, ramp=STEEL, stuff=GALVANISED)
    slats = (ENAMEL, PALE, VERMILION, STEEL)
    for n, (x, length, width) in enumerate(((15, 78, 5), (44, 34, 4), (67, 96, 6), (101, 58, 5),
                                            (114, 88, 3))):
        c.run(265 + n * 3, x, 18, length, width, over=slats, ramp=None, rain=n == 2)
    for x, y, length in ((19, 18, 24), (103, 18, 16), (58, 90, 18), (84, 104, 12)):
        c.bleed(x, y, length, ramp=RUST, width=2)
    # Roller housing over the top, lapped in two sheets.
    c.bevel(0, 0, 128, 16, ramp=ENAMEL, step=2, rise=1, stuff=FADED, light=2, dark=-2)
    c.rect(0, 16, 128, 2, ramp=TAR, step=0, rise=-1, stuff=VOID)
    c.rect(71, 1, 1, 14, step=0, rise=0)
    c.rect(72, 1, 1, 14, shade=1)
    # Guides down either side.
    for x in (0, 120):
        c.bevel(x, 16, 8, 112, ramp=STEEL, step=3, rise=1, stuff=GALVANISED, light=1, dark=-2)
        c.rect(x + 3, 16, 2, 112, shade=-1)
        for y in (22, 58, 94):
            c.bolt(x + 3, y, rise=1.5, stuff=WORN)
            c.bleed(x + 4, y + 3, 9, ramp=RUST)
    for x in (5, 40, 86, 121):
        c.bolt(x, 6, rise=1.5, stuff=WORN)
    c.mottle(281, cell=8, low=0.3, high=0.84)
    # The bottom rail, its hasp and a padlock nobody has the key to.
    c.bevel(8, 117, 112, 9, ramp=STEEL, step=3, rise=1, stuff=GALVANISED, light=2, dark=-2)
    c.rect(8, 126, 112, 2, ramp=TAR, step=0, rise=-2, stuff=VOID)
    for x in range(8, 120):
        for t in range(int(lattice(282, x // 3, 0) * 5)):
            c.set(x, 125 - t, ramp=RUST, step=2 if lattice(283, x, t) < 0.4 else 1, stuff=RUSTED)
    c.rect(60, 107, 11, 16, shade=-2)
    c.bevel(60, 104, 8, 11, ramp=STEEL, step=4, rise=1.5, stuff=WORN)
    c.rect(63, 106, 2, 6, ramp=TAR, step=0, rise=0, stuff=VOID)
    c.disc(64, 113, 4, inner=2.6, ramp=STEEL, step=5, rise=2, stuff=WORN)
    c.bevel(60, 113, 8, 8, ramp=HAZARD, step=2, rise=2, stuff=PAINT, light=1, dark=-1)
    c.rect(63, 116, 2, 3, ramp=TAR, step=0)
    # A notice pasted on and half torn away.
    c.stamp(92, 87, ["##############", "##############", "##############", "##############",
                     "##############", "#############.", "#############.", "###########...",
                     "########......", "#####........."], ramp=PALE, step=1, stuff=PAPER)
    for y, width in ((89, 9), (91, 6), (93, 8)):
        c.rect(94, y, width, 1, ramp=TAR, step=4)
    return c


BOARDS = ((0, 15, 3), (15, 18, 2), (33, 13, 3), (46, 18, 3))      # (left, width, step)
KNOTS = ((7, 17, 2.4), (25, 50, 3.0), (39, 7, 1.9), (56, 34, 2.7))


def boards():
    """Upright boards off an old stall: long grain, knots, split ends and nails."""
    c = Canvas("wood_shopfront_boards", 64, 64, WOOD, 3, stuff=TIMBER)
    for left, width, base in BOARDS:
        for x in range(left, left + width):
            for y in range(64):
                # The grain bows round a knot instead of running through it.
                bow = 0.0
                for kx, ky, radius in KNOTS:
                    if left <= kx < left + width:
                        dy = abs((y - ky + 32) % 64 - 32)
                        side = 1 if x >= kx else -1
                        bow -= side * max(0.0, radius * 1.4 - dy * 0.42)
                line = int((x + bow) * 2 + 0.5) // 2 + left * 5
                at = (y + int(lattice(291, line, 9) * 64)) % 64
                a, b = lattice(291, line, at // 16), lattice(291, line, (at // 16 + 1) % 4)
                v = a + (b - a) * (at % 16) / 16.0
                step = base + (1 if v > 0.68 else -1 if v < 0.3 else 0)
                if v < 0.17:
                    c.set(x, y, step=base - 2, rise=-0.5)
                else:
                    c.set(x, y, step=step)
    for kx, ky, radius in KNOTS:
        c.disc(kx + 0.5, ky + 0.5, radius, step=2)
        c.disc(kx + 0.5, ky + 0.5, radius - 1.0, step=0, rise=-0.5)
    # An old coat of jade, left only in the shelter of the grain.
    for x, y, v in c.clumps(293, 16):
        if v > 0.66 and c.step[c.index(x, y)] > 1 and lattice(294, x, y // 5) < 0.62:
            c.set(x, y, ramp=JADE, stuff=FADED)
    # Gaps between boards, and butt joints staggered from board to board.
    for (left, width, _), joint in zip(BOARDS, (45, 23, 55, 13)):
        c.rect(left, 0, 1, 64, ramp=WOOD, step=0, rise=-2, stuff=VOID)
        c.rect(left + 1, 0, 1, 64, shade=1)
        c.rect(left + width - 1, 0, 1, 64, shade=-1)
        c.rect(left + 1, joint, width - 1, 1, ramp=WOOD, step=0, rise=-2, stuff=VOID)
        c.rect(left + 1, joint + 1, width - 1, 1, shade=1)
        for x in (left + 3, left + width - 4):
            for y in (joint - 4, joint + 4):
                c.set(x, y, ramp=STEEL, step=5, rise=0.5, stuff=WORN)
                c.set(x + 1, y, ramp=STEEL, step=1, stuff=RUSTED)
                c.set(x, y + 1, ramp=RUST, step=1, stuff=RUSTED)
                c.set(x, y + 2, ramp=RUST, step=0, stuff=RUSTED)
    # A split running up from one joint, and an end broken short.
    c.path([(23, 22), (23, 15), (24, 9)], step=0, rise=-1, stuff=VOID)
    c.stamp(48, 14, ["..####.", "...##..", "...#..."], ramp=WOOD, step=0, rise=-2, stuff=VOID)
    c.mottle(295, cell=16, low=0.32, high=0.8)
    return c


def awning():
    """Heavy canvas slung between seams, mended with whatever cloth came to hand."""
    c = Canvas("cloth_awning_patched", 64, 64, JADE, 3, stuff=CLOTH)
    for y in range(64):
        for x in range(64):
            # Each breadth hangs between its seams, so the folds hang with it.
            u = ((x % 32) + 0.5) / 32.0
            t = ((y - int(20.0 * u * (1.0 - u))) % 32 + 0.5) / 16.0 - 1.0
            fold = 1 if -0.7 < t < -0.25 else -1 if 0.45 < t < 0.85 else -2 if t >= 0.85 else 0
            c.set(x, y, shade=fold, rise=1.6 * (1.0 - t * t), dirt=int(fold == -2))
            if (x + y * 2) % 4 == 0 and lattice(301, x, y) < 0.28:
                c.set(x, y, shade=-1, lift=-0.2)
    # Sun and rain have taken the dye out of the crowns of the folds.
    for x, y, v in c.clumps(302, 16):
        if v > 0.56 and c.step[c.index(x, y)] >= 3:
            c.set(x, y, ramp=ENAMEL)
        elif v < 0.34:
            c.set(x, y, shade=-1, dirt=1)
    for x, y, w, h, ramp, step in ((7, 9, 17, 14, NICOTINE, 3), (40, 35, 18, 16, NICOTINE, 3),
                                   (51, 45, 11, 12, NICOTINE, 2), (15, 47, 11, 9, ENAMEL, 2)):
        for yy in range(y, y + h):
            for xx in range(x, x + w):
                fold = c.step[c.index(xx, yy)] - 3
                weave = -1 if (xx * 2 + yy) % 4 == 0 and lattice(303, xx, yy) < 0.4 else 0
                c.set(xx, yy, ramp=ramp, step=step + max(-1, min(1, fold)) + weave, lift=0.5,
                      stuff=CLOTH)
        c.rect(x, y + h, w + 1, 1, shade=-1)
        c.rect(x + w, y, 1, h, shade=-1)
        # Tacked round by hand in a pale thread.
        for t in range(1, w - 1, 3):
            c.rect(x + t, y + 1, 2, 1, ramp=PALE, step=1)
            c.rect(x + t, y + h - 2, 2, 1, ramp=PALE, step=0)
        for t in range(1, h - 1, 3):
            c.rect(x + 1, y + t, 1, 2, ramp=PALE, step=1)
            c.rect(x + w - 2, y + t, 1, 2, ramp=PALE, step=0)
    for x in (0, 32):
        c.rect(x - 2, 0, 1, 64, shade=1)
        c.rect(x - 1, 0, 1, 64, shade=-2, lift=-0.6)
        c.rect(x, 0, 2, 64, shade=1, lift=0.4)
        for y in range(1, 64, 4):
            c.rect(x + 1, y, 1, 2, ramp=PALE, step=0)
    c.mottle(304, cell=8, low=0.28, high=0.86)
    return c


def condenser():
    """A wall-hung cooler: fan and service cover in a yellowed case, over its bracket."""
    c = Canvas("metal_ac_unit", 64, 64, TAR, 1, tiles="", stuff=VOID)
    c.rect(0, 0, 64, 64, rise=-2)
    c.bevel(0, 0, 64, 52, ramp=ENAMEL, step=4, rise=0, stuff=FADED, light=1, dark=-2)
    c.rect(1, 1, 62, 2, shade=1)
    c.stain(311, 16, 0.5, NICOTINE, (ENAMEL,), shade=1)
    c.mottle(312, cell=8, low=0.34, high=0.78)
    # The fan's mouth, two swept blades, and its wire guard.
    cx, cy = 22, 27
    c.disc(cx, cy, 19.5, ramp=STEEL, step=2, rise=0.5, stuff=GALVANISED)
    c.disc(cx, cy, 18, ramp=TAR, step=0, rise=-2, stuff=VOID)
    for y in range(8, 47):
        for x in range(3, 42):
            u, v = x + 0.5 - cx, y + 0.5 - cy
            d = math.sqrt(u * u + v * v)
            for _ in range(3):
                if 4 < d < 16.5 and u > 0 and -0.2 * u < v < 0.9 * u:
                    c.set(x, y, ramp=STEEL, step=3 if v > 0.55 * u else 2, stuff=GALVANISED, dirt=1)
                    break
                # A third of a turn on.
                u, v = -0.5 * u - 0.866 * v, 0.866 * u - 0.5 * v
    for radius in (7, 10, 13, 16):
        c.disc(cx, cy, radius, inner=radius - 0.95, ramp=STEEL, step=4, rise=0, stuff=GALVANISED)
    for t in range(-18, 18):
        c.set(cx + t, cy, ramp=STEEL, step=5, rise=0.5, stuff=WORN)
        c.set(cx, cy + t, ramp=STEEL, step=5, rise=0.5, stuff=WORN)
    c.disc(cx, cy, 4, ramp=ENAMEL, step=4, rise=0.5, stuff=PAINT)
    c.disc(cx, cy, 4, inner=3, step=2)
    c.rect(cx - 1, cy - 2, 2, 1, shade=1)
    # The service side: a cover with louvres, a maker's plate and the valve block.
    c.rect(43, 2, 1, 49, step=0, rise=-1, stuff=VOID)
    c.rect(44, 2, 1, 49, shade=1)
    for y in range(7, 26, 3):
        c.rect(47, y, 13, 1, ramp=TAR, step=1, rise=-1, stuff=VOID)
        c.rect(47, y + 1, 13, 1, shade=1)
    c.bevel(47, 28, 10, 5, ramp=PALE, step=1, rise=0.5, stuff=PAINT)
    c.rect(49, 30, 4, 1, ramp=TAR, step=3)
    c.rect(58, 29, 2, 3, ramp=VERMILION, step=2, stuff=FADED)
    c.bevel(46, 37, 15, 11, ramp=STEEL, step=2, rise=0.5, stuff=GALVANISED)
    for y in (39, 43):
        c.rect(48, y, 5, 3, ramp=STEEL, step=5, rise=1.5, stuff=WORN)
        c.rect(49, y + 1, 2, 1, step=2)
    for x, y in ((2, 3), (60, 3), (2, 47), (60, 47)):
        c.bolt(x, y, rise=1, stuff=WORN)
    # Water off the case, brown where it stands and rusting at the lip.
    skins = (ENAMEL, NICOTINE)
    for n, (x, y, length, width) in enumerate(((4, 40, 12, 3), (44, 6, 44, 3), (57, 26, 26, 4),
                                               (36, 2, 12, 3), (18, 46, 6, 6))):
        c.run(313 + n * 3, x, y, length, width, over=skins, ramp=NICOTINE, rain=n == 2)
    for x in range(64):
        for t in range(int(lattice(329, x // 2, 0) * 4)):
            c.set(x, 51 - t, ramp=RUST, step=1 + (lattice(330, x, t) < 0.4), stuff=RUSTED)
    # Beneath: shadow, two bracket arms, the lagged pipe and a drain hose.
    for x in (8, 50):
        c.bevel(x, 52, 5, 12, ramp=STEEL, step=3, rise=0, stuff=GALVANISED, light=2, dark=-1)
        c.set(x + 2, 56, ramp=TAR, step=0, stuff=VOID)
        c.bleed(x + 3, 53, 9, ramp=RUST)
    c.rect(0, 52, 64, 1, ramp=TAR, step=0, rise=-2, stuff=VOID)
    c.path([(50, 45), (45, 48), (41, 54), (41, 63)], width=3, ramp=IVORY, step=1, rise=1,
           stuff=CLOTH)
    c.path([(50, 45), (45, 48), (41, 54), (41, 63)], ramp=IVORY, step=2, rise=1.5, stuff=CLOTH)
    c.path([(24, 51), (24, 56), (29, 61), (29, 63)], width=2, ramp=JADE, step=3, rise=1,
           stuff=RUBBER)
    c.tape(40, 56, 5, 3, STEEL, 4, FOIL)
    return c
