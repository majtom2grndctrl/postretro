# movement--blocking-volumes — plan of record

mode: resumable
status: approved
read at: dc8f0319

## Resume state
- Landed in PR 782, 2026-12-25. Rows 26 to 28 were still with the owner.
- Claim: move-only commit `dc8f0319`, pushed to `origin/main` 2026-12-24. Feature branch: `claude/great-darwin-k8c1px`.
- Source verification: four read-only agents re-opened every symbol the Decisions and Path cite, at `dc8f0319`. The integrator re-read `collision/`, `solid_cells`, the death latch, `pin.rs`, `probe_ledge`, `resolve_drop_position` and `wall_between`.
- Throwaway probes, run 2026-12-24 and removed: item drops past walls, an agent at a dropped enemy's pose, and an agent running along and on top of one, three flush and three overlapping boxes. Everything else here is read, not run.
- After approval every task runs through preflight and review with no per-task check-in. Stop only for a false Decision premise or a material change to a Decision or Acceptance row.

## Unmerged work in the same files
| Brief | State at 2026-12-24 | What it moves under this build |
|---|---|---|
| `see-through-surfaces` | `claude/transparency-translucency-textures-52c79b` at `1c1b87ce`; first stride built, playtests and Mac runs left | `StopRule` on ray and ball casts, section 64, digest epoch 5, and a navmesh pass that drops spans by brush hull (`navmesh_bake/see_through.rs`) |
| `movement--slope-following` | `claude/exciting-sagan-0vypvy` at `f938f82c`; 14 of 16 tasks done | Splits `navmesh_bake.rs` into modules (`walk_grid.rs`, `FloorSpan`), NavMesh version 4, `agent_motion`, `swept`, `substrate` |
| `E25--seamless-seam` | Claimed; its branch has nothing main lacks | Section 63, level install wiring |

Merge `main` before each compiler or controller task and again before review. New code goes in its own files, called from one line in the shared ones.

## Corrections
No false Decision premise. Claims that moved, or that the Path leaves out:

**Runtime**
- Carrying the body kind on `CombinedCollisionWorld` → the casts take its parts (`static_world, movers, poses`), so the kind would never reach them. Body-aware casts go in a new `collision/blocking.rs` and take the whole world. Built: `MovingBody` (`Player`, `Npc`, `Nobody`), a required part of the combined world. The entry points name it again themselves (player tick, teleport and seam arrival, agent steering, each corpse), so a caller that builds the world for something else cannot pass the wrong one. Movement calls only those; the shared ray and ball casts keep their signatures, which `see-through-surfaces` changes.
- "Some movement code rebuilds the world from its parts (`agent_motion`, `teleport`)" → so do `netcode/reconcile.rs`, `tick_start.rs` (respawn), `pin_escape.rs`, and `movement/mod.rs`'s `impl MovementCollisionSource for CollisionWorld`. The kind is required in `new` and in `static_only`, so each one is a compile error until it says whom it serves.
- "Queries outside it" → also `capsule_fits_combined` (teleport, seam and spawn arrival), `PinWorld::sweep_is_blocked`, `blocked_carry` and `is_embedded`, and every `overlaps_static` caller. `PinWorld` is built in five places.
- One combined world serves living, downed and dead agents (`tick.rs` → `tick_corpses`) → `move_corpse` sets the kind per body.
- "Split them by the death sweep's own rule" → `EntityRegistry::npc_death_has_settled`, the engine's one definition of a finished death. Weapons, AI outcomes and hot reload already read it, and leaving a corpse state clears it, so a revived body is held again at once. `npc_is_dead` reads true for a stateless body before the sweep, so that body would sink on the tick of the hit. `settle_corpse` does not read `is_quiescent`; its caller does.
- "a hit already names a `CollisionSource`" → the enum is only `Static` and `Mover`. It gains a volume variant. A drawn surface wins a tie, so a volume flush with a drawn top changes nothing.
- `CollisionWorld::from_level` returns early for a level with no triangles → volumes are installed on both paths.
- `capsule_static_placement_center` places combat slots only. Enemy spawns, like player spawns, query no collision; a spawn inside a volume embeds as one inside a wall does.
- `resolve_drop_position` sees no mover at all, so an item can land behind a closed door today → it takes the combined world. Run: a 0.3 m item passes a 2.5 cm full-height wall and a 1 m low wall from every distance tried. Shipped weapons have a 1 m touch radius and pass only the thin wall, from 0.22 m away, so the tests use a small radius too.
- A drop on a lift today → the item goes through the deck to the floor below when that is in reach, else stays in hand. The row asks for no change, and landing on the deck would be worse alone: dropped items never move, so the lift would leave the item in the air. Items that ride movers are their own feature.
- A held enemy's drop spot is tested with the item's sphere, then used as the agent's capsule centre → with a touch radius smaller than its half height the enemy starts sunk in the floor. Run at 0.1 m: idle, it falls out of the world; walking, it jams. Seat it at its own capsule's rest height, as spawners do, then test that capsule against drawn walls and volumes that stop NPCs. No shipped enemy can be picked up, so the proof is a fixture.

