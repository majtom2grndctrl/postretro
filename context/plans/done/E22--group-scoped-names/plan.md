# E22--group-scoped-names — plan of record

mode: resumable
status: done, 2026-12-25
read at: ecd5d37ad
branch: `claude/trusting-carson-kdo3tu`

Owner approved this plan on 2026-12-24 and closed it on 2026-12-25 (§Outcome).

Every symbol Decisions and Path cite was re-read at this commit. No Decision rests on a false premise, and no Acceptance row needs a restatement. Source changed since the brief's read only in UI and options code.

## Corrections

**Path**
- `AssemblyMembers` "holds triggers, movers and map entities" → it records `switch` triggers and point map entities only. The `trigger_volume` branch of `parse_map_file` records no group, nor do the companions of teleporters, seams and ghost links. Task 3 records the group of every member the section lists, in one place, and the section never reads `AssemblyMembers` as it stands.
- The compiler keeps layers and groups as one kind of marker, and `MapAssembly` drops the marker's type → the group tree leaves layers out by `_tb_type`.
- Teleport destinations and waypoints reach the end of parse with no group and no entity reference → both record it when read. `finish` on the teleporter, ghost link and seam parsers takes the tree.
- Cycle and unreached checks compare names (`resolve_kinematic_path`), so another copy's node would read as a cycle or as reached → both compare the waypoint itself.
- `prefab:<name>` "as the map tool reads it" → no code reads it yet, here or on the E26 branch. This build writes the first reader, beside the lookup, and E26 phase 4 calls it.
- `kinematic_waypoint` `name` help does not say map-unique; only `teleport_destination` does. Both get new text.
- Another walker of the waypoint table: `waypoint_chain` in the renderer's `shadow_reach_probes.rs`, test-only. It moves to resolved nodes.
- `apply_direct_trigger_command` is given only the tag → its caller in `trigger_system.rs` passes the trigger too. In `warn_unaccepted_trigger_commands`, both halves of the test take the scope, not just the accepting one.
- Two tests use the next free version as their unsupported one (`KinematicGeometry` 9, `TriggerVolumes` 3) → both move past it.
- Luau's `scopeReactions` and named-from-handle path copy fixed fields, and TypeScript's spread everything → the mark would be lost in one and leak in the other. See the mark under Delegated answers.
- `docs/teleporters.md` and `docs/level-seams.md` also state the old rule → added to the docs task.

**Clarifications that keep a Decision's meaning**
- The forgotten-key warning names "a grouped switch" → it covers a grouped `trigger_volume` too. The key works on both, and the mistake is as silent there.
- "Unnamed reactions with the same body are one reaction" holds within a language. TypeScript and Luau name one body differently, which Luau's rounding slip did by accident and a prefix now does on purpose, so a plate bound to both languages' copies runs both. P6 asks only that each one's trigger runs its own.
- The map tool "judges references by the same rule" → it looks up every reference before and after an edit, so a change through `move`, `put`, `group` or `add` is seen as well as a lost name. Renames and removals refuse, as Acceptance states; other edits warn. A tag renamed on the only target of a scoped switch refuses, since the build would fail.
- "Runs once" is per firing. A state crossing or an NPC event runs every entry of its `fire` list, as before, so a list that repeats one handle runs it once per entry. The scripting reference says so.
- A group whose editor id is missing or repeated has no members today, with a warning → its contents count as ungrouped.

## Delegated answers
- Which crate holds the lookup — `postretro-level-compiler`, a module with no parser types, declared in both the library and the binary as `format::quake_map` is. The map tool already links the library for this reason, and no runtime crate needs it. The `prefab:` reader sits beside it.
- Names no modder sees — `worldGroupQuery(name)` for the groups; `mapGroup` as the filter field on `worldQuery`; `derivedName` for the mark on an unnamed reaction, holding the derived name itself. A reaction counts as unnamed only while its name equals its mark, so a mark that leaks into a named one does nothing. The collapse compares bodies as well, since two bodies can derive one name.
- Where the tree lives at run time — in the entity registry, beside each entity's group index, so one unload clears both (P1).
- How the unknown-name warning gets out — the script tool writes it to its error output when the query is made, and `prl-build` passes that output on when the tool succeeds as well as when it fails (P7).
- How the build and the level agree on groups — one function over the parsed map and the buried-light set makes both the level file's tree and the build table (P2).
- Section and epoch numbers — `KinematicGeometry` 9, `TriggerVolumes` 3, `Assemblies` id 67, digest epoch 6. Re-checked against `main` at `780cb3bb`: none clash.

