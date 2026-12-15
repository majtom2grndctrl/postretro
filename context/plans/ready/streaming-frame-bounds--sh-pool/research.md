# streaming-frame-bounds--sh-pool: research

Measurements, source facts, fixtures and pins behind `index.md`. Source read at cfbcaad14; the cited SH, upload and playback files are unchanged since 5fa1f39c7 and since the first measured build, `main` 8b26ec51d.

## 1. Measurements

Two sets. The first found eviction bursts on the GTX 1660 Super. The second, a Mac baseline, found that install drains are the larger cost on the engine's SH-dense fixture.

### 1.1 GTX 1660 Super, 2026-12-12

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

**Large installs.** Only `stress-warren-mini-glossy` shows them: 34 and 31 route frames admitted exactly one SH cluster of 8.0–14.8 MiB over the 8 MiB cap. Their charged intervals had a median of 19.8–19.9 ms and a maximum of 36–40 ms, with `render_sh_drain` up to 34 ms. Nine of the far-point run's ten worst frames, and six of the smoothed run's, are charged to one. The first-item rule admits a cluster over the cap alone, so the cap does not bound them.

**Inferred, not measured.** One span set per drain with no eviction bridging: 10–20 times fewer staged bytes, a 77 ms drain to about 20–25 ms. The release bookkeeping, about 19 ms of it on those drains, remains. A bound near 15,000 released words per drain would keep an eviction drain near 5 ms and clear the largest cohort in about 15 drains.

### 1.2 Mac perf target, 2026-12-15

`main` cfbcaad14, no code changed. AMD Radeon Pro 5300M, Metal, no `TIMESTAMP_QUERY` and so no GPU timing. Release with `dev-tools`, `--present-mode no-vsync`, `--camera-route-hold 60`, `POSTRETRO_CPU_TIMING=1`, frame-locked. Routes: `generate-camera-route`, far-point and smoothed, seed `0x5eedb10c`, 2,000 steps. Reductions, reducer and environment records: `measurements/sh-pool-mac-baseline/` on branch `streaming-frame-bounds--lightmap-pool--mac-runs` (a0ee9845c). The playback records are not kept.

| Run | Route frames | `render_sh_drain` p50 / p99 / p99.9 / max (ms) | Frames over 3 / 10 / 20 ms | Drains admitting nothing: over 3 / over 10 ms, worst |
|---|---|---|---|---|
| `stress-warren-mini-glossy`, far-point (second of two runs) | 113,265 | 0.009 / 5.07 / 23.5 / 74.7 | 1,469 / 736 / 189 | 631 / 125, 31.7 ms |
| `stress-warren-mini-glossy`, smoothed | 218,751 | 0.010 / 1.57 / 18.5 / 64.2 | 1,506 / 759 / 185 | 683 / 146, 35.8 ms |
| `campaign-test`, far-point | 100,459 | 0.008 / 0.012 / 0.029 / 9.7 | 3 / 0 / 0 | none; the worst frame is level entry's first hold frame |

The far-point run was made twice and agrees: p99 4.97 and 5.07 ms, worst 72.2 and 74.7 ms. The first run's record was overwritten, so every other figure here is the second run's.

**The worst frames are installs.** The twelve worst frames of each glossy run admitted one or two clusters:

| Admitted | Staging buffer created | `render_sh_drain` (ms) | ms per MB |
|---|---|---|---|
| 2 × 7,657,736 B | no | 59.5–66.0 (ten frames, far-point) | 3.9–4.3 |
| 15,464,856 B | no | 40.8, 48.1, 51.3 | 2.6–3.3 |
| 15,464,856 B | yes | 64.2, 74.7 | 4.2–4.8 |
| 12,318,688 B | no | 40.6–43.4 (nine frames, smoothed) | 3.3–3.5 |

- In the far-point run 894 drains admitted at least one cluster: median 12.11 ms, 838 of them over 3 ms. The 420 that admitted more than 7 MB had a median of 16.3 ms; the 474 that admitted 7 MB or less, 9.39 ms. The run admitted 1,107 clusters and 5.64 GB, about 5.1 MB a cluster.
- One far-point drain and two smoothed drains created a staging buffer. The two created-buffer rows above run 13–34 ms over the warm installs of the same cluster; a 16 MiB buffer at the creation rate `lightmap-pool` measured on this machine (§9) is about 22 ms. So creation is the cost of one or two frames a run, and of none of the other frames over 3 ms.
- The 5 s `[SH streaming]` lines kept from a far-point run sum to 1,052 installs, 5,444 MiB decoded and 11.87 s of install CPU: 11.3 ms an install, 2.2 ms a MiB. The spike's warm fit was 1.0–1.2 ms a MiB with compose included (`drafts/streaming-drain-time-budget`).
- Those lines count 1,043 evictions, ten at most in a window, and no pool growth. No pool grew in any run of either set.
- The stalls are held frames. Frame 58452 spent 66.0 ms in the drain and 74.0 ms in the whole render stage, and 133 frames of the run pair more than 4 ms in the drain with a frame interval over 30 ms. A held frame's length shows in the next row's `interval_us`; the reductions list each row's own interval, so no next-row figure is quoted here.
- `campaign-test` has no stall in play. The cost follows cluster bytes, so it is specific to SH-dense content.

**What this set does not show.** A playback row carries no eviction, promotion or copy count, so a drain that admitted nothing cannot be split into eviction and the promotion of a cluster installed a drain earlier; both run there (`promote_and_evict`). The row carries no phase times either, so which step of a warm install dominates is not measured. `index.md`'s first step is that split.

**Against the first set.** §1.1 read the mini-glossy fixture as the eviction shape at reduced size, with zero-admission drains up to 18 ms. On the Mac those drains reach 31.7–35.8 ms, but the install drains are twice as long, and more of them pass 3 ms: 838 against 631 on far-point, 823 against 683 on smoothed. §1.1's large-install rows are the same finding on the 1660 at about half the time: up to 34 ms in the drain there, 75 ms here.

**Inferred, not measured.** A warm 15 MB install passes over its bytes three times on the frame thread (§2, Install path) and then finishes one encoder: the copies, the encoder finish, the submit and the release of the payload are the candidates. `lightmap-pool` measured `finish` at 73% of a 256-copy slice drain on this machine (§9); an SH install's copy count is not in any record.

## 2. Source facts

