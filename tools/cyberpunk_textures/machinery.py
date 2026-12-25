"""Rooftop plant: corrugated housing, lagged duct, louvred vent and fan grille."""

import math

from .canvas import Canvas, lattice
from .palette import ENAMEL, HAZARD, NICOTINE, PALE, RUST, STEEL, TAR, VERMILION
from .stuff import CLOTH, FADED, FOIL, GALVANISED, PAINT, RUBBER, VOID, WORN

METAL = (STEEL, ENAMEL, TAR)


def hvac():
    c = Canvas("metal_hvac_corrugated", 64, 64, STEEL, 3, stuff=GALVANISED)
    # One rib every 8 texels: (step, rise) across it, lit from the left.
    profile = ((4, 0), (5, 1), (4, 1), (3, 0), (2, -1), (1, -2), (2, -2), (3, -1))
    for x in range(64):
        step, rise = profile[x % 8]
        c.rect(x, 0, 1, 64, step=step, rise=rise)
    c.mottle(71, cell=16, low=0.36, high=0.74)
    c.mottle(74, cell=4, low=0.2, high=0.86)
    # Soot and algae climbing from the foot.
    for x, y, v in c.clumps(72, 8):
        if y > 40 and v * 30 > 62 - y:
            c.set(x, y, shade=-1, dirt=1)
        if y > 52 and v * 16 > 62 - y:
            c.set(x, y, ramp=ENAMEL, dirt=1)
    # Flange joining two casing sections, with its gasket shadow.
    c.rect(0, 0, 64, 1, ramp=STEEL, step=5, rise=0, stuff=WORN)
    c.rect(0, 1, 64, 6, ramp=STEEL, step=3, rise=1, stuff=GALVANISED)
    c.rect(0, 7, 64, 1, step=2, rise=0)
    c.rect(0, 8, 64, 1, step=0, rise=-2, stuff=VOID)
    c.rect(0, 9, 64, 1, shade=-1)
    c.rect(0, 63, 64, 1, step=1, rise=-2, stuff=VOID)
    for x in range(3, 64, 16):
        c.bolt(x, 3, rise=1.5, stuff=WORN)
    for n, (x, length, width) in enumerate(((4, 50, 5), (20, 24, 3), (37, 54, 6), (53, 30, 4))):
        c.run(76 + n * 3, x, 9, length, width, over=METAL, rain=n != 1)
    c.bleed(4, 9, 16, ramp=RUST, width=2)
    c.bleed(37, 9, 24, ramp=RUST, width=2)
    # A perished rib, patched with two strips of foil tape.
    c.tape(21, 34, 16, 4, STEEL, 5, FOIL, lift=0.0)
    c.tape(23, 39, 13, 3, STEEL, 4, FOIL, lift=0.0)
    return c