## AC-to-proof
Rows are numbered in the brief's order within each heading. "Map to play" means a map compiled by `prl-build`, loaded and stepped without a GPU, as `traps_surface_tests.rs` does.

| AC | Proof | Status |
|---|---|---|
| **Copies stand alone** | | |
| 1 three copies build, plain and linked | parse tests over inline maps, then map to play | pass: `each_copy_of_a_door_keeps_its_nodes_and_its_light`, `each_copy_of_a_mover_travels_its_own_nodes_when_played` |
| 2 a turned copy's poses (P3) | nav bake and mover light gate tests over a parsed map | pass: `copies_of_a_door_are_posed_for_navigation_along_their_own_nodes`, `copies_of_a_door_are_posed_at_their_own_termini_however_they_are_turned` |
| 3 a scoped press moves one door; key absent or blank moves all | map to play, on `switch` and on `trigger_volume` by touch and by use | pass: `a_scoped_button_opens_its_own_copys_door_and_an_unscoped_one_opens_all` |
| 4 a client's press moves one door on both | host and client loopback; `predict_reconcile_loopback_test_fixtures.rs` has movers but no press, so it needs extending | pass: `a_clients_press_moves_only_its_own_copy_on_both_peers` |
| 5 `goToPathNode` and the scoped command | map to play | pass: `a_path_node_command_on_one_copys_door_moves_that_door_alone` |
| **Closest match** | | |
| 1–5 lift beside a group, nested waypoints, room and door, ungrouped `next`, `next` from its waypoint | parse tests; unit tests on the lookup | pass: five tests in `parse/map_group_tests.rs` |
| 6 every dev map resolves as before | a test that parses each dev map that has movers and walks a map-wide reference kept in the test | pass: `every_dev_map_resolves_its_paths_as_a_map_wide_lookup_does` |
| 7 teleporter, seamless and ghost link pairs | parse tests | pass: `teleporters_ghost_links_and_seams_find_their_own_groups_destinations`, `a_teleporter_may_target_another_copy_of_its_room` |
| 8 layers do not scope; seam names stay unique | parse tests | pass: `layers_do_not_scope_names`, `a_seam_name_stays_unique_across_groups` |
| **Refusals and warnings** | | |
| 1–2 loose duplicates, waypoints and destinations | parse tests with captured logs | pass: `a_repeated_waypoint_name_fails_only_when_something_refers_to_it`, and the same for destinations |
| 3–6 a broken copy: path, `carrier`, `landmark`, through inner groups | parse tests with captured logs | pass: four tests in `parse/map_group_tests.rs` |
| 7–8 unreached, repeated node name, cycle | parse tests | pass: `a_waypoint_no_mover_reaches_warns_though_another_copys_is_reached`, `a_path_through_two_waypoints_of_one_name_fails` |
| 9 every target kind, nested groups | parse test for the build; simulation test per kind, one switch per command | pass: `a_scoped_switch_builds_with_any_kind_of_target_in_or_under_its_group`, `a_scoped_command_keeps_to_its_group_for_every_kind_it_drives` |
| 10–11 no target in the own group; blast door and airlock | parse tests; map to play for "each moves its own" | pass: `a_scoped_switch_with_no_target_in_its_own_group_fails`, `each_door_of_a_room_needs_its_own_target` |
| 12–13 what counts as a copy | unit tests on the copy relation; parse tests for the warning | pass: `a_shared_name_or_link_id_makes_a_copy_and_a_stock_name_does_not` |
| 14 ungrouped key; bad value; no `target_tag` | parse tests; map to play for the reach | pass: `an_ungrouped_scoped_switch_warns_and_reaches_the_map`, `the_key_reads_group_or_nothing` |
| 15 attack pool guard | parse test; the pools must carry a tag | pass: `two_copies_of_an_attack_pool_still_fail` |
| 16 unaccepted command | simulation test beside `install_warns_once_for_a_tag_no_member_accepts` | pass: `the_unaccepted_warning_looks_only_inside_a_scoped_triggers_group` |
| 17 forgotten key | parse tests with captured logs | pass: `a_copied_switch_without_the_key_warns_until_it_leaves_its_group`, `a_copied_room_warns_for_a_switch_in_an_inner_group` |
| **Scripts** | | |
| 1–3 the example, both languages, a fourth copy, uneven copies | map to play | pass: `a_plate_springs_its_own_copy_of_the_trap_in_both_languages`, `uneven_copies_load_and_each_whole_one_still_works` |
| 4 `prefab:`, `Unnamed`, blank | unit tests on the name reader; map to play | pass: `a_prefab_is_found_by_its_own_name_and_a_group_without_a_name_by_none`, `a_group_name_is_what_the_author_typed` |
| 5 build and level agree (P2) | one script that states the expected members and throws on a difference, run by both, comparing positions and tags since ids differ; unit test for the fog-only group | pass: `the_build_and_the_level_list_the_same_groups_of_one_name` |
| 6–7 every kind, any depth, nested and beside (P4) | map to play | pass: `a_group_answers_for_every_kind_inside_it_at_any_depth_and_for_nothing_else` |
| 8 a name that returns nothing | compiler integration test on `prl-build`'s output, and load | pass: `a_name_that_finds_nothing_warns_at_build_and_returns_nothing_in_the_level` |
| 9 first of an empty result; mod start script (P7) | the same integration test on a failing build; query test in both languages | pass: `asking_a_group_that_is_not_there_fails_the_build_in_both_languages`, `get_map_groups_raises_in_a_mod_start_script` |
| 10 one unnamed reaction, one run | set composition tests; map to play counting sounds | pass: `an_unnamed_reaction_defined_for_every_copy_runs_once_a_press` |
| 11 two scopes and a level script, then a reload (P6) | set composition tests; SDK tests in both languages; map to play with a reload | pass: `an_unnamed_reaction_in_two_mod_sets_and_the_level_runs_once`, `a_typescript_mod_and_a_luau_level_each_run_their_own_unnamed_reaction` |
| 12 no groups after groups; restart (P1) | map to play, reinstalled | pass: `a_level_change_and_a_restart_leave_no_map_group_behind` |
| 13 the shared wait (P8) | map to play | pass: `a_shared_unnamed_wait_runs_for_each_copys_plate` |
| 14 hot reload (P5) | map to play with a staged reload | pass: `a_plate_springs_its_own_copy_of_the_trap_in_both_languages` (staged reload step) |
| **Level file and tool** | | |
| 1 round trips, refusals, old versions | format tests; loader tests for the checks that cross sections | pass: section tests in `postretro-level-format`, `load_prl_rejects_a_mover_with_a_malformed_path` |
| 2 no editor ids in the level | whole-file search for distinctive ids planted in the map; query test for `tags` | pass: `a_compiled_level_holds_no_editor_id_link_id_or_prefab_version` |
| 3 the digest sees one node | digest test in `runtime_movers.rs` | pass: `level_content_digest_changes_for_prediction_inputs` |
| 4 rename and remove in one of two copies | map tool tests beside `refs_guard_rename_and_tag_drop` | not built: moved to `E26--map-cli-authoring` phase 4 |
| 5 `clone` warnings | map tool tests beside `clone_of_a_named_region_joins_it_and_warns` | not built: moved to `E26--map-cli-authoring` phase 4 |
| **Manual** | | |
| 1 door group in TrenchBroom | owner, in-engine | not run: waived by the owner, 2026-12-25 |
| 2 dart trap in TrenchBroom | owner, in-engine | not run: waived by the owner, 2026-12-25 |

