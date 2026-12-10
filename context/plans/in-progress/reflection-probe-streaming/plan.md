# reflection-probe-streaming — plan of record

mode: resumable
status: approved
read at: d1c68c7bd

Runtime crates are unchanged since the brief's runtime read (f3fccfc6f) but for one level-format test; compiler probe code changed only slightly since 374829657 (cache lookup, record snapshot). Every symbol cited by Decisions and Path was re-read at d1c68c7bd. No Decision premise is false.

Every worker brief carries `ip-check.md` §Invariants verbatim, and review checks the diff against them.

## Resume notes (updated 2026-12-10, Task 11 in progress)

### Where things stand
- Tasks 1–10 are built and committed. Task 11's review loop is running.
  - Review round 1: nine reviewers. Fixes are in 77663c762 (logic), e11986d65 (mover goldens recaptured) and 9b48c8219 (comments, changelog, dead code).
  - Review round 2: one solo reviewer on those fix commits. No must-fix. Its findings below are fixed in the commit after 69c80ba5b: B1 counts drawn world probes undemanded without a camera cell (warn once; capture report `undemanded_without_cell`), B2 gives the no-cell warnings their own flag, B4 removes the read counters and gates the miss/yield counting to tests (a capture's preload never counts misses, so a report field would always read 0), B5 warns once.
  - Full preflight after round 1 (before the round-2 fixes): fmt, clippy, release, crate graph and both reducers pass; tests 20,407 passed, 1 failed: `telemetry_run::an_engine_run_writes_the_sink_and_brackets_its_exit` hit its 30 s exit timeout under full-suite load and passes alone (2/2).
- Preflight script: `/private/tmp/claude-501/s/352286250511/scratchpad/preflight.sh` (summary in `…/scratchpad/preflight/summary.txt`, one `<step>.txt` per step; the scratchpad can vanish on reboot). After round 2 the heavy streaming tests passed again: the session walk (fit set 88, 82 resident after 12 settling frames, 0 refused; 47 installs past id 256, highest 525) and the streamed capture (0 px against all-resident at four yaws).
- Review round 3: one solo reviewer on ce706f7d3. No correctness finding. It found wording only: the undemanded-without-cell count is an upper bound, because with no cell the distance test cannot run; production docs still mentioned test-only miss counting; the B5 log said "per level"; `ProbeDrainPlan.dropped` was write-only. These are fixed in the commit after ce706f7d3.
- Final gate green at 1196ff77c; AC-to-proof has its result column. Then: Task 12 measurements (Mac run dispatched) and manual handoff → report and wait for "land the plane".

### Round-2 findings (fixed)
- 🟡 **B1.** When a session or capture starts outside any camera cell (exterior or solid, no held cell yet), `probe_streaming/controller.rs` `update` gives `baked_cell = None`. `demand.rs` `ClassDemand::rebuild` then skips EVERY world probe, drawn ones included.
  - Effect: an exterior capture pose draws glossy faces unbound in stream mode, while all-resident draws them, and nothing reports it. Before fix 7 this case over-demanded from the exterior cell's huge box.
  - Using the camera point is forbidden (IP invariant 4).
  - Planned fix: keep "no world demand without a camera cell". Count the drawn world probes left undemanded for that reason, log it once, and put the count in the capture report's probe block. Record this as a known limit: probe parity holds only for poses inside a camera cell.
- 🟡 **B2.** `controller.rs` `recompute` (~294-306) sets `refusal_warned = true` before the "no camera cell yet" warning branch. A later real-cell overflow ("the level's {class} bound is past its pool") then never logs.
  - Fix: a separate flag for the no-cell message.
  - Test: an exterior first frame, then a real-cell overflow, must still warn.
- 🟢 **B4.** State that is written but never read in non-test builds:
  - `ProbeReads.counters` (`reads.rs` ~70-92, incremented at ~176, 180, 221, 286): its reader was deleted. Remove it.
  - `ProbeResidencyCounters` (controller): updated every frame, but `counters()` is `#[cfg(test)]`. Surface the miss and yield counts in the capture report's probe block (cheap and useful), or gate the counting to tests.
- 🟢 **B5.** `session/probe_residency/renderer_drain.rs`: the no-record rollback warns on every drain with no throttle. Warn once.
- Noted, no change: a probe flipping between mandatory and band before its read drains costs one discarded read per flip, bounded by permits. The probe drain now stages through the frame uploads pool, which keeps at most 4 MiB, so 8–32 MiB drains at 512 allocate one-off staging buffers. Capture both in the Task 12 drain measurements.

### For the owner at report time
- **Docs at landing (step 1).** `resource_management.md` §5.1, §5.3 (five ledger rows per pool, now slot-sized; the streamed-probes paragraph becomes built), §5.4 (Cap and Colour mips); `rendering_pipeline.md` §4 ("Planned reflection-probe residency" becomes built; a third streamed family), §7.3a (table header 32 B with `reach`; the slot map; fades; IP rules), §7.8, §10; `build_pipeline.md` id 54 v4 (66 B header, 400 B record; world region in TILE-INDEX order, packed 2×2 only in the runtime pool, per the Corrections), the stage list, PLACEMENT_VERSION 5, and the resident-edit refit; `boot_sequence.md` §1 (probe settle answer, Settling line fields, timeout text); `large-map-spatial-residency.md`.
- **Exterior poses (B1; owner ruled it a content rule), for `rendering_pipeline.md` §7.3a, the capture docs and `docs/level_design.md`.** Stream and all-resident probe parity holds only for poses inside a camera cell. Before a camera cell is held (an exterior or solid start, or an exterior capture pose), no world probe is demanded. The capture report's `undemanded_without_cell` field gives an upper bound on the probes affected.
- **IP wording.** Invariant 4's list of allowed inputs omits the main view's visible cells, which demand reads, as the signed-off design intends. Restate it when §7.3a's IP rules are written. Phrase the sums pass's bounded cost as a RESULT of streaming, never its criterion (invariant 14).
- **Outside this brief:**
  - PR #743 (E16) broke the `observability` feature, because `observability/driver.rs` builds a `SimCommand` without `attack_mode_press` and `attack_mode_selector`. This blocks `headless_byte_identity`.
  - On the probe frame fixture the renderer's FIRST level install draws 752 px differently from later installs, on both paths. It predates this branch; tests warm up with one install.
  - `uploads::tests::two_frames_in_flight_reach_a_bounded_staging_steady_state` is load-flaky in the full suite and passes alone (3/3).
  - The windowed `telemetry_run` tests time out while the display sleeps.
  - The mover goldens have always been Mac-only: closet low cold fails on Windows at d1c68c7bd, so the whole-PRL hash differs by platform in sections this branch does not touch. Windows also has path-separator allowlist bugs in three gate tests (`no_prl_writer_reads_ray_records`, `probe_tile_constant_gate`, xtask `mover_shot_gates`).
  - The W14 heavy test's `assert_ne!` was removed, because its fixture's step never changed the smallest probe (fails on main too).
  - `playback_ring_times_marked_drain_and_frame_encoders_on_the_gpu` needs `TIMESTAMP_QUERY_INSIDE_ENCODERS`, which this Mac lacks.

### Lessons for whoever resumes
- **Never share `CARGO_TARGET_DIR` between two checkouts of this workspace.** Workspace crates collide, and a later build hit stale `foundation`/`entities` artifacts. Give a worktree its own target, and delete it afterwards.
- **Copied test binaries fail.** `prl-build` finds its helper binaries beside its own executable, so a copied test binary fails at data-script compilation. Run test binaries from `target/debug/deps`.
- **`cargo test` stops at the first failing test binary.** Use `--no-fail-fast` in the gate, or later crates never run.
- **Disk.** `target/debug/incremental` grew to about 32 GB over a few tasks. Clear it whenever free space is under 15 GB. The census work dir `…/scratchpad/fit-census` (21 GB; per-map caches stopped after placement, so its `out.prl` files carry no probe tiles) is reusable for the Task 12 cold and warm stage-time runs; delete it at landing.
- **Built stress PRL.** `content/dev/maps/stress-warren-mini-glossy.prl` is untracked, built with `--glossy-reflections`, and has 532 world probes. Heavy tests take `GLOSSY_STRESS_PRL=<its absolute path>`. Session walk: `cargo test -p postretro-engine --bin postretro-engine -- --ignored stress_heavy_tests`. GPU capture parity: add `POSTRETRO_SH_STREAMING=sync-proof POSTRETRO_REQUIRE_GPU=1`, `--features capture -- --ignored probe_stream_heavy_tests --test-threads=1`.
- **Census and fit heavy tests.** Census: `POSTRETRO_PROBE_FIT_CENSUS_MAPS=<abs.map,…> POSTRETRO_PROBE_FIT_CENSUS_JOBS=16 POSTRETRO_PROBE_FIT_CENSUS_WORK=<dir> cargo test -p postretro-level-compiler --bin prl-build -- --ignored probe_fit_census --nocapture --test-threads=1`. Fit determinism (18 min): `… -- --ignored jobs_determinism_over_cap`.
- **Mover goldens.** They hash the whole PRL. Recapture (`POSTRETRO_CAPTURE_MOVER_GOLDENS=1`) only after a per-section A/B shows the intended section alone moved, and note the recapture in the file's history comment.
- **Worker briefs.**
  - Paste `ip-check.md` §Invariants verbatim into every worker brief.
  - A sweep worker must be told to stay in this brief's files: a regex sweep once stripped other plans' P/AC tags, and those hunks were reverted.
  - Staged wiring left a module-wide `allow(dead_code)`. Removing it exposed about 20 items, now gated by `#[cfg(test)]` or `capture`, or deleted. Do not reintroduce a blanket allow.
- **One writer at a time.** Exactly one writer on the tree at a time worked well. Tasks ran sequentially on the branch, because cold worktree builds cost too much disk.

## Owner rulings
- **Capacity checkpoint (2026-12-09):** world-face ceiling 1024 (one array at four tiles per layer); water ceiling 256; reflection distance 24 m "for the start", fading over 18–24 m. On the census maps every class's fit set fits its ceiling at 24 m (worst: showcase world 538), so no probe drops. The distance gets re-judged by the manual walk (AC 38).
- **Exterior poses are a content rule (2026-12-10).** A camera outside every cell demands no world probes, and that is not an engine bug: a designer wraps a hull around vista or exterior content. The landing docs state it as authoring guidance; the capture report's `undemanded_without_cell` flags a pose that breaks it.
- **Glossy gate lifts (2026-12-10):** with streaming built, `prl-build` makes glossy reflections the default. The flag stayed off only until streaming made glossy reflections safe at production scale. Implementation: default on, `--no-glossy-reflections` opts out (matching `--no-cache`/`--no-tui`), and `--glossy-reflections` is removed with every caller fixed. `docs/` and the FGD help may now describe glossy reflection, and the changelog says it is on by default. At landing, `resource_management.md` §5.4 Gate and `build_pipeline.md` CLI flags are rewritten. This is queued as Task 12b, after the Mac measurements, so a compiler rebuild does not skew their stage times.

## Corrections
- `research.md` "records 348 B" → a v3 record is 396 B (six lobes; `level-format` `reflection_probes/wire.rs` `PROBE_SIZE`). Planning around it by using 396 B (and v4's size) in CPU-memory figures and the byte meter.
- `research.md` "`stress-warren-lit-glossy` is unbuilt" → `content/dev/maps/stress-warren-lit-glossy.map` exists with a README. The census uses it as is.
- Path "the decoder and `probe_layers_distinct` require layers to permute 0..count" → the decoder checks layers inline (`wire.rs` `from_bytes`); `probe_layers_distinct` is render-cpu's private copy behind `usable_probe_section`. Both move: the decoder validates per-class tile indices against their regions, and render-cpu's gate splits into a records-and-bindings check plus per-pool install checks.
- Path "usable id 51" names no existing predicate → the runtime uses `CellResidencySetSection::has_camera_sets()`; the compiler's SH bound uses `camera_cell_count() == cells.len() && !camera_cells.is_empty()`. Planning around it by adding one level-format predicate, the compiler's stricter form, used by the probe fit and by the loader's empty-relation-and-zero-bounds reading. The meaning is unchanged: a level without that id 51 keeps the level-wide cap.
- Path "the probe stage already runs after `run_cell_residency_set`; id 51 and the runtime cells are at hand" → they are in scope in `pipeline.rs` (id 51 from `run_cell_residency_set`, cells and partition in `CellPartitionPlan`), but `ReflectionProbeInputs` carries neither. Planning around it by adding both as probe-stage inputs. They fold into `placement_key` as the brief's Path says. `reflection_probes/mod.rs` is at 752 lines and splits first (Task 3).
- Path "pins come from `CellPartitionPlan` (`pinned_cell_ids`)" → `pinned_cell_ids` lives on `CellPartitionPlan.streaming_hints` (`ResolvedStreamingHints`). Id 49 widens a pin to its cluster through `cluster_id_for_cell` (`cluster_directory_bake.rs`), and members come from `partition`'s `member_start..member_end`. The fit widens pins the same way.
- Path "`prl_world_probe_stream.rs`" sits in the renderer → it is in `level-loader`. Today the overlay's world probe stream is built from the raw section, not behind `usable_probe_section`, and probes bind only when `level_probe_section` yields resources. Stream mode gates the overlay through the same records-and-bindings check as fluid.
- Decision "dev Performance tab" (byte meter joins it) → the tab today shows only a "Lightmap memory" header, with no SH row. Planning around it by adding a probe section beside the lightmap one. That fulfils the row as written.
- Acceptance "Grep gate" and "Budgets" (overlay, floor march) → no precedent test exists for a residency-off-wire grep gate or for overlay and floor-march binding limits. Planning around it by writing them fresh in the shape of `pipeline_budget_tests.rs`.
- Miss policy, planar probe fill: the mirror's probe fill is not a separate shader gate. The planar layer is read through `fluid_reflection_screen_layer` after `fluid_reflection_gate` in `fluid_surface.wgsl`, so resolving a non-resident probe to the no-probe sentinel before that gate drops probe term, SSR and planar fill together. The brief's claim holds through this route. Planar candidacy (`PlanarCandidates::from_volumes`, `face_binds_probe`) keeps reading bindings.
- `resolve_lightmap_block` is a WGSL function (`lightmap_sample.wgsl`), not Rust. The probe resolve follows it in the vertex stage.

- Path order "Tasks 3 and 4 concurrent; format alone in Task 4" → section 54's struct has about 60 consumers across level-format, the compiler, level-loader, render-cpu, the renderer and the app. A format-only Task 4 would leave the tree unbuildable until Task 6. Planning around it: Task 3 runs first, sequentially. Task 4 then takes v4 end to end with no residency, keeping every commit green:
  - The compiler writes per-class tiles by slicing the chain it already prefilters: water mip 0 at the authored edge; world from the minimum-blur mip down, which is the authored edge halved.
  - The world distance tile is resampled from the full one, border re-wrapped (Task 4 correction below).
  - The runtime builds one array per class and reads each at its own edge, with the glossy mip index offset by the minimum-blur mip.
  - Readers stay indexed by level probe id, and the cap stays, until Task 6.
  Decisions and Acceptance are unchanged.

- Task 4, "the world distance tile is the exact 2×2 mean" → false. Each mip keeps its own 1-texel border, so interiors do not halve (126 → 62 at 128², 254 → 126 at 256², 510 → 254 at 512²). Planning around it with an area-weighted footprint resample with integer overlap weights. The weights sum to 1, the sum is taken in f64, and it is exact for affine fields, so inverse-L1 walls still reconstruct. Where grids align it equals the 2×2 mean. A miss (0) averages in as 0, and a footprint missing everywhere stays 0. The border is re-wrapped by the octahedral rule.
- Task 4 interim tables: until Task 6, the renderer packs one table per class, both indexed by level probe id. The table header's `w` word carries the class's first authored mip: 0 for water, 1 for world. The sums pass binds the water table; both tables carry identical light rows, so this is equivalent.
- Memory ledger rows split per class: `probe_colour`, `probe_distance` and `probe_share_table` now mean water; `probe_world_colour`, `probe_world_distance` and `probe_world_share_table` are added; `probe_sums` is shared. `resource_management.md` §5.3 names four rows and one table, and is updated at landing.

- Task 5, "bump `STAGE_VERSION`" → the fit changes the placement memo's key and output, which `PLACEMENT_VERSION` versions (now 5). `STAGE_VERSION` versions per-probe capture entries; bumping it would re-capture every probe with no content change and break AC 12. Planning around it by leaving `STAGE_VERSION` at 24.
- Task 5, AC 7 "every kept probe lists at least one cell": a probe whose bound faces touch no runtime cell is dropped by the fit, with a warning, before the ceiling loop. This only happens on a level with a usable id 51. It is a clarification that keeps AC 7 true as written; no shipped content hits it on the census maps (0 such probes).
- Task 5, interim runtime: the decoder now accepts any probe count; render-cpu's gate still refuses more than 256 until Task 6. Such a level loads without probe reflections and logs one warning.
- W14 heavy test: on `glossy-reflections-test` (usable id 51, every probe in camera cell 20's set) the fit picks the globally smallest probe, as the cap did, and the fixture's step brush does not change which probe that is. Its `assert_ne!` was removed, with the reason in the test. The test still proves warm = cold across a brush edit and a lowered ceiling. Restoring the property needs a step that really changes the smallest bound area. Reported to the owner.

- Task 6 clarifications:
  - The water table stays the fluid uniform and also gains `STORAGE` usage, because the shared sums layout reads tables as storage. Fluid fragment bindings are unchanged.
  - The id streams were never rows in the probe report; they stay under their fluid and glossy meters. The probe ledger now has five rows per pool: colour, distance, table, sums and map.
  - A section with unusable tiles in one class now loads with that class's pool empty and its faces unbound; before, the whole section was dropped.
  - World taps snap the tile-local texel to 1/256 before adding the slot's origin, so reads are bit-identical at any slot. That shifts a tap by at most 1/512 texel against Task 4, within every glossy test's tolerance; water is unchanged.
- Map encoding: one `u32` per level probe id, `RESIDENT (1<<31) | slot`, else 0, so a zeroed map reads all non-resident. Readers resolve in their vertex stage to a flat slot or the `u32::MAX` sentinel.
- Outside this brief: PR #743 (E16, merged in at ef75f216c) added `SimCommand.attack_mode_press` / `attack_mode_selector` without updating `crates/postretro/src/observability/driver.rs`, so the `observability` feature does not compile (blocks `headless_byte_identity`). This is the E16 branch's defect; it is reported to the owner, not fixed here.

- Task 7 choices:
  - Install time lives in the per-level-id map entry, `[RESIDENT|slot, installed f32]`. One write sets both, so the fade start lands in the submission that makes the probe readable, and no binding is added.
  - Each reader's vertex stage computes the fade and passes it flat.
  - Settled installs store a finite sentinel, `-1e30`.
  - Install fade is linear over 0.25 s. The distance fade is `1 − smoothstep(0.75·D, D)`, so neither band edge kinks while walking; D = 0 degrades to a step.
  - The table header grows to 32 B, with `reach` (D and fade start) at offset 16; water writes 0. The water table is 61 472 B.
- Scene clock: the fades read the frame uniforms' `time`, which is level-relative `script_time`. It never runs backward within a pool's life, and the dev time freeze holds it. The pause menu does not stop `script_time`, so a fade runs on behind pause; that follows the clock as it is.
- Task 9 must pass the CURRENT frame's `script_time` to `ProbeInstallMode::Play`, or the install frame shows weight dt/0.25 instead of 0.

- Task 9 choices:
  - Probes are ONE resource (`StreamResource::ReflectionProbe`) with per-class items keyed `probe*2 + class`, matching the brief's "a third resource".
  - The two-resource seams are `PerResource<T>` arrays; the drain tie-break order at equal class is SH, lightmap, probe.
  - Probe tiles are raw, so they skip the decode pool; the route checks each distance tile on the issuer thread.
  - Eight consecutive rolled-back drains, or a renderer with no stream pools, decline probe streaming for the level, as the lightmap does. Resident probes keep drawing and the rest draw unbound.
  - Stream mode reads section 54's header and records prefix once, and keeps no tile bytes. The loader test checks the exact bytes read.
- Outside this brief, pre-existing: on the probe frame-test fixture, a renderer's FIRST level install draws 752 pixels differently from every later install, on both the all-resident and stream paths. It was seen in Tasks 7 and 9, and predates both. The new GPU tests warm the renderer with one install. The cause is not investigated; reported to the owner.

- Task 10 choices:
  - "World digest" (AC 34) is `level_content_digest`.
  - The grep gate scans net, netcode and sim plus the engine's digest and content-hash modules for 15 residency, slot and fade names, and forbids those crates from depending on render-cpu or the renderer.
  - The index streams (`probe_fluid_index`, `probe_world_index`) appear in the probe report but stay outside its total, because the fluid and glossy meters already count them.
  - The forced all-resident "first ceiling" path stays reachable only for a hand-built section without a usable id 51 past a ceiling, and for the non-retained-file fallback.

## Delegated answers
Provisional until named tasks pin them in tests. Each final value is reported here.
- **Fade duration**: 0.25 s, 15 frames at 60 Hz. That is "several frames" with margin, and short enough that a teleport's fade-in reads as arrival, not lag. Pinned (`REFLECTION_PROBE_FADE_SECONDS`, render-cpu `reflection_probe_pool/fade.rs`).
- **Probe hysteresis**: 2 s, the SH controller's window, so all three resources age alike. **Optional-band permit share**: half the probe route's permits, as SH's band. Pinned in `probe_streaming/mod.rs` (`PROBE_HYSTERESIS_SECONDS`, `MAX_OPTIONAL_PROBE_STREAM_PERMITS`).
- **Reflection-distance fade band**: the last 25% of the distance, 18–24 m at the ruled 24 m (Owner rulings).
- **Shared pool margin**: 5/4, rounded up, as a probe constant in level-format beside `LIGHTMAP_POOL_MARGIN`. This is the lightmap's ratio without its byte floor, because the brief rules out a floor. Pinned in Task 4's sizing test.
- **Probe read permits**: 16 per level (`MAX_PROBE_STREAM_PERMITS`), 8 for the optional band. One install is about 14–55 KiB at 128², so 16 in flight is far under the 8 MiB play drain. Pinned in `probe_streaming/mod.rs`.
- **Capacity edge cases** (Task 8), each within the brief's capacity order:
  - A mandatory probe OUTSIDE the camera cell's fit set (a visible cell id 51 missed) may be evicted for a higher-ranked fit-set probe. A fit-set mandatory probe is never evicted, so S17's "no mandatory probe is evicted for a drawn one" holds.
  - Hysteresis covers residents only. An in-flight read that leaves demand is untargeted at once and its completion dropped (S2).
  - Band installs take free slots only and never evict, as SH's do.
  - On held frames hysteresis is not paused (as the lightmap); drawn residents there take `Held` and do not age.
- **Shared reflection-distance test**: `level-format` `reflection_probes/reach.rs` (`ProbeBounds`, `reflects_within`, `invert_probe_cells`). The compiler's fit and the runtime demand call one function. Runtime face boxes come from the same id-17 face ranges (`level-loader` `prl_world_face_bounds.rs`).
- **Relation keying**: world faces by exact face-in-cell, from each `CellRecord`'s `face_start..face_start+face_count` range, already baked. Fluid faces by face AABB against cell bounds, the test the runtime fluid collector culls with. Task 1 first confirms that the cell face ranges are in final id-17 numbering after the oversize-face cut; if they are not, world faces fall back to face AABB against cell bounds, recorded here. **Settled in Task 1:** the ranges are final id-17 numbering. `CellPartitionPlan` encodes after `rebuild_face_identity` remaps leaf ranges past the cut (`atlas_stage.rs`), `runtime_cells/tests.rs` pins it, and the census cross-checks every bound world face against `FaceMeta.leaf_index`. A face touching a cell counts on contact (faces and edges). Solid and exterior cells are skipped, because the runtime draws none and no camera stands in one.
- **Usable id 51** (Corrections): `CellResidencySetSection::is_usable(cell_count)` in level-format. The SH bound keeps its own test, because swapping it in is not behaviour-preserving there: `a_maximum_equal_to_the_default_lead_stores_one_entry` takes the id-51 path with all-empty entries.
- **Relation granularity**: there is one relation per probe, so a mixed probe counts in a camera cell's water set when only its glossy face's cell is reached, and the reverse. This is conservative and matches v4's single relation.

## AC-to-proof

Final gate at 1196ff77c: fmt, clippy (default and `dev-tools,capture` all targets), `cargo test --no-fail-fast` 20,408 passed / 0 failed / 186 ignored, release check, crate graph, both reducers, and the four heavy tests, all pass. Rerun at 9fb80af9e, after the glossy-default change (Task 12b): all green, with tests at 20,409 passed / 0 failed; the streamed capture is still 0 px against all-resident.

| AC | Row (short) | Proof | Status | Result |
|---|---|---|---|---|
| 1 | Per-cell fit drops smallest first, one warning per class, ties, `--jobs` 1 = 4 | compiler fixture test `per_cell_fit_drops_within_class` + jobs determinism | achievable as stated | pass (final gate); heavy `jobs_determinism_over_cap` pass (1079 s): 532 kept, byte-identical across worker counts |
| 2 | More probes than ceilings, all cells fit, keeps all; authored water over refuses | `per_cell_fit_keeps_all_when_cells_fit`, `authored_water_over_cell_ceiling_refuses` | achievable as stated | pass (final gate) |
| 3 | Pools by class; mixed counts in both; mixed-only overfill refuses; world drop only world-only; distance-filtered world sets | `pools_by_class_*` fixture tests (test-set ceiling) | achievable as stated | pass (final gate) |
| 4 | No usable id 51: level-wide cap as before, empty relation, zero bounds, all-resident | `no_id51_keeps_level_cap` (compiler, byte-equal to old cap result) + loader test | achievable as stated | pass (final gate) |
| 5 | Ceilings ≥ old cap (const assert); no-id-51 level at exactly 256 loads all-resident | const assertion + loader test | achievable as stated | pass (final gate) |
| 6 | One-class level with id 51: non-empty relation, zero other bound, streams without warning | compiler + loader test | achievable as stated | pass (final gate) |
| 7 | Relation: every kept probe lists ≥1 cell; two-cell probe lists both; moves with face; relation-only change re-captures nothing | relation bake tests + warm-build capture counter | achievable as stated | pass (final gate) |
| 8 | Pins count in fit sets and bound, mandatory at runtime; pinned world probe past distance in neither (S16, S19) | compiler pin fixture + controller test | achievable as stated | pass (final gate) |
| 9 | Pin-region-only change refits whole cluster; warm equals cold | warm-build test over a multi-cell cluster | achievable as stated | pass (final gate); heavy W14 warm = cold pass (163 s) |
| 10 | Pool bound = largest fit set ≤ ceiling; allocation = min(bound+margin, ceiling, count); no world probes → no world pool; Build Summary bytes = runtime bytes at 128 and 512 | sizing unit test + compiler summary test + renderer allocation test sharing the level-format fn | achievable as stated | pass (final gate); Build Summary bytes = allocation via the shared level-format fn, renderer test |
| 11 | 128 vs 512: same bounds and kept probes; world tile edge halved per min-blur mip; water-only probes mip 0 alone | tile-size compiler tests | achievable as stated | pass (final gate) |
| 12 | Warm: no-op serves all from cache = cold; distance or ceiling change captures only newly kept = cold | probe-cache warm tests | achievable as stated | pass (final gate) |
| 13 | v4 round-trip; bad relation, offsets, tile index, later version fail naming section; v3 refused naming rebuild (S7) | level-format decoder tests | achievable as stated | pass (final gate) |
| 14 | Stream mode decode reads no tile bytes; none retained after install, settle, eviction | loader read-range test + `alloc_probe` peak/retained observation | achievable as stated | pass (final gate) |
| 15 | Uncapped glossy `stress-warren-mini` packs, decodes, loads streamed; settled pose resident; far walk installs ids > 256 | app-level offscreen test over the built fixture (GPU-gated) | achievable as stated | pass, heavy: 532 world probes, bound 88, 110 slots; cell 20 settles 82 resident, 0 refused; walk to cell 866 installs 47 past id 256 (highest 525) |
| 16 | Parity stream vs all-resident pixel-exact, 128 and 512, after slot reuse; water, glossy, mixed views | offscreen frame comparison (GPU-gated) | achievable as stated | pass: streamed capture = all-resident, 0 px at four yaws (heavy); GPU parity tests in final gate. Holds for poses inside a camera cell (Resume notes, known limit B1) |
| 17 | Non-resident face renders as unbound (water, wall, floor+SSR); planar selection unchanged | offscreen frame comparison + CPU planar test | achievable as stated | pass (final gate) |
| 18 | World-face tile independent of its layer's other three positions; equals CPU reference alone | render-cpu reference + GPU readback | achievable as stated | pass (final gate) |
| 19 | Glossy term at world-class edge and mip count = CPU ref at 128, 512; floor blur matches; water at mip 0 | CPU reference tests + GPU readback | achievable as stated | pass (final gate) |
| 20 | Mixed probe: each class follows its own slot, fades from own install, pools never block each other (S11) | controller test + shader-weight reference | achievable as stated | pass (final gate) |
| 21 | Fade: 0 on install frame, monotone to 1 over duration, never above; probe, SSR, planar fill; S3 S4 S6 S14; all-resident never fades | fade reference + controller pins + GPU readback | achievable as stated | pass (final gate) |
| 22 | Slot reuse (S1): no cross-read in any reader; moved probe same ratio | drain ordering test (journal) + sums reference | achievable as stated | pass (final gate); staged uploads replay buffer and texture copies in call order (review round 2) |
| 23 | Two installs in one drain resolve; S2; S5; S8 | controller/drain tests | achievable as stated | pass (final gate) |
| 24 | Sums cover every resident slot of both pools only; work follows slot count; light switch next frame in both modes | sums dispatch test + GPU readback | achievable as stated | pass (final gate) |
| 25 | Fluid and overlay id streams uploaded once at install, never on install/evict; level ids in both modes | upload counter test | achievable as stated | pass (final gate) |
| 26 | Reflection distance: weight 1 / band / 0; never demands faces past it; walked path keeps every inside probe demanded (S12); water distance-free; read from section | fade-band reference + controller walk test + section-read test | achievable as stated | pass (final gate) |
| 27 | Demand classes, band trimmed first, hysteresis yields (S13), evict after hysteresis even with free slots (S15), runtime overflow refuses only outside fit set (S18) | controller tests | achievable as stated | pass (final gate) |
| 28 | Cell-graph only: camera moves within cell change nothing; hysteresis from leaving demand; slot from free slots only (S20) | controller tests | achievable as stated | pass (final gate) |
| 29 | Mirror-only cell adds no probe demand or settle, still adds lightmap blocks; mirror fill takes miss | cell-demand + settle tests | achievable as stated | pass (final gate) |
| 30 | Shared drain: probe items rank by class; settling budget; mandatory probe read before optional of any resource | issuer/drain tests | achievable as stated | pass (final gate) |
| 31 | Settle: waits mandatory + drawn except past-distance (S10); capacity refusal settles with miss, logged once (S17); fit-set first (S18), deterministic; all-resident not streamed; forced timeout names count | settle tests (log capture) | achievable as stated | pass (final gate) |
| 32 | Level change: nothing of A in B; unload frees pools; S9 | lifecycle test | achievable as stated | pass (final gate) |
| 33 | Modes: unset → stream; all-resident sizing; past ceiling warns and streams; unknown errors; capture preload, full weight, parity, refused count in report (S17) | loader mode tests + capture test | achievable as stated | pass (final gate); capture report adds `undemanded_without_cell` (upper bound) |
| 34 | Grep gate: residency unreachable from snapshot, wire, digest; same digest both modes | new grep-gate test + digest test | achievable as stated | pass (final gate) |
| 35 | Byte meter: pool, table, map, index bytes; rebuilt on install/unload; load line, Performance tab, capture report | report unit tests + log capture | achievable as stated | pass (final gate) |
| 36 | Budgets: fluid fragment unchanged; fluid vertex storage +≤1; overlay, reflection pass, floor march within limits; water table one uniform (const assert); DX12 FXC compiles | `pipeline_budget_tests.rs` additions; FXC test ignored-gated, Windows | achievable as stated; FXC run on Windows | pass: Mac (final gate); Windows 1660 Super at 9fb80af9e: `dx12_fxc_compiles_every_full_init_pipeline` pass (FXC, 66.6 s), plus a DX12 level-install launch of `glossy-reflections-test` (10 world probes) on a 1466-frame route with no FXC or validation error. A Vulkan launch on the same route is also clean |
| 37 | Fit-set census, first slice | census report from Task 1, owner | manual | done: census recorded (Census section); owner ruled world ceiling 1024, distance 24 m, fade 18–24 m |
| 38 | Reflection distance walk shows no perceptible pop | owner, in-engine | manual | outstanding: owner, in-engine |
| 39 | Glossy look A/B at 128 and 512 vs bake-optimisation build | stills + report; owner judges | manual | outstanding: owner, stills A/B |
| 40 | Interior walks no pop; teleport fades in, never wrong | owner, in-engine | manual | outstanding: owner, in-engine |
| 41 | Measurements per §Resource bounds (bytes, drain, GPU-time delta, stage time) | Mac runs here; 1660 Super run on Windows; 5300M Metal System Trace by owner | manual | Mac figures and 1660 Super figures: see Measurements. Streaming adds no GPU time beyond noise on DX12 or Vulkan. Measured: no delta on the 5300M (Metal System Trace), the 1660 Super on DX12 and Vulkan, or the fluid passes |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | **Census slice.** In the compiler, land the pieces the fit needs in their final modules: the shared usable-id-51 predicate (level-format), the cell→probe relation bake (Delegated answers, Relation keying), pin widening to cluster members, and the per-cell fit-set computation per class at a given reflection distance and lead. Expose them through a census report (extend `glossy_census.rs`), not yet through placement. Run on `stress-env-volumes`, `stress-warren-mini-glossy` and `stress-warren-lit-glossy` uncapped, the private project's largest map with `--glossy-reflections` (unnamed in the repo), and the private project's `kit_gallery_low` (vista; named in `research.md` §Fit-set risk). Report per-cell fit-set sizes, max and distribution, at candidate distances (8, 12, 16, 24, 32 m, unbounded), at maximum and default lead; kept and dropped against 256; pool bytes at 128, 256 and 512 per candidate ceiling. Record in this plan. | integrating executor | — | done (5abaa29cd, 8602ae41e) |
| 2 | **Capacity checkpoint (owner stop).** Present the census. Owner sets the world-face ceiling, the reflection distance and its fade band, or picks a Capacity checkpoint option if a class overfills. Record the ruling here; set status to blocked until then. | owner | 1 | done (Owner rulings) |
| 3 | **Splits, behaviour-preserving, own commit.** `renderer` `fluid_surface.rs` (919) and `fluid_surface/reflection_pass.rs` (1021); `render-cpu` `fluid_surface/reflection.rs` (765); compiler `reflection_probes/mod.rs` (752). No behaviour change; existing tests pass unchanged. | worker, sequential on the branch | 2 | done: every file ≤ 504 lines; renderer fluid_surface 91 / reflection 103, render-cpu fluid_surface 194, compiler reflection_probes 370 tests pass; source-text tests now read joined files |
| 4 | **Section 54 v4, end to end, no residency.** In level-format: v4 header (per-class edge and mip count, per-class bound, reflection distance, relation entry count), per-class layer-major tile regions with the world region packing four tiles per layer, records gaining the world tile index (`u32::MAX` none), the relation (offset table + sorted deduped cell list), decoder checks (AC 13), v2 and v3 refused naming a rebuild. Ceiling constants (water 256, world 1024) and the pool-sizing function with its margin, shared by compiler and renderer. The compiler writes v4 by slicing (Corrections), with an empty relation and zero bounds until Task 5. The loader, render-cpu and the renderer read v4: one array per class, per-class edge and mip, still by level probe id under the cap. Every consumer and test is updated. | worker, sequential on the branch | 3 | done (2f6f4c726): v4 header 66 B, record 400 B; level-format 53 + 6 pool tests, loader 9, compiler reflection_probe 386, render-cpu 889, renderer 1610 with GPU required; no GPU expectation changed, water pixel-identical. Heavy W14 `glossy_map_brush_edit_and_lowered_cap_build_warm_equal_to_cold`: warm = cold in all four cases; final `assert_ne!` (the step changes which probe a cap of nine drops) fails identically at 33a4a9cb3 and on main at d1c68c7bd (warm = cold holds in both), so it predates this branch: the bake-optimisation landing left it failing. Task 5 reworks the test for the fit |
| 5 | **Compiler fit.** Replace `apply_probe_cap`/`world_probes_kept`/`refuse_authored_water_past_cap` in `place_probes` with the per-cell fit, keeping today's level-wide cap where id 51 is unusable. Fold distance, ceilings, id-51 digest and pin cells into `placement_key`. Per-class tiles: water at authored edge mip 0; world at edge halved per min-blur mip with its chain; per-class mip count at serve in `ProbeCache::serve_entry`. Write relation and bounds; Build Summary bounds and bytes. AC 1–12. | integrating executor | 1, 4 | done (ed33cde09): fit driver in `cell_fit/{drops,apply}.rs`; `ProbeLimit::{LevelCap, CellFit}`; Build Summary pool-memory line; reflection_probes + summary 412 tests, level-format 54, level-loader 440, render-cpu reflection 118; W14 passes (163 s); `jobs_determinism_over_cap` passes (17.8 min): `stress-warren-mini-glossy` keeps all 532 probes, world bound 88, 110 slots, 1.43 MiB at 128², byte-identical across worker counts |
| 6 | **Runtime parity slice, all-resident at pool size.** Records-and-bindings decode; slot-indexed pools per class; level-id→slot+resident map as a vertex-stage storage buffer for fluid (+1 vertex storage) and the overlay; the water table stays the fluid uniform at pool size, now `COPY_DST`; the world table and sums move to storage in the overlay's group 2; the sums pass covers resident slots of both pools; all four `array<FluidProbe, 256>` shaders and the floor march; `usable_probe_section` split (Corrections). Mode env var `POSTRETRO_REFLECTION_PROBE_STREAMING` resolving as the lightmap's does. AC 16–19, 24, 25, 36 in all-resident form. | integrating executor | 3, 5 | done (43b652dca): pools per class (world 2×2 per layer, BC-aligned at 128/256/512), vertex-stage maps, slot tables and sums; AC 16, 17, 18, 19, 22 (ordering), 24, 25, 36 tests pass; render-cpu 897, level-loader 441, renderer 1620 with GPU required, app 3167 |
| 7 | **Weights.** Install fade (per-slot install time, scene clock) scaling the whole stack; reflection-distance fade on glossy probe term and floor SSR, read from the section; CPU references pinned to shaders. AC 20, 21, 26 (weight half). | integrating executor | 6 | done: install fade + distance fade; AC 20, 21, 26 weight halves pass (CPU and GPU); render-cpu 908, renderer 1631 with GPU required |
| 8 | **Probe residency controller (wgpu-free).** Demand from `CellDemand`/`PathDemand` through the relation; mirror-only cells excluded; past-distance world probes never demanded; classes, fit-set-first capacity order, band trim, hysteresis and eviction after the SH controller; slot choice from free slots only; refusal-as-miss logged once. Pin-table scenarios as unit tests. AC 20, 23, 26–29 (controller half). | integrating executor | 6 | done: `crates/postretro/src/probe_streaming/` (controller, demand, tables, drain plan, mode choice); 30 controller tests covering S2, S5, S8, S10–S13, S15–S20 and AC 20, 23, 26–29, 31 halves; a source pin forbids camera-position types in policy code |
| 9 | **Third resource.** Generalize `LevelReadIssuer::spawn`, `SettleReport`, `SettleSetSize`, `DrainAdmission`, `prepare_drains`, `StreamingRetirement` and `DrainRank` from two named resources to `StreamResource`-indexed (`COUNT` 3). Probe read route positional from the retained PRL; drain install honouring Install ordering; level-change drop. AC 14, 22, 23, 30, 32. | integrating executor | 8 | done (371ae2cc5): 24 new tests (AC 14, 22, 23, 30, 32 and rollback); postretro-engine 3211, level-format 916, level-loader 446, render-cpu 908, renderer 1632 with GPU required |
| 10 | **Settle, capture, meter, gates.** Settle answer and timeout message; capture preload; byte meter in load line, Performance tab and capture report; grep gate; the uncapped stress-fixture load test; stream-mode parity. AC 15, 16, 31, 33–35. | integrating executor | 9 | done: 24 tests (AC 15, 16, 31, 33, 34, 35). Stress map compiled uncapped in 342 s: 532 world probes, bound 88, 110 slots; settled at cell 20, 75 of 75 drawn fit-set probes resident, 0 refused; a walk to cell 866 installs 47 probes past id 256 (highest 525). Streamed capture = all-resident capture, 0 px (control 26 719–52 803 px). Engine 3224, capture 98, level-loader 448 |
| 11 | **Preflight and review loop.** `/preflight`, `/review-panel`, `/fix-review-findings` until clean; full gate once. | integrating executor | 10 | done: round 1 nine-reviewer panel (77663c762, e11986d65, 9b48c8219), round 2 solo (ce706f7d3), round 3 solo, wording only (1196ff77c); final gate green at 1196ff77c (AC-to-proof) |
| 12 | **Measurements and manual handoff.** AC 41 Mac figures here, Windows and owner runs listed; AC 38–40 handed to the owner with fixtures and commands. | integrating executor, owner | 11 | |
| 12b | **Glossy gate lifts (Owner rulings, 2026-12-10).** Glossy reflections on by default; `--no-glossy-reflections` opts out; `--glossy-reflections` removed and every caller fixed; `docs/level_design.md` (glossy reflections; the per-place water limit replaces the 256-per-level line), FGD `reflection_volume` help, changelog. | integrating executor | 12 | done: level-compiler 3977 passed / 0 failed; engine probe 68; no golden moved (the mover fixtures carry no glossy material); smoke build places 10 world probes by default and none with the opt-out. Stale `context/lib/` lines for landing: resource_management.md:90, :454 (Gate), :455; build_pipeline.md:226, :385, :948, :1013 (CLI row); rendering_pipeline.md:839; index.md:124, :201 |

All tasks run sequentially on the feature branch (Corrections, Path order).

## Measurements (Task 12, Mac, at 1196ff77c)

Intel Mac, 5300M, 14 jobs. Byte figures come from the capture report's probe block, which matches the load log line. Scripts and outputs are in `/private/tmp/claude-501/s/352286250511/scratchpad/measure/`, which is session scratch.

### Probe family bytes
| Map | Tile | Mode | World pool | Water pool | Tables (world + water) | Maps | Total probe rows | Build Summary pool line equals the runtime pool |
|---|---|---|---|---|---|---|---|---|
| mini-glossy (532 world) | 128 | stream: 110 slots | 1.53 MB | 10 B | 123 KB | 8.5 KB | 1.66 MB | yes |
| mini-glossy | 128 | all-resident: 532 | 7.26 MB | 10 B | 265 KB | 8.5 KB | 7.53 MB | — |
| mini-glossy | 512 | stream | 24.47 MB | 10 B | 123 KB | 8.5 KB | 24.60 MB | yes |
| mini-glossy | 512 | all-resident | 116.21 MB | 10 B | 265 KB | 8.5 KB | 116.49 MB | — |
| env-volumes (696 water) | 128 | stream: 127 slots | — | 6.24 MB | 86 KB | 11 KB | 6.34 MB | yes |
| env-volumes | 512 | stream | — | 99.88 MB | 86 KB | 11 KB | 99.97 MB | yes |

- Streaming cuts the world pool's bytes 4.75× on mini-glossy. env-volumes has no all-resident figure: 696 water probes are past the 256 ceiling, so a request for all-resident streams, by design.
- Index streams sit outside the total: `probe_world_index` 27 KB, `probe_fluid_index` 410 KB.
- Per-probe record: world 13,648 B at 128 and 218,448 B at 512; water 49,152 B and 786,432 B.
- Distance tiles (R16F) weigh 1.5× the colour bytes for world and 2× for water.
- A class with no probes still carries its table at the ceiling (water: 86 KB) and its own slot map.

### Per-drain install bytes and drain time
Nothing reports probe drain time or bytes per drain: there is no CPU scope around the probe drain, and the playback `RowDrain` has only lightmap and SH columns. The figures below come from the heavy walk's CPU pool stand-in, which uses the real issuer and drain budget.

| Map | Tile | Installs | Mean bytes per frame | Max per drain | Settle wall |
|---|---|---|---|---|---|
| mini-glossy | 128 | settle 75 in 10 frames; walk 47 in 5 | about 102 KB settle, 128 KB walk | 218 KB (16 permits × record) | 22 ms (including a 1 ms test sleep per frame) |
| mini-glossy | 512 | settle 75 in 18; walk 47 in 10 | about 0.91 MB / 1.03 MB | 3.50 MB | 28 ms |
| env-volumes | 128 / 512 | no harness (the heavy test asserts world only) | — | settle 0.79 / 12.58 MB; play is held to 7.86 MB by the 8 MiB budget | — |

Session-side CPU is at most about 1.2–1.6 ms per frame, and the renderer upload is not included. A per-drain median needs a probe-drain timing scope that does not exist yet (owner decides).

### Probe stage time, default tile, census caches
| Map | Probes | Cold probe stage | Warm probe stage | Build wall cold / warm |
|---|---|---|---|---|
| stress-env-volumes | 696 water | 32.8 s | 2.5 s | 155.5 / 104.5 s |
| stress-warren-mini-glossy | 532 world | 17.8 s | 1.3 s | 31.3 / 13.3 s |
| stress-warren-lit-glossy | 1414 world | 54.7 s | 4.6 s | 88.6 / 30.3 s |
| private showcase | 26 water + 1904 world | 87.5 s | 8.5 s | 147.2 / 63.8 s |
| private kit_gallery_low | 426 world | 20.5 s | 4.3 s | 48.8 / 26.0 s |

- Each warm PRL was byte-identical to its cold one.
- World bounds came out at 88, 63, 136 and 538, matching the census at 24 m.
- At 512 the probe stage took 328 s (mini-glossy) and 528 s (env-volumes), untimed.
- On warm env-volumes, about 100 s is spent outside the probe stage, and showcase parses for about 22 s on every build. Both are outside this brief.

### Noticed, for the owner
- In the capture path, an all-resident request that falls back to stream prints no warning; the report just says `mode: stream`. The play session warns (AC 33).

### Windows (1660 Super, at 9fb80af9e)
- `glossy-reflections-test`, smoothed route of 1466 frames, GPU frame time: DX12 median 5.62 ms / p95 8.11 ms; Vulkan 4.49 / 6.43 ms. Settled in 3–4 frames, 0 reveal misses.
- Gap the Windows run found: nothing reports probe installs or evictions. Playback rows carry only lightmap and SH drain columns, and no log line or counter covers the probe drain. This matches the Mac finding that no probe-drain timing scope exists (owner decides).

- **Cross-backend parity (AC 16), stress-warren-mini-glossy at 128, built on Windows** (bound 88, 110 slots, 1,528,576 B, matching the Mac). Streamed capture against all-resident: **0 px at all four yaws under both DX12 and Vulkan**. Reflected-pixel controls: 26,985–53,397 on DX12 and 27,813–54,344 on Vulkan. The DX12 stress walk also passes: 75 resident after 6 settling frames, 0 refused, and 47 installs past id 256.
- **GPU-time delta (AC 41), 1660 Super, mini-glossy pose (16.256, 3.66, 65.024), 1080p.** Optimized dev build; 3 runs per mode in alternating order; 30 windows of 120 readbacks per figure; median / p95 of the window averages, in ms.

| Pass | Vulkan stream | Vulkan all-resident | DX12 stream | DX12 all-resident |
|---|---|---|---|---|
| fluid_reflection_sums | 0.0082 / 0.0102 | 0.0087 / 0.0099 | 0.0081 / 0.0082 | 0.0089 / 0.0090 |
| glossy_overlay | 0.5300 / 0.5399 | 0.5301 / 0.5413 | 0.6472 / 0.6489 | 0.6475 / 0.6477 |
| glossy_scene_colour_chain | 0.0520 / 0.0579 | 0.0525 / 0.0588 | 0.0532 / 0.0544 | 0.0532 / 0.0546 |
| glossy_floor_march | 0.4004 / 0.4230 | 0.4003 / 0.4241 | 0.4286 / 0.4305 | 0.4286 / 0.4307 |
| forward | 2.4497 / 2.4651 | 2.4545 / 2.4692 | 3.2194 / 3.2288 | 3.2182 / 3.2323 |

  - Streaming changes no pass beyond noise. The sums pass drops by about 0.0005–0.0008 ms with 60 resident slots against 532.
  - DX12 runs about 22% slower than Vulkan on the overlay and about 31% slower on forward, in both modes. That is a backend gap, not an effect of streaming.
  - The probe family's total bytes at this pose are 35.5 MB streamed against 41.4 MB all-resident.
  - The map has no water, so this pose measures no fluid pass.
- **Fluid GPU-time delta, 1660 Super, `reflection-probes-test`** (3 water probes in 3 slots, so all-resident holds everything). Pose: the start spot at engine (−1.4224, 1.4224, −6.5024), yaw 90, pitch −15, 1080p. Same protocol as above; ms.

| Pass | Vulkan stream | Vulkan all-resident | DX12 stream | DX12 all-resident |
|---|---|---|---|---|
| fluid_surface | 0.1521 / 0.1525 | 0.1523 / 0.1527 | 0.1805 / 0.1808 | 0.1807 / 0.1810 |
| fluid_reflection | 0.5234 / 0.5303 | 0.5244 / 0.5294 | 0.5529 / 0.5578 | 0.5531 / 0.5613 |
| fluid_reflection_sums | 0.0087 / 0.0088 | 0.0087 / 0.0088 | 0.0078 / 0.0078 | 0.0077 / 0.0078 |
| forward | 2.2831 / 2.2929 | 2.2856 / 2.2909 | 3.3430 / 3.3506 | 3.3441 / 3.3571 |

  No fluid pass shows a stream-vs-all-resident delta on either backend; every difference is 0.001 ms or less.
- **Windows full test run at 9fb80af9e:** 20,386 passed, 9 failed, 187 ignored. One failure is this branch's (the ledger row); the golden failure is pre-existing:
  - `renderer_allocations_all_have_ledger_rows`: the glossy floor's "Empty Slot Map" buffer had no live ledger row. The test skips on Metal, which gives no allocator report, so the Mac never ran it. Fixed in 5f4e58b06: the pass holds the tracked buffer. `memory_snapshot_tests` now pass 7/7 on Vulkan and on DX12.
  - `mover_sections_match_parent_goldens` (closet low cold) fails, but not because of this branch: it fails the same way on Windows at d1c68c7bd. The mover goldens have always been Mac-only, which is a question for main. On Windows this branch moves id 54 alone (v3 `bbe1fc42…` → v4 `e9098a97…`), and every other section keeps its digest, matching the Mac A/B.
  - The other seven are pre-existing or environmental: path-separator allowlists in three gate tests, a TrenchBroom-running check, the Windows README variant, and a 6-ULP specular float compare.


### Mac 5300M GPU-time delta (Metal System Trace, at 5e02f7b59)
Build profile `profiling`; mini-glossy pose (16.256, 3.66, 65.024) at 3840×2160. Four traces in alternating order (stream, all-resident, stream, all-resident), each 300 sample frames. Figures are the median (p95) of per-frame values, in ms.

| Pass (Metal label) | Stream | All-resident |
|---|---|---|
| fluid_reflection_sums ("Reflection Probe Sums Pass") | 0.0217 (0.034) | 0.0203 (0.037) |
| glossy_overlay | 8.362 (8.634) | 8.361 (8.550) |
| glossy_scene_colour_chain | 0.457 (0.629) | 0.457 (0.627) |
| glossy_floor_march | 3.356 (3.561) | 3.355 (3.561) |
| forward ("Textured Pass") | 31.42 (33.02) | 31.22 (32.53) |
| Frame total | 49.54 (51.91) | 49.30 (51.32) |

- Streaming changes no pass beyond noise. The forward gap comes from the first stream run alone: 31.63 ms, taken at 70–75 °C against 80–82 °C for the others. The second stream run (31.20) equals all-resident (31.25 / 31.19).
- Machine state: core clock median 1215 MHz at 100% utilisation, memory clock 1346–1394 MHz, no paging in any sample window.
- Probe bytes match the Mac byte table. The whole probe block, with the glossy 4K targets, is 137.1 MB streamed against 143.0 MB all-resident.
- The reducer is in session scratch (`mst/reduce.py`). `tools/playback_trace_reduce.py` needs `pr-frame` marks, which capture traces lack.

### Outstanding
- None for AC 41: bytes, drain, the GPU-time delta (5300M, and the 1660 Super on DX12 and Vulkan) and stage times are all measured.

## Census (Task 1)

Runner: `POSTRETRO_PROBE_FIT_CENSUS_MAPS=<abs.map,…> nice -n 10 cargo test -p postretro-level-compiler --bin prl-build -j 6 -- --ignored probe_fit_census --nocapture --test-threads=1` (optional `POSTRETRO_PROBE_FIT_CENSUS_WORK` keeps caches). It builds with `--glossy-reflections` and an unlimited cap, and stops the probe stage after placement.

### Summary across the five maps
All at maximum lead; the worst camera cell's fit set, and the bound-sized pool ⌈5/4 × bound⌉ at the 128 and 512 tiles. Probe counts are uncapped placement; "kept at 256" is today's level cap.

| Map | Probes (water / world / mixed) | Kept at 256 | Water worst | World worst at 8 / 12 / 16 / 24 / 32 m / ∞ | World pool at 16 m, 128 / 512 |
|---|---|---|---|---|---|
| `stress-env-volumes` | 696 / 0 / 0 | 256 | 101 (16 m lead: 86) | — | — |
| `stress-warren-mini-glossy` | 0 / 532 / 0 | 256 | — | 49 / 56 / 65 / 88 / 92 / 190 | 1.07 / 17.08 MiB |
| `stress-warren-lit-glossy` | 0 / 1414 / 0 | 256 | — | 40 / 45 / 45 / 63 / 69 / 188 | 0.74 / 11.87 MiB |
| private `showcase` (largest; glossy) | 13 / 1891 / 13 | 256 | 18 | 221 / 270 / 350 / 538 / 676 / 1351 | 5.70 / 91.25 MiB |
| private `kit_gallery_low` (vista) | 0 / 426 / 0 | 256 | — | 107 / 115 / 115 / 136 / 137 / 426 | 1.87 / 30.00 MiB |
| `reflection-lake-test` (owner-requested) | 1 / 0 / 0 | 1 | 1 | — (no glossy material) | — |

- **Water** fits 256 everywhere. Its worst cell is 101, on the stress map, which keeps all 696 water probes against today's 256. The water pool there is 127 slots: 5.95 MiB at 128, 95.25 MiB at 512.
- **World** passes 256 only on the showcase: one cell at 12 m, 15 cells at 16 m, 135 at 24 m, 331 at 32 m. A world ceiling of 1024 holds every map at every finite distance tried.
- **No distance:** the vista map's sets are the whole map (357 of 363 cells over 256), as predicted. Any finite distance cuts its worst cell to 137 or fewer.
- **Lake:** one water probe binds the whole lake, over 50 m across. Its relation spans 11 cells, so every one of the 86 camera cells' water sets holds it. It has no world-face probe, so it says nothing about the reflection distance. Water has none.
- **Default lead:** 16 m changes little against maximum lead. The largest change is the showcase at ∞ (1282 against 1351).
- **Build to placement, cold:** env-volumes 75 min at 16 workers (it resumed a partial cache); showcase 11.5 min; kit_gallery_low 20 min; lit-glossy 3 min (cache resumed). The census itself runs in under a second.

### stress-warren-mini-glossy (detail)
532 probes, all world-only (0 water, 0 mixed); the 256 level cap keeps 256 and drops 276. 987 runtime cells, of which 306 are camera cells; 0 pinned; id-51 maximum lead 32 m. Build to placement: about 14 min cold, 14.6 s warm.

World fit sets per camera cell (max with its cell, p99, p90, median, mean). No cell passes 256 at any distance.

| Distance | Lead | max (cell) | p99 | p90 | median | mean |
|---|---|---|---|---|---|---|
| 8 m | max | 49 (367) | 36 | 28 | 11 | 14.0 |
| 12 m | max | 56 (367) | 46 | 34 | 14 | 17.9 |
| 16 m | max | 65 (20) | 60 | 41 | 18 | 21.6 |
| 24 m | max | 88 (20) | 71 | 53 | 26 | 29.3 |
| 32 m | max | 92 (20) | 83 | 64 | 34 | 37.5 |
| ∞ | max | 190 (426) | 177 | 159 | 88 | 97.6 |
| 16 m | 16 m | 60 (337) | 58 | 36 | 17 | 20.4 |
| ∞ | 16 m | 165 (337) | 159 | 139 | 75 | 80.9 |

Slot bytes: water 49 152 / 196 608 / 786 432 B at 128 / 256 / 512; world 13 648 / 54 608 / 218 448 B. A world pool at a bound-sized ⌈5/4 × bound⌉ is 82 slots at 16 m, 1.07 / 4.27 / 17.08 MiB; at ∞ it is 238 slots, 3.10 / 12.39 / 49.58 MiB. A world ceiling of 1024 slots is 13.33 / 53.33 / 213.33 MiB.
