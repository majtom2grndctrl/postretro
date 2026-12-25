"""Single-face fittings: the cable junction panel and the bulkhead door."""

from .canvas import Canvas, lattice
from .palette import (ENAMEL, HAZARD, JADE, NICOTINE, PALE, RUST, STEEL, TAR, VERMILION)
from .stuff import FADED, FOIL, GALVANISED, PAINT, RUBBER, RUSTED, VOID, WORN


def _cable(c, points, ramp, step, width=2):
    """A cable over the plate: its shadow, its body, then a lit upper-left edge."""
    c.path([(x + 1, y + 2) for x, y in points], width=width, shade=-1)
    c.path(points, width=width, ramp=ramp, step=step, rise=0.8, stuff=RUBBER)
    c.path(points, width=1, ramp=ramp, step=step + 1, rise=1, stuff=RUBBER)


def junction():
    c = Canvas("metal_junction_panel", 64, 64, ENAMEL, 2, tiles="", stuff=FADED)
    c.mottle(111, cell=16, low=0.36, high=0.74)
    c.bevel(0, 0, 64, 64, rise=0, light=2, dark=-2)
    for x in (2, 60):
        for y in (2, 59):
            c.bolt(x, y, rise=1, stuff=WORN)
    # Conduit in from above, out below.
    for x in (12, 22):
        c.cylinder(x, 0, 6, 8, STEEL, 3, GALVANISED, sunk=-0.5)
        c.rect(x - 1, 6, 8, 2, ramp=STEEL, step=5, rise=1, stuff=WORN)
    c.cylinder(16, 40, 8, 24, STEEL, 3, GALVANISED, sunk=-0.5)
    c.rect(15, 41, 10, 3, ramp=STEEL, step=4, rise=1.5, stuff=WORN)
    # The box and its hinged cover, edges rubbed through to metal.
    c.rect(9, 9, 30, 34, shade=-2)
    c.bevel(7, 8, 30, 32, ramp=ENAMEL, step=4, rise=1, stuff=PAINT, light=1, dark=-2)
    c.bevel(10, 11, 24, 26, ramp=ENAMEL, step=3, rise=1, stuff=PAINT, light=-1, dark=1)
    c.mottle(112, cell=8, low=0.36, high=0.78, only=ENAMEL)
    for x, y, w, h in ((7, 8, 5, 1), (31, 8, 6, 1), (36, 33, 1, 7), (7, 36, 1, 4)):
        c.rect(x, y, w, h, ramp=STEEL, step=6, stuff=WORN)
    for y in (13, 32):
        c.rect(7, y, 2, 4, ramp=STEEL, step=5, rise=1.5, stuff=WORN)
    c.rect(30, 21, 3, 6, ramp=TAR, step=3, rise=1.5, stuff=RUBBER)
    c.rect(30, 21, 3, 1, ramp=STEEL, step=5, stuff=WORN)
    # A label plate with an invented mark: a dotted triangle.
    c.rect(14, 15, 13, 11, ramp=HAZARD, step=3, stuff=FADED)
    c.stencil(16, 17, ["....#....", "...#.#...", "..#.#.#..", ".#.....#.", "#########"],
              114, TAR, 1, FADED, wear=0.06)
    c.rect(14, 29, 13, 1, ramp=TAR, step=2)
    c.rect(14, 31, 9, 1, ramp=TAR, step=2)
    c.bleed(15, 26, 10, ramp=RUST)
    # Terminal strip, seated in a shallow recess.
    c.rect(41, 5, 18, 28, shade=-2, rise=-1)
    c.bevel(43, 7, 14, 24, ramp=TAR, step=2, rise=0.5, stuff=RUBBER, light=2, dark=-1)
    for n in range(4):
        c.rect(46, 10 + n * 5, 8, 3, ramp=STEEL, step=5, rise=1, stuff=WORN)
        c.set(47, 11 + n * 5, step=1, rise=0.5)
        c.set(52, 11 + n * 5, step=1, rise=0.5)
    # Loose runs from the strip to the box and down off the panel.
    _cable(c, [(43, 11), (40, 11), (37, 14)], JADE, 3)
    _cable(c, [(43, 16), (40, 17), (40, 24), (37, 27)], VERMILION, 1)
    _cable(c, [(56, 21), (59, 24), (59, 40), (52, 47), (52, 63)], TAR, 3, width=3)
    _cable(c, [(56, 26), (56, 37), (47, 46), (47, 63)], JADE, 2)
    _cable(c, [(49, 31), (49, 36), (42, 43), (42, 52), (34, 56), (34, 63)], NICOTINE, 3)
    _cable(c, [(30, 40), (30, 46), (10, 52), (7, 57), (7, 63)], TAR, 3)
    # A tray clip holding the runs, and tape where it did not.
    c.rect(30, 54, 27, 2, ramp=STEEL, step=5, rise=1.5, stuff=WORN)
    c.rect(30, 56, 27, 1, ramp=STEEL, step=1, rise=0, stuff=VOID)
    c.tape(50, 39, 10, 4, TAR, 5, RUBBER, lift=0.2)
    c.tape(6, 47, 11, 3, STEEL, 4, FOIL, lift=0.2)
    for n, (x, y, length) in enumerate(((3, 4, 54), (39, 44, 18), (62, 6, 50))):
        c.run(115 + n * 3, x, y, length, 3, over=(ENAMEL,), rain=n == 0)
    c.bleed(27, 58, 5, ramp=RUST, width=2)
    return c


