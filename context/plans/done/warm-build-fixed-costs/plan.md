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
- Task 10: verdicts settle in `LayerPartitions::finish` (a baked partition) as well as in `load`; without it a first build into an empty cache could not hit (P4). Dark lights read and file no verdict and count as live everywhere.
- Task 10: every cached build, a no-op included, reads every non-dark partition's verdict, because a section hit marks the layer keys those verdicts build (P7). Campaign: 55 reads in 18–29 ms. Task 16 measures it on warren; the cheaper fallback stores the layer keys in the section memo entries.
- Task 10: the shadowmask layer key folds one live-light digest per transitive cut group (`CutGroups`, a union-find in `shadowmask_bake/cut_groups.rs` that the served closure also reads) in place of each cut's span partitions one hop. A served layer marks only its own eligible partitions; groups are served whole.
- Task 10: `pipeline/lightmap_stage/partitions.rs` is 626 lines; Task 11 splits it in its own commit before adding code.
- Task 11: the skip reads the partition as the consumer holds it (after the remap), since a `--no-cache` build has no stored charts or verdicts; same per-record predicate (`record_is_visible`: above zero or NaN), so every inert partition skips and the remap-dropped case is exact by the same argument. A skipped fill does not call `charts.ensure`, so the shadowmask-only pass may walk fewer layers, never more.
- Task 12: a section hit (a no-op) must mark block entries (P7), but a no-op folds no plane to key them from, so the `lightmap_section` entry lists every block's key input: `LIGHTMAP_SECTION_VERSION` 7→8, and layer-encode entries (v3, which list their blocks' inputs too) re-key once. The block key reads the fold's output, so it folds no tracer epoch or partition format; both reach it through the texels.
- Task 12: block-memo reads and writes ran inside the consumer's permit, as the layer-memo write already did. Resolved in Task 13: block-memo and layer-entry cache I/O hold no permit.
- Task 12: X2 is per new stage id. Block memos have their test; Task 10's inert verdicts have none yet, so Task 13 adds it.
- Task 13: the close runs on its own rayon pool (`close_path.rs`), not spawned on the global pool and joined at the next close as the Path put it: with one rayon thread the waiting consumer would occupy the thread the close's BC6H bands queue on. Each close phase and each BC6H band takes its own permit; the consumer drops every permit before the hand-off, and the wait is a channel receive.
- Task 13: the parallel BC6H encoder writes bands in place into one preallocated output (bytes unchanged; the SH callers share it); without it the close peak would need twice the irradiance bytes. Layers with no light also close off-permit now. The F6 readings rose by 196,608 B, exactly the weighting plane Task 12's peak window opened after; the prediction is unchanged.
- Task 14: the atlas-prep floor keeps one structural fail-fast: before cutting it fails only when ceil(minimum texels / pool_edge²) > `MAX_LIGHTMAP_BLOCKS` (existing `BlockCountOverflow`), which packing would refuse anyway; a region past the budget but under the block limit reports and cuts. No budget refusal remains in the lightmap gate or the floor; the SH, delta and mover gates are untouched.
- Task 14: the admission survey runs serially on the caller before any governed work, holding no permit (a permitted survey broke the governor-ordering tests). Per-item cost = 16 B × reached chart texels + per reached chart (slot + 192 B task) + per item (1 KiB + `stream_buffer_bytes`, i.e. 64 KiB file buffer + 4 MiB zstd coder) + the gate's in-flight lists per mover; cold and warm alike. Predicted window = max(largest, min(share, sum)); share = max(budget − other terms, 0).
- Task 14: at the default budget every item is admitted at once (e24 77/77, campaign 154/154), so predicted totals rose (campaign 1.30 → 2.49 GB, e24 1.23 → 2.57 GB) and peak RSS rose (e24 1,180 → 1,333 MiB, campaign 1,487 → 1,510 MiB). Task 16 reads the new window info line on warren and checks peak RSS, the survey's share of the gate, and busy cores. The warm-diff baseline decode is not charged per item; it is bounded by rayon threads.
- Task 15: `MapLight` cannot tell a derived reach from an override, so `AreaEmitter.reach_derived` (serde-skipped: no key, seed or digest reads it) carries the fact; the tier value stays off `MapLight` and shared helpers stay exact. Window admission is not in the Decision's tier-reader list; it prices the partition planning produces through the same `ChartReach::reached`, moves no byte, and reads the tier.
- Task 15: the derived layer prefix (section, ShadowmaskAtlas and mover-texel memos) folded the light key, colour and intensity only; with the light key now tier-based, P23 would have served a stale memo. It now folds the exact `falloff_range` (tag v2), so every map re-keys those three memos once; layer and block memos still serve. No stage version bump: a partition keyed at exact R = X is the same trace as one keyed at tier top X.
- Task 15: P23's "removing that override again misses them" holds from a cache holding only the override's build; from a cache that still holds the pre-override build, removal is a revert and hits (P18, Y2), equal to cold. The test pins both. Clarification, not a change of meaning.
- Task 15: reach-tier ratio stays √2. Traced texels against exact reach on the area-light fixtures, √2 / 2: area-light-panel 1.00 / 1.00, area-lights-demo 1.00 / 1.00, area-lights-ab-panel 1.03 / 1.10, glossy-reflections-showcase 1.07 / 1.10, glossy-reflections-test 1.30 / 1.43 (owner sees both).
- Task 17: `sh_analyze.rs` is not a seam the memo touches (the `--sh-analyze` bypass and dense-delta retention are a branch and input in `pipeline/sh_analysis_span.rs`), so it stays whole. The SH analysis span is `pipeline/sh_analysis_span.rs` (382 lines, called at `pipeline.rs:488`); Task 20 puts the memo's key and entry codec in a child module and builds the shared grid and flood in its own stage module, so `pipeline.rs` (968 lines) gains one call. The split also covered files the plan did not name: `surface_radiance/{working_set,stage,bounce}.rs`, `sh_bake.rs`, `probe_light_memo.rs`. Owners: Task 18 `ray_record/{session,items,price}.rs` and `working_set.rs` `project`; Task 19 `bounce/recorded.rs`, `items.rs`, `probe_gather.rs`, `sh_bake/{gather,depth_tiles}.rs` plus a new chunk-memo module; Task 20 `pipeline/sh_analysis_span.rs`, `delta_sections.rs`, `pipeline.rs`; Task 21 `direct_sh_bake/volume.rs`, `probe_light_memo/blocks.rs`.
- Task 18: the resolved form's "triangle" is the triangle's index-buffer offset in this build's geometry (`u32`), not the 32 B stable id, which would break ~8 B/ray; the offset names the stable id through `GeometryResult::triangle_id`. Later passes no longer read chunks back from disk, so `later_traced` fires only on the empty-slot path. `--no-cache` builds hold no records and still trace each later bounce (the Decision covers recorded rays); the gate prices the term either way, so the bound is the same cold and warm. The per-worker patch `Option<Hit>` buffer left `session_bytes` with its allocation.
- Task 24: `extract_faces(tree, brushes)` stays as the one-tier entry (every node a tier node, each leaf its own pocket, nothing exterior) for the partition unit fixtures; the pipeline calls `extract_pocket_faces`. The exterior flood moved into `partition_with_occluders` and lives on `OccluderPartition` (`full_exterior`, `full_tree_portal_count`); `PartitionedWorld` is gone. Area-light exposure needed `exterior_sides` to tell "culled as exterior" from "no `_e` face" once exterior pieces emit no face. A piece's pocket is the largest fronting area in a classification walk below its tier leaf, which never cuts the piece. The premise (each pre-collapse pocket inside one post-collapse cell) holds because collapse only un-tiers nodes. `build_pipeline.md` §Compiler pipeline step 3 text waits for the promotion-docs pass.
- Review round 1 (Task 26) fixes:
  - Shadowmask cut-group keys fold every member's live lights' colour, intensity and exact reach (`SHADOWMASK_LAYER_VERSION` 3), so an edit and its revert can never serve a group from two builds; the chained-layers test now expects all three to miss on a live light's re-tint. Inert verdicts count only when the partition entry is present (`StageCache::mark_used_if_present`, the Decision's "evicted counts as live"); a verdict/records disagreement logs at warn. New tests in `pipeline/lightmap_stage/tests/inert_cache_history_tests.rs`.
  - `assemble_layer` reserves the incoming record count, so the assembled partition never holds a doubling transient and the 16 B/texel charge matches; `a_dense_lone_partition_peaks_within_its_texel_charge_on_every_path` runs alone in its process.
  - The ray-chunk key folds `SH_BASE_VOLUME_STAGE_VERSION`, so a gather-code bump re-keys chunks too.
  - The fused lighting path takes `&GeometryResult`; geometry digests are `LazyGeometryDigests` borrowing their state until the last reader, taken inside the first reader's row. New top-level rows Watertightness and Stamp & Volume Encode; the cell draw index sits in BVH Build, the runtime pool gate in Lightmap Bake, the provisional id 57 in Mover Pose Light. The stamped digest is taken only when the reflection-probe key reads it. `mover_world_key` folds a `stable_faces` component of the pre-atlas digests (one pass, counted), so no geometry state is hashed twice.
  - Edit-then-revert proofs reach `sh_ray_chunk`, `lightmap_block` and `lightmap_inert_verdict` (`digest/revert_tests.rs`); version pins cover the new and bumped stages. The ignored cache-contents gate (`coloured_bounce_cache`) was stale on main since about 11-29 (cache subdirectories, the placement memo, summary-line entry kinds) and is repaired.
  - The close path closes serially on the consumer when its pool cannot be built. The reflection-probe key builds its traced scene once. Telemetry `bake_summary` sub-rows group under their parent in `tools/telemetry_reduce.py`.
  - Left as is: `fold_copy`'s `PartialEq` (an exact digest comparison digested the section a second time; the copy is always a clone, so ±0 and NaN cannot differ); the probe-brick key's tile-cap fold (safe over-keying); `cache.rs`'s `#[allow(dead_code)]` (both targets compile the file; only the binary reads those items); the warm-diff baseline decode outside the predicted peak (stated in `build_pipeline.md`).
- Watertightness diagnostic (owner request, 2026-12-05: fix false positives so real problems show): `partition/manifold.rs` now links edges that stay within the coverage proof's weld (100 µm) along their overlap, instead of a quantized line key whose direction quantum split coincident edges with f32 corner noise. Info-level only; no PRL bytes, keys or epoch change. Odd spans: hallway 372 → 0, campaign-test 6 → 0, movement-feel 172 → 34 (17 dome seams where authored plane points disagree by 41–290 µm: real sub-τ mismatches, not dropped faces), occlusion-test 0. `coverage_proof_and_parity_both_find_a_far_crack` replaces the test that pinned the old quantum hiding a 0.54 mm crack.
- Merge before landing (owner, 2026-12-06): `claude/E17-client-mover-clock-alignment` (156fad5be, carrying E10) merged at f0117ecc9. Its EnvironmentVolumes v3 fields joined the streaming writer and the split-out stamp stage. Mover goldens recaptured at d3d9280a9: a section A/B against 0a0c0235c moved id 52 alone on every fixture, fidelity and worker count. Gate: fmt, clippy, `cargo test` (19,297 passed), release check, crate graph and the reducer tests pass; `telemetry_run`'s two windowed tests cannot run with the screen locked.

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

**Total, baseline (cca34a6df) → phase 1 (ccde5d7ea) → phase 2 (17d40972e): cold / no-op / one-light / one-brush**

| map | cold | no-op | light | brush |
|---|---|---|---|---|
| e24-environment-test | 22.97 → 21.33 → 17.23 | 1.16 → 1.05 → 1.12 | 13.41 → 12.29 → 5.96 | 17.67 → 16.43 → 11.34 |
| campaign-test | 49.00 → 48.30 → 38.08 | 5.01 → 4.34 → 4.49 | 30.30 → 29.43 → 25.20 | 34.44 → 33.30 → 27.82 |
| stress-street | 136.16 → 135.47 → 96.40 | 9.74 → 9.55 → 10.20 | 33.56 → 33.50 → 27.60 | 40.13 → 39.78 → 32.58 |
| stress-warren-crates | 364.52 → 361.78 → 161.46 | 14.55 → 14.33 → 15.31 | 96.38 → 95.72 → 58.32 | 180.30 → 178.94 → 82.73 |
| release: e24 | 15.58 → 16.79 → 13.12 | 0.89 → 0.84 → 0.88 | 8.02 → 7.87 → 4.17 | 11.50 → 11.78 → 8.34 |
| release: campaign-test | 35.41 → 35.36 → 29.11 | 3.48 → 3.35 → 3.30 | 21.06 → 21.17 → 19.02 | 24.57 → 24.61 → 21.51 |
| release: stress-street | 109.24 → 108.95 → 78.62 | 7.24 → 6.85 → 6.74 | 23.27 → 22.56 → 19.26 | 29.39 → 28.89 → 22.87 |
| release: stress-warren-crates | 248.54 → 246.56 → 123.85 | 11.29 → 11.19 → 11.62 | 64.67 → 63.88 → 43.16 | 118.11 → 116.85 → 59.68 |

