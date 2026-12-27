# E26--map-cli-authoring — research

Read at f802b3cd, 2026-12-23, and rechecked at 603e7c0a, which changed nothing here but docs. TrenchBroom read at tag v2026.2 (`4c756be1a`). Informs the brief; decides nothing.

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
| `clone 'group:wall_lamp' --all` copied members into the groups | yes: `group:` selects members | phase 1, `members:` |
| `kind:group bounds:…` selects nothing | documented: groups are in no region | phase 1 |
| New faces at scale 1 on 1024-texel textures | the project set no `[trenchbroom.face_defaults]` | guide text |
| Lost-write warning named a group still present after a hand edit | not checked | not owed: verbs remove the need for the hand edit |

## Second trial (2026-12-24)

The same request to a fresh agent, with the bundle of phases 1 to 3. It could not read the repository.

| Result | First trial | Second |
|---|---|---|
| Built, sealed, compiled; walked spawn → hall → gallery → last room | yes | yes |
| `postretro` runs | about 157 | 82, and about 15 for help |
| Runs that wrote the map | about 95 | 7: `new`, three `apply`, `face set`, `face align`, `set` |
| Refused or failed | 7 | 7: one malformed term, six captures with no GPU |
| Near-identical repeats | about 75, most of them edits | about 35, 32 of them headless runs |
| Hand-written map text | worldspawn, a seed brush, 7 group shells, a link id | none |
| `check` | no such command | clean |

Raising the hall by 64 took one recipe of 7 lines; the 8 linked columns followed one edit.

| Friction | Checked | Lands in |
|---|---|---|
| Stairs of rise 16 and run 24 stop a walking player at the first riser, under a step height of 0.5 m | known defect in the engine's step code | `movement--slope-following` |
| `hall_shell/normal:+z` was refused with no word of what works | yes: `/` follows a descriptor only | fixed after the trial: it names `members:hall_shell normal:+z` |
| The build says a light with no `_color` is white, and `check` does not | by decision: a default notice is no fault | guide text |
| One headless run a waypoint, each reporting only its end state | reported | not this brief: agent runs |

On prefabs, asked what it would do for the same lamp in a second map: copy its lines out of its own recipe and run them there. Links hold within one map only. For a later change it would edit `light` keys in each map, and write a recipe a map or remade lamps for a new shape. It also named a `prop_mesh` for the housing, untried. That is the need phase 4 answers, reached without being told of prefabs.

## Third trial (2026-12-27)

A fresh agent with the bundle of phase 4 and a project of four textures. It could not read the repository, and the request named no command: a room with a lamp and a switched door, both to be shared by many maps; a second map with each twice; then a change to both.

| Result | Trial |
|---|---|
| Lamp and door extracted, placed twice in the second map, changed in the prefab files, both maps updated by one run | yes |
| Each lamp keeps its brightness, each door its own tag; each switch reaches its own door alone | yes, by the built level and by a script that found and moved each door |
| Hand-written map text | none |
| `check`, `prl-build` | clean, no warning |
| `postretro` runs | 78, 13 of them on a throwaway copy |
| Refusals | 2 on purpose, a tag that would cut a switch from its door, each naming two ways out; 3 selections of its own that matched nothing |

| Friction | Checked | Lands in |
|---|---|---|
| The guide's gate recipe left out `start_on_spawn=0`, so the door opened by itself at load | yes | fixed in the guide |
| The guide's first spawn stood 8 units in the air | yes: the box reaches 24 below the origin | fixed in the guide and `level_design.md` |
| Nothing names the FGD as the list of each class's keys | yes | fixed in the guide |
| Nothing says how a door's brushes and its waypoints relate | yes: by offset from the first waypoint | fixed in the guide |
| A project whose scripts define no `player` spawns nobody, and only the engine's log says so | reported | not this brief: `check` reads no script |
| No headless input presses a switch | known, `agent-runs.md` says so | not this brief: agent runs |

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
| Separate | Selected copies share one new link id. `unlink` differs on purpose: each copy gets its own, so none stays linked; inner links are cut at the copy's edge; and inside a linked copy it lands in every copy | `Map_Groups.cpp` |
| New Map dialog | Preselects the first format the game config lists | `GameDialog.cpp` |

