# E26--map-cli-existing-projects

Brief · resumable · Epic 26 · reads: `context/lib/build_pipeline.md` §Map editing, §Read surface, §Edit verbs, §Checks and prefabs · `context/research/map-editor-cli.md` §5, §8, §9 · read at c561de2f

**Sequence:** ninth stride of Epic 26, after `done/E26--map-cli-authoring`. Phases, in order: turns and texture axes; adoption; selection and accepted writes; merge. Each lands alone, with its part of the guide and the changelog.

## Problem

A game project tried the 0.5.0 map tool on its own maps and reported where it lost or stranded work. The defects reproduce on small maps (`research.md` §Reproductions). Earlier strides proved the tool on maps it made itself, so nothing tested what a project already has: instances its own code built, facings between whole degrees, and branches. An update keeps an instance's own values only where labels match, and that project's instances hold no label, so adopting them resets door names to the prefab's. No verb makes a prefab's first file from instances that already carry its name. A quarter turn rounds a facing to a whole degree, so the instance reads as edited once its prefab changes, and updates pass it by. Two branches that each add a group conflict in git, or, more rarely, merge cleanly into two groups with one id, whose members the compiler then attaches to neither. The project met this in generated maps; agents that work on two branches will meet it more. When this is done, a project brings its existing prefabs under the tool, one look to a name, with every value kept, turned instances keep updating, a bulk edit can leave instances out, and an agent merges two branches of a map without hand-written map text.

## Decisions

**Turns and texture axes**
- **A quarter turn or a mirror the tool makes keeps a facing's fraction.** This holds for `rotate`, `mirror`, `place`, `update-prefabs`, an `extract` from a turned instance and an edit carried into a linked copy on a quarter turn. This is an exception to `build_pipeline.md` §Map editing, by which the tool writes what TrenchBroom recomputes: TrenchBroom rounds to whole degrees, which loses the author's value (owner, 2026-12-30). Off the quarter turns the tool still rounds as TrenchBroom does. It writes no `-0` in a facing.
- **The state test reads a rounded facing by the prefab's own.** TrenchBroom still rounds the facings it turns, and its sync of linked copies rounds the tool's exact ones, so maps hold both. Where a turn would round a facing the prefab holds now to the one the instance holds, the two count as one, in the current and the outdated test alike. An instance reads as edited over its rounding only where the prefab change altered that same facing.
- **A turn adds a facing key only to an entity whose class declares one.** A `kinematic_waypoint` gets no `angle`. One TrenchBroom added stays, and is no edit and no difference between linked copies.
- **`face set` turns a Valve 220 face's axes exactly where the rotation changes by a multiple of 90.** It diverges from TrenchBroom's arithmetic, which `uv::parallel::set_rotation` ports. The noise parts surfaces that are equal, and `merge-brushes` joins only equal ones. Any other angle keeps TrenchBroom's result.
- **The note that a rebuilt instance may read as edited names what differs,** a facing or a texture alignment. It speaks of Standard maps only in one.

**Adoption**
- **An update finds an entity that has no label by its class and place inside the prefab, or by its keys,** as the rebuild already pairs entities. Either settles it alone; where they name different entities, neither does. One that has a label is found by that alone, as now. `research.md` §Field evidence shows place settling every entity of one project.
- **An instance whose version the tool did not write keeps its value for every key the prefab protects,** marked on the instance or not, and goes on lacking one it lacks. `@2` and a missing version are such; the tool's form under another method letter is not. Under a version the tool wrote, a newly protected key still takes the prefab's value, by the authoring brief: there the instance held the old prefab's, here its own.
- **Such an instance reads as outdated, and updates without `--overwrite`, where nothing but missing labels, missing protection marks and values the prefab protects sets it apart.** This widens Outdated in `build_pipeline.md` §Checks and prefabs, and amends the authoring brief's row that a name with no version otherwise reads as edited. Under a version the tool wrote, a missing label or mark is an author's edit, which no update undoes unasked.
- **An instance with another look stays as it is, as edited.** A prefab holds one look, and a project may keep several under one name. The reason names the textures the prefab lacks, then the `extract --name` that keeps the look, and only then `--overwrite`, which drops it. The guide's adoption starts a step earlier: give each look a name of its own, in whatever wrote the names, then `--adopt` each. It says that a script asking for the old name must change too.
- **The report names every value an update drops.**
- **Where that leaves an entity in doubt and the values it could take differ, the link is left alone,** `--overwrite` alike. The reason lists each such entity and value, and the `set … label=` that settles it. No flag drops the values: a label is one command, and a lost door name can stay unseen until a level script fails.
- **`extract --adopt` writes the missing prefab file from one instance,** under the name the instance carries and in the frame it already stands in, so no other instance shifts. It takes neither `--name` nor `--pivot`. It refuses where the file exists, and, as `extract` does now, while an entity with a protected key has no label. The report says where the pivot lies from the thing, which in a group TrenchBroom made can be far. It renames the instance and its linked copies to the new version and touches no other map; it names the `update-prefabs` that adopts the rest.
- **Each command that meets a missing prefab file names git first, then `--adopt`:** `extract --name`, `place`, `check` and `update-prefabs`. Today `check` and `update-prefabs` name an `extract` under a new name, which leaves every script asking for the old one.

