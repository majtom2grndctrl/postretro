# streaming-frame-bounds--lightmap-compaction

Brief · resumable · reads: `context/lib/rendering_pipeline.md` §4 (Lightmap cell-block residency, Bounded lightmap pool), §12 (CPU Stage Timing, Camera-Route Playback) · `context/lib/testing_guide.md` §Concurrent order, §Resource bounds · read at 5fa1f39c7 · evidence: `research.md`

**Sequence:** first of the two `streaming-frame-bounds--` briefs. `streaming-frame-bounds--sh-eviction` builds in parallel once this brief's worst-frame report lands. Both precede `ready/E25--seamless-seam`.

## Problem
Developer-measured, 2026-12-12 (`research.md` §1). One lightmap-pool compaction held a frame for 186–192 ms on a level whose capped 4-layer pool holds 919 blocks, 891 of them mandatory, and for 36–54 ms on a second level with about 36 blocks per layer. The cause is how the copy-order planner picks the next block to land (`land_on`, `lightmap_pool/policy/copy_order.rs`): every turn re-scores every waiting block with `texels_in_the_way`, which scans every occupant of the layer, so the work grows as blocks² × occupants per layer. `WORK_PER_BLOCK` charges only `free_spot`, so that step is unbudgeted. `rendering_pipeline.md` §4 prices planning at up to 6 ms. After planning, 4–6 ms of `encoder.finish` over the repack's copy commands remains. Seamless seams (E25) resize pools during play, so compactions will get more frequent, not rarer. When this is done, no repack holds a frame: planning costs the frame thread a bounded hand-off, copies land a bounded slice per drain, and the pairs a compaction serves draw late for a few frames instead.

## Decisions
- **A late surface beats a hitch** (owner). In a game whose clock always runs, a brief flash of unlit or untextured world is less wrong than a held frame. A mandatory or visible pair whose room waits on a compaction stays a counted miss until the compaction lands. Divergence: `rendering_pipeline.md` §4 says mandatory and visible blocks are never refused and play never waits on a block. Such a pair is still never refused. What changes is that it may land some drains after it is ready. Promotion records the rule in §4 for every streamed resource.
- **Frame-thread streaming work is bounded** (owner; shared with `sh-eviction`). Per frame, whatever the level's size, and no frame-thread step grows faster than the work its drain does. Promotion captures it in §4 beside the rule above; whichever brief promotes first carries both.
- **Optimize, measure, then offload** (owner). Offloading unoptimized work turns a hitch into latency that grows as badly, plus background CPU beside the decode threads.
  - *Milestone 1.* The planner's selection and overlap queries are indexed, still on the frame thread. Output is identical for every input: the same copies in the same order, homes, stats, failures and budget spend.
  - *Checkpoint.* The proof route replays on the baseline and on milestone 1. The report proposes milestone 2's parameters: frames a plan may take, copies per drain.
  - *Milestone 2.* The two bullets below.
- **Compaction plans off the frame thread, against a snapshot.** A plan applies only if its pool's placements, layers and generation are the ones it was planned over; otherwise it is dropped whole and changes nothing. Until it lands, the pairs that asked for it start no growth and count as misses. A plan that finds no order lands as today's failure does: the demand is spent, the drain falls back to the downward pass for its pairs, then growth. §4's rule that copies are planned before the model changes holds: the model changes when a plan applies, never before.
- **A repack's copies spread across drains.** Downward or compaction, the copies reach the GPU in planned order, a bounded count per drain. Every slice leaves a valid layout: each table entry submitted with it addresses texels that slice or an earlier one put there. Divergence from §4 (Generations), where one drain's moves land in one submission: `encoder.finish` alone measured 3.5–3.7 ms for one compaction.
- **A failed drain still undoes whole.** A drain that fails mid-repack submits nothing, undoes its own changes, and leaves the repack at its last submitted slice. Model and GPU never sit at different layouts, and the eight-rollback decline (§4) finds every entry addressing valid texels.
- **Only compaction planning moves.** The downward pass still plans in the drain: it measured 0.3 ms at 891 residents and is one sort and one shelf pack. `WORK_PER_BLOCK` keeps its value, since a retune changes which layouts are found. Pool growth is untouched: no pool grew in the measured runs.
- **Layer placement.** Engine mechanism, no author or player control. The planner stays wgpu-free in `postretro-render-cpu`. The renderer owns the snapshot, the hand-off, the apply and every copy, and no wgpu call leaves the frame thread.
- **Work-count tests are the guardrail.** Tests count planner work, not time, so superlinear growth fails deterministically.
- **This brief builds the worst-frame report.** Camera-route playback reports, per CPU stage in the record, the worst unmarked route frame and what that frame's drains did. `sh-eviction` adds its own drain facts to it and depends on it.
- **Relation to `drafts/streaming-drain-time-budget`: orthogonal.** That draft budgets admitted install and leaves repack planning as forced work, reported and never charged. This brief bounds that forced work by other means and charges nothing to the admission budget. Its figure for repack planning, about 4–6 ms, is superseded by `research.md` §1.
- **Non-goals.**
  - Fixed all-resident homes for a pool whose cap binds. It would remove the first level's compactions, but it is a new placement mode and leaves the second level's.
  - E25's planned pool resizes. E25 owns them; they inherit these bounds.
  - Moving music's `open_streaming` off the game thread (`crates/audio/src/playable.rs`): one blocking open per music start, in another crate. A direct build.
  - Oversized first-item SH admission: `drafts/streaming-drain-time-budget` names cluster splitting as its follow-up.

