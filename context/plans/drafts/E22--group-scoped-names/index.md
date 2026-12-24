# E22--group-scoped-names

Brief · resumable · Epic 22 · reads: `context/lib/scripting.md` §12 (Entity addressing) · `context/lib/build_pipeline.md` §Source-format neutrality, §Edit verbs, §Custom FGD, §PRL section IDs, §Navigation bake · `context/lib/entity_model.md` §Components · `context/lib/networking.md` §Level identity · `context/plans/done/E22--group-recognition/`, `context/plans/done/E22--assembly-carried-members/` · research: `research.md` · read at dc8f0319

**Sequence:** before phase 4 (prefabs) of `E26--map-cli-authoring`, which waits for it (owner, 2026-12-24). No order against its phases 1 to 3.

## Problem
The owner wants prefabs that hold working parts: a door with its switch, or a button that lights a lamp (2026-12-24). Today a copy of such a group is wired to the original, because the map and its scripts say what refers to what with names and tags that the whole map shares. A repeated waypoint or teleporter name fails the build. A light comes loose once two movers share a name. A `target_tag` opens every copy's door. A script can hold one exact switch, but nothing tells it which lamp stands beside that switch. When this is done, a mapper or an agent copies a group any number of times with no key changed, and each copy works on its own; one script loop wires every copy, those added later included.

## Decisions

**Copies**
- **Two groups are copies when they share a link id or a name the author gave.** TrenchBroom's Duplicate gives the new group a fresh link id, so the name is often the only sign left. A blank name does not count, nor does TrenchBroom's stock `Unnamed`. A group is never a copy of one it sits in. `done/E22--group-recognition` drew no such relation and left it to `E22--kinematic-instancing`; this brief draws it for wiring only, and says nothing about shared geometry.

**Name lookup**
- **The closest match wins.** From the referring entity's own group outward to the map, each level offers what sits directly in it, then what sits in groups inside it. The first of these with a match decides. Direct members go first so that placing a door whose waypoint is `start` cannot disturb an ungrouped lift that uses `start`. The outward step stays because authored paths leave their group (`campaign-test`'s crusher).
- **Two equally close matches are ambiguous.** An ambiguous waypoint or destination fails the build and names each match with its group. An ambiguous `carrier` warns and leaves the light unbound, as a duplicate mover name does today (`done/E22--assembly-carried-members`).
- **A map whose names are unique resolves as before.** The closest match is then the only one.
- **The rule covers `path`, `next`, `carrier`, and every key that names a `teleport_destination`**: `target` and `landmark` on `trigger_teleport` and `ghost_link`, `landmark` on `level_seam`. Each is looked up from the entity that holds the key, so `next` starts at its waypoint, not at the mover. Grouped lights bind through it too.
- **A path or carrier that lands in another copy of its own group warns**, naming both. Delete one copy's waypoint and the lookup falls outward to a sibling's, which would send the door across the map. Teleporters and ghost links are exempt: joining two copies is their job.
- **A node name is unique within one mover's path, or the build fails.** That is the scope `goToPathNode` and `go_to_path_node` already search.
- **Layers do not scope names.** A layer organizes the editor view; moving a door to another one must not rewire it.
- **A `level_seam` name stays unique in its map.** It pairs two maps and names a checkpoint set.

