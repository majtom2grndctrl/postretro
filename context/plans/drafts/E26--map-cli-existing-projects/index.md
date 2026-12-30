# E26--map-cli-existing-projects

Brief · resumable · Epic 26 · reads: `context/lib/build_pipeline.md` §Map editing, §Read surface, §Edit verbs, §Checks and prefabs · `context/research/map-editor-cli.md` §5, §8 · read at c561de2f

**Sequence:** ninth stride of Epic 26, after `done/E26--map-cli-authoring`. Phases, in order: turns and texture axes; adoption; selection and accepted writes; merge. Each lands alone.

## Problem

A game project tried the 0.5.0 map tool on its own maps, up to 242 prefab instances and 3,300 brushes, and reported where it lost or stranded work. The defects reproduce on small maps (`research.md` §Reproductions). Earlier strides proved the tool on maps it made itself, so nothing tested what a project already has: instances its own code built, facings between whole degrees, and branches. An update keeps an instance's own values only where labels match, so adopting instances without labels resets door names to the prefab's. No verb makes a prefab's first file from instances that already carry its name. A quarter turn rounds a facing to a whole degree, so the instance reads as edited once its prefab changes, and updates pass it by. Two branches that each add a group conflict in git, or merge cleanly into two groups with one id, whose members the compiler then attaches to neither. When this is done, a project brings its existing prefabs under the tool with every value kept, turned instances keep updating, a bulk edit can leave instances out, and an agent merges two branches of a map without hand-written map text.

## Decisions

**Turns and texture axes**
- **A quarter turn or a mirror the tool makes keeps a facing's fraction.** This holds for `rotate`, `mirror`, `place`, `update-prefabs` and an edit carried into a linked copy on a quarter turn. It diverges from TrenchBroom, which rounds to whole degrees (owner, 2026-12-30), and from the rule `edit::facing::turned` ports. It is an exception to `build_pipeline.md` §Map editing, by which the tool writes what TrenchBroom recomputes. Matching the editor here loses the author's value. Off the quarter turns the tool still rounds as TrenchBroom does.
- **The state test reads a rounded facing by the prefab's own.** TrenchBroom still rounds the facings it turns, and its sync of linked copies rounds the tool's exact ones, so maps hold both. Where a turn would round a facing the prefab holds now to the one the instance holds, the two count as one, in the current and the outdated test alike. An instance reads as edited over its rounding only where the prefab change altered that same facing.
- **A turn adds a facing key only to an entity whose class declares one.** A `kinematic_waypoint` gets no `angle`. One TrenchBroom added stays, and is no edit and no difference between linked copies.
- **The tool writes no `-0`** in a facing.
- **`face set` turns a Valve 220 face's axes exactly where the rotation changes by a multiple of 90.** It diverges from TrenchBroom's arithmetic, which `uv::parallel::set_rotation` ports. The noise parts surfaces that are equal, and `merge-brushes` joins only equal ones. Any other angle keeps TrenchBroom's result.
- **The note that a rebuilt instance may read as edited names what differs,** a facing or a texture alignment. It speaks of Standard maps only in one.

**Adoption**
- **An update keeps every value of a key the prefab protects, wherever it can tell which entity is which.** The label decides first; without one, place and keys do, as the rebuild already pairs entities. This covers a key the instance itself does not protect. It replaces, for an instance not outdated by its version, the authoring brief's rule that a newly protected key takes the prefab's value: there the instance's value was the old prefab's, here it is the instance's own.
- **Where two entities cannot be told apart and their values differ, the link is left alone,** `--overwrite` alike. The reason lists each such entity and value, and the `set … label=` that settles it. No flag drops the values: a label is one command, and a lost door name shows only when a level script fails.
- **An instance that lacks only labels, protection marks or its own protected values updates without `--overwrite`.** It reads as outdated. A label or mark that differs from the prefab's, not merely absent, is an edit. This widens Outdated in `build_pipeline.md` §Checks and prefabs, which goes by the version in the name alone.
- **`extract --adopt` writes the missing prefab file from one instance,** under the name the instance carries and in the frame it already stands in, so no other instance shifts. It takes neither `--name` nor `--pivot`. It refuses where the file exists. It renames the instance and its linked copies to the new version and touches no other map; it names the `update-prefabs` that adopts the rest.
- **`extract --name` and `place` name `--adopt`** where they refuse for a missing file, after git.

**Selection and accepted writes**
- **`not:<filter>` drops what the filter matches.** It takes every filter term, not a descriptor. `members:prefab:*` already selects what instances hold, so negation alone covers the report's case and others. An object still goes with a selected group that holds it. A selection of `not:` terms alone is malformed: a stray one would take the whole map.
- **`accept <map>…` drops the lost-write record of each map or prefab file,** after printing what it held lost. It changes no map. It amends the entity-edits rule that only a write ends the warning. A read never drops a record by itself, since the reader may not be who made the change.

