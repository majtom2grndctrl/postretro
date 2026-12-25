# see-through-perf and see-through-units: the measurement views

Two sealed rooms, each with an opaque twin: the same brushes with every fence
in `DebugTextures/debug_wall_yellow` and every pane in
`DebugTextures/debug_wall_blue`. `tools/gen_see_through_maps.py` writes the
four maps and their capture scenes in `test-fixtures/`.

| Map | View | Eye, map units | Scene pose |
|---|---|---|---|
| `see-through-perf` | Eight fence layers 64 units apart, then a glass wall, each filling the frame | 48 256 128, along +x | position -6.5024 3.2512 -1.2192, yaw 0, pitch 0, fov 100 |
| `see-through-units` | Two hundred sorted units: 128 faces of 48 panes and the 72 planes of twelve water blocks, in five overlapping layers | 64 256 128, along +x | position -6.5024 3.2512 -1.6256, yaw 0, pitch 0, fov 100 |

Every scene is 1920 x 1080 at reflection quality `high`, with 120 warm-up
frames and 960 samples.

## Measure

On an idle machine, from the workspace root:

```bash
python3 tools/measure_see_through.py perf
python3 tools/measure_see_through.py units
```

Each compiles its pair with `--fail-on-leak`, captures both under the
`profiling` profile and prints one table. Frames and full reports go to
`target/captures/`.

- **`perf` is a GPU comparison:** `depth_prepass`, `forward` and
  `fluid_surface`, the pass that draws glass with fluid. In the twin the first
  layer is a wall, so it hides the rest of the room and no sorted pass runs.
  Adapters without timestamp queries, some Macs among them, report GPU time as
  unsupported: see "GPU time on a Mac" in `docs/camera-routes.md`.
- **`units` is a CPU comparison:** `rec_see_through_sort` orders the units, and
  `rec_fluid_surface` records the pass that draws them. The twin still sorts and
  draws the 72 water planes, so the difference is what the panes add.

The count of two hundred comes from the brushes: pane faces turned to the eye,
and all six planes of each water block. Nothing touches a pane or a block, so
the build has no reason to cut a face; it would add units if it did.
