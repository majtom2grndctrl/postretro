# E26--map-cli-authoring

Brief · resumable · Epic 26 · reads: `context/lib/build_pipeline.md` §Map editing, §Read surface, §Edit verbs, §Custom FGD · `context/research/map-editor-cli.md` §4.2, §4.4, §4.5, §5, §6.2, §7 · `docs/map-agent-guide.md` · research: `research.md` · read at 603e7c0a

**Sequence:** eighth stride of Epic 26, after `done/E26--map-cli-rigid-transforms`. Four phases, built and landed in order: new maps and groups, `apply`, project classes and `check`, prefabs. Phase 4 waits for two things: a fresh agent's trial of phases 1 to 3, and `E22--group-scoped-names`, with which the compiler looks a name up in its own group first (owner, 2026-12-24). Replaces `drafts/map-cli--prefab-map`.

## Problem
The owner wants agents to build TrenchBroom maps with `postretro map` that an author then keeps editing. An agent given only the SDK built an arena on 2026-12-23 and had to leave the tool to finish it (`research.md` §Trial). No verb creates a map, a group or a linked copy, so it hand-wrote map text and edited a link id with `sed`. About half its runs were near-repeats, because one run is one operation. Its enemy spawners named no enemy, and nothing said so before a headless run. Prefabs are an anticipated need: a fixture lives in one map today, while the reference game project keeps a prefab library, places it hundreds of times in one level, and syncs it with its own code (design doc §2). When this is done, an agent takes a project from no map to a grouped, linked, checked level using verbs alone. It writes many operations as one save, learns of dead entities before it hands off, and reuses a fixture across maps as a prefab the author edits in TrenchBroom.

## Decisions

**Every phase**
- **The §Edit verbs contract holds for every new edit verb** except where a bullet below says otherwise: locks, linked groups, references, `--dry-run`, `--json`, exit statuses, lost-write record.
- **A refusal or a skip over a link, a lock or a prefab names the command that gets past it**, or says that only the author can. Where that command drops an author's edit, the message says so and names first the one that keeps it. An agent has no editor. Shipped messages that say so change with the phase that adds the command.
- **Layer placement.** All of it is TrenchBroom vocabulary, so it lives in the tool crate. The compiler does not change.

**Phase 1: new maps and groups**
- **`new` writes an empty map, Valve 220 by default** (owner, 2026-12-23); `--format standard` writes the other. It holds the header, naming the project's TrenchBroom game, and a worldspawn. An existing path refuses.
- **TrenchBroom's New Map dialog starts on Valve 220 too**, through the order of formats in the SDK's game config.
- **A map with no face takes the format its header states**, then its `mapversion`, then Valve 220. A map with faces keeps the majority rule.
- **`group` and `layer` make containers, `put` moves objects between them, `ungroup` dissolves a group.** They write the keys TrenchBroom writes, among them a link id on every group. `ungroup` of a linked copy also cuts the links inside it, as `unlink` does; TrenchBroom leaves them, which can freeze the copies left behind. A group may start empty, so `brush` and `add --into` can fill it.
- **An edit that changes which mover a light rides reports it**, whatever the verb. The compiler gives a group's dynamic lights to that group's one named `kinematic_mover` (`done/E22--group-recognition`), so a door added to a hall's group takes the hall's lamps along. The tool compares the map as read with the result, so a recipe reports it once. The report names the light, its mover before and after, and the way out: a group of its own for the mover and what should ride it, or `carrier` where the light should ride another mover.
- **One brush of a brush entity takes the whole entity along** into a group or a `put`, as in TrenchBroom, and the report says so.
- **Container verbs refuse inside a copy that shares its link with another**, and `put` refuses to move an object into or out of one. A whole copy may be grouped, put or ungrouped. No trial has wanted a group made or dissolved inside a linked copy.
- **`clone --linked` is TrenchBroom's Create Linked Duplicate**: each copy shares the source group's link id. Without the flag `clone` stays Duplicate, and says so when the copy of a group alone on its link comes out unlinked. Anything but a whole group refuses the flag.
- **A plain group inside a linked group is copied and edited with it.** Each inner group shares one link id across the copies, as TrenchBroom writes it. An inner link, at any depth, held once in every copy of an outer link, and nowhere else, belongs to that link and does not nest. `clone` of a linked copy does the same.
- **`unlink` gives each selected copy a link id of its own, and a new id to each link inside it**, so nothing in the copy follows anything outside, and groups linked to each other inside it stay so. It is how one copy may differ. The report names each inner link it cut.
- **Inside a linked copy `unlink` lands in every copy**, as any edit does: the matching groups share the new id, so the inner link belongs to the outer one again. That makes it the way past every link that nests, and the outer copies stay linked. A group that already only follows its outer link is left as it is, and the report names the outer group as the one to `unlink`.
- **A copy TrenchBroom turned still counts as a copy.** TrenchBroom snaps a face's three stated points by up to 0.001, ten times the slack of the tool's proof, so a turned box can refuse every edit. A face also matches where its stated points do, to within twice that snap (turns add up), for edits, `check` and rebuilds alike.
- **`group:`, `layer:` and `link:` select the containers themselves; `members:<name glob>` selects what a matching group or layer holds.** All three select members today. Pre-stable, so the old meaning goes without an alias.
- **Beside `group:`, `layer:`, `link:`, `kind:group` or `kind:layer`, the terms `in:` and `bounds:` match a group or layer that holds a matching object.** Alone they match none, as today, so `remove in:hall` cannot take a group that reaches outside the hall.
- **Several descriptors select all they name; filter terms still narrow the result.** Two descriptors of different objects select nothing today, so a set of brushes cannot be named. A descriptor that matches nothing refuses, whatever the others match.
- **Descriptors that each name one object need no `--all`.** The flag guards against matching more than was meant, and naming objects one by one is not that.
- **`normal:<±x|±y|±z>` filters faces.** A face selection by region or bounds takes every side of each brush, so a `push` meant for ceilings inflates walls. It needs no `kind:face` beside it.
- **Options also read as `--name=value`**, the form agents type for a negative coordinate.

