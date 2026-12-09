# E26--map-cli-entity-edits — plan of record

mode: resumable
status: approved
read at: b162312f

Source under `crates/` and `sdk/` is unchanged since the brief's `read at` (18ad41150); every symbol the Decisions and Path cite was re-read at b162312f.

## Corrections
- Path: "Expose one public per-light check that the loop itself calls" → `quake_map::translate_light` lives in `format/quake_map.rs`, which only the `prl-build` bin compiles; `lib.rs` exposes `format::quake_map::{angles, entity_origin}` alone, so `crates/tool` cannot reach it. Planning around it by extracting the point, spot and sun translation (`translate_light` and the helpers it calls, all in `quake_map.rs`, none bin-only) into a child module the library also compiles, as `angles` and `entity_origin` are, behaviour-preserving in its own commit. `area_light.rs` keeps using the helpers through `pub(crate)` re-exports; area lights stay with `check`.
- Path: "the loop calls `translate_light`, then `authored_light_start_active`" → `translate_light` already calls `authored_light_start_active` (`quake_map.rs` line 359), and the `parse.rs` loop calls it a second time to fill `light_start_active_defaults`. The public check is `translate_light` itself, which the loop already calls; no new rule is needed. `_start_inactive=2` refuses through it (Light check row 4).
- research.md §Where the code stands: the translator's warnings are `log::warn!`. The tool installs no logger (`crates/tool/src/main.rs`), so they already reach no output; "not reported" holds without a filter. A test pins it (Light check row 5).
- research.md §Lock test: `meta/mod.rs` `brush_regions` is a field of `Meta`, built in `Meta::of`, not a function; `Solid::holds` (`geometry.rs`) counts a point on the surface as inside, which the "on a locked region's face refuses" row relies on.

## Environment notes
- This container runs tests as root, which can open a mode-0444 file for writing, so `a_read_only_map_is_refused_and_left_as_it_was` failed here before any change: `save.rs` detected read-only by a failed open. Task 5 also checks the mode bits, so Edit model 7 holds for root too, and the test passes here.

## Delegated answers
- How TrenchBroom 2026.2 rotates `angle`, `angles` and `mangle` on a transformed clone — `lib/TbMdlLib/src/EntityRotation.cpp` (`entityRotationInfo`, `applyEntityRotation`) and `Entity::transform`, read at tag `v2026.2`. The rule, which the Style module implements and the facing row tests:
  - Facing changes only when the transform's linear part is not exactly identity (`Entity::transform`); a pure translation never rewrites a facing key. `updateAnglePropertyAfterTransform` defaults true and PostRetro's `GameConfig.cfg` cannot turn it off (2026.2 reads only `scaleExpression` and `setDefaultProperties` into `EntityPropertyConfig`).
  - A point entity's origin maps as its definition box's centre: `origin' = T·(origin + c) − c`, `c` the FGD `size()` centre. Brush entities get no origin write.
  - Classname prefix `light`: `mangle` present → Mangle (yaw, −pitch, roll); else, when no key the FGD types as a link source is set, `angles` present → Euler, `angle` present → yaw only; else unchanged. PostRetro's FGD declares no link-source keys.
  - Other point classes: an FGD box whose xy centre is not zero blocks rotation (key unchanged). Otherwise the first key present of `angles`, `mangle`, `angle`; else the first the FGD declares in that order; else `angle`, which TrenchBroom then adds. `angles`/`mangle` take Euler; `angle` takes yaw with −1/−2 for up/down (z > 0.9 / < −0.9).
  - Euler pitch sign follows the class model's pitch type: inverted only for a Quake `.mdl`. PostRetro's FGD names `.obj`/`.gltf` models only, so Euler is positive-pitch-down.
  - Values: the direction or `entityYawPitchRoll` of `linear(T)·rotation(key)`, each component rounded to a whole degree (`vm::round`), yaw normalised to [0, 360), printed by `kdl::str_to_string`.
  - Unpinned, so a mirrored copy that must transform its facing refuses and names the link: a class the embedded FGD does not declare (its box, keys and model are unknown), and a class whose FGD model is a `.mdl`.