**Switches and triggers**
- **`target_scope` = `group` on `switch` and `trigger_volume` keeps `target_tag` inside the group.** Tags are shared on purpose, so the key is stated per entity (owner, 2026-12-24) and the default stays. The author still addresses by tag, as `build_pipeline.md` §Custom FGD commits to; only the reach narrows. Absent or blank reaches the whole map, as today. Any other value fails the build, and so does the key with no `target_tag`.
- **It takes the closest enclosing group that holds a target, and every target in it**, nested groups included, but never one inside a copy of a group the switch is in. Without that, a door deleted from one of three copies in a room would leave its switch opening the other two. A target is a mover, trap, spawner or attack pool carrying the tag. One group may hold a double door, so fan-out stays.
- **It never reaches past the outermost group.** With no target there, the build fails and names the switch, the tag, the group, and any target passed over because it is in a copy. An unmatched `target_tag` is silent today; here the author stated a fact the map contradicts, and an agent cannot see a dead switch.
- **On an ungrouped entity it warns and reaches the whole map.** A prefab file opened alone has no group around its contents and must still build.
- **A grouped switch with no `target_scope` warns when its tag reaches targets both in a group around it and in a copy of that group** (owner, 2026-12-24). That is the forgotten key, and it is silent today. An author who means the wide reach moves the switch out of the group.

**Scripts**
- **`getMapEntities` takes `sameGroupAs`, a member, and returns the matches in that member's group.** It follows the `target_scope` rule: the closest group around the member that holds a match, every match in it, in map order, never inside a copy and never past the outermost group. No match returns an empty array, as today. A member that is in no group logs a warning, and the whole map answers.
- **It works for every kind `getMapEntities` answers**: lights, fog, glow, emitters, movers, triggers, spawners, traps and the rest. Members are fixed when the level loads, so this adds a filter and no new kind of handle (`done/sdk-addressing-model`).
- **The build and the level give a script the same answer.** The build runs the level script to learn which baked lights will animate. A different answer there would leave a copy's lamp dark.

**Placement**
- **The level file records the group tree, which groups are copies, and which group each entity is in, with no name, link id or editor key.** Switches and scripts both read it, so there is one rule and one record. `build_pipeline.md` §Source-format neutrality has groups "flattened into the world or dropped"; here they become the engine's own assembly, which Epic 22 set out to add. An assembly is an index on entities, never an entity itself.
- **Names are settled by the compiler; a scoped tag is settled when the level loads.** Both ends of a scoped tag are placed in the map, so its reach cannot change in play. The compiler runs the same rule to check the map. A tag with no scope stays late bound, as today.
- **Each mover carries its own ordered nodes**, and the map-wide waypoint table goes. The loader, mover spawn, nav bake and light gate each walk names again today; one resolved path replaces them all. Older versions of the mover and trigger sections leave the decoder, and maps are recompiled.
- **The map tool judges references by the same rule.** Its rename guard counts a name as kept while any entity carries it, so renaming a waypoint in one of two door copies passes and breaks that copy. It refuses instead, and `--with-refs` rewrites only references that reached the renamed entity. `clone` stops warning that a copied name reaches every copy where it no longer does.

**Not doing**
- Narrowing a reaction that names a tag itself, or a mod-wide `defineTriggerEvent`. Both are tag rules by design; a script that wants one copy uses members.
- A door's `open_event` and its siblings reaching one copy. They fire a name, and a mover has no `on`. Follow-up in `research.md`.
- A `command` that drives a light with no script. Until that follow-up (`research.md`), a prefab that lights a lamp works only in a level whose script holds the loop.
- `ghost_tags`, `member_tag` and `spawned_tags`: enemies from copied spawners still answer to one tag. Follow-up in `research.md`.
- A handle for a whole group, to switch it on or off as one: `E22--runtime-addressable-assemblies` keeps that.
- Copying a group that holds an `ai_attack_pool`. The build still refuses two pools that share a tag (`done/E10--enemy-combat-movement`), since `member_tag` would still enrol every copy's enemies.
- Reaching a name inside a sibling copy. Give that end its own name.
- Capture scenes that force a mover by name: a developer tool, which takes the first match as it does now.
- Prefab files and placement: `E26--map-cli-authoring`. Shared geometry between copies: `E22--kinematic-instancing`.

### Authoring surface
One grouped door, copied as is. Normative for key names and values. `// Proposed design`.