`put` moves an object between groups, which TrenchBroom offers only by ungrouping. §Map editing allows it: "a verb need not copy an editor command".

TrenchBroom also converts between Standard and Valve 220 when text of one format is pasted into a map of the other (`StandardMapParser` takes a source and a target format).

The change to `group:` and `layer:` reaches one row of the guide, the verbs' shared help, and the selection and linked-group tests. No shipped script or template uses either term.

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
| `lamp = group --name sconce`, then `@lamp` | Reads as an assignment; scopes as `@lamp/label:bulb`. No term starts with `@` and a letter today: `find … '@lamp'` exits 2 | New syntax |
| The same with `$lamp` | Familiar | An unquoted heredoc expands it to nothing, and the filters left on the line then match the whole map |
| `label=` on everything | Shipped | Brushes and groups carry no key |
| `@last` | Nothing to declare | Reaches one line back; breaks when a line is inserted |
| Predict the descriptor | No syntax | Impossible for `_tb_id`, `~N`, or a cut's pieces |

## Phase 3 facts

- `definitions` paths are project-relative (`manifest/trenchbroom.rs`). `trenchbroom install` writes a `postretro.fgd` that includes the SDK's file, then each project file (`generate::fgd`). It never reads their contents.
- TrenchBroom keeps the last declaration of a name per class type and warns on the rest (`filterRedundantClasses`). Last wins only within one class type. A base class and a point or solid class sharing a name keep the first; a point and a solid class sharing one both stand.
- `Fgd::parse` refuses any `@` word but the class kinds, `@include` among them.
- A classname no FGD holds can be right: the engine matches it against a script's `canonicalName` (§Built-in Classname Routing). Hence a warning.
- `prl-build --leaks` on a light with no `_falloff_range` exits 1 with the compiler's own message. It stops at the first refusal, so `check` shows one compiler error per run.
- Needed keys the compiler refuses without: `_falloff_range`, `path`, waypoint and teleporter names, seam and ghost link ends, `fluid`, `gravity`, `push`, `member_tag`, and the conditional ones (`period_ms` beside a curve, `spin_axis` beside a speed). It warns of a trigger or switch with no target, and of a point entity with no `origin`. What is left, read in the engine's own readers, each of which warns once at level load and then does nothing: `entity_spawner` `archetype` and `count` (`entity_spawner.rs`), `prop_mesh` `model` (`prop_mesh.rs`), `projectile_trap` `weapon` (`traps/install.rs`), a blank `player_spawn` `entity_class` (`data_archetype.rs`). The FGD marks none of them required.
- Judgement left out of `check`: a region of effect at its neutral default (`_stream_priority 0`, `_lightmap_scale 1`, an `emissive_volume` at 1), and a crusher with no `crush_damage`. Each is a legal setting, not a dead entity.
- What the compiler warns of in leak mode, over the 68 dev maps that are not stress maps: 93 lines. 72 say an absent key takes its default (`_color`, `_cone`, `_cone2`; `light_sun` without `angles` would too). All four read "missing '…'; defaulting to", which is the only way to tell them apart. `prl-build` filters its warnings by the caller's `RUST_LOG`, which can silence them all, so the tool sets `warn` for the child. Many lines name a class and no object, or give a place in metres and engine axes. The other 21 are on 7 maps, and each is a finding: keys an area light ignores, a bake-only light with an animation, overlapping faces with different textures, no `player_spawn`. Others in `parse.rs` name a dropped entity, an unreached waypoint or an unbound carrier.
- The leak mode is "leaks asks the compiler" (§Read surface): the tool runs no compiler stage itself. `check` keeps that rule.

| Rule | Existing piece |
|---|---|
| Class, key, value | `fgd::class`, `Class::key`, `check_value` |
| Solid | `exact` `Solid::of_brush` |
| Texture | `query::diff::textures` `Lookup` |
| Fog cap | `query::stats` `over_cap` |
| Shared id, dropped key | `view.warnings` |
| Copies | `merge::linked::match_instances`: geometry and texture names only, no keys or point entities |
| References, light in a brush, needed keys | none |

