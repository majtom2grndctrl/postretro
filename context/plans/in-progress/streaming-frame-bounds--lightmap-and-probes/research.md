# Research: streaming-frame-bounds--lightmap-and-probes

Read at a1d3dda2b, with `streaming-frame-bounds--sh-pool` at c62232219; checked again at c54f2e35d, after it landed. No file changed in the lightmap or probe controllers or the lightmap pool policy.

## 1. Basis

**Owner, 2026-12-16.** While `sh-pool` was building, the owner set its frame-thread limits in time rather than counts (`sh-pool` index, *Frame streaming work is bounded*, amended at c62232219). Reason recorded there: a time budget adapts to a slower or loaded machine, which counts cannot, and needs no per-target calibration. The amendment leaves lightmap's counted limits to "its own change". The owner asked whether lightmaps and reflection probes need the same, and on 2026-12-16 approved drafting this brief on the proposed shape: lightmap's frame-thread bookkeeping on a time budget with counted ceilings, lightmap and probe writes on the stream thread, probes included, `drafts/streaming-drain-time-budget` retired.

**Owner, 2026-12-16, after the second direction review.** The byte rule's `sh-pool` text, the frame thread recording no copy and finishing no encoder, holds for lightmap and probes; the rival in §2 row 13 stays rejected. A hitch is worse than pop-in: PostRetro is built for online co-op, where play goes on while one player hitches, so pop-in is a last resort and the no-pop-in rule (`plans/large-map-spatial-residency.md`, 2026-09-28) is overturned. The rule landed in `rendering_pipeline.md` §4, *A late surface beats a hitch*, and in that plan, as its own change.

**Owner, 2026-12-19, after `sh-pool` landed.** SH gained a waiting budget (owner, 2026-12-17): while a mandatory cluster waits, its 0.6 ms budget steps up to at most 3.0 ms, within what the lightmap drain left of the two drains' 4 ms. It subtracts no probe time. `sh-pool` Task 14 measured both drains together over 4 ms on about 1% of Mac frames and 0.4% on the 1660, accepted as occasional, on a route whose pools were seeded small. Its burst replay's longest wait while mandatory was 10–12 drains and its longest late run 37 frames, with the owner judging teleports right. This brief measures its own baseline for each.

**Lightmap frame-thread cost** (`plans/done/streaming-frame-bounds--lightmap-pool/plan.md`, Task 12):

| Drain | Machine | Median | `encoder.finish` | Model | Copy recording | Submit |
|---|---|---|---|---|---|---|
| 256-copy slice, 281 drains | 1660 Vulkan | 1,284 µs | 850 µs | 128 µs | 82 µs | 175 µs |
| 256-copy slice, 313 drains | 1660 DX12 | 1,335 µs | 933 µs | 130 µs | 88 µs | 124 µs |
| 256-copy slice, 313 drains | Mac Metal | 1,526 µs | 1,119 µs | 171 µs | 82 µs | 66 µs |

Install-only drains: median 239 µs on the 1660; worst cases were model placement (up to 1.8 ms) and staging (up to 0.9 ms). The Mac's 3.6–6.4 ms overruns were staging buffers created on the frame thread, fixed by warming the pool at install. Moving recording and finish off the frame thread saves about four-fifths of a slice (Task 12's reading).

**Admission never held a lightmap** on the showcase or campaign-test walks at any budget from 3 to 8 ms or at the 8 MiB byte cap; late lightmaps were reads in flight (`context/plans/drafts/streaming-drain-time-budget/findings.md` at c54f2e35d; removed at promotion). So the shared admission budget is not this brief's lever.

