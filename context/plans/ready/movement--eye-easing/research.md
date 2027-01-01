# movement--eye-easing — research

Scratch tests ran on the shipped physics and were removed. The step and posture tables were measured at 603e7c0a, before slope-following. The slope and curb tables and the comparison of measures were taken at bba5b6d29, after it. Ramps that grow along the path, slants, movers and cost were measured at dd52bf030. The movement code they ran is unchanged at 56e804290.

## What a step does to the eye today

Dev player: capsule radius 0.2, half-height 0.8, eye 0.5 above centre, step height 0.5; walk 7, run 11 m/s. Height change per tick, metres:

| Step | Ticks |
|---|---|
| 0.41 m up, walk | 0.24, 0.15, 0.02 |
| 0.41 m up, run | 0.38, 0.02 |
| 0.41 m down, walk | −0.05, −0.36 |
| 0.41 m down, run | −0.01, −0.39 |
| in a flight, down, walk | −0.02, −0.13, −0.25 |

The pawn stayed grounded throughout. The spread is the capsule's round bottom rolling over the edge.

## What a posture change does to the eye today

Dev player on flat ground, crouched half-height 0.4 and eye 0.3. Eye height above the floor on successive ticks, measured with `transitionRate` 12:

| Change | Before | Ticks |
|---|---|---|
| Crouch | 1.52 | 1.12, 1.08, 1.05, 1.03 … 0.94 |
| Stand up | 0.94 | 1.52, 1.52 |

`resize_capsule` moves the centre by 0.4 m at once. Crouch entry keeps the eye's height above the centre, so the view drops with it. Standing up writes the standing height outright. Eased from its place in the world, the whole 0.6 m at the dev player's shipped rate of 8 /s moves at most 0.075 m in a tick and is 90% done in 0.29 s.

## Ease candidates

Idealised one-tick steps, 45° flight at a run, 12 steps. Ripple is the spread of vertical eye speed mid-flight.

| Filter | Greatest trail | Ripple |
|---|---|---|
| none | 0 | 24.6 m/s |
| exponential, 0.05 s | 0.67 m | 6.8 |
| exponential, 0.08 s | 1.01 m | 4.3 |
| critically damped spring, 25 /s | 1.03 m | 2.6 |
| spring 20 /s, hard cap 0.5 m | 0.50 m | 20.3 |
| spring 25 /s, rate rising past 0.4 m | 0.71 m | 6.7 |

The table's fixed rates are slow ones. At 15 to 20 /s a single exponential trails no more than the stiffening spring does, so the spring earns nothing over a plain ease but a softer start. A hard cap on the trail brings the jolt back, because on steep stairs every step hits it. Eases in series give a softer start with no speed state, no overshoot and no point where they stiffen, and one author number sets it.

Two eases in series on the shipped physics at 60 Hz, dev player, all grounded height change as input. Largest eye move in one tick, then greatest trail, in metres:

| Steps, at a run | No ease | 15 /s, softness 0 | **15 /s, softness 0.5** | 15 /s, softness 1 | 20 /s, 0.5 |
|---|---|---|---|---|---|
| one 0.41 m step up | 0.38 | 0.08 / 0.29 | **0.08 / 0.31** | 0.07 / 0.32 | 0.10 / 0.28 |
| one 0.41 m step down | 0.32 | 0.09 / 0.30 | **0.08 / 0.32** | 0.08 / 0.33 | 0.10 / 0.28 |
| 0.41 on 0.81 m, up | 0.38 | 0.12 / 0.42 | **0.10 / 0.40** | 0.10 / 0.40 | 0.12 / 0.32 |
| 0.41 on 0.81 m, down | 0.40 | 0.14 / 0.49 | **0.12 / 0.46** | 0.12 / 0.46 | 0.14 / 0.36 |
| 0.41 on 0.41 m, down | 0.40 | 0.21 / 0.75 | **0.21 / 0.69** | 0.21 / 0.70 | 0.22 / 0.51 |

