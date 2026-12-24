# E22--group-scoped-names

Brief · resumable · Epic 22 · reads: `context/lib/scripting.md` §2 (Reaction composition), §12 (Entity addressing) · `context/lib/build_pipeline.md` §Source-format neutrality, §Edit verbs, §Custom FGD, §Map groups, §PRL section IDs, §Navigation bake · `context/lib/entity_model.md` §Components · `context/lib/networking.md` §Level identity · `context/plans/done/E22--group-recognition/`, `context/plans/done/E22--assembly-carried-members/` · research: `research.md` · read at dc8f0319

**Sequence:** before phase 4 (prefabs) of `E26--map-cli-authoring`, which waits for it (owner, 2026-12-24). The map tool step here goes best after its phases 1 to 3 land (Path, Order); the rest has no order against them.

## Problem
The owner wants prefabs that hold working parts: a door with its switch, or a button that lights a lamp (2026-12-24). Today a copy of such a group is wired to the original, because the map and its scripts say what refers to what with names and tags that the whole map shares. A repeated waypoint or teleporter name fails the build. A light comes loose once two movers share a name. A `target_tag` opens every copy's door. A script can hold one exact pressure plate, but nothing tells it which launchers belong with that plate. When this is done, a mapper or an agent copies a group any number of times with no key changed, and each copy works on its own; one script loop wires every copy, those added later included.

## Decisions

**Copies**
- **A group's name is what the author typed in TrenchBroom.** The stock `Unnamed` and a blank count as no name. A placed prefab is named `prefab:<name>@<version>` (`E26--map-cli-authoring`), and its name here is `<name>`: the version changes with every edit to the prefab, and nothing outside the map tool should have to know it. A `prefab:` name with no version, or one that cannot be read, gives `<name>` too, as the map tool reads it.
- **Two groups are copies when they share a link id or a name.** TrenchBroom's Duplicate gives the new group a fresh link id, so the name is often the only sign left. A group is never a copy of one it sits in. `done/E22--group-recognition` drew no such relation and left it to `E22--kinematic-instancing`; this brief draws it for wiring only, and says nothing about shared geometry.

**Name lookup**
- **The closest match wins.** From the referring entity's own group outward to the map, each level offers what sits directly in it, then what sits in groups inside it. The first of these with a match decides. Direct members go first so that placing a door whose waypoint is `start` cannot disturb an ungrouped lift that uses `start`. The outward step stays because authored paths leave their group (`campaign-test`'s crusher).
- **Two equally close matches are ambiguous.** An ambiguous waypoint or destination fails the build and names each match with its group. An ambiguous `carrier` warns and leaves the light unbound, as a duplicate mover name does today (`done/E22--assembly-carried-members`).
- **A map whose names are unique resolves as before.** The closest match is then the only one.
- **The rule covers `path`, `next`, `carrier`, and every key that names a `teleport_destination`**: `target` and `landmark` on `trigger_teleport` and `ghost_link`, `landmark` on `level_seam`. Each is looked up from the entity that holds the key, so `next` starts at its waypoint, not at the mover. Grouped lights bind through it too.
- **A path or carrier that lands in a copy of any group around it warns** (owner, 2026-12-24), naming both. Delete one copy's waypoint and the lookup falls outward to a sibling's, which would send the door across the map.
- **A `landmark` that lands in a copy of any group around it fails the build** (owner, 2026-12-24), naming both, on a teleporter, a ghost link or a seam. It marks a spot in its own copy, a missing one fails today, and the wrong one puts the player down in the wrong place. `target` is exempt: joining two copies is its job.
- **A node name is unique within one mover's path, or the build fails.** That is the scope `goToPathNode` and `go_to_path_node` already search.
- **Layers do not scope names.** A layer organizes the editor view; moving a door to another one must not rewire it.
- **A `level_seam` name stays unique in its map.** It pairs two maps and names a checkpoint set.