- Whether a pure translation rewrites the Valve rotation field — yes. `ParallelUVCoordSystem::transform` with lock on adds `computeRotationAngle`, which measures the angle from the stored `u` axis to the transformed `v` axis about the face normal; for a pure translation that is 90° or 270° for orthogonal axes, then `normalize_degrees` and `correct(…, 4)`. This explains design doc §10's 0 → 270. The Style module reproduces it; the moved-Valve-220-brush Style fixture confirms it. Standard faces follow `ParaxialUVCoordSystem::transform`.

## FGD typed keys and their readers
Inventory at b162312f (FGD row 3). Paths under `crates/level-compiler/src/` unless stated. "Plain form passes" means digits with an optional leading minus for `integer`, three such numbers in 0–255 for `color255`, any decimal for `float`.

| Key | FGD type | Classes | Reader | Verdict |
|---|---|---|---|---|
| `light`, `_falloff_range`, `style`, `_cone`, `_cone2` | integer | `Light`, `DynamicLight` bases; `light_area` (`light`, `_falloff_range`); spot classes (`_cone*`) | `format/quake_map.rs` `parse_optional_int` via `translate_light`; `area_light.rs` `translate_area_light` | agrees |
| `period_ms` | integer | `Light` base, `light_area` | `format/quake_map.rs` `parse_keyframe_animation`, f32 > 0, fraction kept | **disagrees → retype `float`** |
| `_color` | color255 | `Light`, `DynamicLight`, `light_area` | `format/quake_map.rs` `parse_color255` | agrees |
| `fog_pixel_scale` | integer | worldspawn | `parse.rs` worldspawn block, i64 clamped 0–8; bad value reads unset | agrees |
| `corpse_budget` | integer | worldspawn | `parse.rs` worldspawn block, u32 | agrees |
| `light_bounces`, `light_poses` | integer | `kinematic_mover` | `parse.rs` `parse_kinematic_light_bounces`, `parse_kinematic_light_poses` | agrees |
| `priority` | integer | fluid, gravity, push volumes | `parse/environment_volumes.rs` `parse_priority`, i32 | agrees |
| `_stream_priority` | integer | `stream_priority_region` | `parse/authoring_regions.rs` `parse_stream_priority`, 0–3 | agrees |
| `count` | integer | `entity_spawner` | `crates/sim/src/scripting/builtins/entity_spawner.rs` `count_from_entity`, u32 | agrees |
| `tint` | color255 | `fog_volume`, `fog_lamp`, `fog_tube` | `parse/fog_volumes.rs` `parse_fog_tint` | agrees |
| `emissive_color` | color255 | `emissive_volume` | `parse/emissive_volumes.rs` `read_color` → `parse_fog_tint` | agrees |
| `ambient_color` | color255 | worldspawn | none in `crates/` | no reader; left as typed (below) |
| worldspawn floats: `initialGravity`, `ai_wake_lead`, `_lightmap_density`, `_sh_density_fidelity`, `_bounce_fill`, `entity_shadow_min_*`, `nav_*` | float | worldspawn | `parse.rs` worldspawn block, `parse_positive_worldspawn_kvp` | agrees |
| light and mover floats: `_glow`; `speed`, `wait_ms`, `spin_speed`, `spin_accel`, `crush_damage`, `crush_interval_ms`, `auto_close_ms`, `light_ramp_start`, `light_ramp_end` | float | `light_area`; `kinematic_mover` | `area_light.rs` `read_glow`; `parse.rs` `parse_kinematic_mover`, `parse_kinematic_light_ramp` | agrees |
| trigger and volume floats: `rearm_ms`, `use_reach`, `gravity`, `force`, `_lightmap_scale`, `dilation` | float | `trigger_volume`, `switch`, gravity and push volumes, `lightmap_scale_region`, `sh_protect_volume` | `trigger_volumes.rs` `resolve`; `parse.rs` switch block; `parse/environment_volumes.rs`; `parse/authoring_regions.rs` | agrees |
| fog floats (`density`, `glow`, `radius`, `height`, `pitch`, `yaw`, falloffs, `saturation`, `min_brightness`, `light_range`, `scatter_bias`, `ambient_scatter`, `edge_softness`) | float | `fog_volume`, `fog_lamp`, `fog_tube` | `parse/fog_volumes.rs` resolvers | agrees |
| `emissive_min`, `emissive_max` | float | `emissive_volume` | `parse/emissive_volumes.rs` `read_multiplier` | agrees |
| emitter, trap floats: `rate`, `lifetime`, `spread`, `buoyancy`, `drag`, `initial_velocity_*`, `color_*`, `spin_rate`; `interval_ms`, `phase_ms` | float | `billboard_emitter`; `projectile_trap` | `crates/sim/src/scripting/builtins/billboard_emitter.rs` `component_from_entity`; `projectile_trap.rs` `timing_from_entity` | agrees |

