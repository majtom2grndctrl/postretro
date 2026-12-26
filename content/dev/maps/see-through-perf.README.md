# see-through-perf, see-through-units and see-through-movers-perf: the measurement views

Three sealed rooms, each with an opaque twin: the same brushes with every fence
in `DebugTextures/debug_wall_yellow` and every pane in
`DebugTextures/debug_wall_blue`. `tools/gen_see_through_maps.py` writes the
six maps and their capture scenes in `test-fixtures/`.

| Map | View | Eye, map units | Scene pose |
|---|---|---|---|
| `see-through-perf` | Eight fence layers 64 units apart, then a glass wall, each filling the frame | 48 256 128, along +x | position -6.5024 3.2512 -1.2192, yaw 0, pitch 0, fov 100 |
| `see-through-units` | Two hundred sorted units: 128 faces of 48 panes and the 72 planes of twelve water blocks, in five overlapping layers | 64 256 128, along +x | position -6.5024 3.2512 -1.6256, yaw 0, pitch 0, fov 100 |
| `see-through-movers-perf` | Four gates and two glass doors, each half behind the one before it | 48 576 256, along +x | position -14.6304 6.5024 -1.2192, yaw 0, pitch 0, fov 100 |

Every scene is 1920 x 1080 at reflection quality `high`, with 120 warm-up
frames and 960 samples. The movers' scenes also hold all six movers at the start
of their travel with `force_movers`, so every frame shows one pose.

## Measure

On an idle machine, from the workspace root:

```bash
python3 tools/measure_see_through.py perf
python3 tools/measure_see_through.py units
python3 tools/measure_see_through.py movers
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
- **`movers` is a GPU comparison** of the passes that draw movers. See the next
  section before reading its table.

The count of two hundred comes from the brushes: pane faces turned to the eye,
and all six planes of each water block. Nothing touches a pane or a block, so
the build has no reason to cut a face; it would add units if it did.

## What the movers pair compares

From the eye outward the six stand 64 units apart, in this order:

| Mover | x | y | z |
|---|---|---|---|
| `gate_1` | 176 | 624 to 712 | 192 to 320 |
| `gate_2` | 240 | 592 to 728 | 160 to 352 |
| `door_1`, glass | 304 | 520 to 704 | 128 to 384 |
| `gate_3` | 368 | 416 to 648 | 112 to 400 |
| `gate_4` | 432 | 272 to 552 | 80 to 432 |
| `door_2`, glass | 496 | 96 to 416 | 48 to 464 |

Each covers about a fifth of the frame, and the one before it covers about 60%
of it. Together they cover about two thirds of the frame. Behind them is one
plain wall, so the opaque twin hides no room and saves no work that way.

- **`kinematic_brush`** is the movers' colour. The see-through view draws the
  gates here, with their holes. The twin draws all six here, but shades only the
  nearest at each pixel, so the back five shade about 40% of their area each.
- **`fluid_surface`** draws the two glass doors. The twin has no glass, so the
  pass does not run there. Add it to `kinematic_brush` before comparing the two
  views.
- **`depth_prepass`** holds the movers' depth beside the room's, not alone. Only
  the see-through view pays the holes' alpha test there.
- **`forward`** is the room. More of it shows through the see-through view.
- **The three shadow rows** are upper bounds. A see-through mover casts no shadow
  and an opaque one does, so any shadow time belongs to the twin. A row reads
  "not sampled" when its pass did not run.

So the table says what a view of gates and glass costs beside the same view of
plain doors. It does not isolate the alpha test or the blend. The three lights
reach the whole room; the twin's movers also darken its baked light, so the two
frames are lit a little differently.
