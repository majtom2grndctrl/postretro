# streaming-frame-bounds--lightmap-pool: research

Measurements, source facts, fixtures and pins behind `index.md`. Source read at 5fa1f39c7. The measured build was `main` 8b26ec51d; the cited files are unchanged between the two.

## 1. Measurements

Diagnosed and reproduced 2026-12-12. Release with `dev-tools`, GTX 1660 Super (Vulkan), 1600×900 windowed, no vsync, frame-locked camera-route playback, 600 hold frames, production drain cap (8 MiB), `POSTRETRO_CPU_TIMING=1`, `POSTRETRO_GPU_TIMING=1`. Routes: `generate-camera-route --steps 300`, far-point and smoothed, default seed. Twelve runs over six levels: three engine fixtures and three levels from outside this repository, described here by their properties. The scratch artefacts are not kept; this section is the record.

**Levels that compact.**

| Level | Pool at the spike | Compactions per run | Worst `lightmap_drain` frame |
|---|---|---|---|
| A (external) | Lightmap pool capped at 4 layers plus the spare; 919 blocks, 891 mandatory, about 223 per layer; mask pool 3 layers | 2 | 186–192 ms |
| B (external) | Lightmap pool 29 layers, about 1,036 blocks, about 36 per layer; mask pool 17 layers, 630 items | 3 (far-point), 5 lightmap + 3 mask (smoothed) | 34–54 ms lightmap; 15–18 ms mask |

No engine fixture compacted: `campaign-test` ran one downward repack and no compaction, `reflection-probes-test` and `stress-warren-mini-glossy` none. No pool grew in any run: 197,822 route frames, 7,200 hold frames and every Settling. Every `lightmap_drain` row over 15 ms falls in the one 5 s streaming window that counted a compaction. Run medians were 4.1–6.3 ms per frame, so level A's spike is about 40 medians.

**Level A's two spike frames, instrumented replay** (ms; counts in brackets). The uninstrumented binaries reproduced them on the same frames at 200.6 and 185.9 ms.

| Step | Frame 2913 | Frame 5735 |
|---|---|---|
| Stage total (`lightmap_drain`) | 189.3 | 185.5 |
| `land_on` selection | 172.7 (891 calls, 29,967,918 overlap tests) | 173.7 (892 calls, 30,561,966) |
| `land_on` clearing (`clear_for`) | 1.3 | 1.3 |
| Parking (`clear_a_layer` → `free_spot`) | 8.0 (123 parks, 182 `free_spot` calls) | 4.1 (110 parks, 146 calls) |
| `rank_homes` | 0.7 | 0.6 |
| `pack_target` | 0.27 | 0.27 |
| Whole-demand downward pass (failed) | 0.32 | 0.34 |
| Victim walks before the repack | 0.06 | 0.03 |
| `commit_target` | 0.16 | 0.15 |
| Execute | 5.2 | 4.5 |
| — `encoder.finish` | 3.7 | 3.5 |
| — submit | 0.6 | 0.5 |
| Copies planned | 1,076 | 1,077 |
| Table writes | 891 | 892 |
| Budget spent | 12% (878,520 of 7,299,072) | 11% (828,108 of 7,307,264) |

The copies record on each of the lightmap pool's two planes, so `encoder.finish` covers about 2,150 copy commands. GPU time for the drain on those frames was 6.7–6.9 ms.

**Ruled out on those frames.** A second build order (TallestFirst found an order first try), a band-dropped retry, a drain-pairs layout, rollback, growth, texture allocation, and blocking. The pool's own install timer read within 0.1 ms of the stage, so validation, retirement release and the report rows cost nothing measurable.

**Level B, same mechanism, smaller.** Selection 19–22 ms and parking 6–19 ms per lightmap compaction. Parking is a larger share there, so indexing selection alone leaves it; the grid `free_spot` can share is what removes it.

**Growth law.** The cost tracks how many small blocks crowd one layer, not the level's total size. A large level with few blocks per layer is cheap; a small capped pool with hundreds per layer is not. `rendering_pipeline.md` §4's figure (up to 6 ms for a large compaction) came from a pool with about 9 blocks per layer.

**Inferred, not measured.** Indexing selection and the overlap test: level A about 190 → 10–15 ms, level B about 40 → 10–15 ms. The checkpoint measures it.

## 2. Source facts