def duct():
    """Lagged duct: painted canvas over padding, strapped, taped and sprayed."""
    c = Canvas("metal_duct_lagged", 128, 64, ENAMEL, 3, stuff=CLOTH)
    # The padding swells between straps.
    for x in range(128):
        t = (x % 32 + 0.5) / 16.0 - 1.0
        c.rect(x, 0, 1, 64, rise=1.2 * (1.0 - t * t),
               shade=1 if -0.75 < t < -0.2 else -1 if t > 0.7 else 0)
    # Canvas weave, wrinkles pulling at each strap, and old damp.
    for y in range(0, 64, 2):
        for x in range(y % 4 // 2, 128, 2):
            if lattice(171, x, y) < 0.14:
                c.set(x, y, shade=-1)
    for n in range(40):
        x, y = int(lattice(172, n, 0) * 4) * 32, int(lattice(173, n, 0) * 64)
        reach = 3 + int(lattice(174, n, 0) * 7)
        side = 1 if n % 2 else -1
        c.path([(x + side * 3, y), (x + side * (3 + reach), y + n % 3 - 1)], shade=-1, lift=-0.3)
    c.mottle(175, cell=16, low=0.36, high=0.7)
    c.stain(177, 32, 0.62, NICOTINE, (ENAMEL,), shade=1)
    # The long lap where the canvas was glued shut.
    c.rect(0, 46, 128, 1, shade=1)
    c.rect(0, 47, 128, 1, step=1, lift=-1)
    # Straps with their buckles.
    for n, x in enumerate(range(0, 128, 32)):
        c.rect(x - 2, 0, 1, 64, shade=-1, rise=-0.5)
        c.rect(x - 1, 0, 1, 64, ramp=STEEL, step=5, rise=0, stuff=WORN)
        c.rect(x, 0, 1, 64, ramp=STEEL, step=4, rise=0, stuff=GALVANISED)
        c.rect(x + 1, 0, 1, 64, ramp=STEEL, step=3, rise=0, stuff=GALVANISED)
        c.rect(x + 2, 0, 1, 64, step=1, rise=-0.5)
        y = (9, 37, 21, 52)[n]
        c.bevel(x - 3, y, 6, 6, ramp=STEEL, step=4, rise=1, stuff=GALVANISED)
        c.rect(x - 1, y + 2, 2, 2, step=1)
        if n in (1, 2):
            c.bleed(x - 1, y + 6, 9, ramp=RUST, width=2)
    # Repairs: foil where the canvas split, cloth tape over an older one.
    c.tape(40, 12, 5, 26, STEEL, 5, FOIL, lift=0.3)
    c.tape(37, 33, 15, 5, STEEL, 4, FOIL, lift=0.5)
    c.tape(101, 40, 18, 5, TAR, 4, RUBBER, lift=0.3)
    # Contents marks: flow chevrons and two bands.
    c.stencil(71, 11, ["##...##...", ".##...##..", "..##...##.", ".##...##..", "##...##..."],
              178, TAR, 2, FADED, wear=0.1, scale=2)
    c.rect(72, 25, 6, 3, ramp=VERMILION, step=2, stuff=FADED)
    c.rect(80, 25, 6, 3, ramp=VERMILION, step=1, stuff=FADED)
    # A slit where the padding shows.
    c.path([(108, 14), (112, 22), (111, 30)], step=0, rise=-1, stuff=VOID)
    c.path([(109, 15), (113, 22), (112, 29)], ramp=NICOTINE, step=5, stuff=CLOTH)
    for n, (x, length, width) in enumerate(((16, 60, 6), (59, 40, 4), (90, 64, 7), (121, 30, 4))):
        c.run(179 + n * 3, x, 0, length, width, over=(ENAMEL, NICOTINE), rain=n % 2 == 0)
    return c


def louver():
    c = Canvas("metal_vent_louver", 64, 64, ENAMEL, 3, stuff=FADED)
    c.bevel(0, 0, 64, 64, step=3, rise=0, light=2, dark=-2)
    c.mottle(81, cell=16, low=0.36, high=0.76)
    c.rect(6, 6, 52, 52, ramp=TAR, step=1, rise=-2, stuff=VOID)
    c.rect(5, 5, 54, 1, shade=-2)
    c.rect(5, 5, 1, 54, shade=-2)
    c.rect(5, 58, 54, 1, shade=1)
    c.rect(58, 5, 1, 54, shade=1)
    for n, top in enumerate(range(7, 56, 8)):
        # Each blade tips out toward its lower edge, over the gap beneath.
        for row, (step, rise) in enumerate(((1, -2), (2, -1.3), (3, -0.7), (4, 0))):
            c.rect(7, top + row, 50, 1, ramp=ENAMEL, step=step, rise=rise, stuff=FADED)
        c.rect(7, top + 4, 50, 1, ramp=STEEL, step=5, rise=0, stuff=WORN)
        c.rect(7, top + 5, 50, 2, ramp=TAR, step=0, rise=-2, stuff=VOID)
        if n == 4:                              # one blade knocked down on its left
            c.rect(7, top + 4, 14, 1, ramp=ENAMEL, step=2, rise=-1, stuff=FADED)
            c.rect(7, top + 5, 12, 1, ramp=STEEL, step=4, rise=-0.5, stuff=GALVANISED)
        # Dust lies on every blade, thickest in the middle.
        for x in range(8, 57):
            if lattice(82, x // 2, n) * 24 > abs(x - 32) - 4:
                c.set(x, top + 2, ramp=NICOTINE, step=2, dirt=2)
                c.set(x, top + 1, shade=-1, dirt=1)
    c.rect(31, 6, 1, 52, ramp=STEEL, step=4, rise=0, stuff=GALVANISED)
    c.rect(32, 6, 1, 52, ramp=STEEL, step=1, rise=0, stuff=GALVANISED)
    for x, y in ((2, 2), (60, 2), (2, 59), (60, 59), (31, 2), (31, 59)):
        c.bolt(x, y, rise=1, stuff=WORN)
    # Soot breathed out over the lower frame.
    for x, y, v in c.clumps(83, 8):
        if y > 57 and v > 0.3 and c.is_on(x, y, (ENAMEL,)):
            c.set(x, y, shade=-1, dirt=1)
    for n, (x, y, length) in enumerate(((12, 12, 40), (45, 20, 36), (24, 36, 20))):
        c.run(84 + n * 3, x, y, length, 4, over=METAL, rain=n == 1)
    c.bleed(3, 5, 12, ramp=RUST)
    c.bleed(61, 5, 20, ramp=RUST)
    return c


def fan():
    c = Canvas("metal_fan_grille", 64, 64, ENAMEL, 3, tiles="", stuff=FADED)
    c.bevel(0, 0, 64, 64, rise=0, light=2, dark=-2)
    c.mottle(91, cell=16, low=0.34, high=0.75)
    # Grease thrown out in a halo round the mouth.
    for x, y, v in c.clumps(92, 8):
        d = math.sqrt((x - 31.5) ** 2 + (y - 31.5) ** 2)
        if 28 < d < 29 + v * 11:
            c.set(x, y, shade=-1, dirt=1, ramp=NICOTINE if v > 0.6 else None)
    c.disc(32, 32, 29, ramp=STEEL, step=4, rise=1, stuff=GALVANISED)
    c.disc(32, 32, 27, ramp=TAR, step=0, rise=-2, stuff=VOID)
    # Four swept blades behind the guard.
    for y in range(64):
        for x in range(64):
            u, v = x + 0.5 - 32, y + 0.5 - 32
            d = math.sqrt(u * u + v * v)
            if not 6 < d < 24:
                continue
            for _ in range(4):
                if u > 0 and -0.15 * u < v < 0.95 * u:
                    lead = v > 0.6 * u
                    c.set(x, y, ramp=STEEL, step=3 if lead else 2 if v > 0.2 * u else 1,
                          stuff=GALVANISED, dirt=1)
                    break
                u, v = v, -u
    for radius in (11, 18, 25):
        c.disc(32, 32, radius, inner=radius - 1.6, ramp=STEEL, step=5, rise=0, stuff=WORN)
    for t in range(-26, 26):
        for x, y in ((31, 32 + t), (32 + t, 31)):
            c.set(x, y, ramp=STEEL, step=6, rise=0.5, stuff=WORN)
            c.set(x + (1 if x == 31 else 0), y + (1 if y == 31 else 0),
                  ramp=STEEL, step=3, rise=0.5, stuff=GALVANISED)
    c.disc(32, 32, 6.5, ramp=STEEL, step=4, rise=1, stuff=GALVANISED)
    c.disc(32, 32, 3.5, ramp=TAR, step=3, rise=1, stuff=RUBBER)
    c.rect(30, 30, 2, 2, shade=2)
    # A rag of lint caught in the lower guard.
    c.stamp(38, 49, ["..##..", "#####.", ".#####", "..#.##", "....#."], ramp=NICOTINE,
            step=3, stuff=CLOTH)
    for x in (3, 59):
        for y in (3, 59):
            c.bolt(x, y, rise=1, stuff=WORN)
    c.rect(3, 29, 2, 7, ramp=HAZARD, step=2, stuff=PAINT)
    c.bevel(46, 57, 11, 5, ramp=PALE, step=1, stuff=PAINT)   # maker's plate, unreadable
    c.rect(48, 59, 3, 1, ramp=TAR, step=2)
    c.rect(52, 59, 3, 1, ramp=TAR, step=2)
    for n, (x, y, length) in enumerate(((8, 8, 30), (20, 59, 5), (57, 14, 34))):
        c.run(94 + n * 3, x, y, length, 3, over=(ENAMEL, NICOTINE), rain=n == 2)
    c.bleed(3, 5, 14, ramp=RUST)
    c.bleed(60, 5, 8, ramp=RUST)
    return c
