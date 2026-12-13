# streaming-frame-bounds--sh-pool

Brief · resumable · reads: `context/lib/rendering_pipeline.md` §4 (Cluster SH residency, Bounded SH pool), §12 (CPU Stage Timing, Camera-Route Playback) · `context/lib/testing_guide.md` §Concurrent order, §Resource bounds · read at 5fa1f39c7 · evidence: `research.md`

**Sequence:** second of the two `streaming-frame-bounds--` briefs. It builds in parallel with `streaming-frame-bounds--lightmap-pool` once that brief's worst-frame report lands. Both precede `ready/E25--seamless-seam`.

## Problem
Developer-measured, 2026-12-12 (`research.md` §1). On an SH-dense level, drains that admitted nothing held a frame for 35–103 ms. Each was a burst eviction. Clusters that leave the horizon on one frame take one hysteresis stamp (`update_targets`, `sh_streaming/targeting.rs`), so they expire together 2 s later and `departed_eviction_order` requests them all at once. The renderer evicts the whole request in one drain (`promote_and_evict`), and each `evict` packs its own word-mirror spans, bridging gaps of up to 256 unchanged words (`WORD_SPAN_MAX_GAP`). Clusters interleave in probe order, so their bridged spans overlap and the same words are staged again per cluster: 44.5 MiB staged for about 221,000 released words, a new 48 MiB staging buffer, and 7,000–8,000 copy commands. A session clear (`clear_session`) takes the same path over every probe of the level: 406 ms at level entry. Seamless seams (E25) stream a second level beside the playing one, so these costs move into play. Pool growth, §4's logged net, has the same shape: one drain creates the next generation, copies the old one whole into it and swaps, in one submission (`grow_dense`, `grow_sparse`), work that grows with the pool. No pool grew in the measured runs, but E25 grows pools while a second level is held. When this is done, no eviction burst, session clear or growth holds a frame that draws a world: a drain stages each changed word once, does a bounded amount of eviction and growth work, and a cluster whose room is not yet clean, or whose pool is still growing, draws late instead.

## Decisions
- **A late surface beats a hitch** (owner). In a game whose clock always runs, a brief flash of unlit world is less wrong than a held frame. A mandatory cluster that fits only in room whose eviction writes have not landed stays a counted miss, evicts no further victim and starts no growth. Divergence: `rendering_pipeline.md` §4 (Capacity order) has a mandatory install that cannot place evict and retry in the same drain. Promotion records the rule in §4 for every streamed resource.
- **Frame-thread streaming work is bounded** (owner; shared with `lightmap-pool`). Per frame, whatever the level's size, and no frame-thread step grows faster than the work its drain does. Level size is one growing load among several: AI counts, and features not built yet, will compete for the same frame. Bottlenecks that can be predicted are bounded now, before content trips them. Whichever brief promotes first captures the rule in §4. The two milestones below do not meet it alone: per-probe release bookkeeping and sparse-row clears grow with the cohort, and growth with the pool. The per-drain departure bound and growth slices below do.
- **Optimize, measure, then offload** (owner). Offloading unoptimized work turns a hitch into latency that grows as badly, plus background CPU beside the decode threads.
  - *Milestone 1.* A drain packs one span set for all its promotions and evictions: each changed word and moment texel is staged once. Eviction spans bridge a smaller gap, or none. What the GPU holds after the drain's batch is unchanged.
  - *Checkpoint.* The proof route replays on the baseline and on milestone 1. The report proposes milestone 2's parameters and the per-drain bounds, growth's included. It sizes milestone 2; it does not decide whether milestone 2 builds.
  - *Milestone 2.* Eviction spans pack on a worker. Evictions stay ordered with installs, and a range an eviction released is never reused before the batch that zeroes its words and clears its rows is submitted (§4, Shared storage).
