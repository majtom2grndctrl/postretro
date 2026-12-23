# movement--slope-following — plan of record

mode: resumable
status: blocked
read at: b8770db0 (no engine source changed since the brief's 176f3583)
branch: `claude/exciting-sagan-0vypvy`

## Blocked on the owner

Two rulings and one wording fix. Each answer goes into the brief before the status moves to `approved`.

**B1. A leap with no route.** The Decision "A leap lands only where the NPC can stand without slipping" ends: "The leap still runs there along a route, now by the NPC's own slopes, and stands when there is none, as today." The last clause is false. A failed replan in `agent_steering::tick` keeps the path the agent held unless it had arrived or a mover closed the way, and `set_destination_paced` keeps it too. So an enemy that was chasing follows its old chase route through the leap. It stands only when it holds no path. The comments in `leap.rs`, the warning in `apply.rs` and the scripting reference all say it stands. Second gap: at a scale of exactly 0 the NPC stands, so the spot passes, but it routes over no such ground, so it could never get there.

- Recommended: do what the docs already promise. Decision text: "**A leap lands only on ground its NPC would route over**, so never where it would slip (owner, 2026-12-23). A spot that fails moves along the leap's line as one off the navmesh does. The leap runs there along a route by the NPC's own slopes. With none it stands, and drops any route it held."
- Acceptance 32 becomes: "An enemy whose leap would land on ground it cannot climb lands at the nearest spot on its line that it can. One with no route to its spot by its own slopes stands, following no earlier route. Leaps on flat maps that have a route are unchanged."
- Alternative: keep the old-route behaviour and correct the comments and docs.

**B2. Enemies have no run-up.** Acceptance 9 has an enemy meet "the 60°, 69°, 69.5°, 70° and 71° rows above". Those rows include a run-up that carries more than 2 m up a 69° face, and jump-spam. An NPC's steering eases to its target speed in about an eighth of a second and has no ground friction or jump, so by calculation it stops within about half a metre.

- Recommended: accept it. Acceptance 9 becomes: "An enemy with default slopes, stepped every tick and several ticks at once: at 60° its uphill speed settles at the interpolated scale; at 69° it gains nothing uphill and holds; at exactly 70° it slips and stays grounded, on every heading; at 71° it loses footing and slides. At 69.5° it slips at about 5% of its `moveSpeed` whether it chases, has arrived or has no destination, and whatever its activity's `speed`. A slow climb never trips stuck recovery."
- Alternative: give enemies momentum. That is new motion the brief does not describe, and it would change how they move on flat ground.

**B3. No footstep sounds exist.** `audio.md` says footsteps have no source event yet. Acceptance 48's last sentence becomes: "Bob and run animation match the motion."

## Corrections

Path and source:

- "Step-up **still** ends at the shipped limit" → `step_up_limit` bounds only the vault's probe today; shipped `swept::step_up` never checks contact height and climbs a 0.55 m ledge, as `research.md` says. The Decision's meaning holds: this build makes step-up obey that limit. Ledges between 0.51 m and about 0.6 m that a pawn climbs today are refused.
- "Turn the wish in `normal_intent`…", and the jump's down-cast → `movement.md` §4 lets no intent query collision, and `dash_intent` holds no collision handle. One stage before the intent, beside the vault probe in `movement/mod.rs`, casts once from the tick-start pose after `apply_mover_carry` and hands the face to every intent.
- "Set vertical velocity from the floor normal" → five later steps in `integrate_collision` test or clear vertical velocity (small-value handling, floor zeroing, the grounded clamp, the snap gate, landing). The follow step fixes their order together. A contact normal at a curb's edge is steep, so follow reads the face under the centre wherever the two disagree.
- "Scale the steering velocity before it reaches `agent_motion`" → a multi-tick step reuses one velocity for every part, so an NPC could cross onto a steep face unscaled. The scale applies per part inside `agent_motion`, which returns the velocity it applied for `update_stuck_ticks`. The stored steering velocity stays unscaled, or the scale compounds. Slip applies in the branches with no path and no destination too.
- A face past an NPC's footing: steering rebuilds horizontal velocity each tick, so a slide against the face could ratchet it upward. Steering loses its part into such a face; knockback keeps it.
- "`BrainPrograms::sync` … `movement` can follow it" → `sync` reads an immutable registry. A new NPC action in the `refresh_plan` commit rewrites the live agent. The player action's refusal below world height 0 is not copied to NPCs, and the player's own is left as shipped.
- "`COS_WALKABLE` also classifies … teleporter touch" → no; it classifies dropped items (`touch.rs`). Also named: `still_held_by_mover`, `pin_escape::standing_point`, `capsule_static_placement_center`. Items, corpses and foot planting keep 50°.
- "`placement_cache` … key them by slopes" → its slot-grounding answers are keyed by position alone and need the footing too. On a 60° face the grounding probe may start inside the face; its height becomes slope-aware if so.
- "uphill cost and refusal fit `astar_search`" → true, but a start and goal in one region return a direct path before any search. That shortcut gets the same rules, and `blocked_destination_now_directly_routable` must not then replan every tick.
- "a route … must drop the same way" → a kept route records only mover crossings, so there is nothing to test. It will also record its steep crossings. Knockback ending and a slopes reload each force a replan; today's wait is 30 ticks.
- "Join neighbours along a face's own rise: prototyped" → the prototype widened the join in every direction, so a ramp's side would join a drop taller than a step. The bake keeps each span's gradient and joins two spans only when their planes meet within a step. New tests put a 0.55 m ledge beside a ramp and at its head.
- "`Fragment` already sees each triangle's normal" → `rasterize` drops it before `Fragment`. The gradient travels through `Fragment`, `Span` and `WalkGrid`.
- "`0` for ground no taller than a step" → the bake sees loose triangles, so a tall face split in two reads short. A pass groups edge-touching coplanar triangles first.
- `NavParams` default from foundation → `level-compiler` has `foundation` as a test dependency only. It becomes a normal one, which points down the graph; `crate-graph.md` is regenerated. `NAVMESH_STAGE_VERSION` goes to 8.
- Exact 50° and 70° → one angle comparison with a small fixed tolerance lives beside the slopes type, and motion, routes and bake all use it.
- "`EntityTypeComponents` can be a union" → it is generated, from `primitives/entity_types.rs`, and the generator has no union of objects yet. The union is added there for TypeScript, and for Luau if its analyzer accepts one.
- Parsers ignore unknown `movement` keys → every leftover name and every player-only key gets an explicit check. An NPC's `movement` block rejects any key it does not know.
- `EntityTypeDescriptor` lives in `entities`, not `foundation`; the shared entries and `NpcMovementDescriptor` live in `foundation`.
- Phases: `slopes` and the NPC block are parsed in one task, since removing the four old fields touches about 90 files and would otherwise be swept twice.
- `overlap_baseline_tracks.rs` says "Never re-record", to protect the change that recorded it. Acceptance 47 replaces three of its tracks; the header will say why and when.
- The mover golden trace is compared bit for bit on Windows only, and within 1 mm elsewhere. It is re-recorded here, then once on the owner's Windows machine.

Acceptance, clarified with the same meaning:

- 26: the bake works in cells, so "level ground" means every cell centred on the floor or the landing; a centre on the ramp's edge counts as level.
- 30: "the same verdicts" means which slots each enemy may claim. A batch still hands a contested slot to one claimant.
- 31: "as on flat ground" means it claims a slot there.
- 35: "routes on" needs somewhere to go. An idle enemy with no destination stands.

## Delegated answers

- Whether narrow treads can reach full speed at a small cost — answered in task 3 from measured speeds.

## AC-to-proof

New test files: physics `movement/slope_tests.rs` (P) and `movement/stair_tests.rs` (S), sim `agent_steering/slope_tests.rs` (A) and `nav/slope_route_tests.rs` (R), ai `slope_tests.rs` (I), level-compiler `navmesh_bake/slope_tests.rs` (B), scripting-core `data_descriptors/tests/slopes.rs` (D), netcode `predict_reconcile_harness_slopes.rs` (N).

| AC | Proof | Task | Status |
|---|---|---|---|
| 1 full speed to 50° | P | 1, 6 | achievable as stated |
| 2 60° scale, 69° holds | P | 6 | achievable as stated |
| 3 69.5° slips | P | 6 | achievable as stated |
| 4 run-up onto 69° | P | 6 | achievable as stated |
| 5 exactly 70° | P, rotated ramps | 6 | achievable as stated |
| 6 71° slides | P | 6 | achievable as stated |
| 7 ramp foot, both kinds | P, A | 1 | achievable as stated |
| 8 crest and foot | P | 1 | achievable as stated |
| 9 enemy on default slopes | A, every tick and dormant | 11 | needs restatement (B2) |
| 10 ramp on a mover | P, A | 1, 11 | achievable as stated |
| 11 curbs and bevels | S | 3, 6 | achievable as stated |
| 12 four characters, own slopes | P, A, one shared course | 6, 11 | achievable as stated |
| 13 one-point falloff | P, R | 6, 12 | achievable as stated |
| 14 surface example and rejections | D, both languages | 2, 5 | achievable as stated |
| 15 moved fields keep meaning | `data_archetype` spawn test, spacing tests, a scan of dev content and docs | 5, 8 | achievable as stated |
| 16 NPC block is still an NPC | `data_archetype`, netcode replication, `sdk/type-tests/npc-movement.ts` run with `tsc` | 5, 8 | achievable as stated; the type half runs by command |
| 17 reload | `refresh_plan` tests, netcode body-spacing harness | 8 | achievable as stated |
| 18 uphill jumps | P | 2 | achievable as stated |
| 19 landing keeps speed | P | 2 | achievable as stated |
| 20 no added climb | P | 2 | achievable as stated |
| 21 stair flights | S, A | 3, 11 | achievable as stated |
| 22 narrow treads | S, speeds reported | 3 | achievable as stated |
| 23 step limit | S, `vault_tests` | 3 | achievable as stated |
| 24 enemy speed on ramps | A | 1, 11 | achievable as stated |
| 25 ramps join | B, `prl-build --no-cache` twice | 10 | achievable as stated |
| 26 level foot and landing | B, R | 10, 12 | achievable, clarified |
| 27 `targetReachable` per NPC | I | 13 | achievable as stated |
| 28 route by time | R | 12 | achievable as stated |
| 29 short bevel | B, R | 10, 12 | achievable as stated |
| 30 slots in a mixed crowd | `positioning_equivalence_tests` | 13 | achievable, clarified |
| 31 slots on 60° | I | 13 | achievable, clarified |
| 32 leap landings | `leap.rs`, I | 13 | needs restatement (B1) |
| 33 drops an unclimbable route | A | 12 | achievable as stated |
| 34 knocked onto a face | A | 12 | achievable as stated |
| 35 starts on refused ground | A, R | 12 | achievable, clarified |
| 36 older map loads | `navmesh.rs`, `prl.rs`, R | 9, 12 | achievable as stated |
| 37 crowd, route and bake cost | measured against b8770db0 | 14 | measure and report |
| 38 enemy crest | A | 1 | achievable as stated |
| 39 bursts | P | 7 | achievable as stated |
| 40 dash at 50° | P | 1, 7 | achievable as stated |
| 41 five dashes | P | 7 | achievable as stated |
| 42 shove up 30° | P, A | 1 | achievable as stated |
| 43 shove and push on 69° | P | 6 | achievable as stated |
| 44 downhill slides, swim, vault | P, against numbers from b8770db0 | 1, 7 | achievable as stated |
| 45 client and host agree | N, on a delay-only link | 1, 6, 7 | achievable as stated |
| 46 host's slopes, older epoch refused | `tuning_payload.rs`, `client_tuning_install_tests.rs` | 2, 5 | achievable as stated |
| 47 traces | re-recorded; mover golden also on Windows | 1, 3 | achievable; one owner command |
| 48 course by feel | owner, in-engine | 4, 15 | manual, needs restatement (B3) |
| 49 uphill jumps and dashes | owner, in-engine | 15 | manual |
| 50 enemy chase and brute | owner, in-engine | 15 | manual |
| 51 two-machine co-op | owner, two machines | 15 | manual |

## Tasks

Phase one is 1–4, phase two 5–7, phase three 8–14. "Delegated" means one worker with the full brief and this plan; the integrating executor reviews, runs Cargo and commits.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Follow, for players and enemies, plus the co-op rows follow can meet | integrating executor | — | |
| 2 | Landing keeps speed; the pre-intent face stage; `air.climbJumpCap` through both languages, types, tuning payload and epoch 22 | delegated | 1 | |
| 3 | Stairs: sampled step-up and its contact-height limit; answer the narrow-tread question; re-record traces | delegated | 1 | |
| 4 | Dev course map: ramps, stairs, curbs, crest, barrier wall, README and menu entry; floor above world height 0 | delegated, beside 2 or 3 | — | |
| 5 | Descriptors: `slopes`, the shared entries, the NPC block, leftovers rejected, both parsers, generated types, dev content | delegated | 2 | |
| 6 | Player slopes: footing, scale, slip, only faces taller than a step | integrating executor | 3, 5 | |
| 7 | Dashes and slides get no higher than a running start | delegated | 6 | |
| 8 | NPC `movement` reaches the agent at spawn and on reload | delegated | 5 | |
| 9 | Navmesh version 4 format, with versions 2 and 3 still loading | delegated, beside 6 | 5 | |
| 10 | Bake: record steepness, join along a face, ceiling 70 | delegated | 9 | |
| 11 | Enemy footing, scale, slip and stuck recovery | integrating executor | 6, 8 | |
| 12 | Routes: climb time, refusal, walking down off, dropping a dead route | integrating executor | 10, 11 | |
| 13 | Consumers: reachability, combat slots, leaps | delegated | 12 | |
| 14 | Measurements for 37, old build against new; label connected regions if unreachable searches cost too much | delegated | 13 | |
| 15 | Course finishing (second player class, `climbAngle: 35` brute), reference docs, changelog, FGD, `player-descriptor-composition` and other drafts' field names | delegated | 13 | |