**Selection and accepted writes**
- **`not:<filter>` drops what the filter matches.** It takes every filter term, not a descriptor. A plain name that names nothing in the map refuses, with the close names a term without `not:` gives: the edit would take what it was meant to spare. One with a wildcard writes, and says that it dropped nothing. `members:prefab:*` already selects what instances hold, so negation alone covers the report's case and others. An object still goes with a selected group that holds it. A selection of `not:` terms alone is malformed: a stray one would take the whole map.
- **`accept <map>…` drops the lost-write record of each map or prefab file,** after printing what it held lost. Where nothing is lost it says so and keeps the record, which guards the last write against a later loss. It changes no map. It amends the entity-edits rule that only a write ends the warning. A read never drops a record by itself, since the reader may not be who made the change.

**Merge: what it does**
- **`merge` joins two versions of a map or prefab file by what they hold,** not by line. It takes what one side alone changed. Keys of one entity merge key by key; a brush merges whole.
- **Merge accounts for every change and every pile-up.** Each change a side made is in the result or listed. Two things that stand in one place in the result, and stood so on neither side, are refused or listed. The rules below choose which; where none speaks, merge writes and warns, listing both sides. A trigger overlaps what it covers by design, so a refusal in every doubt would stop good merges.
- **A conflict refuses and writes nothing.** Besides those the rules below name: one key, brush or container changed two ways, an object changed on one side and removed on the other, or linked copies that would no longer match. A change both sides made alike is none. The report lists each with both sides. `--prefer ours` or `--prefer theirs` settles each by taking that side of that object, with all that replaced it, and lists what it dropped.

**Merge: with git**
- **Git stops, and `merge` runs after it.** The project commits one line, `*.map -merge`. Git then never merges a map as text: where both sides changed one it stops and leaves `ours` in the file, in every clone and with no setup. A map one side alone changed merges by itself.
- **`merge <map>` finishes what git stopped over,** in a merge, a rebase or a cherry-pick. It reads the versions from git and writes the map. It never stages it: the report names the `git add`. It names each side by its commit too, since a rebase swaps `ours` and `theirs`. It refuses where git did not stop over that map, where one side deleted the map, and where the file no longer holds `ours`, since writing would drop what was done to it since.
- **`merge <base> <ours> <theirs> -o <out>` takes three files,** for a merge git already committed and for a side settled by hand. The folder of `<out>` says which project's textures and classes count, and `<out>` may be one of the inputs.
- **Where two branches have more than one common version, as after they merged each other, a change must come out alike against each, or it is a conflict.** Git offers only one of them, and against that one an undo reads as no change.
- **A file both branches added has an empty base, a map that holds nothing.** An empty `ours` or `theirs` is malformed.
- **Where one side is byte for byte the only base, the other is written as it stands,** its ids included, as git itself does.
- **A refusal says that the file holds `ours`, so a plain `git add` drops `theirs`.** It names the ways on: `--prefer`, after which the listed edits are made anew, and the three-file form, with the listed objects settled in one side. Where the branches have more than one common version it names `--prefer` alone, since three files hold one base.
- **The guide says what the line does not reach:** a merge made before it was committed, and a host whose merge button does not read it. After either, run `check`, whose `shared-id` finding names the three-file form. One case is git's own: where two branches merged each other and one then puts a map back byte for byte, git takes the other side unasked.

