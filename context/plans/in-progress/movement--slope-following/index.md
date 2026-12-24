# movement--slope-following

Brief · resumable · Epic 11 · reads: `context/lib/movement.md` §1 §2 §4 §6, `context/lib/scripting.md` §5 §9, `context/lib/entity_model.md` §7c, `context/lib/build_pipeline.md` §Navigation bake, `context/lib/networking.md` (tuning payload) · read at 176f3583

## Problem

The owner reported that walk and run speed "crater to a crawl" on any slope. This is an observed defect: `integrate_collision` zeroes vertical velocity on every walkable contact, so a grounded pawn climbs only by the per-tick floor push, about 1.2 m/s, whatever its speed or `maxSlope`. A 30° ramp cuts an 11 m/s run to 2.1 m/s. `step_up` adds a second stall: it needs `step_height + radius` of clear space past a riser, so it refuses ordinary stairs whose next riser stands closer. Enemies share both faults. How steep a character can climb is also not the author's to give: enemies share a fixed limit, and the navmesh does not record steepness. The owner asked for climbing ability per player class and per NPC (2026-12-23). When this is done, players and enemies climb ramps and stairs at their own speed. Each class and each NPC has its own climb angle and its own curve past it, from slowing through standing still and slipping to losing footing. NPCs route by theirs, and an uphill jump leaves the ground.

## Decisions

