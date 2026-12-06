# E17--client-mover-clock-alignment — research

Read at a6923323. Source claims by symbol; the executor re-verifies.

## Mechanism (verified in source)

- **Target.** `App::net_poll_and_apply` (main.rs) computes `floor(time_sync.estimated_server_tick())`. `netcode::client_receive_and_apply` raises it to at least `snapshot.server_tick`. `client::mover_history::prepare_mover_apply` steps the phase there with `advance_mover_phase_one_tick`. It records an authoritative sample at the snapshot tick and one predicted sample at the target.
- **Frame order.** `frame_loop::redraw` runs `run_snapshot_apply_stage` before `for tick_index in 0..ticks`. Each client tick runs `client_predict_loaded_movers_tick` (snapshot transform, then `run_kinematic_mover_tick`), then `client_predict_movement_tick`. The mover is at target + N after a frame of N ticks. Its ticks carry no label and record no history.
- **Estimate.** `ClockEstimator::estimated_server_tick_at` = now_us / 16 667 + offset_ticks. `fold` steps the offset by `OFFSET_SMOOTHING` 0.1 per echo, at 5 Hz, with no slewing. A reseed replaces the offset outright. The echoed tick is an integer read at the host's input drain (`host_input`, `req.echo`), so it is quantized to host frames.
- **Accumulator.** `FrameTiming::begin_frame` (sim) adds wall-clock elapsed time and runs floor(acc / tick) ticks, with `MAX_ACCUMULATOR` 250 ms. It has no time scale and no steering. The host ticks from the same structure.
- **Correction.** Each apply's correction is floor(E_k) − (floor(E_j) + ticks run since apply j): a difference of crossing counts on two grids of equal period and independent phase. It is a whole number of ticks. It is non-zero when a frame start falls between the grids, when an echo shifts the offset, or when the accumulator cap drops time. The lockstep `LoopbackHarness` (one client tick and one host tick per step on exact 1/60 s) never places a frame start between grids.
- **Replay axis.** `reconcile_local_pawn_with_mover_history` gives unacked entry i the server tick `snapshot.server_tick + i + 1`. `ReplayPoseMemo::resolve_replay_tick` takes an exact sample (most recently recorded), else extrapolates by phase from the latest sample at or before the tick, else clamps to the oldest. `MOVER_HISTORY_LIMIT` is 128.
- **Live vs replay.** Live prediction collides with the mover at floor(E) + ticks since apply. Replay assumes snapshot tick + unacked count. The gap is about half the round trip plus playout depth.
- **Metric.** `MoverCorrection.magnitude` is position-only.
- **Glide.** `correct_transform` writes the corrected pose and stores the inverse as a render offset. `advance_mover_correction_glides` decays it by exp(−dt/τ), with `MOVER_GLIDE_TAU_SECS` 0.025. The pawn offset decays by `DECAY_PER_STEP` 0.7 per tick (τ ≈ 46.7 ms).
- **Consumers of the predicted pose:**
  - rider rebase: authoritative history plus `interpolated_transform`;
  - sound anchors and attached lights: the glided pose;
  - mover state lighting: phase;
  - ghost-link mover lane: `estimated_server_tick` (`ghost_links::clocks`).
- **Host queue.** One command per pawn per tick. `INPUT_HOLD_TICKS` 3; `INPUT_BUFFER_TARGET` about 2 (buildup latch); catch-up trim past `INPUT_BUFFER_MAX`. `cursor_lead` is host netdiag only. No depth signal reaches the client.
- **Wire.** `RawSnapshotMessage` is bitcode-encoded; `WIRE_VERSION` 44, `SNAPSHOT_VERSION` 27. Input is a reliable channel with `GAMEPLAY_RESEND` 10 ms.

## Harness evidence (owner, before this session)

`with_started_moving_platform`, 600 idle steps, 0.6 m/s (1 cm per tick):
- mandated profile: 13 of 385 corrections non-zero, each 1–8 whole ticks;
- `light_link` and zero delay: one at start-up, then none.

## Alternatives for the prediction tick

