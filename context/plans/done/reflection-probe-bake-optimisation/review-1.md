# reflection-probe-bake-optimisation — review panel 1 (2026-12-09)

**Panel:** 7 depth lenses (opus): tracers for cache keys, records re-shade and capture reach; an adversarial tester on the probe cache; contract verifiers for the IP fences and formats and for the CLI/TUI surface; a seam tracer across reach, keys and records. Plus 4 hygiene + drift passes (sonnet), one per slice.
**Scope:** `main...HEAD` at 440e971c5, 4 slices + seam pass, read-only (no cargo).
**Verdict:** request changes. No 🔴. No input sequence found that makes a warm build's bytes differ from cold. Several should-fix items; five need owner decisions (end of file).

## Code findings

### 🟡 Should fix

1. **`ClipNote.time` stores re-shade time as capture time** (5×: reach tracer, seam, adversarial, records tracer, keys tracer). `probe_capture.rs:591, 626-630`. On `Source::Records` the note takes the re-shade time; the entry keeps it, so "full-reach capture est." under-reports on that build and every later hit. Fix: write time only on a whole capture, carry the earlier note otherwise.
2. **A reach-0 `low` build's full-reach parts are served as `high` to a later clipped build** (seam). `probe_reach/mod.rs:77-89`, `identity.rs:101-107`, `high_first.rs:32-35`, `plan.rs:90-94`. A `low` build at reach 0, or at reach ≥ trace distance, files under the full-reach R; the next default-reach build serves them unmarked, against AC 15. Fix (fidelity bit on the entry, or high-first for `high` builds only) or narrow AC 15 — owner.
3. **High-first re-judges failed full-reach records on every later `low` build, untimed** (3×: keys tracer, adversarial, records tracer). `high_first.rs:38-66`. After `high` + a geometry edit, each `low` build (no-op included) re-reads, re-diffs and re-judges records that already failed; mtime refresh keeps them hot in the LRU; the time never reaches `phase_times`. Fix: plan order full-reach direct serve → clipped direct serve → full-reach judge → clipped plan.
4. **Clip count misses rays whose clipped read is a leak guard or fill** (reach tracer). `capture.rs:182-184`, `clip.rs:14-18`, `capture_bounds.rs:149-156`, `capture_exclusion_trace.rs:264, 273-293`. `holds` ignores the box floor, so after an excluded crossing a kept hit below the floor past reach reads `Hit` at full reach but `LeakGuard`/`Fill` clipped; only misses are clip-tested. Probe not marked approximate (AC 23, 34). Unlikely at the default reach. Fix: clip-test leak guards and fills too, or bound `holds` at reach.
5. **Records tier evicts the current geometry snapshot first** (adversarial). `lookup.rs:247-252`, `snapshot.rs:221-243`, `probe_parts.rs:97-99, 233-236`. The snapshot is the oldest part in its tier; any sweep that frees bytes from records removes it, and the next brush edit captures every probe whole. Fix: touch the snapshot when a stamp resolves `Current`, or evict it after the record sets stamped with it.
6. **Light-edit orphan entries crowd out live records** (2×: adversarial, seam). `lookup.rs:272-287, 308-311`, `probe_capture.rs:446-454`. Re-shade and `serve_judged` never remove the old entry; superseded removal derives the old key from the new summary, so it misses when faces changed. At budget the strict tiering deletes every record set first, every build, with no warning. Fix: remove the old entry on re-shade; derive the superseded key from the summary stored under the old identity.
7. **Peak stage memory grows with distinct record stamps** (adversarial). `snapshot.rs:213-253`, `probe_capture.rs:447`. Every stamp read stays decoded for the stage; N edits in different rooms leave N+1 stamps, all loaded on the next miss (~1 GB at 500k triangles × 10 stamps). Outside the Bounded lifetime Decision. Also drifts probes toward the dense cutoff. Fix or record — owner.
8. **Probe facing normal depends on face order** (keys tracer; predates this branch). `facing.rs:101-115`, `world_reflectors.rs:93-107`, folded at `identity.rs:88-90`. The first facing within 1° in id-17 order sets the basis; for non-axis-aligned glossy faces a re-save or a distant parallel edit changes R and the tiles. Stable-identity leak; AC 7's axis-aligned fixture can't catch it. Fix: assign facings in content order. In scope or follow-up — owner.
9. **`--bake-fidelity` is described as mover-only** (CLI verifier). `bake_fidelity.rs:1-5`, `args.rs:239-240`, `tui_config_draw.rs:125-128`; `low` now also clips probe reach.
10. **Tile and reach flags don't set `quality_flag_supplied`** (CLI verifier). `args.rs:92-94, 524-540`; `main.rs:2366` test. Passing either opens the pre-bake form, unlike every other quality flag.
11. **Fence gate misses the real PRL writer** (IP verifier). `tests/probe_record_fence_gate.rs:39-45` lacks `pipeline/finalized_publication.rs` and `pipeline/packing_stage.rs`. Exposure low (visibility, frozen section type). Add them or narrow the claim.
12. **Glossy fixture READMEs contradict themselves** (S4 hygiene). "Do not regenerate the map… Re-run the swap on the source map instead", and no swap script is committed.
13. **`level-format` pin test** (S4 hygiene). `reflection_probes_tests.rs:665-672` `the_minimum_blur_mip_and_the_probe_cap_are_pinned`: name pattern, exact float equality, two constants in one test.

