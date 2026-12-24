# E26--map-cli-authoring

Brief · resumable · Epic 26 · reads: `context/lib/build_pipeline.md` §Map editing, §Read surface, §Edit verbs, §Custom FGD · `context/research/map-editor-cli.md` §4.2, §4.4, §4.5, §5, §6.2, §7 · `docs/map-agent-guide.md` · research: `research.md` · read at 603e7c0a

**Sequence:** eighth stride of Epic 26, after `done/E26--map-cli-rigid-transforms`. Four phases, built and landed in order: new maps and groups, `apply`, project classes and `check`, prefabs. Replaces `drafts/map-cli--prefab-map`.

## Problem
The owner wants agents to build TrenchBroom maps with `postretro map` that an author then keeps editing. An agent given only the SDK built an arena on 2026-12-23 and had to leave the tool to finish it (`research.md` §Trial). No verb creates a map, a group or a linked copy, so it hand-wrote map text and edited a link id with `sed`. About half its runs were near-repeats, because one run is one operation. Its enemy spawners named no enemy, and nothing said so before a headless run. Prefabs are an anticipated need: a fixture lives in one map today, while the reference game project keeps a prefab library, places it hundreds of times in one level, and syncs it with its own code (design doc §2). When this is done, an agent takes a project from no map to a grouped, linked, checked level using verbs alone. It writes many operations as one save, learns of dead entities before it hands off, and reuses a fixture across maps as a prefab the author edits in TrenchBroom.

## Decisions

**Every phase**
- **The §Edit verbs contract holds for every new edit verb** except where a bullet below says otherwise: locks, linked groups, references, `--dry-run`, `--json`, exit statuses, lost-write record.
- **Layer placement.** All of it is TrenchBroom vocabulary, so it lives in the tool crate. The compiler does not change.

**Phase 1: new maps and groups**
- **`new` writes an empty map, Valve 220 by default** (owner, 2026-12-23); `--format standard` writes the other. It holds the header, naming the project's TrenchBroom game, and a worldspawn. An existing path refuses.
- **TrenchBroom's New Map dialog starts on Valve 220 too**, through the order of formats in the SDK's game config.
- **A map with no face takes the format its header states**, then its `mapversion`, then Valve 220. A map with faces keeps the majority rule.
- **`group` and `layer` make containers, `put` moves objects between them, `ungroup` dissolves a group.** They write the keys TrenchBroom writes, a link id on every group included. A group may start empty, so `brush` and `add --into` can fill it.
- **One brush of a brush entity takes the whole entity along** into a group or a `put`, as in TrenchBroom, and the report says so.
- **Container verbs refuse inside a linked instance**, and `put` refuses to move an object into or out of one. A whole instance may be grouped, put or ungrouped. No consumer needs nested groups carried across copies.
- **`clone --linked` is TrenchBroom's Create Linked Duplicate**: each copy shares the source group's link id. Without the flag `clone` stays Duplicate, and says when a lone group's copy comes out unlinked. Plain groups inside get link ids of their own per copy, as `clone` of an instance gives them. Anything but a whole group refuses the flag.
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
- **`lamp = <verb> …` binds what the line made, and `@lamp` selects it in later lines.** It holds the outermost objects the line added, so a cloned group is one object, and needs no `--all`. When a later line cuts one, the name holds the pieces.
- **The sigil is `@`, not `$`.** Agents write recipes through shell heredocs, where an unquoted `$lamp` expands to nothing and turns `remove $lamp class:light --all` into every light in the map.
- **`apply` takes the edit verbs that write only the recipe's map.** `new`, `merge-brushes`, read verbs, and verbs that write or span other files run alone.
- **`--dry-run` and `--json` belong to the run; every other flag belongs to its line**, `--force-lock` included, so an override covers one operation.

**Phase 3: project classes and `check`**
- **Edit verbs and `check` read the FGDs listed under `[trenchbroom] definitions`** with the engine's, as TrenchBroom does: the last declaration of a class wins. Today a project class is written with a warning, its keys unchecked, and refuses to turn or mirror. It gains the engine classes' key, value and facing rules.
- **A project FGD the tool cannot read warns, naming file and line, and its classes stay as today.** The tool's reader is stricter than TrenchBroom's, and a definition file is not the map.
- **`check <map or dir>` is a read verb that reports findings by descriptor**, each with a rule id and a severity. Exit 1 on an error, 0 on warnings alone.