```
group "blast_door"
  kinematic_mover     name=door  path=closed  move_mode=once  start_on_spawn=0  _tags=door
  kinematic_waypoint  name=closed  next=open
  kinematic_waypoint  name=open
  light_dynamic       (rides the group's one mover)
  switch              target_tag=door  target_scope=group  command=start
```

### Scripting surface
Two or more copies of a group that holds a button and its lamps. Normative for the filter's name, its argument and the calling pattern. `// Proposed design`.

```ts
import { defineReaction, getMapEntities } from "postretro";

export function setupLevel() {
  const shrines = getMapEntities("trigger", { tag: "shrine_button" }).map((button) => {
    const lamps = getMapEntities("light", { tag: "shrine_lamp", sameGroupAs: button });
    const glow = defineReaction(lamps.map((lamp) => lamp.fade({ from: 0, to: 1, periodMs: 800 })));
    return { glow, press: button.on("enter", [glow]) };
  });
  return {
    reactions: shrines.map((s) => s.glow),
    triggerEvents: shrines.map((s) => s.press),
  };
}
```

## Acceptance

### Automated
**Copies stand alone**
- [ ] The door above, copied to three groups, builds as plain groups and as linked copies. Each door travels its own nodes and each light rides its own door.
- [ ] Pressing one copy's switch moves that copy's door alone. A `trigger_volume` with the key does the same on touch and on use. With the key absent, and with it blank, every door moves.
- [ ] On a host with a client, the client's press moves the same one door on both.
- [ ] `goToPathNode("open")` on one copy's handle, and a scoped `go_to_path_node` command, each move that copy alone.

**Closest match**
- [ ] An ungrouped lift using `start` keeps its path beside a group that also holds a `start`.
- [ ] A mover beside its waypoints' nested group binds to them, in each of two copies.
- [ ] A door group inside a room group that has its own `open`: the door takes its own, the room's lift takes the room's.
- [ ] A grouped waypoint whose `next` is ungrouped binds, with no warning.
- [ ] Every dev map builds each mover's path from the same waypoints as a map-wide lookup gives.
- [ ] Two teleporter pairs in two groups with the same names each stay in their group. So do two seamless teleporters' landmarks and a ghost link's landmark. A teleporter in one room group whose destination is in another binds, with no warning.
- [ ] The same door in two layers with no group fails as ambiguous. Two seams with one name fail, grouped or not.

**Refusals and warnings**
- [ ] Two loose waypoints with one name fail once something refers to them, and the message names both. Two that nothing refers to build, with the existing unreached warning for each. An ambiguous `carrier` warns, and the light stays unbound.
- [ ] Of two copies, one missing `open`: the build warns and names both groups. With three, it fails as ambiguous.
- [ ] A path that reaches two different waypoints of one name fails. So does a cycle.
- [ ] A scoped switch reaches both leaves of a double door in its group, a door in a group nested beside it, and a trap, a spawner and an attack pool carrying the tag.
- [ ] A scoped switch in an inner group with no target takes the target in the group around it. With a target only outside the outermost group, the build fails.
- [ ] Three door copies in a room group, plain and linked, one with its door deleted: the build fails, naming that switch and the doors passed over. With a door loose in the room as well, the switch takes that door alone.
- [ ] Two groups named `Unnamed`, or with no name, and with different link ids are not copies: a switch in one takes a door in the other where a group holds both. A switch in a group named `door` takes a door in an inner group of the same name.
- [ ] An ungrouped scoped switch warns and reaches every tagged target. `target_scope` with any other value fails, and so does the key with no `target_tag`.
- [ ] Regression guard: two copies of a group that holds an attack pool fail the build, as today, even with a scoped switch.
- [ ] A scoped switch whose command its targets do not accept gives the load warning an unscoped one gives.
- [ ] A copied switch without the key warns, naming the switch, the tag and the other copy's group. The same switch moved out of the group does not, nor does one whose group has no copy.

