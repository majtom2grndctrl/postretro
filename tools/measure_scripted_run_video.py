#!/usr/bin/env python3
"""Measure a ten-second scripted-run video: what recording one costs.

The player of a level you name turns once around on the spot, for 600 ticks at
1280x720 in settled residency. It is recorded twice, as an MP4 with a contact
sheet and as the sheet alone. Prints for each: wall time, file size, the
engine's peak memory, and how long the engine drew, read frames back and waited
for ffmpeg. ffmpeg runs beside the engine and shares its cores, so the time an
MP4 costs is the wait plus whatever the drawing slowed by.

    cargo build --profile profiling -p postretro-engine --features capture,observability
    python3 tools/measure_scripted_run_video.py target/profiling/postretro-engine <level.prl>

`--ffmpeg <path>` names an ffmpeg that is not on PATH. The files stay in
`target/captures/`. Run on an idle machine, from the workspace root.
"""

import argparse
import ctypes
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

FOLDER = Path("target/captures")
TICKS = 600
RESOLUTION = [1280, 720]
# The engine's own words, `capture_run/video/take.rs` and `renderer_capture.rs`.
DREW = re.compile(r"\[Capture\] drew for ([\d.]+) ms, read back for ([\d.]+) ms")
WAITED = re.compile(r"\[Capture\] waited for the encoder for ([\d.]+) ms")
LOG = "warn,postretro_renderer::render::renderer_capture=trace,postretro_engine::observability=trace"


def runspec(level, name, movie):
    turn = [
        {"tick": tick, "aim": {"yaw_deg": (tick * 360 / TICKS + 180) % 360 - 180, "pitch_deg": 0.0}}
        for tick in range(TICKS)
    ]
    video = {"sheet": str(FOLDER / f"{name}.png"), "resolution": RESOLUTION}
    if movie:
        video["output"] = str(FOLDER / f"{name}.mp4")
    return {
        "map": level,
        "ticks": TICKS,
        "commands": turn,
        "capture": {"residency": "settled", "video": video},
    }


def peak_bytes(process):
    """The most memory the ended `process` held, or None if unknown."""
    if sys.platform != "win32":
        # Set by `wait4` in `play`.
        return process.usage.ru_maxrss * (1 if sys.platform == "darwin" else 1024)

    class Counters(ctypes.Structure):
        _fields_ = [("cb", ctypes.c_ulong), ("faults", ctypes.c_ulong)] + [
            (name, ctypes.c_size_t)
            for name in ("peak", "now", "paged_peak", "paged", "pool_peak", "pool", "file", "file_peak")
        ]

    counters = Counters(cb=ctypes.sizeof(Counters))
    handle = ctypes.c_void_p(int(process._handle))
    read = ctypes.WinDLL("psapi").GetProcessMemoryInfo
    return counters.peak if read(handle, ctypes.byref(counters), counters.cb) else None


def play(engine, level, name, movie, ffmpeg):
    """Runs one take and returns what it cost."""
    path = FOLDER / f"{name}.json"
    path.write_text(json.dumps(runspec(level, name, movie), indent=2))
    command = [engine, "--headless", str(path)]
    if movie and ffmpeg:
        command += ["--ffmpeg", ffmpeg]
    log = FOLDER / f"{name}.log"
    begun = time.monotonic()
    with open(log, "wb") as stderr:
        process = subprocess.Popen(
            command, stdout=subprocess.DEVNULL, stderr=stderr, env={**os.environ, "RUST_LOG": LOG}
        )
        if sys.platform == "win32":
            process.wait()
        else:
            # `wait4` tells this process's memory from its children's.
            _, status, process.usage = os.wait4(process.pid, 0)
            process.returncode = os.waitstatus_to_exitcode(status)
    wall = time.monotonic() - begun
    text = log.read_text(errors="replace")
    if process.returncode:
        sys.exit(f"{name} failed:\n{text[-2000:]}")
    drew = [tuple(map(float, found)) for found in DREW.findall(text)]
    if not drew:
        sys.exit(f"{log} times no frame; has the engine reworded its log?")
    files = [file for file in (FOLDER / f"{name}.{kind}" for kind in ("mp4", "png")) if file.exists()]
    return {
        "frames": len(drew),
        "wall_s": wall,
        "drew_s": sum(draw for draw, _ in drew) / 1000,
        "read_back_s": sum(read for _, read in drew) / 1000,
        "waited_s": sum(map(float, WAITED.findall(text))) / 1000,
        "peak_mib": (peak_bytes(process) or 0) / 2**20,
        "files": {file.name: file.stat().st_size for file in files},
    }


def show(name, cost):
    share = lambda seconds: f"{seconds:7.1f} s  {100 * seconds / cost['wall_s']:3.0f} %"
    rest = cost["wall_s"] - cost["drew_s"] - cost["read_back_s"] - cost["waited_s"]
    print(f"{name}: {cost['frames']} frames in {cost['wall_s']:.1f} s, {cost['peak_mib']:.0f} MiB at most")
    print(f"  drawing             {share(cost['drew_s'])}")
    print(f"  reading back        {share(cost['read_back_s'])}")
    print(f"  waiting for ffmpeg  {share(cost['waited_s'])}")
    print(f"  loading and the rest{share(rest)}")
    for file, size in cost["files"].items():
        print(f"  {file}: {size / 2**20:.1f} MiB")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("engine")
    parser.add_argument("level")
    parser.add_argument("--ffmpeg")
    asked = parser.parse_args()
    FOLDER.mkdir(parents=True, exist_ok=True)
    for name, movie in (("take-with-mp4", True), ("take-sheet-only", False)):
        show(name, play(asked.engine, asked.level, name, movie, asked.ffmpeg))


if __name__ == "__main__":
    main()
