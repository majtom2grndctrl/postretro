# streaming-frame-bounds--sh-pool: research

Measurements, source facts, fixtures and pins behind `index.md`. Source read at 5fa1f39c7. The measured build was `main` 8b26ec51d; the cited files are unchanged between the two.

## 1. Measurements

Diagnosed and reproduced 2026-12-12. Release with `dev-tools`, GTX 1660 Super (Vulkan), 1600×900 windowed, no vsync, frame-locked camera-route playback, 600 hold frames, production drain cap (8 MiB), `POSTRETRO_CPU_TIMING=1`, `POSTRETRO_GPU_TIMING=1`. Routes: `generate-camera-route --steps 300`, far-point and smoothed, default seed. Twelve runs over six levels: three engine fixtures and three levels from outside this repository, described here by their properties. The scratch artefacts are not kept; this section is the record.

**Where eviction bursts appear.**

| Level | Evictions per run | Worst `render_sh_drain` frame admitting nothing |
|---|---|---|
| C (external, SH-dense) | 694–790 clusters | 86–103 ms across the original runs; 80.0 ms on the baseline replay; 77.9 ms instrumented |
| `stress-warren-mini-glossy` | 126 clusters | up to 18 ms |
| The other four levels (eight runs) | none | no frame over 2.7 ms in this stage |

No SH pool grew in any run. Level C's run medians were 4.9–5.9 ms per frame and its p99 17.4–17.6 ms.

**Level C, instrumented replay, smoothed route.** Every drain over 10 ms that admitted nothing was evicting: 14 of them, evicting 11–74 clusters. The largest and a spread of the rest (ms unless noted):

| Evicted clusters | Released probe words | Sparse rows cleared | Staged MiB | Copy commands | Eviction loop | Upload submit | Stage total | New staging buffer |
|---|---|---|---|---|---|---|---|---|
| 49 | 221,510 | 8,781 | 44.5 | 7,029 | 55.1 | 22.7 | 77.8 | yes |
| 74 | 200,796 | 11,089 | 31.4 | 8,423 | 57.2 | 20.4 | 77.6 | yes |
| 33 | 247,376 | 7,855 | 22.2 | 4,134 | 43.8 | 12.7 | 56.5 | yes |
| 33 | 247,376 | 7,855 | 22.2 | 4,134 | 44.1 | 9.6 | 53.7 | no |
| 40 | 140,748 | 6,741 | 18.4 | 5,668 | 32.7 | 10.4 | 43.2 | no |
| 14 | 183,827 | 5,696 | 15.5 | 2,815 | 31.3 | 6.7 | 38.0 | no |
| 11 | 68,154 | 2,875 | 7.2 | 1,479 | 13.2 | 2.8 | 16.0 | no |
| 16 | 29,085 | 1,702 | 8.5 | 1,244 | 10.6 | 3.1 | 13.7 | no |

Means over all such drains: 0.30 ms per 1,000 released words, 2.1 ms per staged MiB.

**Inside the 77 ms drains** (three drains, 49–74 clusters):

| Step | Time |
|---|---|
| Eviction loop | 55–57 ms |
| — sample-word spans and moment texels | 21–31 ms |
| — compose-word spans | 5.5–17 ms |
| — word and row-reference release | 10 ms |
| — sparse-row clears | 4.2–4.8 ms |
| — node release | 2.1–2.4 ms |
| Upload submit | 20–23 ms |
| — new 48 MiB staging buffer | 4–6.5 ms |
| — map and copy | 4–6.6 ms |
| — `encoder.finish` over 7,000–8,400 copies | 5.4–6.8 ms |

About 40 of the 44.5 staged MiB were word mirrors. 221,510 words in two mirrors is 1.7 MiB staged once, so the mirrors were staged about 23 times over. The ratio is arithmetic on measured bytes; the mechanism is read from source (§2).

**Ruled out on those frames.** Promotion, mover depth tiles, target apply and install each took under 0.01 ms. A new staging buffer is a consequence of the batch size: eviction drains that reused a pooled buffer still took 38–54 ms.

**Frames move between runs.** Spike frames shift by up to about 120 frames from run to run, because hysteresis expires on the clock while poses advance one per frame. Proof by frame index is therefore not repeatable; proof by window and by work counts is.

**Session clear.** The first generation's `clear_session` took 406 ms during Settling on level C and staged 74 MB.

