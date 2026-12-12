# streaming-frame-bounds--lightmap-pool

Brief · resumable · reads: `context/lib/rendering_pipeline.md` §4 (Lightmap cell-block residency, Bounded lightmap pool), §12 (CPU Stage Timing, Camera-Route Playback) · `context/lib/testing_guide.md` §Concurrent order, §Resource bounds · read at 5fa1f39c7 · evidence: `research.md`

**Sequence:** first of the two `streaming-frame-bounds--` briefs. `streaming-frame-bounds--sh-eviction` builds in parallel once this brief's worst-frame report lands. Both precede `ready/E25--seamless-seam`.

## Problem
Developer-measured, 2026-12-12 (`research.md` §1). One lightmap-pool compaction held a frame for 186–192 ms on a level whose capped 4-layer pool holds 919 blocks, 891 of them mandatory, and for 36–54 ms on a second level with about 36 blocks per layer. The cause is how the copy-order planner picks the next block to land (`land_on`, `lightmap_pool/policy/copy_order.rs`): every turn re-scores every waiting block with `texels_in_the_way`, which scans every occupant of the layer, so the work grows as blocks² × occupants per layer. `WORK_PER_BLOCK` charges only `free_spot`, so that step is unbudgeted. `rendering_pipeline.md` §4 prices planning at up to 6 ms. After planning, 4–6 ms of `encoder.finish` over the repack's copy commands remains. Pool growth, §4's logged safety net, has the same shape. One drain creates the pool's next generation and copies every live layer into it in one command (`execute`, `lightmap/stream/execute.rs`): an allocation and GPU work that both grow with the pool. No pool grew in the measured runs. Seamless seams (E25) resize pools during play, and while a second level is held the growth net is how the playing level meets demand it cannot place. So compactions and growths will get more frequent, not rarer. When this is done, no repack or growth holds a frame: repack planning and generation creation run off the frame thread, copies land a bounded slice per drain, and the pairs a repack or growth serves draw late for a few frames instead.

## Decisions
- **A late surface beats a hitch** (owner). In a game whose clock always runs, a brief flash of unlit or untextured world is less wrong than a held frame. A mandatory or visible pair whose room waits on a repack or growth stays a counted miss until it lands. Divergence: `rendering_pipeline.md` §4 says mandatory and visible blocks are never refused and play never waits on a block. Such a pair is still never refused. What changes is that it may land some drains after it is ready. Promotion records the rule in §4 for every streamed resource.
- **Frame-thread streaming work is bounded** (owner; shared with `sh-eviction`). Per frame, whatever the level's size, and no frame-thread step grows faster than the work its drain does. Level size is one growing load among several: AI counts, and features not built yet, will compete for the same frame. Bottlenecks that can be predicted are bounded now, before content trips them. Promotion captures the rule in §4 beside the one above; whichever brief promotes first carries both.
- **Optimize, measure, then offload** (owner). Offloading unoptimized work turns a hitch into latency that grows as badly, plus background CPU beside the decode threads.
  - *Milestone 1.* The planner's selection and overlap queries are indexed, still on the frame thread. Output is identical for every input: the same copies in the same order, homes, stats, failures and budget spend.
  - *Checkpoint.* The proof route replays on the baseline and on milestone 1. The report proposes milestone 2's parameters: frames a plan may take, copies and growth layers per drain. It sizes milestone 2; it does not decide whether milestone 2 builds.
  - *Milestone 2.* Off-thread planning, the hold, copy slices and growth slices, the four bullets below.
