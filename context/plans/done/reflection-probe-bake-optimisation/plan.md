# reflection-probe-bake-optimisation — plan of record

mode: resumable
status: approved
read at: c956b4228

The brief was read at 20b82be30. Since then, no source in level-compiler, level-format, renderer, render-cpu, cache, reach_geometry, ray_record, tui or `main.rs` has changed. The cited symbols were re-read at c956b4228. At planning, no Decision premise was false.

## Block (task 1, 2026-12-08), resolved

Task 1's measurement falsifies the premise behind Decision *Exact prefilter*: that the per-texel block scan is the prefilter's dominant, quartic cost.

The exact prefilter was built as specified, as a bounding-cone quadtree over source blocks. AC 1 and AC 2 pass: its bytes equal the retained full scan at 128² and 256², and blocks visited grow 5.51× then 4.88× per doubling. But it does not run faster.

**Prefilter, one probe, full chain, up hemisphere** (`prefilter_cost_per_probe`, dev profile, `nice 10`, the median of three runs on 2026-12-08):

| Tile | Full scan (today) | Growth | Exact (tree) | Growth | Exact vs scan |
|---|---|---|---|---|---|
| 128² | 33 ms | — | 41 ms | — | +24% |
| 256² | 197 ms | 6.0× | 225 ms | 5.5× | +14% |
| 512² | 1.28 s | 6.5× | 1.14 s | 5.0× | −11% |
| 1024² | 11.2 s | 8.8× | 5.7 s | 5.0× | −50% |

- **Scan growth:** the scan's quartic term emerges only at large tiles. It grows 6× per doubling up to 512² and 8.8× at 1024², heading for 16×.
- **Exact growth:** the exact path grows a steady 5× per doubling, the taps' n² log n.
- **Crossover:** between 256² and 512². The exact path is 14–24% slower at iteration sizes, 11% faster at 512² and twice as fast at 1024².
- **Taps dominate** below 512². The block scan was a small share there.

**Stage split on `stress-warren-mini-glossy`** at 128², 256 probes (cap), worker-summed:
- capture 83.9 s;
- prefilter 23.5 s, about 22% of the work;
- encode 1.5 s;
- 19.4 s stage wall time.

Projected at 512², capture is about 5.3 s per probe (4× per doubling) and the prefilter about 1.5 s.

**Consequence.** The rewrite pays only at ship sizes. No byte-exact rewrite that keeps today's taps can make cold cost grow with probe count times tile area. The taps grow about n² log n. The Problem's line "Cold capture cost grows with probe count times tile area" is unreachable under "Its bytes are unchanged." Cutting taps changes bytes, which needs a new Decision.

**Owner ruling (2026-12-08).** Keep the exact prefilter as the one production path. Tune its lookup so it costs less at small tiles (task 1b), then continue with task 3. A size-switched path was considered and declined, so AC 2 stands as written.

The options the owner weighed:
- keeping the tree as built;
- tuning the tree to break even;
- retiring the Decision and AC 1–2 (keeping the scan);
- a new, byte-changing prefilter Decision.

The tree, the split timers and the tile-parametrised prefilter are committed so any choice can proceed.

## Corrections
- **Ray-record precedent paths (Path, Precedents).**
  - `ray_record_price` is in `surface_radiance/working_set.rs`.
  - `RayRecordVerdict`, `RayRecordPrice` and the ceiling are in `cache/ray_records/footprint.rs`.
  - `chunk_memo.rs` is `surface_radiance/ray_record/chunk_memo.rs`.
  - The id-34 child listing is `VolumeListing` and `mark_listed_manifest` in `surface_radiance/ray_record/stage_records.rs`.
  - The build follows these paths.
- **`TOOL_OWNED_ARGS` lives in `crates/tool/src/manifest.rs`, not the compiler.**
  - The reach and probe-budget refusals are added there.
  - The tile flag stays allowed.
- **No bake cancellation exists (PR19, "cancel through the bake control").**
  - `BakeControl` has no stop. A TUI quit leaves the bake running, and only Ctrl-C kills the process.
  - The stopped-build row uses the cache's `#[cfg(test)]` `with_entry_write_hook`. It aborts the stage after the k-th probe part is published, then rebuilds. This stops the build at the same point a kill would, so the row means the same thing.
- **PR3 shrinks `--cache-max-size` to price records off.** The Decision prices records against the probe budget. PR3's build 2 therefore shrinks `--reflection-probe-cache-max-size` instead.
- **The "Tests pinning these maps" list (research §Fixtures) is stale.**
  - None of the four named tests reads `stress-warren-mini` or `stress-warren-lit`.
  - `warm_equals_cold_heavy.rs` reads `glossy-reflections-test` and `reflection-lake-test`.
  - Swapping textures in place still breaks no pinned test. Task 2 re-checks every reference to both maps before editing.
- **Prefilter encode is already parallel across probes** (research §Cost says serial). Capture still holds every probe's rows until encode, so the Lifetime premise stands.
- **`stage_key_legacy.rs` is already `#[cfg(test)]`.** It is a test oracle for the whole-section key. Retiring it removes the test oracle with the key it checks.
- **`fill` pooling uses `FILL_TOLERANCE_M`.** This is 1.5 × the region-classification epsilon, not a literal 1.5 mm. Records name the covering sides the code picks, whatever the tolerance.
- **The working-set gates have no shared trait.** The probe stage gets no `--working-set-max-size` gate. The brief bounds its peak structurally (Bounded lifetime) and proves it by test, and it asks for no gate.

- **AC 7 restated (owner, 2026-12-08).** It now reads: "Re-saving with brush and side order reversed hits every entry, and each probe's tiles equal the first build's, on a fixture whose water no brush cuts. The fixture holds coincident faces with different textures, a fill whose covering sides tie and an excluded-hull exit tie across two brushes (PR14). Water a brush cuts may re-capture after a re-save, and equals cold." Id 52's brush-order cut is left to the water-surface draft session (Block 2).

- **Task 8 path (integrating executor, 2026-12-08).**
  - **Roster indices:** no stable animated-light identity exists; the roster index is `AnimatedBakedLights` order. D folds each probe's referenced lights by rank in roster order, and the entry stores share indices as ranks (`EntryShare::ranked`), resolved through the current D on a hit. This is exact under any order-preserving renumbering, the same relative-order rule as the SDF fold, and satisfies PR13's insertion. Reordering two referenced lights misses.
  - **Mip count and prefilter key** are stored in the entry and checked at serve, not folded into I, so a flip down serves truncated chains.
  - **The id-45 table is not keyed.** `check_roster` runs on every build, so a warm build refuses what a cold one refuses.
  - **I's stable geometry digest is whole-map**, so any geometry edit re-keys every probe; records give geometry locality (reach retired 2026-12-09: see the owner ruling). Light and texture edits stay local.
  - **Cache line** keeps the `hit|miss` lead the digest tests match on.
  - **Docs** (`build_pipeline.md` step 14 and §Build Cache) still describe the whole-section entry; they update at landing.

- **Task 9 path.** `SurfaceHit` gains no offset field; `rehit` finds the triangle by scanning the face. A clean serve writes the entry under the current key and leaves the old copy to the sweep (*since fix loop 1 it moves the entry; the old copy is removed*). The fence gate covers 14 type names (*16 since fix loop 1*), not the module name, which an unrelated SH variable shares.