The bold column is the proposed default. At crouch and walk speed its single-step moves are 0.07 to 0.08 m, and it is within a centimetre of rest 10 ticks after the body stops moving. At 8 /s one step moves 0.04 m a tick and takes 20 ticks to settle: the floaty end. At 30 /s it moves 0.13 to 0.15 m and takes 4: the crisp end. At 1000 /s the eye follows the body. Upward runs on narrow treads were not measured: the step code at 603e7c0a could not climb them. Going down, the trail can put the eye above the capsule's top: the dev player has 0.5 m of room there standing and 0.3 m crouched.

## Surface rivals

```typescript
ground: { cameraStepRate: 15 }                   // one number: a class can be quicker, never softer
viewFeel: { cameraStepEase: { rate: 15, softness: 0.5 } } // view feel is local, scaled and off under reduced motion; this moves shots
crouch: { cameraEaseRate: { crouch: 8, down: 3 } }  // names life states inside crouch; the state already owns its posture
movement: { camera: { stepEase, postureRate } }     // a second camera block beside viewFeel, which would hide that only one of them moves shots
```

An entry and exit pair on a life state's `cameraEaseRate` was left out: a revived player is in the state they were revived into, which can carry its own rate.

## Other rivals

- Spreading the step over ticks in the body itself would smooth other bodies too. It reopens collision, hit shapes and the step code slope-following settled.
- One ease for steps and posture would drop the authored posture rate.

## Rounding at ramps and ledges

A capsule of contact radius R (radius plus collision skin, 0.22 m for the dev player) rests R(1/cos θ − 1) higher over a ramp's face than over a flat one: 0.03 m at 30°, 0.09 m at 45° and 0.12 m at 50°, gained at the foot and lost at the crest. Over a tall ledge's lip it rolls down up to 0.14 m while still grounded: R(1 − cos 69°), the steepest the dev player stands on.

## Telling a step from a slope

The face under the centre at tick start, applied to the whole stride, misses the boundary when a stride crosses a ramp's foot or crest. On a 2 m rise over 4 m at a run it left 0.056 m unexplained, against 0.026 m of rounding, and was wrong by up to 0.047 m in one tick.

Reading the centre's face at both ends of the tick fixes that. Let `h0` and `h1` be the heights under the centre, `g0` and `g1` the grades along the stride, and `d` its length. Slope explains `h1 − h0`, clamped between `g0 × d` and `g1 × d`. Two faces that meet once inside the stride always give a rise between those limits.

Straight-line crossings of one join, static world, walk (7 m/s) and run (11 m/s), 12 starts each spread over a run's stride of 0.183 m. The ease's total intake, in metres:

| Join | Expected | Walk | Run |
|---|---|---|---|
| flat to 27° ramp | 0.026 | 0.026 | 0.026 |
| flat to 50° ramp | 0.122 | 0.122 | 0.122 |
| 27° up to 27° down | 0 | 0 | 0 |
| 27° down to 27° up | 0 | 0 | 0 |
| 0.2 m step, flat to flat | 0.200 | 0.200 | 0.200 |
| 0.2 m drop, both sides 27° uphill | −0.200 | −0.200 | −0.200 |
| 0.2 m step up, flat to 27° uphill | 0.226 | 0.172 to 0.223 | 0.141 to 0.226 |
| 0.2 m drop, flat to 27° uphill | −0.174 | −0.119 to −0.170 | −0.083 to −0.167 |
| 0.2 m step up, 27° uphill to flat (with a slope-aware `step_up` probe, not shipped) | 0.174 | 0.119 to 0.170 | 0.083 to 0.167 |
| 0.2 m step up, 27° downhill to 27° uphill | 0.200 | 0.092 to 0.193 | 0.031 to 0.199 |

The crests mirror the feet. Every shortfall stays within the grade difference times one stride: 0.092 m at a run for flat against 27°, 0.183 m for 27° down against 27° up. No ramp left more than its rounding on any tick. A flight of six 0.41 m rises counted 2.46 m each way, read at tick start or at both ends.

