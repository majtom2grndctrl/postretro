#!/usr/bin/env python3
"""Measure the example sky against a lit brick wall filling the same view.

Prints the sky pass's GPU time beside the brick's forward pass, at rest and mid
collapse, and their ratio; then what fewer layers, no skipping and tilted decks
do to it. Every figure is a median of timing windows, each the mean of up to 120
frames. Run on an idle machine, from any folder:

    python3 tools/measure_sky.py --build
    python3 tools/measure_sky.py gate-brick-rest gate-sky-rest

`--build` compiles the engine and the maps first, the sky from the dev mod's
`skies.ts`. Names pick runs; none means all. `--frames N` samples N frames a run,
for a pilot. `--stills` captures the sky's moments, on the wall and over still
water, and times nothing. `--report-only` prints the reports already in
`target/captures/sky/`.

Compilers and other engines share the GPU and the processor. A run waits for any
it finds, watches for more, and is done again when one starts beside it.
`gen_sky_perf_maps.py` writes the maps and the scenes.
"""

import argparse
import json
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCENES = ROOT / "content/dev/maps/test-fixtures"
OUT = "target/captures/sky"
ENGINE = "postretro-engine"
TIMING_ENV = {"POSTRETRO_GPU_TIMING": "1", "POSTRETRO_SH_STREAMING": "sync-proof"}
SKY_MAP = "sky-perf"
BRICK_MAP = "sky-perf-brick"
WATER_MAP = "sky-water"
# Over this many times the brick wall, work on the sky pauses for savings.
GATE = 3.0

REST = {}
COLLAPSE = {"tower": 0.5, "dust": 0.6, "clouds": 0.75}
MOMENTS = {
    "rest": REST,
    "blackout": {"power": 0.5},
    "collapse": COLLAPSE,
    "strike": {"strike": 0.25},
}
# Layers by place, farthest 0: the near deck; both decks and both skylines.
ONE_LAYER = [2]
FOUR_LAYERS = [1, 2, 3, 5]
DECK_TILT = 20.0
# A streak hangs overhead: its stills look higher. The one over water keeps the
# foot of the wall in view.
STREAK_PITCH_DEG = {SKY_MAP: 40.0, WATER_MAP: 20.0}
# Run name to its map and the scene's `sky`; the brick twice, so that a drifting
# clock shows.
RUNS = {
    "gate-brick-rest": (BRICK_MAP, None),
    "gate-sky-rest": (SKY_MAP, {}),
    "gate-brick-collapse": (BRICK_MAP, None),
    "gate-sky-collapse": (SKY_MAP, {"controls": COLLAPSE}),
    "layers-1": (SKY_MAP, {"layers": ONE_LAYER}),
    "layers-4": (SKY_MAP, {"layers": FOUR_LAYERS}),
    "no-skipping-layers-1": (SKY_MAP, {"skipping": False, "layers": ONE_LAYER}),
    "no-skipping-layers-4": (SKY_MAP, {"skipping": False, "layers": FOUR_LAYERS}),
    "no-skipping-rest": (SKY_MAP, {"skipping": False}),
    "no-skipping-collapse": (SKY_MAP, {"skipping": False, "controls": COLLAPSE}),
    "tilted-decks": (SKY_MAP, {"deck_tilt": DECK_TILT}),
}
BUSY = ("cargo", "rustc", "prl-build", "postretro")
ATTEMPTS = 60


def scene_for(base, name, sky, frames=None, pitch=None):
    """The scene of one run: `base` with its sky, output and report. `frames` 0
    makes a still, which may look along a `pitch` of its own."""
    scene = dict(base, output=f"{OUT}/{name}.png")
    if pitch is not None:
        scene["camera"] = dict(scene["camera"], pitch_deg=pitch)
    if sky is not None:
        scene["sky"] = sky
    measurement = scene.pop("measurement")
    if frames != 0:
        scene["measurement"] = dict(
            measurement,
            report=f"{OUT}/{name}.measure.json",
            sample_frames=frames or measurement["sample_frames"],
        )
    return scene


def windows_of(report, label):
    """(mean ms, frames) of every window that sampled the pass `label`."""
    return [
        (row["average_ms"], row["sampled_readbacks"])
        for window in report["gpu_timing"].get("windows") or []
        for row in window["passes"]
        if row["label"] == label and row.get("average_ms") is not None
    ]


def median_ms(report, label):
    """(median over windows, frames sampled), or None if never sampled."""
    windows = windows_of(report, label)
    if not windows:
        return None
    return statistics.median(ms for ms, _ in windows), sum(frames for _, frames in windows)


def measured_pass(name):
    return "forward" if RUNS[name][0] == BRICK_MAP else "sky"


def table(reports):
    """The printed lines: one row a run, then a ratio for each moment."""
    lines = [f"{'ms, median of windows':24}{'pass':>9}{'ms':>10}{'frames':>8}"]
    found = {}
    for name, report in reports.items():
        label = measured_pass(name)
        found[name] = median_ms(report, label)
        if found[name] is None:
            reason = report["gpu_timing"].get("reason", "never sampled")
            lines.append(f"{name:24}{label:>9}{reason:>18}")
            continue
        ms, frames = found[name]
        lines.append(f"{name:24}{label:>9}{ms:10.4f}{frames:8d}")
    for moment in ("rest", "collapse"):
        brick, sky = (found.get(f"gate-{side}-{moment}") for side in ("brick", "sky"))
        if brick and sky:
            ratio = sky[0] / brick[0]
            verdict = "within" if ratio <= GATE else "OVER"
            lines.append(f"{moment}: {ratio:.2f} times the brick, {verdict} the gate of {GATE:g}")
    return lines


