# E26--map-cli-authoring — phases 1 to 3

Built, and on `main` since 2026-12-25. Their part of the contract, moved out of `index.md` with its meaning unchanged; what the landings made false is gone. "Today" means before the phase.

It stays in force: phase 4 builds on it. `index.md` holds the Problem, the Decisions and rows for every phase, and phase 4. `plan.md` holds the proof of each row.

## Decisions

**Phase 1: new maps and groups**
- **`new` writes an empty map, Valve 220 by default** (owner, 2026-12-23); `--format standard` writes the other. It holds the header, naming the project's TrenchBroom game, and a worldspawn. An existing path refuses.
- **TrenchBroom's New Map dialog starts on Valve 220 too**, through the order of formats in the SDK's game config.
- **A map with no face takes the format its header states**, then its `mapversion`, then Valve 220. A map with faces keeps the majority rule.
- **`group` and `layer` make containers, `put` moves objects between them, `ungroup` dissolves a group.** They write the keys TrenchBroom writes, among them a link id on every group. `ungroup` of a linked copy also cuts the links inside it, as `unlink` does; TrenchBroom leaves them, which can freeze the copies left behind. A group may start empty, so `brush` and `add --into` can fill it.
- **An edit that changes which mover a light rides reports it**, whatever the verb. The compiler gives a group's dynamic lights to that group's one named `kinematic_mover` (`done/E22--group-recognition`), so a door added to a hall's group takes the hall's lamps along. The tool compares the map as read with the result, so a recipe reports it once. A light the edit adds counts as riding nothing before, unless it is a copy that rides the copy of its own mover. The report names the light, its mover before and after, and the way out: a group of its own for the mover and what should ride it, or `carrier` where the light should ride another mover.
- **One brush of a brush entity takes the whole entity along** into a group or a `put`, as in TrenchBroom, and the report says so.
- **Container verbs refuse inside a copy that shares its link with another**, and `put` refuses to move an object into or out of one. A whole copy may be grouped, put or ungrouped. No trial has wanted a group made or dissolved inside a linked copy.
- **`clone --linked` is TrenchBroom's Create Linked Duplicate**: each copy shares the source group's link id. Without the flag `clone` stays Duplicate, and says so when the copy of a group alone on its link comes out unlinked. Anything but a whole group refuses the flag.
- **A plain group inside a linked group is copied and edited with it.** Each inner group shares one link id across the copies, as TrenchBroom writes it. An inner link, at any depth, held once in every copy of an outer link, and nowhere else, belongs to that link and does not nest. `clone` of a linked copy does the same.
- **`unlink` gives each selected copy a link id of its own, and a new id to each link inside it**, so nothing in the copy follows anything outside, and groups linked to each other inside it stay so. It is how one copy may differ. The report names each inner link it cut.
- **Inside a linked copy `unlink` lands in every copy**, as any edit does: the matching groups share the new id, so the inner link belongs to the outer one again. That makes it the way past every link that nests, and the outer copies stay linked. A group that already only follows its outer link is left as it is, and the report names the outer group as the one to `unlink`.
- **A copy TrenchBroom turned still counts as a copy.** TrenchBroom snaps a face's three stated points by up to 0.001, ten times the slack of the tool's proof, so a turned box can refuse every edit. A face also matches where its stated points do, to within twice that snap (turns add up), for edits, `check` and rebuilds alike.
- **`group:`, `layer:` and `link:` select the containers themselves; `members:<name glob>` selects what a matching group or layer holds.** All three selected members before. Pre-stable, so the old meaning went without an alias.
- **Beside `group:`, `layer:`, `link:`, `kind:group` or `kind:layer`, the terms `in:` and `bounds:` match a group or layer that holds a matching object.** Alone they match none, as today, so `remove in:hall` cannot take a group that reaches outside the hall.
- **Several descriptors select all they name; filter terms still narrow the result.** Two descriptors of different objects selected nothing before, so a set of brushes cannot be named. A descriptor that matches nothing refuses, whatever the others match.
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
- **Edit verbs and `check` read the FGDs listed under `[trenchbroom] definitions`** with the engine's, as TrenchBroom does: the last declaration of a class wins. Before, a project class was written with a warning, its keys unchecked, and refused to turn or mirror. It gains the engine classes' key, value and facing rules.
- **A project FGD the tool cannot read warns, naming file and line, and its classes stay as today.** The tool's reader is stricter than TrenchBroom's, and a definition file is not the map.
- **`check <map or dir>` is a read verb that reports findings**, each with a rule id and a severity, and by descriptor for the tool's own rules. Exit 1 on an error, 0 on warnings alone.