| Severity | Rule |
|---|---|
| Error: the build fails, or something the author placed is lost or does nothing | The compiler refuses the map; a leak; a brush that is not a closed convex solid; an ill-typed value; a blank key its class cannot work without; a missing texture on a brush the build draws; fog volumes past the cap; two groups or layers with one `_tb_id` |
| Warning: probably a mistake | A class no FGD declares; an undeclared key; a reference nothing carries; a light inside a brush; linked instances that are no longer copies; a linked copy the author scaled or sheared, named as that; nothing in the map to test for leaks from; a key TrenchBroom drops from a group or layer |
| Warning, from phase 4 | A prefab instance that is not current; a prefab file that holds what `place` refuses |

- **The compiler speaks for itself.** `check` reports `prl-build`'s own refusal or leaks and adds no compiler stage or mode. It states that lighting, texture bake and script errors need a full build.
- **An enemy archetype name is not checked,** only that one is given: names live in the mod's scripts, which the tool does not run.
- **The agent guide and the project's `AGENTS.md` template make `check` the last step before a map is handed back.** Edits do not run it, and the build stays quiet about prefabs, so an agent that skips it hears neither.
- **Ad-hoc linked groups show in `ls` and are counted in `check`'s summary, never as a finding.**

**Phase 4: prefabs**
- **A prefab is a map file in the mod's `prefabs/` folder; an instance is a group whose name gives the prefab and its version** (owner, 2026-11-23; forms in the Boundary inventory). One flat folder makes the file name the identity, needs no search, and lets the tool find the prefab's textures as it does a map's. In this phase "instance" means that; "copy" means any group on a link.
- **The version is a digest of the prefab's content.** Saving the prefab in TrenchBroom is the release, two branches cannot claim one number, and nothing else is stored in the prefab or its instances. Cost: a name does not say which version is newer, so an old checkout can roll instances back; git is the way out.
- **An instance has one state**, the first that fits. A link takes the lowest row any of its instances reaches, because TrenchBroom spreads an edit to every copy; a copy whose name gives another prefab, or none, counts as edited.

| State | Test |
|---|---|
| No prefab | The file does not exist, holds what `place` refuses, or is of the other format |
| Current | It holds what the prefab holds now, whatever version its name gives |
| Outdated | Its content matches the digest in its own name |
| Edited | None of these |

- **The digest covers what is drawn and played**: solids, textures and their projection, entity classes, keys and values, and which keys are protected, in the prefab's frame. Protected values, groups, layers, `_tb_*` keys and the Valve rotation field stay out. Where rounding leaves doubt the instance counts as edited, since that verdict writes nothing.
- **A digest names the method that made it**, so a later method can still read an earlier one's names. A version the tool cannot read counts as edited.
- **An instance's `_tb_transformation` places the prefab's frame in the map**, the only record of where an outdated instance belongs.
- **A prefab's parameters are its protected keys.** `protect` marks a key on an entity in the prefab, as TrenchBroom's own protected properties do, and each instance then keeps its value. The entity carries a `label` unique in the prefab, which `place` and updates match it by, so `label` itself cannot be protected.
- **Prefab verbs:** `extract`, `place`, `update-prefabs`, `unlink`, `protect`, `unprotect`.
  - `extract` writes a group to a new prefab, moved so `--pivot` is its origin, and every copy on its link becomes an instance. A key any copy protects is protected in all of them and the prefab. An existing prefab refuses, and so does a group that would make a prefab `place` refuses.
  - `extract --overwrite` saves an edited instance back to its own prefab, in that prefab's frame. It refuses when the prefab has changed since that instance's version, whose changes it would drop. The prefab protects the keys the instance protects, keeps its own value for each it already protected, and loses its groups and layers. A copy off quarter turns refuses, since its corners would land off the grid; another copy on the link can be saved.
  - `place` writes an instance with the pivot at `--at`. It joins the link of a current instance in the map and brings that link's names up to date, or starts a link. It refuses while the map holds an outdated one that `update-prefabs` would rebuild, and refuses where an instance of the prefab already stands in the same place, since an agent cannot see stacked copies.
  - `update-prefabs` names one prefab, or takes `--all`, so trying something in one file cannot rewrite the rest. It rebuilds outdated links in place, keeping group ids, placement and protected values, and renames current ones whose name is behind. `--overwrite` rebuilds edited links too.
  - It reports and leaves alone every other link, one with a copy inside another linked group, and, without `--force-lock`, one with a copy in a locked region. One room or one bad prefab cannot stop a folder.
  - `unlink` gives each selected copy its own link id, and names an instance for the prefab alone, `wall_lamp`, so it is no longer one.
