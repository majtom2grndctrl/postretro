# E26--map-cli-existing-projects — plan of record

mode: resumable
status: done, 2027-01-02, but for the owner's rows 54 to 56
read at: 4507caba

The map tool's source is as the brief read it at c561de2f. Only the golden list of `merge-brushes` changed.

Baseline at 4507caba: `cargo test -p postretro-cli --no-fail-fast`, 1,580 passed, 0 failed, 9 ignored, over 14 test binaries.

## Scope of this plan

Four phases, in the brief's order, on one branch, a commit a task. Each phase ends with its guide text, its changelog entry, `/preflight` and `/review-panel`, so the next builds on reviewed code.

**Landing:** one pull request for all four phases (owner, 2027-01-01). Work is produced fast enough that splitting it to unblock the game project gains nothing.

**Planned stop.** Task 1 is the brief's first slice. If the digest cannot tell an exact turn back apart from an edit, work stops there for the owner.

## Corrections

No Decision premise is false. The reproductions behind phases 1 and 2 were run again and gave what `research.md` records, and so were the git runs behind phase 4, on git 2.43 (a merge, a fresh clone, both kinds of rebase, a cherry-pick, a revert, a stash, an autostash, a squash, a file both sides add, two common versions, `-X theirs`, `--unresolve`). Path claims that differ:

- "`turns_onto` accepts only whole degrees off a shift" → so does `facing::before`, which the digest asks. An exact 177.3 turns back to 87.3, and it offers 86, 87 and 88. Both need the exact angle.
- "`Compared` holds the prefab's present content, which gives it one more" → `digest::matches_version` never sees a prefab. The present facings go in as one more way to read the whole instance, not as one more choice an entity: choices multiply, and the digest stops at 1,024. `version()` of a prefab stays as it is, or every instance in every project would read as edited.
- "`Version::read` gives `None` for another method's version too" → so `InstanceName` cannot tell `@1` from the tool's form under another letter, which the Decisions part. It gains a third case.
- "`Pairs::unsure` marks the doubtful ones" → only pairs whose labels differ. Two doors without labels, told apart by nothing, pair by order unmarked. It widens.
- "`update/attempt.rs` asks for `Keeps::Protected`" → true, and a link held back by a doubt under `--overwrite` has no path today: what holds back is the state. The doubt becomes a reason `attempt` returns.
- "`lost_write::forget` already drops a record" → in silence. `lost` answers alike for no record and for nothing lost. `accept` needs the two apart.
- "The reference guard already judges a map before against a map after" → only within one edit. It matches entities by node ids of one parse, and starts from what an edit lost. Merge compares what each reference reaches, by `References`, on its own side and in the result. So with `carried_lights`.
- "`query::diff::pair` gives a merge the pairings of what is in no group" → it pairs containers first and loose objects after, by them. It splits, to take containers a caller has paired. `diff` keeps its order and its pins.
- "leave the offsets of such a face unwrapped" → a missing size is 1 today, so the carry needs a case for none. An instance carried so reads as edited until the file is back (`same.rs`, `slid`). Row 43 is judged with the file back.
- Not in the brief: 0.5.0 gives up on the version of a prefab with four or more entities of a whole `angle`, or of no facing key, and names its instances `@a00000000`, which read as edited after any change. The rounding work of task 2 would have added fractional ones to that, so the digest now tries only the forms an `angle` can have. Every version 0.5.0 could tell stays the same (`facing_tests` pins seven against its binary). `update-prefabs` renames an instance that is still current; the changelog says to run it first.
- `map::merge` is `merge-brushes`. It is renamed first, so that the verb `merge` can have the name.
- No helper gives the space a locked region gains. `exact::Solid::split` can.
- `check`'s `shared-id` tells the author to fix the ids in the map's text. It changes to name `merge`, as row 27 asks.
- "`git rebase --apply` merges a map as text" → it does where its patch applies, and stops over the map where it does not. The guide says so.
- "a linked group the other side copied is refused" (row 49) → so is what one side groups and links where the other changed it, since the copies would part in the same way.
- A door that one side mirrored read as one shifted: TrenchBroom and this tool write a mirrored face's three points the other way round. Merge reads both orders.
- The proofs planned for `tests/map_merge_git.rs` are unit tests in `verbs/merge/tests/`, over real git with its configuration isolated. They reach the same entry as the binary and need no second build.

