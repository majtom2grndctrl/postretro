# E22--group-scoped-names

Brief · compact · Epic 22 · reads: `context/lib/build_pipeline.md` §Source-format neutrality, §Edit verbs, §Custom FGD, §PRL section IDs, §Navigation bake · `context/lib/entity_model.md` §Components · `context/lib/networking.md` §Level identity · `context/plans/done/E22--group-recognition/`, `context/plans/done/E22--assembly-carried-members/` · research: `research.md` · read at dc8f0319

**Sequence:** before phase 4 (prefabs) of `E26--map-cli-authoring`, which waits for it (owner, 2026-12-24). No order against its phases 1 to 3.

## Problem
The owner wants reusable door prefabs. Today a door, lift or platform cannot be copied. A `kinematic_mover` finds its waypoints by names looked up across the whole map, and a repeated waypoint name fails the build. Two more wires cross between copies: a `target_tag` reaches every mover carrying the tag, so one switch opens every door, and a light grouped with a mover comes loose once two movers share a name. Teleporter, ghost link and seam landmark names fail as waypoint names do, and take the same rule. When this is done, a mapper or an agent groups a door with its waypoints, light and switch, copies the group any number of times with no key changed, and each copy works on its own.

## Decisions

**Name lookup**
- **The closest match wins.** From the referring entity's own group outward to the map, each level offers what sits directly in it, then what sits in groups inside it. The first of these with a match decides. Direct members go first so that placing a door whose waypoint is `start` cannot disturb an ungrouped lift that uses `start`. The outward step stays because authored paths leave their group (`campaign-test`'s crusher).
- **Two equally close matches are ambiguous.** An ambiguous waypoint or destination fails the build and names each match with its group. An ambiguous `carrier` warns and leaves the light unbound, as a duplicate mover name does today (`done/E22--assembly-carried-members`).
- **A map whose names are unique resolves as before.** The closest match is then the only one.
- **The rule covers `path`, `next`, `carrier`, and every key that names a `teleport_destination`**: `target` and `landmark` on `trigger_teleport` and `ghost_link`, `landmark` on `level_seam`. Each is looked up from the entity that holds the key, so `next` starts at its waypoint, not at the mover. Grouped lights bind through it too.
- **A path or carrier that lands in another copy of its own group warns**, naming both. Delete one copy's waypoint and the lookup falls outward to a sibling's, which would send the door across the map. A copy here is a group that shares the name or the link id. Teleporters and ghost links are exempt: joining two copies is their job.
- **A node name is unique within one mover's path, or the build fails.** That is the scope `goToPathNode` and `go_to_path_node` already search.
- **Layers do not scope names.** A layer organizes the editor view; moving a door to another one must not rewire it.
- **A `level_seam` name stays unique in its map.** It pairs two maps and names a checkpoint set.

**Switches and triggers**
- **`target_scope` = `group` on `switch` and `trigger_volume` keeps `target_tag` inside the group.** Tags are shared on purpose, so this is stated per entity and never a changed default. The author still addresses by tag, as `build_pipeline.md` §Custom FGD commits to; only the reach narrows. Absent or blank reaches the whole map, as today. Any other value fails the build, and so does the key with no `target_tag`.
- **It takes the closest enclosing group that holds a target, and every target in it**, nested groups included. A target is a mover, trap, spawner or attack pool carrying the tag. One group may hold a double door, so fan-out stays.
- **It never reaches past the outermost group.** With no target there, the build fails and names the switch, the tag and the group. An unmatched `target_tag` is silent today; here the author stated a fact the map contradicts, and an agent cannot see a dead switch.
- **On an ungrouped entity it warns and reaches the whole map.** A prefab file opened alone has no group around its contents and must still build.

**Placement**
- **The compiler resolves; run time receives the answer.** Groups are source vocabulary (`build_pipeline.md` §Source-format neutrality), so the level file carries no group, no scope to search and no minted tag a script could see. This keeps the rule of `drafts/E22--kinematic-assemblies`.
- **Each mover carries its own ordered nodes**, and the map-wide waypoint table goes. The loader, mover spawn, nav bake and light gate each walk names again today; one resolved path replaces them all. Older versions of both sections leave the decoder, and maps are recompiled.
- **The map tool judges references by the same rule.** Its rename guard counts a name as kept while any entity carries it, so renaming a waypoint in one of two door copies passes and breaks that copy. It refuses instead, and `--with-refs` rewrites only references that reached the renamed entity. `clone` stops warning that a copied name reaches every copy where it no longer does.

**Not doing**
- Scoping tags in scripts, `ghost_tags`, `member_tag` or `spawned_tags`. An `on_fire` reaction that finds its door by tag still finds every copy: that needs a script-side handle, `E22--runtime-addressable-assemblies`.
- Copying a group that holds an `ai_attack_pool`. The build still refuses two pools that share a tag (`done/E10--enemy-combat-movement`): scripts reach a pool by tag, and `member_tag` would still enrol every copy's enemies.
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
- [ ] An ungrouped scoped switch warns and reaches every tagged target. `target_scope` with any other value fails, and so does the key with no `target_tag`.
- [ ] Regression guard: two copies of a group that holds an attack pool fail the build, as today, even with a scoped switch.
- [ ] A scoped switch whose command its targets do not accept gives the load warning an unscoped one gives.