Design doc §4.5 rules this brief does not take:

| Rule | Why |
|---|---|
| Leaks left to `compile` | Reversed: leak mode shipped after that text, and a leak is the commonest reason a map does not play |
| Names are unique | A `name` is a tag that reaches every entity carrying it; sharing one is legitimate |
| A texture spelled in its file's case | Every reader matches names case aside |
| Fog overlap, near-axis faces, crowded vertices, coplanar overlaps, mover sweeps | Shape advice with no reported cost yet, beyond what the compiler warns of; a later stride |

The build draws the brushes of worldspawn, `func_group`, `light_area`, `switch`, `kinematic_mover` and `fluid_volume`, and drops those of a class it does not know. The game config's `transparent` tags give the same split but for `fluid_volume`, which they cover for the editor's sake.

## Phase 4 facts

`trenchbroom-runs/` holds maps that TrenchBroom 2026.2's own map code loaded, edited and saved on 2026-12-26, headless, with the SDK's game config: linked copies with protected keys, this tool's own maps, prefab-shaped instances moved, turned and mirrored, in both formats. Its `README.md` says what ran and what did not (no widget did). They are the fixtures for the rows that ask for maps TrenchBroom saved. `F` holds the prefab files among them: a door with a group inside a group, a `player_spawn` and a worldspawn key, and a prefab of one light; with instances of each, one 5,300 units out.

