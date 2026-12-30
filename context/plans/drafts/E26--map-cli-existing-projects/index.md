# E26--map-cli-existing-projects

Brief · resumable · Epic 26 · reads: `context/lib/build_pipeline.md` §Map editing, §Read surface, §Edit verbs, §Checks and prefabs · `context/research/map-editor-cli.md` §5, §8 · read at c561de2f

**Sequence:** ninth stride of Epic 26, after `done/E26--map-cli-authoring`. Phases, in order: turns and texture axes; adoption; selection and accepted writes; merge. Each lands alone, with its part of the guide and the changelog.

## Problem

A game project tried the 0.5.0 map tool on its own maps, up to 242 prefab instances and 3,300 brushes, and reported where it lost or stranded work. The defects reproduce on small maps (`research.md` §Reproductions). Earlier strides proved the tool on maps it made itself, so nothing tested what a project already has: instances its own code built, facings between whole degrees, and branches. An update keeps an instance's own values only where labels match, and that project's instances hold no label, so adopting them resets door names to the prefab's. No verb makes a prefab's first file from instances that already carry its name. A quarter turn rounds a facing to a whole degree, so the instance reads as edited once its prefab changes, and updates pass it by. Two branches that each add a group conflict in git, or merge cleanly into two groups with one id, whose members the compiler then attaches to neither. When this is done, a project brings its existing prefabs under the tool, one look to a name, with every value kept, turned instances keep updating, a bulk edit can leave instances out, and an agent merges two branches of a map without hand-written map text.

## Decisions

**Turns and texture axes**
- **A quarter turn or a mirror the tool makes keeps a facing's fraction.** This holds for `rotate`, `mirror`, `place`, `update-prefabs` and an edit carried into a linked copy on a quarter turn. It diverges from TrenchBroom, which rounds to whole degrees (owner, 2026-12-30), and from the rule `edit::facing::turned` ports. It is an exception to `build_pipeline.md` §Map editing, by which the tool writes what TrenchBroom recomputes. Matching the editor here loses the author's value. Off the quarter turns the tool still rounds as TrenchBroom does.
- **The state test reads a rounded facing by the prefab's own.** TrenchBroom still rounds the facings it turns, and its sync of linked copies rounds the tool's exact ones, so maps hold both. Where a turn would round a facing the prefab holds now to the one the instance holds, the two count as one, in the current and the outdated test alike. An instance reads as edited over its rounding only where the prefab change altered that same facing.
- **A turn adds a facing key only to an entity whose class declares one.** A `kinematic_waypoint` gets no `angle`. One TrenchBroom added stays, and is no edit and no difference between linked copies.
- **The tool writes no `-0`** in a facing.
- **`face set` turns a Valve 220 face's axes exactly where the rotation changes by a multiple of 90.** It diverges from TrenchBroom's arithmetic, which `uv::parallel::set_rotation` ports. The noise parts surfaces that are equal, and `merge-brushes` joins only equal ones. Any other angle keeps TrenchBroom's result.
- **The note that a rebuilt instance may read as edited names what differs,** a facing or a texture alignment. It speaks of Standard maps only in one.

