"""Walls and trim: parapet, coping, brick, stairwell, tile and patched cladding."""

from .canvas import Canvas, lattice
from .palette import (BRICK, CONCRETE, DAMP, ENAMEL, JADE, NICOTINE, PALE, RUST, STEEL, TAR,
                      VERMILION)
from .stuff import (BRICKWORK, FADED, FOIL, GALVANISED, GLAZE, PAINT, RUBBER, RUSTED, STONE,
                    VOID, WORN)

MINERAL = (CONCRETE, DAMP, NICOTINE)


def parapet():
    c = Canvas("concrete_parapet", 128, 64, CONCRETE, 4)
    c.mottle(11, cell=16, low=0.34, high=0.7)
    c.stain(16, 32, 0.62, NICOTINE, (CONCRETE,))
    c.specks(12, 0.05, -1)
    c.specks(13, 0.03, 1)
    # Trowelled repairs, ragged and paler than the panel round them.
    for x, y, rows in (
        (76, 28, ["..########......", ".############...", "###############.",
                  "################", "################", ".###############",
                  ".##############.", "...###########..", "....#######....."]),
        (31, 42, ["..####..", ".######.", "########", "#######.", ".####..."]),
    ):
        c.stamp(x, y + 1, rows, shade=-1)
        c.stamp(x, y, rows, ramp=CONCRETE, step=4, stuff=STONE)
    c.specks(14, 0.07, -1)
    # Poured panels, 64 wide: a recessed joint with a lit lip beside it.
    for x in (0, 64):
        for y in range(64):
            c.set(x, y, step=1, rise=-2, stuff=VOID)
            c.set(x + 1, y, shade=1)
            c.set(x - 1, y, shade=-1)
    for x in range(128):
        c.set(x, 0, step=1, rise=-2, stuff=VOID)
        c.set(x, 1, shade=2)
        c.set(x, 63, shade=-1)
    # Form-tie holes, two rows to a panel, some plugged.
    for n, (x, y) in enumerate((p + dx, y) for p in (0, 64) for dx in (10, 52) for y in (13, 46)):
        c.rect(x, y, 3, 3, step=1, rise=-2)
        c.rect(x, y + 3, 3, 1, shade=2)
        if n in (2, 5):
            c.rect(x, y, 3, 3, ramp=CONCRETE, step=5, rise=0)
    # A sprayed maintenance mark: bars and an arrow, mostly gone.
    c.stencil(41, 22, ["##.#..#.##", "##.#..#.##", "##.#..#.##", "..........",
                       "....##....", "...####...", "..##..##.."], 19, PALE, 0, FADED, wear=0.4)
    # Decades of rain: broad runs from the cap, dark with algae, tobacco at the edge.
    for n, (x, length, width, wet) in enumerate((
            (4, 56, 7, True), (22, 22, 4, False), (56, 61, 5, True), (69, 33, 5, False),
            (98, 60, 9, True), (119, 26, 4, False))):
        c.run(170 + n * 3, x, 1, length, width, over=MINERAL, ramp=DAMP, edge=NICOTINE,
              rain=wet)
    c.run(191, 116, 50, 13, 3, over=MINERAL, ramp=NICOTINE)
    c.bleed(117, 50, 7, ramp=RUST)
    # Algae and splash along the foot, ragged on top.
    for x in range(128):
        top = 55 - int(c._noise(15, x, 0, 8) * 10) - int(lattice(18, x // 2, 0) * 3)
        for y in range(top, 63):
            if c.is_on(x, y, MINERAL):
                c.set(x, y, ramp=DAMP, shade=-1 if y > top + 3 else 0, dirt=1)
    # A hairline crack, and a spall showing rusted bar.
    c.path([(86, 2), (87, 8), (85, 13), (87, 19)], shade=-1, rise=-1)
    c.stamp(83, 45, ["..#####...", ".########.", "##########", ".#########", "...#####.."],
            ramp=CONCRETE, step=2, rise=-2)
    c.path([(84, 48), (91, 47)], ramp=RUST, step=2, rise=-1, stuff=RUSTED)
    c.path([(85, 49), (92, 48)], ramp=RUST, step=0, stuff=RUSTED)
    return c


def coping():
    """A concrete cap over a folded metal drip edge."""
    c = Canvas("concrete_coping", 64, 16, CONCRETE, 5, tiles="u")
    c.mottle(21, cell=8, low=0.36, high=0.76)
    c.stain(23, 16, 0.5, DAMP, (CONCRETE,), shade=-1)
    c.specks(22, 0.08, -1)
    for x in range(64):
        c.set(x, 0, shade=1, rise=-1)
        c.set(x, 8, shade=1)
        c.set(x, 9, step=1, rise=-2, stuff=VOID)
        # The flashing: a lit fold, its face, then the hem and the dark under it.
        c.set(x, 10, ramp=STEEL, step=6, rise=0.5, stuff=WORN)
        c.set(x, 11, ramp=STEEL, step=4, rise=0.5, stuff=GALVANISED)
        c.set(x, 12, ramp=STEEL, step=3, rise=0, stuff=GALVANISED)
        c.set(x, 13, ramp=STEEL, step=5, rise=0.5, stuff=WORN)
        c.set(x, 14, ramp=STEEL, step=1, rise=-1, stuff=VOID)
        c.set(x, 15, ramp=STEEL, step=0, rise=-2, stuff=VOID)
    for y in range(9):
        c.set(0, y, step=1, rise=-2, stuff=VOID)
        c.set(1, y, shade=1)
        c.set(63, y, shade=-1)
    c.rect(22, 0, 4, 2, shade=-2, rise=-2)   # knocked corner
    c.rect(23, 2, 2, 1, shade=-2, rise=-1)
    # A lapped joint in the flashing, and what has dripped through it.
    c.rect(39, 10, 1, 4, step=1, rise=0)
    c.rect(40, 10, 1, 4, shade=1)
    for x, length in ((12, 3), (38, 4), (51, 2)):
        c.bleed(x, 11, length, ramp=RUST, width=2)
    for n, x in enumerate((8, 30, 47)):
        c.run(24 + n * 3, x, 1, 8, 5, over=MINERAL, ramp=DAMP, edge=NICOTINE, rain=True)
    return c


def brick():
    """Tobacco brick under a flaking coat of grey-green paint."""
    c = Canvas("concrete_brick_city", 64, 64, CONCRETE, 2)
    c.specks(31, 0.18, -1)
    c.rect(0, 0, 64, 64, rise=-2)
    for course in range(8):
        top = course * 8 + 1
        offset = 0 if course % 2 == 0 else 8
        for n in range(4):
            left = offset + n * 16 + 1
            pick = lattice(32, course, n)
            step = 1 if pick < 0.25 else 3 if pick > 0.7 else 2
            c.bevel(left, top, 15, 7, ramp=BRICK, step=step, rise=0, stuff=BRICKWORK)
    c.mottle(33, cell=4, low=0.27, high=0.76, only=BRICK)
    # The coat survives in sheets; its torn edge stands a shade over the brick.
    coat = {(x, y) for x, y, v in c.clumps(35, 16) if v < 0.62}
    for x, y in coat:
        i = c.index(x, y)
        joint = c.rise[i] < 0
        c.set(x, y, ramp=ENAMEL, step=1 if joint else (c.step[i] + 4) // 2, stuff=FADED,
              rise=-1.5 if joint else 0.4)
        if (x, (y + 1) % 64) not in coat:
            c.set(x, y + 1, shade=-1)
    c.mottle(36, cell=8, low=0.36, high=0.74, only=ENAMEL)
    c.specks(34, 0.05, -1)
    # Spalled and missing corners.
    for x, y, w, h in ((17, 9, 3, 2), (44, 30, 4, 2), (3, 52, 2, 3), (58, 17, 3, 2)):
        c.rect(x, y, w, h, ramp=BRICK, shade=-2, rise=-1, stuff=BRICKWORK)
    painted = (BRICK, ENAMEL, CONCRETE)
    for n, (x, y, length, width) in enumerate(((10, 44, 34, 5), (30, 44, 20, 3),
                                               (50, 45, 44, 6))):
        c.run(37 + n * 3, x, y, length, width, over=painted, rain=n != 1)
    # A clipped conduit, and a flex slung under it from clip to clip.
    c.rect(0, 43, 64, 1, shade=-2)
    c.rect(0, 40, 64, 1, ramp=STEEL, step=5, rise=0.5, stuff=GALVANISED)
    c.rect(0, 41, 64, 1, ramp=STEEL, step=4, rise=1, stuff=GALVANISED)
    c.rect(0, 42, 64, 1, ramp=STEEL, step=1, rise=0, stuff=GALVANISED)
    for x in range(64):
        t = ((x - 15) % 32) / 32.0
        sag = 44 + int(16.0 * t * (1.0 - t) + 0.5)
        c.set(x, sag + 1, shade=-1)
        c.set(x, sag, ramp=TAR, step=3, rise=0, stuff=RUBBER)
    for x in (14, 46):
        c.bevel(x, 39, 3, 6, ramp=STEEL, step=3, rise=1.5, stuff=GALVANISED)
        c.bleed(x + 1, 46, 6, ramp=RUST)
    return c


def stairwell():
    """Painted concrete up a stair: bare above, a faded jade dado below a steel rail."""
    c = Canvas("concrete_stairwell_wall", 64, 128, CONCRETE, 5, tiles="u")
    c.mottle(41, cell=16, low=0.33, high=0.76)
    c.stain(45, 32, 0.6, NICOTINE, (CONCRETE,), bottom=70)
    c.specks(42, 0.045, -1)
    for x in range(64):
        c.set(x, 0, step=2, rise=-2, stuff=VOID)
        c.set(x, 1, shade=1)
        c.set(x, 34, step=3, rise=-1)
        c.set(x, 35, shade=1)
    for y in range(72):
        c.set(0, y, step=2, rise=-1.5, stuff=VOID)
        c.set(1, y, shade=1)
    for n, (x, length, width) in enumerate(((8, 44, 8), (28, 20, 4), (41, 66, 7), (57, 25, 4))):
        c.run(46 + n * 3, x, 1, length, width, over=MINERAL, ramp=DAMP, edge=NICOTINE,
              rain=n % 2 == 0)
    # Where hands have trailed along the rail.
    for x, y, v in c.clumps(58, 8):
        if 58 + int(v * 10) < y < 70:
            c.set(x, y, shade=-1, ramp=NICOTINE if v > 0.4 else None, dirt=1)
    # The dado: paint over the same concrete.
    c.rect(0, 74, 64, 46, ramp=JADE, step=3, stuff=PAINT)
    c.mottle(43, cell=8, low=0.34, high=0.76, only=JADE)
    c.rect(0, 80, 64, 1, ramp=PALE, step=0, stuff=PAINT)
    c.specks(59, 0.16, -1, only=PALE)
    # Rail with brackets, polished by use.
    c.rect(0, 70, 64, 1, ramp=STEEL, step=6, rise=3, stuff=WORN)
    c.rect(0, 71, 64, 1, ramp=STEEL, step=5, rise=4, stuff=WORN)
    c.rect(0, 72, 64, 1, ramp=STEEL, step=3, rise=4, stuff=GALVANISED)
    c.rect(0, 73, 64, 1, ramp=STEEL, step=0, rise=0, stuff=VOID)
    c.rect(0, 74, 64, 2, shade=-1)
    for x in (14, 46):
        # The plate lies on the wall; its clamp closes over the rail.
        c.bevel(x, 68, 5, 9, ramp=STEEL, step=3, rise=2, stuff=GALVANISED)
        c.rect(x, 70, 5, 3, rise=4)
        c.bolt(x + 1, 71, rise=4, stuff=WORN)
        c.bleed(x + 2, 77, 9, ramp=RUST)
    # Chipped paint shows the concrete beneath.
    for x, y, rows in (
        (4, 88, ["..##..", ".####.", "######", ".###..", "..#..."]),
        (33, 103, [".###....", "#####...", "########", "..#####.", "....##.."]),
        (54, 93, ["##.", "###", ".##"]), (23, 112, [".####.", "######", "######"]),
    ):
        c.stamp(x, y, rows, ramp=CONCRETE, step=4, rise=-1, stuff=STONE)
    c.path([(20, 96), (31, 93)], shade=1)
    c.path([(22, 99), (27, 98)], shade=1)
    for n, (x, y, length) in enumerate(((9, 84, 32), (40, 82, 36), (57, 97, 20))):
        c.run(64 + n * 3, x, y, length, 3, over=(JADE, CONCRETE, PALE), rain=n == 1)
    # Skirting, and the mop line above it.
    for x in range(64):
        rise = int(lattice(44, x // 4, 0) * 5) + int(lattice(57, x, 0) * 2)
        c.rect(x, 118 - rise, 1, rise, shade=-1, dirt=1)
    c.rect(0, 118, 64, 1, ramp=TAR, step=5, rise=0.5, stuff=RUBBER)
    c.rect(0, 119, 64, 9, ramp=TAR, step=3, rise=0.5, stuff=RUBBER)
    c.rect(0, 126, 64, 2, shade=-1, dirt=1)
    return c


def tile():
    """Small celadon wall tile, patched with whatever matched, lifting where it is wet."""
    c = Canvas("concrete_tile_glazed", 128, 64, CONCRETE, 1, reflects=True)
    c.rect(0, 0, 128, 64, rise=-1, stuff=STONE)
    gone = {(4, 5), (5, 5), (4, 6), (11, 2), (12, 6)}
    cracked = {(1, 3), (8, 4), (14, 1), (6, 6)}
    for row in range(8):
        for col in range(16):
            x, y = col * 8, row * 8
            pick = lattice(141, col, row)
            if (col, row) in gone:
                c.rect(x, y, 8, 8, ramp=NICOTINE, step=2, rise=-2, stuff=STONE)
                c.rect(x + 1, y + 1, 7, 1, shade=-1)
                c.path([(x + 1, y + 4), (x + 6, y + 4)], shade=1)
                continue
            if pick > 0.93:
                ramp, step = JADE, 3
            elif pick > 0.9:
                ramp, step = PALE, 1
            else:
                ramp, step = ENAMEL, 3 if pick < 0.2 else 4 if pick < 0.75 else 5
            c.bevel(x + 1, y + 1, 7, 7, ramp=ramp, step=step, rise=0, stuff=GLAZE)
            if (col, row) in cracked:
                c.path([(x + 2, y + 6), (x + 4, y + 3), (x + 7, y + 2)], shade=-2, rise=-1)
    # Glaze lost at the corners shows the biscuit.
    for x, y, rows in ((30, 41, ["##", "#."]), (70, 26, [".##", "..#"]), (105, 57, ["#..", "##."]),
                       (17, 58, ["##"])):
        c.stamp(x, y, rows, ramp=NICOTINE, step=4, rise=-0.5, stuff=STONE)
    # Grout blackened from below, lime weeping from the joints above it.
    for x, y, v in c.clumps(142, 16):
        if v * 64 > 74 - y:
            c.set(x, y, shade=-1, dirt=1)
    glazed = (JADE, ENAMEL, PALE, CONCRETE, NICOTINE)
    for n, (x, y, length, width) in enumerate(((37, 0, 60, 6), (12, 8, 30, 3), (84, 16, 47, 5),
                                               (110, 0, 24, 4))):
        c.run(144 + n * 3, x, y, length, width, over=glazed, edge=None, rain=n != 1)
    for x, y, length in ((58, 24, 17), (99, 8, 11), (22, 40, 12)):
        for t in range(length):
            if lattice(156, x, y + t) < 1.1 - t / length:
                c.set(x, y + t, ramp=PALE, step=2 if t < length // 2 else 1, stuff=STONE)
    return c


def cladding():
    """Sheets from four different jobs, lapped, screwed and taped over one wall."""
    c = Canvas("metal_cladding_dark", 128, 64, TAR, 3, stuff=FADED)
    # (left, width, ramp, step, rib pitch, lap row, stuff)
    sheets = ((0, 40, TAR, 3, 0, 20, FADED), (40, 24, ENAMEL, 2, 4, 44, FADED),
              (64, 40, STEEL, 2, 8, 9, GALVANISED), (104, 24, TAR, 2, 4, 35, FADED))
    for left, width, ramp, step, pitch, _, stuff in sheets:
        for x in range(left, left + width):
            at = (x - left) % pitch if pitch else 1
            lit, up = {0: (1, 0.5), 1: (0, 0.5), 2: (0, -0.5), 3: (-1, -0.5)}.get(
                at if pitch != 8 else at // 2, (0, 0))
            c.rect(x, 0, 1, 64, ramp=ramp, step=step + (lit if pitch else 0),
                   rise=up if pitch else 0, stuff=stuff)
    c.mottle(51, cell=16, low=0.36, high=0.72)
    c.mottle(52, cell=8, low=0.24, high=0.8)
    for left, width, _, _, _, lap, _ in sheets:
        # The upper sheet's edge stands over the lower one.
        for x in range(left + 1, left + width):
            c.set(x, lap - 1, shade=2, rise=1)
            c.set(x, lap, step=0, rise=-1, stuff=VOID)
            c.set(x, lap + 1, shade=-1)
        for x in range(left + 4, left + width - 1, 8):
            c.set(x, lap - 3, ramp=STEEL, step=5, rise=1, stuff=WORN)
            c.set(x, lap - 2, shade=-2)
        # Each sheet's right edge lies over its neighbour.
        for y in range(64):
            c.set(left, y, step=0, rise=-1, stuff=VOID)
            c.set(left - 1, y, shade=2, rise=1)
    # A number panel sprayed on one sheet: bars and a split ring.
    c.stencil(8, 34, [".######.", "##....##", "##....##", "........", "##....##", "##....##",
                      ".######."], 53, PALE, 0, FADED, wear=0.3, scale=2)
    c.rect(9, 51, 14, 2, ramp=VERMILION, step=1, stuff=FADED)
    c.specks(54, 0.05, -1)
    metal = (TAR, ENAMEL, STEEL, PALE, VERMILION)
    for n, (x, y, length, width, ramp) in enumerate((
            (28, 21, 40, 4, None), (47, 45, 36, 4, None), (72, 10, 46, 6, RUST),
            (92, 10, 28, 4, None), (110, 36, 38, 4, None), (2, 21, 22, 3, RUST))):
        c.run(155 + n * 3, x, y, length, width, over=metal, rain=n in (0, 4))
        if ramp is not None:
            c.bleed(x + 1, y, length // 2, ramp=ramp, width=2)
    # Foil tape along a split seam.
    c.tape(62, 24, 5, 17, STEEL, 5, FOIL, lift=0.5)
    return c
