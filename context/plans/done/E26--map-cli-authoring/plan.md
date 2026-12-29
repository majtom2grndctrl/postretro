# E26--map-cli-authoring — plan of record

mode: resumable
status: done, 2026-12-29, but for the owner's Manual 1 and 3
read at: 539ef54d (phases 1 to 3); 3edcb0f4a (phase 4)

The owner approved phase 4 on 2026-12-27 and had it landed on 2026-12-29. Phases 1 to 3 landed on 2026-12-26.

Baseline at 539ef54d: `cargo test -p postretro-cli --no-fail-fast`, 1,124 passed, 0 failed, 8 ignored, over 8 test binaries.

## Scope of this plan

Phases 1, 2 and 3 are built; their Decisions and rows moved to `phases-1-to-3.md` on 2026-12-26. Phase 4, prefabs, is in §Phase 4 plan, its rows and its tasks below. Its detail review ended on 2026-12-27, with no Blocker in three rounds.

**Landing.** Tasks run in phase order on one branch, a commit a task. `/preflight` and `/review-panel` run at the end of each phase, so phase 2 builds on reviewed code. One pull request landed phases 1 to 3. A second lands phase 4.

**Planned stop.** Task 9 measures the chain's speed. If a recipe at stress size takes minutes, work stops there with the figure and the options, as the brief's Path asks. That is likely: one edit on the 69,066-brush fixture took about 7 s, so 200 lines stay under a minute only if the chain saves over 95% of that.

## Corrections

No Decision premise is false. Only `crates/tool/tests/map_leaks.rs` changed in source since the brief's `read at`. Path claims that differ:

- "`GroupIds` seeds new ids from the file text" → only link ids do. `_tb_id`s count up from the working tree. The chain gives each line the text the line before printed, so both match single runs.
- "every line parses again, since `push` and `face_carry` read source text" (`research.md`) → `exact::face_points` reads a changed face without it. What still differs without a parse is the note `push` prints for an erased face, `Session::unwritable_faces`, and the face verbs' test for an unchanged face. The chain still parses, reusing the parse `Transaction::finish` already makes.
- "Postconditions assume one operation per object" → `Posts::require` takes several, but a later `Shape` does not replace an earlier `Volume`, nor line-indexed `Texture` and `Surface`. A chain checks each line's own, so none meet.
- "`refs::guard` and `light::check` run on any pair of trees" → `light::check` does. `refs::guard` takes a transaction and rewrites it under `--with-refs`. It splits: the rewrite stays with its line, the judgement moves to the finished map.
- "`Links::of` marks nested when any member group holds a shared id" → it also marks a link that sits inside another. Two more places decide nesting on their own: `clone::refuse_nested_links` and `scope::Selection::of`, which `merge-brushes` uses. Without the third, `merge-brushes` would stop merging copies `clone` makes, once their inner groups share link ids. All three take one rule.
- "the tally is pinned to the map as read" → it is pinned to one `Opening`, so one opening a line keeps the single-run rule.
- "`fgd::engine()` is read as a static at each consumer" → the consumers are `add`, `set`, `edit::facing` (`turned`, `carried_origin`), `linked_exact::box_centre` and `pivot::box_corners`. The last two size a turned entity's box, so a project class's `size` counts there.
- `leaks::run_prl_build` drops stderr when the compiler succeeds, and keeps only the last `Error: ` line when it fails. `check` needs both, so the runner splits from the `leaks` report.
- "The guide's examples … exit as marked, 0 where unmarked" → the test runs only lines marked `# exit N` today. It gains the unmarked ones.
- A faceless map's `mapversion` is read "as TrenchBroom reads it" → TrenchBroom only writes that key; with no format line it asks, or tries the game's formats in turn. The tool keeps the brief's order.
- The map's place among positionals is encoded in each verb and again in `verbs::lost_writes`. The recipe reader would be a third copy, so one table replaces both.
- `rename-texture` ends outside `Session::conclude`. It changes no membership, name or `carrier`, so it owes no light report.

## Delegated answers

The brief's two open questions belong to phase 4. Settled here, each inside a Decision's meaning:

- **Refusals over a link, lock or prefab are one type.** An enum holds each reason and prints its message, way out included. The walk test runs over every variant through an exhaustive match, so a new reason with no fixture does not compile.
- **A copy turned off quarter turns, and a geometry edit:** the way out is `unlink`, and the message says that the copies no longer follow each other. Only the author can cut such a link as a whole.
- **`unlink` renews an inner link only where it reaches past the copy.** An id held only inside the copy stays: a new one would change bytes and nothing else.
- **`brush` into a faceless map** reads `// Format:` anywhere in the leading comment lines. A format the tool does not read refuses.
- **`new` creates no folder.** A missing parent is bad input, exit 2. `--dry-run` runs the same tests and writes nothing.
- **An empty `group`** goes in the default layer or `--into`. `layer` takes no selection; `put --into layer:<name>` fills it.
- **`check` counts a value of spaces only as blank.** The engine looks such a name up and finds nothing, which is the same dead entity.
- **`check` over a folder** runs the compiler once a map, one after another. A map that does not parse ends the run, exit 2, as the other directory verbs do.
- **`_tags` joins `billboard_emitter` and `prop_mesh` in the engine FGD.** The engine spawns both with their tags; without the declaration `check` would say to remove a key that works, and `set` would refuse it.
- **A `kinematic_waypoint`, `light_sun` or `ai_attack_pool` past the walls is no leak to `check`.** A sliding door's far end is often out of sight (seven dev maps would fail for it), and the other two work from anywhere (`docs/level_design.md`). `leaks` and the build's own warning still list all three.
- **`check` with no compiler to ask** prints the tool's own findings and exits 2, as does a map saved while the compiler read it.
- **A value off a `choices` list is no finding**: the brief's table has no row for it, and an edit warns when it writes one.
- **A plane that adds no face to a closed brush is no finding.** The solid is what the author drew.
- **`@<name>:<face>`**, as in `push @plate:+z 16`, names that face of each brush the name holds. The brief's grammar has `@<name>` and `@<name>/<term>` only; without this a recipe names a brush's face by coordinates it was meant to free the author from.
- **What several lines say alike is said once**, with the lines it holds for: `lines 1, 2, 3 and 97 more: …`.
- **A line a shell would act on is malformed**: an unquoted `$`, backtick, `;`, `&`, `|`, `<`, `>` or parenthesis. A recipe has no shell, and taking them as text would hide a heredoc that expanded some and not others.
- **A class whose base is missing is left out**, with a warning, where TrenchBroom keeps it without that base's keys. Checked against half its keys, an edit would refuse the other half.
- **So is a class based on itself**, which TrenchBroom keeps with the keys it reached.
- **A base class and another class of one name keep whichever comes first**, and the other warns. Of two bases that declare a key, the first wins. Both are TrenchBroom's; no engine class changes.
- **`@include` is not followed.** Its file is left out, and the warning says to list what it names under `definitions`.
- **A project class on a light that names a target keeps its `angles` in a turn**, as TrenchBroom leaves them.
- **A recipe's path** is read from the working directory, as the map's is.

