# E10 enemy death lifecycle plan of record

mode: resumable
status: landed
read at: d7d4fe907

## Corrections

- The brief expected the separate `updateState` move to land first. The core export is present in the TypeScript SDK, the Luau prelude and the sim parity tests on this base.
- The legacy movement-only descriptor requirement is enforced in `scripting-core/src/data_descriptors/life_states.rs`; `postretro/src/startup/life_state_validation.rs` validates reaction references. Extend descriptor parsing and staged validation at their sources.
- `coop--remote-presentation-timeline` is in `done/`. Current netcode has a separate splash-flight march and presentation path. Check both that path's direct contact classification and `apply_valid_hit_record` against the shared shot rule, with the existing world LOS and projectile timing contracts.
- The host's player tuning currently sends the entire mod-wide name table. Project only player-declared names into the payload with explicit shared IDs, preserving replay and display lookups when an NPC-only name shifts a player ID. The per-entity record carries the resolved rays-pass bit. The current wire version is 44 and EnvironmentVolumes is v2.
- The local brief claim is commit `3763bc401`, on `codex/e10-enemy-death-lifecycle` in the isolated worktree. Automatic approval review declined the direct push to the shared default branch. `origin/main` was verified at `d7d4fe907` before the claim. The isolated build can proceed after plan approval.

## Delegated answers

- **Event drain.** Capture the state name and tags at entry. Drain entries in order after each host tick and its remote HIT flush, using a separate pass beside player events. Dispatch entries captured by a frame-end script drain the next gameplay frame. Give each event its own reaction dispatch so a store increment can observe its predecessor. Mirror the order in the headless driver.
- **Settlement and retention.** Extend the host's shared death sweep to produce NPC settlement IDs and maintain bounded, level-owned corpse age. Feed those IDs into the existing progress tracker at the tick boundary. Classify a frame-end removal from the body's last state, retaining necessary removal credit for existing consumers. The progress tracker already deduplicates per placement. Keep the stateless revive refusal at the immediate and deferred impact health landings and the common grant chokepoint.
- **Ordering and hit rules.** Capture the order when a body becomes dead, including a stateless zero crossing. The sweep decides membership, so a round trip within one sweep interval preserves the age of a corpse already counted. Use the current NPC perception sample for both sweeps and fall back to oldest when a sample is absent. Use the existing inert removal flag to drop an eviction from local casts immediately. Separate AI eligibility, shot contact, splash and timed-removal immunity.
- **Run order and disk.** Use this worktree's dedicated target with `CARGO_INCREMENTAL=0`. At planning, the filesystem had about 21 GiB available. That supports a limited build with monitoring. A full cold workspace test build needs more headroom under the development guide. Check capacity before preflight and preserve the other checkout's caches.
- **Performance proof.** Parameterize the horde fixture over candidate corpse budgets. Hold live wave size, inputs and renderer settings constant, capture a same-build baseline, and record frame time and the AI tick separately. Size the default and maximum body count from the observed cost. Give the selected workload's measured costs the required 25% timing margin. Treat this manual result as a landing gate.

## AC-to-proof

