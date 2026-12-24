# Research — movement--slope-following

Source read at 176f3583. Figures come from throwaway prototypes in `crates/physics` and `crates/level-compiler`, never committed. Speeds are horizontal m/s with the dev player's tuning: walk 7, run 11, accel 15, friction 8, radius 0.2, step 0.5, jump 6.86.

## The defect

`integrate_collision` zeroes `velocity.y` on each walkable contact. What is left is one floor push per tick, `SKIN_DISTANCE + NORMAL_NUDGE` (0.0201 m), or 1.21 m/s at 60 Hz.

| Uphill, today | 0° | 10° | 20° | 30° | 40° | 44° |
|---|---|---|---|---|---|---|
| Walk | 7 | 6.8 | 3.3 | 2.1 | 1.4 | 1.2 |
| Run | 11 | 6.8 | 3.3 | 2.1 | 1.4 | 1.3 |
| Enemy at 5 m/s | 5 | 4.8 | 4.3 | 3.6 | — | 2.4 |

`maxSlope` 45 and 70 give the same figures. Following the surface gives 7 and 11 on every walkable angle from 5° to 69°, with no airborne tick and no overlap.

## Default slopes, prototyped

Prototyped for players as absolute slope points, which the default `climbAngle` and `falloff` add up to. NPC slowing was not prototyped.

| Uphill | 50° | 55° | 60° | 65° | 69° | 69.5° | 69.9° | 71° |
|---|---|---|---|---|---|---|---|---|
| Run | 11 | 8.1 | 5.2 | 2.3 | 0 | -0.35 | -0.63 | slides |
| Idle | 0 | 0 | 0 | 0 | 0 | -0.35 | -0.63 | slides |

- Downhill and across hold 11 throughout. A diagonal run loses only its uphill part.
- Measured speed sits a little under `run × scale`, since friction and acceleration settle there.
- `[0→1, 50→1]` holds 11 at 49° and slides at 51°. `[0→1, 45→0.6, 69→0, 70→-0.1]` gives 10.0, 9.0, 8.1 and 6.6 at 10°, 20°, 30° and 45°.

**Small features.** Scaling from the contact normal dropped an 11 m/s run to 0.1 at 15 cm and 40 cm curbs. The face-under-centre rule keeps 11 over 5–49 cm curbs and over 60–65° bevels up to step height. A 0.8 m, 60° bevel slows the run to 7.2.

## Bursts

Rise during a 200 ms dash straight up a ramp, dev boost:

| | 30° | 45° | 50° | 60° | 69° | 75° |
|---|---|---|---|---|---|---|
| Today (`maxSlope` 45) | 0.1 | 0.5 | 3.9 | 3.4 | 0.2 | 0.2 |
| Follow, unscaled | 4.9 | 8.5 | 10.2 | 14.7 | 21.9 | 0.2 |

Speed carried out of the dash adds more. The chosen rule holds uphill speed to the run speed where the scale is below 1, then bleeds a dash's excess over `run × scale` at ground friction. Peak rise within half a second:

| | 30° | 50° | 52° | 55° | 60° | 65° | 69° |
|---|---|---|---|---|---|---|---|
| Run in from flat | 3.3 | 6.8 | 6.6 | 6.1 | 5.2 | 4.1 | 3.4 |
| Dash on the face, unlimited | 8.3 | 17.1 | 18.1 | 19.8 | 23.5 | 28.7 | 34.7 |
| Dash on the face, chosen rule | 8.3 | 17.1 | 6.6 | 6.2 | 5.3 | 4.3 | 3.7 |
| Dash in from flat, chosen rule | 8.4 | 17.4 | 7.2 | 7.0 | 6.4 | 5.9 | 5.9 |

- The dash in from flat gains about one tick of travel before the face is under its centre: 0.77 m across at 46 m/s.
- Dash climb drops sharply just past the last full-speed point, 17.1 m to 6.6 m. A cap that eased in from the burst's own speed would soften it; not prototyped.
- Slides were not prototyped.
- Dashing again each time the dev player's 600 ms cooldown ends climbs a 69° face by 3.7 m a dash, 18.6 m in 3 s. Each dash obeys the rule. Jump-spam climbs about 15 m in the same time.
- Halving the excess each tick instead held the dash lower, but erased most of a run-up.

