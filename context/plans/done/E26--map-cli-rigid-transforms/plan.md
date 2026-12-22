# E26--map-cli-rigid-transforms — plan of record

mode: resumable
status: done
read at: c39a4365

Baseline at c39a4365: `cargo test -p postretro-cli` passes.

## Owner approval (2026-12-22)

Approved as written: Verbs 23 is dropped, and the three answers below stand.

1. **Verbs 23 dropped.** The brief drops that row when the recorded pivot can never move an on-grid vertex off `--grid`. It cannot (Delegated answers, *Pivot*): rotate's default is a multiple of the grid, and mirror's a multiple of half the grid, which doubles back onto it. The grid test still runs on every default pivot, so a mistake there would refuse, not write.
2. **Three answers the brief left open,** built as recorded below: `rotate` turns a lone point entity about its own origin; a cloned brush of a brush entity brings its entity; `mirror --grid none` snaps its default plane to TrenchBroom's smallest grid.

## Corrections

- Path, "`edit::translate::{…}`" and "the face-edits transform" → landed as `edit::uv::{transform, transform_onto}`, which already take any `merge::linked::Motion` and are proved against TrenchBroom's saved quarter, half and flip maps (fixture F4). The brush, group and origin operations around it (`edit::translate::translate_brush`, `edit::ops::{translate_brush, translate_group, translate_origin}`) still take a vector; they become the general case, and `move` its pure translation.
- Path, "`verbs::edit::moves` (selection expansion and lock test)" → face-edits added `sync_copies` there: a brush moved as a linked copy takes the source's moved face carried into its frame. The shared path keeps that rule for every motion.
- `moves::once_each` keeps a member that moves inside a whole instance that also moves, and adds the two vectors. Vectors commute; turns do not. The shared path composes them in order: the member's motion in its instance's frame as read, then the instance's own (RG-9).
- Decisions, "`_tb_transformation` composes, as TrenchBroom writes it" → TrenchBroom's quarter turn leaves float residue (`6.123233995736766e-17` in fixture F2). The tool composes with whole-number turns and writes `0`. Verbs 31 needs that, and TrenchBroom reads it as the same placement.
- Decisions, "`origin` … take the step" → a point entity's `origin`. A brush entity's stays, as `move` leaves it and as `Entity::transform` does.
- Decisions, facing → TrenchBroom also turns a brush entity's facing key, and only when the motion reaches all of its brushes (`transformSelection`, `entitiesToTransform`). `rotate` and `mirror` do the same.
- Verbs 24, "a plain group nested in it" → a nested group whose link id no other group holds. TrenchBroom gives a nested group in a linked instance the same link id in every instance, which the tool already reads as a nested link; cloning such an instance refuses.
- Verbs 36 against Verbs 25 → cloning an instance and a member of another instance by a step both share puts the member's copy and the member in the instance's copy on one place. Both rules hold as written: the run refuses the stack and names both. A step the instances' turns part writes.
- Verbs 31, "to the text it held" → `_tb_transformation` stores doubles. A 30° instance's translation can fill all of a double's digits, and the first turn about a far pivot rounds the last few away: `-23.42562584220407` returned as `-23.425625842204`. No stored form TrenchBroom reads keeps them. Whole and short decimal translations return exactly, and so does every linear part.
- Decisions, "Every other key is copied verbatim" → a member cloned inside a link copies each instance's own member, a copy that held other keys included. TrenchBroom's next sync writes the source's.
- Decisions, facing in a link → the entity-edits contract as `set` keeps it: an unprotected facing key ends as the source's result in the copy's frame and a differing copy is noted; a key any instance protects turns only on what the run selected. That "any instance" is wider than TrenchBroom, whose sync unites the source's list with the one target's (`preserveEntityProperties`), not every target's as `done/E26--map-cli-entity-edits/research.md` O18 records. So a copy that does not protect the key itself, beside one that does, turns and keeps its old facing. `set` has the same rule; changing it is the owner's.
- Added in review, not in the brief: `rotate`, `mirror` and `clone` refuse a result past 524288 on an axis, where the tool reads no solid and named wrong brushes with exit 0; an object already past may stay so. One `clone` makes at most 100000 copies. `move` is unchanged.
- Added in review: `clone --resolve` does not copy the note it removes.
- Linked copies of an off-grid point entity past 1000 on an axis can refuse as "no longer copies": an `origin` keeps six significant digits, so each copy rounds by up to 0.005 and two can part by the link proof's 0.01. `move` refused the same before this brief. Nothing is written.
- `build_pipeline.md` §Read surface and §Edit verbs already state this brief's contract, marked not yet built. Landing removed those marks and added the reach limit, the unknown-class refusal and the protected-key rule.
- `help.rs`, `docs/map-agent-guide.md`, `cut_tests.rs` and `push_tests.rs` state or test that a turned instance refuses. Tasks 1, 2 and 7 change them.

