"""Bills pasted over a concrete wall: old print, abstract blocks and marks, no letters."""

from .canvas import Canvas, lattice
from .palette import BRICK, CONCRETE, DAMP, ENAMEL, JADE, NICOTINE, PALE, TAR, VERMILION
from .stuff import PAPER, STONE

MINERAL = (CONCRETE, DAMP, NICOTINE)

# Bills on the wall, oldest first: (left, top, width, height, paper ramp, step, layout, torn).
BILLS = (
    (2, 6, 24, 34, NICOTINE, 4, 1, 0.5), (70, 4, 26, 30, NICOTINE, 4, 2, 0.45),
    (98, 24, 27, 33, ENAMEL, 4, 0, 0.5), (34, 28, 24, 30, NICOTINE, 5, 0, 0.4),
    (114, 5, 22, 27, PALE, 1, 2, 0.3), (12, 22, 23, 33, ENAMEL, 5, 3, 0.35),
    (52, 10, 25, 34, PALE, 1, 1, 0.3), (78, 27, 22, 30, NICOTINE, 5, 3, 0.25),
    (31, 7, 19, 25, PALE, 2, 0, 0.2), (103, 13, 17, 23, PALE, 2, 1, 0.2),
)
INKS = (JADE, TAR, BRICK, JADE)


def _bill(c, n, x, y, w, h, ramp, step, layout, torn):
    """One pasted sheet: its paper, its bleached print, its ragged loss."""
    ink, kept = VERMILION if n == len(BILLS) - 1 else INKS[(n + layout) % 4], set()
    for yy in range(h):
        for xx in range(w):
            # Paste lets go from the corners and the foot.
            rim = min(xx, w - 1 - xx, yy + 3) / 7.0 + (h - 1 - yy) / (h * 1.6)
            if rim + c._noise(341 + n, x + xx, y + yy, 8) * 0.9 < torn + 0.35:
                continue
            kept.add((xx, yy))
    for xx, yy in kept:
        shade = 0
        for dx, dy, by in ((-1, 0, 1), (0, -1, 1), (1, 0, -1), (0, 1, -1)):
            if (xx + dx, yy + dy) not in kept:
                shade = by
        c.set(x + xx, y + yy, ramp=ramp, step=step + shade, stuff=PAPER, lift=0.35)
        if (xx + 1, yy + 1) not in kept:
            c.set(x + xx + 1, y + yy + 1, shade=-1)

    def ink_at(left, top, wide, high, colour, tone):
        for yy in range(top, top + high):
            for xx in range(left, left + wide):
                if (xx, yy) in kept and lattice(352 + n, xx, yy) > 0.09:
                    c.set(x + xx, y + yy, ramp=colour, step=tone, stuff=PAPER)

    tone = 1 if ink is VERMILION else 3
    if layout == 0:                                # a solid head and lines of small print
        ink_at(2, 2, w - 4, h // 3, ink, tone)
        ink_at(4, 4, w // 3, h // 3 - 4, ramp, step)
        lines = range(h // 3 + 5, h - 3, 3)
    elif layout == 1:                              # a ringed blot
        for yy in range(h):
            for xx in range(w):
                d = (xx + 0.5 - w / 2) ** 2 + (yy + 0.5 - h * 0.4) ** 2
                if d < (w * 0.2) ** 2 or (w * 0.3) ** 2 < d < (w * 0.4) ** 2:
                    ink_at(xx, yy, 1, 1, ink, tone)
        lines = range(h - 8, h - 2, 3)
    elif layout == 2:                              # stacked bands
        for band in range(3):
            ink_at(2, 3 + band * 6, w - 4 - band * 5, 3, ink, tone)
        lines = range(22, h - 2, 3)
    else:                                          # a grid of small notices
        for row in range(3):
            for col in range(2):
                ink_at(3 + col * (w // 2 - 1), 3 + row * 9, w // 2 - 4, 5, TAR, 4 + (row + col) % 2)
        lines = ()
    for line in lines:
        ink_at(3, line, w - 6 - int(lattice(353, n, line) * (w // 3)), 1, TAR, 5)


def posters():
    """Bills pasted over bills over concrete, bleached, torn and rained down."""
    c = Canvas("concrete_posters_pasted", 128, 64, CONCRETE, 3, tiles="u")
    c.mottle(331, cell=16, low=0.36, high=0.72)
    c.specks(332, 0.06, -1)
    # Ghosts of paste where older bills have gone altogether.
    for x, y, v in c.clumps(333, 8):
        if 4 < y < 60 and v > 0.5:
            c.set(x, y, ramp=NICOTINE, shade=v > 0.68)
    for n, bill in enumerate(BILLS):
        _bill(c, n, *bill)
    # Strips scraped down through every layer and into the wall.
    for x, y, rows in ((44, 12, ["##...", "###..", ".###.", ".####", "..###", "..###", "...##"]),
                       (90, 8, [".###.", "####.", "###..", ".##..", ".##..", "..#.."]),
                       (20, 40, ["..####", ".#####", "#####.", "###...", "##...."])):
        c.stamp(x, y, rows, scale=2, ramp=CONCRETE, step=2, rise=-1, stuff=STONE)
        c.stamp(x + 1, y + 1, rows, ramp=NICOTINE, step=3)
    everything = (*MINERAL, PALE, ENAMEL, JADE, TAR, BRICK, VERMILION)
    for n, (x, length, width) in enumerate(((9, 58, 5), (39, 40, 4), (61, 60, 6), (88, 34, 3),
                                            (110, 56, 6))):
        c.run(362 + n * 3, x, 0, length, width, over=everything, rain=n == 2)
    for x in range(128):
        top = 58 - int(c._noise(334, x, 0, 8) * 7)
        for y in range(top, 64):
            c.set(x, y, ramp=DAMP if c.is_on(x, y, MINERAL) else None, shade=-1, dirt=1)
    return c