- `dist` bakes only the levels the entry script names (`scan_map_literals`) and drops `.map` sources, so prefab files neither bake nor ship.
- Directory verbs already walk `*.map` recursively, prefab files included.
- The mod folder is the grandparent of a map (`content_root_for_map`), and the tool finds textures under it. A prefab in `<mod>/prefabs/` finds the same textures; one a folder deeper finds none.
- `_tb_protected_properties` joins keys with `;`, escaping `;` and `\`. A key protected in the source or the target keeps the target's value on a sync. The list itself is not synced (`preserveEntityProperties`). So each copy needs the list written into it. Run in TrenchBroom's own code (`trenchbroom-runs/`, §A): with `light` protected in every copy, a change in one reaches no other, in either format. The owner's check of 2026-12-02 saw a change in the first copy reach the rest. No fixed protection gives that picture; one order of steps does, a change in the first copy before the second is protected. Unprotecting a key takes back the value an unprotected copy holds. The tool's `protected_keys` splits without unescaping.
- The editor shows the protect box only on entities inside a group (`computeShouldShowProtectedProperties`). In a prefab file entities sit at the top level, where the list still loads and saves (`NodeWriter`). So `protect` is how a key gets marked there, unless the author groups the entity first.
- On load TrenchBroom gives plain inner groups that hold no link id one shared id, and leaves their `_tb_transformation` at identity. The next edit inside one then moves the inner group of every copy onto that one's place in the world (`trenchbroom-runs/D`). So the tool writes both keys on an inner group; `clone --linked` does.
- On load, and on each sync, TrenchBroom gives the plain groups inside linked copies the first copy's link ids (`initializeLinkIds`, deep). The tool reads such an inner link as part of the outer one (`map/nesting.rs`, phase 1), and `clone` shares the inner ids too. Create Linked Duplicate shares the inner ids from the start, since the copy keeps every id. Read in source and in TrenchBroom's own test.
- Separate gives the chosen copy, its entities and its brushes new ids and skips the groups inside (`collectNodesToUnlink`). The inner groups stay linked to the ones left behind, so the inner link reaches past the outer one. Duplicate of a group on no link renews inner ids too (`copyAndSetLinkIdsBeforeAddingNodes`).
- Where one copy differs from the rest in member count or kind, a load unlinks them all, the matching ones included, and resets every `_tb_transformation`. `update-prefabs` must write every copy of a link together.
- A group name takes any text but `"`. A sync leaves each instance's own name and the names of the groups inside it (`LinkedGroupUtils.cpp` `preserveGroupNames`; `F_door-linked-leaf-renamed`), so copies on one link can differ in both. Which groups are inside, and what each holds, follows the copy that was edited.
- An unlinked Duplicate of an instance keeps its name and `_tb_transformation` under a fresh link id. One map can therefore hold several links of one prefab.
- TrenchBroom resets `_tb_transformation` when it unlinks a set it cannot match on load, and on a recursive link (`unlinkGroup`, `fixRecursiveLinkedGroups`). Such an instance reads as edited.
- `extract` rewrites `_tb_transformation` on every copy, and TrenchBroom composes later moves, turns, mirrors and scales onto it (`Group::transform`). Duplicate, paste and Separate keep it.
- A locked motion wraps a face's offset by its texture's size, and by 1 when the texture is not found. An instance and its prefab can therefore draw alike with offsets whole textures apart, and equal only at the size the texture had when the instance moved. A digest that reduces offsets by today's size changes when a PNG is resized. So does `rename-texture` to a texture of another size: it changes names, not offsets.
- A turn gives a non-light point entity with no facing key one, and rounds every facing to whole degrees, in TrenchBroom (`EntityRotation.cpp`) and in the tool. `edit/facing.rs` `unturned` reads an absent key as no turn.
- The Standard texture rule cannot hold shear, so a texture carried off quarter turns and back can lose it. In TrenchBroom's own code one 45° turn and back put a wall at rotation 30, scale 0.5, off by 0.053 in scale and 5.7 in offset, and an unrotated slope off by 0.029 in scale. A level box turned about its own centre came back exact; after eight turns about several axes it was off by 0.29. Moves, quarter turns and mirrors came back within 6e-5. Valve 220 holds all of them: axes and scale exact, offsets within 3.4e-4. Its rotation field changes even on a move.
- TrenchBroom saves a point entity's `origin` to six significant digits. Carried back from one 45° turn it is off by 0.0006 near 600 units from the map's origin, 0.0034 near 5,300, and 0.032 near 20,300, which rounds to another 1/64. Turns add up: 0.005 near 280 after eight about a far point.
- A turn or a mirror sorts a brush's faces anew, so faces are compared as a set.
- TrenchBroom forces the alignment lock on a move only when the group has another linked copy. With the lock off, moving a map's only instance shifts its textures, and it reads as edited.
- TrenchBroom scales and shears linked copies as it turns them. The tool proves only rotations and mirrors (`merge::linked` `rigid`).
- The compiler reads a group's name for messages, to tell copies apart and for scripts, a placed prefab's without its version (`name_scope::authored_group_name`).
- A group is not only organization to the compiler. `synthesize_grouped_light_carriers` gives each dynamic light with no `carrier`, bake-only ones aside, to the one named `kinematic_mover` directly in the same group. Two movers in the group leave the lights unbound, with a warning. No dev map groups a light with a mover today.
- No `carrier` value means "none": a name nothing has leaves a warning at every build. A mover in a group of its own inside the hall's group leaves the hall's lamps alone (prebuilt `prl-build --leaks`, 2026-12-24).
- `teleport_destination` names are looked up as waypoints' are. `level_seam` names refuse repeats across the map, and so does a tag two `ai_attack_pool`s share, any one of their tags counting. An unscoped `target_tag` reaches every mover that carries the tag, so a lever in a prefab opens every copy's door.
- With `E22--group-scoped-names` the closest match wins, an entity's own group first and direct members before nested groups, for `path`, `next`, `carrier` and every key that names a `teleport_destination` (`trigger_teleport`, `ghost_link`, a `level_seam`'s `landmark`), and `target_scope` `group` keeps the tag of a switch or a trigger inside its group. Seam names and attack pool tags still refuse repeats, and `member_tag` still reaches every enemy in the map: two pools with tags of their own and one `member_tag` build with no warning (prebuilt `prl-build --leaks`, 2026-12-24).
- Nearly every map in `content/dev/maps` is Standard, so the format refusal on `place` will be met when new prefabs reach old maps.

