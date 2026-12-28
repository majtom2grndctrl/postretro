"""The place the particle gallery stands in: a covered market walk on a canal.

`gen_particle_gallery_map.py` puts the stations in it. The walk is open to the
canal on its south side. The far bank, its roofs and the rooftop sky are only to
look at. Nothing here stands in the walkway where rockets fly, or in a bay
between its particles and whoever looks in.

A texture lies on a face by its place in the world, so a single-face texture
fits its brush only where the brush starts at a multiple of the texture's size.
"""

from see_through_brushes import box, entity, light

PITCH = 384
WALL = 16
WALKWAY = 192
NORTH = 576
CEILING_Z = 192
SKY_Z = 384
BAYS = 11
COURT_WEST = BAYS * PITCH
EAST = COURT_WEST + 2 * PITCH
# How far down the lintel over each bay's mouth hangs, for its sign.
LINTEL = 160
# Walls change texture here, the height of the tall ones.
BAND = 128

# The canal's banks, its bed, and the back of the far side.
QUAY = -16
FAR_BANK = -208
BED = -16
BACK = -400
FAR_TOP = 144
FOOTING = -32

SKY = "sky/rooftop"
WATER = "fluids/water_128"
MIRROR = "test/metal_mirror_tinted"


def _set(name):
    return f"cyberpunk/{name}"


CLADDING = _set("metal_cladding_dark")
PAVING = _set("concrete_paving_quay")
PAVING_WET = _set("concrete_paving_quay_wet")
CORRIDOR = _set("concrete_floor_corridor")
MEMBRANE = _set("concrete_roof_membrane")
CANAL = _set("concrete_canal_wall")
COPING = _set("concrete_coping")
PARAPET = _set("concrete_parapet")
BRICK = _set("concrete_brick_city")
STAIRWELL = _set("concrete_stairwell_wall")
TILE = _set("concrete_tile_glazed")
SERVICES = _set("concrete_ceiling_services")
POSTERS = _set("concrete_posters_pasted")
PIPES = _set("metal_pipe_wall")
TRAY = _set("metal_cable_tray")
HVAC = _set("metal_hvac_corrugated")
DUCT = _set("metal_duct_lagged")
FAN = _set("metal_fan_grille")
LOUVER = _set("metal_vent_louver")
METERS = _set("metal_meter_bank")
JUNCTION = _set("metal_junction_panel")
DOOR = _set("metal_door_bulkhead")
SHUTTER = _set("metal_shutter_rolled")
AIRCON = _set("metal_ac_unit")
LAMP = _set("metal_lamp_caged")
NEON = _set("metal_neon_strip")
MARKS = _set("glass_sign_marks")
LIGHTBOX = _set("glass_sign_lightbox")
TALL_SIGN = _set("glass_sign_tall")
WOOD = _set("wood_shopfront_boards")
CLOTH = _set("cloth_awning_patched")

SIZES = {
    POSTERS: (128, 64), FAN: (64, 64), LOUVER: (64, 64), METERS: (64, 64), JUNCTION: (64, 64),
    DOOR: (64, 128), SHUTTER: (128, 128), AIRCON: (64, 64), NEON: (64, 16), MARKS: (128, 64),
    LIGHTBOX: (64, 32), TALL_SIGN: (32, 128),
}  # fmt: skip

TUNGSTEN = "255 190 118"
JADE = "132 214 190"
CORAL = "255 128 92"
MOON = "168 200 212"

# Station: its floor, and the lower band of its back wall and of its side walls.
# Smoke and dark pieces stand before the paler walls, sparks before the darkest.
LOOKS = {
    "light_behind": (PAVING, BRICK, STAIRWELL),
    "light_in_front": (CORRIDOR, TILE, TILE),
    "surfaces": (PAVING, PARAPET, STAIRWELL),
    "bodies": (CORRIDOR, STAIRWELL, STAIRWELL),
    "pixel_look": (PAVING, PARAPET, STAIRWELL),
    "streaks": (PAVING, CLADDING, CLADDING),
    "collide": (PAVING, PARAPET, STAIRWELL),
    "fog": (MEMBRANE, HVAC, DUCT),
    "glossy": (MIRROR, PARAPET, STAIRWELL),
    "water": (PAVING, TILE, TILE),
    "crowd": (PAVING, BRICK, STAIRWELL),
}