Conserving distance along the surface instead would tame climbs but slow every downhill slide, so it lost.

## Jumps

Following the surface without added climb, a running jump at 30° gets 4 air ticks, and at 40° or more none: the ramp rises as fast as the pawn. With climb capped at `jumpVelocity`, peaks are 4.4 m at 30° and 4.2 m at 40°, against 1.2 m on flat. The default cap's bound is 4.75 m at 60 Hz; `v² / 2g` gives 4.63 m, since the launch tick applies no gravity. Uncapped, 40° peaks at 6.4 m and 50° near 10 m. At 50° and a full run the capped jump still gets only a few air ticks.

Jump-spam at 69° climbs about 15 m in 3 s, with or without added climb. Past 70° it gains 1.0 m. Weakening the launch on steep faces did not close this: another jump cadence got it back.

**Landing.** A landing tick starts airborne, so the shipped projection still applies to it. Falling onto a rising ramp at 11 m/s across:

| | 30° | 45° | 50° |
|---|---|---|---|
| Today | 4.1 | 1.6 | 1.1 |
| Horizontal speed kept | 11 | 11 | 11 |

Today a straight drop is also kicked downhill at about 5 m/s; keeping horizontal speed leaves it at 0.

## Stairs

Rise/tread in map units. Speeds are walk / run / enemy. Today's column uses the shipped `step_up` with follow on; "sampled" is the candidate.

| Flight | Pitch | Shipped `step_up` | Sampled |
|---|---|---|---|
| 8/8 | 45° | 0.9 / 1.4 / 4.7 | 3.4 / 4.4 / 3.8 |
| 8/12 | 34° | 6.7 / 7.5 / 3.6 | 6.7 / 7.7 / 4.0 |
| 8/16 | 27° | 7 / 11 / 4.0 | 7 / 11 / 4.3 |
| 12/12 | 45° | stuck / stuck / 4.5 | 6.4 / 7.8 / 3.9 |
| 12/16 | 37° | stuck / stuck / 3.8 | 7 / 11 / 4.3 |
| 16/16 | 45° | stuck / stuck / stuck | 7 / 11 / 4.5 |
| 16/24 | 34° | stuck / stuck / stuck | 7 / 11 / 4.6 |
| 16/32 | 27° | 7 / 11 / stuck | 7 / 11 / 4.6 |
| 18/16 | 48° | stuck / stuck / stuck | 7 / 11 / 4.4 |
| 24/24 | 45° | stuck, rise over the step | stuck |

- **Cause.** The lifted capsule must be clear for `step_height + radius` ahead, so the riser after next blocks it.
- **Candidate.** Look ahead only to `riser + radius + skin`, sample a few spots, and accept the first whose contact height is within the shipped limit, `step_height` + 0.01 m above the feet, which the vault's band starts from. Contact height above the feet is `rise − toi + radius × (1 − n.y)`.
- **Why contact height.** A walkable-normal test alone let a 0.61 m ledge through at a 70° limit, where the capsule rests on the ledge's edge. The shipped code climbs 0.55 m ledges the same way; the candidate refuses 0.52 m.
- **One sample is not enough** for enemies: 16/12, 16/16 and 18/16 stayed stuck until it took several.
- **Narrow treads.** On a tread narrower than the capsule, a riser contact clips speed every few steps and the pawn re-accelerates.
- `reflection-probes-test.map` has a 16/24 flight.

## Recorded traces that move

With follow and the stair candidate, the physics suite passes but for four tests: `overlap_baseline_tests::{a_ramp_walk, a_stair_climb, a_step_up}_keeps_its_recorded_displacement` and `mover_golden_trace_tests::a_recorded_player_mover_run_keeps_its_positions_and_ground_refs`. The scaled wish was off in that run.

## Alternatives weighed

**A single limit at 50°, no slowdown.** The strongest rival. No fast FPS surveyed slows by an angle curve: Quake, Quake III and Half-Life use one binary limit near 45°. The owner chose the slowdown (2026-12-23), and a one-point `falloff` still authors the single limit.

**One absolute list per character**, `slopeSpeed: [{ slope, speedScale }, …]`. The earlier draft. A character's ability is then spread over every point, so a better climber means rewriting the list.

**One shared curve per mod**, with only the angle per character. Less to author, but a brute and a scout could differ only in where slowing starts. The owner chose per character (2026-12-23).