- **Grounded motion follows the surface at full horizontal speed.** Every grounded state but swim does, uphill and down, and so do enemies. A swimmer touching a sloped pool floor moves as today. Knockback, drift and spacing take the same path, so layers never disagree about the floor. Stored vertical velocity still ends a grounded tick at zero, so a crest launches nobody. This is substrate behavior, not a tunable: nothing authored should bring the stall back.
- **Landing keeps horizontal speed**, on a ramp as on flat ground. Otherwise every jump up a ramp ends in the crawl. A straight drop gains no sideways speed.
- **A `slopes` block gives each character its climbing** (owner, 2026-12-23). It sits inside `movement`, for players and NPCs alike. `climbAngle` is the steepest slope climbed at full speed. `falloff` is an ordered list of what happens past it, by degrees past, linear between points. Raising the angle moves the whole curve. This departs from the typed command buffer that `movement.md` §2 names for response curves: an expression cannot say where footing ends, and a list is checked whole at load.
- **An NPC descriptor takes a `movement` block** (owner, 2026-12-23: one home, never two). `behavior` decides what an NPC does; `movement` says how its body moves. It holds what players and NPCs share, `slopes`, `knockback` and `spacingRadius`, each declared, parsed and documented once. It is optional, and so is every entry.
- **A descriptor with `behavior` is an NPC everywhere**: its `movement` shape, `lifeStates`, faction and equipment. Today `movement` wins, and such a descriptor becomes a player with a brain. A player-only key in an NPC's block, such as `capsule` or `ground`, rejects the descriptor and names the key. The TypeScript types tell the two apart too, so an editor still flags a player with no `ground`.
- **`knockback` and `spacingRadius` move to that one home** (owner, 2026-12-23). `behavior.knockback` becomes `movement.knockback`. `behavior.spacingRadius` and `movement.capsule.spacingRadius` become `movement.spacingRadius`. A leftover rejects the descriptor and names its replacement. Meanings and defaults are unchanged.
- **A script reload updates a live NPC's whole `movement` block** (owner, 2026-12-23), as it does a live player's. An entry or block the reload drops returns to its default. Fields in `behavior` keep the reload rules they have.
- **A reload reaches a live player at any world height** (owner, amended 2026-12-23). Today it is refused for a player whose new capsule would reach below world height 0, as if every floor lay there, so a `slopes` edit never arrives. On a floor above 0 a taller capsule sinks into the ground instead. Now it always applies, and a capsule that changes size keeps its feet where they were. Headroom is not checked: a reload has no collision world.
- **`slopes` replaces `ground.maxSlope`.** A leftover `maxSlope` rejects the descriptor and names its replacement, as a leftover `viewFeel.slide` does.
- **What a point means.** `speedScale` multiplies the uphill part of a player's walk, run or crouch target, and of an NPC's steering speed. Across, downhill and at rest are unscaled at `0` and above. At `0` the character stands but cannot climb. Below `0` it slips downhill at that share of its walk speed, input or none, unless its input already carries it down faster. Slipping is lost grip, not driven movement, so a life state's `speedScale` does not stop it.
- **Footing ends at the last point.** Steeper than `climbAngle` plus its `degreesPast`, a surface is not floor for that character and gravity slides it, as past `maxSlope` today. Without that end a negative scale would creep pawns down walls.
- **Valid blocks.** Both entries are optional. `climbAngle` is 0 or more, and footing ends at 80° or less. `falloff` has at least one point; the first is `{ degreesPast: 0, speedScale: 1 }`; degrees strictly increase; scales lie in [-1, 1]. An invalid block rejects the descriptor and names the entry.
- **One engine default for players and NPCs: full speed to 50°**, standing still at 69°, slipping by 70° (owner, 2026-12-23). So a default enemy follows a default player up any slope that player can climb. The dev players drop `maxSlope: 45` and take it.
- **Only a face taller than the step height scales speed**, for players, NPCs and routes. Curbs, bevels and stairs never do. Without this rule a runner stops dead at a 15 cm curb.
- **Slowing goes through the locomotion target.** Speed above the scaled target bleeds at ground friction, so a run-up carries a little way. Stored horizontal velocity stays true to the motion, which animation and view feel read.
- **Dashes and slides get no higher than a running start** on a face where `speedScale` is below 1, counting the speed carried out of them (owner, 2026-12-23). Otherwise a dash climbs 35 m of a face the pawn cannot walk. Up to the last full-speed point they keep all their speed.
- **Knockback and push stay unscaled**, as `movement.md` §2 leaves them for a life state's `speedScale`. A shove or a wind can carry a pawn up a face it cannot walk.
- **`air.climbJumpCap`: a grounded jump adds the pawn's climb rate, up to this cap** (owner, 2026-12-23). It defaults to `jumpVelocity`, which holds any plain jump's rise under 4.8 m at the dev player's tuning; `0` turns it off. Climb never lowers a jump. Coyote and air jumps add none: the ground that gave the climb is gone.
- **Stairs climb without a stall when each rise fits the step height and the pitch is at most 50°**, for players and enemies, whatever their `climbAngle`. Full speed needs treads as deep as the capsule is wide; narrower treads may cost speed, never progress. Step-up still ends at the shipped limit it shares with the vault, 1 cm above `stepHeight` measured from the feet. A top above it is refused by its contact height, not by the capsule's rounded edge.
- **An NPC routes by its own slopes.** It plans over no ground where its scale is 0 or less, up or down, so it never chooses to go down a slope it cannot climb back. The one exception: an NPC already on such ground, spawned or knocked there, may walk down off it, or it would stand there for good (owner, 2026-12-23). It weighs a slow climb by the time it takes, so a heavy goes round where a scout goes straight up. Every reachability answer is that NPC's own: chase, `brain.targetReachable` and combat slots. It claims no slot where it would slip.
- **A leap lands only on ground its NPC would route over**, so never where it would slip (owner, 2026-12-23). A spot that fails moves along the leap's line as one off the navmesh does. The leap runs there along a route by the NPC's own slopes. With none it stands, and drops any route it held.
- **The navmesh records how steep each region is.** This is the explicit migration `build_pipeline.md` §Navigation bake asks for before the one canonical agent changes: its slope limit moves to each NPC, while radius, height and step stay one per map. A new NPC needs no rebake. `nav_max_slope` becomes the map's ceiling and defaults to 70, where default footing ends; an NPC that climbs steeper routes only up to it.
- **Slope never cuts a route by cell size.** A ramp an NPC can climb connects at any cell size and heading.
- **Slope checks derive from the tick-start pose.** `movement.md` §4 allows it, and reconcile replay recomputes them on its first tick. No command, snapshot or entity field changes. A player's `slopes` and `climbJumpCap` reach clients in the tuning payload, whose epoch bumps. An NPC's stay on the host, which alone moves NPCs.
- **Accepted: hopping and repeated dashes beat the slowdown.** Near the end of the default `falloff`, jump-spam climbs about 5 m/s where walking cannot, and a dash on every cooldown about 6 m/s. A face meant to hold everyone must be steeper than the best climber's footing; there jump-spam gains about 1 m.
- **Non-goals.** What an NPC does when its target is out of its reach, going down a slope or ledge it cannot climb back included: its own brief (roadmap, Epic 10, Range preference and going down after a target), since a crate top has the same gap. Slopes that change in play, by gear or level: `climbAngle` can widen from a number to an expression as `weaponSpeed` does, but a player's then needs a predicted, replicated value. Negative angles for downhill tuning. Per-surface friction. Vaulting a face the player can now stand on: it is floor, so the pawn walks it. Foot planting and corpses, which keep the fixed 50°. Moving an NPC's `moveSpeed` out of `behavior`: only NPCs have it, so it has one home already, and it is required, so the `movement` block could no longer be optional.