**Merge: what pairs with what**
- **Each side pairs with the base by what its groups hold and where they stand; an equal `_tb_id` alone proves nothing.** A generator that adds one object mid-file renumbers what follows. A change of id alone is no change; a copy taken off its link is one. A layer pairs by name, then by id.
- **Copies of one link pair by place where the link still stands in the same places, and by id where it does not.** Where that leaves a copy in doubt, or id names one copy and place another, a change the other side made to either is a conflict. The wrong guess gives one door another's name.
- **An `ours` or `theirs` in which two groups or layers share an id refuses,** naming `check`, even where the other side is the base's bytes. A base may hold one, or a map once merged badly could never merge again.

**Merge: what the result holds**
- **A prefab instance whose content matches the version in its name merges as one unit.** Its place, its version and each protected value merge apart; its body comes whole from the side whose version is taken and is carried to the merged place. Where both sides moved to different versions, `ours` gives the body and the report names `update-prefabs`. Loose objects would leave parts behind (`research.md` §Rivals).
- **An instance whose content does not match is taken whole from the one side that changed it.** Where both did, and not alike, that is a conflict.
- **Where one side moved, turned or mirrored a brush entity or a group that is no instance whole, what the other side did in it goes along,** an instance it holds too. An author who adds a lamp to a room means it to stay in the room. Where both moved it, and not alike, that is a conflict.
- **What `theirs` adds takes a new `_tb_id` or link id where `ours` holds that id for something else,** its members, nested groups and linked copies with it. Ids in `ours` never change.
- **What both sides add alike, in one place, is kept once,** whatever ids each gave it. `check` has no rule for stacked copies.
- **Replacing one thing two ways is a conflict.** Most brush edits read as one brush gone and others added, so without this rule two carves of one wall would leave both, each filling the other's doorway; a needless refusal costs less. What both sides took out and put back alike is settled first, and counts no more. Then these conflict, object by object, in a named group or in none:
  - Both sides take out one object, and either puts in for it what the other does not: a brush or brush entity that overlaps it or has its size, or a point entity where it stood.
  - Both sides take out one object, and each adds another of its kind: a brush with its textures, or a point entity of its class.
  - Each side adds a group of one name, or an instance of one prefab, not alike, and the two overlap.

  Where both took out one object and one side alone added others of its kind, none of them tied to it above, merge writes and warns: it may be a move, or new work after a shared removal.

**Merge: locks, references and the record**
- **An object one side changed inside a region the other side newly locked refuses,** and `--prefer` does not settle it. `--force-lock` writes it and flags each, as in an edit. Space that a locked region gains on one side is newly locked; space the base already locks is not, since an edit there was judged when the tool wrote it. What the merge itself carries to a place it had on neither side is judged against every lock.
- **Merge warns of each reference that reaches something else than it did on its own side,** or nothing, and of each light that rides another mover; it still writes. `check` cannot see a name that now reaches one other thing, and a refusal would hold up a whole merge over what one `set` mends.
- **Merge keeps no lost-write record of its own,** since `merge` lists what it left out. Where `ours` or `theirs` holds the last write to the map it writes, it drops that write's record: the next read would call what it merged lost. Where neither does, the merge wrote over it or it was lost before, and the record stays to say so.

**Guide**
- **The guide shows a layout a script computes,** with paving as its case. Its recipe fills one named group. **A later run empties that group and refills it,** with `remove members:<name> --all`: the group keeps its id, its layer and its place in the file, and a run with nothing resized changes no byte.
- **The recipe ends by setting the slabs' own texture scale and offset,** `face set members:<name> scale=1 offset=0 --all`. Without the line, a rescale of that texture elsewhere or a room widened at its low side shifts every slab's texture (`research.md` §The paving workflow).
- **The guide's script stops over an author's edit.** The new run would drop an edit made inside the group, so the script prints it and leaves the map alone.
- **The changelog says how instances are named:** the tool computes the version from the content, takes a project's own `prefab:<name>@…` groups for instances, and replaces the project's version at an update. 0.5.0 left it out, and a script that reads a number there breaks.