### 🟢 Nits

- Reach boundary: a face at exactly reach is read by neither the trace (`t < reach`) nor `any_hit` (`t > reach`) (`shading.rs:168`, `hit.rs:255, 318`).
- `box_corner` omits the 1 mm `holds` tolerance; matters only for `AtLeast(author ≤ corner)` (`probe_reach/mod.rs:119-129`).
- `clips_ray` over-counts when the only faces past reach are ones full reach ignores (excluded, behind a reflector) (`clip.rs:31-39`).
- Corrupt-but-hashed `ClipNote` with huge `rays` can overflow `Duration::mul_f64` and panic (`clip.rs:77-105`); reject `rays ≠ 4·interior²`.
- Fill primary bound could pad by `FILL_TOLERANCE_M`; today R covers it (`resolve.rs:104-109`).
- Re-shade under a `Since` stamp could re-stamp records (optional; `probe_capture.rs:443-447`).
- Coincident identical brushes fold in index order (`identity.rs:138-163`); raw f64 plane/vertex folding unverified (`identity.rs:169-205`). Locality only.
- `derive`/`EntryShare::ranked` failure re-shades every build (`lookup.rs:247-264`); debug-assert if unreachable.
- Budget 0 accepted with no note that entries can't survive (`main.rs:519-522`). Stopped-build test covers one interleaving.
- `_traced` underscore-named but used (`capture.rs`). `resolve.rs` unreachable Miss arm. `Tally` `read`/`reads` naming; duplicated mtime touch; per-polygon alloc in `FaceGeometry::from_polygon`.
- Reach `-0` parses and displays as "-0 m"; reach 0 displays "0 m" (effect: full).
- AC 27 proof hand-copies the recipe arg order (accepted in plan).
- Fence gate's name list omits `Recorded`, `Recording`, `RecordRow`, `FillSides`, `Snapshots`, `Stamp` (plan fixes 14 names).
- Side ids fold a texture-name digest — worth telling counsel for question 3.

## Comment drift

### 🟡

- `args.rs:200-203`: `help_text`'s doc sits on `authored_tiles`; `help_text` has none.
- `tests/probe_tile_constant_gate.rs:35-37`: exemption for the deleted `stage_key_legacy.rs` (3×).
- `probe_cache/entry.rs:17-26`: "open owner question (IP fence 7)" and "holds no per-light lighting input" — the 2026-12-08 ruling allowed the share table (2×). Same in plan.md task 8 status.
- `ip-check.md:30, 82, 90`: counsel-facing text says entries hold no per-light results; `EntryShare` does. Needs a dated note — owner.
- `reach_geometry/dense.rs`: "(the map until capture reach scopes it)" — reach now scopes it.
- `shading.rs` `ShadeScratch::shaded_face` links the test-only `radiance`; the writer is `radiance_of`.
- `ray_traversal/mod.rs:116-130`: loop rationale stayed on `conservative_entry`; the loop moved to `conservative_span`.
- `hit_tests.rs:284-285` `first_of`: "lowest face… lowest triangle" — ties now go to the smaller stable id.
- `placement_memo.rs:21-28`: `PLACEMENT_VERSION` 4 has no doc line.
- Plan AC/test ids in durable test comments (`probe_records_tests.rs`, `record.rs:350`); drop at landing.
- Docs the landing list misses: `docs/distribution.md:182-187` and `build_pipeline.md:1278` (recipe refusals), `docs/level_design.md:734, 1398+` (fidelity and reach usage errors), `build_pipeline.md:926` (IP shape needs the `EntryShare` exception and the snapshot part).

