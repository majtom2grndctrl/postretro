# movement--eye-easing

Brief · resumable · Epic 11 · reads: `context/lib/movement.md` §1 §2 §4 §6, `context/lib/scripting.md` §12 (Player life states), `context/lib/networking.md` §Combat authority §Snapshot apply ordering, `context/lib/player_options.md` §5 · read at 56e804290

**Orderings.** Uphill, the row for a curb on a ramp and the row for a step between two different grades need the separate `step_up` fix on `main` first: today a body walking uphill climbs only what its round bottom rolls over (`research.md`, Climbing a step from a slope). The row for a bevelled curb on a ramp does not wait: the body walks up the bevel.

## Problem

The owner wants stairs to feel smooth with no work from the mapper, in place of invisible ramps, and crouching to stop jolting the view the same way (2026-12-23). Both are observed defects with one cause: the eye is fixed to the centre of a body that moves in one tick. A 0.41 m step moves the dev player's eye its full height in one to three ticks. Standing up moves it 0.58 m in one tick. Crouching drops it 0.4 m in one tick and eases only the last 0.2 m, though `plans/done/movement--crouch` D3 decided that the view glides. When this is done, the view rises and falls smoothly over steps and through every posture change, each player class can set its own feel, and shots still land on the crosshair.

## Decisions

Placement: the mechanism is engine substrate, in the movement tick. The feel is descriptor tuning.

- **The simulation eases the eye, and shots leave from the eased eye** (owner, 2026-12-23). A render-only offset, like head bob, would put shots up to half a metre off the crosshair at every range.
- **A pawn has a view eye and a body eye.** The *view eye* is the eased one: camera, the pawn's own shots and melee swings (owner, 2026-12-31), the host's check of them, where other peers place its shots, and where the host places its sounds. The *body eye* is the settled eye height for the body's current size, with no easing: NPC sight and aim (owner, 2026-12-24), and the fluid rules. An eased aim point would lift enemy fire over a player's head on the way down stairs.

**Posture**
- **The body still changes size at once; only the eye glides.** This keeps crouch D3: hits, spacing and ducking into a gap are unchanged. A player who ducks breaks NPC sight at once and is lost after the usual sight grace. Until the view settles they can still see and shoot over the cover (owner accepts, 2026-12-24).
- **A posture change never moves the eye by itself.** The eye keeps its place in the world on the tick the body resizes, then eases to the new posture. This covers crouch, slide, standing up, the swim seam and life-state postures, on the ground and in the air.
- **`crouch.cameraEaseRate` sets the pace, and a life state may set its own** (owner, 2026-12-24): going down can sag slowly in a class that ducks fast. The rate belongs to the state the pawn is in, so a revive rises at the revived state's rate.
- **The settings are named for the camera** (owner, 2026-12-24): `cameraStepEase` and `cameraEaseRate`. They pace only the view, and an author or agent that cannot see the game tunes by name.
- **`cameraEaseRate` replaces `crouch.transitionRate`** (owner, 2026-12-24). The body has always resized at once, so the old name and its SDK comment promise a transition that never happens. A leftover `transitionRate` rejects the descriptor and names its replacement, as a leftover `viewFeel.slide` does.

**Steps**
- **Only steps feed the step ease.** A step is grounded height gained or lost that the walkable faces under the pawn's centre do not explain, over every tick the rounded capsule takes to cross the edge. A sloped face no taller than a step counts as a step (owner, 2026-12-31): slope-following already treats it as a curb. Jumps, landings, falls, mover carry, vaults and posture changes add nothing.
- **Small errors are accepted** (owner, 2026-12-30). At a ramp's foot and crest and a ledge's lip, the ease also takes what the capsule's round bottom rolls: 0.03 m on a 30° ramp and 0.12 m on a 50° one, for the dev player. Where a step joins two slopes of different grades, part of it may pass as slope and go uneased, up to one tick's travel times the difference of the grades.
- **Easing adds no jolt of its own, bar a short catch-up on a ramp** (owner, 2026-12-31). Over a gutter narrower than the body, the view moves no more sharply than the body does. On a ramp taller than a step, the eye rises with the body and also closes what it still trails: the rounding from the foot, or a step or short face that led onto the ramp. Its largest move in one tick stays under twice the body's largest over the same crossing, that step or short face included.
- **If stairs, curbs or plain ramps, met from level ground, miss their rows in the build, posture easing ships alone** (owner, 2026-12-31), without `cameraStepEase` or its wire fields. The step part returns to draft with the figures. A miss on any other ground goes to the owner with its figures, and the build carries on.
- **Each player class authors its step ease** (owner, 2026-12-24): how fast the view catches up, and how softly each step starts. Omitted, the engine default applies, so stairs are smooth in every mod. Neither value overshoots, and `softness` leaves how far the view trails to the rate alone.

