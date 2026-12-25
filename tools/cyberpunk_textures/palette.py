"""The set's shared palette: every surface texel is one step of one ramp.

Ramps run dark to light. Surfaces stay restrained so the glow colours, used only
by `_e` images, are the saturated things in a scene.
"""


def _ramp(*colours):
    return tuple(tuple(int(c[i:i + 2], 16) for i in (0, 2, 4)) for c in colours)


CONCRETE = _ramp("1e2224", "2c3233", "3b4342", "4c5452", "5f6762", "737a72", "8a9085")
STEEL = _ramp("141a20", "1f2830", "2c3842", "3b4a55", "4e606b", "667a83", "859aa0")
TAR = _ramp("0b0e11", "13171b", "1c2227", "262e34", "323c42", "404b50", "545f62")
RUST = _ramp("2a140e", "45200f", "683016", "8c4520", "ad6230")
BRICK = _ramp("211413", "341f1d", "472a26", "5a362f", "6c453b", "81584b")
TEAL = _ramp("0f2a2c", "174044", "21575a", "2f7070", "448b86", "68aaa0")
HAZARD = _ramp("3f320c", "67510f", "937519", "bb9826", "d9b940")
PALE = _ramp("5d665f", "838b82", "aab0a3", "cbcfbe")

RAMPS = (CONCRETE, STEEL, TAR, RUST, BRICK, TEAL, HAZARD, PALE)

GLOW_TEAL = (30, 232, 214)
GLOW_TEAL_HOT = (190, 255, 244)
GLOW_MAGENTA = (255, 40, 140)
GLOW_PINK_HOT = (255, 170, 214)
GLOW_ORANGE = (255, 132, 24)
GLOW_GREEN = (60, 255, 110)
GLOW_RED = (255, 44, 34)
