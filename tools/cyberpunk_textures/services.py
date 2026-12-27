"""Services run over old walls: pipes, cable tray, ceiling runs and meters."""

import math

from .canvas import Canvas, lattice
from .palette import (CONCRETE, DAMP, ENAMEL, HAZARD, JADE, NICOTINE, PALE, RUST, STEEL, TAR,
                      VERMILION)
from .stuff import (CLOTH, FADED, FOIL, GALVANISED, PAINT, RUBBER, RUSTED, STONE, VOID, WORN)

# The jade main, set back from its neighbours so that its valve stands clear of it:
# metal rises two texels at most, and the wheel is already there.
MAIN = 42
MAIN_PROUD = 0.0

# Vertical runs as (left, width, ramp, base step, stuff).
PIPES = (
    (4, 14, NICOTINE, 4, CLOTH), (22, 5, JADE, 2, PAINT), (30, 7, STEEL, 4, WORN),
    (MAIN, 18, JADE, 2, PAINT), (64, 4, TAR, 3, RUBBER), (69, 4, TAR, 3, RUBBER),
    (77, 15, ENAMEL, 3, FADED), (97, 6, RUST, 1, RUSTED), (107, 5, STEEL, 3, GALVANISED),
    (115, 9, TAR, 3, FADED),
)