## Delegated answers

Read from TrenchBroom tag `v2026.2` (4c756be1a), 2026-12-22.

- **Duplicate** (`Map_Nodes.cpp` `duplicateSelectedNodes`; `LinkedGroupUtils.cpp` `copyAndSetLinkIdsBeforeAddingNodes`; `WorldNode.cpp` `doDescendantWasAdded`; `NodeSerializer.cpp` `groupProperties`).
  - `_tb_id`: every copied group, nested ones included, takes the next number after the highest `_tb_id` among the map's groups and layers, a nested group before the group that holds it. A plain decimal.
  - `_tb_group`: a copied member names its copied parent. The copied object itself keeps its original's `_tb_group` or `_tb_layer`.
  - `_tb_linked_group_id`, each copied group on its own: a link id two or more groups in the map hold is kept, so **a duplicated whole linked instance stays linked**. An id only one group holds is replaced by a fresh one. With `--count N` each copy of an unlinked group gets its own id, as N Duplicates give.
  - Form: a random UUID, lower case with hyphens and no braces. The tool derives it from the map's text, keeps the version and variant digits, and skips any id the map holds. TrenchBroom writes one on every group, so a copy of a group with none gets one.
- **Pivot** (`RotateTool.cpp` `resetRotationCenter`; `MapViewBase.cpp` `rotate`, `flip`; `Grid.cpp`; `EntityNode.cpp` `validateBounds`).
  - Bounds: the selection's logical bounds. A point entity counts by its FGD box, or 8 units each way when it has none; its model does not count. A brush entity or a group counts by its members.
  - `rotate`: the bounds centre snapped to the grid, halves away from zero. A lone point entity turns about its own origin, unsnapped. TrenchBroom has two rotates: the rotate tool uses the origin there, the keyboard command the snapped centre. The two agree on every other selection, and for a class centred on its origin whose origin is on the grid. The origin is taken because the other shifts an off-grid light when asked only to turn it.
  - `mirror`: the bounds centre snapped to half the grid, so an odd-width selection flips in place.
  - `--grid none`: `rotate` uses the unsnapped centre, as TrenchBroom does with snapping off. TrenchBroom's flip snaps even then, to half the editor's current grid, which a run cannot know. `mirror` uses its smallest grid, 0.125, the pivot nearest to flipping in place that TrenchBroom itself gives. At a grid of 0.125 or finer the half step is the grid itself, as there.
  - Computed in exact decimals, so a pivot at `--grid 0.1` is a true multiple of it.
- **A cloned brush of a brush entity** — the copy brings a copy of its entity, with its keys, holding the brushes selected from it: TrenchBroom's `shouldCloneParentWhenCloningNode`. Adding the brush to the same entity instead would silently grow a door or a volume. World brushes copy into the entity that holds them.
- **The grid test** — brush vertices of the selected instance, read exactly. A point entity has no vertex and is not tested, as `add --origin` tests none.
- **Exact duplicate** — the same kind and class, the same keys apart from `_tb_*` ones, and the same place. For a brush: the same planes, texture names and flags, drawn alike by `face_carry`'s rule, since TrenchBroom's rotation field drifts without a visible change. For a group: the same name, and members that match one for one.

## AC-to-proof

Rows number the brief's bullets in order. Proof names are planned; a task row records any that lands under another name.

