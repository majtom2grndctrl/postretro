# E26--map-cli-authoring

Brief · resumable · Epic 26 · reads: `context/lib/build_pipeline.md` §Map editing, §Read surface, §Edit verbs, §Custom FGD, §Source-format neutrality · `context/research/map-editor-cli.md` §4.2, §4.4, §4.5, §4.8, §5, §7 · `docs/map-agent-guide.md` · research: `research.md` · read at f802b3cd

**Sequence:** eighth stride of Epic 26, after `done/E26--map-cli-rigid-transforms`. Four phases, built and landed in order: new maps and groups, `apply`, project classes and `check`, prefabs. Replaces `drafts/map-cli--prefab-map`.

## Problem
The owner wants agents to build TrenchBroom maps with `postretro map` that an author then keeps editing. An agent given only the SDK built an arena on 2026-12-23 and had to leave the tool to finish it (`research.md` §Trial). No verb creates a map, a group or a linked copy, so it hand-wrote map text and edited a link id with `sed`. About half its runs were near-repeats, because one run is one operation. Its enemy spawners named no enemy, and nothing said so before a headless run. A fixture it built lives in one map, because nothing carries a group between maps; the reference game project holds 115 prefabs, 481 instances in one level, and its own code to sync them (design doc §2). When this is done, an agent takes a project from no map to a grouped, linked, checked level using verbs alone. It writes many operations as one save, learns of dead entities before it hands off, and reuses a fixture across maps as a prefab the author edits in TrenchBroom.

## Decisions

**Every phase**
- **The §Edit verbs contract holds for every new edit verb** except where a bullet below says otherwise: locks, linked groups, references, `--dry-run`, `--json`, exit statuses, lost-write record.
- **Layer placement.** All of it is TrenchBroom vocabulary, so it lives in the tool crate. The one compiler change is the prefab rules, in the `format/` adapter (`build_pipeline.md` §Source-format neutrality).

**Phase 1: new maps and groups**
- **`new` writes an empty map, Valve 220 by default** (owner, 2026-12-23); `--format standard` writes the other. It holds the header, naming the project's TrenchBroom game, and a worldspawn. An existing path refuses.
- **A map with no face takes the format its header states**, then its `mapversion`, then Valve 220. Today it takes Standard, so the first `brush` run in an empty Valve map writes faces TrenchBroom refuses to load. A map with faces keeps the majority rule.
- **`group` and `layer` make containers, `put` moves objects between them, `ungroup` dissolves a group.** They write the keys TrenchBroom writes, a link id on every group included. A group may start empty, so `brush` and `add --into` can fill it. Selecting one brush of a brush entity takes the whole entity, as TrenchBroom does, and the report says so.
- **Container verbs refuse inside a linked instance**, and `put` refuses to move an object into or out of one. A whole instance may be grouped, put or ungrouped. No consumer yet needs nested groups carried across copies.
- **`clone --linked` is TrenchBroom's Create Linked Duplicate**: each copy shares the source group's link id. Without the flag `clone` stays Duplicate, and says when a lone group's copy comes out unlinked. Anything but a whole group refuses the flag.
- **Several descriptors select all they name; filter terms still narrow the result.** Two descriptors of different objects select nothing today, so a set of brushes cannot be named. A descriptor that matches nothing refuses, whatever the others match. Naming objects one by one is not ambiguity, so descriptors that each name one object need no `--all`.
- **`normal:<±x|±y|±z>` filters faces.** A face selection by region or bounds takes every side of each brush, so a `push` meant for ceilings inflates walls.
- **Options also read as `--name=value`.** A negative coordinate makes that the form agents type.