**Switches and triggers**
- **`target_scope` = `group` on `switch` and `trigger_volume` keeps `target_tag` inside the group.** Tags are shared on purpose, so the key is stated per entity (owner, 2026-12-24) and the default stays. The author still addresses by tag, as `build_pipeline.md` §Custom FGD commits to; only the reach narrows. Absent or blank reaches the whole map, as today. Any other value fails the build, and so does the key with no `target_tag`.
- **It reaches every target in the entity's own group, groups nested in it included, and nothing outside** (owner, 2026-12-24). The own group is the innermost one that holds the switch. A target is a mover, trap, spawner or attack pool carrying the tag. One group may hold a double door, so fan-out stays.
- **With no target there, the build fails** and names the switch, the tag and the group. An unmatched `target_tag` is silent today; here the author stated a fact the map contradicts, and an agent cannot see a dead switch.
- **On an ungrouped entity it warns and reaches the whole map.** A prefab file opened alone has no group around its contents and must still build.
- **A grouped switch with no `target_scope` warns when its tag reaches targets both in a group around it and in a copy of that group** (owner, 2026-12-24). That is the forgotten key, and it is silent today. An author who means the wide reach moves the switch out of the group.

**Scripts**
- **A script finds the groups by name, then asks each for what is inside it** (owner, 2026-12-24). `getMapGroups(name)` returns every group with that name, in map order, nested ones included. Each has its own `getMapEntities`, which takes what the global one takes and returns the matches anywhere inside the group, never outside it. The copy is the thing a script repeats over, so it is the thing it holds. A group that is not there has nothing to call, so a script cannot fall back to the whole map by mistake.
- **It works for every kind `getMapEntities` answers**: lights, fog, glow, emitters, movers, triggers, spawners, traps and the rest. The set of groups is fixed when the level loads, so `getMapGroups` follows `getMapEntities`: an array now, only in a level's script (`done/sdk-addressing-model`).
- **A group that holds nothing a script can reach is not returned.** The build warns when a name returns nothing, and says which it is: no group has the name, or one has it and holds nothing scripts reach, such as brushes, waypoints or props. Renaming a group in TrenchBroom breaks the script that names it, and nothing else would say so.
- **The build and the level give a script the same answer for map lights and every member kind the build answers.** The build runs the level script to learn which baked lights will animate, and a different answer would leave a copy's lamp dark. Fog, glow and emitters answer empty at build, as today.
- **Unnamed reactions with the same body are one reaction** (owner, 2026-12-24). Today a name derived from the body is shared and every match runs, so a sound defined alone in the loop would play once per copy on each press. This holds for every script, in a loop or not. It narrows "same-name reactions are not deduplicated" (`scripting.md` §2); named reactions keep that rule.

**Placement**
- **The level file records the group tree, each group's name, and the group of each entity a script can ask for, with no link id or editor id** (owner, 2026-12-24). Every target of a scoped tag is one of those. `build_pipeline.md` §Source-format neutrality has groups "flattened into the world or dropped"; here they become the engine's own assembly, which Epic 22 set out to add. An assembly is an index on entities, never an entity itself. This overturns "assemblies are compile-time only" (`done/E22--group-recognition`) and the hub's "compile-time unit": scripts and scoped tags both need the tree once the level is loaded.
- **The compiler settles names; a scoped tag is matched at run time inside its group.** A tag stays late bound, scoped or not, as today.
- **Each mover carries its own ordered nodes**, and the map-wide waypoint table goes. Older versions of the mover and trigger sections leave the decoder, and maps are recompiled.
- **The map tool judges references by the same rule.** Renaming a waypoint in one of two door copies refuses, where today it passes and breaks that copy; `--with-refs` rewrites only references that reached the renamed entity. `clone` stops warning that a copied name reaches every copy where it no longer does.

**Not doing**
- Narrowing a reaction that names a tag itself, or a mod-wide `defineTriggerEvent`. Both are tag rules by design; a script that wants one copy uses members.
- A door's `open_event` and its siblings reaching one copy. They fire a name, and a mover has no `on`. Follow-up in `research.md`.
- A `command` that drives a light with no script. Until that follow-up (`research.md`), a prefab that lights a lamp works only in a level whose script holds the loop.
- `ghost_tags`, `member_tag` and `spawned_tags`: enemies from copied spawners still answer to one tag. Follow-up in `research.md`.
- A light carried by a prop. Placed props spawn after the level script runs, so no script finds one, grouped or not. The author puts a map light beside the prop, in the group.
- A wait in one reaction that several copies reach through `fire`. It runs for one press at a time, as any one reaction does today, and a second copy's press during it is dropped (owner, 2026-12-24). Bound straight to each plate, it runs for each; the docs say to bind it there.
- Commands on a whole group, to switch it on or off as one: `E22--runtime-addressable-assemblies` can add them to what `getMapGroups` returns.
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
Any number of copies of a group named `dart_trap`, each holding a pressure plate, its launchers and a warning lamp. Normative for the names, the arguments and the calling pattern. `// Proposed design`.

