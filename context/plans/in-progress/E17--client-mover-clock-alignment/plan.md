# E17--client-mover-clock-alignment — plan of record

mode: resumable
status: approved
read at: c2f888689

No crate source changed between the brief's `read at` (a6923323) and this commit; every symbol the Decisions and Path cite was re-read and holds.

## Corrections
- Precedents: "`timed_slot_harness_test_fixtures` already runs host and client on separate jittered clocks" → it does not. The host ticks on exact 1/60 s deadlines grouped per frame by a fixed `HOST_FRAME_TICKS` cycle; the client frames at a fixed rate and offset; all jitter is the link's. Planning around it by building a new per-side clock model (seeded jittered frame-time series for host and client, independent rates for skew) on the relay link fixtures (`predict_reconcile_relay_link_test_fixtures`, `mandated_link`), kept as a permanent harness asset. The timed-slot fixture keeps its own model.
- Replay seed (`ReplayPoseMemo::resolve_replay_tick`, research §Mechanism) → it seeds from the newest-*recorded* sample at or before the tick (deque order), not the highest tick. With predicted samples retired, recording order equals tick order except a late first baseline from an overtaken snapshot (pin C5). Planning around it by seeding from the highest tick at or before, so history order never matters; `pose_at_tick` (the test oracle) changes the same way.
- Replay tick mapping (`reconcile_local_pawn_with_mover_history`) → it numbers unacked entries by ring index (`authoritative_server_tick + index + 1`), which matches the command-tick mapping only while the ring is contiguous from the ack. The ring caps at 64 and pops its oldest entry (pin C2). Planning around it by mapping each retained entry by its own command tick against the ack, through the clock's mapping, so live and replay agree per retained input.
- Ghost-link clocks → `ClockSource::Client`'s `script_now()` returns the mover lane itself, an unfloored `estimated_server_tick()`. The Path's split stands: `script_now` and the remote lane keep the estimate; only the mover lane reads the predicted tick.
- `FrameTiming::accumulate` → `frame_dt` is the unclamped elapsed time, taken before the 250 ms accumulator cap. The time scale applies only to the accumulator input; `frame_dt` stays the unclamped wall elapsed it is today. A scale of exactly 1 takes today's code path, so single player and the host seat stay bit-identical.
- Large files → `main.rs` is 13 206 lines and `client.rs` 8 065. New logic lands in new modules (`netcode::client_clock`, `netcode::lead_control`, `command_queue::playout_target`); touched regions in the two large files only call into them.

## Delegated answers
- **Rate band:** scale ∈ [0.95, 1.05]. A ±5 % fixed-tick feel change is below what a player notices, and it still drains a 4-tick excess in about 80 ticks (1.3 s).
- **Controller law:** proportional, `scale = 1 + clamp(K·(target − depth), −0.05, +0.05)` with K = 0.01 per tick of error, recomputed on each newer accepted record and held between records. The loop delay is about RTT plus depth, at most ~20 ticks at 150 ms, so K·delay ≈ 0.2 < 1/e: no overshoot. The steady error from ±100 ppm skew is 0.01 tick, so no integral term is needed. The host's per-record mean is the only filter.
- **Stale-report window (pin C11):** 500 ms of wall time with no newer record → scale 1 and controller reset. Snapshot gaps on the mandated profile stay well under this.
- **Jitter statistic:** per arrival, lateness `o = host server tick at intake − command client tick` (wrap-aware). Over the last 512 arrivals (~8.5 s, fixed ring, no allocation), `J = p99(o) − min(o)` in ticks. p99 rather than p95, because every held tick now re-times every predicted mover.
- **Adaptive target:** `clamp(ceil(J), floor = 1, ceiling = 8)` after-consume ticks. The floor is today's standing depth (latch disarms at 2 pending, then consumes one; confirmed in task 6). It rises at once and falls at most one tick per 60 host ticks, a third of the band's drain rate (pin C19).
- **Ceiling:** 8 ticks (133 ms).
- **Trim rule:** the trigger moves with the target: after-consume depth exceeds `max(today's trigger on the after-consume basis, target + 4)`. The margin of 4 covers one half-rate client frame (2 commands), one tick of target-fall lag and rounding. A trim keeps today's `INPUT_BUFFER_TARGET` (floor depth after the consume) and restarts the target and lateness window at the floor. A trim fires only on a stall's backlog (connect, hitch, outage), whose arrivals are not jitter. Keeping `target + 1` instead was tried first and failed the relay outage row: the returning burst raised the target to the ceiling, the trim kept 9 commands, and with no client controller to drain them, a second trim 4 s later dropped 7 commands (0.87 m pawn correction). The buildup latch keeps its fixed disarm depth.