- `StreamingStage::LightmapDrain` brackets one call, `Renderer::drain_lightmap_residency` (`session/level_streaming/hooks.rs`). It nests under `render_prep`.
- `LightmapStreamState::drain` plans (`LightmapPoolModel::plan_batch`), then `execute` records growth copies, repack copies, uploads and table writes into one encoder and submits once. On an execute error nothing was submitted and `abort_drain` rolls the journal back to the drain's start.
- `plan_drain_inner` clears the journal at each drain's start, so the journal's scope is one drain.
- `place_never_refused`: first try, rollback, `repack_for` each short pool, then `place_with_growth`. `repack_with` runs the whole-demand downward pass, then `compact`, then the drain-pairs downward pass. `pairs_failed_last_drain` skips every repack for pairs deferred last drain when demand has not changed.
- `compact_with`: `sort_demand`, `try_layout` (`pack_target` on a scratch `BlockPool`, then `plan_target_copies` → `plan_copy_order`), then `commit_target`. Packing and copy order touch no model state; `commit_target` is the only writer. A failed layout spends the demand through `spend_compaction`, journalled as `CompactionGate`.
- `plan_copy_order` is pure over `CopyOrderInput` (the moves, the layer count, the edge) and its scratch. It tries two build orders. Its hop list is a valid layout after every hop: it simulates the pool hop by hop.
- `land_on` picks, each turn, the waiting block with the fewest `texels_in_the_way`. That function filters the layer's whole occupant list through `covers_dst`. `rank_homes` does a similar scan per open layer through `lies_on_target`. Neither subtracts from `work_left`; only `free_spot` does, by `rows²`.
- The downward pass (`repack_downward`) sorts residents, releases them all and re-allocates each through the shelf allocator. `schedule_repack_copies` orders its copies per destination layer: out to the spare, in from above, back from the spare.
- **Growth.** A ready mandatory or visible pair grows a pool only after band eviction and every repack failed (`place_with_growth`). The drain's first growth sizes through `growth_reserve_layers`, whose `targeted_demand_layers` shelf-packs every never-refused item of the pool from scratch. `execute` then creates the new generation (`PoolTextures::new`, one texture per plane at the new layer count) and records one `copy_layers_into` command per plane over every live layer, in the drain's one submission. `PoolGeneration::replace` makes it live and retires the old generation until its submitted work is done. No growth ran in any measured run, so its frame cost is unmeasured.
- **Generation cost in wgpu** (30.0.1, read 2026-12-12). `create_texture` allocates eagerly: wgpu-core's part is constant, and the hal allocates and binds memory under its allocator lock. A texture larger than gpu-allocator's block, 128–256 MiB under the default hints, gets a block of its own, a driver allocation; a 2048² `Rgba16Float` layer is 16 MiB. Layers a copy never wrote are zeroed by wgpu's lazy init in the first submission that binds the texture, as buffer-to-texture copies: GPU work equal to their bytes. Dropping the retired generation destroys its texture and frees its block synchronously, on the frame thread today (`release_completed`). The upload thread holds the device and queue, already creates level-build buffers, textures and pipelines, and runs jobs first in, first out. Allocation times on the 1660 Super and the Mac were not measured.
- **Cross-pool coupling.** Every block has a half in both pools, and `release` frees every placed half (`policy/journal.rs`). A band item a repack leaves unseated drops its whole block from both pools (`drop_unseated_band`, `policy/repack.rs`). `placement.rs` runs each short pool's `repack_for` in turn within one drain, which is why that is safe today.
- **Frame-thread writes into a pool.** `set_target` frees a block whose target goes `None`; the demand pass writes the compaction gate and reservations (`placement.rs`); each drain's `release_retirement` (`policy.rs`, called from `lightmap/stream.rs`) writes the pool's retiring flag. The demand pass runs only in a drain whose targets changed (`demand_changed`, `placement.rs`).
- **Demand pass.** Once a compaction is spent, `reopen_compaction` packs the whole targeted demand through `targeted_demand_layers` to decide whether to reopen it, and `hold_room_for_demand` walks every pool item (`policy/reservation.rs`). Applying a compaction, `commit_target`, returns all room, releases every resident and replays the whole target (`policy/compaction.rs`): 0.16 ms at 891 residents.
- **Deferred pairs.** A deferred pair's payload returns to the controller, goes back to Ready and is offered to the shared drain every drain (`lightmap_streaming/drain.rs`). A refused band block becomes requestable again only when a later report's headroom grows past it.
- `first_generation_override` (`lightmap_pool/static_plan.rs`) caps a pool's first generation. Capture scenes and the walk harness set it; playback has no way to.
- The renderer already runs a worker thread (`upload_thread.rs`). `postretro-render-cpu` holds no wgpu types, so the planner can run on any thread.