**Oversized first items (non-goal, recorded for its owner).** Only `stress-warren-mini-glossy` shows them: 34 and 31 route frames admitted exactly one SH cluster of 8.0–14.8 MiB over the 8 MiB cap. Their charged intervals had a median of 19.8–19.9 ms and a maximum of 36–40 ms, with `render_sh_drain` up to 34 ms. Nine of the far-point run's ten worst frames, and six of the smoothed run's, are charged to one.

**Inferred, not measured.** One span set per drain with no eviction bridging: 10–20 times fewer staged bytes, a 77 ms drain to about 20–25 ms. The release bookkeeping, about 19 ms of it on those drains, remains. A bound near 15,000 released words per drain would keep an eviction drain near 5 ms and clear the largest cohort in about 15 drains.

## 2. Source facts

- The `render_sh_drain` stage brackets one call, `Renderer::drain_sh_residency`: the residency drain, then the mover depth-tile write.
- **Cohort.** `ShResidencyController::update_targets` stamps every cluster that left the horizon this frame with the same `hysteresis_started_at`. `unsuppressed_target_classes` keeps a departed cluster as a Hysteresis target while the stamp is younger than `HYSTERESIS_SECONDS` (2.0). `departed_eviction_order` returns every Sampleable cluster outside the targets, unpinned and not mandatory, and `begin_drain` puts the whole list in the batch on every drain unless the pool holds the whole map.
- **One loop.** `ShResidencyState::promote_and_evict` evicts every requested cluster that is installed and not re-targeted, in ascending id, into one `StagedUploads` batch, submitted before `install_ready`.
- **Per-cluster packing.** `evict` walks the cluster's patches, releasing each word; a word another reference keeps is skipped. It then calls `upload_changed_compose_words` and `upload_sample_words_and_moments` with that cluster's released words alone. Both go through `pack_word_upload_spans`, which merges changed words into a span whenever the gap is at most `WORD_SPAN_MAX_GAP` (256) and copies the mirror's bytes for the whole span. A cluster's probes sit in a box of the dense grid, so its rows are separated by runs of other clusters' words; those runs are bridged, and a neighbour evicted in the same drain bridges back over them.
- **Moment texels.** `pack_moment_upload_spans` emits one row span per x-run and stacks equal rows in y. It reads the G channel from `ProbeDepthTileReferences` at pack time.
- **Sparse rows.** `evict` clears one CSR pair per freed sparse row through `StagedUploads::write_buffer`, then releases row references once per affinity row.
- **Capacity victims.** `pool_admission.rs` evicts victims in rounds inside the install pass, each round in its own batch submitted before the install retries. `walk_victims` evicts until the demand places or the list runs out, a victim that frees nothing included, and the list is every Sampleable optional target (`pressure.rs`). The controller names victims only when mandatory work is ready (`drain.rs`).
- **Optional installs.** An optional install that does not place returns `PoolShortfall` and takes no victim; the controller releases its payload and suppresses the cluster until the horizon changes (`pool_refused`, `yield_capacity_victim`). Today departures leave at the head of the drain, before any install, so an optional install takes their room in the same drain.
- **Departure order.** `departed_eviction_order` sorts least recently visible first, then least recently targeted, then id (`compare_eviction_keys`); the renderer re-sorts the request into ascending id through a `BTreeSet` (`promote_and_evict`).
- **Release work that frees nothing.** `evict` walks every patch of a cluster whatever it releases, and scans every outstanding dirty row (`rows.rs`). A cluster whose words and rows another resident holds frees nothing yet costs that walk.
- **Retirement wait.** `install_admitted` runs `retirement_wait` before any victim is walked (`pool_admission.rs`), so a short mandatory install behind a retiring generation parks while departures still hold room.
- **Rows and slots.** A cluster may name sparse rows only, with no dense slots or probe patches (`install.rs`); `evict` clears one CSR pair per freed row whatever words it released. Dense slots are first-fit over one linear range with no layer boundary (`allocator.rs`, `gpu/atlas_shape.rs`), so a node's slots can straddle two layers.
- **Waiting clusters.** A deferred cluster returns to `ready` and is offered to the shared drain every drain (controller `lifecycle.rs`, `drain.rs`).
- **Session clear.** `apply_targets` calls `clear_session` on every new generation, the first included. It clears every sparse row pair, writes the whole compose mirror, and stages a sample-word and moment update for every dense index of the grid. The first generation meets a pool `initialize_gpu` built at load (`renderer_resources/sh_family.rs`). A cleared moment texel carries its probe's G reference from `ProbeDepthTileReferences`, so clean is not zero. A controller replaces one mid-level on a streaming-mode change; capture builds its own renderer, so its controller is a first generation (`capture/prepared.rs`).
- **Staging.** `StagingPool::acquire` returns the smallest pooled buffer that fits, else creates one mapped at creation: a batch larger than every pooled buffer always creates.
- **Growth.** `install_admitted` waits behind a retiring generation (`GpuRetirementPressure`), then evicts victims, then calls `grow_to_mandatory_demand`, which places the whole mandatory union (`mandatory_demand`, `place`) and grows once to it. `grow_dense` creates the replacement atlases (`DenseTextures::new`: base, total, and the direct base and composed pools where the level has them), a grid buffer and bind groups, records one whole-extent `copy_texture` per atlas, rebinds compose, submits once, and keeps the old generation until that submission's work is done. `grow_sparse` builds whole replacement compose carriers and copies every retained row the same way. Both run inside the drain on the frame thread and record their time in `PoolGrowthCounters`. `place` clones the dense allocator and every sparse family's `FirstFitRanges` per call, and `mandatory_demand` walks every probe of every mandatory target (`pool_demand.rs`).
- **Request contract.** An eviction is a request until the renderer confirms it (`ShDrainOutcome::evicted`); the controller tolerates an unconfirmed request, since a re-targeted cluster already goes unconfirmed.