**Phase 2: `apply`**
- **A recipe is a flat text file of edit verbs, one a line, for one map.** A line is the command without `postretro map` and without the map path, quoted as a shell quotes. `#` opens a comment line. No variables from outside, loops or conditions: whatever writes the recipe holds the logic (design doc §5, §8).
- **Each line sees the map the previous line left.** This departs from "selections resolve once, against the file as read" (§Edit verbs), which becomes a rule per line. The result is byte for byte what running the lines one at a time would write, wherever each of those runs would succeed.
- **One refusal anywhere writes nothing.** The report names the line. The run stops there, since later lines depend on it.
- **References and the light check are judged once, on the finished map.** A rename one line makes and a later line repairs is a sound recipe. Locks, linked groups and grid stay per line.
- **`name = <verb> …` binds what the line made, and `$name` selects it in later lines.** It holds the outermost objects the line added, so a cloned group is one object. Generated ids and `~N` suffixes cannot be known when the recipe is written.
- **`apply` takes every verb that edits one map and nothing else.** `new`, `merge-brushes`, `rename-texture` and the prefab verbs that write a second file run alone.
- **`--dry-run` and `--json` belong to the run; every other flag belongs to its line**, `--force-lock` included, so an override covers one operation.

**Phase 3: project classes and `check`**
- **Edit verbs and `check` read the FGDs listed under `[trenchbroom] definitions`** with the engine's, as TrenchBroom does: the last declaration of a class wins. Today a project class is written with a warning, its keys unchecked, and refuses to turn or mirror. It gains the engine classes' key, value and facing rules.
- **A project FGD the tool cannot read warns, naming file and line, and its classes stay as today.** The tool's reader is stricter than TrenchBroom's, and a definition file is not the map.
- **`check <map or dir>` is a read verb that reports findings by descriptor**, each with a rule id and a severity. Exit 1 on an error, 0 on warnings alone.

| Severity | Rule |
|---|---|
| Error: the build fails, or something the author placed is lost | The compiler refuses the map; a leak; a brush that is not a closed convex solid; an ill-typed value; a blank key its class cannot work without; a missing texture; fog volumes past the cap; two groups or layers with one `_tb_id` |
| Warning: probably a mistake | A class no FGD declares; an undeclared key; a reference nothing carries; a light inside a brush; linked instances that are no longer copies; a key TrenchBroom drops from a group or layer |

- **The compiler speaks for itself.** `check` runs `prl-build`'s leak mode, which parses the map first, and reports its refusal or its leaks. It adds no compiler stage or mode, and states that lighting, texture bake and script errors need a full build.
- **An enemy archetype name is not checked,** only that one is given: names live in the mod's scripts, which the tool does not run.

**Phase 4: prefabs**
- **A prefab is a `<name>.prefab.map` file under the mod, and an instance is a linked group named `prefab:<name>@<version>`** (owner, 2026-11-23). The file name is the identity, unique in the mod; the suffix is the only registry. `prefabs/` is the default home.
- **A prefab's parameters are its protected keys.** `protect` marks a key on an entity in the prefab, using TrenchBroom's own protected properties, and each instance then keeps its own value. A protected entity carries a `label` unique in the prefab, which `place` and updates match it by. This replaces the draft's parameter list, which would restate what the editor already stores.
- **The prefab file records a digest of each released version; instances record nothing.** `release-prefab` raises the version and writes the digest to worldspawn keys. An instance that differs from its version's digest was edited by hand. The draft put a fingerprint on an entity inside each instance, which needs a carrier entity, travels through TrenchBroom's sync, and reaches the compiled level.
- **The digest compares what is drawn and played**: solids, textures and their projection, entity keys, in the prefab's frame. Protected values, `_tb_*` keys and the Valve rotation field stay out. Where rounding leaves doubt the instance counts as edited, since that verdict writes nothing.
- **Prefab verbs:** `extract`, `place`, `update-prefabs`, `release-prefab`, `unlink`, `protect`, `unprotect`.
  - `extract` writes a group to a new prefab at version 1, moved so `--pivot` is its origin. Every copy sharing its link becomes an instance.
  - `place` writes an instance of the released version. It joins the link of instances already in the map, and refuses while those are at another version.
  - `update-prefabs` rebuilds outdated instances in place, keeping ids, placement and protected values. It judges a link as a whole, because TrenchBroom spreads an edit to every copy. An edited, newer or orphaned link is reported and left alone; `--overwrite` replaces an edited one.
  - `unlink` gives each selected copy its own link id and drops a `prefab:` prefix.
  - A prefab changed since its release refuses `place` and `update-prefabs`, and names `release-prefab`.