- **Task 10 path.**
  - **Keys.** *Retired with reach (owner ruling 2026-12-09).* R folds the effective reach. When clipped, I's geometry scope is the triangles meeting the reach box (capture point ± reach + 0.05 m). E also folds the triangles meeting one shadow box per SDF light a summary face's cells select: the hull of those faces' padded bounds and the light. An edit on a shadow segment past reach therefore moves E, not I: it re-shades with records and re-captures without. A reach at or past the level's trace distance keys as full.
  - **Clipped rays.** A clipped ray is a miss, or the leak guard when it crossed an excluded brush first, as for any ray that meets nothing. Fills lie inside the box and never clip.
  - **Projected time.** Capture time ÷ (1 − clipped share), stored in the entry's `ClipNote` and in no key. The note can be stale after an edit past reach; bytes are unaffected.
  - **Heavy test.** The AC 23 test is an in-process bin test (`probe_reach_heavy_tests.rs`), because it needs per-ray test notes. It uses an author reach of 1 m, since no probe clips at the default on its fixture.

## Owner ruling: share table in probe entries (2026-12-08)
- **Ruling: (a).** A probe entry caches its share result with its tiles, as part of the probe's shipped PRL output. The pre-brief whole-section entry stored the same bytes.
- **Declined:**
  - (b), never caching shares. Every probe an animated light reaches would recompute its shares each build, from records or by re-capture, and AC 3 and AC 9 would be reworded.
  - (b) until US8633927B2 lapses (about 2027-06), then (a).
- **Engineering reading.** The share table is per probe, not per surface point. It is finished output held in a CPU build cache and reused by key digest, not a GPU lighting cache.
- **Counsel question** 4 in `ip-check.md` stays open. The share field (`EntryShare`) stays isolated, so a contrary answer is a small change.

## Owner ruling: retire capture reach (2026-12-09)

Ruling: capture reach is retired. Every build captures every probe at full reach; `low` keeps only mover bounce as its approximation. It supersedes the Decision "Capture reach is part of bake fidelity `low`", the reach clause of the fidelity Decision, the reach invariant under the IP shape, the reach row of the surface table, and the reach half of the example commands.

Evidence (*Reach walk*, *AC 35 figures*):
- **Little clips.** At the default reach (twice the box corner) the share of all primary rays clipped was 0.7% on `stress-warren-mini-glossy`, 3.8% on a 94-probe production-style map and 1.7% on a 256-probe glossy copy of a production-style map. Rooms close inside twice the box; only small-box probes looking out through openings clip much.
- **No time saved.** Probe stage, default against full reach: production-style map 8.6 against 9.7 s; the glossy copy 18.3 against 18.0 s; the clean 128² A/B on the fixture within noise. The BVH makes long rays cheap, and each clipped ray is traced again past reach to count it.
- **No visible loss**, by owner walk and stills; but no gain to weigh it against.
- **Review cost.** Four of review panel 1's should-fix findings (1–4) live in the reach path.

Consequences:
- Removed: `--reflection-probe-reach`, its TUI row and recipe refusal, `probe_reach/` (clip, scope, summary, high-first), `ClipNote` and approximate probe marking, the reach-scoped key, and the span query and `any_hit` added only for the clip test. Entry format and stage version bump.
- Every probe keys on the whole-map triangle set, as a full-reach probe does today. Geometry locality comes from records alone: a probe priced out of records re-captures whole on any geometry edit, as at `high` today.
- `low` and `high` share probe parts: neither marks nor clips a probe.
- The dense-change cutoff reads the changed share of the map (`DenseSignal::ReflectionProbeReach` at 0.50 keeps its measured threshold; rename it if the name misleads).
- Acceptance rows 5, 15, 16, 22, 23, 26–28 and 34 are restated in *AC-to-proof*; 35 and 36 keep their recorded figures.

## Owner decisions after review panel 2 (2026-12-09)

On `review-2.md`'s five decisions, the owner took the recommendations:
1. **Orphans on an R-changing edit** (finding 1): recorded as a residual. A box-fit, bound-face or contact edit, or a removed probe, leaves the old R's entry, summary, filing and records until the sweep, and the strict tier order drains records first. Exposure is small at the 8 GiB default. A sweep that ranks unreferenced parts first needs to know which parts are live across every map sharing the cache; that is follow-up work.
2. **Distant edits through global facings** (finding 3): recorded as a residual against the stable-identity Decision. A re-save no longer moves a probe; a distant edit can, when it changes which face leads a facing (including along chains of normals under 1° apart). Locality only. Per-probe frames are follow-up work.
3. **Share report** (finding 4): stays in the entry; the counsel notes name it.
4. **`ip-check.md`**: capture reach marked retired; the Tencent '451 row gains a cross-reference and a counsel question for the share table.
5. **Undo cost**: accepted. Each probe keeps one summary and one entry, so undoing an edit or switching branch is judged like an edit. Documented at landing.

## Delegated answers
- **Probe dense-change cutoff: signal and threshold.**
  - Signal: per probe. *Since reach retired, the map's changed share (`DenseSignal::ReflectionProbeMap`).* The share was changed triangles over the triangles inside the probe's reach box, where the reach box is the capture point ± effective reach, or the map bounds at full reach. It is cheap, order-free and computed before any record is read. This follows the per-light and per-layer signals.
  - Above the threshold, that probe re-captures whole and writes whole records. This is the cold path, per probe.
  - A light edit never consults the cutoff.
  - The threshold is a new `DenseSignal::ReflectionProbeReach` arm (*renamed `ReflectionProbeMap` in task 12*) in `reach_geometry/dense.rs`. Its value is measured in task 9 on the routine fixture by the existing method: diff time against whole time, with margin on the diffing side. It started at 0.70 until measured.
  - **Measured (task 9): 0.50.** On `stress-warren-mini-glossy` at 128² (256 probes, 3428 triangles, dev, `-j 6`), a test hook marked a chosen share of triangles changed, either spread at random or as an x-sorted slab. Each warm build's capture, judge and re-shade time, summed over workers, is set against whole capture (median 44.9 s). Every PRL matched cold.
    - Spread edits break even by 0.2, lose 3% at 0.5, and lose 5–6% at 0.7–0.9.
    - Slab edits win 23% at 0.3 and 11% at 0.5, break even near 0.7, and lose 4% at 0.9.
    - 0.50 keeps the worst spread loss under 3% while clustered edits still diff. Stage wall time barely moves either way (11.7 s whole, 9.8–12.0 s diffed).
  - **Finding.** Shadow rays and shading dominate capture, so a diff or a re-shade saves little beyond the primary traces. Records gain most through probes the judge finds clean: about 3× at very small shares.
- **How probe parts pack into cache files** (built in task 7).
  - Each probe keeps up to three files under `reflection-probes/{entries,summaries,records}/`, named by key digest and written through the entry-file chokepoint (`cache/probe_parts.rs`): its encoded tiles, its sorted stable face ids, and its records as one blob. Large parts are zstd-coded by the entry format.
  - The category is never spared and never journaled, so it cannot count against `--cache-max-size` or the SH ray-record ceiling.
  - The build-start sweep under `--reflection-probe-cache-max-size` evicts record sets first, then entries and summaries together, each least recently used first. A read refreshes a part's mtime.
  - Losing any part costs that probe locality, never bytes, because every path ends in a cold capture's output.
  - No section-level memo: the section assembles from per-probe entries.