**Non-goals**
- A paving or tiling verb: bond, gaps and edge pieces are a project's layout rules (design doc §5, §8).
- Recipes that own a region and refuse over an author's edit, as design doc §5 and §9 (decision 4) have it: the named group owns the layout, and the script's check covers what the trial met.
- Prefab variants, one name with a look for each map: `done/E26--map-cli-authoring` makes a new shape a new prefab, and a texture is no key to protect. The game project wants them, and ranks them last.
- Another pairing order for `diff`, which reports a renumbered map as many changes: the owner accepted its order, and it follows what TrenchBroom does to ids (`done/E26--map-cli-read-surface/research.md` §Diff pairing).
- A git merge driver: it needs setup in each clone, and is silent without it. Git runs it before the other side's textures are on disk, and for bases of its own (`research.md` §Rivals).
- Mending two groups that already share an id: the map no longer says whose members are whose.
- Refusing bulk edits inside instances by default: the edit warns, and it may be meant.

### Agent surface
Normative for verb, term and flag names and argument order (owner, 2026-12-30). Each line stands alone. `// Proposed design`.

```sh
postretro map extract maps/keep.map 'group#12' --adopt
postretro map update-prefabs gate maps/
postretro map set maps/keep.map class:light 'not:members:prefab:*' --all 'light*=0.8'
postretro map accept maps/keep.map
postretro map merge maps/keep.map
postretro map merge maps/keep.map --prefer ours
postretro map merge base.map ours.map theirs.map -o merged.map
```

The project commits one line in `.gitattributes`. The guide shows it as text to paste, since a shell may save it in an encoding git does not read:

```
*.map -merge
```

## Acceptance

### Automated

Turns and texture axes
- [ ] A prefab holding `angles "0 87.3 0"`, placed at 90, 180 and 270, writes 177.3, 267.3 and 357.3. After the prefab changes, each reads as outdated and updates. `rotate` by 90 four times gives the first text back. `mirror` across x and across y keeps the fraction; mirrored twice, the facing is as it was. A pitch and roll with fractions survive too. No facing the tool writes, here or in any row below, holds `-0`.
- [ ] An instance holding the whole degree a TrenchBroom turn wrote for a fractional facing reads as current. After its prefab gains a brush it reads as outdated, updates, and holds the fraction. After its prefab changes that facing it reads as edited. One re-aimed by a degree reads as edited throughout.
- [ ] A waypoint gains no `angle` from `rotate`, `place` or an update; a `player_spawn` with no facing key still gains one. Linked copies where TrenchBroom gave one waypoint an `angle` still take an edit, and `check` finds nothing.
- [ ] `set` gives a `light_spot` in one linked copy `angles "0 87.3 0"`: the copy a quarter turn on holds the fraction, and the one at 45 degrees the whole degree TrenchBroom writes.
- [ ] An instance placed at 90 and re-aimed to `0 177.3 0`: `extract --overwrite` writes `0 87.3 0` in the prefab file and leaves the map's value.
- [ ] `face set rotation=90` on each side of a box writes axes of 0, 1 and -1 alone; so do 180, 270 and `rotation+=90`. A face so turned merges with an equal one a turn never touched. `rotation=45` writes what it does today.
- [ ] In a Valve map, no run mentions a Standard map. A rebuilt instance whose facing differs is told of its facing.

Adoption
- [ ] A map holds instances named `prefab:<name>@1`, unlabelled, their protected keys marked in some and not in others, each with its own door name and waypoint names, one turned 90°. `extract --adopt` on one, labelled first, then `update-prefabs` without `--overwrite`, leaves every name as it was and every instance current where it stood. A second map does the same, and so do instances with no version.
- [ ] The two waypoints of one door, alike but for `name`, `next` and height, each keep their own values, with both marked, neither, or one alone. One that has no `next`, where the prefab protects it, still has none after the update.
- [ ] The same instances read as edited beside a prefab that has since gained a brush, and `--overwrite` rebuilds them with every name kept. One whose label differs from the prefab's, or that holds one brush more, reads as edited too.
- [ ] Two instances with one number, one of other textures: the first updates; the second is left alone, and the reason names its textures, then `extract --name`, then `--overwrite`. Renamed for its look and adopted under that name, it reads as current with its textures kept.
- [ ] Two unlabelled doors that place and keys do not tell apart, with different names: the link is left alone with and without `--overwrite`, and the reason lists both. After the `set` it names, the update runs. With equal names it updates at once. A door that stands where one prefab door does and holds the keys of another is left alone too.
- [ ] An instance the tool placed reads as edited after `unprotect` or `unset label` on its door, and an update leaves it alone (regression). With `--overwrite`, the one that lost its label keeps the door's name; the one that lost its mark takes the prefab's, and the report gives the name it dropped. So it does for a brightness set in the instance, which neither the prefab nor the instance protects. One outdated by its version still takes the prefab's value for a key the prefab newly protects (regression).
- [ ] On a name whose file is missing, `extract --name` and `place` refuse, `check` finds it and `update-prefabs` leaves its instances alone. Each names git and then `--adopt`; run as named, that adopts. Its report says where the pivot lies from the thing and names the `update-prefabs` that adopts the rest, and no other map changes. With a linked copy of that instance in the map, both read as current after it.
- [ ] `--adopt` refuses, with nothing written, where the file exists, on a group that is no instance, on one with an unlabelled protected key, naming the `set` for each, and beside `--name`, `--pivot` or `--overwrite`. `--dry-run` writes neither file.