**Adoption**
- **An update finds an entity that has no label by its class and place inside the prefab,** then by its keys, as the rebuild already pairs entities. One that has a label is found by that alone, as now. In the game project class and place settle every entity (`research.md` §Field evidence).
- **An instance whose version the tool did not write keeps its value for every key the prefab protects,** marked on the instance or not, and goes on lacking one it lacks. `@2` and a missing version are such; the tool's form under another method letter is not. Under a version the tool wrote, a newly protected key still takes the prefab's value, by the authoring brief: there the instance held the old prefab's, here its own.
- **Such an instance reads as outdated, and updates without `--overwrite`, where nothing but missing labels, missing protection marks and values the prefab protects sets it apart.** This widens Outdated in `build_pipeline.md` §Checks and prefabs, and amends the authoring brief's row that a name with no version otherwise reads as edited. Under a version the tool wrote, a missing label or mark is an author's edit, which no update undoes unasked. A foreign version says only who wrote the instance: two with one number may differ.
- **An instance with another look stays as it is, as edited.** The reason names the textures it holds and the prefab does not, and says that `--overwrite` gives it the prefab's. A project may keep one name for several looks, one to a map.
- **The report names every value an update drops.** Today it is silent on one whose key the instance does not mark.
- **Where two entities without labels cannot be told apart and their values differ, the link is left alone,** `--overwrite` alike. The reason lists each such entity and value, and the `set … label=` that settles it. No flag drops the values: a label is one command, and a lost door name shows only when a level script fails.
- **`extract --adopt` writes the missing prefab file from one instance,** under the name the instance carries and in the frame it already stands in, so no other instance shifts. It takes neither `--name` nor `--pivot`. It refuses where the file exists, and, as `extract` does now, while an entity with a protected key has no label. The report says where the pivot lies from the thing, which in a group TrenchBroom made can be far. It renames the instance and its linked copies to the new version and touches no other map; it names the `update-prefabs` that adopts the rest.
- **`extract --name` and `place` name `--adopt`** where they refuse for a missing file, after git.

**Selection and accepted writes**
- **`not:<filter>` drops what the filter matches.** It takes every filter term, not a descriptor. `members:prefab:*` already selects what instances hold, so negation alone covers the report's case and others. An object still goes with a selected group that holds it. A selection of `not:` terms alone is malformed: a stray one would take the whole map.
- **`accept <map>…` drops the lost-write record of each map or prefab file,** after printing what it held lost. It changes no map. It amends the entity-edits rule that only a write ends the warning. A read never drops a record by itself, since the reader may not be who made the change.

**Merge**
- **`merge <base> <ours> <theirs> -o <out>` merges two versions of a map by what they hold,** not by line (owner, 2026-12-30: in this brief). It takes what one side alone changed. Keys of one entity merge key by key; a brush merges whole.
- **Each side pairs with the base, and an equal `_tb_id` alone proves nothing.** A group pairs with the one of its name that holds the same in the same place; then by link id, copies on one link by place before id; then by id and name together. A generator that adds one object mid-file renumbers what follows, so by id an edit to one group would land in another. A change of id alone is no change. All else pairs as in `diff`.
- **A prefab instance whose content matches the version in its name merges as one unit.** Its place, its version and each protected value merge apart; its body comes whole from the side whose version is taken and is carried to the merged place. Where both sides moved to different versions, `ours` gives the body and the report names `update-prefabs`. Taken as loose objects, an instance one side updates and the other moves would leave a new brush behind.
- **An instance whose content does not match is taken whole from the one side that changed it.** Where both did, and not alike, that is a conflict.
- **A group or brush entity one side moved, turned or mirrored whole, while the other changed what it holds, is a conflict.** The parts the other side added have no place the tool can know.
- **What `theirs` adds takes a new `_tb_id` or link id where `ours` holds that id for something else,** its members, nested groups and linked copies with it. Ids in `ours` never change. Link ids clash since the tool derives one from the map and the command, so two branches that run one line get one id.
- **What both sides add alike, in one place, is kept once,** whatever ids each gave it. `clone` refuses stacked copies because an agent cannot see them, and `check` has no rule for them.
- **Replacing one thing two ways is a conflict:** both sides take the same object out of a named group and put in different ones, or both remove a group and add one of its name. Otherwise a paving recipe run on each branch leaves two floors in one place. It also catches two sides that drop one crate and each add a lamp; a needless refusal costs less than a stacked floor.
- **A conflict refuses and writes nothing.** Besides those above: one key, brush or container changed two ways, an object changed on one side and removed on the other, or linked copies that would no longer match. A change both sides made alike is none. The report lists each with both sides. `--prefer ours` or `--prefer theirs` settles each by taking that side's whole unit, and lists what it dropped.
- **An object one side changed inside a region the other side newly locked refuses,** and `--prefer` does not settle it. Neither write was judged against that lock. `--force-lock` writes it and flags each, as in an edit. A region the base already locks was judged when each side wrote.
- **An input in which two groups share an id refuses,** naming `check`.
- **It fits git's merge-driver contract:** `<out>` may be one of the inputs, exit 0 is merged and nonzero is not, and nothing depends on a file's name. The guide gives the two lines that install it, so git calls it for the silent case too. The tool never runs git's setup itself.
- **A refusal says what follows if git ran it.** Git leaves `ours` in the file with no conflict marks, so a plain `git add` drops `theirs`. The guide shows the way on: take the three versions out of git, settle the listed objects in one side, and merge again.
- **Merge keeps no lost-write record,** since `<out>` may be git's temporary file. It judges no reference; the report names `check`, which does.

