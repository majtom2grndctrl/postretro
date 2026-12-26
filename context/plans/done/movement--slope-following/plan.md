# movement--slope-following — plan of record

mode: resumable
status: done (landed 2026-12-26; owner checks 48 on Windows and 49–52 outstanding)
read at: b8770db0 (no engine source changed since the brief's 176f3583)
branch: `claude/exciting-sagan-0vypvy`

## Owner rulings (2026-12-23)

The owner approved this plan with each recommendation below, and added R4. All four are in the brief.

- **R1. A leap with no route stands**, dropping any route it held, and lands only on ground its NPC would route over. The brief had said it stands "as today", which was false: a failed replan in `agent_steering::tick` keeps the path the agent held, so a chasing enemy followed its old route through the leap.
- **R2. Enemies have no run-up.** Their steering eases to its target in about an eighth of a second, with no ground friction or jump. Acceptance 9 now lists what an enemy does instead of pointing at the player rows.
- **R3. Footsteps leave acceptance 49.** `audio.md` says they have no source event yet.
- **R4. Added: a script reload reaches a live player at any world height** (acceptance 18, task 9).

## Corrections

Path and source:

- "Step-up **still** ends at the shipped limit" → `step_up_limit` bounds only the vault's probe today; shipped `swept::step_up` never checks contact height and climbs a 0.55 m ledge, as `research.md` says. The Decision's meaning holds: this build makes step-up obey that limit. Ledges between 0.51 m and about 0.6 m that a pawn climbs today are refused.
- "Turn the wish in `normal_intent`…", and the jump's down-cast → `movement.md` §4 lets no intent query collision, and `dash_intent` holds no collision handle. One stage before the intent, beside the vault probe in `movement/mod.rs`, casts once from the tick-start pose after `apply_mover_carry` and hands the face to every intent.
- "Set vertical velocity from the floor normal" → five later steps in `integrate_collision` test or clear vertical velocity (small-value handling, floor zeroing, the grounded clamp, the snap gate, landing). The follow step fixes their order together. A contact normal at a curb's edge is steep, so follow reads the face under the centre wherever the two disagree.
- "Scale the steering velocity before it reaches `agent_motion`" → a multi-tick step reuses one velocity for every part, so an NPC could cross onto a steep face unscaled. The scale applies per part inside `agent_motion`, which returns the velocity it applied for `update_stuck_ticks`. The stored steering velocity stays unscaled, or the scale compounds. Slip applies in the branches with no path and no destination too.
- A face past an NPC's footing: steering rebuilds horizontal velocity each tick, so a slide against the face could ratchet it upward. Steering loses its part into such a face; knockback keeps it.
- "`BrainPrograms::sync` … `movement` can follow it" → `sync` reads an immutable registry. A new NPC action in the `refresh_plan` commit rewrites the live agent. The player action's refusal below world height 0 is not copied to NPCs, and task 9 removes it for players.
- "`COS_WALKABLE` also classifies … teleporter touch" → no; it classifies dropped items (`touch.rs`). Also named: `still_held_by_mover`, `pin_escape::standing_point`, `capsule_static_placement_center`. Items, corpses and foot planting keep 50°.
- "`placement_cache` … key them by slopes" → its slot-grounding answers are keyed by position alone and need the footing too. On a 60° face the grounding probe may start inside the face; its height becomes slope-aware if so.
- "uphill cost and refusal fit `astar_search`" → true, but a start and goal in one region return a direct path before any search. That shortcut gets the same rules, and `blocked_destination_now_directly_routable` must not then replan every tick.
- "a route … must drop the same way" → a kept route records only mover crossings, so there is nothing to test. It will also record its steep crossings. Knockback ending and a slopes reload each force a replan; today's wait is 30 ticks.
- "Join neighbours along a face's own rise: prototyped" → the prototype widened the join in every direction, so a ramp's side would join a drop taller than a step. The bake keeps each span's gradient and joins two spans only when their planes meet within a step. New tests put a 0.55 m ledge beside a ramp and at its head.
- "`Fragment` already sees each triangle's normal" → `rasterize` drops it before `Fragment`. The gradient travels through `Fragment`, `Span` and `WalkGrid`.
- "`0` for ground no taller than a step" → the bake sees loose triangles, so a tall face split in two reads short. A pass groups edge-touching coplanar triangles first.
- `NavParams` default from foundation → `level-compiler` has `foundation` as a test dependency only. It becomes a normal one, which points down the graph; `crate-graph.md` is regenerated. `NAVMESH_STAGE_VERSION` goes to 8.
- "accepts the first whose contact height is within the limit" → a contact low on a steep face passes that test too, so step-up would carry a pawn up a 75° wall. A steep contact now counts only as the edge of a walkable top behind it.
- The bigger tuning payload moved every seeded packet draw in the netcode harness, and no longer fits one datagram there. Three tests leaned on that by luck: one now looks for a seed that shows its case, one joins with a pared-down player, and one keeps its deck reversals under the 3 m that snap by design. Task 5 grows the payload again and should not disturb them.
- An enemy at rest on a ramp crept downhill about 6 mm/s, since the separation nudge runs along the contact normal. A followed floor now nudges straight up.
- Exact 50° and 70° → one angle comparison with a small fixed tolerance lives beside the slopes type, and motion, routes and bake all use it.
- "`EntityTypeComponents` can be a union" → it is generated, from `primitives/entity_types.rs`, and the generator has no union of objects yet. The union is added there for TypeScript, and for Luau if its analyzer accepts one.
- Parsers ignore unknown `movement` keys → every leftover name and every player-only key gets an explicit check. An NPC's `movement` block rejects any key it does not know.
- `EntityTypeDescriptor` lives in `entities`, not `foundation`; the shared entries and `NpcMovementDescriptor` live in `foundation`.
- Phases: `slopes` and the NPC block are parsed in one task, since removing the four old fields touches about 90 files and would otherwise be swept twice.
- `overlap_baseline_tracks.rs` says "Never re-record", to protect the change that recorded it. Acceptance 48 replaces three of its tracks; the header will say why and when.
- The mover golden trace is compared bit for bit on Windows only, and within 1 mm elsewhere. It is re-recorded here, then once on the owner's Windows machine.
- Routes resolve their ends by the region under a point → a nav cell on a ramp's foot or lip counts whole as ramp or as level, so a body standing on the landing could resolve to a face it cannot climb and get no route. A route's ends now resolve by the character's own slopes: ground it refuses is off its mesh, and the nearest ground it can climb, within the tolerance an off-mesh point already gets, stands in. A body on such a face starts from the face: the agent records which side it last stood on (`AgentComponent.on_unclimbable`). Slots and leap spots stay strict.
- "Routes" between baked, eroded floors → `find_path` gave no route round many plain right-angle corners, flat ones too: erosion leaves a few regions in steps at each corner, and the clearance repair gives up there. A ramp's cell-wide regions made it common, and acceptance 31 needs those routes. Where the old repair gives up, `path/rounding.rs` now bends the path clear of the walls alone. Every route found before is unchanged.
- An agent's sweep read the slope only at the start of each part, so an enemy updated every 6 ticks could rise up to 0.9 m on a face it cannot climb before the slope took hold. The sweep now reads a slope as it meets it.

- "Labelling connected regions per distinct slopes would answer it early" → one tree answers for every set of slopes (`nav/climb_tree.rs`): regions merged in order of steepness, so two of them connect for a character when the tree joins them at or below its steepest climb. It only ever rules a route out; the search decides the rest.
- Joining a ramp to the floor it passes over → the bake kept the lower of two walkable surfaces within 0.45 m of each other, so the first cells of a ramp over open floor took the floor's height and the ramp was cut off at the next cell. Most such ramps under 45° baked as islands, before this brief too. The upper surface is now the floor, since nothing stands between them. A ramp brush resting on a solid floor was not affected.
- `path/rounding.rs` refused routes it should have found: it kept clear of walls on the floor below a ramp, pushed a path that met a wall head on back along its own line, and gave up at necks narrower than two clearances. It now does none of these, and where it still cannot settle it keeps less room, since the bake already holds the mesh a body's radius off every wall. Two older tests asserted no route through such a neck, one calling it "the documented residual"; both now assert the route down its middle. `a_route_rounds_a_stepped_eroded_corner` was ignored as a known failure and passes.

Found by the review of the whole branch, and fixed:

- "Add the climb to a jump" → a 5 cm bevel at a curb gave a running jump the full `climbJumpCap`. A jump now takes climb only from ground taller than a step, as slowing does ("Only a face taller than the step height…").
- "Only a face taller than the step height" was read as one flat face, so a cliff built of facets under 0.5 m each never slowed anyone. Height is now counted facet to facet while each is past the climb angle. A fast body crosses such a facet in one tick, so it is held to about the gentlest facet's share.
- A body on a ramp's open side edge touches no face with its centre or its side, so it climbed at full speed. It now follows the face that ends at that edge.
- A wall set across a steep face turned sideways speed into climb the slope never charged for: 13.6 m/s up a 60° face where a run gets 9.0. Climb a wall adds is now held to what the slope would let the pawn gain heading straight up at the speed it moves itself, whatever a dash adds. A wall within 2° of level counts as level, or a parapet along a roof would brake a run. Steering a dash or a slide uphill had the same gap, and the same answer.
- Following a curb's edge or a short ramp for a whole fast tick left a dash up to 2 m over the top. The snap back to the floor now reaches as far as the tick rose.
- Between a ramp and a ceiling a body stood still while storing full run speed. Both faces now clip its speed.
- A rising jump that grazed a ledge's edge ended there as a landing, from starts up to 10 cm or more apart. An edge steeper than 50° is now a wall to a rising body. A foot within a centimetre or two of the top still lands on it.
- A body shoved toward a ledge was held only at drops deeper than the steepest slope it could stand on explains, 0.79 m for a default enemy. The floor that is there now sets the limit: a step on level ground, more down a slope. A body leaning on a ramp's foot stands on the landing below it, not on the ramp's plane carried on under it.
- A lift with one landing on ground a character refuses lost that character the ride between its other landings.
- A body on a face it cannot climb may leave uphill only from the bottom of a dip: no ground beside it is lower, and the way out rises less than a whole cell of its slope would. Off the grid's axes, or on an eave over a drop, the cell under a face's lip could otherwise pass for one.
- A route to a target on a face the enemy cannot climb now ends at the face's foot, not at the target.
- Rounding a route's corners could carry it round the outside of a wall opposite. A rounded path must now cross every portal, in order, or keep less room.
- Headroom under a slab was measured to its top. It is now measured to its underside.

Merged `main` at 1ccedf29, then 144f68ef (2026-12-25):

- Blocking volumes and see-through brushes now cut the navmesh through the same join test as erosion and portals (`WalkGrid::joined`), so a hull on a ramp cuts the ramp's links however far it climbs in a cell. A hull is measured from the span's recorded floor, which on this branch is already where a body stands, so `main`'s separate `feet_y` is gone.
- Every slope probe goes through the body-aware casts, so a player or NPC reads a blocking volume that stops it and no other.
- 37: an older navmesh section still decodes and warns, but `main` now refuses any level without a SurfaceClass section, so in practice every older map must be rebuilt. That is `main`'s rule, not this brief's; the changelog's upgrade steps say it once.
- An entity with both `behavior` and a player's `movement` is refused here, so a `main` test that used one as a player now gives an enemy its own `movement` block instead.
- Checked on Rust 1.101 at 1ccedf29: format, clippy, both feature sets compile, and the tests of physics, sim, AI, netcode, scripting-core, the format and loader crates, the level compiler and the engine. The closet goldens reproduce `main`'s digests once section 36 is rewritten in its old form. The full preflight waits for landing.

Merged `main` at 46c7eec3 for landing (2026-12-26):

- `E10--npc-pose-and-stagger` split `apply.rs`, `compute.rs` and `graph_eval.rs` into modules. This branch's edits moved with the code: the route query's slopes to `compute/sight.rs`, the leap warning to `apply/steer.rs`. Neither feature's behavior changed.
- Its test navmesh gained the region slope field.

Acceptance, clarified with the same meaning:

- 27: the bake works in cells, so "level ground" means every cell centred on the floor or the landing; a centre on the ramp's edge counts as level.
- 31: "the same verdicts" means which slots each enemy may claim. A batch still hands a contested slot to one claimant.
- 32: "as on flat ground" means it claims a slot there.
- 36: "routes on" needs somewhere to go. An idle enemy with no destination stands.

## Delegated answers

- Whether narrow treads can reach full speed at a small cost — no. A riser met within the tick takes all the pawn's horizontal speed, and it re-accelerates. Keeping the speed would take a second step-up in the same tick, measured from a fresh floor, or the climb could pass the step height. Measured averages, walk of 7 and run of 11 m/s: 8/8 3.1 and 4.1, 8/12 6.1 and 7.8, 12/12 6.1 and 7.8. No flight stops a pawn.

## AC-to-proof

New test files: physics `movement/slope_tests.rs` (P) and `movement/stair_tests.rs` (S), sim `agent_steering/slope_tests.rs` (A) and `nav/slope_route_tests.rs` (R), ai `ai_tests.rs` (I), level-compiler `navmesh_bake/slope_tests.rs` (B), scripting-core `data_descriptors/tests/slopes.rs` (D), netcode `predict_reconcile_harness_slopes.rs` (N).

| AC | Proof | Task | Status | Result |
|---|---|---|---|---|
| 1 full speed to 50° | P | 1, 6 | achievable as stated | pass |
| 2 60° scale, 69° holds | P | 6 | achievable as stated | pass |
| 3 69.5° slips | P | 6 | achievable as stated | pass |
| 4 run-up onto 69° | P | 6 | achievable as stated | pass |
| 5 exactly 70° | P, rotated ramps | 6 | achievable as stated | pass |
| 6 71° slides | P | 6 | achievable as stated | pass |
| 7 ramp foot, both kinds | P, A | 1 | achievable as stated | pass |
| 8 crest and foot | P | 1 | achievable as stated | pass |
| 9 enemy on default slopes | A, every tick and dormant | 12 | achievable, reworded (R2) | pass |
| 10 ramp on a mover | P, A | 1, 12 | achievable as stated | pass |
| 11 curbs and bevels | S | 3, 6 | achievable as stated | pass |
| 12 four characters, own slopes | P, A, one shared course | 6, 12 | achievable as stated | pass |
| 13 one-point falloff | P, R | 6, 13 | achievable as stated | pass |
| 14 surface example and rejections | D, both languages | 2, 5 | achievable as stated | pass |
| 15 moved fields keep meaning | `data_archetype` spawn test, spacing tests, a scan of dev content and docs | 5, 8 | achievable as stated | pass |
| 16 NPC block is still an NPC | `data_archetype`, netcode replication, `sdk/type-tests/npc-movement.ts` run with `tsc` | 5, 8 | achievable as stated; the type half runs by command | pass |
| 17 reload | `refresh_plan` tests, netcode body-spacing harness | 8 | achievable as stated | pass |
| 18 player reload at any height | `refresh_plan` tests, netcode tuning install | 9 | achievable as stated | pass |
| 19 uphill jumps | P | 2 | achievable as stated | pass |
| 20 landing keeps speed | P | 2 | achievable as stated | pass |
| 21 no added climb | P | 2 | achievable as stated | pass |
| 22 stair flights | S, A | 3, 12 | achievable as stated | pass |
| 23 narrow treads | S, speeds reported | 3 | achievable as stated | pass; walk and run average 3.1 and 4.1 m/s on 8/8, 6.1 and 7.8 on 8/12 and 12/12 |
| 24 step limit | S, `vault_tests` | 3 | achievable as stated | pass |
| 25 enemy speed on ramps | A | 1, 12 | achievable as stated | pass |
| 26 ramps join | B, `prl-build --no-cache` twice | 11 | achievable as stated | pass |
| 27 level foot and landing | B, R | 11, 13 | achievable, clarified | pass |
| 28 `targetReachable` per NPC | I | 14 | achievable as stated | pass |
| 29 route by time | R | 13 | achievable as stated | pass |
| 30 short bevel | B, R | 11, 13 | achievable as stated | pass |
| 31 slots in a mixed crowd | `positioning_equivalence_tests` | 14 | achievable, clarified | pass |
| 32 slots on 60° | I | 14 | achievable, clarified | pass |
| 33 leap landings | `leap.rs`, I | 14 | achievable, reworded (R1) | pass |
| 34 drops an unclimbable route | A | 13 | achievable as stated | pass |
| 35 knocked onto a face | A | 13 | achievable as stated | pass |
| 36 starts on refused ground | A, R | 13 | achievable, clarified | pass, but for the curb under Known limits |
| 37 older map loads | `navmesh.rs`, `prl.rs`, R | 10, 13 | achievable as stated | pass |
| 38 crowd, route and bake cost | measured against b8770db0 | 15 | measured, below | measured, below |
| 39 enemy crest | A | 1 | achievable as stated | pass |
| 40 bursts | P | 7 | achievable as stated | pass |
| 41 dash at 50° | P | 1, 7 | achievable as stated | pass |
| 42 five dashes | P | 7 | achievable as stated | pass |
| 43 shove up 30° | P, A | 1 | achievable as stated | pass |
| 44 shove and push on 69° | P | 6 | achievable as stated | pass |
| 45 downhill slides, swim, vault | P, against numbers from b8770db0 | 1, 7 | achievable as stated | pass |
| 46 client and host agree | N, on a delay-only link | 1, 6, 7 | achievable as stated | pass |
| 47 host's slopes, older epoch refused | `tuning_payload.rs`, `client_tuning_install_tests.rs`, `remote_materialize.rs` | 2, 5 | achievable as stated | pass |
| 48 traces | re-recorded; mover golden also on Windows | 1, 3 | achievable; one owner command | pass here; the mover trace on Windows is outstanding |
| 49 course by feel | owner, in-engine | 4, 16 | manual, reworded (R3) | outstanding |
| 50 uphill jumps and dashes | owner, in-engine | 16 | manual | outstanding |
| 51 enemy chase and brute | owner, in-engine | 16 | manual | outstanding |
| 52 two-machine co-op | owner, two machines | 16 | manual | outstanding |

## Known limits

- An eave over a drop, with only one row of cells left under its lip and a climbable ramp above, can still give an enemy stuck there a route up, and only off the grid's axes.
- An enemy at the foot of a face it cannot climb, where the face ends against a curb lower than a step, may get no route off. Region heights cannot tell that curb from an eave, and refusing is the safer answer.
- At cells of 0.125 m and less, a rounded route may still pass a wall closer than the enemy's radius. It slides along.
- The slot-scoring fallback calls two decks connected when one lift can be boarded at one and left at the other, whatever the ground at each.
- A ramp about one cell long or shorter may not join at 0.5 m and 1 m cells.
- Headroom under a ceiling that slopes with the ramp is measured straight up, so a gap a body cannot fit through may bake as walkable.

## Preflight

On the finished branch, all pass: format, clippy, the crate graph, both reducers, the TypeScript type tests, and release checks with default and dev features. Tests, crate by crate, no failure: the last fixes' own crates and every crate above them ran again after those fixes. GPU-gated and on-demand tests stay ignored. `postretro-lighting` does not build alone, on code this branch does not touch; with `postretro-level-loader` beside it, its tests pass.

## Review

A whole-branch panel, then three narrower rounds on the fixes, each of which found faults in the round before, and a last check that found none to fix. The fixes of the last three rounds each have a test that failed on the code before it. Left with a reason: the limits above, and a dash over a short kicker pulled down when its tick begins at the kicker's foot.

## Measurements for 38

Release build without LTO, in a cloud container, `b8770db0` against this branch. Timings there move by 10 to 25% between runs, so each figure is the range over two or three runs. The figures after were taken again on the finished branch, in a slower hour: bakes the later fixes did not touch took up to a third longer.

`slope_crowd_row`, AI ms per tick, mean (worst), on about 3,000 regions:

| Crowd | 32 before | 32 after | 128 before | 128 after |
|---|---|---|---|---|
| climbing 30° sides | 1.1–1.3 (10) | 1.3–1.4 (11–12) | 7.1–7.5 (40–44) | 8.0–8.6 (47–61) |
| target out of reach, sides off the mesh | 48–51 (92) | 0.15–0.31 (0.7) | 195–206 (310) | 0.7–1.2 (2) |
| target out of reach, one set of slopes | n/a | 0.16–0.28 (0.8) | n/a | 0.7–1.2 (3) |
| target out of reach, three sets of slopes | n/a | 0.26–0.29 (1.3) | n/a | 0.8–1.2 (2) |

`diagonal_ramp_row`, 16 ramps turned 20° and more off the grid on a 64 m floor, 2,000 routes between random regions:

| Ramps | Regions | Bake ms | Routes found | Route µs, p50 / p95 / worst |
|---|---|---|---|---|
| 30° before | 2,946 | 260–275 | 85 | 45 / 63–76 / 192–315 |
| 30° after | 3,953 | 294–407 | 2,000 | 367–540 / 1,430–2,090 / 5,560 |
| 44° before | 1,859 | 233–240 | 124 | 27 / 65 / 619 |
| 44° after | 2,546 | 260–349 | 2,000 | 272–307 / 998–1,128 / 2,400 |
| 60° before | 462 | 199–239 | 484 | 10–14 / 269–442 / 1,742 |
| 60° after | 1,615 | 210–306 | 2,000 | 258–311 / 943–1,137 / 2,513 |
| 69° before | 462 | 198–287 | 537 | 9–14 / 241–411 / 1,597 |
| 69° after | 1,231 | 199–270 | 428 | 14–18 / 135–205 / 1,337 |

Before, most ramps were cut off from the floor or not walkable at all, so most queries failed after a short flood. A route after costs more because it exists. At 69° default slopes refuse the ramp, so only places on one side of it have a route: a check of the 1,572 refused found each to lead between a floor and a ledge, between two ledges, or to a spot halfway up a face, and all 743 cells of the ramps to lead down.

## Tasks

Phase one is 1–4, phase two 5–7, phase three 8–15. "Delegated" means one worker with the full brief and this plan; the integrating executor reviews, runs Cargo and commits.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Follow, for players and enemies, plus the co-op rows follow can meet | integrating executor | — | done: P, A, N; seven of ten P tests fail on b8770db0's substrate; slide and swim guards hold its figures; ramp, stair and step-up tracks re-recorded, the mover trace holds |
| 2 | Landing keeps speed; the pre-intent face stage; `air.climbJumpCap` through both languages, types, tuning payload and epoch 22 | integrating executor | 1 | done: `slope_launch_tests.rs`, `movement_climb_jump.rs` in both languages, the re-blessed payload fixture; the ramp track is re-recorded, since its first tick is a landing |
| 3 | Stairs: sampled step-up and its contact-height limit; answer the narrow-tread question; re-record traces | integrating executor | 1 | done: `stair_tests.rs`, the enemy flights in `agent_steering/slope_tests.rs`, `vault_tests` sweeping every ledge height across the limit; the stair and step-up tracks held as task 1 left them |
| 4 | Dev course map: ramps, stairs, curbs, crest, barrier wall, README and menu entry; floor above world height 0 | delegated, beside 2 or 3 | — | done: `slope-course.map` bakes in about 90 s cold with no leak or navmesh warning; every angle within 0.0002° of its sign, by script; its lighting and feel are the owner's to judge |
| 5 | Descriptors: `slopes`, the shared entries, the NPC block, leftovers rejected, both parsers, generated types, dev content | delegated | 2 | done: `data_descriptors/tests/slopes.rs` in both languages, `npc_movement_tests.rs`, `movement_names_gate_tests.rs`, `sdk/type-tests/npc-movement.ts`, the re-blessed payload; one 0.05° tolerance on every slope comparison |
| 6 | Player slopes: footing, scale, slip, only faces taller than a step | integrating executor | 3, 5 | done: `grade_tests.rs`, the 60° mover ramp in `slope_tests.rs`, and the netcode courses past the climb angle and slipping |
| 7 | Dashes and slides get no higher than a running start | delegated | 6 | done: `grade_burst_tests.rs`, and both bursts in the netcode courses |
| 8 | NPC `movement` reaches the agent at spawn and on reload | integrating executor | 5 | done: `npc_movement_tests.rs` reloads a live brute; `body_spacing.rs` has the client keep a reloaded distance |
| 9 | Player reload at any world height: drop the height-0 refusal, keep the feet in place | integrating executor | — | done: `movement_capsule_tests.rs`, and the reload row in `predict_reconcile_harness_slopes.rs` |
| 10 | Navmesh version 4 format, with versions 2 and 3 still loading | delegated, beside 6 | 5 | done: `level-format/src/navmesh.rs` and `prl.rs` tests, with a version 3 load |
| 11 | Bake: record steepness, join along a face, ceiling 70 | delegated | 10 | done: `navmesh_bake/slope_tests.rs`; in a sweep of 5–70° ramps at 0.25 m cells and no radius, 3,500 of 3,500 join where 3,186 did. A mover's own face carries no steepness in the section, so routes treat it as level |
| 12 | Enemy footing, scale, slip and stuck recovery | integrating executor | 6, 8 | done: `agent_steering/climb_tests.rs`, stepped every tick and dormant; a slip now ends on the floor at a face's foot, for players too (`grade_tests.rs`) |
| 13 | Routes: climb time, refusal, walking down off, dropping a dead route | integrating executor | 11, 12 | done: `nav/slope_route_tests.rs`, `nav/corner_route_tests.rs`, `agent_steering/slope_route_tests.rs` at strides of 1 to 30 ticks |
| 14 | Consumers: reachability, combat slots, leaps | integrating executor | 13 | done: `slope_slot_tests.rs` beside the equivalence tests, `target_reachability_follows_each_enemys_own_slopes`, `leap.rs` |
| 15 | Measurements for 38, old build against new; label connected regions if unreachable searches cost too much | integrating executor | 14 | done: `slope_crowd_row`, `diagonal_ramp_row`, figures above; `nav/climb_tree.rs` |
| 16 | Course finishing (second player class, `climbAngle: 35` brute), reference docs, changelog, FGD, `player-descriptor-composition` and other drafts' field names | integrating executor | 14 | done: README command run, `tsc --strict` on the NPC type test, committed types regenerated |