**Both**
- **The eye stays in clear space.** It never sinks below the body. It rides above the capsule's top only as far as the room overhead is clear, movers included. Where there is no room it gives way at once and eases on from there.
- **The eased eye is predicted, replayed and replicated** with the rest of the movement state, and clients use the host's values. A co-op correction glides the drawn eye by how far the eye was wrong, not how far the body was. The player's own drawn body takes the eye's offset and has none of its own (owner, 2026-12-31). A mispredicted step leaves the eye nothing to glide, so the shadow and mirror image take it at once, as they take any step.
- **A life-state change that arrives from the host plays at its own rate.** The client sees the same glide the host played, later by the link's delay and never faster (owner, 2026-12-24).
- **A seamless crossing carries the ease; a cut clears it.** A seamless teleporter keeps it, and so does a seam swap wherever `E25--seamless-seam` keeps the view's motion (owner, 2026-12-22). A classic teleport, a respawn and a loading-screen entry start at posture height. Leaving the ground clears nothing.
- **Reduced motion and view-feel scale do not touch it.** It removes motion, and it moves the shot origin. This is why it sits in `ground`, not `viewFeel`.
- **Non-goals.** Feet reaching the steps: its own roadmap entry (owner, 2026-12-23). Easing any drawn body, the local player's shadow and mirror image included: hits read the simulated body, so a drawn body that lagged would no longer match them. How steps are climbed: the separate `step_up` fix owns the uphill case. Runtime expressions in the new fields: a number can widen to an expression later without breaking a mod.

### Scripting surface

```typescript
defineEntity({
  components: {
    movement: {
      ground: {
        cameraStepEase: {    // optional; these values are the default
          rate: 15,          // per second; higher catches up sooner and trails less
          softness: 0.5,     // 0 starts each step crisply, 1 most softly
        },
        /* remaining ground fields unchanged */
      },
      crouch: { halfHeight: 0.4, eyeHeight: 0.3, cameraEaseRate: 8 },
    },
    lifeStates: {
      initial: "alive",
      states: {
        alive: {},
        down: {
          movement: {
            posture: "crouch",
            cameraEaseRate: 3, // optional; defaults to crouch.cameraEaseRate
          },
        },
      },
    },
  },
});
```

Each `cameraStepEase` field is optional. `rate` and `cameraEaseRate` are finite and above 0; `softness` lies in [0, 1]. An invalid value or an unknown key rejects the descriptor and names the field. There is no off switch: a very high rate follows the body tick for tick. A live state's `cameraEaseRate` paces every posture change the player makes in it. `crouch.cameraEaseRate` keeps the old field's unit and range, and paces the whole glide, into and out of a crouch or slide.

## Acceptance

### Automated

#### Steps are smooth, at the default values
- [ ] One 0.41 m step, up and down, at crouch, walk and run speed: the eye never moves more than a third of the step in one tick, and is within a centimetre of posture height 0.3 s after the body finishes the step. Without the ease, the same walk started where the step is sharpest moves it more than half the step in one tick.
- [ ] A flight of 0.41 m rises on 0.81 m treads, both ways at walk and run: the eye's largest move in one tick is under half the same run's without the ease.
- [ ] On a 45° flight and one of 0.2 m rises on 0.3 m treads, both ways at a run: the largest tick move and the greatest trail are measured and reported.

