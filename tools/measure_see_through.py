#!/usr/bin/env python3
"""Measure the see-through maps against their opaque twins.

`perf` prints the GPU time of the depth pre-pass, forward and the sorted stage
on the view through eight fence layers and a glass wall. `units` prints the
renderer's CPU time to order two hundred units in view, and to record the pass
that draws them. `movers` prints the GPU time of the passes that draw movers and
their shadows, and of the sorted stage, on the view of four gates and two glass
doors. Each runs beside the same view with every fence and pane opaque.

One run compiles both maps, captures each from its scene under
`content/dev/maps/test-fixtures/`, then prints both columns. Reports stay in
`target/captures/`. `--report-only` prints the reports already there. Run on an
idle machine, from any folder:

    python3 tools/measure_see_through.py perf
    python3 tools/measure_see_through.py units
    python3 tools/measure_see_through.py movers

GPU time needs an adapter with timestamp queries; without one the table says
why it is missing. `gen_see_through_maps.py` writes the maps and the scenes.
"""

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCENES = ROOT / "content/dev/maps/test-fixtures"
CARGO = ["cargo", "run", "--profile", "profiling"]
TIMING_ENV = {
    "POSTRETRO_GPU_TIMING": "1",
    "POSTRETRO_CPU_TIMING": "1",
    "POSTRETRO_SH_STREAMING": "sync-proof",
}
GPU_PASSES = ["depth_prepass", "forward", "fluid_surface"]
CPU_STAGES = ["rec_see_through_sort", "rec_fluid_surface"]
# `depth_prepass` holds the movers' depth beside the world's, `kinematic_brush`
# is their colour, and the `_upper` spans are their shadows (upper bounds).
MOVER_GPU_PASSES = [
    "depth_prepass",
    "forward",
    "kinematic_brush",
    "fluid_surface",
    "promoted_depth_cache_upper",
    "dynamic_spot_depth_upper",
    "dynamic_cube_depth_upper",
]
MOVER_CPU_STAGES = ["rec_kinematic_brush"] + CPU_STAGES
# View to its map, and the GPU passes and CPU stages it prints.
VIEWS = {
    "perf": ("see-through-perf", GPU_PASSES, CPU_STAGES),
    "units": ("see-through-units", GPU_PASSES, CPU_STAGES),
    "movers": ("see-through-movers-perf", MOVER_GPU_PASSES, MOVER_CPU_STAGES),
}


def commands(name):
    """What compiles and captures the map `name`."""
    level = f"content/dev/maps/{name}"
    return [
        CARGO
        + ["-p", "postretro-level-compiler", "--", f"{level}.map", "-o", f"{level}.prl", "--fail-on-leak"],
        CARGO
        + ["-p", "postretro-engine", "--features", "capture,dev-tools", "--", "--capture"]
        + [f"content/dev/maps/test-fixtures/{name}.scene.json"],
    ]


def average(rows, count):
    """The rows' mean `(average, frames)`, by the frames each stands for."""
    rows = [(row[value], row[count]) for row, value in rows if row.get(value) is not None]
    frames = sum(weight for _, weight in rows)
    return sum(value * weight for value, weight in rows) / frames if frames else None


def gpu_ms(report, label):
    """A pass's mean milliseconds over every window, or None if never sampled."""
    rows = [
        (row, "average_ms")
        for window in report["gpu_timing"].get("windows") or []
        for row in window["passes"]
        if row["label"] == label
    ]
    return average(rows, "sampled_readbacks")


def cpu_ms(report, label):
    """A stage's mean milliseconds over every window, or None if it never ran."""
    rows = [
        (row, "average")
        for window in report["cpu_stages"].get("windows") or []
        for row in window["stages"]
        if row["label"] == label
    ]
    return average(rows, "frames")


def table(report, twin, gpu_passes=GPU_PASSES, cpu_stages=CPU_STAGES):
    """The printed lines: one row a figure, see-through then opaque."""

    def cell(value):
        return f"{value:12.4f}" if value is not None else f"{'not sampled':>12}"

    lines = [f"{report['adapter']['name']} ({report['adapter']['backend']})"]
    width = max(24, *(len(label) + 5 for label in gpu_passes + cpu_stages))
    lines += [f"{'ms, mean':{width}}{'see-through':>12}{'opaque':>12}"]
    for label in gpu_passes:
        lines += [f"{'gpu ' + label:{width}}{cell(gpu_ms(report, label))}{cell(gpu_ms(twin, label))}"]
    for label in cpu_stages:
        lines += [f"{'cpu ' + label:{width}}{cell(cpu_ms(report, label))}{cell(cpu_ms(twin, label))}"]
    for side, data in (("see-through", report), ("opaque", twin)):
        for block in ("gpu_timing", "cpu_stages"):
            if data[block]["availability"] != "available":
                reason = data[block].get("reason", "no reason given")
                lines += [f"{side} {block}: {data[block]['availability']} ({reason})"]
    return lines


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("view", choices=list(VIEWS))
    parser.add_argument("--report-only", action="store_true", help="print the last run's reports")
    args = parser.parse_args(argv)
    level, gpu_passes, cpu_stages = VIEWS[args.view]
    names = [level, f"{level}-opaque"]
    reports = []
    for name in names:
        scene = json.loads((SCENES / f"{name}.scene.json").read_text(encoding="utf-8"))
        report = ROOT / scene["measurement"]["report"]
        if not args.report_only:
            report.parent.mkdir(parents=True, exist_ok=True)
            for command in commands(name):
                subprocess.run(command, cwd=ROOT, env={**os.environ, **TIMING_ENV}, check=True)
        reports.append(json.loads(report.read_text(encoding="utf-8")))
    print("\n".join(table(*reports, gpu_passes, cpu_stages)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