## Phase 4 plan

What it adds: `extract`, `place`, `update-prefabs`, `protect` and `unprotect`; states in `ls` and `check`; and references judged by the compiler's lookup.

**Planned stop.** Task 17 is the brief's first slice. If the tool cannot tell an instance TrenchBroom moved or turned from one an author edited, work stops there for the owner, before any prefab verb.

**Reviews.** Two, since the phase is large: after task 19, before anything writes a prefab, and at the end.

### Corrections

No Decision premise was found false. What differs from the brief's Path, or adds to it:

- The link proof as the current test → only its slack and `Motion` carry over. `match_instances` compares brushes in file order, by plane and texture name. It reads no projection, key or group, so the content comparison is new code.
- "`rename-texture`'s batch save is the seam for `update-prefabs`" → true there. `extract` also needs a file that does not exist yet, which `Batch` cannot hold. `Batch` gains such an entry, written by `save::create`, so every save test still runs before the first write.
- `check`'s `REFERENCES` as the list of references → it asks whether anything in the map has the name, not what a reference reaches, and it has no `checkpoint`. One table replaces it, with the classes each key reaches. `check` still reports no `checkpoint` that matches nothing: a script may name it.
- The Decision lists the references as of its writing. `main` has since gained a `level_seam_prefetch`'s `seam`, which names a seam as a `checkpoint` does. By the rule the list rests on, the compiler's lookup, it counts too. A build needs it, so `check` reports one that finds no seam.
- `refs::losses` asks whether anything in the map still has a name or tag → it becomes a lookup of each reference before and after. The warnings about scripts stay by name.
- Protected keys "as TrenchBroom does" → `linked_keys::protected_keys` splits at every `;` today and reads no escape. One reader and writer replaces it for every verb.

Confirmed as the brief says: `GroupIds::link`, `renumber`, `save::create`, `ALONE`, `name_scope::authored_group_name`, and the private target and path rules. `scripts_for` and `script_matches` find group names as they are.

### Delegated answers

- **How textures are compared**: by what the face draws, not by its fields. Each face's texel at a point and its texels a unit, along the face, are carried back into the prefab's frame. The rotation field does not count in Valve 220, which does not draw from it. Whole textures of offset do not count either. A Standard line cannot hold every projection off the quarter turns, so there it is also held against the line TrenchBroom's own turn writes.
- **What an instance reads as is judged two ways** (task 17). Current: each part compared with the prefab's, within what TrenchBroom's rounding loses. Outdated or Edited: a digest of the instance's content, carried back into the prefab's frame and rounded to steps, against the version in its name. A number near an edge between steps is tried both ways, up to a limit. Past the limit the instance reads as Edited, never as Outdated, so an update refuses rather than drops work. Two kinds reach that: a Standard instance turned off the quarter turns, and some large ones. Of 200-brush pieces of the largest dev map moved off its grid, 10 of 13 still matched after a quarter turn, and all 13 after a move.
- **How a lost place is told from an edit**: the copy matches neither the prefab nor its own version, and its bounds stand apart from the prefab's, carried through `_tb_transformation`, by more than the prefab's own size and 128 units. So a light moved a little in a prefab with no brush is an edit. A copy whose transformation TrenchBroom reset within that distance of its place reads as edited. A transformation that does not parse is a lost place too.

### Shared contracts

- `map/references.rs`: every reference in a document and what it reaches. The guard, the reports, `check` and the rule on protected values all read it. Task 16.
- `map/prefab/`: the name, content, digest, frame and state of an instance, and what makes a prefab unusable. It reads only. Tasks 17 and 18.
- One function writes an instance from a prefab: faces, keys, groups inside with their ids, protected values. `place`, `extract` and `update-prefabs` all use it. Task 20.
- `Blocked` gains each prefab reason, so the walk test does not compile until each has a fixture.

## Speed of a recipe

Release builds, 4-core cloud container. The recipe is 200 mixed lines: boxes, a clip, a push, lights, `set`, `retexture`, `group`, `move`, `clone`. "Before" is `28e0a0cdd`.

| Map | Brushes | Before | Now | Same lines singly, now | Peak memory: before / now / singly |
|---|---|---|---|---|---|
| `stress-env-volumes`, the largest dev map | 2,608 | 21 s | 1.0 s | 48 s | 119 MB / 64 MB / 66 MB |
| Stress fixture | 69,066 | 389 s | 29 s | about 14 minutes, from 10 lines in 43 s | 1,975 MB / 967 MB / 964 MB |

Before, a line read, copied and indexed the whole map again: about 1.9 s on the fixture. The owner chose to share what a line did not change (2026-12-24), over keeping it as it was and over planning every verb against one live tree.

Now trees share each brush and entity they hold alike, with the solid, box and descriptor read from it. A line reads back only the nodes it changed; the whole map is printed, read back and compared once, before the write. A line costs about 0.1 s on the fixture. What still grows with the map: the descriptor index a line builds, and one hash of the map's text when a line makes a link id. The bytes are the same: the recipe's output matches the old build's on both maps (200 lines on the dev map, 10 on the fixture), and in tests every tree read back in part is compared with a parse of its whole text.

## Shared contracts