# On the back walls: station, texture, and the place from the bay's west edge.
FITTINGS = (
    ("light_behind", SHUTTER, 128, 0),
    ("bodies", DOOR, 192, 0),
    ("streaks", JUNCTION, 192, 64),
    ("fog", FAN, 64, 64),
    ("fog", LOUVER, 192, 64),
    ("fog", FAN, 320, 64),
    ("crowd", SHUTTER, 0, 0),
    ("crowd", SHUTTER, 128, 0),
    ("crowd", SHUTTER, 256, 0),
)

# Roofs on the far bank: x0, x1, front, top, walls.
ROOFS = (
    (64, 448, -256, 304, BRICK),
    (512, 704, -288, 224, HVAC),
    (768, 1216, -240, 336, CLADDING),
    (1280, 1536, -272, 272, PARAPET),
    (1600, 2048, -256, 352, BRICK),
    (2112, 2304, -304, 208, DUCT),
    (2368, 2816, -240, 288, CLADDING),
    (2880, 3200, -272, 344, PARAPET),
    (3264, 3456, -288, 224, HVAC),
    (3520, 3968, -256, 320, BRICK),
    (4096, 4288, -304, 208, DUCT),
    (4672, 4928, -288, 256, CLADDING),
)

# What faces the walk from across the water: texture, x, face, foot.
ACROSS = (
    (SHUTTER, 128, FAR_BANK, 0),
    (TALL_SIGN, 480, FAR_BANK, 128),
    (LIGHTBOX, 640, FAR_BANK, 96),
    (SHUTTER, 896, FAR_BANK, 0),
    (TALL_SIGN, 1248, FAR_BANK, 128),
    (POSTERS, 1408, FAR_BANK, 64),
    (LIGHTBOX, 1856, FAR_BANK, 96),
    (SHUTTER, 1920, FAR_BANK, 0),
    (TALL_SIGN, 2080, FAR_BANK, 128),
    (POSTERS, 2432, FAR_BANK, 64),
    (LIGHTBOX, 2688, FAR_BANK, 96),
    (TALL_SIGN, 2848, FAR_BANK, 128),
    (SHUTTER, 3072, FAR_BANK, 0),
    (TALL_SIGN, 3488, FAR_BANK, 128),
    (LIGHTBOX, 3648, FAR_BANK, 96),
    (POSTERS, 3840, FAR_BANK, 64),
    (TALL_SIGN, 4064, FAR_BANK, 128),
    (AIRCON, 128, -256, 192),
    (AIRCON, 256, -256, 192),
    (MARKS, 896, -240, 192),
    (AIRCON, 1088, -240, 256),
    (METERS, 1344, -272, 192),
    (AIRCON, 1664, -256, 192),
    (AIRCON, 1792, -256, 256),
    (AIRCON, 1920, -256, 192),
    (MARKS, 2560, -240, 192),
    (LOUVER, 2944, -272, 192),
    (AIRCON, 3072, -272, 256),
    (AIRCON, 3584, -256, 192),
    (AIRCON, 3712, -256, 192),
    (LOUVER, 4736, -288, 192),
)

# Light off the signs, on the far bank and the water: x, z, colour.
GLOWS = (
    (496, 184, TUNGSTEN), (672, 104, TUNGSTEN), (960, 216, CORAL), (1264, 184, TUNGSTEN),
    (1888, 104, TUNGSTEN), (2096, 184, TUNGSTEN), (2624, 216, CORAL), (2864, 184, TUNGSTEN),
    (3504, 184, TUNGSTEN), (3680, 104, TUNGSTEN), (4080, 184, TUNGSTEN),
)  # fmt: skip

