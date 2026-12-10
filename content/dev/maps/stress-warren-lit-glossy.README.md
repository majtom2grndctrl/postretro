# stress-warren-lit-glossy: a 157-room lit warren, every surface glossy

A routine and scale fixture for `reflection-probe-bake-optimisation`. It is
`stress-warren-lit.map` with every brush texture swapped for a glossy-capable
one from `test/`, so `prl-build --glossy-reflections` places reflection
probes on its floors, walls and ceilings. Geometry, entities and brush order
match the source map, so hand-placed content and every brush index carry over.

## How it was made

A rename pass rewrote texture names in place, one fixed glossy name per source
name, and touched nothing else: planes, texture axes, scales and entities are
byte-identical. Each glossy texture has both `_p` and `_s` siblings, so its
texels pass the reflection floor. The source map's `50-free-textures` names
map as follows (the same table serves both glossy maps). The table lists
source names without the pack prefix: the source maps spell each as
`50-free-textures/<name>`, and the glossy maps spell each glossy name as
it appears in the table, `test/<name>`.

| Source | Glossy |
|---|---|
| `concrete_pavement_036`, `concrete_stone_023` | `test/concrete_carved_gloss` |
| `concrete_pavement_038`, `concrete_stone_027` | `test/concrete_satin` |
| `concrete_pavement_040`, `concrete_stone_035` | `test/concrete_tile_grout` |
| `concrete_pavement_042` | `test/concrete_carved_tinted_gloss` |
| `concrete_stone_021`, `wood_bark_047` | `test/metal_polished` |
| `concrete_stone_022`, `wood_bark_046` | `test/metal_satin_tinted` |
| `concrete_stone_025` | `test/metal_smoothness_ramp` |
| `concrete_stone_029`, `wood_bark_048` | `test/glass_gloss_tiles` |
| `concrete_stone_031` | `test/metal_fade_band` |
| `concrete_stone_033` | `test/metal_mirror_tinted` |

`concrete_satin` reflects nowhere (its `_p` sits under the floor), so its
faces highlight only. The committed glossy map is a copy of
`stress-warren-lit.map` with the table's renames applied; no swap script is
committed. To pick up a later change to the source map, copy the source map
over the glossy one, then find-and-replace each whole source token
(`50-free-textures/<name>`, prefix included) with the whole glossy token in
the table's right column (`test/<name>`). Rebuild and check that the
`[ReflectionProbes] glossy census:` line still reports probes.

## Build

```bash
cargo run -p postretro-level-compiler -- content/dev/maps/stress-warren-lit-glossy.map \
  --glossy-reflections --no-tui -o content/dev/maps/stress-warren-lit-glossy.prl
```

The `.prl` is a local build artifact; do not commit it. The build logs a
`[ReflectionProbes] glossy census:` line with the probe estimate.
