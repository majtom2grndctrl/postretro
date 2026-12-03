# warm-build-fixed-costs

Brief · resumable · reads: `context/lib/build_pipeline.md` §Build Cache, §Compiler pipeline, §Ray traversal, §Progress reporting, controls, and logging · `context/lib/development_guide.md` §1.4 · `context/lib/testing_guide.md` §Resource bounds · `done/local-edit-warm-builds/` · `in-progress/occluder-tier-locality/` · read at d9375f63 · builds after `occluder-tier-locality` lands

## Problem
Owner-requested, from `local-edit-warm-builds`' accepted M1/M5 misses: a warm build after a one-light or one-brush edit is exact but costs 5.6–15.9× a no-op and up to 0.78 of cold. Re-traced work is under 0.5% of a light edit; the rest is coarse work any edit pays (`research.md` §Problem). Cause: warm keys and passes run at a coarser grain than the edit — layer keys fold every partitioned light's colour, so a light edit rebuilds whole layers whose bytes never change; SH re-resolves every recorded ray in every bounce and re-evaluates rays whose sources did not change; stages re-serialise whole sections or the geometry to key themselves, and SH analysis runs uncached outside any Build Summary row; and a split moved in the detail tier re-cuts faces in brushes the author never touched. When this is done, a warm build's work follows what the edit changed: a light edit rebuilds only layers its stored light reaches, recorded rays resolve once and unchanged ray chunks are not re-evaluated, a no-op pays no whole-section serialisation or uncached SH analysis, every second of a build sits in a Summary row, and a detail-brush edit re-cuts only the faces it touches or buries. Warm still equals cold byte for byte.

## Decisions
- **Exact, always.** Every lever keeps warm equal to a `--no-cache` cold build byte for byte, BC6H compared as today (`done/local-edit-warm-builds` Decisions). No approximate result and no per-light delta: f32 sums are order-bound, and a delta gathers before the per-light sum, which the IP guard forbids (`build_pipeline.md` §Build Cache, IP shape).
- **Layer keys fold only lights live on the layer.** A light is inert on a layer when it has no visible stored record there; inert lights leave the lightmap and shadowmask layer keys, so editing, deleting or reordering one hits. The bit is read from stored records, before the dark and out-of-reach filter, and kept under its own stage id, not in the light directory. Each layer entry files under this build's bits. Restates §Build Cache's two layer-key bullets. Absorbs the roadmap's "lightmap stage scheduling" entry.
- **One chart walk per layer, close work on block rects.** Accumulation and shadowmask face mapping share one walk; dilation, BC6H and Rg8 run per block rect with no full-plane copy. Exact: dilation is chart-local and padded charts never overlap (`research.md` §Findings at d9375f63).
- **Unchanged blocks skip dilate and encode** (owner). A block whose folded pre-dilation plane is unchanged reuses its stored encoded bytes, keyed on that plane's content, the encode parameters and the codec identity. Serves brush edits on large maps, which inert-light keys do not reach.
- **The close runs outside the governor permit,** with the parallel encoder, and cannot stall the ordered fold. The working-set budget counts the close's real peak, dilation snapshots and any pipelined second plane included (`build_pipeline.md` §Compiler pipeline, working-set budget).
- **Recorded SH rays resolve once per build.** One resolve and rehit per (sample, ray) serves every later bounce and the probe gather. The resolved form holds triangle and distance, never a patch or sample index, lives in memory for the stage only, and is admitted by the working-set budget.
- **Unchanged SH ray chunks are not re-evaluated.** A new cache stage stores a record chunk's evaluated outputs, keyed on its records, geometry and tracer identity, its gathering patches' albedo, and bit digests of the summed source radiance on every face its records resolve to. Digests are recomputed each build and never stored as a hit list; entries hold summed values only and never reach PRL. Engineering's reading puts this inside the IP guard (`research.md` §IP reading); review confirms it.
- **Keys fold digests and never re-serialise.** Each section and the geometry are digested once per build, streamed as id 22 already is, and every stage key folds the digest. Covers the reflection-probe, NavMesh and AnimWeightMaps keys and AnimWeightMaps' per-entry reach digests. Honours "key from digests the build already computes, never a second geometry hash" (`done/local-edit-warm-builds` Path).
- **SH analysis is memoised whole.** The pass after the delta bakes (zero drop, coarsening, envelope, base levels, packing and the id-34/35 encode) keys on digests the build holds; a no-op hits it. The probe grid is laid out once and the affinity flood runs once per build. Direct SH's fully cached path is profiled first and fixed by what the profile shows.
- **Every second is in a Summary row.** New rows cover the SH gates, SH cost accounting and the SH analysis pass; Total less the rows' sum is a stated residual.
- **Faces per (brush side, pre-collapse pocket).** Extraction runs after the exterior flood and emits convex pieces per interior pocket: clip through occluder-tier nodes only, then subtract each burying brush's cross-section in content order at the BSP's own classification tolerance, so solidity agrees with the tree. Each face is listed in one leaf of its pocket. Pre-collapse pockets, so a collapse verdict that flips after a same-room edit re-cuts nothing. A pocket, not a tier leaf: one tier leaf can hold several cells. No PRL format change; every map re-bakes once. Restates the face-emission contract in `build_pipeline.md` §Compiler pipeline. Undo cost: another whole-content re-bake.
- **Shadowmask ownership follows the existing ranking on the new faces** (owner). Coarser faces put more lights on one face; drops are accepted, and the per-drop log moves from warn to info. Authors steer owners by brightness.
- **Targets are invariants, figures are reported** (owner: build more right faster). Each lever proves a structural invariant by test; seconds are measure-and-report per map; ceilings are the built design's measured cost plus 25%, and a build over its ceiling stops for the owner (`testing_guide.md` §Resource bounds).
- **Non-goals.** Mover poses: owner ruling C keeps them on the whole-world key; the roadmap's multi-bounce cap owns them. NavMesh incremental bake: it stays Exempt; only its key cost changes. Reflection-probe capture cost and locality: a parked draft owns them; only the probe key's serialisation is here. A new stress fixture (owner).