**Scripts**
- [ ] The Scripting surface example, over three copies, plain and linked: pressing one button lights that copy's lamps alone. Its Luau form does the same. A fourth copy works with no script change.
- [ ] The lamps in that map are baked lights that start dark. Each copy's lamps light, so the build reserved every copy's.
- [ ] For each kind the build answers, the build and the loaded level return the same members in the same order for the same `sameGroupAs` query.
- [ ] Each kind in the `getMapEntities` table is found by a button in its own group, and not by one in another copy. A prop that carries a light, placed in the group, is found as a light.
- [ ] A button in an inner group finds a lamp in the group around it when its own has none, and both groups' lamps are not mixed when each has one. A lamp only outside the outermost group gives an empty array, and so does one only in another copy inside the same room. A button in an inner group of a copied shrine finds that shrine's lamp.
- [ ] `sameGroupAs` with no `tag` returns every member of the kind in the closest group that has one. A member that matches its own query is in the result.
- [ ] A member in no group warns and gets the whole map's matches. A value that is not a member of this level raises an error that names `sameGroupAs`, in both languages.
- [ ] After a hot reload of the level script, each button still drives its own lamps.

**Level file and tool**
- [ ] All three sections round-trip. A map with no groups writes no assembly section and loads. Each malformed case in Wire format, and an older version, is refused.
- [ ] No group name, link id or editor id, and no tag the map did not author, reaches the compiled level or a script's `tags`.
- [ ] Moving or renaming one node of one copy changes the level content digest.
- [ ] With two plain copies of the door, renaming `open` in one refuses and names that copy's reference; with `--with-refs` it rewrites that reference and leaves the other copy alone. Removing it refuses.
- [ ] `clone` of the door group gives no warning about its names. `clone` of a loose waypoint a path uses warns that the build will find two.

### Manual
- [ ] Owner, TrenchBroom: duplicate the door group, make a linked duplicate, edit the linked one, save, build and play. Each switch opens its own door, and each lamp rides it.
- [ ] Owner, TrenchBroom: the same with a button and a baked lamp wired by the example script.

## Path
- **Resolve during parse**, once every entity is read: `resolve_kinematic_movers`, `resolve_carried_light_links`, `TeleporterParser::destinations`, `GhostLinkParser::finish` and the seams' `finish`. `MarkerTreeLink` holds the parent id each marker states, and is dropped after `assign_assembly_addresses`. `AssemblyMembers` holds triggers, movers and map entities, but not waypoints or destinations.
- **Shape:** one pure function over a small group tree and a list of named members, which the map tool feeds from its own view. Rival: mint a unique name per copy in the parser and leave every later stage alone. It is smaller, but the minted name reaches `goToPathNode` and diagnostics.
- **Order:** names, then the assembly section with `target_scope`, then the script filter with the build's side of it, then the map tool. Each lands working.
- **First slice:** two copies of a mover with two waypoints, from map text to two moving doors. It crosses the parser, both name walkers in the compiler, the section, the loader and mover spawn.
- **At run time** an entity needs its assembly from install on, machine-local and never replicated, as `MapOrdinal` is set today. `apply_direct_trigger_command` and `warn_unaccepted_trigger_commands` add the assembly test to their tag query. One function over the section serves the compiler's check, the level load, and the script query on both sides. Rival: the compiler lists each scoped switch's targets. It keeps groups out of the file, and leaves scripts with no answer.
- **At build time** `LightTable` carries lights and other members to `query_world_json`, which mirrors `worldQuery`. Both filter by tag today and take the assembly test together. The lights-only table version goes with this change. Fog, glow and emitters answer empty at build, as now.
- `AssemblyMembers` does not hold fog or glow volumes either, nor the light index the packed file uses.
- `path_waypoints` and its callers take resolved nodes. The nav stage key folds every waypoint's `name` and `next` (`fold_mover_inputs`); it needs only the resolved origins.
- `level_content_digest` hashes `path` and the waypoint table, so its epoch moves.
- `parse.rs`, `runtime_movers.rs`, `entity_world_primitives.rs` and the script compiler's `light_membership.rs` are past 800 lines: the lookup goes in its own module, and mover resolution moves out of `parse.rs` first, in its own commit.
- `see-through-surfaces` also plans a new `KinematicGeometry` version and the end of the old readers. Whichever lands second takes the next number.
- FGD: a `choices` key with no default, as `always_active`. The help text on `kinematic_waypoint` `name` and `teleport_destination` `name` says map-unique or implies it.
- Docs: a part on copying a group in `docs/level_design.md`; `docs/map-agent-guide.md` §References; `sameGroupAs` in `docs/scripting-reference.md` §getMapEntities, where "group" already means `npcs()` and `players()`.
- At promotion: the neutrality table row, `scripting.md` §12 (Members), and the Epic 22 hub, whose runtime-addressable spec keeps only the whole-group handle.

