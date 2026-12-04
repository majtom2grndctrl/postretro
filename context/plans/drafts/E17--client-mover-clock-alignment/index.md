# E17--client-mover-clock-alignment

Brief · resumable · Epic 17 · reads: `context/lib/networking.md` §Current contract, §Time sync, §Host input command queue, §Snapshot apply ordering · `context/lib/movement.md` §6 · `context/lib/entity_model.md` §5, §7d · read at a6923323

## Problem
Owner play test (2026-12-04), an observed defect: on a connected client every kinematic mover jitters, rotating and ping-pong alike, with simulated lag off or at the default profile. A rider on the carousel sees their own view and the host rider wobble with the deck. This blocks M1 of `plans/done/E17--mover-relative-rider-presentation/`. Cause: each snapshot re-predicts movers to a wall-clock server-tick estimate, while between snapshots they advance on the client's own fixed ticks, so applies correct them by whole ticks of their own motion with nothing mispredicted (`research.md` §Mechanism). The client has no owned clock for the server tick its prediction runs at, and live prediction and reconcile replay put movers on different ticks. No control loop holds the client's lead, so the host's input buffer is repaired only by held ticks and trims. Each of those would re-time movers once they ride the input axis; this need is anticipated from industry practice, and the before/after measurement is its first in-engine figure. When this is done, a connected client predicts its pawn and movers on one tick axis: the server tick at which the host will run the client's current input. A controller holds that axis's lead at one-way latency plus a jitter-sized input buffer. On both seats, at lag off and at realistic latency, movers, riders and the client's view hold steady, and host-decided discontinuities still correct smoothly.

## Decisions
- **One predicted-tick clock, netcode-owned.** It names the server tick of the newest predicted step: the newest applied snapshot's tick plus the commands sent and not yet acked, counted by command tick, never by the input ring's length. Before a host stream's first ack (connect, relevel, re-promotion to a new pawn), the clock anchors once on the first snapshot applied after the stream's first command and then only advances one per predicted tick; the first ack re-times it at most once, presenting as an ordinary correction. Live mover advance, reconcile replay and the ghost-link mover lane read it. It formalizes the mapping replay already assumes (`reconcile_local_pawn_with_mover_history`), so the client predicts the world the host will simulate for each input.
- **The estimate times remote presentation only.** `estimated_server_tick` stops feeding prediction, and the snapshot-apply mover target retires. The ghost-link script clock and remote lane stay on the estimate; only the mover lane moves (`ghost_links::clocks`). This narrows `networking.md` §Current contract's "phase-seeded … reconcile in place": the phase is still seeded from the snapshot, then advanced to the clock's tick.
- **Mover history holds authoritative samples only.** The apply's predicted sample retires. Replay steps each mover from its newest authoritative sample at or before the replayed tick, with the driver live prediction uses. Nothing a client predicts can then go stale in history or evict what rider presentation reads.
- **Lead control is core (owner, table stakes).** The client scales the wall time of its fixed ticks, inside a bounded band, to hold the host's per-client input depth at the host's target. Only the fixed-tick accumulator scales: simulation `dt` and frame time stay as they are, so presentation, transport and remote playback keep wall time. The pawn offset (per tick) and the mover glide (per frame) then decay at rates that differ by at most the band, which is accepted. Single player and the host seat run at scale 1, bit-identical to today. It supersedes the time-dilation non-goal of `plans/done/coop--lossy-link-delivery/` and the rejected client lead in `plans/done/coop-client-movement-feel/`: a host-only buffer gets shallower only by losing input, and each trim or frontier freeze now re-times every predicted mover. Fixed-tick feel (movement, fire cadence per `plans/done/client-combat-feel-parity-contract.md`) runs up to the band faster or slower in wall time; host admission counts ticks, so this is safe.
- **The host reports depth and owns the target.** Each snapshot tells its recipient that client's input depth and target, both counted after the tick's consume. The target adapts to measured input-arrival jitter, between a floor equal to today's standing depth on that basis and a fixed ceiling. The catch-up trim never fires at a depth the controller holds or is draining toward a falling target, and never below today's trigger. The buildup latch keeps its fixed disarm depth, preserving `INPUT_BUFFER_TARGET < INPUT_HOLD_TICKS`. The host sees arrival timing, so it owns the target; the client owns the rate. Gap policy and trim remain backstops for connect, hitch and outage.
- **Collision always uses the predicted pose.** On every correction the registry takes the predicted pose at the clock's tick immediately, as `prepare_mover_apply` and `EntityRegistry::correct_transform` do now.
- **One glide law for every discontinuity.** Start from rest, stop, reversal or block reaction, and spin change all present through the existing render-only exponential glide. Its τ becomes the pawn presentation offset's time constant, derived from `DECAY_PER_STEP`, so deck-to-world hand-offs (`push_eye_endpoint`) decay at one rate. This replaces the rider brief's delegated "faster than the pawn offset" pick; the eye composes additively at any τ (`research.md` §D7). Snap floor, share exclusion and composition stay as landed. Accepted cost: a host-decided event now corrects by about RTT plus buffer of motion on every client and mover (`research.md` §D7).
- **Correction metrics measure rotation.** A mover correction reports angle error beside position error, both also in ticks of the mover's own motion.
- **Separate host and client clocks in the netcode harness, kept as a permanent asset.** Each side gets its own jittered frame-time series; snapshot and echo ticks quantize to host frames, with link jitter and loss on top.
- **Placement.** Clock and controller: client netcode. Depth, jitter and target: host netcode (`command_queue`). Time scale: the sim crate's `FrameTiming`, policy-free. No modder-facing surface changes.
- **Non-goals.**
  - Delaying predicted movers to remote time (signed off in the rider brief).
  - Changing the rider brief's rebase or eye placement: that brief landed as is by owner ruling.
  - Remote entities drawn on or against moving geometry: enemies on lifts, remote pawns at doors, projectiles crossing movers. This work widens their drawn-past/drawn-present gap to about RTT plus buffer plus interpolation delay. The roadmap item *Co-op presentation of NPCs on moving geometry* widens to cover them and is sequenced next; the gap is measured here.
  - Predicting a client's own trigger use, and a critically damped glide shape: recorded as doors (`research.md` §D7).
  - Input redundancy: Input already resends at 10 ms (`transport::GAMEPLAY_RESEND`), and the adaptive target sizes to the arrival jitter that leaves.