# The door's stencilled unit code: bar widths, not characters.
BARS = (3, 1, 1, 2, 3, 1, 2, 1)


def door():
    c = Canvas("metal_door_bulkhead", 64, 128, STEEL, 2, tiles="", stuff=GALVANISED)
    # Frame.
    c.bevel(0, 0, 64, 128, step=3, rise=1, light=2, dark=-2)
    c.mottle(126, cell=8, low=0.36, high=0.8)
    c.rect(6, 6, 52, 122, ramp=TAR, step=0, rise=-2, stuff=VOID)
    for y in (3, 30, 62, 94, 122):
        c.bolt(2, y, rise=1.5, stuff=WORN)
        c.bolt(60, y, rise=1.5, stuff=WORN)
    for x in (18, 44):
        c.bolt(x, 2, rise=1.5, stuff=WORN)
    # Leaf: jade over an older grey-green coat.
    c.bevel(8, 8, 48, 120, ramp=JADE, step=2, rise=0, stuff=PAINT, light=2, dark=-1)
    c.mottle(121, cell=8, low=0.34, high=0.77, only=JADE)
    c.stain(127, 16, 0.6, ENAMEL, (JADE,), shade=-1)
    # Raised stiffening panels.
    c.bevel(13, 24, 38, 36, rise=1, light=2, dark=-2)
    c.bevel(13, 76, 38, 32, rise=1, light=2, dark=-2)
    # One warning band, scuffed down to the coat beneath.
    for y in range(12, 20):
        for x in range(11, 53):
            if lattice(128, x // 2, y // 2) < 0.16:
                continue
            yellow = (x + y) % 12 < 6
            c.set(x, y, ramp=HAZARD if yellow else TAR, step=3 if yellow else 2,
                  rise=0, stuff=FADED)
    # Stencilled mark: a diamond split down the middle, over a bar code.
    for row in range(19):
        half = 10 - abs(row - 9)
        for x in range(32 - half, 32 + half):
            edge = x in (32 - half, 33 - half, 30 + half, 31 + half)
            if (edge or abs(x - 31.5) < 4 - abs(row - 9)) and x not in (31, 32) \
                    and lattice(129, x, row) > 0.14:
                c.set(x, 29 + row, ramp=PALE, step=2, stuff=FADED)
    x = 19
    for n, width in enumerate(BARS):
        c.rect(x, 52, width, 4, ramp=PALE, step=1, stuff=FADED)
        x += width + (2 if n % 3 == 2 else 1)
    # Locking wheel, and the dark worn round it by gloves.
    c.disc(32, 68, 11, shade=-1, dirt=1)
    c.disc(33, 69, 7, inner=1, shade=-2)
    c.disc(32, 67.5, 7.5, inner=5, ramp=STEEL, step=5, rise=1, stuff=WORN)
    c.rect(26, 67, 12, 2, ramp=STEEL, step=4, rise=0.8, stuff=WORN)
    c.rect(31, 61, 2, 14, ramp=STEEL, step=4, rise=0.8, stuff=WORN)
    c.disc(32, 68, 2.5, ramp=STEEL, step=6, rise=1, stuff=WORN)
    # An inspection plate, punched by four different visits.
    c.bevel(17, 81, 13, 10, ramp=STEEL, step=5, rise=1.5, stuff=WORN)
    for x, y in ((19, 83), (22, 83), (25, 83), (19, 86)):
        c.rect(x, y, 2, 2, ramp=TAR, step=1, rise=1)
    c.rect(19, 89, 8, 1, shade=-2)
    # A strip of tape over the latch side, never taken off.
    c.tape(46, 84, 4, 15, TAR, 5, RUBBER, lift=0.2)
    # Hinges on the left, latch keeper on the right.
    for y in (24, 64, 98):
        c.bevel(4, y, 9, 8, ramp=STEEL, step=4, rise=1, stuff=GALVANISED)
        c.rect(6, y, 1, 8, step=1, rise=0)
        c.bolt(9, y + 2, rise=1.5, stuff=WORN)
    c.bevel(49, 64, 9, 7, ramp=STEEL, step=4, rise=1, stuff=WORN)
    # Kick plate, dented and bright where boots land.
    c.bevel(11, 111, 42, 13, ramp=STEEL, step=3, rise=0.5, stuff=GALVANISED)
    for x, y, v in c.clumps(130, 8):
        if 11 < x < 52 and 111 < y < 123:
            if v > 0.6:
                c.set(x, y, shade=1, stuff=WORN)
            elif v < 0.36:
                c.set(x, y, shade=-1, dirt=1)
    for n, (x, y, length, width) in enumerate(((17, 21, 40, 4), (43, 21, 38, 3), (27, 92, 18, 3),
                                               (53, 28, 60, 3))):
        c.run(131 + n * 3, x, y, length, width, over=(JADE, ENAMEL, PALE), rain=n % 2 == 0)
    c.path([(33, 98), (41, 95), (44, 95)], ramp=ENAMEL, step=4)
    # Rust rising from the sill and weeping from the hinges.
    for x in range(8, 56):
        height = int(lattice(122, x // 3, 0) * 5) + (2 if lattice(123, x, 1) < 0.4 else 0)
        for y in range(128 - height, 128):
            if lattice(124, x, y) < 0.8:
                c.set(x, y, ramp=RUST, step=1 if lattice(125, x, y) < 0.6 else 2, stuff=RUSTED)
    for y in (32, 72, 106):
        c.bleed(10, y, 10, ramp=RUST)
    return c