**Merge**
- **`merge <base> <ours> <theirs> -o <out>` merges two versions of a map by what they hold,** not by line (owner, 2026-12-30: in this brief). It pairs objects as `diff` does and takes what one side alone changed. Keys of one entity merge key by key; a brush merges whole.
- **A prefab instance whose content matches the version in its name merges as one unit.** Its place, its version and each protected value merge apart; its body comes whole from the side whose version is taken and is carried to the merged place. Where both sides moved to different versions, `ours` gives the body and the report names `update-prefabs`. Taken as loose objects, an instance one side updates and the other moves would leave a new brush behind.
- **An instance whose content does not match is taken whole from the one side that changed it.** Where both did, that is a conflict.
- **A group or brush entity one side moved, turned or mirrored whole, while the other changed what it holds, is a conflict.** The parts the other side added have no place the tool can know.
- **Groups and layers new in `theirs` take new ids where `ours` or the base holds theirs,** their members and nested groups with them. Ids in `ours` never change. Ids that differ by branch leave git's own conflict and make every typed `group#<id>` long (`research.md` §Rivals).
- **A conflict refuses and writes nothing.** Besides those above: one key, brush or container changed two ways, an object changed on one side and removed on the other, or linked copies that would no longer match. The report lists each with both sides. `--prefer ours` or `--prefer theirs` settles each by taking that side's whole unit, and lists what it dropped.
- **An object one side changed inside a region the other side newly locked refuses,** and `--prefer` does not settle it. Neither write was judged against that lock. `--force-lock` writes it and flags each, as in an edit. A region the base already locks was judged when each side wrote.
- **It fits git's merge-driver contract:** `<out>` may be one of the inputs, exit 0 is merged and nonzero is not, and nothing depends on a file's name. The guide gives the two lines that install it, so git calls it for the silent case too. The tool never runs git's setup itself.
- **Merge keeps no lost-write record,** since `<out>` may be git's temporary file. It judges no reference; the report names `check`, which does.

**Guide**
- **The guide shows a layout a script computes,** with paving as its case. A script reads the space with `measure --json`, writes a recipe that fills one named group, and `apply` runs it. Run again, the recipe removes that group first. The group owns the layout where design doc §9 (decision 4) has a recipe own a region. The guide says what a re-run loses, an author's edit inside the group, and to read `changes` first.

**Non-goals**
- A paving or tiling verb: bond, gaps and edge pieces are a project's layout rules (design doc §5, §8).
- Recipes that own a region and refuse over an author's edit (design doc §5): the named group covers re-running, and the refusal waits for a project that needs it.
- Prefab variants: a new shape is a new prefab (`done/E26--map-cli-authoring`), and a texture is no key to protect.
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
- [ ] A map holds instances named for a prefab, unlabelled, each with its own door name and destination name, one turned 90°. `extract --adopt` on one, labelled and protected first, then `update-prefabs` without `--overwrite`, leaves every name as it was and every instance current where it stood. A second map of the project does the same.
- [ ] The same instances beside a prefab changed since: they read as edited, and `--overwrite` rebuilds them with every name kept.
- [ ] Two unlabelled doors that place and keys do not tell apart, with different names: the link is left alone with and without `--overwrite`, and the reason lists both. After the `set` it names, the update runs. With equal names it updates at once.
- [ ] An instance whose label differs from the prefab's, or that holds one brush more, reads as edited.
- [ ] An instance outdated by its version still takes the prefab's value for a key the prefab newly protects (regression).
- [ ] `--adopt` refuses, with nothing written, where the file exists, on a group that is no instance, and beside `--name`, `--pivot` or `--overwrite`. `--dry-run` writes neither file.

Selection and accepted writes
- [ ] The surface's `set` line changes the loose lights and no light in an instance, linked, nested in a room or not. `not:in:hall` and `not:kind:face` select the complement within the other terms. A selection of `not:` terms alone is malformed, exit 2; so is an empty `not:`, one before a descriptor and a doubled one.
- [ ] After a revert, reads warn; `accept` prints the lost objects and exits 0; the next read is silent. A later edit, reverted, warns again. With no record it says so and exits 0. The map's bytes never change.

Merge
- [ ] Two branches each add a group with a light at the file's end: the merge holds both, each group with its own light and a `_tb_id` of its own, and `check` finds no shared id. So with nested groups, two groups a side, and a new layer a side.
- [ ] The same through git with the driver installed, once where git alone conflicts and once where it alone merges cleanly into a shared id.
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
- [ ] The guide test runs the paving recipe twice on one map: the second run changes nothing.
- [ ] The surface's `postretro` lines run as written on fixtures.

### Manual
- [ ] Owner, TrenchBroom 2026.2: a map with turned fractional facings, one adopted and one merged each open without a notice; a save with no edit changes no object.
- [ ] The game project repeats its adoption, bulk edit and branch merge on copies of its maps, and reports values lost, instances left alone and commands run. Hypothesis: every value survives with no hand-written map text. A value lost, or map text written by hand, disproves it.
- [ ] A fresh agent given only the bundle paves a room from the guide, resizes it and runs its script again.

## Path
- Seams: `prefab::instance::own_values` gates on equal labels after `Pairs` has paired the entities; `Pairs::unsure` marks the doubtful ones. `update/attempt.rs` asks for `Keeps::Protected`. `Compared::judge` is where the outdated test widens.
- `prefab::facing::turns_onto` accepts only whole degrees off a shift, and `alike` drops an undeclared `angle` only off the quarter turns; `linked_proof` reads a missing key as 0. All must take both spellings before `turned` changes.
- `Matcher` gains a negation; `lost_write::forget` already drops a record; `query::diff::pair` gives both pairings of a merge, and `matches_version` tells an unedited instance from the map alone.
- Shape: fix the comparison, then the writers, then adoption on top. Rival: round facings in the digest too, which hides a small re-aim an author made.
- `prefab::facing::before` lists the facings the digest tries; `Compared` holds the prefab's present content, which gives it one more to try.
- First slice: the fractional facing through `place`, a prefab change and `update-prefabs`. It tests whether the digest tells an exact turn back apart from an edit.

## Open questions
- Where merged additions stand in the file, and how a new layer's sort index is chosen — **delegated**
- How a whole move of a group with no true `_tb_transformation` is told from edits to each member — **delegated**; in doubt it is a conflict