- **Repacks plan off the frame thread.** A worker runs today's whole chain against a copy of the pool: the whole-demand downward pass, then compaction, then the drain-pairs downward pass. The first layout found is the plan. The downward pass moves with compaction: it measured 0.3 ms at 891 residents, but its sort and re-allocation grow with residents. The cost: a downward repack, which today serves its pairs in the drain that asks, now serves them a drain or more later. A plan whose chain finds no layout lands as today's failure does: the compaction demand is spent and the pairs go to growth. §4's rule that copies are planned before the model changes holds: the model changes when a plan applies, never before. Copying the pool for the worker is the bounded rule's one exception, the one frame-thread step that still grows with the pool: a memory copy with no search, priced at the checkpoint.
- **A pool holds still while its repack or growth is out** (owner). From the request until its last slice lands, nothing else reaches that pool: no install, eviction, free, repack or further growth. A plan therefore always applies, and the hold is bounded by the checkpoint's figures. A from-empty reset or the level ending drops the plan or generation whole. The rival, a pool free to change whose stale plans are dropped, never delays an install. Under the steady churn of fast traversal, its plan may never land.
- **A repack's copies spread across drains.** Downward or compaction, the copies reach the GPU in planned order, a bounded count per drain. Every slice leaves a valid layout: each table entry submitted with it addresses texels that slice or an earlier one put there. Divergence from §4 (Generations), where one drain's moves land in one submission: `encoder.finish` alone measured 3.5–3.7 ms for one compaction.
- **Growth lands in slices too.** A pool grows only after its repack chain has failed. The growth's sizing, a from-scratch pack of the whole targeted demand, runs on the worker with that chain and returns with the failure. Placing the pairs past the old layers stays in the drain, since its work is per pair; their uploads and table writes land with the swap. The renderer's upload thread, which already creates GPU objects, creates the next generation, so the drain that asks for growth does not wait on the allocation. Live layers then copy into it a bounded number per drain while the live generation keeps serving draws. The drain that lands the last layer makes the new generation live and retires the old one, as today. Both generations are held through the spread: the transient peak lasts longer, never higher. Divergence from §4 (Generations), where one drain's growth copies land in one submission.
- **A failed drain still undoes whole.** A drain that fails mid-repack or mid-growth submits nothing, undoes its own changes, and leaves the repack or growth at its last submitted slice. Model and GPU never sit at different layouts, and the eight-rollback decline (§4) finds every entry addressing valid texels.
- **Planner tuning stays.** `WORK_PER_BLOCK` keeps its value, since a retune changes which layouts are found. When a pool grows and how far, §4's Growth rules, are unchanged.
- **Layer placement.** Engine mechanism, no author or player control. The planner stays wgpu-free in `postretro-render-cpu`. The renderer owns the pool copy, the hand-off, the apply, every GPU copy and every swap. The planning worker makes no wgpu call; the upload thread creates a grown generation and nothing else.
- **Work-count tests are the guardrail.** Tests count planner work, not time, so superlinear growth fails deterministically.
- **This brief builds the worst-frame report.** Camera-route playback reports, per CPU stage in the record, the worst unmarked route frame and what that frame's drains did. `sh-eviction` adds its own drain facts to it and depends on it.
- **Relation to `drafts/streaming-drain-time-budget`: orthogonal.** That draft budgets admitted install and leaves repack planning as forced work, reported and never charged. This brief bounds that forced work by other means and charges nothing to the admission budget. Its figure for repack planning, about 4–6 ms, is superseded by `research.md` §1.
- **Non-goals.**
  - Fixed all-resident homes for a pool whose cap binds. It would remove the first level's compactions, but it is a new placement mode and leaves the second level's.
  - E25's planned pool resizes. E25 owns them; they inherit these bounds, and its regrows can take the growth slices.
  - Moving music's `open_streaming` off the game thread (`crates/audio/src/playable.rs`): one blocking open per music start, in another crate. The roadmap carries it under Epic 12, before E25 U3.
  - Oversized first-item SH admission: `drafts/streaming-drain-time-budget` names cluster splitting as its follow-up.

## Acceptance
Pins live in `research.md` §5. Timing figures are measure-and-report; work counts and orderings pass or fail.