- **Instances at any angle are read and rebuilt**, as TrenchBroom's sync writes them. The author may turn a lamp 45° in the editor, and one such copy must not hold back its whole link, so the grid test does not bind a rebuild. `place --rotate` takes quarter turns, as `rotate` does.
- **In a Standard map an outdated copy that cannot be read back exactly counts as edited, and the report says why.** A current one is told by carrying the prefab to it. Off quarter turns, TrenchBroom's Standard texture rule loses the skew of a rotated texture or a steep slope. Valve 220 keeps it.
- **No flag rewrites or saves a copy whose place is lost or that the author scaled.** TrenchBroom resets `_tb_transformation` when it unlinks a set, and a rebuild would throw the copy to the map's origin. Its place is lost when its content, read through that key, does not overlap the prefab.
- **`rename-texture` keeps instances in step.** When its run includes the prefab, each current or outdated instance takes the digest of its renamed content as its version. Otherwise the next change to the prefab would make every instance read as edited. A run that misses the prefab warns and leaves the names.
- **Groups and layers inside a prefab file flatten in `extract` and `place`.** They organize the file for its author, and a group nested in an instance is a link the tool cannot prove. A prefab holding a group whose link id another shares, a prefab instance or a locked region refuses. `extract` judges that id in the whole map, so a group holding one copy of a wider link refuses too.
- **A prefab and its map share a format.** `place` refuses across formats and names both. `update-prefabs` leaves an instance pasted across formats alone.
- **An edit inside an instance warns and names the prefab file**, unless the key is protected. It is how an author tries a change before `extract --overwrite`.
- **No prefab problem fails a build.** An instance carries all its own brushes and entities, so it compiles without its prefab (`index.md` §2, Designers over structure), and leak checks go through the same parse. `check` and `ls` report each instance's state.

**Non-goals**
- A recipe that owns a region and replaces it when re-run (design doc §5): edits in place need no regeneration, and no project asks for it yet.
- `[map.check]` project rules, play-space queries, `compile`, `shot`: design doc §4.5–4.7, later strides.
- Refusing an edit that adds a `check` error (design doc §4.5): a map mid-build has errors by nature.
- Converting a map or prefab between formats: TrenchBroom converts on paste.
- Converting the reference game project's prefabs: its own code builds them, and `extract` makes the first file of each.
- Parameters that change a prefab's shape: a protected key sets a value, and a new shape is a new prefab.
- Renaming groups, renaming or removing layers: no trial has wanted it.
- One shared template for instances: `E22--kinematic-instancing`. Spawning prefabs at runtime: the compiled level holds none.
- `drop`, `attach`, `brush arch`, `brush trim`, `cut`: no trial has wanted them.

### Agent surface
Normative for verb names, argument order and flag names. Each line is an example of its own, not a step in one session. `// Proposed design`.