**Probe record sizes** (`reflection_probe_colour_chain_bytes`, level-format), at the default 128 tile: water 49,152 B (16,384 colour + 32,768 distance), world 13,648 B (5,456 colour chain + 8,192 distance). Water at a 512 tile is 786,432 B. At most `MAX_PROBE_STREAM_PERMITS` (16) records install a drain, so about 0.8 MiB at 128; at 512 the 8 MiB admission budget binds. The probe streaming brief's CPU stand-in measured up to 7.86 MB per play drain at 512 on env-volumes (`plans/done/reflection-probe-streaming/plan.md`). No probe drain time has ever been measured: no CPU stage scopes `drain_probe_streaming`, so it falls in `render_prep`.

## 2. Options

| # | Option | Taken? | Why |
|---|---|---|---|
| 1 | Lightmap time budget alone, GPU building stays on the frame thread | No | The budget would mostly time `encoder.finish`, which the copy count already caps for GPU reasons; the move removes most of the cost |
| 2 | Stream move, then time budget (both) | Yes | Matches `sh-pool`; what stays on the frame thread is bookkeeping, which a clock bounds well |
| 3 | One order across all resources on the stream | No | Couples the shares: an SH batch waiting on its GPU share would hold a lightmap slice |
| 4 | Per-resource ordered queues on one stream thread | Yes | Order holds where it matters (one resource's pools); one thread |
| 5 | A stream thread per resource | No | `sh-pool`'s contention spike measured about +0.5 ms p50 outside-drain shift on the 1660's 6-thread part for one builder; more threads add contention |
| 6 | Time budget on the repack copy and growth-layer counts | No | Bounds GPU work the frame thread cannot time before submitting it; the Mac has no GPU timestamps |
| 7 | Time budget on the controller's reset slice and target deltas | No (owner, 2026-12-16) | A resumable hand-off adapts to the machine but adds a contract and a renderer-side pending-target state that hold waiters and band promotions must answer; counted slices keep §4's applied-equals-sent and keep pending targets on the controller |
| 8 | Probe time budget | Yes (owner, 2026-12-16) | Constants (permits, slot ceilings 256 and 1024) bound probe work today, but a share measured on them goes stale once either grows. The controller's plan cuts before `commit`, so no confirm path is needed. The demand recompute's only level-sized step is one flag fill per horizon change |
| 9 | Probe eviction cap per drain | No | Option 8's budget cuts the plan before it commits an eviction; a renderer-side cap would add a confirm-and-undo contract |
| 10 | Probe entry written by the stream batch, fade from plan time | No | A late landing skips part of the fade: each 60 Hz frame of delay skips about 1/15, and 0.25 s of delay shows at full weight at once |
| 11 | Controller waits to evict a probe until its batch lands | No | Needs a placed-versus-landed split in the probe controller; writing no entry at landing for a probe no longer in its slot gives the same draws |
| 13 | Move only repack and growth slice builds; keep install staging (20–45 µs warm) and probes on the frame thread, measured first | No | The strongest rival: it takes about four-fifths of a slice off the frame for less code. It loses only to the owner's byte rule (`sh-pool`, 2026-12-15; held for lightmap and probes, 2026-12-16). A variant stages payload bytes at read completion and keeps install copies on the frame thread, so installs land in the drain that places them: the frame thread still records and finishes copies that grow with what a level streams, and a hitch is worse than pop-in |
| 14 | Lightmap and probe landing: none, one batch per resource a drain, or a byte and copy bound per GPU share | One batch a drain (owner, 2026-12-16) | Keeps each drain's GPU load at today's worst with no new figure to size; none would let a slow stream land two drains' installs in one frame |
| 15 | A cut band pair waits with the controller | No (owner, 2026-12-16) | Holding its permit could fill the permit cap with band pairs while mandatory reads wait; it is released and read again |
| 16 | Probe settle reads residency marked at plan | No (owner, 2026-12-16) | Two named states, planned and landed, as lightmap keeps placed and installed: eviction stays at plan, settle and capture read landed, and option 11's wait is avoided |
| 17 | Queues keyed by load and resource | Whichever of this and E25 lands second (owner, 2026-12-16) | E25's two-load case is the first consumer; keying earlier builds a key nothing reads |
| 18 | Bound the payload check and the probe demand recompute | No (owner, 2026-12-16) | The payload check walks a drain's ready pairs, capped by `MAX_LIGHTMAP_PERMITS`; the recompute's level-sized step is one `suppressed` flag fill per horizon change |
| 19 | A cut pair on a held drain counts as cut by the frame budget | No (owner, 2026-12-16) | The hold binds it there, and an uncut pair would wait too; it counts in *waiting on a hold*, as today's code marks waiters |
| 20 | Settling keeps the one-batch landing limit | No (owner, 2026-12-16) | Settling drains are exempt from frame bounds; `sh-pool` lifts its landing bound there too |
| 21 | Bound the detach and decline walks here | No (owner, 2026-12-16) | They run once per event, not per drain |
| 22 | Shares proposed from each resource's measured cost | No (owner, 2026-12-16) | A share is an allotment of frame time. The probe share is the probe drain's worst measured cost plus a quarter, and lightmap takes the rest of its current share; each budget is its share less its drain's unbudgeted work. The probe budget keeps the drain within its share if permits or probe counts grow past what was measured |
| 23 | A hold's waiters seat on the time budget | No (owner, 2026-12-16) | `lightmap-pool` kept the post-hold batch whole (2026-12-14), since its waiters ride uncharged; the permit cap bounds them, as constants bound the probe drain |
| 24 | Keep the no-pop-in rule, landing installs in their placing drain | No (owner, 2026-12-16) | A hitch is worse than pop-in in online co-op; pop-in is a last resort |
| 25 | A new pairs-placed ceiling | No (owner, 2026-12-16) | Every placed pair holds a permit, so the permit cap already bounds placement |
| 26 | Cut pairs placed tallest first, no wait ceiling | No (owner, 2026-12-16) | Under a spent clock a short mandatory pair could starve behind taller ones; oldest cut first, with §4's wait ceiling |
| 27 | The budget times the budgeted steps alone, waiters outside it | No (owner, 2026-12-16) | The drain after a hold would run waiters plus a full budget; the budget runs through waiter seating so the drain stays within its share |
| 28 | Ceilings sized above the faster measured target's work | No (owner, 2026-12-16) | A machine-sized count: a faster future machine would hit it before the clock. Ceilings come from structural bounds and guard memory only |
| 29 | Cut pairs ride a count-resumed hand-off | No (owner, 2026-12-16) | A pair's payload moves into the batch and the renderer places pairs tallest first or in band order, so a count names no set of pairs; unplaced pairs come back by identity through the drain's deferred pairs |
| 30 | Stream builds mandatory work first across queues | No (owner, 2026-12-16) | No request carries a priority (`sh-pool`'s thread is one arrival-order channel), and an optional request at a queue's head would block a hold's slices behind it; arrival order holds, starvation is measured with a stop |
| 31 | Probe GPU work enforced by a GPU share | No (owner, 2026-12-16) | The frame thread cannot time GPU work and the Mac has no timestamps; the tile count bounds it and the share is reported |
| 32 | Late-surface stop on production routes | No (owner, 2026-12-16) | Budget cuts depend on timing, so production counts are noisy; the completed-reads walk, landing a drain late on a fixed-cost clock, repeats exactly and carries the stop |
| 33 | Target slices in today's wire order | No (owner, 2026-12-16) | Sets before removes leave departed blocks holding pool space, which can force a repack or a growth sized on stale demand; removes go first, then sets by rank so a mandatory target never waits behind band ones |
| 34 | A probe the plan did not reach returns to ready | No (owner, 2026-12-16) | It would be offered and charged again each drain against the shared admission budget; it stays with the controller uncharged, as a cut lightmap pair does |
| 35 | The probe budget's one unit per drain | No (owner, 2026-12-16) | Water plans first, so world could starve while water demand lasts; at least one per class |
| 36 | A separate count for target deltas | No (owner, 2026-12-16) | Deltas and reset targets are the same unit to the renderer; one count, starting from today's reset slice |
| 37 | The probe share outside the 4 ms, or a probe exception in SH's leftover | No (owner, 2026-12-19) | A ceiling that leaves out one drain fails when all three are busy; every streaming drain reports its time, so a later resource needs no exception |
| 38 | Combined stop at `sh-pool`'s accepted rates, 1% and 0.4% | No (owner, 2026-12-19) | They come from pools seeded small and would turn accepted hitches into an allowance; the stop compares with this brief's own baseline |
| 39 | Make SH's ceilings structural here | No (owner, 2026-12-19) | It reopens SH just after its measurements; this brief reports how often they stop a drain before the clock, which decides the follow-up |
| 12 | Measured deadline cutting admission in the controller (the retired `streaming-drain-time-budget` draft's rejected rival) | No | The cut belongs where the work runs, in the renderer's loops; admission stays bytes |

## 3. Seams found

**Lightmap drain order** (`LightmapStreamState::drain`, `execute`, renderer `lighting/lightmap/stream`):
1. Contract and generation checks, held-batch check.
2. Retirement release, plan-result landing, growth poll.
3. `plan_batch` / `plan_batch_from_empty` (render-cpu `plan_drain_inner`): `apply_targets` → `classify_ready` → `seat_waiters` → `demand_pass` → `place_never_refused` → `place_band` → `finish`.
4. `fail_mismatched_payloads`: a scan of `ready` per upload, so it grows with uploads × ready pairs.
5. `execute`: `GpuCapacity` check; a new encoder; `record_block_copy` per repack copy; `growth.record_slice` (`copy_layers_into`); `StagedUploads::from_scratch` and `block_region_writes` (first copy, into scratch); table `write_buffer`; `uploads.record` (`StagingPool::acquire`, second copy into mapped staging, copy commands); `encoder.finish`; `queue.submit` through the shared `UploadQueue::submit`, which puts any pending per-frame batch first; staging recycle; growth swap.

Bytes scale both copies and a cold `acquire`; copy count scales repack commands, upload copies and table writes. `UploadQueue` uses `RefCell` and `Cell`, and the frame marks hang off it.

**Per-drain counts:**

| Count | Where | Bounds |
|---|---|---|
| `REPACK_COPIES_PER_DRAIN` 256, over both pools | render-cpu `policy/spread.rs` | repack copies recorded a drain; sized to the 1.5 ms GPU share |
| `GROWTH_LAYERS_PER_DRAIN` 2 a pool | `growth_spread.rs` | layers copied and zeroing pace |
| `RESET_ENTRIES_PER_DRAIN` 256 | `reset_spread.rs` | old entries cleared after a from-empty reset |
| `ROOM_RETRIES_PER_DRAIN` 64 a pool | `demand_pass.rs` | retries of roomless targets; changed targets are all tried, uncapped |
| `RESET_TARGETS_PER_DRAIN` 256 | postretro `lightmap_streaming/reset_slices.rs` | controller's reset targets a play batch; becomes the one target slice count, deltas included |

Waiters seated after a hold are not counted against admission and have no per-drain cap beyond the permit cap (`MAX_LIGHTMAP_PERMITS`, 32). They seat whole and the budget never cuts one; seating them spends it (owner, 2026-12-16).

**Unseated pairs.** Retiring, device-limit and hold deferrals return in `LightmapDrainOutcome::deferred` with `held`. `apply_outcome` (`lightmap_streaming/drain.rs`) marks held ones waiting: `offer_ready` skips them and `build_batch_sliced` carries them uncharged after the hold. Others are offered and charged again.

**Lightmap failures.** `GpuCapacity` (before the encoder) and `Upload` (staging writes, after repack and growth commands are recorded) call `model.abort_drain` (journal `rollback_to(0)`). Eight in a row decline (`MAX_CONSECUTIVE_ROLLED_BACK_DRAINS`). Nothing fails after submit; `acquire` and map failures panic.

**CPU stages.** `StreamingStage::LightmapDrain` (`lightmap_drain`) and `LightmapResidency` in postretro `cpu_timing`, scoped in `drain_lightmap_streaming`; `RenderStage::ShDrain` (`render_sh_drain`) in renderer `cpu_stages.rs`. No probe stage.

**Probe controller.** `ProbeResidencyController::plan_drain` evicts every resident whose 2 s hysteresis ran out and `commit` marks them non-resident at plan; nothing waits for the renderer. `ProbeSlotMap::plan` skips an evict entry not resident. Only installs are refused one by one (`outcome.refused` → `roll_back_installs`); a whole-batch failure (`StaleSet`, `InvalidBatch`) runs `roll_back_drain` from `last_evicted`, which only the latest plan holds. `PendingProbeDrain` holds one plan; any `Ok` resets the rolled-back count.

**Probe write order.** `ProbeSlotMap::plan` emits every eviction's `ClearEntry` and `FreeRow`, then per install `Tiles`, `Row`, `SetEntry`. `ProbePool::reside` and `issue` send them in order. `ProbePoolWrite`'s doc allows a submission boundary between any two writes; an entry needs only to land with or after its tiles and row.

**Probe fade clock.** `finish_drain` stores `ProbeInstallMode::Play { scene_time }` from the frame's script time; `ProbeSlotMap::plan` writes it into `ProbeSlotEntry::installed`. Settled installs use `PROBE_INSTALL_SETTLED_TIME`. The sums pass (`sums_dispatches`) recomputes every slot each frame from the table row, so a row landing without its entry is harmless.

## 4. Pins

| Pin | Case | Edge | Expected |
|---|---|---|---|
| P1 | Frame thread's share | Install drain, repack slice, growth slice, reset clear; probe install | No lightmap or probe byte staged, no staging created or mapped, no copy recorded, no encoder finished on the frame thread |
| P3 | Placed, not landed | Pair placed in drain k, lands in k+1 or later | Miss in the stream-wait bucket only; entry repoints in the landing submission; never sampled earlier |
| P4 | Slices on the stream | Repack of several slices; a pair placed in an earlier drain whose batch is still out when a slice moves its block | Planned order; each table write with the copy it repoints; every block samples its own texels after each landing; the pair's upload lands before the copy that moves it |
| P5 | Cross-resource order | SH batch held by its landing bound with a lightmap or probe batch ready; a lightmap batch waiting behind one that landed this drain with an SH or probe batch ready | The ready batch of the other resource lands that drain; at most one lightmap and one probe batch land a drain |
| P6 | Failures | Capacity refusal, payload mismatch, failed build | First two before any request, drain rolls back; a failed build or a stream thread that is gone is fatal in the next drain, and nothing lands after it |
| P7 | Reset with batches out | From-empty reset while slice or install batches are unlanded | No entry addresses a rect a newer pair took |
| P8 | Hold end | Last slice or generation swap lands a drain after request | Hold ends in the landing drain; past 24 frames logged and counted |
| P9 | Budget edge | Test clock reaches the budget after N units; or stays short | Stops at N; or goes on to N+1; at least one unit always; one budget across the steps, each later step keeping its one unit; seating a hold's waiters spends it |
| P10 | Ceiling | Clock never advances; clock always spent | No more than the ceiling processed; repack copies and growth layers a drain at their counted bounds on both |
| P11 | Cut pair | Budget cuts admitted pairs, mandatory, visible and band; clock always spent; a re-placed pair deferred for another cause | Mandatory and visible: back with the deferred pairs, not re-offered or re-charged; placed again uncharged, on the budget, before newly admitted pairs, oldest cut first, one a drain on a spent clock while waiters seat whole; repack before growth; block-frames in the frame-budget bucket alone outside a hold until placed, never in *held by drain budget*, then in stream-wait until the batch lands; deferred again for another cause, offered and charged again. Band: released, permit and charge returned |
| P12 | Untried target | Budget cuts room holding mid-teleport | Tried in a later drain before older retries spend the ceiling |
| P13 | Settling | Level entry; capture's synchronous preload | No time budget, lightmap ceiling or one-batch limit, ready batches landing in request order; probe permit count and slot ceilings hold; reset whole in one drain; the preload returns with every pair and probe it read installed |
| P14 | Probe fade | Probe batch lands k drains after plan | Entry written at landing with that drain's clock; weight 0 on its first sampleable frame |
| P15 | Probe left its slot | Evicted, or slot reused, before landing | No entry for it; the slot's next probe draws its own tiles |
| P16 | Probe rollback | Refused batch; eight in a row | Rolls back in its drain; eighth declines |
| P17 | Probe settle | Probe batches out at settle; probes planned, not landed | Unanswered until they are landed; full weight on reveal |
| P18 | Report | Playback row, `stages`, from the baseline run | Probe drain stage; `lightmap_drain`'s budgeted steps timed apart; stream-wait and batches-out per resource; lightmap pairs installed per frame beside late block-frames; the stream-wait and frame-budget buckets wherever lightmap's other buckets appear; probes' stream-wait count from the renderer's batches out, never the landed state; the worst sum over all three drains; per budgeted step, SH's included, drains its ceiling stopped before the clock |
| P19 | Gates | Grep | Requests name no wgpu type; stream never calls the queue; no player setting names a budget |
| P20 | Swap on the stream | A growth's last layer-copy batch is requested in drain k and lands in k+1 or later | The new generation goes live in the landing drain. No frame binds it before every layer copy has landed. The old generation serves every frame until then |
| P21 | Placed, then untargeted | A pair placed in drain k leaves the targets, or drops to band and is evicted, before its batch lands | Its batch lands and the pair is reported installed, then freed: once each, in that order. Its in-hand charge releases once. No contract error |
| P22 | Stream memory | Builds held back while N and 4N pairs are placed, and 16 probe installs a drain at the largest tile | Each placed pair keeps its in-hand charge, and each placed probe its permit and charge, until its batch lands (pair permits return at placement; owner, 2026-12-19). Payload and staging bytes the stream holds stay under a bound fixed in the test, read from the memory ledger, and return to their start once every batch has landed |
| P23 | Session ends with batches out | Unload, level change, or a lightmap or probe decline while batches are out | Unload and level change drop that load's requests and batches. No write of the old load lands in the next load's pools, the drain waits on nothing, and payloads and staging release off the frame thread. A decline lands or drops each batch whole: every block entry and probe map entry still addresses its own texels or tiles |
| P24 | Reset with growth batches out | From-empty reset while a growth's layer-copy batches are requested and unlanded | No batch naming the dropped generation is submitted after the reset drops it. Its drop waits only on work already submitted. The live pool is untouched |
| P25 | Cut pair meets a hold | The budget cuts pairs in the drain that requests a plan or growth, or in the drain before | The cut pairs ride the first batch after the hold, never a held drain's batch. No contract error. They seat whole as waiters, in P11's order (P38). On the held drains their block-frames count in *waiting on a hold* alone |
| P26 | Lightmap settle | The settle set's pairs are placed, their batches out, at the drain that would answer | Unanswered until they land. The revealed frame counts no lightmap miss for them |
| P27 | Settle times out with probe batches out | A probe is planned while settling, the reveal comes by timeout, and its batch lands in a play drain | It fades in from its landing drain's clock. It never draws at full weight mid-play |
| P28 | Eviction against an out batch | A probe's batch is out when the frame thread writes its eviction, in the drain it lands or earlier; with and without a later install into that slot | No entry for it, whichever runs first in the drain. Once every batch has landed, a slot no probe holds reads free, and a reused slot holds its new probe's row |
| P29 | Probe batches from consecutive drains | Probe batches of drains k and k+1 both ready at drain k+2 | k's lands at k+2, k+1's at k+3, each writing its entries with its own landing drain's clock. A later plan never replaces an earlier one still out |
| P30 | Two slices ready at one drain | The stream finishes the slice batches of drains k and k+1 by drain k+2 | One lands at k+2, within its repack-copy and growth-layer bounds a pool. The next lands at k+3 |
| P32 | Landing | Production, model tests and harnesses, lightmap and probe batches | Each batch is submitted once. A built batch lands in the next drain, or the drain after the earlier batch of its resource that lands there. In tests each lands a fixed count of drains after its request; repeats agree exactly on late counts |
| P34 | Same probe, two installs | A probe installed in drain k is evicted while its batch is out, then read and installed again, into another slot or the same one, before that batch lands | The first batch's landing writes no entry for it. Its entry comes from the later batch alone, with that batch's landing clock, so its fade starts once. It never names a slot another probe holds |
| P35 | Controller replaced with batches out | A new controller's from-empty reset is requested while the old controller's install or slice batches are unlanded | Each old batch lands in request order before the reset's, or drops whole. Its installs reach neither the new controller's residency nor its permits, and no outcome is a contract error. Every entry samples its own texels until a clear or a newer pair's upload takes its rect |
| P36 | Eviction behind an install | A probe evicted, or a slot freed, while an earlier probe batch is out | The entry clear and row free land after that batch, never ahead; once every batch has landed, the slot reads free |
| P37 | Clock in harnesses | The compiler's residency dry run, the completed-reads walk and the bake-gap gate, each run twice | Dry run and gate: clock pinned or budget lifted. Walk: each batch lands one drain after its request, on a clock charging each unit a fixed measured cost, so the budget cuts; its own late tally reads landed residency and equals the controller's every frame. Both runs place and cut the same pairs in every drain; the walk's realtime mode is exempt |
| P38 | Waiters whole | A hold ends with mandatory, visible and band waiters, cut pairs that met it among them, one with no room alone; clock always spent | Every waiter is processed in the first batch after the hold whose slice carries its block's delta: seated, refused, joined to the first try or deferred as today. Neither the budget nor a ceiling cuts one |
| P39 | Cut pair under a spent clock | Clock always spent; a short mandatory pair cut in drain k, taller pairs cut in every later drain | It places within one drain for each cut pair ahead of it at k, whatever is cut after it. A wait past the ceiling is logged and counted |
| P40 | Target slices | A teleport's deltas past the count; a hold's deltas; a mid-level reset; a delta replaced before it is sent; a clock always spent | One count a batch, removes first, then sets by rank, then block id; every unit of a slice applied in its drain whatever the clock; applied equals sent; a replaced delta never sent; the rest in later drains |
| P41 | Probe budget | Spent probe budget mid-plan, water and world ready; an unreached probe that leaves demand; clock never advances | Plan stops at the next probe, at least one planned per class with a ready probe; unreached probes keep permits, are not charged again, plan later, and get no committed eviction, capacity victims included; one leaving demand is dropped, its permit released; permit count and slot ceilings hold |
| P43 | Pair against an unsent target | A pair, waiter or cut pair whose block's delta waits on a later slice; its block leaves the targets first; a newer reset or unload with such pairs held | Held by the controller, uncharged, never sent ahead of its delta, rides the batch that carries it, no contract error; released once, permit and charge returned, if its block leaves or on reset or unload |
| P44 | Two loads on the stream | Only if E25 has landed: two loads' requests in one resource's queues; one load released with its batches out | Each load's batches land in its own request order into its own pools; releasing one load drops only its requests and batches; the other's land unchanged |
| P45 | One ceiling, three drains | SH's waiting budget raised; scripted lightmap and probe times, each also absent; a frame whose SH drain did not run | Budget above base at most 4 ms less both times and SH's fixed work, never below base; probe planning counted; an absent drain counts nothing; no frame's times carry into another's budget |