- **Departures leave at a per-drain bound** (owner). The renderer stops evicting departed clusters at a per-drain bound of released probe words and confirms what it released. The rest leave on later drains in today's order. A carried departure is the first capacity victim, ahead of every target, so carry-over never costs a target its room or starts growth: today a departure never holds room past its window. Divergence: §4's hysteresis contract changes from "evicted once its window passes" to "evicted within a bounded number of drains after it passes". §4 (Capacity order) gains carried departures ahead of SeamWarm and Band. The rival, staggering the timer, changes when each cluster leaves, and a teleport or fast traversal still forms a cohort.
- **Session clear is in scope** (owner). E25 moves it into play. A generation reset today writes every dense word and moment texel of the level, resident or not. It meets the shared rule on any frame that draws a world, and the new generation installs nothing before the clear has landed. Under a loading screen it stays load time, measured and reported.
- **Growth lands in slices.** Today a mandatory install no victim can place grows the pool once to the mandatory union, and that drain creates every replacement texture and buffer, copies each old atlas whole and every retained row, and swaps (`grow_to_mandatory_demand`). Instead, the upload thread creates the next generation, its copies land a bounded number of layers or rows per drain while the old generation serves draws, and the drain of the last slice swaps. The old generation retires as today. The growing family holds still until the swap: no install, eviction or further growth writes it, as mandatory work already waits behind a retiring generation (§4, Capacity order). Clusters that wait on it are counted misses, and departures carry over until the swap. Compose keeps writing the old generation through the spread; nothing it composes after a layer was copied is lost at the swap. Sizing stays in the drain and meets the shared rule. Unload, a level change or a generation reset drops a generation in flight whole. Divergence: §4 (Pool size) holds two pools alive until the growth's one submission completes; they now coexist for the spread, so the peak lasts longer but is never higher.
- **Capacity victims stay in their drain.** A victim is evicted to place an install the same drain admitted, so its work tracks that drain's admitted installs, and the install reuses the room at once.
- **Layer placement.** Engine mechanism, no author or player control. The renderer owns eviction, packing, growth, every upload and copy, and the swap; the controller keeps owning order and re-requests what a drain did not confirm (§4: an eviction is a request until the renderer reports the release). The packing worker makes no wgpu call; the upload thread creates a grown generation and nothing else.
- **Work-count tests are the guardrail.** Tests count staged bytes, copy commands, released words and growth copies per drain, not time, so superlinear growth fails deterministically.
- **The worst-frame report is `lightmap-pool`'s.** This brief adds its drain facts to that report and depends on it.
- **Relation to `drafts/streaming-drain-time-budget`: orthogonal.** That draft budgets admitted install and leaves SH eviction as forced work, reported and never charged. This brief bounds that forced work by other means and charges nothing to the admission budget. Its eviction figure, about 0.4 ms/MiB, is superseded by `research.md` §1.
- **Non-goals.**
  - Lazy eviction, keeping expired residents until capacity needs their room. It removes most eviction drains, but moves their cost onto install frames and changes §4's hysteresis, capacity-order and whole-map rules. Carry-over is not lazy: a carried departure leaves within a bounded number of drains whether or not capacity needs its room.
  - SH cluster splitting for oversized first items (frames up to 40 ms on `stress-warren-mini-glossy`): `drafts/streaming-drain-time-budget` names it as its follow-up.
  - Moving music's `open_streaming` off the game thread (`crates/audio/src/playable.rs`): one blocking open per music start, in another crate. The roadmap carries it under Epic 12, before E25 U3.
  - The staging pool's sizing and its thrash near 32 MiB: `drafts/streaming-drain-time-budget` names it a direct fix.
  - When a pool grows and how far: §4's growth rules are unchanged.

## Acceptance
Pins live in `research.md` §5. Timing figures are measure-and-report; work counts and orderings pass or fail.

### Automated
**Milestone 1: staged once**
- [ ] A drain evicting a cohort of interleaved clusters stages each changed word once per mirror and each changed moment texel once: staged bytes stay under c × changed words, c fixed in the test, at 16 clusters and at 64 over the same probe volume. The per-cluster path fails this row (P1).
- [ ] After that drain the compose and sampled word buffers and the moment texture hold what the per-cluster reference path leaves, byte for byte. Cases: a word promoted and invalidated in one drain, a shared word whose last reference left, a shared word with a reference still live (P2).
- [ ] A drain with no eviction, and one evicting a single cluster, stage and leave what they do today (P3).
- [ ] The drain's eviction batch is submitted before any install of that drain can reuse a released range: a regression guard (P4).
- [ ] Once a staging buffer is pooled, an eviction drain whose batch fits it creates none.

