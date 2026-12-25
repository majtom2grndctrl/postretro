"""Walls and trim: parapet, coping, brick, stairwell wall and dark cladding."""

from .canvas import Canvas, lattice
from .palette import BRICK, CONCRETE, RUST, STEEL, TAR, TEAL


def parapet():
    c = Canvas("concrete_parapet", 128, 64, CONCRETE, 4, spec=28)
    c.mottle(11, cell=16, low=0.34, high=0.7)
    c.specks(12, 0.05, -1)
    c.specks(13, 0.025, 1)
    # A repaired patch, slightly proud and newer than the panel round it.
    c.bevel(78, 30, 27, 19, rise=0.5, step=5, light=0, dark=-2)
    c.specks(14, 0.04, -1)
    # Poured panels, 64 wide: a recessed joint with a lit lip beside it.
    for x in (0, 64):
        for y in range(64):
            c.set(x, y, step=1, rise=-2, spec=8)
            c.set(x + 1, y, shade=1)
            c.set(x - 1, y, shade=-1)
    for x in range(128):
        c.set(x, 0, step=1, rise=-2, spec=8)
        c.set(x, 1, shade=2)
        c.set(x, 63, shade=-1)
    # Form-tie holes, two rows to a panel.
    for panel in (0, 64):
        for x in (panel + 10, panel + 52):
            for y in (13, 46):
                c.rect(x, y, 3, 3, step=1, rise=-2)
                c.rect(x, y + 3, 3, 1, shade=2)
                c.set(x + 1, y + 1, step=0)
    # Water runs from the cap joint and from the tie holes.
    for x, length, width in ((7, 30, 3), (23, 14, 2), (38, 44, 2), (47, 9, 1),
                             (70, 20, 2), (92, 27, 4), (109, 38, 2), (120, 12, 2)):
        c.streak(x, 2, length, width=width)
    c.streak(11, 17, 20, ramp=RUST)
    c.streak(117, 50, 11, ramp=RUST)
    # Splash grime along the foot, ragged on top.
    for x in range(128):
        top = 56 - int(lattice(15, x // 5, 0) * 6)
        for y in range(top, 63):
            c.set(x, y, shade=-1)
    # A crack running down from the joint, and a spall showing rusted bar.
    crack = [(30, 2), (31, 9), (28, 14), (29, 21), (34, 26), (33, 33), (36, 37)]
    c.path(crack, shade=-3, rise=-1.5, spec=0)
    c.path([(29, 21), (24, 25), (23, 29)], shade=-2, rise=-1)
    c.stamp(84, 52, ["..#####...", ".########.", "##########",
                     ".#########", "...#####.."], shade=-2, rise=-2)
    c.path([(85, 55), (92, 54)], ramp=RUST, step=3, rise=-1, spec=90)
    c.path([(86, 56), (93, 55)], ramp=RUST, step=1)
    return c


def coping():
    c = Canvas("concrete_coping", 64, 16, CONCRETE, 5, tiles="u", spec=40)
    c.mottle(21, cell=8, low=0.32, high=0.72)
    c.specks(22, 0.06, -1)
    for x in range(64):
        c.set(x, 0, shade=1, rise=-1)
        c.set(x, 1, shade=1)
        c.set(x, 9, shade=1)
        c.set(x, 10, step=4, rise=0)
        c.set(x, 11, step=1, rise=-3, spec=0)   # drip groove
        c.set(x, 12, step=3, rise=-1)
        for y in (13, 14):
            c.set(x, y, shade=-2, rise=-1.5)
        c.set(x, 15, step=1, rise=-2.5)
    for y in range(16):
        c.set(0, y, step=1, rise=-2, spec=0)
        c.set(1, y, shade=1)
        c.set(63, y, shade=-1)
    c.rect(22, 0, 4, 2, shade=-2, rise=-2)   # knocked corner
    c.rect(23, 2, 2, 1, shade=-2, rise=-1)
    c.rect(47, 9, 5, 2, shade=-2, rise=-1.5)
    for x, length in ((9, 4), (31, 3), (44, 4), (57, 2)):
        c.streak(x, 12, length, width=2)
    return c


def brick():
    c = Canvas("concrete_brick_city", 64, 64, CONCRETE, 3, spec=8)
    c.specks(31, 0.18, -1)
    for y in range(64):
        for x in range(64):
            c.set(x, y, rise=-2)
    for course in range(8):
        top = course * 8 + 1
        offset = 0 if course % 2 == 0 else 8
        for n in range(4):
            left = offset + n * 16 + 1
            pick = lattice(32, course, n)
            step = 2 if pick < 0.25 else 4 if pick > 0.8 else 3
            c.bevel(left, top, 15, 7, ramp=BRICK, step=step, rise=0, spec=30)
    c.mottle(33, cell=4, low=0.27, high=0.76, only=BRICK)
    c.specks(34, 0.05, -1, only=BRICK)
    # Spalled and missing corners.
    for x, y, w, h in ((17, 9, 3, 2), (44, 30, 4, 2), (3, 52, 2, 3), (58, 44, 3, 2)):
        c.rect(x, y, w, h, shade=-2, rise=-1)
    # Salt bloom and soot.
    for x, y, rows in (
        (6, 34, ["..#...", ".###..", "#####.", ".#.##."]),
        (38, 57, [".##....", "####.#.", ".######"]),
    ):
        c.stamp(x, y, rows, shade=1)
    c.stamp(24, 2, ["#####..", ".######", "...###."], shade=-1)
    for x, y, length, width in ((12, 0, 26, 3), (33, 16, 30, 2), (51, 40, 34, 4)):
        c.streak(x, y, length, width=width)
    # A conduit run clipped along one course, with its shadow under it.
    c.rect(0, 43, 64, 1, shade=-2)
    c.rect(0, 40, 64, 1, ramp=STEEL, step=4, rise=0.5, spec=130)
    c.rect(0, 41, 64, 1, ramp=STEEL, step=3, rise=1, spec=110)
    c.rect(0, 42, 64, 1, ramp=STEEL, step=1, rise=0, spec=50)
    for x in (14, 46):
        c.bevel(x, 39, 3, 5, ramp=STEEL, step=3, rise=1.5, spec=150)
        c.set(x + 1, 41, shade=2)
        c.streak(x + 1, 44, 7, ramp=RUST)
    return c


def stairwell():
    """Painted concrete up a stair: bare above, a teal dado below a steel rail."""
    c = Canvas("concrete_stairwell_wall", 64, 128, CONCRETE, 5, tiles="u", spec=24)
    c.mottle(41, cell=16, low=0.33, high=0.72)
    c.specks(42, 0.045, -1)
    for x in range(64):
        c.set(x, 0, step=2, rise=-2)
        c.set(x, 1, shade=1)
        c.set(x, 34, step=3, rise=-1)
        c.set(x, 35, shade=1)
    for y in range(72):
        c.set(0, y, shade=-2, rise=-1.5)
        c.set(1, y, shade=1)
    for x, length, width in ((9, 26, 3), (27, 12, 2), (40, 40, 2), (55, 18, 3)):
        c.streak(x, 1, length, width=width)
    # The dado: paint over the same concrete.
    c.rect(0, 74, 64, 46, ramp=TEAL, step=2, spec=80)
    c.mottle(43, cell=8, low=0.24, high=0.78, only=TEAL)
    # Rail strip with brackets.
    c.rect(0, 70, 64, 1, ramp=STEEL, step=6, rise=0.5, spec=180)
    c.rect(0, 71, 64, 2, ramp=STEEL, step=4, rise=1, spec=180)
    c.rect(0, 73, 64, 1, ramp=STEEL, step=1, rise=0, spec=60)
    c.rect(0, 74, 64, 2, shade=-1)
    for x in (14, 46):
        c.bevel(x, 68, 5, 9, ramp=STEEL, step=3, rise=1, spec=150)
        c.bolt(x + 1, 71, rise=1.5)
    # Chipped paint shows the concrete beneath.
    for x, y, rows in (
        (6, 86, ["..##..", ".####.", "######", ".###..", "..#..."]),
        (37, 101, [".###....", "#####...", "########", "..#####.", "....##.."]),
        (54, 80, ["##.", "###", ".##"]),
    ):
        c.stamp(x, y, rows, ramp=CONCRETE, step=4, rise=-0.7, spec=20)
    c.path([(20, 96), (31, 93)], shade=1)
    c.path([(22, 99), (27, 98)], shade=1)
    for x, y, length in ((11, 108, 10), (49, 90, 22), (30, 76, 9)):
        c.streak(x, y, length, width=2)
    # Skirting.
    c.rect(0, 118, 64, 1, ramp=TAR, step=5, rise=0.5, spec=50)
    c.rect(0, 119, 64, 9, ramp=TAR, step=3, rise=0.5, spec=50)
    c.rect(0, 126, 64, 2, shade=-1)
    for x in range(64):
        rise = int(lattice(44, x // 4, 0) * 4)
        c.rect(x, 118 - rise, 1, rise, shade=-1)
    return c


def cladding():
    c = Canvas("metal_cladding_dark", 64, 64, TAR, 3, spec=70)
    c.mottle(51, cell=16, low=0.3, high=0.74)
    for sheet, lap in ((0, 4), (32, 36)):
        # Horizontal lap: the upper sheet's edge stands over the lower one.
        for x in range(sheet + 2, sheet + 31):
            c.set(x, lap - 1, shade=2, rise=1, spec=120)
            c.set(x, lap, step=0, rise=-1, spec=10)
            c.set(x, lap + 1, shade=-1)
        for x in range(sheet + 5, sheet + 30, 8):
            c.set(x, lap - 3, shade=3, rise=1, spec=160)
            c.set(x + 1, lap - 3, shade=1, rise=1, spec=160)
            c.set(x, lap - 2, shade=-1)
            c.set(x + 1, lap - 2, shade=-2)
        # Stiffening crease down the middle of the sheet.
        for y in range(64):
            c.set(sheet + 16, y, shade=1, rise=0.5)
            c.set(sheet + 17, y, shade=-1, rise=-0.5)
    # Standing seams.
    for seam in (0, 32):
        for y in range(64):
            c.set(seam - 1, y, step=4, rise=0.5, spec=140)
            c.set(seam, y, step=5, rise=1, spec=150)
            c.set(seam + 1, y, step=1, rise=0, spec=40)
            c.set(seam + 2, y, step=1, rise=-1, spec=10)
    for x, y, length, width in ((7, 5, 24, 2), (25, 4, 13, 1), (42, 37, 30, 3), (56, 36, 16, 1)):
        c.streak(x, y, length, width=width)
    c.streak(13, 3, 14, ramp=RUST)
    c.streak(53, 35, 19, ramp=RUST)
    return c
