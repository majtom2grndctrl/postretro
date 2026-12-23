# E26--map-cli-authoring — research

Read at f802b3cd, 2026-12-23. TrenchBroom read at tag v2026.2 (`4c756be1a`). Informs the brief; decides nothing.

## Trial (2026-12-23)

A fresh agent held a bundle layout (`bin/`, `docs/`, `sdk/`, `core/`) built from f802b3cd and a project with a `player` entity and textures. It could not read the repository. The request: from nothing, a Valve 220 arena with an arrival room, a 1024 × 768 hall, two rows of four columns, a gallery reached by stairs, an upper room, six linked wall lamps, three enemy spawns and named regions; then raise the hall by 64.

| Result | Figure |
|---|---|
| Built, sealed, compiled; a headless player walks spawn → hall → gallery → upper room | yes |
| `postretro` runs | about 157: 7 refused or failed, about 95 wrote |
| Near-identical repeats | about 75: `brush` 36, `push` 19, `add` 16, `move` 11 |
| Hand-written map text | worldspawn, a Valve seed brush, 7 group shells, a link id |
| Not seen | lit view (no GPU), TrenchBroom |

Friction, in the agent's order of cost. "Checked" means reproduced or read in source by the drafting session.

| Friction | Checked | Lands in |
|---|---|---|
| No verb creates a map | yes: missing file and empty file both exit 2 | phase 1 |
| `brush` in a faceless `Format: Valve` map writes Standard faces | yes: `exact::write::Dialect::of` counts faces only | phase 1 |
| No verb creates a group; `add func_group _tb_type=…` refuses, saying group edits "are their own commands" | yes: `verbs::edit::execute` has none | phase 1 |
| `clone` of a lone group with a link id gives the copy a fresh one | yes; it is TrenchBroom's Duplicate | phase 1, `--linked` |
| Three brush descriptors select nothing | yes: `select::select` intersects | phase 1 |
| `push group#1/kind:face bounds:…` selects every side of each brush touched | by the agent's `--dry-run` | phase 1, `normal:` |
| `--origin=-320,320,24` is an unknown option | reported | phase 1 |
| One operation per run | counts above | phase 2 |
| Blank `archetype` found only by a headless run with `RUST_LOG=warn` | FGD default is `""`; the engine warns at level load (`lifecycle_spawners.rs`) | phase 3 |
| `clone 'group:wall_lamp' --all` copied members into the groups | documented behaviour | guide text |
| New faces at scale 1 on 1024-texel textures | the project set no `[trenchbroom.face_defaults]` | guide text |
| Lost-write warning named a group still present after a hand edit | not checked | not owed: verbs remove the need for the hand edit |

## Corrections to earlier records

- The roadmap says `set` and `add` refuse a project's own classes. They write and warn: "class … is not in the engine FGD; its keys are not checked". `rotate` and `mirror` refuse. Run on the f802b3cd binary.
- §Edit verbs says the lock test "reads the state earlier operations leave". `Session::lock` tests objects as read; places a run makes are tested separately. One operation per run hides the difference. The chain makes the contract true per line.
- Design doc §6.2 says `merge-brushes` splices byte ranges. It mutates the tree.

## Phase 1 facts: what TrenchBroom writes

