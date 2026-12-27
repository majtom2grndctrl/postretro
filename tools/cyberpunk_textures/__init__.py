"""The cyberpunk level surfaces drawn by `tools/gen_cyberpunk_textures.py`.

Level surfaces only; the entry script's docstring states the limit.
"""

from . import fittings, floors, glow, machinery, services, walls

BUILDERS = (
    walls.parapet, walls.coping, walls.brick, walls.stairwell, walls.tile, walls.cladding,
    floors.roof, floors.roof_wet, floors.corridor, floors.walkway,
    machinery.hvac, machinery.duct, machinery.louver, machinery.fan,
    services.pipes, services.cable_tray, services.ceiling, services.meters,
    fittings.junction, fittings.door,
    glow.tube_strip, glow.sign, glow.status_panel, glow.lamp_fixture,
)


def surfaces():
    """Every surface, freshly drawn."""
    return [build() for build in BUILDERS]