## Open questions
- Is `sameGroupAs` the right name? Scripts already use "group" for `npcs()` and `players()`. Recommended: keep it. It is TrenchBroom's word and the map key's value, and it takes a member, so passing `npcs()` is a type error. Rivals are in `research.md` §Spelling. — owner decides — **blocks build**
- Which crate holds the shared lookup, so the map tool runs the compiler's rule and not a copy of it — **delegated**

## Boundary inventory

| Name | Rust | Wire | JS / TS / Luau | FGD KVP |
|---|---|---|---|---|
| Target scope | canonical trigger field | `u8` in id 44 | n/a | `target_scope`: absent or `group` |
| Same-group filter | raw world query field | n/a; not replicated | `sameGroupAs` in TS and Luau | n/a |
| Assembly | index on an entity | the new section | not visible | n/a |
| Path node | per-mover node | per-mover list in id 43 | `goToPathNode(node)`, unchanged | `name` and `next` on `kinematic_waypoint`, unchanged |

## Wire format
Little-endian. Strings are a `u32` byte length then UTF-8. Lists are a `u32` count then entries; an empty list is a count of 0. Each section reads its new version alone.

**KinematicGeometry, id 43, next free version.**
- In the mover record, the node list takes the place of the `path` string. Each node is its name string, then its origin as three `f32`.
- The waypoint table after the movers is gone; the section ends with the last mover.
- Refused: an empty list; one node on a mover with no spin; a blank or repeated name in one list; a non-finite origin; two nodes in a row no farther apart than the minimum segment; a first node that is not the mover's origin.

**TriggerVolumes, id 44, version 3.** Appended to each record after `on_exit`:
- `u8` scope: 0 whole map, 1 group. An ungrouped entity that states the key is written as 0.
- Refused: another value; 1 with a blank `target_tag`.
- 1 on a trigger the assembly section does not list fails the load.

**Assemblies, new section, next free id, version 1.** Written when some recorded entity is in a group; absent means none is.
- `u16` version.
- The tree: a list of groups, each a `u32` parent index, `0xFFFFFFFF` for none, then a `u32` copy set, `0xFFFFFFFF` for none. Groups with one set number are copies of each other, sets are numbered from 0 in order of first use, and a set has two groups or more. A parent comes before its children. A group with no recorded entity in it, at any depth, is left out.
- The members: a list of `u8` table, `u32` record position in that table, `u32` assembly index. Tables: 0 AlphaLights (id 18), 1 MapEntity (id 29), 2 FogVolumes (id 30), 3 KinematicGeometry movers (id 43), 4 TriggerVolumes (id 44), 5 Emissive volumes (id 60). Teleporters, seams and ghost links are recorded through their MapEntity companions.
- Ordered by table, then position, with no repeats. An entity in no group is not listed.
- Refused: another version or table; a parent at or after its child; a copy set of one, or numbered out of order; an assembly index past the tree; members out of order or repeated; an empty tree.
- A position its table lacks fails the load.