## Delegated answers

The brief's two open questions:

- **Where merged additions stand, and a new layer's sort index.** After the last thing their container holds in `ours`, as `put` and `add --into` leave them, in the order `theirs` has them. New layers take the indexes after the highest in `ours`, in that order too. An agent then finds a merge's work where it finds an edit's.
- **How a whole move is told from edits to each member.** First by `_tb_transformation`: the motion from the base's to the side's, where it carries the members. Without a true one, by the one motion that carries every member the side still holds. A member left at its old place, two motions that fit, or none is a doubt: a conflict where the other side changed anything in that group, and edits to members where it did not.

Gaps in the brief, each settled inside a Decision's meaning:

- **Row 34 beside row 24.** Row 24 writes two lights of unlike brightness at one spot with a warning; row 34 refuses a file both sides added where one key has two values. With an empty base, `ours` and `theirs` pair with each other by the same rules, and a pair that differs conflicts. The brief allows an empty base to refuse more. With a base, row 24 holds.
- **Row 50 beside row 33.** "Byte for byte" is as git compares: line ends apart where git converts them. The three-file form compares and writes bytes.
- **`place` of a name no map holds** has nothing to adopt. Its message names git, then `extract --name`, which makes the file from a group.
- **`extract --adopt` takes the places `extract` takes.** Off the quarter turns, scaled, inside another instance, or with its place lost, it refuses, and names an instance of that name that will do where one stands.
- **A `not:` term reads a name as its plain form does.** `not:key:<key>=<value>` refuses for a key no object holds; for a value none holds it writes and says that it dropped nothing, as a wildcard does, since a value is no name. A name that exists and holds nothing, such as an emptied group, writes too. A scoped term, `not:group#3/class:light`, is a filter, and refuses where the scope names nothing.
- **The note on a facing** (row 7) is for one the tool rounded, off the quarter turns. It says what parts it: a change to that facing in the prefab.
- **The guide's script is Python**, standard library alone, like `tools/`. The guide test runs it with `python3` or `python`, whichever answers `--version`, and fails with that said where neither does. A test that skips reads as one that passed.
- **Whole moves, refined.** A side may move a group or a door and edit parts of it too, and no key says so in a generator's file. So the parts name the motions that may have moved it, and each is weighed by how few edits it leaves to explain. The points that the face lines state settle what two explain alike. They tell a turned floor from one that stands, and a room stands where each of its brushes kept its place and most of its lines. It is a doubt where two still explain it alike: a floor of squares whose lines read the same turned and mirrored, or like parts moved by their own spacing with nothing unlike among them. So is a room none of whose brushes kept a line, where a motion explains it as well as standing still does, and one most of whose lines went along with a motion that one part of it did not take. One part that stands, or slid, never outweighs the lines of the rest: it makes a doubt. Lamps alone never say that the room around them moved. A group that states equal placements, or holds one thing alone, and moved all the same is a doubt.
- **The placement of a new instance is no motion.** `extract` gives a group a `_tb_transformation` that says where its pivot is. So where a group took a prefab's name, what it holds tells its motion. Such a group that holds nothing any more is a doubt, and so is one that kept only a group in it that moved. Where most of its pieces then moved together too, both motions read as one: the file holds no trace of the first.
- **Every other placement is taken at its word, but for one that is gone.** A group back where it was made states none. Neither does one taken apart and grouped anew, wherever it stands. So a lost placement counts only where it takes something the group holds to where the side has it.
- **An instance's placement comes with its version.** It says where that version's pivot is. So it is taken from the side whose version is, and goes along with what moved.
- **A copy does not pass for the group it was made beside.** Where a side has a group under another id, its placement says that it moved, and nothing it holds went so, that is a doubt. Where most of what a group held stands where it stood, loose or in a group of another name, the group was taken apart there, and one of its name under a new id is a copy. An id may be given anew, so a group elsewhere under the old id and name is another one too where most of its brushes have none as large and none with the same textures there.
- **The rotation a Valve face states draws nothing.** A locked move there and back turns it, and `extract` writes it anew. Merge passes it over by the rule `diff` has; any other number is an edit.
- **A door that moved and took another name or label** is another door, so the other side's edit of the old one refuses. A new door built there gives the same file.
- **A door that moved and lost half its parts** is a doubt. The file does not tell whether the part that stayed the same went with the door or moved by itself.
- **A door turned or mirrored about its middle, with every brush of it reworked,** is a doubt: it fills the space it filled, and no line tells the turn.
- **A thing both sides took out, with several common versions,** was replaced only where it stood in each of them. Against a version that lacks it, no side took it out.
- **Groups in groups.** A group is told by the parts it holds itself, and by those of the groups in it only where its own say nothing. A group in one that moved is read as what it did besides. Where the placement of an inner group says that it moved, and the outer one's says nothing, the outer one stands. Where its own things went and the groups in it stayed, that is a doubt.
- **A lamp that is gone, and one like it elsewhere in another group or layer,** may be one lamp moved or two. It is the same where a name or label says so, where it stands within 128 units or in the room it was in, and where one motion took most of its group, or of what came into the other, along with it. Else it is a doubt, and refuses where the other side changed it.
- **Of several lamps alike in a room that moved and left its group,** the motion of the room tells which is which. Lamps that lie loose in one layer before and after have no room: where one stands as it stood, it is that one.
- **Of several rooms alike,** what stands as it stood is settled first, whatever holds it now. Of those that left their groups and went, one is told from the next where several went by one motion, or where it turned or stepped up to 32 units in place. Else either may be either, and that is a doubt. So is one that left its group and went, where the side also cloned one like it.
- **An offset on a texture with no file is what the author stated,** and two whole texels apart are two edits. A side that moved the brush may have wrapped an offset of at most one, and that is no edit.
- **An instance under a new id elsewhere is another one,** where some group of the map shows that the ids were kept. All instances of a prefab look alike, and the one that is gone is gone.
- **A linked copy beside the group it was made of, turned since,** is a doubt: the ids name one, what they hold the other, and the link is the same.
- **A link made a prefab, and a new copy of it,** refuses. The copy would stand under its old name, where no update reaches it.
- **What a doubt refuses.** Only what hangs on a place. Another colour of the one lamp of its class in the group merges. Of several lamps nothing says which is which, so there it is a doubt too.
- **Groups of one name, counted anew.** A generator that adds one shifts the ids of the rest, so an id alone names another group. Groups of one name pair by id where the side has those ids the base had, all of them and no other, and every pair found before kept its own. But for those two, the one group of its name in both files is one group under any id. A group that holds just what it held, as no other does, pairs under its own id wherever it stands. Where the ids are not all there, one that still fills its old space pairs by that. What is left is a doubt, and so is a name whose ids say one thing and what stands in the groups another.
- **Three more refusals, each over what has no one answer.** Each side put one group into the other. Each side made the same copy of a group, and one linked it. The versions are in two map formats, Valve and Standard, which no file holds both of.
- **`--prefer` and a thing that may have moved.** It takes one side of each object in a conflict. Where the other side took that object out and added one of its kind elsewhere, both stand, and the merge warns of the pair, as row 24 does for a crate both sides removed.
- **`merge <map>` refuses two more cases** that row 35 does not name: a file that still holds git's conflict marks, and one that is gone from the disk. Each message names the `git checkout --ours` that brings the map back.
- **A second `merge <map>` where the file equals `theirs` byte for byte** refuses and names the `git add`: it cannot tell a settled map from one that was checked out over.
- **A group's link counts as in its region.** `unlink` refuses there, so a merge that takes a group off its link in a region the other side newly locked refuses too.
- **A locked region refuses under `--prefer` too.** `--force-lock` alone writes there, and flags each object.
- **A common version without the map** counts as an empty base, so such a merge may refuse more than it must. Row 34 allows it.
- **Asking git whether a map is stopped costs one `git ls-files -u` a repository a run**, not one a map, and any failure of git is silence.

