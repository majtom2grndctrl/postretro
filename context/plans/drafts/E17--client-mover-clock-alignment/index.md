# E17--client-mover-clock-alignment

Brief · resumable · Epic 17 · reads: `context/lib/networking.md` §Current contract, §Time sync, §Host input command queue, §Snapshot apply ordering · `context/lib/movement.md` §6 · `context/lib/entity_model.md` §5, §7d · read at a6923323

## Problem
Owner play test (2026-12-04), an observed defect: on a connected client every kinematic mover jitters, rotating and ping-pong alike, with simulated lag off or at the default profile. A rider on the carousel sees their own view and the host rider wobble with the deck. This blocks M1 of `plans/done/E17--mover-relative-rider-presentation/`. Cause: each snapshot re-predicts a client's movers to the floor of the wall-clock server-tick estimate, while between snapshots they advance on the client's own fixed-tick accumulator. The two tick grids sit at independent phases, and the estimate's offset steps with every probe echo, so applies correct movers by whole ticks of their own motion although nothing was mispredicted. Underneath, the client has no owned clock for the server tick its prediction runs at: live prediction and reconcile replay put movers on different ticks. No control loop holds the client's lead either. The host's input buffer is repaired only by held ticks and trims, each of which would re-time movers on that axis; this need is anticipated from industry practice and the existing backstops, and the before/after measurement is its first in-engine figure. When this is done, a connected client predicts its pawn and movers on one tick axis: the server tick at which the host will run the client's current input. A controller holds that axis's lead at one-way latency plus a jitter-sized input buffer. On both seats, at lag off and at realistic latency, movers, riders and the client's view hold steady. Host-decided discontinuities still correct, smoothly.

## Decisions
- **One predicted-tick clock, netcode-owned.** It names the server tick the current predicted step will run at. Each snapshot rebases it to the snapshot's server tick plus the unacked command count. Each predicted tick advances it by one. Live mover advance, the mover history labels, reconcile replay and the ghost-link mover lane all read it. It formalizes the mapping replay already assumes (`reconcile_local_pawn_with_mover_history`), so the client predicts the world the host will simulate for each input.
- **The estimate times remote presentation only.** `estimated_server_tick` stops feeding prediction: the snapshot-apply mover target (`mover_target_tick`) is retired, and every consumer moves to the clock in this change. This narrows `networking.md` §Current contract's "phase-seeded … reconcile in place" without changing it: the phase is still seeded from the snapshot, but advanced to the clock's tick.
- **Every predicted tick records its mover sample.** History holds a sample under each predicted tick's label, so replay reads exact poses where it extrapolates today.
- **Lead control is core (owner, table stakes).** The client scales the wall time of its fixed ticks, inside a bounded band, to hold the host's per-client input depth at the host's target. Simulation tick `dt` never changes. `FrameTiming` gains a generic time-scale input; netcode owns the controller. Single player and the host seat run at scale 1, bit-identical to today. This adds a mechanism to `networking.md` §Host input command queue, whose buildup latch and catch-up trim fix depth only after it drifts. It supersedes the time-dilation non-goal of `plans/done/coop--lossy-link-delivery/` and the rejected client lead in `plans/done/coop-client-movement-feel/`. A host-only buffer can get shallower only by dropping or trimming real input, and each such step now re-times every predicted mover. While the scale is off 1, fixed-tick feel (movement, fire cadence per `plans/done/client-combat-feel-parity-contract.md`) runs that much faster or slower in wall time; host admission counts ticks, so this is safe.
- **The host reports depth and owns the target.** Each snapshot tells its recipient the host's input depth for that client's pawn and the current target. The target adapts to measured input-arrival jitter, floored at `INPUT_BUFFER_TARGET`. The host sees arrival timing, so it owns the target; the client owns the rate. The buildup latch, gap policy and catch-up trim stay as backstops for connect, hitch and outage. Wire change: `WIRE_VERSION` and `SNAPSHOT_VERSION` bump (§Wire format).
- **Collision always uses the predicted pose.** On every correction the registry takes the predicted pose at the clock's tick immediately, as `prepare_mover_apply` and `EntityRegistry::correct_transform` do now.
- **One glide law for every discontinuity.** Start from rest, stop, reversal or block reaction, and spin change all present through the existing render-only exponential glide. Its τ becomes the local pawn presentation offset's time constant, derived from `DECAY_PER_STEP` rather than a second literal. Deck-to-world hand-offs (`push_eye_endpoint`) then decay at one rate. The snap floor (`settle_mover_correction_snaps`), share exclusion (`exclude_mover_share_from_offset`) and composition stay as landed. Rejected rivals: phase warp, τ scaled to the deficit, and a host-side event lead (`research.md` §D7). Accepted cost: on every client and every mover, a host-decided event now corrects by about RTT plus buffer of motion, not about half the RTT. A 2 m/s door is first seen about 32–42 cm open at 150 ms, with peak drawn speed about 5× the mover's.
- **Correction metrics measure rotation.** A mover correction reports its angle error alongside position error, both also in ticks of the mover's own motion. Position-only magnitude reports about zero for a carousel turning about its origin.
- **Host and client sit on separate clocks in the netcode harness.** Each gets its own frame-time series with jitter. Snapshot and echo ticks are quantized to host frames, with link jitter and loss on top. The lockstep harness stays for existing rows; new rows here run on the jittered one, which remains a permanent test asset.
- **Placement.** Clock and controller: client netcode. Depth measurement and adaptive target: host netcode (`command_queue`). Time scale: the sim crate's `FrameTiming`, policy-free. Glide constant: `netcode::mover_glide`. No modder-facing surface changes.
- **Non-goals.**
  - Delaying predicted movers to remote time (signed off in the rider brief).
  - Changing the rider brief's rebase or eye placement.
  - NPC-on-mover presentation stays roadmap Epic 17 *Co-op presentation of NPCs on moving geometry*. This work widens that drawn-past/drawn-present gap; that brief is sequenced next.
  - Predicting a client's own trigger use, and a critically damped glide shape: both recorded as doors (`research.md` §D7).
  - Input redundancy: Input already resends at 10 ms (`transport::GAMEPLAY_RESEND`), and the adaptive target sizes to the arrival jitter that leaves.

