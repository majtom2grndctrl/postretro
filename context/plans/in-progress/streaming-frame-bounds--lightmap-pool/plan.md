# streaming-frame-bounds--lightmap-pool — plan of record

mode: resumable
status: blocked

## Blocked (2026-12-13): no generated map compacts at its own pool sizing

AC 52 (Manual 1) runs on "the stress-map playback run" (`research.md` §4), a generated map that "compacts with 200 or more blocks per layer" (owner, 2026-12-12), and §4 rules that the launch seed "never stands in for the compaction run". Task 3 found that no generated map compacts at its own sizing:
- `first_generation_layers` (`level-format/src/lightmap_pool/sizing.rs:64`) is `min(max(5/4·bound, floor), max(5/4·all_resident, bound))`. A compaction needs mandatory and visible demand to fail placement after every band block is evicted (`placement.rs`). That means demand near 80% of the pool, fragmented.
- On generator rooms the compiler's shelf-pack bound sits about 1.5× above the measured peak mandatory demand, so a route peaked at 20–50% of the pool.
- A larger map gets a bigger pool: 4×4×1 gave 14 layers and no repacks at all, with at most about 160 resident blocks per layer.
- Five maps were tried. The table is under Task 3.

The seeded run does compact, and it does so on the engine's own growth sizing. Started at `2,2`, the pool grows once to 4 layers ("keeps that size for the level") and then compacts on every route: 9 compactions on far-point and 13 on smoothed, at 280–360 resident blocks per layer, 1,224–1,984 copies, `lightmap_drain` 209–723 ms. The seed sets no block count, and the grown size is the size the engine itself picks.

Proposed restatement of AC 52's first clause: "Baseline, milestone 1 and milestone 2 on the stress map with each pool's first generation seeded small (`--lightmap-first-generation 2,2`), so the pool grows and its grown generation compacts with 200 or more blocks per layer (`research.md` §4): …". The rest of the row is unchanged, and AC 53 keeps its growth facts from the same runs. Alternatives: a launch knob for the pool margin (more code, and still a launch override); or a sizing change so the compiler's bound tracks demand (outside this brief).
read at: 250015c89

No file under `render-cpu`, the renderer's lightmap and upload code, `lightmap_streaming`, or playback changed between the brief's read (5fa1f39c7) and 250015c89. Every symbol that Decisions and Path cite was re-read at 250015c89, and every claim holds. No Decision premise is false.

## Owner rulings
- **Approval (2026-12-13).** Plan approved with one change: the integrating executor runs the 1660 Super playback measurements itself (AC 52, 53), not the owner. Playback is automated and runs for minutes, so it needs no owner terminal. While a measured run is in flight, no Cargo build or other heavy work runs beside it. The Mac runs go through the remote agent, and the playtest (AC 55) stays the owner's.
- **No early report PR.** `sh-pool` waits until this branch lands, so the worst-frame report lands with the rest of the branch.

## Corrections
- Path names crates by package. The files are under `crates/render-cpu` (`postretro-render-cpu`), `crates/renderer` and `crates/postretro` (`postretro-engine`). `upload_thread.rs` is `crates/renderer/src/render/upload_thread.rs`. `compose_plan_oracle.rs` is `crates/renderer/src/render/sh_streaming/compose_plan_oracle.rs`. Same files; no plan change.
- "`repack_with` runs the whole-demand downward pass, then compaction, then the drain-pairs downward pass" → the first two steps run only while the pool's compaction is unspent (`placement.rs:220-231`). The drain-pairs downward pass always runs. "Today's whole chain" includes that gate, so the worker's input carries each pool's spent flag. The latched reopen (Path, Demand seams) is evaluated at the head of the chain, as the Path says.
- "`pairs_failed_last_drain` reads a pair deferred last drain as a jam" → it reads the drain's whole pair list as a jam only when every pair in it was deferred last drain and demand has not changed (`placement.rs:193-198`). P23's fix marks hold-deferred pairs so that they never satisfy that test.
- `abort_drain` is two functions: the model's (`policy/journal.rs:115`, called from `stream.rs:333`) and the controller's (`lightmap_streaming/drain.rs:216`, which sets `needs_target_reset`). P22 changes the controller's. P12 keeps the model's.
- File sizes that bind the build (`development_guide.md` §2.1). `copy_order.rs` is 689 lines and splits before milestone 1 adds code. `lightmap_streaming/controller.rs` is 743 lines and splits before the hold adds code. `stream.rs` (462) and `pair.rs` (315) take slices and growth state, and split where those land. Every split is behaviour-preserving and committed on its own.