| Option | Verdict |
|---|---|
| A. Ack-axis clock (chosen) | Reproduces the host's simulation for each input. Invariant to link jitter: a late snapshot raises the unacked count by the same amount. Re-times only when the host's input mapping shifts, which re-times the pawn too. |
| B. Slew a mover clock toward the estimate | Two clocks plus a tuned controller. The rider still collides with a tick the host never simulates. Moving replay onto it would make replay wrong. |
| C. Deadband small corrections | Cannot tell a one-tick drift from a real small correction. Tuning depends on mover speed, which modders control. |
| D. Draw movers in continuous estimated time | Offset steps still show. The drawn deck stops matching the collided deck, which the eye rides. |
| E. Lead control | Not a rival: a controller on A's axis. Made core by the owner as genre table stakes. |
| F. Remote-time movers | Owner non-goal: input lag on your own platform. |

Industry, from secondary sources: Overwatch's client speeds its simulation up when the server reports low input, and runs ahead by half the round trip plus a buffered frame. Rocket League repeats the last input when the buffer runs dry. Clients adjusting their rate by about ±10% is common practice. Sources: [Edgegap, Overwatch deep dive](https://edgegap.com/blog/game-backend-deep-dive-overwatch-2016-netcode-architecture-rollback), [GameDev.net, command frames and tick sync](https://gamedev.net/forums/topic/696756-command-frames-and-tick-synchronization/5378869/), [Rocket League dev comment](https://devtrackers.gg/rocket-league/p/bb42f194-rocket-league-netcode-question-is-your-local-client-constantly-extrapolating-the-ball-other-players). Not checked against primary GDC material.

## D7: presenting host-decided discontinuities

Settled by consensus with an independent research agent.

- **Deficit.** At first sight a trigger start is RTT + input buffer of travel behind: one-way down, plus the lead. At 150 ms RTT that is about 160–210 ms, so a 2 m/s door is about 32–42 cm open.
- **Asymmetry.** A start has an on-path pose to catch up from. A stop or reversal overshoot has no pose on the corrected timeline. Phase warp therefore cannot be the only mechanism.
- **Ordering.** A mover glide longer than the pawn offset produces no eye error. The eye is a deck-local point through the presented deck plus the world offset (`frame_timing::present_eye`). Share exclusion is a pure displacement. The coupling is detach: `push_eye_endpoint` hands the remaining glide to the pawn offset. Equal τ makes that hand-off rate-continuous. The rider brief's faster mover τ was a preference, not an invariant.
- **Scaled τ rejected.**
  - A deficit from instantaneous speed reads zero for a start that also finishes inside the window, or for a path relocation.
  - A reversal doubles it.
  - Recomputing τ on composition accelerates a large in-flight offset when a small correction lands mid-glide.
  - Under any sane cap it differs from a fixed 47 ms by at most 1.3× peak speed.
- **Host event lead rejected.** It needs RTT + buffer (about 11–13 ticks at 150 ms) of host-side trigger delay. That taxes the host seat and single-player timing, or makes host timing depend on client ping. It cannot cover block reactions.
- **Accepted cost.** Peak drawn speed is about v·(1 + Δ/τ): roughly 5× mover speed at 150 ms RTT, about 2× by 70 ms after onset. A stop or block reaction draws the deck past the collided pose for about the glide.
- **Doors:**
  - A critically damped shape cuts peak speed by about 45% but adds per-glide velocity state. It is the next step if the 150 ms lift row fails on eye kick.
  - Predicting a client's own trigger use is the only thing that removes the pop for the triggering rider. It conflicts with host-only trigger state (`networking.md` §Current contract); teleporters are the precedent for replicating armed state that prediction reads.
- **Industry, from memory, unchecked:**
  - Quake 3 pops trajectory-stamped movers.
  - Source interpolates movers and smooths rider error.
  - Rocket League decays visual offsets.

## Consequence for the next brief

A client draws remotes at estimate − delay and movers at the predicted tick, which leads the estimate by roughly one-way latency plus buffer. The enemy-on-lift offset that roadmap Epic 17 *Co-op presentation of NPCs on moving geometry* measures (30–50 cm at 150 ms on a 3 m/s lift) roughly doubles until that brief lands. Remote pawns brushing a door and projectiles crossing a mover drift the same way.

## Pins