| Topic | Rule | Symbol |
|---|---|---|
| Header | `// Game: <name>`, `// Format: Valve` or `Standard`, then `// Generator:` | `writeMapHeader` |
| Reading | Line 1 is the game, line 2 the format, by position. The format is trusted: a Standard face under Valve fails the load | `readMapHeader`, `parseValveFace` |
| Worldspawn, Valve | `mapversion` `220`, then `classname`. Standard has no `mapversion` | `createWorldNode` |
| Group keys, in order | `classname`, `_tb_type`, `_tb_name`, `_tb_id`, `_tb_linked_group_id`, `_tb_transformation` unless identity, then `_tb_layer` or `_tb_group` | `groupProperties` |
| Link id | On every group. Without one, a load mints a random id and the next save writes it | `groupProperties`, `initializeLinkIds` |
| Ids | One counter for groups and layers, from 1; a load raises it past the highest | `WorldNode` |
| Layer keys | `classname`, `_tb_type`, `_tb_name`, `_tb_id`, `_tb_layer_sort_index`, then flags when set. A new layer takes the last index + 1 | `LayerEditor::onAddLayer` |
| Membership | Brushes sit in the container's entity. Entities and top groups carry `_tb_layer`; nested objects only `_tb_group` | `NodeSerializer` |
| File order | Default layer depth-first, then each layer with its contents | `NodeWriter` |
| Group Selected | Goes to the first selected node's group, else its layer. A brush of a brush entity brings the entity | `parentForNodes`, `collectGroupableNodes` |
| Empty group or layer | Loads and saves unchanged; an issue is listed | `EmptyGroupValidator` |
| Linked duplicate | Keeps the link id and transformation, new `_tb_id`; source untouched | `Map_Groups.cpp` |
| Separate | Selected copies share one new link id. `unlink` differs on purpose: each copy gets its own, so none stays linked | `Map_Groups.cpp` |
| New Map dialog | Preselects the first format the game config lists | `GameDialog.cpp` |

`put` moves an object between groups, which TrenchBroom offers only by ungrouping. §Map editing allows it: "a verb need not copy an editor command".

Descriptor union changes one case. `label:lamp light@…` naming one entity twice narrows today and still selects it once. Naming two entities selects none today and both after. No test or guide example feeds two descriptors.

## Phase 2 facts: chaining

- An edit costs 0.33 s on `stress-env-volumes` (22,898 faces), 0.19 s on `stress-warren-hallway-inspection`, 0.03 s on `campaign-test`, whole process, one run each on a 4-core cloud container. So 200 lines on the largest is about a minute at worst. On the 69,066-brush stress fixture an edit takes about 7 s (`done/E26--map-cli-entity-edits`), so 200 lines run singly take over 20 minutes. How much of that a chain saves by skipping the save and the final guards is unmeasured.
- Node ids are stable and new nodes take fresh ones from `Document::next_id`, which a clone of the tree carries. `Transaction::finish` proves the printed text matches the tree node for node, so ids can move across by position.
- Reusing the finished tree without re-parsing differs from a fresh read: changed faces hold no source text, and `push` and `face_carry` read that text.
- Postconditions assume one operation per object (`edit/posts.rs`). `Post::Shape` from a `brush` survives a later `move` of it in one transaction and would fail as an internal error. A chain checks each line's own.
- `refs::guard` and `light::check` compare a before and an after tree and run on any pair. Per line, `refs::guard` refuses a rename the next line repairs.
- `Links` and `Locks` index one session's view: per line.
- New-face scale is counted by a fresh tally per line, as single runs count it. In one transaction the tally is pinned to the map as read (`the_tally_counts_the_map_once_as_read`); that test stays true per line.
- The map's place among positionals differs: `brush <shape> <map>`, `face <op> <map>`. The recipe reader inserts it there.
- `shell_word` single-quotes and writes `'` as `'\''`. No splitter exists in the crate.
- Reports list added objects in file order. "What a line added" is the ids at or past its starting `next_id`.

### Rivals for naming what a line made

| Form | For | Against |
|---|---|---|
| `lamp = group --name sconce`, then `$lamp` | Reads as an assignment; scopes as `$lamp/label:bulb` | New syntax |
| `label=` on everything | Shipped | Brushes and groups carry no key |
| `@last` | Nothing to declare | Reaches one line back; breaks when a line is inserted |
| Predict the descriptor | No syntax | Impossible for `_tb_id`, `~N`, or a cut's pieces |

## Phase 3 facts

