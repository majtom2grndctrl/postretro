# stress-seam-a and stress-seam-b: two large levels behind one seamless seam

The scale fixture for seam windows. Each map holds one large hall lit densely
enough that the two levels do not fit the engine's 2 GiB memory target
together, whole. Sized for the seam, they fit with room for a resize.

## How they were made

`tools/gen_stress_map.py` writes both; the layout is in
`tools/stress_seam_pair.py`. Edit that, never the maps: a test compares them
with the generator. The same arguments give the same bytes.

```bash
python3 tools/gen_stress_map.py --preset seam-pair
python3 -m unittest tools.tests.test_stress_seam_pair
```

`--hall-bays NX NY` sizes both halls (18 x 15 by default, 6 x 4 at least).
`-o` takes a stem, so a smaller trial pair goes elsewhere:
`--hall-bays 8 6 -o content/dev/maps/trial`. Its seams then name `trial-a` and
`trial-b`, which the catalog lacks, so a trial pair is for reading sizes, not
for crossing. The command prints a `--start-pose` for each place below.

## Build

One at a time; either takes a few minutes from an empty cache.

```bash
cargo run --release -p postretro-level-compiler --bin prl-build -- \
  content/dev/maps/stress-seam-a.map --no-tui -o content/dev/maps/stress-seam-a.prl
cargo run --release -p postretro-level-compiler --bin prl-build -- \
  content/dev/maps/stress-seam-b.map --no-tui -o content/dev/maps/stress-seam-b.prl
```

Each `.prl` is a local build artifact; do not commit it. The `Seam window` line
of the Build Summary gives the window's lighting and the map's share.
`RUST_LOG=info,seam_share=debug` adds the same in bytes, with each part of the
level load.

Expect warnings that the lightmap pool is above its budget, that the SH deltas
are large and that some cells hold too many primitives for an SH cluster. The
hall is that dense on purpose.

## Layout

From the hall outward. B is the same plan turned half round the seam. A's hall
has cool lights and a column at every bay corner; B's has warm lights, a
quarter of the columns and two tiers of beams.

- **Dense hall**, 95 x 79 x 16 m, one open sightline. It holds 63 static lights
  with shadow masks and 12 pulsing ones. Its columns and beams are too thin to
  hide a cell, so every place inside sees nearly all of it. The pulsing lights
  hang at mid-height and reach only columns and beams: a level loads its whole
  animated lightmap whatever its seam window, and one lit piece of floor costs
  a page.
- **Approach**, 155 m of corridor in seven legs joined at alternating ends. It
  is longer than the seam's generated prefetch region and the 16 m streaming
  lead together, so neither meets the hall from the seam.
- **Court**, at the hallway's near mouth, with a still pool and a loft above
  it. A player looking down at the pool should see the loft only in the reflection.
- **Seam hallway**, bent at both ends so its 16 m middle leg sees neither
  mouth. It is the same, brush for brush and light for light, in both maps, and
  the seam's brushes fill it. No light outside it reaches in.
- **Stub**, a small closed room past the far mouth. It stands where the other
  map's court is, so a crossing player should never reach it.

## Sizes

MiB, from the committed maps. The build prints the window and load figures; the
whole-map pools come from its layer counts and probe bounds through the sizing
rules in `crates/level-format`.

| | A whole | A window | B whole | B window |
|---|---|---|---|---|
| SH | 346.6 | 35.7 | 352.3 | 36.3 |
| Lightmap | 210.0 | 102.0 | 186.0 | 102.0 |
| Shadow masks | 224.0 | 100.0 | 236.0 | 100.0 |
| Loaded whole either way | 180.8 | 180.8 | 180.9 | 180.9 |
| Map's share | 961.4 | 418.5 | 955.3 | 419.2 |

The window's lightmap and mask figures are the smallest pools the engine makes.
Its cells need only 4 lightmap layers in either map, against 27 in A's hall and
24 in B's.

Every level shares another 413.0 MiB. Against the 2048 MiB target:

- both whole: 2329.6, over by 281.6;
- both at window size: 1250.7, 797.3 to spare.

A whole beside B at window size comes to 1793.6. That fits even while A shrinks,
when its old pools and the new ones are held together. Streaming staging comes
on top.

### Measured

Offscreen, from A alone to B alone, at 48 spot shadow slots: one crossing, on
2026-12-27. An offscreen frame makes only part of what levels share, so the
second column counts all 413.0 MiB of it. Both count each level's own streaming staging, up
to 110 MiB a level, which the table above leaves out.

| | Offscreen | With all that levels share |
|---|---|---|
| Highest peak: A whole, its lightmap shrinking, B's pools not made yet | 1497.7 | 1597.4 |
| Both at window size | 1279.2 | 1410.9 |

Five crossings on 2026-12-26, at 96 slots, peaked at 1688.7 to 1705.7
offscreen, 17 MiB apart.

Neither column counts a mod's models, which the device keeps whatever the level.
With the 194.8 MiB the dev mod loads, the highest peak offscreen at 96 slots was
1918.0 to 1934.0 at 1280 x 720 and 1976.7 at 1920 x 1080. That has not been
measured again at 48, which holds 192 MiB less.

A's lightmap, masks and SH shrink in that order, one at a time, and B makes its
pools only after all three. The test that crosses the pair prints every step; it
needs both `.prl` files above.

```bash
cargo test -p postretro-engine --bin postretro-engine -- --ignored --nocapture \
  two_levels_too_big_to_hold_whole
```