**Compiler**
- `MoverFootprints`' brush-against-span test covers the whole cell square and is conservative → on a slope resting on a wedge volume it would drop the span above. Use the test `see-through-surfaces` built instead: the upright line at the cell centre, plus a cut of each link a hull crosses between two centres, which closes a thin or diagonal wall. Its band starts a step above the floor; ours starts at the floor.
- That test's code is on an unmerged branch → write ours as the general form, `navmesh_bake/hull_solid.rs`, with the band's bottom as a parameter, so the see-through pass becomes a second caller. Whichever brief lands second makes that change and deletes the duplicate.
- "give `wall_between` the volumes too, and probe from the floor" → it probes two heights, so a volume between them is missed. Volumes get an area test over the whole body height instead; drawn walls keep their two probes.
- "Laid out as `Teleporters` is" → that decoder accepts a count of 0. Ours refuses it.
- The shared convex-leaf codec checks counts, bounds and normals, never that the planes enclose anything → the level load also refuses a brush that encloses no space.
- `region_brushes` errors name the entity's number and class, not its position → ours adds the origin, else the brush centre, else the place in the file.
- "Files past 800 lines" → also `pipeline.rs`, `pack.rs`, `map_data.rs`, `prl.rs` and `runtime_movers.rs`.
- `FINGERPRINT_EPOCH` stays: the fold writes nothing when no volume stops players, as `hash_push_forces` does. `NAVMESH_STAGE_VERSION` stays for the same reason.
- `GameConfig.cfg` already draws `*_volume` see-through. Only `editor_tag_gates.rs` and the FGD change.

- "Carry is not swept, so a mover can take its rider through" → true only of a `crush` mover. The others already test a rider's carry (`blocked_carry`) and hold, reverse or displace at a drawn wall, and row 7 asks for the same at a volume, so that is what is built. The build warning stays: a yielding mover stuck at an invisible wall is a mistake too. `entity_model.md` §7 has the old line; corrected at landing.
- "The shared convex-leaf resolver" → it now refuses a brush under 1 mm thick, for every class that uses it: no body could be stopped by one, and its faces could not be rebuilt. No map in the repo has one.
- Measuring row 25 found a square in the parser: a brush resolved on its own recomputed every face plane in the map, so 2,000 volumes took 8 s. Older than this work, and shared by fluids, teleporters and seams. Fixed in `parse/side_polygons.rs`: 0.7 s, same bytes.
- Review found the shared brush clipper (`collision/polytope.rs`, older than this work) could throw a corner tens of metres past a sloped brush, about 1 in 25 to 1 in 200 of the shapes tried. Until now it only measured volume, to rank overlapping regions; here it builds walls. Fixed, so a region measured wrongly before can now rank differently.
- Review also found, all fixed with a test that fails without the fix: an item thrown in mid-jump crossed a barrier the player could not, because the drop check gave the body a step it lacks in the air; stairs and sloped tunnels kept a small item in hand; an enemy dodging a mover was sent to stand on a volume; and a thin stub standing against a wall or another volume cut no navmesh link, so routes used a gap too narrow for the body.
- Left as they are after review:
  - Over falling ground, or on a ramp, a drop can pass a wall the player cannot step over. Its top is never more than a step (0.55 m) above the player's feet or the ground at its foot, so the player can jump it.
  - A thin stub leaning into the wall behind it can leave a gap a little too narrow for the body, and a turned wall built in layers can lose a narrow doorway. Both come from the 0.25 m navmesh grid.
  - The build does not warn of a volume at a `level_seam` arrival or a seamless teleporter.