## Acceptance
### Automated
Clock agreement:
- [ ] On the jittered harness, a steadily moving ping-pong mover and a steadily rotating mover, after the snapshot that first acks the client's input, through 600 steps, at zero delay and at the mandated profile: every non-zero correction, in position and angle, equals the ticks the host held or trimmed since the previous applied snapshot (`research.md` pins C4, C6). On the pre-change client the same rows show corrections with no host hold or trim.
- [ ] For the same unacked input, live prediction and reconcile replay resolve the same mover tick and pose, at a reversal and during a spin ramp.
- [ ] After every snapshot apply and every predicted tick, each predicted mover's pose equals its newest authoritative sample stepped to the current predicted tick, including on the apply that reveals a host-held tick (`research.md` pin C3).
- [ ] Two snapshots applied in one frame, including a stream's first two before its first ack, leave the predicted tick and every mover's pose as applying only the newer would; a frame that runs no fixed tick after an apply leaves both where the apply put them.
- [ ] A host tick on which the client's cursor stands still re-times the predicted tick by exactly one on the first snapshot after it, for an idle pawn and a moving one, and the mover's correction equals one tick of its motion; a tick that advances past a late command re-times nothing (`research.md` pin C4).
- [ ] A reordered or duplicated snapshot leaves the predicted tick and the time scale unchanged; a mover's first baseline arriving in an overtaken snapshot lands at the current predicted tick (`research.md` pin C5).
- [ ] A teleport-floor pawn correction, and a stalled ack that overflows the predicted-input ring, leave the predicted tick and every mover's pose unchanged; live prediction and replay still give each retained input the same mover tick (`research.md` pin C2).
- [ ] A time-sync reseed and an offset step each leave the predicted tick, every mover's pose and mover history unchanged, while remote pawns still slew to the new render target.
- [ ] Across the command-tick wrap and the server-tick wrap, the predicted tick advances one per tick and movers take no correction (`research.md` pin C15).
- [ ] On a client whose server-tick estimate still trails a just-arrived snapshot, a ghost link armed on that snapshot's tick and the mover motion it reveals present on its apply frame (`research.md` pin C8).
- [ ] Existing lockstep mover rows pass with their tolerances unwidened, comparing the client's mover with the host's pose at the client's predicted tick (`research.md` pin C14).
- [ ] From a stream's first command to its first ack (connect, relevel, a new pawn), snapshot applies do not correct a steadily moving mover; the first ack re-times it at most once, presenting as an ordinary correction (`research.md` pin C18).
- [ ] On a client, a script-set ghost look ramp on a remote pawn presents on the same frame as before this change (`research.md` pin C9).
- [ ] A correction to a mover turning about its origin reports a non-zero angle error, and every mover correction reports its position and angle error in ticks of the mover's own motion.