**Phase 2: `apply`**
- **A recipe is a flat text file of edit verbs, one a line, for one map.** A line is the command without `postretro map` and without the map path, quoted as a shell quotes; `#` opens a comment line. No outside variables, loops or conditions: whatever writes the recipe holds the logic (design doc §5, §8).
- **Each line sees the map the previous line left.** This departs from "selections resolve once, against the file as read" (§Edit verbs), which becomes a rule per line. The result is byte for byte what the lines would write run one at a time, wherever each of those runs would succeed.
- **One refusal anywhere writes nothing.** The run stops there and names the line, since later lines depend on it.
- **References and the light check are judged once, on the finished map.** A rename one line makes and a later line repairs is a sound recipe. Locks, linked groups and grid stay per line.
- **`lamp = <verb> …` binds what the line made, and `@lamp` selects it in later lines.** It holds the outermost objects the line added, so a cloned group is one object, and needs no `--all`. When a later line cuts one, the name holds the pieces. Inside a linked group it holds the objects of the copy the line named, since a cut refuses a selection that spans copies.
- **The sigil is `@`, not `$`.** Agents write recipes through shell heredocs, where an unquoted `$lamp` expands to nothing and turns `remove $lamp class:light --all` into every light in the map.
- **`apply` takes the edit verbs that write only the recipe's map.** `new`, `merge-brushes`, read verbs, and verbs that write or span other files run alone.
- **`--dry-run` and `--json` belong to the run; every other flag belongs to its line**, `--force-lock` included, so an override covers one operation.

**Phase 3: project classes and `check`**
- **Edit verbs and `check` read the FGDs listed under `[trenchbroom] definitions`** with the engine's, as TrenchBroom does: the last declaration of a class wins. Today a project class is written with a warning, its keys unchecked, and refuses to turn or mirror. It gains the engine classes' key, value and facing rules.
- **A project FGD the tool cannot read warns, naming file and line, and its classes stay as today.** The tool's reader is stricter than TrenchBroom's, and a definition file is not the map.
- **`check <map or dir>` is a read verb that reports findings**, each with a rule id and a severity, and by descriptor for the tool's own rules. Exit 1 on an error, 0 on warnings alone.

| Severity | Rule |
|---|---|
| Error: the build fails, or the tool itself finds something placed that is lost or does nothing | The compiler refuses the map; a leak; a brush that is not a closed convex solid; an ill-typed value; a key the engine needs and the compiler does not ask for; a missing texture on a brush the build draws; fog volumes past the cap; two groups or layers with one `_tb_id` |
| Warning: probably a mistake | A class no FGD declares; an undeclared key; a reference nothing carries; a light inside a brush; linked instances that are no longer copies; a linked copy the author scaled or sheared, named as that; nothing in the map to test for leaks from; a key TrenchBroom drops from a group or layer |
| Warning, from phase 4 | A prefab instance that is not current; a prefab file that holds what `place` refuses |

- **The compiler speaks for itself.** `check` reports `prl-build`'s own refusal or leaks and adds no compiler stage or mode. It states that lighting, texture bake and script errors need a full build.
- **`check` relays the compiler's warnings as warnings, each distinct one once with a count.** The line keeps the compiler's words, with a descriptor where it gives an entity number or an origin. Left out are a fault the tool reports itself, and a notice that an absent key takes its default: those are most of the lines, and nothing is wrong.
- **Four engine classes need keys the compiler lets pass**, and only these are the tool's to test: `archetype` and `count` on `entity_spawner`, `model` on `prop_mesh`, `weapon` on `projectile_trap`, each absent or blank; and a blank `entity_class` on `player_spawn`. A `count` of `0` is a spawner turned off, and no finding.
- **Names of archetypes, weapons and models are not looked up,** only that one is given: they live in the mod's scripts and assets, which the tool does not run.
- **The agent guide and the project's `AGENTS.md` template make `check` the last step before a map is handed back.** Edits do not run it, and the build stays quiet about prefabs, so an agent that skips it hears of no dead entity and no stale prefab.
- **Ad-hoc linked groups show in `ls` and are counted in `check`'s summary, never as a finding.**

**Phase 4: prefabs**
- **A prefab is a map file in the mod's `prefabs/` folder; an instance is a group whose name gives the prefab and its version** (owner, 2026-11-23; forms in the Boundary inventory). One flat folder makes the file name the identity, needs no search, and lets the tool find the prefab's textures as it does a map's. In this phase "instance" means that; "copy" means a group on a link, which may be its only one.
- **The version is a digest of the prefab's content.** Saving the prefab in TrenchBroom is the release, two branches cannot claim one number, and nothing else is stored in the prefab or its instances. Cost: a name does not say which version is newer, so an old checkout can roll instances back; git is the way out.
- **An instance has one state**, the first that fits. A link takes the state furthest down the table that any of its instances has, because TrenchBroom spreads an edit to every copy. Whatever the table says, a copy counts as edited when its name names no prefab, as `hall lamp` does, when the author scaled or sheared it, or when its place is lost. A name with no version, or one the tool cannot read, still names its prefab, and the table decides. A link with no usable prefab stays that, whatever its copies hold.

| State | Test |
|---|---|
| No usable prefab | The file does not exist, holds what `place` refuses, or is of the other format |
| Current | It holds what the prefab holds now, compared directly and with the slack of the link proof, whatever version its name gives |
| Outdated | Its content matches the digest in its own name |
| Edited | None of these |