#### Each class has its own feel
- [ ] The example above, with the other required fields filled in, loads and runs in TypeScript and in its Luau mirror. A descriptor that omits the new fields, one field of `cameraStepEase`, or all of it gets the defaults.
- [ ] Two classes in one session, one crisp and one soft, take the same step: the soft one's first tick moves less, the lower rate settles later, and each connected client matches the host's values, not its own files'.
- [ ] At a rate of 1, a very high rate, and `softness` 0 and 1, the eye stays finite and never overshoots a step. The very high rate follows the body tick for tick.
- [ ] At one `rate`, `softness` 0, 0.5 and 1 trail the body along a long flight of 0.41 m rises on 0.81 m treads, both ways at a run, by the same greatest distance, within a tenth.
- [ ] Zero, negative, non-finite and out-of-range values and an unknown key are each refused, naming the field, in both languages. A leftover `transitionRate` is refused, naming `cameraEaseRate`.
- [ ] Headless runs of successive lengths over one step show the eased eye in the player's dumped movement component, so an agent can read the curve it is tuning.
- [ ] A script reload that changes these values mid-ease never moves the eye away from posture height, and the eye still settles there.

#### Posture changes are smooth
- [ ] Crouch, stand up, slide entry, slide exit and slide-jump, each on the ground and those that can happen in the air there too: in every tick the eye moves, beyond the body's own travel, no more than the live rate allows over the distance left. Today's build fails this on the first tick.
- [ ] A life state that forces a crouch, its release, and entering water while crouched meet the same bound, with its `cameraEaseRate` authored and omitted.
- [ ] Crouch and stand toggled every tick, and a stand-up begun mid-crouch, never jump the eye.
- [ ] A dash started from a crouch, with crouch held and released: while the body keeps its crouched size, in the dash and after it, the view settles at the crouched height and NPC aim and the fluid rules use it.
- [ ] The body's size, position and hit shape on every tick of these runs match today's.

#### Only steps count as steps

Five rows decide whether step easing ships: the one step and the 0.81 m flight above, and here the 3 m ramp, the slanted risers with the 60° bevel, and the 0.4 m ramp with the 45° bevel. A miss in any other step row goes to the owner.

- [ ] A 3 m ramp at 30° and at 50°, walked and run up, down and over its foot and crest, from starts that spread one tick's stride, straight on, at a slant and straight across: the step ease never exceeds what the capsule's round bottom explains at that angle, and the eye's largest move in one tick exceeds the same run's without the ease by no more than a third of that rounding.
- [ ] A 30° ramp cut across by a wall at 45°, and a narrow walkway that crosses a 30° face at 45° and widens; a 0.45 m ramp, a 0.3 m landing and a 2 m ramp, at 30° and at 45°; and a 0.52 m ramp at 30°. Each both ways at walk and run, from starts that spread one tick's stride: the eye's largest move in one tick is under twice the same run's without the ease, and the eye settles at posture height after.
- [ ] A 0.41 m step straight onto a 30° ramp taller than a step, both ways at walk and run, from starts that spread one tick's stride: the eye's largest move in one tick is under half the same run's without the ease, and the eye settles at posture height after.
- [ ] A ledge too tall to step down, above level ground and above a slope that falls away, walked and run off from starts that spread one tick's stride: the step ease never exceeds what the round bottom rolls down over the lip, and until the body leaves the ground the eye's largest move in one tick is no more than the same run's without the ease.
- [ ] A jump, a landing, a ride on a rising and a sinking lift, a vault, a crouch and a stand-up on flat ground each leave the step ease at zero throughout.
- [ ] Stepping onto and off a lift deck, still and moving, eases the step and not the carry. A curb on a ramp, crossed uphill and downhill, eases the curb's height only.
- [ ] A ramp deck, taller than a step, that a mover carries sideways and up: standing on it leaves the step ease at zero, and walking up and down it takes no more than the same walk on a still ramp.
- [ ] A step between two different grades, both ways at walk and run, from starts that spread one tick's stride: the ease takes the step's height, give or take the accepted errors, and never the opposite way.
- [ ] A flight of 0.41 m rises whose risers slant at 80°, too steep to stand on, one at 60°, which is not, and a 0.49 m curb with a 60° bevel, both ways at walk and run: the ease takes the full height, and the eye's largest move in one tick is under half the same run's without the ease.
- [ ] A 0.4 m ramp at 20° and a 0.4 m curb with a 45° bevel, on level ground, both ways at walk and run: the ease takes the full height.
- [ ] A 0.41 m curb with a 60° bevel on a 10° ramp, both ways at walk and run: the ease takes the curb's height to within 0.05 m, and the eye's largest move in one tick is under two thirds of the same run's without the ease.
- [ ] A ramp built of three touching faces at 20°, 25° and 30°, each rising 0.3 m, both ways at walk and run: the step ease never exceeds what the capsule's round bottom explains at the steepest of them.
- [ ] Flat ground crossed over a V-shaped gutter narrower than the body, at walk and run, from starts that spread one tick's stride: the eye's largest move in one tick is no more than the same run's without the ease.
- [ ] A tick that meets a step and jumps, a step on the landing tick, and turning back halfway over an edge leave no lasting offset, and a jump lets an ease in flight finish (pins O1–O3).