## Acceptance
### Automated
Exactness
- [ ] Warm equals `--no-cache` cold byte for byte after a no-op, a one-light edit, a one-brush edit, an inert light's delete and reorder, a dark light brightened, a light moved into a layer's reach, and a detail-brush move; routine fixtures in the default suite, the four measurement maps ignore-gated.
- [ ] Output is byte-identical at one worker and at many.
Layers
- [ ] A light edit misses exactly the layers where that light has a visible stored record and hits every other; a light becoming visible on a layer (brightened from dark, moved into reach) misses it; NaN visibility counts as visible.
- [ ] Deleting or reordering a light inert on every layer hits every layer.
- [ ] Each layer's charts are walked once per build; block-rect close output equals the whole-plane close on every gate fixture; no full-plane copy is allocated during a close.
- [ ] A brush edit re-encodes exactly the blocks whose folded plane changed; a one-texel change misses its block only; a codec or encode-parameter change misses every block.
- [ ] No governor permit is held while a layer closes; the budget's predicted close peak is at least the observed peak.
SH
- [ ] Each recorded (sample, ray) resolves once per build across all bounces and the probe gather; the resolved form is freed at stage end.
- [ ] A no-op hits every ray chunk; a light edit re-evaluates exactly the chunks whose read faces' summed radiance changed, in any bounce; a brush edit misses every chunk whose records changed. A stored chunk holds no per-light value and no hit list.
- [ ] The SH analysis memo hits on a no-op and misses on any change to its SH inputs, fidelity parameters or flags; the probe grid is laid out once and the affinity flood runs once per build.
Keys and Summary
- [ ] No stage serialises a whole section or the geometry to build a key; a changed section or geometry still misses every stage that folds its digest.
- [ ] On every fixture build the Summary rows sum to Total within the stated residual.
Faces
- [ ] Every emitted face is convex and listed in one leaf; the coverage proof passes on every gate fixture.
- [ ] A detail-brush move re-cuts no face of an unedited brush it neither touches nor buries; an occluder-brush move may, and the test pins both.
- [ ] A sides-reversed and brushes-reversed re-save builds equal to cold (RW-22 kept).
- [ ] A shadowmask ownership drop logs at info, never warn.
### Manual
- [ ] Baseline at the build's start commit, then after each phase: no-op, one-light, one-brush and cold on e24-environment-test, campaign-test, stress-warren-crates and stress-street, dev and release, per Summary row; layers missed against layers changed; SH resolves, chunk hits and peak working set. Ceilings set per `testing_guide.md` §Resource bounds.
- [ ] Face re-bake impact per map: face counts, oversize chart cuts, shadowmask ownership drops, derived probe moves; visual pass on campaign-test and e24-environment-test (owner).
- [ ] Owner measures the adjacent game project's maps on the build machines.

## Path
- **Phases, each measured before the next:** baseline; keys and Summary rows (cheapest, sharpens every later figure); layers; SH; faces last, since it re-bakes every map and moves every baseline once.
- **Seams.** Layers: `layer_encode_keys`, `shadowmask_layer_keys`, `LayerPartitions::load`, `IncrementalLayerAccumulator::for_atlas_layer`, `LayerFaceMap::ensure`, `dilate_edges`, `encode_atlas_layer`/`push_layer`, `consume_in_order` in `bake_fused_with_movers`, `peak.rs`. SH: `resolve::reevaluate`, `first_patch_pass`/`later_patch_pass`, `gather_recorded_probes`, `PatchRadiance::sum`, `PatchGather::radiance_at`. Keys: `reflection_probes/stage_key.rs::cache_key_from`, `navmesh_bake/stage.rs::stage_key`, the AnimWeightMaps section key and `entry_memo.rs`. SH analysis: the span from the delta bakes to the billboard scatter row in `pipeline.rs`. Faces: `face_extract.rs::extract_faces`/`put_hull_into_areas`, `interior_pockets`, `CellTree::build`, `build_leaf_ordered_faces`, `log_owner_report`.
- **Chosen and rival.** Layers: inert-light keys plus a block memo; rival a content key over chart-relative records, rejected because it misses the light's geometric fields (`research.md` §Options as reviewed). Faces: brush subtraction per pocket; rival union-and-recut with snapped corners, rejected as less robust.
- **First slice.** Digest-once keys on campaign-test: falsifies cheaply that streamed digests match today's keys' miss behaviour, and removes the probe key's 130 ms.
- **Conflicts.** `lightmap-chart-plane-drift` rewrites the chart walk; whichever lands second rebaselines. The parked two-pass delta contingency reorders the SH analysis inputs; the memo stays exact under either order.
- **Large files.** `lightmap_stage.rs`, `pipeline.rs` and `face_extract.rs` likely pass 800 lines; split first, behaviour-preserving, own commit.
- **Docs at promotion.** `build_pipeline.md` §Build Cache (layer keys, new stage ids, tracer-epoch list), §Compiler pipeline (face emission, SH analysis row), §Progress reporting (new rows).

## Open questions
- Whether to bump `TRACER_EPOCH` for the face change (14c bumped it for a partition change; the bump rule names only tracer-answer changes) — **delegated**
- The Summary residual's bound — **delegated**: set from the baseline run, report it
- Chunk size for the SH memo, and whether resolve-once holds the whole map's resolved form or streams it by chunk under the budget — **delegated**
