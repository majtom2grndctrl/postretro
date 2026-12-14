# E26--map-cli-face-edits — plan of record

mode: resumable
status: approved
read at: 981b3e487

## Block — Texture lock 4 (cleared)

Owner, 2026-12-13: take TrenchBroom's bytes. The CLI exists so TrenchBroom maps become the source of truth agents and humans share, retiring the map-generating scripts; matching the editor outranks matching earlier tool output. The brief's row is restated.


Task 1's port writes shipped `move`'s bytes on every Valve 220 line, but not on 343 of 377,814 Standard face lines (0.09%). Those are every `content/dev/maps` brush moved by (16,32,48), (-24,40,-8) and (0.5,-1.25,7); the lines are listed in `translation-diff.tsv`. Only offsets differ. Each difference is a place where shipped `move` departs from v2026.2; restoring each departure in the port reproduces shipped's bytes:
1. `style::correct` snaps by `|v − round(v·2^d)/2^d|`. v2026.2 `vm::correct` (`VmLib/include/vm/scalar.h`) tests `|v − round(v·2^d)| < ε`, so `correct(x, 4)` snaps only near zero. Shipped writes `-38.75` where TrenchBroom writes `-38.750977` (~258 lines).
2. Shipped divides by the scale as `f64`; TrenchBroom uses the `f32` scale (~30 lines).
3. Shipped turns Standard axes by Quake's sin and cos on the `f64` rotation; TrenchBroom uses `rotateAxes`, a quaternion on the `f32` rotation (~55 lines).
"One rule" holds; shipped `move` was not exactly TrenchBroom. Texture lock 4 asks for shipped bytes, so it needs the owner. Task 1 code is in the working tree, uncommitted.

## Earlier block (cleared)

Texture lock 2 and 3 cited TrenchBroom v2026.2 tests that assert no fields. The owner accepted the restated rows and the fixtures F1–F4, 2026-12-13; the brief carries the new wording.

## Corrections
- Path order puts `retexture` and `rename-texture` before the transform, so a stop on `computeRotationAngle` halts only the alignment verbs. That question is pinned below without a stop, so the transform slice goes first. It tests the riskiest premise: one rule writes shipped `move`'s bytes.
- "TrenchBroom v2026.2's own UV coordinate-system tests" (Texture lock 5) → those tests are sections of `tst_BrushFace.cpp`: `testSetRotation_Paraxial`, `testAlignmentLock_Paraxial`, `testAlignmentLock_Parallel`, `testValveRotation`, `testCopyUVCoordSystem` and `move45DegreeFace`. `tst_UVCoordSystem.cpp` holds only a snapshot type check. The port runs those sections. The numbers they assert are axes, rotation fields and vertex UVs.
- Research FS-1: "carries read a held 0 as 1" → v2026.2 `ParallelUVCoordSystem::transform` returns early when either scale is 0, leaving every texture field and the axes; only the points move. The port follows TrenchBroom, so a carry or a move of a face held at scale 0 keeps its texture fields. `show` reads it as 1 (`safeScaleAxis`), as the Decision says. Shipped `move` read 0 as 1 for its offset wrap. No `content/dev/maps` face holds scale 0 (grep), so the regression row is unaffected.
- `face set rotation` "turns its axes about the normal" → v2026.2 `ParallelUVCoordSystem::setRotation` turns them by `new − old` (an `f32` difference, skipped when 0) about the texture normal `normalize(cross(u, v))`. That equals the face normal when the axes lie in the face's plane. The port uses the texture normal. FS-2 holds as stated.
- `build_pipeline.md` §Edit verbs, §Map editing and §The project marker already state the contract this brief builds; promotion amended them. Landing removes the face verbs, the texture lock, the new-face rule and the manifest read from §Edit verbs' "Not yet built" line, and corrects any detail the build changes.
- Every Path seam exists at 981b3e487: `exact::write::{new_surface, initial_axes}`, `edit::translate::{translate_face, locked_surface, lock_rotation}`, `verbs::edit::linked::{prove, Rigid}`, `merge::linked::{Motion, match_instances}` (`face_order` private), `edit::facing::turned`, `query::diff::textures::TextureSizes`, `verbs::walk::maps_under`, `manifest::FaceDefaults` (landed with the install brief: `[trenchbroom.face_defaults]` scale, offset, rotation), `project::Project::discover_if_any` (the walk `refs` uses), `verbs::edit::moves::once_each`, `reshape::exposed::Exposed::surface`, `select::Matcher::Texture`.