- **An edit inside an instance warns and names the prefab file.** It is legitimate before an `extract`, and `update-prefabs` will not overwrite it silently.
- **`prl-build` errors on an instance with no prefab, one newer than its prefab, or two prefabs of one name, and warns on an outdated one.** It looks for prefab files only when a map holds an instance. Ad-hoc linked groups compile as today (owner, 2026-11-23).
- **A prefab holds no linked group, prefab instance or locked region.** The tool proves no nested link (`done/E26--map-cli-rigid-transforms`).

**Non-goals**
- A recipe that owns a region and replaces it when re-run (design doc §5): edits in place need no regeneration, and no project asks for it yet.
- `[map.check]` project rules, play-space queries, `compile`, `shot`: design doc §4.5–4.7, later strides.
- Refusing an edit that adds a `check` error. An agent runs `check` when it is done.
- Limits on a prefab's rotations: the draft's list has no reader but the compiler rule that would enforce it.
- Prefabs at runtime, and one shared template for instances: `E22--kinematic-instancing`.
- `drop`, `attach`, `brush arch`, `brush trim`, `cut`: no trial has wanted them.

### Agent surface
Normative for verb names, argument order and flag names. `// Proposed design`.

```sh
postretro map new maps/foundry.map
postretro map layer maps/foundry.map --name lighting
postretro map brush box maps/foundry.map 0,0,96..16,32,128 --texture metal/plate
postretro map add maps/foundry.map light --origin 24,16,112 label=bulb light=300 _falloff_range=512
postretro map group maps/foundry.map 'brush[0,0,96..16,32,128]' label:bulb --name wall_lamp
postretro map put maps/foundry.map group#2 --into layer#1
postretro map clone maps/foundry.map group#2 --linked --by 0,256,0 --count 2
postretro map push maps/foundry.map in:main_hall kind:face normal:+z 64 --all
postretro map apply maps/foundry.map runs/hall.recipe --dry-run
postretro map check maps/foundry.map --json
postretro map extract maps/foundry.map group#2 --to prefabs/wall_lamp.prefab.map --pivot 0,16,112
postretro map protect prefabs/wall_lamp.prefab.map label:bulb light
postretro map release-prefab prefabs/wall_lamp.prefab.map
postretro map update-prefabs maps/
postretro map place maps/foundry.map wall_lamp --at 0,768,112 --rotate 90 bulb.light=450
postretro map unlink maps/foundry.map group#4
```

```
# runs/hall.recipe
lamp = group --name sconce
brush box 0,0,0..8,16,24 --texture metal/plate --into $lamp
add light --origin 12,8,12 light=300 _falloff_range=512 --into $lamp
row = clone $lamp --linked --by 128,0,0 --count 5
rotate $row 180 --about 512,384,0 --all
```

## Acceptance

### Automated
**New maps and groups**
- [ ] `new` then `brush room` then `add player_spawn` gives a map that parses as Valve 220 throughout and builds. With `--format standard`, Standard throughout.
- [ ] `new` on an existing path refuses and leaves the file as it was, `--dry-run` alike. A `new` map names the game `postretro.toml` sets, and `Postretro` with no project.
- [ ] The first `brush` run in a faceless map writes the header's format; with no header, the `mapversion`'s; with neither, Valve 220. A map of mostly Standard faces under a Valve header still gets Standard faces.
- [ ] `group`, `layer`, `put` and `ungroup` each write what TrenchBroom 2026.2 writes for that action, keys and order alike, and unrelated objects keep their bytes.
- [ ] A group made empty takes brushes and entities through `--into`, and `clone` copies it with them.
- [ ] `group` of one brush of a two-brush door takes the door whole and reports it. Objects from two containers go to the first one's container, or to `--into`.
- [ ] `group` and `put` refuse on a member of a linked instance, and `put` into one refuses; each names the link. A whole instance goes through and stays linked. `put` of a group into itself or its own member refuses.
- [ ] After `clone --linked --count 2`, a `set` on one copy's light changes all three. Without `--linked` it changes one, and the clone's report said the copy is unlinked. `--linked` on a loose brush refuses.
- [ ] Two brush descriptors select both brushes with no `--all`; with a `texture:` term, only the one holding it. One right and one mistyped descriptor refuse and name the mistyped one. Two descriptors of one object select it once.
- [ ] `push` with `kind:face normal:+z` and a region moves upward faces only; a sloped face matches no axis.
- [ ] `--origin=-320,320,24` and `--origin -320,320,24` write the same bytes.

