# movement--eye-easing

Brief · compact · Epic 11 · reads: `context/lib/movement.md` §1 §2 §4 §6, `context/lib/networking.md` §Combat authority §Snapshot apply ordering, `context/lib/player_options.md` §5 · read at 603e7c0a

**Sequence:** build after `movement--slope-following` lands. It rewrites the step code this brief measures, and until then a player sticks on ordinary 45° stairs.

## Problem

The owner wants stairs to feel smooth with no work from the mapper, in place of invisible ramps, and crouching to stop jolting the view the same way (2026-12-23). Both are observed defects with one cause: the eye is fixed to the centre of a body that moves in one tick. A 0.41 m step moves the dev player's eye its full height in one to three ticks. Standing up moves it 0.58 m in one tick. Crouching drops it 0.4 m in one tick and eases only the last 0.2 m, though `plans/done/movement--crouch` D3 decided that the view glides. When this is done, the view rises and falls smoothly over steps and through every posture change, for every player descriptor, and shots still land on the crosshair.

## Decisions

Placement: engine substrate, in the movement tick. Posture easing keeps its authored `crouch.transitionRate`. Step easing has no field. No script name is added.

- **The simulation eases the eye, and shots leave from the eased eye** (owner, 2026-12-23). A render-only offset, like head bob, would put shots up to half a metre off the crosshair at every range.
- **A pawn has two eye heights, each with named readers.** The *view eye* is the eased one: camera, the pawn's own shots, the host's check of them, and where other peers place its shots and sounds. The *body eye* is the settled height of its live posture, with no easing: NPC sight and aim, and the fluid rules (owner, 2026-12-23, for NPCs). An eased aim point would lift enemy fire over a player's head on the way down stairs. NPCs keep one point for sight and aim, as `plans/done/E10--enemy-line-of-sight-cover` set, and the fluid rules stay a function of the body's place.

**Posture**
- **The body still changes size at once; only the eye glides.** This keeps crouch D3: hits, spacing and ducking into a gap are unchanged. Ducking hides a player from NPCs at once, while for about a third of a second they still see and shoot over the cover (owner accepts, 2026-12-23).
- **A posture change never moves the eye by itself.** The eye keeps its place in the world on the tick the body resizes, then eases to the new posture at `transitionRate`. This covers crouch, slide, standing up, the swim seam and life-state postures, on the ground and in the air.

**Steps**
- **The tick reports the height it stepped; nothing infers steps from the eye's path.** A step is grounded height gained or lost that the face under the pawn's centre does not explain, over every tick the rounded capsule takes to cross the edge. Slopes, jumps, landings, falls, mover carry, vaults and posture changes add nothing.
- **The step ease pulls harder the further the eye trails.** A fixed rate trails by about a metre on steep stairs at a run. A hard cap brings the jolt back, because every step then hits the cap.

**Both**
- **The eye stays in clear space.** It never sinks below the capsule. It may ride above the capsule's top only as far as the room overhead is clear, movers included. Where there is no room it gives way at once and eases on from there.
- **The eased eye is predicted, replayed and replicated** with the rest of the movement state. A co-op correction glides the drawn eye by how far the eye was wrong, not how far the body was. The connected client's separate life-state eye ease then has nothing left to do, and goes.
- **A seamless crossing carries the ease; a cut clears it.** A seamless teleporter or seam swap keeps it, as `E25--seamless-seam` promises for the view's motion (owner, 2026-12-22). A classic teleport, a respawn and a loading-screen entry start at posture height. Leaving the ground clears nothing.
- **Always on, and reduced motion does not touch it.** It removes motion, and it moves the shot origin, so it is not view feel.
- **Non-goals.** Feet reaching the steps: its own roadmap entry (owner, 2026-12-23). Easing the drawn bodies of enemies and other players: hits read the simulated body, so a drawn body that lagged would no longer match them. The local player's shadow and mirror image, which still move at once. How steps are climbed, which slope-following owns. A step-ease setting: the host's value would have to reach clients, so it waits for a request.