- The `render_sh_drain` stage brackets one call, `Renderer::drain_sh_residency`: the residency drain, then the mover depth-tile write.
- **Cohort.** `ShResidencyController::update_targets` stamps every cluster that left the horizon this frame with the same `hysteresis_started_at`. `unsuppressed_target_classes` keeps a departed cluster as a Hysteresis target while the stamp is younger than `HYSTERESIS_SECONDS` (2.0). `departed_eviction_order` returns every Sampleable cluster outside the targets, unpinned and not mandatory, and `begin_drain` puts the whole list in the hand-off (`ShDrainBatch`) on every drain unless the pool holds the whole map.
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
- **Install path.** `install_ready` runs each admitted cluster through `install_admitted` on the frame thread. `stage_install` references nodes, allocates slots and rows and rewrites compose words under `InstallJournal`; inside it `collect_sparse_rows` parses each sparse block through `parse_sparse_rows`, which copies every row's lights, offsets and f16 tiles into owned vectors (`ParsedSparseRow`). `validate_staged_on_gpu` checks headers, counts and ranges, and reads no payload body. `stage_uploads` then packs tiles span by span through a scratch vector (`pack_isolated_upload_span`) and appends every write to the batch's byte vector. `StagedUploads::submit` acquires staging, copies the byte vector into the mapped buffer, records one copy per write, finishes the encoder and submits. The payload drops on the frame thread when the drain returns. So the bytes are copied on parse, on pack and into staging.
- **One batch per install.** Each install submits its own batch (`install`), so a drain admitting two clusters acquires staging, finishes and submits twice.
- **Staging pool.** The SH pools own a `StagingPool` and one scratch vector, kept up to 16 MiB (`MAX_RETAINED_UPLOAD_SCRATCH_BYTES`). The pool keeps up to 64 MiB of returned buffers, sized in 4 MiB steps past 4 MiB; `recycle` maps a buffer again once its submission completes. A playback row's `cold_sh` is true when that pool created a buffer during the drain (`playback/record/row.rs`).
- **Promotion.** `promote_completed` runs at the head of `promote_and_evict`. For each installed cluster whose compose epochs have passed it copies each probe's compose word to the sampled mirror and stages that cluster's sample words and moment texels.
- **Mover-driven writes.** `flush_depth_tile_texels` repacks probes whose tile reference a mover rewrote since the last drain, and `write_mover_depth_tiles` follows the residency drain inside the same stage (`drain_sh_residency`). Neither is asked for by the controller.
- **Upload thread.** One renderer-owned thread runs jobs first in, first out, each to completion (`upload_thread.rs`). It holds its own `GpuDevice`, reopens the submitter's memory claim, and turns a panic into the job's error. A level load's set builds there as one job. `lightmap-pool` adds an in-play lane (`UploadThread::submit_in_play`) whose jobs run ahead of every queued job and after the one running.
- **Submit chokepoint.** Residency batches submit through `UploadQueue::submit`, which first flushes the frame's pending staged writes (`uploads/staged_uploads.rs`, module comment).
- **Permits.** The controller holds at most eight stream permits (`MAX_STREAM_PERMITS`), at most half of them for optional work. A cluster keeps its permit and ready-byte charge until the renderer reports it accepted, refused or dropped, and `apply_drain_outcome` rejects an accepted cluster that is no longer a target (`lifecycle.rs`).
- **Request contract.** An eviction is a request until the renderer confirms it (`ShDrainOutcome::evicted`); the controller tolerates an unconfirmed request, since a re-targeted cluster already goes unconfirmed.

## 3. Report facts this brief adds

`streaming-frame-bounds--lightmap-pool` builds the worst-frame report. A playback row carries `render_sh_drain`, SH admitted items and bytes, and whether SH staging created a buffer. It carries no eviction count, so the diagnosis joined 5 s telemetry windows by hand. This brief adds per-frame facts: the drain's time per phase, placed and installed clusters with their bytes, evicted clusters, released words and rows, staged bytes, copy commands and slices landed, clusters carried over, clusters waiting and the longest wait so far in drains, bytes in hand, whether a batch was out, the stream thread's build time, and a growth's dense slots and sparse rows copied. It also lists the worst frame by both drains summed (Acceptance, Report). The phase split comes first, on the baseline: §1.2 could not say which step of an install dominates.

## 4. Fixtures

- **Synthetic cohort (automated rows).** A renderer-level residency state, as the shared-storage and upload-order tests build: clusters laid as interleaved boxes over one probe volume, some sharing nodes and words, installed and promoted, then requested as one cohort. Sizes: 16, 64 and 256 clusters. Staged bytes, copy commands and released words are counted behind `cfg(test)`. The byte-for-byte row runs on the GPU upload-order fixture.
- **Synthetic installs (automated rows).** Clusters of N and 4N bytes on the same state, built as `sh_install_cost_model` builds its chunks, with a stand-in stream thread a test holds and releases by handshake. Bytes staged, buffers created, copies recorded and encoders finished are counted per thread behind `cfg(test)`.
- **`stress-warren-mini-glossy` (manual rows).** A 2,000-step route admits about 1,100 clusters of 5 MB on average, up to 15.5 MB, and evicts about 1,000 (§1.2). The manual rows use 2,000-step routes at seed `0x5eedb10c`, as §1.2 did; §1.1's 300-step routes are too short to compare against.
- **`campaign-test` (manual rows).** The control: no SH stall in play (§1.2).
- **Grown run (manual rows).** No measured run grew a pool, since a walk within the stored bound never grows (§4, Growth net). The brief adds a `dev-tools` launch seed that sizes the SH pool's first generation below the bound, so `stress-warren-mini-glossy`'s route grows it. The run proves growth only: its residency is not the shipped one.
- **Gap.** No engine fixture measured reaches level C's cohorts of 49–74 clusters and 200,000 or more words. The synthetic cohort carries that scale for the pass-or-fail rows. A larger engine stress map whose route evicts cohorts of 40 or more clusters would make the manual rows stronger; none was measured.

## 5. Pins