# Jade tubes under the far coping. Moonlight and the glow of the sky make grey
# between them; these bring out the green of the wall.
TUBES = (256, 576, 1024, 1344, 1792, 2176, 2560, 2944, 3328, 3776, 4160, 4544)


def on_wall(texture, x, y, z, facing="s"):
    """A single-face fitting proud of a wall, on the wall's plane `y`."""
    width, height = SIZES[texture]
    assert x % width == 0 and z % height == 0, (texture, x, z)
    y0, y1 = (y - 4, y) if facing == "s" else (y, y + 4)
    name = f"{texture.split('/')[1]} at {x} {y} {z}"
    return box(name, (x, x + width, y0, y1, z, z + height), CLADDING, sides={facing: texture})


def fixture(x, y):
    """A caged lamp under the ceiling, near a light at `x`, `y`."""
    x0, y0 = (x + 16) // 32 * 32, (y + 16) // 32 * 32
    bounds = (x0, x0 + 32, y0, y0 + 32, CEILING_Z - 4, CEILING_Z)
    return box(f"lamp at {x0} {y0}", bounds, LAMP, top=CLADDING, sides=dict.fromkeys("wesn", CLADDING))


def bays(names, dry):
    """The walls and floors of the bays, west to east. `dry` is False for one
    that brings its own floor."""
    brushes = []
    for bay in range(BAYS + 1):
        x = bay * PITCH
        # A partition wears its two neighbours' walls.
        west = LOOKS[names[bay - 1]][2] if bay else CLADDING
        east = LOOKS[names[bay]][2] if bay < BAYS else BRICK
        across = (x, x + WALL, WALKWAY, NORTH)
        lower, upper = {"w": west, "e": east}, {"w": PIPES, "e": PIPES if bay < BAYS else BRICK}
        brushes += [
            box(f"partition {bay}", (*across, 0, BAND), PARAPET, sides=lower),
            box(f"services over partition {bay}", (*across, BAND, CEILING_Z), PARAPET, sides=upper),
        ]
    for bay, name in enumerate(names):
        x = bay * PITCH
        floor, back, _ = LOOKS[name]
        behind = (x, x + PITCH, NORTH, NORTH + WALL)
        brushes += [
            box(f"back wall {bay + 1}", (*behind, 0, BAND), back),
            box(f"back wall {bay + 1}, upper", (*behind, BAND, CEILING_Z), BRICK),
            box(
                f"lintel {bay + 1}",
                (x + WALL, x + PITCH, WALKWAY, WALKWAY + 8, LINTEL, CEILING_Z),
                CLADDING,
                sides={"s": TRAY},
            ),
        ]
        if dry[bay]:
            bounds = (x, x + PITCH, WALKWAY, NORTH, -WALL, 0)
            brushes.append(box(f"floor {bay + 1}", bounds, floor, 2 if floor == MIRROR else 1))
    for name, texture, dx, z in FITTINGS:
        x = names.index(name) * PITCH + dx
        # A partition stands on the first texels of a bay's west edge.
        fitting = on_wall(texture, x, NORTH, z)
        x0, *rest = fitting["bounds"]
        fitting["bounds"] = (max(x0, names.index(name) * PITCH + WALL), *rest)
        brushes.append(fitting)
    return brushes