## 3. Report facts this brief adds

`streaming-frame-bounds--lightmap-pool` builds the worst-frame report. A playback row carries `render_sh_drain`, SH admitted items and bytes, and whether SH staging created a buffer. It carries no eviction count, so the diagnosis joined 5 s telemetry windows by hand. This brief adds per-frame facts: evicted clusters, released words and rows, staged bytes, copy commands, clusters carried over, clusters waiting and the longest wait so far in drains, whether a batch was out, and a growth's dense slots and sparse rows copied. It also lists the worst frame by both drains summed (Acceptance, Report).

## 4. Fixtures

- **Synthetic cohort (automated rows).** A renderer-level residency state, as the shared-storage and upload-order tests build: clusters laid as interleaved boxes over one probe volume, some sharing nodes and words, installed and promoted, then requested as one cohort. Sizes: 16, 64 and 256 clusters. Staged bytes, copy commands and released words are counted behind `cfg(test)`. The byte-for-byte row runs on the GPU upload-order fixture.
- **`stress-warren-mini-glossy` (manual rows).** It evicts 126 clusters per run with zero-admission drains up to 18 ms: the shape at reduced size.
- **Grown run (manual rows).** No measured run grew a pool, since a walk within the stored bound never grows (§4, Growth net). The brief adds a `dev-tools` launch seed that sizes the SH pool's first generation below the bound, so `stress-warren-mini-glossy`'s route grows it. The run proves growth only: its residency is not the shipped one.
- **Gap.** No engine fixture measured reaches level C's cohorts of 49–74 clusters and 200,000 or more words. The synthetic cohort carries that scale for the pass-or-fail rows. A larger engine stress map whose route evicts cohorts of 40 or more clusters would make the manual rows stronger; none was measured.

## 5. Pins