**Guide**
- **The guide shows a layout a script computes,** with paving as its case. A script reads the space with `measure --json`, writes a recipe that fills one named group, and `apply` runs it.
- **A later run empties the group and refills it,** with `remove members:<name> --all`. The group keeps its id, its layer and its place in the file, and a run with nothing resized changes no byte. `remove group:<name>` loses all three.
- **The guide says what the trial had to find out,** each in a line:
  - `remove members:` refuses on a missing or empty group, so the script asks `find` first and leaves the line out.
  - Slabs laid on the world grid, not from the space's corner, keep their place and texture when it is resized.
  - `clone --count` lays a row in one line, and keeps a large floor quick.
  - `find` with `not:members:<name>` lists what stands in the way without the slabs.
  - An L-shaped region measures as its outer box. A region is resized by pushing the brush that `show` names. A locked one refuses the paving.
  - A run removes whatever an author put in the group, so their own work goes outside it.
- **The group owns the layout,** where design doc §9 (decision 4) has a recipe own a region.
- **The changelog says how instances are named:** the tool computes the version from the content, takes a project's own `prefab:<name>@…` groups for instances, and replaces the project's version at an update. 0.5.0 left it out, and a script that reads a number there breaks.

**Non-goals**
- A paving or tiling verb: bond, gaps and edge pieces are a project's layout rules (design doc §5, §8).
- Recipes that own a region and refuse over an author's edit (design doc §5): the named group covers re-running. The trial lost a hand edit to a re-run, but the report listed it.
- Prefab variants, one name with a look for each map: `done/E26--map-cli-authoring` makes a new shape a new prefab, and a texture is no key to protect. The game project wants them, and ranks them last.
- `remove` that accepts an empty match: a script asks `find` first.
- Another pairing order for `diff`, which reports a renumbered map as many changes: the owner accepted its order, and it follows what TrenchBroom does to ids (`done/E26--map-cli-read-surface/research.md` §Diff pairing). A merge cannot afford the wrong guess; a report can.
- Mending two groups that already share an id: the map no longer says whose members are whose.
- Refusing bulk edits inside instances by default: the edit warns, and it may be meant.

### Agent surface
Normative for verb, term and flag names and argument order (owner, 2026-12-30). Each line stands alone. `// Proposed design`.

```sh
postretro map extract maps/keep.map 'group#12' --adopt
postretro map update-prefabs gate maps/
postretro map set maps/keep.map class:light 'not:members:prefab:*' --all 'light*=0.8'
postretro map accept maps/keep.map
postretro map merge base.map ours.map theirs.map -o merged.map
postretro map merge base.map ours.map theirs.map -o merged.map --prefer ours

# installs it for a project's maps
git config merge.postretro-map.driver 'postretro map merge %O %A %B -o %A'
echo '*.map merge=postretro-map' >> .gitattributes
```

## Acceptance

### Automated