```ts
import { defineReaction, getMapGroups } from "postretro";

export function setupLevel() {
  const traps = getMapGroups("dart_trap").map((trap) => {
    const plates = trap.getMapEntities("trigger", { tag: "plate" });
    const launchers = trap.getMapEntities("trap", { tag: "launcher" });
    const lamps = trap.getMapEntities("light", { tag: "warning" });
    const spring = defineReaction([
      lamps.map((lamp) => lamp.fade({ from: 0, to: 1, periodMs: 800 })),
      launchers.map((launcher) => launcher.fire()),
    ]);
    return { spring, steps: plates.map((plate) => plate.on("enter", [spring])) };
  });
  return {
    reactions: traps.map((t) => t.spring),
    triggerEvents: traps.flatMap((t) => t.steps),
  };
}
```

## Acceptance

### Automated
**Copies stand alone**
- [ ] The door above, copied to three groups, builds as plain groups and as linked copies. Each door travels its own nodes and each light rides its own door.
- [ ] With one of three door copies turned a quarter, the navigation bake and the mover light check pose each door along its own nodes (P3).
- [ ] Pressing one copy's switch moves that copy's door alone. A `trigger_volume` with the key does the same on touch and on use. With the key absent, and with it blank, every door moves.
- [ ] On a host with a client, the client's press moves the same one door on both.
- [ ] `goToPathNode("open")` on one copy's handle, and a scoped `go_to_path_node` command, each move that copy alone.

**Closest match**
- [ ] An ungrouped lift using `start` keeps its path beside a group that also holds a `start`.
- [ ] A mover beside its waypoints' nested group binds to them, in each of two copies.
- [ ] A door group inside a room group that has its own `open`: the door takes its own, the room's lift takes the room's.
- [ ] A grouped waypoint whose `next` is ungrouped binds, with no warning.
- [ ] An ungrouped lift's `path` names a waypoint only one of two groups holds, and that waypoint's `next` is `open`, which both hold: it takes the one in its own group, with no warning.
- [ ] Every dev map builds each mover's path from the same waypoints as a map-wide lookup gives.
- [ ] Two teleporter pairs in two groups with the same names each stay in their group. So do two seamless teleporters' landmarks and a ghost link's landmark. A teleporter in one room group whose destination is in another binds, with no warning.
- [ ] The same door in two layers with no group fails as ambiguous. Two seams with one name fail, grouped or not.