## AC-to-proof

Test names are proposed. Heavy rows are `#[ignore]`-gated, with the run command in the file.

| # | AC (short) | Proof | Status | Result |
|---|---|---|---|---|
| 1 | Prefilter byte-identical to full-scan reference at 128², 256² | `prefilter_tests::exact_prefilter_matches_full_scan_{128,256}` (retained `#[cfg(test)]` reference) | achievable as stated | pass — `prefilter_tests::exact_prefilter_matches_full_scan_{128,256}` |
| 2 | Blocks examined per output texel grow < 6× per doubling (culled or not) | `prefilter_tests::examined_blocks_grow_under_six_per_doubling` (counter of every block visited, culled included) | achievable as stated | pass — growth 5.29× then 4.72× per doubling (`examined_blocks_grow_under_six_per_doubling`) |
| 3 | No-op build: no probe re-captured, re-shaded or re-prefiltered | `probe_cache_tests::noop_build_does_no_probe_work` (counters) | achievable as stated | pass — `probe_cache_tests::noop_build_does_no_probe_work` |
| 4 | Brush edit vs brute-force segment oracle: primary-crossing re-traces exactly those rays; shadow-only re-shades; others hit | `probe_cache_tests::brush_edit_matches_segment_oracle` | achievable as stated | pass — `probe_records_tests::brush_edit_matches_segment_oracle` |
| 5 | *Restated (reach retired):* a box-fit change re-captures (PR22); the edit-past-reach halves are retired | `probe_reach_tests::box_fit_edit_recaptures`, moved beside the cache tests | restated | pass — `probe_cache_tests::box_fit_edit_recaptures` |
| 6 | Per shading input (ids 22, 25, 34, 27, 59, 23 cell, 62, texture means): sampled edit invalidates; outside summary-derived inputs hits; with records no primary ray; priced off re-captures only summary-named probes | `probe_invalidation_tests::per_input_*` (one per input, records on and off) | achievable as stated | pass — `probe_invalidation_tests::per_input_*` (nine inputs; each through `served_after`, records on and off) |
| 7 | Re-save with brush/side order reversed hits every entry, tiles equal, on the coincident/fill-tie/exit-tie fixture whose water no brush cuts (PR14, restated) | `probe_identity_tests::reversed_resave_hits_every_entry` | achievable as stated | pass — `probe_identity_tests::reversed_resave_hits_every_entry`; `stable_tie_tests::a_reversed_resave_captures_the_same_tiles` |
| 8 | Edited fill covering side re-shades/re-captures and equals cold; unedited hits | `probe_invalidation_tests::fill_covering_side_edit` | achievable as stated | pass — `probe_invalidation_tests::fill_covering_side_edit` |
| 9 | Unreached entity/light/animated light ahead of every probe hits; lowered-cap re-pick captures only the newly kept (PR13) | `probe_identity_tests::{prepended_entities_hit, cap_repick_captures_only_new}` | achievable as stated | pass — `probe_identity_tests::{prepended_entities_hit, cap_repick_captures_only_new}`. Heavy extra `probe_cap_warm_tests::glossy_map_brush_edit_and_lowered_cap_build_warm_equal_to_cold` (run 2026-12-09): all four warm builds equal cold; its last assertion, that the step changes which probe the cap drops, fails identically on main at b162312fe (fixture premise, pre-existing) |
| 10 | Placement miss changing no placement hits every entry; warnings replay | `probe_cache_tests::placement_miss_without_change_hits` | achievable as stated | pass — `probe_cache_tests::placement_miss_without_change_hits` |
| 11 | Mip-count flip up re-shades (records) / re-captures; flip down serves truncated chains; no-op after each does nothing (PR12) | `probe_cache_tests::mip_count_flips` | achievable as stated | pass — `probe_cache_tests::mip_count_flips` |
| 12 | Light + brush edit in one build does only each probe's own work (PR1) | `probe_records_tests::light_and_brush_edit_one_build` | achievable as stated | pass — `probe_records_tests::light_and_brush_edit_one_build` |
| 13 | Brush edit past dense cutoff takes cold path; light edit reaching every probe re-shades all, no primary ray, no cold path (PR2) | `probe_records_tests::dense_brush_cold_light_never_cold` | achievable as stated | pass — `probe_records_tests::dense_brush_cold_light_never_cold` (cutoff 0.50) |
| 14 | Records priced on/off/on; loss of only entry, only records, only summary cost locality not bytes (PR3, PR4, PR5) | `probe_records_tests::{pricing_on_off_on, partial_loss_*, stale_record_retraces}` | achievable as stated (PR3 per Corrections) | pass — `probe_records_tests::{pricing_on_off_on, partial_loss_costs_locality_not_bytes, stale_record_retraces, every_cold_outcome_rebuilds_from_its_record}` |
| 15 | *Restated (reach retired):* tile size changed and back hits first entries, reads no other-size record (PR11); glossy gate misses every entry | `probe_cache_tests::{tile_size_round_trip, glossy_gate_misses_all}` | restated | pass — `probe_cache_tests::tile_size_round_trip` (asserts no record read on the way back), `glossy_gate_misses_all` |
| 16 | *Restated (reach retired):* `low` and `high` share probe parts: a `high` build after a `low` one hits every entry | a cache test, `low` then `high` | restated | pass — `probe_fidelity_tests::low_then_high_shares_probe_parts_and_both_equal_release` |
| 17 | Probe cache line counts and bytes equal counters and cache tally; one priced-off warning on PR3 build 2 only | `probe_records_tests::cache_line_matches_counters` (log capture) | achievable as stated | pass — `probe_records_tests::cache_line_matches_counters`; `probe_cache_tests::cache_line_reports_hits_and_part_bytes` |
| 18 | Record and summary sizes by type; record count = primary ray count; one entry, summary and record set per probe after cold | `probe_records_tests::{record_sizes_by_type, one_part_each_per_probe}` | achievable as stated | pass — `record::record_sizes_by_type`; `probe_records_tests::one_part_each_per_probe_and_a_record_per_primary_ray` |
| 19 | Probe parts count only against probe budget; no SH verdict change or other-stage eviction; records evict first (PR21) | `cache::prune` tests `probe_category_isolated_from_sh_ceiling`, `probe_records_evict_before_entries` | achievable as stated | pass — `cache::probe_parts_tests::{records_evict_before_entries_and_summaries_least_recently_used_first, the_probe_category_stays_out_of_the_main_budget_and_the_ray_record_ceiling}` |
| 20 | Grep gate: no PRL writer, level-format, engine or renderer source names record, summary or re-shade types | `tests/probe_record_fence_gate.rs` | achievable as stated | pass — `tests/probe_record_fence_gate.rs` (three tests; scans the real PRL writer) |
| 21 | `--release` beside a warm cache: zero probe reads/writes by tally, equals `--no-cache` release (PR17) | `probe_cache_tests::release_ignores_warm_probe_cache` (`CacheTestAccess`) | achievable as stated | pass — `probe_cache_tests::release_ignores_warm_probe_cache` |
| 22 | Interactive `high` equals `--release`, glossy included; *(reach retired)* so does `low` for id 54 | `interactive_high_equals_release_glossy`, plus a `low` arm | restated | pass — `probe_fidelity_tests::low_then_high_shares_probe_parts_and_both_equal_release` builds `low`, `high` and `--release`; `interactive_high_equals_release_glossy` |
| 23 | *Retired with reach* | — | retired | retired |
| 24 | Grep gate: no production compiler source reads tile constants outside the default's definition | `tests/probe_tile_constant_gate.rs` (compiler half) | achievable as stated | pass — `tests/probe_tile_constant_gate.rs` (compiler half) |
| 25 | Pin min-blur mip index and probe cap | `level-format` test `probe_min_blur_and_cap_pinned` | achievable as stated | pass — `level-format` `min_blur_mip_holds_its_pinned_value`, `probe_cap_holds_its_pinned_value` |
| 26 | Tile flag accepts 128/256/512, refuses others; in help-sync. *Reach half retired* | parser unit tests + `help_lists_every_flag_the_parser_accepts` | restated | pass — `reflection_probe_cli_tests::the_tile_*`; `help_sync_tests::help_lists_every_flag_the_parser_accepts` |
| 27 | A recipe naming the tile bakes at that size. *Reach half retired*; a recipe naming `--reflection-probe-reach` gets the unknown-flag error | parser tests; `crates/tool` recipe bake test | restated | pass by composition — `crates/tool` `manifest::a_recipe_may_name_the_reflection_probe_tile` passes the arguments through; prl-build `a_release_bake_from_a_recipe_honours_the_tile` and `the_retired_reach_flag_is_an_unknown_argument`. No single recipe-to-bake test |
| 28 | Each TUI row writes its argument. *Reach row retired* | `tui_config` tests | restated | pass — `tui_config_tests::the_reflection_probe_tile_row_cycles_and_writes_back_in_either_build_mode` |
| 29 | Section decodes with header size at each tile size; grep gate: no production runtime source reads the constant | `level-format` round-trip per size; `tests/probe_tile_constant_gate.rs` (runtime half) | achievable as stated | pass — `tile_size_tests::a_compiled_section_decodes_with_its_header_size_at_each_tile`; `tests/probe_tile_constant_gate.rs` (runtime half) |
| 30 | *(heavy)* Raised cap: glossy routine fixture places > 256; sections byte-identical at `--jobs 1` and `--jobs 4` before decode | `tests/reflection_probe_scale_heavy.rs::jobs_determinism_over_cap` | achievable as stated; fixture named in task 2 if the mini places ≤ 256 | pass — heavy `probe_scale_heavy_tests::jobs_determinism_over_cap`, re-run 2026-12-09 after task 12 (18 min): id 54 byte-identical across job counts over the cap |
| 31 | *(heavy)* 512² peak above inputs ≤ workers × float set + encoded section; flat N→2N, grows with workers | `reflection_probe_scale_heavy` peak tests via `alloc_probe::PeakWindow` + `run_alone_in_process` | achievable as stated | pass — heavy `probe_window_tests::the_stage_peak_follows_workers_not_probes`, re-run 2026-12-09: 16.1 / 36.6 / 42.6 / 67.3 / 73.3 MiB at (probes, workers) 1,1 / 8,2 / 16,2 / 8,4 / 16,4; doubling probes adds only the section |
| 32 | Cold counters: primary rays = 4 × interior texels per probe per size; key work ≤ linear in probe count | `probe_cache_tests::{primary_rays_per_probe, key_work_linear}` | achievable as stated | pass — `probe_window_tests::primary_rays_are_four_per_interior_texel_per_probe_at_each_size`; `probe_cache_tests::key_work_linear` |
| 33 | Partly warm progress cached + fresh = total per size; stopped mid-stage leaves parts whole or absent, next build equals cold (PR18, PR19, PR20) | `probe_cache_tests::{partial_warm_progress_*, stopped_mid_stage_*, equal_placement_jobs4}` | achievable as stated (stop per Corrections) | pass — `probe_cache_tests::{partial_warm_progress_at_each_tile_size, stopped_mid_stage_leaves_parts_whole_or_absent_and_the_next_build_equals_cold, equal_placement_jobs4}` |
| 34 | Edges equal cold: no probes writes nothing; one probe hits on no-op; moved capture point re-traces every ray (PR15, PR16). *Reach edges retired* | `probe_cache_tests::edge_*` | restated | pass — `probe_cache_tests::{edge_no_probes_writes_no_entry, edge_one_probe_hits_on_noop, edge_moved_capture_point_captures_whole}` |
| 35 | Timed scale run (probe count; cold, no-op, one-brush, one-light at 128/256/512, `low` default reach and `high`, plus `--release` cold; split timers; bytes per probe) | executor runs per `testing_guide.md` §Resource bounds, figures reported | manual (measure and report) | reported (§AC 35 figures, task 11; dev, `--jobs 6`, 256 probes): probe stage at 128² cold 15.8 s, no-op 1.3 s, one-brush 11.1 s, one-light 11.2 s; at 512² cold 234.9 s, no-op 1.4 s, one-brush 183.1 s, one-light 179.6 s; 512² `--release` cold 216.2 s. Bytes per probe (entry/summary/records): 20,064/2,816/8,296 at 128², 221,459/2,954/37,205 at 512². The `low` rows ran with reach on, which changed no timing beyond noise; 256², the `high` matrix and the lit fixture were cut |
| 36 | Reach default: owner walk on glossy fixture and a water map | owner, in-engine | done 2026-12-09: no visible loss on the fixture or a production-style map; with no time saved, reach was retired (owner ruling) | done — owner walk 2026-12-09; reach retired (water-map walk moot) |
| 37 | Owner IP review | signed off 2026-12-07 | done | done — signed off 2026-12-07; counsel questions 4 and 7 in `ip-check.md` open |