Real mispredictions still correct:
- [ ] A host block reaction (stop hold, reversal), a scripted spin-rate change and a trigger start from rest each produce a correction. On the apply tick, the collision pose equals the host's pose at the predicted tick whenever the host decides nothing new between the snapshot's tick and that tick. The drawn pose is continuous and converges.
- [ ] After a host block reaction, a client riding the mover replays its unacked input against the corrected mover path, not its earlier prediction; the next snapshot brings no second correction for the same event (`research.md` pin C1).
- [ ] A rider detaching mid-glide shows no eye step, and the eye's speed across the hand-off changes by no more than the band's share, at scale 1 and at each edge of the band; the E17 rider, eye, snap-floor and glide-composition rows pass at the new τ (`research.md` pin C13).
- [ ] Every mover sample a client keeps carries the tick and pose of the snapshot that delivered it; no apply, predicted tick or replay adds another, and through a one-second snapshot outage a remote rider stays placed on its deck (`research.md` pin C16).

Lead control:
- [ ] On the mandated profile, host input depth converges to the target and holds. In steady state no catch-up trim fires, and held ticks stay within the tail the target's jitter statistic admits, reported beside that statistic.
- [ ] Two clients on links with different jitter each receive their own depth and target; raising one client's jitter raises only that client's target, never above the ceiling.
- [ ] With client and host tick rates skewed by ±100 ppm over a ten-minute run, depth does not drift.
- [ ] After a hitch past the accumulator cap, on the client and separately on the host, the backstop recovers depth. The predicted tick re-times forward by exactly the host ticks on which the client's cursor stood still, back by exactly the commands trimmed, and never names a tick at or before the newest snapshot's. Once depth comes within one tick of the target, it stays within one tick (`research.md` pins C6, C7).
- [ ] The time scale never leaves its band; it is 1 at connect, on a relevel's reveal frame, and while snapshots carry no input-playout record; no depth record from before the unload or from an earlier connection moves it (`research.md` pin C17).
- [ ] When arrival jitter drops in one step from the level that holds the target at its ceiling to none, the target falls to the floor with no catch-up trim, and no mover takes a correction (`research.md` pin C19).
- [ ] A client presenting at half the tick rate holds host depth at the target, averaged over every host tick, within the same tail as the first Lead control row.
- [ ] Through a one-second downlink outage the time scale returns to 1, and afterward depth reconverges without a catch-up trim (`research.md` pin C11).
- [ ] At either edge of the band, the host refuses no command, shot or weapon switch for cadence.
- [ ] With the target held at its ceiling by heavy jitter, steady-state depth trips no catch-up trim (`research.md` pin C12).
- [ ] Single player and the host seat run at scale 1, including from the first frame after leaving a client session at a scale off 1: over a recorded frame-time series, fixed-tick counts and interpolation alpha match today's exactly (`research.md` pin C10).
- [ ] At either edge of the band, over a recorded frame-time series, frame time, remote playback and the mover glide advance as at scale 1; only the fixed-tick count changes.
- [ ] A malformed input-playout record is rejected at validation.