- Default alignment 7's grep gate ("no path under `crates/tool` names TrenchBroom's per-user games folder") → `trenchbroom install`, landed after this brief was read, writes that folder by design. The gate covers `crates/tool/src/map/`, where every map command lives, so no map edit reads it: the row's meaning holds.

## Delegated answers
- `computeRotationAngle` for a pure translation: v2026.2 `ParallelUVCoordSystem::computeRotationAngle` measures from `R·u` to `q(n_old→n_new)·v` about the new normal, where `R` is the transform without its translation and `q` the shortest rotation between normals. For a translation that is the angle from `u` to `v`: 90 or 270 for orthogonal axes. `transform` adds it, then `normalize_degrees` and `correct(…, 4)`. Shipped `move` (`edit::translate::lock_rotation`) computes the same; it stands, and no stop is needed.

## Pins from v2026.2 source (tag `v2026.2`, read 2026-12-13)
- Linked sync transforms each clone with lock on: `LinkedGroupUtils.cpp`, `brush.transform(worldBounds, transformation, true)`.
- New Valve face: `ParallelUVCoordSystem(point0, point1, point2, attribs)` takes `computeInitialAxes(normal)`, then `applyRotation(u, v, normal, double(attribs.rotation()))`. `applyRotation` takes radians, so the default rotation turns the axes by that many radians while the field records it in degrees. The port reproduces it. Fixture F1 confirms it (Default alignment 5).
- `applyRotation` is `quatd{normal, angle}` applied to both axes.
- Standard new faces keep the default attributes verbatim (`tst_BrushBuilder.cpp` `createCubeDefaults`).