Ordering pins cited by Acceptance.

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| C1 | A real misprediction arrives after the client predicted past the snapshot's tick | Mover records apply, then reconcile replays the same snapshot | Replay steps from the new authoritative sample and reads the corrected path |
| C2 | The predicted-input ring lost entries inside one host stream: teleport-floor clear, ring cap, commands sent before the pawn's first record merged | Clock rebase and replay after the loss | Nothing re-times; live and replay still agree per retained input. A connect, relevel or re-promotion starts a new host stream instead (pin C18) |
| C3 | The snapshot whose ack re-times the clock | Rebase from this snapshot's ack, then its mover records, then replay | Mover records target the clock this snapshot rebases to, whatever the record order; each predicted mover's phase sits at the clock's tick after every apply and predicted tick |
| C4 | After a stream's first ack, a snapshot carries no record for the local pawn (cursor frozen, pawn idle); before it, pin C18 governs | Rebase | The last ack stands; the clock rebases to the snapshot's tick plus commands sent past it, so an idle pawn's hold re-times movers on that snapshot |
| C5 | A snapshot overtaken by a newer one, or a duplicate | Arrives after the newer apply | Never rebases the clock or feeds the controller; a late first mover baseline it carries lands at the current predicted tick |
| C6 | Catch-up trim of k commands | Next snapshot | Clock back exactly k; mover corrections equal k ticks; the snap floor applies |
| C7 | Host cursor passes the client's newest command after a hitch | Next snapshot | The clock never names a tick at or before the snapshot's |
| C8 | Link arm and mover start on host tick T; snapshot T lands while the estimate trails T | Apply frame | Arm and motion present together |
| C9 | The mover lane moves to the predicted tick | Per-frame ghost-link clocks | Script clock and remote lane keep reading the estimate; only the mover lane reads the predicted tick |
| C10 | A client leaves, ends or is dropped, then plays single player or hosts | Next frame | Scale 1; a host seat never inherits a client's scale |
| C11 | No depth record arrives for longer than the controller's stale-report window, which snapshot gaps on the mandated profile never reach (downlink outage) | Frames keep running | Scale returns to 1; never holds an off-1 value on a stale report |
| C12 | Arrival jitter the target covers, or jitter that drives it to its ceiling | Steady state | Jitter the target covers trips no catch-up trim; at the ceiling a trim fires only on an arrival burst past the target plus its margin, reported (ruled 2026-12-05) |
| C13 | A rider detaches mid-glide while the scale is off 1 | Hand-off | Position-continuous; the two decay rates differ by at most the band |
| C14 | Existing lockstep rows comparing the client's mover with the host's current pose | After this change | Compared against the host's pose at the client's predicted tick; tolerances not widened |
| C15 | The command tick or the server tick wraps between the ack and the newest command | Rebase | Wrap-aware; nothing re-times at the wrap |
| C16 | A snapshot apply re-times movers, then a later snapshot corrects one; or snapshots stop for a second | Replay and rider presentation read history | History holds only snapshot-delivered samples, so no predicted pose is read or evicts one |
| C17 | Participation exit (level unload, or demotion for a re-promotion without reload), then entry | Across the exit | Mover history and controller restart at the exit; the clock keeps its value, and the frame applying the entry's first snapshot sets it silently; nothing from before the exit steers the new stream; scale 1 on a relevel's reveal frame |
| C18 | A participation entry: connect with a handshake backlog, relevel, re-promotion with or without reload, a demotion and re-promotion drained in one frame | The entry's first snapshot applies, after the client's reveal; then the stream's first ack | That apply sets the clock silently, to the ack mapping if already acked, else the snapshot's tick plus commands sent after the apply; movers land whole. The first ack then re-times movers at most once, forward within the round trip plus the trim trigger depth, never back. A later re-time is a held tick or a trim (pins C4, C6) |
| C19 | Arrival jitter clears while the target sits at its ceiling | Target falls, then the next consumes | Depth follows the target down through the client's rate; no catch-up trim fires and no mover re-times. With a trim that moves with the target, the target never falls faster than the client's band can drain depth |

## Stream starts

A host input stream starts at connect, at every relevel (demotion drops the host's command queue) and at re-promotion to a new pawn. Today each start follows a participation exit that unbinds every mover and despawns the pawn, and no snapshot applies before the client's reveal. The clock's persistence therefore matters for flows that start a stream under a rider: Epic 25's co-op seamless seam (U4). The host's server tick lives on the host endpoint and is never reset, but it advances only on fixed ticks: it pauses through the host's Loading and Settling and runs while a slower client loads. Across a relevel the clock and the host's tick drift apart by the gap in the two peers' run time, and the entry's silent set absorbs it.

Rejected for the entry set's value: the client sends no command until the entry's first apply. It removes the handshake backlog outright, but changes connect-time input delivery the host's spawn and buildup latch rely on, for a gain the commands-after-apply rule already gives.
