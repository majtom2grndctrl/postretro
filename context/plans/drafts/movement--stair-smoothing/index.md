# movement--stair-smoothing

Brief · compact · Epic 11 · reads: `context/lib/movement.md` §1 §2 §4 §6, `context/lib/networking.md` §Combat authority §Snapshot apply ordering, `context/lib/player_options.md` §5 · read at 603e7c0a

**Sequence:** build after `movement--slope-following` lands. It rewrites the step code this brief measures, and until then a player sticks on ordinary 45° stairs.

## Problem

The owner wants stairs to feel smooth with no work from the mapper, in place of invisible ramps (2026-12-23). Today each step jolts the first-person view, an observed defect: a grounded tick lifts or drops the body by the whole step, and the eye is fixed to the body. A 0.41 m step moves the eye its full height in one to three ticks, up or down, and the pawn never leaves the ground. When this is done, the view rises and falls smoothly over steps at any speed, for every player descriptor, and shots still land on the crosshair.

## Decisions

Placement: engine substrate, in the movement tick. No descriptor field and no script name.

- **The simulation eases the eye, and shots leave from the eased eye** (owner, 2026-12-23). Crouching already eases the simulated eye this way. A render-only offset, like head bob, would put shots up to half a metre off the crosshair on stairs at every range.
- **A pawn has one simulated eye: its posture height plus the step ease.** Every gameplay reader of the eye uses it: shots, the host's check of them, NPC sight, the fluid rules, and other peers' view of a shooter. Two eyes would disagree in one of them.
- **The tick reports the height it stepped; nothing infers steps from the eye's path.** A step is grounded height gained or lost that the face under the pawn's centre does not explain, over every tick the rounded capsule takes to cross the edge. Slopes, jumps, landings, falls, mover carry, vaults and posture changes therefore add nothing.
- **The ease pulls harder the further the eye trails.** A fixed-rate ease trails by about a metre on steep stairs at a run. A hard cap on the trail brings the jolt back, because every step then hits the cap.
- **The eye stays inside the pawn's live capsule**, so the ease never puts it in a wall, floor or ceiling the body is clear of. The ease stiffens before that limit. A descriptor whose eye sits at the top of its capsule leaves no room above it, so its steps down are not eased.
- **The ease is predicted, replayed and replicated** with the rest of the movement state. Both its offset and its speed travel, since a replay from the offset alone would drift from the host. A co-op correction moves the drawn eye no further than the same correction moves the body.
- **A teleport, respawn or level change clears it.** Leaving the ground does not: an ease in flight finishes in the air.
- **Always on, with no setting, and reduced motion does not touch it.** It removes motion, and it moves the shot origin, so it is not view feel. A tuning field is easy to add later.
- **Non-goals.** Feet reaching the steps: its own roadmap entry (owner, 2026-12-23). Easing the bodies of enemies and other players: hits read the simulated body, so a drawn body that lagged would no longer match them. The local player's shadow and mirror image, which still step at once. How steps are climbed, which slope-following owns.

## Acceptance

### Automated

#### The view is smooth
- [ ] One 0.41 m step, up and down, at crouch, walk and run speed: the eye never moves more than a third of the step in one tick, and is back at posture height within 0.3 s. Without the ease the same walk moves it more than half the step in one tick.
- [ ] A flight of 0.41 m rises on 0.81 m treads, both ways at walk and run: the eye's largest move in one tick is under half the same run's without the ease.
- [ ] On a 45° flight and one of 0.2 m rises on 0.3 m treads, both ways at a run: the largest tick move, the ripple and the greatest trail are measured and reported, and the eye never reaches the capsule limit.
- [ ] The eye settles to exactly posture height and stays there, bit for bit, on flat ground.

#### Only steps count
- [ ] Walking and running a ramp up, down and over its crest, a jump, a landing, a fall off a ledge too tall to step down, a ride on a rising and a sinking lift, a vault, a crouch and a stand-up each leave the ease at zero throughout.
- [ ] Stepping onto and off a lift deck, still and moving, eases the step and not the carry.
- [ ] A curb on a ramp eases the curb's height only.
- [ ] A tick that both meets a step and jumps, a step taken on the landing tick, and turning back halfway over an edge leave no lasting offset (pins O1–O3).