The integrating executor owns these; each is settled by the first task that needs it.

- `verbs/edit/blocked.rs`: the refusal type above. Task 3.
- One nesting rule, used by `Links`, `clone` and `scope`: an inner link held once in every copy of an outer link and nowhere else belongs to it. Task 3.
- `Opening` carries the class definitions in force. Phase 1 fills it with the engine's; phase 3 merges the project's in. Task 12.
- `verbs/edit/ending.rs`: what ends a run, split from `Session::conclude`: the checks on the finished map, the report, the save. A single verb is a chain of one line. Task 8 splits it with no change in behaviour, in a commit of its own before the slice.
- `carried_lights`: which mover each light rides in one document, by the compiler's rule. The report compares two documents. Task 6. It landed after `done/E22--group-scoped-names`, so it runs that brief's lookup, the compiler's `name_scope`; the parity table holds copies of a door too. Every other reference moves to it at phase 4.

Done before task 1, in a commit of its own: `select`, `verbs`, `verbs/help` and the end of `session.rs` (now `ending.rs`) split, every help text the same byte for byte.

New verbs get a file each: `verbs/new.rs`, `verbs/edit/containers/{group,layer,put,ungroup,unlink}.rs`, `verbs/edit/apply/` with the recipe reader, `verbs/edit/{chain,names,print,opening}.rs`, `verbs/check/` with a file a rule family. `session.rs`, `select/mod.rs`, `help.rs` and `verbs/mod.rs` are past 500 lines, so each splits, behaviour kept, in the commit before it grows.

## Phase 2 review

Five reviewers on `0345dd300`, then one on the fixes. What changed a contract or a result:

- **Two kinds of untidy file broke byte equality with single runs.** A multi-line value rewritten in a CRLF file took LF inside. An entity moved off the end of a file with no final line ending left a blank line, or a comment on the brace's own line, which `group` alone refused as an internal error. The writer now ends both as the file does. Then 2,250 random recipes (17,874 lines) over untidy maps wrote what their lines write singly.
- **A malformed selection anywhere stops the recipe before any line runs**, one beside an unbound name or an owned key included. A term a map's own class might print still waits for the map.
- **The edit that last took a name away answers for every reference to it**, one a later line made included. That holds in any order of the lines: *Reviews of the finished phase 4* changed it.
- **What later lines undo is not told**: names taken and put back, textures on brushes made and removed. One case is still told: a texture new on a brush since removed, where a brush that already wore it was moved in the same recipe.

Left: a verb's internal error names no line, and a refusal by one of the last two tests has no `error.line`, which the guide says. The second round's fixes are reviewed with phase 3.

## Phase 3 review

One reviewer on `0345dd300..e484eb43b`: the second round of phase 2's fixes and project classes. Six should, five nits; all fixed but the texture note above. What changed a result:

- **A refusal names the definition left out that may have caused it.** A linked group holding a class from a broken FGD was called unproved, and the advice was to `unlink` it: that parts a sound link. It now says to repair the file.
- **One missing base is one warning**, naming the classes on it, not one a class on every edit.
- **Comments inside a header's parentheses are skipped**, as TrenchBroom skips them. Before, one could leave out a whole sound file.
- **A malformed face after a bound name**, as `@plate:+q`, stops the recipe before any line runs, and `@plate:(0,0,1)` reads as it does after a descriptor.

One reviewer on `e484eb43b..956cb3d99`: `check`. Two must, six should, seven nits; all fixed. What changed a result:

- **No error on a map that works.** A light's `300.0`, a sun or an attack pool outside the walls, and fog with no shape each failed a map that builds and plays.
- **No silence on one that does not.** A `target_tag` that names a mover's `name` reaches nothing, and `check` now says so. A texture at the wrong depth under `textures/` was called found, and the build draws nothing for it.
- **Advice that works when followed.** A key on a group of brushes alone had no entity to go to; the finding now gives the command that makes one.
- **A folder with no map exits 2**, and so does a compiler with no leak-only mode. Both read as a result before.

The same reviewer on those fixes: no must, no should, six nits, all fixed. No false error on a healthy map was found.

Known: `check` waits for the compiler's own leak run, which takes 5.5 minutes on the 69,066-brush stress map; the 88 dev maps take 65 s.

## Review of the first prefab tasks

Three reviewers on tasks 16 to 21, one each on references, on states and on the prefab verbs. Each finding was reproduced first, then fixed with a test. What changed a contract or a result:

- **`--with-refs` hid an earlier cut in a recipe.** A rewrite on a later line made a reference look as if it had always read so. References now keep their identity through rewrites and copies.
- **`--with-refs` parted linked copies**: it wrote a key in one copy alone. It now writes only where every copy's reference changes alike, and otherwise refuses and names `unlink`.
- **An instance turned by quarter turns could read as edited or outdated.** Facing keys are compared as orientations, within the whole degree a turn rounds to. A re-aim by one degree reads as edited, 45° included.
- **Every way out a report names now runs as printed.** Several named an `extract` that refuses off the quarter turns, a label already replaced, or a set that needed `unlink` or `--undeclared` first. Tests run them.
- **`extract --resolve` of a note inside the group left the note in the prefab**, and `extract --overwrite` could give two of its groups one link id.
- **An edit in a linked copy warned about the wrong copy.** The warning goes by what the run's own words named.

Known limits, each on the side of *edited*, so an update asks before it drops anything:

- An entity turned by 22.5° twice in TrenchBroom can drift a degree, and then reads as edited.
- A facing at a fraction of a degree cannot be read back after a turn. That instance reads as edited once its prefab changes.
- A texture the build finds and TrenchBroom does not, by a suffix or a `textures/` prefix, is wrapped by neither alike. An instance with a wrapped offset on one can read as edited once its prefab changes.
- After a rename to a texture whose file is not there yet, an instance, outdated or current, can read as edited until it is. The run warns, and so does the finding.

A group an update adds takes the map's next `_tb_id`, as TrenchBroom gives it, so two branches can each add one under the same id. Groups held before keep theirs, and link ids never meet.

## Reviews of the finished phase 4