| Severity | Rule |
|---|---|
| Error: the build fails, or the tool itself finds something placed that is lost or does nothing | The compiler refuses the map; a leak; a brush that is not a closed convex solid; an ill-typed value; a key the engine needs and the compiler does not ask for; a missing texture on a brush the build draws; fog volumes past the cap; two groups or layers with one `_tb_id` |
| Warning: probably a mistake | A class no FGD declares; an undeclared key; a reference nothing carries; a light inside a brush; linked instances that are no longer copies; a linked copy the author scaled or sheared, named as that; nothing in the map to test for leaks from; a key TrenchBroom drops from a group or layer |

- **The compiler speaks for itself.** `check` reports `prl-build`'s own refusal or leaks and adds no compiler stage or mode. It states that lighting, texture bake and script errors need a full build.
- **`check` relays the compiler's warnings as warnings, each distinct one once with a count.** The line keeps the compiler's words, with a descriptor where it gives an entity number or an origin. Left out are a fault the tool reports itself, and a notice that an absent key takes its default: those are most of the lines, and nothing is wrong.
- **Four engine classes need keys the compiler lets pass**, and only these are the tool's to test: `archetype` and `count` on `entity_spawner`, `model` on `prop_mesh`, `weapon` on `projectile_trap`, each absent or blank; and a blank `entity_class` on `player_spawn`. A `count` of `0` is a spawner turned off, and no finding.
- **Names of archetypes, weapons and models are not looked up,** only that one is given: they live in the mod's scripts and assets, which the tool does not run.
- **The agent guide and the project's `AGENTS.md` template make `check` the last step before a map is handed back.** Edits do not run it, and the build stays quiet about prefabs, so an agent that skips it hears of no dead entity and no stale prefab.
- **Ad-hoc linked groups show in `ls` and are counted in `check`'s summary, never as a finding.**

**Non-goals**
- A recipe that owns a region and replaces it when re-run (design doc §5): edits in place need no regeneration, and no project asks for it yet.
- `[map.check]` project rules, play-space queries, `compile`, `shot`: design doc §4.5–4.7, later strides.
- Refusing an edit that adds a `check` error (design doc §4.5): a map mid-build has errors by nature.
- `drop`, `attach`, `brush arch`, `brush trim`, `cut`: no trial has wanted them.

## Acceptance