- Task 1, parked layout. The shelf allocator cannot hold a parked block: `free_spot` parks at any free rect, and `ShelfLayer::restore` refuses one that starts no shelf. Planning around it: while a repack is out nothing allocates into the pool, so a plan carries its finished allocator. That allocator is `BlockPool::emptied()` (same layers, cap and `next_owner`), with the target replayed onto `homes`. It equals today's `commit_target` replay, because the live allocator is empty after those releases, as asserted across every history. Between slices the model tracks each block's current placement hop by hop (`PoolState::repoint`), and the slice that lands the last copy swaps the finished allocator in. Same contract; no Decision changes.
- Task 1, band drop timing. Band items a compaction leaves unseated are not among the planner's moves, so their rects count as free, and an early copy may land on them. They therefore drop in a compaction's first slice, not its last. This is a clarification: a hold already keeps every other change out of both pools.
- Task 1, install undo. The install drops held-room bookkeeping without freeing it into the outgoing allocator, and its undo swaps that same allocator back. Freeing then restoring room did not return an equal allocator: hallway seed 1, install slice.

## Noticed (outside the brief, for the owner)
- From Task 1: today's drain abort undoes `ReturnRoom` and `Free` through `BlockPool::restore`, and that may leave an allocator that is structurally different from the drain's start, though it is equivalent as rects. Nothing found it failing; not investigated.

## Whole-pool walks left after Task 1 (taken in by Tasks 8–9)
1. The install's held-room drop walks every pool item. Park can record the items that hold room (`sort_demand` already walks them).
2. The install rewrites every unmoved seat's owner, which can be nearly the whole pool. The finished allocator could keep live owner ids for unmoved blocks; owner identity with today's replay is then compared through a mapping.
3. The install's `HoldSeat` scans every seat. Park can keep reservation seats in a list of their own.
4. `park_compaction` replays the whole target and sorts it. It moves to the planning worker (Task 8).
5. The replaced allocator drops at the next drain start. It drops on the worker or is reused.
The downward pass is valid after every copy prefix (552 + 21 repacks), once the drain's evictions are done. Its model writes final placements at once, so slicing it needs the same per-copy current-placement walk (Task 6).