- **The digest and the current test cover what is drawn and played**: solids, textures and their projection, entity classes, keys and values, and which keys are protected, in the prefab's frame. What a reference reaches inside the instance counts as part of the entity that holds it, told by which entity it is and not by its name or tag: the mover a light rides, by `carrier` or by its group, the waypoints of a path, the targets of a scoped switch. One that reaches nothing inside counts by its text. A prefab file is read as the one group it becomes when placed. Protected values, a protected `carrier` among them, the prefab's worldspawn keys, groups, layers, `_tb_*` keys and the Valve rotation field stay out.
- **A face is read by the three points it states, in any order, rounded to 1/64 unit.** TrenchBroom carries those points through every turn; a corner worked out from the planes drifts (`research.md` §How far a turn drifts). Cost: in an outdated instance, a brush reshaped and put back can read as edited. Where rounding leaves doubt it does too, since that verdict writes nothing.
- **A digest names the method that made it**, so a later method can still read an earlier one's names. A version the tool cannot read matches no content.
- **An instance's `_tb_transformation` places the prefab's frame in the map**, the only record of where an outdated instance belongs.
- **A prefab's parameters are its protected keys.** `protect` marks a key on an entity in the prefab, as TrenchBroom's own protected properties do, and each instance then keeps its value. The entity carries a `label` unique in the prefab, which `place` and updates match it by, so `label` itself cannot be protected.
- **Prefab verbs:** `extract`, `place`, `update-prefabs`, `protect`, `unprotect`.
  - `extract` writes a group to a new prefab, moved so `--pivot` is its origin, and every copy on its link becomes an instance. A key any copy protects is protected in all of them and the prefab. An instance may be extracted under a new name, which makes its link instances of that prefab and is how an edit is kept without changing the old one. An existing prefab refuses. So does a name that instances in the map already carry, even with its file gone, since a new pivot would shift them all at the next update; the way back is the file, from git, or another name. So does a link with one copy scaled apart from the rest, and a group that would make a prefab `place` refuses.
  - `extract` in either form refuses a copy off quarter turns, since the prefab's corners would land off the grid: name another copy on the link, or have the author turn it back.
  - `extract --overwrite` saves an edited instance back to its own prefab, in that prefab's frame. The prefab protects the keys any copy on the link protects, and keeps its own value for each it already protected.
  - `place` writes an instance on a link of its own, with the pivot at `--at` and the prefab's parameter values, bar those given. It names `update-prefabs` where the map holds an outdated one. It refuses where an instance of the prefab, neither scaled nor sheared, already stands at that pivot and turn, whatever its values, and names `set` on that one, since an agent cannot see stacked copies.
  - `update-prefabs` names one prefab, or takes `--all`, so trying something in one file cannot rewrite the rest.
  - `unlink` leaves an instance an instance, alone on its link. One that should differ for good is extracted under a new name.
- **A placed instance stands alone, so one bad copy holds back only itself**, and a room that holds one can be cloned with `--linked` while another stands outside it. Cost: an author's edit to one reaches the others through `extract --overwrite` and `update-prefabs`, not at once. `clone --linked` makes copies that follow each other.
- **What a verb does with a link follows its state.** It covers the whole link, since a link written in part comes apart.

| Verb | No usable prefab | Current | Outdated | Edited |
|---|---|---|---|---|
| `update-prefabs` | Reports which of the three it is | Renames copies whose name is behind | Rebuilds in place; group ids, placement and protected values stay | Reports, naming first the `extract` that saves the edit; with `--overwrite`, drops the edit and rebuilds |
| `extract --overwrite` | Refuses, and says which | Writes nothing and says so | Refuses, naming `update-prefabs` | Saves if the selected copy's name gives the prefab's present version; otherwise the save would drop a change in the prefab, and it refuses, naming `extract --name` |

- **Where that table would write a link, one copy can hold it back**, `--overwrite` or not. Each report names the copy and the way out, so one room or one bad prefab cannot stop a folder. `update-prefabs` reports and `extract --overwrite` refuses.

| A copy on the link | Way out |
|---|---|
| In a locked region | `--force-lock`, with the author's word |
| On a link that nests in another | `unlink` that copy, which lands in every copy of the group around it |
| Scaled, sheared, its place lost, or named for another prefab than the rest | Where the link also holds a sound copy, `unlink` the bad one, which frees the rest. Then, or at once where there is none, `extract` it under a new name to keep what it holds, or `place` a new one with its values and `remove` it. Off quarter turns only the author can replace it |