## Task 8 design (integrating executor, 2026-12-08)

Per probe, two keys:

1. **Identity key `I`.** It folds everything that fixes the probe's primary rays and what they hit:
   - stage version and tracer epoch;
   - tile, supersample and capture constants;
   - the glossy gate;
   - exclusion constants, plus the floor constants when this probe reads them;
   - the section-wide colour mip count and prefilter key;
   - placement output: capture point, box, facing normal, and bound world faces as stable face ids;
   - transparent faces as stable face ids;
   - exclusion as stable ids: excluded brushes (`StableBrushId`) with their hull planes, contacts in stable order, and kept candidates' sides (`StableSideId`), planes and faces (stable face ids);
   - the static geometry's stable digest, whole map for now (tasks 9 and 10 scope it).

   `I` folds no global entity, face, brush or light index, and no id-52 piece identity (Block 2).
2. **Summary `S`.** Stored under `I`: the sorted, deduplicated stable face ids that primary rays hit, leak-guard to, or fill from. A fill names the covering side's face pool by the lit face. Under one `I` the primary rays are fixed, so `S` is exact for any build sharing `I`.
3. **Entry key `E = H(I, D)`.** `D` digests what shading can read, derived at lookup from `S`'s faces against the current sections:
   - each face's lightmap block (id 22);
   - its weight-map blocks (id 25);
   - SH base, delta and depth-tile data over the probe-grid cells its bounds touch (ids 34, 27, 59);
   - the SDF chunk cells its bounds touch, with their light lists and the lights' content in relative order (id 23, alpha lights);
   - its emissive volume and glow (id 62);
   - its material's texture key and emissive strength;
   - the animation descriptors those structures reference.

   `D` stores nothing; it is recomputed every build.
