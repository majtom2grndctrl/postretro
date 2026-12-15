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
- **Cross-pool coupling.** Every block has a lightmap half, and a mask half for each plane it stores; a level may have no mask pool (`policy.rs`). `release` frees every placed half (`policy/journal.rs`). A band item a repack leaves unseated drops its whole block from both pools (`drop_unseated_band`, `policy/repack.rs`). `placement.rs` runs each short pool's `repack_for` in turn within one drain, which is why that is safe today.
- **Frame-thread writes into a pool.** `set_target` frees a block whose target goes `None`; the demand pass writes the compaction gate and reservations (`placement.rs`); each drain's `release_retirement` (`policy.rs`, called from `lightmap/stream.rs`) writes the pool's retiring flag. The demand pass runs only in a drain whose targets changed (`demand_changed`, `placement.rs`).
- **Demand pass.** Once a compaction is spent, `reopen_compaction` packs the whole targeted demand through `targeted_demand_layers` to decide whether to reopen it, and `hold_room_for_demand` walks every pool item (`policy/reservation.rs`). Applying a compaction, `commit_target`, returns all room, releases every resident and replays the whole target (`policy/compaction.rs`): 0.16 ms at 891 residents.
- **The drain contract.** The renderer's applied targets equal the controller's `sent` at every outcome: `sent` moves when the batch is built, the outcome is judged against it, and a violation is fatal (`lightmap_streaming/drain.rs`, `session/level_streaming/sessions.rs`). A renderer-side queue of target changes breaks it for the whole hold: a band block raised to mandatory during a hold is evicted by the plan's band drop. `pending_delta` accumulates and nets target changes against `sent` (`drain.rs`).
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
- **Grown stress-map run (manual rows).** The same map with each pool's first generation seeded small, so its walk grows. Playback has no way to set `first_generation_override` today, so this brief adds a `dev-tools` launch seed for it.
- **The compaction runs use the seeded map (owner, 2026-12-13).** No generated map compacts at its own pool sizing. The compiler sizes a pool at 5/4 of a bound that sits about 1.5× above the peak demand on generated rooms, and a larger map only gets a larger pool. Seeded at `2,2`, the stress map's pool grows once to 4 layers, the size the engine's growth picks, and then compacts on every route at 280–360 blocks per layer. The seed sets no block count. One set of seeded runs serves both manual rows.

## 5. Pins