**Refusals and warnings**
- [ ] Two loose waypoints with one name fail once something refers to them, and the message names both. Two that nothing refers to build, with the existing unreached warning for each. An ambiguous `carrier` warns, and the light stays unbound.
- [ ] Two ungrouped destinations with one name fail once a teleporter's `target`, a ghost link's `landmark` or a seam's `landmark` names them, and the message names both. Two that nothing refers to build.
- [ ] Of two copies, one missing `open`: the build warns and names both groups. With three, it fails as ambiguous.
- [ ] Of two copies whose lamp states `carrier=door`, one with its door deleted: the lamp rides the other copy's door, and the build warns and names both groups.
- [ ] Of two copies of a room, one with its landmark deleted: the build fails and names both groups, for a seamless teleporter and for a ghost link. A `target` in the other copy binds, with no warning. A seam's `landmark` in a copy of its group fails too, with the two seams named apart, and the message names both groups.
- [ ] A room is copied, with its door and its seamless teleporter in inner groups, and a waypoint and a landmark directly in the room. With one room's waypoint deleted, the build warns and names both rooms. With its landmark deleted, the build fails and names both.
- [ ] A waypoint no mover reaches warns, though another copy's waypoint of that name is reached.
- [ ] A path that reaches two different waypoints of one name fails. So does a cycle.
- [ ] A scoped switch reaches both leaves of a double door in its group, a door in a group nested beside it, and a trap, a spawner and an attack pool carrying the tag, each with a command its kind takes.
- [ ] A scoped switch in an inner group with no target there fails the build, though the group around it holds one.
- [ ] A room group holds a blast door group and an airlock group, each with a scoped switch and a door of one tag. Each switch moves its own door. With the blast door's mover deleted, the build fails and names that switch. Three copies of one door group in the room, plain and linked, do the same.
- [ ] Two placements of one prefab at different versions are copies: a switch without the key warns. Two groups named `Unnamed`, or with no name, and with different link ids are not, nor is an inner group with the name of the group around it: neither warns.
- [ ] Two linked copies both named `Unnamed`, and two linked copies of which one was renamed, are copies: a switch without the key warns.
- [ ] An ungrouped scoped switch warns and reaches every tagged target. `target_scope` with any other value fails, and so does the key with no `target_tag`.
- [ ] Regression guard: two copies of a group that holds an attack pool fail the build, as today, even with a scoped switch.
- [ ] A scoped switch whose command its targets do not accept gives the load warning an unscoped one gives, though another group holds a target of that tag that would accept it.
- [ ] A copied switch without the key warns, naming the switch, the tag and the other copy's group. The same switch moved out of the group does not, nor does one whose group has no copy. A room is copied, with its switch in an inner group and its door directly in the room: with no key, the switch warns.

**Scripts**
- [ ] The Scripting surface example, over three copies, plain and linked: stepping on one plate fires that copy's launchers and lights its lamp alone. Its Luau form does the same. A fourth copy works with no script change.
- [ ] The lamps in that map are baked point lights that start dark and do not state `_animated`. Each copy's lamp lights, so the build reserved every copy's.
- [ ] A copy with two plates fires from either. One with no plate, and one with no launcher, load, and the other copies still work.
- [ ] A group named `prefab:dart_trap@a1b2c3d4e` is found as `dart_trap`, beside one at another version, one named `prefab:dart_trap` and one named plainly. `getMapGroups("Unnamed")` and `getMapGroups("")` find nothing.
- [ ] For each kind the build answers, the build and the loaded level return the same members in the same order for the same group. `getMapGroups` gives the same groups in the same order: of three groups with one name, one holding only fog, one only a bake-only or buried light, and one a trap, both list the same two (P2).
- [ ] Each kind in the `getMapEntities` table is found inside its group, at any depth, and not from another group. With no filter, or no `tag`, a group gives every member of the kind it holds. All of it from a compiled map at level load (P4).
- [ ] A group inside another is found by its own name, and its members by either group. A group beside it, or an ungrouped entity with the tag, is not in the result.
- [ ] A name with no group returns an empty array, and `prl-build` warns with that name. A name only a group of brushes and waypoints has does the same, and the warning says the group holds nothing scripts reach. So does a name only a group of props, enemies and player starts has, at build and at load.
- [ ] Asking the first of an empty `getMapGroups` result for its entities stops the script with an error, in both languages. `prl-build` fails on that script, and its output still holds the warning with the group's name (P7). `getMapGroups` in a mod start script raises, as `getMapEntities` does.
- [ ] With an unnamed reaction in the loop that only plays a sound, bound to every copy's plate, one press plays it once. So does one that adds to a counter, and one reached through `fire`. The load gives no duplicate-name warning for it. Two unnamed reactions that differ both run. Two named alike both run, as today, those built from one unnamed handle included.
- [ ] The same unnamed reaction stands in a mod script twice, scoped to two different sets of levels, and in the level script. It runs once per press in a level of either set, and still once after a reload that removes it from the mod script (P6). With the mod in TypeScript and the level in Luau, each one's trigger still runs its reaction.
- [ ] Going from a level with groups to one with none, `getMapGroups` returns nothing. Restarting a level gives the same groups, once each, and each plate still drives its own copy (P1).
- [ ] Two copies' plates share one unnamed reaction that waits, then plays a sound. With the second plate pressed during the first one's wait, both sounds play (P8).
- [ ] After a hot reload of the mod's scripts while the level runs, each plate still drives its own copy (P5).

