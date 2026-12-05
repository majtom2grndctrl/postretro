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
- Clock floor (AC 23, pin C7: "never names a tick at or before the newest snapshot's") → with the unacked count floored at zero, the clock equals the snapshot's tick exactly when no command is outstanding: the cursor reached or passed the newest sent command, as after a client hitch. Clarification, same meaning: at every predicted tick (where movers and pawn are predicted) the clock names a tick after the newest snapshot's, and it is never before it. AC 23's proof checks it at predicted ticks.
- Pre-ack samples ahead of the clock (owner ruling 2026-12-05: the brief stands as written) → before an entry's first ack, snapshot arrival jitter can deliver a tick past the predicted tick (harness, mandated: S = 17 against P = 16). That is not a false Decision premise; the first mover apply stepped toward the snapshot's tick and, unable to step back, landed the mover ahead of the clock. Planning around it by the seeding rule Decision 3 already sets for replay: such a sample waits in history (`MoverHistoryBuffer::defer`), the mover keeps stepping on the clock from its older sample, and the first apply whose target reaches the waiting tick reseeds from the newest sample at or before the target (`ClientReplication::reseed_reached_movers`). A steady mover draws nothing; a host-decided change in the waiting sample corrects through the glide. Residue: a mover first bound by a pre-ack snapshot ahead of the clock has no older sample and still lands whole on its own sample, leading the clock until the first ack re-times it. Every loaded mover binds in the entry frame (the host replicates all movers, no relevance culling), so only a mover that becomes replicable inside the pre-ack window takes this path. The forward catch-up and movers-may-lead alternatives were rejected: both split the same correction into several pre-ack nudges, and the second makes live and replay disagree.
- Demotion despawned level movers (`ClientReplication::apply_despawn_now`) → a mover's network id maps the level-loaded entity, and only presentation and region bindings counted as authored, so `despawn_all_mapped` removed every loaded mover at demotion. A content-parity hold that recovers without a reload left the client with no movers. The Decision already assumes an exit unbinds them; planning around it by counting a mover binding as authored, as regions are (a mover record binds only to an existing loaded mover).
- Harness corrections found while working the rows: the probe and `close` compared rotations by `1 − |q·q'|`, which is below f32 resolution and fails a slightly non-unit quaternion against itself (now the relative rotation's angle, 1e-4 rad); the applied-snapshot sample read the ack from reconcile, which does not run before the pawn arms (now the record's own ack, as the clock reads it); the harness's trim counter misses a trim at stream start, where the cursor is unset. The Transform-only enemy-on-lift stand-in is no rider; AC 19's outage row checks rider history instead, and the stand-in's figure joins AC 33.
- AC 5's late-command clause → input resends ride the next datagram with the following command, so on the harness links a loss arrives as a delay and no late-command advance occurred in 600 mandated frames or with scripted uplink drops. A client stall longer than the host's hold grace does produce one: the host holds, gives up, advances past the missing command, and that command arrives late (review round 1: a stalled mandated run gives 1 window, 0 corrected; the row now asserts windows > 0). Proof: `clock_a_gap_filled_advance_retimes_nothing_and_a_hold_retimes_one` (the ack mapping cannot tell a filled step from a real one), plus the harness row asserting any such window draws nothing.
- Eye hand-off on detach (`local_eye::push_eye_endpoint`, AC 18) → the new endpoint took the whole boundary glide and the offset took it again after the tick's decay, so the eye's residual held still for two ticks, then decayed: an eye-speed drop at every detach, at scale 1 too. The detach now hands the glide on the offset's per-tick law: the new endpoint carries it one step decayed and the offset two (`netcode::PRESENTATION_OFFSET_DECAY_PER_TICK`). The attach path and the apply-time hand-off keep their whole-delta shifts; AC 18 names only detaching.
- Ghost-link replication fixture → its client sends the host no input, so after the clock change nothing acked it, its predicted tick trailed host-now by the downlink, and every mover sample waited ahead of the clock. The fixture now stamps one command per tick and a lead of 2 ticks once per entry (`CLIENT_COMMAND_LEAD_TICKS`), where production's first ack puts it.
- Ghost-link clocks (task 4) → the client mover lane is `predicted_server_tick − 1 + alpha`, the host's own post-increment form; `script_now` and the simulated lane keep the estimate (new `script` field). Before an entry sets the clock the mover lane reads the script clock.
- Tasks 2 and 3 run as one slice: the entry set is part of the clock's base rule, not a separate seam.
- Large files → `main.rs` is 13 206 lines and `client.rs` 8 065. New logic lands in new modules (`netcode::client_clock`, `netcode::lead_control`, `command_queue::playout_target`); touched regions in the two large files only call into them.