| Id | Scenario | Ordering | Expected |
|---|---|---|---|
| P1 | Cohort of interleaved clusters | One drain | Each changed word staged once per mirror, each moment texel once |
| P2 | Mixed drain | Promotion and eviction touch one word; shared word, last reference; shared word, reference live | Once the drain's batches land, GPU contents equal the per-cluster path's |
| P3 | Batching edges | Zero evictions; one cluster | Zero: staged bytes and GPU contents as today. One: GPU contents as today, staged bytes no more than today |
| P4 | Order | A batch is built while an earlier one still has slices to land; an eviction, then an install into the freed range, in one drain or across drains | Batches land in request order, the later one waiting behind the earlier; the eviction's zeroing is submitted first |
| P5 | Large cohort | 64 clusters, then 256 | Per-drain released words, cleared rows, patches walked and requested writes under a fixed bound, departures and victims together |
| P6 | Cohort across drains | A carried cluster re-targeted before its turn | Leaves in the controller's order, least recently seen first; each drain confirms what it released; the re-targeted cluster stays |
| P7 | Mandatory work mid-cohort | Ready mandatory install while departures remain | Carried departures are victims before any target; its evictions go ahead of departures within the drain's limit; placed once the room is made, a miss meanwhile; no target leaves and no pool grows while one could make the room |
| P8 | Session ends mid-cohort | Unload, level change or generation reset | Remainder released with the session; nothing survives |
| P9 | Frame thread's share | Drains that place installs of N and 4N bytes, evict a cohort, promote and land slices | The frame thread stages no byte, creates no staging buffer, records no copy and finishes no encoder for SH streaming; its counted bookkeeping is equal for two clusters of equal node, patch and row counts and four times the bytes |
| P10 | Room whose zeroing is out | Install fits only in a range whose eviction batch is out | Placed in that drain; no wait, no further victim, no growth; the zeroing lands first (P4) |
| P11 | Evict then install | Eviction batch out; the cluster requested again and its payload ready, or another cluster first-writes a probe word the batch zeroes | Eviction writes land first; resident after, references once, no stale zero |
| P12 | Reference rewrite | Tile reference changes while a batch writing that texel is out | Texel carries the rewritten reference |
| P13 | Promotion meets a batch | A word promoted while an eviction batch naming it is out | Later state wins |
| P14 | Landing | A batch built before the next drain; model tests | Submitted in that drain, once; in model tests, landed a fixed count of drains after its request |
| P15 | Session ends with work in the stream | Unload, level change, generation reset; requests queued, a batch in build, slices built and unlanded | All dropped; no old write in the next pool; the reset drain waits on nothing; payloads and staging released off the frame thread |
| P16 | Replacement clear in play | A controller replaces one over a live pool, on a frame that draws a world | Per-drain bounds held; first install placed after the clear's last batch lands |
| P17 | Sampling meets a batch | Frames drawn between an eviction's request and its landing, and after | Before it lands every word the GPU can sample names storage no later write has reused; after, no sampleable word names a freed row or node |
| P18 | Admission | A drain with a cohort leaving, batches out or a growth spreading | Nothing charged for them or for waiting clusters, except a growth's waiters after its swap (P52); a placed cluster charged once and not offered again; a waiting cluster rides each hand-off outside admission; no ready cluster in the hand-off while the stream thread sizes; every other item admitted as were those clusters absent from the offer |
| P19 | Clear before first frame | Settling after a replacement; a level's first Settling, capture's included | After a replacement the first drawn frame sees the clear complete; a first generation, capture's included, stages none |
| P20 | Growth asked | Mandatory install no victim can place | No texture or buffer created and nothing sized in that drain; the upload thread creates the generation ahead of queued level-load jobs; waiting clusters are misses until it goes live |
| P21 | Growth at scale | Pool of N, then 4N, fragmented | Each frame-thread `place` call, the retirement check's, the walk's opening call and each victim round's, under a fixed bound per demanded node and row |
| P22 | Sizing hold, then dual write | Install, eviction or growth while the stream thread sizes, then from the new generation's arrival to the swap | While sizing, nothing is placed, evicted or grown and no allocator, node slot or storage reference changes; batches requested earlier land; compose, promotion and tile-reference texels go on; the hand-off carries no ready cluster; target changes apply in their drain; from the size's return, installs that fit and evictions go on and no further growth starts on the family; from arrival, each write to the family lands in both generations, and earlier writes reach it through the slices |
| P23 | Compose meets the spread | An animated light recomposes rows every frame of the spread | After the swap the new generation holds the old one's base words, rows and latest composed words |
| P24 | Session ends mid-spread | Unload, level change, generation reset | New generation dropped whole; none of it sampled; old released with the session |
| P25 | Synchronous growth | Capture's synchronous path grows a pool | Returns with every batch landed, the swap done and every copy submitted |
| P26 | Unwritten room and the retired generation | Swap's first frame; the retirement completing | Every layer and buffer range written before the swap, by a copy or the zeroing, its GPU work per frame under the slice bound, so its first binding submission zeroes nothing; the retired generation dropped off the frame thread |
| P27 | Row-heavy cohort | 64, then 256 clusters naming sparse rows and few or no probe words | Per-drain cleared rows and staged bytes under the limit; the cohort spans drains |
| P28 | Optional install, carried room | An optional install fits only in a carried departure's room | Evicts that departure within the departures' share of the limit and is placed; never refused or suppressed for it; if the share is spent or the room held, waits with the controller (P47) |
| P29 | Victim walk at the limit | Mandatory install on a fragmented pool, or one only growth can place | Evictions per drain stop at the limit; continues next drain as a miss; the room freed stays held for it; grows only once the victim list is spent |
| P30 | Limit edges | Evictions waiting; one cluster larger than the limit; growth sizing | Outside sizing each drain makes progress on at least one eviction, departure or victim; per-drain work under the limit plus one record's; while the stream thread sizes nothing evicts; an install parked behind a retirement evicts no victim |
| P32 | Promotion inside a bridged gap | A word promoted while an eviction batch is out, unnamed by it but inside one of its bridged spans | Promoted value survives; mirror matches the GPU |
| P33 | Batch out when growth starts | An eviction batch writing a family is out when that family starts to grow | Its writes reach the new generation; after the swap no cleared row holds its old pair |
| P34 | Growth slices | Pools of N and 4N; a node whose slots straddle a layer; a node or row over the per-drain bound | Per-drain copied slots and row bytes under a fixed bound, swap drain included; the frame thread records none; a record copies whole in one slice, an oversized one alone; no slice ends inside a record |
| P35 | Session ends mid-creation | Unload, level change or generation reset before the generation arrives | Dropped on arrival, off the frame thread; no pool of the next session binds it |
| P36 | Growth behind a pending drop | Growth asked while the previous retired generation awaits its drop | Nothing created until the drop has run; at most two generations per family, read from the memory ledger |
| P37 | Reset mid-clear | A second generation reset before the first clear finishes | The first clear's remaining batches dropped; the newest generation's first install follows its own clear |
| P38 | Growth sizing | A growth requested on a pool of N and 4N | Sized on the stream thread against the held pool; no drain walks the mandatory set or places its union; size equals today's |
| P39 | Waiting mandatory install across drains | A mandatory install stops at the limit and waits; the next drain the controller has no new mandatory payload ready | The waiting cluster keeps `mandatory_work_ready` true: that drain names the mandatory set and the victim list, the walk resumes, and the install is placed once the room is made |
| P40 | Oversized victim | No departures waiting; a mandatory install whose next victim releases more than the limit | The victim leaves across drains; the walk never stalls on it; per-drain work under the limit plus one record's |
| P41 | Departure of this drain as a victim | A departure requested in the same drain as an optional install, and as a mandatory install, that fit only in its room | Each install takes it ahead of any target in that drain; the optional install is not refused or suppressed |
| P42 | Shared cohort | 64, then 256 clusters whose words and rows another resident still holds | Per-drain patches walked under the limit; the cohort spans drains |
| P43 | Departures and victims interleaved | One drain evicts departures and, in victim rounds, interleaved clusters | Each changed word staged once per mirror across the drain's requests |
| P44 | Zeroing per frame | Pools N and 4N; a generation whose zeroing spans frames | GPU work zeroed per frame under the slice bound |
| P45 | Room freed for a waiting install | A mandatory install stops at the limit having freed part of its room; an optional or later mandatory install fits there | The freed room goes to no other install; waiting clusters retry before newly admitted ones |
| P46 | Departures during a retirement | A generation retires with carried departures and a parked mandatory install | Departures leave within the limit; the install is placed in the first drain their room fits it, or once the retirement completes, whichever comes first |
| P47 | Optional install, carried room out of reach | A mandatory walk spends the limit, or takes and holds the carried departure whose room an optional install needs | The optional install waits with the controller, uncharged, not refused or suppressed; placed once a carried departure's room is free to it |
| P48 | Waiting install crosses a change | A mandatory install waits with room held; then it is placed, leaves the targets, stops being mandatory, or meets unload, a level change or a generation reset | The hold on the room ends in that drain and it returns to the pool; a cluster no longer mandatory leaves the wait and is offered and charged as optional work; no held room reaches the next session |
| P49 | Growth request drain | A growth is requested mid-install-pass; later installs and the drain's departure pass would change the pool after it | Nothing is placed or evicted after the request; later installs wait with the controller; departures wait for sizing to return; the request reaches the stream thread only once the drain returns |
| P50 | Sizing behind queued builds | A growth requested while builds are queued on the stream thread | Sizing picked up ahead of every queued build; a build already running is the most it waits behind |
| P51 | Controller walks per drain | Cluster counts N and 4N; a cohort spanning drains; a wait across a growth's spread | Departure order, victim list and mandatory set cost work per drain bounded by what changed since the last drain |
| P52 | Waiters after a swap | Up to eight clusters waited on a growth; the drains after the swap have full offers | The growth's waiters charged in every drain until the last is placed, first among SH items of their class and at that class's rank across resources; other waiters stay uncharged; those past the budget keep waiting; each drain's admitted bytes stay under the budget, except a waiter that alone exceeds it, which is placed alone when it heads the merged order, as the first-item rule admits today |
| P53 | Clean first generation | A level loads; its controller's first hand-off arrives | No clear requested; before the first install the GPU holds what today's clear leaves, byte for byte, G references included |
| P54 | Session ends while sizing | Unload, level change or generation reset while the stream thread sizes a growth | The reset drain waits on nothing; the hold ends in that drain; the size is dropped when it returns, nothing is created from it, and no write of the reset reaches what the stream thread reads |
| P55 | Slice and write in one drain | A drain requests a slice over a range an install, eviction zeroing or compose also writes, in each order | After they land both generations hold the write |
| P56 | Batch crosses arrival | An eviction batch requested before the new generation arrives, or after, lands after the slice that copied its rows | It reaches both generations; after the swap no row it cleared holds its old pair |
| P57 | Ready work during a replacement clear | A replacement controller's clusters ready while its clear spans drains | Each waits with the controller as a counted miss, riding each hand-off uncharged; none is refused, suppressed or charged again; each is placed from the drain that submits the clear's last batch, after it |
| P58 | Size not ready | Production; the stream thread has not returned a size by the next drain | No drain waits on the stream thread or the upload thread; the hold lasts until the first drain after the size is ready; only capture's synchronous path waits; in model tests the size returns and the generation arrives a fixed count of drains after the request |
| P59 | Swap's own drain | The drain that lands the last slice and swaps carries the growth's waiters, uncharged | None of them is placed in that drain; each returns to the controller and is placed from the first drain after the swap, charged as P52 has it |
| P60 | Growth refused off the drain | Sizing meets the device limit or the whole-map cap, or creation fails on the upload thread | Nothing is created or kept; the hold ends in the drain the outcome arrives; the clusters that asked are refused there as today's growing drain refuses them, with today's warning |
| P61 | Past the old size mid-spread | A mandatory, then an optional install, each whose dense or sparse room lies only past the old size between the size's return and the swap, creation included | The mandatory install walks its victims under the limit first and waits for the swap only once they are spent; the optional one is refused and suppressed as today |
| P62 | Id-57 tables at load | A streamed level with id 57 loads; play then installs and evicts clusters with mover cells | Both tables hold the whole payload from load; no drain creates, grows or copies one; no install waits on id-57 room |
| P63 | Frames during a replacement clear | A replacement clear spans drains; frames draw between its batches | Each probe samples either the word and storage the old session left, whole, or the invalid word; no live word names a node, row or compose word the clear has already written |
| P64 | Askers gone before the size returns | Every cluster that asked leaves the targets or stops being mandatory while the stream thread sizes | The size is dropped when it returns; nothing is created; the hold ends in that drain; a mandatory cluster the hold left out, which never asked, does not keep it |
| P65 | Waiter unplaced after the swap | Installs between the size's return and the swap took room the size counted | The waiter leaves the growth's charged set; it parks behind the retirement, charged as today's deferral is, then walks victims under the limit, uncharged, and grows only once they are spent |
| P66 | Batches during sizing | Batches requested before a sizing hold are built, or finish building, while the stream thread sizes | Each lands as it is built, once; no allocator, node slot or storage reference changes when it does |
| P68 | Bucket edges | Ready work during a sizing hold; ready work held by the in-hand cap; a growth's waiter past the budget after its swap | The first two count in the wait's bucket; the third in held by drain budget |
| P69 | Wait bucket | A cluster waits on its install batch, the eviction limit, the in-hand cap, a replacement clear or a growth; another is parked behind a retiring generation | Each drawn frame of the first counts in the wait's bucket alone; on the surfaces, which count episodes, its episode counts there whatever its first frame's cause; from install to sampleable it counts in compose, as today; the parked one stays in held by drain budget |
| P73 | Fixed counts meet a deferral | Model tests; a generation whose fixed count falls before the previous retired generation's drop | The generation arrives in the first drain after the drop, from its fixed count on; repeats agree exactly |
| P74 | Drain the size returns | The stream thread's size is ready before drain D; D's hand-off was built while the pool was reported held | In D the hold ends: eviction requests confirm and the asker check runs (P64); D's hand-off carries no ready cluster, so placement resumes from D+1, and a ready cluster left out of D's hand-off counts in the wait's bucket |
| P75 | Askers gone after the size returns | Every asker leaves the targets or stops being mandatory after the size returns, before arrival or mid-spread | The growth runs to its swap; no cluster is charged as its waiter after it |
| P76 | Room taken after the swap | A growth's waiter cut past the budget after the swap; in a later drain an install ranked ahead of it takes the room it placed in | It leaves the charged set from the drain after it first fails to place, and waits as P65 has it |
| P77 | First slice into a dense layer | A slice copies records into a layer of the new dense generation | That layer's zeroing landed before the generation arrived; no slice copies into an uninitialized layer, so no drain submits wgpu's whole-layer clear |
| P78 | Per-update state walk | Cluster counts N and 4N; a cohort spanning drains; a wait across a growth's spread | The controller's per-update state walk costs work per update bounded by what changed since the last |
| P79 | Install phases | A cluster is placed in drain D; its batch lands in slices over later drains | D submits none of its writes; the cluster is installed in the drain that submits the last of its batch; until then no compose plan names its nodes, rows or words and no probe samples them |
| P80 | Refusal before placement completes | A malformed payload, a device limit, the whole-map cap, a pool shortfall, found in the first drain of a placement or a later one | Returned before placement completes; nothing reaches the stream; mirrors and references as before; no placed install fails |
| P81 | Placed cluster leaves the targets | A cluster is de-targeted while its batch is out; then unload, a level change or a generation reset with one out | It lands, is installed and departs by eviction under the limit, references counted once; only the session's end drops a placed install |
| P82 | Shared storage behind an unlanded install | Cluster B shares a node, word or row first written by cluster A, whose batch is out | B is installed no earlier than A, and sampleable no earlier than the compose that covers the shared storage |
| P83 | Promotion lands | A cluster's compose epochs pass in drain D | Its promotion is requested in D or later and it is sampleable in the drain that submits that batch, no earlier than one drain after the compose pass that covered its install |
| P84 | Landing slices | Clusters of N and 4N bytes; a node or row over the landing bound; a batch of several slices | Per drain, submitted staged bytes and copy commands under the bound, and at least one slice while one is built; a node's tiles and a sparse row whole within one slice, an oversized record alone; compose words and row pairs in the last slice, after everything they name |
| P85 | In-hand cap | Placed and unlanded bytes at the cap with ready clusters, mandatory and optional; the stream empty and a cluster over the cap; the stream below the cap | At the cap no SH item is offered: clusters wait with the controller, uncharged, none refused, suppressed or dropped, offered in today's order when room returns; the oversized cluster is offered alone; below the cap admission matches today's |
| P86 | Stream memory | Builds held back by handshake at N and 4N cluster bytes; then released | A placed cluster holds its permit and ready-byte charge until its last slice lands; payload and staging bytes in the stream stay under a bound fixed in the test, read from the memory ledger, and return to the starting figure once every batch has landed and its staging is recycled |
| P87 | Build failure | A build fails, or the stream thread is gone | A fatal drain error in the next drain; nothing lands after it |
| P88 | Placement and promotion limits | 8, then 32 clusters; one cluster of four times the bound; a sizing hold or a session end with a placement open | Placed nodes, patches and row headers and promoted words per drain under a fixed bound plus one record; the large cluster places and promotes across drains; one placement open at a time, read by nothing; the hold pauses it, its cluster leaving the targets undoes it, and session end drops it whole; part-promoted counts in compose until its last word lands |
| P89 | Mover-driven writes | A mover rewrites a tile reference with a batch out, and with none | The texel is written in that frame's own upload on the frame thread; P12 holds the order |
| P91 | Settling | Settling drains with a cohort, large installs and promotions; then the first drain of a frame that draws a world | No per-drain limit and no landing bound while settling; order and the in-hand cap hold; limits and bound apply from that first drain |
| P92 | Eviction inside a cluster | A cluster of four times the eviction limit, as a departure and as a victim; re-targeted part-way | Leaves across drains, confirmed in the last; re-targeted, it finishes leaving and is read and placed again, references once; a part-evicted victim's freed room counts toward the asking install |
| P90 | Phase fields | A fixture playback record | Each row's SH phases and the stream thread's build time are read by the reducer; a reducer unittest checks them |

