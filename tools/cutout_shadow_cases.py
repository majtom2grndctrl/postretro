"""The cutout-shadow spike's rooms, lights, gates and cameras (throwaway).

`gen_cutout_shadow_maps.py` writes the maps from these and
`measure_cutout_shadows.py` works out from them where each bar's shadow falls.
Map units, Z up.
"""

from dataclasses import dataclass, field

UNIT_M = 0.0254
GAP = 39  # Gate to the wall behind it: 1 m.
SHELL = 16
THICK, THIN = 1, 1 / 3  # Texture scales: bars of 7.6 cm and 2.5 cm.
GATE = 48
TRAVEL = 16
HEIGHT = 160
MID_Z = HEIGHT // 2

STILL_SIZE = [1200, 1200]
STILL_FOV = 100.0
# The eye in a wall still: this far off the wall, just behind the gate.
EYE_OFF_WALL = 36


def units(metres):
    return round(metres / UNIT_M)


@dataclass
class Light:
    origin: tuple
    reach: int
    brightness: int
    cone: int = 0  # Half angle in degrees; 0 is a point light.
    yaw: int = 0


@dataclass
class Gate:
    name: str
    bounds: tuple
    scale: float
    travel: int = 0


@dataclass
class Case:
    name: str
    air: tuple
    lights: list
    gates: list = field(default_factory=list)


def light_for(distance, origin, cone=0, yaw=0):
    """Reaches past the wall, where it has 3/8 of its strength."""
    return Light(origin, round((distance + GAP) * 1.6), 450, cone, yaw)


def pair_room(name, metres, cone, y):
    """A thick and a thin gate side by side, square to the light."""
    distance = units(metres)
    lx = 40
    gx = lx + distance
    wall = gx + GAP
    gates = [
        Gate(f"{name}_{kind}", (gx, gx + 1, mid - GATE // 2, mid + GATE // 2, MID_Z - 32, MID_Z + 16), scale, TRAVEL)
        for kind, scale, mid in (("thick", THICK, y - 32), ("thin", THIN, y + 32))
    ]
    return Case(name, (0, wall, y - 96, y + 96, 0, HEIGHT), [light_for(distance, (lx, y, MID_Z), cone)], gates)


def build():
    cases = []
    y = 0
    # Rooms climb in y, each past the reach of its neighbours' lights.
    for name, metres, cone in (
        ("point_2m", 2, 0),
        ("point_5m", 5, 0),
        ("spot_5m", 5, 30),
        ("point_10m", 10, 0),
        ("spot_10m", 10, 30),
        ("spot_20m", 20, 30),
    ):
        reach = round((units(metres) + GAP) * 1.6)
        y += reach + 96
        cases.append(pair_room(name, metres, cone, y))
        y += reach + 96

    # The spot meets the thick gate at 45 degrees, 5 m along its axis.
    side = round(units(5) * 0.5**0.5)
    y += 400
    gx = 40 + side
    slant = Gate("slant_gate", (gx, gx + 4, y - 40, y + 40, MID_Z - 40, MID_Z + 40), THICK)
    cases.append(
        Case(
            "slant",
            (0, gx + 4 + GAP, y - side - 40, y + 160, 0, HEIGHT),
            [light_for(units(5), (40, y - side, MID_Z), 30, 45)],
            [slant],
        )
    )

    # A lamp in a cage, 2 m from every wall.
    y += 800
    cases.append(
        Case(
            "cage",
            (0, HEIGHT, y - 80, y + 80, 0, HEIGHT),
            [Light((80, y, MID_Z), 260, 450)],
            [Gate("cage", (68, 92, y - 12, y + 12, MID_Z - 12, MID_Z + 12), THICK)],
        )
    )

    # Timing: a thin gate at rest that fills both lights' view.
    y += 800
    distance = units(2)
    gx = 120 + distance
    cases.append(
        Case(
            "timing",
            (0, gx + GAP, y - 82, y + 82, 0, 164),
            [light_for(distance, (120, y, 82)), light_for(distance, (120, y, 82), 30)],
            [Gate("timing_gate", (gx, gx + 1, y - 80, y + 80, 2, 162), THIN)],
        )
    )
    return cases


CASES = build()
BY_NAME = {case.name: case for case in CASES}
SPAWN_ROOM = (0, 128, -900, -772, 0, 128)


def check_reach():
    """No light may reach another case's room."""
    for case in CASES:
        for light in case.lights:
            for other in CASES:
                if other is case:
                    continue
                lo, hi = other.air[0::2], other.air[1::2]
                gap2 = sum(max(a - p, 0, p - b) ** 2 for p, a, b in zip(light.origin, lo, hi))
                assert gap2 > light.reach**2, (case.name, other.name)


check_reach()


def shadow_y(case, gate):
    """Where the middle of a gate's shadow falls across the wall."""
    light = case.lights[0].origin
    grow = (case.air[1] - light[0]) / (gate.bounds[0] - light[0])
    return light[1] + ((gate.bounds[2] + gate.bounds[3]) / 2 - light[1]) * grow


def build_views():
    """Name to eye (map units), yaw and pitch in map degrees, field of view."""
    views = {}
    for case in CASES[:6]:
        wall = case.air[1]
        for gate, kind in zip(case.gates, ("thick", "thin")):
            views[f"wall-{case.name.replace('_', '-')}-{kind}"] = dict(
                eye=(wall - EYE_OFF_WALL, shadow_y(case, gate), MID_Z), yaw=0, pitch=0, fov=STILL_FOV
            )
        mid = (case.air[2] + case.air[3]) / 2
        views[f"video-{case.name.replace('_', '-')}"] = dict(
            eye=(wall - EYE_OFF_WALL, mid, MID_Z), yaw=0, pitch=0, fov=126.0, size=[1920, 1080]
        )
    slant = BY_NAME["slant"]
    gate = slant.gates[0]
    y = (gate.bounds[2] + gate.bounds[3]) / 2
    views["slant-wall"] = dict(eye=(slant.air[1] - 36, y + 41, MID_Z), yaw=0, pitch=0, fov=STILL_FOV)
    views["slant-face"] = dict(eye=(gate.bounds[0] - 60, y, MID_Z), yaw=0, pitch=0, fov=80.0)
    near = BY_NAME["spot_5m"]
    thick = near.gates[0]
    views["face-thick"] = dict(
        eye=(thick.bounds[0] - 40, (thick.bounds[2] + thick.bounds[3]) / 2, MID_Z), yaw=0, pitch=0, fov=80.0
    )
    cage = BY_NAME["cage"]
    views["cage"] = dict(
        eye=(8, cage.air[2] + 8, 130), yaw=45, pitch=-20, fov=100.0, size=[1600, 900]
    )
    # Square to a wall, just outside the cage.
    views["cage-wall"] = dict(eye=(96, (cage.air[2] + cage.air[3]) / 2, MID_Z), yaw=0, pitch=0, fov=STILL_FOV)
    return views


VIEWS = build_views()


def camera(view):
    """A view as a capture's `camera`: engine metres, yaw 0 along map +x."""
    spec = VIEWS[view]
    x, y, z = spec["eye"]
    return {
        "position": [round(value * UNIT_M, 5) for value in (-y, z, -x)],
        "yaw_deg": spec["yaw"],
        "pitch_deg": spec["pitch"],
        "fov_deg": spec["fov"],
    }
