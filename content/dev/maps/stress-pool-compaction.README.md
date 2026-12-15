# stress-pool-compaction: a small map dense in small lightmap blocks

A fixture for `streaming-frame-bounds--lightmap-pool`. Four rooms on one
storey hold 400 crates, which carve them into many small cells. Baked at
0.04 m lightmap texels, the level carries 1,663 lightmap cell blocks that
together cover about 3.4 pool layers, so a streamed lightmap pool of four or
five 2048² layers holds a few hundred blocks per layer.

## How it was made

```bash
python3 tools/gen_stress_map.py --grid 2 2 1 --crates 100 --lights static --seed 1 \
  -o content/dev/maps/stress-pool-compaction.map
```

The generator writes no data-script sidecar for these options. On Windows it
writes CRLF line endings; the committed map is LF.

## Build

```bash
cargo run -p postretro-level-compiler -- content/dev/maps/stress-pool-compaction.map \
  --lightmap-density 0.04 -o content/dev/maps/stress-pool-compaction.prl
```

The build takes about two and a half minutes. The `.prl` is a local build
artifact; do not commit it. The Build Summary's pool line reads:

```text
Lightmap pool memory: 48.0 MiB at 16 m lead (how far ahead of the camera lightmaps load), 5 lightmap and 2 shadow mask layers, sized from a worst case of 4 and 1
```

## Routes

Generate both routes with `--steps 300` and the default seed:

```bash
cargo run -p postretro-cli -- generate-camera-route content/dev/maps/stress-pool-compaction.prl \
  --kind far-point --steps 300 -o <dir>/far-point.txt
cargo run -p postretro-cli -- generate-camera-route content/dev/maps/stress-pool-compaction.prl \
  --kind smoothed --steps 300 -o <dir>/smoothed.txt
```

## Own-sizing run: no compaction

Played at the level's own sizing, the pool starts at 5 layers and never
grows. Each route walks it with only downward repacks: 2 on each route, and
no compaction. At most about 1,200 blocks are mandatory at once, about 2.4
layers of texels in a 5-layer pool.

```bash
POSTRETRO_CPU_TIMING=1 cargo run -p xtask -- run --features dev-tools -- \
  content/dev/maps/stress-pool-compaction.prl --camera-route <dir>/far-point.txt \
  --camera-route-report <dir>/far-point.playback.json
```

## Growth run: the seeded pool grows, then compacts

`--lightmap-first-generation 2,2` starts the pool at 2 layers. The first
route frames grow it once, to 4 layers, sized from the demand targeted then,
and it keeps that size for the level. At 4 layers, holding 1,100 to 1,450
blocks, the pool compacts about ten times on each route. Where a hold lands
shifts the sequence, so the count varies a little from run to run.

```bash
POSTRETRO_CPU_TIMING=1 cargo run -p xtask -- run --features dev-tools -- \
  content/dev/maps/stress-pool-compaction.prl --camera-route <dir>/far-point.txt \
  --camera-route-report <dir>/far-point-grown.playback.json --lightmap-first-generation 2,2
python3 tools/playback_trace_reduce.py stages --record <dir>/far-point-grown.playback.json
```

The stages summary charges each compaction frame to `lightmap_drain`, with
`lightmap pool compaction x<copies>` in its drains column.