Five reviewers on `f72fea9ac` (tracer, adversarial, references, contracts, hygiene), then two on the fixes. The first round found one crash, three recipes that wrote a broken reference without a word, and about a dozen should-fixes; the second one regression in each half of the fixes. All are fixed with a test. What changed a contract or a result:

- **A recipe is judged by the map as read and the finished map, never by the order of its lines.** A recipe that takes a name away and leaves a reference to it now refuses in every order. Before, some orders wrote it. An entity that is new, that takes the name in the same run, or that is a copy of one the run removed stands in for the one that went; that writes, with a note.
- **A path that an edit turns into a loop is a warning**, since no build takes it.
- **A protected value or a save may not part a reference.** `set --with-refs` on a protected tag, and `extract --overwrite` of a prefab whose own values would cut one, refuse and name the ways out.
- **An unreadable file stops what would count on it**: `extract --name` while any map of the mod cannot be read, since it cannot tell whether the name is taken, and `rename-texture` over an unreadable prefab.
- **An instance whose faces were restated by a rebuild reads as current**, and `update-prefabs` says it rebuilt it. An instance nested in another no longer stops the run.
- **Dropped edits are counted by prefab over the whole run**, and warnings on definitions and lost writes are in `--json` too.
- **The steps a warning prints after a recipe name each copy the author's lines named**, so following them takes back nothing the author set.

Random sequences of real writes check the whole: each edit is found again, saved or dropped by name, after every command.

Known limits, beside those above:

- Several unlinked copies with one edit, one of them saved: the others read as current, then as edited once the prefab changes again, unless `update-prefabs` runs after the save.
- With a texture's file missing, an offset of one texel or less is not seen as an edit, nor is any in an instance that stands at the origin and never moved.
- An edited instance cannot be saved over its prefab where two different texture renames ran over the prefabs before either ran over the maps. The guide says so.
- On a link with one edited copy, a texture rename gives that copy its siblings' new version, and it still reads as edited.
- `--with-refs` carries no reference that dangled as read, and `set name=… --with-refs` refuses on a protected waypoint where the key that names it is not protected.
- `place` says nothing of a prefab whose own references were broken by hand; `check` of the map does.
- Saving an instance of one prefab over another drops the protected values of the first. The message names the `set` that gives them back.
- A light a mover carries by their group alone is not guarded by a refusal; a note reports it.

## AC-to-proof

Rows number the bullets in order under each heading of `phases-1-to-3.md`; Prefabs, Surface and Manual rows are in `index.md`, but for Manual 2 and 4, which are done. Proof names are planned; a task row records any that lands under another name.