Selection and accepted writes
- [ ] The surface's `set` line changes the loose lights and no light in an instance, linked, nested in a room or not. `move group:room 'not:members:prefab:*'` still moves the instances the room holds. `not:in:hall` and `not:kind:face` select the complement within the other terms. `not:in:hal` refuses and names `hall`; on a map with no instance the `set` line writes, and says that `members:prefab:*` names nothing there. A selection of `not:` terms alone is malformed, exit 2; so is an empty `not:`, one before a descriptor and a doubled one.
- [ ] After a revert, reads warn; `accept` prints the lost objects and exits 0; the next read is silent. A later edit, reverted, warns again. With no record it says so and exits 0. On a map whose last write still stands it says that nothing is lost, and a revert after it warns. Over two maps and a prefab file it settles each on its own. The map's bytes never change.

Merge
- [ ] Two branches each add a group with a light at the file's end, by lines that differ, and by one recipe line both run, `l = group --name sconce`, with different contents set apart. The merge holds both groups, each with its own light, a `_tb_id` and a link id of its own, and `check` finds no shared id. So with nested groups, two groups a side, and a new layer a side. A linked copy one side adds to a link of the base stays on it.
- [ ] One side renumbers every group and adds one mid-file, as a generator does; the other edits a light in one. The merge holds both, under the ids of `ours`, whichever side renumbered. So with linked copies whose ids trade places. So with layers: a light the other side adds to one lands in the layer of that name.
- [ ] One side moves a row of three linked copies along by their spacing, and the other sets a protected value on the middle one: refused, both copies listed. So where that side also adds a group before them, which shifts their ids, and spaces them all to new places. One copy moved alone, its id kept, takes the value at its new place.
- [ ] One side takes one of three linked copies off its link, and the other edits a light elsewhere: that copy stays off the link, the other two stay on it. One side gives every copy of a link one new link id: no change, and an edit of the other side lands in each copy.
- [ ] One side deletes a group and gives its `_tb_id` to a new one of another name; the other adds a lamp to the old group: refused.
- [ ] Both sides place one instance alike, or hold the same new group and loose light: each is kept once. Placed apart, both stay.
- [ ] Each side paves one bare room with other slabs, or places one prefab at one spot with another version or door name: refused, both listed. Groups of one name that do not overlap both stay. Written with a warning that lists both: two unlike loose brushes that overlap, or two lights of unlike brightness at one spot, one from each side; and one crate both sides remove, where one adds a brush of its texture and another size elsewhere, or one light, where one adds a light of its class elsewhere.
- [ ] Both sides pave one region anew with different slabs, by `remove members:` and by `remove group:`: refused, listing the slabs. Two sides that each add a lamp to one group merge, and so do two that pave alike, and two that each carve a wall of their own in one group.
- [ ] In no group, each is refused, both sides listed: each side carves another doorway in one wall; each pushes one wall by another amount; each moves and retunes one unlabelled light; each gives one unlabelled light another class, or one side does and the other removes it; each re-spaces one row of three alike columns by other steps, none on its old place; one side re-spaces them and the other removes one. The same edit on both sides lands once, also where one side adds another brush of that texture elsewhere. Each side carving a wall of its own merges.
- [ ] An `ours` or `theirs` with a shared `_tb_id`, of two groups or of a group and a layer, refuses, exit 1, though the other side is the base's bytes. Two mended sides over a base that holds one merge. An empty `ours` or `theirs` is malformed, exit 2. The `shared-id` finding of `check` names `merge` over the three versions.
- [ ] Each side adds a waypoint of one name, with a mover that travels to it: the merge writes, exit 0, and warns of each mover whose `path` now finds another. So where one side renames a door, and the other adds a button that targets its old name. A side's reference that reached nothing before warns of nothing. One side names the mover in a group and the other adds a dynamic light to it: written, with a warning that the light now rides the mover.
- [ ] In a fresh clone with the surface's line committed and no setup, two branches that each add a group: git stops, once where it would conflict as text and once where it would merge into a shared id. `merge maps/keep.map` writes both groups and names the `git add`; the index is as it was. So in a rebase and a cherry-pick, each side named by its commit. A refusal leaves the file and says that it holds `ours`; both ways it names then finish the merge.
- [ ] With `core.autocrlf` on, and the map's lines ending in CRLF on disk alone, `merge maps/keep.map` runs as it does without, and writes CRLF throughout, also where one side is written as it stands.
- [ ] Two branches that each add one file of the same name merge where the files are alike but for bytes, and are refused where one key has two values.
- [ ] `merge <map>` refuses, with nothing written, outside a git repository, on a map git did not stop over, on one a side deleted, and where the file was edited since git stopped, naming the command that puts `ours` back.
- [ ] Two branches that merged each other, and then: settled one conflict two ways, one of them on the oldest value; or one set a light back and removed a lamp the other had added. Each is refused, both sides listed, and names `--prefer` alone. Where neither touched what they had merged, new work on each side merges.
- [ ] Two branches that each add a brush to one prefab file merge after git stops; its instances then read as outdated, and update.
- [ ] A map the tool wrote last is merged, by both forms, with another key of the same light from the other side: the next read warns of nothing. So after a rebase. With that last write reverted before the merge, or made after `ours` was taken from the map and written over by the merge, the next read warns of it.
- [ ] One side updates an instance to a version with one brush more; the other moves and turns it. The merge holds the new version at the new place, every part with it, reading as current. The same with the sides swapped, with a protected value changed on either side, with the instance in a linked room, and after git stopped, in a project below the repository's root where the other side also adds the texture the new version uses, whose size shifts the prefab's offsets, and by the three-file form there, with the three inputs in a folder outside the project.
- [ ] Each side updates every instance to a different version of the prefab: the merge conflicts on none, each instance matches the version in its name, and `update-prefabs` then makes all current.
- [ ] One side edited an instance's body by hand: it survives where the other side left that instance alone, and refuses where the other side moved or updated it.
- [ ] One side moves and turns a plain group, or a door, and the other adds a brush and a light to it, edits one, or updates an instance in it: all go along to the new place, the instance reading as current. So does an instance the other side edited by hand in that group, still as edited. Where the side that moved the group also pushed a wall of it or added to it, the other side's lamp stands in the moved room, or the merge refuses, naming the group. Where both sides hold the same move and one adds a lamp, the lamp stays where that side hung it. Both sides move it, each elsewhere: refused, naming it.
- [ ] One side locks a region and the other sets a light inside it: refused, with `--prefer` too; `--force-lock` writes and flags it. A light changed in a region the base locks merges. One side widens that region over a light the other side changed: refused. So where the other side adds a brush in the newly locked space, removes one, or moves one in or out. One side moves an instance beside a region the base locks, and the other updates it to a version with a brush that lands in the region there: refused.
- [ ] One side sets a door's `speed`, the other its `name`: both land. Both set `speed` alike: it lands. Both set it differently: refused, both values listed, `<out>` untouched.
- [ ] One side moves or resizes a brush and the other removes it, or one side joins two walls with `merge-brushes` and the other pushes one of the two: refused. `--prefer ours` and `--prefer theirs` each leave exactly what that side held there, two walls or the joined one, and list all they dropped.
- [ ] One side updates an instance to a version that drops a labelled door, or that no longer protects its `name`; the other gave that door a name: refused, naming the value. The same where both sides updated and only the version not taken protects the key.
- [ ] Over pairs of edit runs made at random from the map verbs, in some of which every id of one side is renumbered once its changes are read: each change `diff` finds from base to either side is in the result, at the place its group was carried to, or listed as a conflict or as dropped. The result differs from the base in nothing else, new ids and a new layer's sort index apart. Each pair of things that stand in one place in the result, and stood so on neither side, is listed: solids that share volume, and a point entity inside a solid or on another's spot. A refused pair runs again with `--prefer ours --force-lock`. Two runs that share no object, group, link, name or space always merge. A failure prints its seed.
- [ ] One side edits a linked group and the other adds a copy of its old content: refused, naming the link.
- [ ] Equal inputs, or a side whose bytes are the base's, give the other side byte for byte, its ids included. Where both sides changed the map, untouched objects keep the bytes of `ours`, and swapped sides give the same objects, save the body of an instance both updated, which ids stand, and the sort index of a new layer.