| Id | Scenario | Ordering | Expected |
|---|---|---|---|
| P1 | Cohort of interleaved clusters | One drain | Each changed word staged once per mirror, each moment texel once |
| P2 | Mixed drain | Promotion and eviction touch one word; shared word, last reference; shared word, reference live | GPU contents equal the per-cluster path's |
| P3 | Batching edges | Zero evictions; one cluster | Zero: staged bytes and GPU contents as today. One: GPU contents as today, staged bytes no more than today |
| P4 | Reuse in one drain | Eviction, then an install into the freed range | Eviction batch submitted first |
| P5 | Large cohort | 64 clusters, then 256 | Per-drain released words, cleared rows, patches walked and copies under a fixed bound, departures and victims together |
| P6 | Cohort across drains | A carried cluster re-targeted before its turn | Leaves in the controller's order, least recently seen first; each drain confirms what it released; the re-targeted cluster stays |
| P7 | Mandatory work mid-cohort | Ready mandatory install while departures remain | Carried departures are victims before any target; its evictions go ahead of departures within the drain's limit; installs once the room is made, a miss meanwhile; no target leaves and no pool grows while one could make the room |
| P8 | Session ends mid-cohort | Unload, level change or generation reset | Remainder released with the session; nothing survives |
| P9 | Departed eviction | Request drain | No departed cluster's span packed on the frame thread, except a carried departure taken as a victim (P31) |
| P10 | Room not yet clean | Install fits only in a range whose batch is out | Waits with the controller, riding each batch uncharged; the wait's miss bucket; no further victim; no growth; installs when the batch lands |
| P11 | Evict then install | Batch out; cluster re-requested and its payload ready, or another cluster first-writes a probe word the batch zeroes | Eviction writes land first; resident after, references once, no stale zero |
| P12 | Reference rewrite | Tile reference changes while a batch writing that texel is out | Texel carries the rewritten reference |
| P13 | Promotion meets a batch | A word promoted while an eviction batch naming it is out | Later state wins |
| P14 | Fast batch | Packing done before the next drain | Submitted in that drain, once; in model tests, submitted a fixed count of drains after its request |
| P15 | Session ends with a batch out | Unload, level change, generation reset | Batch dropped; no old write in the next pool |
| P16 | Replacement clear in play | A controller replaces one over a live pool, on a frame that draws a world | Per-drain bounds held; first install after the clear's last batch |
| P17 | Compose meets a batch | Compose pass between an eviction's bookkeeping and its batch landing | No sampleable word reads a freed row or node |
| P18 | Admission | A drain with a cohort leaving, a batch out or a growth spreading | Nothing charged for them or for waiting clusters, except a growth's waiters after its swap (P52); a waiting cluster rides each batch outside admission; no ready cluster in the batch while the worker sizes; every other item admitted as were those clusters absent from the offer |
| P19 | Clear before first frame | Settling after a replacement; a level's first Settling, capture's included | After a replacement the first drawn frame sees the clear complete; a first generation, capture's included, stages none |
| P20 | Growth asked | Mandatory install no victim can place | No texture or buffer created and nothing sized in that drain; the upload thread creates the generation ahead of queued level-load jobs; waiting clusters are misses until it goes live |
| P21 | Growth at scale | Pool of N, then 4N, fragmented | Each frame-thread `place` call, the retirement check's, the walk's opening call and each victim round's, under a fixed bound per demanded node and row |
| P22 | Sizing hold, then dual write | Install, eviction or growth while the worker sizes, then from the new generation's arrival to the swap | While sizing, no install, eviction or growth writes the pool and no allocator, node slot or storage reference changes; compose, promotion and tile-reference texels go on; the batch carries no ready cluster; target changes apply in their drain; from the size's return, installs that fit and evictions go on and no further growth starts on the family; from arrival, each write to the family lands in both generations, and earlier writes reach it through the slices |
| P23 | Compose meets the spread | An animated light recomposes rows every frame of the spread | After the swap the new generation holds the old one's base words, rows and latest composed words |
| P24 | Session ends mid-spread | Unload, level change, generation reset | New generation dropped whole; none of it sampled; old released with the session |
| P25 | Synchronous growth | Capture's synchronous path grows a pool | Returns with the swap done and every copy submitted |
| P26 | Unwritten room and the retired generation | Swap's first frame; the retirement completing | Every layer and buffer range written before the swap, by a copy or the zeroing, its GPU work per frame under the slice bound, so its first binding submission zeroes nothing; the retired generation dropped off the frame thread |
| P27 | Row-heavy cohort | 64, then 256 clusters naming sparse rows and few or no probe words | Per-drain cleared rows and staged bytes under the limit; the cohort spans drains |
| P28 | Optional install, carried room | An optional install fits only in a carried departure's room | Evicts that departure within the departures' share of the limit and installs; never refused or suppressed for it; if the share is spent or the room reserved, waits with the controller (P47) |
| P29 | Victim walk at the limit | Mandatory install on a fragmented pool, or one only growth can place | Evictions per drain stop at the limit; continues next drain as a miss; the room freed stays reserved; grows only once the victim list is spent |
| P30 | Limit edges | Evictions waiting; one cluster larger than the limit; growth sizing | Outside sizing at least one eviction per drain, departure or victim; a cluster over the limit leaves alone; per-drain work under the limit plus one cluster's; while the worker sizes nothing evicts; an install parked behind a retirement evicts no victim |
| P31 | Carried departure as victim | Milestone 2; a carried departure taken as a capacity victim | Packs in its victim round's batch on the frame thread; no departure packed twice |
| P32 | Promotion inside a bridged gap | Milestone 2; a word promoted while a batch is out, unnamed by it but inside one of its bridged spans | Promoted value survives; mirror matches the GPU |
| P33 | Batch out when growth starts | An eviction batch writing a family is out when that family starts to grow | Its writes reach the new generation; after the swap no cleared row holds its old pair |
| P34 | Growth slices | Pools of N and 4N; a node whose slots straddle a layer; a node or row over the per-drain bound | Per-drain copied slots and row bytes under a fixed bound, swap drain included; a record copies whole in one slice, an oversized one alone; no slice ends inside a record |
| P35 | Session ends mid-creation | Unload, level change or generation reset before the generation arrives | Dropped on arrival, off the frame thread; no pool of the next session binds it |
| P36 | Growth behind a pending drop | Growth asked while the previous retired generation awaits its drop | Nothing created until the drop has run; at most two generations per family, read from the memory ledger |
| P37 | Reset mid-clear | A second generation reset before the first clear finishes | The first clear's remaining batches dropped; the newest generation's first install follows its own clear |
| P38 | Growth sizing | A growth requested on a pool of N and 4N | Sized on the packing worker against the held pool; no drain walks the mandatory set or places its union; size equals today's |
| P39 | Waiting mandatory install across drains | A mandatory install stops at the limit and waits; the next drain the controller has no new mandatory payload ready | The waiting cluster keeps `mandatory_work_ready` true: that drain names the mandatory set and the victim list, the walk resumes, and the install lands once the room is made |
| P40 | Oversized victim | No departures waiting; a mandatory install whose next victim releases more than the limit | Evicted alone in one drain; the walk never stalls on it; per-drain work under the limit plus one cluster's |
| P41 | Departure of this drain as a victim | A departure requested in the same drain as an optional install, and as a mandatory install, that fit only in its room | Each install takes it ahead of any target in that drain; the optional install is not refused or suppressed |
| P42 | Shared cohort | 64, then 256 clusters whose words and rows another resident still holds | Per-drain patches walked under the limit; the cohort spans drains |
| P43 | Departures and victims interleaved | One drain evicts departures and, in victim rounds, interleaved clusters | Each changed word staged once per mirror across the drain's batches |
| P44 | Zeroing per frame | Pools N and 4N; a generation whose zeroing spans frames | GPU work zeroed per frame under the slice bound |
| P45 | Room freed for a waiting install | A mandatory install stops at the limit having freed part of its room; an optional or later mandatory install fits there | The freed room goes to no other install; waiting clusters retry before newly admitted ones |
| P46 | Departures during a retirement | A generation retires with carried departures and a parked mandatory install | Departures leave within the limit; the install places in the first drain their room fits it, or once the retirement completes, whichever comes first |
| P47 | Optional install, carried room out of reach | A mandatory walk spends the limit, or takes and reserves the carried departure whose room an optional install needs | The optional install waits with the controller, uncharged, not refused or suppressed; installs once a carried departure's room is free to it |
| P48 | Waiting install crosses a change | A mandatory install waits with room reserved; then it installs, leaves the targets, stops being mandatory, or meets unload, a level change or a generation reset | The reservation ends in that drain and its room returns to the pool; a cluster no longer mandatory leaves the wait and is offered and charged as optional work; no reservation reaches the next session |
| P49 | Growth request drain | A growth is requested mid-install-pass; later installs and the drain's departure pass would write the pool after it | Nothing writes the pool after the request; later installs wait with the controller; departures wait for sizing to return; the request reaches the worker only once the drain submits |
| P50 | Sizing behind queued jobs | A growth requested while a level load's decode jobs or queued eviction packs wait where the packing worker runs | Sizing picked up ahead of every queued level-load, decode and eviction-pack job; a job already running is the most it waits behind |
| P51 | Controller walks per drain | Cluster counts N and 4N; a cohort spanning drains; a wait across a growth's spread | Departure order, victim list and mandatory set cost work per drain bounded by what changed since the last drain |
| P52 | Waiters after a swap | Up to eight clusters waited on a growth; the drains after the swap have full offers | The growth's waiters charged in every drain until the last installs, first among SH items of their class and at that class's rank across resources; other waiters stay uncharged; those past the budget keep waiting; each drain's admitted bytes stay under the budget, except a waiter that alone exceeds it, which installs alone when it heads the merged order, as the first-item rule admits today |
| P53 | Clean first generation | A level loads; its controller's first batch arrives | No clear staged; before the first install the GPU holds what today's clear leaves, byte for byte, G references included |
| P54 | Session ends while sizing | Unload, level change or generation reset while the worker sizes a growth | The reset drain waits on nothing; the hold ends in that drain; the size is dropped when it returns, nothing is created from it, and no write of the reset reaches what the worker reads |
| P55 | Slice and write in one drain | A drain's slice copies a range an install, eviction zeroing or compose also writes, in each recording order | After the drain both generations hold the write |
| P56 | Batch crosses arrival | Milestone 2; an eviction batch packed before the new generation arrives, or after, lands after the slice that copied its rows | It reaches both generations; after the swap no row it cleared holds its old pair |
| P57 | Ready work during a replacement clear | A replacement controller's clusters ready while its clear spans drains | Each waits with the controller as a counted miss, riding each batch uncharged; none is refused, suppressed or charged again; each installs from the drain that submits the clear's last batch, after it |
| P58 | Size not ready | Production; the worker has not returned a size by the next drain | No drain waits on the worker; the hold lasts until the first drain after the size is ready; only capture's synchronous path waits; in model tests the size returns and the generation arrives a fixed count of drains after the request |
| P59 | Swap's own drain | The drain that lands the last slice and swaps carries the growth's waiters, uncharged | None of them installs in that drain; each returns to the controller and installs from the first drain after the swap, charged as P52 has it |
| P60 | Growth refused off the drain | Sizing meets the device limit or the whole-map cap, or creation fails on the upload thread | Nothing is created or kept; the hold ends in the drain the outcome arrives; the clusters that asked are refused there as today's growing drain refuses them, with today's warning |
| P61 | Past the old size mid-spread | A mandatory, then an optional install, each whose dense or sparse room lies only past the old size between the size's return and the swap, creation included | The mandatory install walks its victims under the limit first and waits for the swap only once they are spent; the optional one is refused and suppressed as today |
| P62 | Id-57 tables at load | A streamed level with id 57 loads; play then installs and evicts clusters with mover cells | Both tables hold the whole payload from load; no drain creates, grows or copies one; no install waits on id-57 room |
| P63 | Frames during a replacement clear | A replacement clear spans drains; frames draw between its batches | Each probe samples either the word and storage the old session left, whole, or the invalid word; no live word names a node, row or compose word the clear has already written |
| P64 | Askers gone before the size returns | Every cluster that asked leaves the targets or stops being mandatory while the worker sizes | The size is dropped when it returns; nothing is created; the hold ends in that drain; a mandatory cluster the hold left out, which never asked, does not keep it |
| P65 | Waiter unplaced after the swap | Installs between the size's return and the swap took room the size counted | The waiter leaves the growth's charged set; it parks behind the retirement, charged as today's deferral is, then walks victims under the limit, uncharged, and grows only once they are spent |
| P66 | Batch ready while sizing | Milestone 2; an eviction batch finishes packing while the worker sizes a growth | It lands in the first drain after the size returns, once; nothing it writes or releases changes during the hold |
| P68 | Bucket edges | Ready work during a sizing hold; a growth's waiter past the budget after its swap | The first counts in the wait's bucket; the second in held by drain budget |
| P69 | Wait bucket | A cluster waits on eviction writes, the eviction limit, a replacement clear or a growth; another is parked behind a retiring generation | Each drawn frame of the first counts in the wait's bucket alone; on the surfaces, which count episodes, its episode counts there whatever its first frame's cause; the parked one stays in held by drain budget |
| P73 | Fixed counts meet a deferral | Model tests; an eviction batch whose fixed count falls inside a sizing hold; a generation whose fixed count falls before the previous retired generation's drop | The batch lands in the first drain after the size returns, and the generation arrives in the first drain after the drop, each from its fixed count on; repeats agree exactly |
| P74 | Drain the size returns | The worker's size is ready before drain D; D's batch was built while the pool was reported held | In D the hold ends: eviction requests confirm, a batch ready during sizing lands (P66), and the asker check runs (P64); D's batch carries no ready cluster, so installs resume from D+1, and a ready cluster left out of D's batch counts in the wait's bucket |
| P75 | Askers gone after the size returns | Every asker leaves the targets or stops being mandatory after the size returns, before arrival or mid-spread | The growth runs to its swap; no cluster is charged as its waiter after it |
| P76 | Room taken after the swap | A growth's waiter cut past the budget after the swap; in a later drain an install ranked ahead of it takes the room it placed in | It leaves the charged set from the drain after it first fails to place, and waits as P65 has it |
| P77 | First slice into a dense layer | A slice copies records into a layer of the new dense generation | That layer's zeroing landed before the generation arrived; no slice copies into an uninitialized layer, so no drain submits wgpu's whole-layer clear |
| P78 | Per-update state walk | Cluster counts N and 4N; a cohort spanning drains; a wait across a growth's spread | The controller's per-update state walk costs work per update bounded by what changed since the last |