- Phase 2 against its targets: Lightmap Bake + ShadowmaskAtlas, phase 1 → phase 2, dev:

  | map | cold | light | brush |
  |---|---|---|---|
  | e24 | 17.66 → 13.49 | 9.58 → 3.12 | 13.37 → 8.11 |
  | campaign-test | 17.87 → 6.10 | 7.27 → 1.86 | 9.20 → 2.78 |
  | stress-street | 96.05 → 55.56 | 9.66 → 2.54 | 15.32 → 6.45 |
  | stress-warren-crates | 275.64 → 70.81 | 42.78 → 2.20 | 122.85 → 23.24 |

  The rest of each build is unchanged within noise; SH Bake is phase 3's.
- Exactness: dev, all four maps, 24 of 24 warm/no-cache, no-op/cold and dump/timed `cmp` identical.
- Residuals: telemetry residuals over all 52 phase 2 dev and release builds are 12.7–58.5 ms, within the 64 ms bound.
- Single runs. The batch was paused for the owner during stress-street, which was rerun whole. e24, campaign-test and warren started at load 8.3, decaying from the pilot; phase 1 started at 2.4. stress-street, release and M3 started at load 2.6–2.9.
- Layers missed vs changed, baseline → phase 2, dev; "changed" = chart records differ from the base dump. Lightmap and shadowmask each show missed / changed:

  | map | light edit: lightmap | light edit: shadowmask | brush edit: lightmap | brush edit: shadowmask |
  |---|---|---|---|---|
  | e24-environment-test | 7 / 5 → 5 / 5 | 7 / 0 → 5 / 0 | 7 / 1 → 7 / 1 | 7 / 1 → 7 / 1 |
  | campaign-test | 7 of 14 / 5 → 5 of 14 / 5 | 7 / 1 → 5 / 1 | 8 of 14 / 2 → 8 of 14 / 2 | 8 / 2 → 8 / 2 |
  | stress-street | 9 of 44 / 8 → 8 of 44 / 8 | 9 / 0 → 8 / 0 | 9 of 44 / 1 → 9 of 44 / 1 | 9 / 1 → 9 / 1 |
  | stress-warren-crates | 40 of 202 / 3 → 3 of 202 / 3 | 40 / 0 → 3 / 0 | 106 of 202 / 2 → 106 of 202 / 2 | 106 / 2 → 106 / 2 |

  A light edit now misses exactly the changed lightmap layers on every map. A brush edit still misses the same layers; the block memo carries it instead (below).
- Lightmap blocks hit / probed, dev:

  | map | cold | light | brush |
  |---|---|---|---|
  | e24 | 0 / 48 | 37 / 44 | 47 / 48 |
  | campaign-test | 0 / 73 | 22 / 30 | 44 / 46 |
  | stress-street | 160 / 1,148 | 245 / 305 | 328 / 337 |
  | stress-warren-crates | 73 / 675 | 0 / 5 | 381 / 383 |

  Cold hits are identical blocks keyed once. Block keying, serial: warren cold 5.3 s and brush 2.5 s; street cold 1.2 s; e24 and campaign-test 0.1–0.3 s.
- Inert-verdict probe (Task 10), dev, partitions read, then inert / live, then time:

  | map | no-op | light edit | brush edit |
  |---|---|---|---|
  | e24 | 62, 20 / 42, 12.7 ms | 33.5 ms | 23 read, 11.4 ms |
  | campaign-test | 55, 14 / 41, 29.6 ms | 30.0 ms | 21 read, 11.3 ms |
  | stress-street | 264, 66 / 198, 80.7 ms | 64.9 ms | 246 read, 62.2 ms |
  | stress-warren-crates | 1,407, 1,257 / 150, 318.8 ms | 290.3 ms | 981 read, 211.8 ms |

  Release warren no-op: 279 ms. The no-op's Lightmap Bake row rose by about the probe: warren 0.08 → 0.41 s dev and 0.07 → 0.36 s release; street 0.06 → 0.16 s.
