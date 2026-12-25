# E22--group-scoped-names: research

Read at dc8f0319. `E26--map-cli-authoring` read at f27501c6, in progress on `main`.

## Where names are looked up

| Reference | Symbol | On a repeated name today |
|---|---|---|
| `path`, `next` | `validate_kinematic_waypoints`, `resolve_kinematic_path` | Build fails, used or not |
| The same, walked again by the nav bake and the mover light gate | `path_waypoints` | Not reached |
| The same, at level load | `validate_kinematic_geometry`, `resolve_kinematic_waypoint_chain` | Load fails |
| The same, at mover spawn | `waypoint_index_map`, `resolve_waypoint_chain` | Spawn fails |
| `carrier`, authored or synthesized from the group | `resolve_carried_light_links` | Warns; light unbound |
| `teleport_destination` names | `TeleporterParser::extract` | Build fails |
| `level_seam` name | `SeamParser::extract` | Build fails; kept |
| `go_to_path_node`, `goToPathNode` | `apply_mover_command`, over one mover's `waypoint_names` | Skips with a warning |
| `target_tag` | `apply_direct_trigger_command`, over registry tags | Reaches all, by design |

`synthesize_grouped_light_carriers` writes the mover's *name* onto the light, and the later pass matches that name across the map. So a copied group's light goes unbound though its group knew the mover. `done/E22--group-recognition` accepted that cost when duplicate mover names counted as broken authoring. Copied doors make them normal.

Mover identity on the net and in gameplay is `mover_id`. The name is otherwise read by diagnostics and by capture scenes (`capture/forced_movers.rs`, first match).

## Why direct members come before nested groups
Two rules were rejected.

| Rule | Fails on |
|---|---|
| Nearest group's whole contents, then outward | An ungrouped lift using `start` beside a placed door using `start`: at map level both match |
| Direct members at every level, then anywhere in the map | A door whose waypoints sit in a nested group, copied twice: nothing direct matches, and the map holds two |

The chosen rule passes both. If a name is unique in the map, every level that holds it holds one, so old maps resolve the same.

## What counts as a copy
| Made by | Link id | Name |
|---|---|---|
| Create Linked Duplicate, `clone --linked` | shared | shared |
| Duplicate, `clone`, two placements of one prefab | fresh | shared, once a prefab's version is left off |
| Duplicate, then renamed | fresh | differs: not seen as a copy |

Warnings use this, and one refusal: a `landmark` that lands in a copy.
- The last row is a limit: a forgotten `target_scope`, or a path or `landmark` that falls into a renamed copy, goes unreported.
- `Unnamed` is TrenchBroom's stock name. The maps it saved for the map tool's tests hold many (`crates/tool/tests/fixtures/map/tb/`); no map under `content/` does.
- A path or carrier into a copy only warns, and is not passed over: a unique name states one target, and maps with unique names keep building.
- Names chain: a group that shares its name with one group and its link id with another puts all three in one set.

## Content today
- No dev map repeats a waypoint or destination name. Several repeat a mover name, most of them blank.
- `campaign-test` groups `campaign_plus_bridge_crusher_up`; its `next` is ungrouped. This is the one authored path that crosses a group edge.
- No dev map uses a layer.
- `sh-streaming-hinted-door.prl` is the one compiled level in git. Its map has no mover, switch or trigger, so neither section change touches it.

## Precedent
- Source's `func_instance` renames entities per instance by prefix or postfix, and leaves a name that starts with `@` alone (developer.valvesoftware.com/wiki/Func_instance). Local by default, global by mark. PostRetro tags are shared by default, so the mark goes on the local case.
- MESS, for Half-Life maps, has the author write `{_tb_group}` inside a name, replaced per linked copy (pwitvoet.github.io/mess). It warns that the ids change. TrenchBroom also re-mints ids of groups nested in linked copies (`assign_assembly_addresses`).

