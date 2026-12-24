# Cost of blocking volumes

What `blocking_volume`s add to a tick of movement and to a build, for a level with none
and one with 2,000 (`entity_model.md` §7). Measure and report: no target was set. The
same walls drawn as level geometry are the comparison that matters, since a volume
replaces a wall.

## Result

Mean time per tick over three rounds, on a 128 m floor. The 2,000 walls stand 2.75 m
apart, so a body always has some near it.

| Bodies | No walls | 2,000 volumes | Same walls drawn |
|---|---|---|---|
| Player, passing walls | 5.4 us | 6.3 us | 5.3 us |
| Player, running into walls | 7.5 us | 19.1 us | 18.3 us |
| 32 enemies, passing walls | 0.23 ms | 0.33 ms | 0.28 ms |
| 32 enemies, walking into walls | 0.21 ms | 0.53 ms | 0.43 ms |

| Once | No walls | 2,000 volumes | Same walls drawn |
|---|---|---|---|
| Navmesh bake | 0.8 to 0.9 s | 7.7 to 12.2 s | 11.4 to 12.9 s |
| Whole compile | 0.9 to 1.0 s | 8.5 to 13.2 s | 14.2 to 15.7 s |
| Shapes built at level load | none | 17 ms | part of the level's own |

- **A level with no volumes pays nothing.** It builds no second shape
  (`a_level_without_volumes_for_a_kind_builds_no_shape_for_it`).
- **2,000 volumes add 0.1 ms a tick for 32 enemies walking among them,** and 0.3 ms with
  every one pressed against a wall: 0.6 % and 1.9 % of a 60 Hz tick. The same walls drawn
  cost 0.05 and 0.2 ms. The rest is the second mesh each sweep asks.
- **The navmesh time is the walls', not the volumes'.** The bake cuts the floor into
  8,184 regions round the volumes, and takes at least as long round the walls drawn.
- **Parsing had a square in it.** The first run spent 8 s parsing 2,000 volumes: each
  brush resolved on its own recomputed the plane of every face in the map. Fluids,
  teleporters and seams took the same path. `parse/side_polygons.rs` now looks only at the
  brush asked about: 0.6 to 0.8 s, and the compiled files are byte-identical.

## Method

- Machine: 4-vCPU cloud container, nothing else running. Bake times swing by half between
  runs on it; tick times by a tenth.
- Ticks: `cargo test --release -p postretro-sim --lib two_thousand -- --ignored
  --nocapture --test-threads=1`. It times `agent_steering::tick` for the crowd and the
  player's movement tick, 1,800 ticks a run, walking straight at a point with no routes, so
  the paths do not differ. Enemy thinking is not in it.
- Builds: `python3 gen_map.py 2000 blocking_volume 6 > maps/volumes.map` (`worldspawn` for
  the walls drawn, a count of 0 for none), `textures` linked beside `maps`, then
  `prl-build maps/volumes.map -o volumes.prl --no-tui --no-cache --sh-probe-spacing 8
  --lightmap-density 0.5`, reading its stage table. These maps hold no lights, so the
  navmesh dominates; a real level's light bake dwarfs it.