### Automated
**Milestone 1: same plans, bounded work**
- [ ] On the scale histories, the property-test pools and the capped synthetic pool (`research.md` §4), the indexed planner returns the reference planner's copies in order, with the same homes, stats and budget left; where the reference finds no order, so does it.
- [ ] A compaction landing N blocks does at most k·N rect-overlap tests and free-space probes, k a constant fixed in the test, on the capped synthetic pool at N near 900 and at twice that. The reference planner fails this row.
- [ ] A downward pass's allocator work on the same pool, at both sizes, stays under ceilings fixed in the test from its first counted run: a regression guard.

**Milestone 2: plan off the frame thread**
- [ ] The drain that asks for a repack plans none of it on the frame thread: no downward pass, packing or copy-order step. It returns with the model unchanged by the repack (P1).
- [ ] The pairs that asked stay undropped and grow no pool while the plan is out. Each drawn block-frame of theirs counts in exactly one miss bucket, and they install in the drain the repack's last slice lands (P2).
- [ ] While a plan is out, no install, eviction, free or growth reaches its pool. A from-empty reset drops the plan whole: no copy records, the model is as it stood, and a new plan starts only if demand still needs one (P3).
- [ ] Targets that change while a plan is out do not stale it: it applies, blocks that left the targets free afterwards, and new targets take room on the next demand pass (P4).
- [ ] At most one plan per pool is out. A second request for the same pool while one is out starts none (P5).
- [ ] A plan that finishes before the next drain applies in that drain, once (P6).
- [ ] A plan whose chain finds no layout lands as a failure: the compaction demand is spent, one warning names the pool, and the pairs go to growth in that drain (P7).
- [ ] Both pools planning or spreading at once proceed independently, and a block moved in both carries one table write with both addresses in each slice that moves it (P8).
- [ ] Unload, a level change and a declined stream each drop a plan or a generation in flight and end a repack or growth between slices. Nothing of the old level stays referenced, and the next level's first drain is unaffected (P9).
- [ ] During Settling, a pair waiting on a plan keeps the settle unanswered until it installs or the timeout releases it, as today (P14).
- [ ] The synchronous preload that capture and tests use returns with its repack planned, any growth live, and every copy submitted (P15).
- [ ] Walk-harness repeats with repacks in them agree exactly on late counts: there, a plan lands a fixed count of drains after its request (P16).
- [ ] The shared drain admits the same items, in the same order and bytes, with a plan out or a repack or growth spreading as without: none is charged to the budget (P17).
- [ ] Grep gate: the planning worker's code names no wgpu type.

**Milestone 2: copies spread**
- [ ] No drain records more copies than the per-drain bound, for a downward repack and for a compaction. After every slice each resident block samples its own texels, checked on the rect mirror and on the GPU pool-sample harness. Every copy crosses layers, and the spare is empty after the last slice (P10).
- [ ] A repack whose copies fit one slice, or that has none, completes in the drain it applies (P11).
- [ ] A drain that fails on slice k of a repack or growth submits nothing and undoes its own installs and frees. The next drain resumes at slice k. Eight such drains decline streaming with every table entry addressing valid texels (P12).
- [ ] Between a repack's or growth's first and last slice, no install, eviction, free, repack or further growth reaches that pool, and no rect a pending copy reads or writes is re-tenanted (P13).

**Milestone 2: growth spread**
- [ ] The drain that asks for growth creates no texture and packs no demand: the failed chain brought the growth's size, the upload thread creates the generation, and the pairs that asked count as misses until it goes live (P18).
- [ ] No drain copies more than the per-drain bound of layers into a growing generation, at 4 live layers and at 16. Draws sample the old generation until the drain that copies the last layer, which makes the new one live and retires the old. Every resident block samples its own texels on both sides of the swap, checked on the GPU pool-sample harness (P19).

**Report**
- [ ] The worst-frame report reads a playback record alone. Per CPU stage it lists the worst unmarked route frame, the row its interval is charged to, and that frame's drain facts: admitted bytes per resource, repack kind and copies, plan in flight, cold staging, pool growth and the layers it copied. Window-close rows are flagged. `docs/camera-routes.md` describes the report and any new row field.