Guide
- [ ] The guide test runs the paving recipe twice on one map, with another group added after it: the second run leaves the file byte for byte. With the space resized, the group keeps its `_tb_id` and layer. Widened at its low side by less than a whole texture, the old slabs keep theirs, in a Valve map and a Standard one.
- [ ] The guide's script stops, map unchanged, and says why: after a slab is retextured, moved or removed, after a light is added to the group, and with its last recipe missing while the named group is not empty, or its last recipe there while the group is gone or empty, as after an author renames, ungroups or deletes it. It runs after an edit elsewhere in the map, one that rescales the slabs' texture there among them; after the file is saved in another spelling with every object the same; and, on an untouched layout, after a run that `apply` refused.
- [ ] The surface's `postretro` lines run as written on fixtures.

### Manual
- [ ] Reader: the guide's Prefabs section and the changelog each say what becomes of a project's own `prefab:<name>@<number>` groups and of a script that reads the number.
- [ ] Owner, TrenchBroom 2026.2: a map with turned fractional facings, one adopted and one merged each open without a notice; a save with no edit changes no object.
- [ ] The game project repeats its adoption and bulk edit on copies of its maps, replays each past merge in which both sides changed one map, and reports values lost, instances left alone, conflicts listed and commands run. Hypothesis: every value survives with no hand-written map text. A value lost, or map text written by hand, disproves it.
- [ ] A fresh agent given only the bundle paves a room from the guide, resizes it and runs its script again. An author then retextures one slab, and the next run stops.