- **An instance whose link belongs to a linked room updates in every room alike**, and the rooms stay linked.
- **`update-prefabs` also leaves alone a link whose rebuild an edit verb would refuse for any other reason**, such as one that drops a `name` the map still refers to, and passes on that verb's refusal.
- **`ls` on a prefab file gives its bounds from the pivot and its parameters with their values**, in the form `place` takes. An agent that did not make the prefab cannot place it blind.
- **Instances at any angle are read and rebuilt**, as TrenchBroom's sync writes them. The author may turn a lamp 45° in the editor, and one such copy must not hold back its whole link, so the grid test does not bind a rebuild. `place --rotate` takes quarter turns, as `rotate` does.
- **In a Standard map an outdated copy that cannot be read back exactly counts as edited, and the report says why.** Off quarter turns the format loses some texture alignments; Valve 220 keeps them (`research.md` §Phase 4 facts).
- **A copy's place can be lost.** TrenchBroom resets `_tb_transformation` when it unlinks a set, and a rebuild would throw the copy to the map's origin. A test for that can miss a copy near the origin, so `--overwrite` reports each copy's bounds before and after.
- **`rename-texture` keeps instances in step.** An instance that matched its own name or the prefab before the run takes the digest of its renamed content as its version, whether or not the prefab file is there; otherwise the next change to the prefab would make every instance read as edited.
- **An edited instance can still be saved back after a rename.** It takes the prefab's present version where the prefab, with the new name put back to the old, has the version the instance names. That needs no record, so it holds over one run or several, unless the prefab already used the new texture; then the save refuses, as after any change to the prefab.
- **`rename-texture` refuses to rename inside an instance whose prefab keeps the old name**, and names the prefab file, to be given to the same run. The next update would undo the rename, and a warning after the write is easily missed. `retexture` still writes there: it is an edit inside an instance.
- **Groups and layers flatten in the prefab `extract` writes and in every instance `extract`, `place` or `update-prefabs` writes.** `protect` and `unprotect` leave the file's groups alone. An inner group would carry a link id that TrenchBroom's Separate leaves shared between instances. A group an author makes inside an instance never holds back its link, even where TrenchBroom's Separate left that group linked outside: the write removes it.
- **Flattening never changes what a reference in the prefab reaches**: the mover a light rides, the waypoints of a path, the destination of a teleporter, the targets of a scoped switch. Where it would, `place` refuses the prefab and `extract` refuses to make it. The message names the reference, what it reaches before and after, and the way out in the prefab or group: a name or tag of its own for the target, `carrier` for a light that rides a mover, and leaving out a light that rides none.
- **From phase 4 the report of phase 1 covers those references too**, since grouping can then redirect each of them.
- **`place` refuses a prefab that holds** a protected entity with no label of its own in the prefab, a protected `label`, a reference flattening would change, a prefab instance or a locked region. `extract` refuses to make one. It also refuses a group that is no instance and holds one copy of a link that reaches outside it and its linked copies, since flattening would take that copy from its link. A link that belongs to the extracted one, as in phase 1, does not reach outside.
- **A prefab and its map share a format**; `place` names both where they differ.
- **An edit inside an instance warns and names the prefab file**, unless the key is protected. It is how an author tries a change before `extract --overwrite`. For a key, the warning also gives the prefab's value and the way to a value of this instance's own: put the key back, `protect` it in the prefab, `update-prefabs`, then `set` it.
- **Names inside a prefab are written as they are**, in every instance; the tool renames nothing by itself. With `E22--group-scoped-names` each placed door travels its own path, carries its own lamps and answers its own scoped switch. What the map must hold once, such as a `level_seam`'s `name` or an `ai_attack_pool`'s `_tags`, is protected and given at `place`; so is a tag by which something outside should reach one instance only. An update writes a newly protected key's prefab value to every instance, and its report names each for `set`.
- **No missing, outdated or unusable prefab fails a build.** An instance carries all its own brushes and entities, so it compiles without its prefab (`index.md` §2, Designers over structure), and leak checks go through the same parse.

**Non-goals**
- A recipe that owns a region and replaces it when re-run (design doc §5): edits in place need no regeneration, and no project asks for it yet.
- `[map.check]` project rules, play-space queries, `compile`, `shot`: design doc §4.5–4.7, later strides.
- Refusing an edit that adds a `check` error (design doc §4.5): a map mid-build has errors by nature.
- Converting a map or prefab between formats: TrenchBroom converts on paste.
- Converting the reference game project's prefabs: its own code builds them, and `extract` makes the first file of each.
- Parameters that change a prefab's shape: a protected key sets a value, and a new shape is a new prefab.
- Renaming groups, renaming or removing layers: no trial has wanted it. Renaming a prefab across maps: `check` names the instances left behind, and renaming the file back restores them.
- A prefab inside a prefab: the reference game project nests groups one deep.
- Merging an instance's edit with a later change in its prefab: the save refuses, and one of the two is made again.
- Looking up names in their own group: `E22--group-scoped-names`, which phase 4 waits for.
- One shared template for instances: `E22--kinematic-instancing`. Spawning prefabs at runtime: the compiled level holds none.
- `drop`, `attach`, `brush arch`, `brush trim`, `cut`: no trial has wanted them.

### Agent surface
Normative for verb names, argument order and flag names. Each line is an example of its own, not a step in one session. `extract` needs `--name` and `--pivot`; with `--overwrite` both are bad arguments. `// Proposed design`.

```sh
postretro map new maps/foundry.map
postretro map layer maps/foundry.map --name lighting
postretro map brush box maps/foundry.map 0,0,96..16,32,128 --texture metal/plate
postretro map add maps/foundry.map light --origin 24,16,112 label=bulb light=300 _falloff_range=512
postretro map group maps/foundry.map 'brush[0,0,96..16,32,128]' label:bulb --name wall_lamp
postretro map put maps/foundry.map group:wall_lamp --into layer:lighting
postretro map clone maps/foundry.map group:wall_lamp --linked --by 0,256,0 --count 2
postretro map unlink maps/foundry.map group#4
postretro map push maps/foundry.map in:main_hall normal:+z 64 --all
postretro map apply maps/foundry.map runs/hall.recipe --dry-run
postretro map check maps/foundry.map --json
postretro map extract maps/foundry.map group#2 --name wall_lamp --pivot 0,16,112
postretro map extract maps/foundry.map group#4 --overwrite
postretro map protect prefabs/wall_lamp.prefab.map label:bulb light
postretro map update-prefabs wall_lamp maps/
postretro map place maps/foundry.map wall_lamp --at 0,768,112 --rotate 90 bulb.light=450
```

```
# runs/hall.recipe
lamp = group --name sconce
brush box 0,0,0..8,16,24 --texture metal/plate --into @lamp
add light --origin 12,8,12 light=300 _falloff_range=512 --into @lamp
row = clone @lamp --linked --by 128,0,0 --count 5
rotate @row 180 --about 512,384,0
```

## Acceptance

