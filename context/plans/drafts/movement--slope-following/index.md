# movement--slope-following

Brief · compact · reads: `context/lib/movement.md` §1 §2 §4 §6, `context/lib/scripting.md` §5, `context/lib/build_pipeline.md` (Navmesh agent defaults), `context/lib/networking.md` (tuning payload) · read at 176f3583

## Problem

The owner reported that walk and run speed "crater to a crawl" on any slope. This is an observed defect: `integrate_collision` zeroes vertical velocity on every walkable contact, so a grounded pawn climbs only by the per-tick floor push, about 1.2 m/s, whatever its speed or `maxSlope`. A 30° ramp cuts an 11 m/s run to 2.1 m/s. `step_up` adds a second stall: it needs `step_height + radius` of clear space past a riser, so it refuses ordinary stairs whose next riser stands closer. Enemies share both faults. When this is done, players and enemies climb ramps and stairs at their own speed. An author shapes how steepness slows a player with one list, from full speed through standing still and slipping back to losing footing, and an uphill jump leaves the ground.

## Decisions

- **Grounded motion follows the surface at full horizontal speed.** Every grounded state but swim does, uphill and down, and so do enemies. A swimmer touching a sloped pool floor moves as today. Knockback, drift and spacing take the same path, so layers never disagree about the floor. Stored vertical velocity still ends a grounded tick at zero, so a crest launches nobody. This is substrate behavior, not a tunable: nothing authored should bring the stall back.
- **Landing keeps horizontal speed**, on a ramp as on flat ground. Otherwise every jump up a ramp ends in the crawl. A straight drop gains no sideways speed.
- **`ground.slopeSpeed` replaces `ground.maxSlope`.** It is an ordered list of points, linear between them. One list gives the slowdown and the end of footing, so the two cannot contradict. This departs from the typed command buffer that `movement.md` §2 names for response curves: an expression cannot say where footing ends, and a list is checked whole at load. A leftover `maxSlope` rejects the descriptor and names its replacement, as a leftover `viewFeel.slide` does.
- **What a point means.** `speedScale` multiplies the uphill part of the walk, run or crouch target. Across, downhill and at rest are unscaled at `0` and above. At `0` the pawn stands but cannot climb. Below `0` it slips downhill at that share of its walk speed, input or none, unless its input already carries it down faster. Slipping is lost grip, not driven movement, so a life state's `speedScale` does not stop it.
- **Footing ends at the last point.** Steeper than its `slope`, a surface is not floor and gravity slides the pawn, as past `maxSlope` today. Without that end a negative scale would creep pawns down walls.
- **Valid lists.** At least two points. The first is `{ slope: 0, speedScale: 1 }`, since `ground.speed` already owns flat speed. Slopes strictly increase, up to 80. Scales lie in [-1, 1]. An invalid list rejects the descriptor and names the point.
- **Default: full speed to 50°**, standing still at 69°, slipping by 70° (owner, 2026-12-23). The dev players drop `maxSlope: 45` and take it.
- **Only a face taller than `stepHeight` scales speed.** Curbs, bevels and stairs never do. Without this rule a runner stops dead at a 15 cm curb.
- **Slowing goes through the locomotion target.** Speed above the scaled target bleeds at ground friction, so a run-up carries a little way. Stored horizontal velocity stays true to the motion, which animation and view feel read.
- **Dashes and slides get no higher than a running start** on a face where `speedScale` is below 1, counting the speed carried out of them (owner, 2026-12-23). Otherwise a dash climbs 35 m of a face the pawn cannot walk. Up to the last full-speed point they keep all their speed.
- **Knockback and push stay unscaled**, as `movement.md` §2 leaves them for a life state's `speedScale`. A shove or a wind can carry a pawn up a face it cannot walk.
- **`air.climbJumpCap`: a grounded jump adds the pawn's climb rate, up to this cap** (owner, 2026-12-23). It defaults to `jumpVelocity`, which holds any plain jump's rise under 4.8 m at the dev player's tuning; `0` turns it off. Climb never lowers a jump. Coyote and air jumps add none: the ground that gave the climb is gone.
- **Stairs climb without a stall when each rise fits the step height and the pitch is at most 50°**, for players and enemies. Full speed needs treads as deep as the capsule is wide; narrower treads may cost speed, never progress. Step-up still ends at the shipped limit it shares with the vault, 1 cm above `stepHeight` measured from the feet. A top above it is refused by its contact height, not by the capsule's rounded edge.
- **One engine-owned 50° for enemies.** `nav_max_slope` defaults to 50 and enemies accept exactly 50°, both from one foundation constant. Today the constant rejects 50° itself while the bake defaults to 45°. Existing maps need a rebake to route enemies over 45–50° ramps.
- **Slope checks derive from the tick-start pose.** `movement.md` §4 allows it, and reconcile replay recomputes them on its first tick. No command, snapshot or entity field changes. `slopeSpeed` and `climbJumpCap` reach clients in the tuning payload, whose epoch bumps.
- **Accepted: hopping and repeated dashes beat the slowdown.** Near the top of the default list, jump-spam climbs about 5 m/s where walking cannot, and a dash on every cooldown about 6 m/s. A face meant to hold players must be steeper than the last point; there jump-spam gains about 1 m.
- **Non-goals.** Enemies on slopes past 50° (see Open questions). Negative angles for downhill tuning. Per-surface friction. Vaulting a face the player can now stand on: it is floor, so the pawn walks it. Foot planting past 50°.

