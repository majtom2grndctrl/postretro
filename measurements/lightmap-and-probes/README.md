# lightmap-and-probes: measurement kit (not for merge)

Checkpoint 1 of `context/plans/in-progress/streaming-frame-bounds--lightmap-and-probes`.
The baseline binary is commit `c51fe8d11` (Task 1: reporting only, streaming
unchanged). Keep its binary and every `.prl` and route: checkpoints 2 and 3
replay the same bakes and routes with later binaries.

## Checkpoint 3

This branch's binary is part 2's tip (Tasks 9–13: target slices, the lightmap
drain time budget, the probe plan budget). Replay checkpoint 1's bakes and
routes unchanged, at the same surface size, render resolution and settings
file, and run the same rows: the six playback routes, the reset row with
`stream-restart.patch` applied to this commit, the CPU-load rows and the probe
timestamps test on the 1660. Keep the stages output of every run: checkpoint 3
reads the drains' work outside their budgeted steps from it.

## Checkpoint 3, fixed work by phase

This branch adds only timers to the checkpoint 3 binary (`dev-tools` builds):
each row's `drain` carries `lightmap_phases_ns`, the lightmap drain's time
outside its budgeted steps by phase, and `lightmap_target_units`. The stages
report names the five frames with the most of that work and their largest
phases. Run glossy 512 teleport and the showcase burst, eight times each,
interleaved; repeat with checkpoint 2's binary for how often the spike falls
without part 2. Report, for every frame whose fixed work passes 1 ms, its
phases, its target units and its unphased time.

## Checkpoint 3 at the ruled slice allotment

This branch's binary raises the target slice allotment to 0.256 ms (the
estimate starts at 1 µs a unit) and the probe plan budget to 0.48 ms, and keeps
the phase timers above. It replaces the earlier checkpoint 3 binary: replay
that checkpoint's whole set, same bakes, routes, start script, surface size and
settings file. In order: a pilot of each row; the six routes, three interleaved
repeats; the reset row, twice; the CPU-load rows, three each; the probe
timestamps test; then five more glossy 512 teleports, for eight in all.

Report beside checkpoint 3's figures: worst and p99 `lightmap_drain` and
`probe_drain`, frames over 1.7 ms of lightmap drain with their phases, the
worst `targets` phase with its `lightmap_target_units` (does a slice pass
0.256 ms, and by how much), late block-frames by cause, held drains, the worst
probe drain outside its plan's steps, and every frame whose work outside the
budgeted steps passes 1 ms.

## Setup

Release build with `--features dev-tools`. Windowed, no vsync, frame-locked,
60 hold frames, production drain cap, `POSTRETRO_CPU_TIMING=1`, and on the 1660
`POSTRETRO_GPU_TIMING=1`. Machine quiet: no build, bake, engine or browser.
`run.sh`, `batch.sh` and `valid.py` are the Mac's (zsh; `valid.py` checks the
Mac's surface size); on Windows run the same engine arguments and the same
validity checks.

Every later checkpoint must match this one's surface size, render resolution
and settings file, so record them.

| Map | Bake | Route | Engine arguments |
|---|---|---|---|
| `stress-pool-compaction` | `prl-build --lightmap-density 0.04` | `--kind far-point --steps 300`, `--kind smoothed --steps 300` | `--lightmap-first-generation 2,2` |
| `stress-pool-compaction` | same | teleport: `make_route_burst.py <far-point route> <out>` | `--lightmap-first-generation 2,2` |
| showcase (the adjacent game project's) | project defaults, its own `--baked-root` | burst: `make_route_burst.py` over its far-point route | none |
| showcase | same | `--kind far-point --steps 2000` | none |
| `stress-warren-mini-glossy` | `prl-build --reflection-probe-tile 512 -o ...-512.prl` | teleport: `make_route_burst.py` over `--kind far-point --steps 600` | none |

Default seed everywhere. Pilot one run per row, check it, then three runs of
each, interleaved by repeat. Stop at the first invalid run. A release engine
needs `content/dev/start-script.js`: `scripts-build --in start-script.ts --out
start-script.js`.

## Extra rows

- **Reset.** Apply `stream-restart.patch` to the baseline commit, build apart
  from the baseline binary, and run the stress far-point route with
  `POSTRETRO_MEASURE_STREAM_RESTART_FRAME=3000`. Once, then a repeat.
- **CPU load (1660 only).** The stress far-point and showcase burst routes
  with `cpu_load.py` running (one busy process per logical core, started
  before the engine, stopped after). Three runs each.
- **Probe timestamps (1660 only).** `POSTRETRO_REQUIRE_GPU=1 cargo test -p
  postretro-renderer --features dev-tools --lib playback_ring` must pass: the
  Mac has no timestamp queries, so this machine alone proves the probe span.

## Report

`summary.py <runs dir>` prints one line per run and each route's medians. Keep
the playback records; they are not committed. Report figures as measured, with
anything that invalidated a run. Change no engine code and tune nothing.