4. **Lookup.**
   - Compute `I`, then read `S`.
   - No `S` (a geometry edit, or a lost summary): capture whole, then write the entry and `S`.
   - Otherwise compute `D` and read the entry. A hit serves the tiles and shares; a miss re-captures whole (task 9 re-shades from records instead).
5. **Entry contents.** The probe's whole encoded colour chain, its distance tile, and its share result (the per-probe share entries and report the section stores today).
   - The section assembles from placement (records, bindings, source entities) plus per-probe entries in placement order.
   - On a mip-count flip down, cached chains serve truncated to mip 0.
   - **Roster indices:** PR13 needs a share table's roster indices to equal cold after an unreached animated light is inserted ahead. The worker establishes whether a stable animated-light identity exists to remap through. If none does exactly, `D` folds the absolute indices, and the shortfall against PR13 goes to the owner.
6. **Stage.** The whole-section key, `parse_cache_payload`/`cache_payload` and `stage_key_legacy.rs` retire.
   - Progress publishes cached plus fresh per probe.
   - One `[cache] reflection_probes` line reports probes hit and captured whole, with entry and summary bytes from `probe_part_tally`. Re-shade and partial counts arrive in task 9.
7. **Code layout.** New code lives in a `reflection_probes/probe_cache/` module (keys, summary, derived inputs, entry codec, lookup). `mod.rs` stays under 800 lines.

## Task 9 design (integrating executor, 2026-12-08)

The design comes from a read-only design pass and was reviewed by the integrating executor.

- **Keys.**
  - **`R`, the ray key,** is task 8's `I` less three things: the whole-map geometry digest, the capture's `max_distance`, and the shading constants, which move into `D`. Kept covering sides fold id, plane and polygon; their texture projection moves to `D`.
  - **`G`** digests the sorted triangle boxes once per build.
  - **`I = H(R, G)`** and **`E = H(I, D)`**. Task 10 swapped `G` for its reach-box digest; task 12 restored the whole-map digest.
  - **`D` gains** each summary face's vertex UVs and normal, and each kept covering side's projection, so an id-preserving texture-scale edit still reaches the key.
