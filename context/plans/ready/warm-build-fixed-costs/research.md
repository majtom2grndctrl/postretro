# warm-build-fixed-costs: research seed

Seed for a `/draft-session`, not a brief. The owner asked for it on 2026-12-01, when accepting the M1/M5 misses of `local-edit-warm-builds` (see that brief's `plan.md`, Delegated answers): "we need a brief to add caching to the layers we haven't cached yet". Measured at `local-edit-warm-builds` e545e80c3 (same code as 15b095374). The run logs were session-local and are gone; the figures below are the record.

## Problem

A warm build after a one-light or one-brush edit is exact (warm PRL equals `--no-cache` cold, every run) and reuses most units, yet costs 5.6–15.9× a no-op and 0.26–0.78 of cold. Re-traced work is small. Most warm time is work any lighting edit pays at a coarse grain, whatever the edit's size.

Dev profile, default `-j` (14 on this i9-9980HK), default 4 GiB budget, warm from a copy of the baseline cache. Seconds.

| map | no-op | light edit | brush edit | cold |
|---|---|---|---|---|
| e24-environment-test | 1.05 | 13.4 | 16.8 | 22.0 |
| campaign-test | 5.2 | 29.3 | 37.6 | 48.2 |
| stress-warren-crates | 12.8 | 105.1 | 190.9 | 386 |
| stress-street (Task 16) | 8.8 | 37.8 | 48.3 | 148 |

Release runs at about 0.7× these with the same shape. Edits: light +10 intensity (campaign entity 30, warren entity 3, e24 entity 14); brush +8 u (campaign worldspawn brush 72, a crate; warren brush 557, a crate; e24 brush 34, a pool-rim ledge).

Split of warm wall (dev): the no-op floor is 6–18%. Edit-triggered coarse work is 82–92% of light edits and 66–80% of brush edits. Re-traced work is under 0.5% of light edits and 9–27% of brush edits.

## Levers, by dev seconds removed

1. **Lightmap and shadowmask layer rebuild.** Light edits: e24 10.6, campaign 6.2, warren 52.9. Brush edits (estimated): e24 9.3, campaign 9.4, warren 111. A layer whose memo misses is rebuilt whole from cached partitions at about 1.0–1.3 s per 2048² layer, 60–90% of a cold layer bake. Detail below.
2. **SH re-evaluates every recorded ray** on any lighting edit, even at 0 re-traced: e24 1.3, campaign 3.4, warren 39.0, stress-street about 14. The edited light's patch layer also re-shades whole (a content change has no same-content baseline); the logs do not separate the two.
3. **Mover poses** re-bake on any edit (whole-world key, owner ruling C): campaign 14 s on either edit. Not this brief: it belongs to the multi-bounce cap idea (`local-edit-warm-builds` plan, Follow-ups).
4. **Re-partition spread** pushes nearby lights past the dense-change threshold on small maps: e24 about 4.3 s, campaign about 2.9 s of trace, plus extra layers for lever 1. The splitter follow-up (faces per side and occluder-tier leaf) is the lever.
5. **The no-op floor.** Warren 12.8 s, 6.6 s of it outside any Build Summary row (SH working-set gates about 1.8 s; delta drop, coarsen, envelope and base-density analysis about 4.4 s); Direct SH 2.3 s even when 100% cached. Campaign 5.2 s, of which SH post-phase 2.0 s.
6. **Whole stages on brush edits:** NavMesh 0.14 / 0.88 / 1.66 s (e24 / campaign / warren); AnimWeightMaps on campaign +0.9 s with every entry served; Packing re-encodes most id-50 chunks (stress-street 485 of 517).

Reflection probes are out of scope: the owner plans their own optimisation pass, with caching, in a separate draft after `local-edit-warm-builds` lands. Seen in passing: campaign's reflection probes take 0.28 s warm with 128 of 128 cached against 0.06 s cold, and a light edit re-captures 127 of 128 though placement hits.

## Lever 1 in detail

### Profile (xctrace Time Profiler, dev, light edit)

Lightmap plus ShadowmaskAtlas on one window: e24 11.45 s (8 missed layers), warren 54.0 s (50). Everything after the partition load runs serially on the window consumer: fold, layer close, the shadowmask consume, close and BC5. Average busy cores 1.55 (e24) and 1.10 (warren) of 16. The close holds a governor permit, so BC6H runs its serial encoder (`bc6h.rs:110-111`).

| part, per missed layer | e24 | warren |
|---|---|---|
| BC6H encode, whole 2048² plane | 0.30 | 0.28 |
| Dilation incl. full-plane copies | 0.26 | 0.23 |
| Accumulator init (whole-layer chart walk with seeds and world positions; 58 B/texel) | 0.16 | 0.15 |
| Fold sum, per light in order | 0.21 | 0.07 |
| Direction reduce, Rg8, zstd, memo write | 0.07 | 0.04 |
| SM `LayerFaceMap::ensure` (the same walk again) | 0.11 | 0.11 |
| SM per-light fill | 0.21 | 0.04 |
| SM BC5, close, zstd | 0.08 | 0.02 |

Padded charts fill about half of each layer, yet every pass covers the whole plane. Partition read, decode and TexelSteps run in parallel off the critical path; the Build Summary's TexelSteps figure is summed worker time, not wall.

**Most missed layers did not change.** Chart-hash dumps (base against edit): e24 light edit, 2 of 8 missed layers changed; warren light edit, 4 of 50; warren brush edit, 1 of 105. The edited light has zero stored visibility on exactly the unchanged layers. They miss because the layer-encode key (`pipeline/lightmap_stage/layer_memo.rs:140-146`) and the shadowmask layer key (`shadowmask_bake/layer_memo.rs:164-174`) fold colour and intensity for every light with a partition on the layer.

### Exactness (independently reviewed against code)

- **Dilation is chart-local.** `CHART_PADDING_TEXELS` = 2 (`chart_raster.rs:15`); each pass reads only the previous pass's snapshot (`lightmap_bake.rs:1714-1781`); coverage comes from the chart walk (`fold.rs:55-71`). Assumes the packer never overlaps padded rects (not traced).
- **A 4×4 encode block can straddle charts.** `chart_align` is the direction texel scale (`pack_heuristics.rs:102`); cell blocks align to lcm(4, scale) (`block_layout.rs:59-64`). The cell block is the smallest exact encode unit.
- **The fold is an ordered f32 sum** from +0 in global light order (`fold.rs:94-119`, `lightmap_stage.rs:536-541`). A cached remainder plus the changed light is not exact unless that light comes last.
- **A light with no visible stored record on a layer adds nothing to its bytes.** Fold returns zero before reading colour (`fold.rs:19-21`); sums from +0 never become −0; direction normalise reads only the weighted direction; coverage ignores presence; the SM fill skips quantised 0 and NaN before ranking (`fill.rs:262-268`); cut-owner writes of 0 land in a zeroed buffer; TexelSteps finds no step between zeros. NaN visibility counts as visible (`NaN <= 0` is false). The mover gate and section memo still fold colour and miss, which is safe.

### Options as reviewed

1. **Share one coverage-only walk** between accumulator init and `LayerFaceMap::ensure`, and **limit dilation, BC6H and Rg8 to block rects**, dropping the full-plane copies. Exact (`push_layer` cuts block rects from the plane, `lightmap_bake/encode.rs:68-92`), no cache change, also speeds cold and release. About 11 s of warren's 54 s window from the walks alone.
2. **Leave inert lights' colour and intensity out of the layer keys.** Saves up to about 8 s (e24) and 42 s (warren) on a light edit. Upper bounds: a shadowmask layer sharing a cut face with a missed layer still re-bakes, and the edited light's partitions are re-read. No help for light moves, area lights whose reach derives from intensity, or brush edits. Review must-fixes:
   - compute the inert bit from stored records, before the current-colour presence filter: a dark or out-of-range light gets an empty stand-in that never reads its records (`partitions.rs:368-380`), so a bit taken there goes stale when the light brightens;
   - fold a per-light inert/live tag byte, so the key's hash stream stays unambiguous, and keep inert lights in the list (step replay and `mark_partitions_used` use their slots);
   - store the bit in a small entry under a new stage id, not in the light directory: the directory is filed once before any walk (`light_entries.rs:171, 348`), reading it would add N reads to every no-op, and a format change re-keys every partition;
   - write each layer entry under the key built from this build's bits, or the first edit after the bits appear saves nothing;
   - optionally drop known-inert lights from the ordered key entirely, so deleting or reordering an inert light still hits.

   Estimate 250+ lines with tests.
3. **Parallel close outside the permit.** The permit is held from the top of `consume` through `close_layer` (`lightmap_stage.rs:614-646`); move the close after it drops and never call the parallel encoder under a permit. Use a dedicated pool or a spawned close joined at the next close, so stolen chart tasks cannot stall the ordered fold. `peak.rs` already under-counts the close by dilation's full-plane copies (about 116 MiB at 2048²); pipelining adds a second 58 B/texel plane plus shadowmask state to `predicted_peak`. After option 2, only the changed layers remain to close, so the saving is smaller than standalone (warren estimate 25–35 s standalone).
4. **Plane-hash block memo at close**, for brush edits on large maps: key encoded blocks on a hash of the folded, pre-dilation plane plus block rects, encode parameters and codec. Exact by construction; skips dilate and encode but not load, fold or init.

Rejected: a content key over chart-relative records alone (misses the light's geometric fields the fold reads and the BVH tests texel steps make); a cell-block memo (under 1 s after 2 and 4, and shadowmask cut faces carry across blocks); a TexelSteps memo (0 s wall); a prefix-sum remainder (inexact).

Reviewed order: 1, then 2, then 3, then 4 only if large-map brush edits become a target.

## Open for the draft session

- Target: what a warm one-light and one-brush edit should cost, per map class. Even all of lever 1 leaves stress-street's light edit above 2× no-op (SH re-evaluation alone is 14 s of 37.8 s).
- Lever 2's floor: whether recorded rays can be evaluated against only the changed light's layer, or the evaluation itself memoised, within the ray-record IP guard (`local-edit-warm-builds` `research.md` §IP).
- Option 3's extra working set and off-permit close, and option 2's new stage id.
- Campaign-test was not profiled; its lever 1 figures are estimates.

## Findings at d9375f63

Re-grounded by symbol for the brief. Timings above predate HEAD; the build re-measures.

### Lever 1
- Every seed claim holds except one. `layer_encode_keys` folds `partition.input` and `fold_photometric` for every light with a partition on the layer (ae1fe83d added only the codec version). `shadowmask_layer_keys` folds spec index, promoted flag, input, colour and intensity per eligible light; cut-span lights fold no colour.
- The fold zeroes an invisible light's texel after reading its colour, so bytes stay colour-independent ("before reading colour" is loose wording).
- Changed: since ae1fe83d the light directory is written in `LightEntries::settle`, after both passes, only when missing; `DIRECTORY_FORMAT` keys directories, not partitions. A directory bit would never refresh on an unchanged key, so the inert bit keeps its own stage id.
- Padded charts never overlap: `MaxRects::carve`/`split_free` remove each placed footprint; test `cell_block_pack_holds_every_chart_inside_its_cell_block_without_overlap`.
- `peak.rs` budgets one 58 B/texel plane and omits dilation's three per-pass snapshots (29 B/texel, ~116 MiB at 2048²).

### Lever 2
- A record is a folded hit-triangle id. Warm builds run `resolve::reevaluate` → `rehit` per ray in the first patch pass, again in each of the 3 later passes, and per probe ray in the gather. Hits read the already-summed patch radiance, bilinear over the hit face's patches.
- Warren: ~80 M patch rays × 4 passes plus ~167 M probe rays; ~943 MiB of raw records read ~4×.
- No evaluated-result memo exists; `patch_digest` hashes geometry and albedo, not radiance.
- Dependency spread (brush edit, `done/local-edit-warm-builds` research): warren changed patches 3–31% by bounce and 47% of probes; stress-street 100% of probes. The chunk memo pays on warren, little on stress-street; resolve-once pays everywhere.

### No-op floor and keys
- Summary rows come only from stage finish calls; Total is wall time. Uncounted: the SH gates (delta planning, working-set projection, SH base gate, embedded-emitter bounce), SH cost accounting and brush sources, the SH analysis pass (zero drop through id-34/35 encode, plus a whole-section serialisation for a length), alpha lights and fog masks, post-Packing.
- SH analysis is a pure function of keys the build holds. The probe grid is laid out three times; the affinity flood runs twice.
- Direct SH, fully cached, still lays out the grid, floods reach, digests each light's occluders, reads every entry and re-packs every probe tile.
- NavMesh and AnimWeightMaps keys hash `postcard(geometry)` every build. AnimWeightMaps' served path still runs emitter tests, per-face setup and a reach digest per (face, light) entry.
- Reflection-probe key: ~130 ms on campaign-test, ~80% building id-25 bytes (90 MB) to hash; ids 34 and 27 most of the rest. Id 22 streams into the hasher at ~10× less per byte. The probe stage's earlier "0.28 s warm against 0.06 s cold" compared a keyed build to a cache-less one; "128 of 128" are progress units of one probe.
- Correction to lever 6: "485 of 517" id-50 chunks is stress-street's one-light edit. The chunk key is content-stable; re-encodes are real change.

### Splitter
- Faces: pass 1 clips each side by the tree; pass 2 cuts the hull at every full-tree node and emits one convex face per open leaf.
- Cells are interior pockets of tier leaves; one tier leaf can hold several cells. The coarse unit is (side, pocket).
- A pocket's open area is often non-convex; faces must stay convex (fan triangulation, triangle id = face id + fan ordinal). Brush subtraction in content order at the BSP tolerance keeps pieces convex and canonical; a mismatch shows as holes, which the coverage proof catches.
- Safe with coarser faces: cell ids, draw index, BVH cell ids, stable face and sub-face ids, SH patches, collision, navmesh, glossy census. Fluid surfaces cut against brushes directly. Moves: shadowmask owners, oversize chart cuts, animated chunk texels, derived probe centroids. Chunk light lists unchecked.
- On `occluder-tier-locality` (868e568e): grid-first lines, section counting, and a collapse pass after the flood that leaves the tree unchanged. Tier splits are not local (its P15). Pre-collapse pockets keep collapse flips from re-cutting faces.
- Remaining re-cuts: burying neighbours, moved occluder-tier splits, pocket connectivity or seal changes, coplanar-overlap winners, rare corner drift.

### Area-light reach
- An area light without `_falloff_range` takes reach √(256·L·A) from intensity (`area_light/reach.rs::derived_reach`, set in `area_light/exposure.rs::resolve_area_lights`). Point and spot lights require an authored range, so their reach never follows intensity.
- Reach windows values (`reach_window`, Karis), not only membership. Records hold only local position and raw visibility; `remap_chart` recomputes every contribution from the current light and drops uncovered texels, and every consumer (fold, shadowmask fill, texel steps, mover gate) reads the remapped layer and recomputes contributions from the current light. Tracing to a tier ⊇ exact reach therefore yields the same remapped set: cold equals warm, atlas bytes unchanged; partition payloads grow.
- Tier light: partition key, light identity (`light_identities` hashes `falloff_range`), planning, chart cull, chart walk reach test, flood radius, texel diff, reach geometry. Every other reader of the light reads the exact current reach.
- Shadowmask misses spread through cut faces transitively (`shadowmask_bake.rs`): a cut group re-bakes whole.
- Still missing on any intensity edit, by design: the derived layer prefix memos, the shadowmask estimate memo, SH patch layers (they store radiance) and probe SH.

## IP reading

Guard: `done/local-edit-warm-builds/index.md` IP guard — a record is a memoised ray cast to a hit triangle; no per-sample array of hit samples, no per-sample light list; directions fixed. `done/surface-radiance-cache`: per-light layers sum before any gather and never reach PRL.

- Per-light delta: gathers against one light's layer, before the sum. Out.
- Resolve-once: an in-memory per-ray resolved triangle and distance for the stage, never a patch or sample index. Reads as a memoised ray cast held one build.
- Chunk memo: stores summed per-patch and per-probe outputs, keyed on summed-radiance digests recomputed each build; never a hit list. Reads as the id-34 volume memo's shape ("hold no record or per-light layer").

Owner ruling: the chunk memo sits inside the guard. Resolve-once is engineering's reading; the same fences cover it. Fences for the build: no hit list or per-sample hit array is stored; no per-light value is cached; digests are recomputed each build; nothing reaches PRL.

## Pin table

Orderings the Acceptance rows cite.

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| P1 | Light dark through a brush edit in its reach (or from the first cached build), then brightened | Verdict read from stored records before the dark filter; a dark light with no records under its current partition key records no verdict | Every layer the light then sees misses; warm equals cold |
| P2 | Light moved within its reach from hidden to visible on a layer | Verdict filed under the full partition key, never the light's identity | That layer misses; warm equals cold |
| P3 | Brush removed that hid a light from a layer | Partition key re-keys through reach geometry; old verdict never read | That layer misses; warm equals cold |
| P4 | First build into an empty cache, then an inert light re-tinted, deleted or reordered (shadowmask: live eligible lights' indices kept across its cut group, which holds no layer where the light is live) | Probe with missing verdicts counts the light live; the layer entry is written under the key rebuilt from this build's verdicts | The edit hits that layer |
| P5 | Inert light deleted or reordered; layer hits | Replayed steps map to lights through the live list the key folds | Replayed texel-step warnings name the same lights as cold |
| P6 | Two lights live on one layer swap file order | Key folds live lights in global light order | Layer misses; warm equals cold |
| P7 | No-op (section and volume hits), cache sweep, then an inert-light edit or a light edit | A section hit marks layer and block entries under verdict-built keys and the verdicts; a volume hit marks ray-chunk memo entries; a Direct SH section hit marks every per-light entry it summarizes; a layer hit marks the block entries its blocks were encoded under | Inert edit hits every layer; light edit re-evaluates only changed chunks |
| P8 | Byte-budget window with one partition larger than the window's share ahead of small ones; a share at or below zero | Admission stays in fold order; the large partition is admitted alone, the window refills after it; each admission charges its slot costs; a share at or below zero admits singly; the overrun comes from the prediction | Stage completes; resident bytes ≤ share except while the lone over-share partition is resident; the predicted overrun names the light cold and warm; bytes equal the fixed window |
| P9 | Non-dynamic inert light deleted ahead of a light owning shadowmask channels | Spec indices shift before any shadowmask key is built | Lightmap layers hit; a shadowmask layer misses where a live eligible light anywhere in its cut group shifts index; warm equals cold |
| P10 | One permit, several layers, pipelined close | Consumer never joins a close while holding a permit; close encode bands take permits; at most one close in flight: the consumer finishing a layer while the previous close runs waits for it without a permit | No deadlock; next fold proceeds while a close is held; pause parks the close |
| P11 | Coverage-only, direction-only or transposition-only change inside a block; chart dump on | Block key folds coverage, direction and the transposed mask with irradiance; dump captured before the block memo short-circuits | Block misses; dump equals cold |
| P12 | Edit then revert, with SH analysis and volume memos serving sections | Downstream keys fold a digest of the same bytes whether served or fresh | Revert hits every downstream stage |
| P13 | Same-room edit flips a tier split's collapse verdict | Faces cut against pre-collapse pockets, computed after the exterior flood and before collapse | No face of an unedited brush re-cut |
| P14 | Detail-brush edit joins or splits two pockets of one tier leaf | Pocket membership changes only listing, not the side's subtraction | Warm equals cold; re-cuts only touched or buried brushes |
| P15 | Seal → leak → seal | Pockets read the exterior flood; leaked leaves emit no faces | Each step equals cold; reseal re-cuts no face the first seal held |
| P16 | Build stopped after writing a new entry kind, before its stage ends; re-run | Each entry keyed on its full content; verdicts written with or after their partition | Re-run equals cold |
| P17 | One light turns inert and another live on one layer; or a light edit plus a brush edit in one build | Verdicts of this build key the write; misses compose per layer | Layer misses, next no-op hits; union of single-edit misses |
| P18 | Edit then revert | Every new memo keyed on content; revert finds the base entries | Revert equals cold; every stage hits as on a no-op |
| P19 | Every Direct SH entry hits after the probe grid grows away from every light, or after two lights reaching one probe swap file order | Section key folds the per-light entry keys in light order and the grid's layout and validity; per-light keys alone survive both edits | Section misses; warm equals cold |
| P20 | Spot turned away from a layer still within its range, then re-tinted | The turn re-keys the partition, which is traced and stored with no reached texel; the verdict reads that stored entry | The turning build misses the layer; the re-tint hits it; warm equals cold |
| P21 | Area light without a reach override: intensity edit within its tier, then one crossing it | Partitions, identity and directory key the tier; remap, fold and inspection use the exact current reach | Within: partitions and directory hit, warm equals cold. Crossing: re-partitions, warm equals cold |
| P22 | Area light without a reach override whose tier passes its exact reach; a lit surface and a mover in the band between | Only partition tracing, partition keys and light identity read the tier; every other reader of the light reads the exact reach | Output equals a build tracing at exact reach; warm equals cold |
| P23 | Area light without a reach override, then given one equal to its tier's reach at unchanged intensity, then the override removed | Partition keys and identity read the same value both ways and may hit; layer keys fold the exact reach the remap applies | Every layer it lights misses at each step; warm equals cold |
| P24 | Light edit two hops from a chunk's read faces; back-side-only change; new brush across a recorded ray; a record id several current triangles share | Each pass keys on what it reads: the first later bounce on bounce one's both sides, each later bounce on the previous bounce's front sides, the probe gather on the final sum; a record's faces are every current triangle its id names; on a geometry edit the key reads this build's records, after the crossing test | The chunk misses where its pass's read radiance or records changed; warm equals cold |
| P25 | A detail brush moved against a wall's open face, flush beside another detail brush, or into a grid line's slice | Tier roles and grid-line guards read open space that every brush bounds, exempt brushes included; extraction clips through the tier this build chose | Faces re-cut only where the tier's splits moved; warm equals cold |
| P26 | A mover's path moved, static map unchanged | The mover's provisional channel caps the delta and base levels inside the analysis span, and its settled channel reads the emitted deltas; the memo keys the provisional channel; the direct finish stays outside the stored output, where it runs today on a miss and on the served sections on a hit | Analysis memo misses; warm equals cold |
| P27 | Probe spacing changed, or a lattice neighbour's validity flipped by a seal or leak change elsewhere, with a brick's records unchanged | A probe brick's entry stores each probe's coefficients, moments and depth-tile candidate; its key folds the spacing (position, far sentinel) and the validity of every lattice neighbour its probes score against | The brick misses; warm equals cold |
| P28 | A light edit whose ray chunks hit in the first patch pass and miss in a later one, then a second light edit | A chunk-memo hit still files its ray-record chunk, carried or written, before any later pass reads it and before the record manifest is written | Later passes re-evaluate from records and trace nothing; the second edit traces no ray as unrecorded or lost; warm equals cold |
