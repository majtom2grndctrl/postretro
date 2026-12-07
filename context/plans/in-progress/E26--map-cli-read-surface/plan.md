# E26--map-cli-read-surface — plan of record

mode: resumable
status: approved
read at: 5fa1991bd

## Corrections
- Brief read at a478322a; source changed since in `level-compiler/src/{main.rs,parse.rs,format/quake_map.rs}`, `postretro/src/startup/session.rs`, `crates/tool/`, `sdk/TrenchBroom/postretro.fgd` and `docs/level_design.md`. Every symbol cited by Decisions and Path re-read at 5fa1991bd and holds: `Document`/`Entity`/`Brush`/`Face`, `Solid::from_planes` (still refuses a redundant or faceless plane), `selection::Selection`/`Scope::Tangled`, `merge::linked`, `output::Output`/`Failure`, `Project::discover`/`mod_root`, `sdk_dist/copy.rs` `Command::new("git")`, `fog_volumes::MAX_FOG_VOLUMES` (16; fog collection counts `fog_volume`, `fog_lamp`, `fog_tube` together), `texture_validation.rs` `read_info`, `texture_mips/resolution.rs`, `resolve_content_root` (compiler) and `content_root_from_map` (runtime), `is_runtime_map_entity_key`/`RESERVED_MAP_ENTITY_KEYS`, `parse/brush_sources.rs` `brush_owner_digests`, `tests/map_markers_compile.rs`, `xtask/src/editor_tag_gates.rs`, `resolve_data_script_source`.
- "The tool … reads the material excludes from the game config it already embeds" → the tool embeds no game config today. Planning around it by embedding `sdk/TrenchBroom/GameConfig.cfg` once in this stride, read by both `render` (transparent tags) and `diff` (material excludes). The config is JSON, so `serde_json` (already a workspace dependency, today a dev-dependency of `postretro-cli`) becomes a normal dependency.
- `brush_sources.rs` lives at `crates/level-compiler/src/parse/brush_sources.rs`; `brush_owner_digests` already drops `_tb_*` keys there. `label` joins that filter.
- The compiler's third content-root user, `resolve_texture_root`, already delegates to `resolve_content_root`; it follows the shared function with no body of its own to delete.
- The FGD gate needs base-class inheritance and per-class property lists. `xtask::environment_gates::fgd_class_declarations` returns only kind and name; the gate adds a parser for `base(...)` lists and property names beside it in xtask.
- "Every object in every `content/dev/maps` map prints a descriptor" (D1) → `a11y-strobe-test.map` repeated the `light` key in two entities, which the lossless parser refuses as a map no reader agrees on. Fixed the map: the earlier, shadowed value goes; the compiler keeps the last (`collect_entity_properties`), so the compiled level is unchanged.
- Merging and reads share one container resolution (Path, Reuse). Merge compares `_tb_id` as raw text today; the shared resolution compares ids as TrenchBroom parses them. Merge keeps its rule, "a chain through an id two groups claim is left alone", now read from the shared duplicate set, so `05` beside `5` becomes a left-alone id for merging too. That is stricter, never looser; merge tests must stay green unchanged.