## 6. Commitments touched

- `rendering_pipeline.md` §4: *Shared storage* (a freed range is zeroed and cleared in a batch submitted before any install can reuse it), *Capacity order* (a mandatory install evicts and retries in its drain), the hysteresis timer contract ("evicted once its window passes"), and the upload-batch paragraph (each drain's promotion and eviction work reaches the GPU as one batch). The write stream keeps the shared-storage rule by order: the zeroing's batch lands before the batch of any install that took the range. It moves every landing at least one drain later, and *Cluster SH residency*'s install, compose and promotion sequence gains that step. The per-drain eviction limit rewords the timer contract, puts carried departures first in capacity order, makes them victims for optional installs, and lets a mandatory install wait across drains for its victims. *Pool size* ("every growth holds two pools alive") and *Capacity order* (one growth in the drain that needs it): growth slices keep both pools alive for the spread, and a mandatory install past the old size waits on a growth once its victims are spent, beside today's mandatory work that would grow a retiring family. When a pool grows and how far is unchanged. *Bounded SH pool* sizes id 57's pooled tables to the dense pool's share and grows them as a net: both are sized to the whole payload at load and never grow in play. The miss-bucket paragraph counts an SH episode by its first frame: an episode with any drawn frame in a wait counts in the wait's bucket. *Streaming frame bounds* gains the frame-thread rule (no streaming work that grows with bytes) and SH's ordered stream; its "not offered for admission while it waits" already covers the in-hand cap.
- `rendering_pipeline.md` §1 (Per-frame uploads): the renderer owns every write and one submit chokepoint. The stream thread records and finishes; the frame thread still submits through that chokepoint.
- `boot_sequence.md` §2 and `rendering_pipeline.md` §3 (Off-main set build) call the upload thread "the only off-main code that creates GPU objects". The stream thread creates staging buffers and command encoders, so that line gains it. The upload thread itself changes only as `lightmap-pool` changes it.
- IP rules the builder holds, verbatim. `rendering_pipeline.md` §4 (IP constraints): "A resize copies whole records byte for byte, and no record splits across frames." E25 `ip-recheck.md` R2: "A resize copies whole records byte-for-byte. A map entry repoints only once its record is complete in the new pool. No record splits across frames (WO 10, 14, 19)." Both are written for resizes. This brief holds growth slices to them, as before, and holds an install's landing slices to the same rule: whole nodes and rows per slice, and the words and row pairs that point at them last. The owner reviews that extension.
- `large-map-spatial-residency.md`'s no-pop-in rule (owner, 2026-09-28): a miss fallback cannot stand in for residency on interior maps. The late-surface rule is an exception to it, bounded by the wait ceiling; `lightmap-pool`'s promotion recorded it there.
- `plans/done/spatial-residency--sh-bounded-pool`: set capacity order, shared storage and the R1–R3 orderings P11 extends.
- `drafts/streaming-drain-time-budget`: it prices an SH item at 65–70 µs plus 1.0–1.2 ms per MiB of frame-thread time, leaves SH eviction outside the admission budget at "about 0.4 ms/MiB", records the lone first item as a follow-up on cluster size, and names the staging pool's thrash a direct fix. This brief removes the per-MiB term from the frame thread, so that draft's SH half needs a redraft against the stream; its lightmap half and its admission contract stand. Both briefs add fields to playback rows.
- `streaming-frame-bounds--lightmap-pool` (§9): the shares and ceilings, the growth plumbing, the worst-frame report. Its drain still stages, records and finishes on the frame thread, behind a warmed staging pool. The stream thread and its batch are written resource-neutral so that drain can move onto them; the move is that brief's.
- `ready/E25--seamless-seam`: streams B's first generation while A plays, so both levels' requests share A's frames and one stream thread; B's first generation arrives clean. It needs an amendment naming these bounds, and one stating that two loads' eviction, placement and landing work shares one per-frame bound. Seams more, the same for both pools: which cap growth and regrow copies charge (E25 charges SH regrow copies to the install cap; growth here is uncharged), and how a growth meets the fit guard: a growth waiting for the second level's pools to release holds past the wait ceiling by design, and a spread lengthens the guard's wait.

## 7. Options weighed

1. **Limit eviction work per drain**, carrying the rest. Deterministic, low risk; changes the timer contract's wording. Chosen (owner, 2026-12-12). Widened after the detail review: capacity victims share the limit, mandatory-serving evictions first, and it counts words, rows and staged bytes (owner, 2026-12-12).
2. **Lazy eviction.** Removes nearly all eviction drains on level C; under memory pressure the cost lands on install frames, fragmentation recovers later, and whole-map behaviour changes. Non-goal.
3. **Cheaper evictions**: one span set per drain, less or no bridging. Chosen, as staged once.
4. **Worker packing.** Widened to every write by option 32 and the frame-thread rule (owner, 2026-12-15). As first decided, for eviction spans: builds whatever the checkpoint shows: frame-thread CPU will be contested by AI and by features not built yet (owner, 2026-12-12). Reaffirmed after the direction review showed the per-drain eviction limit meets the bounded rule alone: SH eviction is slow per byte, and the SH-densest levels stress it most (owner, 2026-12-12).
5. **Stagger the hysteresis timer.** No cohort forms; each cluster's departure time changes. Rejected (owner, 2026-12-12): a teleport or fast traversal still forms a cohort.
6. **Leave growth as is**, since no measured run grew. Rejected (owner, 2026-12-12): E25 grows pools while a second level is held, and a growth's creation and copies grow with the pool.
7. **Create the generation on the frame thread unless the checkpoint shows creation slow.** Rejected (owner, 2026-12-12), as `lightmap-pool` `research.md` §7 option 8: a large generation is a driver allocation of its own, untimed on either perf target.
8. **Zero on reuse.** Eviction becomes bookkeeping alone, and the install that reuses a slot zeroes the stale references to it in its own batch, which still meets §4 (Shared storage)'s rule that a freed range is clean before reuse. It would remove eviction staging and its off-thread packing, and shrink the session clear. Costs: a reverse index from slot to probe words; probes that are not resident keep sampling the departed cluster's light until reuse, so misses stop matching the picture; and §4's shared-storage text changes. Raised by the direction review, 2026-12-12; not measured. Not taken: a probe that keeps a departed cluster's light draws wrong light rather than late light, which the late-surface rule does not accept, and the reverse index is new state on every install.
9. **Victims outside the limit**, since a victim's work tracks its drain's admitted install. Rejected (owner, 2026-12-12): `walk_victims` evicts until placement succeeds, however many victims that takes, so a fragmented pool bursts like a cohort.
10. **Re-offer waiting clusters every drain**, as today. Rejected (owner, 2026-12-12): every re-offer is charged again and crowds the drain, so a wait would cost admission as well as time.
11. **Count staged bytes in the limit.** Rejected (owner, 2026-12-12): with packing off the frame thread it cannot know packed bytes when it stops, and once each word is staged once, words and rows bound them.
12. **Leave freed room unreserved**, accepting extra victims and possible growth. Rejected (owner, 2026-12-12): a waiting install could lose its room every drain.
13. **Scale per-drain bounds so every wait ends within the ceiling.** Rejected (owner, 2026-12-12): the ceiling gates measured content; a wait that grows with the pool is reported and stops for the owner.
14. **Track mandatory demand incrementally for sizing.** Rejected (owner, 2026-12-12) for sizing off the frame thread: a seam or teleport still changes the set wholesale in one drain, and the growth drain's union placement stays.
15. **Keep waiting clusters' payloads in the renderer.** Rejected (owner, 2026-12-12, reversing round 1's placement): a cluster outside the controller's ready set stops `mandatory_work_ready`, so the next drain names no victims, and leaving the targets, demotion and a reset each need a rule for it. In the controller, today's rules cover all three.
16. **Leave waiters uncharged in the drains after a swap.** Rejected (owner, 2026-12-12): up to eight waiters would install on top of a full budget, and one oversized cluster alone held frames for 20–40 ms (§1). Charging only the first drain moves that burst one drain later, so the growth's waiters are charged until the last installs (owner, 2026-12-13).
17. **Size growth from a family held alone.** Rejected (owner, 2026-12-12): sizing reads storage references and node slots every family shares, and other families' departures write them; the whole pool holds for the short sizing step instead.
18. **Name the controller's walks as measured exceptions.** Rejected (owner, 2026-12-12): `lightmap-pool` takes its own in, and the shared rule admits none.
19. **Hold the growing family through the spread.** Simpler: no write reaches two generations. Rejected (owner, 2026-12-13): it stops installs that fit and evictions for a spread that grows with the pool, so bigger levels trip the wait ceiling by design. Growth keeps addresses, so writing both generations waits only the clusters past the old size; the short sizing hold stays.
20. **Clear the first generation in its first drain**, as today. Rejected (owner, 2026-12-13): the pool was created moments before at load, so the clear is load setup a drain happened to run; creating it clean removes the clear from play for E25's second level too.
21. **Freeze every write while a growth is sized.** Simpler to prove. Rejected (owner, 2026-12-13): sizing reads neither compose's atlases, tile-reference texels nor the sample words promotion writes, which growth never replaces, and freezing them stops animated lights and mover depth tiles, which the cyberpunk look leans on.
22. **Wait for the swap with any install past the old size.** Rejected (owner, 2026-12-13): victims can make room inside the old size, as today's capacity order has them do, and an optional install waiting on a growth would be a new class of wait.
23. **Leave the mover-channel growth in its drain.** Rejected (owner, 2026-12-13): movers are doors, closets and reveal geometry, so that pool grows at set-pieces, where a hitch is most visible, and the shared rule admits no exception. Option 26 then took growth out of play for that pool altogether.
24. **One per-frame streaming budget both drains charge.** Rejected (owner, 2026-12-13), as `lightmap-pool`'s option 22: the drains count different work on resources that differ by target, and a split's idle share costs late frames, not a hitch.
25. **Count these waits in `held by drain budget`.** No new bucket. Rejected (owner, 2026-12-13), as `lightmap-pool`'s option 23: that bucket already takes the install budget's cut and a retiring generation's deferrals, while these waits' levers are the eviction limit, the slice bound and SH's share of the frame.
26. **Grow the id-57 tables in slices, as the SH families grow.** Keeps today's memory. Rejected (owner, 2026-12-13): id 57 grows inside any install and refuses none, so slicing it needed rules of its own for its waits, their charging, a concurrent SH growth and carried departures holding its cells, each opening the next; sizing both tables to the whole payload at load removes growth from play at the cost of that payload's bytes, which the level-entry run reports.
27. **Charge every waiter first once its room is ready.** One rule for growth, eviction-batch and clear waits. Not taken (owner, 2026-12-13): a growth's waiters arrive together at its swap, up to eight, while an eviction batch's waiters wait one batch and a replacement clear comes only with a streaming-mode change.
28. **Warm the SH staging pool at load**, as `lightmap-pool` does (27d1192f2). Not taken: one or two drains a route created a buffer (§1.2), and the rest of the 1,500 frames over 3 ms reused one. On the stream thread a created buffer costs lateness only.
29. **Keep recording and `finish` on the frame thread, in bounded slices over staging filled off-thread.** `lightmap-pool`'s shape. Not taken: `finish` was two-thirds of that brief's slice drain on both targets (§9), and SH's share is 1 ms. It is the fallback if a build on another thread is measured to hold frames through wgpu's locks; that stops for the owner.
30. **Build batches on the upload thread's in-play lane.** No new thread. Not taken: the lane runs after the job running, and a level load's set build is one job, so every install of the playing level would wait out a second level's build, which is when E25 streams most.
31. **Let the stream thread submit its own batches.** Not taken: order against the frame's own writes would rest on two threads' timing, and the submit chokepoint (`rendering_pipeline.md` §1) would have two callers.
32. **Keep installs synchronous and move only eviction packing off the frame thread.** The brief's first shape. Not taken: installs are the larger cost (§1.2), and a synchronous install beside deferred zeroing needs a wait for clean room, a frame-thread exception for victims and a rule for bridged gaps. One order for every write removes all three.
33. **Priority lanes in the stream.** A mandatory batch overtakes optional ones. Not taken: batches that share a range, a word or a row must keep their order, so a lane needs a dependency check per request. The in-hand cap bounds what a mandatory cluster queues behind.
34. **Build small batches inline on the frame thread.** Saves a drain of lateness for small clusters. Not taken: two paths, and an inline batch may not overtake one that is out.
35. **Cancel a placed install whose cluster leaves the targets.** Saves its build. Not taken: a later install may already count on storage the cancelled one was to write first.
36. **Split or cap cluster size in the compiler.** Not needed for frames once no frame-thread step grows with bytes. A large cluster's landing time is measured against the wait ceiling.