- **Records** are one blob per probe under `R`:
  - a 56-byte header, with stamp `G_r`, interior and counts;
  - one u32 per primary ray in capture order: 2 bits of kind, then a 30-bit fold of `StableTriangleId` (SH's truncated id; for a fill, the lit triangle);
  - per fill, one or two side words: a 31-bit fold of the distance side's `StableSideId`, plus the shading side's when it differs.
  - Sizes by kind: 4 B for a miss, hit or leak guard; 8 B for a fill; 12 B for a fill shaded by another side.
  - An unresolvable or ambiguous fold re-traces the ray.
- **Geometry snapshot (a Path addition to the packing answer).**
  - A shared `ProbePart::Geometry` part under `H(G)` holds sorted triangle boxes, 52 B per triangle. It is written once per build, before the first record set stamped `G`, and evicts in the records tier.
  - It stores geometry only, with no lighting, texture or per-light value, the shape of SH's baseline triangles.
  - The probe category stored no prior geometry, so without this part the changed set between a record's build and this one is not at hand. SH's baseline cannot serve: it sits outside the probe budget (PR21).
- **Lookup.**
  - `S` hit, entry hit: serve.
  - `S` hit, entry miss (a light edit, a mip flip up, a lost entry): re-shade from the records, judging first when the stamp is not `G`. This path never consults the dense cutoff.
  - `S` miss (a geometry edit or a lost summary): read the records, check the dense cutoff, judge.
  - No usable records (absent, or a snapshot missing or oversized): capture whole.
- **Judge, per ray.** It re-traces when the changed set crosses the primary segment, bounded by kind: miss ∞, hit at its distance, leak guard ∞, fill at the fill distance.
  - The shadow test is exact. Shading's SDF direct term takes a `visible` callback, and the judge answers it with "does the changed set cross this shadow segment". The judge therefore tests exactly the segments a cold capture traces, as AC 4's oracle requires.
  - Verdicts:
    - clean: serve the entry found under the stamp's keys;
    - shadow only: re-shade, tracing no primary ray;
    - crossing: re-trace exactly the crossing rays, then re-shade.
- **Re-stamping (executor amendment).**
  - On a clean or shadow-only verdict, the records keep their stamp `G_r` and are not rewritten. The summary and entry move or write under the current `I` and `E`, so the next no-op build finds them without reading records.
  - Records rewrite, stamped `G`, only when a ray re-traced or the probe captured whole.
  - Judging against `G_r` sees every change since `G_r`, which is conservative and exact.
  - Losing `G_r`'s snapshot costs that probe a whole capture, never bytes.
  - Superseded summaries and entries are moved, not left to crowd records out.
- **Re-shade** shares the cold path from the outcome onwards. `capture_row` takes an outcome source, either traced (optionally recording) or recorded, and both feed one `radiance_of(outcome)`.
  - Hits and leak guards re-intersect their recorded triangle (`SceneTracer::rehit`), and `SurfaceHit` gains the triangle offset.
  - Fills rebuild from their record (`Fill::distance_side`; ties go to the smallest `StableSideId`).
  - A unit test rebuilds every cold outcome from its record.
- **Pricing.** 4 B × 4 × interior² plus the header, per probe, against the probe budget less this build's entries and the snapshot. Probes in placement order keep records until the ceiling. One warning per build names the probes priced off.
- **Dense cutoff.** The dense share (now `DenseSignal::ReflectionProbeMap`) is changed triangles since `G_r` over the snapshot's triangles, map-wide. It is computed after the record header is read, before any ray is judged.
- **AC 31 (clarification).** A probe's in-flight record set is part of its per-probe working set, so the bound's shape (workers × one probe's working set, plus the section) is unchanged. The heavy peak test re-runs with records on.
- **Known costs, time only, never bytes.**
  - Before task 10, a geometry edit makes every probe with records read and judge its whole record set.
  - A leak-guard ray re-traces on any change along its line.
  - A texture rename re-traces the rays that hit that face.
- **Layout.** A new `reflection_probes/probe_records/` module holds `record`, `resolve`, `snapshot`, `judge`, `source`, `price`, `plan` and `log`. The summary type is renamed `HitFaceSummary` for the fence gate.

## AC 35 figures (task 11, 2026-12-08)

- **Setup.** Dev profile, i9-9980HK, `nice 10 --jobs 6`, under the heavy lock.
  - Each set starts from a clone of a warm base cache with `reflection-probes/` removed. "Cold" therefore means the probe stage is cold while every other stage hits.
  - Edits are cumulative: a 32-unit cube added beside `light@-3200,-1920,296`, then that light's intensity changed from 600 to 900.
  - 256 probes. Stage times are wall time; the phase times are summed over workers.
- **Matrix.** Cut by the owner to 128² and 512² at `low` with the default reach (cold, no-op, one-brush, one-light), plus a 512² `--release` cold build. 256² and every `high` run were dropped; 128² `high` results are kept as extras.

| Build | Wall | Probe stage | Capture | Judge | Re-shade | Prefilter | Cache line |
|---|---|---|---|---|---|---|---|
| 128 low cold | 32.0 s | 15.8 s | 64.7 | 0 | 0 | 15.5 | 256 whole |
| 128 low no-op | 22.3 s | 1.3 s | — | — | — | — | 256 hit |
| 128 low one-brush | 292.7 s | 11.1 s | 4.8 | 3.9 | 23.2 | 7.5 | 72 hit, 110 re-shaded, 43 partly re-traced, 31 whole |
| 128 low one-light | 221.5 s | 11.2 s | 0 | 3.3 | 31.1 | 8.8 | 52 hit, 204 re-shaded |
| 512 low cold | 251.3 s | 234.9 s | 941.0 | 0 | 0 | 420.2 | 256 whole |
| 512 low no-op | 17.6 s | 1.4 s | — | — | — | — | 256 hit |
| 512 low one-brush | 462.3 s | 183.1 s | 101.0 | 74.7 | 468.7 | 289.5 | 72 hit, 109 re-shaded, 44 partly re-traced, 31 whole |
| 512 low one-light | 397.0 s | 179.6 s | 0 | 57.3 | 579.3 | 310.9 | 52 hit, 204 re-shaded |
| 512 `--release` cold | 908.8 s | 216.2 s | 863.8 | — | — | 401.5 | no cache |
| *128 high cold* | 25.8 s | 10.9 s | 44.6 | — | — | 10.8 | 256 whole |
| *128 high no-op* | 16.0 s | 1.1 s | — | — | — | — | 256 hit |
| *128 high one-brush* | 559.4 s | 16.3 s | 6.5 | 7.0 | 32.3 | 10.2 | 74 hit, 105 re-shaded, 46 partly re-traced, 31 whole |

- **Bytes per probe** (entry / summary / records):
  - 128 low: 20,064 / 2,816 / 8,296 B;
  - 512 low: 221,459 / 2,954 / 37,205 B.
  - Records compress about 30× at 128² and about 110× at 512². The geometry snapshot is one 50,841 B part per build.
- **Findings.**
  1. **A warm edit at 512² saves about a quarter of the probe stage.** One light reaches 204 of 256 probes. Re-shade costs about 62% of capture, and every re-shaded probe is prefiltered again.
  2. **Clipping at `low` neither slows nor speeds capture on this fixture** (corrected 2026-12-08). AC 35 showed `low` slower (941 s against 864 s at 512²; 64.7 s against 44.6 s at 128² `high`), but those runs were taken at different times under different machine load.
     - **Re-time.** 128², from one warm cache, the probe stage cold each run, alternated, unthrottled, after the clip fix. Capture summed over workers: default reach 74.1 and 85.4 s; reach 0 (full) 78.7 and 83.6 s. That is within run-to-run noise (about ±7%). The section bytes differ as expected, and each config is deterministic.
     - **The clip test** (`CaptureScene::clips_ray`) cost 1.28 s of about 33 s of capture in the cloud session's measurement. Commit 8d87a91e3 now walks only the span past reach and stops at the first face (0.55 s), with the same clipped-ray count and byte-identical output.
     - **Why so little:** only 0.1–7% of rays clip on this fixture, so clipping saves little tracing here.
  3. **The SH bake dominates every warm edit build** (205–455 s), outside this brief. The probe stage is about 4% of a 128² warm edit build.
  4. **A light edit after a brush edit runs the judge** (57 s at 512²). Probes not re-traced by the brush build keep their old stamp, by design (task 9 re-stamping).
- **Path note.** Pack no longer refuses more than 256 probes. Its read-back never decoded id 54, and the section-level cache decode that did is retired. Shipped builds stay capped at placement (256).
- **Commit note.** Commit f4a49cf89 picked up task 11's in-progress `mod.rs` and `pipeline.rs` edits without their two new files; the task 11 commit adds them.

## Reach walk (AC 36), paused 2026-12-08

- **Videos blocked.** Screen Recording is not granted to the app that runs the agent's shell: ffmpeg's avfoundation input hangs, and `screencapture` fails. The fallback needs no grant: headless `--capture` stills per pose, about 3.7 s each at 720p, composed with ffmpeg.
- **Bakes.** Tile 128. A is `low` with the default reach; B is `low` with `--reflection-probe-reach 0` (full reach), so that only reach differs: `high` would also change mover bounce.
- **Maps.**
  - `stress-warren-mini-glossy`: 109 of 256 probes approximate. The most clipped: probes 36, 106, 161, 149, 148 and 22, at 7.4–9.3% of rays.
  - `e24-environment-test` (water): 3 of 13 approximate, at 0.1–0.9%.
  - `reflection-lake-test` clips nothing: its `reflection_volume` covers the hall.
- **Resume.** The scripts, routes, bake logs and the AC 35 run logs and scripts are kept on the Mac at `~/.cache/postretro-scratch/reflection-probe-bake-optimisation/` (`reachwalk/`, `ac35/`; `reachwalk/ws-symlinks.txt` lists the workspace mirror's links). The scripts hard-code the old session scratchpad path; repoint them before use. The PRLs and the cache were not kept: re-bake with `bake.sh`, which takes minutes.
- **Screen Recording** was granted on 2026-12-08 but had not taken effect without restarting the Claude app; retest after a restart. Capture A/B pose sweeps in the most-clipped probes' boxes, diff them, then compose route videos.
- **Bake B** was not built at `--bake-fidelity high`.
- **Owner walk, 2026-12-09.** `stress-warren-mini-glossy` at tile 128, built with `--glossy-reflections`, default reach against full reach: the owner saw no difference; the rooms are too small for the clip to show. Headless stills at the six most-clipped probes match to within one grey level. Start poses and stills scripts are under `reachwalk/tools/`. The water map is baked both ways but not yet walked.
- **Owner walk on a production-style map, 2026-12-09.** A private game map built with `--glossy-reflections` at the default tile: 54 of 94 probes approximate at the default reach, the most clipped at 29% of its rays. The owner saw no difference between default and full reach. Headless stills at six spots differ by at most 0.5% of pixels past 2 grey levels (one court floor; elsewhere at most 0.03%). One cold build each way: the probe stage took 8.6 s at the default reach against 9.7 s at full reach (Capture summed over workers 38.9 against 46.1 s), out of about 3 min for the whole build; single runs, the second under reviewer load.
- **Glossy copy of a production-style map, 2026-12-09.** Every upward world face retextured to a glossy material; 139 of 256 probes approximate, 1.7% of all primary rays clipped. Probe stage 18.3 s at the default reach against 18.0 s at full reach. A generated 17 s walkthrough at 30 fps rendered pixel-identical frames from both bakes, but the route never came within 160 m of a heavily clipped probe. Stills at the five most-clipped probes moved at most 0.5% of pixels past 2 grey levels, none past 16.

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | **First slice: split timers and the exact prefilter on today's stage.** Add capture, prefilter and encode timers, logged and in the Build Summary. Rewrite `prefilter_mip` to visit only candidate blocks via a direction-binned lookup, keeping today's taps, cutoff test and row-major block order. Keep the full scan as a `#[cfg(test)]` reference. Take tile size as a parameter so tests run at 256². Measure the split on `glossy-reflections-test` at 128², and the prefilter alone at 256² in process. If the cost model is wrong, report before task 8. Proves 1, 2 | integrating executor | — | built; AC 1–2 pass; premise false (see Block) |
| 1b | **Tune the exact prefilter at small tiles** (owner ruling). Cut per-texel lookup overhead: per-mip node floors, no per-node `cos`, no per-texel allocation, and an in-order walk or cheaper ordering in place of the sort. Bytes stay equal to the full scan, and AC 1–2 must still pass. Measure-and-report: the result is the figure at 128²–1024², not a gate | integrating executor | 1 || done. Per-mip floors removed the per-node `cos`; the walk allocates nothing per texel; 2×2-block leaves. The sort stays: removing it would save about 1 ms at 128², 3%. Per probe, exact vs scan, the median of 3 runs: 128² 37 vs 33 ms (+13%), 256² 207 vs 204 ms (even), 512² 1.07 vs 1.28 s (−16%), 1024² 5.3 vs 11.2 s (−53%). Blocks tested grow 5.29× then 4.72×. AC 1–2 pass |
| 2 | **Glossy fixtures.** Swap glossy `_p`/`_s` textures into floors, walls and ceilings of `stress-warren-mini` and `stress-warren-lit`, in place, as new maps beside them. Re-check every reference to both maps first. Record each one's glossy census probe count here. Name a >256 fixture if the mini falls short | delegated worker (content only) | — | done: `stress-warren-mini-glossy` census 346 groups. Placement derived 531 probes, capped to 256 (275 dropped). Cold build 16:46 dev; lit-glossy created, not built |
| 3 | **Behaviour-preserving splits.** Move `Args` and `parse_args_from` out of `main.rs` into a module, re-pointing `help_sync_tests`. Move TUI rows out of `tui_config.rs`. `mod.rs` stays under 800 by placing new code in submodules | integrating executor | — || done: `args.rs` holds `Args`, `--help` and `parse_args_from`, and `help_sync_tests` reads it; `main.rs` is 3269 lines. `tui_config.rs` is 576 lines, with drawing in `tui_config_draw.rs` and tests in `tui_config_tests.rs`. The full `prl-build` bin suite passes (3257) |
| 4 | **Authored tile size.** Make tile size a stage input in place of every compiler read of `TILE_INTERIOR`, `CAPTURE_MIP0_TEXEL_ANGLE`, `REFLECTION_PROBE_TILE_DIMENSION`, the header write and the keys. Add `--reflection-probe-tile`, a three-value cycling TUI row, and recipe pass-through. Add the pin test and the grep gates. Proves 24–26 (tile half), 27 (tile half), 28 (tile half), 29 | integrating executor | 3 || done. `ProbeTile` (`reflection_probes/tile.rs`) is the one default and an input on `ReflectionProbeInputs` and `CaptureScene`. Tests read the default through `reflection_probes_test_fixtures`. Proofs: `reflection_probe_cli_tests` (26, 27 prl-build half), `postretro-cli` `a_recipe_may_name_the_reflection_probe_tile` (27 recipe half), `tui_config_tests::the_reflection_probe_tile_row_*` (28), `tile_size_tests` (29, plus the key), `tests/probe_tile_constant_gate.rs` (24, 29 runtime half), level-format `min_blur_mip_holds_its_pinned_value` and `probe_cap_holds_its_pinned_value` (25). The bin suite passes (3265) |
| 5 | **Per-probe pipeline, bounded lifetime.** Run capture → prefilter → encode per probe on workers, releasing float rows. Assemble the section from encoded parts. Fix the colour mip count from placement before capture. Proves 30, 31, 32 (ray counter) | integrating executor | 1, 4 || done. `capture_probes` runs probes a governor-wide window at a time: rows in parallel, then each probe prefiltered and encoded, its float rows released. The output buffers are sized exactly. Proofs: `probe_window_tests::the_section_is_byte_identical_whatever_the_window`, `primary_rays_are_four_per_interior_texel_per_probe_at_each_size` (32, ray half). Heavy `the_stage_peak_follows_workers_not_probes` (31), run 2026-12-08, peak above inputs at 512²: 1 probe/1 worker 11.9 MiB (section 0.8); 8/2 28.2 MiB; 16/2 34.2 MiB; 8/4 50.4 MiB; 16/4 56.4 MiB. N to 2N grows by exactly the section (6.0 MiB). It covers no cache write yet; task 8 re-runs it with per-probe entries. Row 30 needs a test seam that takes the in-memory section before pack (pack validates through `from_bytes`, which refuses past 256), so its test is written in task 11 |
| 6 | **Stable-identity ties.** Give brushes and brush sides stable identities, built on `SourceSideDigest` and burying's per-brush digest. Re-tie `hit_order`, `nearest_on_face`, `nearest_held` and `tied_slots`, then placement and the key's global indices. The SDF selection keeps light order: fold relative light order only. Bump the capture stage version. Groundwork for 7, 9 | integrating executor | 5 || done (Block 2 resolved: AC 7 restated, id 52 untouched). `brush_identity.rs` adds `StableSideId` and `StableBrushId`. Closest hit ties on `triangle_id`, the fill on `face_id`, and excluded contacts and tied slots on `StableBrushId`. Placement sums capture points over faces in content order, from each polygon's least corner. Capture stage v19, placement v4. Proofs: `hit::tests::hits_at_one_distance_go_to_the_smaller_stable_triangle_*`, `capture_fill::tie_tests::*` and `stable_tie_tests::excluded_contacts_*` each fail with the old index tie restored; `stable_tie_tests::a_reversed_resave_captures_the_same_tiles` is an integration check with the pillars beside the pool |
| 7 | **Probe cache category.** Add a separate category and budget `--reflection-probe-cache-max-size` to `StageCache` and the prune sweep. Records evict first within it. Add a per-category access tally and test counters, and refuse the flag in recipes. Proves 19 | integrating executor | 3 || done. `cache/probe_parts.rs`: `get_probe_part`, `put_probe_part`, `prune_probe_parts` and a per-part read/write tally. `--reflection-probe-cache-max-size` (default 8 GiB) is swept at build start in `construct_stage_cache`, and `TOOL_OWNED_ARGS` refuses it. Proofs: `cache::probe_parts::tests::*` (19), `reflection_probe_cli_tests::the_probe_cache_budget_*`, `postretro-cli` `a_recipe_naming_the_reflection_probe_cache_budget_is_refused` |
| 8 | **Per-probe entries and hit-face summaries, no records yet.** Key each probe on its placement output (capture point, box, bound faces' content, never id-52 piece identities) plus the stable-identity content its rays and shading reach. Store the summary and derive inputs when comparing builds. Retire the whole-section key and `stage_key_legacy.rs`. Serve truncated chains on a mip-count flip down. Add the probe cache line and progress units. Proves 3, 7, 9, 10, 11 (no-records half), 15 (tile and gate), 21, 32 (key work), 33, 34 (cache edges), 6 (priced-off half) | integrating executor | 5, 6, 7 | done (share field pending the owner's IP ruling, below). `reflection_probes/probe_cache/`: `identity` (I), `summary` (stable face ids only), `derived` (D, never stored), `entry` (whole chain, distance tile, `EntryShare`), `lookup`. The whole-section key, its payload and `stage_key_legacy.rs` are retired; stage v20. Proofs: `probe_cache_tests::{noop_build_does_no_probe_work, placement_miss_without_change_hits, mip_count_flips, tile_size_round_trip, glossy_gate_misses_all, release_ignores_warm_probe_cache, key_work_linear, equal_placement_jobs4, partial_warm_progress_at_each_tile_size, stopped_mid_stage_*, edge_*, cache_line_reports_hits_and_part_bytes}`, `probe_identity_tests::{reversed_resave_hits_every_entry, prepended_entities_hit, cap_repick_captures_only_new}`, `probe_invalidation_tests::per_input_{lightmap, weight_maps, sh_base, sh_deltas, depth_tiles, sdf_cell, area_glow, texture_key}`. Heavy peak re-run with entry writes, 512²: 1/1 11.9 MiB, 8/2 28.3, 16/2 34.3, 8/4 50.5, 16/4 56.5; N to 2N still adds exactly the section. The bin suite passes (3304); clippy clean |
| 9 | **Primary-ray records and re-shade.** Write records per the IP fences. Price them against the probe budget, with a warning. Light edits re-shade, re-tracing shadow rays only. Geometry edits re-trace rays crossing a changed triangle's padded box. Add the per-probe dense cutoff and measure its threshold (Delegated answers). Re-shade on a mip-count flip up. Proves 4, 6, 8, 11, 12, 13, 14, 17, 18, 20 | integrating executor | 8 | done. `reflection_probes/probe_records/`: `record`, `snapshot`, `resolve`, `judge`, `source`, `price`, `plan`, `cache_line`; stage v21. Proofs: `probe_records_tests::{brush_edit_matches_segment_oracle (4), light_and_brush_edit_one_build (12), dense_brush_cold_light_never_cold (13), pricing_on_off_on, partial_loss_costs_locality_not_bytes, stale_record_retraces (14), cache_line_matches_counters (17), one_part_each_per_probe_and_a_record_per_primary_ray (18)}`, `probe_invalidation_tests` records half (6) and `fill_covering_side_edit` (8), `probe_cache_tests::mip_count_flips` records half (11), `tests/probe_record_fence_gate.rs` (20), `every_cold_outcome_rebuilds_from_its_record`. Heavy peak, 512², records on: 1/1 16.1 MiB, 8/2 36.6, 16/2 42.6, 8/4 67.3, 16/4 73.3; about one record set (4.2 MiB) per probe in flight, and N to 2N still adds exactly the section. Dense threshold measured at 0.50 (Delegated answers). The bin suite passes (3322); clippy clean |
| 10 | **Capture reach at `low`.** Compute effective reach from the box corner and the flag, clip primary rays only, and fold it into the key. A `low` build reads the `high` entry first. Mark probes approximate with a projected time. Add `--reflection-probe-reach`, its usage errors, its `TOOL_OWNED_ARGS` refusal, and the low-only TUI row. Proves 5, 15 (reach), 16, 22, 23, 26–28 (reach half), 34 (reach edges) | integrating executor | 8, 9 | done. `reflection_probes/probe_reach/`: `mod` (`CaptureReach`, `ProbeReach`, box corner), `clip`, `scope`, `summary`, `high_first`; stage v22, entry `RPE2` with a `ClipNote`. Proofs: `probe_reach_tests::{edit_past_reach_recaptures_nothing, shadow_segment_past_reach_reshades_with_records, shadow_segment_past_reach_recaptures_without_records, box_fit_edit_recaptures, reach_boundary_equals_cold (5), reach_change_misses_moved_only (15), high_after_low_reads_no_low, low_after_high_serves_high, reach_grows_with_records (16), interactive_high_equals_release_glossy (22), box_wider_than_reach_keeps_walls (23), edge_* (34)}`; CLI `the_reach_flag_*` (26, 27); `tui_config_tests::the_reflection_probe_reach_row_*` (28); `postretro-cli` `a_recipe_naming_the_reflection_probe_reach_is_refused` (27). Heavy `probe_reach_heavy_tests::clipped_glossy_capture_differs_only_past_reach` (23) passes, about 63 s: `glossy-reflections-test` at reach 1 m, 9 of 10 probes read past reach and exactly those 9 are marked; 2149 distance texels and 216 mip-0 blocks differ, all past reach. At the default reach no probe clips on that fixture. The bin suite passes (3343); clippy clean |
| 11 | **Heavy runs and the manual scale run.** Run rows 23 (heavy), 30 and 31, then the timed scale run on the lit fixture (row 35). Report the figures; they set no gate | integrating executor | 2, 10 | done. AC 30: `probe_scale_heavy_tests::jobs_determinism_over_cap` (bin test, via the `#[cfg(test)]` `section_tap`) places 532 probes; id 54 (29,272,650 B) is byte-identical at `--jobs` 1, 4 and 6. AC 31 unchanged since task 9. AC 35 ran on `stress-warren-mini-glossy`; the lit fixture projected about 3 h per cold build. The matrix was cut to 9 builds by owner ruling. Figures are under *AC 35 figures* |
| 12 | **Retire capture reach** (owner ruling 2026-12-09). Remove the flag, TUI row, recipe refusal, `probe_reach/`, `ClipNote`, approximate marking, the reach-scoped key, high-first and the clip-only span query. Key every probe on the whole-map set; `low` and `high` share parts. Bump the entry format and stage version. Restate tests per the restated rows. Proves 5, 15, 16, 22, 26–28, 34 (restated) | delegated worker | 11 || done. Reach removed: flag, TUI row, recipe refusal, `probe_reach/`, `ClipNote`, approximate marking, the reach-scoped key, high-first, `SpanRay`/`span_query`/`any_hit` (`conservative_span` folded back into `conservative_entry`). Keys: I = H(R, whole-map G), E = H(I, D); task 9's `Judge { summary_hit }` restored. Entry `RPE3`; stage v23 (22 retired). `DenseSignal::ReflectionProbeReach` renamed `ReflectionProbeMap`, 0.50. Also fixed from review 1: #10 (tile flag sets `quality_flag_supplied`), and drift in `args.rs`, `probe_tile_constant_gate.rs`, `entry.rs`, `shading.rs`, `hit_tests.rs`, `placement_memo.rs`. Proofs: `probe_cache_tests::box_fit_edit_recaptures` (5), `tile_size_round_trip`, `glossy_gate_misses_all` (15), `probe_fidelity_tests::low_then_high_shares_probe_parts_and_both_equal_release` (16, 22 `low` arm), `interactive_high_equals_release_glossy` (22), `reflection_probe_cli_tests::the_retired_reach_flag_is_an_unknown_argument` (27), `edge_*` incl. PR16 re-shade half (34). The bin suite passes (3326); gates pass; clippy clean for the compiler and `postretro-cli` |

Task 2 can run concurrently with tasks 1 and 3: it touches content only. Every other task runs on the feature branch in sequence.

Each task commits with its `plan.md` row update, after focused tests. Disk is checked after each task (15 GB floor).
