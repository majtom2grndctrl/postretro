# warm-build-fixed-costs — plan of record

mode: resumable
status: approved
read at: cca34a6df

Branch `warm-build-fixed-costs`, cut from the claim commit. Source verified symbol by symbol at cca34a6df by four read-only passes (layers and window, SH, keys/Summary/area tiers, faces). Between 8b5421a2 and cca34a6df, no cited seam changed. No Decision premise is false. The items below are Path corrections and clarifications that keep each Decision's meaning.

## Corrections

Layers, window, gate
- "Layer keys fold every partitioned light's colour" → holds. `layer_encode_keys` (`pipeline/lightmap_stage/layer_memo.rs`) folds `partition.input` and `fold_photometric` per light with a partition on the layer. `shadowmask_layer_keys` (`shadowmask_bake/layer_memo.rs:159-196`) folds spec index, promoted, input, colour and intensity, plus each cut face's spanned layers' eligible lights **one hop**. The transitive cut group in the Decision is new design, not current behaviour. Planning: build the cut-group closure where served flags are decided (`FusedShadowmaskPlan`, `serve_layer` in `shadowmask_bake/fill.rs`).
- Verdict "read before colour and intensity drop records" → the presence filter is `contribution_covers_shadowmask` inside `remap_chart` (`lightmap_layer/chart_records.rs`), called from `assemble_layer` after `decode_partition`. `LayerPartitions::load` (`pipeline/lightmap_stage/partitions.rs:371`) holds the decoded stored charts before that, so the verdict reads there. Dark lights take `empty_partition` without a cache read (`light_is_dark`). Under the Decision they count as live and record no verdict.
- Key building "keeps its own fixed batch width" → today `stage_keys` batches by the same `LIGHTMAP_PARTITION_WINDOW` (8) the window uses (`light_entries.rs:77`), and `predicted_metadata` reads it as `workers`. Planning: split it into a named key-batch constant at today's value, priced among the other terms. Then the window becomes byte-admitted.
- Refusals today: `gate_working_set` (`pipeline/lightmap_stage/peak.rs:153`, `anyhow::ensure!`) and `check_minimum_working_set` (`lightmap_bake/working_set.rs:53`, `WorkingSetMinimumExceeded`, called from `atlas_layout.rs:171`). Both become reports.
- `peak.rs` omits dilation's per-pass snapshots (cov 1 + irr 16 + dir 12 = 29 B/texel); `bc6h.rs:112`'s parallel encoder exists and must not run under a permit.
- Large files: `pipeline/lightmap_stage.rs` 799, `lightmap_bake.rs` 1,789, `pipeline.rs` 2,394, `partition/face_extract.rs` 800. SH-analysis files are also over 800: `sh_analyze.rs` 3,776, `delta_sections.rs` 2,137, `sh_density.rs` 1,337, `affinity_grid.rs` 1,036. New code goes in new modules. A file this brief grows gets a behaviour-preserving split in its own commit first.

SH
- "One resolve … serves every later bounce and the probe gather" → patch rays resolve 4× today (first pass plus 3 later, `LATER_BOUNCE_COUNT` 4). Probe rays (256 per probe, a different ray set) already resolve once, in `probe_pass`. The invariant "each recorded (sample, ray) resolves at most once" holds as written. The saving is the patch rays' three repeat resolves.
- Later bounces read the previous bounce's front sides. A back-side hit reads zero (`BounceSource::Later`), which matches the Decision's per-pass sides.
- Pin P28's carry-or-write exists: `RecordSession::settle` (`ray_record/items.rs:317`) fills `patch_refs`/`probe_refs`. A later pass whose ref is unset traces. Planning: a chunk-memo hit fills the ref before any later pass reads it. Without that, a hit re-traces every ray.
- "The probe grid is laid out three times; the flood runs twice" → `probe_grid_layout` runs 5–7 times per build: SH base, id 35, entity and animated deltas, billboard and animated scatter, the mover stages, the gate. `direct_reach_csr` and the affinity decomposition also run per bake. The Decision's "laid out once, flood once" stands; it reaches more call sites than research counted.
- SH analysis span: `pipeline.rs` ~1068–1426, less the MoverPoseLight row. The `--sh-analyze` helpers live in `pipeline/sh_analysis_stage.rs`. The bypass also covers `retain_sh_analyze_dense_deltas`, which clones the dense deltas. The mover direct finish is `mover_direct_half.finish_section`. The script-mutable slots are `ScriptMutableDescriptorSlots` (`delta_drop_policy.rs:24`). The `try_to_bytes().len()` serialisation feeds only `log_density_summary`.
- Probe brick = one affinity cell (4³). Depth-tile candidates come from `DepthTileSelector::consider` / `visibility_change` (`depth_tiles.rs`), which read 26 lattice neighbours' validity and `cell_size`. The global cap heap and dropped count stay outside the brick entry.
- Memo shape to copy: `VolumeEntry`/`volume_key` (`surface_radiance/volume.rs`).