### Manual
- [ ] Measure and report, before and after, at lag off and at the default profile: corrections per snapshot (count, ticks, cm, rad) for the carousel and one ping-pong mover; local pawn reconciles; host held, yield and trim counts; the client's lead; and the enemy-on-lift offset. The last sizes the next brief.
- [ ] M1 on both seats, lag off and default: host and client ride the carousel; each sees the other planted, with a steady view (`content/dev/maps/kinematic-platform.README.md`).
- [ ] At 50, 100 and 150 ms RTT with jitter: ride a self-triggered lift, sprint through a door another player opens, stand under a closing door or crusher, watch a trigger-opened reveal, ride a platform that reverses on a block, ride the carousel through spin-up. No eye kick reads as a hitch. The host seat shows no added delay.

## Path
- **First slice:** the predicted-tick clock with the mover target and replay moved onto it, plus the jittered harness with its first two Clock agreement rows. It falsifies the riskiest assumption: that ack-axis prediction alone zeroes drift corrections. An optional temporary log of each in-engine correction, in ticks of the mover's motion, can confirm cadence first.
- **Seams:**
  - Clock: `ClientPrediction` beside `next_client_tick`, rebased where reconcile prunes through the ack.
  - Movers: `client_predict_loaded_movers_tick`; `prepare_mover_apply` targets the clock and stops recording its predicted sample.
  - Replay: `ReplayPoseMemo::resolve_replay_tick` already steps from the newest sample at or before the tick; check it and the live `run_kinematic_mover_tick` step identically.
  - Ghost links: `ghost_links::clocks::ClockSource::Client` splits the mover lane from `script_now` and the simulated lane.
  - Rate: `FrameTiming` scales only what feeds the fixed-tick accumulator; `accumulate` derives frame time from the same elapsed value today, so the two split.
  - Host: depth and arrival jitter measured where `command_queue` resolves; the record built per recipient with the snapshot. Moving the trim with the target, or a fixed trim with the ceiling held below it, both meet the host-target Decision's trim invariant.
- **Precedents:** `timed_slot_harness_test_fixtures` already runs host and client on separate jittered clocks; extend it or share its clock model. The timesync estimator's injected clock is the pattern for the harness's per-side clocks. The `has_last_processed_client_tick` flag is the absent-value pattern for the new record.
- **Shape chosen:** ack-axis clock plus client rate control, the pattern Overwatch and Rocket League describe. **Strongest rival:** slew a mover clock toward the estimate. It is rejected because the rider would still collide with a mover tick the host never simulates (`research.md` §Alternatives). **Controller rival:** host-only adaptive playout, with no client rate and no wire change. The lead-control Decision carries the argument against it.
- **Large files touched:** `crates/postretro/src/main.rs` and `crates/netcode/src/client.rs`; split the touched regions first if an edit grows them.

## Open questions
- Controller law, rate band and filter constants; the jitter statistic behind the adaptive target, the target ceiling and the trim rule — **delegated**: the executor decides and reports it in the plan of record, with the measured convergence.
- Whether the depth record carries smoothed or raw depth — **delegated**.

## Wire format
New per-recipient record on the snapshot envelope (`RawSnapshotMessage`), encoded with bitcode like every other envelope field. `WIRE_VERSION` and `SNAPSHOT_VERSION` each bump by one.

| Field | Type | Meaning |
|---|---|---|
| `input_playout` | `Option<WireInputPlayout>` | `None`: the recipient has no resolved input stream (no owned pawn, or none resolved yet). The client then holds its time scale at 1. |
| `WireInputPlayout.depth` | `u8`, saturating | Commands still buffered after this tick's consume, at this snapshot's assembly, for the recipient's pawn |
| `WireInputPlayout.target` | `u8`, ≥ `INPUT_BUFFER_TARGET`, ≤ the fixed target ceiling | Host's current adaptive target, counted on the same basis as `depth`. A value outside the range fails validation. |

Mirrors the envelope's `Option` absent-record pattern (`ghost_audio`). Endianness, length prefixes and integer layout are bitcode's, as for the existing fields.