#### Clear space and resets
- [ ] Ducking and sliding under a gap only the crouched body fits, and walking down a flight under a sloped ceiling the body just clears: the eye never enters solid, and does not spring back up after it gives way. Under open sky the same duck keeps its full glide.
- [ ] The same duck under a lift's underside, still and descending, keeps the eye out of the lift. A small body running up a 45° flight at a low rate keeps its eye inside the body and out of the steps.
- [ ] A descriptor whose eye sits at its capsule's top gets the same eased steps down as the dev player under open sky.
- [ ] On flat ground the dev player's eye reaches exactly posture height within two seconds of any step or posture change and stays there, bit for bit. The last move onto it may be up to a millimetre, whatever the rate allows.
- [ ] A seamless teleport, and a seam swap whose player arrives through the seam, taken mid-step, mid-crouch and mid-stand-up show no step in the view beyond the crossing's own mapping. Where the arrival has less headroom, the eye gives way on the arrival tick and is never drawn or fired from inside solid (pin O6).
- [ ] Mid-ease inside a seam, the check that holds the swap while a player sees past it reads the view eye in both levels: the one the tick presents in the running level, and the one the player arrives with in the next.
- [ ] A classic teleport, a respawn and a loading-screen entry on those ticks show the arrival eye at posture height, and the spawn pose a client is told names that same eye. So do a classic seam, a seamless one that falls back to a loading screen, a host's guest crossing either, a swap that ends at a player start, and a swap by a host who was dead or down (pin O8).
- [ ] A script reload that drops `crouch` from a crouched player, in the open and under a ceiling, still ends with the eye at standing height once there is room, and inside the body until then (pin O7).

#### Enemies and water
- [ ] NPC sight and shots at a player running down a flight, and on the ticks after a duck and a stand-up, go to the settled height of the player's posture and inside the body. A descriptor whose eye sits at its capsule's top is included.
- [ ] A player who ducks behind cover that hides the crouched body breaks NPC sight on the next check, and no NPC fires at them once its existing sight grace runs out.
- [ ] A swimmer climbing pool steps with jump held, and one pushing at a ledge, jump out and vault on the tick the body eye clears the fluid, whatever the ease is doing.

