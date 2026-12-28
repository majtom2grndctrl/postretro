"""Floors: roof membrane and quay paving, each dry and wet, corridor and walkway."""

from .canvas import Canvas, lattice
from .palette import CONCRETE, DAMP, JADE, NICOTINE, RUST, STEEL, TAR
from .stuff import FOIL, GALVANISED, MEMBRANE, RUBBER, RUSTED, STONE, VOID, WATER, WAXED, WORN

# Standing water as (centre x, centre y, half width, half height) in texels. The
# dry roof wears the same shapes as the rings their silt left.
ROOF_PUDDLES = (
    (30, 46, 27, 12), (54, 56, 22, 9), (98, 100, 24, 14), (80, 113, 17, 8),
    (112, 22, 15, 9), (8, 112, 14, 7), (70, 10, 13, 5),
)
CORRIDOR_PUDDLES = ((28, 88, 22, 12), (52, 98, 20, 8), (104, 28, 17, 13), (92, 44, 12, 9))
QUAY_PUDDLES = ((36, 40, 24, 12), (56, 52, 17, 8), (108, 74, 19, 13), (92, 16, 14, 7),
                (12, 86, 13, 6))


def _depth_field(c, puddles, seed):
    """Per texel: positive inside standing water, small and negative in its margin."""
    field = []
    for y in range(c.height):
        for x in range(c.width):
            best = -100.0
            for cx, cy, rx, ry in puddles:
                dx = abs((x - cx + 64) % 128 - 64) / rx
                dy = abs((y - cy + 64) % 128 - 64) / ry
                best = max(best, (1.0 - (dx * dx + dy * dy)) * min(rx, ry))
            field.append(best + (c._noise(seed, x, y, 8) - 0.5) * 8.0
                         + (c._noise(seed + 1, x, y, 4) - 0.5) * 2.0)
    return field


def _flood(c, field, over, drop):
    """Lie water flat over the drawn floor and damp its margin."""
    for i, depth in enumerate(field):
        x, y = i % c.width, i // c.width
        if depth > 0.0:
            # The floor shows through, darker and flatter the deeper it lies.
            step = max(0, min(len(over) - 1, c.step[i]) - drop)
            c.set(x, y, ramp=over, step=step if depth < 5.0 else (step + 1) // 2, rise=0,
                  stuff=WATER)
        elif depth > -3.0:
            c.set(x, y, shade=-1, rain=True)