```sh
postretro map new maps/foundry.map
postretro map layer maps/foundry.map --name lighting
postretro map brush box maps/foundry.map 0,0,96..16,32,128 --texture metal/plate
postretro map add maps/foundry.map light --origin 24,16,112 label=bulb light=300 _falloff_range=512
postretro map group maps/foundry.map 'brush[0,0,96..16,32,128]' label:bulb --name wall_lamp
postretro map put maps/foundry.map group:wall_lamp --into layer:lighting
postretro map clone maps/foundry.map group:wall_lamp --linked --by 0,256,0 --count 2
postretro map push maps/foundry.map in:main_hall normal:+z 64 --all
postretro map apply maps/foundry.map runs/hall.recipe --dry-run
postretro map check maps/foundry.map --json
postretro map extract maps/foundry.map group#2 --name wall_lamp --pivot 0,16,112
postretro map protect prefabs/wall_lamp.prefab.map label:bulb light
postretro map update-prefabs wall_lamp maps/
postretro map place maps/foundry.map wall_lamp --at 0,768,112 --rotate 90 bulb.light=450
postretro map unlink maps/foundry.map group#4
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
- [ ] `group`, `layer`, `put` and `ungroup` each write what TrenchBroom 2026.2 writes for that action, keys and order alike, and unrelated objects keep their bytes.
- [ ] A group made empty takes brushes and entities through `--into`, and `clone` copies it with them.
- [ ] `group` of one brush of a two-brush door takes the door whole and reports it; so does `put`. Objects from two containers go to the first one's container, or to `--into`.
- [ ] `group` and `put` refuse on a member of a linked instance, and `put` into one refuses; each names the link. A whole instance goes through and stays linked. `put` of a group into itself or its own member refuses.
- [ ] `group`, `put` and `ungroup` refuse on an object in a locked region and name the region; with `--force-lock` they write and flag it. A locked region's own brushes refuse either way.
- [ ] After `clone --linked --count 2`, a `set` on one copy's light changes all three. Without `--linked` it changes one, and the clone's report said the copy is unlinked. `--linked` on a loose brush refuses. A plain group inside the source is in every copy, and an edit in one reaches all. `--linked` on a group that holds a linked instance refuses and names the link it would nest, though the group itself was linked to nothing (MA-2).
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
- [ ] `@row` of a `clone --count 3` of a group is three groups, not their members; after one is removed, the other two; after one is cut, its pieces and the rest; after a piece is cut again, that piece's pieces too, each with no `--all`; after all are removed, a refusal. An unbound or twice-bound name, and a name bound to a line that made nothing, refuse. `@lamp/label:bulb` selects the bulb in the group `@lamp` names, and refuses where the name holds several groups or none.
- [ ] A line that edits a locked region refuses the recipe, though another line carries `--force-lock`.
- [ ] The report compares the first map with the last: an object added then removed is absent. `--json` also gives each bound name's final descriptors.
- [ ] A map changed on disk during the run is not written. One lost-write record covers the recipe. An empty recipe writes nothing and exits 0.
- [ ] Measured and reported: a 200-line recipe on the largest dev map and on the edit verbs' stress fixture, wall time and peak memory, against the same lines run singly.

**Project classes and `check`**
- [ ] With a project FGD whose class inherits an engine base, `add` and `set` accept its keys, refuse an undeclared one and an ill-typed value, and `rotate` turns its facing. Outside the project the same map behaves as today.
- [ ] A class the project redeclares takes the project's keys. An FGD with a syntax error warns with file and line, and the edit writes.
- [ ] One fixture per `check` rule reports that rule, by descriptor, at its severity; a clean fixture reports none. A blank `archetype` is an error and a set one is not, whatever it names. An ad-hoc linked group is no finding; the summary counts it and `ls` shows it as linked. A texture with no PNG is an error on a world brush and on a `fluid_volume`, whose surface draws, and nothing on a `trigger_volume`. A linked copy scaled in TrenchBroom is named as scaled, not as changed.
- [ ] The errors `check` reports over `content/dev/maps` equal a list in the test, each entry confirmed a fault of that map when it was written. The test is `#[ignore]`-gated and run by hand before phase 3 lands, since it compiles every dev map.
- [ ] A map with warnings only exits 0; one error exits 1; a file that does not parse exits 2. Over a directory each finding carries its file. A clean result says which errors only a full build finds.
- [ ] A light missing a required key and a map with a hole each report the compiler's own finding. A prefab file is not run through the compiler: it gets every other rule, and no warning that leaks were not tested. A map with no point entity warns that leaks were not tested, and exits 0 if nothing else is wrong.
- [ ] The agent guide and the `AGENTS.md` template each name `check` as the step before handing a map back.