**Level file and tool**
- [ ] Both sections round-trip. Each malformed case in Wire format, and an older version, is refused.
- [ ] No group name, link id or `target_scope` text, and no tag the map did not author, reaches the compiled level or a script's `tags`.
- [ ] Moving or renaming one node of one copy changes the level content digest.
- [ ] With two plain copies of the door, renaming `open` in one refuses and names that copy's reference; with `--with-refs` it rewrites that reference and leaves the other copy alone. Removing it refuses.
- [ ] `clone` of the door group gives no warning about its names. `clone` of a loose waypoint a path uses warns that the build will find two.

### Manual
- [ ] Owner, TrenchBroom: duplicate the door group, make a linked duplicate, edit the linked one, save, build and play. Each switch opens its own door, and each lamp rides it.

## Path
- **Resolve during parse**, once every entity is read: `resolve_kinematic_movers`, `resolve_carried_light_links`, `TeleporterParser::destinations`, `GhostLinkParser::finish` and the seams' `finish`. `MarkerTreeLink` holds the parent id each marker states, and is dropped after `assign_assembly_addresses`. `AssemblyMembers` holds triggers, movers and map entities, but not waypoints or destinations.
- **Shape:** one pure function over a small group tree and a list of named members, which the map tool feeds from its own view. Rival: mint a unique name per copy in the parser and leave every later stage alone. It is smaller, but the minted name reaches `goToPathNode` and diagnostics.
- **First slice:** two copies of a mover with two waypoints, from map text to two moving doors. It crosses the parser, both name walkers in the compiler, the section, the loader and mover spawn.
- **Scoped targets at run time:** `mover_id` finds a mover, and `MapOrdinal`, which `apply_classname_dispatch` sets, finds a trap, spawner or pool. `apply_direct_trigger_command` and `warn_unaccepted_trigger_commands` select by tag today. Rival: resolve every `target_tag` in the compiler, for one way of finding targets. A tag with the whole map as its reach stays late bound, so it still finds a target that a later feature spawns at run time.
- `path_waypoints` and its callers take resolved nodes. The nav stage key folds every waypoint's `name` and `next` (`fold_mover_inputs`); it needs only the resolved origins.
- `level_content_digest` hashes `path` and the waypoint table, so its epoch moves.
- `parse.rs` and `runtime_movers.rs` are past 800 lines: the lookup goes in its own module, and mover resolution moves out of `parse.rs` first, in its own commit.
- `see-through-surfaces` also plans a new `KinematicGeometry` version and the end of the old readers. Whichever lands second takes the next number.
- FGD: a `choices` key with no default, as `always_active`. The help text on `kinematic_waypoint` `name` and `teleport_destination` `name` says map-unique or implies it.
- Docs: a "Copying a door" part in `docs/level_design.md` §Movers; `docs/map-agent-guide.md` §References.

## Open questions
- Are `target_scope` and `group` the right words for the key and its value? Rivals are in `research.md` §Spelling. — owner decides — **blocks build**
- Should a grouped switch with no `target_scope` warn when its tag reaches targets both in its own group and in a copy of that group? Recommended: yes. It is the Problem's own mistake, silent today, and an author who means it moves the switch out of the group. — owner decides — **blocks build**
- Which crate holds the shared lookup, so the map tool runs the compiler's rule and not a copy of it — **delegated**

## Boundary inventory

| Name | Rust | Wire | JS / TS / Luau | FGD KVP |
|---|---|---|---|---|
| Target scope | canonical trigger field | `u8` in id 44 | n/a | `target_scope`: absent or `group` |
| Path node | per-mover node | per-mover list in id 43 | `goToPathNode(node)`, unchanged | `name` and `next` on `kinematic_waypoint`, unchanged |

## Wire format
Little-endian. Strings are a `u32` byte length then UTF-8. Lists are a `u32` count then entries; an empty list is a count of 0. Each section reads its new version alone.

**KinematicGeometry, id 43, next free version.**
- In the mover record, the node list takes the place of the `path` string. Each node is its name string, then its origin as three `f32`.
- The waypoint table after the movers is gone; the section ends with the last mover.
- Refused: an empty list; one node on a mover with no spin; a blank or repeated name in one list; a non-finite origin; two nodes in a row no farther apart than the minimum segment; a first node that is not the mover's origin.

**TriggerVolumes, id 44, version 3.** Appended to each record after `on_exit`:
- `u8` scope: 0 whole map, 1 resolved.
- The `u32` ids of the movers it reaches, then the `u32` positions in the MapEntity section (id 29) of the traps, spawners and pools it reaches. Both lists ascend with no repeats.
- `target_tag` keeps the authored tag at either scope.
- Refused: another scope value; scope 0 with an entry; scope 1 with none or with a blank `target_tag`; a list out of order.
- A mover id or position the level lacks fails the load.