## Delegated answers
- **Rate band:** scale ∈ [0.95, 1.05]. A ±5 % fixed-tick feel change is below what a player notices, and it still drains a 4-tick excess in about 80 ticks (1.3 s).
- **Controller law:** proportional, `scale = 1 + clamp(K·(target − depth), −0.05, +0.05)` with K = 0.01 per tick of error, recomputed on each newer accepted record and held between records. The loop delay is about RTT plus depth, at most ~20 ticks at 150 ms, so K·delay ≈ 0.2 < 1/e: no overshoot. The steady error from ±100 ppm skew is 0.01 tick, so no integral term is needed. The host's per-record mean is the only filter.
- **Stale-report window (pin C11):** 500 ms of wall time with no newer record → scale 1 and controller reset. Snapshot gaps on the mandated profile stay well under this.
- **Jitter statistic:** per arrival, lateness `o = host server tick at intake − command client tick` (wrap-aware), measured above the minimum lateness of the last 60 arrivals (~1 s, itself included). Over the last 512 such distances (~8.5 s, fixed rings, incremental 9-bucket histogram, no allocation), `J = p99` in ticks. p99 rather than p95, because every held tick now re-times every predicted mover. The one-second baseline replaced the first build's `p99(o) − min(o)` over the whole window after review: depth ≈ k − o, so the lead controller's own drift entered J and raised the target with it (+1.7 / +1.7 / +3.0 ticks over the first 10 s after the first ack on zero delay / light / mandated, +0.7–0.8 steady). The one-second baseline matches the drift-free truth (the same links at forced scale 1) within 0.03 tick on every profile. Shorter baselines read low; slow averages and 128 arrivals let drift back in. A sustained 0.6 tick/s slow-down still adds up to one tick.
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


## Block (owner rulings needed: AC 12, AC 23, AC 29, pre-ack first bind)

### AC 12

**A hitch inside the entry frame.** The Decision sets the entry clock to "the snapshot's tick plus only the commands sent after that apply, so a handshake backlog never enters it", and AC 12 says the first ack re-times "never back, with or without a handshake backlog the host trimmed". When the client hitches in the very frame that applies the entry, the frame applies the entry and then runs its catch-up ticks: up to 15 commands sent after the apply. The host's stream start trims that burst to its newest two, exactly as it trims a handshake backlog, but the entry rule counts it. Harness (demote and re-promote in one 300 ms stalled frame, zero delay): entry at S = 147 with 14 catch-up commands after it, P = 161 at frame end; the first ack (S = 151, ack 141) put P at 155, a re-time of −10. A 100 ms stall stays under the trim trigger and re-times +2. The row is `#[ignore]`d pending this ruling.

Options:
- **A (recommended): the entry counts commands sent after the entry frame.** At the end of the entry frame, after its ticks, the clock rebases to the snapshot's tick plus nothing, and movers land whole again on their samples stepped to it. Nothing is drawn before then, since the entry frame lands movers whole. The first ack then re-times forward in every case. Wording: the Decision's "after that apply" becomes "after that frame". It needs a frame-end call from the engine's frame loop and the harnesses.
- **B: treat it as AC 23's hitch backstop.** A hitch in the entry frame re-times back at the first ack by the trimmed commands less the forward lead, as any hitch trim does. AC 12 gains "except by commands a hitch in the entry frame sent and the host trimmed".

### AC 23 and AC 29: the trim margin cannot serve both