## Fixtures the owner saves in TrenchBroom 2026.2
The automated rows that compare with "a map TrenchBroom saved" need these. Texture lock stays on; textures are any found PNGs. Saved under `crates/tool/tests/fixtures/map/tb/` as `<fixture>-before.map` and `<fixture>-<operation>.map`, each after map edited from the before map, nothing else changed.
- **F1** (Default alignment 5): in a scratch project whose `postretro.toml` sets `[trenchbroom.face_defaults]` `offset = [16, 8]`, `rotation = 30`, `scale = [2, 2]`, after `postretro trenchbroom install`, one box brush drawn in a Valve 220 map and one in a Standard map.
- **F2** (Texture lock 3, Linked groups 9, manual row 1's preview): a Valve 220 map with a three-instance link: the source, a copy turned a quarter about z, and a copy mirrored across x. From that before map, one after map per operation, each on one wall face of the source instance: rotation set to 90; reset alignment; align to face; a retexture.
- **F3** (Linked groups 5): a Standard map with a two-instance link, the copy turned 30° about z; after it, one face's X offset in the source instance moved by 16.
- **F4** (Texture lock 2, proposed wording): a Standard map with one brush. From it, one after map per motion: a quarter turn and a half turn about z, and a flip across each axis.

## AC-to-proof

| AC | Proof | Status |
|---|---|---|
| Face verbs 1 — `retexture` on a brush: name only, alignment text kept, counts per old name | `retexture_on_a_brush_changes_only_texture_names` | achievable as stated |
| Face verbs 2 — `kind:face 'texture:a/*'` vs `'texture:a/*'` | `retexture_kind_face_texture_glob_changes_only_matching_faces` | achievable as stated |
| Face verbs 3 — `in:hall` members, `region:hall` refuses naming `in:hall` | `retexture_in_region_skips_the_region_brush`, `face_verbs_refuse_region_and_name_in` | achievable as stated |
| Face verbs 4 — unfound name warns with close matches, writes | `retexture_unfound_texture_warns_and_writes` | achievable as stated |
| Face verbs 5 — `rename-texture` over a directory, case-aside match, as typed, `--json` per file (RT-3) | `rename_texture_directory_case_aside_json` | achievable as stated |
| Face verbs 6 — locked region in one map: nothing anywhere; `--force-lock` flags | `rename_texture_lock_refuses_everywhere` | achievable as stated |
| Face verbs 7 — second map read-only: nothing written (RT-1) | `rename_texture_read_only_refuses_before_any_write` | achievable as stated |
| Face verbs 8 — folder plus symlink: written once (RT-2) | `rename_texture_dedupes_by_canonical_path` | achievable as stated |
| Face verbs 9 — second folder refuses a temp file: first written, reported, exit 1 (RT-6) | `rename_texture_io_failure_reports_written_maps` (unix permission test) | achievable as stated |
| Face verbs 10 — third read-only with no match: exit 0 (RT-4) | `rename_texture_unmatched_read_only_map_is_not_written` | achievable as stated |
| Face verbs 11 — lost earlier write warns; records only written maps (RT-5) | `rename_texture_lost_write_and_records` | achievable as stated |
| Face verbs 12 — unfound new name warns once | `rename_texture_unfound_warns_once` | achievable as stated |
| Face verbs 13 — no match refuses with close matches; equal/`--resolve` exit 2; case-only renames | `rename_texture_argument_refusals` | achievable as stated |
| Face verbs 14 — `face set` scale/offset; `rotation+=90` Valve turns axes and projection, Standard field only; brush sets every face | `face_set_fields_and_relative_ops` | achievable as stated |
| Face verbs 15 — `plane` oblique Valve; Standard refuses; `fit 2,1` on 256/64; missing or unreadable refuses (FT-1) | `face_align_plane_and_fit` | achievable as stated |
| Face verbs 16 — locked face edit refuses; `--force-lock` flags | `face_edit_lock_and_force_lock` | achievable as stated |
| Face verbs 17 — brush entity plus its brushes: once each (SL-1) | `face_ops_apply_once_per_face` | achievable as stated |
| Face verbs 18 — `rotation=0` on turned axes, field 0: no byte; `rotation=90` = `+=90` (FS-2) | `face_set_absolute_rotation_from_stored_field` | achievable as stated |
| Face verbs 19 — `fit` default one repeat | `face_align_fit_defaults_to_one_repeat` | achievable as stated |
| Face verbs 20 — typed zeros exit 2; `show` reads held 0 as 1 (FS-1) | `zero_scale_arguments_and_held_zero` | achievable as stated |
| Face verbs 21 — `show` texels per unit and repeats; unfound says so | `show_face_alignment_numbers` | achievable as stated |
| Face verbs 22 — unreadable PNG: `show` says so; carry warns naming file (FT-2) | `unreadable_png_show_and_carry` | achievable as stated |
| Default alignment 1 — map rule `2 2` with count; unheld takes project, reports file | `new_face_scale_from_map_then_project` | achievable as stated |
| Default alignment 2 — tie takes project | `new_face_scale_tie_takes_project` | achievable as stated |
| Default alignment 3 — `STONE/A` `2.0 2.0` counts, writes `2 2` (DA-2) | `new_face_scale_case_aside_by_value` | achievable as stated |
| Default alignment 4 — `reset` tally from the map as read (DA-1) | `face_align_reset_tallies_the_map_as_read` | achievable as stated |
| Default alignment 5 — offset and rotation defaults, Valve and Standard, as TrenchBroom's builder gives | Standard: `createCubeDefaults` ported; Valve: fixture F1 | achievable as stated; needs F1 |
| Default alignment 6 — outside project and empty defaults write `1 1` built-in; reader refusals exit 1; `set` refuses; `show` runs | `manifest_read_by_every_edit_verb` | achievable as stated |
| Default alignment 7 — same bytes regardless of the user games folder; grep gate | `default_alignment_ignores_user_games_folder`, `no_tool_path_names_trenchbroom_user_games_folder` | achievable as stated |
| Default alignment 8 — cut verb's exposed face | `exposed_face_takes_new_face_rule` | achievable as stated |
| Default alignment 9 — per-field sources, text and `--json` (DA-3) | `new_face_report_names_each_field_source` | achievable as stated |
| Default alignment 10 — unfound texture carry warns, wraps 1; `move` warns, same bytes | `unfound_texture_carry_and_move_warn` | achievable as stated |
| Texture lock 1 — Valve projection invariant under quarter, half, mirrors plus translation | `valve_lock_keeps_every_vertex_uv` | achievable as stated |
| Texture lock 2 — Standard: ported `testAlignmentLock_Paraxial` passes; quarter, half and mirrors give the fields of a TrenchBroom-saved map (restated, owner 2026-12-13) | `paraxial_lock_keeps_cube_uvs` (port); fixture F4 | achievable; needs F4 |
| Texture lock 3 — Valve rotation field: `testValveRotation` for `face set rotation`, a TrenchBroom-saved map for reset, plane and carry (restated, owner 2026-12-13) | `valve_rotate_uv_matches_trenchbroom` (port); fixture F2 | achievable; needs F2 |
| Texture lock 4 — pure translation: shipped bytes except the three named departures, which take TrenchBroom's; digest from the new rule (restated, owner 2026-12-13) | `translation_through_the_general_rule_matches_shipped_move` (Valve lines checked against shipped before the swap; `translation-diff.tsv` lists the 343 Standard lines and their cause) | achievable |
| Texture lock 5 — ported TrenchBroom UV tests give its numbers | `tst_BrushFace` sections listed under *Corrections* | achievable (clarified, *Corrections*) |
| Linked groups 1 — three instances, quarter and mirror: `face set`, `face align`, `retexture` land; per-vertex UV; still prove | `face_edits_carry_into_turned_and_mirrored_instances` | achievable as stated |
| Linked groups 2 — one face in two instances shifts once (LK-1) | `relative_face_op_applies_once_across_instances` | achievable as stated |
| Linked groups 3 — copy with differing rotation takes whole face, flagged (LK-2) | `carry_replaces_a_differing_copy_and_flags_it` | achievable as stated |
| Linked groups 4 — `rename-texture` turned instance names only; unproved link renames (LK-3, LK-7) | `rename_texture_in_linked_instances_in_place` | achievable as stated |
| Linked groups 5 — 30° instance: Valve invariant (VX-1); Standard fields as TrenchBroom's saved map | Valve: `valve_carry_at_30_degrees_keeps_uvs`; Standard: fixture F3 | achievable as stated; needs F3 |
| Linked groups 6 — unproved link refuses naming it | `face_edit_unproved_link_refuses` | achievable as stated |
| Linked groups 7 — copy in locked region refuses; `--force-lock` flags (LK-4) | `face_edit_copy_in_locked_region` | achievable as stated |
| Linked groups 8 — `retexture --dry-run` counts three (LK-5) | `retexture_dry_run_counts_carried_faces` | achievable as stated |
| Linked groups 9 — TrenchBroom-saved quarter and mirror: name only on copies (LK-6) | fixture F2 (retexture before map) | achievable as stated; needs F2 |
| Linked groups 10 — geometry verb in turned instance refuses | existing `linked_exact` refusal test, re-run | achievable as stated |
| Surface 1 — guide commands run from a bundle and pass; `--help` lists verbs | `guide_tests` (existing harness), help test | achievable as stated |
| Surface 2 — guide texture-swap example with `kind:face`, only old-name faces change | guide test assertion | achievable as stated |
| Surface 3 — grep gate: no compiler, level-format or engine crate calls the reader; no FGD in the diff | `face_defaults_reader_stays_in_the_tool` + diff check at preflight | achievable as stated |
| Manual 1 — owner, TrenchBroom: turned and mirrored instances open unlinked-free, save changes no face line | owner, in-engine | manual |
| Manual 2 — owner: TrenchBroom brush and `brush box` read the same alignment | owner, in-engine | manual |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | UV module `map/edit/uv/` (`parallel.rs`, `paraxial.rs`, one `transform(face, motion, size)`): port `ParallelUVCoordSystem::transform`, `computeRotationAngle`, `setRotation`, `ParaxialUVCoordSystem::transform`, the zero-scale early return, and the ported `tst_BrushFace` sections. First record a digest of shipped `move` over every `content/dev/maps` brush under a fixed set of deltas. Then route translation lock through the rule and prove the digest unchanged (Texture lock 1, 4, 5) | implementation agent, integrating executor reviews | — || done: `map/edit/uv/` (`mod.rs` `transform(face, invariant, motion, size)`, `parallel.rs`, `paraxial.rs`, `tests.rs`) ports the v2026.2 lock-on transforms, `computeRotationAngle`, `setRotation`, `computeInitialAxes` (shared with `exact::write`) and the zero-scale return; `map/vm.rs` ports the `vm` scalar, vector, matrix and quaternion helpers, and its `correct` is now the only one (`style::correct` was the scaled variant, removed). `translate_face` goes through `uv::transform`. Tests: `paraxial_lock_keeps_cube_uvs`, `parallel_lock_keeps_cube_uvs`, `paraxial_rotation_turns_the_axes_about_the_texture_normal`, `valve_rotate_uv_matches_trenchbroom`, `moving_a_45_degree_valve_face_keeps_its_texture`, `valve_lock_keeps_every_vertex_uv`, `a_face_held_at_scale_zero_keeps_its_texture_fields`, `translation_through_the_general_rule_matches_shipped_move` (digest from the UV rule after the owner's ruling). Not ported: `testCopyUVCoordSystem` (`updateNormalWith*`, no lock-on caller; revisit for `face align plane`) and the lock-off checks. Departures: `acosf` via `libm::acos` in `f64` (libm `acosf(0)` lands a step under π/2); collapsed points fall back to the transformed normal so `move`'s overflow refusal still fires. Side effect: a point or `origin` coordinate in (−0.001, 0] now prints `0`, not `-0`, as TrenchBroom's `correct` gives; no dev map or test changed. Full `postretro-cli` suite 861 + 19 passed |
| 2 | Manifest read in every edit verb: walk from the map, refuse exit 1 with the reader's message, built-ins when absent. New-face resolver: map tally per texture (case aside, by value, map as read), project, built-in, per-field source. `new_surface` takes the resolved alignment, with Valve rotation as the constructor applies it. Exposed faces and `brush` verbs report sources in text and `--json` (Default alignment 1–3, 5 Standard half, 6–9; Surface 3) | implementation agent | 1 || done: `map/edit/new_face.rs` (`ProjectDefaults::above`, `NewFaces` tally built once from the map as read, `Resolved` with a `Source` per field: map with counts, project with the manifest path, built-in). The manifest read sits in `verbs/edit/mod.rs` `open()`, the one entry for `set`, `unset`, `add`, `remove`, `move`, `brush`, `push`, `clip`, `carve` and `intersect`; `merge-brushes` is not an edit verb by §Map editing and makes no new face, so it does not read it. `exact::new_surface` takes the resolved attributes; Valve axes come from `parallel::constructed_axes` (initial axes, then the rotation read as radians, applied even at 0, so a −y face writes `[ 1 0 0 0 ]` where shipped wrote `-0`). The report gains `new_faces` (JSON, `[]` when none) and a `new faces:` text block, one entry per texture. A held zero scale counts as 1 in the tally. Gates delivered here, in `tests/map_face_defaults.rs`: `no_map_source_names_trenchbrooms_user_games_folder` (scoped to `src/map/`, see Corrections) and `face_defaults_reader_stays_in_the_tool`. Tests: 3 resolver unit tests, 3 `new_surface` tests (the `createCubeDefaults` port, the radians quirk, no `-0`), 6 CLI tests, 3 process and gate tests. Full suite 873 + 22 passed. Review note: `new_face.rs` renders JSON through `verbs::json`, the only `map/edit` module that does |
| 3 | Face selection: brush, entity and group expand to faces; `region:` refuses naming `in:`; once-each dedupe. `retexture` with per-old-name counts and the unfound-name warning, in place for unlinked faces (Face verbs 1–4, 16, 17) | implementation agent | 2 || done: `verbs/edit/faces.rs` (`select` → `HeldFace { face, brush, node, entity, line }`, once each in file order; `region:` refuses by how the grammar reads the word, naming `in:`; a selection reaching no face refuses, exit 1, while a point entity among other objects is skipped; `refuse_in_links`, the one place task 5 replaces, refuses only faces that would change). `verbs/edit/retexture.rs`: `Transaction::retexture_face` rewrites only the name in the line as read (`Face::set_texture`, `document::texture_span`), verified by a new `Post::Texture`. A face already holding the exact name is left as it is and noted. The report adds `retextured` (JSON) and per-old-name counts (text). An unfound name reuses the geometry verbs' `texture_warning`. Help and dispatch wired. Tests: 9 in `retexture_tests.rs`. Full suite 882 + 22 passed. Help note: the shared linked-group sentence holds for `retexture` only after task 5 |
| 4 | Multi-file plan-then-save seam (`map/save` level, reusable by `update-prefabs`), then `rename-texture`: canonical dedupe, every file's read-only and changed-on-disk test before the first write, per-file lock and `--force-lock`, lost-write per file, `--json` per-file list, in-place rename in linked instances (Face verbs 5–13; Linked groups 4) | implementation agent | 3 | |
| 5 | Linked face carry: correspondence from the map as read (`Motion` face order), carry through task 1's transform, the source is the first instance in file order, whole-face carry flagged, LK-6 compare by value, per-copy lock test, the unproved-link refusal, unfound and unreadable texture warnings, `move`'s new warning. Wired into `retexture` (Linked groups 1 retexture part, 2, 3, 6–8; Default alignment 10; Face verbs 22 carry half) | implementation agent | 1, 3 | |
| 6 | `face set` with `offset`, `scale`, `rotation`, `=`, `+=` and `*=`, comma pairs, typed-zero refusal, FS-2 rotation, carried through task 5 (Face verbs 14, 18, 20 typed half) | implementation agent | 5 | |
| 7 | `face align reset\|plane\|fit [u,v]`: reset through task 2's resolver; plane as v2026.2's align-to-face (pin the caller); fit by `TextureSizes`, with unreadable and missing refusals and the count-0 refusal (Face verbs 15, 19; Default alignment 4) | implementation agent | 5, 2 | |
| 8 | `show` on a face: texels per unit and repeats per axis, the held zero read as 1, unfound and unreadable reported (Face verbs 20 show half, 21, 22 show half) | implementation agent | 1 | |
| 9 | TrenchBroom-fixture rows: F1–F4 as test fixtures under `crates/tool/tests/fixtures/map/`, with tests (Default alignment 5 Valve; Texture lock 2, 3; Linked groups 5 Standard, 9); 30° Valve carry (Linked groups 5 Valve); three-instance turned and mirrored row (Linked groups 1) | integrating executor | 6, 7, owner fixtures | |
| 10 | Docs and surface: `docs/map-agent-guide.md` (verbs, the `kind:face` texture swap, `--dry-run` before a retexture, `show` alignment, rewritten new-face and project lines), `--help`, guide tests, grep gates, `docs/` changelog if kept (Surface 1–3; Default alignment 7 gate) | implementation agent | 6, 7, 8 | |

Tasks run sequentially on the feature branch: they share `verbs/edit/` seams, and one warm `target/` fits the disk. Each implementation agent reads the whole brief, `research.md`, this plan and the routed docs, edits only its named files, runs focused tests, self-reviews its diff once, and neither edits `plan.md` nor commits. The integrating executor reviews, updates the row and commits.