**Prefabs**
- [ ] `extract` of one of three linked copies, one turned and one mirrored, leaves three current instances where the copies stood, drawing the same. `place` at the same pivot reproduces the group. A key one copy protected is a parameter afterwards.
- [ ] `extract` to an existing prefab, or under a name the inventory below does not allow, refuses with nothing written. With `--overwrite`, an edited instance turned 90° becomes the prefab, in the prefab's frame, and its link current, and other maps' instances read as outdated and update in place; the prefab keeps its protected keys' values. It refuses when the prefab changed since the instance's version, on a copy turned 45° (its unturned sibling saves, and the 45° copy is then current), and on a group that is no instance of that prefab. `--dry-run`, and a map that is read-only or changed on disk since it was read, write neither file. When the map's write fails after the prefab's, the message names the prefab written, and after a plain `extract` says to delete it before a retry (MA-5).
- [ ] Instances placed, turned and mirrored by the tool, and moved, turned 45° and saved by TrenchBroom, each read as current, in both formats, and `update-prefabs` on them writes nothing. In a Standard map, an outdated copy at 45° with a rotated wall texture reads as edited, and the report names the texture rule; `--overwrite` rebuilds it, and it then reads as current. The prefabs hold a door, a spot light with a `mangle` and a worldspawn key of their own; another holds one light and no brush. A prefab TrenchBroom opens and saves with no edit leaves its instances current (MA-7).
- [ ] An instance holding a `player_spawn` with no facing key reads as current after `rotate` by 90, and again after a turn back. An outdated one so turned reads as outdated.
- [ ] A moved brush, a changed texture, a shifted offset, a changed unprotected key and a key protected on the instance alone each read as edited. A changed protected value, a rewritten rotation field and a moved instance do not.
- [ ] After a prefab gains a brush and drops a light, `update-prefabs` rebuilds every outdated instance in its place, one turned 45° included (in a Standard map, with unrotated texture on upright walls), with its group ids and protected values. The copies stay linked. Two links of the prefab in one map both update, and an instance inside a plain group or a layer stays there. The same update run on two branches writes the same instance name. `update-prefabs <name>` leaves another prefab's outdated instances alone; `--all` updates both; neither given is a bad argument. A name that no prefab file and no instance has refuses, with close matches.
- [ ] A key the prefab newly protects takes the prefab's value on update; one it stops protecting loses the instance's. So does a protected entity the prefab relabels or drops. The report names each instance's value that an update did not keep (MA-8).
- [ ] Over a folder, an edited link, one with no prefab, one whose prefab `place` would refuse, one with a copy inside another linked group and one in a map of the other format stay as they are and the rest update. The report lists every instance with its state, `--dry-run` alike, and gives each link left alone its reason and the way out; for one inside another linked group, that group is the one to `unlink`. The run exits 0. A map that cannot be read or written stops the run before any is written, and a map two paths reach updates once.
- [ ] One edited copy in a link of four leaves all four alone, and so does one renamed in the editor; `--overwrite` rebuilds all four (MA-6). An instance whose name carries no version, or an unknown method's, reads as edited; one that holds what the prefab holds is current and gets its name. `place` joining such a link gives every copy the name. In a prefab of one light and no brush, an instance whose light changed colour where it stands is rebuilt by `--overwrite`, not taken for lost.
- [ ] With one instance of a link in a locked region, `update-prefabs` leaves the whole link alone, names the region and updates the rest; `extract` and `extract --overwrite` refuse and write no file. With `--force-lock` each changes every copy and flags that one. `place` into a locked region refuses (MA-3).
- [ ] `rename-texture` over the maps and the prefab leaves current instances current and outdated ones outdated, with versions to match, where both textures are one size. Where the sizes differ, an instance whose offsets a motion had wrapped reads as outdated, and `update-prefabs` rebuilds it. Prefabs are written before maps, so when a write fails partway `update-prefabs` completes the rename and never undoes it (MA-9). A brush then added to the prefab updates both. Run over the maps alone, it warns and the instances read as edited.
- [ ] An edited instance whose `_tb_transformation` TrenchBroom reset, then moved, and one the author scaled, stay as they are under `update-prefabs --overwrite`, and `extract --overwrite` refuses them. Each is named with its reason.
- [ ] `place` refuses a prefab with a protected entity lacking a unique label, a protected `label`, a shared link id, an instance or a locked region, naming each; `check` on that file warns of the same, and `protect` refuses `label`. A plain group in the prefab flattens. `extract` of a group with such an entity, or holding one copy of a link that reaches outside it, refuses and writes neither file.
- [ ] `protect` writes the key into `_tb_protected_properties` as TrenchBroom does, a key holding `;` or `\` escaped, and every verb reads it back so; `unprotect` of the last one removes the property. `place` then takes that key as a parameter.
- [ ] `place … bulb.light=450` sets that instance alone; a key the prefab does not protect refuses, and so does a label it lacks.
- [ ] `place` joins a current link, starts its own beside an edited one, refuses beside an outdated one naming `update-prefabs`, starts its own beside one `update-prefabs` leaves alone, and refuses a prefab of the other format. Run twice, the second time with another parameter value, it refuses and names the instance there. After TrenchBroom regroups a prefab's objects and changes nothing else, instances still read as current, and `place` joins their link with members in their order: a `set` on one copy's light then reaches all (MA-4).
- [ ] `unlink` of two of four copies leaves two linked and two each on its own; an unlinked instance is named for the lamp alone, and no longer counts as one.
- [ ] A `set` of an unprotected key inside an instance writes, and warns naming the prefab file; of a protected key, no warning.
- [ ] A map holding outdated, edited and orphaned instances builds to the same `.prl` with and without its prefab files, and `leaks` runs on it. `ls` gives each instance's state.

**Agent surface**
- [ ] Grep gate: the diff touches no non-test file under the compiler, level-format or engine crates.
- [ ] The guide's examples, the block and the recipe above included, run in its test against fixture maps and exit as marked, 0 where unmarked. Each phase adds its own lines.

### Manual
- [ ] Owner, TrenchBroom 2026.2: a map from `new`, one holding each container verb's output, and one with placed instances open without notices; a save with no edit changes only the `// Generator:` line. Editing one `clone --linked` copy changes the others. New Map preselects Valve.
- [ ] Owner, before phase 4 is built: protect `light` on a linked lamp in every copy, change it in the first, save. The other copies keep their values, as TrenchBroom's source says; the check of 2026-12-02 saw them change (design doc §10). If they change, stop: protected keys cannot be parameters.
- [ ] Owner: open a prefab, change it, save; `update-prefabs` carries the change to two maps. Edit an instance's protected light; it survives the next update. Turn one instance 45°, edit another, save, and `ls` calls the link edited.
- [ ] A fresh agent repeats the 2026-12-23 trial (`research.md` §Trial) with the new bundle: no hand-written map text, `check` clean, runs and refusals recorded beside the first trial's. Then it turns the lamp into a prefab and places it in a second map.