## Review of phase 4

The first round was seven readers, a lens each. Every later one was one fresh reader with the brief, the code and a binary, and then also the scripts of those before. Each fix has a test. After each round the random pairs ran again, and a set of earlier cases was compared with the binary before.

| Round | Found | Done |
|---|---|---|
| 1 | Guesses where a merge cannot know, an overflow over groups put into each other, mixed versions of an instance under `--prefer`, warnings and git steps: commit 15f64ffa lists them | fixed |
| 2 | 7 findings | fixed |
| 3 | 6 findings | fixed |
| 4 | 5 silent wrong merges, 2 needless refusals, 2 minor | fixed |
| 5 | 5 silent wrong merges, 3 needless refusals | fixed |
| 6 | 2 silent wrong merges, 1 untrue refusal, 2 minor | fixed |
| 7 | 5 silent wrong merges, 4 of them from round 6's fix; 3 needless refusals | fixed, and that fix replaced |
| 8 | 1 silent wrong merge, 2 needless refusals, 2 untrue messages | fixed |
| My own, after 8 | Random pairs in which one side also makes the group a prefab, or loses its placement: 3 silent wrong merges | fixed |
| 9 | 3 silent wrong merges, 1 in the guide's steps, 1 untrue warning | fixed, but for the warning: under the base the guide's table gives for a map put back, a thing that `theirs` never had reads as removed by both |
| 10 | 3 silent wrong merges, none of them new; 5 needless refusals or doubled things, most where a branch goes on after its squash | fixed, but for a copy made in a file that lost every placement, which `check` reports. The guide says to merge the main branch in right after a squash |
| 11 | 1 silent wrong merge, 2 needless refusals and 1 untrue warning, all from round 10's fix, and 1 minor refusal | fixed, and that fix narrowed, but for the minor one: where a suite's own floor and only own lamp moved and the rooms in it stayed, another colour of that lamp refuses |
| 12 | 3 silent wrong merges: an unnamed door or trigger, and a lamp of a room taken out whole, passed for one like it in a new room; and unlike offsets on a texture with no file read as one | fixed |
| 13 | 3 faults older than round 10: what both sides added stood twice where one also took out its like, as in a merge run again; of several lamps or doors alike in a room that turned and left its group, the edit reached another; a room that shared a floor with one taken out passed for it. 1 needless refusal from round 12 and 1 older | fixed, by pairing what one motion took from one container to another (`regrouped`, `motion/along`). Left: a clone put exactly where its turned original stood |
| 14 | 2 faults of round 13's fix: of two rooms alike, one ungrouped and the other cloned, the edit of one reached the other; and minutes for a map where many rooms were regrouped and moved. 3 older ones: a door that both added doubled; a lamp both added doubled where each took out another; the edit of a room cloned and then grouped anew where it stood reached the clone | fixed, and the matching rewritten: what stands first, then all rooms against each other. About 3,800 random merges of rooms alike then gave no new fault. Left, and it refuses: both sides took a lamp out of one room and put it into another, and one then moved that room |
| 15 | 2 needless refusals of round 14's fix: rooms unlike each other, out of one layer and each moved its own way, and more than eight of them. 1 older silent wrong merge: a clone took the id of a group that was gone, and what the other side added to that one went into the clone | fixed. Random merges of rooms alike, of rooms unlike, and in both map formats then gave no new fault, but for refusals where several rooms alike were taken apart at once |