**Level file and tool**
- [ ] The mover, trigger and assembly sections round-trip. A map with no groups writes no assembly section and loads. Each malformed case in Wire format is refused, and so is an older version of the mover or trigger section.
- [ ] No link id, editor id or prefab version reaches the compiled level, and a script's `tags` hold only what the map authored.
- [ ] Moving or renaming one node of one copy changes the level content digest.
- [ ] With two plain copies of the door, renaming `open` in one refuses and names that copy's reference; with `--with-refs` it rewrites that reference and leaves the other copy alone. Removing it refuses.
- [ ] `clone` of the door group gives no warning about its names. `clone` of a loose waypoint a path uses warns that the build will find two.

### Manual
- [ ] Owner, TrenchBroom: duplicate the door group, make a linked duplicate, edit the linked one, save, build and play. Each switch opens its own door, and each lamp rides it.
- [ ] Owner, TrenchBroom: the same with the dart trap and the example script.

## Path
- **Resolve during parse**, once every entity is read: `resolve_kinematic_movers`, `resolve_carried_light_links`, `TeleporterParser::destinations`, `GhostLinkParser::finish` and the seams' `finish`. `MarkerTreeLink` holds the parent id each marker states, and is dropped after `assign_assembly_addresses`. `AssemblyMembers` holds triggers, movers and map entities, but not waypoints, destinations, fog or glow volumes, nor the light index the packed file uses.
- **Shape:** one pure function over a small group tree and a list of named members, which the map tool feeds from its own view. Rival: mint a unique name per copy in the parser and leave every later stage alone. It is smaller, but the minted name reaches `goToPathNode` and diagnostics.
- **Order:** names, then the assembly section with `target_scope`, then `getMapGroups` with the build's side of it, then the map tool. Each lands working. `E26--map-cli-authoring` phase 4 uses only the first two. The map tool step is best left until that plan's phases 1 to 3 are on `main`: their branch rewrites `verbs/edit/refs.rs` and the clone verbs, and adds `carried_lights.rs`, which finds a light's mover by today's map-wide rule with a parity test against the compiler. Whichever of the two lands second moves that file and its test to this lookup.
- **First slice:** two copies of a mover with two waypoints, from map text to two moving doors. It crosses the parser, both name walkers in the compiler, the section, the loader and mover spawn.
- **At run time** an entity needs its assembly from install on, machine-local and never replicated, as `MapOrdinal` is set today. `apply_direct_trigger_command` and `warn_unaccepted_trigger_commands` add the assembly test to their tag query.
- **At build time** `LightTable` carries lights and other members to `query_world_json`, which mirrors `worldQuery`. Both filter by tag today and take the assembly test together, and the table gains the groups. The lights-only table version goes with this change.
- **Unnamed reactions** get their name in the SDK (`autoReactionId`), and `DataRegistry` composes the level's set, where `warn_duplicate_reaction_names` runs. The engine cannot tell a derived name from an authored one today, hence the mark in the Boundary inventory. A named reaction built from an unnamed handle must not carry it. The collapse runs each time a set is composed, after `levels` are matched. TypeScript and Luau derive different names from one body.
- `prl-build` drops the script tool's output when it succeeds, and writes no result when the script throws, so the unknown-name warning has to come back either way.
- `path_waypoints` and its callers take resolved nodes: the loader, mover spawn, nav bake and light gate each walk names again today. The nav stage key folds every waypoint's `name` and `next` (`fold_mover_inputs`); it needs only the resolved origins.
- `level_content_digest` hashes `path` and the waypoint table, so its epoch moves. `see-through-surfaces` moves it too, to 5 on its branch. Take a number neither has used: the same one on both merges cleanly and hides the change.
- `parse.rs`, `runtime_movers.rs`, `entity_world_primitives.rs` and the script compiler's `light_membership.rs` are past 800 lines: the lookup goes in its own module, and mover resolution moves out of `parse.rs` first, in its own commit.
- `see-through-surfaces` also plans a new `KinematicGeometry` version and the end of the old readers. That brief names version 9. Whichever lands second takes the next number.
- `movement--blocking-volumes` plans a build warning for a mover whose path crosses a volume. It has to read the resolved nodes; whichever lands second makes it so.
- `movement--slope-following` splits `navmesh_bake.rs` and touches a `path_waypoints` caller, so a build that starts after it lands merges less.
- FGD: a `choices` key with no default, as `always_active`. The help text on `kinematic_waypoint` `name` and `teleport_destination` `name` says map-unique or implies it.
- Docs: a part on copying a group in `docs/level_design.md`; `docs/map-agent-guide.md` §References; `getMapGroups` in `docs/scripting-reference.md`, where "groups" already means `npcs()` and `players()`: say "map group" throughout. The same place says to put a map light beside a lit prop, and to bind a shared reaction that waits straight to each copy's trigger.
- The decisions are in `context/lib/`, marked as not built. Landing takes the marks off and states what shipped.

