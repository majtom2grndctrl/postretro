# movement--eye-easing — research

Read at 603e7c0a. Scratch tests ran on the shipped physics and were removed.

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

The table's fixed rates are slow ones. At 15 to 20 /s a single exponential trails no more than the stiffening spring does, so the spring earns nothing over a plain ease but a softer start. Eases in series give that softer start with no speed state, no overshoot and no point where they stiffen, and one author number sets it.

Two eases in series on the shipped physics at 60 Hz, dev player, all grounded height change as input. Largest eye move in one tick, then greatest trail, in metres:

| Steps, at a run | No ease | 15 /s, softness 0 | **15 /s, softness 0.5** | 15 /s, softness 1 | 20 /s, 0.5 |
|---|---|---|---|---|---|
| one 0.41 m step up | 0.38 | 0.08 / 0.29 | **0.08 / 0.31** | 0.07 / 0.32 | 0.10 / 0.28 |
| one 0.41 m step down | 0.32 | 0.09 / 0.30 | **0.08 / 0.32** | 0.08 / 0.33 | 0.10 / 0.28 |
| 0.41 on 0.81 m, up | 0.38 | 0.12 / 0.42 | **0.10 / 0.40** | 0.10 / 0.40 | 0.12 / 0.32 |
| 0.41 on 0.81 m, down | 0.40 | 0.14 / 0.49 | **0.12 / 0.46** | 0.12 / 0.46 | 0.14 / 0.36 |
| 0.41 on 0.41 m, down | 0.40 | 0.21 / 0.75 | **0.21 / 0.69** | 0.21 / 0.70 | 0.22 / 0.51 |

The bold column is the proposed default. At crouch and walk speed its single-step moves are 0.07 to 0.08 m, and it is within a centimetre of rest 10 ticks after the body stops moving. At 8 /s one step moves 0.04 m a tick and takes 20 ticks to settle: the floaty end. At 30 /s it moves 0.13 to 0.15 m and takes 4: the crisp end. At 1000 /s the eye follows the body. Upward runs on narrow treads need slope-following's step code and were not measured. Going down, the trail can put the eye above the capsule's top: the dev player has 0.5 m of room there standing and 0.3 m crouched.

## Surface rivals

```typescript
ground: { cameraStepRate: 15 }                   // one number: a class can be quicker, never softer
viewFeel: { cameraStepEase: { rate: 15, softness: 0.5 } } // view feel is local, scaled and off under reduced motion; this moves shots
crouch: { cameraEaseRate: { crouch: 8, down: 3 } }  // names life states inside crouch; the state already owns its posture
movement: { camera: { stepEase, postureRate } }     // a second camera block beside viewFeel, which would hide that only one of them moves shots
```

An entry and exit pair on a life state's `cameraEaseRate` was left out: a revived player is in the state they were revived into, which can carry its own rate.

## Other rivals

- Spreading the step over ticks in the body itself would smooth other bodies too. It reopens collision, hit shapes and the step code slope-following rewrites.
- One ease for steps and posture would drop the authored posture rate.

## Rounding at ramps and ledges

A capsule of contact radius R rests R(1/cos θ − 1) higher over a ramp's face than over a flat one: 0.03 m at 30° and 0.09 m at 45° for the dev player, gained at the foot and lost at the crest. Over a tall ledge's lip it rolls down up to 0.06 m while still grounded.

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