## Acceptance

### Automated

#### Steps are smooth
- [ ] One 0.41 m step, up and down, at crouch, walk and run speed: the eye never moves more than a third of the step in one tick, and is back at posture height within 0.3 s. Without the ease the same walk moves it more than half the step in one tick.
- [ ] A flight of 0.41 m rises on 0.81 m treads, both ways at walk and run: the eye's largest move in one tick is under half the same run's without the ease.
- [ ] On a 45° flight and one of 0.2 m rises on 0.3 m treads, both ways at a run: the largest tick move, the ripple and the greatest trail are measured and reported.

#### Posture changes are smooth
- [ ] Crouch, stand up, slide entry, slide exit and slide-jump, each on the ground and those that can happen in the air there too: in every tick the eye moves, beyond the body's own travel, no more than `transitionRate` allows over the distance left. Today's build fails this on the first tick.
- [ ] A life state that forces a crouch, its release, and entering water while crouched meet the same bound.
- [ ] Crouch and stand toggled every tick, and a stand-up begun mid-crouch, never jump the eye.
- [ ] The body's size, position and hit shape on every tick of these runs match today's.

#### Only steps count as steps
- [ ] Walking and running a ramp up, down and over its crest, a jump, a landing, a fall off a ledge too tall to step down, a ride on a rising and a sinking lift, a vault, a crouch and a stand-up each leave the step ease at zero throughout.
- [ ] Stepping onto and off a lift deck, still and moving, eases the step and not the carry. A curb on a ramp eases the curb's height only.
- [ ] A tick that meets a step and jumps, a step on the landing tick, and turning back halfway over an edge leave no lasting offset (pins O1–O3).

#### Clear space and resets
- [ ] Ducking and sliding under a gap only the crouched body fits, and walking down a flight under a sloped ceiling the body just clears: the eye never enters solid, and does not spring back up after it gives way. Under open sky the same duck keeps its full glide.
- [ ] A descriptor whose eye sits at its capsule's top gets the same eased steps down as the dev player under open sky.
- [ ] On flat ground the eye settles to exactly posture height and stays there, bit for bit.
- [ ] A seamless teleport and a seam swap taken mid-step and mid-crouch show no step in the view beyond the crossing's own mapping. A classic teleport, a respawn and a loading-screen entry on those ticks show the arrival eye at posture height.
- [ ] A jump mid-ease lets the ease finish.

#### Enemies and water
- [ ] NPC sight and shots at a player running down a flight, and on the ticks after a duck and a stand-up, go to the settled height of the player's posture and inside the body. A descriptor whose eye sits at its capsule's top is included.
- [ ] A player who ducks behind cover that hides the crouched body is out of NPC sight on the next check.
- [ ] A swimmer climbing pool steps with jump held, and one pushing at a ledge, jump out and vault on the tick the body eye clears the fluid, whatever the ease is doing.

#### Shots and co-op
- [ ] Mid-step and mid-crouch, a hitscan shot and a projectile start from the eye the tick presents and land where the crosshair points: offline, as host and as a connected client.
- [ ] Mid-ease beside a low wall, the host accepts a client hit the eased eye can see and refuses one it cannot.
- [ ] A client that steps, crouches or stands on ticks the host did not, and the reverse, corrects without the drawn eye jumping (pins O4, O5).
- [ ] A connected client downed and revived by the host sees one glide each way, no jump and no second ease.
- [ ] A clean replay from a snapshot taken mid-ease reproduces the predicted eye exactly.
- [ ] A snapshot with a non-finite ease is refused, as any other non-finite movement value is. An older peer is refused at the handshake.
- [ ] Reduced motion and a zero view-feel scale leave the eased eye unchanged.

