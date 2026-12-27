# sky-perf: the sky's cost against a lit wall

One sealed room and its twin. In `sky-perf` the east wall's inner face wears the
example sky, `sky/rooftop`; in `sky-perf-brick` it wears
`test/concrete_brick_flat`: lightmapped, with normals and specular, and no
dynamic light, relief or gloss. That one face fills the view of both scenes.
`tools/gen_sky_perf_maps.py` writes the maps, their scenes in `test-fixtures/`,
and both textures. It also writes `sky-water`, a wider room with still water from
the shore to a wall in the same sky, for looking at the mirrored sky.

| Eye, map units | Scene pose |
|---|---|
| 896 768 200, along +x | position -19.5072 5.08 -22.7584, yaw 0, pitch 25, fov 100, 1920 x 1080 |

The pitch puts both cloud decks behind both skylines over most of the frame.

## Measure

On an idle machine, from the workspace root:

```bash
python3 tools/measure_sky.py --build
python3 tools/measure_sky.py --stills
```

The first prints the `sky` pass beside the brick's `forward` pass, at rest and
mid collapse, and their ratio; then one layer, four, skipping off, and both decks
tilted. The second captures the sky at rest, mid blackout, mid collapse and mid
strike, then the same over the water, with the planar mirror on. Frames and reports go to `target/captures/sky/`.

- **The gate is three times the brick.** Past it, work on the sky pauses to look
  for savings, and the picture is not traded for the number.
- **A figure is a median of timing windows**, each the mean of up to 120 frames:
  the renderer reports no single frame's time.
- **A run that shared the machine is done again.** The script waits for compilers
  and other engines, and watches for them while it measures.

The sky is the dev mod's own: `skies.ts` and `skies/`, which `materials.toml`
puts on `sky/rooftop`. `prl-build` bakes it into the map, so build the maps again
after changing it, with `scripts-build` beside `prl-build`. A scene's `sky` block
sets its controls by name, keeps some `layers`, tilts the decks, or turns
`skipping` off.