- `definitions` paths are project-relative (`manifest/trenchbroom.rs`). `trenchbroom install` writes a `postretro.fgd` that includes the SDK's file, then each project file (`generate::fgd`). It never reads their contents.
- TrenchBroom keeps the last declaration of a name per class type and warns on the rest (`filterRedundantClasses`).
- `Fgd::parse` refuses any `@` word but the class kinds, `@include` among them.
- A classname no FGD holds can be right: the engine matches it against a script's `canonicalName` (§Built-in Classname Routing). Hence a warning.
- `prl-build --leaks` on a light with no `_falloff_range` exits 1 with the compiler's own message. It stops at the first refusal, so `check` shows one compiler error per run.
- The leak mode is "leaks asks the compiler" (§Read surface): the tool runs no compiler stage itself. `check` keeps that rule.

| Rule | Existing piece |
|---|---|
| Class, key, value | `fgd::class`, `Class::key`, `check_value` |
| Solid | `exact` `Solid::of_brush` |
| Texture | `query::diff::textures` `Lookup` |
| Fog cap | `query::stats` `over_cap` |
| Shared id, dropped key | `view.warnings` |
| Copies | `merge::linked::match_instances`: geometry and texture names only, no keys or point entities |
| References, light in a brush, blank keys | none |

## Phase 4 facts

- The compiler re-parses the map on every run (`pipeline::run`), so a prefab rule needs no cache key.
- It reads `_tb_id`, `_tb_name`, `_tb_linked_group_id` and `_tb_group` (`map_assembly_from_marker`); `_tb_transformation` nowhere.
- `dist` bakes only the levels the entry script names (`scan_map_literals`) and drops `.map` sources, so prefab files neither bake nor ship.
- Directory verbs already walk `*.map` recursively, prefab files included.
- `_tb_protected_properties` joins keys with `;`, escaping `;` and `\`. A key protected in the source or the target keeps the target's value on a sync. The list itself is not synced (`preserveEntityProperties`). The tool's `protected_keys` splits without unescaping.
- The editor shows the protect box on any entity inside a group, linked or not (`computeShouldShowProtectedProperties`).
- Copies that differ in member count or kind lose their link on load, and their transformation (`validateRecursiveLinkedGroups`). `update-prefabs` must write every copy of a link together.
- A group name takes any text but `"`, and a sync leaves each instance's own name.
- An extra key on a light is ignored by the compiler; on other point entities it enters the level's key-value records.

### Detecting a hand edit

An instance at the prefab's version compares with the file. An outdated one needs to know what its version looked like.

| Way | Verdict |
|---|---|
| Digest per version in the prefab's worldspawn | Chosen. One writer, travels in git, nothing on instances |
| Fingerprint key on an entity in each instance | Needs a carrier entity where a prefab has none; TrenchBroom syncs it; the compiler bakes it into the level |
| Read the old prefab from git | Makes git a requirement; the SDK never requires it |
| Compare with sibling instances | Fails with one instance |

An outdated instance's place comes from `_tb_transformation`, since its old geometry is gone and nothing remains to solve it from. A wrong transformation makes the digest differ, so the instance reads as edited and nothing is written.

## What changes from `drafts/map-cli--prefab-map`

| Draft | Here |
|---|---|
| Fingerprint on each instance | Digest per version in the prefab |
| Author raises `_prefab_version` by hand | `release-prefab` |
| `_prefab_parameters` | Protected keys |
| `_prefab_rotations` and its compiler error; `_prefab_description` | Cut |
| Every command reports ad-hoc linked groups | Open question |
| Derived registry index under `.build-caches/` | Cut: §Read surface keeps no disk index, and a search reads the files |
| Scaffold layer the tool owns and rewrites | Cut: design doc decision 4, no generator owns a map |
| Byte parity with a Python library | Cut: the tool's oracle is TrenchBroom |
| `find --prefab` | `update-prefabs <dir> --dry-run` lists every instance and its verdict. No new selection term until one is wanted |