## Open questions
- Which crate holds the shared lookup, so the map tool runs the compiler's rule and not a copy of it — **delegated**
- What the names no modder sees are called: the raw group query, its field on `worldQuery`, and the mark on an unnamed reaction. One spelling in both languages — **delegated**

## Boundary inventory

| Name | Rust | Wire | JS / TS / Luau | FGD KVP |
|---|---|---|---|---|
| Target scope | canonical trigger field | `u8` in id 44 | n/a | `target_scope`: absent or `group` |
| Map groups by name | raw world query beside `worldQuery` | n/a; not replicated | `getMapGroups(name)` in TS and Luau | the group's name in TrenchBroom |
| Entities in a group | raw `worldQuery` field | n/a; not replicated | `getMapEntities(kind, filter?)` on `MapGroupHandle`; called with `:` in Luau | n/a |
| Map group | index on an entity | the new section | `MapGroupHandle`: `id` | n/a |
| Unnamed reaction | flag on the reaction, read from the manifest | n/a; not in the level file | a private field `defineReaction` writes when no name is given, absent from the typedefs | n/a |
| Path node | per-mover node | per-mover list in id 43 | `goToPathNode(node)`, unchanged | `name` and `next` on `kinematic_waypoint`, unchanged |

## Wire format
Little-endian. Strings are a `u32` byte length then UTF-8. Lists are a `u32` count then entries; an empty list is a count of 0. Each section reads its new version alone.

**KinematicGeometry, id 43, next free version.**
- In the mover record, the node list takes the place of the `path` string. Each node is its name string, then its origin as three `f32`.
- The waypoint table after the movers is gone; the section ends with the last mover.
- Refused: an empty list; one node on a mover with no spin; a blank or repeated name in one list; a non-finite origin; two nodes in a row no farther apart than the minimum segment; a first node that is not the mover's origin.

**TriggerVolumes, id 44, version 3.** Appended to each record after `on_exit`:
- `u8` scope of the target tag: 0 whole map, 1 the trigger's own group, which the assembly section gives. An ungrouped entity that states the key is written as 0.
- Refused: another value; 1 with a blank `target_tag`.
- 1 on a trigger the assembly section does not list fails the load.

**Assemblies, new section, id 67, version 1.** It records an entity that is in a group and that some `getMapEntities` kind answers, and is written when there is one; absent means there is none.
- `u16` version.
- The tree: a list of groups, each a name string, then a `u32` parent index, `0xFFFFFFFF` for none. A group with no name has an empty string. Groups are in map order, but a parent comes before its children. A group with no recorded entity in it, at any depth, is left out.
- The members: a list of `u8` table, `u32` record position in that table, `u32` assembly index. Tables: 0 AlphaLights (id 18), 1 MapEntity (id 29), 2 FogVolumes (id 30), 3 KinematicGeometry movers (id 43), 4 TriggerVolumes (id 44), 5 Emissive volumes (id 60). From MapEntity come spawners, traps, attack pools, emitters, and the companions of teleporters, seams and ghost links; props, enemies and player starts are not recorded.
- Ordered by table, then position, with no repeats. An entity's assembly is the innermost group that holds it.
- Refused: another version or table; a parent at or after its child; an assembly index past the tree; members out of order or repeated; an empty tree.
- A position its table lacks fails the load.