## Acceptance
### Automated
Clock agreement:
- [ ] On the jittered harness, a steadily moving ping-pong mover and a steadily rotating mover get no non-zero correction after start-up across 600 steps, at zero delay and at the mandated profile, measured in position and angle. The same rows fail on the pre-change client.
- [ ] For the same unacked input, live prediction and reconcile replay resolve the same mover tick and pose, at a reversal and during a spin ramp.
- [ ] After every snapshot apply and every predicted tick, each predicted mover's pose is the one its history holds under the current predicted tick, including on the apply that reveals a host-held tick (`research.md` pin C3).
- [ ] Two snapshots applied in one frame leave the predicted tick and every mover's pose as applying only the newer would; a frame that runs no fixed tick after an apply leaves both where the apply put them.
- [ ] A host-held tick re-times the predicted tick by exactly one on the first snapshot after the hold, for an idle pawn and a moving one; the mover's correction equals one tick of its motion (`research.md` pin C4).
- [ ] A reordered or duplicated snapshot leaves the predicted tick unchanged; a mover's first baseline arriving in an overtaken snapshot lands at the current predicted tick (`research.md` pin C5).
- [ ] A teleport-floor pawn correction, and a stalled ack that overflows the predicted-input ring, leave the predicted tick and every mover's pose unchanged; live prediction and replay still give each retained input the same mover tick (`research.md` pin C2).
- [ ] A time-sync reseed and an offset step each leave the predicted tick, every mover's pose and mover history unchanged, while remote pawns still slew to the new render target.
- [ ] Across the command-tick wrap and the server-tick wrap, the predicted tick advances one per tick and movers take no correction (`research.md` pin C15).
- [ ] On a client whose server-tick estimate still trails a just-arrived snapshot, a ghost link armed on that snapshot's tick and the mover motion it reveals present on its apply frame (`research.md` pin C8).
- [ ] Existing lockstep mover rows pass with their tolerances unwidened, comparing the client's mover with the host's pose at the client's predicted tick (`research.md` pin C14).
- [ ] A correction to a mover turning about its origin reports a non-zero angle error, and every mover correction reports its position and angle error in ticks of the mover's own motion.

Real mispredictions still correct:
- [ ] A host block reaction (stop hold, reversal), a scripted spin-rate change and a trigger start from rest each produce a correction. On the apply tick, the collision pose equals the host's pose at the predicted tick whenever the host decides nothing new between the snapshot's tick and that tick. The drawn pose is continuous and converges.
- [ ] After a host block reaction, a client riding the mover replays its unacked input against the corrected mover path, not its earlier prediction; the next snapshot brings no second correction for the same event (`research.md` pin C1).
- [ ] A correction at or past the teleport floor snaps; one just under it glides.
- [ ] Two corrections inside one glide compose without a drawn step.
- [ ] A rider detaching mid-glide shows no eye step; the E17 rider and eye rows pass at the new τ.
- [ ] Through a one-second snapshot outage, a remote rider stays placed on its deck (`research.md` pin C16).