## Acceptance
Pins live in `research.md` §5. Timing figures are measure-and-report; work counts and orderings pass or fail.

### Automated
**Milestone 1: same plans, bounded work**
- [ ] On the scale histories, the property-test pools and the capped synthetic pool (`research.md` §4), the indexed planner returns the reference planner's copies in order, with the same homes, stats and budget left; where the reference finds no order, so does it.
- [ ] A compaction landing N blocks does at most k·N rect-overlap tests and free-space probes, k a constant fixed in the test, on the capped synthetic pool at N near 900 and at twice that. The reference planner fails this row.
- [ ] A downward pass's allocator work on the same pool, at both sizes, stays under ceilings fixed in the test from its first counted run: a regression guard.

**Milestone 2: plan off the frame thread**
- [ ] The drain that asks for a compaction runs no copy-order step on the frame thread, and returns with the model unchanged by it (P1).
- [ ] The pairs that asked stay undropped and grow no pool while the plan is out. Each drawn block-frame of theirs counts in exactly one miss bucket, and they install in the drain the plan lands (P2).
- [ ] A plan that lands after its pool's placements, layers or generation changed is dropped: a from-empty reset, a growth, and any install or eviction that reached the pool each make it stale. No copy records, the model is as it stood, and a new plan starts only if demand still needs one (P3).
- [ ] Targets that change while a plan is out do not stale it: it applies, blocks that left the targets free afterwards, and new targets take room on the next demand pass (P4).
- [ ] At most one plan per pool is out. A second request for the same pool while one is out starts none (P5).
- [ ] A plan that finishes before the next drain applies in that drain, once (P6).
- [ ] A plan with no order lands as a failure: the demand is spent, one warning names the pool, and that drain falls back to the downward pass for its pairs, then growth (P7).
- [ ] Both pools planning or spreading at once proceed independently, and a block moved in both carries one table write with both addresses in each slice that moves it (P8).
- [ ] Unload, a level change and a declined stream each drop a plan in flight and end a repack between slices. Nothing of the old level stays referenced, and the next level's first drain is unaffected (P9).
- [ ] During Settling, a pair waiting on a plan keeps the settle unanswered until it installs or the timeout releases it, as today (P14).
- [ ] The synchronous preload that capture and tests use returns with its compaction planned and every copy submitted (P15).
- [ ] Walk-harness repeats with compactions in them agree exactly on late counts: there, a plan lands a fixed count of drains after its request (P16).
- [ ] The shared drain admits the same items, in the same order and bytes, with a plan out or a repack spreading as without: neither is charged to the budget (P17).
- [ ] Grep gate: the planning worker's code names no wgpu type.