### Automated
**New maps and groups**
- [ ] `new` then `brush room` then `add player_spawn` gives a map that parses as Valve 220 throughout and builds. With `--format standard`, Standard throughout.
- [ ] `new` on an existing path refuses and leaves the file as it was, `--dry-run` alike. A `new` map names the game `postretro.toml` sets, and `Postretro` with no project.
- [ ] The SDK's game config and the one `trenchbroom install` generates list Valve before Standard.
- [ ] The first `brush` run in a faceless map writes the header's format; with no header, the `mapversion`'s; with neither, Valve 220. A map of mostly Standard faces under a Valve header still gets Standard faces.
- [ ] `group`, `layer`, `put` and `ungroup` each write what TrenchBroom 2026.2 writes for that action, keys and order alike, and unrelated objects keep their bytes. `ungroup` differs in one case: a linked copy's inner groups take new ids, and the copies left still take edits.
- [ ] `group` of a dynamic light with one named `kinematic_mover` reports that the light now rides it; `ungroup` reports that it no longer does, and so does `put` of a second mover, named or not, into the group. So do `add` of a door into the group, a `set` that names a mover there, and a `clone` of the mover inside its group. A recipe reports it once, first map against last. With the door in a group of its own inside the hall's, the hall's lamps ride nothing and `check` finds nothing. A light with its own `carrier`, a baked light and a group with no mover report nothing.
- [ ] A group made empty takes brushes and entities through `--into`, and `clone` copies it with them.
- [ ] `group` of one brush of a two-brush door takes the door whole and reports it; so does `put`. Objects from two containers go to the first one's container, or to `--into`.
- [ ] `group` and `put` refuse on a member of a linked instance, and `put` into one refuses; each names the link. A whole instance goes through and stays linked. `put` of a group into itself or its own member refuses.
- [ ] `group`, `put` and `ungroup` refuse on an object in a locked region and name the region; with `--force-lock` they write and flag it. A locked region's own brushes refuse either way.
- [ ] After `clone --linked --count 2`, a `set` on one copy's light changes all three. Without `--linked` it changes one, and the clone's report said the copy is unlinked. `--linked` on a loose brush refuses. A plain group inside the source, and one inside that, are in every copy. An edit in one reaches all, and a move of the inner group moves each copy's inner `_tb_transformation` with it. The same holds after `clone` of such a copy, after `clone` of the inner group itself, which adds one to every copy under one new shared link id, and when every copy's inner group holds one shared link id, as TrenchBroom saves it. `--linked` on a group that holds one copy of a wider link refuses and names that link, though the group itself was linked to nothing (MA-2), and so does one that holds four lamps on one link, all inside it.
- [ ] `unlink` of two of four copies leaves two linked and two each on its own; a `set` in one of those changes it alone. After TrenchBroom's Separate on one of three copies that hold a group, an edit in any of the three refuses naming `unlink` of that inner group. Once it is run, on whichever copy, an edit in the separated copy changes that one alone, and an edit in one left behind reaches both of those. After Separate on one of two, the inner groups are a sound link of their own: the edit writes and the report lists both. `unlink` of one of two linked rooms, each holding four lamps on one link, leaves four lamps linked in each room and none across, and names the link it cut. After an author's Duplicate of a shelf inside a linked room, edits refuse; `unlink` of one of the shelves lands in every room, and the rooms stay linked and take edits again. Where a shelf and a bracket were both duplicated, `unlink` of each writes, in either order, and edits go through after the second. `unlink` of a lone plain group inside a linked room writes nothing and names the room.
- [ ] A linked copy of a 64-unit box stated by points one unit apart, turned 45° about a point 577 units away with TrenchBroom's snap applied, takes an edit in every copy; from phase 3, `check` finds nothing in it. A copy with one point moved by 1/8 unit is no copy.
- [ ] `clone group:lamp` copies the group, `link:<id>` selects each instance once, `layer:props` selects the layer, and `members:lamp` and `members:props` select what each holds, nested objects included. `group:lamp class:light` selects nothing, and the refusal names `members:`.
- [ ] Two brush descriptors select both brushes with no `--all`; with a `texture:` term, only the one holding it. One right and one mistyped descriptor refuse and name the mistyped one. Two descriptors of one object select it once. One descriptor that names several, like a shared label, still needs `--all`.
- [ ] `group:lamp in:hall` selects the lamps that hold an object in the hall, one reaching outside included; `in:hall` alone still selects members only.
- [ ] `push` with `normal:+z` and a region moves upward faces only; a sloped face matches no axis.
- [ ] `--origin=-320,320,24` and `--origin -320,320,24` write the same bytes.

**`apply`**
- [ ] For a recipe covering every verb `apply` takes, the file equals the one the same commands write run singly, comments and `~N` descriptors included. Phase 4 adds its verbs to this row. The same recipe with CRLF line ends writes the same bytes, and a quoted value with spaces and a word like `group#2` read as a shell reads them.
- [ ] A line can select, reshape, move and remove what an earlier line added, cut or turned.
- [ ] A refusal on the last line writes nothing, names the line and exits 1. A malformed line exits 2 before any line runs. A line carrying `--dry-run` or `--json` is malformed. A verb `apply` does not take refuses and says to run it alone.
- [ ] A name changed on one line and its reference repaired on the next writes; left unrepaired, the recipe refuses and names the reference. A light added invalid and completed later writes; left invalid, it refuses. So does a name one line adds, a second refers to and a third drops, and a name renamed twice, the first time alone with `--with-refs`. A reference already dangling before the run does not refuse (MA-1).
- [ ] `@row` of a `clone --count 3` of a group is three groups, not their members; after one is removed, the other two; after one is cut, its pieces and the rest; after a piece is cut again, that piece's pieces too, each with no `--all`; after all are removed, a refusal. An unbound or twice-bound name, and a name bound to a line that made nothing, refuse. `@lamp/label:bulb` selects the bulb in the group `@lamp` names, and refuses where the name holds several groups or none. A brush bound inside a linked copy can be cut by name: the cut lands in every copy, and the name holds the named copy's pieces.
- [ ] A line that edits a locked region refuses the recipe, though another line carries `--force-lock`.
- [ ] The report compares the first map with the last: an object added then removed is absent. `--json` also gives each bound name's final descriptors.
- [ ] A map changed on disk during the run is not written. One lost-write record covers the recipe. An empty recipe writes nothing and exits 0.
- [ ] Measured and reported: a 200-line recipe on the largest dev map and on the edit verbs' stress fixture, wall time and peak memory, against the same lines run singly.