## Path
- **Phase 2 shape:** a chain of the existing sessions. Each line's finished text is parsed again and takes over the previous tree's node ids, so every verb keeps planning against "the map as read" and the final report pairs by id. Rival: make every verb and postcondition plan against a live tree.
- **Its risk is speed.** Design doc §6.2 chose the edit model to avoid a parse per operation, and a chain pays it (`research.md` §Phase 2 facts). Measure after the first slice, and bring the owner the figure before building the rest if a recipe at stress size takes minutes.
- **First slice of phase 2:** `brush box`, `clip`, then `push` on a piece, chained and compared with single runs. It falsifies the claim that ids and bytes survive the chain.
- **First slice of phase 4:** the digest, over instances TrenchBroom itself moved, turned to 45° and saved, in both formats, with rotated textures and a steep slope among them; the owner makes those maps if none can be produced here. If they cannot be told from edited ones, stop for the owner before any prefab verb.
- `prl-build`'s leak mode parses the map before it floods, so one run gives `check` both the refusal and the leaks.
- Seams: verbs open their own file and `Session::conclude` saves, so both ends need a split. `Opening` can hold an in-memory document. `GroupIds` seeds new ids from the file text.
- `select` takes candidates from the first descriptor only. A union gathers from each and keeps filters as they are. `Matcher::Group`, `Layer` and `InsideAny` test ancestors, which is what `members:` needs.
- `Fgd::resolve` fails on a duplicate class and on an undeclared base, so files merge before it runs. `fgd::engine()` is read as a static at each consumer.
- `save` cannot create a file: `new` and `extract` need that path. `extract` writes the prefab before the map, so a failure between them leaves an unused prefab.
- `rename-texture`'s batch save is the seam for `update-prefabs`.
- The docs that change: `docs/map-agent-guide.md`, `docs/level_design.md`, `docs/changelog.md`, `sdk/templates/AGENTS.md`.

## Open questions
- Which keys each class cannot work without — **delegated**: read from the compiler's and engine's readers, pinned by a test against the FGD.
- How the digest rounds geometry and texture projection — **delegated**: the first slice of phase 4 settles it.
- Whether `check` also prints the compiler's warnings — **delegated**.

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
