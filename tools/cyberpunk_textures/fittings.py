"""Single-face fittings: the cable junction panel and the bulkhead door."""

from .canvas import Canvas, lattice
from .palette import HAZARD, PALE, RUST, STEEL, TAR, TEAL


def _cable(c, points, ramp, step, width=2):
    """A cable over the plate: its shadow, its body, then a lit upper-left edge."""
    c.path([(x + 1, y + 2) for x, y in points], width=width, shade=-1)
    c.path(points, width=width, ramp=ramp, step=step, rise=0.8, spec=60)
    c.path(points, width=1, ramp=ramp, step=step + 2, rise=1, spec=90)


def junction():
    c = Canvas("metal_junction_panel", 64, 64, STEEL, 2, tiles="", spec=90)
    c.mottle(111, cell=16, low=0.28, high=0.74)
    c.bevel(0, 0, 64, 64, rise=0, light=2, dark=-2)
    for x in (2, 60):
        for y in (2, 59):
            c.bolt(x, y, rise=1)
    # Conduit in from above, out below.
    for x in (12, 22):
        _cylinder_run(c, x, 0, 6, 8)
        c.rect(x - 1, 6, 8, 2, ramp=STEEL, step=5, rise=1, spec=180)
    _cylinder_run(c, 16, 40, 8, 24)
    c.rect(15, 41, 10, 3, ramp=STEEL, step=4, rise=1.5, spec=180)
    # The box and its hinged cover.
    c.rect(9, 9, 30, 34, shade=-2)
    c.bevel(7, 8, 30, 32, step=4, rise=1, spec=110, light=2, dark=-2)
    c.bevel(10, 11, 24, 26, step=3, rise=1, light=-1, dark=1)
    for y in (13, 32):
        c.rect(7, y, 2, 4, step=6, rise=1.5, spec=200)
    c.rect(30, 21, 3, 6, ramp=TAR, step=3, rise=1.5, spec=120)
    c.rect(30, 21, 3, 1, shade=2)
    # A label plate with an invented mark: a dotted triangle.
    c.rect(14, 15, 13, 11, ramp=HAZARD, step=3, spec=60)
    c.stamp(16, 17, ["....#....", "...#.#...", "..#.#.#..", ".#.....#.",
                     "#########"], ramp=TAR, step=1)
    c.rect(14, 29, 13, 1, step=1)
    c.rect(14, 31, 9, 1, step=1)
    c.streak(15, 26, 10, ramp=RUST)
    # Terminal strip, seated in a shallow recess.
    c.rect(41, 5, 18, 28, shade=-2, rise=-1)
    c.bevel(43, 7, 14, 24, ramp=TAR, step=2, rise=0.5, spec=50, light=2, dark=-1)
    for n in range(4):
        c.rect(46, 10 + n * 5, 8, 3, ramp=STEEL, step=5, rise=1, spec=200)
        c.set(47, 11 + n * 5, step=1, rise=0.5)
        c.set(52, 11 + n * 5, step=1, rise=0.5)
    # Loose runs from the strip to the box and down off the panel.
    _cable(c, [(43, 11), (40, 11), (37, 14)], TEAL, 2)
    _cable(c, [(43, 16), (40, 17), (40, 24), (37, 27)], RUST, 2)
    _cable(c, [(56, 21), (59, 24), (59, 40), (52, 47), (52, 63)], TAR, 3, width=3)
    _cable(c, [(56, 26), (56, 37), (47, 46), (47, 63)], TEAL, 1)
    _cable(c, [(49, 31), (49, 36), (42, 43), (42, 52), (34, 56), (34, 63)], RUST, 1)
    _cable(c, [(30, 40), (30, 46), (10, 52), (7, 57), (7, 63)], TAR, 3)
    # A tray clip holding the runs.
    c.rect(30, 54, 27, 2, ramp=STEEL, step=5, rise=1.5, spec=190)
    c.rect(30, 56, 27, 1, ramp=STEEL, step=1, rise=0, spec=30)
    c.streak(3, 8, 24, width=2)
    c.streak(39, 44, 8, ramp=RUST)
    return c