### Scripting surface

```typescript
// Inside defineEntity({ components: { movement: { ... } } }). Both new fields are optional.
ground: {
  speed: { walk: 7.0, run: 11.0, crouch: 3.0 },
  accel: 15.0,
  stepHeight: 0.5,
  slopeSpeed: [                      // these points are the default
    { slope: 0,  speedScale: 1 },
    { slope: 50, speedScale: 1 },    // full speed up to here
    { slope: 69, speedScale: 0 },    // can stand, can't climb
    { slope: 70, speedScale: -0.1 }, // slips back; any steeper and gravity slides you
  ],
},
air: {
  climbJumpCap: 6.86,                // m/s; defaults to jumpVelocity, 0 turns it off
  /* remaining air fields unchanged */
},
```

Luau ships the same shape: `{ slope = 50, speedScale = 1 }`.

## Acceptance

### Automated

#### Ramps, default list
- [ ] Walk, run and crouch hold full horizontal speed uphill, across and down at 5°, 30°, 45° and 50°, with no airborne tick and no static overlap past the shipped invariant.
- [ ] At 60° an uphill run settles at the interpolated scale, and a diagonal run loses only its uphill part. At 69° held input gains nothing. An idle pawn at 60° and at 69° stays put.
- [ ] At 69.5° a pawn slips downhill at about 5% of walk speed, idle and with uphill input alike, and stays grounded. Downhill input there still runs at full speed. A life state with `speedScale: 0` slips the same, and so does a crouched pawn.
- [ ] A run from flat ground onto a 69° face carries more than 2 m up it, then stops and holds. On each tick of the climb the stored horizontal velocity matches the distance moved.
- [ ] At 71° a pawn loses footing and slides. Three seconds of jump-spam gains less than 1.5 m.
- [ ] A run from a flat floor onto a 30°, 45° and 50° ramp has no tick below full horizontal speed as it crosses the foot, for players and for enemies. (O2)
- [ ] A run up onto a flat top, and down onto a flat floor, stays grounded and keeps its speed. (30°, 50°)
- [ ] A pawn on a ramp carried by a mover climbs as on a static ramp.
#### Small features
- [ ] A run crosses curbs of 5, 15, 40 and 49 cm, and 60° bevels up to step height, with no tick below full speed.
#### Authored lists
- [ ] `[0→1, 50→1]` runs at full speed at 49° and slides at 51°. `[0→1, 45→0.6, 69→0, 70→-0.1]` runs at 0.8 scale at 22.5°.
- [ ] TypeScript and Luau load the Scripting surface example, and it moves identically to a descriptor that omits both fields. Both reject, naming the field and point: a list of one; a first point other than 0 and 1; equal or falling slopes; a slope above 80; a scale outside [-1, 1]; a non-finite value; a leftover `maxSlope`; a negative `climbJumpCap`. With `jumpVelocity` at 5 and `climbJumpCap` omitted, the cap is 5.
#### Jumps
- [ ] A flat jump is unchanged. A jump up 30° at a run, from a crouch-walk and out of a slide rises higher than the same jump on flat ground, and is airborne longer than with the cap at `0`. Peak rise at 30°, 40° and 50° never exceeds that of a flat jump launched at `jumpVelocity + climbJumpCap`.
- [ ] A running jump or drop that lands on a rising 30° or 50° ramp keeps the horizontal speed it had on the tick before landing. A pawn dropped straight onto a 45° ramp gains no horizontal speed. (O6)
- [ ] A jump while running downhill or slipping launches as on flat ground. A coyote jump off a ramp's top edge and an air jump over a ramp add no climb. A buffered jump landing on a ramp counts as grounded.
#### Stairs
- [ ] Players and enemies climb flights of 8/16, 12/16, 16/16, 16/24, 16/32 and 18/16 (rise/tread, map units) without a stall, players at full walk and run speed.
- [ ] Players climb 8/8, 8/12 and 12/12 without getting stuck. Measure and report the speeds.
- [ ] A 0.55 m ledge and a wall are refused at `stepHeight` 0.5, and so is a legal step under a ceiling too low to stand. A 0.5 m ledge is climbed. With a ground vault authored, no ledge height between step and vault is refused by both.
#### Enemies
- [ ] An enemy holds its speed up 30°, 45° and 50° ramps, and refuses 51°. (O5) A default bake connects a 50° ramp and not a 51° one. An authored `nav_max_slope` still wins.
- [ ] An enemy that runs up a 30° and a 50° ramp onto a flat top, and over a crest that falls away as steeply, stays grounded and carries no upward velocity past it, stepped every tick and several ticks at once. (O3)
#### Other motion
- [ ] On 55°, 60° and 69° faces, each of these rises, within half a second of starting on the face or meeting it, no higher than a run into the face does in the same time, plus the height two ticks of its travel gain there: a dash started on the face, a dash into it from flat ground, a dash into it from the air, a jump and dash pressed together on it, and a slide into it. No case reaches the ramp's top. (O1)
- [ ] A dash up 50° covers the same horizontal distance as on flat ground. Dashing across or down a 60° face is unlimited.
- [ ] On a 69° face, each of five dashes thrown as the cooldown allows gains no more than the first. (O7)
- [ ] A knockback shove into a 30° ramp carries a player, and an enemy, up it instead of stopping at its foot.
- [ ] On a 69° face, an uphill knockback shove and an uphill push volume each carry an idle player up it, over the same horizontal distance as on flat ground.
- [ ] Downhill slides keep their shipped speeds and exits. Swim is unchanged, sloped pool floors included, and so is vault on faces steeper than the last point. (regression guard)
#### Co-op
- [ ] Client and host agree while a client walks, slips, jumps and dashes on ramps under latency. A reconcile whose replay window spans a ramp's foot, its crest, or a change from a 50° to a 60° face adds no correction of its own, walking, crouched, dashing or sliding. (O4)
- [ ] A client predicts with the host's `slopeSpeed` and `climbJumpCap`, not its local descriptor's. A payload of the older epoch is refused.
#### Recorded traces
- [ ] The ramp, stair, step-up and player-mover traces are re-recorded once each difference is traced to this brief. Every other recorded trace holds unchanged.