Numbers follow the checkboxes in [Acceptance](index.md#acceptance) in order. Run variants in the named harness at the public boundary listed here. Confirm every test filter selects tests.

| AC | Proof | Status |
|---|---|---|
| 1 | Sim impact → entry → shared store thin slice; two NPCs, same-state writes, manifest/setupLevel registration and unload | Passed the `setupLevel` thin slice and app manifest dispatch and level event unload. |
| 2 | Sim entry trace for down/alive in one tick and a second down after revive | Passed the ordered `down`, `alive`, `down` trace. |
| 3 | Map placement and repeated spawner fire use the same initial-state probe, including a same-state write | Passed the placed and repeatedly spawned initial-state and entry suppression checks. |
| 4 | Fixed-tick deferred queue trace at 3 s, with a matched health landing and a gib variant | Passed the deferred queue trace and the authored dummy, zombie and shotgun scenarios after correcting the delay key. |
| 5 | Impact snapshot trace across alive/down/dead and binder log capture for unknown and globally known names | Passed the pre-effect snapshot, known-unavailable state and unknown-name bind diagnostics. |
| 6 | Staged reload and queued-name landing with IDs reordered and a removed name warning | Passed the reordered-ID landing and removed-name warning. |
| 7 | Staged reload test for kept/removed names, same-state no-op and body-profile changes in both directions, including age and progress | Passed a staged commit through the next sweeps, including retained credit, defaulting a removed state, and the new body's age. |
| 8 | Down → corpse with pending revive, with and without eviction before the scheduled landings | Passed both outcomes, including the second death's lack of duplicate progress. |
| 9 | Deferred state and despawn at equal and unequal delays, in both orderings; count, membership and warning assertions | Passed the equal-delay orderings and earlier-despawn case, including progress membership and the diagnostic. |
| 10 | Headless and app drain coverage for entry-time tag matching after same-frame removal and next-frame dispatch, with a progress assertion | Passed the app drain, removal, entry-time tag, next-frame dispatch and level event unload assertions. The sim probe exercises the shared drain/removal components. |
| 11 | JS/Luau manifest and descriptor parity, whole-value precedence, brainless exclusion, default-only bind and 255-name limit | Passed parser parity, name limit, table precedence, brainless exclusion and the default-only impact policy bind. |
| 12 | Living zero-HP fixture and full-HP body on a mover, including rejected state writes and AI, steering, carry and blocking assertions | Passed AI quiescence and lift carry with zero-HP living and full-HP down/corpse profiles, plus state-write and crush checks. |
| 13 | JS/Luau descriptor and manifest validation matrix for role, profile keys, rejoin and initial state | Passed parser tests for both runtime profiles and the mod-wide name limit |
| 14 | Restart/unload lifecycle with a queued revival and counted corpse; no warnings/events and empty age/queued state | Passed the app unload and restart teardown, including three body states, the silent entry drain and the replacement load request. |
| 15 | Sweep/removal matrix for deferred down, revivable breakable wreckage, delayed breakable removal, lingering wreckage and player exclusion | Passed deferred down and revival, breakable healing, removal-only wreckage credit and player exclusion. |
| 16 | Despawn ordering matrix across rows and within one row, immediate/deferred-zero distinction and previously counted bodies; log capture by fresh descriptor | Passed both drains and the ordered, undeclared, previously credited and stateless removal cases with warning assertions. |
| 17 | Full-HP corpse entered and healed in sim; separate AI, hitscan, projectile, splash and budget assertions | Passed settlement, heal-without-revival, budget, targeting eligibility and projectile/splash checks. |
| 18 | In-tick and frame-end above-zero corpse-entry gibs with progress, entry, slot and warning assertions | Passed both drains, both immediate orderings and zero budget occupancy. |
| 19 | Cancelled corpse entry with authored count vs progress, plus last stand in killing hit, later pellet and deferred-zero frame-end paths | All four scenarios passed with authored Luau policies, including a real blast followed by a pellet. |
| 20 | Refusal matrix for deferred and immediate setHealth and source/reaction/trigger grants, with live and pre-sweep positive controls | Passed the immediate and three-second refusals, all grant paths and the live/pre-sweep recovery controls. |
| 21 | Progress timing for corpses, zombie frags, re-kills and stateless removal variants; teleporter closet gate in JS and Luau with log capture | Passed both runtimes' closet gates, sim death settlement and removal cases, and conditioned post-tick progress. |
| 22 | Combat demo placement and policy harness loads real descriptors/scripts, advances revive ticks, and checks both warnings; source gate for positive setHealth in both runtimes; dev placement inventory | Passed the authored three-second dummy and zombie recoveries and all dev placement/source checks. |
| 23 | Reward trace with different downer/fragger, initial overkill, and non-reviving NPC control | Passed separate 5 and 15 XP recipients, the initial overkill and the single 10 XP reward. |
| 24 | Real local pellet sequence across the down-to-frag boundary, asserting awards, ordered entries and cleared deferred writes | Passed both awards from one shell, ordered entries and cancellation of the deferred revive. |
| 25 | Sim budget eviction with prior corpses and same-sweep ties, including projectile zeroing before pellet state entry | Passed the age and eviction matrix plus real projectile and pellet landings in one fixed tick. |
| 26 | Real NPC perception fixture for mixed visibility, all visible, missing id 51, no pawn and out-of-cell pawns | Passed the real perception/fallback matrix. |
| 27 | Three fixed ticks followed by one frame-end removal, with ray and age-order assertions between ticks | Passed the three-sweep, immediate ray and single removal assertions. |
| 28 | Full budget plus a gib, auditing progress and the existing corpses | Passed alongside the exempt boss control. |
| 29 | Age-order test for corpse-to-corpse, unswept living round trip and swept return | Passed all three age variants. |
| 30 | Live age-order length vs counted membership after gib, timed removal, revival and eviction | Passed the age-order accounting assertions. |
| 31 | Level placement and repeated spawner fires with exempt, unset and zero values; separate spawner addressing tags | Passed placed and repeated-spawn exemption and eviction at two slots and at zero. |
| 32 | Progress gate whose final member is an exempt placed boss | Passed final-member progress and exemption from the count. |
| 33 | FGD source gate for both approved classes, exact values and absence on other classes | Passed the FGD source check |
| 34 | prl-build invalid-value test and separately injected malformatted PRL placement through runtime spawn/load | Passed compiler rejection and the runtime malformed-placement check |
| 35 | Descriptor reload fixture checks a placed corpse, existing spawned corpse and a later spawner firing | Passed the actual staged commit and level-owned spawner refresh, including newer shot behavior and all three exemptions. |
| 36 | Manifest/map precedence, zero, ceiling and one warning, defaults, v2 decode, and lowering/raising/reloading budgets under a map override | Passed the fixed-tick matrix and the production level install, including original digest, unload and v2 header fallback. |
| 37 | Hit producer matrix over down, zero-HP living-state NPC and stateless timed corpse; overkill pellet and AI refusal | Passed all producer checks, including the local pellet policies and a gib during timed removal. |
| 38 | Projectile/splash wreckage controls, queued-despawn immunity and stateless zero-HP NPC contrast | Passed the real projectile and splash producer matrix with impact policy probes. |
| 39 | Shot/splash/crush rule matrix including default, authored switches, queued-removal corpses and a live queued-removal control | Projectile, splash, crush and timed-removal eligibility passed, with local and replicated ray probes for the corpse profiles. |
| 40 | Client loopback shots through pass and into stop/down, with stop tested during timed removal | Passed client casts and validated host hit/dispatch for pass, stop, timed stop and down. |
| 41 | App loopback hits applied in the post-tick flush at budget zero, comparing stateful and stateless targets against local hits | Passed host progress and same-frame removal for both targets, consistent with the local sweep. |
| 42 | Wire baseline, ack/no-delta and reload-only metadata delta, through a loopback client cast | Passed the late-join, stationary metadata delta and ack checks alongside the reload remap test |
| 43 | Loopback delayed declarations across both rule changes, asserting no policy on a refused hit | Passed both directions in the stale-HIT harness |
| 44 | Host entry count and connected-client dispatch observation in loopback, with shared store replication | Passed one host entry, no independent client entry and one shared kill on both peers. |
| 45 | Late-join baseline count against capped and exempt host corpse sets | Passed the late peer baseline at budget two with two additional exempt bodies. |
| 46 | Digest invariance and admission with differing mod budgets and NPC state declarations, including defaults | Passed digest invariance and UDP participation when each peer differs independently in one of the three host-only declarations. |
| 47 | Automated horde trace across many waves, checking shared entry count, peak corpse count and registry high-water mark | Passed the 384-death integration run |
| 48 | Dev fixture with minted waves.kills identity; compile/evaluate and compare the lowered TypeScript and Luau surfaces | Passed horde fixture parity and SDK builder parity |
| 49 | Manual single-player horde run with visible/unperceived bodies, exemptions, zombie revive/frag XP, rocket splash gib and clear casts | Accepted in the owner's overall playtest sign-off. |
| 50 | Manual dev placement-map inventory, play each to its last kill and check both diagnostics | Accepted in the owner's overall playtest sign-off. |
| 51 | Manual two-player co-op at 150 ms, observing eviction parity, client casts and second player's XP | Owner verified player one's down credit and player two's finishing credit. Conditioned loopback coverage is recorded in rows 40–46. |
| 52 | Manual horde benchmark at the selected cap with pinned fixture, inputs, machine, worker count, cache mode, baseline and cleanup. Measure frame and AI tick costs. | Passed the rendered benchmark, selected 8/16, and verified a peak of 16 settled corpses in a separate windowed run. |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Thin slice in sim: declare one NPC table, enter a corpse state by impact, dispatch an entry that updates a store, and evict the older body at budget 1 | Integrating executor | — | Passed focused integration test |
| 2 | Complete both scripting surfaces, manifest/level composition, spawn and reload validation, ordered deferred states, discrete dispatch and lifecycle resets | Integrating executor | 1 | Passed runtime parity, staged reload, app dispatch and restart. |
| 3 | Settle progress in the shared sweep and removal path, enforce stateless revive refusal, and integrate budget aging, perception and level lifetime | Integrating executor | 1, 2 | Passed budget, ordering, grants, removal, last stand and three-second refusal. |
| 4 | Wire map/mod budget, versioned PRL and placement/spawner exemption, including hot reload and SDK FGD | Integrating executor | 2, 3 | Passed compiler, FGD, legacy install and staged spawner checks. |
| 5 | Integrate local hit rules and AI/mover gates, then wire metadata and loopback authority, presentation and admission tests | Integrating executor | 2, 3 | Passed producer and mover checks, verified co-op HIT and entry replication, capped late join and digest admission. |
| 6 | Migrate dev policies, add story and horde fixture coverage, generate SDK types, write recipes, and measure the horde budget | Integrating executor | 4, 5 | Horde scale, authored rewards and SDK snapshots passed. Rendered timings and the live roster verified the selected 8/16 limits. |
| 7 | Review-readiness checks, review panel and focused fixes, one preflight, and record proof and the manual runbook | Integrating executor and review panel | 6 | Review, formatting and Clippy passed. Focused reruns resolved every failure from the workspace run, including the two windowed telemetry tests. |

## Implementation checkpoint

Work is isolated on `codex/e10-enemy-death-lifecycle`. Approval is commit `e2d234457`. The core integration smoke test `npc_life_state_impact_fires_each_entry_and_evicts_the_oldest_corpse` passed. The same sim test binary passed all five `npc_lifecycle::tests` cases and both `keep_corpse` filters. Engine tests type-checked before the final tick-progress and crush edits. Dev source and placement guards passed all three Python tests. Script probes verified dev XP amounts and the ordered co-op and teleporter lifecycle writes. This is focused evidence; the final AC result matrix remains open.

Runtime foundations, authoring APIs, versioned map/wire data, and the dev horde fixture are in the worktree. The horde fixture has TypeScript/Luau twins, a minted `waves.kills` key, an automated 384-death integration test, and a map README for repeatable timing. The implementation includes immediate host-tick progress dispatch and separates queued-removal immunity from NPC body hit rules. The 48/128 budget constants remain benchmark candidates.

Resume by checking the generator log at `/private/tmp/postretro-e10-types.log` and rebuilding generated SDK copies and full typedef snapshots if needed. Run the horde integration test, focused scripting-core and app runtime checks, net/netcode loopbacks and level-format/compiler tests, then map all proofs. Finish the automated scenarios whose current proofs cover only part of an acceptance item. Run the pinned horde benchmark and remaining manual checks, then the review panel and final preflight per the workflow's ordering. Disk was about 41 GiB free at this checkpoint.

### Follow-up checkpoint

The 384-death horde test passed using the patched dev descriptors. The test caught missing idle-brain graph fields and a Luau method-call mismatch. The TypeScript/Luau declaration test, the net rays-pass filter and all three dev placement/source tests passed. Both generated SDK declaration files and their full snapshots have been refreshed. A separate initial body-profile parser test failed because its dummy graph omitted the required animation; the test fixture is corrected and awaits a rerun.

Staged reload now refreshes explicit NPC life-state tables on resolved spawners while preserving their level-owned spawn count and exemption, and promotion of retained presentation descriptors refreshes the lowered default state table. Budget, reload, XP and conditioned-loopback tests have been added and need current Cargo results.

Check `/private/tmp/postretro-e10-verification/results` and the per-check logs for the first focused pass. Run `/private/tmp/postretro-e10-verification/run-next-checks.zsh` from this worktree for the new focused tests after the first dev-profile batch releases its lock. Use a local-socket-enabled rerun if loopback bind is denied. The profiling build logs to `profiling-build.log` in the same directory. After that build, `prepare-benchmark.py` prepares the three budget variants and a common fixed camera route; use the fixture README for actual timing runs. Avoid building during timing. Disk was 26 GiB free at this checkpoint. The budget values, full automated proof, review/preflight and manual performance measurements remain open.

### Benchmark attempt

The profiling engine built and all three budgets baked successfully with the same no-cache bake options and `RAYON_NUM_THREADS=4`. The budget-zero control launched on macOS 26.7.3, MacBookPro16,1, AMD Radeon Pro 5300M/Metal, in a window with vsync off and a 66-second fixed-pose route. The renderer opened its window, but playback reached the 30-second stall timeout before its first frame. The report contains zero timed frames. This yields no frame-time or AI-time measurement. The temporary maps, compiled variants and benchmark-specific settings were removed. Logs, the aborted report and preparation scripts are in `/private/tmp/postretro-e10-verification`.

The manual benchmark needs a visible game window on an awake display. The display reported power state 0 on the subsequent check. The fixture README includes the procedure for capturing `sim_ai` alongside frame timings. The corpse count candidates remain provisional. The engine's fixed-tick dispatch build failure from moving the progress vector before observer publication is resolved by taking that field in place, confirmed by the profiling build.

### Focused runtime follow-up

All nine corpse-budget tests passed, including the staged metadata reload after correcting its authored idle animation. The projectile and splash matrix, spawner refresh, and both full SDK snapshots passed. The authored combat test caught an SDK lowering bug that made a deferred state write immediate. The TypeScript builder and Luau twin now emit the `afterMs` argument consumed by the impact binder. The authored combat tests and lowering parity will rerun against that fix. The snapshot and source-grant probes also now pass typed impact IR constants to their fixture policies. A frame-end app entry test and a co-op hitscan target matrix cover the remaining dispatch seams.

The crusher matrix passed and the updated engine test targets type-checked. Formatting passed for the runtime and SDK updates. Logs in `/private/tmp/postretro-e10-verification` retain earlier failures and their reruns separately.

The app test passed for a frame-end kill with tags changed after entry, removal before dispatch, and unload. Both loopback tests initially hit the sandbox's localhost bind restriction. With localhost access, they exposed that the CPU fixture skipped the map's environment install and therefore used the engine budget. The fixture now calls the production environment install. Both loopback cases need a rebuild and a local-socket rerun. The direct legacy budget install and digest invariance tests passed.

After correcting the delay key, all 24 lifecycle tests, all three authored combat tests and both full SDK snapshots passed. The standalone SDK builder parity rerun is queued. Telemetry CPU timing windows now supply the documented timing procedure without polling the running renderer during measurement.

The horde rerun and the cold-baked teleporter closet tests passed with the revised SDK in both runtimes. For the next automated step, rebuild the engine binary tests with `cargo test --offline -p postretro-engine --bin postretro-engine --no-run`, then run its `e10_` cases with localhost access. Check `scripting-current.log` and `hit-authority.log` for the latest focused results. The last disk check showed 18 GiB available. The manual horde benchmark, review panel and preflight are still pending.

### Integrated acceptance follow-up

The latest sim proof covers staged reload through corpse aging, the three body profiles on a lift, death cancellation and last stand, a real projectile and shotgun landing in one tick, and map and spawner exemption through eviction. The timing probe for refused stateless recovery now runs the same health latch and retention sweeps as the fixed tick. The app unload/restart, capped late-join and compatibility admission tests passed. The post-tick loopback host assertions passed. Its conditioned fixture now uses the production slot identity inputs on both peers, including the dev ledger's minted `waves.kills` key. Rerun the full `e10_` group after this fixture change. Disk had 40 GiB available.

All 41 conditioned app tests passed after the fixture began passing both peers' committed store identity. The updated restart teardown and three-way compatibility admission tests also passed. The sim and touched-crate readiness reruns are in `npc-proof-fixed.log` and `readiness.log`.

The final readiness rerun passed all 31 lifecycle tests and type-checked the twelve touched Rust crates. The fixed-tick hits, lift ride and placement/spawner checks passed separately. Formatting passed. The display still reported power state 0.

### Review panel progress

Review the branch against `d7d4fe907`. Readiness also passed with `observability,dev-tools` enabled.

| Scope | Review status |
|---|---|
| NPC lifecycle and impact dispatch | Correctness, adversarial and hygiene lenses finished. Reload proof passed for positive-health credit reset and depleted stateless credit retention. Headless dispatch now follows slot accumulators, and the timer start/reset regression passed with `observability`. |
| Hit producers and network authority | Correctness, protocol and hygiene lenses finished. Local and remote hit rules, wire metadata, acknowledged changes, sparse player names and compatibility gates traced cleanly. Corrected the splash contact comment. Network documentation drift is recorded for landing. |
| Data descriptors and SDK | Both lenses finished. Restored raw `after_ms` and retained the public `afterMs` option in TypeScript and Luau. Corrected manifest and SDK health guidance. All 33 lifecycle tests, 3 authored combat tests, 2 snapshots and 4 scripting-core parity and descriptor tests passed. |
| Map compiler, spawner and dev content | The production trace and hygiene review found no action items. Verified v1/v2/v3 compatibility, budget precedence and malformed input, placement/spawner exemption, staged descriptor refresh, dev rewards and horde inputs. All three Python source gates passed. |
| Focused test additions | Proof audit complete. Verified budget and staged reload, authored entry ordering, actual damage producers and 32-wave scripted spawning through settlement and removal. Rendered timing is separate. |
| Cross-slice seams | Both traces completed without additional findings. Verified descriptor reload through live and cached spawner state and replicated rays-pass changes. Verified host tick and delayed-HIT settlement through frame-end removals, co-op replication and headless output. |

Corrected the stale in-code comments on impact producers, health writes, sweeps and final classification. Reconcile the durable entity, scripting and mover documentation at the planned landing step. The hygiene lens noted allocation and sorting work in each retention sweep. The rendered horde measurement remains the performance proof for that cost.

The network documentation refresh at landing should also record wire 45, snapshot 28 and tuning epoch 19 with explicit sparse player-name IDs. The existing splash march still validates path and detonation under the original timing contract. The new current-body rule gates its direct target, while the host selects splash receivers independently.

## Preflight and remaining playtests

Formatting and default-profile Clippy with warnings denied passed. The full offline workspace run recorded 18,958 passes, 11 failures and 169 ignored tests. Both windowed telemetry tests passed on the same workspace binaries after the macOS display was unlocked. The section 58 lightmap and section 59 probe-depth checks passed on focused reruns with `RUST_LOG=info`, which emits the cache-hit diagnostics they assert.

Both co-op and loading fixtures passed after updating their E10 assertions. The co-op fixture checks the ordered death clip, corpse state and four-second removal, and aims the pistol cast using the authored hitbox. The horde uses the shared plain loading screen until it has a map-specific capture. The two live UDP handshake checks passed at wire 45, including refusal of the immediately preceding wire version in both directions.

The generated impact surface assertion now pins the new target state builder and read. The status presentation harness installs the manifest's state vocabulary and stores before binding combat policies. All three status tests and the impact surface assertion passed. The 33 NPC lifecycle tests and three authored combat tests also passed on the rebuilt sim binary.

The five mover hash pins now reflect EnvironmentVolumes v3. The E10 base compiler already differed from the previous pins. A comparison covering 25 cold, warm and corrupt-cache builds at one or four workers matched the base whole-file digest when section 52 was restored to v2 and the container offsets were recomputed. Both mover golden tests passed with the new pins.

Read the [horde runbook](../../../../content/dev/maps/e10-enemy-death-horde.README.md) for the single-player and timing routes. For co-op, substitute the horde map in the [host and join commands](../../../../content/dev/maps/coop-presentation-test.README.md) and set `POSTRETRO_NET_LAG=75` on the joining peer for roughly 150 ms round-trip. Play each dev map with enemies to its last kill and check the host log for undeclared-death and stateless-revive warnings.

### Rendered horde measurement

On December 5, 2026, all five variants ran to the end of the same 66-second fixed-pose route with the pawn at its start and no input. The route repeats `pose -3.81 2.54 -3.048 0 -0.42` for 3,961 samples at 60 Hz, with wall-clock pacing and zero hold frames. The tagged spawner scheduled 32 waves of 12 NPCs, two seconds apart with a one-second live interval. Only the map budget varied. The engine was `7b07081d4` in the `profiling` profile with `dev-tools`, debug assertions and vsync off, `RAYON_NUM_THREADS=4`, and `POSTRETRO_CPU_TIMING=1`. The machine was a MacBookPro16,1 on x86-64 macOS 26.7.3 with an AMD Radeon Pro 5300M (Metal), a 2560×1440 window surface and a 1280×720 scene at 100° horizontal FOV. Each map used a cold `--no-cache` bake and the same streaming settings. The display was awake and the isolated profile had its first-run accessibility panel dismissed before timing.

Frame percentiles use the unmarked intervals from route seconds 30–60. AI averages divide the sum of `sim_ai` time by the number of fixed ticks in full telemetry windows within seconds 28–64. The 120-frame windows span different portions of this post-warmup period as the renderer slows. The table records the actual timing coverage.

| Budget | Frames | Fixed ticks | Frame p50 (ms) | Frame p99 (ms) | AI (ms per fixed tick) | AI coverage (s) |
|---|---:|---:|---:|---:|---:|---|
| 0, control | 370 | 1,799 | 78.12 | 120.03 | 0.0983 | 28.64–57.78 |
| 8 | 269 | 1,802 | 111.21 | 141.21 | 0.1013 | 38.35–51.63 |
| 16 | 223 | 1,796 | 134.19 | 163.45 | 0.1048 | 28.30–60.50 |
| 48 | 169 | 1,798 | 179.91 | 207.84 | 0.1186 | 34.82–56.14 |
| 128 | 137 | 1,761 | 214.78 | 377.43 | 0.1504 | 37.56–63.31 |

Select eight as the default and sixteen as the ceiling. Eight matches the horde map's normal setting. Sixteen can retain a full 12-NPC wave and leaves room for four earlier bodies. The 48 and 128 candidates raised frame p99 by 73% and 214% over the first zero-corpse control. The higher values from the two pre-reboot sixteen-corpse runs plus 25% yielded historical thresholds of 205.81 ms frame p99 and 0.1310 ms of AI per fixed tick. The post-reboot reference below replaces these thresholds.

### Low-enemy and repeated controls

The quiet run used the same `7b07081d4` executable and route with three placed enemies, zero retained corpses and automatic waves off. It recorded 456 frames and 1,800 ticks in seconds 30–60, at 65.99 ms median and 86.89 ms p99. Its median surface-acquisition wait was 60.68 ms and AI averaged 0.0320 ms per tick.

The repeated zero-corpse wave control recorded 361 frames and 1,799 ticks. Its median was 80.08 ms compared with 78.12 ms on the first run, and p99 rose from 120.03 to 153.55 ms. The six slowest frames in the repeat were clustered around seconds 36–39. These samples show a tail spike and similar typical frame times. They include no GPU clock record or post-reboot reference, so the cause of the spike and any pre-existing GPU throttling remain undetermined.

The repeated sixteen-corpse run recorded 221 frames and 1,794 ticks, at 135.43 ms median and 164.65 ms p99. AI averaged 0.1036 ms per fixed tick over seconds 28.51–60.91. Frame p99 differed by 1.20 ms and AI by 0.0012 ms per tick from the first run at sixteen.

After setting the engine limits, a separate untimed `observe-live` run sampled the active wave entities 168 times. It saw at most 12 live NPCs and 16 settled corpses, with 152 samples at the cap. Up to 12 fresh zero-HP wave members could also appear between frame-end damage and their next death sweep. Their `death_handled` flag stayed clear until settlement. This distinction explains the higher raw zero-HP count and follows the brief's fixed-tick settlement rule.

With the selected limits compiled in, the sim unit suite passed 2,306 tests with four ignored. The separate authored horde integration test passed its 384-death and registry-bound assertions. Formatting and the diff check passed.

The temporary maps, baked PRLs and isolated benchmark profile were removed. The timings and roster results above preserve the pre-reboot evidence recorded in local scratch space.

### Post-reboot reference

The owner observed high frame times on a small map and recovered a refresh-limited frame time on the same map after reboot. The horde rerun used the retained `7b07081d4` profiling executable, SHA-256 `089d3b9abb422ccf5505e94293c107bf8af9eec3fccea87be8746cbf4af5371e`. Playback headers show `d3e9fcc30` because the recorder reads the checkout's HEAD when it launches. The same camera pose, map geometry, route length, settings, display extents, input, bake mode and worker count were used. The quiet control again ran three placed enemies with automatic waves off.

| Case | Frames | Fixed ticks | Frame p50 (ms) | Frame p99 (ms) | AI (ms per fixed tick) | AI coverage (s) |
|---|---:|---:|---:|---:|---:|---|
| Three enemies, no waves | 2,679 | 1,800 | 8.33 | 46.10 | 0.0456 | 28.04–63.19 |
| 0, control | 2,360 | 1,800 | 10.29 | 36.21 | 0.1230 | 29.34–63.06 |
| 8 | 1,787 | 1,800 | 16.68 | 34.82 | 0.1281 | 28.62–62.94 |
| 16 | 1,417 | 1,799 | 17.34 | 40.41 | 0.1319 | 29.95–62.98 |
| 48 | 1,080 | 1,801 | 32.69 | 46.25 | 0.1393 | 30.71–60.71 |
| 128 | 819 | 1,800 | 33.95 | 55.06 | 0.1836 | 29.54–60.26 |
| 0, control repeated | 2,275 | 1,801 | 10.65 | 43.24 | 0.1191 | 29.52–62.91 |
| 16, repeated | 1,418 | 1,800 | 18.53 | 42.15 | 0.1302 | 29.88–62.83 |

Median frame time on the quiet control fell from 65.99 ms to 8.33 ms. Median surface-acquisition wait fell from 60.68 ms to 4.50 ms. The zero-corpse wave control stayed near 10 ms median before and after the candidate runs. Median frame intervals at eight and sixteen were about half those at forty-eight and 128. Keep the eight-corpse default and sixteen-corpse ceiling.

The higher p99 and AI values from the two post-reboot sixteen-corpse runs, plus 25%, set this fixture's reference thresholds at **52.69 ms frame p99** and **0.1648 ms of AI per fixed tick**. The temporary maps, baked PRLs and benchmark profile were removed. The tables preserve the measured results from the local playback and telemetry captures.

### Owner acceptance

The owner reported that the playtest performed as expected and approved landing. They downed an enemy as player one, finished it as player two and saw the right player credited for each action. The landed limits are eight by default and sixteen at the ceiling.

Integration with `origin/main` at `48b5cf942` preserved the presentation-correction registry and the NPC lifecycle registry. Formatting, the engine check with `dev-tools,observability,observe-live`, and all 30 focused lifecycle tests passed on the combined tree.