| Id | Scenario | Ordering | Expected |
|---|---|---|---|
| P1 | A drain's pair needs a repack | Request drain | No downward pass, packing, copy-order step or pool copy on the frame thread; model unchanged by the repack |
| P2 | Pairs wait on a repack | Drains between request and the last slice | Pairs return to the controller, not offered to the shared drain again; no growth; the hold's miss bucket per drawn block-frame; ride the first batch after the hold uncharged and install in the first drain after the outcome that ends it |
| P3 | Pools held while a plan is out | An install, eviction, free or growth would reach either pool; or a from-empty reset | Nothing reaches either pool; a reset drops the plan whole, no copy, new plan only if still needed |
| P4 | Targets change during a hold | Target changes before the plan lands, including a block removed then re-targeted | No target or pair sent while held; the delta nets against what was sent and goes whole in the first batch after; the re-targeted block stays resident, no free; every outcome passes validation; a same-generation batch into a held renderer is a contract error |
| P5 | Second request, same level | Request while a plan is out | No second plan; the one plan covers every pool short in its drain |
| P6 | Fast plan | Plan done before its landing drain | Applies in that drain, once |
| P7 | No layout | The chain lands with none | Compaction demand spent, one warning, growth requested at the size the chain returned, reserving room for the pairs that asked |
| P8 | Both pools repack | Both pools short in one drain | One plan runs both chains in today's order; a block moved in both has one table write per slice that moves it |
| P9 | Level ends | Unload, level change or decline with a plan or generation in flight, or a repack or growth between slices | Plan and generation dropped, repack or growth ended; no reference to the old level once the worker's next cancel check passes; next level unaffected |
| P10 | Copies spread | Slices on consecutive drains | Per-drain bound held; every block samples its own texels after each slice; spare empty at the end |
| P11 | Small repack | Copies fit one slice, or none | Completes in the applying drain |
| P12 | Drain fails mid-repack or mid-growth | Failure on slice k | Nothing submitted; drain's own changes undone; resumes at slice k; a failed landing drain keeps its plan (P49); decline leaves entries valid |
| P13 | Pool mid-repack or mid-growth | A ready pair, eviction, repack or growth between first and last slice | Nothing reaches that pool; no pending copy's rect re-tenanted |
| P14 | Settling | A settle-set pair waits on a plan | Settle unanswered until it installs or the timeout releases |
| P15 | Synchronous preload | Capture or a test preloads a view that needs a repack or growth | Returns with the plan applied, any growth live, every copy submitted and every pair it read installed (P47) |
| P16 | Fixed landing | Repeated walk-harness and model-test runs with repacks | Plan lands a fixed count of drains after its request; late counts agree exactly |
| P17 | Admission | A drain with a plan out, or a repack or growth spreading | Nothing charged for repack, growth or waiting pairs; the level's lightmap items not offered during a hold; waiting pairs ride their batch uncharged; every other item admitted as were those items absent from the offer |
| P18 | Growth asked | The drain whose chain failed, then drains until the generation arrives | No texture created and no demand packed on the frame thread; creation runs ahead of queued level-load jobs; pairs count as misses until the swap |
| P19 | Growth spread | Layer slices on consecutive drains, then the swap | Per-drain layer bound held; draws sample the old generation until the swap drain; every block samples its own texels on both sides; old generation retires after its submitted work |
| P20 | Unwritten layers and the retired generation | Swap's first frame; the retirement completing | Every layer written before the swap, by a copy or the zeroing, its GPU work per frame under the slice bound, so its first binding submission zeroes nothing; the retired generation dropped off the frame thread |
| P21 | Retirement completes during a hold | Swap; a repack request; the retired generation's work completes | Bytes leave the meter that drain; the retiring state clears with no write the worker reads; the first growth decision after the hold reads it cleared |
| P22 | Drain fails while held | A slice or apply drain fails during a hold | The controller owes no target reset; its next batch is held as before |
| P23 | Pairs deferred only by a hold | First drain after the hold, demand unchanged since the last delta | Not read as a jam: the repack chain is tried before growth, unless the hold's own chain failed at the device limit (P48) |
| P24 | The request drain | Band pairs would seat after the request; or the drain fails before its submit | Nothing lands in either pool after the request; the request goes out only once the drain submits; a failed request drain sends none and keeps none of its pairs, which return to the controller; the next drain asks once |
| P25 | Result outlives its request | A reset drops request A; request B goes out; A's result arrives first | A's result is dropped off the frame thread and never applies; B applies only on its own result |
| P26 | Reset during a growth | From-empty reset before the swap, the generation requested, created or mid-spread | Generation dropped; the model's layers return to the live generation's count, pairs placed past them forgotten; no entry or placement addresses a layer the live generation lacks |
| P27 | Generation never live | Reset, decline, unload or level change, mid-creation or mid-spread | Its textures drop off the frame thread |
| P28 | Retired generation and the next growth | Next growth requested before the retired generation's work completes or its drop runs | Retired generation leaves the frame thread only once its work is done; the next creation starts only after that drop; at most two generations of a pool exist |
| P29 | Reports during a growth | Drains between a growth request and its swap | Layers, band headroom and the grew flag read the live generation; the growth warning logs once, at the swap; no refused band block re-requested on layers not yet live |
| P30 | Growth after a jam | Pairs jam behind a retiring generation or the device limit; it clears; demand unchanged | The growth takes the last failed chain's size, floored at what the pairs need; no demand packed on the frame thread |
| P31 | Busy worker | A plan requested while the worker or a level load's decode jobs are busy | Picked up ahead of every queued decode or level-load job; a job already running is the most it waits behind. Frames per plan are reported by the manual run |
| P32 | Result not ready | Production, or a harness plan past its fixed count; a generation not yet arrived | No drain waits on the worker or the upload thread; the result lands at the first drain after it is ready; only the synchronous preload and test harnesses wait |
| P33 | Small growth | Live layers fit one slice | Layer copies and the swap land in the drain the generation arrives; the waiting pairs seat in the first drain after, in the room the growth reserved |
| P34 | Applying a plan | The plan lands; slices on the following drains | Frame-thread model work per drain grows with the slice, not the pool |
| P35 | Band pairs during a hold | A band pair would be offered while its level's pools are held | Not offered during the hold; offered again in the first drain after the outcome that ends it; no refusal recorded against it |
| P36 | Demand pass | Targets change in a drain | No demand packed and no whole pool walked on the frame thread; room held for the changed targets alone |
| P37 | Reset or unload while the worker reads | A from-empty reset or unload with a plan out | The frame thread waits on nothing and lets go that drain; the worker stops at its next cancel check, at most k planner work units after the flag; the old pools drop off the frame thread |
| P38 | Reset between a repack's slices | From-empty reset after the plan applied, before its last slice | The repack ends at its last submitted slice: no later slice records, parked blocks in the spare are forgotten, and the reset drain's pairs may take any rect |
| P39 | One pool's chain finds a layout, the other's fails | The plan covers both pools | The layout applies and its slices run; the other pool grows at the size its chain returned, in the same hold. The pairs install once both have landed: the repack's last slice and the growth's swap |
| P40 | Room held after a growth or a free | The drain that seats pairs past the old layers; the swap drain; a departure frees room | No whole pool walked on the frame thread; targets still without room retry a bounded number per drain |
| P41 | Back-to-back failing holds | A pool's chain failed at the device limit; the camera moves, so targets change every drain | No plan, and no other pool's plan runs its chain, until a mandatory or visible block in it leaves the demand while resident (departure or demotion to band) or demand falls by at least one layer's texels below its value at the failure; band departures lift nothing; its pairs defer meanwhile; failing holds at the limit number at most the layers shed plus those mandatory and visible exits |
| P42 | Request drain with pairs that fit alone | Some pairs of the drain would seat without a repack, the rest need one | Mandatory and visible pairs that waited a hold seat first; every other pair waits on the plan; the plan's input equals today's chain input after the waiters' placements |
| P43 | Walks the milestone takes in | A rollback; a failed drain's whole target reset; a mid-level from-empty reset; lifting refusals | Each step's work per drain bounded, counted at N and 2N |
| P44 | Waiting pairs beside a pair that needs a plan | First drain after a hold; the waiters have room; a pair offered fresh needs a repack or growth | The mandatory and visible waiters install in that drain; only the fresh pair waits on the new plan |
| P45 | Hold with an idle controller | Every drain between the request and the last slice, with no target change and no ready pair | The controller still parks one batch per frame, empty of targets and pairs; the renderer drains it, the plan lands, each slice records, and the hold ends |
| P46 | Deferral with no hold | A pair deferred behind a retiring generation or at the device limit, in an outcome that reports no hold | Offered and charged again as today; only a held outcome's deferrals ride uncharged |
| P47 | Synchronous preload across a hold | The preload's drain requests a repack or growth | The preload waits out the plan, slices and swap, then sends the pairs that waited; returns with every pair it read installed, none deferred |
| P48 | Hold whose own chain failed at the device limit | The chain fails; the growth it needs lies past the limit; the hold ends; demand unchanged | No new plan: P41 holds and the pairs defer |
| P49 | Landing drain fails | The drain that applies a plan or a failed plan's growth request fails | The plan is kept and applies in the next drain; the hold stays out; the controller owes no target reset |
| P50 | Plan overruns its count | Walk harness or model test; the worker returns the plan after its fixed drain count has passed | Lands in the first drain after it is ready; the overrun is reported; no drain waits on the worker |
| P51 | Waiters beside the post-hold delta | First drain after a hold; the delta targets new mandatory blocks with no room; a waiter's half in the pool its plan did not repack holds no reserved room | The delta's target changes and frees apply, then the waiters seat, then room is held for the changed targets; no reservation the delta makes takes a waiter's room |
| P52 | From-empty reset spread over drains | A mid-level from-empty reset whose frees, entry writes or target applies land over several drains | No entry of the old residency addresses a rect a new pair took, in any submission; after every outcome the targets the renderer applied equal the ones the controller sent; the reset drain's pairs still take any rect (P38) |
| P53 | Band waiter beside fresh pairs | First drain after a hold; a band pair that waited rides beside a fresh mandatory pair whose first try evicts band blocks | Mandatory and visible waiters seat before the first try; the band waiter seats in band order after every never-refused pair; every drained pair is reported once, and the controller accepts the outcome |
| P54 | Plan beside a gated pool | A drain short in a pool gated at the device limit and in the other pool | The plan runs the other pool's chain alone; the gated pool's chain does not run and its gate stands |