37. **Let one cluster pass its limit alone**, the earlier "limit plus one cluster's". Not taken: release bookkeeping measured about 0.09 ms per 1,000 words (§1.1), so one cluster of 20,000 words passes SH's 1 ms share by itself, and hallway clusters reach 17–19 MiB. Capping records per cluster in the compiler would change the format and bind authors; a wait for the owner would leave the builder nothing to do. Placement, promotion and eviction resume inside a cluster instead.

## 8. Thread placement

Rule: nothing whose cost grows with the level, the pool, a cohort or a byte count runs on the frame thread. What stays there is counted in records under a per-drain limit, or is a submit.

| Step | Today | Placed | Why |
|---|---|---|---|
| Target apply, hand-off validation | Frame | Frame | Per changed target; the controller's walks are bounded by P51 |
| Admission, the in-hand cap | Frame (controller) | Frame (controller) | Per offered item |
| Refusal checks, placement: references, slot and row allocation, journal | Frame | Frame, under the placement limit, resumable inside a cluster | Counted in nodes, probe patches and row headers; reads those records, no tile body |
| Sparse-row parse, tile pack, byte vector | Frame | Stream thread | Passes over every payload byte |
| Staging acquisition, creation and reuse | Frame | Stream thread | Creation grows with the buffer: about 1.4 ms a MiB on Metal (§9) |
| Copy into staging | Frame | Stream thread | Passes over every staged byte |
| Copy recording, encoder finish | Frame | Stream thread | Grows with copy commands |
| Submit | Frame | Frame, sliced under the landing bound | Order with the frame's own writes; one chokepoint |
| Staging recycle, payload and scratch release | Frame | Stream thread | Sized by the batch |
| Promotion: word compare and mirror | Frame | Frame, under the promotion limit | Counted in probe words |
| Eviction, promotion and install confirmation to the controller | Frame | Frame | Eviction at its request; install and promotion when their batches land |
| Promotion and eviction span packing | Frame, per cluster | Stream thread, from values the request carries | Grows with changed words and the gap bridged |
| Eviction walks: patches, references, rows, ranges | Frame, unbounded | Frame, under the eviction limit, resumable inside a cluster | Counted in words, rows and patches |
| Victim walk and its `place` calls | Frame, until placed | Frame, under the eviction limit and P21 | Counted per victim and per demanded node |
| Session clear, first generation | Frame, first drain | Upload thread, at load: the pool is created clean | Grows with the level |
| Replacement clear | Frame, one drain | Requests under the per-drain limits; built on the stream thread | Grows with the level |
| Growth sizing | Frame | Stream thread, ahead of queued builds | Walks the mandatory set |
| Growth creation and zeroing | Frame | Upload thread, in-play lane (`lightmap-pool`) | A driver allocation that grows with the pool |
| Growth copies | Frame, one drain | Slices as requests; recorded on the stream thread, submitted by the frame | Grows with the pool |
| Swap and rebinds | Frame | Frame | Per family |
| Retired generation's drop | Frame | Upload thread (`lightmap-pool`) | Sized by the pool |
| Tile-reference texels, mover depth tiles | Frame | Frame | Follow mover state in its frame; not streaming |
| Compose dispatch | Frame | Frame | Frame work under its own budgets |