### Scripting surface

```typescript
defineEntity({
  components: {
    movement: {
      air: {
        climbJumpCap: 6.86,                    // m/s; defaults to jumpVelocity, 0 turns it off
        /* remaining air fields unchanged */
      },
      slopes: {                                // these values are the default
        climbAngle: 50,                        // full speed up to here
        falloff: [
          { degreesPast: 0,  speedScale: 1 },
          { degreesPast: 19, speedScale: 0 },    // can stand, can't climb
          { degreesPast: 20, speedScale: -0.1 }, // slips back; any steeper and gravity slides it
        ],
      },
      spacingRadius: 0.6,                      // was capsule.spacingRadius
      /* capsule, ground, fall … otherwise unchanged, but ground no longer takes maxSlope */
    },
  },
});

// An NPC's movement block holds only what it shares with players. Every entry is optional.
defineEntity({
  components: {
    behavior: bruteGraph,
    movement: { slopes: { climbAngle: 35 }, knockback: { scale: 0.5 }, spacingRadius: 0.8 },
  },
});
```

Luau ships the same shape: `{ degreesPast = 19, speedScale = 0 }`.

## Acceptance

### Automated

#### Ramps, default slopes
- [ ] Walk, run and crouch hold full horizontal speed uphill, across and down at 5°, 30°, 45° and 50°, with no airborne tick and no static overlap past the shipped invariant. A ramp built at exactly 50° does so on every heading. (O5)
- [ ] At 60° an uphill run settles at the interpolated scale, and a diagonal run loses only its uphill part. At 69° held input gains nothing. An idle pawn at 60° and at 69° stays put.
- [ ] At 69.5° a pawn slips downhill at about 5% of walk speed, idle and with uphill input alike, and stays grounded. Downhill input there still runs at full speed. A life state with `speedScale: 0` slips the same, and so does a crouched pawn.
- [ ] A run from flat ground onto a 69° face carries more than 2 m up it, then stops and holds. On each tick of the climb the stored horizontal velocity matches the distance moved.
- [ ] At exactly 70° a pawn slips and stays grounded, on every heading. (O5)
- [ ] At 71° a pawn loses footing and slides. Three seconds of jump-spam gains less than 1.5 m.
- [ ] A run from a flat floor onto a 30°, 45° and 50° ramp has no tick below full horizontal speed as it crosses the foot, for players and for enemies. (O2)
- [ ] A run up onto a flat top, and down onto a flat floor, stays grounded and keeps its speed. (30°, 50°)
- [ ] An enemy with default slopes, stepped every tick and several ticks at once: at 60° its uphill speed settles at the interpolated scale; at 69° it gains nothing uphill and holds; at exactly 70° it slips and stays grounded, on every heading; at 71° it loses footing and slides. At 69.5° it slips at about 5% of its `moveSpeed` whether it chases, has arrived or has no destination, and whatever its activity's `speed`. A slow climb never trips stuck recovery.
- [ ] A player and an enemy on a ramp carried by a mover climb as on a static ramp. An enemy resting on a 60° mover face is carried between its steps too.
#### Small features
- [ ] A run crosses curbs of 5, 15, 40 and 49 cm, and 60° bevels up to step height, with no tick below full speed.
#### Authored slopes
- [ ] Two player classes and two NPCs, each with its own angle and curve, move on one course at once, each by its own values. With `climbAngle: 35` alone, each kind climbs 35° at full speed, stands but cannot climb at 54°, and slides at 56°.
- [ ] A one-point `falloff` runs at full speed 1° under the climb angle and slides 1° over it. At exactly the climb angle it is floor on every heading, and an enemy routes up it. (O5) `climbAngle: 0` with points 0→1, 45→0.6, 69→0 and 70→-0.1 runs at 0.8 scale at 22.5°.
- [ ] TypeScript and Luau load the Scripting surface example, and its first entity moves identically to a descriptor that omits `slopes` and `climbJumpCap`. Both reject, naming the entry and point: an empty list; a first point other than 0 and 1; equal or falling degrees; footing past 80°, `climbAngle: 65` alone included, where the message says the default `falloff` ends 20° past it; a negative `climbAngle`; a scale outside [-1, 1]; a non-finite value; a leftover `maxSlope`; a negative `climbJumpCap`; a leftover `behavior.knockback`, `behavior.spacingRadius` or `capsule.spacingRadius`; a player-only key in an NPC's `movement`. With `jumpVelocity` at 5 and `climbJumpCap` omitted, the cap is 5.
- [ ] `movement.knockback` shoves an NPC exactly as the same `behavior.knockback` did, and `movement.spacingRadius` keeps the same distances for players and NPCs as the two old fields did. Dev content and docs author only the new names.
- [ ] An NPC with a `movement` block still spawns, targets, replicates, wears its equipment and takes a faction and NPC life states as an NPC, and never as a player. In the TypeScript types, a player that omits `ground` is an error, and the Scripting surface example is not.
- [ ] A reload that edits `slopes`, `knockback` or `spacingRadius` reaches live players and live NPCs on the next tick, and NPCs spawned after it, and a connected client keeps the new distance from a live NPC. One that drops an NPC's `movement` block returns it to the defaults. An NPC's `moveSpeed` edit still waits for the next spawn.
- [ ] A reload that edits a player's movement reaches one standing on a floor at 5 m, at 0 and at -5 m. One that makes the capsule taller, shorter or wider leaves the feet where they were, standing and crouched, and a connected client agrees.
#### Jumps
- [ ] A flat jump is unchanged. A jump up 30° at a run, from a crouch-walk and out of a slide rises higher than the same jump on flat ground, and is airborne longer than with the cap at `0`. Peak rise at 30°, 40° and 50° never exceeds that of a flat jump launched at `jumpVelocity + climbJumpCap`.
- [ ] A running jump or drop that lands on a rising 30° or 50° ramp keeps the horizontal speed it had on the tick before landing. A pawn dropped straight onto a 45° ramp gains no horizontal speed. (O6)
- [ ] A jump while running downhill or slipping launches as on flat ground. A coyote jump off a ramp's top edge and an air jump over a ramp add no climb. A buffered jump landing on a ramp counts as grounded.
#### Stairs
- [ ] Players and enemies climb flights of 8/16, 12/16, 16/16, 16/24, 16/32 and 18/16 (rise/tread, map units) without a stall, players at full walk and run speed. An enemy with `climbAngle: 35` climbs them as a default one does.
- [ ] Players climb 8/8, 8/12 and 12/12 without getting stuck. Measure and report the speeds.
- [ ] A 0.55 m ledge and a wall are refused at `stepHeight` 0.5, and so is a legal step under a ceiling too low to stand. A 0.5 m ledge is climbed. With a ground vault authored, no ledge height between step and vault is refused by both.
#### Enemies and routes
- [ ] An enemy holds its speed up 30°, 45° and 50° ramps, on every heading. (O5)
- [ ] Ramps of 30°, 50°, 60° and 69° join foot to top at 0.25 m and 1 m cells, straight and diagonal to the grid. A 71° ramp and a 0.55 m ledge do not. An authored `nav_max_slope` still wins. Two cold bakes are byte-identical.
- [ ] The floor and the landing that a 60° ramp joins stay level ground in the bake, on every heading and at any offset from the grid, including a ramp whose edge runs through cell centres. An enemy with `climbAngle: 35` crosses both, right past the ramp's foot and lip.
- [ ] With only a 60° ramp to a ledge, `brain.targetReachable` is true for a default enemy and false for one with `climbAngle: 35`, on the same tick. The second never starts up the ramp. Placed on the ledge, it does not walk down it either.
- [ ] Given a short 60° ramp and a longer 30° one, sized so each is the quicker for its climber, an enemy with `climbAngle: 60` goes up the short one and a default enemy goes up the long one. Coming down, both take the short one.
- [ ] A 60° bevel no taller than a step blocks no enemy's route.
- [ ] No enemy claims a combat slot it cannot reach or would slip on. In a mixed crowd each gets the same verdicts as it would alone. (O8)
- [ ] On a 60° face a default enemy claims combat slots as on flat ground, and one with `climbAngle: 35` in the same batch claims none there, whichever is scored first. (O11)
- [ ] An enemy whose leap would land on ground it cannot climb lands at the nearest spot on its line that it can. One with no route to its spot by its own slopes stands, following no earlier route. Leaps on flat maps that have a route are unchanged.
- [ ] An enemy knocked off a ledge whose only way back is a face it cannot climb drops the route it held and stands. It does not run at the face. So does one whose `climbAngle` a reload lowers while it holds a route up that face. (O10)
- [ ] An enemy knocked onto a face it cannot climb slips or slides off it, then routes on. (O9)
- [ ] An enemy that starts where it can stand but not climb, spawned or knocked there, walks down off the face and routes on, at 69° and across a flat stretch of `falloff` at 0. It never climbs it, and never goes back onto it. (O12)
- [ ] A map baked before this change loads with the rebake warning and routes as before.
- [ ] Measure and report: AI tick cost for a crowd climbing ramps, and for a crowd of mixed slopes whose target none can reach. Also route cost, region count and bake time on a map of many diagonal ramps, before and after.
- [ ] An enemy that runs up a 30° and a 50° ramp onto a flat top, and over a crest that falls away as steeply, stays grounded and carries no upward velocity past it, stepped every tick and several ticks at once. (O3)
#### Other motion
- [ ] On 55°, 60° and 69° faces, each of these rises, within half a second of starting on the face or meeting it, no higher than a run into the face does in the same time, plus the height two ticks of its travel gain there: a dash started on the face, a dash into it from flat ground, a dash into it from the air, a jump and dash pressed together on it, and a slide into it. No case reaches the ramp's top. (O1)
- [ ] A dash up 50° covers the same horizontal distance as on flat ground. Dashing across or down a 60° face is unlimited.
- [ ] On a 69° face, each of five dashes thrown as the cooldown allows gains no more than the first. (O7)
- [ ] A knockback shove into a 30° ramp carries a player, and an enemy, up it instead of stopping at its foot.
- [ ] On a 69° face, an uphill knockback shove and an uphill push volume each carry an idle player up it, over the same horizontal distance as on flat ground.
- [ ] Downhill slides keep their shipped speeds and exits. Swim is unchanged, sloped pool floors included, and so is vault on faces past footing. (regression guard)
#### Co-op
- [ ] Client and host agree while a client walks, slips, jumps and dashes on ramps under latency. A reconcile whose replay window spans a ramp's foot, its crest, or a change from a 50° to a 60° face adds no correction of its own, walking, crouched, dashing or sliding. (O4)
- [ ] A client predicts with the host's `slopes` and `climbJumpCap`, not its local descriptor's. A payload of the older epoch is refused.
#### Recorded traces
- [ ] The ramp, stair, step-up and player-mover traces are re-recorded once each difference is traced to this brief. Every other recorded trace holds unchanged.