**`apply`**
- [ ] For a recipe covering every verb `apply` takes, the file equals the one the same commands write run singly, comments and `~N` descriptors included.
- [ ] A line can select, reshape, move and remove what an earlier line added, cut or turned.
- [ ] A refusal on the last line writes nothing, names the line and exits 1. A malformed line exits 2 before any line runs.
- [ ] A name changed on one line and its reference repaired on the next writes; left unrepaired, the recipe refuses and names the reference. A light added invalid and completed later writes.
- [ ] `$name` of a `clone --count 3` of a group is three groups, not their members; of a line whose objects were since removed, a refusal. An unbound or twice-bound name is a bad argument.
- [ ] A line that edits a locked region refuses the recipe, though another line carries `--force-lock`.
- [ ] The report compares the first map with the last: an object added then removed is absent. `--json` also gives each bound name's final descriptors.
- [ ] A map changed on disk during the run is not written. One lost-write record covers the recipe. An empty recipe writes nothing and exits 0.
- [ ] A verb `apply` does not take refuses and says to run it alone.
- [ ] Measured and reported: a 200-line recipe on the largest dev map and on the edit verbs' stress fixture, wall time and peak memory, against the same lines run singly.

**Project classes and `check`**
- [ ] With a project FGD whose class inherits an engine base, `add` and `set` accept its keys, refuse an undeclared one and an ill-typed value, and `rotate` turns its facing. Outside the project the same map behaves as today.
- [ ] A class the project redeclares takes the project's keys. An FGD with a syntax error warns with file and line, and the edit writes.
- [ ] One fixture per `check` rule reports that rule, by descriptor, at its severity; a clean fixture reports none. Every map in `content/dev/maps` runs, and each error there is a confirmed fault.
- [ ] A map with warnings only exits 0; one error exits 1; a file that does not parse exits 2. Over a directory each finding carries its file.
- [ ] A light missing a required key and a map with a hole each report the compiler's own finding. A prefab file is not tested for leaks.
- [ ] A blank `archetype` is an error and a set one is not, whatever it names.

**Prefabs**
- [ ] `extract` of one of three linked copies, one turned and one mirrored, leaves three instances where the copies stood, drawing the same. `place` at the same pivot reproduces the group.
- [ ] `extract` to an existing file, or a name the mod already uses, refuses with nothing written.
- [ ] Instances placed, turned by quarter turns and mirrored each read as unedited, in both formats, and `update-prefabs` on them writes nothing.
- [ ] A moved brush, a changed texture, a shifted offset and a changed unprotected key inside an instance each read as edited. A changed protected value, a rewritten rotation field and a moved instance do not.
- [ ] After a release that adds a brush and drops a light, `update-prefabs` rebuilds every outdated instance in its place, turned ones included, with its ids and protected values. The copies stay linked.
- [ ] `update-prefabs` over a folder leaves an edited link, one newer than its prefab and one with no prefab alone, and updates the rest. The report lists every instance with its verdict, `--dry-run` alike. A refusal in one map writes none.
- [ ] A prefab edited but not released refuses `place` and `update-prefabs`; after `release-prefab` both run. Releasing an unchanged prefab writes nothing.
- [ ] `release-prefab` refuses a protected entity without a unique label, a linked group, a nested instance and a locked region, naming each.
- [ ] `place … bulb.light=450` sets that instance alone; a key the prefab does not protect refuses.
- [ ] `unlink` of two of four copies leaves two linked and two each on its own; a prefab instance also loses its prefix.
- [ ] A `set` of an unprotected key inside an instance writes, and warns naming the prefab file; of a protected key, no warning.
- [ ] Each compiler rule fires on its fixture and names the group. Renaming a prefab file fails the next build of a map already built. A map with no instance builds without a search for prefabs.

