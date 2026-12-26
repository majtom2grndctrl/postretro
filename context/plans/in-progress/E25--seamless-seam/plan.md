# E25--seamless-seam — plan of record

mode: resumable
status: approved
read at: 1a7097f87; what `see-through-surfaces` changed re-read at 9382b5952

**Checkpoint 2 is the current work**, in one pull request into `main`. Branch `e25-seam-windows`. Checkpoint 1 landed in PR #784; its record is below, under *Checkpoint 1*. Checkpoints 3 and 4 extend this file later, each with its own approval and pull request.

Every source symbol checkpoint 2's Decisions and Path cite was re-read at 1a7097f87. No Decision premise is false. One Acceptance row changed meaning during the build, on the owner's ruling of 2026-12-25: lightmap resizes hold (row 6). The owner approved this plan and how three passages read (*Confirmed readings*).

## Scope
- **Builds:** seam windows (PRL id 63), generated and authored prefetch regions, resizes of the SH, lightmap and mask pools, the fit guard, the Build Summary's window lines and the stress seam pair.
- **Not here:** prefetch targeting, the measured distance and the blind check (3); the swap, the capped stepper, the wait and D8 conversion (4). No production code loads beside a level yet, so the test-only beside verb holds B, and tests supply B's matching seam and whose eyes are where.
- **What a player sees change:** nothing. `seamless` seams still cross as classic, and pools grow as before.
- **What an author sees change:** the `level_seam_prefetch` brush, new build errors and warnings, and window lines in the Build Summary.
- **Foundation (owner, 2026-12-24):** this work builds on `see-through-surfaces` (PR #792), its SH probe lookup fix included. The owner accepted merging it here before it reached `main`; #792 has since landed (a6925cc9b) and `main` is merged in. The task order did not change for it.
- After landing, the brief stays in `in-progress/` and U3 stays unticked.

## Confirmed readings
Approved by the owner with this plan, 2026-12-24. Each keeps its rule's meaning. R2's is now written into the rule itself (`ip-recheck.md`, `rendering_pipeline.md` §4).

1. **R2, "copies whole records byte for byte".** An SH sparse row stores where its tiles sit as absolute addresses. When a shrink moves a row, its tiles and light list copy byte for byte, and its address table is rewritten. That table is read as the map entry R2 already lets repoint, and it repoints only once the tiles are in place.
2. **Wire format, id 63's SH figures.** The brief gives their units, not how a reader finds the count of leads and families. The record holds id 49's bound tail in its existing layout, which carries its own counts, so one codec serves both. The loader refuses a record whose leads or families differ from id 49's.
3. **P7, "no install lands in the old pool once it is swapped out".** A batch asked for before the swap can land after it. It writes both pools, nothing samples the old one, and the old one drops only after that batch lands. The pin is read as: no install lands *only* in the old pool. This is SH's case; a lightmap resize holds, so no batch spans its swap.

## Corrections
- "Warns as today's net does" → growth during play logs no warning; the "outgrew" lines sit on the synchronous path only capture and tests take. The warning is new, logged where a growth is granted, once per ask (P74).
- "A growth after a jam already reuses the last size, and a waiting growth can too" → true of the lightmap after a jam only. SH holds its plan while an old generation drops, which serves a waiting growth. The lightmap needs a new state, sized and not begun, that returns the seats it planned past the live layers.
- "The growth's waiters stay counted misses under the 24-frame ceiling" → the lightmap ceiling counts held drains only (`note_hold`). A guarded growth's wait gets its own count under the same ceiling.
- "A step's transient peak is its family's old and new pools" → true of planned steps. One need growth can cover the lightmap and mask pools together, so the guard projects every pool a change creates.
- "`HubGraph::within_distances`" → it is on `Neighbors`, which stops at 32 m. Regions use `HubGraph::settle_from`, which has no cap.
- "Map an authored brush to cells as `teleport_routes.rs` does" → that code is private, needs cell hulls that never reach packing, and sits behind a cache whose key ignores seams. The brush-to-cell test moves to a shared function, run in its own step before packing.
- "Hold that allocation until it fits" → one geometry job builds the SH, lightmap, mask and probe pools with the world mesh, and `finish` fails if it arrives first. Both are parked in the build, before they queue, and the main thread releases them in order. The upload thread stays free, because A's shrink needs it to make B's room.
- A lightmap and mask block's addresses share one table entry, so either pool's shrink needs a second table covering both.
- A planar mirror's cells are mandatory in both the lightmap and SH paths today. P38 needs a new optional class for cells only a mirror shows, used while A is at window size.
- "Drive it with the walk harness" → the harness never turns on sliced growth, so today's walks show no growth hold. It learns that first, and its growth figures move.
- `done/spatial-residency--lightmap-bounded-pool`'s sizing keeps a 96 MiB floor, and SH takes every family whole once its dense pool reaches the whole map. On a small map a window is then no smaller than the full pool, and the shrink is no step at all.

## Delegated answers
- **SH shrink: clear the tail, then copy.** Growth's copy needs every address equal in both pools, and dense addresses live in one shared table. So a shrink first empties the slots past the new size inside the live pool: placement is capped, undemanded residents there are evicted, and demanded ones copy down and recompose before their words repoint. Then today's growth copy runs into the smaller pool. The clearing creates nothing and can stop at any drain (P46, P49). Evicting and re-reading instead was rejected: it darkens surfaces A still needs.
- **SH words of one node change together.** The SH probe lookup fix on the `see-through-surfaces` branch makes the shader read a merged node through its first valid word. A move that repoints part of a node before a draw would sample the wrong slot, so a node's words repoint in one write or are zeroed first. A test moves nodes live and checks it.
- **A guarded growth in the pool model.** Today's hold keeps the seats a growth plans past the live layers, so it cannot wait. While a level is held beside, the model sizes a growth apart, as `GrowthHold::WhilePlanning` does, waits unheld for the arbiter, then holds from its start to its swap. Alone, a level keeps `ThroughSwap` as it is. A growth open when the other level arrives finishes as it began.
- **A shrink's evictions are bounded.** A landed layout leaves some band blocks out. They leave at a fixed number a drain, under the hold, before the first copy.
- **A pair waiting for a swap** is set aside and charged nothing against the install cap, as a held pair is today.
- **Planning a shrink again** waits on its own gate, which lifts only when demanded texels fall. Today's repack gate also lifts on any eviction.
- **The guard's reading** is the ledger's running total (`held_bytes`), projected from sizing code, not rows. Lightmap generations are relabelled retiring at their swap, as SH's are, so "an old pool has left" needs no level id while one resize runs at a time. A released level has left once its set holds no bytes and its build has ended.
- **Where the policy lives.** A pure function of the held bundle, eye cells and window records, run just before the streaming step; checkpoint 3 only feeds it. The arbiter that grants one change at a time sits in the renderer beside the frame's streaming spend, since both levels' drains pass there. A refusal returns in the drain's outcome, and the app releases B at the next poll.
- **P75 on a spent clock.** Where B's drain is skipped, a resize-only entry lands and asks for its next slice, and nothing else.
- **P75's step on the stream thread, under R4.** The first build raised all of B's queued requests while A waited, which reprioritised B's demand. Now the awaited step's own requests go before A's, and with them only the requests of their lane that the step must follow, because its copies read what those write. Some of these are B's installs, bounded by its in-hand caps: 32 MiB or one oversized cluster for SH, four placed batches for the lightmap. This is read as the order a resize depends on, not a ranking of demand. The bound is read from source; the delay to A is not measured. For the owner to confirm at landing.
- **A failed load at the seam a level was entered by** (P26 beside P101). The level stays at its window size until the local eye leaves that region. Its pools were made that size and never shrunk for the failed load, so P101's regrow has nothing to undo.
- **Shared sizing.** SH's headroom, layer shape and whole-family rule move into `level-format`, beside the lightmap's, so the build and the runtime price from one source. Whole-load pricing goes there too, where the CLI can call it on a built `.prl`.
- **Generated distance:** provisional. The rule's speed times 4.1 s: the slowest load total measured on the 5300M (1.9 s) plus the slowest settle beside a level (2.2 s). Checkpoint 3 measures it.
- **Author docs:** `docs/level-seams.md` describes `level_seam_prefetch` and the window lines as reserved, as it does `mode` `seamless`.

## AC-to-proof

"GPU" tests run here with `POSTRETRO_REQUIRE_GPU=1`. Rows count within *Seam window and fit guard*.

| AC | Row (short) | Proof | Status |
|---|---|---|---|
| 1 | Stress pair fits window-sized; one step at a time; measured peak within projection; routine tests on a small pair (P9, P32, P48, P54) | policy and GPU tests on the small pair against a test-set target, with a per-step peak read; the stress pair on demand, `#[ignore]` | partly open: "swaps", and P48's and P54's waits, 4 |
| 2 | Regrow on leaving the region; leaving the window fires no warning; failed supersede regrows (P31, P36, P41, P46, P49, P101) | one policy test per pin, driven through the real drains; log capture | achievable; P36's activation, 4 |
| 3 | A mirror past window size draws misses, grows nothing (P38) | App test on the planar fixture with A shrunk | achievable |
| 4 | B regrows after the swap or a D8 commit (P26) | beside verb's commit of a window-sized B, then the eye leaves its region | partly open: the swap and D8, 4 |
| 5 | Resizes charge no installs, keep per-drain counts, never overlap (P6–P9, P23, P76) | counts read per drain; ledger read per step; compose during a copy read back on the GPU | partly open: P76's swap and D8, 4 |
| 6 | The level holds while a lightmap or mask pool changes size, and holds nothing while one waits (P103–P108) | model property tests; GPU read-back of every resident block after the swap; walk harness figures reported | achievable; restated on the owner's ruling of 2026-12-25 |
| 7 | A family that does not stream never resizes (P27) | guard and policy tests on such a map | achievable |
| 8 | Release by window, by eye cell, clipped eye holds (P16, P42, P98) | policy tests with scripted eye cells | partly open: an open wait, P16, 4; region entry starting a prefetch, 3 |
| 9 | A refusal never fails the seam; a need releases B with one warning (P17, P29, P30, P52, P56, P57, P67, P74, P75) | guard tests per pin, log capture | partly open: re-dispatch, 3; P17's and P57's waits, P29, P56 and the swap, 4 |
| 10 | A client keeps B while the host needs growth (P14, P51) | policy test with two eyes; warning on and off by the eye's cell | partly open: the client's activation, 4 |
| 11 | Allocation waits for retiring pools (P18, P22) | release, then a new beside load, reading the ledger at its allocation | partly open: the return seam and the blind hold, 4 |
| 12 | A remote-only prefetch leaves A whole (P37, P45) | policy test, then the local eye enters | partly open: a real remote dispatch, 3 |
| 13 | Build Summary bytes, share and warning; bytes never below the runtime's (P53) | compiler tests on both sides of the threshold; one test compares printed bytes with what the runtime allocates in each role | achievable |
| 14 | Generated and authored regions; build errors and warnings | compiler tests, one per clause | achievable |
| 15 | No record crosses classic with one warning; loader refusals; one seam-cell list | loader tests per refusal; a crossing test with and without the section | partly open: the blind check and spawn order reading the list, 3 and 4 |
| 16 | One side `seamless` crosses classic, no pool, no shrink (P97) | beside load whose matching seam has no record; no pool rows appear | partly open: the activation's own warning, 3 |
| Load 1, rest | A's residency matches a run with no prefetch, a mirror past its window aside (P38) | as row 3 | closes |
| Load 2, rest | B's resize keeps moving when A waits on it (P75) | test clock with A's budget spent | closes |

## Tasks

In order on the feature branch, one commit or more each, this file updated in the same commit. The Path names one thing to build first, the lightmap shrink in the wgpu-free model, so it comes straight after the splits. Every builder gets the brief, `research.md`, the routed docs, its rows and pins in full, and R1–R4 word for word, and does one self-review and fix round. The executor integrates, runs Cargo and commits.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Baselines from this branch's starting engine on freshly baked maps: 73 pictures, and the walk harness on `stress-pool-compaction`. Needs the Mac free | measurement agent | — | done at a282689ed: 20 maps baked fresh; 73 pictures, two runs byte-identical; the walk reads 90 late block-frames outside the stream wait and 293 holds, longest 14 drains, the same at five price scales. This walk does not model sliced growth yet (Task 5) |
| 2 | Splits with no behaviour change, each its own commit: `level_build.rs` (1,366), `sh_streaming/growth.rs` (795), `memory/src/ledger.rs` (867), `pack.rs` (854) | builder | 1 | done: four commits, moves only, checked by comparing every line. The largest file left is 476 lines. Memory 48, renderer 2,051 and pack 162 tests pass |
| 3 | Lightmap model: unheld growth with both pools written, the sized-and-waiting state, the size-change guard against repacks (P67, P74, P103, P104, P106, P108) | builder | 2 | done: `sized_growth.rs`, `second_writes.rs`, `swap_wait.rs`; one test per pin and 512 random cases under each hold. The renderer still passes today's hold (`GrowthHold::ThroughSwap`) until Task 6. A growth needs no slice skip for P104, since its slices read the live pool in order at equal addresses; the shrink will. Found and fixed apart: a compaction that seated one plane of a two-plane mask block crashed |
| 4 | Lightmap model: the shrink. Second allocator and slots, packing into a smaller pool, the demand gate, aborts (P105, P107) | builder | 3 | done: `resize.rs` (the ask), `shrink_layout.rs`, `shrink.rs`, `shrink_copy.rs`, `next_generation.rs`; 30 new tests, and random sequences of shrink, regrow, growth and repack that check who owns every texel in both pools. Landing a layout evicts every left-out band block in one drain, unbounded: Task 5 measures it |
| 5 | Walk harness learns sliced growth, a region switch, and a shrink-and-regrow walk. **Report late block-frames before any GPU work on the shrink** | builder | 4 | done: letting installs go on was not clearly better by the rule set before the runs, so the owner ruled that a resize holds (2026-12-25) |
| 6 | Lightmap model: a growth sized apart, waiting unheld, then held to its swap (P67, P74, P106); a shrink's evictions bounded a drain. Renderer: the guarded growth's wait count. A level alone behaves as before | builder | 3, 5 | done: `GrowthHold::OnceBegun`, `permit_growth`, `SHRINK_EVICTIONS_PER_DRAIN` (128); on `Renderer`, `hold_lightmap_growth` and `permit_lightmap_growth`. The longest, count and past-ceiling count of unheld growth waits are in the window event; a planned resize's hold past the ceiling is counted apart and not warned of. Tests: `held_resize_tests`, `unheld_growth_proptests`, `stream/tests/growth_wait.rs`, `hold_tests`. A level alone plans the same 120,000 random drains as before, and the release walk repeats the baseline: 90 late, 293 holds. render-cpu 1324, level-loader 465, renderer 2079 passed and the one known failure; engine 3852 on default features (its one failure, a telemetry sample, fixed and its tests rerun), 4217 with dev-tools, capture and observability; both `telemetry_run` tests timed out at 30 s, as they do with the display asleep, and are owed a rerun. 34 of 34 deliberate breaks caught. Nothing in play calls the new hold until Task 14, which must permit growth before going back to `ThroughSwap` |
| 7 | Lightmap renderer, all under the hold: shrink job, second block table and its swap, full-bound size kept for the regrow; GPU read-back | builder | 4, 6 | done: `lightmap_streaming/resize.rs` holds the asks, permits, step figures and ends; textures and block table swap as one generation, and groups 4 and 6 rebind together. Also fixed: putting pools back to their first generation (`restore_first_generation`) left asked, open or retiring resizes standing, in SH as well, and `reload_while_a_generation_retires_…` raced the GPU. Tests: `resize_texels`, `resize_rebind`, `resize_ends`, `resize_restore`, `resize_random` (6 seeds of 60 drains) and `pool_resize_restore_tests`. 19 of 19 deliberate breaks caught, two after a test was added. On Rust 1.101: level-format 1009, level-loader 466, render-cpu 1325, renderer 2230 passed with the one shared-cost failure fixed apart; engine 3896, and 4330 with dev-tools, capture and observability; both `telemetry_run` tests pass when rerun alone. For Task 14: `DoesNotFit` and `Abandoned` leave the ask standing, one growth permit starts both pools' sized growths, and a level that plans inside its drain never starts a shrink |
| 8 | SH sizing and whole-load pricing move into `level-format`; the renderer and the Build Summary call them. Pool sizes unchanged, pinned by test | builder | 2 | done: old and new sizing agree on the 9 pinned bounds and 11,000 random ones |
| 9 | SH shrink and planned regrow: capped placement, clearing the tail, the copy down, the node-word rule and its live-move test, warnings where a growth is granted (P6–P9, P23) | builder | 8 | done: `ask_sh_pool_resize`, `permit_sh_pool_resize` and `permit_sh_pool_growth` on `Renderer`, with the pool's step, its held bytes and how the resize ended. SH installs go on while a pool resizes. `sh_streaming` 452 tests pass; 38 of 38 deliberate breaks caught. Merged tree on Rust 1.101: the workspace suite had three failures, the shared-cost figure corrected in Task 11's row and both `telemetry_run` timeouts. `reload_while_a_generation_retires_…` failed once before the merge and in none of 10 runs alone; Task 7 makes it deterministic. One drain moves a whole node: in release, about 0.06 ms for scale 1, 0.15 ms for scale 2 and 0.9 ms for scale 3, against a 0.6 ms drain budget. Left as is: normal bakes stop at scale 1 (`sh_density/base_levels.rs`), and none of the 20 baseline maps holds a larger node. Raising that cap to 3 would need the move spread over drains |
| 10 | Id 63: codec, registry, loader and its refusals. Compiler: brushes to cells, regions, windows and their bounds, `level_seam_prefetch` with its errors, FGD, editor gates | builder | 8 | done: two maps with no seamless seam compile byte for byte as before; level compiler 4,201 tests pass |
| 11 | Build Summary window lines, share and warning; author docs | builder | 10 | done: the two maps share 605 MiB, which leaves each side 721.5 MiB; `main`'s UI text shadow atlas took 8 MiB of what was 597 and 725.5. Row 13's shrink-role comparison lands with Tasks 7 and 9 |
| 12 | Ledger answers, retiring lightmap rows, per-step peak read. B's geometry job parked until released; cancelling a parked build frees everything | builder | 2 | done: memory 51 and renderer 2,076 tests pass, and the engine's suite three ways; 22 of 23 deliberate breaks caught, the last a redundant guard. Also fixed: a lightmap that stopped streaming mid-growth kept the half-made generation until the level ended |
| 13 | Fit guard and arbiter in the renderer, need growth first, P75's entry, shared zeroing bound; the need that releases B with one warning | builder | 7, 9, 12 | done: `render-cpu`'s `fit_guard` decides from bytes and causes alone; the renderer's `fit_guard` weighs, permits and releases. Nothing in production calls it until 14a. Tests: render-cpu 1335, renderer 2262, level-loader 466, memory 52, engine 3897, and 4331 with `dev-tools,capture,observability`; clippy clean. 58 deliberate breaks: 56 caught, one led to dead code removed, one cannot arise. Review found one fault, fixed: B's whole queue rose with the step A waits on (see *Delegated answers*, P75 under R4). Two unreliable tests also fixed: Task 7's staging count outran the GPU, and a guarded-load test deleted its own level file. Behaviour to know: B's first pools also wait until its build is wholly queued; a change let start that has not begun loses its turn after 8 weighings, or at once if A needs a growth; a shrink of B's that waits on optional clusters steps aside. Not covered: B's price holds a provisional 4 MiB for small buffers, leaves out growth of the shared shadow cache and counts models shared with A twice; a streamed B at window size is priced by the same code but not measured; the frame cost of weighing is not measured (17); nothing has run in the engine or on real maps |
| 14a | Resize policy: eye membership, A's moves, B's allocation at window size and growth, release with one warning, a need raising the window size; the guard called in each frame's order | builder | 10, 13 | done: `postretro/src/seam_pools/` holds a pure policy (`policy.rs`), turns that take one family at a time (`turns.rs`), and the frame's step, which also calls the guard. `SetBuild::ThroughSeam` reads the level's window as it is assembled, sizes its first pools from it and prices the load; only the test-only beside verb uses it. `at_window_size` is 14b's hook; `set_crossing` takes checkpoint 4's wait and swap. Fixed on the way: an SH resize the pools already met never ended while the guard refused resizes. Tests: level-compiler 475, level-format 1013, level-loader 466, render-cpu 1336, renderer 2265, memory 52, engine 3952, and 4386 with `dev-tools,capture,observability`; clippy clean. `telemetry_run` timed out in the full run and in 2 of 23 repeats; launched in turn, 120 times each, this engine and the one from before checkpoint 2 both hung in the same minute and at no other time, so the Mac stalls windowed starts and the change does not. About 70 deliberate breaks; those that survived led to dead code removed or a new test, but for one still uncaught: SH asked before a replaced lightmap pool has left, which matters only with nothing guarded. Not covered: no app test resizes real SH pools or streams both families, which 15's pair is to cover, that break included; P31, P36 and P41 assert no warning but not the counted misses (16); P53, P57 and D8 commits have no test here; nothing has run in the engine or on real maps |
| 14b | The mirror's optional class: cells only a planar mirror shows, while the level is at window size (P38) | builder | 14a | done: optional from the first shrink's ask, not its landing, until every family is whole again or an unbegun ask is taken back; an entered level starts in it. `DrainClass::Mirror` ranks behind mandatory work and ahead of what serves no pixel. The lightmap pool knows it as a band pair with lead 0, which no baked band has; SH gets `TargetClass::Mirror`, with one try a horizon at making room. P38 excuses only misses past window size, so a mirror's cell may take the place of band, seam-warm and hysteresis residents, never of a mandatory or drawn one, nor another mirror cell's. Its misses are `mirror_misses`, apart from the rest, in the log line, window events, debug tab and reducer. Tests: render-cpu 1346, renderer 2265, level-loader 466, telemetry 35, engine 3987, and 4440 with `dev-tools,capture,observability` (the engine's two counts now include its integration tests); clippy clean. 24 deliberate breaks, all caught, two of them only after a new test. An unreliable check of 14a's fixed: a change's peak passed its bound by up to two 16 KiB buffers under load. Each offscreen capture makes two, and the ledger still counts the last frame's until the GPU is done; forcing that timing gave the same excess, so the bound now allows two frames' captures. Not covered: no test reaches the one line of `render_prep.rs` that passes the switch in the windowed frame; SH is proved at the controller alone, because the App fixture's SH has one cluster (15's pair to cover) |
| 15 | Small seamless fixture pair for routine tests, and the stress pair from the map generator. Pilot the generator small first | builder | 11, 14b | |
| 16 | Row sweep: every row and pin above has its own named test, each shown to fail with its production code broken | builder that wrote none of 13, 14a or 14b | 15 | |
| 17 | Pictures against Task 1. Then, on a quiet Mac: each resize step's frames, the longest lightmap hold, the two-level peak on the stress pair, a held level's cost at window size | measurement agent | 16 | |
| 18 | `/preflight`, then the review panel and fix loop | executor | 17 | |
| 19 | `context/lib` text for what is now built, this file's results, push and pull request, on "land the plane" | executor | 18 | |

**The gate at Task 5.** The shrink is the one mechanism nothing has proved. Task 5 walks the same route three ways: no resize, a shrink and regrow with installs held as growth holds today, and the same unheld. If unheld is not clearly better than held, the work stops there and the owner sees the figures before the GPU half is built. Tasks 8, 10, 11 and 12 do not depend on it.

**The gate's result (2026-12-25).** Late block-frames are outside the stream wait, on the far-point route. Held keeps today's hold to the swap; unheld is Task 3 and 4's model. Hypotheses, logs and scripts: `target/baseline-cp2/walk-gate/`.

| Walk | Pool sizing | No resize | Held | Unheld |
|---|---|---|---|---|
| Small map, 16 m lead, 6 regions | as shipped, less the 96 MiB floor | 0 | 0, 0, 0, 0, 1, 66 | the same six |
| Small map, 16 m lead, 12 regions | tighter: no margin | 0 each | 680 summed | 675 summed: 5 better, 2 ties, 5 worse |
| Small map, no lead, 6 regions chosen first | tighter: no margin | 21 | median 516 | median 508.5: 4 better, 2 worse |
| Small map, no lead, all 12 regions | tighter: no margin | 21 each | 8,991 summed | 6,273 summed: 9 better, 3 worse |
| Hallway, 16 m lead, 1 region | as shipped, less the floor | 11 | 10 | 10 |
| Hallway, longest pause, drains | as above | 5 | 28; 42 when creating a pool takes 10 frames | 5; 5 |
| A game project's map, 16 m lead, 6 regions, at 8 and at 15 m/s | as shipped, less the floor | 0 | 0 in all | 0 in all |
| The same, no lead | as shipped, less the floor | 0 | 0 in five, 2 to 3 in one | the same six |
| The same, longest pause at 16 m, drains | as above | 0 | 15 to 16; 29 when creating a pool takes 10 frames | 3 to 6; 3 |

- With the floor, no window on the small map would shrink. The walks move at 8 m/s, below the 11 to 15 m/s of sustained play.
- Held's pause grows with the pool and with creation time; unheld's does not.
- The game project's map (run at the owner's request) also misses the rule: every pair ties at both speeds. Its worst cell needs 3 of the whole map's 7 lightmap layers, so a window still holds what the camera needs. The 96 MiB floor alone would stop every shrink there.
- The walk runs two drains a frame where the engine runs one, so a pause lasts about twice as many frames in play. That favours held.
- Landing a shrink's layout takes about 0.6 µs a left-out block, 279 µs at worst (485 blocks). It needs a per-drain bound whichever way the gate goes.

## Risks
- **Deadlock to design out:** B's allocation waits for room that A's shrink makes on the upload thread. Nothing of B's may wait inside a job on that thread.
- **A long hold on a huge level.** The longest measured is 42 drains, about 0.7 s at 60 fps, or 10 m of the 16 m lead at 15 m/s; a slower graphics card takes longer. Task 17 measures it. The remedy is modelled and tested: `GrowthHold::WhilePlanning`, whose renderer half is not built.
- **Kept without a runtime caller.** That mode, its second writes and swap waits stay in the pool model for this remedy, used by tests and the walk harness. Task 18's review weighs whether they earn their place.
- **The stress pair may not shrink.** Pool sizes already come from a level's single worst cell, so a window is smaller only when that cell is far from the seam. Each map needs its dense area well away from the door. Two full hallway-sized levels come to about 3,410 MiB, shadows counted once.
- **Slot moves and compose.** A moved SH slot recomposes before it is sampled; P23 and the node-word test cover it.

## Overlap with open work
Read on 2026-12-24; recheck before Tasks 2, 10 and 18, merging `origin/main` each time.

| Work | Touches |
|---|---|
| PR #783, scripted run capture | `session/level_streaming/`, `sh_streaming/drain.rs`, `frame_loop/mod.rs`. The biggest overlap |
| PR #782, blocking volumes; PR #785, map groups | Section registry (ids 66, 67), `pack.rs`, `section_plan.rs`, the loader. #785 keeps seam names unique in the whole map, so `level_seam_prefetch`'s `seam` key looks map-wide |
| PRs #781 and #786 | `postretro.fgd` |
| `living-sky` | Built beside this work, on `see-through-surfaces` alone. Adds section 65 and a sky-image term to whole-load pricing (Task 8), and warns from the compiler's list of a seam's own cells (Task 10), not from id 63 |
| `portal-area-cut-retirement` | More portals, so distances, regions and windows can change: bake the stress pair after it lands |
| `see-through-surfaces` (#792) | The foundation (Scope), merged here. It took section id 64 and left 63 reserved, and added id 64's row to `pack.rs`, `section_plan.rs` and the loader. No claim this plan rests on changed |

## Working notes
- **Numbers.** Hallway route peak 1,949 MiB: SH 636, shadows 488, lightmap 471, materials 128, staging 116. campaign-test about 1.1 to 1.2 GiB. Streaming has 4 ms of CPU a frame for both levels. Per-drain counts: 256 blocks for a repack, 2 layers for a growth, 256 slots for an SH slice, 8 MiB of SH zeroing a job.
- **Baselines:** `target/baseline-cp2/` holds the starting engine, compiler, walk tests, frozen content tree, `bake.sh` and `walk/`. A bake with no cache takes hours for the hallway at its default 1 m probes, so keep `.build-caches`.
- **Pictures:** `target/baseline-cp2/captures/run.sh <engine> <tree> <out>`, then `compare.sh <A> <B>`; the "before" is `captures/run1`. The engine needs `--features capture`. Never trust a PRL already on disk.
- **The baseline no longer fits the merged tree.** `main` raised the KinematicGeometry and TriggerVolumes versions, so at least seven of the 20 baseline maps no longer load, and its own changes since may alter pictures. Task 17 compares against `main` as last merged, both sides freshly baked.
- **`main` merged after Task 14b** (`dad04ed3d`, nine pull requests, #781 and #786 among them). A software graphics adapter may now be granted less than the engine's 2 GiB storage binding; hardware figures still come from `ShPoolLimits::ENGINE`. The new first-person arm models reach the load price through the model sweep. The whole workspace, the engine's feature build and clippy pass, but for one test of `main`'s: `an_install_a_demotion_and_a_rejoin_end_the_owners_action` failed in both full runs and passes alone. Its replaced client ran on the real clock, where a slow run shifts the seeded packet loss. It now keeps the fixture's clock: with 30 copies running at once, 120 of 120 runs pass, against 76 of 120 and then 0 of 120 before.
- **Engine tests run three ways:** default, `--features dev-tools`, `--features capture,observability`; always `--no-fail-fast`.
- **Known failures that are not this work's:** `ui_md_states_the_change_gated_text_contract`, on `main` too since the UI text briefs added planned text to `ui.md` §5; `forced_missing_lightmap_block_…` and `kinematic_receiver_behind_the_static_door_darkens_with_tiles` (ignored capture tests); two in `test_gen_stress_map.py`; two `model_glow` lints under clippy `--all-targets`; `playback_ring_times_marked_drain_and_frame_encoders_on_the_gpu`; `telemetry_run` when the display sleeps, and now and then with it awake.
- **Not tested in checkpoint 1:** two-machine co-op, and Windows.
- **Contract text to update at landing:** `rendering_pipeline.md` §4 (Seam windows, growth and hold) and §12 (Gating); `build_pipeline.md` (`level_seam`, `level_seam_prefetch`, id 63, seam compile checks); `boot_sequence.md` §9; `entity_model.md` §7e.
- **Where things are,** read at 1a7097f87:
  - *SH* (`crates/renderer/src/render/sh_streaming/`): `Phase` and the unheld `Creating { requested: false }` wait in `growth.rs`, where the arbiter's permit goes; the copy in `gpu/growth/spread.rs`, `slice_job.rs`, `swap.rs`; sizing in `pool_size.rs` and `gpu/atlas_shape.rs`. A shrink breaks `growth_plan`, `grown_for_slots` and `clamped_sparse_capacity`, which only go up, and `holds_whole_map`, which must read false while one is open. Words move through `record_word_changes` and `promote_records`. wgpu refuses same-buffer copies, so sparse moves need a scratch buffer.
  - *Lightmap model* (`crates/render-cpu/src/lightmap_pool/policy/`): the hold is `level_held` in `spread.rs`; growth starts in `begin_growth` (`growth_spread.rs`) and `land_chain`. Planning lends the pools to the worker, and a write then panics, so planning must hold. `pack_target` in `compaction.rs` takes the live layer count today and needs a target. A growth's planned layers count at once, so placement must stay within the live ones until the swap.
  - *Lightmap renderer* (`crates/renderer/src/lighting/lightmap/stream/`): `growth.rs`, `landing.rs` (`swap_generation`), `planning.rs`. The block table binds at group 6 in two places and is never rebound today. `LightmapGrowth::units` underflows for a shrink, which must zero every new layer.
  - *B's build:* `submit_geometry` (`level_load/coordinator.rs`) to `BuildShared` in `level_build.rs`, where the parking goes. `cancel_beside_level_load` releases B and logs nothing.
  - *Two loads:* `run_beside_streaming_step` (`session/level_streaming/beside.rs`); shared spend in `render-cpu/src/streaming_ledger.rs`; the policy's inputs reach `run_streaming_step` (`frame_loop/streaming_step.rs`).
  - *Eyes:* `locate_cell` always returns a cell, solid and exterior included, and nothing keeps the last good one. `pawn_eye_position` gives any pawn's eye on the host.
  - *Compiler:* `touched_cells` and `brush_hull` in `cell_residency_bake/teleport_routes.rs`; the two bounds in `pack/sh_mandatory_bound.rs` and `pack/lightmap_pool_bound.rs`, each taking its camera cells as input and both counting pinned clusters; `section_registry.rs` has a test that id 63 is unknown. The lightmap bound of a union is packed afresh, since packing is not monotone.
- **For Tasks 6 to 14, from the model:** `full_layers` is a pool's first size, which for a level loaded beside another is its window, so the policy passes the whole-map size to a regrow itself. A planned regrow must not set off the "pool grew" warning. Keep plan jobs in request order, and keep the old generation until every batch asked for before the swap has landed.
- **Whole-load prices:** campaign-test holds at least 272 MiB outside its window pools, 184 MiB of it animated lightmap data. A level's streaming staging pools (up to 64 MiB each) are in no price: Task 17 measures what they hold.
- **For checkpoints 3 and 4:** an uncapped swap costs 47 ms on the seam pair and 144 ms on the campaign pair, against 16.7, and the first compose is much of it. B's last frame before ready takes 28 to 30 ms of GPU, untraced. The horde and docked-platform pairs come with 4; the airlock and bent-hallway pairs open 3.
- **Disk:** 24 GB free at planning; below 15 GB, only caches and this worktree's old test objects go.

---

# Checkpoint 1 (landed: PR #784, merge 1a7097f87)

approved; read at: caf2a1aa1

**This plan covers checkpoint 1 only**, in one pull request into `main`. Branch `e25-seam-settle-before-commit`. Checkpoints 2 to 4 each extend this file and get their own approval and pull request.

Every source symbol the Decisions and Path of checkpoint 1 cite was re-read at caf2a1aa1. No Decision premise is false. No Acceptance row needs restatement. Between the brief's read (983985bd3) and here, the headless-run work changed the install files only in comments, one widened visibility and one re-export; the brief's Path claims about them hold.

## Owner rulings
- **Approval (2026-12-22).** Plan approved, with one change: players see no loading bar. A bar in developer and SDK builds helps design and development, so the two separate.
  - The engine's fallback loading screen loses its bar and keeps the logo.
  - Developer and SDK engines draw an engine-owned bar over whichever loading tree shows, so a game's own tree needs none. The gate is `any(debug_assertions, feature = "dev-tools")`; a player payload's release engine has neither.
  - `loading.progress` stays, and stays bindable: a game that wants a player-facing bar can still author one. The dev content's trees drop theirs.
  - The progress counter, the settle share and the frame that decides the commit do not change. No Decision or Acceptance row changes.

## What a player sees change
- **The commit's pause moves to the end of the load.** Today it falls part-way through. After this it comes last and that frame draws the level. Over a still loading screen the pause does not show; an animated one stops for it. Its length is measured before and after (Task 14). In a developer build the bar is already full when it comes.
- **A mover closed at spawn now blocks an arrival.** Today no arrival check at install sees a mover, because mover poses are published only by a tick, so a classic seam crossing can land a player inside a closed door. The brief's Decision resolves with movers at spawn state, so that player now falls back to a player start, with today's warning.

## Scope and landing
- Not here: window resizes, PRL id 63, prefetch, the blind check, the swap, the fit guard, the stepper's cap.
- After this lands, the brief stays in `in-progress/` and U3 stays unticked in `roadmap.md`: three checkpoints remain. This replaces the skill's "move to done" step. `status` returns to `proposed` when checkpoint 2 is planned.
- Landing updates `boot_sequence.md` §1, §3, §4, §9, `rendering_pipeline.md` §4 and `networking.md` §Slot lifecycle for what checkpoint 1 built. What later checkpoints build stays marked not built.

## Corrections
Source facts the brief or `research.md` states differently, and how the build plans around each.

- "The SH term of `Session::settle_report` … before commit it reads installed, with its sampleable words landed, instead" → the controller's `Sampleable` already means that the renderer's promotion landed (`sh_streaming/outcome.rs`). The renderer promotes an unpublished set's settle clusters on landing, and the settle report keeps its test. Same meaning, no new state.
- "Settling is post-commit, so the drains reach B once it publishes" → a lightmap drain that finds no published set answers `NotStreaming`, which declines lightmap streaming for the whole level (`apply_lightmap_drain`). No interim commit may run a bundle's lightmap drain against the published set.
- "`install_prepared` retires the previous SH session first" (`research.md` §1) → it retires every session and the issuer. Per-load state removes that path.
- "A's drains all run before B's" → A's SH drain runs inside `render_frame_indirect`, after its lightmap and probe drains and just before the surface acquire. It moves out, ahead of the frame call, for every caller, capture included. The mover depth-tile write that shares its wrapper stays once a frame.
- "A drain of B's whose fixed work no longer fits its share does not run", "B takes no unit" → both are new. `FrameBudget` always gives a pass its first unit, and SH's budget never drops below its base. The skip is decided before B's batch is handed over: a batch refused late counts as a rollback, and eight in a row decline the resource (P68).
- "one read issuer" → routes are keyed by resource alone, the queue's capacity is fixed at spawn, one cancel flag stops the whole thread, and a failed delivery ends it. The engine-owned issuer keys routes by load, retires one load's routes on its own thread with no join, and never coalesces or orders by offset across two files.
- "`start_reads` … thread join" → the frame thread never joins; a new level's reads wait until the old threads have finished. With one issuer that wait goes, in the loading-screen order too.
- "one read issuer" keeps its meaning, on two threads that take turns. One thread cannot meet P24: an OS read cannot be cancelled, so a retired load's blocked read would hold up the other load. The second thread idles unless that happens. One queue, one order, and one read at a time otherwise.
- "Streaming reads `script_time`" → true, and during Settling that clock stands at 0. On a running clock, SH's timed re-ask after a whole-map cap refusal can fire during a settle. The set stays unsettled until it lands, as today. Read failures retry on demand returning, not on time, so the failed-read row is unaffected.
- "`spawn_pose.rs` resolves from … mover colliders" → it passes the colliders with an empty pose table, so movers block nothing at install. One source of spawn-state mover poses serves the pre-commit resolution, the commit's and the host's hints; otherwise P15's warning would fire on every map with a closed door at its arrival.
- "one resolver" for the presented pose → no function computes it today: install's camera step writes `App::camera`. The held pose becomes a value of the load, which a hint can move, and `App::camera` is written at the commit.
- A pawn's eye height and the host's hint already differ for a descriptor whose spawn life state crouches: the hint always uses the standing height. One helper serves the spawn, the hint and the resolver, which corrects the hint.
- `--start-pose`, Continue's saved seam pose and a client's hint are each taken once, and an unknown checkpoint name warns. The pre-commit resolution peeks, and warns nothing the commit will warn.
- "The identity stage sends the relevel" → that stage also publishes the level's parity and identity, which admission, hints and the reveal read. Its net half moves to the host's bundle-ready frame and the commit mints no second life. The rest stays at the commit.
- Relevel at bundle-ready keeps a client held, not refused: participation already requires the host's reveal, which publishes at the commit (`participation_cause`). Same meaning as P88.
- "A cancelled load emits no geometry-install event" → today that event goes out when the bundle is taken, since nothing can cancel it afterwards. It moves to the commit.
- "Resume does not restore it" (*Every entry*, row 12) → the held bundle is never restored. A command-line boot map loads again from the start after a resume, as it does today, because resume re-drives boot to its destination. Same meaning.
- §3's table and `research.md` §1 omit install steps that the stage list must hold: environment volumes and planar candidates, `session_players.begin_level`, the join seed, segment A's resets, spawner resolve, traps and trigger pools, the weapon-mount and zone checks, the seat bind before `levelLoad`, `progress_already_met`, the binding tables built after `levelLoad`, player events, the own pawn's weapon attachment and host registration, playback's hooks, and the clock resets. The full list goes in the stepper's module.
- Host registration ahead of `levelLoad` (Decision, Commit stepper) shifts network ids where `levelLoad` itself spawns something replicated: movers, teleporters and ghost links now number before those spawns, and go ahead of them in a join's baselines. Placements and the own pawn keep theirs, and a level whose `levelLoad` spawns nothing keeps every id. Accepted: ids are per session, never saved or shown to a script, and registration ends before the first snapshot.
- The headless driver runs the world-CPU stages through `install_world_cpu`, guarded by byte-identity tests. It keeps one call that runs every stage at once, over the same list.
- Camera-route playback replaces the held pose during Settling and arms at install. It moves with the settle: a route holds its first pose before the commit, and a route that does not match its level still stops the run before any world frame.

## Delegated answers
- **Commit-edge Line C marks** — `load_dispatch, bundle_ready, commit_checks, settle_hold, commit_frame, first_level_frame`. Beside a running level, `bundle_held` and `running_release` sit before `commit_frame`. `commit_checks` leaves the `commit_frame` group because it runs at bundle-ready. `reveal` retires, since the edge is inside the commit frame. `settle_hold` runs to the start of the commit frame, so the stages still sum to the load.
- **The entry line** keeps its name, `[Settling] entry`, and its fields. "Reveal frame" fields read the commit frame.
- **When the commit runs** — the frame after the settle answers. The deciding frame paints the bar at 1.0; the next redraw drains requests first, then commits and draws. This is today's two-frame shape, and it is what P20 needs.
- **The beside verb's edge** — until checkpoint 4 it applies the loading-screen column. It stays test-only, and its tests name B's settle cells.
- **Commit-frame compose cost, B's settle progress beside A** — measured and reported in Task 14 (the second offscreen only, since no production verb loads beside a level yet).
- **Stepper cap, generated distance, six-face walk cost** — checkpoints 3 and 4.
- **File splits** — `settling.rs`, `lifecycle_world_cpu.rs`, `sh_streaming.rs`, and the streaming step out of `frame_loop/mod.rs`. `session/mod.rs` is not split: this work leaves it shorter, since two streaming fields become one, and three open branches edit it (PR #771, E16's weapon timings, headless release runs on `claude/nice-curie-ti2ezg`).

## AC-to-proof

Rows are numbered within their heading. "Offscreen GPU" tests skip without an adapter; this Mac runs them with `POSTRETRO_REQUIRE_GPU` set.

### Closes in checkpoint 1

| AC | Row (short) | Proof | Status | Result |
|---|---|---|---|---|
| Entry 1 | Five entries each commit after settle or timeout; no tick before; no miss fallback on the first frame | one App test per entry, offscreen GPU, reading tick count and miss counters | achievable as stated | **Pass.** `every_entry_commits_only_once_settled_and_first_draws_no_miss`, `an_entrys_first_frame_draws_every_lightmap_block_and_probe_resident`, `a_set_short_at_the_deadline_times_out_there_and_not_before`. That no tick runs before the commit is pinned by source order, since a redraw needs an event loop |
| Entry 2 | Installed SH with landed words and no compose answers settled | renderer test on an unpublished set; App test that an SH level's entry settles well short of the timeout with no compose run | achievable as stated | **Pass.** `a_settle_cluster_is_sampleable_with_no_compose_and_another_is_not` |
| Entry 3 | A 200 ms held frame adds no tick (P1) | App test with scripted instants | achievable as stated | **Pass.** `a_commit_frame_ticks_nothing_after_a_long_hold_and_a_slow_commit`, `both_interpolation_endpoints_hold_the_presented_pose` |
| Entry 4 | Commit-edge table, one entry line, none when cancelled | one assertion per table row; log capture. Loading-screen column only | partly open: seam-swap column and swap line, checkpoint 4 | **Pass** for the loading-screen column, one test a row; `an_entry_logs_one_settle_line_after_its_commit_frame`, `a_cancelled_hold_logs_no_settle_line`. **Open:** seam-swap column and swap line, checkpoint 4 |
| Entry 5 | World-less frames clear only what no load owns | App test over a Loading frame mid-settle and a Frontend frame | achievable as stated | **Pass.** `a_loading_paint_and_a_frontend_frame_release_no_streaming` |
| Entry 6 | Client settles from its hint; a later hint moves it, timeout unchanged (P3) | in-process host and client pair | achievable as stated | **Pass.** `a_hint_mid_settle_moves_the_settle_set_the_client_enters_on`, `a_hint_mid_settle_leaves_the_timeout_running` |
| Entry 7 | Pre-commit pose over the bundle, blocked arrival, mirror-only block, P15 | App tests on a door fixture and the planar fixture; log capture for one warning | achievable as stated | **Pass.** `a_door_closed_at_spawn_state_blocks_the_arrival_on_both_sources_and_warns_once`, `a_held_frames_mirror_settles_the_rooms_only_it_shows`, `a_commit_that_presents_another_pose_warns_once_naming_both` |
| Entry 8 | No `BootState::Settling`; source pins moved | source test plus the re-pointed pins | achievable as stated | **Pass.** `settling_is_no_boot_state`, `only_a_held_frame_drains_as_settling` (source pins) |
| Entry 9 | Failed read holds to the timeout, then commits and counts | App test with a failing block source and scripted instants | achievable as stated | **Pass.** `a_failed_read_holds_to_the_timeout_then_commits_with_misses` |
| Entry 10 | Commit frame composes and draws its settle set (P21, P25, P69, P80) | offscreen GPU: composed rows read back with a `levelLoad` light change; injected no-surface and compose failure; eviction reuse | partly open: P21's stepper-last-frame half, checkpoint 4 | **Pass** for P25, P69, P80 and P21's loading-screen half: `the_commit_frame_composes_the_light_its_level_load_changed`, `a_failed_first_compose_is_a_miss_until_one_covers_it`. **Open:** P21's stepper-last-frame half, checkpoint 4 |
| Entry 11 | Checks at bundle-ready; relevel and hints then (P44, P88, P91) | in-process pairs, one per pin; a failing check asserts no settle began | achievable as stated | **Pass.** `a_check_that_refuses_a_bundle_fails_its_load_and_touches_nothing_else`, `a_host_names_only_a_bundle_that_passed_its_checks_and_beside_a_running_level_at_the_commit`, and the P44, P88 and P91 tests |
| Entry 12 | Request or suspend cancels a settle (P2, P20) | App tests on each route: set, streaming state, seats, telemetry event | achievable as stated | **Pass.** `a_cancel_on_any_held_frame_or_after_the_decision_commits_nothing`, `every_cancel_of_a_held_bundle_releases_its_set_and_its_streaming`, `telemetry_load_cancelled_while_held_emits_nothing` |
| Load 1 | Shared cap, admission rank, A's reads and decodes first (P77) | issuer and decode-pool model tests; beside-verb test against a run with no second load | partly open: the planar exception past A's window size (P38), checkpoint 2 | **Pass** through the beside verb: `a_settle_beside_a_running_load_drains_to_the_play_budget`, `a_beside_loads_settle_leaves_a_settled_running_loads_residency`. **Open:** P38, checkpoint 2 |
| Load 2 | A's drains first, B's skip and resume, lane rank, shared limits, B's waits (P66, P68, P78, P79) | test-clock tests through the beside verb | partly open: a resize step A waits on (P75), checkpoint 2; a D8 settle lifting the budgets and the door's wait, checkpoint 4 | **Pass** through the beside verb: `a_held_level_streams_on_what_the_running_one_leaves_and_its_commit_keeps_it`, `the_running_levels_gpu_work_comes_out_of_the_frames_one_set_of_counts`, `a_settle_lifts_its_drains_bounds_only_with_no_other_load`. **Open:** P75, checkpoint 2; the D8 clauses, checkpoint 4 |
| Load 3 | One monotonic streaming clock; probe fades (P47, P50, P58) | tests across unload, install and a beside commit | partly open: across a swap and D8 (P47, P58), checkpoint 4 | **Pass** for unload, install and a beside commit: `streaming_time_runs_on_across_an_unload_and_an_install`, `a_landed_probe_fades_only_when_a_frame_already_draws_its_load`. **Open:** swap and D8, checkpoint 4 |
| Load 4 | Releasing one load leaves the other (P24) | beside-verb cancel and commit with reads in flight | achievable as stated; re-run on real prefetch and swap at checkpoints 3 and 4 | **Pass** through the beside verb: `a_beside_load_comes_and_goes_with_the_running_loads_reads_in_flight`, `an_ended_loads_second_route_starts_no_read_while_its_first_retires` (a gap the review found). Re-run at checkpoints 3 and 4 |
| Stepper 1, part | At `levelLoad` every placement is registered; what it spawns registers that frame (P87); a loading-screen commit runs the whole list on one frame | registry, host and sprite state read at the `levelLoad` stage; stage-by-stage run equals the all-at-once run | loading-screen clauses close; the rest, checkpoint 4 | **Pass** for the loading-screen clauses: `stage_by_stage_equals_one_whole_run`, `a_client_sees_what_level_load_spawned_once`. **Open:** the rest, checkpoint 4 |
| Manual 5 | A classic level entry still reads as one | owner, in-engine: boot map, catalog load, restart, menu backdrop, and a co-op relevel if a second machine is at hand | manual; provable here, since every classic entry takes the new path | **Pass** (owner, 2026-12-24): play-tested by hand, nothing looked broken. Which entries were tried, and whether co-op was, is not recorded. What the machine showed before 0.4.0 merged in: 73 of 73 still pictures match the starting build byte for byte, and Task 14's load times |

### Stays open, by checkpoint

| Rows | Closes at |
|---|---|
| *Seam window and fit guard* 1–16; clauses of 1, 4, 8–12 and 16 that need a prefetch target or a swap | 2; those clauses 3 or 4 |
| *Blind check and holds* 1; the walk and compiler-warning clauses of 2 | 3 |
| *Blind check and holds* 3–7; row 2's `levelLoad` warning | 4 |
| *Swap commit* 1, 2 | 4 |
| *Commit stepper* 1 (swap-frame, cap and two-sweep clauses), 2–10. Row 10's "neither does a loading-screen commit" is tested with the warning | 4 |
| *Swap presentation* 1–8. Row 1's "a loading-screen entry resets both level clocks as today" also holds here, under Load 3's tests | 4 |
| Manual 1, 2, 4 | 4 |
| Manual 3. Task 14 reports the Mac's loading-screen commit frame; every other figure needs a swap or a window | 4 |
| Hub AC 13, its "first frame draws settled" half for classic entries | here, by Entry 1 and 10 |
| Hub AC 10–12, 14–21, and the rest of 13 | 2 to 4, with the rows above |

## Tasks

Tasks run in order on the feature branch, one commit or more each, with this file updated in the same commit. The Path names the whole checkpoint as its first slice and nothing thinner, so tasks follow dependency at full scope. Each builder gets the brief, `research.md`, the routed docs, the Acceptance rows and R1–R4 word for word, and does one self-review and fix round. The executor integrates, runs Cargo and commits.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Baseline pictures from the saved starting-commit engine over the baked dev maps, for byte comparison later. Pilot first | measurement agent | — | done: 73 scenes over 19 maps, two runs byte-identical. Baked maps read their level scripts from the live `content/dev/scripts`, so Task 14 first checks those have not changed |
| 1a | Loading bar in developer and SDK builds only (Owner rulings): tests for both sides of the gate, dev trees, `docs/` and `boot_sequence.md` §1 | builder | — | done: `player_build_draws_only_the_chosen_tree_and_a_developer_build_adds_the_bar_on_top` and three more. Also fixed: the fallback drew the logo at 489 px where the splash draws 640, so it shrank at the hand-off (`fallback_loading_tree_draws_the_logo_where_the_splash_does`) |
| 2 | Behaviour-preserving splits (Delegated answers), each its own commit, source-text pins re-pointed | builder | 1a | done in four commits: 3438 engine and 1972 renderer tests listed before and after, same names; state dumps of 12 maps at 60 ticks byte-identical between old and new engines |
| 3 | Renderer drains take a set id. SH's drain leaves the frame call. An unpublished set opens its own stream and growth lanes; the growth nets run on it. Test: its growth's bytes land on its own ledger rows | builder | 2 | done: `level_resource_set/drain_tests.rs` covers each resource on an unpublished set, publish, release with work out, growth on its own ledger rows, and a gone set reading apart from one that does not stream. 73 of 73 pictures match the baseline. Two capture tests that fail do so at the starting commit too: `forced_missing_lightmap_block_…` (fixture lacks id 51, already recorded) and `kinematic_receiver_behind_the_static_door_darkens_with_tiles` (0.141 of its brightness, over its ceiling; not recorded before) |
| 4 | One engine-owned issuer and decode pool that outlive a level: routes keyed by load, retired without a join, a failed delivery ending only its own route, load rank ahead of class and offset, read live | builder | 2 | done: `streaming/load_tests.rs` covers order across loads, a live rank flip, equal requests of two loads, retirement with work in flight (P24) and P77's decodes; `level_streaming/route_tests.rs` one resource's route replaced alone. 73 of 73 pictures match |
| 5 | Streaming state per load: sessions, demand, hints, settle and retirement under one owner per `LevelSetId`; one shared drain and install cap with load rank; each release path drops only its own | builder | 3, 4 | done: one owner on the session holds each load's streaming state by level set; install, promote and release each name one. Engine suite 3456 passed, 0 failed; dev-tools streaming filters 786 passed; headless byte identity 2 passed; clippy (default, dev-tools, capture) clean; 73 of 73 pictures match |
| 6 | Streaming's own clock, advanced on every frame that streams, frozen or world-less frames included. Probe fade stamps take the frame's `script_time` at landing; probes installed before a commit are marked settled | builder | 5 | done: the streaming owner keeps the clock and every redraw advances it. Tests cover an unload and install after 300 s (P47), loads coming and going, and the fade start per load (P50). Engine suite 3460 passed, 0 failed; headless byte identity 2 passed; clippy (default, dev-tools, capture) clean; 73 of 73 pictures match |
| 7 | Two loads in one frame: one spend ledger per resource, A before B, B's skip decided ahead of its batch, shared landing and GPU counts, stream-lane rank that a commit changes, B's waits uncounted until its commit. The beside verb settles B on test-named cells | builder | 5, 6 | done: `streaming_ledger_tests`, `every_frame_path_drains_the_load_beside_after_the_running_levels_sh`, the `leftover` tests per resource, `stream_thread/tests/ranks.rs`, `beside_tests` and `a_held_level_streams_on_what_the_running_one_leaves_and_its_commit_keeps_it`; engine 3475 passed; 73 of 73 pictures match. SH growth zeroing is not shared across two loads: checkpoint 2, with resizes |
| 8 | SH promotes an unpublished set's settle clusters on landing. The commit frame composes every such row before the draw; rows stay forced until a compose commits, and a failed compose leaves none of them sampleable | builder | 3, 5 | done: renderer `first_compose_tests` (P21, P25, P69, P80), `first_draw_tests`, engine `controller_first_compose_tests`, `sh_settled_beside_is_composed_on_the_first_frame_that_draws_it`, `a_failed_first_compose_is_a_miss_until_one_covers_it`; engine 3480 passed; 73 of 73 pictures match. Rows the first frame composes in each pass, one cell drawn: campaign-test 320, hallway-inspection 2,962, mini-glossy 4,204; not timed |
| 9 | Presented pose and held view from a bundle or the installed level: spawn-state mover poses and sealed portals, one eye helper, the load's own planar instance and environment volumes, peeked one-shot inputs | builder | 2 | done: `bundle_pose_tests` (P91, P15, one-shots), `bundle_reservation_tests`, `held_bundle_view_tests`, `lifecycle_beside_view_tests`, `spawn_state_tests`, `posture_tests`; engine 3605, sim 2483, renderer 1979 passed; 73 of 73 pictures match. Movers now block an arrival where they spawn, until their first tick |
| 10 | The commit's stage list as a resumable stepper with an owned cursor, run uncapped by the commit and by the headless call. Host registration and sprite collections move ahead of `levelLoad`, with a pass after it for what it spawns | builder | 2 | done: one ordered list of 57 named stages, run whole each commit; stepped equals whole, a half-run list unloads clean, ids and sprites pinned around `levelLoad`. Engine 3617 passed, renderer 1988, headless identity 2, pictures 73/73. Open: no test pins a `levelLoad` light or emitter write that cannot be encoded (Task 13) |
| 11 | In two commits: (a) checks and streaming state at bundle-ready in both orders, still committing that frame; (b) the hold. Pre-commit hold for every entry: checks at bundle-ready, settle, then the commit edge on a frame that ticks nothing and draws. `BootState::Settling` retires. Cancel routes, bar, timeout, entry log, Line C, telemetry, playback | builder; the executor owns the frame-loop seam | 5–10 | (a) done: each bundle is checked once, on the frame it is ready, and streams from then on into its own set, in both orders; a cancel or a GPU error before the commit releases both. Engine 3623 passed, renderer 1988, headless identity 2, pictures 73/73. An intermittent ledger test from Task 7 fixed (0 of 80 runs fail). (b) done: a checked bundle holds in Loading, settles its presented pose into its own set, and commits on the redraw after the decision, which ticks nothing and draws. `BootState::Settling`, the reveal edge and the compose-only frame are gone. Engine 3647 passed, renderer 1988, headless identity 2, pictures 73/73. Until Task 12 a client starts its load at its host's commit |
| 12 | Net half of identity at the host's bundle-ready: relevel, parity and hints once each; admission between bundle-ready and commit; hints that move a client's held pose; cancel clears seats | builder | 9, 11 | done: a host behind its loading screen names the level once, on the frame its checks pass: relevel, parity and each seat's hint. The commit hints only a pose that moved; a cancel withdraws the name and frees the reserved starts. `lifecycle_level_name_tests` (P15, P44, P88 and the cancel routes), `spawn_pose_handoff_tests`. Engine 3709 passed, netcode 1499, net 401, sim 2543, renderer 1988, headless identity 2, pictures 73/73. A client already loading a level its host then cancels goes on until the next relevel |
| 13 | Row sweep: every row above has its named test, and each pin its own case | builder that wrote none of 11 or 12 | 12 | done: every closing clause has a named test, and all but three source pins were shown to fail under a break in production code. Nine tests added, two folded into others. They close six gaps: a hint's settle set and timeout, a held frame's mirror-only rooms, a request queued after the deciding drain, the splash clear, first-frame lightmap and probe misses, and a `levelLoad` write no peer can take. No production bug found. Tick order and drain order are read from source, since `redraw` needs an event loop. Engine 3716 passed, netcode 1499, net 401, sim 2543, renderer 1988, headless identity 2, pictures 73/73; dev-map oracles pass on 19 maps |
| 14 | Same pictures against the baseline. Load, settle and first-frame times on five maps, the starting engine and the new one interleaved in one sitting; needs the screen unlocked and the Mac idle, so ask first. The commit frame's CPU time and compose cost; frame time while B streams beside A, offscreen | measurement agent | 13 | done: 73 of 73 pictures match on every task's tree and on the merged one; timings below, `main` at f27501c62 against this branch merged to it. The level scripts did change since the baseline, but on `main`; the picture tree is frozen, so the comparison holds |
| 15 | `/preflight`, then the review panel and fix loop | executor | 14 | done: preflight passed (22,543 workspace tests). A panel of eleven found nothing that had to block; every finding about this branch is fixed. The most serious: ending a load could put both reading threads on that load's own leftover reads, so the next load waited; a load now stops all its routes before the first retires (`retire_tests`). Also fixed: a classic load's settle is back in its first streaming log windows, a session that ends on the commit frame still logs its entry line, and a camera route ends with the right reason when its level fails. The gates of Tasks 6 to 14 left out the engine's dev-tools tests; three still expected the old load order and are updated. After the fixes: engine 3760 passed, 3961 with dev-tools, 3954 with capture and observability; netcode 1499, net 401, sim 2543, renderer 1988, render-cpu 1154, headless identity 2; clippy clean; pictures 73/73 |
| 16 | Land: merge 0.4.0, rerun every check on the merged tree, open the pull request | executor | 15 | done: `7687f0450` merges 0.4.0 (`717ed6ba7`). Whole workspace: 22,715 tests passed and three failed. One was already broken on main: a docs test looked for released changelog entries under `## Unreleased`; `main`'s own fix (#788) drops those assertions and is the one that landed. The other two, `telemetry_run`, timed out in that run and passed when rerun alone. Engine: 4,020 with `dev-tools` and 4,016 with `capture,observability`, none failing. 73 of 73 pictures match the starting build. Standard clippy is clean; with `--all-targets` and a feature set it stops on two lints in main's `model_glow` tests, left alone |

**Starting engine's load times** (Mac 5300M, release, 5 runs a map after one warm-up, median and range in ms, from line C). The commit frame resolves a 10 ms change on every map; the total resolves 50 ms on all but the two stress warrens, which need more runs.

| Map | Load total | Commit frame | Settle hold | First level frame, from the commit's end |
|---|---|---|---|---|
| campaign-test | 935 (908–954) | 37 (36–40) | 246 (227–265) | 342 |
| stress-warren-hallway-inspection | 1886 (1855–1949) | 35 (29–39) | 281 (249–286) | 367 |
| stress-warren-mini-glossy | 1742 (1692–1838) | 26 (24–28) | 505 (441–608) | 614 |
| seam-pair-a | 453 (445–474) | 30 (30–32) | 70 (54–87) | 159 |
| movement-feel | 777 (754–798) | 17 (16–18) | 300 (285–316) | 390 |

**Old engine against new** (Task 14; same Mac, release, windowed, engines alternating, medians in ms; 7 runs an engine, 15 on the stress warrens). "Longest pause" is the longest single frame of the entry: the new engine commits and first draws in one redraw, the old one did not.

| Map | Load total | Bundle ready to first frame | Longest pause |
|---|---|---|---|
| campaign-test | 955 → 936, not resolved | 400 → 375, not resolved | 99 → 109 |
| seam-pair-a | 442 → 422 | 190 → 161 | 91 → 93, not resolved |
| movement-feel | 794 → 768, not resolved | 408 → 403, not resolved | 91 → 79 |
| stress-warren-hallway-inspection | 1956 → 1927, not resolved | 413 → 390 | 89 → 113 |
| stress-warren-mini-glossy | 1772 → 1709 | 657 → 584 | 108 → 114 |

The commit's own work is unchanged (16 to 39 ms, within 2 ms of the old). No entry timed out on either engine. The first compose now falls on the commit frame, which lengthens that frame where the settle set is large.

**First compose, on the frame that first draws the level** (`first_compose_cost`; offscreen, 1280×720, real spawn view, medians; submit-to-done time, since this adapter reports no pass timing).

| Map | Rows a pass | Commit frame GPU | Steady frame GPU | Of the excess, compose |
|---|---|---|---|---|
| campaign-test | 1,476 | 57.8 ms | 13.3 ms | about 12 ms |
| stress-warren-hallway-inspection | 2,560–3,320 | 66.3 ms | 12.6 ms | about 35 ms |
| stress-warren-mini-glossy | 5,085 | 95.9 ms | 14.2 ms | about 53 ms |

Compose costs about 4 µs a row over all passes. The rest of the excess is other first-draw work, not separated.

**A load beside a running level** (`frame_cost_beside_a_load`; offscreen, paced at 60 Hz, 10 runs). It has no simulation, scripts, meshes or surface, and each frame waits for its own GPU work. Milliseconds, p50 / p95 / max.

| Running, then beside | Phase | CPU | GPU |
|---|---|---|---|
| campaign-test, mini-glossy | alone | 2.9 / 3.7 / 5.8 | 13.2 / 14.7 / 20.6 |
| | stages | 2.1 / 2.8 / 5.5 | 12.9 / 17.0 / 51.2 |
| | settling | 4.6 / 5.9 / 7.7 | 13.5 / 18.6 / 21.4 |
| | held, settled | 4.4 / 5.1 / 7.1 | 14.7 / 18.5 / 21.6 |
| | commit frame | 61.5, max 68.2 | 82.3, max 91.1 |
| seam-pair-a, seam-pair-b | alone | 1.1 / 1.3 / 2.0 | 10.9 / 11.7 / 35.8 |
| | stages | 1.0 / 2.5 / 3.5 | 10.6 / 13.5 / 13.9 |
| | settling | 1.4 / 1.7 / 1.7 | 10.8 / 12.3 / 13.4 |
| | held, settled | 1.3 / 1.5 / 2.0 | 11.0 / 11.5 / 26.2 |
| | commit frame | 26.1, max 27.7 | 21.5, max 29.8 |

Mini-glossy settles beside campaign-test in 2.2 s over 114 frames; seam-pair-b in 61 ms over 4. The running level drew no SH or lightmap miss on any frame; probe misses were not counted.

**What this leaves for later checkpoints:**
- An uncapped swap takes 47 ms on the seam pair and 144 ms on the campaign pair, CPU and GPU added, against 16.7. Capping the stage list alone cannot reach that: the first compose and other first-draw work are GPU time on the same frame (checkpoints 3 and 4).
- A held, settled level still costs 1.3 ms of CPU a frame to stream on the campaign pair, for as long as a prefetch holds it.
- The last frame before mini-glossy's bundle is ready takes 28 to 30 ms on the GPU, in all 10 runs. Not traced; it fits the bundle's uploads sharing the queue.

**Highest risks.** Task 11 edits the top of `redraw`, where tick count, frame time and the client's lead scale are fixed before a commit can run; the commit frame must reset each. Task 4 rewrites a shared thread whose failure stops all streaming. Task 8 is the one place where a mistake draws wrong light instead of late light.

**Overlap with open work.** PR #771 and E16's weapon timings edit `frame_loop/mod.rs` and `session/mod.rs`, #771 also the commit files. The branch merges `origin/main` before Tasks 2, 11 and 15.

**IP.** Checkpoint 1 resizes nothing, so R1–R4 bind no code here; builders still get them, because Tasks 3 and 7 touch growth and the shared drain order. Task 3's probe drain edit stays inside `the_sums_ip_fences_hold`, which is not changed.

**Disk.** 38 GB free at the baseline build. Free space is checked after each task; below 15 GB, only caches and this worktree's old test objects go.
