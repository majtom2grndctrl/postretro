# Body spacing — design contract

Players and living NPCs keep a minimum distance, and character meshes dissolve just before the camera would cut into them. The outcome that matters: the camera never shows the inside of a model. Melee (`drafts/E16--melee/`) builds on the distance set here.

Read at `a0228ea2`.

## Decisions

1. **Two mechanisms, one guarantee.** Spacing keeps torsos out of the camera. The dissolve covers what spacing cannot: swinging arms, held weapons, lagged remote poses, shared spawns. Neither replaces the other.
2. **Spacing is a centre-to-centre distance on the ground plane.** The two capsule radii added, or the longer reach plus 0.3 m, whichever is more; the same from either side. Reach defaults to the capsule's radius. At default sizes: player to NPC 0.7 m, player to player 0.5 m. NPC to NPC keeps today's separation pass.
3. **Spacing is a velocity limit applied before the collision sweep, never a position write.** The part of a body's velocity that would take it inside the distance is removed, so it slides around. The tick overlap invariant (`movement.md` §1) then holds unchanged.
4. **NPCs never push players.** An NPC stops at the distance. A horde can surround a player but not shove one off a ledge.
5. **NPCs give way slowly.** A player pressing into an NPC pushes it back well below walking speed and follows at the same pace. A horde cannot lock a player in, and the target stays at the minimum distance, inside a melee swing. An NPC with its back to a wall holds.
6. **Teammates shove each other.** A player walking into a teammate slows and pushes them, so nobody can hold a doorway. A shove never carries anyone over a drop taller than their step height (owner, 2026-12-22); they can still be shoved along the edge. NPCs giving way follow the same rule.
7. **No special cases for speed.** Dash, slide, sprint, leap and knockback all stop at the distance. A vault follows its path and ignores bodies.
8. **Who takes part.** Living NPCs and players in play. Not corpses, not `down` bodies, not bodies held in an inventory.
9. **Bodies that start too close separate at a bounded speed**, through the sweep. Shared spawns and teleport arrivals resolve this way; telefrag stays a non-goal.
10. **Height counts.** Bodies interact only while their vertical spans overlap. A catwalk player does not move the NPCs below. This also corrects today's NPC separation, which ignores height. No standing on heads: a body landing on another slides off.
11. **Engine floor; each character authors its reach.** Teammates and monsters come in different sizes (owner, 2026-12-23), so no pair has a fixed distance. `spacingRadius`, on an NPC's `behavior` and a player's `movement.capsule`, sets the reach, for a body that leans past its capsule (after a playtest: the mutant's face dissolved at the default). It feeds this distance alone. Between a player and an NPC only the NPC's reach counts: an NPC has no camera. The 0.3 m stays unauthored. One function owns the distance, in `postretro-physics`; melee reach, standoffs and lunge stops read it.

## Invariants

- One spacing implementation serves host movement, client prediction and reconcile replay, inside `tick_with_immersion_and_armed`. A second copy would diverge.
- Host movement reads every body at its tick-start position. Remote and local pawns move in separate calls today (`host_movement.rs` header), so both calls take one snapshot of bodies made before the first.
- A client predicts against bodies where it draws them: the interpolation buffer at the render tick, never the registry transform (`remote_assist_position` precedent).
- Replay uses the bodies each tick was predicted with, kept beside the command in the history ring. Fixed capacity, nearest first, no per-tick allocation.
- With no body near, movement is bit-identical to today. The existing movement goldens stay untouched.
- Distances are metres. `Transform.position` of a pawn or agent is its capsule centre.
- The dissolve never touches the first-person viewmodel, shadow depth or simulation.

## Mechanics

Per nearby body, per tick, on the ground plane. `n` points from self to the other, `p` is how far inside the minimum distance the pair is (negative when outside), `want` is own velocity along `n`.

- **Player.** `want` is limited to `min(want, press) − k·p/dt` when inside, and to `press + gap/dt` when outside. Two players step from the same snapshot, so against a teammate each may close only half the gap. `press` is a tuned speed per kind of other body. `k` is ½, so a pushed pair settles instead of oscillating.
- **NPC against a player.** The same with `press = 0`: it closes to the distance, and backs off at `k·p/dt` once pressed.
- **Outward speed is capped**, so a deep overlap opens over several ticks instead of in one jump.
- **A press sinks slightly.** Against a body that cannot move, the pair settles `press·dt/k` inside the distance. Tune `press` so that a torso stays outside the 0.20 m dissolve band at that depth; a test pins it.
- **Losing speed persists; being pushed does not.** The clipped part of own velocity is gone, as against a wall. The outward part moves the body this tick and leaves no momentum.
- **Coincident centres** separate along a fixed axis, opposite ways for the two bodies.
- **The ledge rule** applies to the outward part only, for a grounded body. Own walking still leaves ledges freely.

## Tracks

**A. Near-camera dissolve** — `crates/renderer`, `crates/render-cpu`.
- Measured by view depth, the axis the near plane clips on, so it holds at any field of view. Fully gone at 0.11 m, fully drawn from 0.20 m; the near plane is 0.10 m.
- Per pixel, through the ghosts' 4×4 screen door. No new binding, pass or resource.
- Applies to world skinned-mesh draws. The viewmodel opts out through a spare instance lane.
- Accepted: ghosts keep today's look.

**B. Spacing on the host** — `crates/physics`, `crates/sim`. The distance function, the velocity limit, one body snapshot per tick, the NPC side, height in separation.

**C. Spacing on clients** — `crates/netcode`, `crates/net`, `crates/postretro`. After B.
- Remote pawns' capsule height already crosses the wire; the client drops it and must retain it.
- A client cannot tell a living NPC from every corpse: the rays-pass bit marks only corpses that pass shots. An optional "takes up space" field with the body's size joins the entity record, with its version bump.

## Acceptance

Automated:

- [x] A1. The composed skinned shader passes naga validation, and both fragment entries dissolve.
- [x] A2. CPU twin: nothing survives at the near plane, everything survives from 0.20 m, coverage never falls as depth grows. Constants pinned equal to the shader's.
- [x] A3. A viewmodel instance packs the opt-out; world instances pack zeros.
- [x] B1. A player walking, sprinting and dashing at an NPC stops at the distance, never more than the press depth inside it, and never passes through; walking past at just over it is unimpeded.
- [x] B2. An NPC chasing a still player stops at the distance and never moves the player.
- [x] B3. A player walking into a still teammate moves them; the same walk into a teammate against a wall, or at a ledge, stops. A teammate shoved at an angle to a ledge slides along it.
- [x] B4. Two bodies on one spot separate in open floor and in a corner, with no static overlap.
- [x] B5. A corpse, a `down` body and a body one floor up have no effect.
- [x] B6. A jab-range NPC still reaches and hits a still player.
- [x] B7. A player ringed by chasing NPCs on open floor walks out.
- [x] C1. With still bodies, prediction and host agree: no correction in the relay harness.
- [x] C2. Walking against a moving NPC under the dev lag profile: every correction smooths, none snaps.
- [x] C3. Replay of an unchanged history reproduces the prediction exactly.
- [x] B8. An authored `spacingRadius` sets the distance from both sides and changes no collision size. A contact attack it puts out of reach warns.
- [x] B9. Every humanoid dev character, teammate included, in each looping clip, keeps its head and torso outside the dissolve band against a camera pressed into it and facing it, from a small, a stock and a tall player's eye.
- [x] B10. Teammates of different reaches keep the longer one apart, host and client agreeing. A player's reach changes no NPC's distance.

Manual, owner. Outstanding when landed (2026-12-23): one playtest ran before characters authored their own size, and found the mutant's face dissolving. The fix has not been seen in the engine.

- [ ] M1. Press into each enemy model and a teammate, looking up, down and level: no model interior shows.
- [ ] M2. A melee enemy at strike range draws whole; only a limb reaching the camera breaks up.
- [ ] M3. Two-machine co-op with injected latency: no visible snagging against enemies or teammates.
- [ ] M4. GPU time on the Mac with a crowd on screen: `skinned_mesh` pass before and after track A, since `discard` can cost early depth.

## Open

- None.
