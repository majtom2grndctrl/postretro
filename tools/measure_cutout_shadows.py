#!/usr/bin/env python3
"""Read the cutout-shadow spike's stills and timing (throwaway).

    measure_cutout_shadows.py stills <captures folder>
    measure_cutout_shadows.py timing <telemetry.jsonl>
    measure_cutout_shadows.py flicker <video folder>

A still is divided, in linear light, by the same view of the map with no gate.
That leaves the share of the light that got past the gate: 1 in the open, 0
behind a solid plate. Where each bar and hole falls on the wall is worked out
from the map, not found in the picture.

Classes, fixed before the first picture was taken. Contrast is the mean share
at hole middles less the mean at bar middles.
* sharp: bars let through at most 0.10, and the contrast is at least 0.80.
* broken: the contrast is under 0.25, or the lightest twentieth of the bar
  middles has lost over half of it.
* soft: the rest.

Standard library only; ffmpeg, on PATH, decodes the PNGs.
"""

import hashlib
import json
import math
import struct
import subprocess
import sys
from collections import Counter
from pathlib import Path
from statistics import median

sys.path.insert(0, str(Path(__file__).resolve().parent))
from cutout_shadow_cases import (  # noqa: E402
    BY_NAME,
    CASES,
    EYE_OFF_WALL,
    GATE,
    MID_Z,
    TRAVEL,
    UNIT_M,
    VIEWS,
)

BAR, HOLE, PERIOD = 1.5, 5.5, 8  # Texel middles in the 8-texel cell.
LINEAR = [v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4 for v in (i / 255 for i in range(256))]