### Automated
**New maps and groups**
- [x] `new` then `brush room` then `add player_spawn` gives a map that parses as Valve 220 throughout and builds. With `--format standard`, Standard throughout.
- [x] `new` on an existing path refuses and leaves the file as it was, `--dry-run` alike. A `new` map names the game `postretro.toml` sets, and `Postretro` with no project.
- [x] The SDK's game config and the one `trenchbroom install` generates list Valve before Standard.
- [x] The first `brush` run in a faceless map writes the header's format; with no header, the `mapversion`'s; with neither, Valve 220. A map of mostly Standard faces under a Valve header still gets Standard faces.
- [x] `group`, `layer`, `put` and `ungroup` each write what TrenchBroom 2026.2 writes for that action, keys and order alike, and unrelated objects keep their bytes. `ungroup` differs in one case: a linked copy's inner groups take new ids, and the copies left still take edits.
- [x] `group` of a dynamic light with one named `kinematic_mover` reports that the light now rides it; `ungroup` reports that it no longer does, and so does `put` of a second mover, named or not, into the group. `add` of a door beside the light, `add` of a light beside the door, and a `set` that names the one mover there report that the light now rides; a `clone` of the mover inside its group reports that it no longer does, and so does a `clone` of a loose mover that a loose light's `carrier` names. With the door in a group of its own inside the hall's, the hall's lamps ride nothing; from phase 3, `check` finds nothing. `group` of a light with its own `carrier`, of a baked light, or of a light with no mover beside it reports nothing.
- [x] A group made empty takes brushes and entities through `--into`, and `clone` copies it with them.
- [x] `group` of one brush of a two-brush door takes the door whole and reports it; so does `put`. Objects from two containers go to the first one's container, or to `--into`.
- [x] `group` and `put` refuse on a member of a linked instance, and `put` into one refuses; each names the link. A whole instance goes through and stays linked. `put` of a group into itself or its own member refuses.
- [x] `group`, `put` and `ungroup` refuse on an object in a locked region and name the region; with `--force-lock` they write and flag it. A locked region's own brushes refuse either way.
- [x] After `clone --linked --count 2`, a `set` on one copy's light changes all three. Without `--linked` it changes one, and the clone's report said the copy is unlinked. `--linked` on a loose brush refuses. A plain group inside the source, and one inside that, are in every copy. An edit in one reaches all, and a move of the inner group moves each copy's inner `_tb_transformation` with it. The same holds after `clone` of such a copy, after `clone` of the inner group itself, which adds one to every copy under one new shared link id, and when every copy's inner group holds one shared link id, as TrenchBroom saves it. `--linked` on a group that holds one copy of a wider link refuses and names that link, though the group itself was linked to nothing (MA-2), and so does one that holds four lamps on one link, all inside it.
- [x] `unlink` of two of four copies leaves two linked and two each on its own; a `set` in one of those changes it alone. After TrenchBroom's Separate on one of three copies that hold a group, an edit in any of the three refuses naming `unlink` of that inner group. Once it is run, on whichever copy, an edit in the separated copy changes that one alone, and an edit in one left behind reaches both of those. After Separate on one of two, the inner groups are a sound link of their own: the edit writes and the report lists both. `unlink` of one of two linked rooms, each holding four lamps on one link, leaves four lamps linked in each room and none across, and names the link it cut. After an author's Duplicate of a shelf inside a linked room, edits refuse; `unlink` of one of the shelves lands in every room, and the rooms stay linked and take edits again. Where a shelf and a bracket were both duplicated, `unlink` of each writes, in either order, and edits go through after the second. `unlink` of a lone plain group inside a linked room writes nothing and names the room.
- [x] A linked copy of a 64-unit box stated by points one unit apart, turned 45° about a point 577 units away with TrenchBroom's snap applied, takes an edit in every copy; from phase 3, `check` finds nothing in it. A copy with one point moved by 1/8 unit is no copy.
- [x] `clone group:lamp` copies the group, `link:<id>` selects each instance once, `layer:props` selects the layer, and `members:lamp` and `members:props` select what each holds, nested objects included. `group:lamp class:light` selects nothing, and the refusal names `members:`.
- [x] Two brush descriptors select both brushes with no `--all`; with a `texture:` term, only the one holding it. One right and one mistyped descriptor refuse and name the mistyped one. Two descriptors of one object select it once. One descriptor that names several, like a shared label, still needs `--all`.
- [x] `group:lamp in:hall` selects the lamps that hold an object in the hall, one reaching outside included; `in:hall` alone still selects members only.
- [x] `push` with `normal:+z` and a region moves upward faces only; a sloped face matches no axis.
- [x] `--origin=-320,320,24` and `--origin -320,320,24` write the same bytes.