Every integer and `color255` reader accepts the plain form. `count` and `corpse_budget` reject a minus sign, which neither key can mean.

Finding for the owner, not acted on: `ambient_color` has no reader in `crates/`, though `build_pipeline.md` §Custom FGD still describes it. Dropping or implementing it is outside this brief.

## AC-to-proof

Test names are proposed; each lands under `crates/tool/src/map/` unless stated. "Fixture" rows compare against files the owner saves in TrenchBroom 2026.2 (Manual row 1); they are automated once those files exist.

| AC | Proof | Status |
|---|---|---|
| Edit model 1 — every dev map and tool fixture round-trips byte-identical | `tree_round_trips_every_dev_map_and_fixture_byte_identical` | achievable as stated |
| Edit model 2 — `merge-brushes` output matches the recorded splice output | `merge_on_tree_matches_recorded_splice_output` against outputs recorded in task 1 | achievable as stated |
| Edit model 3 — untouched nodes byte-identical after each verb; only exact `// entity N` renumbering; header intact | per-verb `*_leaves_untouched_nodes_byte_identical`, one shared checker | achievable as stated |
| Edit model 4 — key set and move on one object compose | `transaction_key_set_then_move_writes_both` | achievable as stated |
| Edit model 5 — no splice path remains | grep gate test over `crates/tool/src/map` for `edit::apply`/byte-range splicing | achievable as stated |
| Edit model 6 — wrong print or broken postcondition refuses, writes nothing | `transaction_refuses_when_reparse_differs` and `…_when_postcondition_breaks`, through a `#[cfg(test)]` print seam | achievable as stated |
| Edit model 7 — changed-on-disk and read-only refuse | `save_refuses_file_changed_during_run`, `save_refuses_read_only_file` (extends `save.rs` tests) | achievable as stated |
| Style 1 — added entity, `origin` in place, moved brush match TrenchBroom fixtures | `style_matches_trenchbroom_fixture_*` | automated, needs owner fixtures |
| Style 2 — `// entity N` renumbering; added entity after the group's last child | `remove_renumbers_exact_entity_sequence_only`, `add_into_group_lands_after_last_child` | achievable as stated |
| Style 3 — `add --into` custom layer matches fixture | `style_matches_trenchbroom_fixture_add_into_layer` | automated, needs owner fixtures |
| Style 4 — moved group with nested linked instance matches fixture | `style_matches_trenchbroom_fixture_move_nested_linked_group` | automated, needs owner fixtures |
| Style 5 — `diff` of a moved brush reports moved, found and missing texture | `diff_reports_moved_brush_as_moved_with_found_and_missing_texture` | achievable as stated |
| Verbs 1 — `*=` with `--all`, string refusal, `+=` on `_color` | `set_relative_ops_*` | achievable as stated |
| Verbs 2 — integer and `color255` rounding and range | `set_rounds_integer_and_color255_results` | achievable as stated |
| Verbs 3 — decimal results without trailing zeros | `set_relative_op_prints_decimal_without_trailing_zeros` | achievable as stated |
| Verbs 4 — O19 composition | `set_assignments_compose_in_order` | achievable as stated |
| Verbs 5 — O20 per-op rounding; fractional absolute refuses | `set_rounds_each_op_and_refuses_fractional_assignment` | achievable as stated |
| Verbs 6 — missing key under `--all` refuses, names FGD default 300 | `set_relative_op_on_missing_key_refuses_naming_default` | achievable as stated |
| Verbs 7 — `unset` missing key exits 1 with close match; `--all` refuses | `unset_missing_key_*` | achievable as stated |
| Verbs 8 — owned keys refuse | `set_refuses_tool_owned_keys` | achievable as stated |
| Verbs 9 — `~2` removes the second in file order | `remove_tilde_two_removes_second_in_file_order` | achievable as stated |
| Verbs 10 — multiplicity, no match, malformed term | `edit_selection_multiplicity_and_exit_statuses` | achievable as stated |
| Verbs 11 — `add` class/shape mismatch; brush entity keeps face lines | `add_refuses_class_shape_mismatch`, `add_brush_entity_keeps_face_lines_byte_identical` | achievable as stated |
| Verbs 12 — removal refusals; group removes members; last-brush `add` refuses | `remove_refusals_and_group_members`, `add_refuses_taking_last_brush` | achievable as stated |
| Verbs 13 — O1 container dedupe | `move_and_remove_take_each_object_once` | achievable as stated |
| Verbs 14 — `~N` readdressed after remove | `remove_reports_tilde_readdressing` | achievable as stated |
| Verbs 15 — readdressing after `add` and `move` | `add_and_move_report_tilde_readdressing` | achievable as stated |
| Verbs 16 — `--dry-run` same report, no write | `dry_run_prints_real_report_and_writes_nothing` | achievable as stated |
| Verbs 17 — Agent surface commands exit 0 and the map compiles | `agent_surface_commands_run_and_map_compiles`: runs `prl-build` from the workspace target on the result | achievable as stated |
| FGD 1 — undeclared key refuses; `--undeclared`; `label` accepted | `set_undeclared_key_*` | achievable as stated |
| FGD 2 — choices warn; integer and `color255` plain forms | `set_value_forms_*` | achievable as stated |
| FGD 3 — typed-key table with readers; disagreeing keys retyped; `period_ms` float | table under §FGD typed keys; FGD edits; `set_period_ms_fraction_is_written` | achievable as stated |
| FGD 4 — undeclared class warns and passes | `set_and_add_on_undeclared_class_warn` | achievable as stated |
| Light check 1 — missing `_falloff_range` refuses; present is written | `light_check_*_falloff_range` | achievable as stated |
| Light check 2 — already-broken light warns, repair is silent | `light_check_broken_light_warns_and_repair_is_silent` | achievable as stated |
| Light check 3 — protected `_falloff_range` through `link:` refuses naming second instance | `light_check_mirrored_protected_key_refuses_naming_instance` | achievable as stated |
| Light check 4 — `_start_inactive=2` refuses with compiler message | `light_check_start_inactive_two_refuses` | achievable as stated |
| Light check 5 — missing `_color` writes with no translator warning | `light_check_missing_color_writes_silently` (log capture via `test-log-capture`) | achievable as stated |
| References 1 — rename guard, `--with-refs`, `_tags` drop | `refs_guard_rename_and_tag_drop` | achievable as stated |
| References 2 — remove guard; other carrier; unreferenced rename | `refs_guard_remove_and_other_carrier` | achievable as stated |
| References 3 — O16 whole linked instances | `refs_removing_every_instance_refuses` | achievable as stated |
| References 4 — classname never a reference | `refs_ignore_classname_tags` | achievable as stated |
| References 5 — door and its trigger removed together | `refs_remove_door_and_trigger_together` | achievable as stated |
| References 6 — O16 both `_tags` carriers removed | `refs_removing_every_tag_carrier_refuses` | achievable as stated |
| References 7 — `--with-refs` on unset/remove refuses | `refs_with_refs_on_drop_refuses` | achievable as stated |
| References 8 — script-only matches warn, scripts untouched | `refs_script_matches_warn_and_stay` | achievable as stated |
| References 9 — `_tb_name`, `label`, note text, equal `name` left and listed | `refs_with_refs_leaves_and_lists_non_references` | achievable as stated |
| Locks 1–16 | `lock_*`, one test per row, over one locked-region fixture family | achievable as stated |
| Linked groups 1–12 | `linked_*`, one test per row, over a three-instance fixture (identity, quarter turn, mirror) | achievable as stated |
| Notes, report and editor 1 — `--resolve` | `resolve_removes_note_in_same_write`, `resolve_note_in_locked_region_refuses` | achievable as stated |
| Notes, report and editor 2 — O3 dedupe and refusals | `resolve_dedupes_and_refuses_non_notes` | achievable as stated |
| Notes, report and editor 3 — `--json` report shape | `edit_json_report_lists_changes_in_diff_entry_shape` | achievable as stated |
| Notes, report and editor 4 — editor detection warn / none / unavailable | `editor_detection_*` through a detector seam | achievable as stated |
| Notes, report and editor 5 — lost write warns, repeats, revert wording | `lost_write_*` (O11) | achievable as stated |
| Notes, report and editor 6 — O4–O7 | `lost_write_kept_dropped_refused_dry_run` | achievable as stated |
| Notes, report and editor 7 — O17 `merge-brushes` replaces the record | `merge_brushes_replaces_lost_write_record` | achievable as stated |
| Notes, report and editor 8 — temp cache root; one record per map; symlink and relative paths | `lost_write_record_*` with a cache-root seam | achievable as stated |
| Notes, report and editor 9 — guide commands from a bundle; guide content; `--help` | extends `verbs/guide_tests.rs`; help test | achievable as stated |
| Scale 1 — cold `set`, `set --all` ×1000, `merge-brushes` vs read baseline | `map::stress_measure` gains the three runs (`#[ignore]`) | measure and report |
| Manual 1 — owner saves Style fixtures | owner, TrenchBroom 2026.2; inputs and edit list from task 8 | manual |
| Manual 2 — open, save, no diff after each verb | owner, TrenchBroom 2026.2 | manual |
| Manual 3 — editor warning on macOS and Windows; no-detector wording | owner | manual |
| Manual 4 — mirrored edits keep instances linked | owner, TrenchBroom 2026.2 | manual |
| Manual 5 — agent and author round trip | owner | manual |