Two lead-control rows fail for a design reason, not a harness one, and one knob moves them in opposite directions. Both rows are `#[ignore = "fails: …"]` in `client_lead_control_rows.rs`.

- **Update after the review's jitter-baseline fix:** both rows still fail, closer. AC 23 client hitch: worst 1.5, 2 records (depth 0.5 vs target 2) about 4.5 s after recovery, was 5; host hitch: worst 2.0, 8 records (depth 0–0.5 vs target 2), was 11. They now read as single-record depth dips rather than target steps. AC 29 at half rate: 8 trims (94 commands) in 30 s, target 1–8, 4.2 % held, was 6 trims (74). The figures below are from before that fix.
- **AC 23, last clause ("once depth comes within one tick of the target, it stays within one tick").** The backstop passes: re-times equal held − trimmed, nothing names a tick at or before the newest snapshot's, depth recovers within a quarter tick. But after recovery single records sit up to 2.0 ticks off. A trim restarts the lateness window and the target at the floor, then the refilling window raises the target a whole tick at once, and depth can only follow at the band's 5 % (about 20 ticks per tick of depth). Client hitch: 5 records past one tick after frame 612; host hitch: 11 past it after frame 655.
- **AC 29 with the client at 30 Hz.** At full rate no trim fires. At half rate under 0–200 ms uplink jitter, two commands per client frame on top of jitter past the clamped ceiling (8) push after-consume depth to the target plus 5, past the `target + 4` trigger: 6 trims (74 commands) in 30 s. Sweep (trims / 30 s, full rate vs 30 Hz): 110 ms 0/1, 130 ms 0/2, 150 ms 0/6, 200 ms 0/6.
- **Tried and reverted:** a trim margin of 6 passes AC 29 at half rate but stops the client hitch's backlog from trimming at target 3+, so the hitch's late arrivals stay in the window and hold the target up (AC 23 recovery error +0.57 after 10 s). A margin of 5 fails both.

Options:
- **A (recommended): separate the two triggers.** Keep `target + 4` for the steady trigger, but judge it on the depth after the client's frame batch: the host counts a datagram's commands as one arrival group and trims only on a group that leaves depth past the trigger, so a half-rate client's second command never trips it. AC 23's clause is then restated as "stays within one tick of the target, apart from the target's own one-tick steps", since a whole-tick target step against a 5 % band cannot be followed inside a tick. Untested: it needs the AC 20–29 rows re-run.
- **B: restate both rows.** AC 23 drops its last clause; AC 29's half-rate case gains "up to one trim a minute". No code change.
- **C: keep the target through a trim.** Restart the lateness window but hold the pre-stall target until the window refills, which removes most of AC 23's steps. The delegated answer recorded why the target restarts at the floor (the outage row's second trim), so this needs that row re-run and may trade one failure for another.

### Pre-ack first bind ahead of the clock (AC 3, Correction 16's residue)

Review found Correction 16's premise false: "every loaded mover binds in the entry frame". The host admits pending first baselines under `JOIN_BASELINE_BUDGET_BYTES` (16 KiB, `net/src/replication/encode.rs`), with movers sorted among enemies by network id, so on a large level some movers' first baselines arrive in later pre-ack snapshots. One that arrives ahead of the clock lands whole on its own sample (AC 3 fails on that apply); its next record seeds it at the clock, a glided step back of S − P ticks; the first ack then steps it forward. That is the back-then-forward split the owner ruling on Correction 16 rejected. It needs a level whose pending first baselines exceed the budget; whether any current level does is unmeasured.

Options:
- **A (recommended): movers first in the join budget.** Sort mover-bound entities ahead of enemies and props in the pending order (after the own pawn), so movers bind in the entry snapshot unless the movers alone exceed 16 KiB. Correction 16's premise then holds on any real level. Host-only, no wire change.
- **B: hold a first-bound mover at its sample.** A mover first bound ahead of the clock does not step until the clock reaches its sample's tick, then runs on. No back-then-forward, but the mover stands still for S − P ticks (one or two on the mandated profile) before the first ack.
- **C: accept and record it.** Correct the residue note in Correction 16 to say such a mover steps back on its next record; no code change.