def running():
    """{process id: name} of every compiler and engine on this machine."""
    if os.name == "nt":
        rows = subprocess.run(["tasklist", "/fo", "csv", "/nh"], capture_output=True, text=True).stdout
        pairs = [row.strip('"').split('","')[:2] for row in rows.splitlines() if '","' in row]
        named = ((int(pid), name) for name, pid in pairs)
    else:
        rows = subprocess.run(["ps", "-axo", "pid=,comm="], capture_output=True, text=True).stdout
        pairs = [row.split(None, 1) for row in rows.splitlines()]
        named = ((int(pid), Path(name).name) for pid, name in pairs)
    return {pid: name for pid, name in named if name.lower().startswith(BUSY)}


def wait_for_quiet():
    others = running()
    if others:
        print(f"  waiting for {sorted(set(others.values()))}", flush=True)
    while running():
        time.sleep(0.2)


def run_alone(command, env):
    """Runs `command`; True if no other compiler or engine ran beside it. One
    that starts beside it ends it: its times are spoilt."""
    wait_for_quiet()
    process = subprocess.Popen(command, cwd=ROOT, env=env)
    beside = {}
    ended = False
    while not ended and not beside:
        time.sleep(0.5)
        # Asked before the look, so the last look comes after the run.
        ended = process.poll() is not None
        beside = {pid: name for pid, name in running().items() if pid != process.pid}
    if beside:
        print(f"  not alone: {sorted(set(beside.values()))}", flush=True)
        process.terminate()
        process.wait()
        return False
    if process.returncode:
        raise SystemExit(f"{command} failed with status {process.returncode}")
    return True


def build():
    env = {**os.environ, "CARGO_INCREMENTAL": "0"}
    profile = ["cargo", "build", "--profile", "profiling"]
    wait_for_quiet()
    # prl-build runs the scripts-build beside it to read the mod's skies.
    compilers = ["-p", "postretro-level-compiler", "-p", "postretro-script-compiler"]
    subprocess.run(profile + compilers, cwd=ROOT, env=env, check=True)
    subprocess.run(
        profile + ["-p", ENGINE, "--features", "capture,dev-tools"], cwd=ROOT, env=env, check=True
    )
    for name in (SKY_MAP, BRICK_MAP, WATER_MAP):
        level = f"content/dev/maps/{name}"
        subprocess.run(
            [built("prl-build"), f"{level}.map", "-o", f"{level}.prl", "--fail-on-leak"],
            cwd=ROOT,
            check=True,
        )


def built(binary):
    return str(ROOT / "target/profiling" / (binary + (".exe" if os.name == "nt" else "")))


def capture(name, level, sky, frames, pitch=None):
    """Captures one run, again until nothing ran beside it."""
    base = json.loads((SCENES / f"{level}.scene.json").read_text(encoding="utf-8"))
    path = ROOT / OUT / f"{name}.scene.json"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(scene_for(base, name, sky, frames, pitch), indent=2) + "\n", encoding="utf-8")
    print(name, flush=True)
    command = [built(ENGINE), "--capture", path.relative_to(ROOT).as_posix()]
    if frames == 0:
        # A still has no time to spoil.
        subprocess.run(command, cwd=ROOT, check=True)
        return
    for _ in range(ATTEMPTS):
        if run_alone(command, {**os.environ, **TIMING_ENV}):
            return
    raise SystemExit(f"{name}: something else ran beside every one of {ATTEMPTS} attempts")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("runs", nargs="*", metavar="run", help=", ".join(RUNS))
    parser.add_argument("--build", action="store_true", help="compile the engine and the maps first")
    parser.add_argument("--frames", type=int, help="frames to sample a run")
    parser.add_argument("--stills", action="store_true", help="capture the sky's moments instead")
    parser.add_argument("--report-only", action="store_true", help="print the last runs' reports")
    args = parser.parse_args(argv)
    unknown = [name for name in args.runs if name not in RUNS]
    if unknown:
        parser.error(f"no run called {', '.join(unknown)}")
    if args.build:
        build()
    if args.stills:
        for level, prefix in ((SKY_MAP, "still"), (WATER_MAP, "still-water")):
            for moment, controls in MOMENTS.items():
                pitch = STREAK_PITCH_DEG[level] if moment == "strike" else None
                capture(f"{prefix}-{moment}", level, {"controls": controls}, 0, pitch)
        return 0
    reports = {}
    for name in args.runs or RUNS:
        if not args.report_only:
            capture(name, *RUNS[name], args.frames)
        report = ROOT / OUT / f"{name}.measure.json"
        reports[name] = json.loads(report.read_text(encoding="utf-8"))
    adapter = next(iter(reports.values()))["adapter"]
    print(f"{adapter['name']} ({adapter['backend']})")
    print("\n".join(table(reports)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