## Tasks
The integrating executor owns shared contracts, every cargo run, this file and all commits.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 0 | Move mover, waypoint and carrier resolution out of `parse.rs` into its own module. No behaviour change, own commit. | integrating executor | — | done: 243 parser tests pass unchanged |
| 1 | The brief's first slice: two copies of a mover with two waypoints, from map text to two moving doors. | integrating executor | 0 | done: `each_copy_of_a_mover_travels_its_own_nodes_when_played` |
| 2 | Names in full: the closest match for every key, ambiguity, the copy relation and its warnings and refusals, unreached and cycle checks, the digest epoch, the dev map test. Copies 2; Closest match 1–8; Refusals 1–8; Level file 3. | integrating executor | 1 | done: 23 tests on map text, 12 on the lookup |
| 3 | Groups in the level file: section 67, the trigger section's scope, `target_scope` with its build checks, the group of each entity at install, scoped commands and the load warning, FGD. Copies 1, 3–5; Refusals 9–17; Level file 1, 2. | integrating executor | 2 | done: 9 tests on `target_scope`, map-to-play tests on six button forms, a client press over loopback |
| 4 | Unnamed reactions: the mark in both languages, the collapse, reload. Scripts 10, 11, 13. | worker | — (alongside 2 or 3) | done: 8 composition tests, 4 SDK tests |
| 5 | `getMapGroups` at load: both queries, both languages, type definitions. Scripts 6, 7, 12, and the mod start part of 9. | integrating executor; the SDK half to a worker | 3 | done: 5 query tests in both languages, 3 on the registry side |
| 6 | The build's side of it: groups in the light table, the lights-only version gone, both warnings, the passed-on output. Scripts 1–5, 8, 9, 14. | integrating executor | 4, 5 | done: 4 build-world tests, 11 map-to-play tests |
| 7 | Docs and FGD help: `level_design.md`, `teleporters.md`, `level-seams.md`, `scripting-reference.md`, changelog. | worker | 6 | done: docs and FGD gates pass |
| 8 | The map tool: references judged by the shared lookup, `clone` warnings, the light rule and its parity test, the agent guide. Level file 4, 5. | worker | 2, and E26 phases 1–3 on `main` | not built: moved to `E26--map-cli-authoring` phase 4 |
| 9 | Preflight, the review loop, the full gate, results. | integrating executor | all | done for tasks 0–7: see §Merge with `main` after 0.4.0 for the gate on the merged tree |

