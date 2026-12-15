# Lightmap pool slice drain profile

Measurement branch only: `streaming-frame-bounds--lightmap-pool--slice-profile`. It never merges.

The question is where a repack slice drain's frame-thread time goes, to inform the copy bound (`REPACK_COPIES_PER_DRAIN`, 256).

## What the branch adds

Temporary phase timers inside the renderer's lightmap drain (`crates/renderer/src/lighting/lightmap/stream.rs`, `stream/execute.rs`, `stream/textures.rs`, marked `PROFILE-EXPERIMENT`). Every drain that submits work logs one `info` line on target `lm_prof`:

```
lm_prof total=… pre=… model=… copies=… uploads=… table=… record=… finish=… submit=… regions=… table_writes=… upload_pairs=… pool_copies=…
```

Times are nanoseconds:

- `pre`: validate, retire, land the worker's chain, poll growth.
- `model`: `plan_batch`, which applies the spread slice and builds table writes.
- `copies`: recording the `copy_texture_to_texture` calls.
- `uploads`, `table`, `record`: staging pair uploads and table writes, then recording the staging copies.
- `finish`: `CommandEncoder::finish`.
- `submit`: `queue.submit` and returning the staging scratch.

The log line itself runs inside the `lightmap_drain` CPU scope. Read ceilings from a run without these timers.

## Run

Use the Task 4 setup for each seeded stress-map route, far-point and smoothed:

- release, `dev-tools` feature;
- `--present-mode no-vsync`;
- `--camera-route-hold 60`;
- `--lightmap-first-generation 2,2`;
- `RUST_LOG=info`.

Keep the engine log. Then reduce both logs together:

```
python3 measurements/lightmap-pool-slice-profile/prof.py <far-point.log> <smoothed.log>
```

`prof.py` reports full slice drains (256 copies, no uploads) phase by phase, with the per-copy split, and install-only drains apart.

## Results

GTX 1660 Super, Windows, wgpu-core 30.0.1, at d60f2babf:

| phase, full slice drain median | Vulkan (281 drains) | DX12, FXC (313 drains) |
|---|---|---|
| total | 1,284 µs (5.0 µs/copy) | 1,335 µs (5.2 µs/copy) |
| `finish` | 850 µs (3.3 µs/copy) | 933 µs (3.65 µs/copy) |
| `submit` | 175 µs | 124 µs |
| `model` | 128 µs (0.5 µs/copy) | 130 µs |
| `copies` (512 regions) | 82 µs | 88 µs |
| the rest | ~37 µs | ~35 µs |

Both backends spend two-thirds of a slice in `finish`, so the cost is wgpu-core's, not a driver's.