- Window gate (Task 14): the gate span (Lightmap Bake begin to the gate's log line, telemetry; the survey is not timed alone) is 0–2 ms on every M1 build, 2 ms on crates M3 and 18 ms on hallway (211,960 items). The survey's cost is negligible.
- M3, cold dev, baseline → phase 2:

  | map | Lightmap Bake | busy cores (LB window) | busy cores (whole build) | Total | peak RSS |
  |---|---|---|---|---|---|
  | stress-warren-crates | 247.5 → 55.0 s | 2.08 → 12.98 | 4.15 → 11.03 | 366.3 → 162.9 s | 3,036 → 4,636 MiB |
  | stress-warren-hallway-inspection | 862.1 → 347.1 s | 4.00 → 14.55 | 8.91 → 12.21 | 2,513.6 → 2,026.9 s | 8,570 → 8,835 MiB |

  Peak resident partition bytes are now observable:

  | map | admitted at once | charged | share | peak resident partition bytes |
  |---|---|---|---|---|
  | crates | 2,031 of 6,868 | 14,212 MiB | 14,212 MiB | 1,160 MiB |
  | hallway | 2,581 of 211,960 | 13,166 MiB | 13,166 MiB | 419 MiB |

  On both maps the predicted stage total equals the 16 GiB budget. Hallway's SH Bake 1,503 → 1,555 s is untouched by phase 2.
- Peak RSS, phase 1 → phase 2, MiB:

  | map | cold | no-op | light | brush |
  |---|---|---|---|---|
  | dev: e24 | 933 → 1,402 | 271 → 285 | 822 → 1,146 | 896 → 1,267 |
  | dev: campaign-test | 1,507 → 1,874 | 808 → 829 | 1,129 → 1,214 | 1,462 → 1,653 |
  | dev: stress-street | 1,562 → 2,101 | 1,098 → 1,075 | 1,528 → 1,594 | 1,544 → 1,562 |
  | dev: stress-warren-crates | 3,028 → 4,873 | 2,279 → 2,214 | 2,502 → 2,636 | 2,604 → 4,220 |

  Release follows dev: warren cold 3,026 → 4,748 and brush 2,662 → 4,103.
- **Ceilings, phase 2 dev** (measured Total + 25%; bind phase 3):

  | map | cold | no-op | light | brush |
  |---|---|---|---|---|
  | e24 | 21.5 | 1.40 | 7.45 | 14.2 |
  | campaign-test | 47.6 | 5.61 | 31.5 | 34.8 |
  | stress-street | 120.5 | 12.8 | 34.5 | 40.7 |
  | stress-warren-crates | 201.8 | 19.1 | 72.9 | 103.4 |

  No phase 2 build crossed a phase 1 ceiling.
- Adjacent-game showcase (`measurements/showcase-ext-dev.md`): real content, ~640 lights, fog, reflection and fluid volumes. Run through `EXTRA_MAPS_CONF`; its paths and edits live outside the repository. The baseline column ran in Task 22; phase 3 figures are in the phase 3 block below.
  - Total, dev, phase 1 → phase 2:

    | | cold | no-op | light | brush |
    |---|---|---|---|---|
    | Total | 368.57 → 350.89 | 73.44 → 76.79 | 149.42 → 148.16 | 251.57 → 225.83 |
    | Lightmap Bake + ShadowmaskAtlas | 95.38 → 75.06 | 0.47 → 1.06 | 6.56 → 3.19 | 46.45 → 17.54 |

  - Exactness: 6 of 6 `cmp` identical for each label.
  - Peak RSS: about 11.8 GB cold in both phases.
  - The no-op is dominated by phase 3's targets: Parsing ~22 s, Direct SH ~15 s and SH Analysis ~12 s.
  - Phase 2 ceilings, the first for this map: 438.6 / 96.0 / 185.2 / 282.3 s.
- Notes:
  - **No-op rose against phase 1:** dev e24 +6.7%, campaign-test +3.5%, stress-street +6.8%, warren +6.8%; release e24 +4.8%, warren +3.8%; showcase +4.6%.
    - Attributable: the inert-verdict probe every cached build pays (Task 10), up to 0.33 s on warren and 0.54 s on the showcase.
    - The remainder sits in rows phase 2 did not touch: SH Analysis, Direct SH Bake, Atlas Preparation and SH Gates, +3–10% each. Read it as run noise or machine state, consistent with the next note.
    - The plan's cheaper fallback (layer keys stored in the section memo entries) would remove the probe from the no-op.
  - **SH Bake rose 3–6% on every map and build kind** (warren cold 71.1 → 75.2 s, hallway 1,503 → 1,555 s), though phase 2 left it unchanged. Single runs at a higher start load; recheck in phase 3's measurement before reading it as a regression.
  - **Task 14 RSS growth.** At the default budget the window fills its whole share on warren and hallway, admitting 2,031 and 2,581 items at once against 8 before. The stage's predicted total is then exactly the budget.
    - Peak RSS rose 61–62% on warren cold and brush (+1.8 GB), 24–50% on the smaller maps' cold builds, and 3% on hallway, whose peak sits in the SH stages.
    - Charged bytes run 12–31× the observed resident partition bytes: 5–7 MiB charged per item, mostly the per-item stream buffer and zstd coder.
    - Reported, not tuned. Admission is byte-safe by construction, but with this charge model the share governs, not memory pressure.
  - **The brush edit still misses whole layers** (e24 7 of 7 for 1 changed; warren 106 of 202 for 2). Phase 2's block memo turns those misses into block hits (warren 381 of 383), so the layer-miss count is no longer the cost driver for brush edits.
  - **Block keying is serial** and reaches 5.3 s on warren cold and 2.5 s on the warren brush edit. That is 7.5% and 11% of the respective Lightmap Bake + ShadowmaskAtlas time (70.8 and 23.2 s).
  - **No measurement map has an area light** (Task 15); its tier is unmeasured here.

**Total, baseline (cca34a6df) → phase 1 (ccde5d7ea) → phase 2 (17d40972e) → phase 3 (fb7e19813): cold / no-op / one-light / one-brush**

| map | cold | no-op | light | brush |
|---|---|---|---|---|
| e24-environment-test | 22.97 → 21.33 → 17.23 → 17.11 | 1.16 → 1.05 → 1.12 → 0.87 | 13.41 → 12.29 → 5.96 → 5.94 | 17.67 → 16.43 → 11.34 → 11.12 |
| campaign-test | 49.00 → 48.30 → 38.08 → 37.37 | 5.01 → 4.34 → 4.49 → 3.19 | 30.30 → 29.43 → 25.20 → 24.79 | 34.44 → 33.30 → 27.82 → 27.11 |
| stress-street | 136.16 → 135.47 → 96.40 → 93.44 | 9.74 → 9.55 → 10.20 → 7.17 | 33.56 → 33.50 → 27.60 → 27.81 | 40.13 → 39.78 → 32.58 → 31.94 |
| stress-warren-crates | 364.52 → 361.78 → 161.46 → 165.32 | 14.55 → 14.33 → 15.31 → 10.95 | 96.38 → 95.72 → 58.32 → 28.14 | 180.30 → 178.94 → 82.73 → 62.45 |
| adjacent-game showcase | 382.89 → 368.57 → 350.89 → 360.93 | 77.01 → 73.44 → 76.79 → 54.93 | 152.99 → 149.42 → 148.16 → 141.30 | 255.87 → 251.57 → 225.83 → 206.40 |
| release: e24 | 15.58 → 16.79 → 13.12 → 13.06 | 0.89 → 0.84 → 0.88 → 0.78 | 8.02 → 7.87 → 4.17 → 4.34 | 11.50 → 11.78 → 8.34 → 7.95 |
| release: campaign-test | 35.41 → 35.36 → 29.11 → 28.83 | 3.48 → 3.35 → 3.30 → 2.55 | 21.06 → 21.17 → 19.02 → 18.53 | 24.57 → 24.61 → 21.51 → 21.07 |
| release: stress-street | 109.24 → 108.95 → 78.62 → 78.80 | 7.24 → 6.85 → 6.74 → 5.49 | 23.27 → 22.56 → 19.26 → 20.22 | 29.39 → 28.89 → 22.87 → 23.63 |
| release: stress-warren-crates | 248.54 → 246.56 → 123.85 → 127.23 | 11.29 → 11.19 → 11.62 → 9.41 | 64.67 → 63.88 → 43.16 → 21.39 | 118.11 → 116.85 → 59.68 → 44.93 |

The showcase is dev only. Its baseline run (deferred from Task 16) ran in this window.

- **Exactness:** 24 of 24 `cmp` identical (dev, four maps); release 4 of 4 no-op = cold; showcase 6 of 6 for each of baseline, phase 1, phase 2 and phase 3. No build crossed a phase 2 ceiling.
- **No-op floor (phase 3's target), dev, phase 2 → phase 3:**

  | map | no-op Total | SH Analysis | Direct SH Bake |
  |---|---|---|---|
  | e24 | 1.12 → 0.87 (−22%) | 0.34 → 0.09 | 0.07 → 0.03 |
  | campaign-test | 4.49 → 3.19 (−29%) | 0.72 → 0.23 | 0.74 → 0.18 |
  | stress-street | 10.20 → 7.17 (−30%) | 2.10 → 0.41 | 0.81 → 0.19 |
  | warren | 15.31 → 10.95 (−28%) | 4.59 → 0.79 | 2.25 → 0.54 |
  | showcase | 76.79 → 54.93 (−28%) | 12.32 → 2.72 | 14.58 → 4.05 |

  - Release no-ops fell 11–23%.
  - What remains:

    | map | no-op Total | largest rows |
    |---|---|---|
    | warren | 10.95 s | SH Bake 3.72 (the volume hit), SH Gates 1.70, Packing 0.89, SH Analysis 0.79, Cache Open 0.74 |
    | stress-street | 7.17 s | Packing 1.47, Atlas Preparation 1.25, SH Bake 0.92 |
    | showcase | 54.9 s | Parsing ~22 s |

- **SH Analysis and Direct SH Bake on a miss** (cold, light and brush; every edit misses both):
  - SH Analysis rises 20–46% dev and 27–64% release: warren +0.9–1.1 s, street +0.6 s, campaign +0.35 s, showcase +5.4 s.
  - Direct SH rises 2–43%: warren +0.25 s, showcase +1.6–2.1 s.
  - The cost is the entries' encode and write. Entry sizes (cold, from the cache inventory, matched to stage spans by write time), raw / stored:

    | map | SH Analysis | Direct SH section | SH Bake writes |
    |---|---|---|---|
    | e24 | 16 / 5 MiB | 10 / 2 MiB | 3,636 entries, 39 / 22 MiB |
    | campaign | 43 / 11 MiB | 119 / 3 MiB | 8,962 entries, 70 / 44 MiB |
    | street | 102 / 28 MiB | 124 / 5 MiB | 23,680 entries, 191 / 146 MiB |
    | warren | 104 / 29 MiB | 341 / 14 MiB | 106,626 entries, 507 / 379 MiB |

- **Ray-chunk memo (Task 19): hit / missed per pass, later bounces 1–4 and the probe gather; phase 3 dev**

  | map | edit | LB1 | LB2 | LB3 | LB4 | gather | patch rays served (of them re-evaluated later) / re-evaluated / total | key CPU (summed) | face sources (wall) | SH Bake p2 → p3 |
  |---|---|---|---|---|---|---|---|---|---|---|
  | e24 | light | 235/273 | 2/506 | 0/508 | 0/508 | 0/529 | 1.12 M (1.12 M) / 1.97 M / 3.09 M | 0.66 s | 19 ms | 1.37 → 1.33 |
  | e24 | brush | 370/138 | 191/317 | 1/507 | 0/508 | 0/529 | 0 / 3.01 M / 3.09 M | 0.69 s | 19 ms | 1.51 → 1.37 |
  | campaign | light | 747/475 | 409/813 | 235/987 | 37/1185 | 60/1324 | 4.44 M (4.25 M) / 2.28 M / 6.71 M | 1.72 s | 49 ms | 19.15 → 18.49 |
  | campaign | brush | 863/359 | 406/816 | 302/920 | 121/1101 | 135/1249 | 0 / 6.69 M / 6.71 M | 1.73 s | 44 ms | 19.05 → 18.02 |
  | street | light | 1641/1338 | 144/2835 | 0/2979 | 0/2979 | 0/4367 | 10.99 M (10.99 M) / 8.89 M / 19.89 M | 10.4 s | 44 ms | 14.49 → 14.21 |
  | street | brush | 2244/735 | 223/2756 | 0/2979 | 0/2979 | 0/4367 | 0 / 19.88 M / 19.89 M | 10.3 s | 48 ms | 15.09 → 14.51 |
  | warren | light | 14341/307 | 14341/307 | 14341/307 | 14341/307 | 16444/210 | 78.04 M (0) / 1.73 M / 79.77 M | 17.0 s | 107 ms | **43.98 → 12.09** |
  | warren | brush | 14346/302 | 14181/467 | 13209/1439 | 11228/3420 | 12883/3771 | 0 / 79.46 M / 79.77 M | 20.8 s | 115 ms | **45.45 → 23.30** |
  | showcase | light | 11198/2760 | 8097/5861 | 7239/6719 | 4806/9152 | 7476/15368 | 61.7 M (36.5 M) / – / – | – | – | **71.77 → 57.53** |
  | showcase | brush | 13374/584 | 12873/1085 | 11794/2164 | 9718/4240 | 14646/8198 | – | – | – | **78.18 → 53.28** |
  | cold, all maps | | all miss | | | | | entries written: e24 2,561; campaign 6,272; street 16,283; warren 75,246; showcase 78,676 | key CPU warren 22.3 s, showcase 60.8 s | | e24 −0.5%, campaign −1.4%, street +0.8%, warren +2.9%, showcase +4.6% |

  - **Pays where an edit's radiance stays local:**
    - warren light −72% dev, −70% release (a whole-pass hit rate of 98%);
    - warren brush −49%;
    - showcase light −20%, brush −32%.
  - **Doesn't pay where radiance spreads** (Task 19's finding holds):
    - campaign −3 to −5%;
    - e24 and street within ±4% on light edits; on e24 and street, LB3 onward miss everything.
  - **Cold builds pay for the keys and writes:** warren +2.9% dev (+4.1% release), showcase +4.6%.
  - **No-op:** the volume hit costs SH Bake +0.1–0.7 s; warren 3.04 → 3.72 s, likely marking the ~75k chunk entries the v9 volume lists.
- **The phase 2 SH Bake +3–6% question.** SH Bake, dev, phase 1 → phase 2 → phase 3:

  | map | cold | light | brush |
  |---|---|---|---|
  | campaign-test | 20.27 → 20.72 → 20.42 | 18.13 → 19.15 → 18.49 | 18.21 → 19.05 → 18.02 |
  | stress-street | 22.38 → 22.94 → 23.12 | 13.77 → 14.49 → 14.21 | 13.92 → 15.09 → 14.51 |
  | warren | 71.08 → 75.19 → 77.38 | 41.34 → 43.98 → 12.09 | 42.61 → 45.45 → 23.30 |

  - On campaign and e24, phase 3 is back within ~2% of phase 1.
  - On street and warren cold, the rise persists: +3% and +9% against phase 1. Release follows: warren cold 56.79 → 60.63 → 63.11.
  - Phase 2 did not touch SH code. An interleaved A/B settles it: warren cold through `measure.sh --m3`, fresh cache, phase 1 → 2 → 3 binaries, two rounds.

    | binary | SH Bake round 1 | round 2 | Total round 1 | round 2 |
    |---|---|---|---|---|
    | phase 1 | 72.44 s | 73.32 s | 366.6 s | 368.4 s |
    | phase 2 | 73.26 s | 74.14 s | 160.3 s | 160.2 s |
    | phase 3 | 76.55 s | 76.57 s | 163.8 s | 164.1 s |

    - Phase 2 adds +1.1%, within the ~1% spread between repeat runs of one binary, so the earlier +5.8% was single-run noise.
    - Phase 3's +3.9% on cold is real: the chunk memo's key CPU (22 s summed) and its 75k entry writes.
    - SH Analysis on a miss: 4.5 → 5.5 s, repeatable.
- **Peak RSS, phase 2 → phase 3:**
  - dev four maps: within ±8% on every build kind; warren cold 4,873 → 4,810 MiB, brush 4,220 → 4,318 MiB;
  - showcase: cold 11,827 → 11,564, no-op 8,720 → 6,847, light 9,503 → 9,394, brush 10,272 → 10,487.
  - The Direct SH section's double hold shows only on Direct SH Bake's sampled peak: warren cold 2,799 MiB, against 1,942 MiB in SH Bake. The process peak stays in the lightmap stage.
  - Hallway: 8,835 → 8,364 MiB. Its sampled peak, 7,704 MiB, sits in Direct SH Bake, which writes a 1,024 MiB-raw (79 MiB stored) section entry. SH Bake peaks at 3,399 MiB and Lightmap Bake at 6,693 MiB.
- **SH gates, predicted vs sampled RSS inside SH Bake (dev):**

  | map, build | SH base predicted | delta predicted | RSS rise over SH Bake | Direct SH Bake peak |
  |---|---|---|---|---|
  | warren cold | 1,723 MiB | 1,596 MiB | 1,821 MiB (120 → 1,942) | 2,799 MiB |
  | warren brush | 1,723 MiB | 1,596 MiB | 1,737 MiB | 2,584 MiB |
  | street cold | 661 MiB | 320 MiB | 636 MiB | 816 MiB |
  | campaign cold | 1,465 MiB | 753 MiB | 468 MiB | 641 MiB |

  - Process RSS isn't the gate's live-byte measure (allocator retention, other stages' residents), so warren's rise 6% over the base prediction is a flag, not a breach. Its own-process peak tests remain the proof.
  - Every gate admits at the default budget, hallway included. Hallway's SH base gate predicts 10,322 MiB and its delta gate 7,189 MiB, against 3,399 MiB sampled inside SH Bake: Task 19's pricing is conservative there, not tight.
- **Residuals (telemetry):**
  - phase 3 release: 16 builds, 13.3–45.0 ms.
  - phase 3 dev: 36 builds, 12.8–58 ms except stress-street cold at 111.0 ms (phase 2: 46.8 ms). Its unrowed time sits in the gap that SH Analysis spans, which phase 3 lengthened.
  - The showcase runs 87–133 ms in phase 3 and 115–150 ms in phases 1–2: over the 64 ms bound since the bound was set on the four maps.
- **Ceilings, phase 3 dev** (measured Total + 25%; bind phase 4):

  | map | cold | no-op | light | brush |
  |---|---|---|---|---|
  | e24 | 21.4 | 1.09 | 7.43 | 13.9 |
  | campaign-test | 46.7 | 3.99 | 31.0 | 33.9 |
  | stress-street | 116.8 | 8.96 | 34.8 | 39.9 |
  | stress-warren-crates | 206.7 | 13.7 | 35.2 | 78.1 |
  | adjacent-game showcase | 451.2 | 68.7 | 176.6 | 258.0 |

- **M3, hallway, cold dev** (one run; baseline → phase 2 → phase 3):

  | | baseline | phase 2 | phase 3 |
  |---|---|---|---|
  | Lightmap Bake | 862.1 s | 347.1 s | 340.6 s |
  | busy cores (LB window) | 4.00 | 14.55 | 14.73 |
  | whole-build busy cores | 8.91 | 12.21 | 12.11 |
  | Total | 2,513.6 s | 2,026.9 s | 2,004.2 s |
  | peak RSS | 8,570 MiB | 8,835 MiB | 8,364 MiB |
  | peak resident partition bytes | not observable | 419 MiB | 424 MiB |

  - SH Bake 1,555 → 1,540 s; SH Analysis on a miss 11.0 → 16.1 s; Direct SH 13.5 → 13.2 s; Probe Grid 0.40 s.
  - Cold entry writes: SH Bake 167,269 entries (2,300 MiB raw, 1,695 MiB stored), SH Analysis 608 / 191 MiB, Direct SH section 1,024 / 79 MiB.
- **Notes:**
  - **The chunk memo is the owner's call** (Follow-ups, Task 19).
    - It pays big on warren (light edit −52% Total, from 58.3 to 28.1 s) and on the showcase (brush −9% Total, SH Bake −32%).
    - It doesn't pay on campaign, e24 or street light edits, and it costs 1–5% of cold SH Bake on large maps.
    - Option (b), memo only the first later bounce and the gather, would lose most of warren's and the showcase's win: their later bounces hit too.
  - **Every edit misses SH Analysis and Direct SH**, so the memo's encode and write cost lands on each warm build: about 1.2 s on warren, about 7 s on the showcase.
    - Task 20's raw-codec or off-thread write option would address it.
    - The no-op saving is far larger: warren 5.5 s, showcase about 20 s.
  - **The phase 2 SH Bake +3–6% question is resolved:** the interleaved A/B shows phase 2 at +1.1%, within noise. Phase 3's cold SH Bake +3.9% is real (chunk-memo keys and writes).
  - **Release light Totals rose on e24 and street** (+4–5%, single runs): SH Analysis +0.1–0.7 s, plus SH Bake +0.4 s on street.
  - **The remaining no-op floor sits outside phase 3:**
    - SH Bake's volume-hit path, which now marks chunk entries;
    - SH Gates (warren 1.7 s);
    - Packing;
    - Cache Open;
    - Parsing (showcase 22 s).
  - **Hardware note:** batches started at 1-minute load 2.1–2.9, decaying from the previous label's own run. Other sessions' heavy work stopped two showcase labels; each was rerun whole on a quiet machine.

**Total, baseline (cca34a6df) → phase 1 (ccde5d7ea) → phase 2 (17d40972e) → phase 3 (fb7e19813) → phase 4 (4fd125b32): cold / no-op / one-light / one-brush (final figures)**

| map | cold | no-op | light | brush |
|---|---|---|---|---|
| e24-environment-test | 22.97 → 21.33 → 17.23 → 17.11 → 17.86 | 1.16 → 1.05 → 1.12 → 0.87 → 0.84 | 13.41 → 12.29 → 5.96 → 5.94 → 5.56 | 17.67 → 16.43 → 11.34 → 11.12 → 8.73 |
| campaign-test | 49.00 → 48.30 → 38.08 → 37.37 → 38.90 | 5.01 → 4.34 → 4.49 → 3.19 → 3.20 | 30.30 → 29.43 → 25.20 → 24.79 → 25.36 | 34.44 → 33.30 → 27.82 → 27.11 → 28.12 |
| stress-street | 136.16 → 135.47 → 96.40 → 93.44 → 97.33 | 9.74 → 9.55 → 10.20 → 7.17 → 6.49 | 33.56 → 33.50 → 27.60 → 27.81 → 26.43 | 40.13 → 39.78 → 32.58 → 31.94 → 31.21 |
| stress-warren-crates | 364.52 → 361.78 → 161.46 → 165.32 → 168.69 | 14.55 → 14.33 → 15.31 → 10.95 → 10.80 | 96.38 → 95.72 → 58.32 → 28.14 → 28.62 | 180.30 → 178.94 → 82.73 → 62.45 → 67.53 |
| adjacent-game showcase | 382.89 → 368.57 → 350.89 → 360.93 → 362.26 | 77.01 → 73.44 → 76.79 → 54.93 → 53.16 | 152.99 → 149.42 → 148.16 → 141.30 → 141.65 | 255.87 → 251.57 → 225.83 → 206.40 → 206.15 |
| release: e24 | 15.58 → 16.79 → 13.12 → 13.06 → 14.10 | 0.89 → 0.84 → 0.88 → 0.78 → 0.70 | 8.02 → 7.87 → 4.17 → 4.34 → 4.11 | 11.50 → 11.78 → 8.34 → 7.95 → 6.15 |
| release: campaign-test | 35.41 → 35.36 → 29.11 → 28.83 → 28.94 | 3.48 → 3.35 → 3.30 → 2.55 → 2.75 | 21.06 → 21.17 → 19.02 → 18.53 → 19.02 | 24.57 → 24.61 → 21.51 → 21.07 → 21.89 |
| release: stress-street | 109.24 → 108.95 → 78.62 → 78.80 → 79.46 | 7.24 → 6.85 → 6.74 → 5.49 → 5.18 | 23.27 → 22.56 → 19.26 → 20.22 → 19.70 | 29.39 → 28.89 → 22.87 → 23.63 → 23.71 |
| release: stress-warren-crates | 248.54 → 246.56 → 123.85 → 127.23 → 126.99 | 11.29 → 11.19 → 11.62 → 9.41 → 9.53 | 64.67 → 63.88 → 43.16 → 21.39 → 21.80 | 118.11 → 116.85 → 59.68 → 44.93 → 49.72 |

The showcase is dev only. Every figure is one run.

- **Exactness:**
  - Dev: 24 of 24 `cmp` identical across the four maps.
  - Release: 4 of 4 no-op = cold.
  - Showcase: 6 of 6.
- **Ceilings:** no phase 4 build crossed a phase 3 ceiling. The closest builds:
  - warren dev brush at 67.53 s against 78.1 s;
  - e24 dev cold at 17.86 s against 21.4 s.

  Phase 4 is the last phase, so no new ceilings are set.

- **M2, face re-bake impact, phase 3 → phase 4** (dev). Faces, geometry, probes and working set come from `--verbose` cold builds into an empty cache; edits come from the M1 builds. Details: `measurements/faces-impact.md`.

  | map | faces extracted | faces drawn | oversize cuts | odd spans | coplanar conflicts | ownership drops | SH valid probes | process peak RSS (MiB) |
  |---|---|---|---|---|---|---|---|---|
  | e24 | 497 → 379 | 428 → 379 | 0 → 0 | 0 → 0 | 0 → 0 | 0 → 0 | 23,318 → 23,318 | 1,397 → 1,377 |
  | campaign-test | 1,352 → 772 | 929 → 772 | 0 → 0 | 13 → 6 | 2 → 0 | 0 → 0 | 62,079 → 62,079 | 1,864 → 1,877 |
  | stress-street | 9,373 → 8,493 | 9,256 → 8,493 | 0 → 0 | 6 → 2 | 0 → 0 | 5 → 5 | 239,802 → 239,802 | 2,133 → 2,124 |
  | stress-warren-crates | 7,000 → 5,333 | 6,446 → 5,333 | 0 → 0 | 0 → 0 | 0 → 0 | 0 → 0 | 651,645 → 651,645 | 4,850 → 4,824 |
  | hallway | 13,165 → 10,457 | 12,015 → 10,457 | 0 → 0 | **28 → 372** | 324 → 283 | 0 → 0 | 954,575 → 954,575 | 8,364 → 8,763 |
  | adjacent-game showcase | 33,077 → 20,109 | 24,657 → 20,109 | 0 → 0 | 1,028 → 691 | 1 → 1 | 0 → 0 | 1,125,089 → 1,125,089 | 11,600 → 11,605 |

  - **No map has an oversize face**, so no shadowmask layer re-baked through a shared cut face on any light or brush edit (0 cut-group re-bakes, from the debug lines).
  - **Derived probes:** compared at grid level. Grid, valid, invalid and mean/max depth are identical everywhere. A per-probe diff was not built, so equal swaps would not show.
  - **Working set:**
    - the lightmap stage's predicted peak rises at most 68 MiB;
    - sampled RSS in Lightmap Bake moves −3% to +1%;
    - lightmap texels fall 0.3–2.5%, with blocks unchanged.
  - **Light edits miss fewer layers:**

    | map | lightmap layers missed |
    |---|---|
    | e24 | 5 → 4 of 7 |
    | campaign | 5 of 14 → 3 of 15 |
    | street | 8 → 6 of 44 |
    | warren | 3 of 202 → 4 of 211 |

  - **The warren brush edit** misses 106 of 202 → 133 of 214 layers after the atlas repack.

- **M3, hallway, cold dev** (one run; baseline → phase 2 → phase 3 → phase 4):

  | | baseline | phase 2 | phase 3 | phase 4 |
  |---|---|---|---|---|
  | Lightmap Bake | 862.1 s | 347.1 s | 340.6 s | 344.3 s |
  | busy cores (LB window) | 4.00 | 14.55 | 14.73 | 14.74 |
  | whole-build busy cores | 8.91 | 12.21 | 12.11 | 12.11 |
  | Total | 2,513.6 s | 2,026.9 s | 2,004.2 s | 2,024.7 s |
  | peak RSS | 8,570 MiB | 8,835 MiB | 8,364 MiB | 8,763 MiB |
  | peak resident partition bytes | not observable | 419 MiB | 424 MiB | 415 MiB |

  - Hallway phase 4 runs 278 bake layers (phase 3: 280) and 210,446 partitions (211,960). The largest sampled stage peak is Direct SH Bake, 7,754 MiB.
  - **stress-warren-crates, cold dev (phase 3 → phase 4), one verbose run each:**
    - Lightmap Bake wall 54.89 → 53.39 s (M1 cold: 54.73 → 53.63 s);
    - busy cores in the window 12.99 → 12.92;
    - peak resident partition bytes 1,216,522,240 (1,160 MiB) → 1,173,903,360 (1,120 MiB);
    - 2,044 of 7,174 partitions admitted at most, charging its 14,229 MiB share;
    - process peak 4,850 → 4,824 MiB.

- **Peak RSS, phase 3 → phase 4:**
  - dev and release four maps: within ±6% on every build kind except e24 brush (dev +9%, release +13%: 1,288 → 1,407 and 1,277 → 1,442 MiB); warren cold 4,810 → 4,967 MiB;
  - showcase within ±1%: cold 11,564 → 11,611;
  - hallway 8,364 → 8,763 MiB.
- **Residuals (telemetry):**
  - phase 4 dev 36 builds, 13.5–55.6 ms;
  - phase 4 release 16 builds, 12.8–51.3 ms;
  - showcase 90–120 ms (over the 64 ms bound, as in phases 1–3);
  - M3 hallway 290 ms, crates 20 ms.
- **Notes:**
  - **Cold builds rise 2–4.4% dev** (e24 +4.4%, campaign +4.1%, street +4.2%, warren +2.0%). Release cold moves −0.2% to +0.8%, except e24 +8%. Release e24's stopped first try read 13.21 s, which would be +1.1% against phase 3. The parts:
    - **Lightmap Bake rises on campaign and street in every phase 4 run** (dev, release, verbose): street +4–8%, campaign +6–13%, on 0.4–0.6% fewer texels. That is real, and a per-texel cost; its cause was not investigated.
    - **SH Bake cold rises in dev** (warren +4.6%, campaign +5.0%) **but not in release** (−0.5% to −2.4%). Release doesn't reproduce it, so it reads as single-run drift. The probe grids are identical.
    - Atlas Preparation falls 0.1–1.3 s on campaign, street and warren (street 1.36 → 0.56 s cold).
  - **The warren brush edit rises 8.1% dev, 10.7% release** (62.45 → 67.53 s, 44.93 → 49.72 s).
    - The edit repacks the atlas (211 → 214 layers) and misses 133 layers against phase 3's 106.
    - Lightmap Bake +2.9 s and ShadowmaskAtlas +1.4 s.
    - It stays under its 78.1 s ceiling.
  - **The e24 brush edit falls 21.5% dev, 22.6% release** (Lightmap Bake 4.12 → 2.93 s, ShadowmaskAtlas 3.79 → 2.56 s).
  - **The hallway's watertight odd spans rise 28 → 372**, the one geometry figure that worsened. Every coverage proof still proves every edge. Every other map's odd spans fall or hold, and coplanar conflicts fall on campaign (2 → 0) and the hallway (324 → 283).
  - **Showcase phase 4 is within 3.2% of phase 3 on every build** (no-op 54.93 → 53.16 s, the rest within 0.4%). Parsing, which no phase targets, is ~22 s of the no-op's 53.2 s.
  - **Hardware note:**
    - batches started at 1-minute load 1.5–2.8;
    - another session's `cargo test` stopped phase4-release's first try at 08:00, and it was rerun whole on a quiet machine;
    - `m2-phase4`'s showcase step failed on a harness bug (an extra map's baked clone in `--m3` mode had no parent folder), was fixed in `measure.sh`, and was rerun as its own label.

## Design: digest-once keys (Tasks 3–4)

Integrating-executor contract; workers build to it.

- **One digest type.** `crate::digest` (level-compiler) owns `Digest([u8; 32])` and a `DigestWriter`: an `io::Write` adapter that buffers into fixed chunks and feeds blake3 (large chunks through `update_rayon`). A digest is blake3 over the exact bytes the value's canonical serialisation writes, so a streamed digest equals `blake3(to_bytes())` bit for bit. Tests pin that equality per type.
- **Sections carry their digest.** `Digested<T>` pairs a final section with its digest, computed once where the section becomes final (fresh or served from a memo), and exposes only `&T`. Key builders take `&Digested<T>` and fold `.digest()`; they never call `to_bytes`/`try_to_bytes`/`postcard` on a section. Level-format sections the keys read gain `write_to(&mut impl Write)` with `to_bytes` delegating to it, so the format bytes cannot drift (round-trip tests already pin them). A section served from a memo and the same section built fresh hold the same digest by construction (Y2).
- **Geometry states.** `GeometryDigests` is computed once at each state boundary in `pipeline.rs`: state 0 before atlas preparation, state 1 after it cuts and re-UVs, state 2 after stamping and fluid texture interning. It holds per-component digests (positions, normals and tangents, indices, face ranges, face ids, UVs, lightmap UVs and blocks, texture names, the rest) and a whole digest folded from them. A key folds the components it reads, never re-hashes them. The whole digest stands where a key hashed `postcard(geometry)` before. The SDF key folds positions and indices (and its own solidity bytes), as `SdfInputs` reads today, so density edits still hit.
- **Same misses as before.** A key's new input set equals its old one: the digests cover the same bytes it serialised. Each affected stage bumps its `STAGE_VERSION` once, since its key's shape changes.
- **Gate.** A source-scanning test over every stage key builder rejects `to_bytes`, `try_to_bytes`, `to_allocvec`/`postcard::to_*` and `write_to` calls on sections or geometry inside key code. Per-light and per-entry `postcard(light)` stays allowed. Each digest computation goes through one counter (test builds) so "each state hashed once per build" is assertable.

## AC-to-proof

Ids: X exactness, K inert-light keys, T area-light tiers, F fold and close, W window and gate, S SH, D SH analysis and Direct SH, Y keys and Summary, G faces, M manual.

| AC | Proof | Status | Result |
|---|---|---|---|
| X1 warm = cold after no-op, one-light, one-brush, inert delete/reorder, dark light brightened, light moved into reach, detail-brush move | `warm_equals_cold_*` fixture tests in the default suite; the four measurement maps in an `#[ignore]` heavy harness | achievable as stated | pass: `warm_equals_cold_*` fixtures in every gate (preflight at 3af6e8226); the four maps by `measure.sh --exact`, dev 24 of 24 `cmp` at every phase; `warm_equals_cold_heavy -- --ignored` passes L18 water and glossy, L3b alone (beside the others only its timing assertion failed; warm = cold held) |
| X2 build stopped after each new entry kind, re-run equals cold (P16) | partial-write harness per new stage id (stop after the write, before stage end) | achievable as stated | pass: per-stage partial-write tests in the default suite (Tasks 12, 13, 19, 20, 21) |
| X3 byte-identical at one worker and many | `-j 1` vs default on gate fixtures | achievable as stated | pass: `*_one_worker_and_many` on the gate fixtures, cold and warm (Tasks 13–15, 18); e24 and campaign `--no-cache` identical at default `-j` and `-j 1` per task |
| K1 dark-since-keyed light brightened: warm = cold, newly lit layer misses (P1) | fixture test | achievable as stated | pass: `inert_light_tests` (Task 10), warm = cold on lightmap, ShadowmaskAtlas, texel-step report and warnings |
| K2 light moved hidden→visible; hiding brush removed: layer misses, = cold (P2, P3) | fixture tests | achievable as stated | pass: `inert_light_tests` (Task 10) |
| K3 two live lights swap order: layer misses, = cold (P6) | fixture test | achievable as stated | pass: `inert_light_tests` (Task 10) |
| K4 inert↔live flip misses then no-op hits; light+brush edit = union (P17) | fixture test | achievable as stated | pass: `inert_light_tests` (Task 10); review round 1 adds a cut-group edit-then-revert served from one build (`inert_cache_history_tests`) |
| K5 colour / in-tier intensity edit misses exactly visible-record layers and their cut groups; move or tier-crossing misses all reached; NaN visible | fixture test with per-layer hit/miss assertions | achievable as stated | pass: `inert_light_tests` (Task 10) and the tier tests (Task 15); review round 1 folds every cut-group member's live photometrics (`SHADOWMASK_LAYER_VERSION` 3) |
| K6 three chained shadowmask layers: far miss re-bakes chain, near hit never stale; late inert light hits all three | fixture test | achievable as stated | pass: `inert_light_tests` (Task 10); since review round 1 a live light's re-tint misses all three chained layers |
| K7 inert re-tint/delete/reorder hits lightmap layer, and shadowmask where cut group keeps indices; from warm and empty cache (P4, P9) | fixture tests | achievable as stated | pass: `inert_light_tests` (Task 10), warm and empty cache |
| K8 spot turned away is inert (P20); below-floor visible records are live | fixture tests | achievable as stated | pass: `inert_light_tests` (Task 10) |
| K9 inert delete/reorder hit replays the cold build's texel-step warnings (P5) | log-capture test | achievable as stated | pass: `inert_light_tests` (Task 10), log capture |
| K10 layer hit keeps every partition through prune; no-op + sweep then inert edit hits (P7) | cache-sweep test | achievable as stated | pass: `inert_light_tests` (Task 10); review round 1 adds an evicted partition whose verdict survives counting as live (`inert_cache_history_tests`) |
| T1 in-tier intensity edit hits partitions and directory, = cold; crossing re-partitions; override light already hits; cross-then-revert hits (P21) | fixture tests | achievable as stated | pass: `area_tier_tests` (Task 15) |
| T2 tier-traced output equals exact-reach output, mover in the band (P22) | fixture test against an exact-reach build | achievable as stated | pass: `area_tier_pipeline_tests` (Task 15): tiered hall PRL byte-equal to the exact-reach build with a mover in the band |
| T3 override equal to tier top added/removed misses every lit layer, = cold (P23) | fixture test | achievable as stated | pass: `area_tier_tests` (Task 15) |
| T4 records only beyond current reach within tier: live; raise intensity misses, = cold | fixture test | achievable as stated | pass: `area_tier_tests` (Task 15) |
| F1 no-visible-record partition not folded or filled; bytes identical; NaN-only still folded; gate and steps still read; progress completes | unit and fixture tests | achievable as stated | pass: visibility-predicate unit tests and `consume_skip_tests` (Task 11) |
| F2 one chart walk per layer; block-rect close = whole-plane close on every gate fixture; no full-plane copy in close | walk counter test; gate-fixture byte comparison; allocator largest-allocation check | achievable as stated | pass: walk counter (layers once cold and warm); block-rect close = whole-plane close on synthetic layers and all 7 gate fixtures, 0 differing blocks; largest close allocation 112,896 B, under one plane (Task 9) |
| F3 block memo misses exactly changed blocks (texel, coverage, direction, transposition); codec/param change misses all; dump on a hit equals cold (P11) | fixture tests | achievable as stated | pass: `block_memo_tests` (Task 12), mutants caught |
| F4 split memo hit/miss then sweep: brush edit re-encodes only changed blocks (P7) | cache-sweep test | achievable as stated | pass: `block_memo_tests` layer-hit and section-hit sweeps (Task 12) |
| F5 no permit held during close; overlap, held close, pause, `-j`, single close in flight (P10) | handshake tests (`testing_guide.md` §Concurrent order) | achievable as stated | pass: `close_path_tests` (Task 13), mutants caught |
| F6 close peak ≤ predicted, no allocation reaching one plane | extended counting allocator, own process | achievable as stated | pass: own-process peaks ≤ predicted 4,698,522 B: close alone 219,760 B (Task 9), all-hit 86,021 B (Task 12), two-layer held fold cold 416,652 B and all-served 282,629 B (Task 13); largest allocation 112,896 B |
| W1 fold-order admission; resident ≤ share except lone over-share; overrun reported, never refused, same cold/warm; bytes = fixed window (P8) | window tests with resident-byte probe | achievable as stated | pass: `window_admission_tests` (Task 14) |
| W2 tiny-partition slot charging, peak ≤ predicted; below-terms budget admits singly, reports, = cold; atlas-prep floor reports and completes; other terms budget-independent | extended counting allocator, own process; budget-sweep test | achievable as stated | pass: own-process slot charging, peak 845,589 B ≤ predicted 17,872,774 B; budget sweep = cold (Task 14); review round 1 adds a dense lone partition within its texel charge on every path |
| S1 each (sample, ray) resolves ≤ once; resolved form freed; gate covers it; later-bounce peak inside prediction | resolve counter; extended counting allocator, own process | achievable as stated | pass: `resolve_once_tests` (Task 18); later-bounce peaks 916,286 / 357,658 / 438,946 B ≤ 7,010,213 B |
| S2 volume entry gone: every chunk hits; light edit re-evaluates exactly changed chunks; brush edit hits unchanged; sweep (P7) | chunk-count tests | achievable as stated | pass: `chunk_memo_tests` (Task 19); review round 1 adds a revert with the volume entry gone hitting every chunk |
| S3 two-hop light edit, back-side-only change, new brush across a ray: correct misses, = cold (P24) | fixture tests | achievable as stated | pass: `chunk_memo_tests` (Task 19) |
| S4 shared record id misses on the actual hit triangle's face change (P24) | fixture test | achievable as stated | pass: `chunk_memo_tests` (Task 19) |
| S5 spacing change or neighbour validity flip misses the brick (P27) | fixture test | achievable as stated | pass: `chunk_memo_tests` (Task 19) |
| S6 brick hit yields cold depth-tile section and log line (P27) | log-capture + byte test | achievable as stated | pass: `chunk_memo_tests` (Task 19), log and bytes |
| S7 hit-then-miss across passes traces nothing; second edit no unrecorded/lost rays (P28) | fixture test with ray counts | achievable as stated | pass: `chunk_memo_tests` (Task 19), ray counts |
| S8 no per-light value, hit list or digest stored; resolved form never cached or PRL-read; triangle + distance only | source-scanning gates | achievable as stated | pass: 4 source scans in `chunk_memo_tests` and the `resolved_tests` scans (Tasks 18, 19); owner confirmed the fence scope (2026-12-05) |
| D1 SH analysis memo hit/miss matrix; data-script retarget; `--sh-analyze` output = cold; mover path move (P26); grid once, flood once | fixture tests; call counters | achievable as stated | pass: `sh_analysis_span/tests.rs` matrix (Task 20); layouts 9 → 1, portal graphs 9 → 1, light floods 20 → 4 on the mover-gate fixture |
| D2 Direct SH section memo serves with no re-pack; changed entry, swap, grid growth, validity change miss (P19) | fixture tests with re-pack counter | achievable as stated | pass: `section_memo` tests (Task 21), mutants caught |
| D3 section hit then sweep: one-light edit re-bakes only that light (P7) | cache-sweep test | achievable as stated | pass: `section_memo` sweep test (Task 21) |
| Y1 no key builder serialises a section or geometry; each state hashed once; changes still miss; atlas-prep change splits pre-cut vs prepared readers | source-scanning gate; hash-call counter; fixture tests | achievable as stated | pass: `digest/key_gate_tests.rs` source scan; digest-count tests (each section and geometry state once, the mover path included since review round 1); key-miss fixtures (Tasks 3, 4) |
| Y2 served and fresh sections fold equal digests; edit then revert hits every stage (P12, P18) | fixture test | achievable as stated | pass: `digest/revert_tests` over every cached stage, the three new memos included since review round 1 |
| Y3 Summary rows for SH gates, SH cost, SH analysis; bounds under Packing; no top-level overlap; residual ≥ 0 and within bound on every fixture | Summary structure test over gate fixtures | achievable as stated | pass: `summary_rows_tests`; residual within the 64 ms bound on every fixture and on every measurement build of the four maps (13.5–55.6 ms dev, 12.8–51.3 ms release). The showcase runs 90–120 ms, over the bound as at baseline; re-measure the bound (Follow-ups) |
| G1 every face convex, in one leaf of its pocket; coverage proof passes on every gate fixture | geometry tests; gate fixtures | achievable as stated | pass: `every_face_is_convex_and_listed_in_one_leaf_of_its_own_pocket_on_every_gate_fixture` plus its measurement-map companion (0 bad samples, 0 overlaps); coverage proof 0 unproven (Task 24) |
| G2 detail move with no tier-split move re-cuts no untouched, unburied brush's face; tier-moving cases pinned (P25) | fixture tests with re-cut counts | achievable as stated | pass: `a_detail_move_that_moves_no_tier_split_recuts_no_untouched_brush` and three pinned tier-moving cases (Task 24); mutant caught |
| G3 collapse flip re-cuts nothing (P13); pocket join/split (P14); seal→leak→seal (P15) | fixture tests | achievable as stated | pass: P13, P14, P15 tests in `face_pocket_tests.rs` (Task 24) |
| G4 sides- and brushes-reversed re-save = cold (RW-22) | existing RW-22 test, kept | achievable as stated | pass: `a_resave_reordering_sides_plane_points_and_brushes_moves_no_split`; RW-22 `l18_reversed_resave_*` (ignored) pass (Task 24) |
| G5 ownership drop logs info, never warn, cold and replayed | log-capture test | achievable as stated | pass: `an_owner_drop_on_a_face_or_a_cut_face_logs_at_info_cold_and_replayed_from_a_memo` (Task 24) |
| M1 baseline then per phase: 4 maps × no-op/light/brush/cold, dev and release, per row; layers missed vs changed; SH resolves; chunk hits; peak; ceilings | executor measurement, harness `measure.sh` | manual | figures (§Measurements): baseline → phase 4 dev, light / brush edit: e24 13.41 → 5.56 / 17.67 → 8.73 s (−59% / −51%), campaign 30.30 → 25.36 / 34.44 → 28.12 (−16% / −18%), street 33.56 → 26.43 / 40.13 → 31.21 (−21% / −22%), warren 96.38 → 28.62 / 180.30 → 67.53 (−70% / −63%), showcase −7% / −19%; no-op −26% to −36%; cold −5% to −54%. Edit cost as a share of cold: 0.17–0.72 (baseline 0.25–0.77). As a multiple of no-op: 2.6–10.4× (baseline 2.0–15.2×); that ratio rose on campaign, street and the showcase because their no-op fell faster. No ceiling crossed in any phase; no target is gated |
| M2 face re-bake impact per map; visual pass on campaign-test and e24 | executor figures; owner visual pass | manual | figures (§Measurements, `measurements/faces-impact.md`): faces extracted −9–43%, drawn −8–18%; 0 oversize cuts and 0 cut-group re-bakes; ownership drops unchanged; derived SH grids identical; Lightmap Bake +4–13% on campaign and street. Watertight odd spans after review round 1's diagnostic fix: hallway 0, campaign 0. **Visual pass on campaign-test and e24: manual, outstanding (owner)** |
| M3 cold Lightmap Bake on hallway and crates: wall, busy cores, peak resident partition bytes | executor measurement | manual | figures: hallway cold dev Lightmap Bake 862.1 → 344.3 s, busy cores 4.00 → 14.74, Total 2,513.6 → 2,024.7 s, peak resident partition 415 MiB (not observable at baseline), peak RSS 8,570 → 8,763 MiB; crates Lightmap Bake 247.5 → 53.4 s, busy cores 2.08 → 12.92, peak resident partition 1,120 MiB within its 14,229 MiB share. The 19 rotated hallway pillars render with closed joints in engine (Task 26 captures) |
| M4 adjacent game project's maps on the build machines | owner | manual | owner loaded the showcase built by the branch compiler in engine (2026-12-05); a cold dev build there took 470 s at `nice 10`. **Other maps and machines: manual, outstanding (owner)** |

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
| 9 | One chart walk per layer shared by accumulator init and `LayerFaceMap`; block-rect dilation, BC6H and Rg8 with no full-plane copy; `peak.rs` counts the close's real peak (F2, F6 static part). | integrating executor | 7, 8 | done: `LayerCharts` walks each layer once per build (face per texel), shared by fold init (`with_charts`) and fill (`LayerFaceMap` removed); `BlockSectionBuilder::close_block` dilates and encodes each block over its padded rect (`block_close.rs::block_rect`), `push_layer` kept as the reference and `whole_plane_close` as a test oracle; `peak.rs` adds the close term. Proof: walk counter records layers [0,1,2,3] once cold and once warm (F2); block-rect close = whole-plane close on synthetic layers (cut faces, transposed and edge charts, scale 1/2, BC6H and RGBA16F, Raw and Zstd) and on all 7 gate fixtures, 0 differing blocks (F2); alone-in-process close peak 219,760 B ≤ predicted 4,698,522 B, largest allocation 112,896 B < one 512×512 irradiance plane (262,144 B; threshold is the 16 B/texel plane, since a bake layer is sized to its largest block) (F2, F6 static); pinned id 22/42 digests unchanged; e24 and campaign `--no-cache` byte-identical to the phase-1 binary at default `-j` and `-j 1`; campaign light edit warm = cold; e24 chart dumps identical; `--bin prl-build` 3,139 passed / 40 ignored. Indicative campaign cold dev: Lightmap Bake 14.71 → 10.26 s, ShadowmaskAtlas 3.03 → 1.22 s. Seams: `block_rect` is Task 12's key unit, `close_block` Task 13's schedule unit |
| 10 | Inert-light verdicts: new stage id (tracer epoch folded), verdict read in `LayerPartitions::load` before the remap; live-only lightmap and shadowmask keys; transitive cut groups; layer entries filed under this build's verdicts; prune and mark-used (K1–K10). | integrating executor | 9 | done: stage `lightmap_inert_verdict` v1 (`inert_verdicts.rs`; key folds tracer epoch, `LAYER_FORMAT_VERSION`, partition key input; NaN visible), probed after `stage_keys`, settled in `load` before the remap and in `finish`; `LAYER_ENCODE_VERSION` 2 and `SHADOWMASK_LAYER_VERSION` 2 fold live lights only and are re-keyed at write from settled verdicts; cut-group key reads the served closure; inert partitions marked on a layer hit. Proof: 13 tests in `pipeline::lightmap_stage::tests::inert_light_tests` (K1–K10, each warm = cold on lightmap, ShadowmaskAtlas, texel-step report and warnings); `--bin prl-build` 3,152 passed / 40 ignored; clippy `-D warnings` clean; e24 and campaign `--no-cache` byte-identical to Task 9; campaign cached base, no-op and light edit warm = cold; the light edit misses 5/14 lightmap and 5/14 shadowmask layers (Task 9: 7 and 7) |
| 11 | Skip fold and fill for partitions with no visible record (F1). | integrating executor | 10 | done: `partitions.rs` split first (`612b2d25e`); `PartitionWindow::skips_consume` decides once per item; `compose.rs` folds and `FusedShadowmaskPlan::consume_partition` fills only visible partitions; mover gate, texel steps and progress still read every item. Exact: the fold adds +0 for visibility ≤ 0 onto a +0 plane, the fill quantizes it to 0 and ranks nothing, an estimated cut owner writes 0 into its own zeroed slot. Proof: unit tests on the predicate (0, −0, NaN, smallest denormal) and plane bit-identity, fill unchanged on uncut and cut-owner faces; `consume_skip_tests` (skipped partition neither folded nor filled with bytes, report, warnings and progress equal to the unskipped path; cached warm = cold incl. the shadowmask-only pass; mover gate rows match); `--bin prl-build` 3,158 passed / 40 ignored; clippy clean; e24 and campaign `--no-cache` byte-identical to Task 10; campaign base, no-op and light edit warm = cold. Also fixed `digest/test_fixtures.rs` to strip the verdict line's trailing wall time (a Task 10 flake) |
| 12 | Block memo: new stage id; key on the block's folded pre-dilation plane over its rect, plus encode params and codec; dump captured before the short-circuit; layer hit marks block entries (F3, F4). | integrating executor | 9 | done: stage `lightmap_block` v1 (`pipeline/lightmap_stage/block_memo.rs`); key = codec and encode params (`LIGHTMAP_SECTION_VERSION`, `BC6H_CODEC_VERSION`, direction scale, uncompressed flag, `CodecIdentity`) + the folded pre-dilation rect (irradiance, direction, coverage, transposed, hashed as LE bytes); payload = stored irradiance and direction planes; a dumping hit still encodes the rect for the capture; layer and section hits mark listed blocks. Proof: 8 tests in `tests/block_memo_tests.rs` (F3 per-kind one-texel misses, codec/param misses all, dump on a hit = cold, brush edit misses only its block; F4 layer-hit and section-hit sweeps; X2 stop after the first block entry, re-run = cold), each warm = cold, mutants caught; F6 peak test adds an all-hit build (86,021 B; cold 220,044 B; predicted 4,698,522 B); `--bin prl-build` 3,166 passed / 40 ignored; clippy clean; e24 and campaign `--no-cache` byte-identical to Task 11; campaign base, no-op, light edit and brush edit warm = cold. Campaign brush edit warm (dev, one run): 44 of 46 blocks hit, Lightmap Bake 4.62 → 2.97 s. Key hashing ≈ 19 ms per million texels, serial (campaign cold 318 ms over 73 blocks) |
| 13 | Off-permit close: dedicated close path with the parallel encoder, at most one in flight, joined without a permit, pause-aware (F5, F6). | integrating executor | 9 | done: `pipeline/lightmap_stage/close_path.rs` (`with_close_path`, `ClosePath::hand_off`); at a layer boundary the consumer finishes the accumulator under a permit, drops every permit, waits for the close in flight, hands off, then retakes its fold permit; pause checkpoints before each block's cache get and put, the close start and the layer-entry write; `peak.rs` adds `closing_plane` (30 B/texel). Proof: `tests/close_path_tests.rs` (F5: overlap at one permit, close held past the next fold with the consumer waiting permit-free, pause parks the close, `-j` bounds bands with exact permit counts, no permit held during a close; 60 s deadlock timeouts; mutants caught); F6 own-process on a two-layer fixture with the next fold held: cold 416,652 B, all-served 282,629 B ≤ predicted 4,698,522 B, largest allocation 112,896 B; X2 for verdicts (`a_build_stopped_after_a_verdict_entry_reruns_equal_to_cold`); X3 on all 7 gate fixtures at `-j 1` and many, cold and warm; `--bin prl-build` 3,173 passed / 40 ignored twice; clippy clean; e24 and campaign `--no-cache` byte-identical to Task 12 at default `-j` and `-j 1`; campaign base, no-op, light and brush edits warm = cold. Campaign cold `--no-cache` Lightmap Bake 10.45 → 6.71 s (dev, one run) |
| 14 | Byte-budgeted window admission; key-batch width split out; lightmap gate and atlas-prep floor report instead of refusing (W1, W2). | integrating executor | 13 | done: `KEY_BATCH_WIDTH = 8` in `light_entries.rs` (step 1, alone); `window_admission.rs` (`ChartReach`, `WindowAdmission`, `WindowReport`); `consume_in_order` admits in item order while charge + next cost fits the share, always when empty; `LIGHTMAP_PARTITION_WINDOW` retired (test-only `count` cap is the reference); `peak::predicted_other_terms` budget-independent; `gate_working_set` and `report_minimum_working_set` report and complete; `WorkingSetMinimumExceeded` removed. Proof: `tests/window_admission_tests.rs` (W1 fold-order admission, resident ≤ share, lone over-share admitted alone, report identical cold/populate/warm/served, bytes = fixed window at counts 8 and 1; W2 own-process slot charging with peak 845,589 ≤ predicted 17,872,774 B; budget sweep 0…ample with other terms constant, singly below them, = cold; atlas floor below budget reports and equals ample); gate tests rewritten to report; mutant caught; X3 gate fixtures pass; pinned id 22/42 digests unchanged; `--bin prl-build` 3,177 passed / 40 ignored twice; clippy and fmt clean; e24 and campaign `--no-cache` byte-identical to Task 13 at default `-j` and `-j 1`; campaign base, no-op, light and brush warm = cold; campaign at the SH-base-peak budget and e24 at 200 MB (overrun, singly) equal default. Campaign cold Lightmap Bake 6.81 → 4.06 s (dev, one run) |
| 15 | Area-light reach tiers: tier view on the layer-light entry; tier readers only at identity, partition key, planning, cull, walk, flood, reach geometry; tier ratio constant; traced-texel report (T1–T4). | integrating executor | 10 | done: `pipeline/lightmap_stage/light_tier.rs` (`REACH_TIER_RATIO` = √2; `reach_tier_top` as an f64 multiplication chain from 1, no `powi`/`ln`; `LayerLight` with exact light and private tier view); tier readers: light identity, partition key, reach geometry, texel-diff dense signal, chart planning and cull, chart walk, flood radius, window admission cost; exact readers: remap, fold, texel steps, mover gate, layer encode key, derived layer prefix. Proof: `tests/area_tier_tests.rs` (fixture band premise; T1 in-tier hits partitions and directory with K5 misses; T1 crossing re-partitions, no-op hits, revert writes nothing; T1 override hits; T3 add and remove; T4) and `tests/area_tier_pipeline_tests.rs` (T2: tiered hall PRL byte-equal to exact-reach build with a mover in the band, warnings and `[MoverLight]` lines equal, in-tier edit warm = cold with 0 partition writes); mutants caught; X3 passes with `area-light-panel` tiered; `--bin prl-build` 3,185 passed / 41 ignored; clippy clean; e24 and campaign `--no-cache` byte-identical to Task 14 at default `-j` and `-j 1`; campaign base, no-op, light and brush warm = cold. No measurement map has an area light; on `area-light-panel` an in-tier edit re-walks 0 partitions (Task 14: 1) |
| 16 | Phase 2 measurement (M1, M3). | delegated (measurement) | 11–15 || done: `measurements/phase2-{dev,release,m3-dev}.md` and `showcase-ext-dev.md` (phase 1 → phase 2; its baseline run moves to Task 22). Binaries at 17d40972e (dev sha256 61dedd6e…, release b4b739af…). Dev 24 of 24 and showcase 6 of 6 `cmp` identical per label; no phase 1 ceiling crossed; phase 2 ceilings above bind Task 22. `measure.sh` gains a generic `EXTRA_MAPS_CONF` for maps outside the repository; `measure_summary.py` reports the verdict probe, block memo, partition window and gate time |
| 17 | Splits needed by the SH phase (`sh_analyze.rs` / `delta_sections.rs` seams the memo touches, `ray_record/session.rs` if it grows). Own commit. | delegated | 16 | done: pure move. `delta_sections.rs` 2,137 → 343 + `compaction.rs`, `emitted.rs`, `tests.rs`; `ray_record/session.rs` 717 → 419 + `keys.rs`, `baseline.rs`; `working_set.rs` 708 → 509 + `movers.rs`; `stage.rs` 679 → 575 + `output.rs`, `emitter_warnings.rs`; `bounce.rs` 485 → 361 + `recorded.rs`; `sh_bake.rs` 640 → 457 + `gather.rs`; `probe_light_memo.rs` 560 → 299 + `blocks.rs`. Child modules, old paths re-exported. Proof: per-group item-multiset check (identical, control catches a one-token change) and `--color-moved=blocks` (5,839 moved, the rest imports, headers, wrappers, visibility); two source-scanning gates repointed at the moved files; `--bin prl-build` 3,185 passed / 41 ignored; clippy and fmt clean; e24 and campaign `--no-cache` byte-identical to the phase 2 binary |
| 18 | Resolve-once for patch rays; resolved form priced in the SH base gate; freed at stage end (S1). | integrating executor | 17, 8 | done: `surface_radiance/ray_record/resolved.rs` (`ResolvedRay { triangle: u32, distance: f32 }`, 8 B; `ResolvedPatchRays`, one `OnceLock` slot per patch bucket in plan order); `first_patch_pass` fills it, `later_patch_pass` reads it (empty slot → `resolve_from_chunk` once, the Task 19 seam); `later_bounce_sum` drops it after the last later pass, before the gather; `resolved_ray_bytes` term in the later-bounce phase (campaign 53.7 MB, warren ≈ 638.6 MB computed, peak phase unchanged on both). Proof: `resolve_once_tests` (S1 resolves ≤ once cold, light and brush, each = cold; held and freed, high-water = gate term; own-process later-bounce peak ≤ prediction: 916,286 / 357,658 / 438,946 B ≤ 7,010,213 B; empty slot resolves once from its chunk); gate refuses past the term by name; `resolved_tests` (exactness of triangle, point bits, patches and side against rehit and fresh trace incl. back sides; S8 source scans: two fields only, no serialiser, no cache put or PRL writer names it); mutant caught; X3 passes; `--bin prl-build` 3,194 passed / 41 ignored; clippy and fmt clean; e24 and campaign `--no-cache` byte-identical to Task 17; campaign base, no-op, light and brush warm = cold. Campaign resolves: light edit 42.7 M → 22.6 M, cold-with-cache 20.1 M → 0; SH Bake seconds within throttled noise |
| 19 | SH ray-chunk memo: new stage id; per-pass side digests; brick entry with depth-tile candidates, spacing and neighbour validity; P28 ref filing on a hit; IP source scans (S2–S8). | integrating executor | 18 || done: stage `sh_ray_chunk` v1 in `surface_radiance/ray_record/chunk_memo{,/key,/entry}.rs` (probe items in `ray_record/items/probe.rs`). Key per pass folds tracer epoch, ray constants, patch-lookup tag, pass tag, the chunk's records, each distinct record's current triangles by stable id, and per read face a 32 B bit digest of that pass's source (bounce 1 both sides in the first later bounce; previous bounce front sides in later ones; final sum both sides in the gather); patch buckets add members' sample keys and resolved albedo; probe bricks add spacing, cell size, far sentinel, depth-tile constants and cap, and per probe coordinate, position, validity and a 26-bit neighbour-validity mask. Entries: patch 4 B + 12 B/patch; probe per member flag, 27 f32, two u16 moments, optional depth-tile candidate (`Option<Box<DepthCandidate>>`). Volume entry v9 lists chunk key inputs so a volume hit marks them used (P7). Proof: `chunk_memo_tests` 16 passed (12 fixtures incl. S2–S7, X2, P24, P27, P28; 4 S8 source scans: no per-light value, hit list or digest in an entry; resolved form never cached; no PRL writer reads either); `--bin prl-build` 3,209 passed / 41 ignored; clippy -D warnings and fmt clean; e24 and campaign `--no-cache` byte-identical to Task 18; campaign base, no-op, light and brush warm = cold. Campaign (dev, unthrottled, foreign load present), later bounces 1–4 hit/missed and gather hit/missed: light 747/475, 409/813, 235/987, 37/1185, gather 60/1324; brush 863/359, 406/816, 302/920, 121/1101, gather 135/1249. SH Bake Task 18 → 19: cold 30.42 → 33.07 s, light 18.43 → 18.87 s, brush 24.09 → 26.71 s; key CPU 1.8–3.2 s summed, face digests 49–75 ms wall; cold writes 6,272 entries. Measure-and-report; payoff reported in Task 22 |
| 20 | SH analysis memo; probe grid laid out once and affinity flood once per build, passed to every reader; `--sh-analyze` bypass incl. dense-delta retention; mover direct finish outside (D1). | integrating executor | 17 || done: stage `sh_analysis` v1 (`pipeline/sh_analysis_span/memo{,/key,/entry}.rs`). Key folds, through digest-once subjects (7 new, 22 total): id 34 before its pack, id 35 raw, ids 27/40/41/45 before the drop, each dense copy (tag when equal to its source, else its digest), id 57 provisional wire plus streamed payloads, both script-mutable slot flags, `_sh_coarsen`, protect boxes (CLI then map), density fidelity (CLI, worldspawn, resolved), force level and scale, both uncompressed flags, the delta payload cap and `BC6H_CODEC_VERSION`. Entry: the span's output sections (final 27/40/41/45, packed and encoded 34/35) plus its warnings; campaign 45.6 MB raw, 11.0 MB stored. Hit replays warnings, re-runs the pure payload-cap and coverage checks, then the mover direct finish over the served sections (P26); `--sh-analyze` reads and writes nothing. One `ProbeGrid` (layout + `AffinityFlood`, `probe_grid.rs`, `affinity_grid/flood.rs`) laid out in a new Probe Grid stage row before the SH gates and passed to every reader: mover-gate fixture layouts up to 9 → 1, portal graphs 9 → 1, light floods 20 → 4. Proof: `pipeline/sh_analysis_span/tests.rs` (D1 matrix: no-op hit; light colour, CLI and worldspawn fidelity, `_sh_coarsen`, force level and scale, protect box, delta cap, `--uncompressed-irradiance` each miss = cold; Luau retarget of the curve light misses = cold; mover waypoint move misses = cold with cold id 57, hit yields cold id 57; `--sh-analyze` on the mover map = cold PRL, JSON and warnings; grid/flood counters; X2 via the entry-write hook); `digest/revert_tests` lists `sh_analysis` (P12, P18); `summary_rows_tests` requires Probe Grid (Y3); `--bin prl-build` 3,215 passed / 41 ignored; clippy -D warnings and fmt clean; e24 and campaign `--no-cache` = Task 19; campaign base, no-op, light and brush warm = cold. Campaign SH Analysis Task 19 → 20: no-op 0.70 → 0.23 s (hit), misses 0.77 → 1.13 s; no-op Total 4.47 → 3.63 s |
| 21 | Direct SH section memo (D2, D3). | integrating executor | 20 || done: stage `direct_sh_section` v1 (`direct_sh_bake/section_memo.rs`). Key: each per-light entry's key digest in light order (lights reaching no cell have no entry), the grid (origin f64 bits, lattice_min, dimensions, affinity dimensions, cell size, every probe's validity byte), `probe_direct_tile_constants()`, `IRRADIANCE_FORMAT_RGBA16F`, `DIRECT_SH_VOLUME_VERSION`. Entry: the pre-BC6H id-35 wire bytes only; campaign 125.1 MB raw, 2.69 MB stored. A hit marks every per-light key used and skips per-light reads, per-probe sums, lobe, tile and atlas pack; it still computes reach over the build's one flood and digests occluders for the keys. `LightEntries::plan` forms block keys once. Proof: `section_memo` tests (7: all-hit zero packs; changed entry, shared-probe swap, grid grown away, validity change in an unreached cell each miss = cold; section hit, sweep, one-light edit re-bakes only that light (D3, P7); X2 via the entry-write hook); `revert_tests` covers the stage (P12, P18); mutants (no marking, sorted keys, no validity) each caught; `--bin prl-build` 3,222 passed / 41 ignored; clippy -D warnings and `fmt --all` clean; e24 and campaign `--no-cache` = Task 20; campaign base, no-op, light and brush warm = cold. Campaign Direct SH Bake Task 20 → 21: no-op 0.70 → 0.18 s (hit), misses +0.1 s (zstd of the entry); no-op Total 3.76 → 3.07 s. Five integration targets now accept the section hit line |
| 22 | Phase 3 measurement (M1), plus the deferred baseline showcase `--exact` run (command in the Task 16 scratch handoff). | delegated (measurement) | 19, 21 || done: `measurements/phase3-{dev,release,m3-dev}.md`, `showcase-ext-dev.md` now baseline → phase 3; tables and phase 3 ceilings under §Measurements. Exactness: dev 24 of 24, release no-op 4 of 4, showcase 6 of 6 per label (baseline through phase 3). No build crossed a phase 2 ceiling. No-op Total −22–30% dev, −11–23% release. Interleaved A/B settles phase 2's SH Bake rise as noise (+1.1%); phase 3 cold SH Bake +3.9% is the chunk memo. SH gates admit warren and hallway at the default budget. Harness: per-second RSS sampling, cache inventory before deletion, new memo and gate log lines |
| 23 | Split `partition/face_extract.rs`. Own commit. | delegated | 22 || done: `face_extract.rs` 800 → 154-line parent (`extract_faces`, result types, `compact_unlinked_faces`) plus `face_extract/{planes 59, side_record 102, visible_hull 231 (pass 1), leaf_emit 185 (pass 2, coplanar dedup), convex 123}.rs`; move only, nothing wider than `pub(super)`. Proof: code-line multiset of old vs new equal apart from one rustfmt wrap; every comment line kept; `--bin prl-build` 3,222 passed / 41 ignored (unchanged); `--test '*' --no-fail-fast` 169 passed, 2 failed (the stale mover goldens only); clippy -D warnings and fmt clean. For Task 24: `convex_subtract` splits at 1e-4, not the brief's 1e-3 cross-section tolerance, so the subtraction needs a tolerance parameter or a sibling; the helpers are `pub(super)` |
| 24 | Faces per (side, pre-collapse pocket): pre-collapse pockets, extraction after the flood, consumers rewired, brush cross-section subtraction at 1e-3 in content order, one leaf per pocket; owner drops log at info; `TRACER_EPOCH` 8 in the last commit (G1–G5). | integrating executor | 23 || done: `extract_pocket_faces` (`face_extract.rs`; new `face_extract/{tier_clip,burying,pocket_listing}.rs`, `visible_hull.rs` removed; `convex::subtract_half_spaces` at 1e-3) clips each side through tier nodes only, subtracts burying brushes' cross-sections in content order (brush side-digest order) at 1e-3 inside a subdivided tier leaf, and lists each piece in the leaf naming its pocket (largest fronting area); exterior pieces emit no face and land in `PartitionResult.exterior_sides`. `pipeline/runtime_cells/world_faces.rs`: flood, pre-collapse `interior_pockets`, extraction; all five consumers read these faces. Owner drops log at info. `TRACER_EPOCH` 8, bump rule gains "or the triangle set or ids it answers against" (code and `build_pipeline.md`). Proof: premise `pocket_premise_tests` (gate + partition fixtures; ignored run on measurement maps: e24 64 pockets in 47 cells, campaign 86/72, street 1212/1162, warren 788/674); G1 `every_face_is_convex_and_listed_in_one_leaf_of_its_own_pocket_on_every_gate_fixture` (+ ignored measurement-map companion, 0 bad samples, 0 overlaps); G2/P25 `a_detail_move_that_moves_no_tier_split_recuts_no_untouched_brush` plus three pinned tier-moving cases and the occluder move; G3 P13/P14/P15 tests in `face_pocket_tests.rs` (warm chains = `--no-cache`); G4 `a_resave_reordering_sides_plane_points_and_brushes_moves_no_split` and RW-22 `l18_reversed_resave_*` (ignored, pass); G5 `an_owner_drop_on_a_face_or_a_cut_face_logs_at_info_cold_and_replayed_from_a_memo`. Mutant (clip through all nodes) fails G2 and P13. `--bin prl-build` 3,232 passed / 43 ignored; `--test '*'` 169 passed, 2 failed (stale mover goldens only); clippy and fmt clean. Smoke: e24 and campaign warm no-op = cold; faces extracted/drawn e24 497/428 → 379/379, campaign 1,352/929 → 772/772; coverage 0 unproven; campaign watertight odd spans 13 → 6, coplanar conflicts 2 → 0. Updated expectations: `grid_first_tests` CLOSED_SLICES 70adc8fe6b0aa4b0 → 9cf99795a361d92d (old/new PRLs: Portals, CellLocator equal, Cells equal with face ranges zeroed); `test-fixtures/sh-streaming-hinted-door.prl` regenerated (recipe `--no-cache --sh-probe-spacing 4 --whole-load-sh`, which reproduces the old file with the old binary); multi-leaf cell faces only in pocket leaves; exposure leak test reads `exterior_sides`; `area_glow_compile` glass slab faces 5 → 4; `progress_accounting` detail-crate lift now re-cuts nothing (L3 stays pinned by W3); `reflection_probe_exclusion_compile` cut face 2 → 0; three visible-hull tests removed |
| 25 | Faces measurement (M1, M2 executor figures; a ceiling breach stops for the owner) and the cross-phase exactness heavy harness (X1–X3). | delegated (measurement) + integrating executor | 24 || measurement done: `measurements/phase4-{dev,release,m3-dev}.md`, `faces-impact.md` (M2), `showcase-ext-dev.md` to phase 4; tables under §Measurements. Exactness: dev 24 of 24, release no-op 4 of 4, showcase 6 of 6. No build crossed a phase 3 ceiling (closest: warren brush 67.5 of 78.1 s). M2: extracted faces −9–43%, drawn −8–18%, texels −0.3–2.5%; 0 oversize cuts and 0 cut-group re-bakes on every map; ownership drops unchanged (street 5); derived SH grids identical. Hallway watertight odd spans 28 → 372: investigated, benign (parity-key split at rotated pillars' f32 corner noise, 0 with the pillars axis-aligned in both phases; coverage proof proves every edge). Open for review: campaign and street cold Lightmap Bake +4–13% on fewer texels; warren brush +8–11% (atlas repack misses 133 of 214 layers, phase 3 106 of 202). X1: the `warm_equals_cold_*` fixture tests run in every gate; on the four measurement maps, warm = cold is proven by `measure.sh --exact` at every phase (no-op, light and brush `cmp`, dev 24 of 24 at phase 4) rather than a separate `#[ignore]` harness; `warm_equals_cold_heavy -- --ignored` passes L18 water and glossy (RW-22). L3b passes alone (53.6 s); run beside the other two rows it failed only on its timing assertion (warm 38.6 s against cold 18.2 s under contention), with warm = cold still holding. X2: per-stage partial-write tests in the default suite (Corrections, Tasks 12–21). X3: the `*_one_worker_and_many` tests in the default suite. done |
| 26 | Preflight, review panel, fix loop, full gate; AC results. | integrating executor | 25 || review round 1 done: 12-lens panel (6 tracers, 2 adversarial, 1 contract, 3 hygiene) over a692332..ae9f829e3; no 🔴; fixes landed (see Corrections, review round 1). Gate: `--bin prl-build` 3,251 passed / 43 ignored (watertight-agent run on final code; digest and SH analysis re-run after the `fold_copy` revert); `--test '*' --no-fail-fast` all pass but the 2 stale mover goldens; ignored `coloured_bounce_cache` cache-contents gate and `compiler_cli_contract` plain-CLI, verbose-owner and fused-boundary gates pass; telemetry and `alloc_probe` tests pass; Python reducer 25 OK; clippy -D warnings and fmt clean. Preflight (owner-run, 2026-12-05): fmt, clippy, `check --release`, crate-graph and both reducers pass; `cargo test` 19,114 passed, 3 failed: the 2 mover goldens, since recaptured (both pass), and `committed_sdk_types_match_current_registry`, which reads the owner's uncommitted `sdk/types` edits (the generator's output equals the committed files). AC results recorded. done |
- Task 19: each pass's key folds its pass tag, so no two passes share an entry. Source digests are per read face (the Decision's "source radiance each ray reads there, per side"; AC P7 counts by read faces). Bucket key bases are held in memory from the first later bounce to the last; the SH base gate prices them and the list of entries used. The id-34 volume entry (v9) stores each memo entry's 32 B key input only so that a volume hit marks those entries used (P7), as layer and manifest entries already do; it holds no radiance digest on its own and no hit list, and digests are still recomputed each build. Mover memos re-key once. New cache test seams `with_entry_write_hook` and `test_written_entries`; new counters `RayCounts.served` and `later_reevaluated`.
- Task 19: on campaign-test the memo does not pay yet. A light edit's radiance change spreads to most faces within two or three bounces, so per-face, both-side keys miss almost every chunk by bounce 4 and in the gather. 4.4 M of 6.7 M patch rays are served at the first later bounce, but 4.25 M of those re-evaluate later anyway. Reported, not tuned (Targets are invariants); options for the owner are listed under Follow-ups.
- Task 20: the probe grid now lives from before the SH gates until after the mover probe shadows (it was dropped inside the SH base stage); Task 22 watches peak memory on large maps. A memo hit marks only its own entry: the span reads no other cache entry, so it stands in for none. A hit skips only the info-level density summary line; every warning replays. `bake_direct_sh_delta_volumes_with_reach_policy` lost an unused `config` (its spacing check moved to the caller); `apply_coarsen_classification` takes the combined protect boxes. A miss costs about +0.35 s on campaign (zstd of the 45.6 MB entry plus input digests, unprofiled); options if Task 22 shows it matters: a raw codec or off-thread write for this entry. Also formats Task 8's `alloc_probe/peak.rs` test, which `cargo fmt --all --check` flagged.
- Task 21: the section entry is dense over every probe (campaign 125 MB raw); on a hit the raw payload and its decode coexist briefly, so Task 22 watches peak memory and the miss's zstd write on large maps. Progress counts CSR entries plus one assembly unit, so a pack-only miss is no longer reported fully cached (Y3). `CacheKey::digest_bytes` added in `cache.rs`. The section log line is plain `hit`/`miss` because the integration tests' `cache_tally` parser misreads a `(N light(s))` suffix.
- Gap found at Task 21: earlier tasks' gates ran `--bin prl-build` only, and `--test '*'` had 6 failures. Repaired: (1) Task 18's and Task 19's scan-test needles `".put("` / `"memo.put("` sent the `coloured_bounce_source_gates` text scanner into a string literal; now spelled with `concat!`. (2, 3) `lightmap_pool_bound_compile` and `sh_mandatory_bound_compile` looked for `SH bound`/`Lightmap bound` as top-level rows; a new `summary_sub_row` helper requires them as sub-rows directly under Packing (Task 5's contract, stricter than before). (4) `lightmap_working_set_contract`'s premise (SH gates' prediction below the lightmap's other terms) broke because Task 19 prices chunk-memo work in the SH base gate (fixture 7.04 → 20.99 MB predicted); its `--lightmap-density` drops 0.25 → 0.03125 and the contract assertion is unchanged. (5, 6) `mover_bounded_bake_goldens` fails on `origin/main` too: baseline, phase 1, phase 2, Task 20 and Task 21 binaries all build byte-identical cold PRLs, and the baseline reproduces the failing digest. The goldens went stale on main between `c41c33e6f` (last recapture) and `cca34a6df` (`39e37836d` edits `mover-closet.map`; occluder-tier-locality commits move bytes too). The corrupt-high row also moves on this branch by key-name effects only (digest-once keys; volume v9 picks a different first high pose). Goldens left for an owner-approved recapture (Follow-ups). Every later task's gate includes `--test '*'`.

