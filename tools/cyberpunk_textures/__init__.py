"""The cyberpunk level surfaces drawn by `tools/gen_cyberpunk_textures.py`.

Level surfaces only; the entry script's docstring states the limit.
"""

from . import fittings, floors, glow, machinery, walls

BUILDERS = (
    walls.parapet, walls.coping, walls.brick, walls.stairwell, walls.cladding,
    floors.roof, floors.roof_wet, floors.walkway,
    machinery.hvac, machinery.louver, machinery.fan, machinery.pipes,
    fittings.junction, fittings.door,
    glow.neon_strip, glow.sign, glow.status_panel, glow.lamp_fixture,
)


def surfaces():
    """Every surface, freshly drawn."""
    return [build() for build in BUILDERS]