def _cylinder_run(c, left, top, width, height):
    for col in range(width):
        t = (col + 0.5) / width
        step = 5 if 0.2 < t < 0.4 else 4 if t < 0.65 else 2 if t < 0.85 else 1
        rise = 1.0 if 0.2 < t < 0.8 else 0.0
        c.rect(left + col, top, 1, height, ramp=STEEL, step=step, rise=rise, spec=150)


# The door's stencilled unit code: bar widths, not characters.
BARS = (3, 1, 1, 2, 3, 1, 2, 1)


def door():
    c = Canvas("metal_door_bulkhead", 64, 128, STEEL, 2, tiles="", spec=100)
    # Frame.
    c.bevel(0, 0, 64, 128, step=3, rise=1, light=2, dark=-2, spec=110)
    c.rect(6, 6, 52, 122, ramp=TAR, step=0, rise=-2, spec=0)
    for y in (3, 30, 62, 94, 122):
        c.bolt(2, y, rise=1.5)
        c.bolt(60, y, rise=1.5)
    for x in (18, 44):
        c.bolt(x, 2, rise=1.5)
    # Leaf.
    c.bevel(8, 8, 48, 120, ramp=TEAL, step=2, rise=0, spec=90, light=2, dark=-1)
    c.mottle(121, cell=8, low=0.24, high=0.77, only=TEAL)
    # Hazard bands.
    for top in (12, 108):
        for y in range(top, top + 11):
            for x in range(11, 53):
                yellow = (x + y) % 12 < 6
                c.set(x, y, ramp=HAZARD if yellow else TAR, step=3 if yellow else 2,
                      rise=0, spec=80)
        c.rect(11, top - 1, 42, 1, shade=-2, rise=-1)
        c.rect(11, top + 11, 42, 1, shade=2)
    # Raised stiffening panels.
    c.bevel(13, 28, 38, 32, rise=1, light=2, dark=-2)
    c.bevel(13, 76, 38, 26, rise=1, light=2, dark=-2)
    # Stencilled mark: a diamond split down the middle, over a bar code.
    for row in range(19):
        half = 10 - abs(row - 9)
        for x in range(32 - half, 32 + half):
            edge = x in (32 - half, 33 - half, 30 + half, 31 + half)
            if (edge or abs(x - 31.5) < 4 - abs(row - 9)) and x not in (31, 32):
                c.set(x, 33 + row, ramp=PALE, step=2)
    x = 19
    for n, width in enumerate(BARS):
        c.rect(x, 54, width, 4, ramp=PALE, step=1)
        x += width + (2 if n % 3 == 2 else 1)
    # Locking wheel.
    c.disc(33, 69, 7, inner=1, shade=-2)
    c.disc(32, 67.5, 7.5, inner=5, ramp=STEEL, step=5, rise=1, spec=210)
    c.rect(26, 67, 12, 2, ramp=STEEL, step=4, rise=0.8, spec=190)
    c.rect(31, 61, 2, 14, ramp=STEEL, step=4, rise=0.8, spec=190)
    c.disc(32, 68, 2.5, ramp=STEEL, step=6, rise=1, spec=230)
    # Hinges on the left, latch keeper on the right.
    for y in (24, 64, 98):
        c.bevel(4, y, 9, 8, ramp=STEEL, step=4, rise=1, spec=170)
        c.rect(6, y, 1, 8, step=1, rise=0)
        c.bolt(9, y + 2, rise=1.5)
    c.bevel(49, 64, 9, 7, ramp=STEEL, step=4, rise=1, spec=170)
    # Scratches, chips and rust rising from the sill.
    for x, y, length in ((17, 33, 16), (45, 78, 20), (27, 84, 9), (41, 44, 12)):
        c.streak(x, y, length)
    c.path([(16, 93), (24, 90), (27, 90)], shade=2)
    for x in range(9, 55):
        height = int(lattice(122, x // 3, 0) * 7) + (2 if lattice(123, x, 1) < 0.4 else 0)
        for y in range(127 - height, 127):
            if lattice(124, x, y) < 0.75:
                c.set(x, y, ramp=RUST, step=2 if lattice(125, x, y) < 0.6 else 3, spec=30)
    c.streak(12, 36, 18, ramp=RUST)
    c.streak(50, 71, 22, ramp=RUST)
    return c