Locks rows 1–16 and Linked groups rows 1–12 keep the brief's text; each gets its own test named in the result column at report time.

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Record `merge-brushes` splice-path output for every fixture its tests use, committed beside the fixtures, before any edit-model change | integrating executor | — | done: `merge/golden.rs` checks every test's `merge` against `tests/fixtures/map/merge-golden.tsv` (237 cases: every dev map with and without `--linked-groups`, plus each merge test's map); `merge_matches_recorded_splice_output_on_every_dev_map` |
| 2 | Lossless tree: entity, key, brush, face, comment, header and between-text nodes, each holding its source text; serialiser printing clean nodes verbatim. Round-trip every dev map and tool fixture (Edit model 1). Tests the riskiest premise | integrating executor | 1 | done with task 3 (one commit: `merge-brushes` was the only splice consumer, so the tree could not land without it). Every node owns the text before it; a removed node passes that text on. `tree_round_trips_every_dev_map_and_fixture_byte_identical` |
| 3 | Move `merge-brushes` onto the tree: `rewrite` mutates nodes, `verify` reads node text, `show.rs` `surface_text` reads the face node; retire `map/edit.rs`; grep gate (Edit model 2, 5) | integrating executor | 2 | done: all 237 recorded cases match; `no_byte_range_splice_path_remains_in_the_map_tool`; `map::` suite 293 pass, the root read-only test as noted |
| 4 | Split `map/verbs/mod.rs` along read and edit verbs, behaviour-preserving, own commit | integrating executor | 3 | done: dispatch and shared helpers stay in `verbs/mod.rs`; read verbs move to `verbs/read.rs`; `map::` suite unchanged |
| 5 | Transaction: operations on the tree, selections resolved once as read, re-parse and postcondition checks with a print seam, atomic save via `Opened::replace_with`; report built from operations in `diff --json` entry shape with `~N` readdressing; `--dry-run` (Edit model 4, 6, 7; Notes 3; Verbs 14–16 harness) | integrating executor | 4 | core done: `edit/mod.rs` `Transaction` (node ids on entities and brushes, renumbering, re-parse structure check, postconditions, test print seam), `edit/report.rs` pairs by node id and reuses `diff`'s reports with `~N` shifts counted, `save.rs` also refuses mode-0444 files for root. Tests: `transaction_key_set_then_move_writes_both`, `transaction_refuses_when_reparse_differs`, `transaction_refuses_when_postcondition_breaks`; the root read-only test now passes here. The verb runner (`--dry-run`, text and JSON report, write) lands with task 10, its first verb |
| 6 | Style module: number printing, key lines, `origin` in place, `_tb_group`/`_tb_layer`/`_tb_protected_properties` order, `// entity N` renumbering, header untouched | integrating executor | 5 | done with task 5: `style.rs` (`property_line`, `face_line`, `correct` with TrenchBroom's 2⁻ᵈ snap, `stream_number` as a default C++ stream, `origin_value`); renumbering in `edit::renumber`; new keys before trailing `_tb_*` keys. Brush transform printing lands with task 14 |
| 7 | FGD: embed `postretro.fgd`, reader with `base()` inheritance (shape of `xtask` `label_gates.rs`), typed-key inventory into §FGD typed keys, retype disagreeing keys in the FGD | delegated worker (FGD reader, FGD file); integrator owns the verb seam | 4 | done: `map/fgd.rs` (`engine`, `Class`, `KeyDecl`, `check_value`, `close_keys`), 15 tests in `fgd_tests.rs`; `period_ms` retyped `float` at both declarations; no doc or gate stated its type. Wired into verbs by task 10 |
| 8 | Owner fixture kit: input maps and the exact TrenchBroom edit list for Manual 1, committed, so the owner can save fixtures while tasks 9–15 run | integrating executor | 6 | done: `crates/tool/tests/fixtures/map/style/` holds `style-start.map` and `README.md` (baseline steps, five edits, file names). Waiting on the owner's saves |
| 9 | Light module extraction: move the point, spot and sun translation into a library-compiled child module of `format::quake_map`; `parse.rs` and `area_light.rs` keep calling it; compiler tests unchanged | delegated worker (`crates/level-compiler`) | — | done: `format/quake_map/light.rs` (plus `light/animation.rs`, `light/tests.rs`), compiled by the library and the bin; `postretro_level_compiler::format::quake_map::light::{translate_light, TranslateError, is_light_classname, LIGHT_CLASSNAMES}` public; `quake_map.rs` re-exports so `parse.rs` and `area_light.rs` are unchanged. Moved code unchanged but for visibility and imports. Tests: `--bin prl-build quake_map` 92 before and after; the 72 light tests now also run under `--lib` |
| 10 | `set` and `unset`: assignments, `*=`/`+=` in decimal, rounding, missing-key and owned-key refusals, multiplicity, `~N`, FGD check, light check (Verbs 1–8, 10; FGD 1–4; Light check 1, 2, 4, 5) | integrating executor | 5, 6, 7, 9 | done. Light check: `verbs/edit/light.rs`, run in the shared `conclude` so every verb gets it, puts each light whose keys the run changed or that it added through the compiler's `translate_light` (which already applies `authored_light_start_active`); a light that translated before, or a new one, refuses with the compiler's error, one that failed before warns and is written. The tool installs no logger, so translator warnings never print (row 5 asserts empty stderr). Tests in `verbs/edit/light_tests.rs`: Light check 1 (the `unset` half; the `add` half lands with task 13), 2, 4, 5; row 3 lands with task 15. Earlier: set/unset: `verbs/edit/` runner (one selection as read, transaction, report text and JSON in `diff --json` entry shape with `file`/`written`/`dry_run`/`notes`/`warnings`, `--dry-run`, atomic write, editor notice and lost-write record through a `Seams` parameter so tests never touch the user cache or process list) and `set.rs`. Lost-write warnings print for every read and edit verb before it runs, so refusals carry them (`lost_write::lost_on_disk` parses only when a record exists). A key's postcondition replaces an earlier one on the same key, so `light=300 light*=2` composes. Help lists `set` and `unset`. Tests: Verbs 1–8, 10, 16, FGD 1–4, editor detection, `lost_write_kept_dropped_refused_dry_run`, `set_leaves_untouched_nodes_byte_identical`; map suite 351 passed |
| 11 | Lock test: region membership, fail-closed non-solid brushes, region-entity and region-name clauses, `--force-lock` flags (Locks 1–12, 14, 15) | integrating executor | 10 | core done: `edit/lock.rs` `Locks` from the map as read (locked regions cannot change during a run: their entities, brushes and names are out of reach), points by `Hull::holds`, solids by positive-volume `Hull::overlaps`, an open brush on either side as the box of its face points (thickened when flat) and named in the message; `own()` and `names_locked()` hold under `--force-lock`, which flags each object as a note. `set`/`unset` check every selected object and refuse a `map_region` rename onto a locked name. Tests in `verbs/edit/lock_tests.rs`: Locks 1, 3, 4, 8, 9, 10, 11 and 14 through `set`/`unset`, face contact and one unit outside free (row 2 by `set`). The `move`, `add` and `remove` rows (2 by moving, 5, 6, 7, 12) land with tasks 13 and 14 on this same API |
| 12 | References: rename and drop guard against what the run leaves, `--with-refs` rewrite, script warnings (References 1–9; Locks 13) | integrating executor | 10 | core done: `verbs/edit/refs.rs` compares each entity's `name` and `_tags` tokens as read with the run's result by node id (a `_tags` value that loses one token and gains one renames it; anything else drops), so a removal is just a missing node. An entity carries a token by `name` or `_tags`. With a carrier left, references stay and are listed; without, references refuse, or a rename's are rewritten under `--with-refs`, each rewritten entity passing the lock test. Non-references (`classname` counted in one line, `_tb_*`, `label`, note `text`, other entities' `name`/`_tags`) are listed and left; script matches warn with file and line. Tests in `verbs/edit/refs_tests.rs`: References 1, 2 (carrier and unreferenced rename), 4, 7, 8, 9, and the rename half of Locks 13. Rows 2 (remove), 3, 5, 6 need `remove` (task 13) |
| 13 | `add` and `remove`, notes and `--resolve` (Verbs 9, 11–14; Style 2; Notes 1–2) | integrating executor | 11, 12 | done: `verbs/edit/session.rs` holds one run's state (selection as read, working tree, locks, notes, problems) and its ending (`--resolve`, region-name clause over every `map_region` the run writes, rename guard, light check, report, write); `set`/`unset` moved onto it. `remove.rs`: entities, brushes, notes, regions, groups with every nested member (`group_entities`); `outermost` drops objects a selected group or brush entity takes; worldspawn, layers, faces and a brush entity's last brush refuse. `add.rs`: point class by `--origin` (written through `style::origin_value`), brush class around selected brushes taken with their bytes (`Transaction::take_brush`, `Entity::push_brush`), FGD shape and key checks, `--into` group (`_tb_group`) or custom layer (`_tb_layer`) after the container's last child at any depth; the default layer's last child otherwise. Tests in `remove_tests.rs`: Verbs 9, 11, 12, 13 (remove half; group case through `outermost` since no one selection names a group with its members), 14, 15 (add half), Style 2, Notes 1, 2, References 2, 5, 6, Light check 1 (add half), Locks 1, 5, 6, 7, 12 for add and remove. References 3 (whole linked instances) lands with task 15 |
| 14 | `move`: point and brush entities, brushes with texture lock, 0.001 snap, sorted faces, offsets by `TextureSizes`, Valve rotation rule, groups composing `_tb_transformation` (Style 5; Verbs 13, 15) | integrating executor | 13 | done: `verbs/edit/moves.rs` takes the vector as the last word (a word starting `-` and a digit is positional now); point entities by `origin` in place, brush entities and brushes through `edit/translate.rs` (TrenchBroom's texture-locked translate: points by `correct(…, 0)`, offsets from `TextureSizes` wrapped and corrected to 4 places, Valve rotation by `measure_angle`, faces sorted by normal then distance), groups at every depth composing `_tb_transformation` (dropped at identity). Each object is lock-tested where it was and where it lands (`Locks::point`, `Locks::solid` over `lock::shape_of`). `diff` now reads a Valve rotation turned by texture lock as moved, not retextured (`Alignment::turned_by_lock`). Tests in `moves_tests.rs`: Style 5 (Valve and Standard, found and missing texture), Verbs 13 (move half), 15 (move half: `move_reports_tilde_readdressing`), Edit model 3 for move, group composition, refusals, Locks 1, 2, 5, 6, 7, 12 and 14 for move; unit tests in `edit/translate.rs`. Also: three test files resolved `CARGO_MANIFEST_DIR` at compile time, which `no_source_file_resolves_a_path_at_compile_time` forbids; they read it at run time now |
| 15 | Linked mirroring: correspondence including point entities, exposed motion, facing rule above, protected-key union, point-only placements, refusals; lock and references through mirrored copies (Linked groups 1–12; Light check 3; Locks 13, 16) | integrating executor | 14 | |
| 16 | Lost-write record under `BaseDirs` cache with a cache-root seam; editor detection with a detector seam (Notes 4–8) | delegated worker (new module); integrator wires it into the transaction | 5 | modules done: `map/lost_write.rs` (record per canonical path under `<cache>/postretro/map-writes/`, `POSTRETRO_MAP_CACHE_DIR` override, content comparison with copy counts), `map/editor.rs` (`Detector`, `write_notice`); their tests pass. Wiring into the verb runner remains with task 10 |
| 17 | Style fixture tests against the owner's saved files (Style 1, 3, 4) | integrating executor | 8, owner fixtures, 15 | |
| 18 | Docs: `docs/map-agent-guide.md` edit verbs with bundle-run tests, friction template in `docs/`, `--help` for every verb; Agent surface fixture and compile test (Notes 9; Verbs 17) | integrating executor | 15 | |
| 19 | Scale measurement on the stress fixture (Scale 1) | integrating executor | 18 | |

Delegation: tasks 7, 9 and 16 touch disjoint files (`map/fgd*`, `crates/level-compiler/src/format/`, a new lost-write module) and run as concurrent workers in worktrees per `development_guide.md` §Worktree builds, skipping Cargo; the integrator merges and checks. Every other task runs on the feature branch in order.