### Detecting a hand edit

An instance that holds what the prefab holds now needs no record. An outdated one needs to know what its version looked like.

| Way | Verdict |
|---|---|
| Digest as the version in the instance name | Chosen. The name survives saves and syncs, and nothing else is stored |
| Integer version, digest per version in the prefab's worldspawn | Tells newer from older. Needs a release step that agents and authors forget, and two branches can both release one number; the loser's instances then read as edited for good |
| Fingerprint key on an entity in each instance | Needs a carrier entity where a prefab has none; TrenchBroom syncs it; the compiler bakes it into the level |
| Read the old prefab from git | Makes git a requirement; the SDK never requires it |
| Compare with sibling instances | Fails with one instance |
| The tool keeps a copy of each prefab version it writes, in a committed folder named by digest | The strongest rival, and the fallback if the first slice of phase 4 fails. An outdated instance is compared with its real old version, within TrenchBroom's snap, so rounding and the check after a rename go. It adds a tool-owned folder to every project, and does not settle offsets after a texture is resized. The digest's mistakes are safe: they read as edited |

An outdated instance's place comes from `_tb_transformation`, since its old geometry is gone and nothing remains to solve it from. A wrong transformation makes the digest differ, so the instance reads as edited and nothing is written without `--overwrite`. Testing that key for identity would miss a copy that was reset and then moved; whether its content overlaps the prefab's catches both, all but near the map's origin.

"Current" is tested before the name, so an edit made alike in the prefab and its instances leaves them current, and so does a change of digest method. A name left behind is a hazard all the same: the next change to the prefab matches neither the content nor the name. So `update-prefabs` and `rename-texture` bring the name up to date wherever they write such a link.

Eight hex digits are 32 bits. Two versions of one prefab are the only things compared, so a clash needs a prefab with tens of thousands of versions.

### How far a turn drifts

TrenchBroom moves a face point to a whole number when it lies within 0.001 of one, on every load and every motion (`BrushFace::correctPoints`). Only the three points a face states are moved, and the plane is taken from them again. TrenchBroom's own boxes state points one unit apart (`BrushBuilder::createCuboid`), as do about a third of the faces in the dev maps, so a small snap tilts the plane and carries a far corner a long way. Run through TrenchBroom's own `Brush::transform`, 20,000 brushes a row (`trenchbroom-runs/`, §Drift); half a 1/64 step is 0.0078:

| Brush, 64 to 512 units | Turns of 45° | A corner, worst | Brushes past 0.0078 | A stated point, worst | Stated points round elsewhere |
|---|---|---|---|---|---|
| Box, points one unit apart | One, far pivot | 0.35 | 1.8% | 0.0012 | none |
| Box, points one unit apart | Eight, any axis, far pivots | 0.86 | 15.1% | 0.0013 | none |
| Box, points one unit apart | Forty, any axis, far pivots | 1.18 | 67.3% | 0.0017 | none |
| Cylinder, 8 to 16 sides | Two, any axis, own centre | 0.018 | 0.2% | 0.0012 | 0.1% |
| Cylinder, 8 to 16 sides | Eight, any axis, own centre | 0.028 | 0.9% | 0.0017 | 0.9% |

A 64-unit cube at the origin with TrenchBroom's own points, turned 45° about `577 0 0`, moves a corner by 0.055. So corners rounded to 1/64 do not absorb every turn.

Stated points do. The tool's own cuts and new brushes do not keep them alike across copies: `written_points` picks each copy's least vertex, so a turned or mirrored copy states the same new face by other corners. TrenchBroom carries them through a motion (`BrushFace::transform`, which swaps two on a mirror) and writes them back as they are. It takes new ones from the corners only when a brush is reshaped (`Brush::updateFacesFromGeometry`). So the digest reads the points, and a brush reshaped and put back can read as edited. A point off TrenchBroom's grid can also lie near a rounding edge and fall the other way after a snap. Both an odd point and a snap are needed: up to 0.9% of cylinders in the table, no box. The verdict is again edited, which writes nothing. "Current" is compared with the prefab itself, so only an outdated instance depends on the rounding.