## 3. Worst-frame report: what the scratch reducer did

The defect was found with a one-off reducer over the playback record and the run's telemetry. The report this brief builds makes that repeatable. What it did, and what the report should keep:

- Row k's `interval_us` runs from frame k−1's start to frame k's, so it is charged to frame k−1 (`playback/record/mod.rs`, `rendering_pipeline.md` §12 Reducer). The CPU split and drain fields on row k are frame k's own.
- Per run: median, p99 and max interval over unmarked route rows, and the ten worst rows with the charged frame's CPU stages and drain fields.
- Rows whose frame is a multiple of 120 carry the playback window's close (log lines, telemetry, memory snapshot) in their interval, unmarked. Six or seven of level A's worst ten were such rows. The report flags them and gives figures with and without them.
- The record's rows already carry `lightmap_drain`, `lightmap_residency` and `render_sh_drain` per frame. They carry no repack kind, copy count or eviction count, so the reducer joined 5 s telemetry windows to guess which frame compacted. Row fields for those facts remove the guess.

Other worst-frame causes it surfaced, none in this brief's scope: SH eviction bursts and oversized SH first items (`streaming-frame-bounds--sh-pool`), one 398 ms interval on `campaign-test` whose charged frame did 2.6 ms of CPU (unexplained, outside the recorded frame), and a blocking file open when music starts.

## 4. Fixtures

No engine fixture reproduces the compaction or grows a pool, so this brief makes three setups.

- **Capped synthetic pool (automated rows).** A model-level pool in `postretro-render-cpu`'s compaction scale tests: the hallway block mix (`compaction_fixtures/hallway_block_extents.txt`) drawn to about 900 blocks in 4 layers plus the spare, 97% mandatory, with a history that cycles a few dozen band blocks so the pool fragments and a ready pair forces a compaction. A second size doubles the block count at half the extents. It needs no GPU and no bake.
- **Stress-map playback run (manual rows).** A map generated by `tools/gen_stress_map.py`, dense in small lightmap blocks, so its walk compacts with 200 or more blocks per layer (owner, 2026-12-12). Block count is the load that grows with levels, so the map carries it rather than a launch cap. Size the map to bake in minutes: one large generated map's lightmap bake was estimated at about 11 hours.
- **Grown stress-map run (manual rows).** The same map with each pool's first generation seeded small, so its walk grows. Playback has no way to set `first_generation_override` today, so this brief adds a `dev-tools` launch seed for it. The seed proves growth only; it never stands in for the compaction run.

## 5. Pins