### Manual
- [ ] On a new dev course of labelled ramps (20° to 75°), stairs, curbs, a crest and a barrier wall: ramps to 50° feel like flat ground, the slowdown reads as effort, and slipping reads as losing grip. Footsteps, bob and run animation match the motion.
- [ ] The owner judges uphill jumps at the default cap, and dashing up and off ramps, including the drop in dash climb just past 50°.
- [ ] Enemies chase a player up a 45–50° ramp and up steep stairs on the rebaked course.
- [ ] Two-machine co-op on the course shows no rubber-banding on slopes.

## Path

- **Follow.** After step-up in `integrate_collision`, set vertical velocity from the floor normal so motion is tangent, for each layer. Enemies need the same in `agent_motion`'s own loop, which has no clamp on upward velocity after a crest. Rival: raise the per-tick floor push. It keeps a hidden speed cap and lifts flat-wall contacts, which is the jitter the cap was added to stop.
- **Scale.** Turn the wish in `normal_intent` and `crouching_intent` before `ground_locomotion`: scale the uphill part, or hold it at the slip speed. The prototype clamped velocity in the substrate first, and lost the run-up.
- **Bursts.** Where the scale is below 1, hold uphill speed to the run speed, then bleed a dash's or slide's excess at ground friction. That needs no new state (`research.md`).
- **Which face.** Read the angle under the capsule centre with a down ray, never the contact normal: a capsule touching a curb's edge reports a steep one. Then confirm that the face spans more than a step.
- **Stairs.** `swept::step_up` samples a few spots just past the riser and takes the first whose contact height fits the step. Players and enemies share it.
- **First slice:** follow plus the co-op rows, since a floor normal read from the prior tick is what would break replay. The rest is prototyped (`research.md`).
- **Fixed-threshold sites.** `COS_WALKABLE` also classifies floors for mover contact and teleporter touch. Audit each for a player standing between 50° and the list's end. Foot planting shares the constant and stays as it is.
- **Order.** Land before the `player-descriptor-composition` draft, which renames this block, and update that draft's field list. `overlap_tests.rs` and `movement/mod.rs` are past 800 lines; put new tests in their own file.
- **Docs:** `docs/scripting-reference.md`, the FGD's `nav_max_slope` text, the `jumpVelocity` field doc, and the apex comment in `player.ts`.

## Boundary inventory

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| `slopeSpeed` | `GroundParams::slope_speed` | tuning payload `slope_speed`, always the resolved list | `ground.slopeSpeed` | `ground.slopeSpeed` | n/a |
| point | `SlopeSpeedPoint { slope, speed_scale }` | `slope`, `speed_scale` | type `SlopeSpeedPoint`: `slope`, `speedScale` | type `SlopeSpeedPoint`: `slope`, `speedScale` | n/a |
| `climbJumpCap` | `AirParams::climb_jump_cap` | tuning payload `climb_jump_cap`, always the resolved value | `air.climbJumpCap` | `air.climbJumpCap` | n/a |
| nav slope default | shared foundation constant, 50° | navmesh section field, unchanged | n/a | n/a | `nav_max_slope` |

## Open questions

- Is it acceptable that a player can stand on a 50–69° face where melee enemies cannot follow? The facts are in `research.md` (Players above melee). — owner: project owner — **blocks build**
- Whether narrow treads can reach full speed at a small cost. — **delegated**: the executor decides from the measured speeds and reports it in the plan of record