Phase 1 fixed the tool's link proof, which had the same fault: a face also matches where its stated points do, within 0.002 (`merge::linked` `STATED_EPSILON`).

TrenchBroom's finest grid step is 0.125 (`Grid::MinSize`), eight steps of 1/64.

### Prefab errors and the build

The draft had `prl-build` refuse an instance with no prefab or an outdated prefab. An instance holds its own brushes and entities, so it compiles without the file, and `index.md` §2 keeps load errors for placements that cannot work. `leaks` and `check` run the same parse: a renamed prefab would have stopped both. Direction review, 2026-12-23.

## What group-scoped names mean for prefabs
`E22--group-scoped-names` landed on 2026-12-25, after this brief's first reviews. Read at dad04ed3d:
- Copies share a link id or a name, and a placed prefab's name is read without its version. So two instances of one prefab are copies, one outdated or not, and so is a plain group with the prefab's name.
- A script asks `getMapGroups(name)` for every group of that name, nested ones included, then each group for its members at any depth. `extract` renames the group it takes, so a script that asked for the old name finds nothing; the tool warns when a script names a lost `name` or tag, not a lost group name.
- A grouped switch or trigger with no `target_scope` warns when its tag reaches targets both in a group around it and in a copy of that group. `check` relays it, so a prefab with such a switch warns once an instance. A scoped one gives no warning.

### Keep or flatten the groups inside

The brief flattened them until 2026-12-26. TrenchBroom's Separate leaves inner groups linked between instances, and nothing could cut such a link then. Phase 1's nesting rule and `unlink` can.

| Way | Verdict |
|---|---|
| Keep them, names and members counted as content | Chosen. A prefab keeps the names scripts look up, and its parts stay as separate as its author made them. References need no rule of their own in the digest: a name, a tag and a group are all content, so only a protected value can change what one reaches unseen. Cost: regrouping inside an instance is an edit |
| Flatten them | Erases group names. Two door leaves that each hold an `open` become two equal matches, which ends the build; two lift-and-lamp pairs unbind both lamps; a scoped switch reaches the second door too. Each needs a refusal, with a way out that changes the prefab |
| Keep them, and leave them out of the digest | A regrouped prefab would not make its instances outdated, so an update would never bring them the change |

Links between groups inside one prefab are cut in its instances, since one held twice in each copy nests and refuses every edit, by the rule phase 1 set. Keeping them in an instance alone on its link would work until the first `clone --linked`.

## What changes from `drafts/map-cli--prefab-map`

| Draft | Here |
|---|---|
| `prl-build` errors and warnings on instances | `check` and `ls` |
| Fingerprint on each instance; author raises `_prefab_version` | Digest in the instance name |
| A prefab anywhere under the mod, found by suffix | `<mod>/prefabs/`, flat |
| `_prefab_parameters` | Protected keys |
| `_prefab_rotations` and its compiler error; `_prefab_description` | Cut |
| Every command reports ad-hoc linked groups | `ls`, and a count in `check`: `clone --linked` makes them routine, and a notice on every run trains agents to skip notices |
| `prefab:` names with a plain version number | Read as edited until the content matches; a name with a digest replaces them |
| Derived registry index under `.build-caches/` | Cut: §Read surface keeps no disk index |
| Scaffold layer the tool owns and rewrites | Cut: design doc decision 4, no generator owns a map |
| Byte parity with a Python library | Cut: the tool's oracle is TrenchBroom |
| Instances of one prefab in a map share a link, so an author's edit reaches them all | `place` gives each its own. Sharing would let one scaled, locked or edited lamp hold back every other, and would keep a room with a placed lamp from being cloned as linked. An edit that reached one map's lamps and no other map's would also be half a change to the prefab |
| `find --prefab` | `find <dir> 'group:prefab:lamp@*'` |

## Pins