| Id | Scenario | Ordering | Expected |
|---|---|---|---|
| P1 | A drain's pair needs a repack | Request drain | No downward pass, packing, copy-order step or pool copy on the frame thread; model unchanged by the repack |
| P2 | Pairs wait on a repack | Drains between request and the last slice | Pairs kept by the renderer, not offered or charged again; no growth; one miss bucket per drawn block-frame; installed in the drain the last slice lands |
| P3 | Pools held while a plan is out | An install, eviction, free or growth would reach either pool; or a from-empty reset | Nothing reaches either pool; a reset drops the plan whole, no copy, new plan only if still needed |
| P4 | Targets change while a plan is out | Target delta before landing, placements unchanged | Delta queued; plan applies; queued changes apply after, a bounded number per drain; departed blocks free, new targets take room |
| P5 | Second request, same level | Request while a plan is out | No second plan; the one plan covers every pool short in its drain |
| P6 | Fast plan | Plan done before the next drain | Applies in that drain, once |
| P7 | No layout | The chain lands with none | Compaction demand spent, one warning, pairs to growth at the size the chain returned |
| P8 | Both pools repack | Both pools short in one drain | One plan runs both chains in today's order; a block moved in both has one table write per slice that moves it |
| P9 | Level ends | Unload, level change or decline with a plan or generation in flight, or a repack or growth between slices | Plan and generation dropped, repack or growth ended; no reference to the old level once the worker's next cancel check passes; next level unaffected |
| P10 | Copies spread | Slices on consecutive drains | Per-drain bound held; every block samples its own texels after each slice; spare empty at the end |
| P11 | Small repack | Copies fit one slice, or none | Completes in the applying drain |
| P12 | Drain fails mid-repack or mid-growth | Failure on slice k | Nothing submitted; drain's own changes undone; resumes at slice k; decline leaves entries valid |
| P13 | Pool mid-repack or mid-growth | A ready pair, eviction, repack or growth between first and last slice | Nothing reaches that pool; no pending copy's rect re-tenanted |
| P14 | Settling | A settle-set pair waits on a plan | Settle unanswered until it installs or the timeout releases |
| P15 | Synchronous preload | Capture or a test preloads a view that needs a repack or growth | Returns with the plan applied, any growth live and every copy submitted |
| P16 | Walk harness | Repeated runs with repacks | Plan lands a fixed count of drains after its request; late counts agree exactly |
| P17 | Admission | A drain with a plan out, or a repack or growth spreading | Nothing charged for repack, growth or waiting pairs; the level's lightmap items not offered during a hold; every other item admitted as without |
| P18 | Growth asked | The drain whose chain failed, then drains until the generation arrives | No texture created and no demand packed on the frame thread; creation runs ahead of queued level-load jobs; pairs count as misses until the swap |
| P19 | Growth spread | Layer slices on consecutive drains, then the swap | Per-drain layer bound held; draws sample the old generation until the swap drain; every block samples its own texels on both sides; old generation retires after its submitted work |
| P20 | Unwritten layers and the retired generation | Swap's first frame; the retirement completing | Every layer written before the swap, by a copy or the zeroing, its GPU work per frame under the slice bound, so its first binding submission zeroes nothing; the retired generation dropped off the frame thread |
| P21 | Retirement completes during a hold | Swap; a repack request; the retired generation's work completes | Bytes leave the meter that drain; the retiring state clears with no write the worker reads; the first growth decision after the hold reads it cleared |
| P22 | One block's target changes twice in a hold | Removed then re-targeted, or re-targeted then removed, before the plan lands | Only the net change applies: removed then re-targeted stays resident, no free, eviction or table write; re-targeted then removed frees after the plan, at its post-plan home |
| P23 | Queued changes, then quiet | A delta during the hold; the plan lands; no later delta | The demand pass runs once the queued changes apply; new targets hold room before band pairs take it |
| P24 | Pairs deferred only by a hold | First drain after the hold, demand unchanged since the last delta | Not read as a jam: the repack chain is tried before growth |
| P25 | The request drain | Band pairs would seat after the request; or the drain fails before its submit | Nothing lands in either pool after the request; the request goes out only once the drain submits; a failed request drain sends none, and the next drain asks once |
| P26 | Result outlives its request | A reset drops request A; request B goes out; A's result arrives first | A's result is dropped off the frame thread and never applies; B applies only on its own result |
| P27 | Reset during a growth | From-empty reset before the swap, the generation requested, created or mid-spread | Generation dropped; the model's layers return to the live generation's count, pairs placed past them forgotten; no entry or placement addresses a layer the live generation lacks |
| P28 | Generation never live | Reset, decline, unload or level change, mid-creation or mid-spread | Its textures drop off the frame thread |
| P29 | Retired generation and the next growth | Next growth requested before the retired generation's work completes or its drop runs | Retired generation leaves the frame thread only once its work is done; the next creation starts only after that drop; at most two generations of a pool exist |
| P30 | Reports during a growth | Drains between a growth request and its swap | Layers, band headroom and the grew flag read the live generation; the growth warning logs once, at the swap; no refused band block re-requested on layers not yet live |
| P31 | Growth after a jam | Pairs jam behind a retiring generation or the device limit; it clears; demand unchanged | The growth takes the last failed chain's size, floored at what the pairs need; no demand packed on the frame thread |
| P32 | Busy worker | A plan requested while the worker or a level load's decode jobs are busy | Lands within the frames a plan may take, counted from its request |
| P33 | Result not ready | Production, fixed-count or ready landing | No drain waits on the worker or the upload thread; the result lands at the first drain after it is ready; only the synchronous preload and test harnesses wait |
| P34 | Small growth | Live layers fit one slice | Layer copies, the waiting pairs' uploads and table writes, and the swap land in the drain the generation arrives |
| P35 | Applying a plan | The plan lands; slices on the following drains | Frame-thread model work per drain grows with the slice, not the pool |
| P36 | Band pairs during a hold | A band pair would be offered while its level's pools are held | Not offered during the hold; offered again in the drain it ends; no refusal recorded against it |
| P37 | Demand pass | Targets change in a drain | No demand packed and no whole pool walked on the frame thread; room held for the changed targets alone |
| P38 | Failed plan with queued changes | Targets change during a hold; the plan lands as a failure | Spend and growth at the chain's size first; queued changes and their demand pass apply after |
| P39 | Reset or unload while the worker reads | A from-empty reset or unload with a plan out | The frame thread waits on nothing and lets go that drain; the worker stops at its next cancel check; the old pools drop off the frame thread |