def walk():
    """The covered walk: floor, roof, its two ends, and the posts on the quay."""
    brushes = [
        box("walkway floor", (0, EAST, QUAY, WALKWAY, FOOTING, 0), PAVING_WET, sides={"s": CANAL}),
        # Concrete across the whole walkway: the dark end to fire a rocket at.
        box("west wall", (-WALL, 0, QUAY, NORTH + WALL, FOOTING, CEILING_Z), BRICK),
        box(
            "hall ceiling",
            (-WALL, COURT_WEST, QUAY, NORTH + WALL, CEILING_Z, CEILING_Z + WALL),
            SERVICES,
            top=MEMBRANE,
            sides={"s": COPING, "e": COPING},
        ),
    ]
    entities = []
    for bay in range(BAYS):
        x = bay * PITCH
        # Low in the corners the station's own light leaves black: the mouth of
        # the first, whose light is at its back, and the back of the others.
        y = 248 if bay == 0 else NORTH - 24
        entities += [light((x + dx, y, 140), 110, 136, TUNGSTEN) for dx in (56, 344)]
        brushes += [
            box(f"quay post {bay + 1}", (x, x + WALL, QUAY, 0, 0, CEILING_Z), PIPES),
            # A gap by each post is a way back up from the water.
            box(f"kerb {bay + 1}", (x + 80, x + PITCH, QUAY, 0, 0, 8), COPING),
            fixture(x + 176, 48),
        ]
        # Short of every station, so each keeps its own light.
        entities.append(light((x + 208, 48, 168), 300, 300, JADE))
        if bay and bay % 2 == 0:
            brushes.append(hanging_sign(x))
            entities.append(light((x + 8, 104, 136), 170, 224, TUNGSTEN))
    for bay in (1, 4, 6, 8):
        brushes += kiosk(bay * PITCH)
        entities.append(light((bay * PITCH + 32, 128, 72), 90, 180, TUNGSTEN))
    return brushes, entities


def hanging_sign(x):
    """A lightbox across the walk's north edge, over head height."""
    return box(
        f"hanging sign at {x}",
        (x, x + 8, 128, WALKWAY, BAND, BAND + 32),
        CLADDING,
        sides={"w": LIGHTBOX, "e": LIGHTBOX},
    )


def kiosk(x):
    """A shut stall against the end of a partition, under a cloth awning."""
    return [
        box(f"kiosk at {x}", (x, x + 64, 168, WALKWAY, 0, 96), WOOD),
        box(f"kiosk awning at {x}", (x - 8, x + 72, 144, WALKWAY, 96, 100), CLOTH),
        on_wall(LIGHTBOX, x, 168, 64),
    ]


def canal():
    """The water, the far bank and what stands on it."""
    brushes = [
        box("canal bed", (0, EAST, FAR_BANK, QUAY, FOOTING, BED), MEMBRANE),
        box("far bank", (0, EAST, BACK, FAR_BANK, FOOTING, BAND), CANAL),
        box("far bank coping", (0, EAST, BACK, FAR_BANK, BAND, FAR_TOP), COPING, top=MEMBRANE),
        box("canal's west end", (-WALL, 0, BACK - WALL, QUAY, FOOTING, FAR_TOP), CANAL),
        box("canal's east end", (EAST - WALL, EAST, FAR_BANK, QUAY, BED, 48), CANAL, top=MEMBRANE),
        box("punt", (1184, 1344, -80, -40, BED, 6), WOOD),
        box("punt cargo", (1216, 1264, -76, -44, 6, 26), CLOTH),
    ]
    for x0, x1, front, top, texture in ROOFS:
        roof = (x0, x1, BACK, front, FAR_TOP, top)
        brushes.append(box(f"far roof at {x0}", roof, texture, top=MEMBRANE))
        if x1 - x0 > 400:
            tank = (x0 + 32, x0 + 96, BACK + 16, front - 16, top, top + 24)
            brushes.append(box(f"tank on the roof at {x0}", tank, HVAC))
    brushes += [on_wall(texture, x, face, z, facing="n") for texture, x, face, z in ACROSS]
    brushes += [on_wall(NEON, x, FAR_BANK, 112, facing="n") for x in TUBES]
    lights = [light((x, FAR_BANK + 24, z), 130, 230, color) for x, z, color in GLOWS]
    lights += [light((x + 32, FAR_BANK + 40, 88), 260, 288, "96 224 176") for x in TUBES]
    water = box("canal water", (0, EAST - WALL, FAR_BANK, QUAY, BED, 0), WATER)
    return brushes, [*lights, entity("fluid_volume", [water], fluid="water")]