## Delegated answers
- **Which way a `--section` looks, and what a cut on a face plane draws.** `--section x=<n>` looks along +x, `--section y=<n>` along +y; the near side is the lower coordinate. Image up is +z. Image right is the viewer's right: −y for an x section, +x for a y section. Plan views look down −z with +x right and +y up. A brush is cut only when the cut plane passes through its interior, its extent strictly straddling `<n>`. A brush that touches the plane only with a face lies wholly on the side its solid occupies, so a floor slab whose top face sits at the plan height draws as an outline, and one whose bottom face sits there does not draw. Elevation draws the outline of each brush's part beyond the line. Reason: every rule then follows from "positive volume", the same test regions use, and the agent guide states both.
- **`ls` and `show` field sets.** Pinned by golden files; reported here.
  - `ls`, per file: `file`; `entities` (count per classname, sorted by classname); `brushes`; `faces`; `layers` (each `descriptor`, `name`, `members`); `groups` (each `descriptor`, `name`, `link_id`, `linked` for a linked instance, `members`); `regions` (each `descriptor`, `name` or `null`, `locked`, `brushes`, `unnamed` flag); `notes` (count); `warnings` (container drops and compiler id collisions).
  - `show`, per object: `file`, `descriptor`, `kind`, then by kind. Entity: `classname`, `keys` (file order, `_tb_*` included), `origin` or `bounds`, `volume` for a brush entity, `brushes` (descriptors), `container` (group or layer descriptor), `layer`, `link` (`id` and instance descriptor, or `null`), `regions`, plus `locked` on a region. Brush: `owner`, `bounds`, `volume`, `faces` (each `descriptor`, `texture`, `normal`), `container`, `regions`. Face: `brush`, `normal`, `texture`, `surface` (the line's surface text), `regions`. Group: `name`, `id`, `link_id`, `members` (counts per kind), `container`. Layer: `name`, `id`, `members`. Worldspawn: `keys`, `brushes` (count). `warnings` last, empty when none.
- **Render rasterizer.** A small embedded rasterizer: convex polygon fill and line drawing over a pixel buffer, a fixed bitmap font for `--descriptors`, encoded with the workspace `png` crate. Cuts of convex brushes are convex polygons, so no general vector renderer is needed, and the PNG's fills are exact by construction (R4's centre-pixel check). An SVG rasterizer crate would bring a font stack whose output is harder to hold byte-deterministic. No new workspace crate. `postretro-cli` gains normal dependencies on `png` and `serde_json`, both already workspace dependencies.
- **Typed normals** (a clarification of "the input is canonicalized the same way"). A typed `(x,y,z)` is rounded to four decimals like a printed one and not renormalized, since renormalizing a rounded vector moves its last digit (a `mover-setpiece.map` face printed `(0.9899,0,-0.1414)` and would not have selected itself).
- **Repeated region names do not scope by link** (a clarification). `map_region` entities sharing a name form one region (Decisions, Regions), so a region name repeated across a link's instances prints each entity's geometric form, as R-24 does for `yard`; only `label` and other classes' `name` take the instance-scoped form.
- **A region several entities form is one object** (a clarification of "selected as one object by `region:<n>`"). It prints `region:<n>` and has no geometric form; each of its entities prints its own. A lone `map_region` is its own region and stays an entity object. Such a region is locked when any of its entities is, and is in another region when any of its entities is.
- **Order of diff steps** (a clarification of "Every entity and brush step runs first among objects whose parents pair with each other, then among all unpaired"; owner to confirm). Read step by step, R-79 fails: a flip swaps two linked twins' lights, and step 5 (equal classname and origin) run map-wide pairs the red light with the blue one at its old place before step 6 (translated copy) runs among the twins' own parents. Read as every step parents-first before any map-wide run, R-86 fails: two lights swapped between groups pair by translation inside their old groups instead of by equal content map-wide. Both pins hold with: identity steps (equal content; equal apart from `label` and `name`; unique `label`; unique `name`, and for brushes equal content) each run parents-first then map-wide, in order; then the steps that pair by place (classname and origin or bounds, translated copy, overlapping volume; for brushes equal bounds and translated copy) all run parents-first before any of them runs map-wide. Implemented so; every C pin passes.
- **Render choices** (task 12; clarifications that keep the brief's meaning). Every point entity whose origin lies in the window draws as its glyph, in every view and whatever its depth: the brief says entities draw as class glyphs and sets no cut rule for them, and a plan cut below ceiling lights must still show them (H3). The selection sets the window only; everything the view draws inside it draws. Margin 5% of the window's longer side, at least 32 units; the image's longer side 1024 px; coordinates quantized to 0.01 px so the SVG states exactly what the PNG fills. Cut solids fill; brushes beyond the cut outline grey; `transparent`-tagged classes outline blue, cut or beyond; regions outline magenta with their name; notes draw a page glyph. World brushes label with their brush descriptor, a brush entity once with its entity descriptor. Labels are not placed to avoid each other, so a crowded window's PNG text overlaps; the SVG carries every descriptor as text.
- **Glob syntax** (not delegated by the brief; a clarification that keeps its meaning). `*` matches any run, `?` one character, case-sensitive, matched against the whole value. Nothing else is special, so `[` in a glob is literal.

## Shape
Module layout under `crates/tool/src/map/`, following design doc §6.1 without a disk cache. Each module depends only on those above it.

| Module | Owns |
|---|---|
| `document` (exists) | Lossless parse |
| `view/` | Typed objects (entity, brush, face, group, layer, worldspawn); tolerant brush solid (faceless planes, no-solid brushes); containers as TrenchBroom loads them, with drop and compiler-collision warnings; linked instances and name paths |
| `meta/` | Regions, locks, notes, labels; region membership by positive-volume overlap (separating axis on convex polytopes) |
| `index/` | Canonical number text, descriptors (precedence, ties, scoping, shell quoting), descriptor → object lookup |
| `select/` | Term grammar, path steps and scopes, matching, ambiguity refusal, close-match suggestions |
| `query/` | `ls`, `show`, `get`, `find`, `textures`, `stats`, `measure`, `notes`, `refs`; `diff/` (pairing, reports, texture-lock congruence, texture sizes); `changes` (git) |
| `draw/` | Projection and cut, embedded rasterizer and font, SVG writer, PNG encode |
| `verbs/` | Argument parsing, directory walk, text and JSON writers, `--agent-guide` |
| `scope` (today's `selection.rs`, renamed) | Merge scoping, reading `view/` containers |

Shared contracts the integrating executor owns: `view` types, the descriptor text and its parser, the selection API (`select(&Index, &[Term]) -> Vec<ObjectId>`), and the JSON envelope. The content-root function moves to `postretro-level-format` (`content_root_for_map`), called by the compiler, the runtime and the tool. The game config and the agent guide are embedded with `include_str!` from `sdk/TrenchBroom/GameConfig.cfg` and `docs/map-agent-guide.md`.

## AC-to-proof
Row ids number the brief's Acceptance rows in order within each block. Test names are proposed; each lands in the tool crate unless stated.

| AC | Proof | Status |
|---|---|---|
| D1 every object in every dev map round-trips | `descriptors_select_every_object_in_every_dev_map` | achievable as stated |
| D2 equal-bounds brushes print `~1`/`~2` | `tied_brushes_print_suffixes_and_bare_form_is_refused` | achievable as stated |
| D3 reorder and renumber keep descriptors | `trenchbroom_reorder_changes_no_descriptor_but_tie_suffixes` (shuffles every dev map) | achievable as stated |
| D4 label across a link's instances | `linked_label_prints_instance_scoped_descriptors` | achievable as stated |
| D5 label/name/region precedence, default layer | `identity_forms_print_by_precedence` | achievable as stated |
| D6 no-solid brush prints face-point bounds | `brush_without_solid_prints_face_point_bounds` | achievable as stated |
| D7 group addresses | `group_addresses_print_and_select_alone` | achievable as stated |
| D8 `group#<id>/class:light`, `link:<id>` | `scoped_class_and_link_terms_select_members` | achievable as stated |
| D9 45° slope normal | `oblique_normal_prints_four_decimals_and_parses_five` | achievable as stated |
| D10 pins R-7, R-11, R-13, R-15, R-16, R-24, R-35, R-39, R-40, R-41, R-43–R-46, R-49, R-54, R-56, R-59 | one test per pin, named `pin_r<n>_…` | achievable as stated |
| S1 ambiguous `show`/`get`, `--all` | `ambiguous_show_and_get_refuse_and_all_succeeds` | achievable as stated |
| S2 no-match exits | `no_match_exit_statuses_per_verb` | achievable as stated |
| S3 `get` missing key, `get --all` | `get_missing_key_suggests_and_get_all_names_lacking` | achievable as stated |
| S4 `measure a -- b` | `measure_reports_both_operands_and_refuses_ambiguous` | achievable as stated |
| S5 faces only under face forms | `faces_appear_only_under_face_descriptor_or_kind_face` | achievable as stated |
| S6 `class:ligth` suggests | `unknown_terms_suggest_close_matches` | achievable as stated |
| S7 `key:` forms | `key_terms_match_presence_and_value_glob` | achievable as stated |
| S8 `group:`/`layer:` | `group_and_layer_globs_select_members_not_containers` | achievable as stated |
| S9 pins R-27, R-34, R-50, R-55 | `pin_r<n>_…` | achievable as stated |
| G1 point on face in; diagonal out | `region_membership_uses_solids_not_bounds` | achievable as stated |
| G2 overlapping and nested regions | `object_in_overlapping_and_nested_regions_lists_both` | achievable as stated |
| G3 `in:<r> kind:face`; no-solid brush | `region_faces_and_no_solid_brush` | achievable as stated |
| G4 unnamed region | `unnamed_region_counts_prints_geometric_and_ls_flags` | achievable as stated |
| G5 locked reported | `region_lock_reported_by_show_and_ls` | achievable as stated |
| G6 pins R-8, R-21, R-36 | `pin_r<n>_…` | achievable as stated |
| L1 PRL bytes identical with and without `label` | `level-compiler/tests/label_key_compile.rs`, mirroring `map_markers_compile.rs` | achievable as stated |
| L2 brush owner digest ignores `label` | `brush_owner_digest_ignores_label` in `parse/brush_sources.rs` | achievable as stated |
| L3 `docs/level_design.md` names the base | review of the doc diff; a grep test in xtask that the doc names the base class | achievable as stated |
| L4 FGD gate | `xtask` gate `every_fgd_class_but_worldspawn_declares_label`, with base-inheritance pass and fixture-class fail cases | achievable as stated |
| C1 reorder diffs empty; labelled move plus rekey | `diff_reorder_empty_and_labelled_move_reports_keys` | achievable as stated |
| C2 keys changed; faces retextured | `diff_reports_keys_changed_and_faces_retextured` | achievable as stated |
| C3 texture-lock move reports moved only | `diff_texture_locked_move_reports_moved_only` | achievable as stated |
| C4 translated copies | `diff_translated_copies_pair_only_on_one_translation` | achievable as stated |
| C5 pins R-1–R-3, R-14, R-17–R-20, R-25, R-31–R-33, R-38, R-40, R-42, R-44, R-47, R-48, R-51–R-53, R-57, R-58, R-60–R-77, R-79–R-89, R-91–R-98, R-100–R-107 | `pin_r<n>_…`, each running `diff a b` and, where the pin says so, `diff b a` | achievable as stated |
| C6 `changes` default `HEAD`; untracked map | `changes_defaults_to_head_and_untracked_reports_all_added` (temp git repo) | achievable as stated |
| C7 unknown revision; outside a work tree | `changes_exit_two_on_bad_revision_or_no_work_tree` | achievable as stated |
| C8 grouping by region | `changes_groups_removed_by_old_regions_others_by_new` | achievable as stated |
| C9 pins R-4, R-37, R-78, R-90, R-99, R-102 | `pin_r<n>_…`; R-4 builds two temp repositories | achievable as stated |
| R1 plan cut | `plan_fills_cut_outlines_below_skips_above` | achievable as stated |
| R2 section and elevation | `section_and_elevation_follow_view_direction` | achievable as stated |
| R3 transparent classes outline | `transparent_tagged_classes_draw_as_outlines` (reads the embedded config) | achievable as stated |
| R4 SVG fill equals PNG centre pixel; descriptors in SVG | `png_centre_pixels_match_svg_fills` | achievable as stated |
| R5 deterministic bytes | `render_reruns_write_identical_bytes` | achievable as stated |
| R6 collection colours differ; many objects windowed | `texture_colours_distinct_and_many_objects_window` | achievable as stated |
| R7 area-weighted fill texture | `fill_texture_is_largest_face_area` | achievable as stated |
| R8 region outline and name | `regions_draw_outline_with_name` | achievable as stated |
| R9 pins R-26, R-29, R-30 | `pin_r<n>_…`; R-30 runs the built binary copied to a temp folder with no `sdk/` beside it, and once from an `xtask sdk-dist` bundle during preflight, both compared byte for byte | achievable as stated |
| O1 `refs` keys, `_tags`, data script, whole words | `refs_finds_keys_tags_and_script_whole_words` | achievable as stated |
| O2 `refs` without a project | `refs_without_project_scans_map_and_data_script` | achievable as stated |
| O3 `.js` beside `.ts` | `refs_skips_js_shadowed_by_ts` | achievable as stated |
| O4 `notes` | `notes_list_text_regions_and_nearest` (R-28) | achievable as stated |
| O5 `textures` | `textures_count_faces_once_per_name` | achievable as stated |
| O6 pins R-9, R-10, R-12, R-22, R-23 | `pin_r<n>_…` | achievable as stated |
| K1 one JSON object per run; golden files per verb | `json_goldens_per_verb` over `tests/fixtures/map/golden/` | achievable as stated |
| K2 walk order; unreadable map exits 2 | `directory_walk_orders_by_path_and_refuses_unreadable` | achievable as stated |
| K3 single-map verbs refuse a directory | `single_map_verbs_exit_two_on_directory` | achievable as stated |
| K4 `autosave/` skipped; empty directory | `walk_skips_autosave_and_empty_directory_results` | achievable as stated |
| K5 no verb writes | `read_verbs_change_no_file` (snapshots bytes and mtimes of project root, map dir and cwd around every verb) | achievable as stated |
| K6 `--agent-guide` byte for byte; its commands exit as stated | `agent_guide_prints_doc_and_its_commands_exit_as_stated`: the guide marks each command's exit status; the test runs each against a fixture map holding the named objects | achievable as stated |
| K7 guide states the required facts; no `cargo` or `content/dev` | `agent_guide_states_required_facts` (phrase checks) plus owner read | achievable as stated |
| K8 pins R-5, R-6 | `pin_r<n>_…` | achievable as stated |
| M1 cold `find`/`show` timing on a ~67,000-brush tiled fixture | `#[ignore]` measurement harness tiling `stress-env-volumes.map`, release build, one thread, median of five fresh processes, parse/index/query split; figure recorded here | measure and report |

M1 figure, 2026-12-06, Intel i9-9980HK, 32 GB, macOS 26.7.3, release, one thread, median of five fresh processes on 69,066 brushes: `find class:light` parse 697 ms, index 763 ms, query 18 ms, 1,759 ms end to end; `show <one fluid_volume>` parse 702 ms, index 772 ms, query 0 ms, 1,700 ms end to end. Parse and index are 99% of a cold run, so a persisted index would remove nearly all of it; making parse and index faster would also cut it. Not gated: the owner decides whether a persisted index is next.
| H1 `label` in TrenchBroom inspector | owner, 2026-12-02 | done |
| H2 `_tb_id` survives saves | TrenchBroom source, 2026-12-02 | done |
| H3 fresh agent session with only `--help` and `--agent-guide` | owner, after landing | manual |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | **Riskiest premise.** `view/` (typed objects, tolerant solid, containers as TrenchBroom loads them, linked instances), `index/` (canonical numbers, descriptor precedence, ties, link-scoped labels, group paths, shell quoting, descriptor parser and lookup). Rename `selection.rs` to `scope.rs` reading the shared containers; merge tests unchanged. Proof: D1, D3 over every `content/dev` map, plus D2, D5–D7, D9 | integrating executor | — | done: `index::tests` (D1 over 82 maps, D3 reorder of every map, D2, D5, D6, D7, D9, number spellings); merge and scope tests unchanged and green. Premise holds: every dev-map object's descriptor selects it alone |
| 2 | Container and descriptor edge pins: R-7, R-11, R-13, R-15, R-16, R-24, R-35, R-39–R-41, R-43–R-46, R-49, R-54, R-56, R-59; D4, D10 | integrating executor | 1 | done: `index::pin_tests` (each pin at the view and index level, D4 as `linked_label_prints_instance_scoped_descriptors`). The verb halves (`ls`/`show` warnings, exit 1 listings, `ls` unnamed-region flag of R-39, R-24's one-region `region:yard`) land with tasks 3 and 5 |
| 3 | `meta/`: regions, locks, notes, labels; positive-volume membership. G1–G6 | integrating executor | 1 | done: `meta::tests` (G1, G2, G3 membership, G4 membership and print, G5 lock flag, R-8, R-21 and R-36 membership); `pin_r24` now selects one region object. `in:` with `kind:face` (G3) and R-34 land with task 4; the `ls` flag (G4) and `show`/`ls` lock report (G5) with task 5; R-21's render window with task 12 |
| 4 | `select/`: term grammar, path steps, scopes, `in:`, `group:`/`layer:`, `link:`, `bounds:`, `key:`, `texture:`, `kind:`, refusal and suggestions. D8, S5–S9 | integrating executor | 2, 3 | done: `select::tests` (D8, S5, S6, S7, S8, R-27, R-34, R-43's `group:` half, R-50, R-55, R-53's selections, G3's `in:` with `kind:face`, ambiguous step refusal). Exit statuses for S6 and the R-55 malformed terms land with task 5 |
| 5 | `verbs/` and the first read verbs: argument parsing, directory walk, text and JSON writers, `ls`, `show`, `get`, `find`, `textures`, `stats`, `measure`, `notes`. S1–S4, O4, O5, R-12, R-23, K1–K4, K8 | integrating executor | 4 | done: `verbs::tests` (S1–S4, O4 with R-28, O5, R-5, R-6, R-12, R-23, K2–K4, the `ls`/`show` warnings of R-41 and R-56, G4's and R-39's `ls` flag, G5's lock report, S6's exit 0 with a suggestion, R-45's exit 1 and R-55's exit 2) and `json_goldens_per_verb` over `crates/tool/tests/fixtures/map/golden/` (K1 for these eight verbs; `UPDATE_GOLDEN=1` rewrites). JSON is an ordered value of the tool's own, so key order holds whatever `serde_json` features the build unifies |
| 6 | Label key: shared FGD base on every class but `worldspawn`; compiler drop in `is_runtime_map_entity_key` and `brush_owner_digests`; `docs/level_design.md`; xtask FGD gate; `build_pipeline.md` §Custom FGD row stays as decided. L1–L4 | delegated worker, sequential on the feature branch | — | done: base `MapLabel`; one predicate `quake_map::is_editor_key` (`_tb_*` and `label`) behind both compiler sites, so teleport, ghost-link and seam companions drop it too. L1 `tests/label_key_compile.rs` (2 passed), L2 `parse::brush_sources::tests::brush_owner_digest_ignores_label`, L3 doc paragraph plus `xtask::label_gates::level_design_doc_names_the_label_base`, L4 `xtask::label_gates::every_fgd_class_but_worldspawn_declares_label` with pass and fail fixtures (5 passed). Rerun by the executor |
| 7 | `refs`. O1–O3, O6 (R-9, R-10, R-22) | integrating executor (taken back from a worker: it is small and sits on the verb front end task 5 just built) | 5 | done: `verbs::refs_tests` (O1, O2, O3, R-9 on `closet-reveal.map`, R-10, R-22, whole-word and token rules) and a `refs` golden. The project is found from the map's own folder, so the working directory never chooses it |
| 8 | Content root to `postretro-level-format`; compiler and runtime call it, duplicate bodies go; embedded game config; texture sizes for `diff` (case-insensitive lookup, material excludes, PNG header) | integrating executor | 5 | done: `postretro_level_format::content_root::content_root_for_map` (2 tests); the compiler's `resolve_content_root` is gone, its callers and `resolve_texture_root` use the shared function (3 compiler tests), and the runtime's `content_root_from_map` keeps only its default-map fallback (5 runtime tests). `map::game_config` embeds `sdk/TrenchBroom/GameConfig.cfg` (transparent tags, material excludes); `query::diff::textures` sizes faces as TrenchBroom finds them, with the two-tree divisor |
| 9 | `diff` pairing: containers, entities, brushes, parents-first runs, ties and translations. C1, C4, and the pins of C5 that need no texture sizes | integrating executor | 5 | done with task 10 in one commit (the reports and the lock test share `query/diff`, and the pins assert reports): `query::diff::{content,pair}`, the `diff` verb and its golden. Tests in `query::diff::tests::{pins,entity_pins,group_pins}`: C1, C2, C3, C4 and R-1–R-3, R-14, R-17–R-20, R-25, R-31–R-33, R-38, R-40, R-42, R-44, R-47, R-48, R-51–R-53, R-57, R-58, R-60–R-77, R-79, R-80, R-82–R-89, R-91–R-97 |
| 10 | `diff` reports: keys, moved, reshaped, faces retextured with texture-lock congruence and float32 tolerance, owner and container changes, renamed, readdressed. C2, C3, the rest of C5 | integrating executor | 8, 9 | done: `query::diff::{report,lock}`; `tests::texture_pins` (R-81, R-98, R-100, R-101, R-103–R-107, Standard and Valve where the pin says so) and `lock::tests`. R-102 is a `changes` pin and lands with task 11; R-42's guide line with task 13 |
| 11 | `changes`: git lookup from the map's repository, region grouping, warnings. C6–C9 | integrating executor | 10 | done: `query::changes` (git run against the map's own work tree with `GIT_DIR`/`GIT_WORK_TREE`/`GIT_INDEX_FILE` cleared; a revision starting `-` refused), the `changes` verb and help. Region groups list in the order they first appear among entries, no region last. Tests: `verbs::changes_tests` (C6, C7, C8, R-37, R-53 under `changes`, R-78, R-90, R-99, R-102) in temp repositories; R-4 is a process test, `tests/map_changes_cwd.rs`, since it runs from four working directories. K3 now covers `diff` and `changes` |
| 12 | `render`: `draw/` with plan, section and elevation, fill colours, transparent tags, glyphs, `--descriptors`, SVG and PNG. R1–R9 | delegated worker, sequential on the feature branch | 5, 8 | done: `draw::{window,project,scene,colour,raster,font,svg,png}` and `verbs/render.rs`; no new crate. Tests in `draw::tests` under the R1–R8 names, R-21, R-26, R-29, `render_json_matches_its_golden` (output path written as `<out>`, so outside `json_goldens_per_verb`); R-30's checkout half in `tests/map_render_bundle.rs`, its bundle half at preflight. K3 and the no-match statuses cover `render` |
| 13 | Agent guide in `docs/map-agent-guide.md`, `--agent-guide`, `--help` for every verb, `build_pipeline.md` §Map editing and §Read surface updated to built. K5–K7 | integrating executor | 7, 11, 12 | |
| 14 | Stress measurement harness and figure. M1 | integrating executor | 5 | done: `map::stress_measure` (`#[ignore]`; its header gives the command). Tiles `stress-env-volumes.map` (3,837 brushes a tile) until it reaches 67,000 brushes: 18 tiles, 69,066 brushes, 44,172 entities, 49 MB, in a temp folder. A child process of the test binary splits each run into parse, index and query; the built release binary gives the end-to-end wall time. Figure under AC-to-proof M1 |