### Manual
- [ ] Baseline, milestone 1 and milestone 2 on the stress-map playback run (`research.md` §4): GTX 1660 Super, release with `dev-tools`, frame-locked, both generated routes. Report the worst `lightmap_drain` frame, repacks by kind, frames each plan took, the pool copy's time, copies per slice and late block-frames. After milestone 2, a `lightmap_drain` frame over the checkpoint's ceiling stops for the owner (`testing_guide.md` §Resource bounds).
- [ ] Baseline and milestone 2 on the stress map with each pool's first generation seeded small, so its walk grows (`research.md` §4). Report growths, the worst `lightmap_drain` frame and the GPU time of the drains that copied layers, the generation's creation time, drains each growth took and late block-frames.
- [ ] The same runs on the Mac perf target, reported.
- [ ] Owner playtest of both stress-map runs: a repack or growth reads as a brief flash of late blocks at most, with no hitch.

## Path
- **Milestone 1 seams.** `Order::land_on`, `texels_in_the_way`, `covers_dst`, `rank_homes`, `free_spot`, `free_x_in_row`. The shape chosen: cache each waiting block's texels in the way and update only blocks a hop overlaps, over a coarse per-layer grid that `free_spot` can share. The rival is a per-layer interval structure: tighter, more code. Keep today's planner as the test reference, as `compose_plan_oracle.rs` does for compose. `free_spot` must still spend `rows²`, or the budget spend and so the output drift.
- **Deferred pairs.** `pairs_failed_last_drain` reads a pair deferred last drain, with demand unchanged, as a jam and skips every repack on the way to growth. A pair waiting on a plan must not read as one.
- **Milestone 2 seams.** Planning splits from applying at `repack_with`. `pack_target` and `plan_copy_order` are pure over `CopyOrderInput`, and `commit_target` is the compaction's apply. `repack_downward` writes the live model through the journal, so on the worker it needs the pool copy as its model. `LightmapStreamState::drain` and `execute` own the hand-off and the slices. `upload_thread.rs` is a precedent for a renderer-owned worker, not a match for the planner: that thread creates GPU objects and the planner must not.
- **Growth seams.** `place_with_growth` and `grow_to` plan growth; `growth_reserve_layers` sizes it through `targeted_demand_layers`, the pack that moves to the worker. `execute` creates the generation (`PoolTextures::new`) and copies every live layer with one `copy_layers_into` command per plane; `PoolGeneration::replace` retires the old one. Slicing needs a layer range on that copy. The upload thread's request and reply shape is the creation's seam. Today's debug assertion that a pool never grows in the drain it compacted becomes a property of the hold.
- **Riskiest assumption.** That the model can sit at a mid-repack layout. `commit_target` replays shelves onto emptied layers; a parked block sits at a rect no shelf made. The first slice of milestone 2 proves a model that holds a parked layout, on rects, before any thread exists.
- **Worker.** One renderer-owned thread, or a job on the level's decode pool, which the binary owns. The checkpoint's measurement decides.
- **Report.** A `stages` mode beside `memory` in `tools/playback_trace_reduce.py`; row fields in `playback/record/row.rs`. The scratch reducer that found this defect is described in `research.md` §3.
- **Checkpoints.** (1) Worst-frame report and the stress-map run: baseline recorded. (2) Milestone 1, replay, parameters proposed. (3) Parked-layout model and copy slices on the frame thread. (4) Worker planning, downward pass included. (5) Growth: creation on the upload thread, layer slices, the grown stress-map run.

## Open questions
- Milestone 2's parameters, frames a plan may take and copies and growth layers per drain: the executor proposes them from the checkpoint's measurement and reports them. — **delegated**
- Whether a production plan lands as soon as it is ready or at a fixed drain count. Fixed repeats exactly; ready lands sooner. The walk harness and model tests use a fixed count either way (P16). — **delegated**
- The miss bucket a repack or growth wait counts in: its own, or `deferred by the pool`. Its own names the lever. — **delegated**