## Resume state

- **2026-12-05, after tasks 4, 5, 7, 8 (checkpoint commit):**
  - `cargo test -p postretro-netcode --lib`: 1355 passed, 0 failed, 8 ignored, no warnings.
  - Engine, focused: `-- ghost_links` 146 passed; `-- mover local_eye rider` 111 passed, 1 ignored; `-- local_eye` 9 passed (with the AC 18 row).
  - Lead control wired: `client_time_scale` set before `begin_frame` in `frame_loop::redraw` (reveal = Settling), records fed on each newest apply, `advance_lead_clock` per receive. Glide τ = −TICK / ln 0.7.
  - Lead-control rows in `client_lead_control_rows.rs` (worker, verified): AC 20, 21, 22 (not ignored, ~16 s), 23 backstop, 24 harness half, 25 (floor on steady clocks only), 26, 27, 29 full rate pass. AC 23's last clause and AC 29 at half rate fail and are ignored (Block).
  - The first-ack row counted a host hold in the first-ack frame as a second re-time; it now checks a same-frame follow-up snapshot against the host's held and trimmed ticks.
- **2026-12-05, review loop round 1 (builds paused by the owner after this):**
  - Review panel: 10 lenses over 4 slices. Fixed and committed: the host confirms an owner's cursor by ack, so an absent own-pawn record again means an unchanged cursor (an idle pawn's baseline flight and a lost cursor record no longer walk the clock forward and snap it back; failing-first net tests and an idle-pawn harness row); live-tick reseed of reached waiting samples; pending samples keyed by binding; the unreachable ring-index replay branch removed; the mover keep-alive scoped to demotion; the jitter statistic's one-second baseline; comment drift.
  - Verified: netcode lib 1364 passed, 0 failed, 8 ignored; net 362 passed; clippy and fmt clean on net and netcode.
  - Remaining review fixes: (a) detach hand-off reads last frame's glide, so the eye still slows on the detach frame (decay the glide to the tick boundary; AC 18 rows at 60 Hz and 30 Hz, detach on each tick index; route a deck-to-deck change through the detach law or narrow its doc); (b) test-row vacuous-pass guards (AC 5 late-command, AC 17 `pawn_after`, AC 20/26 empty windows, probe `assert_clean` minimum checks, AC 7 post-outage replay, AC 1 tolerance 0.05, AC 19 row name, AC 18's redundant assertion and the `E17_EYE_TRACE` block, stale `allow(dead_code)`, AC 12 stall comment, `late_command_advances_between` doc, `level_unload_drops_waiting_samples` name); (c) try the client ghost-link row at `mover_lead` 0; (d) `client_clock.rs` and `client.rs` doc drift (`prepare_snapshot_apply` return, `Rebase::None`, `MoverCorrection::authoritative_state`, a doc line on `mover_target_tick`), `client_predicted_server_tick` gated or documented, `_rebase` naming; (e) full preflight (clippy all targets, workspace tests `--no-fail-fast`, release check, crate graph, Python reducers).
  - `context/lib` "decided, not yet built" markers (networking.md, rendering_pipeline.md, index.md) flip at landing.