## 6. Commitments touched

- `rendering_pipeline.md` §4: *Shared storage* (a freed range is zeroed and cleared in a batch submitted before any install can reuse it), *Capacity order* (a mandatory install evicts and retries in its drain), the hysteresis timer contract ("evicted once its window passes"), and the upload-batch paragraph (each drain's promotion and eviction work reaches the GPU as one batch). Milestone 2 turns that one batch into one per landing. The per-drain eviction limit rewords the timer contract, puts carried departures first in capacity order, makes them victims for optional installs, and lets a mandatory install wait across drains for its victims. *Pool size* ("every growth holds two pools alive") and *Capacity order* (one growth in the drain that needs it): growth slices keep both pools alive for the spread, and a mandatory install past the old size waits on a growth once its victims are spent, beside today's mandatory work that would grow a retiring family. When a pool grows and how far is unchanged. *Bounded SH pool* sizes id 57's pooled tables to the dense pool's share and grows them as a net: both are sized to the whole payload at load and never grow in play. The miss-bucket paragraph counts an SH episode by its first frame: an episode with any drawn frame in a wait counts in the wait's bucket.
- `large-map-spatial-residency.md`'s no-pop-in rule (owner, 2026-09-28): a miss fallback cannot stand in for residency on interior maps. The late-surface rule is an exception to it, bounded by the wait ceiling; `lightmap-pool`'s promotion recorded it there.
- `plans/done/spatial-residency--sh-bounded-pool`: set capacity order, shared storage and the R1–R3 orderings P11 extends.
- `drafts/streaming-drain-time-budget`: its non-goals keep SH eviction outside the admission budget at "about 0.4 ms/MiB", own the oversized first item, and name the staging pool's thrash a direct fix. The mechanism does not conflict; the eviction figure is stale. Both briefs add fields to playback rows.
- `ready/E25--seamless-seam`: streams B's first generation while A plays, so both levels' evictions share A's frames; B's first generation arrives clean. It needs an amendment naming these bounds, and one stating that two loads' eviction work shares one per-frame bound. Seams more, the same for both pools: which cap growth and regrow copies charge (E25 charges SH regrow copies to the install cap; growth here is uncharged), and how a growth meets the fit guard: a growth waiting for the second level's pools to release holds past the wait ceiling by design, and a spread lengthens the guard's wait.

## 7. Options weighed

1. **Limit eviction work per drain**, carrying the rest. Deterministic, low risk; changes the timer contract's wording. Chosen (owner, 2026-12-12). Widened after the detail review: capacity victims share the limit, mandatory-serving evictions first, and it counts words, rows and staged bytes (owner, 2026-12-12).
2. **Lazy eviction.** Removes nearly all eviction drains on level C; under memory pressure the cost lands on install frames, fragmentation recovers later, and whole-map behaviour changes. Non-goal.
3. **Cheaper evictions** (milestone 1): one span set per drain, less or no bridging.
4. **Worker packing** (milestone 2). Builds whatever the checkpoint shows: frame-thread CPU will be contested by AI and by features not built yet (owner, 2026-12-12). Reaffirmed after the direction review showed the per-drain eviction limit meets the bounded rule alone: SH eviction is slow per byte, and the SH-densest levels stress it most (owner, 2026-12-12).
5. **Stagger the hysteresis timer.** No cohort forms; each cluster's departure time changes. Rejected (owner, 2026-12-12): a teleport or fast traversal still forms a cohort.
6. **Leave growth as is**, since no measured run grew. Rejected (owner, 2026-12-12): E25 grows pools while a second level is held, and a growth's creation and copies grow with the pool.
7. **Create the generation on the frame thread unless the checkpoint shows creation slow.** Rejected (owner, 2026-12-12), as `lightmap-pool` `research.md` §7 option 8: a large generation is a driver allocation of its own, untimed on either perf target.
8. **Zero on reuse.** Eviction becomes bookkeeping alone, and the install that reuses a slot zeroes the stale references to it in its own batch, which still meets §4 (Shared storage)'s rule that a freed range is clean before reuse. It would remove eviction staging, milestone 2's worker and the wait for clean room, and shrink the session clear. Costs: a reverse index from slot to probe words; probes that are not resident keep sampling the departed cluster's light until reuse, so misses stop matching the picture; and §4's shared-storage text changes. Raised by the direction review, 2026-12-12; not measured. Not taken: a probe that keeps a departed cluster's light draws wrong light rather than late light, which the late-surface rule does not accept, and the reverse index is new state on every install.
9. **Victims outside the limit**, since a victim's work tracks its drain's admitted install. Rejected (owner, 2026-12-12): `walk_victims` evicts until placement succeeds, however many victims that takes, so a fragmented pool bursts like a cohort.
10. **Re-offer waiting clusters every drain**, as today. Rejected (owner, 2026-12-12): every re-offer is charged again and crowds the drain, so a wait would cost admission as well as time.
11. **Count staged bytes in the limit.** Rejected (owner, 2026-12-12): after milestone 2 the frame thread cannot know packed bytes when it stops, and once each word is staged once, words and rows bound them.
12. **Leave freed room unreserved**, accepting extra victims and possible growth. Rejected (owner, 2026-12-12): a waiting install could lose its room every drain.
13. **Scale per-drain bounds so every wait ends within the ceiling.** Rejected (owner, 2026-12-12): the ceiling gates measured content; a wait that grows with the pool is reported and stops for the owner.
14. **Track mandatory demand incrementally for sizing.** Rejected (owner, 2026-12-12) for sizing on the worker: a seam or teleport still changes the set wholesale in one drain, and the growth drain's union placement stays.
15. **Keep waiting clusters' payloads in the renderer.** Rejected (owner, 2026-12-12, reversing round 1's placement): a cluster outside the controller's ready set stops `mandatory_work_ready`, so the next drain names no victims, and leaving the targets, demotion and a reset each need a rule for it. In the controller, today's rules cover all three.
16. **Leave waiters uncharged in the drains after a swap.** Rejected (owner, 2026-12-12): up to eight waiters would install on top of a full budget, and one oversized cluster alone held frames for 20–40 ms (§1). Charging only the first drain moves that burst one drain later, so the growth's waiters are charged until the last installs (owner, 2026-12-13).
17. **Size growth from a family held alone.** Rejected (owner, 2026-12-12): sizing reads storage references and node slots every family shares, and other families' departures write them; the whole pool holds for the short sizing step instead.
18. **Name the controller's walks as measured exceptions.** Rejected (owner, 2026-12-12): `lightmap-pool` takes its own in, and the shared rule admits none.
19. **Hold the growing family through the spread.** Simpler: no write reaches two generations. Rejected (owner, 2026-12-13): it stops installs that fit and evictions for a spread that grows with the pool, so bigger levels trip the wait ceiling by design. Growth keeps addresses, so writing both generations waits only the clusters past the old size; the short sizing hold stays.
20. **Clear the first generation in its first drain**, as today. Rejected (owner, 2026-12-13): the pool was created moments before at load, so the clear is load setup a drain happened to run; creating it clean removes the clear from play for E25's second level too.
21. **Freeze every write while the worker sizes.** Simpler to prove. Rejected (owner, 2026-12-13): sizing reads neither compose's atlases, tile-reference texels nor the sample words promotion writes, which growth never replaces, and freezing them stops animated lights and mover depth tiles, which the cyberpunk look leans on.
22. **Wait for the swap with any install past the old size.** Rejected (owner, 2026-12-13): victims can make room inside the old size, as today's capacity order has them do, and an optional install waiting on a growth would be a new class of wait.
23. **Leave the mover-channel growth in its drain.** Rejected (owner, 2026-12-13): movers are doors, closets and reveal geometry, so that pool grows at set-pieces, where a hitch is most visible, and the shared rule admits no exception. Option 26 then took growth out of play for that pool altogether.
24. **One per-frame streaming budget both drains charge.** Rejected (owner, 2026-12-13), as `lightmap-pool`'s option 22: the drains count different work on resources that differ by target, and a split's idle share costs late frames, not a hitch.
25. **Count these waits in `held by drain budget`.** No new bucket. Rejected (owner, 2026-12-13), as `lightmap-pool`'s option 23: that bucket already takes the install budget's cut and a retiring generation's deferrals, while these waits' levers are the eviction limit, the slice bound and SH's share of the frame.
26. **Grow the id-57 tables in slices, as the SH families grow.** Keeps today's memory. Rejected (owner, 2026-12-13): id 57 grows inside any install and refuses none, so slicing it needed rules of its own for its waits, their charging, a concurrent SH growth and carried departures holding its cells, each opening the next; sizing both tables to the whole payload at load removes growth from play at the cost of that payload's bytes, which the level-entry run reports.
27. **Charge every waiter first once its room is ready.** One rule for growth, eviction-batch and clear waits. Not taken (owner, 2026-12-13): a growth's waiters arrive together at its swap, up to eight, while an eviction batch's waiters wait one batch and a replacement clear comes only with a streaming-mode change.