def pipes():
    c = Canvas("metal_pipe_wall", 128, 64, TAR, 2)
    c.rect(0, 0, 128, 64, rise=-2)
    c.mottle(101, cell=16, low=0.33, high=0.72)
    for left, width, ramp, base, stuff in PIPES:
        c.rect(left + width, 0, 3, 64, shade=-2)   # shadow cast to the right
        c.cylinder(left, 0, width, 64, ramp, base, stuff,
                   proud=MAIN_PROUD if left == MAIN else 1.0)
    c.mottle(102, cell=8, low=0.3, high=0.86)
    # Lagging: bandage wound over the hot run, slipping in one place.
    for y in range(0, 64, 8):
        for col in range(14):
            c.set(4 + col, y + col // 4, shade=-2, lift=-0.4)
            c.set(4 + col, y + col // 4 + 1, shade=1)
    c.stamp(6, 26, ["..######..", ".########.", "##########", ".#######.."], ramp=STEEL,
            step=3, rise=-0.5, stuff=GALVANISED)
    # Bolted couplings on the wide runs.
    for left, width, ramp, base, stuff, y in ((MAIN, 18, JADE, 2, PAINT, 40),
                                              (77, 15, ENAMEL, 3, FADED, 18),
                                              (115, 9, TAR, 3, FADED, 50)):
        c.cylinder(left - 2, y, width + 4, 6, ramp, base, stuff,
                   proud=0.8 if left == MAIN else 1.8)
        c.rect(left - 2, y + 6, width + 4, 1, shade=-2)
        for x in range(left, left + width - 1, 6):
            c.bolt(x, y + 2, rise=1.5, stuff=WORN)
        c.bleed(left + 2, y + 7, 10, ramp=RUST)
    # A threaded joint on the bright run.
    c.cylinder(29, 30, 9, 5, STEEL, 3, GALVANISED, proud=1.5)
    c.rect(29, 32, 9, 1, shade=-1)
    # Saddle clamps on a strut channel.
    for y in (8, 56):
        for left, width, *_ in PIPES:
            c.rect(left - 1, y, width + 2, 1, ramp=STEEL, step=5, rise=1, stuff=WORN)
            c.rect(left - 1, y + 1, width + 2, 2, ramp=STEEL, step=3, rise=1, stuff=GALVANISED)
            c.rect(left - 1, y + 3, width + 2, 1, ramp=STEEL, step=0, rise=-1, stuff=VOID)
    # A hand valve on the jade main: the one bright thing on the wall.
    c.disc(51.5, 26, 8, inner=5.6, ramp=VERMILION, step=2, rise=2, stuff=PAINT)
    c.path([(46, 25), (57, 25)], ramp=VERMILION, step=1, rise=1.2, stuff=PAINT)
    c.path([(51, 20), (51, 31)], ramp=VERMILION, step=1, rise=1.2, stuff=PAINT)
    c.disc(51.5, 26, 2.5, ramp=STEEL, step=4, rise=2, stuff=WORN)
    # Contents bands, and tape round a weeping joint.
    for y in (34, 38):
        c.rect(77, y, 15, 2, ramp=HAZARD, stuff=FADED)
    c.tape(96, 24, 8, 9, TAR, 4, RUBBER, lift=0.2)
    c.tape(41, 50, 20, 4, STEEL, 4, FOIL, lift=0.0)
    skins = (NICOTINE, JADE, ENAMEL, TAR, HAZARD)
    for n, (x, y, length, width) in enumerate(((10, 12, 44, 5), (55, 12, 28, 3), (83, 26, 30, 4),
                                               (119, 12, 38, 3))):
        c.run(103 + n * 3, x, y, length, width, over=skins, rain=n % 2 == 1)
    return c


# Horizontal runs in the tray, oldest first, as (top, height, ramp, step, sag at mid span).
CABLES = (
    (8, 3, NICOTINE, 3, 3), (16, 3, JADE, 3, 3), (3, 5, TAR, 5, 1), (10, 6, TAR, 4, 1),
    (18, 5, TAR, 5, 1), (24, 4, STEEL, 3, 0), (14, 2, HAZARD, 2, 4),
)


def cable_tray():
    """A tray carrying one more generation of cable than it was built for."""
    c = Canvas("metal_cable_tray", 128, 32, TAR, 1, tiles="u", stuff=VOID)
    c.rect(0, 0, 128, 32, rise=-2)
    # Slots in the tray's back, where cable leaves any gap.
    for x in range(4, 128, 16):
        c.rect(x, 3, 8, 26, ramp=TAR, step=0)
    # Later cable lies over earlier, and each wanders on its way.
    for order, (top, height, ramp, step, droop) in enumerate(CABLES):
        for x in range(128):
            t = (x % 32 + 0.5) / 32.0
            slack = 0.6 + lattice(181, order, x // 32) * 0.7
            sag = int(4.0 * droop * slack * t * (1.0 - t) + 0.5)
            for row in range(height):
                across = (row + 0.5) / height * 2.0 - 1.0
                shade = 0 if row == 0 else 1 if row == 1 else -3 if row == height - 1 else -1
                c.set(x, top + sag + row, ramp=ramp, step=step + shade,
                      rise=-1.0 + 1.8 * math.sqrt(1.0 - across * across), stuff=RUBBER)
            c.set(x, top + sag + height, step=0)
    # Dust settled along the top of the bundle.
    for x, y, v in c.clumps(183, 8):
        if y < 9 and v > 0.6 and c.rise[c.index(x, y)] > -1.5:
            c.set(x, y, ramp=NICOTINE, step=2, dirt=2)
    # Ties, and tape flags marking whose cable is whose.
    for x in (32, 64, 96, 128):
        c.rect(x, 3, 1, 25, ramp=PALE, step=0, rise=1, stuff=RUBBER)
        c.rect(x + 1, 3, 1, 25, shade=-2)
    for x, y, ramp, step in ((20, 13, HAZARD, 3), (47, 18, PALE, 2), (76, 5, VERMILION, 2),
                             (82, 19, PALE, 2), (113, 12, JADE, 4)):
        c.bevel(x, y, 6, 4, ramp=ramp, step=step, rise=1, stuff=PAINT)
        c.rect(x + 1, y + 2, 3, 1, ramp=TAR, step=2)
    # Splice boxes, one of them only taped.
    c.bevel(52, 8, 11, 8, ramp=ENAMEL, step=4, rise=1.5, stuff=PAINT)
    c.rect(54, 11, 7, 1, shade=-2)
    c.set(54, 9, shade=2, stuff=WORN)
    c.set(60, 14, shade=2, stuff=WORN)
    c.tape(8, 17, 13, 6, TAR, 5, RUBBER, lift=0.3)
    c.tape(102, 7, 9, 4, STEEL, 4, FOIL, lift=0.3)
    # Tray lips, screwed through.
    for y in (0, 29):
        c.rect(0, y, 128, 1, ramp=STEEL, step=5, rise=1, stuff=WORN)
        c.rect(0, y + 1, 128, 1, ramp=STEEL, step=3, rise=1, stuff=GALVANISED)
        c.rect(0, y + 2, 128, 1, ramp=STEEL if y else TAR, step=0, rise=-1, stuff=VOID)
        for x in range(10, 128, 32):
            c.rect(x, y, 2, 2, ramp=TAR, step=1, rise=0, stuff=VOID)
        for x in (24, 71, 105):
            c.rect(x, y, 5, 2, ramp=RUST, step=2, stuff=RUSTED)
    return c


def ceiling():
    """A stained soffit with conduit clipped across it. The image's top is a joint."""
    c = Canvas("concrete_ceiling_services", 128, 64, CONCRETE, 3)
    c.mottle(191, cell=16, low=0.34, high=0.72)
    c.specks(192, 0.05, -1)
    # Board marks left by the shuttering.
    for y in (24, 40, 56):
        for x in range(128):
            if lattice(193, x // 4, y) < 0.7:
                c.set(x, y, shade=-1, rise=-0.5)
    # Leaks: nested tide marks spreading from the joint.
    for cx, cy, rx, ry in ((34, 58, 30, 17), (98, 22, 21, 13)):
        for y in range(64):
            for x in range(128):
                dx = abs((x - cx + 64) % 128 - 64) / rx
                dy = abs((y - cy + 32) % 64 - 32) / ry
                d = math.sqrt(dx * dx + dy * dy) + (c._noise(194, x, y, 8) - 0.5) * 0.7
                if d < 0.5:
                    c.set(x, y, ramp=DAMP, shade=-1, rain=True)
                elif d < 0.62 or 0.88 < d < 1.0:
                    c.set(x, y, ramp=NICOTINE, shade=-1, dirt=1)
                elif d < 0.88:
                    c.set(x, y, ramp=NICOTINE)
    # Cover lost over one bar.
    c.stamp(57, 33, ["...#######....", ".############.", "##############", "..##########.."],
            ramp=CONCRETE, step=1, rise=-2, stuff=STONE)
    c.path([(57, 35), (70, 35)], ramp=RUST, step=3, rise=-1, stuff=RUSTED)
    # Conduit and one fat cable, with the shadow they throw.
    for top, height, ramp, step, stuff in ((11, 3, STEEL, 3, GALVANISED), (15, 3, ENAMEL, 3, PAINT),
                                           (44, 5, TAR, 3, RUBBER)):
        c.rect(0, top + height, 128, 2, shade=-2)
        for row in range(height):
            shade = 2 if row == 0 else 0 if row < height - 1 else -2
            c.rect(0, top + row, 128, 1, ramp=ramp, step=step + shade,
                   rise=1 if 0 < row < height - 1 else 0.5, stuff=stuff)
    for x in (12, 76):
        c.bevel(x, 9, 4, 11, ramp=STEEL, step=3, rise=1.5, stuff=GALVANISED)
        c.bevel(x + 24, 42, 4, 9, ramp=STEEL, step=3, rise=1.5, stuff=GALVANISED)
    # A round junction box, its lid taped on.
    c.disc(52, 16, 7.5, step=0)
    c.disc(51.5, 15, 7, ramp=ENAMEL, step=3, rise=1.5, stuff=PAINT)
    c.disc(51.5, 15, 7, inner=5.7, ramp=ENAMEL, step=4)
    c.tape(43, 14, 17, 3, TAR, 5, RUBBER, lift=0.0)
    c.bleed(102, 18, 8, ramp=RUST, width=2)
    c.rect(0, 0, 128, 1, step=0, rise=-2, stuff=VOID)
    return c


def _meter(c, x, y, ramp, reading):
    """A sealed meter: painted case, glass dial, tag."""
    c.rect(x + 2, y + 2, 17, 23, shade=-2)
    c.bevel(x, y, 17, 23, ramp=ramp, step=3, rise=1, stuff=PAINT, light=1, dark=-2)
    c.rect(x + 2, y + 2, 1, 1, ramp=STEEL, step=6, stuff=WORN)
    c.rect(x + 14, y + 2, 1, 1, ramp=STEEL, step=6, stuff=WORN)
    c.disc(x + 8.5, y + 9.5, 6, ramp=STEEL, step=4, rise=1.5, stuff=WORN)
    c.disc(x + 8.5, y + 9.5, 4.8, ramp=PALE, step=1, rise=1, stuff=PAINT)
    c.rect(x + 5, y + 6, 4, 1, shade=1)
    c.path([(x + 8, y + 9), (x + 8 + reading[0], y + 9 + reading[1])], ramp=TAR, step=1)
    # The register: five drums, never a readable digit.
    c.rect(x + 3, y + 17, 11, 3, ramp=TAR, step=1, rise=0.5, stuff=RUBBER)
    for n in range(5):
        c.set(x + 4 + n * 2, y + 18, ramp=PALE, step=1 + (n * 3 + reading[0]) % 2)


def meters():
    """Four meters and a main switch crowded onto one board."""
    c = Canvas("metal_meter_bank", 64, 64, NICOTINE, 2, tiles="", stuff=FADED)
    c.bevel(0, 0, 64, 64, light=1, dark=-2)
    c.mottle(201, cell=16, low=0.36, high=0.74)
    for x, y in ((2, 2), (60, 2), (2, 59), (60, 59)):
        c.bolt(x, y, rise=1, stuff=WORN)
    # Holes where older boxes hung.
    for x, y in ((41, 15), (41, 45), (19, 33)):
        c.rect(x, y, 2, 2, ramp=TAR, step=0, rise=-2, stuff=VOID)
        c.rect(x, y + 2, 2, 1, shade=1)
    # Tails looped between the cases, drawn first so the cases cover them.
    for points, ramp, step in (
        ([(12, 27), (12, 35), (30, 38), (30, 45)], TAR, 3),
        ([(32, 27), (32, 33), (18, 36), (11, 41)], TAR, 4),
        ([(51, 24), (51, 40), (47, 46), (47, 63)], TAR, 3),
        ([(56, 24), (56, 44), (53, 50), (53, 63)], JADE, 2),
        ([(8, 0), (8, 6)], TAR, 3), ([(29, 0), (29, 6)], TAR, 3), ([(51, 0), (51, 8)], TAR, 4),
    ):
        c.path([(x + 1, y + 2) for x, y in points], width=2, shade=-1)
        c.path(points, width=2, ramp=ramp, step=step, rise=0.8, stuff=RUBBER)
        c.path(points, ramp=ramp, step=step + 1, rise=1, stuff=RUBBER)
    _meter(c, 3, 4, ENAMEL, (2, -3))
    _meter(c, 23, 5, ENAMEL, (-3, 1))
    _meter(c, 2, 36, JADE, (3, 2))
    _meter(c, 22, 38, ENAMEL, (-2, -3))
    # The main switch, its lever worn to metal.
    c.rect(46, 9, 15, 19, shade=-2)
    c.bevel(44, 7, 15, 19, ramp=TAR, step=3, rise=1, stuff=PAINT)
    c.rect(50, 10, 3, 12, step=0, rise=-1, stuff=VOID)
    c.rect(48, 11, 7, 3, ramp=VERMILION, step=2, rise=2, stuff=PAINT)
    c.rect(48, 11, 7, 1, ramp=STEEL, step=5, rise=2, stuff=WORN)
    # Inspection tags, one hanging by its last corner.
    c.bevel(42, 31, 8, 6, ramp=HAZARD, step=3, rise=1, stuff=FADED)
    c.rect(43, 33, 5, 1, ramp=TAR, step=2)
    c.rect(43, 35, 3, 1, ramp=TAR, step=2)
    c.stamp(22, 31, [".##...", "#####.", "######", ".#####", "...##."], ramp=PALE, step=1,
            rise=0.5, stuff=CLOTH)
    c.tape(40, 50, 22, 4, STEEL, 4, FOIL, lift=0.0)
    for n, (x, y, length) in enumerate(((20, 1, 62), (42, 2, 40), (61, 6, 50))):
        c.run(202 + n * 3, x, y, length, 3, over=(NICOTINE, ENAMEL, JADE), rain=n == 1)
    c.bleed(10, 27, 8, ramp=RUST, width=2)
    c.bleed(36, 28, 6, ramp=RUST)
    c.rect(42, 58, 20, 1, ramp=STEEL, step=3, rise=1, stuff=GALVANISED)
    c.rect(42, 59, 20, 1, ramp=STEEL, step=1, rise=0, stuff=VOID)
    # The board and all it carries sit a texel back, so the lever stands two clear.
    c.set_back(1)
    c.rect(48, 11, 7, 3, rise=2)
    return c