**Abstract units**, a climb stat against a difficulty for each slope. The difference still has to be turned into a speed, so it needs a second curve. In degrees the slope is its own difficulty.

**Where the block sits.** Three shapes were weighed; the owner chose one home inside `movement` (2026-12-23).

- In `movement` for a player and `behavior` for an NPC, as `knockback` does today. That is one field in two places: `KnockbackResponse` is one type, but the two fields are documented and parsed apart (`js/movement.rs`, `js/entity.rs` and their Luau twins). `spacingRadius` is split the same way, between `movement.capsule` and `behavior`.
- Beside both, as `weaponSpeed`, decided but not yet built, does. It splits one body's motion between two blocks and needs a rule for a descriptor with neither.
- In `movement` for both, chosen. No `content/dev` script authors `behavior.knockback`; nine author an NPC's `spacingRadius`, and `player.ts` a player's. None carries `movement` and `behavior` together. Engine code already guards that pairing as "an unusual descriptor" (`player_life::is_player_pawn`).

**Raise the per-tick floor push** instead of following the surface. It keeps a hidden speed cap and lifts flat-wall contacts, which is the jitter the cap was added to stop.

**One mesh per climb class** instead of steepness per region. It costs a bake and a section for each class, and ties maps to the NPCs that existed at bake time.

**Two numbers**, `fullSpeedSlope` and `maxSlope`. They can contradict each other, and cannot say "stands but cannot climb" or "slips".

**Pairs**, as `timeline` keyframes:

```typescript
falloff: [[0, 1], [19, 0], [20, -0.1]],
```

Shorter, but a reader must know what each number is. `timeline` holds many keyframes; this holds about three, written once.

**A map keyed by angle:**

```typescript
falloff: { 0: 1, 19: 0, 20: -0.1 },
```

JavaScript keys are strings, integer keys iterate before decimals, and a repeated angle overwrites silently. In Luau, `lua_to_json` rejects a table whose integer keys are not exactly 1 to n.

## Replay

The wire carries the floor normal only while `Sliding` (`movement_state.rs`). Any other state that reads `last_floor_normal` at tick start can diverge on the first replayed tick. A down-cast from the tick-start pose needs no wire field. The jump launch is set in the intent, before the substrate runs, so its climb needs that same cast.

The player movement descriptor serializes whole into the tuning payload (`TUNING_PAYLOAD_EPOCH`, 21).

## Three walkable limits today

- Player: the authored `maxSlope`.
- Enemies and foot planting: `WALKABLE_SURFACE_MIN_UP_DOT`, 0.643. cos 50° is 0.6428, so exactly 50° fails.
- Navmesh bake: 45°. Changing the default misses the bake cache by itself.

## Routing by steepness

- `NavRegion` holds a cell rectangle and a floor band, no steepness. The bake drops the normal once it has passed the slope filter.
- A* prices a crossing by horizontal distance alone.
- Combat slots share each slot's route to the target across a batch (`placement_cache`), which holds only while every enemy routes alike.

**Joining cells.** Neighbours join only within a step height, so the steepest straight ramp that connects is `atan(step / cell)`. Foot-to-top joins, 6 m rise, step 0.5, bake ceiling 70°:

| Cell | Heading | Today | Joined along the face's rise |
|---|---|---|---|
| 0.25 m | straight | to 63°; 65° cut | to 69.9° |
| 1 m | straight | 26°; 30° cut | to 69.9° |
| 1 m | diagonal | 30°; 45° cut | to 69.9° |

With the new rule on, a 0.55 m ledge stays cut and the shipped bake tests pass.

**Ceiling 70° against 45°.** Region and portal counts are identical on `campaign-test`, `movement-feel`, `mover-setpiece`, `stress-street` and `stress-warren-mini`: none has walkable ground between the two.

**Region count.** An 8 m wide, 6 m tall, 30° ramp bakes 44 regions straight and 1,152 diagonal, because a region is one level and each diagonal cell differs. Steeper ramps have fewer cells and so fewer regions. This is shipped behaviour.

## Players above melee

For the follow-up brief. Read from source, not run in the game.