That measure alone fails on short faces the dev player can stand on, and over a gutter narrower than the body, where it adds a jolt. Above a ledge it must ignore ground too far below to carry the body. Three measures were compared with the default ease, a slope-aware `step_up` probe (not shipped) and 12 starts each:

- **Ground:** the measure above.
- **Body:** the body's own rise, clamped between the same two grades, reading only faces near enough to carry it.
- **Body, tall faces:** the same, with a face that rises no more than a step height, foot to top, read as level. `is_taller_than` in `grade.rs` makes that test for slope-following. Touching faces more than half as steep as the one read add to its height.

Largest eye move in one tick, up and down, at a run, in metres:

| Course | No ease | Ground | Body | Body, tall faces |
|---|---|---|---|---|
| 0.41 m rises on 0.81 m treads, upright | 0.41 | 0.12 | 0.12 | 0.12 |
| the same with 80° risers | 0.40 | 0.12 | 0.12 | 0.12 |
| the same with 60° risers | 0.31 | 0.34 | 0.34 | 0.11 |
| 0.49 m curb with a 60° bevel | 0.32 | 0.35 | 0.33 | 0.09 |
| 0.4 m ramp at 20° | 0.067 | 0.069 | 0.069 | 0.055 |
| gutter 0.2 m wide, 0.1 m deep | 0.023 | 0.085 | 0.023 | 0.004 |
| gutter 0.1 m wide, 0.05 m deep | 0.005 | 0.040 | 0.004 | 0.001 |
| 0.4 m curb with a 45° bevel | 0.183 | 0.201 | 0.199 | 0.071 |
| 0.41 m curb with a 60° bevel on a 10° ramp | 0.318 | 0.335 | 0.319 | 0.106 |
| 2 m ramp at 27° | 0.092 | 0.097 | 0.096 | 0.096 |
| 3 m ramp at 50° | 0.218 | 0.242 | 0.240 | 0.240 |
| 3 m ledge over level ground, off it only | 0.138 | 0.023 | 0.023 | 0.023 |
| 3 m ledge over ground falling away at 45°, off it only | 0.138 | 0.167 | 0.023 | 0.023 |

With the third measure, every flight and every curb on level ground counted its full height. The bevelled curb on a 10° ramp counted 0.37 to 0.40 m of its 0.41 m. Upright curbs on ramps and a 0.2 m step between flat and 27° came out as with the ground measure. The long ramps' excess over no ease is the rounding given back on the ramp: about a fifth of it. Reading the face that carries the body, in place of the one under its centre, lost about half of the 0.2 m step between flat and 27°.

A step or a short face that leads into a ramp taller than a step leaves the eye trailing. On the ramp the eye rises with the body and also closes that trail. The third measure, uphill, largest move in one tick, in metres:

| Ground | Walk: body | Walk: eye | Run: body | Run: eye |
|---|---|---|---|---|
| 0.45 m at 30°, 0.3 m landing, 2 m at 30° | 0.067 | 0.095 | 0.106 | 0.152 |
| the same at 45° | 0.117 | 0.161 | 0.183 | 0.247 |
| 0.52 m ramp at 30°, read partly as step | 0.067 | 0.116 | 0.106 | 0.159 |
| upright 0.41 m step onto a 30° ramp | 0.379 | 0.143 | 0.421 | 0.186 |
| ramp of 20°, 25° and 30° faces, 0.3 m each | 0.067 | 0.069 | 0.106 | 0.108 |
| rolling ground, slopes to 24° | 0.051 | 0.052 | 0.079 | 0.081 |
| 30° ramp cut across by a wall at 45°, along the wall | 0.048 | 0.084 | 0.075 | 0.124 |
| narrow walkway crossing a 30° face at 45°, then widening | 0.048 | 0.087 | 0.075 | 0.137 |
| the same at 35° to straight up | 0.055 | 0.101 | 0.087 | 0.159 |
| 30° face widening from a point, crossed at 25° | 0.061 | 0.096 | 0.096 | 0.135 |