## 6. Commitments touched

- `rendering_pipeline.md` §4, Bounded lightmap pool: *Compaction order* (copies planned before the model changes), *Repack cost* (names both levers this brief pulls, and the figures it supersedes), *Generations* (one drain's growth copies and moves in one submission), *Growth* (sizing and trigger kept; where its work runs changes), and the paragraph that mandatory and visible blocks are never refused and play never waits on a block. Promotion rewrites *Repack cost* and records the two owner rules.
- `large-map-spatial-residency.md`'s no-pop-in rule (owner, 2026-09-28): a miss fallback cannot stand in for residency on interior maps. The late-surface rule is an exception to it, bounded by the hold ceiling; promotion records it there, as E25 does for its accepted misses.
- `plans/done/spatial-residency--lightmap-bounded-pool`: introduced compaction and its manual row "Repack cost. Worst-case frame time and rate of each repack kind recorded on the hallway. A visible hitch goes to the owner." This is that hitch.
- `drafts/streaming-drain-time-budget`: its non-goal keeps repack planning outside the admission budget, at "about 4–6 ms". The mechanism does not conflict; the figure is stale. Both briefs add fields to playback rows, so whichever builds second rebases on the other's row shape.
- `ready/E25--seamless-seam`: keeps "lightmap repack and compaction … outside the cap, as today", and adds planned resizes that copy whole pools during play. It needs an amendment naming these bounds, and one stating that two loads' repack slices share one per-frame bound.
- `drafts/lightmap-stage-sizing`: a bake-time spike. Unrelated despite the name.

## 7. Options weighed

1. **Index the selection** (milestone 1). Output-identical, low risk.
2. **Fixed all-resident homes when the cap binds.** Removes level A's compactions; level B unchanged; a new placement mode. Non-goal.
3. **Charge all planner work to the budget, or cap planning time.** Bounds the spike by missing layouts that exist, which costs rollbacks and growth. Rejected: it trades a hitch for memory.
4. **Plan every repack off the frame thread and spread copies** (milestone 2). Removes the spike at any scale; costs late blocks and a multi-drain repack state. Builds whatever the checkpoint shows: frame-thread CPU will be contested by AI and by features not built yet (owner, 2026-12-12).
5. **Keep the downward pass on the frame thread.** 0.3 ms at 891 residents, and pairs install in the drain that asks. Rejected: its sort and re-allocation grow with residents, against the bounded rule.
6. **Leave the pool free to change while a plan is out**, dropping stale plans. Never delays an install. Rejected (owner, 2026-12-12): under steady churn, which fast traversal makes, a plan may never land.
7. **Leave growth as it is**, on the evidence that no measured run grew. Rejected (owner, 2026-12-12): growth is §4's net for demand the bound does not model, E25 leans on it while a second level is held, and its allocation and copy grow with the pool.
8. **Create the generation on the frame thread unless the checkpoint shows creation slow.** wgpu-core's part is constant, and a small generation fits an existing memory block in microseconds. Rejected (owner, 2026-12-12): a large generation is a driver allocation of its own, untimed on either perf target, and a bottleneck that can be predicted is bounded now.
9. **A resumable planner time-sliced on the frame thread.** Loses no layouts, unlike option 3, and stays within a per-frame bound. Excluded by the offload decision (owner, 2026-12-12): the work leaves the frame thread rather than spreading across it.
10. **Copy the pool for the worker.** A memory copy with no search, but a frame-thread step that grows with the pool, the bounded rule's one exception. Rejected (owner, 2026-12-12): the hold already makes the pool immutable, so the worker reads it in place and the rule keeps no exception.
11. **Hold each pool alone, one plan per pool.** Lets the other pool's pairs keep installing. Rejected (owner, 2026-12-12): every pair has a half in both pools, so one pool's hold already stops the level's pair installs, and two plans out at once could free each other's blocks through a band drop.
12. **Snapshot targets for the worker.** Keeps target changes flowing during a hold. Rejected (owner, 2026-12-12): a copy that grows with the level; target changes queue instead and apply a bounded number per drain once the hold ends.
13. **Re-offer waiting pairs every drain**, as today. Rejected (owner, 2026-12-12): every re-offer is charged again and crowds the drain, so a hold would cost admission as well as time.