## Follow-ups
- **IP fence scope: owner confirmed (2026-12-05).** "No per-light value is cached" covers the surface-radiance and ray-chunk work. The `sh_analysis` memo storing final ids 41 and 45 and `direct_sh_section` folding per-light entry keys are inside the fences.
- **Two ignored `coloured_bounce_cache` gates fail on `main` too** (`mean_edits_rekey_every_sh_entry_but_auxiliary_and_fluid_edits_hit`: "mean repaint must change id 34"; `glow_mask_changes_rekey_but_nonzero_emissive_intensity_changes_hit`: id 27 unchanged after unmasking). The baseline binary (cca34a6df) fails both identically. Every SH stage misses yet ids 34 and 27 come out unchanged; find whether the fixture's edit no longer reaches the bounce or the premise is stale.
- **Movers are outside the watertightness check.** `kinematic_mover` brushes leave at parse; a per-brush parity check plus a `sides.len() != planes.len()` warning in `log_watertightness` is about 20 lines. On the hallway, occlusion-test, campaign-test and the glossy showcase every mover brush is closed with no dropped side, so a missing mover face is not a parse-time drop.
- **movement-feel dome seams.** 17 shared oblique edges whose two brushes' corners disagree (for example 176 u against 176.0125 u): authored plane-point rounding, 41–290 µm. Update `context/plans/drafts/geometry-integrity-validation/` with the new counts and its direction-quantum finding.
- **Re-measure `SUMMARY_RESIDUAL_BOUND`** now that digests, watertightness, stamping and the pool gate sit in rows.
- **Quieter watertight parity diagnostic: done** in review round 1 (Corrections); the remaining parity follow-ups are mover coverage and the movement-feel dome seams above.
- **Hinted-door fixture recipe.** `content/dev/maps/test-fixtures/sh-streaming-hinted-door.prl` regenerates with `prl-build content/dev/maps/sh-streaming-hinted-door.map --no-cache --sh-probe-spacing 4 --whole-load-sh`; the repo records the recipe nowhere. Record it beside the fixture's test.
- **Mover goldens recaptured (owner-approved, 2026-12-05).** All five rows recaptured at 3af6e8226. A section A/B of the closet at low and high against main's compiler (cca34a6df) moved ids 16 (same texture names, new first-use order), 17, 19, 37, 50, 54 and 57, all read from the face set; the provenance note is in `golden()`'s doc comment.
- **SH base gate pricing after Task 19.** On a 784-patch fixture the SH base prediction rose 7.0 → 21.0 MB against a measured peak under 1 MB (Task 18). Conservative, not wrong; Task 22 checks the SH gates still admit warren and hallway at the default budget. Task 22: both admit; hallway predicts 10,322 MiB against a 3,399 MiB sampled peak, warren's sampled rise runs 6% over its 1,723 MiB prediction (process RSS, not the gate's live-byte measure).
- **Ray-chunk memo grain (Task 19): owner ruled (c), keep as built** (2026-12-05: campaign-test is small and most of its lights are dynamic, so it is no reason to hold the memo). Kept for the record: Per-face source digests miss chunks once an edit's radiance spreads across faces; campaign-test light-edit SH Bake is unchanged and cold +2.6 s. Options: (a) per-patch source digests, a finer key that would change P7/P24's "read faces" wording; (b) memo only the first later bounce and the gather, dropping passes whose hit rate is near zero; (c) keep as built and judge on warren and the showcase map in Task 22. Task 22: SH Bake light/brush edit warren −72%/−49%, showcase −20%/−32%; campaign −3 to −5%, e24 and street ±4%; cold SH Bake +3.9% (warren A/B) to +4.6% (showcase). (b) would lose most of warren's and the showcase's win, since their later bounces hit too.
- **SH Analysis and Direct SH miss cost (Tasks 20–21).** Every edit misses both memos, so each warm build pays the entries' encode and write: about 1.2 s on warren, 7 s on the showcase (no-op saves 5.5 s and 20 s). Options: a raw codec or an off-thread write for these entries.
- `--no-cache` builds could hold their traced first-pass answers the same way and skip three later traces (Task 18); outside this brief's Decision.
- **Leaf crate for the allocator probe.** `alloc_probe` lives in `postretro-sim` only because the IR-eval zero-allocation proof was its first user. Physics, renderer and now the compiler, all at or below sim, dev-depend on sim to reach it, and a compiler-only cold build compiles sim and the script VM for it. Extract it into a leaf test-support crate and move every consumer (about 45 files across sim, ai, physics, renderer and the engine) in one pass, no re-export (owner rule: no compat shims). Moves the approved `unsafe impl GlobalAlloc` unchanged.