### 🟢

- `prefilter.rs:43`, `tests.rs:621-627`: "stage key" term; `tests.rs` `digest_` names.
- `capture_fill.rs` `fill_of_record` doc grammar; `judge.rs` overlong line; `hit_tests.rs:311` reflow; `capture_exclusion_ties.rs:15-23` reflow.
- `summary.rs:1, 13` header wording and bare "(IP fence)".
- `hit.rs` `any_hit` "with nothing masked" → "with `mask` empty".
- `prefilter_tests.rs` "Today's scan"; `prefilter.rs` `block_floor` attribute order and why.
- `manifest.rs:240-246` ambiguous "It"; `tui_config_tests.rs:1` header; `§Build Cache (CLI flags)` pointer.
- `ProbePart::Entry` doc omits mip count, prefilter key, share table, clip note.
- `args.rs:110-112` glossy doc true only at the default tile.
- `segment_oracle` full-reach assumption undocumented.

## What's done well

- Every degradation path traced (lost snapshot, corrupt set, oversized parts, stopped builds, twins) costs locality, never bytes.
- Write order records → entry → summary makes stopped builds safe.
- The judge tests exactly the cold shadow segments; re-shade shades through the one `radiance_of` path, so warm equals cold by construction.
- CLI and TUI share one reach parser; no TUI value can be one the CLI rejects.
- IP fences hold in behaviour: records carry only kind, triangle and sides; no record or summary reaches the PRL.

## Owner decisions

1. Reach default for `low` (walk evidence in plan.md): shapes how findings 2–4 are fixed.
2. Finding 2: fix, or narrow AC 15.
3. Finding 7: fix the memory growth, or record it against the Bounded lifetime Decision.
4. Finding 8: fix the facing-order leak here, or as a follow-up.
5. `ip-check.md`: add a dated note naming `EntryShare` for counsel.

## Status after task 12 (2026-12-09)

Retiring capture reach removed findings 1–4 and nit items on the reach boundary, `box_corner`, `clips_ray` and the corrupt `ClipNote`. Task 12 also fixed finding 10 and the drift items in `args.rs`, `probe_tile_constant_gate.rs`, `probe_cache/entry.rs`, `shading.rs`, `hit_tests.rs`, `placement_memo.rs` and `reach_geometry/dense.rs`; finding 9 is moot (fidelity text was mover-only and stays so). Open: 5–8, 11–13, the remaining nits and drift, and owner decisions 3–5.

## Fix loop 1 (2026-12-09), uncompiled at commit

Owner decisions applied: #7 fixed (records re-stamp on re-shade; also on a clean judged serve, so a moved entry stays findable), #8 fixed (facings assigned in content order), and a dated `ip-check.md` note on the share table.
- **5:** the current snapshot is refreshed at stage end after every record set it serves.
- **6:** new probe part `ProbePart::Filing` (`RPF1`, key digests G and D only, under R) names where a probe's summary and entry were last filed; `ProbeCache::file` removes the previous ones; `serve_judged` moves rather than copies. Replaces the `superseded` mechanism.
- **7:** stamps converge on the current G; each held stamp keeps only the folds that resolve differently from the current build.
- **8:** `Facings::assign` sorts faces by content before grouping; each facing takes its content-least face's frame. A distant edit can still move a shared facing's frame when the edited face is or becomes its content-least member.
- **11–13** and the nits and drift listed in *Status after task 12*, except: budget-0 note, extra stopped-build interleavings, raw f64 folding (unverified), AC 27 (accepted), and telling counsel that side ids fold a texture-name digest (needs owner).
- Landing docs to add: the filing part, re-stamping and the stage-end snapshot refresh (`build_pipeline.md` §Build Cache); content-order facings (`resource_management.md` §5.4).
- **Gate (2026-12-09):** one compile fix (`tile_size_tests.rs` used the renamed `probe_key_of`); `cargo fmt` on the three crates. The `prl-build` bin suite passes (3335, 46 ignored), the fence and tile gates pass, level-format's reflection-probe tests pass (39), `postretro-cli`'s probe tests pass, clippy `-D warnings` clean for all three crates.