## Outcome
Landed on `main` in PR 785, 2026-12-25, with tasks 0–7. The owner closed the brief that day.

- **The map tool was no prerequisite** (owner). Copies that work alone and a script API that can address them were a problem of their own, with or without the tool. Task 8, its Decision and its two Acceptance rows moved to the start of phase 4 of `E26--map-cli-authoring`.
- **The TrenchBroom checks are waived, not passed.** Tests cover groups written the way TrenchBroom writes them. No one has yet duplicated, saved and played a group from the editor itself.
- **Known gap until that phase:** a rename or removal in `postretro map` can still break one of two copies. The build then warns or fails.

## Review
The panel ran eight read-only reviewers over tasks 0–7 and found no serious defect. A second round, one reviewer over the fixes, found two missing or toothless tests and some wording. All acted on except where noted.

- **Behaviour fixed.** A path that reached another copy by way of an ungrouped waypoint did not warn. A path segment that is zero only at the level file's precision built, then failed to load. A corrupt list count could reserve memory before it was refused. Luau's reaction names lost low bits, so different reactions could share one. `getMapGroups(5)` was refused in TypeScript only. A mark that is no string rejected its reaction.
- **Cost fixed.** A lookup searched every entity with the name; names are now indexed by group level.
- **Also repaired.** `postretro-level-loader` did not build without its default features, partly from before this brief.
- **Left as is.** Fog, emissive volumes and emitters read as empty while the map builds, as they did for `getMapEntities`. The scripting reference warns against choosing lights by them.

## Merge with `main` after 0.4.0
Merged `780cb3bb`, which brought see-through surfaces, blocking volumes, scripted run captures and the staged level install. No Decision or Acceptance row changed, and no section number, section version or digest epoch clashed.

- **Groups at install.** `main` made the install a list of commit stages. Groups are now one of them, `map_groups`, after classname dispatch and before the level script; the stage list test pins its place.
- **Classic teleporter arrivals.** `main` checks a blocking volume against each classic teleporter's arrival, and matched destinations by name across the map. It now uses the lookup, so each copy's own arrival is checked: `an_arrival_is_checked_in_the_teleporters_own_copy_of_a_group`.
- **Navigation bake.** It takes the movers, their nodes resolved, beside `main`'s blocking volumes and see-through brushes. `NAVMESH_STAGE_VERSION` is 8.
- **Spawn-state poses.** `main` works out where each mover stands before the level installs, by walking the waypoint table. It reads each mover's nodes.
- **Blocking volumes** are not a kind a script can ask for and refer to nothing by name, so groups do not touch them.
- **Moved bytes.** The mover closet's goldens were recaptured. A section comparison against `main`'s compiler, all five rows, moved `KinematicGeometry` alone.
- **Gate.** 118 test programs, 23,523 tests passed, none failed, 212 ignored; every other preflight check passes.