def sky():
    """The sky on every side the moon or the eye can reach past concrete."""
    x0, y1 = COURT_WEST, NORTH
    outside = dict.fromkeys("wesn", CLADDING)
    return [
        box("sky, west", (-WALL, 0, BACK - WALL, QUAY, FAR_TOP, SKY_Z), CLADDING, sides={"e": SKY}),
        box("sky, south", (0, EAST, BACK - WALL, BACK, FOOTING, SKY_Z), CLADDING, sides={"n": SKY}),
        box("sky, east", (EAST, EAST + WALL, BACK - WALL, y1 + WALL, FOOTING, SKY_Z), CLADDING, sides={"w": SKY}),
        box("sky, north of the court", (x0, EAST, y1, y1 + WALL, -WALL, SKY_Z), CLADDING, sides={"s": SKY}),
        box(
            "sky, over the walk",
            (0, x0 - WALL, QUAY, 0, CEILING_Z + WALL, SKY_Z),
            CLADDING,
            sides={"s": SKY},
        ),
        box(
            "sky, west of the court",
            (x0 - WALL, x0, QUAY, y1 + WALL, CEILING_Z + WALL, SKY_Z),
            CLADDING,
            sides={"e": SKY, "s": SKY},
        ),
        box(
            "sky, over the canal",
            (-WALL, EAST + WALL, BACK - WALL, QUAY, SKY_Z, SKY_Z + WALL),
            SKY,
            top=CLADDING,
            sides=outside,
        ),
        box(
            "sky, over the court",
            (x0 - WALL, EAST + WALL, QUAY, y1 + WALL, SKY_Z, SKY_Z + WALL),
            SKY,
            top=CLADDING,
            sides=outside,
        ),
    ]


def court():
    """The open end, under the moon."""
    x0, x1 = COURT_WEST, EAST
    mast = x0 + 576
    brushes = [
        box("court floor", (x0, x1, WALKWAY, NORTH, -WALL, 0), PAVING_WET),
        box("court parapet", (x0 + WALL, x1 - WALL, NORTH - WALL, NORTH, 0, 96), PARAPET, top=COPING),
        box("rocket backstop", (x1 - WALL, x1, QUAY, NORTH, 0, CEILING_Z), BRICK, top=COPING),
        box("court kerb, west", (x0 + 80, mast, QUAY, 0, 0, 8), COPING),
        box("court kerb, east", (mast + WALL, x1 - WALL, QUAY, 0, 0, 8), COPING),
        box("lamp mast", (mast, mast + WALL, QUAY, 0, 0, 176), PIPES),
        on_wall(POSTERS, x0 + 512, NORTH - WALL, 0),
    ]
    entities = [
        # The moon: where the sky puts it, and in by the sky faces alone. Strong,
        # since the court is where smoke in direct sun is judged.
        entity("light_sun", origin=f"{x0 + PITCH} {NORTH // 2} 320", angles="-40 200 0", light=190, _color=MOON),
        light((mast + 8, 24, 160), 300, 360, TUNGSTEN),
        # Over the signs, low and close: the parapet has its back to the moon.
        light((x0 + 192, NORTH - 56, 120), 260, 160, TUNGSTEN),
        light((x0 + PITCH + 160, NORTH - 56, 120), 300, 260, TUNGSTEN),
    ]
    return brushes, entities


def setting(names, dry):
    """(brushes, entities) of everything but the stations."""
    brushes, entities = bays(names, dry) + sky(), []
    for part in (walk(), canal(), court()):
        brushes += part[0]
        entities += part[1]
    return brushes, entities