## Rivals
- **The map tool generates unique names for each placed prefab.** Helps placed prefabs only, not TrenchBroom's Duplicate. Linked copies share every unprotected key, so each generated name would also have to be protected.
- **Protected keys filled in by hand.** For one door: the mover's `path`, each waypoint's `name` and `next`, then the tag on the door and on the switch. One missed edit wires two copies together, and nothing reports it.
- **Build nothing; E26 protects the keys.** The same cost, moved to the arguments of `place`.
- **The compiler resolves every `target_tag`, scoped or not.** One way of finding targets. It works today: movers come only from the mover section, traps, spawners and pools only from their own map classes, and no run-time code retags them. It would end late binding for tags, change every existing trigger, and move the unaccepted-command warning out of level install, for no gain to the Problem.
- **The compiler lists each scoped switch's targets in its record.** The first draft of this brief. No group reaches the level file, but scripts need the same fact, so it would have been worked out twice and stored two ways.
- **A scoped switch narrows the tags in the reactions it fires.** No script change at all. But a reaction runs by name, queues, waits and fires others, on host and client; the origin group would have to follow it everywhere, and one reaction would mean different things by caller.
- **A scoped switch searches outward for the nearest group with a target.** An earlier shape of this brief. A blast door that lost its mover opened the airlock beside it, and a rule against reaching into copies does not see that, since the two are not copies. Staying inside costs one case: a button grouped with its trim, beside the door's group, fails to build until ungrouped, so one linked button unit cannot serve several door groups. Reaching further can be added later; taking it away would break maps.
- **Scripts match by distance.** Works today with `position`. A button nearer to the next copy's lamp wires the wrong one, and nobody is told.

## How a script reaches a light
- No `command` reaches a light, fog or glow (`COMMAND_KINDS`). A switch drives one through a reaction, by `on_fire` name or a trigger member's `on`.
- A reaction targets a tag, which every copy shares, or a member id that `getMapEntities` gave at level load. Member steps bake the id, and a light step on a baked light makes the build reserve it.
- The build answers the same query from `LightTable` (`query_world_json`), so a group's query has to exist on both sides.
- Snapshots carry `id`, `position`, `tags` and some components. Nothing says what stands with what.

## Follow-ups this leaves
| Gap | Smallest form | Why not here |
|---|---|---|
| Lights on a switch with no script | Lights accept `start` and `stop` from `command` | Which curve runs, and how it meets the baked reservation, is a design of its own. A level names one data script, so until then a prefab that lights a lamp needs a few lines in each level's script |
| A door event that reaches its own copy | `on` for a mover member, as a trigger member has | A new event source with its own payload and host rules |
| A light carried by a prop | Placed props spawn before the level script, and the build's light table learns descriptor lights | It reorders level install for every map. `docs/scripting-reference.md` reaches such a light by tag when a reaction fires, which every copy shares |
| Enemies from one copy's spawner | The spawned-by relation in `done/sdk-addressing-model` research §Doors | Spawned enemies are a live set, not members |

## Attack pools
`AttackPoolChecker` fails the build when two pools share any `_tags` tag, because a trigger or script reaching it would address both. `target_scope` and a group's own `getMapEntities` answer that. Lifting the refusal would still leave each copy's pool enrolling every copy's enemies, since `member_tag` is not scoped. A pool stays a scoped target so that the key reaches every kind a command reaches.

## Spelling
The door's `switch`, in each form.

```
// Proposed
target_tag=door  target_scope=group

// A mark inside the tag. One key, but a second grammar in a plain string, and
// `refs` and `--with-refs` in the map tool would have to learn it.
target_tag=./door

// A second key that names one target. Matches `carrier`, but a double door needs
// two switches, and traps, spawners and pools have no `name` key.
target=door

// A flag. Shorter, but says nothing about what is limited, and has no room for a
// third reach.
group_only=1
```

`target_scope` has no listed value for the whole map: absence means it, as the owner asked for override keys (2026-10-26, portal granularity).