Turns and texture axes
- [ ] A prefab holding `angles "0 87.3 0"`, placed at 90, 180 and 270, writes 177.3, 267.3 and 357.3. After the prefab changes, each reads as outdated and updates. `rotate` by 90 four times gives the first text back. A pitch and roll with fractions survive too.
- [ ] `mirror` across x and across y keeps the fraction; mirrored twice, the facing is as it was.
- [ ] An instance holding the whole degree a TrenchBroom turn wrote for a fractional facing reads as current. After its prefab gains a brush it reads as outdated, updates, and holds the fraction. After its prefab changes that facing it reads as edited. One re-aimed by a degree reads as edited throughout.
- [ ] A waypoint gains no `angle` from `rotate`, `place` or an update; a `player_spawn` with no facing key still gains one. Linked copies where TrenchBroom gave one waypoint an `angle` still take an edit, and `check` finds nothing.
- [ ] No facing the tool writes holds `-0`.
- [ ] `face set rotation=90` on each side of a box writes axes of 0, 1 and -1 alone; so do 180, 270 and `rotation+=90`. A face so turned merges with an equal one a turn never touched. `rotation=45` writes what it does today.
- [ ] In a Valve map, no run mentions a Standard map. A rebuilt instance whose facing differs is told of its facing.

Adoption
- [ ] A map holds instances named `prefab:<name>@1`, unlabelled, their protected keys marked in some and not in others, each with its own door name and waypoint names, one turned 90°. `extract --adopt` on one, labelled first, then `update-prefabs` without `--overwrite`, leaves every name as it was and every instance current where it stood. A second map does the same, and so do instances with no version.
- [ ] The two waypoints of one door, alike but for `name`, `next` and height, each keep their own values, with both marked, neither, or one alone.
- [ ] The same instances beside a prefab that has since gained a brush: they read as edited, and `--overwrite` rebuilds them with every name kept.
- [ ] Two instances with one number, one of other textures: the first updates; the second is left alone, and the reason names its textures.
- [ ] Two unlabelled doors that place and keys do not tell apart, with different names: the link is left alone with and without `--overwrite`, and the reason lists both. After the `set` it names, the update runs. With equal names it updates at once.
- [ ] A foreign instance whose label differs from the prefab's, or that holds one brush more, reads as edited.
- [ ] An instance the tool placed reads as edited after `unprotect` or `unset label` on its door, and an update leaves it alone (regression). With `--overwrite`, the one that lost its label keeps the door's name; the one that lost its mark takes the prefab's, and the report gives the name it dropped.
- [ ] A foreign waypoint with no `next`, where the prefab protects one, still has none after the update.
- [ ] An instance outdated by its version still takes the prefab's value for a key the prefab newly protects (regression).
- [ ] `--adopt` refuses, with nothing written, where the file exists, on a group that is no instance, on one with an unlabelled protected key, naming the `set` for each, and beside `--name`, `--pivot` or `--overwrite`. `--dry-run` writes neither file.

Selection and accepted writes
- [ ] The surface's `set` line changes the loose lights and no light in an instance, linked, nested in a room or not. `not:in:hall` and `not:kind:face` select the complement within the other terms. A selection of `not:` terms alone is malformed, exit 2; so is an empty `not:`, one before a descriptor and a doubled one.
- [ ] After a revert, reads warn; `accept` prints the lost objects and exits 0; the next read is silent. A later edit, reverted, warns again. With no record it says so and exits 0. The map's bytes never change.