#### Bounds and resets
- [ ] Down a flight under a sloped ceiling the body just clears, crouched and standing, the eye never enters the ceiling. Crouching mid-ease keeps the eye inside the shrunken capsule.
- [ ] A descriptor whose eye is at the capsule top takes steps down with no ease, and steps up with it.
- [ ] A teleport, a respawn and a level change on the tick after a step show the arrival eye at posture height. A jump mid-ease lets the ease finish.
- [ ] Swimming up pool steps with jump held: the jump out fires once the eased eye clears the fluid.

#### Shots and co-op
- [ ] Mid-ease, a hitscan shot and a projectile start from the eye the tick presents and land where the crosshair points: offline, as host and as a connected client.
- [ ] Mid-ease beside a low wall, the host accepts a client hit the eased eye can see and refuses one it cannot.
- [ ] A client that steps on ticks the host did not, and the reverse, corrects without the drawn eye moving further in any frame than the body's correction does (pin O4).
- [ ] A clean replay from a snapshot taken mid-ease reproduces the predicted eye exactly.
- [ ] A snapshot with a non-finite ease is refused, as any other non-finite movement value is. An older peer is refused at the handshake.
- [ ] Reduced motion and a zero view-feel scale leave the ease unchanged.

### Manual
- [ ] On slope-following's dev course, walk, run, crouch and turn on the stairs, both ways: no jolt, no float at the top, and no feeling of lag. The owner settles the ease's strength here.
- [ ] Fire at a distant wall while running up and down stairs: marks land on the crosshair.
- [ ] Two machines in co-op with injected latency: the client's stairs feel like the host's, with no bounce on corrections.
- [ ] The weapon, head bob and slide camera look right on stairs.

## Path

- **Shape.** Two values on the movement component beside the posture eye, integrated once per tick after collision resolves and teleports settle. `capsule.eye_height` stays the posture height, because crouch, slide, swim and life states read it back and write it. One accessor returns the sum.
- **Readers to move to the accessor:** `pawn_eye_position`, `attacker_eye`, `remote_projectile_aim`, the environment probe, `perception.rs`, `anchors.rs`, `view_feel_driver`, `host_presentation.rs` and the eye height remote samples carry. `spawn_pose.rs` and `runtime_teleporters.rs` place a pawn with no ease. `LifeStateEye` replaces the posture term only and must leave the ease alone.
- **Measuring the step.** `integrate_collision` lifts by more than the step and `snap_to_floor` takes back the excess, so only net height counts. Slope-following's face-under-centre lookup says how much of it is slope. Lift less snap alone would miss the roll over an edge.
- **Rival shape:** a render-rate offset in the presented aim pose. Connected clients would shoot from it, but offline and host shots would not.
- **Curve.** A critically damped spring whose rate rises with the trail, at a base rate near 25 /s, met the figures above in a scratch run on the shipped physics (`research.md`).
- **Corrections.** `seed_presentation_offset` takes the body's displacement. A predicted step and its ease cancel at the eye, so a correction that undoes both must seed the eye's displacement or the view jumps by the step.
- **First slice:** the step measurement on slope-following's code, printed over a ramp, a flight and a curb on a ramp. If slope and step do not separate cleanly there, stop and report before building the ease.

## Open questions

- The spring's rate, where it starts to stiffen, and the margin it keeps from the capsule's surface — **delegated**: start from `research.md`, then the owner's playtest.
- Whether a correction's eye term lives in the presentation offset or beside it, since that offset also moves the pawn's shadow body — **delegated**.

## Boundary inventory

No script, SDK, FGD or level-format name is added.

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

`capsule_eye_height` keeps meaning posture height. Both new fields must be finite, and are 0 at rest. Snapshot and handshake versions each advance by one.