**Project classes and `check`**
- [ ] With a project FGD whose class inherits an engine base, `add` and `set` accept its keys, refuse an undeclared one and an ill-typed value, and `rotate` turns its facing. Outside the project the same map behaves as today.
- [ ] A class the project redeclares takes the project's keys. An FGD with a syntax error warns with file and line, and the edit writes.
- [ ] One fixture per `check` rule reports that rule at its severity, by descriptor where the rule is the tool's; a clean fixture reports none. A spawner with no `count`, or with a blank `archetype`, is an error; one whose `count` is `0` is not, nor one whose `archetype` names nothing. A `prop_mesh` with no `model`, a `projectile_trap` with no `weapon` and a `player_spawn` with a blank `entity_class` are errors; a `player_spawn` without that key is not. A blank value on a number key reads as unset, as the compiler reads it, and is no finding: `style` on a light. An ad-hoc linked group is no finding; the summary counts it and `ls` shows it as linked. A texture with no PNG is an error on a world brush and on a `fluid_volume`, whose surface draws, and nothing on a `trigger_volume`. A linked copy scaled in TrenchBroom is named as scaled, not as changed.
- [ ] The errors `check` reports over `content/dev/maps` equal a list in the test, each entry confirmed a fault of that map when it was written. The test is `#[ignore]`-gated and run by hand before phase 3 lands, since it compiles every dev map.
- [ ] A map with warnings only exits 0; one error exits 1; a file that does not parse exits 2. Over a directory each finding carries its file. A clean result says which errors only a full build finds.
- [ ] A light missing a required key and a map with a hole each report the compiler's own finding. A map with no point entity warns that leaks were not tested, and exits 0 if nothing else is wrong. Two unnamed `trigger_volume`s with no target show the compiler's warning once, with a count of two, though the caller's environment holds `RUST_LOG=error`; two lights without `_color` show nothing. A warning that gives an entity number names the entity, and two groups with one `_tb_id` show as the error alone.
- [ ] The agent guide and the `AGENTS.md` template each name `check` as the step before handing a map back.