The last four read as a step while the face above and below the body is short, then as a ramp once it is tall. The worst ratio is 1.83, on the walkways, and the greatest trail there 0.27 m. Reading every slope as a ramp brings these within 0.006 m of the body, but leaves low bevels and slanted risers jolting as they do with no ease.

Going down, only the 0.52 m ramp moved the eye further than the body, by up to 0.05 m. The trail closes no faster than it was fed, so at one climb rate the eye moves less than twice as far as the body. Worked from the two eases, the ratio cannot pass 1.84 at the default, nor 2 at any rate or softness. After an upright step it can, against the ramp alone: 0.143 m against 0.067 m at a walk. Against the body's largest move, the step, it is 0.38.

### Slants and movers

The third measure, walk and run, 6 starts each on ramps, stairs and level decks, with the same unshipped `step_up` probe. Ramps of 30° and 50°, 3 m tall, were crossed up and down at 0°, 30°, 60° and 80° from straight up, and level across an endless one. The ease trailed at most 0.027 m of the 0.034 m rounding at 30°, and 0.101 of 0.122 m at 50°. The eye's largest move passed the body's by at most 0.022 m, under a fifth of the rounding. Straight across, the ease stayed at zero.

Six 0.41 m rises on 0.81 m treads, crossed at 30° and 60°, counted 2.46 m both ways. The eye moved at most 0.10 m in a tick against 0.40 m.

On ramp decks of 30° and 50° that drift sideways while they rise or sink, the ease stayed at zero: standing, and walking and running up, down, across and at 45° between. Stepping onto and off a level deck that was still, rising, sinking or sliding counted the deck's height at that tick to within 0.01 m, and never the carry. The start face must be read at the carried pose. Rotating decks were not measured.

One run straight across a sinking 30° ramp deck threw the body 0.18 m downhill and 0.10 m down in a single tick. The shipped movement code does it too. It did not show at a walk, on a still deck, or on one drifting only sideways. The cause is not known. The ease added nothing to it.

### The rows that must pass

The third measure and the default ease, on the movement code at 56e804290 with `step_up` as shipped. Each crossing ran from 24 starts spread over one running stride, and every one met every bound. The eases were computed beside the movement tick, not in it. Worst figures:

| Row | Bound | Worst |
|---|---|---|
| one 0.41 m step, at crouch, walk and run | eye 0.137 m in a tick | 0.078 m |
| the same, 0.3 s after the body finishes | 0.01 m from rest | 0.0006 m |
| flights of 6 and 16 rises | eye under half the body's move | 0.30 of it |
| 3 m ramp at 30°, crossed straight, at 30°, 60° and 80° to that, and level across | ease 0.034 m, excess 0.011 m | 0.028 m, 0.006 m |
| the same at 50° | ease 0.122 m, excess 0.041 m | 0.102 m, 0.023 m |
| risers at 80° and 60°, 0.49 m curb with a 60° bevel | full height, eye under half the body's move | full height, 0.44 of it |
| 0.4 m ramp at 20°, 0.4 m curb with a 45° bevel | full height | full height |

The 0.44 is a walk down 60° risers. Controls missed every time, as they should: no ease on the flight, and every slope read as a ramp on the 60° risers and the 45° bevel.

### Cost

Reading both faces and testing their height, against the whole movement tick, on a Windows i5-9400F. Dev build, small test maps, three quiet passes that agreed:

| Ground | Measure | Share of the tick |
|---|---|---|
| flat | 0.3 µs | 9 to 10% |
| 30° ramp | 0.7 to 0.8 µs | 15 to 17% |
| upright stairs | 0.5 µs | 4% |
| stairs with 60° risers | 2.7 to 2.8 µs | 21 to 22% |
| rolling facets 0.25 m long | 15 µs | 107 to 110% |