Left over from the random runs, and older than round 13: both sides added the same lamp, then one nudged another lamp like it, which the other took out. The lamp taken out stays.

Since round 4 nearly all of them turn on telling a whole move from edits, on maps whose groups state no place, or a place by another pivot.

## Shared contracts

The integrating executor owns these. Each is settled by the first task that needs it.

- `edit::facing::turned`: exact on a quarter turn or mirror, TrenchBroom's rounding off it. Every reader takes both spellings before a writer changes. Tasks 1 and 2.
- The kind of a version: the tool's, the tool's under another letter, or a project's own. `check`, `ls`, `update-prefabs` and merge read it. Task 4.
- One reading of an instance in parts (place, version, protected values, body) that adoption and merge share. Tasks 4 and 15.
- One git runner, out of `query::changes`, with its cleared environment. Task 10.
- `map/three_way/`: reads three documents and gives a result and its findings. It knows no git and no file. `verbs/merge/` has the two forms, the report and the save. A file a concern: `pair`, `motion`, `keys`, `replaced`, `instance`, `locks`, `reaches`, `report`. Task 11.
- The result is an edited copy of `ours`, so untouched nodes keep their bytes and `Transaction` verifies it, with a map from nodes of `theirs`. Task 11.
- The random harness is written with the core, not last, and each later task widens what it runs. Tasks 11 to 17.