**Prefabs**
- [ ] `extract` of one of three linked copies, one turned and one mirrored, leaves three current instances where the copies stood, drawing the same. The same holds after a `brush --into` and a sloped `clip` in one copy, whose new faces the tool states by other corners in a turned copy; after the prefab's next change `update-prefabs` rebuilds all three. `place` at the same pivot in another map reproduces the group. A key one copy protected is a parameter afterwards. A link with a scaled copy refuses and names it; once unlinked, that copy extracts. An edited instance extracted under a new name is current there, and the old prefab is untouched. Copies that each hold a plain group extract, and the group is gone from the prefab and every copy.
- [ ] `extract` to an existing prefab, or under a name the inventory below does not allow, refuses with nothing written. So does `extract` under a name an instance in the map carries, with that prefab's file gone. With `--overwrite`, an edited instance turned 90° becomes the prefab, in the prefab's frame, and its link current, and other maps' instances read as outdated and update in place; the prefab keeps its protected keys' values. A key only a sibling copy protects becomes a parameter, and the sibling keeps its value; a group made inside the instance is gone from the prefab and every copy. It refuses when the prefab changed since the instance's version, when that version cannot be read, on a copy turned 45° (its unturned sibling saves, and the 45° copy is then current; plain `extract` refuses it alike), and on a group that is no prefab instance. On a current instance it writes neither file and exits 0. `--dry-run`, and a map that is read-only or changed on disk since it was read, write neither file. When the map's write fails after the prefab's, the message names the prefab written, and after a plain `extract` says to delete it before a retry (MA-5).
- [ ] Instances placed, turned and mirrored by the tool, and moved, turned 45° and saved by TrenchBroom, each read as current, in both formats, and `update-prefabs` on them writes nothing. In a Standard map, an outdated copy at 45° with a rotated wall texture reads as edited, and the report names the texture rule; `--overwrite` rebuilds it, and it then reads as current. The prefabs hold a door, a spot light with a `mangle` and a worldspawn key of their own; another holds one light and no brush. A prefab TrenchBroom opens and saves with no edit leaves its instances current (MA-7).
- [ ] An instance holding a `player_spawn` with no facing key reads as current after `rotate` by 90, and again after a turn back. An outdated one so turned reads as outdated.
- [ ] A moved brush, a changed texture, a shifted offset, a changed unprotected key and a key protected on the instance alone each read as edited, a move of one corner by 1/8 unit included. An outdated instance with a brush reshaped and put back, where TrenchBroom restates its points, may read as edited, never as current. A changed protected value, the `name` of a mover that carries a light and a light's `carrier` included, a rewritten rotation field, a moved instance and a face point TrenchBroom snapped by 0.001 in a turn do not read as edited, on a 64-unit box stated by points one unit apart and turned about a far pivot included.
- [ ] After a prefab gains a brush and drops a light, `update-prefabs` rebuilds every outdated instance in its place, one turned 45° included (in a Standard map, with unrotated texture on upright walls), with its group ids and protected values. The copies stay linked, and a group the author made inside them is gone, which the report says, one that TrenchBroom's Separate left linked outside included. Two links of the prefab in one map both update, and an instance inside a plain group or a layer stays there. The same update run on two branches writes the same instance name. `update-prefabs <name>` leaves another prefab's outdated instances alone; `--all` updates both; neither given is a bad argument. A name that no prefab file and no instance has refuses, with close matches.
- [ ] A key the prefab newly protects takes the prefab's value on update; one it stops protecting loses the instance's. So does a protected entity the prefab relabels or drops. The report names each instance's value that an update did not keep (MA-8).
- [ ] Over a folder, an edited link, one with no prefab, one whose prefab `place` would refuse, one that nests in another, one whose rebuild would drop a `name` a trigger refers to and one in a map of the other format stay as they are and the rest update. The report lists every instance with its state, `--dry-run` alike, and gives each link left alone its reason and the way out: for an edited one, the command that saves the edit before the one that drops it, which it says drops the edit of every edited link of that prefab under the paths given, with their count. A lamp held once in each of four linked rooms updates in all four, and the rooms stay linked. The run exits 0. A map that cannot be read or written stops the run before any is written, and a map two paths reach updates once.
- [ ] One edited copy in a link of four leaves all four alone, and so does one renamed `hall lamp` in the editor; `--overwrite` rebuilds all four (MA-6). An instance whose name carries no version, or an unknown method's, is current and gets its name where it holds what the prefab holds, and otherwise reads as edited. In a prefab of one light and no brush, an instance whose light changed colour where it stands is rebuilt by `--overwrite`, not taken for lost.
- [ ] With one instance of a link in a locked region, `update-prefabs` leaves the whole link alone, names the region and updates the rest; `extract` and `extract --overwrite` refuse and write no file. With `--force-lock` each changes every copy and flags that one. `place` into a locked region refuses (MA-3).
- [ ] `rename-texture` over the maps and the prefab leaves current instances current and outdated ones outdated, with versions to match, where both textures are one size. Where the sizes differ, an instance whose offsets a motion had wrapped reads as outdated, and `update-prefabs` rebuilds it. Prefabs are written before maps, so when a write fails partway `update-prefabs` completes the rename and never undoes it (MA-9). A brush then added to the prefab updates both. Over the prefab first and the maps after, the instances end current with the prefab's version. With the prefab file missing, untouched instances still match their names, and are current once the file is back and renamed too. Over the maps alone it refuses, writes nothing and names the prefab file; `retexture` in one instance writes. After one run over both, or the prefab first and the maps after, an edited instance that named the prefab's version still reads as edited, and `extract --overwrite` still saves it.
- [ ] In a link of four with one copy scaled, one with its place lost, or one named for another prefab, all four stay under `update-prefabs --overwrite`, and `extract --overwrite` refuses. The report names the copy, the reason and the way out. After `unlink` of that copy the other three update. Alone, a scaled or lost one stays held back and its report names no `unlink`; the `place` it names carries its protected values and its turn, and writes though a scaled copy still stands at that pivot. For a scaled copy off quarter turns the report says that only the author can. One named for another prefab is then an instance of that prefab, and `--overwrite` rebuilds it as that. Where the lamp in each of four linked rooms is scaled alike, the report names no `unlink`, and after the `extract` it names the rooms are still linked. `--overwrite` on an edited link prints each copy's bounds before and after.
- [ ] `place` refuses a prefab with a protected entity lacking a unique label, a protected `label`, a reference flattening would change, an instance or a locked region, naming each; `check` on that file warns of the same, and `protect` refuses `label`. Groups in the prefab flatten, two linked ones included. A lift and its lamp in an inner group, beside a second such pair, refuse in `place` and `extract`, naming both lamps, and pass once each has its `carrier`. A wall light beside an inner lift refuses until it is left out. A lift and a lamp loose in a prefab file place, and the lamp rides. Two door leaves, each grouped with waypoints of the same names, refuse, naming the waypoints; so do two, each with its own scoped switch and one tag, naming the switches. Once those have names and tags of their own, both place. `extract` of a group with such an entity, or of one that is no instance and holds one copy of a link that reaches outside it and its linked copies, refuses and writes neither file. `check` does not run a prefab file through the compiler: it gets every other rule, and no warning that leaks were not tested.
- [ ] `protect` writes the key into `_tb_protected_properties` as TrenchBroom does, a key holding `;` or `\` escaped, and every verb reads it back so; `unprotect` of the last one removes the property. `place` then takes that key as a parameter.
- [ ] `place … bulb.light=450` sets that instance alone; a key the prefab does not protect refuses, and so does a label it lacks. `ls prefabs/` gives each prefab's bounds from its pivot and `bulb.light=300`.
- [ ] `place` writes an instance alone on its link, whatever state the map's others are in, and names an outdated one with `update-prefabs`. It refuses a prefab of the other format. Run twice, the second time with another parameter value, it refuses and names `set` on the instance there; at the same pivot turned 90° it writes. A room holding a placed lamp clones with `--linked` while another placed lamp stands outside it. After TrenchBroom regroups the objects of a prefab, or of an instance, and changes nothing else, instances still read as current (MA-4), unless a reference then reaches something else: that instance reads as edited.
- [ ] A prefab of a door, its two waypoints, its lamp and a switch with `target_scope` `group`, placed twice with nothing protected, builds with no warning: each door travels its own path with its lamp and answers its own switch, and both instances read as current. With the door's `_tags` protected and given at the second `place`, that instance reads as current too.
- [ ] A key the prefab newly protects, on an entity two instances already hold or one the update adds, is written to both, and the report names both for `set`. A `set` of an unprotected key in one instance warns; the steps the warning gives, run in order, leave that instance with its own value and both current.
- [ ] After `unlink`, an instance keeps its name and its state, an edit in it reaches no other, and `update-prefabs` still rebuilds it. The same holds for an instance inside an unlinked room.
- [ ] A `set` of an unprotected key inside an instance writes, and warns naming the prefab file; of a protected key, no warning.
- [ ] A map holding outdated, edited and orphaned instances builds to the same `.prl` with and without its prefab files, and `leaks` runs on it. `ls` gives each instance's state.

**Agent surface**
- [ ] Grep gate: the diff touches no non-test file under the compiler, level-format or engine crates.
- [ ] One test walks each refusal and skip over a link, a lock or a prefab: it names a command that succeeds on the same fixture, after which the first command does what was asked, or it says that only the author can. The list comes from the tool's own reasons, so a new one with no fixture fails. Each phase adds its own.
- [ ] The guide's examples, the block and the recipe above included, run in its test against fixture maps and exit as marked, 0 where unmarked. Each phase adds its own.

### Manual
- [ ] Owner, TrenchBroom 2026.2: a map from `new`, one holding each container verb's output, and one with placed instances open without notices; a save with no edit changes only the `// Generator:` line. Editing one `clone --linked` copy changes the others, one inside its inner group included. New Map preselects Valve.
- [ ] Owner, before phase 4 is built: protect `light` on a linked lamp in every copy, change it in the first, save. The other copies keep their values, as TrenchBroom's source says; the check of 2026-12-02 saw them change (design doc §10). If they change, stop for the owner: a placed instance, alone on its link, could still keep its own values, but a linked copy could not.
- [ ] Owner: open a prefab, change it, save; `update-prefabs` carries the change to two maps. Edit an instance's protected light; it survives the next update. Turn one of two linked instances 45°, edit the other, save, and `ls` calls the link edited; a third, placed on its own, stays current.
- [ ] After phase 3 and before phase 4 is planned: a fresh agent repeats the 2026-12-23 trial (`research.md` §Trial) with the new bundle: no hand-written map text, `check` clean, runs and refusals recorded beside the first trial's. The owner sees what it shows about prefabs before phase 4 starts.
- [ ] After phase 4: a fresh agent turns a lamp and a door into prefabs, places each twice in a second map, changes both and updates them, with no hand-written map text and `check` clean.