**The shared rule**
- [ ] Released probe words, staged bytes and copy commands in one drain each stay under a fixed bound at a cohort of 64 clusters and at four times that (P5).
- [ ] A cohort that spans drains leaves in today's order, each drain confirming ascending ids. A cluster re-targeted before its turn stays resident (P6).
- [ ] Mandatory work ready while a cohort is still leaving takes carried departures as capacity victims before any target, evicts them in that drain, and installs. No target leaves and no pool grows while a carried departure could make the room (P7).
- [ ] Unload, a level change or a generation reset with part of a cohort still resident releases it with the session: no reference, slot or staged byte survives (P8).

**Milestone 2: pack off the frame thread**
- [ ] The frame thread packs no departed cluster's spans (P9).
- [ ] A range an eviction released reaches no install until the batch that zeroes it is submitted. An install that fits only there waits, counts in exactly one miss bucket, evicts no further victim and grows no pool, and installs once the batch lands (P10).
- [ ] An eviction requested before an install lands on the GPU before that install's writes. A cluster evicted and re-requested while its batch is out is resident afterwards, its references counted once, with no stale zero word (P11).
- [ ] A probe's tile reference rewritten while a batch writing its texel is out: after both land, the texel carries the rewritten reference (P12).
- [ ] A word promoted while an eviction batch naming it is out ends with the later state (P13).
- [ ] A batch that finishes packing before the next drain submits in that drain, once (P14).
- [ ] Unload, a level change and a generation reset each drop a batch that is out. No write of the old session lands in the next one's pool (P15).
- [ ] A compose pass that runs after an eviction's bookkeeping and before its batch lands leaves no sampleable word reading a freed row or node (P17).
- [ ] The shared drain admits the same items, in the same order and bytes, with a cohort leaving, a batch out or a growth spreading as without: none is charged to the budget (P18).
- [ ] Grep gate: the packing worker's code makes no wgpu call.

**Session clear**
- [ ] A session clear on a frame that draws a world stays under the per-drain bounds, and the new generation's first install follows the clear's last batch (P16).
- [ ] Settling and capture's synchronous path draw their first frame with the clear complete (P19).

**Growth spread**
- [ ] The drain that grows a pool creates no texture or buffer: the upload thread creates the generation, and the clusters that asked count as misses until it goes live (P20).
- [ ] Per drain, a growth's copies stay under a fixed bound of dense layers and sparse row bytes at pool sizes N and 4N, the swap's drain included. Each `place` call's work stays under a fixed bound per demanded node and row on a fragmented pool of N and 4N: growth sizing and victim rounds both call it (P21).
- [ ] While a family grows, no install, eviction or growth writes it. Mandatory work waits as a counted miss, evicts nothing and installs in the swap's drain or after; a carried departure leaves after the swap (P22).
- [ ] After the swap the new generation holds, read back on the GPU, what the old one held at the swap: base words, sparse rows, and composed words an animated light rewrote on every frame of the spread (P23).
- [ ] Unload, a level change and a generation reset mid-spread drop the new generation whole. Nothing of it is sampled, and the old generation is released with the session (P24).
- [ ] Capture's synchronous path returns with any growth swapped and every copy submitted (P25).

**Report**
- [ ] The worst-frame report lists, for each `render_sh_drain` worst frame, evicted clusters, released words, staged bytes, copy commands, clusters carried over, whether a batch was out, and pool growth with the layers and rows it copied. `docs/camera-routes.md` describes any new row field.