**Milestone 2: copies spread**
- [ ] No drain records more copies than the per-drain bound, for a downward repack and for a compaction. After every slice each resident block samples its own texels, checked on the rect mirror and on the GPU pool-sample harness. Every copy crosses layers, and the spare is empty after the last slice (P10).
- [ ] A repack whose copies fit one slice, or that has none, completes in the drain it applies (P11).
- [ ] A drain that fails on slice k submits nothing and undoes its own installs and frees. The next drain resumes at slice k. Eight such drains decline streaming with every table entry addressing valid texels (P12).
- [ ] Between a repack's first and last slice, no pair lands in that pool and no rect a pending copy reads or writes is re-tenanted (P13).

**Report**
- [ ] The worst-frame report reads a playback record alone. Per CPU stage it lists the worst unmarked route frame, the row its interval is charged to, and that frame's drain facts: admitted bytes per resource, repack kind and copies, plan in flight, cold staging, pool growth. Window-close rows are flagged. `docs/camera-routes.md` describes the report and any new row field.

### Manual
- [ ] Baseline, milestone 1 and milestone 2 on the capped-pool playback run (`research.md` §4): GTX 1660 Super, release with `dev-tools`, frame-locked, both generated routes. Report the worst `lightmap_drain` frame, compactions, frames each plan took, copies per slice and late block-frames. After milestone 2, a `lightmap_drain` frame over the checkpoint's ceiling stops for the owner (`testing_guide.md` §Resource bounds).
- [ ] The same three runs on the Mac perf target, reported.
- [ ] Owner playtest of the capped-pool run: a compaction reads as a brief flash of late blocks at most, with no hitch.

## Path
- **Milestone 1 seams.** `Order::land_on`, `texels_in_the_way`, `covers_dst`, `rank_homes`, `free_spot`, `free_x_in_row`. The shape chosen: cache each waiting block's texels in the way and update only blocks a hop overlaps, over a coarse per-layer grid that `free_spot` can share. The rival is a per-layer interval structure: tighter, more code. Keep today's planner as the test reference, as `compose_plan_oracle.rs` does for compose. `free_spot` must still spend `rows²`, or the budget spend and so the output drift.
- **Deferred pairs.** `pairs_failed_last_drain` reads a pair deferred last drain, with demand unchanged, as a jam and skips every repack on the way to growth. A pair waiting on a plan must not read as one.
- **Milestone 2 seams.** Planning splits from applying at `plan_target_copies`: `pack_target` and `plan_copy_order` are pure over `CopyOrderInput`, and `commit_target` is the apply. `LightmapStreamState::drain` and `execute` own the hand-off and the slices. `upload_thread.rs` is a precedent for a renderer-owned worker, not a match: that thread creates GPU objects and this one must not.
- **Riskiest assumption.** That the model can sit at a mid-repack layout. `commit_target` replays shelves onto emptied layers; a parked block sits at a rect no shelf made. The first slice of milestone 2 proves a model that holds a parked layout, on rects, before any thread exists.
- **Rival for the gap.** Replan whenever the pool changed, with the pool free to change. It never delays an install, but under steady churn a plan may never land (Open questions).
- **Worker.** One renderer-owned thread, or a job on the level's decode pool, which the binary owns. The checkpoint's measurement decides.
- **Report.** A `stages` mode beside `memory` in `tools/playback_trace_reduce.py`; row fields in `playback/record/row.rs`. The scratch reducer that found this defect is described in `research.md` §3.
- **Checkpoints.** (1) Worst-frame report and the capped-pool run: baseline recorded. (2) Milestone 1, replay, parameters proposed. (3) Parked-layout model and copy slices on the frame thread. (4) Worker planning.

## Open questions
- While a plan is out or its copies are landing, does its pool hold still (no install, eviction or free lands there, each waiting pair a counted miss), or may it change and stale the plan? Recommended: hold still. A plan then always applies, and the hold is bounded by the checkpoint's figures. — owner — **blocks build** (milestone 2)
- Milestone 2's parameters, frames a plan may take and copies per drain: the executor proposes them from the checkpoint's measurement and reports them. — **delegated**
- Whether a production plan lands as soon as it is ready or at a fixed drain count. Fixed repeats exactly; ready lands sooner. The walk harness and model tests use a fixed count either way (P16). — **delegated**
- The miss bucket a compaction wait counts in: its own, or `deferred by the pool`. Its own names the lever. — **delegated**
- How the playback run gets a pool that compacts: a `dev-tools` launch seed capping each pool's first generation, or a generated stress fixture. The run must show compactions at 200 or more blocks per layer. — **delegated**