def _membrane(name, wet):
    """Rolled roofing: 32-texel strips, each lapping the one below.

    Nothing stands above the true surface, where feet and props rest.
    """
    c = Canvas(name, 128, 128, TAR, 4, stuff=MEMBRANE, reflects=wet)
    c.mottle(61, cell=16, low=0.36, high=0.7)
    c.stain(68, 32, 0.5, DAMP, (TAR,), shade=-2)
    c.specks(62, 0.08, 1)
    c.specks(63, 0.05, -1)
    joints = (20, 86, 48, 112)
    for strip, joint in enumerate(joints):
        top = strip * 32
        for x in range(128):
            c.set(x, top - 1, ramp=TAR, step=5)
            c.set(x, top, step=1, rise=-0.5, stuff=VOID)
            c.set(x, top + 1, shade=-1)
        for y in range(top + 1, top + 31):
            c.set(joint, y, shade=1)
            c.set(joint + 1, y, step=2, rise=-0.5)
        # Sealant mopped along the lap.
        for x in range(128):
            reach = int(lattice(64, x // 5, strip) * 6) - 2
            for t in range(max(0, reach)):
                c.set(x, top + 1 + t, ramp=TAR, step=1, rise=0, stuff=RUBBER)
    # One torched-on patch in a bead of sealant, and a taped split.
    c.rect(9, 70, 22, 19, ramp=TAR, step=1, stuff=RUBBER)
    c.bevel(10, 71, 20, 17, ramp=TAR, step=4, stuff=MEMBRANE)
    c.specks(75, 0.05, -1)
    c.tape(58, 73, 27, 4, STEEL, 4, FOIL)
    for x, y in ((74, 41), (22, 20), (119, 90)):    # dropped washers
        c.set(x, y, ramp=STEEL, step=6, stuff=WORN)
        c.set(x + 1, y, ramp=STEEL, step=3, stuff=WORN)
    field = _depth_field(c, ROOF_PUDDLES, 66)
    if wet:
        _flood(c, field, TAR, 2)
        return c
    for i, depth in enumerate(field):
        x, y = i % 128, i // 128
        if c.is_on(x, y, (TAR, DAMP)):
            if 0.0 < depth <= 1.6 and c._noise(69, x, y, 8) > 0.45:
                c.set(x, y, ramp=NICOTINE, step=3 if depth > 0.8 else 2, dirt=1)
            elif depth > 0.0:
                c.set(x, y, shade=-1, dirt=1)
    return c


def roof():
    return _membrane("concrete_roof_membrane", wet=False)


def roof_wet():
    """The same roof with standing water. Only the water is glossy enough to reflect."""
    return _membrane("concrete_roof_membrane_wet", wet=True)


def corridor():
    """Chequered floor tile, waxed once, worn grey down the middle and leaked on."""
    c = Canvas("concrete_floor_corridor", 128, 128, CONCRETE, 1, reflects=True)
    for row in range(8):
        for col in range(8):
            x, y = col * 16, row * 16
            pale = (row + col) % 2 == 0
            pick = lattice(161, col, row)
            c.rect(x, y, 16, 16, step=1, rise=-1, stuff=STONE)
            c.rect(x + 1, y + 1, 15, 15, ramp=NICOTINE if pale else JADE,
                   step=(3 if pale else 2) + (pick > 0.85) - (pick < 0.12), rise=0, stuff=WAXED)
            c.rect(x + 1, y + 1, 15, 1, shade=1)
            c.rect(x + 1, y + 2, 1, 14, shade=1)
    c.specks(162, 0.1, -1)
    c.specks(163, 0.06, 1)
    # Wax survives only in clumps, away from feet.
    for x, y, v in c.clumps(164, 16):
        if c.rise[c.index(x, y)] < 0:
            continue
        if v < 0.62:
            c.set(x, y, stuff=STONE, shade=-1 if v < 0.36 else 0)
            if v < 0.3:
                c.set(x, y, ramp=DAMP)
    # Broken corners, and one tile replaced with bare screed.
    for x, y, rows in ((17, 17, ["#####", "####.", "##...", "#...."]),
                       (75, 108, ["....#", "..###", "#####"]), (108, 81, ["###", "##.", "#.."])):
        c.stamp(x, y, rows, ramp=CONCRETE, step=2, rise=-1, stuff=STONE)
    c.rect(65, 65, 15, 15, ramp=CONCRETE, step=3, stuff=STONE)
    c.specks(165, 0.05, -1, only=CONCRETE)
    c.path([(33, 40), (39, 36), (47, 37)], shade=-2, rise=-1)
    # Trolley scuffs.
    for points in ([(4, 60), (30, 54), (62, 57)], [(66, 12), (90, 6)]):
        c.path(points, shade=-1, dirt=1)
    _flood(c, _depth_field(c, CORRIDOR_PUDDLES, 166), DAMP, 2)
    return c


# Quay stones: the length of each along its course, and where the course begins.
QUAY_COURSES = (
    (0, (34, 27, 38, 29)), (17, (29, 24, 31, 44)), (6, (40, 26, 33, 29)), (24, (27, 38, 25, 38)),
    (11, (36, 30, 23, 39)), (29, (25, 41, 32, 30)), (3, (31, 35, 37, 25)),
)
QUAY_TOP = 6      # the first course's joint, so that no joint lies on the wrap
DRAIN_TOP = QUAY_TOP + 113


def _paving(name, wet):
    """Worn quay stones in seven courses, then a covered drain down the joint.

    Nothing stands above the true surface, where feet and props rest.
    """
    c = Canvas(name, 128, 128, TAR, 2, stuff=VOID, reflects=wet)
    c.rect(0, 0, 128, 128, rise=-2)
    top = QUAY_TOP
    for row, (start, lengths) in enumerate(QUAY_COURSES):
        height = 17 if row % 3 else 15
        left = start
        for n, length in enumerate(lengths):
            pick = lattice(211, row, n)
            ramp = NICOTINE if pick > 0.88 else DAMP if pick > 0.36 else CONCRETE
            step = 2 + (lattice(212, row, n) > 0.5)
            c.rect(left + 1, top + 1, length - 1, height - 1, ramp=ramp, step=step, rise=0,
                   stuff=STONE)
            # The arris is rubbed round: lit above, dark below, and gone at the corners.
            for x in range(left + 2, left + length - 1):
                c.set(x, top + 1, shade=1)
                c.set(x, top + height - 1, shade=-1)
            for x in (left + 1, left + length - 1):
                for y in (top + 1, top + height - 1):
                    c.set(x, y, ramp=TAR, step=2, rise=-1)
            # Tooled strokes that feet have not yet worn away.
            for t in range(3):
                if lattice(213, row * 4 + n, t) < 0.5:
                    x = left + 5 + int(lattice(214, row * 4 + n, t) * (length - 14))
                    c.path([(x, top + 5 + t * 4), (x + 4, top + 4 + t * 4)], shade=-1)
            left += length
        top += height
    stones = (CONCRETE, DAMP, NICOTINE)
    for x, y, v in c.clumps(215, 16):
        if c.is_on(x, y, stones):
            if v < 0.36:
                c.set(x, y, shade=-1, dirt=1)
            elif v > 0.74:
                c.set(x, y, shade=1)
        elif v > 0.52 and lattice(216, x, y) < 0.7:   # moss where nobody treads
            c.set(x, y, ramp=JADE, step=1 if v < 0.62 else 2)
    for ramp in stones:
        c.specks(217, 0.07, -1, only=ramp)
        c.specks(218, 0.05, 1, only=ramp)
    # Broken corners, one split stone, and one mended with mortar.
    for x, y, rows in ((60, 21, ["#####", "####.", "##...", "#...."]),
                       (28, 84, ["....#", "..###", "#####"]), (104, 53, ["###.", "####", ".###"])):
        c.stamp(x, y, rows, ramp=CONCRETE, step=2, rise=-1, stuff=STONE)
    c.path([(86, 86), (90, 90), (89, 95), (93, 101)], shade=-2, rise=-1)
    c.stamp(70, 72, ["..#######..", ".##########", "###########", ".########.."], ramp=CONCRETE,
            step=3, rise=0, stuff=STONE)
    # The drain: cast covers in a steel angle, slotted, a lifting eye in each.
    c.rect(0, DRAIN_TOP, 128, 14, ramp=TAR, step=0, rise=-2, stuff=VOID)
    c.rect(0, DRAIN_TOP + 1, 128, 12, ramp=STEEL, step=2, rise=0, stuff=RUSTED)
    c.rect(0, DRAIN_TOP + 1, 128, 1, step=4, stuff=GALVANISED)
    c.rect(0, DRAIN_TOP + 12, 128, 1, step=1)
    for cover in range(4):
        left = cover * 32 + 9
        c.rect(left, DRAIN_TOP + 2, 1, 10, ramp=TAR, step=0, rise=-1, stuff=VOID)
        c.rect(left + 1, DRAIN_TOP + 2, 1, 10, step=3)
        for slot in range(5):
            x = left + 4 + slot * 5
            if (cover, slot) == (2, 3):           # silted shut
                c.rect(x, DRAIN_TOP + 4, 2, 6, ramp=NICOTINE, step=2, rise=-0.5, stuff=STONE)
                continue
            c.rect(x, DRAIN_TOP + 4, 2, 6, ramp=TAR, step=0, rise=-3, stuff=VOID)
            c.rect(x, DRAIN_TOP + 10, 2, 1, step=4)
        c.rect(left + 28, DRAIN_TOP + 6, 2, 2, ramp=TAR, step=0, rise=-1, stuff=VOID)
    for x, y, v in c.clumps(219, 8):
        if c.is_on(x, y, (STEEL,)):
            if v < 0.3:
                c.set(x, y, ramp=RUST, step=0 if v < 0.24 else 1, stuff=RUSTED)
            elif v > 0.68:
                c.set(x, y, shade=1, stuff=WORN if v > 0.76 else None)
    field = _depth_field(c, QUAY_PUDDLES, 222)
    if wet:
        _flood(c, field, DAMP, 2)
        return c
    for i, depth in enumerate(field):
        x, y = i % 128, i // 128
        if c.is_on(x, y, stones) and depth > 0.0:
            edge = depth <= 1.5 and c._noise(223, x, y, 8) > 0.4
            c.set(x, y, ramp=NICOTINE if edge else None, shade=0 if edge else -1, dirt=1)
    return c


def quay():
    return _paving("concrete_paving_quay", wet=False)


def quay_wet():
    """The same paving after rain. Only the water is glossy enough to reflect."""
    return _paving("concrete_paving_quay_wet", wet=True)


def walkway():
    """Open grating: bearing bars every 8 texels, cross bars every 16."""
    c = Canvas("grate_walkway", 64, 64, TAR, 0, stuff=VOID)
    c.rect(0, 0, 64, 64, rise=-3)
    # A joist and a cable run far below, seen through the slots.
    c.rect(0, 23, 64, 1, step=2)
    c.rect(0, 24, 64, 1, step=1)
    c.rect(0, 55, 64, 1, ramp=JADE, step=0)
    for bar in range(0, 64, 8):
        c.rect(bar, 0, 1, 64, ramp=STEEL, step=5, rise=0, stuff=GALVANISED)
        c.rect(bar + 1, 0, 1, 64, ramp=STEEL, step=3, rise=0, stuff=GALVANISED)
        c.rect(bar + 2, 0, 1, 64, ramp=STEEL, step=1, rise=-1, stuff=GALVANISED)
    for bar in range(0, 64, 16):
        c.rect(0, bar, 64, 1, ramp=STEEL, step=5, rise=0, stuff=GALVANISED)
        c.rect(0, bar + 1, 64, 1, ramp=STEEL, step=3, rise=0, stuff=GALVANISED)
        c.rect(0, bar + 2, 64, 1, ramp=STEEL, step=1, rise=-1, stuff=GALVANISED)
        for x in range(0, 64, 8):
            c.set(x, bar, step=6, stuff=WORN)
            c.set(x + 1, bar + 1, step=2)
    # Rust and damp take whole clumps of bar; boots polish others.
    for x, y, v in c.clumps(168, 16):
        if not c.is_on(x, y, (STEEL,)) or c.rise[c.index(x, y)] < 0:
            continue
        if v < 0.32:
            c.set(x, y, ramp=RUST, step=2 if lattice(69, x, y) < 0.6 else 1, stuff=RUSTED)
        elif v < 0.42:
            c.set(x, y, shade=-1, dirt=1)
        elif v > 0.66:
            c.set(x, y, shade=1, stuff=WORN)
    return c
