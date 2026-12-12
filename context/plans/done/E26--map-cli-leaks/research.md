# E26--map-cli-leaks — research

Read at 1f9cf67f0. Findings that inform the brief's decisions; the brief concludes, this file argues.

## Where the code stands

| Fact | Symbol | Consequence |
|---|---|---|
| The outside floods from one probe a unit past the map's bounds, over the full tree's portals | `visibility::find_exterior_leaves`, called from `pipeline/runtime_cells.rs` `full_exterior_flood` | The flood already marks every leaf it reaches; seeds and a parent record are all a leak test adds |
| The flood runs with the partition, ahead of face extraction and every lighting stage | `full_exterior_flood`; pipeline order in `pipeline.rs` `run_after_parsing` | A leak-only mode stops in seconds, before the bake |
| The only leak warnings fire when no interior empty leaf remains, or when the probe lands in solid; neither names a place | `find_exterior_leaves` | A leaking room added to a sealed map vanishes silently (leak notes) |
| Portals are not clipped to the world box | `portals.rs` `make_node_portal` | Portal centres near the void reach ±8192 m in a ±41 m map; a printed path stops at the map's bounds |
| Shared stages work in engine metres, Y-up; the Quake front end owns the transform | `build_pipeline.md` §Source-format neutrality; `parse.rs` `quake_to_engine`, `map_format.rs` `units_to_meters`, `format/quake_map/entity_origin.rs` | Map-unit output is the front end's job, not the tool's; no inverse exists yet, and a `player_spawn` is held at its feet |
| The probe sits 1 m past a world box that already carries 1 m slack past the brush bounds | `partition/brush_bsp.rs` `world_aabb_from_brushes`; `visibility::find_exterior_leaves` | Probe in solid needs an oblique brush plane between the box corner and the probe; the refusal row's fixture is built that way, or the refusal is proved on a synthetic tree and the tool's mapping to `refused` separately |
| The tool links the compiler crate for helpers only | `verbs/edit/light.rs` (light translation), `model_textures.rs` (texture bake) | Running a pipeline stage in-process would be a first; the leak verb runs `prl-build` instead |

## Seeds

Entity seeds are necessary, not sufficient (leak notes, trap 2): the interior portal graph can split, so a room's leaves flood while every entity's leaf stays dry. A room an agent just built holds no entity at all. So seeds include points the caller names, `--from`.

## Why the void flood, not the exterior set

Today the build's exterior set is the void flood. The leak notes name the id-Tech fill as the proper fix for silent culling: exterior is void-reachable less entity-reachable, so a leaking room keeps its geometry. Under that fill a leaking entity's leaf is no longer exterior. A leak test reading the exterior set would then report nothing; one computing void reach itself keeps working.

## Ordering pins

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| R1 | A leaking room whose only entity is a `player_spawn` resting on its floor, beside a crate standing on the same floor | Seed point is the canonical feet, on the floor plane | The spawn is tested as in empty space (on-face tolerance, as buried lights), leaks, and is named by its authored-origin descriptor |
| R2 | Two lights at one origin and a third light, all in one leaking room, plus one `--from` point | Three entity seeds sharing one path, one `--from` | Three entity records, each entity once under its own descriptor (`~N` where shared); entities in file order, then `--from` in argument order; `.pts` holds the first record's path |
| R5 | A sealed box whose opening is cut through its outermost wall | The opening's portal centre lies on the brush bounds' face | The centre is kept; a centre is outside only past a tolerance |

## Commitments this brief inherits

| Commitment | Source |
|---|---|
| Leaks stay with `prl-build`; the tool runs it and translates | design doc §2, §4.7 |
| A leak path and point file, with a hard-error opt-in, were claimed by an older draft | `drafts/geometry-integrity-validation` item 5; `plans/done/lightmap-reach-cull` |
| Exit statuses and `--json` error kinds of the map CLI | `build_pipeline.md` §Map editing |
| Game-neutral: no game name in code, defaults or docs | design doc §3 |