All constants are reported with the measured convergence in the results.

## AC-to-proof

Rows are numbered in the brief's order. Clock agreement is 1–15, real mispredictions 16–19, lead control 20–32, measured 33 and manual 34–35.

| AC | Row (short) | Proof | Status |
|---|---|---|---|
| 1 | Jittered harness: non-zero corrections equal host holds/trims since previous snapshot; pre-change shows extras | `client_mover_clock_harness` rows on the dual-clock harness, zero delay + mandated; pre-change baseline recorded in task 1 | achievable as stated |
| 2 | Live vs replay same mover tick and pose at reversal and spin ramp | `client_clock` unit + harness test comparing live tick pose with `resolve_replay_tick` | achievable as stated |
| 3 | Pose = newest authoritative sample stepped to predicted tick after every apply/tick (C3) | harness invariant check each step | achievable as stated |
| 4 | Two snapshots in one frame ≡ newer only; zero-tick frame leaves state | focused netcode test | achievable as stated |
| 5 | Held host tick re-times by exactly one (idle + moving pawn); late-command advance re-times nothing (C4) | scripted host-queue test on relay harness | achievable as stated |
| 6 | Reordered/duplicate snapshot changes nothing; late first baseline lands at predicted tick (C5) | focused netcode test | achievable as stated |
| 7 | Teleport-floor correction and ring overflow leave clock and poses; live/replay agree per retained input (C2) | focused reconcile test | achievable as stated |
| 8 | Time-sync reseed / offset step leaves clock, poses, history; remotes still slew | focused test with injected estimator clock | achievable as stated |
| 9 | Command-tick and server-tick wrap: +1 per tick, no correction (C15) | focused test seeded near both wraps | achievable as stated |
| 10 | Ghost link armed on a snapshot's tick presents with its mover motion on apply frame while estimate trails (C8) | ghost-link clocks test | achievable as stated |
| 11 | Existing lockstep mover rows pass unwidened against host pose at predicted tick (C14) | existing `predict_reconcile_harness` mover rows, comparison point moved | achievable as stated |
| 12 | Entry silent set at connect, relevel (holds differ ≥ 1 s), re-promotion, demote+re-promote in one frame; first ack re-times at most once, forward ≤ RTT + trim depth (C18) | relay harness entry scenarios | achievable as stated |
| 13 | Clock never zeroed/re-derived except entry set; boarding after entry sees only first-ack, holds, trims (C18) | relay harness relevel + re-promotion run | achievable as stated |
| 14 | Script-set ghost look ramp on remote pawn presents same frame as before (C9) | ghost-link clocks test, before/after frame equality | achievable as stated |
| 15 | Rotating-mover correction reports angle; all corrections report ticks of own motion | `MoverCorrection` unit test | achievable as stated |
| 16 | Block reaction, spin-rate change, trigger start correct; collision pose = host pose at predicted tick; drawn pose continuous and converges | harness scenarios with host-decided events | achievable as stated |
| 17 | Rider replays against corrected path after block reaction; no second correction (C1) | rider relay harness | achievable as stated |
| 18 | Rider detach mid-glide: no eye step; speed change ≤ band share at scale 1 and band edges; E17 rider rows pass at new τ (C13) | `local_eye` hand-off test at three scales + existing rider rows | achievable as stated |
| 19 | History holds only snapshot-delivered samples; remote rider stays on deck through 1 s outage (C16) | `mover_history` test + outage harness row | achievable as stated |
| 20 | Mandated profile: depth converges and holds, no trim in steady state, held ticks within the statistic's tail, reported | lead-control harness run; figures reported | achievable as stated |
| 21 | Two clients, different jitter: own depth/target; raising one raises only its target, ≤ ceiling | two-client relay harness | achievable as stated |
| 22 | ±100 ppm skew over ten minutes: no depth drift | dual-clock harness with skewed rates (36 000 ticks; `#[ignore]`-gated if over ~30 s, run in the final gate) | achievable as stated |
| 23 | Hitch past accumulator cap, client and host separately: backstop recovers; re-times equal held ticks / trimmed commands; never at/before snapshot tick; within one tick stays within one (C6, C7) | harness hitch scenarios | achievable as stated |
| 24 | Scale in band; 1 at connect, relevel reveal, no record; nothing from before exit moves it (C17) | `lead_control` unit + relay re-promotion row | achievable as stated |
| 25 | Jitter drops ceiling → none: target falls to floor, no trim, no mover correction (C19) | harness with scripted jitter step | achievable as stated |
| 26 | Client at half rate, host at half rate: depth within ¼ tick, held ticks within row 20's tail | dual-clock harness at 30 Hz frames per side | achievable as stated |
| 27 | One-second downlink outage: scale → 1, reconverge without trim (C11) | harness outage row | achievable as stated |
| 28 | At either band edge the host refuses no command, shot or switch for cadence | relay harness at forced scale 0.95 and 1.05 with fire and switch lanes | achievable as stated |
| 29 | Ceiling target under heavy jitter: no trim at full rate and client half rate (C12) | harness at ceiling jitter | achievable as stated |
| 30 | Single player / host seat scale 1, including after leaving a client session off 1: tick counts and alpha match today exactly (C10) | `FrameTiming` recorded-series test + session-exit reset test | achievable as stated |
| 31 | Band edges: frame time, remote playback, glide advance as at scale 1; only tick count changes | `FrameTiming` recorded-series test | achievable as stated |
| 32 | Malformed input-playout record rejected at validation | `postretro-net` wire validation test | achievable as stated |
| 33 | Measured, pre and post, zero delay + mandated: corrections/snapshot (count, ticks, cm, rad) rotating + ping-pong; pawn reconciles; held/yield/trim; lead; enemy-on-lift offset | dual-clock harness report test (`#[ignore]`, prints figures) | measure and report |
| 34 | M1 both seats, lag off and default, carousel | owner, in-engine | manual |
| 35 | 50/100/150 ms RTT ride/door/crusher/reveal/reversal/spin-up; no hitch-like eye kick; host seat no added delay | owner, in-engine | manual |