## 6. Commitments touched

- `rendering_pipeline.md` §4, Bounded lightmap pool: *Compaction order* (copies planned before the model changes), *Repack cost* (names both levers this brief pulls, and the figures it supersedes), *Generations* (one drain's growth copies and moves in one submission), *Growth* (sizing and trigger kept; where its work runs changes), and the paragraph that mandatory and visible blocks are never refused and play never waits on a block. Promotion rewrote *Repack cost* and recorded the two owner rules.
- `large-map-spatial-residency.md`'s no-pop-in rule (owner, 2026-09-28): a miss fallback cannot stand in for residency on interior maps. The late-surface rule is an exception to it, bounded by the hold ceiling; promotion recorded it there, as E25 does for its accepted misses.
- `plans/done/spatial-residency--lightmap-bounded-pool`: introduced compaction and its manual row "Repack cost. Worst-case frame time and rate of each repack kind recorded on the hallway. A visible hitch goes to the owner." This is that hitch.
- `drafts/streaming-drain-time-budget`: its non-goal keeps repack planning outside the admission budget, at "about 4–6 ms". The mechanism does not conflict; the figure is stale. Both briefs add fields to playback rows, so whichever builds second rebases on the other's row shape.
- `ready/E25--seamless-seam`: keeps "lightmap repack and compaction … outside the cap, as today", and adds planned resizes that copy whole pools during play. It needs an amendment naming these bounds, and one stating that two loads' repack slices share one per-frame bound. Seams more, the same for both pools: which cap growth and resize copies charge (E25 charges its resize copies to the install cap; growth slices here are uncharged), and how a growth meets the fit guard: a growth waiting for the second level's pools to release holds this level past the hold ceiling by design, and a spread lengthens the guard's wait.
- `boot_sequence.md` §2 (Upload thread): load sets only, on resources not yet published, in arrival order, unpaced. Growth adds an in-play lane, paced zeroing and the drop of a generation that served draws; promotion named them in the thread inventory row and the upload-thread paragraph.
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
9. **A resumable planner time-sliced on the frame thread.** Loses no layouts, unlike option 3, stays within a per-frame bound, needs no thread, and repeats exactly. The strongest rival: milestone 1, this planner and copy slices. Excluded by the offload decision (owner, 2026-12-12): the work leaves the frame thread rather than spreading across it.
10. **Copy the pool for the worker.** A memory copy with no search, but a frame-thread step that grows with the pool, the bounded rule's one exception. Rejected (owner, 2026-12-12): the hold already makes the pool immutable, so the worker reads it in place and the rule keeps no exception.
11. **Hold each pool alone, one plan per pool.** Lets the other pool's pairs keep installing. Rejected (owner, 2026-12-12): a pair installs only when every half seats, so one pool's hold already stops the level's pair installs, and two plans out at once could free each other's blocks through a band drop.
12. **Snapshot targets for the worker.** Keeps target changes flowing during a hold. Rejected (owner, 2026-12-12): a copy that grows with the level; the controller holds target changes instead.
13. **Re-offer waiting pairs every drain**, as today. Rejected (owner, 2026-12-12): every re-offer is charged again and crowds the drain, so a hold would cost admission as well as time.
14. **Raise the copy bound to keep a long repack under the hold ceiling.** Rejected (owner, 2026-12-12): the ceiling gates measured content; a hold past it is reported and stops for the owner.
15. **A fixed pause in drains after a failed plan.** Rejected (owner, 2026-12-12) for no plan at the device limit until a mandatory or visible block leaves or demand falls by a layer: a pause still re-holds on every expiry while the camera moves, and any fall in demand would re-hold on every drain of a slow retreat. Any departure was rejected too (owner, 2026-12-13): a device-limit failure already counts every band block as gone, so a band exit cannot change the chain's verdict, and band blocks leave on most drains of fast movement.
16. **Seat request-drain pairs that fit alone before the request.** Fewer late surfaces. Rejected (owner, 2026-12-12): the worker would plan from input today's chain never sees, and the plan-identity row loses its reference. Mandatory and visible pairs that waited a hold are the exception and seat first (owner, 2026-12-12): otherwise a fresh pair needing a plan makes them wait again, hold after hold. A band waiter seated first could be evicted by that drain's first try and reported neither installed nor evicted, which the controller rejects, so band waiters keep band order (owner, 2026-12-13).
17. **Name the remaining level walks as known exceptions.** Rejected (owner, 2026-12-12): the bounded rule admits none, so milestone 2 takes them in.
18. **Queue target changes in the renderer during a hold**, applying them after. Rejected (owner, 2026-12-12): the controller judges each outcome against the targets it sent, so a queued change makes a refusal or band eviction fatal. A side structure the plan never reads is the same queue: `set_target` frees, returns room and flags demand (`journal.rs`).
19. **Keep waiting pairs' payloads in the renderer.** Rejected (owner, 2026-12-12, reversing round 1's placement): a from-empty reset, a target change or a failed drain each need a rule for payloads the controller no longer sees; returning them to the controller, uncharged, keeps the no re-offer, no re-charge decision with no new rule.
20. **Land production plans a fixed count of drains after their request.** Repeatable late counts. Rejected (owner, 2026-12-13): in play, reads already complete when the decode pool finishes them, so late counts depend on timing whatever the landing rule; only the walk harness replays reads in order, and it keeps the fixed count. Players feel the latency; co-op shares no render state.
21. **Charge waiters first after a hold, as `sh-pool` does.** Not taken (owner, 2026-12-13): lightmap blocks are small and no post-hold burst is measured; the report measures that drain, and a charge, if measured necessary, belongs in the controller.
22. **One per-frame streaming budget both drains charge.** An idle drain's share goes to the other. Rejected (owner, 2026-12-13): the drains count work in different units, lightmap in layers and copies, SH in eviction work, slots and row bytes, and the bound resource is CPU on one target and GPU on another, so one budget needs a cost model tuned per target and an arbiter between two controllers. A split's idle share costs late frames, not a hitch, and the late counts show it.
23. **Count a hold's waiters in `deferred by the pool`.** No new bucket. Rejected (owner, 2026-12-13): that bucket already merges retiring-generation and device-limit waits, whose levers are time and pool size; a hold's lever is the slice bound and lightmap's share of the frame, and the split is judged by its late counts.