Speed: pairing and the pile-up test go through the index and its boxes, never all pairs. Task 17 measures a merge of the 69,066-brush fixture and reports the figure.

## AC-to-proof

Rows are numbered in the brief's order. Paths are under `crates/tool/src/map/`; `tests/` is `crates/tool/tests/`.

| AC | Proof | Result |
|---|---|---|
| 1 Exact turns through `place`, `rotate`, `mirror` | `verbs/edit/fraction_tests::quarter_turns_and_mirrors_keep_a_facings_fraction`; `verbs/edit/prefab/update_tests` | pass |
| 2 Rounded facing: current, outdated, edited | `prefab/facing_tests`; `update_tests::an_update_gives_a_rounded_facing_its_fraction_back` | pass |
| 3 No `angle` on a waypoint | `fraction_tests::a_waypoint_in_an_instance_gains_no_angle` and the three beside it | pass |
| 4 `set` into a turned linked copy | `fraction_tests::set_gives_a_turned_copy…` | pass |
| 5 `extract --overwrite` of a re-aimed instance | `fraction_tests::extract_overwrite_turns_a_fraction_back` | pass |
| 6 Exact axes from `face set` | `verbs/edit/face/quarter_tests` | pass |
| 7 The note names a facing | `verbs/edit/prefab/update_ways_tests` | pass |
| 8 Adoption keeps every name | `verbs/edit/prefab/adopt_tests::a_projects_own_instances_update_with_every_name_kept` | pass |
| 9 Two waypoints of one door | `adopt_tests`, in the two tests of row 8 and `a_waypoint_with_no_next_goes_on_without_one` | pass |
| 10 Beside a changed prefab | `adopt_tests::beside_a_prefab_that_changed_they_are_edited` | pass |
| 11 Two looks under one number | `adopt_tests::another_look_under_one_number_stays_as_it_is` | pass |
| 12 Doors in doubt | `adopt_tests::doors_nothing_tells_apart_are_left_until_a_label_does` | pass |
| 13 The tool's own instances (regressions) | `adopt_tests::what_this_tool_made_keeps_its_own_rules`; `update_tests` | pass |
| 14 A missing file: git, then `--adopt` | `adopt_tests::each_command_over_a_missing_file_names_git_then_an_adopt_that_works` | pass |
| 15 What `--adopt` refuses | `adopt_tests::what_adopt_refuses_writes_nothing` | pass |
| 16 `not:` | `select/not_tests`; `verbs/edit/not_tests` | pass |
| 17 `accept` | `verbs/accept_tests` | pass |
| 18 Both sides add groups | `three_way/tests/{group,link}_tests`; `verbs/merge/tests/files` | pass |
| 19 One side renumbers | `three_way/tests/{group,link}_tests` | pass |
| 20 A row of linked copies moved | `link_tests::a_row_moved_along…`, `…_and_renumbered…`, `one_copy_moved_alone…` | pass |
| 21 A copy off its link; a link renamed | `link_tests::a_copy_off_its_link…`, `a_link_under_another_id…` | pass |
| 22 A `_tb_id` given to another group | `group_tests::an_id_given_to_another_group…` | pass |
| 23 Added alike, kept once | `group_tests::what_both_add_alike…`; `instance_tests` | pass |
| 24 Additions that overlap | `three_way/tests/replaced_tests`; `verbs/merge/tests/told` | pass |
| 25 One region paved twice | `replaced_tests::a_floor_paved_twice…`; `group_tests` | pass |
| 26 One loose thing replaced two ways | `three_way/tests/replaced_tests` | pass |
| 27 Shared ids, empty inputs, `check` | `verbs/merge/tests/files`; `verbs/check/tests` | pass |
| 28 References and rides | `three_way/tests/reach_tests`; `verbs/merge/tests/told` | pass |
| 29 Every way git stops | `verbs/merge/tests/git::every_way_git_stops_over_a_group_from_each_side_ends_in_both`; `git/tests/stops` | pass |
| 30 Settle in the map, `--prefer` | `verbs/merge/tests/git::a_conflict_settled_in_the_map…`, `a_file_changed_since_git_stopped…` | pass |
| 31 Each command says git is stopped | `git/tests/notice`; `tests/map_git_notice.rs` | pass |
| 32 A rebase of two commits | `verbs/merge/tests/git::a_rebase_of_two_commits…`, `a_cherry_pick_of_a_later_commit…`; `git/tests/common` | pass |
| 33 `core.autocrlf` | `verbs/merge/tests/git::lines_ending_in_crlf_on_disk_alone…` | pass |
| 34 Both sides add one file | `verbs/merge/tests/git::two_branches_that_each_add_the_file…` | pass, read as *Delegated answers* says |
| 35 What `merge <map>` refuses | `git/tests/refusals`; `verbs/merge/tests/git` | pass |
| 36 Branches that merged each other | `verbs/merge/tests/git::an_undo_of_what_two_branches_merged…` and the four beside it | pass |
| 37 Two branches change one prefab | `verbs/merge/tests/projects::a_prefab_that_two_branches_add_to…` | pass |
| 38 The record of the last write | `verbs/merge/tests/{writes,git}` | pass |
| 39 An instance updated here, moved there | `three_way/tests/instance_tests`; `verbs/merge/tests/projects` | pass |
| 40 A prefab's texture renamed | `projects::an_instance_whose_texture_has_no_file…`; `instance_tests` | pass |
| 41 Each side on another version | `instance_tests::two_versions_merge_as_the_one_ours_has`; `projects` | pass |
| 42 An instance edited by hand | `instance_tests::an_instance_edited_by_hand_survives_alone_and_refuses_beside_another_change` | pass |
| 43 A group or door moved, and added to | `three_way/tests/{motion,turned,instance}_tests` | pass |
| 44 Locks | `three_way/tests/lock_tests`; `verbs/merge/tests/writes` | pass |
| 45 Keys of one door | `three_way/tests/loose_tests`; `verbs/merge/tests/files` | pass |
| 46 Changed here, removed there | `three_way/tests/loose_tests` | pass |
| 47 A value its new version has no place for | `instance_tests::a_value_the_version_taken_has_no_place_for_refuses` | pass |
| 48 Random pairs of runs | `three_way/tests/random` | pass: 180 pairs in each run, and the long runs of task 17. A merge may hold a thing twice where both sides added it alike and one then moved it: at most 1 in 50 |
| 49 A copy of a linked group's old content | `link_tests::a_copy_of_the_old_content_refuses` | pass |
| 50 Equal inputs, kept bytes, swapped sides | `verbs/merge/tests/files`; `loose_tests`; `three_way/tests/random` | pass |
| 51 The paving recipe run twice | `verbs/guide_tests/paving` | pass |
| 52 When the guide's script stops | `verbs/guide_tests/paving`, which runs the script from the guide's text | pass |
| 53 The surface's lines run as written | `verbs/guide_tests/surface`; `tests/map_agent_surface.rs` | pass |
| 54 Reader: guide and changelog | owner | outstanding |
| 55 Owner: TrenchBroom 2026.2 | owner, in TrenchBroom 2026.2, on three maps the build leaves ready | outstanding |
| 56 The game project's trial | owner, in that project | outstanding |
| 57 A fresh agent paves a room | a fresh agent with the bundle alone | pass: it paved a room and resized it from the guide alone |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| | **Phase 1: turns and texture axes** | | | |
| 1 | The brief's first slice: the fractional facing through `place`, a prefab change and `update-prefabs`. Part of row 1 | integrating executor | — | done: `update_tests::an_instance_placed_on_a_quarter_turn_keeps_a_facings_fraction_through_an_update`, `facing_tests`. An exact turn back is told from an edit, so no stop |
| 2 | Facings everywhere else: a rounded one reads by the prefab's own, both spellings of a missing key, no key where the class declares none, no `-0`. Rows 1 to 5 | integrating executor | 1 | done: `verbs/edit/fraction_tests` (rows 1, 3, 4, 5), `prefab/facing_tests` and `update_tests` (row 2). An instance TrenchBroom turned eight times about three axes now keeps updating too |
| 3 | `face set` by multiples of 90, and the note that names what differs. Rows 6 and 7. Guide and changelog; preflight and review of phase 1 | integrating executor | 2 | done: `verbs/edit/face/quarter_tests`, `update_ways_tests::a_rebuild_off_the_quarter_turns_names_the_facing_it_rounds`. Review of phase 1, one reader with the brief and the diff: one regression (many plain facings lost their version) and five smaller findings, all fixed |
| | **Phase 2: adoption** | | | |
| 4 | The kind of a version, and the wider test for outdated. Rows 10, 11 and 13 | integrating executor | 3 | done: `adopt_tests` (`beside_a_prefab_that_changed_they_are_edited`, `another_look_under_one_number_stays_as_it_is`, `what_this_tool_made_keeps_its_own_rules`) |
| 5 | `update-prefabs`: finding an entity by place or keys, values kept, a doubt that leaves the link alone, each dropped value named. Rows 8 to 13 | integrating executor | 4 | done: `adopt_tests` (rows 8 to 13, but for `--adopt` itself), `walk_tests` over the new reason, `values_an_update_dropped_are_named` |
| 6 | `extract --adopt`, and the messages over a missing file. Rows 8, 14 and 15. Guide and changelog; preflight and review of phase 2 | worker; executor integrates | 5 | done: `adopt_tests` (`a_project_adopts_its_own_instances_with_every_name_kept`, `each_command_over_a_missing_file_names_git_then_an_adopt_that_works`, `an_adopt_says_how_far_the_pivot_lies`, `what_adopt_refuses_writes_nothing`), `walk_tests`, `guide_tests::prefabs::the_guides_own_gates_are_adopted_with_their_names` |
| | **Phase 3: selection, accepted writes, paving** | | | |
| 7 | `not:`. Row 16 | worker | 6 | done: `select/not_tests`, `verbs/edit/not_tests` |
| 8 | `accept`. Row 17 | worker, beside 7 | 6 | done: `verbs/accept_tests` |
| 9 | The paving guide, its script and its tests. Rows 51 to 53 and 57. Changelog; preflight and review of phase 3 | worker; executor integrates | 7, 8 | done: `verbs/guide_tests/paving.rs`, which runs the script from the guide's text. Left for task 18: the surface lines that name `merge`, an adopt and a folder (row 53), and the fresh agent (row 57), who then gets the finished guide. Review of phase 2, one reader: seven findings and smaller ones; of phase 3, one reader: five and smaller ones; all fixed |
| | **Phase 4: merge** | | | |
| 10 | Splits, behaviour kept: `map::merge` renamed, the git runner, `diff`'s pairing, `GroupIds` off `Session`, a carry with no texture size | integrating executor | 9 | done: `map::merge_brushes`; `git::runner`; `diff` pairs by containers its caller gives; the carry leaves offsets unwrapped where a texture has no file. Behaviour kept: the pins of `diff`, `changes` and `merge-brushes` stand |
| 11 | The core, over three files: loose objects, keys, layers, groups by content and place, ids, `--prefer`, the report, the save and its record; and the random harness. Rows 18, 19, 22, 23, 27, 34, 38, 45, 46, 48 and 50 | integrating executor | 10 | done: `three_way/` (`pair`, `subject`, `plan`, `keys`, `realize`, `report`), `verbs/merge/`; `three_way/tests/{group,loose}_tests`, `verbs/merge/tests/{files,writes}`, `three_way/tests/random/` |
| 12 | Linked copies and whole moves. Rows 20, 21, 43 and 49 | integrating executor | 11 | done: `three_way/{motion,carry,copies}`; `three_way/tests/{link,motion}_tests` |
| 13 | One thing replaced two ways, and pile-ups. Rows 24 to 26 | integrating executor | 12 | done: `three_way/{replaced,piles,things}`; `three_way/tests/replaced_tests`, `verbs/merge/tests/told` |
| 14 | Locks, references and rides. Rows 28 and 44 | integrating executor | 13 | done: `three_way/{locks,reaches}`; `three_way/tests/{lock,reach}_tests` |
| 15 | An instance as one unit. Rows 39 to 42 and 47 | integrating executor | 13 | done: `three_way/instance`; `three_way/tests/instance_tests`, `verbs/merge/tests/projects` |
| 16 | `merge <map>` over a git stop, several common versions, and the notice in each command. Rows 29 to 37 | worker; executor integrates | 14, 15 | done: `git/` and its tests, `verbs/merge/versions`; `verbs/merge/tests/{git,projects}`. Limits: a shallow clone may list fewer common versions; a rename is told as git tells it; run on Linux with git 2.43 alone |
| 17 | The harness at full width, and the stress figure. Rows 48 and 50 | integrating executor | 16 | done: `three_way/tests/random`, 180 pairs in each test run; by hand about 9,500 more. Four failed on what the harness holds against a merge, none on the merge: what counts as listed (seeds 61212 and 61604), a light put into a group that the same run then removed, which the file shows as removed alone (80035), and a removal that reached two linked copies, of which the preferred side brings back one (80625). One more failed on the merge: an unlink in a region the other side newly locked (120804), since refused. Speed on the 69,066-brush fixture, release build at fe509a3e, nothing running beside it: 28.2 s with 1,000 lights changed by each side, 31.9 s with one side renumbered too; one `set` there took 4.6 s |
| 18 | The guide's part on merging, help, changelog, and the maps for row 55. Preflight and review of phase 4 | integrating executor | 17 | done: the guide, the help and the changelog, held by `verbs/guide_tests`. Three maps and two prefabs for row 55, made by the tool's own commands and handed to the owner, not committed. Review of phase 4 as above. Preflight at fe509a3e as below |

## Verification

The gate at fe509a3e, in the cloud container, on Linux:

- `cargo fmt`, clippy with warnings denied, the crate graph, both Python suites: pass.
- Workspace tests without the renderer: 24,786 passed, 0 failed.
- Renderer tests, one thread: 2,419 passed, 0 failed, 38 ignored.
- Release checks, plain and with `dev-tools,observability,observe-live,capture`: pass.

After ten commits of `main` were merged in (a34a0d73), which change movement, mesh drawing and prefab tests: format, clippy and the crate graph pass, and so do all tests of the tool, `postretro-physics` and `postretro-render-cpu` (4,114 passed, 0 failed). The rest of the workspace was not run again.

Not run: `xtask sdk-check`, anything on Windows or macOS, git other than 2.43, and the maps in TrenchBroom.