## Hot paths
- Per client frame: the controller update is O(1) per newer record, no allocation. The accumulator scale is one multiply, skipped at exactly 1.
- Per client tick: the live mover step reads the clock (one add). Cost is unchanged.
- Snapshot apply: one fewer history sample and no target fast-forward loop. Movers step from the snapshot tick to the clock's tick, the same count as today's target plus ticks.
- Replay: unchanged complexity (movers × replayed ticks); the seed scan stays over the bounded 128-sample deque.
- Host intake: one lateness sample per accepted command into a fixed 512-entry ring. The p99 comes from a fixed-size histogram over the window's span, recomputed per tick at most; no allocation.
- Host snapshot build: a 3-byte option per recipient.

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Dual-clock jittered harness (seeded per-side frame-time series, host-frame-quantized snapshots and echoes, relay link on top) with counters: corrections per snapshot (count, ticks, cm, rad), pawn reconciles, host held/yield/trim, lead, enemy-on-lift offset. `MoverCorrection` gains angle error and ticks-of-motion (AC 15). Record the pre-change baseline for AC 33 and the pre-change half of AC 1 here. | integrating executor | — | done: `client_mover_clock_harness` (determinism row routine; `client_mover_clock_measure_report` and the pre-change AC 1 row `#[ignore]`), `mover_correction_metrics_tests` (AC 15 green). Second client not yet built (needed by AC 21, task 8). |

## Measurements

### Pre-change baseline (task 1, AC 33 and AC 1 pre-change half)

`client_mover_clock_measure_report`: 600 client frames after the first ack. Both sides run at 60 Hz with ±1.5 ms frame jitter, the client origin is offset by 5.3 ms, and the clock seed is 0xE17C. Movers: ping-pong 1 cm/tick and rotator 0.01 rad/tick. The enemy-on-lift stand-in is a replicated Transform-only entity carried on the deck; a remote pawn would be rebased onto the drawn mover and hide the offset.

