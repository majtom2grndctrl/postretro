#!/usr/bin/env python3
"""Generate the cutout-shadow spike's maps and runspecs (throwaway).

Writes three variants of one map into `content/dev/maps/`:

* `cutout-shadow-live.map`: every gate and the cage wear a holed texture.
* `cutout-shadow-live-opaque.map`: the same brushes in an opaque texture.
* `cutout-shadow-live-none.map`: no gate and no cage.

and the runspecs and the camera route that film and time them into
`context/plans/drafts/shadows-through-cutouts/live/`. `cutout_shadow_cases.py`
holds the layout, which `measure_cutout_shadows.py` reads too.

Each case is a sealed room of its own, spaced so that no light reaches
another's. Positions are map units, Z up; every light looks along +x.
"""

import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from cutout_shadow_cases import (  # noqa: E402
    CASES,
    SPAWN_ROOM,
    STILL_FOV,
    STILL_SIZE,
    VIEWS,
    camera,
)
from gen_see_through_maps import OPAQUE_TWIN, map_text  # noqa: E402
from see_through_brushes import (  # noqa: E402
    CYCLE,
    FENCE,
    QUICK_BAKE,
    at,
    box,
    entity,
    light as baked_light,
    mover,
    room,
)

ROOT = Path(__file__).resolve().parent.parent
MAPS = ROOT / "content/dev/maps"
RUNS = ROOT / "context/plans/drafts/shadows-through-cutouts/live"
OUT = "target/cutout-shadows"
NAME = "cutout-shadow-live"


def scene(gates=True):
    brushes = room("spawn", SPAWN_ROOM, "grey")
    x0, _, y0, y1, _, _ = SPAWN_ROOM
    entities = [entity("player_spawn", origin=at((x0 + 32, (y0 + y1) // 2, 24)), angles="0 0 0")]
    # A map with no baked light gets a white lightmap, which lights every room.
    entities.append(baked_light((x0 + 64, (y0 + y1) // 2, 96), 200, 160))
    for case in CASES:
        brushes += room(case.name, case.air, "grey")
        for light in case.lights:
            spot = dict(_cone=light.cone - 2, _cone2=light.cone, angles=f"0 {light.yaw} 0") if light.cone else {}
            entities.append(
                entity(
                    "light_dynamic_spot" if light.cone else "light_dynamic",
                    origin=at(light.origin),
                    light=light.brightness,
                    _color="255 255 255",
                    _falloff_range=light.reach,
                    **spot,
                )
            )
        for gate in case.gates if gates else ():
            panel = box(gate.name, gate.bounds, FENCE, gate.scale)
            moves = dict(CYCLE, speed=0.25, wait_ms=500) if gate.travel else dict(CYCLE, start_on_spawn=0)
            travel = (0, 0, gate.travel or 8)
            entities += mover(gate.name, [panel], travel, **QUICK_BAKE, **moves)
    return brushes, entities


def write(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(text.encode("utf-8"))


def runspec(level, ticks, capture):
    spec = {
        "map": f"content/dev/maps/{level}.prl",
        "ticks": ticks,
        "dump": {"component": "transform", "events": False, "slots": False, "strikes": False},
        "capture": capture,
    }
    return json.dumps(spec, indent=2) + "\n"


def stills(level, arm, ticks, views):
    frames = [
        {
            "tick": ticks,
            "output": f"{OUT}/{arm}/{view}-t{ticks}.png",
            "resolution": VIEWS[view].get("size", STILL_SIZE),
            "camera": camera(view),
        }
        for view in views
    ]
    return runspec(level, ticks, {"mode": "isolated", "frames": frames})


def video(view, ticks, slow):
    return runspec(
        NAME,
        ticks,
        {
            "video": {
                "output": f"{OUT}/video/{view}.mp4",
                "sheet": f"{OUT}/video/{view}-sheet.png",
                "resolution": [1920, 1080],
                "slow": slow,
                "camera": camera(view),
            }
        },
    )


def main():
    summary = ["the cutout-shadow spike's rooms, one light and its gates to a room."]
    swaps = {"": None, "-opaque": OPAQUE_TWIN, "-none": None}
    for suffix, swap in swaps.items():
        text = map_text(
            [f"{NAME}{suffix}: {summary[0]}"],
            scene(gates=suffix != "-none"),
            swap,
            tool="gen_cutout_shadow_maps.py",
        )
        # Nothing here is baked light, so coarse lightmap texels cost nothing.
        text = text.replace('"_lightmap_density" "0.05"', '"_lightmap_density" "1"')
        write(MAPS / f"{NAME}{suffix}.map", text)
    walls = [view for view in VIEWS if view.startswith("wall-")]
    bulk = [view for view in VIEWS if not view.startswith("video-")]
    write(RUNS / "stills-both.json", stills(NAME, "both", 0, bulk))
    write(RUNS / "stills-near.json", stills(NAME, "near", 0, bulk))
    write(RUNS / "stills-none.json", stills(f"{NAME}-none", "none", 0, bulk))
    write(RUNS / "stills-opaque.json", stills(f"{NAME}-opaque", "opaque", 0, bulk))
    write(RUNS / "stills-base.json", stills(NAME, "base", 0, bulk))
    write(RUNS / "stills-opaque-base.json", stills(f"{NAME}-opaque", "opaque-base", 0, bulk))
    nearest = [view for view in walls if "point-2m" in view or "spot-5m" in view]
    # The gates rise 16 units at 0.25 m/s: moving at 50, resting at the far end
    # from about 98, and turning back half a second later.
    for tick in (50, 110, 127, 128, 129, 160):
        write(RUNS / f"follow-{tick}.json", stills(NAME, "follow", tick, nearest))
    for view in VIEWS:
        if view.startswith("video-"):
            write(RUNS / f"{view}.json", video(view, 260, [{"from": 20, "to": 60, "factor": 4}]))
    print(f"wrote 3 maps and {len(list(RUNS.glob('*.json')))} runspecs; stills {STILL_SIZE} at {STILL_FOV} degrees")
    return 0


if __name__ == "__main__":
    sys.exit(main())