Keys and Summary
- "Covers the reflection-probe, NavMesh and AnimWeightMaps keys" → the Acceptance gate scans every key builder. Beyond the three named, whole-geometry or whole-section serialisation also happens in the chunk light list (`geometry_content_hash`), SDF (`postcard(SdfInputs)`), the mover-light animated prefix (ids 24/25 `to_bytes`), the cell residency set (small sections), and the SH `layer_geometry_digest`, a separate field-wise hash of the pre-atlas state. All are in scope under the Decision's "every stage key".
- The AnimWeightMaps section key is `pipeline/animated_atlas_stage.rs::weight_map_cache_key`, not `entry_memo.rs`, which serialises only per-light fields.
- Reflection-probe key: `world_prefix` hashes `postcard(geometry)`. `cache_key_from` also serialises ids 34, 59, 25, 27 and 52. Id 22 already streams.
- Geometry states: state 0 pre-atlas (navmesh, chunk list, SH layers, SDF's `pre_cut_geometry` copy, which falls back to the later state when nothing was cut); state 1 after cut and re-UV (weight maps); state 2 after `stamp_animated_blocks` and fluid texture interning (reflection probes).
- Summary rows: the API is `reporter/build_summary.rs` (`timings: Vec<(&str, Duration)>`) plus `finish_stage`/`timings.push` in `pipeline.rs`, not `crates/stage-timing`. Sub-rows are indented labels; no structural sub-row exists. Planning: give rows a parent field so "top-level rows partition Total" is checkable. Indented labels stay as the display. Unrowed spans: alpha lights and namespaces, the SH gates and embedded emitters, `brush_sources` plus `sh_cost`, the gap before Delta, SH analysis, alpha lights and fog masks after the lightmap, and post-Packing.
- Stage ids have no registry: a module `STAGE_ID` and `CacheKey::new`. Hand-listed ids in `cache_cross_bake_tests.rs:712` need each new id.

Area-light tiers
- `derived_reach` writes into `light.falloff_range` (`exposure.rs:61-68`). The partition bound reads `MapLight::reach_sphere()` through `influence_box_f32`/`light_may_reach`, which exact readers share (SH patch-direct, weight maps). Planning: keep the tier off `MapLight`. The layer-light entry carries a tier view, a clone with only `falloff_range` replaced. Only the identity, partition key, chart planning, chart cull, chart walk, flood radius and reach geometry read it. Shared helpers stay unchanged.

Faces
- Extraction runs today inside `partition_with_occluder_tier` → `with_faces` (`partition.rs:101`), before `full_exterior_flood`. Neither the flood nor `interior_pockets` consumes faces, so the reorder has no cycle. Five consumers move after the new extraction: area-light exposure (`pipeline.rs:262`), `check_watertight`, `CellTree::build`, `build_leaf_ordered_faces`, and the BSP leaf face count.
- "Pre-collapse pocket" is a new call of the existing `interior_pockets` on the uncollapsed `OccluderPartition.tier`, before `collapse::collapse`. It is not an existing artifact. The task first proves each pre-collapse pocket lies inside one post-collapse cell, so listing a face in one leaf of its pocket is well defined.
- "The BSP's own classification tolerance" → `REGION_CLASSIFICATION_EPSILON` (1e-3, `brush_bsp.rs:50`), which face extraction's `SPLIT_EPSILON` already equals; not `PLANE_EPSILON` (0.1). Reusable 2D convex helpers sit in `face_extract.rs` (`convex_subtract`, `convex_overlaps`, `convex_contains`). No general brush cross-section subtraction exists yet.
- Ownership drops log at `warn!` in both arms of `log_owner_report` (`shadowmask_bake/ownership.rs:249,257`).
- Task 2: `pipeline.rs` stays at 896 lines. What remains is one call per stage with field-by-field inputs, a single responsibility (§2.2); reaching ~600 would need an args/context struct, a design change left out of a pure move. The move frees a few values when their stage returns rather than at build end (unused material-stage fields, `--sh-analyze` dense-delta clones, `direct_static_indices`): a lower real peak, no byte change, no prediction change.
- Task 1: edits pinned in `measure.sh`'s header. "+8 u" has no recorded axis, so x; stress-street's light edit is unnamed in the prior plan, so entity 3 (the lamp beside the arm), 220 → 230. The baseline cannot observe resident partition bytes (only the predicted window is logged), per-pass SH resolves (only re-evaluated ray counts), or shadowmask misses by layer (a count only). The e24 pilot found the light edit missing 7 lightmap layers of which 5 changed (research: 2 of 8 at an older layout), and 7 shadowmask layers of which 0 changed.
- Task 3, as built against the Design: section digests are lazy (`Digested` borrows the final section and digests on first `.digest()`, then keeps it), so an uncached build hashes nothing, as before. Geometry digests are eager at each state boundary on cached builds, because later stages mutate the geometry. The whole-geometry digest folds its nine component digests, so its oracle is per component (`blake3(postcard(component))`), not `blake3(postcard(geometry))`. Digests hash serially: `update_rayon` ran on the global rayon pool outside any governor permit and could take cores `-j` does not grant (integrating executor). The key-time figure above was taken with parallel hashing; phase 1's measurement takes it serial.
- Task 4: the SDF's pre-cut copy is not state 0. It is taken after `split_shared_vertices`, so it is its own `PreCut` state (positions and indices only). With no cut, the SDF reads the Prepared state, as before. `GeometryDigests` components are finer than the Design listed (positions, normals, tangents, UVs, lightmap UVs and blocks, indices, face cells, face textures, texture names, face ranges, face geometry ids, face variants), so the SH volume key keeps its exact inputs. `mover_world_key` stays as it is: it hashes renumbering-invariant stable content, which no component digest matches. The reflection-probe versions are not bumped a second time on this branch; its `whole()` value changed, so old entries simply miss. One indicative dev no-op on campaign-test ran 5.25 s against the baseline binary's 4.61 s; Task 6 measures it properly.
- Task 5: Lightmap Bake and ShadowmaskAtlas keep one shared wall span. The shadowmask work interleaves on the window consumer, so its time is subtracted from the lightmap's, as before. The overlap check therefore allows identical spans whose rows sum to no more than the span. The text Summary rounds each row, which can move a hand-summed residual by up to ±205 ms on campaign-test, so measurement reads residuals from telemetry (`POSTRETRO_TELEMETRY`), not the text. On the TUI path Total still counts time on the config screen, as before. `build_pipeline.md` §Build Summary already describes the rows as built.
- Task 7: the served-layer closure (`bake_cut_spans_with_a_miss`, now `shadowmask_bake/cut_groups.rs`) is already transitive; only the shadowmask layer key folds cut faces one hop. Task 10 makes the key read the same closure. Moving closures into functions left `compose_section` with 22 parameters, no context struct (codebase convention); Task 11 or 14 may group them when it edits that code. `lightmap_bake/layered.rs` calls itself "the shipping cold path", but only tests reach it: a stale comment, left for a non-move commit.

## Delegated answers
- **`TRACER_EPOCH` for the face change** — bump 7 → 8, set in the last face-change commit. The literal rule names only tracer answers, but faces change the triangle set, the stable-id tie winners and every reach geometry. `d6436e207` bumped for the same kind of face and identity change. Every map re-bakes once anyway, so the bump costs nothing and stops mid-branch caches from serving as baselines. At landing, the bump rule gains "or the triangle set or ids it answers against".
- **Summary residual bound** — set from the Task 1 baseline as the largest observed (Total − Σ top-level rows) after Task 5, plus 25%, floored at 50 ms. Reported per map.
- **Area-light reach-tier width** — tiers anchored to a fixed world grid, `base^ceil(log_base R)`, never relative to the light, so a revert restores hits. The ratio is one constant. Start at √2 (a 2× intensity band, ≤2× traced area); Task 15 reports traced texels against exact reach for √2 and 2 on the fixtures. The constant stays at √2 unless the report shows a reason; the owner sees both figures.
- **SH memo chunk size and resolved-form residency** — the memo unit is the existing record chunk (4 m patch bucket, 4³ probe brick), so records, carry-or-write and digests share one grid. The resolved form holds the whole map's patch rays (triangle + distance, ~8 B/ray, ~640 MB on stress-warren-crates) for the stage, priced in the SH base gate. Probe rays resolve once per brick inside `probe_pass` and are never held. No per-pass re-resolve fallback, which would break "at most once": a map the gate cannot fit refuses by the SH base gate, as it does today for its other phases.
- **Peak instrument location** (owner, 2026-12-03: agreed) — extend `crates/sim/src/alloc_probe.rs` in place, as the Decision names: process-wide live, peak and largest-allocation atomics beside the existing `System` calls, no new unsafe operation. The compiler dev-depends on `postretro-sim` with `test-support` and installs `CountingAllocator` under `#[cfg(test)]` at its roots, the pattern physics and renderer already use (`71d617b6e`). *Reason:* that is the established route for crates below sim; on the main checkout's warm `target/` sim's test-support build already exists, so the cost lands only on cold worktree builds this plan avoids. A leaf-crate extraction is a follow-up (below).

## Measurements

Machine: i9-9980HK, 16 logical CPUs, 32 GiB, macOS; default `-j`, no nice, default 4 GiB cache budget, warm from a copy of the base cache; edits pinned in `measure.sh`. Full per-row tables: `measurements/`. Dev profile unless noted. Seconds.

**Total, baseline (cca34a6df) → phase 1 (ccde5d7ea): cold / no-op / one-light / one-brush**

| map | cold | no-op | light | brush |
|---|---|---|---|---|
| e24-environment-test | 22.97 → 21.33 | 1.16 → 1.05 | 13.41 → 12.29 | 17.67 → 16.43 |
| campaign-test | 49.00 → 48.30 | 5.01 → 4.34 | 30.30 → 29.43 | 34.44 → 33.30 |
| stress-street | 136.16 → 135.47 | 9.74 → 9.55 | 33.56 → 33.50 | 40.13 → 39.78 |
| stress-warren-crates | 364.52 → 361.78 | 14.55 → 14.33 | 96.38 → 95.72 | 180.30 → 178.94 |
| release: e24 | 15.58 → 16.79 | 0.89 → 0.84 | 8.02 → 7.87 | 11.50 → 11.78 |
| release: campaign-test | 35.41 → 35.36 | 3.48 → 3.35 | 21.06 → 21.17 | 24.57 → 24.61 |
| release: stress-street | 109.24 → 108.95 | 7.24 → 6.85 | 23.27 → 22.56 | 29.39 → 28.89 |
| release: stress-warren-crates | 248.54 → 246.56 | 11.29 → 11.19 | 64.67 → 63.88 | 118.11 → 116.85 |

- Phase 1 against its targets: campaign-test Reflection Probes 0.33/0.26/0.31/0.32 → 0.07/0.02/0.07/0.06 and Packing −0.3 s (the key no longer serialises ids 25/34/27). Residual (Total − top-level rows, from telemetry): baseline up to ~1.2 s of unrowed time per build; phase 1 12.8–51.1 ms. New rows on warren: SH Gates 1.8 s, SH Analysis 4.3 s on every build including no-op, which phase 3's memo targets. Task 4's indicative 5.25 s no-op on campaign-test was noise: measured 4.34 s against 5.01 s.
- Single runs; differences under ~2% are within run-to-run noise (release e24 cold rose 1.2 s while its no-op fell).
- Layers missed vs changed (baseline, dev; "changed" = chart records differ from the base dump):

| map | light edit: lightmap missed / changed | shadowmask missed / changed | brush edit: lightmap missed / changed | shadowmask missed / changed |
|---|---|---|---|---|
| e24-environment-test | 7 / 5 | 7 / 0 | 7 / 1 | 7 / 1 |
| campaign-test | 7 of 14 / 5 | 7 / 1 | 8 of 14 / 2 | 8 / 2 |
| stress-street | 9 of 44 / 8 | 9 / 0 | 9 of 44 / 1 | 9 / 1 |
| stress-warren-crates | 40 of 202 / 3 | 40 / 0 | 106 of 202 / 2 | 106 / 2 |

- SH (baseline, dev): a light edit re-evaluates every recorded patch ray (warren 79.8 M of 79.8 M) and traces none; a brush edit re-traces 0.4–2.8% of patch rays (warren 317,558).
- M3 baseline, cold dev Lightmap Bake window: stress-warren-crates 247.5 s at 2.08 average busy cores (whole build 4.15); stress-warren-hallway-inspection 862.1 s at 4.00 (whole build 8.91; Total 2,513.6 s, peak RSS 8,570 MiB). Peak resident partition bytes are not observable at baseline (only the predicted 8-partition window, 512 MiB, is logged).
- **Ceilings (testing_guide §Resource bounds):** each phase's measured Total per map and build kind, plus 25%, binds the next phase's measurement. Phase 1 dev ceilings: e24 26.7 / 1.31 / 15.4 / 20.5; campaign-test 60.4 / 5.43 / 36.8 / 41.6; stress-street 169.3 / 11.9 / 41.9 / 49.7; stress-warren-crates 452.2 / 17.9 / 119.7 / 223.7. A build over its ceiling stops for the owner.

## Design: digest-once keys (Tasks 3–4)

Integrating-executor contract; workers build to it.

- **One digest type.** `crate::digest` (level-compiler) owns `Digest([u8; 32])` and a `DigestWriter`: an `io::Write` adapter that buffers into fixed chunks and feeds blake3 (large chunks through `update_rayon`). A digest is blake3 over the exact bytes the value's canonical serialisation writes, so a streamed digest equals `blake3(to_bytes())` bit for bit. Tests pin that equality per type.
- **Sections carry their digest.** `Digested<T>` pairs a final section with its digest, computed once where the section becomes final (fresh or served from a memo), and exposes only `&T`. Key builders take `&Digested<T>` and fold `.digest()`; they never call `to_bytes`/`try_to_bytes`/`postcard` on a section. Level-format sections the keys read gain `write_to(&mut impl Write)` with `to_bytes` delegating to it, so the format bytes cannot drift (round-trip tests already pin them). A section served from a memo and the same section built fresh hold the same digest by construction (Y2).
- **Geometry states.** `GeometryDigests` is computed once at each state boundary in `pipeline.rs`: state 0 before atlas preparation, state 1 after it cuts and re-UVs, state 2 after stamping and fluid texture interning. It holds per-component digests (positions, normals and tangents, indices, face ranges, face ids, UVs, lightmap UVs and blocks, texture names, the rest) and a whole digest folded from them. A key folds the components it reads, never re-hashes them. The whole digest stands where a key hashed `postcard(geometry)` before. The SDF key folds positions and indices (and its own solidity bytes), as `SdfInputs` reads today, so density edits still hit.
- **Same misses as before.** A key's new input set equals its old one: the digests cover the same bytes it serialised. Each affected stage bumps its `STAGE_VERSION` once, since its key's shape changes.
- **Gate.** A source-scanning test over every stage key builder rejects `to_bytes`, `try_to_bytes`, `to_allocvec`/`postcard::to_*` and `write_to` calls on sections or geometry inside key code. Per-light and per-entry `postcard(light)` stays allowed. Each digest computation goes through one counter (test builds) so "each state hashed once per build" is assertable.

## AC-to-proof

Ids: X exactness, K inert-light keys, T area-light tiers, F fold and close, W window and gate, S SH, D SH analysis and Direct SH, Y keys and Summary, G faces, M manual.

| AC | Proof | Status |
|---|---|---|
| X1 warm = cold after no-op, one-light, one-brush, inert delete/reorder, dark light brightened, light moved into reach, detail-brush move | `warm_equals_cold_*` fixture tests in the default suite; the four measurement maps in an `#[ignore]` heavy harness | achievable as stated |
| X2 build stopped after each new entry kind, re-run equals cold (P16) | partial-write harness per new stage id (stop after the write, before stage end) | achievable as stated |
| X3 byte-identical at one worker and many | `-j 1` vs default on gate fixtures | achievable as stated |
| K1 dark-since-keyed light brightened: warm = cold, newly lit layer misses (P1) | fixture test | achievable as stated |
| K2 light moved hidden→visible; hiding brush removed: layer misses, = cold (P2, P3) | fixture tests | achievable as stated |
| K3 two live lights swap order: layer misses, = cold (P6) | fixture test | achievable as stated |
| K4 inert↔live flip misses then no-op hits; light+brush edit = union (P17) | fixture test | achievable as stated |
| K5 colour / in-tier intensity edit misses exactly visible-record layers and their cut groups; move or tier-crossing misses all reached; NaN visible | fixture test with per-layer hit/miss assertions | achievable as stated |
| K6 three chained shadowmask layers: far miss re-bakes chain, near hit never stale; late inert light hits all three | fixture test | achievable as stated |
| K7 inert re-tint/delete/reorder hits lightmap layer, and shadowmask where cut group keeps indices; from warm and empty cache (P4, P9) | fixture tests | achievable as stated |
| K8 spot turned away is inert (P20); below-floor visible records are live | fixture tests | achievable as stated |
| K9 inert delete/reorder hit replays the cold build's texel-step warnings (P5) | log-capture test | achievable as stated |
| K10 layer hit keeps every partition through prune; no-op + sweep then inert edit hits (P7) | cache-sweep test | achievable as stated |
| T1 in-tier intensity edit hits partitions and directory, = cold; crossing re-partitions; override light already hits; cross-then-revert hits (P21) | fixture tests | achievable as stated |
| T2 tier-traced output equals exact-reach output, mover in the band (P22) | fixture test against an exact-reach build | achievable as stated |
| T3 override equal to tier top added/removed misses every lit layer, = cold (P23) | fixture test | achievable as stated |
| T4 records only beyond current reach within tier: live; raise intensity misses, = cold | fixture test | achievable as stated |
| F1 no-visible-record partition not folded or filled; bytes identical; NaN-only still folded; gate and steps still read; progress completes | unit and fixture tests | achievable as stated |
| F2 one chart walk per layer; block-rect close = whole-plane close on every gate fixture; no full-plane copy in close | walk counter test; gate-fixture byte comparison; allocator largest-allocation check | achievable as stated |
| F3 block memo misses exactly changed blocks (texel, coverage, direction, transposition); codec/param change misses all; dump on a hit equals cold (P11) | fixture tests | achievable as stated |
| F4 split memo hit/miss then sweep: brush edit re-encodes only changed blocks (P7) | cache-sweep test | achievable as stated |
| F5 no permit held during close; overlap, held close, pause, `-j`, single close in flight (P10) | handshake tests (`testing_guide.md` §Concurrent order) | achievable as stated |
| F6 close peak ≤ predicted, no allocation reaching one plane | extended counting allocator, own process | achievable as stated |
| W1 fold-order admission; resident ≤ share except lone over-share; overrun reported, never refused, same cold/warm; bytes = fixed window (P8) | window tests with resident-byte probe | achievable as stated |
| W2 tiny-partition slot charging, peak ≤ predicted; below-terms budget admits singly, reports, = cold; atlas-prep floor reports and completes; other terms budget-independent | extended counting allocator, own process; budget-sweep test | achievable as stated |
| S1 each (sample, ray) resolves ≤ once; resolved form freed; gate covers it; later-bounce peak inside prediction | resolve counter; extended counting allocator, own process | achievable as stated |
| S2 volume entry gone: every chunk hits; light edit re-evaluates exactly changed chunks; brush edit hits unchanged; sweep (P7) | chunk-count tests | achievable as stated |
| S3 two-hop light edit, back-side-only change, new brush across a ray: correct misses, = cold (P24) | fixture tests | achievable as stated |
| S4 shared record id misses on the actual hit triangle's face change (P24) | fixture test | achievable as stated |
| S5 spacing change or neighbour validity flip misses the brick (P27) | fixture test | achievable as stated |
| S6 brick hit yields cold depth-tile section and log line (P27) | log-capture + byte test | achievable as stated |
| S7 hit-then-miss across passes traces nothing; second edit no unrecorded/lost rays (P28) | fixture test with ray counts | achievable as stated |
| S8 no per-light value, hit list or digest stored; resolved form never cached or PRL-read; triangle + distance only | source-scanning gates | achievable as stated |
| D1 SH analysis memo hit/miss matrix; data-script retarget; `--sh-analyze` output = cold; mover path move (P26); grid once, flood once | fixture tests; call counters | achievable as stated |
| D2 Direct SH section memo serves with no re-pack; changed entry, swap, grid growth, validity change miss (P19) | fixture tests with re-pack counter | achievable as stated |
| D3 section hit then sweep: one-light edit re-bakes only that light (P7) | cache-sweep test | achievable as stated |
| Y1 no key builder serialises a section or geometry; each state hashed once; changes still miss; atlas-prep change splits pre-cut vs prepared readers | source-scanning gate; hash-call counter; fixture tests | achievable as stated |
| Y2 served and fresh sections fold equal digests; edit then revert hits every stage (P12, P18) | fixture test | achievable as stated |
| Y3 Summary rows for SH gates, SH cost, SH analysis; bounds under Packing; no top-level overlap; residual ≥ 0 and within bound on every fixture | Summary structure test over gate fixtures | achievable as stated |
| G1 every face convex, in one leaf of its pocket; coverage proof passes on every gate fixture | geometry tests; gate fixtures | achievable as stated |
| G2 detail move with no tier-split move re-cuts no untouched, unburied brush's face; tier-moving cases pinned (P25) | fixture tests with re-cut counts | achievable as stated |
| G3 collapse flip re-cuts nothing (P13); pocket join/split (P14); seal→leak→seal (P15) | fixture tests | achievable as stated |
| G4 sides- and brushes-reversed re-save = cold (RW-22) | existing RW-22 test, kept | achievable as stated |
| G5 ownership drop logs info, never warn, cold and replayed | log-capture test | achievable as stated |
| M1 baseline then per phase: 4 maps × no-op/light/brush/cold, dev and release, per row; layers missed vs changed; SH resolves; chunk hits; peak; ceilings | executor measurement, harness `measure.sh` | manual |
| M2 face re-bake impact per map; visual pass on campaign-test and e24 | executor figures; owner visual pass | manual |
| M3 cold Lightmap Bake on hallway and crates: wall, busy cores, peak resident partition bytes | executor measurement | manual |
| M4 adjacent game project's maps on the build machines | owner | manual |

## Tasks

Phases follow the brief's Path. Each phase ends with its measurement before the next phase starts. Tasks run sequentially on the branch, because nearly every lever touches `pipeline.rs`, the lightmap stage or the SH stage. "Delegated" means one worker on the feature branch, given the full brief, `research.md`, this plan, the routed docs and the named files; it never edits `plan.md` and never commits. Measurement runs take the heavy-build lock (`~/.cache/postretro-heavy`), use binaries copied out of `target/`, and run with no other build going.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | **Baseline.** Write `measure.sh` beside this plan (edits as research: campaign entity 30, warren entity 3, e24 entity 14 +10 intensity; brushes campaign 72, warren 557, e24 34 +8 u). Build dev and release `prl-build` at cca34a6df and copy them out. Run M1 for the 4 maps and M3 for hallway and crates. Record wall time per Summary row, the unrowed remainder, layers missed vs changed (chart-hash dumps), SH resolves and peak RSS. Set ceilings. | delegated (measurement) + integrating executor review | — | done: baseline at cca34a6df code, 2026-12-04, idle machine, default `-j`; tables in `measurements/baseline-{dev,release,m3-dev}.md`; figures under Measurements below |
| 2 | Behaviour-preserving split of `pipeline.rs` along its stage seams (the SH gates, the SH analysis span and Packing become their own modules). Own commit; output unchanged on gate fixtures. | delegated | — | done: 11 stage modules (`sh_gates_stage`, `sh_analysis_span`, `packing_stage`, …); `pipeline.rs` 2,394 → 896 lines, the stage sequence; `--bin prl-build` 3,115 passed / 40 ignored before and after; clippy clean; e24 and campaign-test `--no-cache` PRLs `cmp`-identical to the baseline binary |
| 3 | **First slice (riskiest premise of phase 1): digest-once keys.** Add a per-build digest holder: each section digested once, geometry states 0/1/2 once each. Switch the reflection-probe key to it. Prove on fixtures that the new key misses on exactly the edits the old one did, then confirm on campaign-test that ~130 ms leaves the key. | integrating executor | 2 | done: `crate::digest` (`Digest`, `DigestWriter`, `Digested`, `GeometryDigests`); `write_to` on ids 25, 27, 52, 59 (+ 55, 56, 61 through shared writers), `try_write_to` on 34; reflection-probe key and placement prefix fold digests (`STAGE_VERSION` 17→18, `PLACEMENT_VERSION` 2→3); old and new keys agree on hit/miss over 14 edits; one digest per subject per cached build; `--bin prl-build` 3,121 passed / 40 ignored; e24 and campaign-test `--no-cache` `cmp`-identical; campaign-test no-op hits both probe stages, warm = cold; key 111–124 ms → 30–32 ms (indicative, `-j 6`, parallel hashing, since made serial) |
| 4 | Digest-once for every other key builder (NavMesh, AnimWeightMaps section, chunk list, SDF, mover-light animated, cell residency, SH `layer_geometry_digest`); source-scanning gate; served = fresh digest; revert hits (Y1, Y2). | integrating executor | 3 | done: NavMesh (v6), AnimWeightMaps section (v16, key in `animated_atlas_stage/weight_map_key.rs`), chunk light list (v4), SDF (v5), mover-light animated (memo v2), cell residency set (v6; Cells stays field-wise), SH volume geometry terms (v8, which re-keys mover pose memos once) and the placement prefix fold digests; source-scanning gate `digest/key_gate_tests.rs` (13 reasoned allowlist entries, proven to fail on a reintroduced `portals.to_bytes()`); edit-then-revert hits as a no-op (P12, P18); density edit misses weight maps and hits NavMesh, chunk list, SDF; `--bin prl-build` 3,129 passed / 40 ignored; e24 and campaign-test `cmp`-identical; campaign-test no-op: all 24 `[cache]` lines as baseline |
| 5 | Summary rows: SH gates, SH cost accounting, SH analysis; `SH bound`/`Lightmap bound` as Packing sub-rows; row parent field; residual test (Y3). | delegated | 2 | done: structural rows (`reporter/timing_rows.rs`: label, duration, parent, wall spans); new top-level SH Gates, SH Cost Accounting, SH Analysis, Light Setup, Light & Fog Encode, Build Finish, Cache Open, Coverage Proof, Anim Atlas Layout; `SH bound`/`Lightmap bound` under Packing; `TexelSteps (CPU sum)` outside the partition; telemetry rows carry `parent`; `summary_rows_tests.rs` (mover room cold/seed/no-op + 2 gate fixtures); provisional `SUMMARY_RESIDUAL_BOUND` 50 ms (observed 2.4–3.9 ms fixtures, 10.7/9.7 ms campaign cold/no-op); `--bin prl-build` 3,133 passed / 40 ignored |
| 6 | Phase 1 measurement (M1 at phase end) and residual bound. | delegated (measurement) | 4, 5 | done: `measurements/phase1-{dev,release}.md`; 24 of 24 warm/no-cache `cmp` identical (dev, all four maps); residual bound set to 64 ms (max 51.1 ms over 52 builds, +25%); figures under Measurements below |
| 7 | Behaviour-preserving splits: `pipeline/lightmap_stage.rs`, `lightmap_bake.rs` (dilation and close), `shadowmask_bake` layer-memo area as needed. Own commit. | delegated | 6 | done: `lightmap_stage.rs` 799 → 551 (+ `compose`, `layer_close`, `shadowmask_pass`, `shadowmask_plan`, `pass_items`); `lightmap_bake.rs` 1,789 → 235 (+ `dilate`, `composited`, `layered`, `light_term`, `soft_visibility`, `area_visibility`, `emitter_samples`, `error`); `shadowmask_bake.rs` 713 → 307 (+ `fused_plan`, `cut_groups`); 3,135 / 40 before and after; e24 and campaign-test `cmp`-identical to phase 1 |
| 8 | Peak instrument: live/peak/largest atomics in `sim/src/alloc_probe.rs`; compiler dev-depends on `postretro-sim` (`test-support`) and installs the allocator under `#[cfg(test)]` at its roots; positive control. | delegated | — | done: process-wide live/peak/largest `Relaxed` atomics (`alloc_probe/peak.rs`), `PeakWindow` (`open`, `peak_above_open`, `largest_since_open`), `run_alone_in_process` re-runs the test binary on one exact test (`alloc_probe/isolated.rs`); `open()` refuses outside such a child; same 11 unsafe lines (text-only edits to 4); compiler installs the allocator in `main.rs` with a positive control and a peak self-test; sim 7, physics 1, `--bin prl-build` 3,135 passed / 40 ignored; renderer positive control not yet run (stopped for the measurement batch) |
| 9 | One chart walk per layer shared by accumulator init and `LayerFaceMap`; block-rect dilation, BC6H and Rg8 with no full-plane copy; `peak.rs` counts the close's real peak (F2, F6 static part). | integrating executor | 7, 8 | |
| 10 | Inert-light verdicts: new stage id (tracer epoch folded), verdict read in `LayerPartitions::load` before the remap; live-only lightmap and shadowmask keys; transitive cut groups; layer entries filed under this build's verdicts; prune and mark-used (K1–K10). | integrating executor | 9 | |
| 11 | Skip fold and fill for partitions with no visible record (F1). | integrating executor | 10 | |
| 12 | Block memo: new stage id; key on the block's folded pre-dilation plane over its rect, plus encode params and codec; dump captured before the short-circuit; layer hit marks block entries (F3, F4). | integrating executor | 9 | |
| 13 | Off-permit close: dedicated close path with the parallel encoder, at most one in flight, joined without a permit, pause-aware (F5, F6). | integrating executor | 9 | |
| 14 | Byte-budgeted window admission; key-batch width split out; lightmap gate and atlas-prep floor report instead of refusing (W1, W2). | integrating executor | 13 | |
| 15 | Area-light reach tiers: tier view on the layer-light entry; tier readers only at identity, partition key, planning, cull, walk, flood, reach geometry; tier ratio constant; traced-texel report (T1–T4). | integrating executor | 10 | |
| 16 | Phase 2 measurement (M1, M3). | delegated (measurement) | 11–15 | |
| 17 | Splits needed by the SH phase (`sh_analyze.rs` / `delta_sections.rs` seams the memo touches, `ray_record/session.rs` if it grows). Own commit. | delegated | 16 | |
| 18 | Resolve-once for patch rays; resolved form priced in the SH base gate; freed at stage end (S1). | integrating executor | 17, 8 | |
| 19 | SH ray-chunk memo: new stage id; per-pass side digests; brick entry with depth-tile candidates, spacing and neighbour validity; P28 ref filing on a hit; IP source scans (S2–S8). | integrating executor | 18 | |
| 20 | SH analysis memo; probe grid laid out once and affinity flood once per build, passed to every reader; `--sh-analyze` bypass incl. dense-delta retention; mover direct finish outside (D1). | integrating executor | 17 | |
| 21 | Direct SH section memo (D2, D3). | integrating executor | 20 | |
| 22 | Phase 3 measurement (M1). | delegated (measurement) | 19, 21 | |
| 23 | Split `partition/face_extract.rs`. Own commit. | delegated | 22 | |
| 24 | Faces per (side, pre-collapse pocket): pre-collapse pockets, extraction after the flood, consumers rewired, brush cross-section subtraction at 1e-3 in content order, one leaf per pocket; owner drops log at info; `TRACER_EPOCH` 8 in the last commit (G1–G5). | integrating executor | 23 | |
| 25 | Faces measurement (M1, M2 executor figures; a ceiling breach stops for the owner) and the cross-phase exactness heavy harness (X1–X3). | delegated (measurement) + integrating executor | 24 | |
| 26 | Preflight, review panel, fix loop, full gate; AC results. | integrating executor | 25 | |

## Follow-ups
- **Leaf crate for the allocator probe.** `alloc_probe` lives in `postretro-sim` only because the IR-eval zero-allocation proof was its first user. Physics, renderer and now the compiler, all at or below sim, dev-depend on sim to reach it, and a compiler-only cold build compiles sim and the script VM for it. Extract it into a leaf test-support crate and move every consumer (about 45 files across sim, ai, physics, renderer and the engine) in one pass, no re-export (owner rule: no compat shims). Moves the approved `unsafe impl GlobalAlloc` unchanged.