class Picture:
    def __init__(self, path):
        head = Path(path).read_bytes()[:24]
        self.width, self.height = struct.unpack(">II", head[16:24])
        command = ["ffmpeg", "-v", "error", "-i", str(path), "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]
        self.data = subprocess.run(command, check=True, capture_output=True).stdout
        assert len(self.data) == self.width * self.height * 3, path

    def light(self, x, y, spread=1):
        """Mean linear light of the pixels round (x, y)."""
        total = count = 0
        for py in range(round(y) - spread, round(y) + spread + 1):
            for px in range(round(x) - spread, round(x) + spread + 1):
                at = (py * self.width + px) * 3
                total += sum(LINEAR[v] for v in self.data[at : at + 3])
                count += 3
        return total / count


def on_screen(view, wall, y, z):
    """The pixel showing the wall's point (y, z); the camera faces +x."""
    spec = VIEWS[view]
    ex, ey, ez = spec["eye"]
    width, height = spec.get("size", (1200, 1200))
    per_unit = width / 2 / ((wall - ex) * math.tan(math.radians(spec["fov"] / 2)))
    return width / 2 - (y - ey) * per_unit, height / 2 - (z - ez) * per_unit


def centres(lo, hi, scale, texel, flip=False):
    """Middles of `texel` along [lo, hi], a period clear of both ends."""
    step = PERIOD * scale
    sign = -1 if flip else 1
    found, k = [], math.floor(min(sign * lo, sign * hi) / step) - 1
    while k * step < max(sign * lo, sign * hi) + step:
        at = sign * (k * PERIOD + texel) * scale
        if lo + step <= at <= hi - step:
            found.append(at)
        k += 1
    return sorted(found)


def shares(picture, bare, view, case, gate, plane, lift=0.0):
    """The light's share at hole middles and at bar middles."""
    lx, ly, lz = case.lights[0].origin
    wall = case.air[1]
    grow = (wall - lx) / (plane - lx)
    _, _, y0, y1, z0, z1 = gate.bounds

    def share(gy, gz):
        x, y = on_screen(view, wall, ly + (gy - ly) * grow, lz + (gz + lift - lz) * grow)
        if not (4 <= x < picture.width - 4 and 4 <= y < picture.height - 4):
            return None
        return picture.light(x, y) / max(bare.light(x, y), 1e-6)

    def over(ty, tz):
        spots = (share(gy, gz) for gy in centres(y0, y1, gate.scale, ty) for gz in centres(z0, z1, gate.scale, tz, True))
        return [s for s in spots if s is not None]

    return over(HOLE, HOLE), over(BAR, HOLE), over(HOLE, BAR)


def mean(values):
    return sum(values) / len(values)


def grade(holes, bars):
    """(class, hole mean, bar mean, bar 95th percentile, contrast)."""
    hole, bar = mean(holes), mean(bars)
    worst = sorted(bars)[min(len(bars) - 1, int(0.95 * len(bars)))]
    contrast = hole - bar
    if contrast < 0.25 or hole - worst < contrast / 2:
        name = "broken"
    elif bar <= 0.10 and contrast >= 0.80:
        name = "sharp"
    else:
        name = "soft"
    return name, hole, bar, worst, contrast


def lifts(document):
    """Each gate's height above its rest, by gate name, from a run's JSON."""
    spots = [
        r["component"]["position"]
        for r in json.loads(Path(document).read_text(encoding="utf-8"))["entities"]
        if r["component"]["kind"] == "transform"
    ]
    found = {}
    for case in CASES[:6]:
        for gate in case.gates:
            x0, x1, y0, y1, z0, z1 = gate.bounds
            ex, ez = -(y0 + y1) // 2 * UNIT_M, -((x0 + x1) // 2) * UNIT_M
            near = [p for p in spots if abs(p[0] - ex) < 0.05 and abs(p[2] - ez) < 0.05]
            assert len(near) == 1, (gate.name, near)
            found[gate.name] = near[0][1] / UNIT_M - (z0 + z1) // 2
    return found


class Checks:
    def __init__(self):
        self.failed = 0

    def __call__(self, name, passed, detail=""):
        self.failed += not passed
        print(f"{'PASS' if passed else 'FAIL'}  {name}  {detail}")


def stills(folder):
    folder = Path(folder)
    check = Checks()
    cache = {}

    def picture(arm, view, tick=0):
        key = (arm, view, tick)
        if key not in cache:
            cache[key] = Picture(folder / arm / f"{view}-t{tick}.png")
        return cache[key]

    print("== a gate retextured opaque draws the frame it drew before")
    for name in sorted(p.name for p in (folder / "opaque-base").glob("*.png")):
        pair = [hashlib.sha256((folder / arm / name).read_bytes()).hexdigest() for arm in ("opaque-base", "opaque")]
        check(name, pair[0] == pair[1], pair[0][:12])

    print("== at the nearest distance, a hole is open and a thick bar is solid")
    for case_name in ("point_2m", "spot_5m"):
        case = BY_NAME[case_name]
        gate = case.gates[0]
        view = f"wall-{case_name.replace('_', '-')}-thick"
        bare, plate = picture("none", view), picture("opaque", view)
        for arm in ("near", "both"):
            holes, down, across = shares(picture(arm, view), bare, view, case, gate, gate.bounds[0])
            solid = [s for group in shares(plate, bare, view, case, gate, gate.bounds[0]) for s in group]
            check(f"{case_name} {arm} holes", min(holes) >= 0.98, f"least {min(holes):.3f} of {len(holes)}")
            bars = down + across
            check(
                f"{case_name} {arm} bars",
                max(bars) <= max(solid) + 0.02,
                f"most {max(bars):.3f} of {len(bars)}; plate most {max(solid):.3f}",
            )

    print("== the pattern follows the gate")
    for run in sorted(folder.glob("follow-*.out.json"), key=lambda p: int(p.name.split("-")[1].split(".")[0])):
        tick = int(run.name.split("-")[1].split(".")[0])
        heights = lifts(run)
        for case_name in ("point_2m", "spot_5m"):
            case = BY_NAME[case_name]
            gate = case.gates[0]
            view = f"wall-{case_name.replace('_', '-')}-thick"
            lift = heights[gate.name]
            holes, down, across = shares(
                picture("follow", view, tick), picture("none", view), view, case, gate, gate.bounds[0], lift
            )
            check(
                f"tick {tick} {case_name}",
                min(holes) >= 0.98 and max(down + across) <= 0.02,
                f"lift {lift:.2f} of {TRAVEL}; hole least {min(holes):.3f}, bar most {max(down + across):.3f}",
            )

    print("== each gate, light and distance")
    print(f"{'case':<22}{'sides':<6}{'class':<8}{'hole':>6}{'bar':>6}{'bar95':>7}{'contrast':>9}  bar texels")
    for case in CASES[:6]:
        light = case.lights[0]
        for gate in case.gates:
            kind = gate.name.rsplit("_", 1)[1]
            view = f"wall-{case.name.replace('_', '-')}-{kind}"
            far = gate.bounds[0] - light.origin[0]
            across_map = 2 * far * math.tan(math.radians(light.cone or 45))
            texels = 3 * gate.scale / (across_map / (1024 if light.cone else 512))
            for arm in ("near", "both"):
                holes, down, across = shares(
                    picture(arm, view), picture("none", view), view, case, gate, gate.bounds[0]
                )
                name, hole, bar, worst, contrast = grade(holes, down + across)
                print(
                    f"{case.name + ' ' + kind:<22}{arm:<6}{name:<8}{hole:>6.2f}{bar:>6.2f}{worst:>7.2f}"
                    f"{contrast:>9.2f}  {texels:.1f}"
                )

    print("== a lamp in a cage: the light's share on the wall, and how much of it is dark")
    cage = BY_NAME["cage"]
    for arm in ("near", "both"):
        holes, down, across = shares(
            picture(arm, "cage-wall"), picture("none", "cage-wall"), "cage-wall", cage, cage.gates[0], cage.gates[0].bounds[1]
        )
        print(f"{arm:<6}holes {mean(holes):.2f}  bars {mean(down + across):.2f}  ({len(holes)} and {len(down + across)} spots)")

    print("== how much light gets through a patch of wall: the cage, and the slanted gate")
    for view, patch in (("cage-wall", range(100, 1100, 10)), ("slant-wall", range(450, 750, 3))):
        bare = picture("none", view)
        for arm in ("near", "both", "opaque"):
            shot = picture(arm, view)
            grid = [shot.light(x, y, 0) / max(bare.light(x, y, 0), 1e-6) for y in patch for x in patch]
            print(f"{view:<11}{arm:<8} mean share {mean(grid):.3f}")

    print("== the gate's own lit face: its bar pixels against the engine before this change")
    for view in ("face-thick", "slant-face"):
        old = picture("base", view)
        # Only the fence is orange; the wall behind shows through its holes.
        bars = [i for i in range(0, len(old.data), 3) if old.data[i] > 60 and old.data[i] > 3 * old.data[i + 2]]
        for arm in ("near", "both"):
            new = picture(arm, view)
            steps = [max(abs(old.data[i + c] - new.data[i + c]) for c in range(3)) for i in bars]
            moved = sum(step > 0 for step in steps)
            print(f"{view:<12}{arm:<6}{moved} of {len(bars)} bar pixels changed; largest step {max(steps)} of 255")
    print(f"\n{check.failed} failed")
    return 1 if check.failed else 0


def timing(path):
    """Each arm's pass times, then each arm's cost over solid, in ms.

    A label is averaged only over the frames that drew it, so a window that
    spans two blocks still keeps them apart. The median is over windows that
    hold 40 samples or more, and shrugs off a window some other program
    disturbed. The mean is over every sample after the first window, which
    holds the start-up."""
    arms, first = {}, True
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        event = json.loads(line)
        if event["kind"] != "gpu_timing_window":
            continue
        for row in () if first else event["payload"]["passes"]:
            if "_depth_upper." in row["label"] and row["mean_ms"] is not None:
                light, arm = row["label"].split("_depth_upper.")
                arms.setdefault(light.split("_")[1], {}).setdefault(arm, []).append((row["mean_ms"], row["sampled_readbacks"]))
        first = False
    print(f"{'light':<6}{'arm':<12}{'median':>8}{'mean':>8}{'low':>8}{'high':>8}  windows, samples")
    for light, rows in sorted(arms.items()):
        middles = {}
        for arm, windows in sorted(rows.items()):
            full = sorted(ms for ms, n in windows if n >= 40)
            samples = sum(n for _, n in windows)
            middle, average = median(full), sum(ms * n for ms, n in windows) / samples
            middles[arm] = middle, average
            print(f"{light:<6}{arm:<12}{middle:8.4f}{average:8.4f}{full[0]:8.4f}{full[-1]:8.4f}  {len(full)}, {samples}")
        for kind, at in (("median", 0), ("mean", 1)):
            solid = (middles["solid_a"][at] + middles["solid_b"][at]) / 2
            noise = abs(middles["solid_a"][at] - middles["solid_b"][at])
            near, both = (middles[arm][at] - solid for arm in ("holes_near", "holes_both"))
            print(f"  {kind}: holes near +{near:.4f}, holes both +{both:.4f}; solid against itself {noise:.4f}")
    return 0

def flicker(folder):
    """How a whole patch of shadow changes brightness while its gate moves.

    The patch stays inside the gate's shadow over the gate's whole travel."""
    width, height, top = 530, 320, 320
    for case in ("point-5m", "spot-10m", "spot-20m"):
        # The thin gate only: the patch holds too few thick bars to be fair.
        for kind, left in (("thin", 250),):
            crop = f"crop={width}:{height}:{left}:{top},format=gray"
            video = str(Path(folder) / f"video-{case}.mp4")
            command = ["ffmpeg", "-v", "error", "-i", video, "-vf", crop, "-f", "rawvideo", "-"]
            data = subprocess.run(command, check=True, capture_output=True).stdout
            size = width * height
            light = []
            for at in range(0, len(data), size):
                light.append(sum(LINEAR[v] * n for v, n in Counter(data[at : at + size]).items()) / size)
            jumps = sum(abs(b - a) > 0.1 * mean(light) for a, b in zip(light, light[1:]))
            print(
                f"{case:<10}{kind:<6}darkest {min(light) / mean(light):.2f} and lightest {max(light) / mean(light):.2f} "
                f"of the mean; {jumps} jumps over a tenth between {len(light)} frames"
            )
    return 0

if __name__ == "__main__":
    sys.exit({"stills": stills, "timing": timing, "flicker": flicker}[sys.argv[1]](sys.argv[2]))