#### Shots and co-op
- [ ] Mid-step and mid-crouch, a hitscan shot and a projectile start from the eye the tick presents and land where the crosshair points: offline, as host and as a connected client.
- [ ] Mid-step and mid-crouch, a melee swing reaches and sights from the eye the tick presents: offline, as host and as a connected client. The host judges a client's contacts from its own pawn's view eye, not its body eye.
- [ ] Mid-ease beside a low wall, the host accepts a client hit the eased eye can see and refuses one it cannot.
- [ ] A teammate who fires while crouching, standing up and climbing a step, drawn between two snapshots: each shot starts between the two snapshots' eyes, never above or below both. On the host, that player's sounds start from their view eye.
- [ ] Under injected latency, a client that steps, crouches or stands on ticks the host did not, and the reverse, corrects with the drawn eye moving under half the step or posture change in one tick, and the player's own drawn body offset by the same amount as the eye (pins O4, O5).
- [ ] Under injected latency, a connected client downed and revived by the host sees one glide each way, never faster than the live state's rate allows, with no second ease.
- [ ] A connected client downed or revived by the host who passes a seamless teleporter before the glide ends sees it go on from where it was. A classic teleporter ends it at posture height.
- [ ] A clean replay from a snapshot taken mid-ease reproduces the predicted eye exactly.
- [ ] A snapshot with a non-finite ease is refused, as any other non-finite movement value is. An older peer is refused at the handshake.
- [ ] Reduced motion and a zero view-feel scale leave the eased eye unchanged.
- [ ] A capture video over a step and over a crouch draws each between-tick frame's eye between the two ticks' view eyes, never outside them.

### Manual
- [ ] On slope-following's dev course, walk, run, crouch and turn on the stairs, both ways: no jolt, no float at the top, no feeling of lag. The owner settles the default `cameraStepEase` here.
- [ ] On a 0.45 m ramp, a 0.3 m landing and a 2 m ramp, at 30° and at 45°, added to that course: walked and run up and down, the catch-up on the long ramp does not feel like a surge.
- [ ] Cross a dev seam pair running, mid-crouch and mid-stand-up: the view does not jump at the swap.
- [ ] Script reload between crisp and floaty `cameraStepEase` values on the same stairs: the two feel clearly different.
- [ ] Crouch, stand, slide and slide-jump in the open and under low ceilings: the view glides and ducking still feels quick. The dev player's crouch `cameraEaseRate` now covers the whole drop, so the owner retunes it here, and the one for going down.
- [ ] Fire at a distant wall while running stairs and while ducking: marks land on the crosshair.
- [ ] Two machines in co-op with injected latency: a client's stairs, crouch and going down feel like the host's, with no bounce on corrections.
- [ ] The weapon, head bob and slide camera look right throughout.

## Path