| AC | Proof | Status | Result |
|---|---|---|---|
| Verbs 1 — `--count 7` of a light; one warning per duplicated `label` | `clone_writes_a_row_of_lights_and_warns_once` | achievable as stated | pass |
| Verbs 2 — bad counts exit 2; `--count 1` is the default (RG-1) | `clone_count_arguments` | achievable as stated | pass |
| Verbs 3 — zero step refuses and names the copy (RG-2) | `clone_onto_its_source_refuses` | achievable as stated | pass |
| Verbs 4 — group plus its member: one copy of each | `clone_of_a_group_and_its_member_copies_the_member_once` | achievable as stated | pass |
| Verbs 5 — member of a linked instance: a copy in every instance (RG-3) | `clone_inside_a_link_lands_in_every_instance` | achievable as stated | pass |
| Verbs 6 — labelled source readdressed; literal `lamp*` | `clone_readdresses_a_labelled_source`, `a_literal_wildcard_label_selects_its_copies` | achievable as stated | pass |
| Verbs 7 — +x goes to +y | `rotate_90_takes_plus_x_to_plus_y` | achievable as stated | pass |
| Verbs 8 — four quarter turns return the brush, both formats | `four_quarter_turns_return_a_brush` | achievable as stated | pass |
| Verbs 9 — `rotate` turns `mangle` and `angle`; unpinned class refuses | `rotate_turns_facing_or_refuses`, `a_brush_entity_turns_its_facing_only_with_all_its_brushes` | achievable as stated | pass |
| Verbs 10 — `mirror` x and z facing; unpinned class refuses (RG-7) | `mirror_turns_facing_or_refuses` | achievable as stated | pass |
| Verbs 11 — default pivots off a centre off the grid | `default_pivots_are_trenchbrooms`, `default_pivot_counts_boxes_and_members` | achievable as stated | pass |
| Verbs 12 — member and counterpart turn once each (RG-4) | `rotate_of_a_member_and_its_counterpart_turns_each_once` | achievable as stated | pass |
| Verbs 13 — `mirror x` of a brush: solid, face order, projection | `mirror_writes_the_lines_trenchbroom_saved` (fixture F4), `mirror_keeps_the_projection` | achievable as stated | pass |
| Verbs 14 — off-grid `--about` refuses; `none` writes; off-grid vertex turns | `about_off_the_grid_refuses_and_names_the_vertex` | achievable as stated | pass |
| Verbs 15 — group ids, `_tb_group`, link ids, `--dry-run` alike (RG-6) | `clone_renews_group_ids_as_duplicate_does` | achievable as stated | pass |
| Verbs 16 — whole instance alone, member everywhere, nested composition | `rotate_whole_instance_or_member`, `mirror_composes_nested_groups` | achievable as stated | pass |
| Verbs 17 — locks at both places; clone tests only the copy's (RG-5) | `rigid_verbs_lock_both_places`, `clone_locks_where_copies_land` | achievable as stated | pass |
| Verbs 18 — locked region never clones (RG-8, RG-16) | `clone_never_copies_a_locked_region` | achievable as stated | pass |
| Verbs 19 — projection under 90 and 180, Valve; Standard fields | `rotate_keeps_the_projection`, `rotate_writes_the_lines_trenchbroom_saved` (fixture F4) | achievable as stated | pass |
| Verbs 20 — copy *i* equals `move` by *i* steps | `clone_writes_moves_face_lines` | achievable as stated | pass |
| Verbs 21 — `clone` off the grid refuses; `move` has no test | `clone_tests_the_grid_and_move_does_not` | achievable as stated | pass |
| Verbs 22 — default pivots at `--grid 16` and `none` (RG-11, RG-20) | `default_pivots_follow_the_grid` | achievable as stated: at 16 both turn, neither refuses | pass |
| Verbs 23 — a default pivot off the grid refuses | none: the recorded pivots never move an on-grid vertex off the grid | dropped with the owner's leave, as the row provides; `default_pivots_keep_every_on_grid_vertex` proves the reason, on the row's own brush among others | dropped |
| Verbs 24 — nested link refuses (RG-15); instance with a plain nested group copies (RG-18) | `clone_refuses_to_nest_a_link`, `clone_of_an_instance_brings_its_plain_group` | achievable as stated | pass |
| Verbs 25 — a rerun refuses, `--dry-run` alike; other keys write (RG-22) | `clone_rerun_refuses_a_stacked_copy` | achievable as stated | pass |
| Verbs 26 — grid test reads the selected instance alone (RG-19) | `rotate_beside_a_30_degree_instance_passes_the_grid` | achievable as stated | pass |
| Verbs 27 — pivot from the whole selection as read (RG-21) | `default_pivot_counts_a_counterpart` | achievable as stated | pass |
| Verbs 28 — two lights share one pivot | `two_lights_turn_about_one_pivot` | achievable as stated | pass |
| Verbs 29 — `player_spawn` mirrors by its box | `mirror_z_carries_a_spawns_box` | achievable as stated: the FGD box centre is 4 up | pass |
| Verbs 30 — members' facing at any depth | `a_groups_motion_turns_every_members_facing` | achievable as stated | pass |
| Verbs 31 — `_tb_transformation` composes; four turns return its text | `four_quarter_turns_return_every_group_transformation`, `four_quarter_turns_return_a_full_length_translation_within_rounding` | achievable except a translation that fills a double's digits, which returns within 1e-12: see Corrections | pass, with that limit |
| Verbs 32 — whole instance plus another instance's member, both orders (RG-9) | `whole_instance_and_member_turn_once_each_in_either_order` | achievable as stated | pass |
| Verbs 33 — mirror carried into each frame (RG-13) | `mirror_inside_a_link_uses_each_frames_plane`, `rigid_verbs_turn_a_copys_facing_in_its_frame` | achievable as stated | pass |
| Verbs 34 — copy in another instance's locked region (RG-5) | `clone_into_a_locked_counterpart_refuses` | achievable as stated | pass |
| Verbs 35 — `--count 2` of a whole instance keeps the link | `clone_of_a_linked_instance_stays_linked` | achievable as stated | pass |
| Verbs 36 — whole instance plus member, both orders (RG-10) | `clone_of_instance_and_member_reaches_the_new_instance`, `clone_of_instance_and_member_by_one_step_refuses_the_stack` | achievable where the copies stand apart; Verbs 25 refuses a stack | pass, with that limit |
| Verbs 37 — copied `map_region` name joins the region (RG-12) | `clone_of_a_named_region_joins_it_and_warns` | achievable as stated | pass |
| Verbs 38 — light under a copy readdressed to `~N` | `clone_onto_a_lights_origin_readdresses_it` | achievable as stated | pass |
| Verbs 39 — report descriptors select each copy | `clone_report_descriptors_select_the_copies` | achievable as stated | pass |
| Verbs 40 — texture not found warns, wraps by 1 | `rigid_verbs_warn_of_unsized_textures`, `clone_warns_of_unsized_textures` | achievable as stated | pass |
| Turned 1 — five geometry verbs land in three instances | `push_lands_in_turned_instances`, `geometry_verbs_land_in_turned_instances`, `every_shape_lands_in_turned_instances` | achievable as stated | pass |
| Turned 2 — inexact motion refuses and names the link | `an_inexact_instance_refuses_geometry` | achievable as stated | pass |
| Turned 3 — texture coordinates after `carve`; Standard fields | `carve_in_turned_instances_keeps_each_vertexs_texel` | achievable as stated | pass |
| Turned 4 — rigid verbs beside a 30° instance (RG-14) | `rigid_verbs_land_beside_a_30_degree_instance`, `clone_lands_beside_a_30_degree_instance` | achievable as stated | pass |
| Wildcard 1 — refusal, suggestion, literal `*`, `find` and `textures` | `wildcard_label_names_the_glob_form` | achievable as stated | pass |
| Surface 1 — guide commands from a bundle; `--help` | `agent_guide_prints_doc_and_its_commands_exit_as_stated`, bundle test, `help_lists_the_rigid_verbs` | achievable as stated | pass |
| Surface 2 — a refused `postretro.toml` stops each verb | `every_command_reading_the_manifest_refuses_an_unknown_key_with_its_close_match`, extended | achievable as stated | pass |
| Surface 3 — no compiler, level-format, engine or FGD file | `git diff --name-only` against the merge base, recorded at preflight | achievable as stated | pass |
| Manual 1 — rotated, mirrored, cloned brush and group re-save unchanged | owner, TrenchBroom 2026.2 | manual | outstanding manual |
| Manual 2 — carve in a turned instance opens linked, cut in place | owner, TrenchBroom 2026.2 | manual | outstanding manual |
| Manual 3 — cloned linked instance behaves as a duplicated one | owner, TrenchBroom 2026.2 | manual | outstanding manual |