The stream thread is renderer code, so every wgpu call stays in the renderer. It calls the device to create and map buffers, record and finish; it never calls the queue. The earlier gate, "the packing worker makes no wgpu call", becomes two: building a request names no wgpu type, and the stream thread never submits.

## 9. Figures from `lightmap-pool`

Branch `streaming-frame-bounds--lightmap-pool` (6bbcdeaf2), `plan.md`, and its Mac runs on `streaming-frame-bounds--lightmap-pool--mac-runs` under `measurements/lightmap-pool-mac*/`.

- **Shares** (plan, Delegated answers): `lightmap_drain` + `render_sh_drain` ≤ 4 ms of CPU in any frame, 3 ms lightmap and 1 ms SH. GPU: 1.5 ms lightmap, 0.5 ms SH. SH's figure rested on that brief's own records, where `render_sh_drain` p99 was 0.02 ms and its worst 1.36 ms, on a map that is not SH-dense.
- **Hold ceiling:** 24 frames.
- **Settling:** exempt from the per-frame bound (owner, 2026-12-15).
- **Staging creation, Metal:** about 1.4 ms a MiB: 1 MiB 1.47 ms, 2 MiB 2.8–2.9 ms, 4 MiB 5.7–6.0 ms. About 0.2 ms a MiB on the 1660.
- **`finish`:** 1,119 µs of a 1,526 µs median 256-copy slice drain on the Mac (73%, 4.4 µs a copy); 850 of 1,284 µs on the 1660.
- **Staging warm-up** (27d1192f2, four 4 MiB buffers at level install): the Mac's worst `lightmap_drain` went from 3.60 / 6.44 ms to 2.47 / 2.33 ms, far-point / smoothed.
- **Plumbing this brief uses:** the upload thread's in-play lane (`UploadThread::submit_in_play`), the growth lane that creates, zeroes and drops a generation (`lightmap/stream/growth.rs`, `GrowthLane`), and the worst-frame report (`tools/playback_trace_reduce.py`, `stages` mode). `lm_prof` phase timers live on `streaming-frame-bounds--lightmap-pool--slice-profile`.