- **Posture.** `resize_capsule` returns how far it moved the centre. Taking that off `capsule.eye_height` holds the eye still in the world. One stage after the state intent then eases it, for every state. Today `crouching.rs`, `slide.rs` and `life_capabilities.rs` each ease their own copy, and `normal.rs` and `stand_up_resize` ease none.
- **Settled height** follows the body's size, not the movement state: a dash out of a crouch runs in `Dash`, then `Normal`, with a crouched body.
- **Steps.** `integrate_collision` lifts by more than the step and `snap_to_floor` takes back the excess, so only net height counts. Lift less snap alone would miss the roll over an edge.
- **Slope's share of a tick.** Read the walkable face under the centre at both ends of the sweep, after mover carry and any resize. Slope explains the body's own rise, clamped between what each face's grade alone gives over the stride. A face no taller than a step reads as level; `is_taller_than` in `grade.rs` makes that test, adding up touching faces more than half as steep as the one read. Read only a face near enough to carry the body: ground far below a ledge explains nothing. An end with no such face takes the other end's grade; with neither, slope explains nothing (`research.md`, Telling a step from a slope).
- **Cost of the height test.** Small in time, but as long as the movement tick itself over small facets (`research.md`, Cost). When both ends rest on one face, one test can serve both; the saving is not measured.
- **Curve.** The first ease follows the body and the second follows the first. Scaling their rates to `rate × (1 + softness)` and `rate × (1 + softness) / softness` keeps the steady trail at climb speed over `rate`; at `softness` 0 the second copies the first. `research.md` has the figures.
- **Readers.** View eye: `pawn_eye_position`, `attacker_eye`, `remote_projectile_aim`, `anchors.rs`, `view_feel_driver`, `host_presentation.rs`, `BodyLine::of` for a player's swing, and the eye height remote samples carry. `body_eye` in `local_eye.rs` builds the view eye, despite its name, from a capsule alone. On a swap, `arrivals.rs` and `entry_pose.rs` call it directly, so they would miss the step offset. Spawn poses call it too, for loading-screen entries: those take posture height, never a crossing capsule's live eye. Body eye: `perception.rs::target_aim` and the environment probe. `between_ticks/parts.rs` blends the eye for capture video. Leave none on the raw field. A remote's centre is blended between samples but its eye height is held from the earlier one; blend both.
- **Tuning** rides routes that exist: the movement descriptor and life profiles in the tuning payload, and `restamp_life_state` with its carry twin. `docs/scripting-reference.md` documents both blocks. The dev `player.ts` authors `cameraStepEase` and a slower `cameraEaseRate` for `down`. The draft `player-descriptor-composition` shows the old crouch field; rename it there too.
- **Corrections.** `presentation_offset` moves the first-person eye, and `place_local_pawn_body` draws the player's own body by the same offset. Seed it with the eye's displacement, because a predicted step or crouch and its ease cancel there. Keep classifying a correction as ordinary or teleport by the body's displacement. The mover share that `exclude_mover_share_from_offset` takes out stays as it is.
- **Life-state corrections.** `LifeStateEye` already eases them apart from ordinary ones, at the crouch rate. Decaying the eye's error at the live state's rate reproduces the host's curve exactly, because both are the same exponential. It starts afresh whenever the teleport generation changes, which a seamless teleport does too.
- **Headroom** costs one upward sweep, only on ticks where the eye is above the capsule's top. The eye is not a body, so its sweep passes through blocking volumes (`MovingBody::Nobody`).
- **Reload and seams.** Some carries skip a pawn of standing size: `carry_live_posture` returns early, and `LandmarkRelative` keeps a capsule only when it is not standing. A pawn still rising is already standing size, so both would drop its ease. `carry_through_swap` names every movement field, so it will not compile until the new ones are placed: kept through a seam, dropped at a player start. It runs after the arrival is applied, so the headroom check must follow it. Every seam arrival shares `LandmarkRelative`, which brings a crouched capsule's half-eased eye; only a swap may keep that eye.
- **Strongest rival:** a drawn-only ease, with shots converging on what the crosshair hits. The host rebuilds a client's projectile from its own eye, yaw and pitch, so convergence needs its own wire data, and posture easing is already simulated.
- **No first slice.** Scratch tests, since removed, ran the slope measure in the engine on the ground the rows name (`research.md`), so build at full scope.
- `crates/physics/src/movement/mod.rs` is far past the split size, mostly tests; new tests go in their own file.

## Boundary inventory

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| step ease block | `GroundParams.camera_step_ease` | tuning payload, as its sibling ground fields | `movement.ground.cameraStepEase` | same | n/a |
| catch-up rate | `CameraStepEaseParams.rate` | tuning payload | `rate` | `rate` | n/a |
| start softness | `CameraStepEaseParams.softness` | tuning payload | `softness` | `softness` | n/a |
| posture rate, replaces `transition_rate` | `CrouchParams.camera_ease_rate` | tuning payload, as its sibling crouch fields | `movement.crouch.cameraEaseRate` | same | n/a |
| life-state posture rate | `LifeStateMovementProfile.camera_ease_rate` | tuning payload, `"cameraEaseRate"` | life-state profile `movement.cameraEaseRate` | same | n/a |
| step ease offset | movement component | snapshot `step_ease` | n/a | n/a | n/a |
| step ease first stage | movement component | snapshot `step_ease_lead` | n/a | n/a | n/a |

## Wire format

`WirePlayerMovementState` gains these directly after `capsule_eye_height`, encoded as that field is:

| Field | Type | Meaning |
|---|---|---|
| `step_ease` | `f32` | metres added to the posture eye height; negative while climbing |
| `step_ease_lead` | `f32` | the first ease's own offset, metres; equals `step_ease` when `softness` is 0 |

Both must be finite, in the wire check and the merge check alike, and are 0 at rest. `capsule_eye_height` stays the live posture eye above the capsule's centre, and may now be negative or above the capsule while easing. The crouching and sliding states drop `eye_current`, which repeats it. The snapshot version, the handshake version and the tuning payload epoch each advance by one.