- The enemy placement warning (24b) was wired up by two separate calls that no test covered → the level install now takes the volumes as a required handle (`WorldInstallHandles::npc_volumes`), so leaving them out does not compile.
- Found while testing row 14, and not caused by volumes: `find_path` returns no route round the end of a plain drawn wall, for 62 to 66% (by wall thickness) of 9,000 start and goal pairs on a 12 m floor with one drawn wall at default nav settings. The repair that keeps a path a radius off portal ends gives up where erosion crowds them. `movement--slope-following` already fixes it (`nav/path/rounding.rs`), so nothing here duplicates that; the route tests use pairs today's search can join.

**Merged with main at landing (2026-12-25, `fae7049b`, after 0.4.0 and `see-through-surfaces`):**
- This brief landed second, so it folded the two navmesh passes into `navmesh_bake/hull_solid.rs`, as planned above. A hull now says whether its faces are drawn. A see-through brush blocks from a step above the floor and its top is floor; a volume blocks from the floor and its top is not. `see_through.rs` keeps the brush list and its cache key. `a_pane_and_a_volume_that_meet_leave_no_way_between_them` pins the two together.
- The first fold measured see-through brushes as volumes are. A review of it found routes through a low mesh on a kerb and closed doorways with trimmed jambs. Each kind now keeps its own measurements. Over 17,973 random layouts of see-through brushes, a throwaway test found the folded pass and main's writing the same bytes, so no map rebakes. `a_low_mesh_on_a_kerb_closes_the_way_though_each_is_a_step_high` and `a_turned_glass_doorway_with_trimmed_jambs_stays_open` keep the two cases.
- Body queries stop at every surface class. Shot and sight queries name a `StopRule` and meet no volume.
- The level install became stages → the volumes that stop NPCs are set in the first, before anything is placed, and the warning for map-placed enemies runs after the archetype sweep.
- Every map now carries section 64, so PRLs from `dc8f0319` no longer compare. Row 18's baseline is `fae7049b`'s compiler.

**Risk settled by fixture:** the walk between two grid columns follows the drawn floor (`navmesh_bake/floor_profile.rs`), so a step is two level runs and not a slope. Both cases come out right at every riser position tried. The risk as it stood: a volume tucked inside a drawn step, or a thin one at a riser's foot. The body's sweep between two floors slopes. Started at the floor, it clips the first, which should block nothing. Started at the higher floor, it misses the second, which should block. Task 8 pins both with fixtures and must get both right. If it cannot, the miss goes to the owner, not into the code.

## Delegated answers
- Does the loader rebuild each volume's faces, or does a query sweep the planes? — **It rebuilds the faces**, once at level load, into one collision mesh per kind of body stopped. Every capsule cast, exact contact and overlap tolerance is then the code drawn walls already use, so "a static wall of that shape" holds by construction. `postretro-collision` clips the faces; parry stays in physics. The planes answer only "is this point inside", through that crate's tree. A kind with no volumes has no mesh and costs one branch. Faces buried where volumes meet or overlap stay in the mesh: run, an agent moved along and on top of flush and overlapping boxes as it did on one, with no catch and no step in height.

Clarifications, same meaning:
- **What an item may not pass** (AC 12): whatever stops the pawn's own capsule, carried a step's height above the ground (or at its feet, when a jump has them higher) from the pawn to the drop spot. So a waist-high wall or a window sill now keeps a drop on the near side, and a curb does not. An item never comes to rest on a volume's invisible top.
- **"Inside" for the warnings** (AC 23): a teleporter's arrival is the point the mapper placed. `player_spawn` is stored at the feet, 24 map units below its authored origin, so the test is the line between the two. A spawn standing on a volume's top stays quiet.
- **A spinning mover's path** (AC 24): the hull of its brushes between one 5° step and the next, swept along each leg, so nothing thin falls between steps. A mover that neither travels nor spins has no path.
- **"No body ends a tick deeper"** (AC 10): the shipped check exempts what a mover does to a body (`movement.md` §1), and so does this row.
- **Parity "by shape"** (AC 20): bounds and planes, in map order, of the volumes that stop players.

