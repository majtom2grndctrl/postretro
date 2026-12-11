# reflection-probe-bake-optimisation — review panel 2 (2026-12-09)

**Panel:** 5 depth lenses (opus): tracers for the cache part lifecycle, reach removal and keys, and content-order facings; an adversarial tester on the cache upkeep; a contract verifier for formats and IP fences. Plus 2 hygiene + drift passes (sonnet).
**Scope:** `440e971c5..HEAD` at 374829657 (task 12 and fix loop 1), 3 slices, read-only (no cargo).
**Verdict:** request changes. No 🔴. No sequence found that makes a warm build's bytes differ from cold, or that removes a part a probe needs for its bytes. Reach removal traced clean. Five items need owner decisions (end of file).

## Code findings

### 🟡 Should fix

1. **Edits that change a probe's ray key R orphan its old parts, which then outrank live records at the sweep** (2×: adversarial, lifecycle tracer). `lookup.rs:313-332` (filing keyed by `lookup.ray_key`), `identity.rs:71-98`, `probe_parts.rs:72-74, 239-252`, `price.rs:39-44`. A box-fit change, a bound glossy face, an excluded or kept-contact brush edit, or a removed probe leaves the old R's entry, summary, filing and records. The strict tier order drains every record set before any orphan entry: review-1 #6's thrash, now on R-changing edits. Some orphans are intended (tile-size round trip, PR11). The `lookup.rs:291-292` claim "a probe keeps one summary and one entry however its keys move" is too strong. Fix needs an eviction rule that ranks unreferenced parts first, which touches the strict-tier Decision — owner.
2. **A dead geometry snapshot is left behind on every geometry edit** (lifecycle tracer). `snapshot.rs:242-250, 275-278`, `lookup.rs:280-286`. Re-stamping leaves nothing naming the old snapshot (≈26 MB at 500k triangles). It evicts first in its tier, so it costs uncounted budget headroom, not locality. `assert_live_parts_equal_cold` (`probe_records_tests.rs:472-477`) skips `ProbePart::Geometry`, so tests claiming "exactly the parts a cold build files" don't check snapshots. Fix: at stage end remove each earlier snapshot this build read once no record set still carries its stamp; add Geometry to the helper.
3. **A distant edit still moves probes through the global facings** (facings tracer). `facing.rs:111-136`. Facings are global; leaders are created in content order (centroid x first). An added or edited face that becomes a leader can demote a later leader and cascade along chains of normals under 1° apart, moving a facing the edited face never joins (worked example: H's frame 0.9° → 1.7° after adding E at 0°). The leader is the least-x member map-wide, so any bit change to it re-frames every probe on that facing. Contradicts `index.md:25` ("a distant edit then moves no probe's tiles"); locality only. `review-1.md` "Fix loop 1" understates it. Options: per-probe frame from its own group's content-least face (touches derived, authored, capture point and the memo), or record the residual — owner.
4. **`ip-check.md` 2026-12-09 notes undercount the entry's per-light data** (IP verifier). `EntryShare` also stores `ShareReport` (`entry.rs:49-52, 92`; `share.rs:73-81`): animated-light count, covered fraction and `totals: [f32; K]`, one per stored light. It feeds only `log_probes`. Notes also say "per animated light" (entries are per stored slot, K) and don't say lights are named by rank. Fix: name the report in all three notes, or drop it from the entry (changes the log on a hit) — owner.
5. **`index.md:45` IP-shape fence still says no entry holds per-light results**, with no dated note to the 2026-12-08 ruling (IP verifier). `index.md:34` ("reach-scoped key") and `:44` ("only the compiler clips, at `low`") are stale since reach retired (2×).
6. **Record stamp docs say "traced against"; a stamp now means "valid at"** (IP verifier). `record.rs:7-9, 172-174, 273-276`, `snapshot.rs:107-108`, `plan.rs:64`, `probe_capture.rs:115-116`. The invariant is that a stamped set equals what a trace at that geometry records.
7. **README rename instructions produce non-existent textures** (reach/facings hygiene). The source maps spell `50-free-textures/concrete_pavement_036`, the glossy maps `test/concrete_carved_gloss`; replace the whole token. The "A script rewrote texture names" opening contradicts "no swap script is committed".

### 🟢 Nits

- Twins (identical R) in one window: the first's `serve_judged` removes the home entry the second needs, so the second re-shades; `--jobs`-dependent counters (2×). Retry `serve_entry` under the current keys before re-shading.
- A served probe never repairs a stale or missing filing: stopped builds and pre-change caches orphan parts on the next move (2×). Rewrite the filing in `serve` when it doesn't name {G, D}.
- `file` removes superseded parts even when the new entry's put failed (2×); skip removals on a failed put.
- `serve_judged` re-stamps records before `file`; call `file` first so a stop between them loses nothing.
- A corrupt filing is treated as absent with no warning; a stopped stage skips `cache.finish()`.
- `serve_judged` takes home from `records.stamp`; a probe whose records stayed at an old stamp (priced off) misses where `Filing.stamp` would hit.
- `probe_fidelity_tests.rs:84-93` "no probe marked approximate" assertion is vacuous (2×); `interactive_high_equals_release_glossy` sets no fidelity (glossy-included rests on the stage having no fidelity input); `edge_no_probes_writes_no_entry` checks three parts, not `ProbePart::ALL`; `tile_size_round_trip` doesn't assert no other-size record read.
- `content_cmp` isn't total (bit-identical coincident faces tie to index order; matters in `capture_point.rs:59-63`); the identity brush sort isn't total over f64 hull bytes; `glossy_census.rs` `coplanar_planes` still id-order (log only); `assigned_facings_follow_content_whatever_the_face_order` checks one permutation, no distant-add case.
- `resolve.rs:75` unreachable Miss arm and ragged doc wrap at 100-102; `Source::Records` `rewrite` doc could say "re-file under this build's stamp".
- Format-only churn from `cargo fmt` is mixed into the diff.
- Fence gate: `Recorded`, `Recording`, `Snapshots`, `Stamp` could go in a stricter list for the PRL-writer scan only.
- A stale recipe naming `--reflection-probe-reach` now fails at prl-build time, not manifest parse.

## Comment drift

### 🟡

- `probe_cache/identity.rs:30`: "Neither the capture's ray length nor ..." justifies leaving out an input that no longer exists.
- `probe_records_test_fixtures.rs:152`: "because probes capture at full reach".
- `ip-check.md:22` (E1), `:29` (Tencent "for E1"), `:36` (Nintendo "for E1"), `:81` (fence 6): reach reviewed as live, no retirement note. `:31` (Tencent '451 "per-light stored values would move closer; R2 stores none") and fence 1 (`:76`) don't point at `EntryShare` — counsel question on '451 — owner.
- `plan.md:82` (task 9 path: clean serve "leaves the old copy"; "14 type names", now 16), `plan.md:120` ("a new arm" for the renamed signal).

### 🟢

- `cache/probe_parts.rs:27-31`: `Entry` doc omits the share report; `Summary` doc narrower than `summary.rs:1`.
- `hit_tests.rs:543` comment trails a brace; `capture_exclusion_ties.rs:20-22` long line.
- `index.md:33` "one entry, one summary and at most one record set" — the filing is a fourth per-probe part.

### Landing list additions

- `build_pipeline.md:366` (step 14 capture-reach clause), `:930` (Bake fidelity "Planned, not built: capture reach…"), `:904`, `:926`.
- `resource_management.md:448` ("Faces are taken in id-17 order") — content-order facings and the residual distant-edit behaviour.
- `build_pipeline.md` §Build Cache: the filing part, re-stamping, stage-end snapshot refresh, and that undoing an edit no longer serves the pre-edit parts (one summary and one entry per probe).

## What's done well

- Reach removal is complete and consistent: restored files match task 9 byte for byte apart from formatting; every input E lost with the shadow digest survives in I or D.
- Re-stamping is exact: a fold that resolves differently under the snapshot can only become `None` under the current set, so the ray re-traces.
- `refresh_current` with the `ProbePart::ALL` order keeps the current snapshot newest in its tier, ties included.
- The filing holds key digests only; the fence gate now scans the real PRL writer.

## Owner awareness

Undoing an edit or switching branch no longer serves the pre-edit parts: each probe keeps one summary and one entry, so an undo is judged like an edit (clean probes served after a check, crossed rays re-traced). Before fix loop 1 the old parts served directly until the sweep took them.

## Owner decisions

1. Finding 1: rank unreferenced parts before live records at the sweep (touches the strict-tier Decision), or record the residual.
2. Finding 3: per-probe facing frames, or record the residual against `index.md:25`.
3. Finding 4: name the share report in the counsel notes, or drop it from the entry.
4. `ip-check.md`: mark capture reach retired, and add a '451 cross-reference or counsel question for the share table.
5. Undo cost: accept and document, or keep one previous generation of parts.

## Fix loop 2 (2026-12-09)

Owner decisions recorded in `plan.md` (Owner decisions after review panel 2). Fixed: finding 2 (stage-end removal of a snapshot once every set read under it is re-filed and no probe kept its set unread; residual: a set under a ray key no probe of this build has can lose its snapshot, locality only), 4 (counsel notes name the share report, per stored slot, by rank), 5 (dated notes in `index.md`), 6 (stamp means "valid at"), 7 (README tokens), the twins nit (retry under current keys), filing repair on a direct hit (`refile`), no removals after a failed put, `file` before re-stamp, a corrupt-filing warning, the test nits and the comment drift; `ip-check.md` marks reach retired and adds counsel question 7 ('451). Not done: home key from the filing — unsafe (records at G0 with a fresh G1 entry can judge clean against a revert G2 and serve wrong bytes); documented on `serve_judged`. No write-failure seam exists, so the failed-put path has no test.
- **Gate:** the `prl-build` bin suite passes (3338, 46 ignored), the fence and tile gates pass, clippy `-D warnings` clean for the compiler, level-format and cli crates, fmt clean.
- **Landing docs to add:** stage-end snapshot removal and its residual, filing repair on a direct hit.

## Solo review of fix loop 2 and fix loop 3 (2026-12-09)

One opus reviewer (tracer, adversarial, hygiene) on `52f5ed22b..2b0358829`: no 🔴, no byte or needed-part hazard. Fixed: twins in separate windows no longer block snapshot removal; `refile` removes stale parts before writing the filing; the last "traced against" stamp docs; AC 16's vacuous "approximate" clause; a doubled date in `ip-check.md`. Recorded residual: a map whose records budget prices some probes off removes no snapshot and keeps one earlier snapshot per geometry edit until the sweep. New tests: `twins_in_windows_of_their_own_leave_one_snapshot`, `a_probe_priced_off_keeps_the_snapshot_its_set_names`, `a_probe_served_with_its_set_unread_keeps_the_snapshot_its_set_names` (each fails if its `note_unread` guard is removed). Not fixed (🟢): a snapshot read back `Lost` is never removed; a stopped stage after a full re-stamp leaves the old snapshot to the sweep.
- **Gate:** the `prl-build` bin suite passes (3341, 46 ignored; one new test's expected work corrected to "judged, not lost"), gates pass, clippy and fmt clean.