| Link | Non-zero corrections / snapshots (each mover) | Ticks mean / max | cm or rad max | Pawn non-trivial reconciles | Host held / yield / trims | Lead mean / max (ticks) | Host depth mean / max | Enemy-on-lift offset mean / max (cm) | AC 1 violations |
|---|---|---|---|---|---|---|---|---|---|
| zero delay | 53 / 301 | 1.00 / 1.00 | 1 cm, 0.01 rad | 1 | 1 / 0 / 0 | 2.23 / 3 | 1.22 / 2 | 6.41 / 8.19 | 104 of 106 |
| light_link (32 ms) | 37 / 301 | 1.00 / 1.00 | 1 cm, 0.01 rad | 0 | 0 / 0 / 0 | 4.24 / 5 | 1.29 / 2 | 7.69 / 9.59 | 74 of 74 |
| mandated (45 + 0..60 ms, 5 % loss) | 42 / 259 | 1.05 / 3.00 | 3 cm, 0.03 rad | 6 (max 4 cm) | 1 / 0 / 0 | 7.62 / 9 | 2.32 / 5 | 12.28 / 14.58 | 82 of 82 |

The AC 1 pre-change half holds: almost every non-zero correction comes with no host hold or trim.
| 2 | Predicted-tick clock in `ClientPrediction` (connection-scoped, survives `reset_for_level_unload`), rebased by the ack mapping by command tick; `prepare_mover_apply` targets it and records no predicted sample; live mover advance reads it; replay maps entries by command tick and seeds from the highest tick at or before; the estimate stops feeding prediction. Prove AC 1 and 2 first (riskiest premise: ack-axis prediction alone zeroes drift corrections), then 3–7, 9, 11, 16, 17, 19. | integrating executor | 1 | |
| 3 | Participation entry: expose the transport epoch (or a pending-entry mark set at connect and every demotion); silent set on the entry's first applied snapshot; first-ack bound. AC 12, 13. | integrating executor | 2 | |
| 4 | Ghost-link clock split (mover lane → predicted tick; `script_now` and remote lane stay on the estimate); reseed/offset isolation. AC 8, 10, 14. | integrating executor | 2 | |
| 5 | One glide law: `MOVER_GLIDE_TAU_SECS` derived from `DECAY_PER_STEP` (τ ≈ 46.7 ms); hand-off rows at scale 1 and band edges. AC 18. | integrating executor | 2 | |
| 6 | Host: per-client after-consume depth mean, arrival-lateness ring and p99 statistic, adaptive target with slow fall, trim trigger and trim depth moved with the target; `WireInputPlayout` on `RawSnapshotMessage` built per recipient, validated; `WIRE_VERSION` 45, `SNAPSHOT_VERSION` 28. AC 32 and the host half of 21. Files: `command_queue` (new `playout_target` module), `host.rs`, `host_switch_timing.rs`, `net` `wire.rs` and `handshake.rs`. | worker (worktree), concurrent with 2–5 | — | done: `input_playout` wire tests (AC 32 green), 15 `playout_target` tests (host halves of AC 21 and 29). The protocol pin tests moved to wire 45. The trim restarts at the floor (Delegated answers). net lib 360 passed; netcode lib 1305 passed. The typed `SnapshotMessage` does not carry the record yet (task 7 reads it). |
| 7 | Client lead controller (`netcode::lead_control`) and `FrameTiming` time scale (policy-free; a scale of exactly 1 takes today's path); resets at participation exit and session end; stale window. AC 24, 27, 28, 30, 31. | integrating executor | 3, 6 | |
| 8 | Lead-control harness rows: AC 20–23, 25, 26, 29; post-change measurement for AC 33 and the post-change half of AC 1. | integrating executor | 1, 7 | |

Task 6 shares no file with tasks 2–5. Its worker reads the whole brief, `research.md`, this plan and the routed docs, and does not edit `plan.md` or commit. Per the concurrency rule the worker skips Cargo; the integrating executor merges and runs `cargo check` and focused tests.