## Owner rulings
- 2026-12-24: plan approved, with two warnings added to the brief. A player spawn is tested from its feet up to its placed point. The engine warns when it places an enemy inside a volume that stops it (row 24b).

## AC-to-proof
Rows are numbered in the brief's order. Row 24b joined later and keeps the other numbers steady. Kinds:
- **unit**: a `#[test]` in the owning crate.
- **compile**: a small map through `prl-build`.
- **sim**: headless physics, sim, AI or netcode test.
- **baseline**: also needs PRLs from the compiler before this work, and fails without them.

No row needs restatement.

| AC | Row | Proof | Status | Result |
|---|---|---|---|---|
| 1 | Whom each kind stops; blank key | compile `blocking_volumes_compile`, sim player and enemy walk | achievable as stated | pass: `a_player_walks_into_the_volumes_that_name_players_and_through_the_rest`, `a_walking_enemy_is_stopped_by_the_volumes_that_name_it_and_by_no_other`, `blocks_names_whom_a_volume_stops_and_absent_or_blank_stops_both`; on a compiled map, `each_bay_of_the_dev_map_stops_the_bodies_it_names_and_no_shot` |
| 2 | Bad `blocks`, no brushes: build fails, named and placed | unit `parse/blocking_volumes`, compile | achievable as stated | pass: `a_bad_blocks_value_and_a_volume_without_brushes_fail_the_build_by_name`, and the parser's error tests |
| 3 | Boundary holds a player in every state, and an enemy | sim, overlap check armed | achievable as stated | pass: `a_boundary_holds_a_player_however_it_arrives`, `a_boundary_holds_an_enemy_however_it_is_moved` |
| 4 | No vault onto a volume | sim, beside `vault_tests` | achievable as stated | pass: `a_volume_of_vault_height_offers_no_vault_where_a_drawn_block_does`, `a_volume_on_a_drawn_block_refuses_the_vault_onto_it` |
| 5 | Stands on top; cannot stand up under one | sim | achievable as stated | pass: `a_player_lands_on_a_volumes_flat_top_and_stands_there`, `a_crouched_player_stands_up_only_once_no_volume_hangs_over_them` |
| 6 | Teleport and seam arrival | sim, beside `teleport_arrival_tests`, `seam_arrival_tests` | achievable as stated | pass: `a_teleport_into_a_volume_…` and `a_seam_arrival_into_a_volume_that_stops_players_is_refused_as_one_into_a_wall_is` |
| 7 | Mover pushes and carries, both kinds | sim, `pin_test_fixtures` rig | achievable as stated | pass: `a_mover_answers_a_volume_as_a_wall_for_the_bodies_it_stops_and_as_nothing_for_the_rest` |
| 8 | Downed on top, gets up, walks off | sim. Relies on today's route snap, so the top is at most about 0.75 m wide by arithmetic | achievable as stated | pass: `a_downed_enemy_stays_on_a_volume_and_walks_off_when_it_gets_up`, downed with health left and by the killing hit. The test empties its health directly; it does not fire a shot |
| 9 | Dead falls through after settling; never pinned | sim, with and without life states | achievable as stated | pass: `an_enemy_killed_for_good_falls_through_from_the_tick_after_its_death_settles`, `a_crusher_pins_a_downed_enemy_against_a_volume_and_never_a_dead_one` |
| 10 | No body ends a tick deeper | overlap check armed in every row above | achievable as stated | pass: asserted every tick in the tests of rows 3 to 9, and in `a_body_a_yielding_mover_holds_for_ends_no_tick_in_the_volume` |
| 11 | Shots, splash, strike, sight and host check pass | sim per query, plus a source gate | achievable as stated | pass: a `…through_every_kind_of_volume…` test for each query, each stopped by a drawn box, in sim, ai and netcode; the source gate `code_that_moves_a_body_asks_only_queries_that_name_it` |
| 12 | Item drops | sim, `touch` drop tests | achievable as stated | pass: `an_item_never_lands_past_what_stops_the_pawn`, `an_item_never_lands_in_a_pit_a_volume_covers`, `an_item_drops_past_what_does_not_stop_the_pawn`, `an_item_dropped_in_mid_jump_…`, and the lift test |
| 13 | Held enemy drop | sim, fixture enemy, stepped after landing | achievable as stated | pass: `an_enemy_dropped_before_a_volume_that_stops_it_lands_clear_and_stays_out`, `an_enemy_with_no_clear_spot_ahead_stays_in_hand` |
| 14 | Routes round, unreachable, thin, low and high | unit bake, sim route | achievable as stated | pass: `an_enemy_walks_round_a_volume_across_its_way`, `an_enemy_reports_its_target_unreachable_when_a_volume_closes_the_only_way`, `a_wall_one_unit_thick_closes_the_corridor_wherever_it_stands_on_the_grid`, `only_a_volume_a_body_cannot_walk_under_closes_the_way` |
| 15 | Lift to landing | unit bake, `mover_links` | achievable as stated | pass: `a_thin_volume_between_a_lift_and_its_landing_breaks_the_link` |
| 16 | Own top has no route; drawn floors above keep theirs | unit bake | achievable as stated | pass: `a_volumes_own_top_carries_no_route_however_low_…`, `drawn_floors_above_a_volume_keep_the_routes_they_have_without_it` |
| 17 | Cold bakes identical; warm equals cold | compile | achievable as stated | pass: `cold_builds_agree_and_a_warm_build_after_each_edit_equals_a_cold_one` |
| 18 | Only the new section and the navmesh change; none = today's bytes | compile, and baseline | achievable as stated | pass: `volumes_change_no_section_but_their_own_and_the_navmesh`; six maps with none match the compiler before this work in every section, by `blocking_volumes_baseline`, an ignored test that needs PRLs from it: `dc8f0319` before the merge, `fae7049b` after |
| 19 | Sealed only by a volume still leaks | compile | achievable as stated | pass: `a_room_sealed_only_by_a_volume_leaks` |
| 20 | Parity by shape and by who is stopped | unit `level_content_digest_*`, compile | achievable as stated | pass: four `level_content_digest_*` tests; on compiled maps, `compiled_maps_match_for_co_op_unless_a_volume_that_stops_players_differs` |
| 21 | Client and host agree under latency | sim, `predict_reconcile_harness_*` on `mandated_link` | achievable as stated | pass: eight scenarios in `predict_reconcile_harness_blocking_volumes.rs` |
| 22 | Each wire fault refused and named | unit `level-format`, loader | achievable as stated | pass: `level-format` `blocking_volumes/tests.rs`, one test per fault; `blocking_volumes_malformed_section_fails_the_load_naming_the_fault` |
| 23 | Spawn and arrival warnings | compile, log capture | achievable as stated | pass: `blocking_volume_warnings/tests.rs`; from a build, `a_build_warns_once_of_each_volume_a_player_starts_in_or_a_mover_crosses` |
| 24 | Mover path warning | unit overlap, compile | achievable as stated | pass: the mover tests in `blocking_volume_warnings/tests.rs`, and the build test of row 23 |
| 24b | Enemy placed inside a volume | sim, map-placed and spawner, log capture | achievable as stated | pass: `blocked_placement_tests.rs`; through the level install, `install_reports_a_map_enemy_in_a_volume_and_its_spawners_report_theirs` |
| 25 | Movement per tick, navmesh bake time, no second shape | ignored timing test, release; `None` meshes asserted | measure and report | measured, 2,000 volumes against none: player 6.3 against 5.4 µs a tick, 32 enemies 0.33 against 0.23 ms, navmesh bake 7.7 to 12.2 against 0.8 to 0.9 s. The same walls drawn: 5.3 µs, 0.28 ms, 11.4 to 12.9 s. No volumes, no second shape: `a_level_without_volumes_for_a_kind_builds_no_shape_for_it`. No target was set |
| 26 | Owner plays the dev map | owner, in-engine | manual | outstanding: owner. The dev map's README has the walkthrough |
| 27 | TrenchBroom and overlay | owner | manual | outstanding: owner. The overlay is Alt+Shift+B in a `dev-tools` build |
| 28 | Two-machine co-op | owner | manual | outstanding: owner. The dev map's README has the commands |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | The brief's first slice: the runtime side with a hand-built volume, player only: the boundary row, and hitscan through it (3 for the player) | integrating executor | — | done: `movement/blocking_volume_tests.rs`, `collision/blocking_tests.rs`; physics, collision, sim, ai, netcode, level-format, xtask suites pass |
| 2 | Section 66: codec, faults, loader field, install into `CollisionWorld` on both paths, digest fold (20, 22) | delegated | 1 | done: `level-format` `blocking_volumes/tests.rs`, `level-loader` `prl_blocking_volumes.rs`, `physics` `blocking_level_tests.rs`, engine `blocking_volume_digest.rs`; those four suites pass. Row 20's compile proof waits for 7 |
| 3 | Enemies and the remaining player queries: agent motion, combat slots, vault refusal, stand-up, teleport, seam and respawn arrivals, overlap check; a source gate that movement and pin code call only body-aware casts (3–6, 10) | integrating executor | 1 | done: physics `movement/blocking_volume_tests.rs`, `agent_motion/blocking_volume_tests.rs`; sim `agent_steering/blocking_volume_tests.rs`, `combat_positioning/blocking_volume_tests.rs`; xtask `moving_body_gates.rs` |
| 4 | Movers, and downed against dead: pin, push, carry, escape, `move_corpse` (7–9) | integrating executor | 3 | done: physics `pin_volume_tests.rs`, sim `agent_steering/blocking_volume_tests.rs` |
| 5 | What passes: one test per query and kind, with a drawn-wall control (11) | delegated | 3 | done: `blocking_volume` tests in sim (`sim/`, `weapon/`, `combat_positioning/`), ai and netcode, one per query and kind, each with a drawn-wall control |
| 6 | Item and held-enemy drops, and the enemy placement warning (12, 13, 24b) | delegated | 3 | done: `physics` `collision/carry_tests.rs`; sim `drop_placement_tests.rs`, `held_enemy_drop_tests.rs`, `blocked_placement_tests.rs`; engine `lifecycle_blocked_placement_tests.rs` |
| 7 | Compiler: baseline PRLs from `dc8f0319` first, then parse and route, errors, section write, FGD and editor gate, isolation and leak rows (1, 2, 18, 19) | delegated | 2 | done: `parse/blocking_volumes.rs`, `tests/blocking_volumes_compile.rs`; `blocking_volumes_baseline.rs` against `dc8f0319`: six maps, every section byte-equal; xtask and `postretro-cli` FGD gates |
| 8 | Navmesh: span removal, link cut, lift links, stage key (14–17) | integrating executor | 7 | done: `navmesh_bake/blocking_volume_tests.rs`, `floor_profile.rs`; sim `blocking_volume_route_tests.rs`; warm equals cold in `blocking_volumes_compile.rs` |
| 9 | Build warnings: spawns, arrivals, mover paths (23, 24) | delegated, beside 8 | 7 | done: `parse/blocking_volume_warnings.rs` with its tests, `convex_overlap.rs`, `mover_sweep.rs`; `blocking_volumes_compile.rs` builds a clean map and one that triggers all three |
| 10 | Co-op: volumes in the latency harness (21) | delegated | 2, 3 | done: `predict_reconcile_harness_blocking_volumes.rs`, eight scenarios, seven on both links |
| 11 | Dev-tools overlay with its toggle, dev map and README, end-to-end run of all three kinds (1, 26–28 ready to play) | delegated | 8 | done: `render/blocking_volume_diagnostics.rs` (Alt+Shift+B), `blocking-volumes-test.map` and README; `startup/blocking_volumes_surface_tests.rs` compiles, loads and installs that map |
| 12 | Measurements (25), into `measurements/blocking-volumes/` | integrating executor | 8 | done: `measurements/blocking-volumes/`; 32 enemies among 2,000 volumes cost 0.1 ms more a tick, 0.3 ms pressed against them; the navmesh takes no longer than for the same walls drawn |
| 13 | Author docs: `docs/level_design.md`, `docs/map-agent-guide.md`, changelog | delegated | 11 | done: `docs/level_design.md` and six pages beside it; the agent guide's commands run in `postretro-cli` tests |