**Agent surface**
- [ ] The guide's examples, the block and the recipe above included, run in its test and exit as marked.

### Manual
- [ ] Owner, TrenchBroom 2026.2: a map from `new`, one holding each container verb's output, and one with placed instances open without notices; a save with no edit changes only the `// Generator:` line. Editing one `clone --linked` copy changes the others.
- [ ] Owner: open a prefab, change it, save; `release-prefab` and `update-prefabs` carry the change to two maps. Edit an instance's protected light; it survives the next update.
- [ ] A fresh agent repeats the 2026-12-23 trial (`research.md` §Trial) with the new bundle: no hand-written map text, `check` clean, runs and refusals recorded beside the first trial's. Then it turns the lamp into a prefab and places it in a second map.

## Path
- **Phase 2 shape:** a chain of the existing sessions. Each line's finished text is parsed again and takes over the previous tree's node ids, so every verb keeps planning against "the map as read" and the final report pairs by id. Rival: make every verb and postcondition plan against a live tree. Design doc §6.2 chose the edit model to avoid a parse per operation, and at stress size a chain pays it: single edits there take about 7 s. So measure after the first slice, and bring the owner the figure before building the rest if a recipe at stress size takes minutes.
- **First slice of phase 2:** `brush box`, `clip`, then `push` on a piece, chained and compared with single runs. It falsifies the claim that ids and bytes survive the chain.
- **First slice of phase 4:** the digest, over instances TrenchBroom itself moved, turned and saved. If alignment cannot be compared reliably, stop before any prefab verb.
- Seams: verbs open their own file and `Session::conclude` saves, so both ends need a split. `Opening` can hold an in-memory document. `GroupIds` seeds new ids from the file text.
- `select` takes candidates from the first descriptor only. A union gathers from each and keeps filters as they are.
- `Fgd::resolve` fails on a duplicate class and on an undeclared base, so files merge before it runs. `fgd::engine()` is read as a static at each consumer.
- `save` cannot create a file: `new` and `extract` need that path. `extract` writes the prefab before the map.
- `rename-texture`'s batch save is the seam for `update-prefabs`. Its guarantee is all planned, then file by file.
- The registry reader belongs where both `prl-build` and the tool can call it. The mod root is `content_root_for_map`.
- The docs that change: `docs/map-agent-guide.md`, `docs/level_design.md`, `docs/changelog.md`, `sdk/templates/AGENTS.md`.

## Open questions
- Do the names and forms in the Agent surface block stand: `group`, `layer`, `put`, `clone --linked`, `name = …` with `$name`, `release-prefab`, `bulb.light=450`? Recommended: yes. — owner: Dan — **blocks build**
- Release step: does the author run `release-prefab` instead of raising a version key by hand? Recommended: yes; it is what makes a hand edit detectable with nothing stored on instances. — owner: Dan — **blocks build**
- Ad-hoc linked groups: report them in `ls` and `check` only, not on every command as decided 2026-11-23? Recommended: yes. `clone --linked` makes them routine, and a notice on every run trains agents to skip it. — owner: Dan — **blocks build**
- Should TrenchBroom's own New Map dialog also start on Valve 220? It preselects the first format the SDK's game config lists, today Standard. Recommended: yes, swap the two. — owner: Dan — **blocks build**
- Which keys each class cannot work without — **delegated**: read from the compiler's and engine's readers, pinned by a test against the FGD.
- How the digest rounds texture projection — **delegated**: the first slice of phase 4 settles it.
- Whether `check` also prints the compiler's warnings — **delegated**.