A script reaching one copy's launchers, in each form.

```ts
// Chosen (owner, 2026-12-24). Parent, then children.
for (const trap of getMapGroups("dart_trap"))
  trap.getMapEntities("trap", { tag: "launcher" });

// The group as a filter. After a rename the first group is missing, and a
// missing filter field reads as no filter, so the script wires the whole map.
// TypeScript could raise; a Luau table cannot tell nil from an absent key.
getMapEntities("trap", { tag: "launcher", group: getMapGroups("dart_trap")[0] });

// Start from one member and look for others with it. No name in the level file,
// but plate and launcher are siblings, so the loop hides what it repeats over.
// It needs an outward search for nested groups, and a rule to stop that search
// at another copy. Also tried as sameGroupAs, groupOf and beside.
for (const plate of getMapEntities("trigger", { tag: "plate" }))
  getMapEntities("trap", { tag: "launcher", siblingOf: plate });

// A tag on the group. TrenchBroom drops custom keys from a group when it saves.
// A marker entity inside the group could carry one, at the cost of a new class
// and a step the author can forget.
getMapGroups({ tag: "dart_trap" });
```

What the choice costs: a group's name becomes something scripts depend on. The build's warning on a name with no group is the guard, since TrenchBroom will rename one without a word.

## What this changes for E26 phase 4
That plan already covers names, `target_scope` and attack pools under flattening. Scripts add these, for the fresh review its phase 4 gets once this brief is in.
- **`extract` can break a script.** It renames a group `dart trap` to `prefab:dart_trap@…`, and scripts then see `dart_trap`. Its report should name each script that holds the old name, as a rename of an entity does (`verbs/edit/refs.rs`).
- **Flattening removes a group a script may name.** An inner group goes when a prefab is written. `extract` can check the inner groups' names against scripts the same way.
- **A prefab that needs a script does not carry it.** `extract` and `place` move map text only. The level's own script has to hold the loop.
- **The compiler reads the instance name's form**, so a change to `prefab:<name>@<version>` there changes the reader here.

## Pins
Orderings the Acceptance rows cite.

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| P1 | Level with groups, then one with none; also a restart of the same level | unload, install, level script | The script sees only the installed level's groups. With none, every `getMapGroups` call returns an empty array. A map with no groups writes no section, so install has to clear the last tree |
| P2 | Three groups of one name: one holds only fog, one only a bake-only or buried light, one a trap | parse, buried-light check, level script at build, pack, level script at load | One tree serves both runs. The group whose only light has no place in the level is in neither |
| P3 | Three copies of a sliding door, one turned a quarter | paths resolve at parse, then the navigation bake and the mover light check read them | Each door is posed along its own nodes. Poses are offsets from the first node, so copies that are only moved pass on a map-wide lookup too |
| P4 | One level load with groups | lights, volumes and movers spawn, built-in placements spawn, the level script runs, other placements spawn, the command warning runs | Every member a script can query has its group before the script runs. A scoped switch's warning reads groups after the last placement |
| P5 | A mod script is edited while a grouped level runs | reload commit, recompose, the next press | The level script does not run again: it is baked into the map. Each plate still drives its own copy, by the member ids it bound at load |
| P6 | One unnamed body in a mod script, scoped to two different sets of levels, and in a level script; then a reload that removes the mod's copies | mod load, level tags matched, mod and level sets joined, a press; reload commit, recompose, a press | The collapse follows the tag match and never edits the kept lists. The reaction runs once per press in a level of either set, and once after the reload |
| P7 | A script takes the first group of a name no group has, and asks it for its entities | level script at build: the query answers empty, the script throws, the build fails | The build's output names the missing group as well as the error |
| P8 | Two copies share an unnamed reaction that waits, then plays a sound | plate A pressed, plate B pressed while A's wait runs | Bound to each plate: both sounds play. Reached through each copy's own reaction with `fire`: one sound, as for any one reaction |