| Id | Scenario | Ordering | Expected |
|---|---|---|---|
| MA-1 | `add` a door `name=gate`; `add` a trigger whose key names `gate`; `set` the door `name=portcullis`. And `hall` to `lobby` with `--with-refs`, then `lobby` to `foyer` without | Names carried after any line, not only in the first map, against references in the last | Both refuse at the end, naming the reference; one that dangled in the first map does not refuse |
| MA-2 | `group` a lamp that has a linked copy elsewhere and a wall as `room`, then `clone group:room --linked` | The nesting test reads the links the run would leave, not those as read | Refuses naming the lamp's link; nothing written |
| MA-3 | A link of three outdated instances, one in a locked region; a second map with an outdated link and no lock | Every map planned, the lock test on every copy, then writes | The first map unwritten, its link and region reported, the second updated; with `--force-lock` both write and the locked copy is flagged |
| MA-4 | Prefab with two brushes and a light; `place` twice; TrenchBroom puts the prefab's first brush in a layer and saves; `place` again; then the author groups two brushes inside the first instance | The digest reads content and groups, not order or layers | All three read current after the layer. After the grouping the first reads as edited, the others as current |
| MA-5 | `extract` with the map changed on disk after it was read; with it read-only; with the map's rename failing after the prefab is written | The map's save tests, and with `--overwrite` the prefab's, run before either is written | The first two write nothing; the third leaves the prefab, says so, and leaves the map as it was |
| MA-6 | TrenchBroom Duplicate of an instance, then `update-prefabs`; one copy of a link of four renamed `hall lamp`, then `update-prefabs` | State read per link, the furthest down the table any copy has | Both links update; the second case reads as edited and is left alone |
| MA-7 | A prefab with worldspawn `message`, saved unedited by TrenchBroom; its instance turned 45° and saved | The prefab's worldspawn keys stay out of the comparison; facing keys read in the prefab's frame | Current before and after |
| MA-8 | Instance with `bulb.light` 450 protected; the prefab relabels `bulb` to `lamp`; `update-prefabs` | The instance is outdated; entities matched by label; none found | The prefab's value is written; the report names `light` 450 as not kept |
| MA-9 | `rename-texture` over `maps/ prefabs/`, one map's write failing | Prefab files save first, whatever order the paths were typed | The prefab holds the new name; the unwritten map's instances read as outdated and update to it |
| MA-10 | Two loose waypoints `open`, a loose door whose path names `open`; `set` one of them `name=ajar` | Each reference looked up before and after; one that reached no single target before breaks nothing | Written, and the path reaches the one left. The same rename where the path reached that waypoint alone refuses |
| MA-11 | `new = clone group:door --by 256,0,0`, then `set @new/name:open name=ajar` | What each reference reached is taken after every line, not only in the first map | Refuses at the end, naming the copy's path, though the first door's `open` still has the name. With `--with-refs` it writes and changes the copy's path alone |
| MA-12 | `a = place wall_lamp --at 0,0,112`; `move @a 0,256,0`; `place wall_lamp --at 0,0,112` | The test for an instance already there reads the map the line before left | Both stand. Without the `move` the second `place` refuses and nothing is written |
| MA-13 | `extract --overwrite` saves an edit; the author saves the prefab from an editor that held the old one; `update-prefabs` | The record of every prefab a run reads is looked up before any map is written | Warns that the prefab lost the edit, naming what; the instances read as outdated |
| MA-14 | A prefab's spot has `mangle` protected; an instance turned 90° holds its own `mangle`; its prefab file goes missing; the `extract` and `place` its report names are run | Facing values carried out of the instance's frame when printed, and into the new one when placed | The new instance aims as the old one did |
| MA-15 | Two linked instances of a prefab with a group `leaf`; TrenchBroom renames the second's `left_leaf`; `extract --overwrite` of the first, then of the second; `unlink` of the second; `extract --overwrite` of it; `update-prefabs` | The names inside every copy compared before the prefab is written | Both saves refuse and write nothing. After `unlink` the second saves, the first reads as outdated, and the update gives it `left_leaf`. In `F_door-linked-leaf-renamed` the link also holds an edit, so there the first reads as edited and takes `--overwrite` |
