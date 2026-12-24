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

The last one, run on the shipped physics at 60 Hz with all grounded height change as its input:

| Steps | Speed | Largest tick move, before → after | Greatest trail |
|---|---|---|---|
| one 0.41 m step up | walk / run | 0.24 → 0.06 / 0.38 → 0.06 | 0.33 / 0.35 m |
| one 0.41 m step down | walk / run | 0.30 → 0.06 / 0.32 → 0.06 | 0.36 / 0.37 m |
| 0.41 on 0.81 m, up | walk / run | 0.34 → 0.08 / 0.38 → 0.11 | 0.38 / 0.46 m |
| 0.41 on 0.81 m, down | walk / run | 0.38 → 0.09 / 0.40 → 0.13 | 0.44 / 0.49 m |
| 0.2 on 0.3 m, down | walk / run | 0.18 → 0.08 / 0.20 → 0.13 | 0.38 / 0.46 m |
| 0.41 on 0.41 m, down | walk / run | 0.38 → 0.15 / 0.40 → 0.23 | 0.51 / 0.57 m |

A single step settled within 12 ticks. Upward runs on narrow treads need slope-following's step code and were not measured. Going down, the trail can put the eye above the capsule's top: the dev player has 0.5 m of room there standing and 0.3 m crouched.

## Who reads the eye

- Host and offline shots start from the tick eye; a connected client's start from the presented eye, which is built from the same height. The host rebuilds a client's projectile from its own tick eye and yaw and pitch, and checks hitscan sight from it. A declaration carries no origin.
- `capsule.eye_height` is live state: crouch, slide, swim and life states read it back and write it, and it is on the wire.
- `perception.rs::target_aim` is both the point NPCs check for sight and the point their shots fly to. `tick_eye_in_fluid` gates the fluid jump, upward swimming and a vault out of water.
- `LifeStateEye` eases a connected client's drawn eye after a life-state change, because the host's posture used to arrive as a jump. Aim and shots read the tick eye without it.
- A seamless teleport leaves the capsule alone, so an ease in flight survives one today.
- The correction band for ordinary movement ends at 0.5 m, so a mispredicted 0.41 m step glides rather than cuts.

## Orderings

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| O1 | Jump pressed on the tick a riser is met | Jump launches, step code runs, tick ends airborne | No step is counted; an ease in flight continues |
| O2 | Landing on an edge | The body touches down and settles onto a tread in the same tick or the next | The landing adds nothing; a later grounded settle over the edge is a step |
| O3 | Reversing over an edge | Part of a step up, then the same height back down | The two cancel; the eye returns to posture height |
| O4 | Client steps a tick before the host does | Snapshot restores the pre-step pose with a zero ease | Body and eye glide back together; the drawn eye never jumps by the step |
| O5 | Client crouches or stands a tick before the host does | Snapshot restores the other size and centre | The eye glides by its own error, which is small; the 0.4 m centre shift never shows |