### Manual
- [ ] On slope-following's dev course, walk, run, crouch and turn on the stairs, both ways: no jolt, no float at the top, no feeling of lag. The owner settles the step ease's strength here.
- [ ] Crouch, stand, slide and slide-jump in the open and under low ceilings: the view glides and ducking still feels quick. The dev player's `transitionRate` now covers the whole drop, so the owner retunes it here.
- [ ] Fire at a distant wall while running stairs and while ducking: marks land on the crosshair.
- [ ] Two machines in co-op with injected latency: a client's stairs, crouch and going down feel like the host's, with no bounce on corrections.
- [ ] The weapon, head bob and slide camera look right throughout.

## Path

- **Posture.** `resize_capsule` returns how far it moved the centre. Taking that off `capsule.eye_height` holds the eye still in the world. One stage after the state intent then eases it toward the live posture's target, for every state. Today `crouching.rs`, `slide.rs` and `life_capabilities.rs` each ease their own copy, and `normal.rs` and `stand_up_resize` ease none.
- **Steps.** Two values beside the posture eye, integrated once per tick after collision resolves. `integrate_collision` lifts by more than the step and `snap_to_floor` takes back the excess, so only net height counts. Slope-following's face-under-centre lookup says how much of it is slope. Lift less snap alone would miss the roll over an edge.
- **Two accessors**, and no reader left on the raw field. View eye: `pawn_eye_position`, `attacker_eye`, `remote_projectile_aim`, `anchors.rs`, `view_feel_driver`, `host_presentation.rs` and the eye height remote samples carry. Body eye: `perception.rs::target_aim` and the environment probe. It derives from the live posture, so it adds no state. A remote's centre is blended between samples, so its eye height must be sampled the same way, or its shots emerge from the wrong height while it crouches.
- **Headroom** costs one upward sweep, only on ticks where the eye is above the capsule's top. If `movement--blocking-volumes` has landed, the eye's sweep is not a body's and passes through volumes.
- **Rivals.** A drawn-only ease with shots converging on what the crosshair hits: the host rebuilds a client's projectile from its own eye, yaw and pitch, so convergence needs its own wire data, and posture easing is already simulated. Spreading the step over ticks in the body itself: it would smooth other bodies too, but reopens collision, hit shapes and the step code slope-following rewrites. One spring for steps and posture: it would drop the authored `transitionRate`.
- **Curve.** A critically damped spring whose rate rises with the trail, at a base rate near 25 /s, met the step figures in a scratch run on the shipped physics (`research.md`).
- **Corrections.** `seed_presentation_offset` takes the body's displacement. A predicted step or crouch and its ease cancel at the eye, so a correction that undoes both must glide the eye's own displacement.
- **First slice:** the step measurement on slope-following's code, printed over a ramp, a flight and a curb on a ramp. If slope and step do not separate cleanly there, stop and report. Posture easing does not depend on it.
- `crates/physics/src/movement/mod.rs` is far past the split size, mostly tests; new tests go in their own file.

## Open questions

- The spring's rate and where it starts to stiffen — **delegated**: start from `research.md`, then the owner's playtest.
- Whether a correction's eye term lives in the presentation offset or beside it, since that offset also moves the pawn's shadow body — **delegated**.

## Boundary inventory

No script, SDK, FGD or level-format name is added or changed. `crouch.transitionRate` keeps its name, unit and valid range; its SDK comment now says it eases the view both into and out of a crouch or slide.

| Name | Rust | Wire | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| step ease offset | movement component | `step_ease` | n/a | n/a | n/a |
| step ease speed | movement component | `step_ease_speed` | n/a | n/a | n/a |

## Wire format

`WirePlayerMovementState` gains two fields directly after `capsule_eye_height`, encoded as that field is:

| Field | Type | Meaning |
|---|---|---|
| `step_ease` | `f32` | metres added to the posture eye height; negative while climbing |
| `step_ease_speed` | `f32` | its rate of change, m/s |

`capsule_eye_height` stays the live posture eye above the capsule's centre, and may now be negative or above the capsule while easing. The crouching and sliding states drop `eye_current`, which repeats it. The new fields must be finite, and are 0 at rest. Snapshot and handshake versions each advance by one.