### Manual
- [ ] Baseline, milestone 1 and milestone 2 on `stress-warren-mini-glossy`, both generated routes: GTX 1660 Super, release with `dev-tools`, frame-locked. Report the worst `render_sh_drain` frame that admitted nothing, evictions and staged bytes per eviction drain, cold drains, and drains a cohort took. After milestone 2, such a frame over the checkpoint's ceiling stops for the owner (`testing_guide.md` §Resource bounds).
- [ ] Level entry on `stress-warren-mini-glossy` and `campaign-test`: the session clear's time and staged bytes, and the settle hold against today's. Reported.
- [ ] Baseline and the growth slices on `stress-warren-mini-glossy` with the SH pool's first generation seeded small, so its walk grows (`research.md` §4). Report growths, the worst `render_sh_drain` frame and the GPU time of the drains that copied, the generation's creation time, drains each growth took and late cluster-frames.
- [ ] The same runs on the Mac perf target, reported.
- [ ] Owner playtest: leave a dense area and return, inside the hysteresis window and after it. No hitch, and no dark flash that today's build does not show. On the grown run, a growth reads as a brief flash of late clusters at most.

## Path
- **Milestone 1 seams.** `ShResidencyState::evict` calls `upload_changed_compose_words` and `upload_sample_words_and_moments` per cluster; `promote_completed` calls the second per cluster too. The shape chosen: both collect changed dense indices and moment updates into drain-level sets, packed once in `promote_and_evict` before `flush_depth_tile_texels`. The rival keeps per-cluster packing with the gap at zero: no overlap, but it multiplies copy commands, which `WORD_SPAN_MAX_GAP`'s comment already weighs against staging.
- **Bridging invariant.** A bridged gap is safe because each word mirror equals its GPU buffer outside the changed set. A batch held off-thread breaks that: the mirror is ahead of the GPU until it lands. Milestone 2 either bridges nothing while a batch is out or proves the early write harmless.
- **Victim rounds.** `pool_admission.rs` opens one batch per victim round; each packs one span set and stays on the frame thread. The renderer knows a cluster's probe words (`InstalledCluster::patches`) and the controller does not. So the renderer stops at the bound and confirms what it released; `begin_drain` already re-requests every departed resident each drain. `capacity_victims` draws from the targets alone; carried departures join it ahead of them.
- **Milestone 2 seams.** `pack_word_upload_spans` and `pack_moment_upload_spans` are pure over the words, the updates, the grid and `ProbeDepthTileReferences`. The moment pack reads G from the references at pack time, which is the ordering P12 pins. `FirstFitRanges::release` and `SparsePool::evict` are where a released range would have to wait.
- **Session clear.** `clear_session` builds an update for every dense index. The state's `installed` map names what was resident until `clear_session_mirrors` empties it. Whether a first generation over a fresh pool needs any write depends on the pool's creation contents (`gpu/setup.rs`): not verified.
- **Growth seams.** `grow_to_mandatory_demand` sizes growth to the mandatory union through `place`, which clones every allocator's free ranges per call; `walk_victims` calls it once per freeing victim. Free ranges grow with fragmentation, which P21 counts; `allocate_undoable` already places and undoes on a live allocator. `grow_dense` builds `DenseTextures::new`, the grid buffer and the sample bind groups, copies each atlas whole (`copy_texture`) and rebinds compose; `grow_sparse` builds whole compose carriers and copies retained rows (`copy_retained_to`). Slicing needs a layer range on `copy_texture` and a row range on the retained copy. Compose writes the composed atlases (`total`, the direct pools) through the spread: either compose writes both generations while one is out, or rows composed after their layer was copied are marked stale for the new generation at the swap (`compose_staleness.rs`). `GpuRetirementPressure` is today's wait and the hold's seam.
- **Riskiest assumption.** That the one span set leaves the GPU byte-identical. The first slice is milestone 1 on the synthetic cohort (`research.md` §4) against the per-cluster path kept as a test reference.
- **Checkpoints.** (1) Baseline on the fixture, with the report's SH facts. (2) Milestone 1, replay, parameters proposed. (3) The per-drain bound and session clear. (4) Worker packing. (5) Growth: creation on the upload thread, slices, the grown run.

## Open questions
- The per-drain bounds, growth layers and rows included, and milestone 2's parameters: the executor proposes them from the checkpoint's measurement and reports them. — **delegated**
- The eviction gap: zero, or a smaller bridge. Chosen by staged bytes against copy commands on the synthetic cohort. — **delegated**
- The miss bucket a wait on unlanded eviction writes or on a growth counts in. — **delegated**