### Manual
- [ ] On a new dev course of labelled ramps (20° to 75°), stairs, curbs, a crest and a barrier wall: ramps to 50° feel like flat ground, the slowdown reads as effort, and slipping reads as losing grip. Bob and run animation match the motion.
- [ ] The owner judges uphill jumps at the default cap, and dashing up and off ramps, including the drop in dash climb just past 50°.
- [ ] On the course, a default enemy chases a player up every slope the player can climb and up steep stairs, and slows believably. A `climbAngle: 35` brute takes the gentle way round, and takes a reloaded angle without a respawn.
- [ ] Two-machine co-op on the course shows no rubber-banding on slopes.

## Path

- **Phases, each playable:** follow, landing, `climbJumpCap` and stairs; player `slopes` and bursts; the NPC `movement` block, with `slopes`, the navmesh and routes, since a brute that cannot route by its slopes would stall on them. The first alone fixes the reported crawl and can land first. Without the jump cap in it, a running jump would never leave a steep ramp. Start it with follow plus the co-op rows, since a floor normal read from the prior tick is what would break replay.
- **Follow.** After step-up in `integrate_collision`, set vertical velocity from the floor normal so motion is tangent, for each layer. Enemies need the same in `agent_motion`'s own loop, which has no clamp on upward velocity after a crest.
- **Scale.** Turn the wish in `normal_intent` and `crouching_intent` before `ground_locomotion`: scale the uphill part, or hold it at the slip speed. The prototype clamped velocity in the substrate first, and lost the run-up.
- **Bursts.** Where the scale is below 1, hold uphill speed to the run speed, then bleed a dash's or slide's excess at ground friction. That needs no new state (`research.md`).
- **Which face.** One helper for players and NPCs. Read the angle under the capsule centre with a down ray, never the contact normal: a capsule touching a curb's edge reports a steep one. Then confirm that the face spans more than a step.
- **Stairs.** `swept::step_up` samples a few spots just past the riser and takes the first whose contact height fits the step. Players and enemies share it.
- **NPC block.** Many sites read `descriptor.movement.is_some()` as "is a player". Keep that true: parse the NPC block into its own field, with the shared entries in one struct that both descriptors embed. `life_states.rs` `validate_entity` and both faction readers test `movement` before `behavior` today; each must learn the NPC block. `EntityTypeComponents` can be a union on `behavior`, which a reduced copy of the types proved under `tsc --strict`.
- **NPC reload.** The spawn path writes an agent's tuning once. `BrainPrograms::sync` already re-reads a live NPC's descriptor on a new generation, for attacks and awareness; `movement` can follow it. `warn_unreachable_contact_attacks` reads `spacingRadius` and moves with the field.
- **NPC speed.** Scale the steering velocity before it reaches `agent_motion`, so `update_stuck_ticks` judges progress against the scaled intent. `COS_WALKABLE` there and in `step_params` becomes the NPC's footing.
- **Bake.** `Fragment` already sees each triangle's normal; keep the slope beside the span height. Join neighbours along a face's own rise, not only within a step: prototyped, and it passes the shipped bake tests. Region growth compares heights alone, so one cell at a ramp's foot can mark a whole floor steep; compare slope too.
- **Search.** `astar_search` nodes are directed portal crossings, so uphill cost and refusal fit there. `endpoints_are_topologically_connected` ignores slope and is the fallback for a refused funnel. `placement_cache` shares target routes across a batch, so key them by slopes. A search for a goal it cannot reach visits everything it can, and slope makes that commoner: labelling connected regions per distinct slopes would answer it early. `leap::walkable_spot` tests only that a spot is on the navmesh; add the region's steepness there. A plan that starts on refused ground may cross it downhill until it leaves the face, and never again. When a replan fails, the agent keeps its old route unless a mover closed the way; a route over ground it can no longer climb must drop the same way.
- **Region count.** A diagonal ramp already bakes about one region per cell, and `extract_portals` compares every pair. Merging coplanar cells is the likely fix if the measured cost is bad.
- **Not prototyped:** NPC slowing, routing by slope and slides. The rest is (`research.md`).
- **Fixed-threshold sites.** `COS_WALKABLE` also classifies floors for mover contact, teleporter touch and combat-slot grounding, whose answer the batch caches by position alone. Audit each for a character standing past 50°.
- **Order.** Land before the `player-descriptor-composition` draft, which renames the ground block, and update that draft's field list. `navmesh_bake.rs`, `path.rs`, `agent_steering.rs`, `overlap_tests.rs` and `movement/mod.rs` are past 800 lines; put new tests in their own file. `E10--enemy-cover` also bumps the navmesh version; whichever lands second takes the next number and keeps both changes.
- **Docs:** `docs/scripting-reference.md` with its "Keeping players out of a model" section, the changelog, the FGD's `nav_max_slope` text, `brain.targetReachable`, the `jumpVelocity` field doc, and the apex comment in `player.ts`. In `context/lib/`, where promotion captured the contracts, drop each "not yet built" marker as it ships: `movement.md` §1, §2 and §6, `scripting.md` §9 (its exception goes), `index.md` if a route moves, `entity_model.md` §7c and its Knockback paragraph, `build_pipeline.md` §Navigation bake.