Merge
- [ ] Two branches each add a group with a light at the file's end: the merge holds both, each group with its own light and a `_tb_id` of its own, and `check` finds no shared id. So with nested groups, two groups a side, and a new layer a side.
- [ ] One side renumbers every group and adds one mid-file, as a generator does; the other edits a light in one. The merge holds both, under the ids of `ours`, whichever side renumbered. So with linked copies whose ids trade places.
- [ ] One side deletes a group and gives its `_tb_id` to a new one of another name; the other adds a lamp to the old group: refused. The lamp never lands in the new group.
- [ ] Two branches each run a recipe whose first line is `l = group --name sconce`, with different contents: two groups, two link ids. A linked copy one side adds to a link of the base stays on it.
- [ ] Both sides place one instance alike, or hold the same new group and loose light: each is kept once. Placed apart, both stay.
- [ ] Both sides pave one region anew with different slabs, by `remove members:` and by `remove group:`: refused, naming the group. Two sides that each add a lamp to one group merge, and so do two that pave alike.
- [ ] An input with a shared `_tb_id` refuses, exit 1.
- [ ] Two branches that each add a group merge through git with the driver installed, once where git alone conflicts and once where it alone merges cleanly into a shared id. A refusal leaves the path unmerged and says that the file holds `ours`; the guide's steps then finish the merge.
- [ ] One side updates an instance to a version with one brush more; the other moves and turns it. The merge holds the new version at the new place, every part with it, reading as current. The same with the sides swapped, with a protected value changed on either side, and with the instance in a linked room.
- [ ] Each side updates every instance to a different version of the prefab: the merge conflicts on none, each instance matches the version in its name, and `update-prefabs` then makes all current.
- [ ] One side edited an instance's body by hand: it survives where the other side left that instance alone, and refuses where the other side moved or updated it.
- [ ] One side moves a plain group, or a door, and the other adds a brush to it: refused, naming it. Both sides moving other things merges.
- [ ] One side locks a region and the other sets a light inside it: refused, with `--prefer` too; `--force-lock` writes and flags it. A light changed in a region the base locks merges.
- [ ] One side sets a door's `speed`, the other its `name`: both land. Both set `speed` alike: it lands. Both set it differently: refused, both values listed, `<out>` untouched.
- [ ] One side moves a brush and the other removes it: refused. `--prefer ours` and `--prefer theirs` each write their side, and list the other.
- [ ] One side edits a linked group and the other adds a copy of its old content: refused, naming the link.
- [ ] Equal inputs, a side equal to the base, and swapped sides: the first two give the changed side byte for byte; the third holds the same objects.
- [ ] Untouched objects keep the bytes of `ours`.

Guide
- [ ] The guide test runs the paving recipe twice on one map, with another group added after it: the second run leaves the file byte for byte. With the space resized, the group keeps its `_tb_id` and layer.
- [ ] The surface's `postretro` lines run as written on fixtures.

### Manual
- [ ] Reader: the guide's Prefabs section and the changelog each say what becomes of a project's own `prefab:<name>@<number>` groups and of a script that reads the number.
- [ ] Owner, TrenchBroom 2026.2: a map with turned fractional facings, one adopted and one merged each open without a notice; a save with no edit changes no object.
- [ ] The game project repeats its adoption and bulk edit on copies of its maps, replays its two past merges in which both sides changed one map, and reports values lost, instances left alone, conflicts listed and commands run. Hypothesis: every value survives with no hand-written map text. A value lost, or map text written by hand, disproves it.
- [ ] A fresh agent given only the bundle paves a room from the guide, resizes it and runs its script again.

## Path
- Seams: `prefab::instance::own_values` gates on equal labels after `Pairs` has paired the entities; `Pairs::unsure` marks the doubtful ones. `update/attempt.rs` asks for `Keeps::Protected`. `Compared::judge` is where the outdated test widens, on `Version::read`, which gives `None` for another method's version too.
- `Pairs` tells entities apart by the keys each side leaves unprotected. A foreign door with one waypoint marked and one not then sets keys against place and reads as unsure, so leave out the prefab's protected keys on both sides.
- `prefab::facing::turns_onto` accepts only whole degrees off a shift, and `alike` drops an undeclared `angle` only off the quarter turns; `linked_proof` reads a missing key as 0. All must take both spellings before `turned` changes.
- `Matcher` gains a negation; `lost_write::forget` already drops a record; `query::diff::pair` gives a merge its pairings, with other steps for groups than `pair_containers`, whose order `diff`'s research pins hold; `matches_version` tells an unedited instance from the map alone.
- Shape: fix the comparison, then the writers, then adoption on top. Rival: round facings in the digest too, which hides a small re-aim an author made.
- `prefab::facing::before` lists the facings the digest tries; `Compared` holds the prefab's present content, which gives it one more to try.
- First slice: the fractional facing through `place`, a prefab change and `update-prefabs`. It tests whether the digest tells an exact turn back apart from an edit.

## Open questions
- Where merged additions stand in the file, and how a new layer's sort index is chosen — **delegated**
- How a whole move of a group with no true `_tb_transformation` is told from edits to each member — **delegated**; in doubt it is a conflict