Lead control:
- [ ] On the mandated profile, host input depth converges to the target and holds. In steady state no catch-up trim fires, and held ticks stay within the tail the target's jitter statistic admits, reported beside that statistic.
- [ ] Two clients on links with different jitter each receive their own depth and target; raising one client's jitter moves only that client's target.
- [ ] With client and host tick rates skewed by ±100 ppm over a ten-minute run, depth does not drift.
- [ ] After a hitch past the accumulator cap, on the client and separately on the host, the backstop recovers depth. The predicted tick re-times by exactly the ticks the host held or trimmed and never names a tick at or before the newest snapshot's. Once depth comes within one tick of the target, it stays within one tick (`research.md` pins C6, C7).
- [ ] The time scale never leaves its band; it is 1 at connect and on a relevel's reveal frame, and no depth record from before the unload moves it (`research.md` pin C17).
- [ ] Through a one-second downlink outage the time scale returns to 1, and afterward depth reconverges without a catch-up trim (`research.md` pin C11).
- [ ] A machine that leaves a client session at a scale off 1, and then plays alone or hosts, runs at scale 1 from its next frame (`research.md` pin C10).
- [ ] At either edge of the band, the host refuses no command, shot or weapon switch for cadence.
- [ ] The target rises under raised arrival jitter, falls back when it clears, and never drops below the floor.
- [ ] Single player and the host seat run at scale 1: over a recorded frame-time series, fixed-tick counts and interpolation alpha match today's exactly.
- [ ] A snapshot without an input-playout record (no resolved stream yet) holds the scale at 1. A malformed record is rejected at validation.

### Manual
- [ ] Measure and report, before and after, at lag off and at the default profile: corrections per snapshot (count, ticks, cm, rad) for the carousel and one ping-pong mover; local pawn reconciles; host held, yield and trim counts; the client's lead; and the enemy-on-lift offset. The last sizes the next brief.
- [ ] M1 on both seats, lag off and default: host and client ride the carousel; each sees the other planted, with a steady view (`content/dev/maps/kinematic-platform.README.md`).
- [ ] At 50, 100 and 150 ms RTT with jitter: ride a self-triggered lift, sprint through a door another player opens, stand under a closing door or crusher, watch a trigger-opened reveal, ride a platform that reverses on a block, ride the carousel through spin-up. No eye kick reads as a hitch. The host seat shows no added delay.

## Path
- **First slice:** the predicted-tick clock with the mover target and history moved onto it, plus the jittered harness with its first two Clock agreement rows. It falsifies the riskiest assumption: that ack-axis prediction alone zeroes drift corrections. An optional temporary log of each in-engine correction, in ticks of the mover's motion, can confirm cadence first.
- **Seams:**
  - Clock: `ClientPrediction` beside `next_client_tick`, rebased where reconcile prunes through the ack.
  - Movers: `client_predict_loaded_movers_tick` labels and records each tick; `prepare_mover_apply` targets the clock.
  - Replay: `ReplayPoseMemo::resolve_replay_tick`.
  - Ghost links: `ghost_links::clocks::ClockSource::Client`.
  - Rate: `FrameTiming::begin_frame` scales the elapsed time it accumulates.
  - Host: depth and arrival jitter measured where `command_queue` resolves; the record built per recipient with the snapshot.
- **Precedents:** `timed_slot_harness_test_fixtures` already runs host and client on separate jittered clocks; extend it or share its clock model. The timesync estimator's injected clock is the pattern for the harness's per-side clocks. The `has_last_processed_client_tick` flag is the absent-value pattern for the new record.
- **Shape chosen:** ack-axis clock plus client rate control, the pattern Overwatch and Rocket League describe. **Strongest rival:** slew a mover clock toward the estimate. It is rejected because the rider would still collide with a mover tick the host never simulates (`research.md` §Alternatives). **Controller rival:** host-only adaptive playout, with no client rate and no wire change. Under jitter its depth only ratchets up until the trim, and it gets shallower only by losing input, each step re-timing every mover.
- **Large files touched:** `crates/postretro/src/main.rs` and `crates/netcode/src/client.rs`; split the touched regions first if an edit grows them.

## Open questions
- Controller law, rate band and filter constants; the jitter statistic behind the adaptive target — **delegated**: the executor decides and reports it in the plan of record, with the measured convergence.
- Whether the depth record carries smoothed or raw depth — **delegated**.

## Wire format
New per-recipient record on the snapshot envelope (`RawSnapshotMessage`), encoded with bitcode like every other envelope field. `WIRE_VERSION` 44 → 45 and `SNAPSHOT_VERSION` 27 → 28.

| Field | Type | Meaning |
|---|---|---|
| `input_playout` | `Option<WireInputPlayout>` | `None`: the recipient has no resolved input stream (no owned pawn, or none resolved yet). The client then holds its time scale at 1. |
| `WireInputPlayout.depth` | `u8`, saturating | Commands buffered beyond the one resolved, at this snapshot's assembly, for the recipient's pawn |
| `WireInputPlayout.target` | `u8`, ≥ `INPUT_BUFFER_TARGET`, ≤ `INPUT_BUFFER_MAX` | Host's current adaptive target depth for this client. A value outside the range fails validation. |

Mirrors the envelope's `Option` absent-record pattern (`ghost_audio`). Endianness, length prefixes and integer layout are bitcode's, as for the existing fields.