## Path
- **Phase 2 shape:** a chain of the existing sessions. Each line's finished text is parsed again and takes over the previous tree's node ids, so every verb keeps planning against "the map as read" and the final report pairs by id. Rival: make every verb and postcondition plan against a live tree.
- **Its risk is speed.** Design doc §6.2 chose the edit model to avoid a parse per operation, and a chain pays it (`research.md` §Phase 2 facts). Measure after the first slice, and bring the owner the figure before building the rest if a recipe at stress size takes minutes.
- **First slice of phase 2:** `brush box`, `clip`, then `push` on a piece, chained and compared with single runs. It falsifies the claim that ids and bytes survive the chain.
- **First slice of phase 4:** the digest, over instances TrenchBroom itself moved, turned to 45° and saved, in both formats, with rotated textures, a steep slope and a 64-unit box TrenchBroom drew, turned about a point 577 units away, among them; the owner makes those maps if none can be produced here. If they cannot be told from edited ones, stop for the owner before any prefab verb.
- `prl-build`'s leak mode parses the map before it floods, so one run gives `check` both the refusal and the leaks.
- Seams: verbs open their own file and `Session::conclude` saves, so both ends need a split. `Opening` can hold an in-memory document. `GroupIds` seeds new ids from the file text.
- `select` takes candidates from the first descriptor only. A union gathers from each and keeps filters as they are. `Matcher::Group`, `Layer` and `InsideAny` test ancestors, which is what `members:` needs.
- `Fgd::resolve` fails on a duplicate class and on an undeclared base, so files merge before it runs. `fgd::engine()` is read as a static at each consumer.
- `save` cannot create a file: `new` and `extract` need that path. `extract` writes the prefab before the map, so a failure between them leaves an unused prefab.
- The tool's cuts and new brushes state a face by each copy's least vertex (`written_points`), so linked copies can differ. `extract` writes every copy's faces from the prefab, as a rebuild does, or the geometry verbs carry a new face's points into each copy.
- `rename-texture`'s batch save is the seam for `update-prefabs`.
- `Links::of` marks a link nested when any member group holds a shared id; `copies.rs` `group` mints the inner ids. Both change for inner groups. `synthesize_grouped_light_carriers` and `resolve_carried_light_links` in the compiler's `parse.rs` are the rule the light reports and the digest must match: the first counts every mover, named or not, and the second binds nothing where two movers share a name. `E22--group-scoped-names` replaces the second and shares its lookup with the tool, which phase 4 uses for every reference. `merge::linked` `carries` holds the proof's slack, and `merge-brushes` shares it.
- The docs that change: `docs/map-agent-guide.md`, `docs/level_design.md`, `docs/changelog.md`, `sdk/templates/AGENTS.md`, and `context/lib/build_pipeline.md` with its router line, each in the phase that changes the rule.

## Open questions
- How the digest and the current test compare texture projection, whose offsets hold whole textures apart and wrap by a size the PNG can change — **delegated**: the first slice of phase 4 settles it.
- How a lost place is told from an edit — **delegated**: overlap of the copy's bounds with the prefab's, read through `_tb_transformation`, is the candidate. A light moved inside a prefab with no brush must not read as lost.

## Boundary inventory
Names that outlive a run in authors' files. The compiler reads a group's name as text and gives none of these a meaning.

| Name | Where | Form |
|---|---|---|
| Prefab file | `<mod>/prefabs/` | `<name>.prefab.map`; `<name>` is ASCII letters, digits, `_`, `-` |
| Instance | A group's `_tb_name` | `prefab:<name>@<version>` |
| Version | In the instance name | One lowercase letter for the method, then 8 lowercase hex digits; the first method is `a` |
| Placement | The instance's `_tb_transformation` | TrenchBroom's form, prefab frame to map |
| Parameters | An entity's `_tb_protected_properties` | TrenchBroom's form: keys joined by `;`, with `;` and `\` escaped |
| Bound name | Recipe text | A letter, then letters, digits, `_`; `<name> = ` to bind, `@<name>` to select, `@<name>/<term>` as a group scope |
