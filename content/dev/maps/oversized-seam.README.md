# oversized-seam-a and oversized-seam-b: a seam far too big

A designer's mistake, built on purpose. The seam `oversized_seam` is a whole lit
hall, and its authored `level_seam_prefetch` brush starts the next map loading
only at the door. The wait at the door should be long, and nothing else should
go wrong: no hitch on the swap frame and no missing light after it.
`horde-seam-a` and `-b` cover a seam of the expected size.

## How they were made

`tools/gen_stress_map.py` writes both; the layout is in
`tools/oversized_seam_pair.py`. Edit that, never the maps: a test compares them
with the generator. The same arguments give the same bytes.

```bash
python3 tools/gen_stress_map.py --preset oversized-seam
python3 -m unittest tools.tests.test_oversized_seam_pair
```

`--hall-bays NX NY` sizes both halls (10 x 10 by default, 4 x 4 at least; a bay
is 9.75 m). `-o` takes a stem, so a trial pair goes elsewhere. A trial pair's
seams name maps the catalog lacks, so it is for reading sizes, not for crossing.

## Build

One at a time:

```bash
cargo run --release -p postretro-level-compiler --bin prl-build -- \
  content/dev/maps/oversized-seam-a.map --no-tui -o content/dev/maps/oversized-seam-a.prl
cargo run --release -p postretro-level-compiler --bin prl-build -- \
  content/dev/maps/oversized-seam-b.map --no-tui -o content/dev/maps/oversized-seam-b.prl
```

Each `.prl` is a local build artifact; do not commit it. Lightmaps are coarse,
0.08 m a texel, to keep the bake short. Warnings about large cells or a large
seam are expected.

## Layout

From the hall outward. B is the same plan turned half round the seam.

- **Hall**, the seam: 98 x 98 x 20 m, about 3,000 blocks of 4 x 4 x 4 probes. It
  holds 25 point lights and 4 spots that cast moving shadows, 16 baked-only fill
  lights, 16 lights that pulse or flicker, and a lift that never stops. The hall
  is the same, brush for brush and light for light, in both maps.
- **Doors**, one at each end of the hall. Both spawn shut and open on use from
  either side, then close by themselves. With both shut, nothing in the hall
  sees out. An open door does, so step back from a door to let the swap happen.
- **Prefetch region**, one slab in the short passage outside the near door.
- **Approach room**, 23 m square, past the near door. It holds the player start
  and the speed bump: in A a cover wall, in B two pillars under a higher roof.
- **Stub**, a small closed room past the far door.

The lift starts again from the floor in the next map, so it jumps at a swap.

## Size

The window holds the whole hall, so it is close to the whole map. From the
build's `Seam window "oversized_seam"` line, the same for both maps:

- 539.3 MiB of lighting in the window;
- 628.6 MiB for the map's share, of the 817.5 MiB each side may use.

If a larger hall makes the build warn that a share is over, shrink it.

## Start poses

The command prints a `--start-pose` for each.

| Pose | Where |
|---|---|
| `start` | the player start |
| `near door` | outside the near door, inside the prefetch region |
| `hall door` | just inside the near door, facing across the hall |
| `middle` | the middle of the hall |
| `lift` | beside the lift |
