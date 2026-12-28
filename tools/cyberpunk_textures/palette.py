"""The set's shared palette: every surface texel is one step of one ramp.

Ramps run dark to light: wet slate, grey-green and jade, tobacco and timber brown.
They stay muted so that vermilion paint and the glow colours are the only saturated
things in a scene. CONCRETE, DAMP and NICOTINE match step for step in lightness, so a
stain swaps the ramp under a texel and keeps its step.
"""


def _ramp(*colours):
    return tuple(tuple(int(c[i:i + 2], 16) for i in (0, 2, 4)) for c in colours)


CONCRETE = _ramp("1b1f1d", "2a2f2c", "3a403b", "4d534b", "63685d", "7c7f71", "979785")
DAMP = _ramp("151c1a", "212b27", "2f3b35", "404e46", "55635a", "6d7a6d", "889281")
NICOTINE = _ramp("1d1916", "2d2822", "403930", "564d3f", "6e6452", "887d68", "a29880")
STEEL = _ramp("13181a", "1e2628", "2c3638", "3c494a", "526061", "6d7a78", "8f9a94")
TAR = _ramp("0a0d0e", "111617", "1a2122", "242c2d", "303a3a", "3f4a49", "556160")
ENAMEL = _ramp("1d2622", "2c3933", "3e4e46", "53655b", "6c7e71", "8a9988", "a9b4a1")
JADE = _ramp("101e1a", "1a2f29", "27443b", "385b50", "507567", "749584")
BRICK = _ramp("1c1513", "2c211c", "3f2e26", "543d31", "6b5040", "857059")
RUST = _ramp("22130e", "3a1f13", "57301b", "754526", "936036")
HAZARD = _ramp("2e2610", "4d3f17", "73602a", "9c8440", "bda764")
VERMILION = _ramp("35110c", "661f14", "9c3520", "c9522f")
PALE = _ramp("55574c", "7b7d6d", "a3a38e", "c6c4ac")
TIMBER = _ramp("1c140e", "2e2117", "463222", "5f4730", "785c3f", "927452")
IVORY = _ramp("2b2118", "5a4730", "8d7350", "b89c72", "d3bf97")

RAMPS = (CONCRETE, DAMP, NICOTINE, STEEL, TAR, ENAMEL, JADE, BRICK, RUST, HAZARD,
         VERMILION, PALE, TIMBER, IVORY)

GLOW_TEAL = (30, 220, 196)
GLOW_TEAL_HOT = (196, 255, 240)
GLOW_CORAL = (255, 72, 48)
GLOW_CORAL_HOT = (255, 196, 160)
GLOW_ORANGE = (255, 132, 24)
GLOW_GREEN = (70, 236, 120)
# Lamplight through a yellowed panel, darkest first. Held well under full: a whole lit
# panel at a sign's strength would otherwise clip to white and lose its warmth.
GLOW_TUNGSTEN = ((70, 34, 14), (112, 66, 28), (150, 104, 56), (182, 150, 108), (212, 188, 150))