**`apply`**
- [x] For a recipe covering every verb `apply` takes, the file equals the one the same commands write run singly, comments and `~N` descriptors included. The same recipe with CRLF line ends writes the same bytes, and a quoted value with spaces and a word like `group#2` read as a shell reads them.
- [x] A line can select, reshape, move and remove what an earlier line added, cut or turned.
- [x] A refusal on the last line writes nothing, names the line and exits 1. A malformed line exits 2 before any line runs. A line carrying `--dry-run` or `--json` is malformed. A verb `apply` does not take refuses and says to run it alone.
- [x] A name changed on one line and its reference repaired on the next writes; left unrepaired, the recipe refuses and names the reference. A light added invalid and completed later writes; left invalid, it refuses. So does a name one line adds, a second refers to and a third drops, and a name renamed twice, the first time alone with `--with-refs`. A reference already dangling before the run does not refuse (MA-1).
- [x] `@row` of a `clone --count 3` of a group is three groups, not their members; after one is removed, the other two; after one is cut, its pieces and the rest; after a piece is cut again, that piece's pieces too, each with no `--all`; after all are removed, a refusal. An unbound or twice-bound name, and a name bound to a line that made nothing, refuse. `@lamp/label:bulb` selects the bulb in the group `@lamp` names, and refuses where the name holds several groups or none. A brush bound inside a linked copy can be cut by name: the cut lands in every copy, and the name holds the named copy's pieces.
- [x] A line that edits a locked region refuses the recipe, though another line carries `--force-lock`.
- [x] The report compares the first map with the last: an object added then removed is absent, and a light whose mover the recipe changes is reported once, or not at all when a later line changes it back. `--json` also gives each bound name's final descriptors.
- [x] A map changed on disk during the run is not written. One lost-write record covers the recipe. An empty recipe writes nothing and exits 0.
- [x] Measured and reported: a 200-line recipe on the largest dev map and on the edit verbs' stress fixture, wall time and peak memory, against the same lines run singly.

**Project classes and `check`**
- [x] With a project FGD whose class inherits an engine base, `add` and `set` accept its keys, refuse an undeclared one and an ill-typed value, and `rotate` turns its facing. Outside the project the same map behaves as today.
- [x] A class the project redeclares takes the project's keys. An FGD with a syntax error warns with file and line, and the edit writes.
- [x] One fixture per `check` rule reports that rule at its severity, by descriptor where the rule is the tool's; a clean fixture reports none. A spawner with no `count`, or with a blank `archetype`, is an error; one whose `count` is `0` is not, nor one whose `archetype` names nothing. A `prop_mesh` with no `model`, a `projectile_trap` with no `weapon` and a `player_spawn` with a blank `entity_class` are errors; a `player_spawn` without that key is not. A blank value on a number key reads as unset, as the compiler reads it, and is no finding: `style` on a light. An ad-hoc linked group is no finding; the summary counts it and `ls` shows it as linked. A texture with no PNG is an error on a world brush and on a `fluid_volume`, whose surface draws, and nothing on a `trigger_volume`. A linked copy scaled in TrenchBroom is named as scaled, not as changed.
- [x] The errors `check` reports over `content/dev/maps` equal a list in the test, each entry confirmed a fault of that map when it was written. The test is `#[ignore]`-gated and run by hand before phase 3 lands, since it compiles every dev map.
- [x] A map with warnings only exits 0; one error exits 1; a file that does not parse exits 2. Over a directory each finding carries its file. A clean result says which errors only a full build finds.
- [x] A light missing a required key and a map with a hole each report the compiler's own finding. A map with no point entity warns that leaks were not tested, and exits 0 if nothing else is wrong. Two unnamed `trigger_volume`s with no target show the compiler's warning once, with a count of two, though the caller's environment holds `RUST_LOG=error`; two lights without `_color` show nothing. A warning that gives an entity number names the entity, and two groups with one `_tb_id` show as the error alone.
- [x] The agent guide and the `AGENTS.md` template each name `check` as the step before handing a map back.

### Manual
- [x] After phase 3 and before phase 4 is planned: a fresh agent repeats the 2026-12-23 trial (`research.md` §Trial) with the new bundle: no hand-written map text, `check` clean, runs and refusals recorded beside the first trial's. The owner sees what it shows about prefabs before phase 4 starts.