| AC | Proof | Status | Result |
|---|---|---|---|
| Maps 1 — `new`, `brush room`, `add player_spawn`, both formats, builds | `a_new_map_builds_in_either_format` | achievable as stated | pass |
| Maps 2 — existing path refuses; game name | `new_refuses_an_existing_path`, `new_names_the_projects_game` | achievable as stated | pass |
| Maps 3 — Valve before Standard in both configs | `game_configs_list_valve_first` | achievable as stated | pass |
| Maps 4 — faceless map's format | `first_brush_takes_the_header_then_mapversion_then_valve` | achievable as stated | pass |
| Maps 5 — container verbs write what TrenchBroom writes | `container_verbs_write_trenchbrooms_keys_in_order`, against text derived from TrenchBroom's serializer | achievable as stated; the editor itself is Manual 1 | pass |
| Maps 6 — light and mover report | `an_edit_that_moves_a_light_to_another_mover_reports_it`, `lamps_beside_a_door_in_its_own_group_give_no_finding`; one parity test against the compiler's parse | achievable as stated; its `check` clause at phase 3, its last sentence at phase 4 | pass |
| Maps 7 — empty group fills and clones | `an_empty_group_fills_through_into` | achievable as stated | pass |
| Maps 8 — a brush of a door brings the door | `one_brush_of_an_entity_brings_it_whole` | achievable as stated | pass |
| Maps 9 — linked instances and container verbs | `container_verbs_refuse_inside_a_linked_copy` | achievable as stated | pass |
| Maps 10 — locked regions | `container_verbs_keep_locks` | achievable as stated | pass |
| Maps 11 — `clone --linked`, inner groups (MA-2) | `clone_linked_copies_follow_each_other`, `inner_groups_follow_their_outer_link`, `clone_linked_refuses_part_of_a_wider_link` | achievable as stated | pass |
| Maps 12 — `unlink` | `unlink_parts_the_selected_copies`, `unlink_lands_in_every_outer_copy`, on fixtures that hold what Separate and Duplicate write | achievable as stated | pass |
| Maps 13 — a snapped 45° copy | `a_copy_trenchbroom_turned_still_takes_edits`, `true_copies_give_no_finding_and_are_counted`, `a_copy_a_point_moved_in_has_changed` | achievable as stated; its `check` clause at phase 3 | pass |
| Maps 14 — containers and `members:` | `container_terms_select_the_container` | achievable as stated | pass |
| Maps 15 — several descriptors | `descriptors_select_all_they_name` | achievable as stated | pass |
| Maps 16 — `group:` beside `in:` | `a_group_term_beside_a_region_matches_by_members` | achievable as stated | pass |
| Maps 17 — `normal:` | `normal_selects_faces_on_one_axis` | achievable as stated | pass |
| Maps 18 — `--name=value` | `options_read_joined_or_apart` | achievable as stated | pass |
| Apply 1 — same bytes as single runs, every verb | `a_recipe_of_every_verb_writes_what_its_lines_write_run_singly`, `a_recipe_over_an_untidy_map_writes_what_its_lines_write_run_singly`, `suffixes_and_comments_follow_line_by_line`, `words_split_as_a_shell_splits_them` | achievable as stated | pass |
| Apply 2 — later lines reach earlier results | `a_brush_made_cut_and_pushed_writes_what_three_runs_write`, `later_lines_work_on_what_a_line_turned`, `a_name_holds_the_pieces_of_what_a_line_cut` | achievable as stated | pass |
| Apply 3 — refusals and malformed lines | `a_refusal_or_a_malformed_line_writes_nothing`, `a_term_no_map_can_print_is_malformed_before_any_line_runs`, `a_malformed_line_stops_the_run_before_one_no_recipe_takes`, `verbs_that_write_or_read_elsewhere_refuse_and_say_to_run_alone` | achievable as stated | pass |
| Apply 4 — references and lights at the end (MA-1) | `references_are_judged_on_the_last_map`, `a_reference_made_to_a_name_a_line_took_refuses_in_any_order`, `a_reference_the_author_left_dangling_does_not_refuse`, `lights_are_judged_on_the_last_map` | achievable as stated | pass |
| Apply 5 — bound names | `a_name_holds_the_outermost_objects_its_line_made`, `names_that_hold_nothing_or_are_not_bound_refuse`, `a_name_scopes_a_term_to_the_one_group_it_holds`, `a_name_in_a_linked_copy_holds_the_copy_its_line_named`, `a_row_of_groups_keeps_its_name_through_cuts` | achievable as stated | pass |
| Apply 6 — locks per line | `a_force_lock_covers_its_own_line` | achievable as stated | pass |
| Apply 7 — report over the whole run | `the_report_compares_the_first_map_with_the_last`, `a_lights_mover_is_reported_once_or_not_at_all`, `what_later_lines_undo_is_not_told` | achievable as stated | pass |
| Apply 8 — disk change, one record, empty recipe | `an_empty_recipe_writes_nothing_and_one_record_covers_a_recipe`, `a_map_changed_on_disk_during_the_run_is_not_written` | achievable as stated | pass |
| Apply 9 — 200 lines on two maps | `#[ignore]` measurement, `--release` | measure and report | dev map 1.0 s against 48 s singly; stress fixture 29 s against about 14 minutes; peaks alike (§Speed of a recipe) |
| Check 1 — project FGD | `a_project_class_has_its_own_keys_and_facing` | achievable as stated | pass |
| Check 2 — redeclared class; broken FGD | `the_last_declaration_wins`, `an_unreadable_definition_file_warns` | achievable as stated | pass |
| Check 3 — one fixture a rule | `each_check_rule_reports_at_its_severity`, over every rule id; `a_healthy_map_has_no_finding` for what each permits | achievable as stated | pass |
| Check 4 — the dev maps' errors | `#[ignore]` `dev_map_errors_are_the_listed_faults` | achievable as stated; run by hand in task 14 | pass: 4 errors in 3 of 88 maps, each a real fault |
| Check 5 — exit statuses, folders | `check_exits_by_its_worst_finding`, `a_directory_names_the_map_of_each_finding_and_a_broken_map_ends_the_run` | achievable as stated | pass |
| Check 6 — the compiler's findings | `tests/map_check.rs`, against a built `prl-build` | achievable as stated | pass |
| Check 7 — guide and template name `check` | `the_guide_and_template_end_on_check` | achievable as stated | pass |
| Prefabs 1 — references: a rename or removal in one of two plain copies | `a_rename_in_one_copy_refuses_over_that_copys_reference`, `with_refs_rewrites_only_what_reached_it` | achievable as stated | pass |
| Prefabs 2 — references: loose waypoints with one name | `a_rename_refuses_only_over_a_reference_with_one_target` | achievable as stated | pass |
| Prefabs 3 — references: scoped tags and landmarks | `a_scoped_switch_loses_its_door_and_refuses`, `removing_a_whole_copy_writes` | achievable as stated | pass |
| Prefabs 4 — references: `clone` warns only where the build would | `clone_warns_where_a_reference_finds_two`, `a_second_place_warns_where_an_outside_door_finds_two` | achievable as stated | pass |
| Prefabs 5 — references: `put`, `add`, `group`, `ungroup` report | `container_verbs_report_each_redirected_reference`; `tests/map_references.rs`, one table against `prl-build` | achievable as stated | pass |
| Prefabs 6 — `extract` of linked copies | `extract_makes_every_copy_a_current_instance`, `a_copy_edited_by_a_slope_is_a_current_instance` | achievable as stated | pass |
| Prefabs 7 — scripts that ask for a lost group name | `extract_warns_of_scripts_that_name_the_group`, `update_prefabs_warns_once_a_name` | achievable as stated | pass |
| Prefabs 8 — `extract`: names, folder, `--overwrite`, failed writes (MA-5) | `every_reason_names_ways_out_that_work`, `overwrite_saves_in_the_prefabs_frame`, `a_failed_map_write_says_where_the_edit_is`, `a_map_write_that_fails_after_the_prefabs_names_what_was_written` | achievable as stated | pass |
| Prefabs 9 — what TrenchBroom saves reads as current (MA-7) | `instances_trenchbroom_saved_read_as_current`, over `trenchbroom-runs/C` and `F`; `nothing_is_written_over_what_trenchbroom_moved` | achievable as stated | pass |
| Prefabs 10 — facing keys a turn writes | `a_turn_that_adds_a_facing_key_is_no_edit`, `check_leaves_a_turns_angle_alone` | achievable as stated | pass |
| Prefabs 11 — what reads as edited | `each_edit_reads_as_edited_and_nothing_else_does`, `a_protected_value_is_no_content` | achievable as stated | pass |
| Prefabs 12 — `update-prefabs` rebuilds in place | `update_rebuilds_every_outdated_instance_in_place`, `ids_hold_over_an_update`, `updates_on_two_branches_part_no_group_from_its_id` | achievable as stated | pass |
| Prefabs 13 — keys newly protected, dropped or relabelled (MA-8) | `a_newly_protected_key_takes_the_prefabs_value`, `values_an_update_dropped_are_named` | achievable as stated | pass |
| Prefabs 14 — a folder of mixed links | `a_folder_updates_what_it_can_and_reports_the_rest`, `a_prefab_with_no_file_is_made_anew_once_for_the_run`, `an_edited_link_is_told_how_many_edits_overwrite_drops`, `a_map_in_the_other_format_is_left` | achievable as stated | pass |
| Prefabs 15 — one edited copy holds its link (MA-6) | `one_edited_copy_holds_its_link`, `a_name_that_gives_no_known_version_is_judged_by_its_contents` | achievable as stated | pass |
| Prefabs 16 — locked regions (MA-3) | `one_locked_copy_holds_its_link`, `place_into_a_locked_region_refuses`, `extract_takes_no_odd_words_and_no_group_in_a_locked_region` | achievable as stated | pass |
| Prefabs 17 — `rename-texture` (MA-9) | `a_rename_keeps_instances_in_step`, `an_edit_saves_after_a_rename`, `an_edit_refuses_where_the_prefab_used_the_new_texture_before`, `a_rename_that_leaves_the_prefab_behind_refuses`, `a_write_that_fails_leaves_a_rename_update_prefabs_finishes` | achievable as stated | pass |
| Prefabs 18 — scaled, lost and misnamed copies | `a_bad_copy_holds_its_link_and_names_its_way_out`, `every_state_and_prefab_of_no_use_names_ways_out_that_work` | achievable as stated | pass |
| Prefabs 19 — what `place` and `extract` refuse | `every_reason_names_ways_out_that_work`, `check_warns_of_what_place_refuses` | achievable as stated | pass |
| Prefabs 20 — two groups of one name inside | `two_leaves_each_keep_their_own_parts`, against a built level | achievable as stated | pass |
| Prefabs 21 — link ids and places of groups inside | `groups_inside_follow_only_their_counterparts`, `separate_inside_an_instance_is_cut_by_extract` | achievable as stated | pass |
| Prefabs 22 — regrouping and renaming inside (MA-4, MA-15) | `each_edit_reads_as_edited_and_nothing_else_does`, `regrouping_the_prefab_makes_its_instances_outdated`, `every_reason_names_ways_out_that_work` | achievable as stated | pass |
| Prefabs 23 — `protect` writes TrenchBroom's form | `protect_writes_and_reads_escaped_keys` | achievable as stated | pass |
| Prefabs 24 — `protect` and `unprotect` on linked copies | `protect_marks_one_copy`, `unprotect_takes_the_shared_value` | achievable as stated | pass |
| Prefabs 25 — a protected facing key turns (MA-14) | `a_protected_mangle_turns_with_its_instance` | achievable as stated | pass |
| Prefabs 26 — `place` with values; `ls` of a prefab | `place_sets_only_protected_keys`, `ls_gives_what_place_takes` | achievable as stated | pass |
| Prefabs 27 — `place`: link, format, stacking, ids | `place_stands_alone_on_its_link`, `every_reason_names_ways_out_that_work`, `link_ids_differ_across_branches` | achievable as stated | pass |
| Prefabs 28 — a door prefab placed twice | `two_placed_doors_each_answer_their_own_switch`, against a built level | achievable as stated | pass |
| Prefabs 29 — a protected value and each kind of reference | `a_protected_value_cuts_no_reference_inside`, one table over every kind | achievable as stated | pass |
| Prefabs 30 — a value that holds back a link | `a_cut_reference_holds_its_link_until_the_named_set`, `a_value_that_cuts_a_reference_holds_back_an_overwrite` | achievable as stated | pass |
| Prefabs 31 — an unlinked instance | `an_unlinked_instance_still_updates` | achievable as stated | pass |
| Prefabs 32 — the steps an edit's warning gives | `the_warnings_steps_give_one_instance_its_own_value`, and the rest of `edited_tests` for the warning | achievable as stated | pass |
| Prefabs 33 — builds, `ls` and `check` with states | `tests/map_prefabs.rs`, against `prl-build`; `check_warns_once_a_link` | achievable as stated | pass |
| Prefabs 34 — prefab verbs in a recipe (MA-12) | `a_recipe_places_and_protects_as_single_runs_do` | achievable as stated | pass |
| Prefabs 35 — lost-write records for a prefab file (MA-13) | `a_save_that_drops_a_prefab_write_is_told` | achievable as stated | pass |
| Surface 1 — no compiler, level-format or engine file | `git diff --name-only` against the merge base, at each phase's gate | achievable as stated | pass at every phase; phase 4 changes nothing outside `crates/tool`, `docs`, `context` and the `AGENTS.md` template |
| Surface 2 — each refusal names a way past that works | `every_blocked_reason_names_a_way_past_that_works`; for prefabs `every_reason_names_ways_out_that_work`, `everything_no_prefab_may_hold_is_named_with_its_way_out`, `every_state_and_prefab_of_no_use_names_ways_out_that_work`, `every_link_and_lock_that_holds_back_an_update_names_its_way_out`, `a_reference_a_rebuild_would_break_names_its_way_out` | achievable as stated | pass |
| Surface 3 — the guide's examples run | `agent_guide_prints_doc_and_its_commands_exit_as_stated`, unmarked lines included | achievable as stated | pass, the prefab lines included |
| Manual 1 — `new`, container verbs, `clone --linked`, placed instances, New Map | owner, TrenchBroom 2026.2 | manual | outstanding |
| Manual 2 — protected `light` across linked copies | owner, before phase 4 | settled otherwise | pass, 2026-12-26: TrenchBroom 2026.2's own map code, run headless, keeps each copy's value in both formats (`trenchbroom-runs/`). The owner took this as the check |
| Manual 3 — prefab edited in TrenchBroom | owner, TrenchBroom 2026.2, after task 25 | manual | outstanding |
| Manual 4 — a fresh agent repeats the trial | fresh agent, after phase 3 | manual | pass: no hand-written map text, `check` clean, 7 writes against about 95 (`research.md` §Second trial). The owner reads what it shows about prefabs |
| Manual 5 — a fresh agent makes prefabs | fresh agent with the bundle, after task 25 | manual | pass: lamp and door placed twice, changed and updated in both maps, no hand-written map text, `check` clean, both compiled without a warning (`research.md` §Third trial). No switch was pressed: headless runs have no such input |