## Delegated answers
- **Milestone 2 parameters** (frames a plan may take, the hold ceiling, copies and growth layers per drain within lightmap's share, both shares and the ceiling for the two). Open until the checkpoint (Task 5). SH's baseline drain time is read from the same baseline records' `render_sh_drain` column. If `sh-pool`'s checkpoint 1 has landed by then, its SH drain facts are used instead. Recorded here when proposed.
- **Worker placement** (its own renderer thread, or a job on the decode pool). Decided at the checkpoint from the measured plan time and decode-pool load, per Path. P31 holds either way.
- **Capped synthetic pool shape.** The hallway mix (`compaction_fixtures/hallway_block_extents.txt`) drawn to about 900 blocks in 4 layers plus the spare, 97% mandatory, with a history that cycles a few dozen band blocks until a ready pair forces a compaction. The 2N variant doubles the count at half the extents. The draw is seeded and fixed in the fixture.
- **Work counters.** Counted work (rect-overlap tests, free-space probes, model writes, items walked) goes through test-only counters, `#[cfg(test)]`, with no cost in production.

## AC-to-proof

Numbering follows the Acceptance list in order.

| AC | Row (short) | Proof | Status |
|---|---|---|---|
| 1 | M1 planner = reference on scale histories, proptest pools, capped pool | equivalence test against the kept reference planner (as `compose_plan_oracle.rs`) | achievable as stated |
| 2 | Compaction landing N does ≤ k·N overlap tests and probes at N≈900 and 2N; the reference fails | counted test on the capped synthetic pool, plus an assertion that the reference exceeds k·N | achievable as stated |
| 3 | Downward pass allocator work under fixed ceilings at both sizes | counted regression guard | achievable as stated |
| 4 | Request drain plans nothing on the frame thread; pool state has no clone; model unchanged (P1) | model test with counters + a compile-time no-`Clone` assertion | achievable as stated |
| 5 | Worker plan = today's frame-thread chain (kind, copies, homes, band drops, failure, growth size) | equivalence test against the kept frame-thread chain | achievable as stated |
| 6 | Changed-target drain packs no demand and walks no whole pool (P36) | counted test at N and 2N | achievable as stated |
| 7 | Apply and slice drains bounded by slice size (P34) | counted test at N and 2N | achievable as stated |
| 8 | Waiting pairs held at the controller, uncharged ride, own miss bucket on every surface (P2) | controller and session tests + report/surface tests | achievable as stated |
| 9 | Nothing reaches either pool while a plan is out; a reset drops the plan (P3) | model + renderer stream tests | achievable as stated |
| 10 | Reset or unload waits on nothing; worker stops within k units (P37) | handshake-ordered worker test (`testing_guide.md` §Concurrent order) + counted cancel interval | achievable as stated |
| 11 | No target or pair reaches a held renderer; delta nets; idle controller still parks empty batches (P4, P45) | controller tests + contract-error test | achievable as stated |
| 12 | Failed held drain owes no target reset (P22) | controller test | achievable as stated |
| 13 | Hold-deferred pairs get the chain before growth, except at the device limit (P23, P48) | model test | achievable as stated |
| 14 | Post-hold drain order: delta, waiters, room, first try; band waiter in band order (P44, P51, P53) | model + controller validation tests | achievable as stated |
| 15 | Band pairs not offered during a hold, offered after (P35) | controller test | achievable as stated |
| 16 | Request goes out only once the drain submits; a failed request drain sends nothing (P24) | stream test with an injected execute failure | achievable as stated |
| 17 | One plan per level; a gated pool's chain doesn't run (P5, P54) | model test | achievable as stated |
| 18 | Stale result discarded off the frame thread (P25) | handshake-ordered worker test | achievable as stated |
| 19 | Plan applies once, in its landing drain (P6) | stream test | achievable as stated |
| 20 | No production drain waits; harness overrun lands when ready (P32) | stream test with a held worker | achievable as stated |
| 21 | Plan request ahead of queued decode or load jobs (P31) | handshake-ordered queue test | achievable as stated |
| 22 | No layout → spent demand, one warning, growth requested (P7) | model test + log assertion | achievable as stated |
| 23 | One pool repacks, the other grows, in one hold (P39) | model + stream test | achievable as stated |
| 24 | Device-limit gate and its lifts; band departure lifts nothing (P41, P46) | model tests over a moving-camera history | achievable as stated |
| 25 | Request drain seats only hold waiters; plan input = today's after them (P42) | model equivalence test | achievable as stated |
| 26 | Bounded from-empty reset: no stale entry, applied = sent (P52) | model + controller test at N and 2N | achievable as stated |
| 27 | Victim rebuild, target reset, from-empty walk, refusal lift bounded per drain (P43) | counted tests at N and 2N | achievable as stated |
| 28 | Both-pool plan: today's order, one table write per moved block per slice (P8) | model + stream test | achievable as stated |
| 29 | Retirement during a hold leaves the meter; worker reads nothing it writes (P21) | stream test | achievable as stated |
| 30 | Reset between slices ends the repack (P38) | model test | achievable as stated |
| 31 | Unload, level change, decline drop plan or generation; next level unaffected (P9) | session lifecycle test | achievable as stated |
| 32 | Settling waits on a planned pair or the timeout (P14) | settle test | achievable as stated |
| 33 | Synchronous preload drives the hold to its end; none deferred (P15, P47) | preload test | achievable as stated |
| 34 | Harness/model fixed landing count; repeats agree; overrun reported (P16, P50) | repeat-run test | achievable as stated |
| 35 | No repack, growth or waiter charged; admission otherwise as today (P17) | admission tests | achievable as stated |
| 36 | Grep gate: planning worker names no wgpu type | source-scan test | achievable as stated |
| 37 | Per-drain copy bound; every block samples its own texels after each slice; spare empty (P10) | rect mirror test + GPU pool-sample harness (`pool_sample_harness.rs`) | achievable as stated |
| 38 | Small repack completes in its applying drain (P11) | stream test | achievable as stated |
| 39 | Failure on slice k: nothing submitted, resume at k, decline leaves valid entries; failed landing keeps plan (P12, P49) | stream tests with injected failures | achievable as stated |
| 40 | Nothing reaches a pool mid-spread; no pending rect re-tenanted (P13) | model test | achievable as stated |
| 41 | Growth request creates nothing and packs nothing on the frame thread (P18) | stream test + counters | achievable as stated |
| 42 | Growth after a jam takes the last failed size (P30) | model test | achievable as stated |
| 43 | Per-drain layer bound at 4 and 16 layers; old generation sampled until swap (P19) | stream test + GPU pool-sample harness | achievable as stated |
| 44 | Small growth swaps in the arrival drain (P33) | stream test | achievable as stated |
| 45 | Every new layer written before the swap; zeroing paced; retired drop off the frame thread (P20) | upload-thread write-ledger test (test-only ledger) | achievable as stated |
| 46 | Retired drop only after its work; at most two generations (P28) | handshake-ordered upload-thread test | achievable as stated |
| 47 | Unlive generation drops off the frame thread (P27) | upload-thread test | achievable as stated |
| 48 | Reset during growth drops the generation; no entry past live layers (P26) | model + stream test | achievable as stated |
| 49 | Growth drains and freeing drains walk no whole pool; bounded retry (P40) | counted test at N and 2N | achievable as stated |
| 50 | Reports read the live generation until the swap; warning once at the swap (P29) | stream test + log assertion | achievable as stated |
| 51 | Worst-frame report from a playback record alone; window-close flags; docs | reducer unittests over a fixture record + row-field tests | achievable as stated |
| 52 | Stress-map runs: baseline, M1, M2; ceilings stop for the owner | executor-run playback, 1660 Super, machine quiet (Owner rulings) | needs restatement (Blocked section): run on the seeded, grown pool |
| 53 | Grown stress-map runs: baseline and M2 | executor-run playback, 1660 Super, machine quiet | manual |
| 54 | Same runs on the Mac | Mac remote agent on the pushed branch | manual |
| 55 | Playtest: a repack or growth reads as a brief flash at most | owner, in-engine | manual |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | **Parked-layout model (riskiest premise).** In `render-cpu`, a pool model that can hold a mid-repack layout: blocks at rects no shelf made. It applies a compaction plan's hops in bounded slices, with no `commit_target` replay. After every slice, every resident block's rect is disjoint and its table entry addresses its own texels on the rect mirror. The last slice ends at the plan's homes with the spare empty, and later free, place and reserve calls stay valid. Proof: property tests over the proptest pools and the hallway scale histories. If the model cannot hold a parked layout, stop for the owner: milestone 2's slicing rests on it. | integrating executor | — | done: premise holds (Corrections). `policy/parked.rs` (park off `&self`, slice apply, install by swap, undo); production applies one unbounded slice, output unchanged. Tests: compaction slices match the replayed target across proptest histories (1328 compactions, 6984 slices), hallway histories (444 compactions, 52,755 slices) and the tour; cross-drain slice undo/redo; downward copy prefixes valid (573 repacks). render-cpu 921 passed, `lightmap_pool` 203, level-format `lightmap_pool` 25; clippy clean |
| 2 | **Worst-frame report.** `RowDrain` gains repack kind and copies per pool, growth and layers copied (admitted bytes, cold staging and `pool_grew` exist today). A `stages` mode in `tools/playback_trace_reduce.py` (with modules in `tools/playback_reduce/` and unittests) gives, per CPU stage, the worst unmarked route frame, the row its interval is charged to, that frame's drain facts and the window-close flag, with figures given with and without window-close rows. `docs/camera-routes.md` covers it. Milestone 2's fields (plan in flight, post-hold delta size, uncharged bytes) join in Task 10. AC 51 in part. | worker, sequential | — | done: `RowDrain` gains, per pool, `_repack` (none/downward/compaction), `_repack_copies`, `_compaction_failed`, `_growth_layers_copied` (schema stays v2: additive, per precedent); `stages` mode (`tools/playback_reduce/stages_{summary,render}.py`); `docs/camera-routes.md` "Finding the worst frames". Engine `playback` 157 passed; renderer `lighting::lightmap::stream` 34 passed with GPU required; reducer unittests 114 (stages 18); clippy dev-tools clean. Landing: `rendering_pipeline.md` §12 Record lists the new row fields, Reducer names `stages` |
| 3 | **Fixtures and launch seed.** The capped synthetic pool at N≈900 and 2N in `compaction_scale_tests.rs`'s family (Delegated answers). A stress map from `tools/gen_stress_map.py`, sized to bake in minutes and to compact with 200 or more blocks per layer, its parameters recorded here. A `dev-tools` launch seed for `first_generation_override`, declared in `cli_flags.rs`. | integrating executor | 1 | done but for the unseeded compaction (Blocked). **Capped pool** (`policy/capped_pool_fixtures.rs`; hallway mix ÷5 per side, seeded draw, 40 band targets cycling; 2N doubles the count and halves each block's longer side): N 922 blocks in 4 layers (230/layer), 97.6% mandatory, 1,406 copies, 12.3M overlap tests, 1,229 probes, about 215 ms; 2N 1,974 blocks (493/layer), 98.2%, 3,437 copies, 221M overlap tests, 4,831 probes, about 2.94 s (dev profile). Test-only work counters in `copy_order.rs`. **Seed**: `--lightmap-first-generation <lightmap>,<mask>` (`dev-tools`; player builds warn and ignore), through `LevelPrepInputs` to `plan_lightmap`; docs in `docs/camera-routes.md`. **Map** `content/dev/maps/stress-pool-compaction.map`: `gen_stress_map.py --grid 2 2 1 --crates 100 --lights static --seed 1`, baked `--lightmap-density 0.04` in about 150 s; 1,663 blocks over 3.43 layers; own pool 5 layers (worst case 4); routes `--steps 300`, default seed (far-point 8,744 poses, smoothed 12,335). Own sizing: 2 downward repacks, no compaction. Attempts: 2×2×1 crates 40 at 0.05 m (pool 4, 2 downward); crates 100 at 0.05 m (pool 4, 1 downward); 4×4×1 crates 100 at 0.05 m (230 s bake, pool 14, no repacks, ≤160/layer); 2×1×2 crates 100 at 0.04 m (300 s, pool 5, none). Seeded `2,2`: grows once to 4 layers, then far-point 9 compactions and 14 downward, smoothed 13 and 16; no rollbacks. Tests: capped 2 passed (both pools); engine `first_generation`/`camera_route_flags`/`cli_flags` with dev-tools 31 passed; render-cpu lib 923; clippy clean with and without dev-tools |
| 4 | **Baseline run (checkpoint 1).** Run the stress-map playback on both generated routes, release with `dev-tools`, frame-locked, timing on, with nothing else building. Reduce the records with Task 2's report and record the baseline here. | integrating executor | 2, 3 | |
| 5 | **Milestone 1: bounded selection, same plans.** Split `copy_order.rs` first, in its own commit. Cache each waiting block's texels in the way and update only blocks a hop overlaps, over a coarse per-layer grid that `free_spot` shares; `free_spot` still spends `rows²`. Keep today's planner as the reference (`#[cfg(test)]`). AC 1–3. Then the M1 replay, and the checkpoint proposal in Delegated answers: plan frames, hold ceiling, copies and growth layers per drain, both shares and the ceiling for the two, and worker placement. The proposal is reported, and the build continues unless the owner redirects. | integrating executor | 1, 4 | |
| 6 | **Bounded apply and copy slices, frame thread (checkpoint 3).** The renderer applies a plan through Task 1's model a slice per drain, each slice one submission. Failure on slice k undoes the drain and resumes at k. A reset between slices ends the repack. Nothing else reaches a pool mid-spread. Slices on the GPU pool-sample harness. AC 7, 30, 37–40. | integrating executor | 5 | |
| 7 | **Level hold and controller contract.** Split `controller.rs` first. The outcome gains a held bit. The controller withholds targets and pairs while held, nets `pending_delta`, marks waiters, rides them uncharged, keeps band pairs out, parks an empty batch per frame, and owes no reset on a held failure. The hold's own miss bucket goes on every surface: capture report, walk tallies, live diagnostics, Streaming tab and §4's bucket list. Post-hold drain order. Settling and synchronous preload drive the hold through. AC 8, 9, 11–15, 25, 32, 33, 35. | integrating executor | 6 | |
| 8 | **Worker planning.** The worker runs the whole chain over the held pools in place: `Arc`-shared state with no `Clone`, a scratch model for the downward pass, and the frame-thread writes (`release_retirement`'s flag, `drain`, `pair_stamp`) moved out of the shared state. Request on submit, one plan per level, the device-limit gate, stale-result discard, cancel checks, the fixed landing count in harness and model tests, a priority lane ahead of queued jobs, a failed plan to growth, and the grep gate. The frame-thread chain stays as the equivalence reference. AC 4, 5, 10, 16–24, 28, 29, 31, 34, 36. | integrating executor | 7 | |
| 9 | **Demand pass and level walks, bounded.** The whole-demand pack moves to the worker, with a latched reopen checked at the chain's head. Room is held per changed target, with a bounded retry. The victim list after a rollback, the target reset after a failed drain, the mid-level from-empty reset, and the refusal lift are each bounded per drain. AC 6, 26, 27, 49 (the free half). | integrating executor | 8 | |
| 10 | **Growth spread.** An upload-thread lane for in-play jobs ahead of queued ones, carrying the pool's memory claim. Creation; zeroing of uncopied layers paced through `ChunkedWrites` under the slice bound; a test-only write ledger; layer-range `copy_layers_into` slices; the swap; the retired generation dropped off the frame thread once its work is done; at most two generations; a reset during growth; reports on the live generation until the swap. Report fields for milestone 2. AC 41–50, 51 (rest). | integrating executor | 8, 9 | |
| 11 | **Preflight and review loop.** `/preflight`, then `/review-panel` and `/fix-review-findings` until clean; the full gate once, with `dev-tools` and `capture` features. | integrating executor | 10 | |
| 12 | **Measurements and manual handoff.** M2 stress-map and grown runs (executor-run), the Mac runs (remote agent on the pushed branch), the playtest. Results here; a figure over its ceiling stops for the owner. AC 52–55. | integrating executor, owner | 11 | |

Tasks run sequentially on the feature branch, one writer at a time. Cargo runs one build at a time (user Cargo config `jobs = 4`). Task 2 touches no file Task 1 does, so it may run beside Task 1 in a worktree without Cargo, with the integrating executor checking after the merge.
