"""Floors: the roof membrane, dry and wet, and the grated walkway."""

from .canvas import Canvas, lattice
from .palette import RUST, STEEL, TAR

# Standing water as (centre x, centre y, half width, half height) in texels.
PUDDLES = (
    (30, 46, 25, 13), (46, 54, 17, 10), (98, 100, 22, 15), (84, 112, 14, 9),
    (108, 20, 14, 8), (8, 112, 13, 7), (70, 8, 9, 5),
)


def _membrane(name, smooth=None):
    """Rolled roofing: 32-texel strips, each lapping the one below."""
    c = Canvas(name, 128, 128, TAR, 3, spec=26, smooth=smooth)
    c.mottle(61, cell=16, low=0.33, high=0.72)
    c.specks(62, 0.06, 1)
    c.specks(63, 0.04, -1)
    joints = (20, 86, 48, 112)
    for strip, joint in enumerate(joints):
        top = strip * 32
        for x in range(128):
            c.set(x, top - 2, shade=1, rise=0.5)
            c.set(x, top - 1, step=5, rise=1, spec=50)
            c.set(x, top, step=0, rise=-1, spec=0)
            c.set(x, top + 1, step=2, rise=0)
        for y in range(top + 1, top + 30):
            c.set(joint, y, step=4, rise=0.8, spec=45)
            c.set(joint + 1, y, step=1, rise=-0.5, spec=0)
        # Sealant dabs along the lap.
        for x in range(128):
            if lattice(64, x // 6, strip) < 0.22:
                c.set(x, top + 1, step=0)
                c.set(x, top + 2, step=1)
    # Torched-on patches with a bead of black sealant round them.
    for x, y, w, h in ((56, 39, 26, 19), (10, 71, 18, 21), (96, 58, 19, 13)):
        c.rect(x - 1, y - 1, w + 2, h + 2, step=0, rise=0.5, spec=90)
        c.bevel(x, y, w, h, step=4, rise=1, spec=26, light=1, dark=-1)
        c.specks(65 + x, 0.05, -1)
    # A vent stack's flashing ring, and a few dropped washers.
    c.disc(40, 80, 7, step=2, rise=1, spec=90)
    c.disc(40, 80, 7, inner=5.5, step=5)
    c.disc(40, 80, 3.2, step=0, rise=2, spec=40)
    for x, y in ((74, 76), (22, 20), (119, 90)):
        c.set(x, y, ramp=STEEL, step=5, rise=0.5, spec=200)
        c.set(x + 1, y, ramp=STEEL, step=3, rise=0.5, spec=200)
    return c


def roof():
    return _membrane("concrete_roof_membrane")


def _puddle_depth(c, x, y):
    """Positive inside standing water; small and negative in its damp margin."""
    best = -100.0
    for cx, cy, rx, ry in PUDDLES:
        dx = abs((x - cx + 64) % 128 - 64) / rx
        dy = abs((y - cy + 64) % 128 - 64) / ry
        best = max(best, (1.0 - (dx * dx + dy * dy)) * min(rx, ry))
    return best + (c._noise(66, x, y, 8) - 0.5) * 7.0 + (c._noise(67, x, y, 4) - 0.5) * 2.0


def roof_wet():
    """The same roof with standing water. Only the water is glossy enough to reflect."""
    c = _membrane("concrete_roof_membrane_wet", smooth=30)
    for y in range(128):
        for x in range(128):
            depth = _puddle_depth(c, x, y)
            i = c.index(x, y)
            if depth > 0.0:
                # Water darkens one step (two where deep) and lies flat.
                shade = -2 if depth > 4.0 else -1
                c.set(x, y, shade=shade, rise=0, spec=190, smooth=214)
                c.step[i] = max(1, min(3, c.step[i]))
            elif depth > -2.5:
                c.set(x, y, spec=90, smooth=70)
                c.step[i] = min(3, c.step[i])
    return c


def walkway():
    """Open grating: bearing bars every 8 texels, cross bars every 16."""
    c = Canvas("grate_walkway", 64, 64, TAR, 0, spec=10)
    for y in range(64):
        for x in range(64):
            c.set(x, y, rise=-3)
    # A joist and a cable run far below, seen through the slots.
    for x in range(64):
        c.set(x, 23, step=2)
        c.set(x, 24, step=1)
        c.set(x, 55, ramp=RUST, step=0)
    for bar in range(0, 64, 8):
        for y in range(64):
            c.set(bar, y, ramp=STEEL, step=5, rise=0, spec=170)
            c.set(bar + 1, y, ramp=STEEL, step=3, rise=0, spec=150)
            c.set(bar + 2, y, ramp=STEEL, step=2, rise=-1, spec=80)
            c.set(bar + 3, y, shade=1 if c.ramp[c.index(bar + 3, y)] is TAR else 0)
    for bar in range(0, 64, 16):
        for x in range(64):
            c.set(x, bar, ramp=STEEL, step=5, rise=0, spec=170)
            c.set(x, bar + 1, ramp=STEEL, step=4, rise=0, spec=150)
            c.set(x, bar + 2, ramp=STEEL, step=2, rise=-1, spec=80)
        for x in range(0, 64, 8):
            c.set(x, bar, step=6, spec=220)
            c.set(x + 1, bar + 1, step=2)
    # Boot wear polishes some bars; rust takes others.
    for x, y, length in ((8, 20, 9), (24, 36, 8), (32, 4, 10), (48, 50, 11)):
        for t in range(length):
            c.set(x, y + t, ramp=STEEL, step=6, spec=235)
    for x, y, w, h in ((40, 17, 2, 13), (16, 48, 9, 2), (56, 6, 2, 8), (2, 32, 5, 2)):
        for yy in range(y, y + h):
            for xx in range(x, x + w):
                if c.ramp[c.index(xx, yy)] is STEEL and lattice(68, xx, yy) < 0.7:
                    c.set(xx, yy, ramp=RUST, step=3 if lattice(69, xx, yy) < 0.5 else 2, spec=40)
    return c