The height test probes up to six touching faces each way, so facets cost the most. A co-op replay pays this again for every tick it repeats. A real level was not measured.

## Climbing a step from a slope

`step_up` finds a riser with a level sweep. On an uphill slope that sweep touches the slope first, at distance 0, and `step_up` gives up. Only what the round bottom rolls over still passes. A run or walk up a slope into a curb, same slope beyond it:

| Slope | 0.05 and 0.1 m | 0.2 m | 0.4 m |
|---|---|---|---|
| level | crossed | crossed | crossed |
| 2% | crossed | crossed, slowed | stopped |
| 5% | crossed | walk stopped, run slowed | stopped |
| 10% and 50% | crossed, 0.1 m slowed at 50% | stopped | stopped |

The controller stops with its centre at x = −0.2201 against a riser at 0. Sweeping along the slope instead crossed every case at full speed, with the physics tests still passing. The fix is separate work: this brief leaves climbing alone.

## Who reads the eye

- Host and offline shots start from the tick eye; a connected client's start from the presented eye, which is built from the same height. The host rebuilds a client's projectile from its own tick eye and yaw and pitch, and checks hitscan sight from it. A declaration carries no origin.
- `capsule.eye_height` is live state: crouch, slide, swim and life states read it back and write it, and it is on the wire.
- `perception.rs::target_aim` is both the point NPCs check for sight and the point their shots fly to. `tick_eye_in_fluid` gates the fluid jump, upward swimming and a vault out of water.
- `LifeStateEye` eases a connected client's drawn eye after a life-state change, at the crouch rate, because the host's posture arrives as a jump. Aim and shots read the tick eye without it. Its file also holds the look gate, which other code uses.
- By the time the client hears of the change, the host's eye has covered 1 − e^(−rate × delay) of the drop: 80% at 8 /s and 200 ms. Gliding that at the ordinary correction pace would hide an authored slow drop.
- NPCs keep a target for 3 ticks after losing sight of it. `tuning_payload.rs` already carries each player's movement descriptor and life profiles.
- A seamless teleport leaves the capsule alone, so an ease in flight survives one today.
- An ordinary correction covers 30% of what is left each tick, so its first tick moves nearly a third of the error.
- The correction band for ordinary movement ends at 0.5 m, so a mispredicted 0.41 m step glides rather than cuts.

## Orderings

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| O1 | Jump pressed on the tick a riser is met | The jump clears grounded, so step-up and the floor snap are skipped; the slide meets the riser, and the tick ends airborne, or grounded if it caught a low edge | Airborne: no step is counted and an ease in flight continues. Grounded: only the height gained over the edge counts |
| O2 | Landing on an edge | The body touches down and settles onto a tread in the same tick or the next | The landing adds nothing; a later grounded settle over the edge is a step |
| O3 | Reversing over an edge | Part of a step up, then the same height back down | The two cancel; the eye returns to posture height |
| O4 | Client steps a tick before the host does | Snapshot restores the pre-step pose with a zero ease | Body and eye glide back together; the drawn eye never jumps by the step |
| O5 | Client crouches or stands a tick before the host does | Snapshot restores the other size and centre | The eye glides by its own error, which is small; the 0.4 m centre shift never shows |
| O6 | A seamless crossing while the eye rides above the capsule, into less headroom | The tick eases and checks the eye, then the teleport moves the body; a seam swap lands outside any tick | The eye is checked where it arrives and gives way there at once; with the same headroom it carries unchanged |
| O7 | A script reload drops `crouch` while the player is crouched | The live capsule and eye carry over; the next tick stands up with no `transitionRate` to ease at | The eye still reaches standing height and stays there |
| O8 | A seam crossed mid-ease | One kind of arrival data serves a swap and a loading screen. A swap then applies its carry, places the camera, and rebuilds the eye of the tick before from the last tick's travel | The host's swap keeps the ease, and both eyes it draws between are in clear space. A classic seam, a fallback, a guest, a player start and a host who was dead or down all start at posture height |