## Boundary inventory

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| `slopes` | `SlopeParams` | player: tuning payload `slopes`, always resolved; NPC: none | `movement.slopes`, type `SlopesDescriptor` | same names | n/a |
| NPC movement block | `NpcMovementDescriptor` | none | `components.movement`, type `NpcMovementDescriptor` | same names | n/a |
| `knockback` | `KnockbackResponse`, unchanged | player: as today; NPC: none | `movement.knockback`, type `KnockbackResponse` | same names | n/a |
| `spacingRadius` | `spacing_radius`, `Option<f32>` in metres | player: tuning payload, moved out of `capsule`; NPC: `WireSpacedBody` reach, unchanged | `movement.spacingRadius` | `movement.spacingRadius` | n/a |
| climb angle | `climb_angle` | `climb_angle` | `climbAngle` | `climbAngle` | n/a |
| falloff point | `SlopeFalloffPoint { degrees_past, speed_scale }` | `degrees_past`, `speed_scale` | type `SlopeFalloffPoint`: `degreesPast`, `speedScale` | type `SlopeFalloffPoint`: `degreesPast`, `speedScale` | n/a |
| `climbJumpCap` | `AirParams::climb_jump_cap` | tuning payload `climb_jump_cap`, always the resolved value | `air.climbJumpCap` | `air.climbJumpCap` | n/a |
| region steepness | `NavRegion::slope_deg` | navmesh section, below | n/a | n/a | n/a |
| map slope ceiling | `NavParams::max_slope_deg`, default from the foundation default slopes | navmesh header field, unchanged | n/a | n/a | `nav_max_slope` |

## Wire format

`NavMesh` (section 36) goes to version 4. Each region record gains one little-endian `f32` after `floor_y_max`: the steepest walkable face in the region, in degrees, `0` for ground no taller than a step. All else keeps version 3's layout and sort order. Versions 2 and 3 still decode, with every region at `0` and the rebake warning.

## Open questions

- Whether narrow treads can reach full speed at a small cost. — **delegated**: the executor decides from the measured speeds and reports it in the plan of record
