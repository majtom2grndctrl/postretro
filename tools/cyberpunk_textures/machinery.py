"""Rooftop plant: corrugated housing, louvred vent, fan grille and pipe wall."""

import math

from .canvas import Canvas, lattice
from .palette import CONCRETE, HAZARD, RUST, STEEL, TAR, TEAL


def hvac():
    c = Canvas("metal_hvac_corrugated", 64, 64, STEEL, 3, spec=110)
    # One rib every 8 texels: (step, rise) across it, lit from the left.
    profile = ((4, 0), (5, 1), (4, 1), (3, 0), (2, -1), (1, -2), (2, -2), (3, -1))
    for y in range(64):
        for x in range(64):
            step, rise = profile[x % 8]
            c.set(x, y, step=step, rise=rise)
    c.mottle(71, cell=16, low=0.27, high=0.76)
    # Flange joining two casing sections, with its gasket shadow.
    for x in range(64):
        c.set(x, 0, step=5, rise=0, spec=150)
        c.rect(x, 1, 1, 6, step=3, rise=1, spec=130)
        c.set(x, 7, step=2, rise=0)
        c.set(x, 8, step=0, rise=-2, spec=10)
        c.set(x, 9, shade=-1)
        c.set(x, 63, step=1, rise=-2, spec=20)
    for x in range(3, 64, 16):
        c.bolt(x, 3, rise=1.5)
    for x, length, width in ((3, 30, 2), (19, 12, 1), (36, 44, 2), (52, 18, 2)):
        c.streak(x, 9, length, ramp=RUST, width=width)
    # Dents and grime pooled at the foot.
    for x in range(64):
        top = 56 - int(lattice(72, x // 4, 0) * 5)
        c.rect(x, top, 1, 63 - top, shade=-1)
        if lattice(73, x // 3, 1) < 0.3:
            c.rect(x, 60, 1, 3, ramp=RUST, step=1)
    c.stamp(42, 27, [".####.", "######", "######", ".####."], shade=-1, lift=-0.5)
    return c


def louver():
    c = Canvas("metal_vent_louver", 64, 64, STEEL, 3, spec=100)
    c.mottle(81, cell=16, low=0.28, high=0.75)
    c.bevel(0, 0, 64, 64, step=4, rise=0, light=2, dark=-2)
    c.rect(6, 6, 52, 52, step=1, rise=-2, spec=20)
    c.rect(5, 5, 54, 1, shade=-2)
    c.rect(5, 5, 1, 54, shade=-2)
    c.rect(5, 58, 54, 1, shade=1)
    c.rect(58, 5, 1, 54, shade=1)
    for top in range(7, 56, 8):
        # Each blade tips out toward its lower edge, over the gap beneath.
        for row, (step, rise, spec) in enumerate(
                ((2, -2, 60), (3, -1.3, 100), (3, -0.7, 100), (4, 0, 130), (6, 0, 180))):
            c.rect(7, top + row, 50, 1, step=step, rise=rise, spec=spec)
        c.rect(7, top + 5, 50, 2, ramp=TAR, step=0, rise=-2, spec=0)
    for x in (31, 32):
        c.rect(x, 6, 1, 52, step=3 if x == 31 else 1, rise=0)
    for x, y in ((2, 2), (60, 2), (2, 59), (60, 59), (31, 2), (31, 59)):
        c.bolt(x, y, rise=1)
    for x, y, length in ((12, 12, 18), (45, 28, 22), (24, 44, 12)):
        c.streak(x, y, length, width=2)
    c.streak(3, 5, 22, ramp=RUST)
    c.streak(61, 30, 19, ramp=RUST)
    for x, y in ((14, 55), (15, 55), (16, 55), (15, 54), (48, 39), (49, 39)):
        c.set(x, y, ramp=RUST, step=3, spec=30)
    return c


def fan():
    c = Canvas("metal_fan_grille", 64, 64, STEEL, 3, tiles="", spec=100)
    c.mottle(91, cell=16, low=0.28, high=0.75)
    c.bevel(0, 0, 64, 64, rise=0, light=2, dark=-2)
    c.disc(32, 32, 29, step=4, rise=1, spec=150)
    c.disc(32, 32, 27, ramp=TAR, step=0, rise=-2, spec=0)
    # Four swept blades behind the guard.
    for y in range(64):
        for x in range(64):
            u, v = x + 0.5 - 32, y + 0.5 - 32
            d = math.sqrt(u * u + v * v)
            if not 6 < d < 24:
                continue
            for turn in range(4):
                if u > 0 and -0.15 * u < v < 0.95 * u:
                    lead = v > 0.6 * u
                    c.set(x, y, ramp=STEEL, step=4 if lead else 3 if v > 0.2 * u else 2,
                          spec=60)
                    break
                u, v = v, -u
    for radius in (11, 18, 25):
        c.disc(32, 32, radius, inner=radius - 1.6, ramp=STEEL, step=5, rise=0, spec=190)
    for t in range(-26, 26):
        for x, y in ((31, 32 + t), (32 + t, 31)):
            c.set(x, y, ramp=STEEL, step=6, rise=0.5, spec=190)
            c.set(x + (1 if x == 31 else 0), y + (1 if y == 31 else 0),
                  ramp=STEEL, step=3, rise=0.5, spec=150)
    c.disc(32, 32, 6.5, ramp=STEEL, step=4, rise=1, spec=180)
    c.disc(32, 32, 3.5, ramp=TEAL, step=3, rise=1, spec=120)
    c.rect(30, 30, 2, 2, shade=2)
    for x in (3, 59):
        for y in (3, 59):
            c.bolt(x, y, rise=1)
    c.rect(3, 29, 2, 7, ramp=HAZARD, step=2)
    c.streak(8, 54, 9, ramp=RUST)
    c.streak(52, 56, 7, ramp=RUST, width=2)
    return c


# Vertical runs as (left, width, ramp, base step).
PIPES = (
    (5, 13, STEEL, 3), (22, 6, RUST, 2), (34, 19, TEAL, 2), (58, 5, TAR, 3),
    (65, 5, TAR, 3), (76, 15, CONCRETE, 3), (97, 8, HAZARD, 1), (111, 12, STEEL, 2),
)


def _cylinder(c, left, width, ramp, base, top, height, swell=0.0, spec=120):
    """A round run seen face on: half a cylinder standing off the backing."""
    for col in range(width):
        t = (col + 0.5) / width * 2.0 - 1.0
        rise = -2.0 + (3.0 + swell) * math.sqrt(1.0 - t * t)
        shade = -1 if t < -0.75 else 1 if t < -0.45 else 2 if t < -0.15 else \
            1 if t < 0.1 else 0 if t < 0.5 else -1 if t < 0.8 else -2
        c.rect(left + col, top, 1, height, ramp=ramp, step=base + shade, rise=rise, spec=spec)


def pipes():
    c = Canvas("metal_pipe_wall", 128, 64, TAR, 2, spec=30)
    for y in range(64):
        for x in range(128):
            c.set(x, y, rise=-2)
    c.mottle(101, cell=16, low=0.33, high=0.72)
    for x in range(128):
        c.set(x, 0, step=4, rise=-1)
        c.set(x, 1, step=0)
    for left, width, ramp, base in PIPES:
        c.rect(left + width, 0, 3, 64, shade=-2)   # shadow cast to the right
        _cylinder(c, left, width, ramp, base, 0, 64)
    c.mottle(102, cell=4, low=0.22, high=0.82)
    # Bolted couplings on the wide runs.
    for left, width, ramp, base, y in ((34, 19, TEAL, 2, 40), (76, 15, CONCRETE, 3, 18),
                                       (111, 12, STEEL, 2, 50)):
        _cylinder(c, left - 2, width + 4, ramp, base, y, 6, swell=0.8)
        c.rect(left - 2, y + 6, width + 4, 1, shade=-2)
        for x in range(left, left + width - 1, 6):
            c.bolt(x, y + 2, rise=1.5)
        c.streak(left + 2, y + 7, 10, ramp=RUST)
    # Saddle clamps on a strut channel.
    for y in (8, 56):
        for left, width, _, _ in PIPES:
            c.rect(left - 2, y, width + 4, 1, ramp=STEEL, step=5, rise=1, spec=170)
            c.rect(left - 2, y + 1, width + 4, 2, ramp=STEEL, step=3, rise=1, spec=150)
            c.rect(left - 2, y + 3, width + 4, 1, ramp=STEEL, step=0, rise=-1, spec=20)
            c.set(left - 2, y + 1, shade=2, rise=1.5)
            c.set(left + width + 1, y + 1, shade=2, rise=1.5)
    # A hand valve on the teal main, and flow marks on the yellow run.
    c.disc(43.5, 25, 8, inner=5.6, ramp=RUST, step=3, rise=1.5, spec=100)
    c.path([(38, 24), (49, 24)], ramp=RUST, step=2, rise=1.2)
    c.path([(43, 19), (43, 30)], ramp=RUST, step=2, rise=1.2)
    c.disc(43.5, 25, 2.5, ramp=RUST, step=4, rise=2, spec=140)
    for y in (22, 27, 32):
        c.rect(97, y, 8, 2, ramp=TAR, step=2)
    for x, y, length in ((9, 12, 30), (80, 30, 20), (118, 12, 26), (24, 34, 17)):
        c.streak(x, y, length)
    c.streak(24, 12, 9, ramp=TAR, width=2)
    return c