## Path
- Seams: `prefab::instance::own_values` gates on equal labels after `Pairs` has paired the entities; `Pairs::unsure` marks the doubtful ones. `update/attempt.rs` asks for `Keeps::Protected`. `Compared::judge` is where the outdated test widens, on `Version::read`, which gives `None` for another method's version too. `prefab::facing::before` lists the facings the digest tries; `Compared` holds the prefab's present content, which gives it one more.
- `Pairs` tells entities apart by the keys each side leaves unprotected. A foreign door with one waypoint marked and one not then sets keys against place and reads as unsure, so leave out the prefab's protected keys on both sides.
- `prefab::facing::turns_onto` accepts only whole degrees off a shift, and `alike` drops an undeclared `angle` only off the quarter turns; `linked_proof` reads a missing key as 0. All must take both spellings before `turned` changes.
- `Matcher` gains a negation; `lost_write::forget` already drops a record; `matches_version` tells an unedited instance from the map and its texture sizes, which `TextureSizes::for_map` finds from the map's folder. The reference guard already judges a map before against a map after.
- `query::diff::pair` gives a merge the pairings of what is in no group. Groups take other steps than `pair_containers`, whose order `diff`'s research pins hold. To try first: name, content and place; then link id; then id and name together.
- Trust a linked copy's id only on a side that kept the ids of the groups that pair by content and place. What the shared groups of a base hold can pair as if in no group.
- `query::changes` already reads a map at a revision out of git. The index holds the versions a stop left; `git merge-base --all` lists the common ones.
- The paving script reads the space with `measure --json` and runs its recipe with `apply`. It can keep that recipe, run it on a copy of the map beside it, and `diff` the two. What the trial had to find out is a list for the guide (`research.md` §The paving workflow).
- Adoption touches every instance, so a branch that edits them meanwhile conflicts on each. The guide can say to merge first.
- Merge rival: replay the change from base to `theirs` as edits on `ours`. It brings the edit path's checks along, but an edit cannot take from the other side (`research.md` §Rivals).
- Shape: fix the comparison, then the writers, then adoption on top. Rival: round facings in the digest too, which hides a small re-aim an author made.
- First slice: the fractional facing through `place`, a prefab change and `update-prefabs`. It tests whether the digest tells an exact turn back apart from an edit.

## Open questions
- Where merged additions stand in the file, and how a new layer's sort index is chosen — **delegated**
- How a whole move of a group with no true `_tb_transformation` is told from edits to each member — **delegated**; in doubt it is a conflict