- **2026-12-05, review loop round 1 continued (owner resumed builds; playtest: the owner's main concerns resolved):**
  - (a) done: the detach hand-off reads the deck's glide decayed to the tick boundary. `FrameTiming::enter_tick` / `running_tick_boundary_secs` give the wall time from the last glide advance to the boundary; `netcode::mover_glide_remaining` and `EntityRegistry::presentation_correction_part_way` give the boundary glide (a glide seeded this frame stays whole). Deck-to-deck already detaches then attaches one push later (an interval across two decks presents in world space); the doc now says so, with a row. New `detach_frame_continues_the_glide_at_every_tick_index` (60 Hz and 30 Hz, scales 1 / 0.95 / 1.05, every tick index): 92 of 96 rows failed on the pre-fix code, none after. The 144 Hz row lost its trace block and redundant assertion; ratio tolerance 0.005. Translation-only glides; a rotating glide's offset is still handed off linearly.
  - (d) done: `prepare_snapshot_apply`, `Rebase::None`, `MoverCorrection::authoritative_state` and `mover_target_tick` docs; `client_predicted_server_tick` is test-only; `rebase` binding named.
  - Verified: engine `local_eye` 11, `ghost_links` 146, `mover` 104 (1 ignored); sim `frame_timing` 38; netcode lib 1364 / 8 ignored; clippy clean on engine, netcode, sim, entities.
  - (b) done: vacuous-pass guards on the clock and lead rows (AC 5 stalled run with windows > 0, AC 17 non-empty reconciles, AC 20/26 steady-tick floors, probe minimum check counts, AC 7 replay after the outage, AC 1 tolerance 0.05 tick, AC 25 asserts no rise on the fall); AC 19 row renamed to history retention; the unload row goes through the real resets; shared scaffolding hoisted into the harness fixtures. Netcode lib 1364 / 8 ignored, clippy clean.
  - (c) done: the client ghost-link look row fails at `mover_lead` 0 (look at frame 176, motion at 177): the look lands on the alpha-0 boundary frame, read on the script clock less its member's lag under the leading-sample read, while the deck still draws its previous pose. Kept at 1; the comment says so.
  - New: a probe run (no row) with 200 ms client stalls every 51 frames at zero delay gave 10 AC 1 violations, whole-tick pairs on two snapshots applied in one frame after a stall (correction 2 where 1 tick was held, then 1 where 2 were held). Investigating.
- **Still to do:**
  1. (done) AC 8: `client_clock_isolation_reseed_moves_remotes_only` and `…_offset_step_moves_remotes_only`. Twin dual-clock runs on the mandated profile; a real `ingest_echo` sample reseeds (−4.48 ticks) or folds an offset step (+6.04 ticks); predicted tick, collision and drawn mover poses and full mover history identical over 600 frames; the remote render tick differs on every frame (max 10.13 / 5.37 ticks), the remote pawn up to 0.20 / 0.11 m apart.
  2. (done) AC 28: `client_clock_isolation_band_edges_refuse_no_shot_or_switch`. Forced 1.0 / 0.95 / 1.05, 40 s of two weapons at their tightest cadence plus slot switches: 170 / 167 / 184 starts all admitted, 15 / 15 / 16 switches all accepted, no refusal of any kind. Forced 1.05 with no controller draining the buffer trims 12 times (145 commands); starts inside trimmed backlogs were delivered late, never refused. Limit: the host side runs the production switch resolver and the real cadence verdict, but the engine's weapon machine (`host_activations.rs`) is a netcode stand-in that repeats `guard_initiation`'s netcode checks; the host's own first-shot cooldown is not exercised.
  3. AC 30's session-exit half: `client_time_scale` is 1 for no endpoint and the host seat (structural: the frame loop sets it every frame).
  4. AC 33 post-change measurement: `client_mover_clock_measure_report -- --ignored --nocapture`.
  5. Preflight, review loop, AC results table; owner rulings on the Block.
## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Dual-clock jittered harness (seeded per-side frame-time series, host-frame-quantized snapshots and echoes, relay link on top) with counters: corrections per snapshot (count, ticks, cm, rad), pawn reconciles, host held/yield/trim, lead, enemy-on-lift offset. `MoverCorrection` gains angle error and ticks-of-motion (AC 15). Record the pre-change baseline for AC 33 and the pre-change half of AC 1 here. | integrating executor | — | done: `client_mover_clock_harness` (determinism row routine; `client_mover_clock_measure_report` `#[ignore]`), `mover_correction_metrics_tests` (AC 15 green). Second client not yet built (needed by AC 21, task 8). |
| 2 | Predicted-tick clock in `ClientPrediction` (connection-scoped, survives `reset_for_level_unload`), rebased by the ack mapping by command tick; `prepare_mover_apply` targets it and records no predicted sample; live mover advance reads it; replay maps entries by command tick and seeds from the highest tick at or before; the estimate stops feeding prediction. Prove AC 1 and 2 first (riskiest premise: ack-axis prediction alone zeroes drift corrections), then 3–7, 9, 11, 16, 17, 19. | integrating executor | 1 | in progress: core verified, AC 1 and 11 green; pre-ack deferred samples written, uncompiled (Corrections, Resume state) |
| 3 | Participation entry: expose the transport epoch (or a pending-entry mark set at connect and every demotion); silent set on the entry's first applied snapshot; first-ack bound. AC 12, 13. | integrating executor | 2 | in progress: epoch exposed and entry set built; AC 12/13 rows await the deferred-sample build |
| 4 | Ghost-link clock split (mover lane → predicted tick; `script_now` and remote lane stay on the estimate); reseed/offset isolation. AC 8, 10, 14. | integrating executor | 2 | done: mover lane on the predicted tick, script and remote lanes on the estimate; AC 10, 14 rows in `clocks_tests`; AC 8 row (reseed) with a worker |
| 5 | One glide law: `MOVER_GLIDE_TAU_SECS` derived from `DECAY_PER_STEP` (τ ≈ 46.7 ms); hand-off rows at scale 1 and band edges. AC 18. | integrating executor | 2 | done: τ from DECAY_PER_STEP; detach hand-off continues the decay; AC 18 row passes at 0.95, 1, 1.05 |
| 6 | Host: per-client after-consume depth mean, arrival-lateness ring and p99 statistic, adaptive target with slow fall, trim trigger and trim depth moved with the target; `WireInputPlayout` on `RawSnapshotMessage` built per recipient, validated; `WIRE_VERSION` 45, `SNAPSHOT_VERSION` 28. AC 32 and the host half of 21. | worker (worktree) | — | done: `input_playout` wire tests (AC 32 green), 15 `playout_target` tests (host halves of AC 21 and 29). The protocol pin tests moved to wire 45. The trim restarts at the floor (Delegated answers). net lib 360 passed; netcode lib 1305 passed. The typed `SnapshotMessage` does not carry the record yet. |
| 7 | Client lead controller (`netcode::lead_control`) and `FrameTiming` time scale (policy-free; a scale of exactly 1 takes today's path); resets at participation exit and session end; stale window. AC 24, 27, 28, 30, 31. | integrating executor | 3, 6 | done: wired in netcode and the frame loop; AC 28 row still to write |
| 8 | Lead-control harness rows: AC 20–23, 25, 26, 29; post-change measurement for AC 33 and the post-change half of AC 1. | integrating executor | 1, 7 | done except the Block rows (AC 23 last clause, AC 29 half rate) and the AC 33 report |

## Measurements

### Pre-change baseline (task 1, AC 33 and AC 1 pre-change half)

`client_mover_clock_measure_report`: 600 client frames after the first ack. Both sides run at 60 Hz with ±1.5 ms frame jitter, the client origin is offset by 5.3 ms, and the clock seed is 0xE17C. Movers: ping-pong 1 cm/tick and rotator 0.01 rad/tick. The enemy-on-lift stand-in is a replicated Transform-only entity carried on the deck; a remote pawn would be rebased onto the drawn mover and hide the offset.

| Link | Non-zero corrections / snapshots (each mover) | Ticks mean / max | cm or rad max | Pawn non-trivial reconciles | Host held / yield / trims | Lead mean / max (ticks) | Host depth mean / max | Enemy-on-lift offset mean / max (cm) | AC 1 violations |
|---|---|---|---|---|---|---|---|---|---|
| zero delay | 53 / 301 | 1.00 / 1.00 | 1 cm, 0.01 rad | 1 | 1 / 0 / 0 | 2.23 / 3 | 1.22 / 2 | 6.41 / 8.19 | 104 of 106 |
| light_link (32 ms) | 37 / 301 | 1.00 / 1.00 | 1 cm, 0.01 rad | 0 | 0 / 0 / 0 | 4.24 / 5 | 1.29 / 2 | 7.69 / 9.59 | 74 of 74 |
| mandated (45 + 0..60 ms, 5 % loss) | 42 / 259 | 1.05 / 3.00 | 3 cm, 0.03 rad | 6 (max 4 cm) | 1 / 0 / 0 | 7.62 / 9 | 2.32 / 5 | 12.28 / 14.58 | 82 of 82 |

The AC 1 pre-change half holds: almost every non-zero correction comes with no host hold or trim.
### Post-change (task 8, AC 33 and AC 1 post-change half), 2026-12-05

Same report, same seeds, lead control on.

| Link | Non-zero corrections / snapshots (each mover) | Ticks mean / max | cm or rad max | Pawn non-trivial reconciles | Host held / yield / trims | Lead mean / max (ticks) | Host depth mean / max | Enemy-on-lift offset mean / max (cm) | AC 1 violations |
|---|---|---|---|---|---|---|---|---|---|
| zero delay | 2 / 301 | 1.50 / 2.00 | 2 cm, 0.02 rad | 1 (1 cm) | 1 / 0 / 0 | 4.26 / 6 | 3.25 / 5 | 11.60 / 13.52 | 0 of 2 |
| light_link (32 ms) | 1 / 301 | 7.00 / 7.00 | 7 cm, 0.07 rad | 0 | 0 / 0 / 0 | 6.21 / 8 | 3.25 / 5 | 15.82 / 18.31 | 0 of 0 |
| mandated | 1 / 259 | 12.00 / 12.00 | 12 cm, 0.12 rad | 5 (max 4 cm) | 0 / 0 / 0 | 11.37 / 14 | 6.03 / 10 | 25.58 / 28.14 | 0 of 0 |

- **AC 1 post-change half holds:** every non-zero correction on the zero-delay link matches a host hold; on light and mandated the single correction is the entry's first-ack re-time, which the window starts on.
- **Host input depth rose:** +2.03 ticks mean at zero delay and light link, +3.71 mandated. That is input delay the host now plays out on purpose: the adaptive target follows p99 − min arrival lateness, which frame jitter alone puts at 2–3 ticks at zero delay. Options seen: keep it (holds stay rare, AC 20); lower the statistic to p95; or floor-bias the target at zero delay. The owner decides.
- **Enemy-on-lift stand-in offset roughly doubled** (6.4 → 11.6 cm at zero delay, 12.3 → 25.6 cm mandated). Movers now present at the predicted tick while a Transform-only remote stays at the render tick; this is the brief's non-goal gap, wider by the lead. A remote rider on a replicated deck stays placed (AC 19).

### Post-review (jitter baseline fix and host cursor confirmation), 2026-12-05

Same report, same seeds. Review found the target's statistic read back the controller's own drift (Delegated answers, jitter statistic); with the one-second baseline:

| Link | Non-zero corrections / snapshots (each mover) | Ticks mean / max | cm or rad max | Pawn non-trivial reconciles | Host held / yield / trims | Lead mean / max (ticks) | Host depth mean / max | Enemy-on-lift offset mean / max (cm) | AC 1 violations |
|---|---|---|---|---|---|---|---|---|---|
| zero delay | 2 / 301 | 1.50 / 2 | 2 cm, 0.02 rad | 1 (1 cm) | 1 / 0 / 0 | 2.88 / 4 | 1.88 / 3 | 10.21 / 11.68 | 0 of 2 |
| light_link (32 ms) | 1 / 301 | 7 / 7 | 7 cm, 0.07 rad | 0 | 0 / 0 / 0 | 4.77 / 6 | 1.82 / 3 | 14.38 / 16.06 | 0 of 0 |
| mandated | 1 / 259 | 12 / 12 | 12 cm, 0.12 rad | 5 (max 4 cm) | 0 / 0 / 0 | 8.95 / 10 | 3.63 / 6 | 23.15 / 25.58 | 0 of 0 |

- **Host depth** is now +0.66 / +0.53 / +1.31 ticks over pre-change (was +2.03 / +1.96 / +3.71). The remainder is real frame-quantization jitter (J = 2 at zero delay, 4 mandated, measured at forced scale 1), so the host-depth question above mostly closes; p95 or a floor bias remain options.
- **Lift stand-in offset** fell slightly with the lead (11.6 → 10.2 cm zero delay, 25.6 → 23.2 cm mandated); still the non-goal gap.