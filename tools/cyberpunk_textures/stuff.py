"""What each texel is made of: how brightly, how tightly and in what colour it glints.

A texel names its stuff; its age (dirt, rain) moves these values from there.
See: context/lib/resource_management.md §4.1, §4.7
"""

from typing import NamedTuple

# A texel reflects its room with a `_p` byte of 85 or more and `_s` above 0, and
# one such texel makes every face wearing the image take a reflection probe.
REFLECTS_FROM = 85


class Stuff(NamedTuple):
    """`_s`, `_p` and `_t` bytes.

    With a `_t` map a highlight no longer multiplies by the diffuse, so `spec` is
    the whole brightness: a few percent for paint and stone, far more for bare
    metal. Even a tint of 0 matters: it keeps rain on dark concrete glinting white.
    Broad highlights cover more texels and so sit lower.
    """

    spec: int
    smooth: int
    tint: int


VOID = Stuff(0, 1, 0)
STONE = Stuff(9, 40, 0)
MEMBRANE = Stuff(13, 48, 0)
BRICKWORK = Stuff(9, 44, 0)
CLOTH = Stuff(6, 28, 0)
PAPER = Stuff(7, 34, 0)
TIMBER = Stuff(10, 42, 0)
RUSTED = Stuff(9, 32, 0)
RUBBER = Stuff(20, 66, 0)
FADED = Stuff(16, 60, 0)
PAINT = Stuff(30, 78, 0)
GALVANISED = Stuff(76, 82, 230)
FOIL = Stuff(120, 84, 255)
WORN = Stuff(130, 84, 255)
# Glossy enough to reflect. On a surface that does not, they are held just under
# the threshold (Canvas.smooth_rows).
WAXED = Stuff(90, 100, 0)
GLAZE = Stuff(150, 150, 24)
PANE = Stuff(230, 196, 36)
WATER = Stuff(255, 224, 60)