## 10. Owner questions settled by the brief's purpose

Test applied: PostRetro is a modder-friendly, agent-enabled retro FPS engine, and this brief exists so streaming never causes a visible stutter on a level an author builds.

| Question | Answer |
|---|---|
| Does offload still wait on measurement ("optimize, measure, then offload")? | No. A stutter the engine can predict is designed out; measurement sizes limits only. |
| May an install take room whose zeroing has not landed? | Yes. One order makes it safe, and a wait there is lateness with no purpose. |
| Do batches land during a sizing hold? | Yes. Holding them freezes promotion, which the owner already refused to freeze (option 21). |
| Does "the worker makes no wgpu call" survive? | As two gates: requests are plain data, and the stream thread never submits. The renderer still owns every wgpu call. |
| Is Settling exempt for SH as for lightmap? | Yes. No world frame is drawn, so nothing can stutter. |
| Are large installs still a non-goal? | No. They are the measured worst frames on an authored level. |
| Stream thread, or the upload thread's in-play lane? | Its own thread. The lane waits out a second level's build, which is when a seam streams most. |
| May one large cluster pass a per-drain limit alone? | No. An author's cluster size must not set the worst frame; all three limits resume inside a cluster (option 37). |
| Is SH's 1 ms share right? | No answer needed before the build: it is a measured ceiling, and a frame over it stops for the owner. |

Two stay with the owner, and the brief builds under the recommendation in each.

- **Install landing slices held to R2.** Recommended: whole records per slice, pointers last. The purpose test does not answer a patent question; the rule is the stricter reading, but whether landing an install over several frames opens new surface is for the owner and counsel.
- **Lateness against today's build.** Every cluster lands at least a drain later than today, so the playtest clause "none where today's build draws lit" can fail by design. Recommended: keep the clause and judge it in the playtest. Whether a two-frame dark flash on a reveal reads as a defect is perceptual, and only the playtest answers it.