## Tasks

The integrating executor owns shared contracts, Cargo runs, commits and this file. Workers take whole tasks, with the full brief, and review their own diff once before reporting.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | The brief's first slice: lift the turned-instance refusal for `push` alone, proving the transform on exact geometry. An exact signed-permutation motion beside `Plane::translated` and `Solid::translated`; `Links::exact_counterparts` solves it; the other geometry verbs still refuse a turned instance. | integrating executor | — | done: `exact::ExactMotion`; a pushed face in a copy takes the selected brush's pushed face carried, noted when the copy drew differently, as `move`'s copies do. Turned 2's proof for `push` is `a_push_refuses_an_inexact_instance`; `verbs/edit/link_fixture.rs` is the shared turned-link fixture |
| 2 | `brush --into`, `clip`, `carve` and `intersect` land in turned and mirrored instances. Turned 1–3. | worker | 1 | done: a mirrored cut plane swaps two of its points, and every copy is cut in the selected brush's order, so its pieces match one for one. `--grid` is tested in every copy, as `push` tests it |
| 3 | One rigid-motion path: brush, group and point-entity operations take a rigid motion, facing included; selection expansion, linked copies, locks, composition order and warnings move out of `moves.rs` into a shared module. `move` runs on it with every byte it writes today. | integrating executor | 1 | done: `verbs/edit/rigid.rs`; `merge::linked::Motion` is the one rigid-motion type (`linked::Rigid` is gone); `edit/translate.rs` is `edit/transform.rs`. Old and new binaries wrote the same bytes and reports over every `move` compared (115 maps, 6 selections, 6 vectors). An object that takes two motions passes the lock test once, where it ends, not where it passes through |
| 4 | `rotate` and `mirror`: arguments, default pivots, `--about`, the grid test, facing refusals. Verbs 7–14, 16, 17, 19, 22, 23, 26–33, 40; Turned 4. | worker | 3 | done: `verbs/edit/{turn,pivot}.rs`; `linked_sync.rs` and `grid_test.rs` split from `rigid.rs`. Fixed on the shared path: a region of several entities goes as its entities, each by its own frame's motion; a brush entity whose brushes take two motions keeps its facing; a held rotation TrenchBroom cannot turn refuses by name |
| 5 | `clone`: copies, group and link ids, exact-duplicate and nested-link refusals, locked regions, name warnings, copies in linked instances. Verbs 1–6, 15, 17, 18, 20, 21, 24, 25, 34–40; Turned 4. | integrating executor | 3 | done: `verbs/edit/{clone,copies,stacked}.rs`. Members of an instance that is itself cloned are copied first, so its copy holds their copies. In a link, the member's copy in the instance and the member in the instance's copy can be one place; the exact-duplicate rule then refuses, and the run needs a step that parts them. `--json` names each copy's `source` |
| 6 | Wildcard `label:` refusal and suggestion in edit verbs, `find` and `textures`. Wildcard 1; Verbs 6's literal label. | worker | — | done: proofs `wildcard_label_names_the_glob_form`, `wildcard_label_refuses_in_an_edit_and_names_the_glob_form`, `a_literal_wildcard_label_selects_alone`, `wildcard_label_held_in_any_map_of_a_directory_names_no_glob`. The suggestion is quoted for the shell and keeps a typed group scope |
| 7 | `--help`, `docs/map-agent-guide.md` with its clone-a-row and clone-then-rotate patterns, guide and bundle tests, manifest-refusal test. Surface 1–3. | worker | 2, 4, 5, 6 | done: guide section "Turning, mirroring and cloning"; proofs `agent_guide_prints_doc_and_its_commands_exit_as_stated`, `guide_clones_a_row_with_one_command`, `guide_clone_then_rotate_takes_the_descriptor_from_the_report`, `help_lists_the_rigid_verbs`, `rigid_verbs_run_from_a_binary_without_sdk` |

Tasks 2 and 6 run beside 3 and 4: they share no file with them but `verbs/edit/mod.rs`, which the integrating executor merges.

## Review and gate

| Round | Read | Found | Acted on |
|---|---|---|---|
| 1 | the whole branch | linked copies' facing, `--resolve` order, slow large counts, landing past the readable limit, wording | all, in `12f10f5a` |
| 2 | `12f10f5a` | no must-fix; 5 should-fix, 7 nits | all but those judged as they stand, in `9aaff5fa` |
| 3 | `9aaff5fa` | 1 must-fix (a tiny step wrote two copies of the count asked), 2 should-fix, 6 nits | all but the two modules that import each other's types, in the commit that adds this table |

Gate, on the branch merged with `origin/main`: workspace tests 20,018 passed and renderer tests 1,889 passed, none failed; clippy, fmt, release check, crate graph and the Python tool tests pass. Round 3's fixes touch `crates/tool` alone; its tests (1,097 and the bundle tests), clippy, fmt and release check pass after them.

`move` before and after the brief: 700 runs over 115 maps, the same bytes and reports.