- **Contact range ignores height.** `compute.rs` tests `distance_xz` against `maxRange`, so an enemy at a slope's foot still hits a player partway up. The reference jab (2 m) and slam (3.5 m) reach about 1.4 m and 2.9 m past the foot, since erosion holds the enemy's centre back.
- **Routing gives up sooner than reach does.** `resolve_region_at` snaps a target to the mesh within agent radius + 1.5 cells, 0.775 m across. Past that a chaser has no route: it finishes the one it holds, then stands. A distant enemy never sets out.
- **Not only slopes.** A target on a disconnected region, such as a crate top taller than a step, has no route either. With equal slopes, a default enemy now follows a player up any face that player can climb.
- `brain.targetReachable` already tells a behavior graph.
- **Going down after a target is one question for slopes and ledges** (raised by the owner, 2026-12-23: melee enemies might chase down where ranged ones hold).
  - It is mostly a slide, not a walk. Under the default `falloff` an NPC can stand but not climb only from 19° to 20° past its `climbAngle`; past that it slides, as off a ledge.
  - Slopes need no new bake, since version 4 records them. Ledge drops need baked drop links, which the roadmap lists under Baked spatial-AI data.
  - The engine has no melee or ranged label. An attack is contact stats or a weapon, and `E16--melee` gives weapons a melee mode. Reach tells them apart: a default could hold while any attack the NPC carries can reach the target from where it stands, and go down otherwise.
  - It is a choice, so its setting belongs in `behavior`.
  - The owner's shape (2026-12-23): each NPC class carries how strongly it prefers close quarters and how strongly it prefers range. A sniper keeps the high ground; a brute with animal instincts chases its prey with no regard for getting back up. Reach then settles only what those values leave open.

## Test content

No dev map has a reachable steep ramp. `movement-feel`'s 50–66° faces belong to its ceiling dome, and `stress-env-volumes`' 48° face belongs to a gravity volume.

## Ordering pins

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| O1 | Jump and dash pressed on one tick on a 60° face, or an air dash into it | The jump clears grounded before dash entry reads it, so the dash starts airborne and meets the face in that tick or later | The uphill limit applies from the first grounded tick on the face |
| O2 | Run from flat ground onto a ramp | At tick start the floor is flat; the sweep meets the ramp within the tick | Full horizontal speed on that tick and the next |
| O3 | Run over a crest, player and enemy, single and multi-tick steps | The ramp ends within the tick; the floor snap follows the sweep | Grounded at tick end, no upward velocity carried to the next tick or sub-step |
| O4 | Reconcile whose replay window spans a foot, a crest or a 50°-to-60° change, not sliding | The snapshot restores an older pose without its floor normal; the client still holds a newer one | The first replayed tick reads the face under the restored pose |
| O5 | Ramps built at exactly 50° and exactly 70°, facing several headings | Measured angle rounds to either side of the edge | 50° is full speed on every heading, for players and enemies. 70° slips and stays grounded on every heading |
| O6 | Running jump lands on a rising ramp with a jump buffered | The landing tick starts airborne and ends grounded; the buffered jump fires on the next tick | Landing keeps horizontal speed, so the jump adds the climb a grounded run would |
| O7 | Five dashes on a 69° face, each as the cooldown ends | The pawn stands between dashes, since the scale is 0 | Each gains no more than the first |
| O8 | Enemies with different slopes pick slots around one target on one tick | The batch shares target-side work; whichever is scored first fills the cache | Each verdict matches the enemy scored alone, in any order |
| O9 | An enemy is knocked onto ground past its climb or its footing while it holds a route planned elsewhere | Knockback ends after the route was planned; the route's next waypoint lies up the face | It never climbs the face toward the old route. Past its footing it slides, below 0 it slips, and it replans from the face or from where it comes to rest |
| O10 | An enemy holds a route over a face it cannot climb, after a knock off the ledge above or a reload that lowers its `climbAngle`, and no other way exists | The replan fails while the old route still has waypoints ahead | The old route is dropped, as one through a closed door is. It reads as blocked and stands |
| O11 | A default enemy and a `climbAngle: 35` one are scored for the same slot on a 60° face in one batch | Whichever is scored first fills the shared slot-grounding answer | The first may claim it and the second may not, in either order |
| O12 | An enemy spawns on, or is knocked onto, a face where its scale is exactly 0 | It comes to rest there, and its first plan starts on refused ground | It walks down off the face and routes on. It never climbs it |