## Tasks

The integrating executor owns shared contracts, Cargo runs across tasks, commits and this file. A worker takes a whole task with the full brief, tests it, and reviews its own diff once before reporting. Tasks run one at a time on the branch: most touch `verbs/edit/`, and the brief's phases build on each other.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| | **Phase 1** | | | |
| 1 | `new`, creating a file through `save`, the format of a faceless map, the game config's order, and `--name=value`. Maps 1–4, 18. | worker | — | done: the planned proofs, plus `first_brush_refuses_a_stated_format_it_does_not_write`, `new_dry_run_reports_and_writes_nothing` and `save/create_tests.rs`. Package: 1,144 passed, 0 failed, 8 ignored; Linux only. |
| 2 | Selection: containers, `members:`, `in:` and `bounds:` beside them, several descriptors, `normal:`; every test, help text and guide row that used the old meaning. Maps 14–17. | worker | 1 | done: the planned proofs, plus `descriptors_that_each_name_one_object_need_no_all`, `an_edit_takes_the_group_by_name_and_its_members_by_members` and `a_push_by_region_and_normal_moves_only_the_faces_that_way`. Package: 1,154 passed, 0 failed, 8 ignored. |
| 3 | Links: the one nesting rule, faces matched by their stated points, the refusal type with today's reasons moved into it, all in edits and `merge-brushes`. Maps 13. | integrating executor | 2 | done: `inner_groups_follow_their_outer_link` and the rest of `linked_inner_tests`, `nesting_tests`, `scope_tests`. Package with task 2: 1,168 passed, 0 failed, 8 ignored. |
| 4 | `group`, `layer`, `put`, `ungroup`. Maps 5, 7–10. | worker | 3 | done: the planned proofs, plus `ungroup_of_a_linked_copy_cuts_its_inner_links`, `one_brush_of_an_entity_brings_it_whole` and the rest of `containers/*_tests`. Package: 1,193 passed, 0 failed, 8 ignored. Expected bytes come from TrenchBroom's serializer source, not from a file it saved. |
| 5 | `clone --linked`, inner link ids, `unlink`, each message that can now name a command, the walk test. Maps 11, 12; Surface 2. | integrating executor | 3 (alongside 4) | done: `clone_linked_tests`, `unlink_tests`, `blocked_tests` over every reason, the two from task 4 included. `ungroup` and `unlink` share one cut (`containers/cut.rs`). Package: with task 6. |
| 6 | The light and mover report, on every edit verb. Maps 6. | integrating executor | 5 | done: `rides_tests`, and `tests/map_carried_lights.rs`, which holds the rule against a level `prl-build` makes. Package with tasks 4 and 5: 1,219 passed, 0 failed, 8 ignored; Linux only. |
| 7 | Phase 1 docs: agent guide, `level_design.md`, changelog, `build_pipeline.md`; the guide test runs unmarked lines. Then preflight and the review loop. Surface 1, 3. | worker, then integrating executor | 6 | done. Preflight passes at `875315f9d`: 142 test binaries, 22,401 passed, 0 failed, 195 ignored; release, crate graph and reducer steps clean. The last review round's eight findings are fixed in `fb87aa5b0`, which the phase 2 gate covers. |
| | **Phase 2** | | | |
| 8 | The brief's first slice: `brush box`, `clip`, then `push` on a piece, chained and compared with single runs. | integrating executor | 7 | done. A verb run alone is a chain of one, its output unchanged. The slice held, so the recipe reader, names, report and judgement followed in the same commit: `edit/apply/tests.rs`, `recipe_tests.rs`; `a_brush_made_cut_and_pushed_writes_what_three_runs_write` is the slice. Package tests 1,267 passed. |
| 9 | Measure the slice's speed over 200 lines on both maps. Stop for the owner if a stress-size recipe takes minutes. Apply 9 in part. | integrating executor | 8 | done. The stop held: 6.5 minutes on the stress fixture. The owner chose shared nodes; now 29 s (§Speed of a recipe). `document/{shared,reread}.rs`, `view/reading.rs`; `a_recipe_over_an_untidy_map_writes_what_its_lines_write_run_singly`, `a_line_after_a_removal_reads_the_map_the_removal_wrote` |
| 10 | The recipe reader, bound names, every verb, the judgement on the finished map, the report, `--json`, one save and one record. Apply 1–8. | integrating executor; the reader to a worker | 9 | done with task 8, in `edit/apply/` and `edit/{chain,names,print,opening}.rs`. |
| 11 | Apply 9 in full, phase 2 docs, preflight and the review loop. Surface 1–3. | worker, then integrating executor | 10 | done (§Phase 2 review). Preflight passes at `0345dd300`: format, clippy, release checks, crate graph, reducers, and the tests of the crates this phase can reach, 1,384 passed. Nothing outside `crates/tool`, `context` and `docs` changed since phase 1's full gate, so the engine crates' tests wait for the gate at task 15. After the fixes `postretro-cli` passes 1,280 tests in 10 binaries, clippy clean. |
| | **Phase 3** | | | |
| 12 | Project definitions: files merged before `resolve`, the last declaration wins, a warning for a file that does not read, every consumer moved off the static. Check 1, 2. | worker | 11 | done, in `map/fgd/{mod,reader,merge,value,definitions}.rs` and `edit/definitions_tests.rs`. One `Definitions` a run, shared by every recipe line and read once. Beyond the rows: `a_project_class_is_carried_into_every_linked_copy`, `a_default_pivot_measures_a_project_classs_box`, `a_point_and_a_brush_class_of_one_name_each_check_their_own`. Package tests 1,296 passed. |
| 13 | `check`: the tool's own rules, severities, folders, exit statuses, `--json`, linked groups in `ls`. Check 3, 5; the `check` clauses of Maps 6 and 13. | worker | 12 | done, in `verbs/check/`, a file a rule family; the rules are one list in `finding.rs`, so a rule with no fixture or no line in the help fails a test. A 69,066-brush map takes 1.9 s without the compiler. |
| 14 | `check` and the compiler: refusal, leaks, warnings once each with a count, which to leave out, descriptors from its words; the dev map list, each entry confirmed. Check 4, 6. | worker | 13 | done, in `verbs/check/compiler.rs`, with the runner `leaks` and `check` share in `verbs/prl_build.rs`. On merge, a class no FGD declares in a turned linked copy stopped counting as a changed copy, in `check` and in the edit verbs' refusal. The 88 dev maps take 65 s. Package tests 1,334 passed. |
| 15 | Phase 3 docs, the `AGENTS.md` template, preflight and the review loop, the full gate. Check 7; Surface 1–3. Then the bundle for the trial. | worker, then integrating executor | 14 | done (§Phase 3 review). The whole-workspace gate passes at `8735dc5e9`: 143 test binaries, 22,508 passed, 0 failed, 196 ignored; format, clippy, release checks, crate graph and reducers clean. The last six nits, fixed after it, touch only `crates/tool` and the guide: `postretro-cli` passes 1,343 tests, clippy clean. `sdk-check` passes at `19cc0099f` and leaves the bundle in `dist/postretro-sdk`. Landing gate, on the merge with `main` at `3277ac689` (`5a62525da`): 151 test binaries, 23,795 passed, 0 failed, 213 ignored; the dev-map check, `sdk-check` and every other preflight check pass. The FGD now declares `_tags` on `billboard_emitter` and `prop_mesh`, which the engine already reads there. |
| | **Phase 4** | | | |
| 16 | References by the compiler's lookup, before and after every edit: the guard, `--with-refs`, `clone`'s warnings, the reports of `put`, `add`, `group` and `ungroup`, and the parity table. Then the 200-line recipe is timed again, since each edit now looks every reference up. Prefabs 1–5. | worker | 15 |  done: `map/references.rs`, `map/scopes.rs`, `verbs/edit/{refs,redirects}.rs`; `refs_scope_tests`, `redirects_tests`, `tests/map_references.rs`. 200 mixed lines on `stress-env-volumes`: 1.7–1.9 s and 64 MB, against 1.3–1.6 s for the build before it on the same recipe and machine; the maps written are equal. |
| 17 | The brief's first slice: the digest, over instances TrenchBroom itself moved, turned to 45° and saved, in both formats. Stop for the owner if it cannot tell them from edited ones. Prefabs 9. | integrating executor | 15 (alongside 16) | done. The stop did not trigger: over the maps of `trenchbroom-runs` in both formats, every instance moved, turned or mirrored reads as current and every edited one as edited, but for a Standard copy turned to 45° more than once, which reads as edited. `map/prefab/{content,projection,facing,digest,same}.rs`, `map/protected.rs`; `instances_trenchbroom_saved_read_as_current`, `each_edit_reads_as_edited_and_nothing_else_does`, `an_edit_shows_in_an_instance_turned_by_45`. |
| 18 | What an instance is: names, frame, states, a lost place, what makes a prefab unusable; `ls`, `check` and its facing-key fix. Reads only. Prefabs 10, 11, 33; 19, 22 and 26 in part. | integrating executor | 17 | done: `prefab::state_tests`, `check::prefabs_tests`, `tests/map_prefabs.rs` |
| 19 | `protect`, `unprotect`, one reader for protected keys, the rule on protected values, and the warning on an edit inside an instance. Then the first review. Prefabs 23, 24; 29, 32 and 34 in part. | worker, then integrating executor | 16, 18 | done: `prefab/{values,rebuilt}.rs`, `verbs/edit/prefab/{protect,edited,values}.rs`; `protect_tests`, `edited_tests`, `values_tests`. Protected values are judged once, on the finished map, as references are. `set name=… --with-refs` on a protected waypoint refuses where the key that names it is not protected: with the prefab's own name back, the rewritten key would reach nothing |
| 20 | The one function that writes an instance, link ids seeded by what the run writes, and `place`, alone and in a recipe. Prefabs 20, 27, 28, 29, 34; 4, 16, 19, 21, 25 and 26 in part. | integrating executor | 19 | done: `verbs/edit/prefab/{instance,place}.rs`, `prefab/reasons.rs`; `place_tests`, `tests/map_placed.rs` |
| 21 | `extract`, both forms; the prefab and the map saved as one run; the script warning; lost-write records. Prefabs 8, 35; 6, 7, 16, 19, 21 and 22 in part. | integrating executor | 20 | done: `verbs/edit/prefab/{extract,twins,saved,contents,pairs,rebuild,taken}.rs`, `verbs/edit/beside.rs`; `extract_tests`. `diff`, and so each report and lost-write record, now shows a change of the protected keys, which it dropped with the rest of `_tb_*`. A prefab saved over keeps its own text for what the edit left alone |
| 22 | `update-prefabs`: the rebuild over many maps, what holds a link back, every way out. Closes the rows above. Prefabs 12–15, 18, 30, 31. | integrating executor | 21 | done: `verbs/edit/prefab/update/`, `prefab/ways.rs` with `ways/{across,stood}.rs`; `update_tests`, `update_held_tests`, `update_ways_tests`. The review of tasks 16 to 21 is folded in; see *Review of the first prefab tasks* |
| 23 | `rename-texture` keeps instances in step. Prefabs 17. | worker | 22 | done: `prefab/renamed.rs`, `rename_texture/in_step.rs`; `rename_texture_prefab_tests`. Prefab files are written before maps, so a run a write stops leaves instances behind their prefab, where `update-prefabs` finishes the rename. The refusal is `Reason::KeepsOldName`; its command runs as printed. |
| 24 | The walk test over every prefab reason, each way out run in order. Surface 2. | worker | 23 |  done: `verbs/edit/prefab/walk_tests/`, each list an exhaustive match, what no prefab may hold among them (`Unfit`). It found eight messages whose commands did not run or did not help, now mended. A recipe now warns of an edit in an instance it placed, as single runs do. |
| 25 | Docs, the `AGENTS.md` template, `build_pipeline.md`, the guide's prefab examples; preflight, the second review, the full gate. Then the bundle for Manual 5. Surface 1, 3. | worker, then integrating executor | 24 | done (§Reviews of the finished phase 4). The whole-workspace gate ran at `c17cae90b`: 22,855 passed, 0 failed; the renderer's tests were killed for memory beside other builds, and pass alone, 2,195 of 2,195. Format, clippy, release checks, crate graph and reducers clean. The last review's fixes touch `crates/tool`, `context` and `docs` alone; after them `postretro-cli` and `xtask` pass 1,702 tests, every other check is clean and `sdk-check` passes. Random real edits: 370 sequences, 27,701 commands, no edit lost. At landing `main` merged in at `477ed9891`, where the whole gate passes: 26,240 tests, 0 failed, the renderer's among them; the dev maps' errors as listed; `sdk-check`. |
