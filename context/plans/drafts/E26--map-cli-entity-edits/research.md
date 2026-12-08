# E26--map-cli-entity-edits — research

Read at 18ad41150. Findings that inform the brief's decisions; the brief concludes, this file argues.

## Where the code stands

| Fact | Symbol | Consequence |
|---|---|---|
| Spans exist for brushes and faces only | `map/document.rs` `Brush.block`, `BrushLabel`, `Face.line` | Entity blocks, property lines, `// entity N` comments, the header and inter-entity text have no node yet |
| One splice consumer | `map/edit.rs` `Edit`/`apply`, used by `map/merge/rewrite.rs` `rewrite` | The move onto the tree touches `rewrite` and the text slicing in `merge/verify.rs` `verify`; `Plan::of`, `Fate`, `Shape`, `rule`, `pool`, `linked`, `scope` carry indices and survive |
| One outside reader of the raw text | `map/query/show.rs` `surface_text` | Reads a face line by span; reads the node's text after the move |
| View and Index borrow an immutable document | `View<'d>`, `Index<'d>` | No rebuild or incremental path; an operation after a mutation needs a fresh view or a new update path |
| Save refuses on any byte change on disk | `map/save.rs` `Opened::replace_with` | Feeds a tree serialiser unchanged |
| Linked proof covers `func_group` brushes only | `map/merge/linked.rs` `match_instances`, private `Motion` | Mirroring needs point entities in the correspondence and the motion exposed |
| Link partition covers `func_group` only | `map/scope.rs` `Selection`, `LinkSet`, `Scope::Tangled` | Nested links are tangled; merge skips and counts them |
| Instance lookup is composable, not direct | `view` `Group.linked`, `Group.linked_root`, `View::enclosing_groups` | A selection carries bare `ObjectId`s; the instance is derived |
| Locks are read, never enforced | `map/meta/mod.rs` `Region.locked` | The lock test is new |
| Texture sizes and lock shift already modelled | `map/query/diff/textures.rs` `TextureSizes`, `map/query/diff/lock.rs` `locked` | A locked move reuses the sizing rule `diff` checks it with |
| References already scanned | `map/query/refs.rs` `key_matches`, `script_matches`, `holds_token` | `--with-refs` rewrites what `key_matches` finds. `key_matches` scans every key, `classname` included, and dev maps tag entities with their own class name, so the edit leaves `classname` out |
| No FGD in the tool | `map/game_config.rs` embeds only `GameConfig.cfg` | The FGD embeds the same way |
| Only FGD scanner is a repo gate | `crates/xtask/src/environment_gates.rs` `fgd_class_keys` (no `base()` inheritance); `label_gates.rs` resolves inheritance | Unreachable from `crates/tool`; the tool owns its own reader |
| Merge's linked postcondition compares link sets by entity index and refuses any entity-count change | `map/merge/verify.rs` `verify`, `scope.rs` `LinkSet.instances` | The transaction's check compares instances by correspondence after the edit, not by position; merge keeps its own |
| Readers of FGD-typed keys disagree on text | `quake_map.rs` `parse_optional_int` (light keys; accepts `30.0`), `parse_color255` (i32, 0–255; rejects `255.0`), `parse_keyframe_animation` reads `period_ms` as `f32`; `parse.rs` `parse_kinematic_light_bounces`, `parse_kinematic_light_poses`, and `parse_map_file` for worldspawn's `corpse_budget` and `fog_pixel_scale` (a bad value reads as unset); `environment_volumes.rs` `parse_priority`; `authoring_regions.rs` `parse_stream_priority` | Plain digits pass every reader; `30.0` fails some. `period_ms` is typed `integer` but takes a fraction. The build lists every typed key with its reader |
| Tool already links the compiler; the build's per-light checks | `crates/tool/Cargo.toml` `postretro-level-compiler`; `parse.rs` `parse_map_file` light loop: `quake_map::translate_light` (`pub`, `LIGHT_CLASSNAMES`), then `authored_light_start_active` (crate-private); errors stop the build, warnings are logged inside | The light check calls one public per-light function the loop also calls. Area lights go through crate-private `translate_area_light`, which needs the brush, and stay with `check` |
| Compiler ignores undeclared keys | `level-compiler` `format/quake_map.rs` (only `UnknownClassname` for lights) | An FGD refusal is the tool's rule, not the compiler's |
| Markers declared | `sdk/TrenchBroom/postretro.fgd` `MapLabel`, `map_region` (`name`, `locked`), `map_note` (`text`); script tags are `_tags` | `label` passes the FGD check on every class but `worldspawn` |

## TrenchBroom 2026.2 write conventions

From the v2026.2 source (`lib/TbMdlLib/src/`). The Style module writes these; the Style rows check them against files TrenchBroom 2026.2 saved, and the manual round-trip row confirms them.

| Convention | Source |
|---|---|
| `// entity N` before each entity, N a whole-file counter from 0; `// brush N` per entity from 0; no indentation on key lines; no blank lines | `MapFileSerializer::doBeginEntity`, `doBrush`, `NodeSerializer::beginEntity` |
| Key order is in-memory order, classname not forced first; then `_tb_group` or `_tb_layer`, then `_tb_protected_properties` (keys joined by `;`) | `NodeSerializer::entity`, `NodeWriter.cpp` `doWriteNodes` |
| Group keys: `classname`, `_tb_type`, `_tb_name`, `_tb_id`, `_tb_linked_group_id`, `_tb_transformation` (non-identity only), then the parent's `_tb_group`/`_tb_layer` | `NodeSerializer::groupProperties` |
| File order: default layer (worldspawn and its loose brushes), its other children, then each custom layer; a group entity is followed by its children, recursively | `NodeWriter::writeMap`, `doWriteNodes` |
| `_tb_group` on a group's children holds the parent's `_tb_id`; `_tb_layer` only on direct children of a custom layer; default-layer children carry neither | `doWriteNodes` |
| Face points and Valve fields print shortest round-trip (`1`, not `1.0`; `-0` possible); texture name quoted only when empty or holding `"`, `\`, space or tab | `QuakeFileSerializer::writeFacePoints`, `writeValveMaterialInfo` |
| `origin` set through `vm::correct` (snap within 0.001) and updated in place; appended when absent; brush entities get no origin write | `Entity::setOrigin`, `Entity::transform`, `addOrUpdateProperty` |
| A transformed face maps its three stored points and snaps them within 0.001; points are not re-derived from vertices | `BrushFace::transform`, `correctPoints` |
| Lock on: offset = `correct(modOffset(oldCenterUV − newCenterUV, textureSize), 4)`; rotation = `correct(normalize_degrees(rot + angleDelta), 4)`; axes from `worldToTexSpace * inverse(transform)` | `ParallelUVCoordSystem::transform` |
| Faces sort by boundary normal then plane distance on every geometry update | `BrushFace::sortFaces`, `Brush::updateGeometryFromFaces` |
| Linked sync re-clones the source instance's children into each target under `target.T · source.T⁻¹`; children match by position | `LinkedGroupUtils.cpp` `updateLinkedGroups`, `visitChildrenPerPosition` |
| A target keeps its own values for keys in `_tb_protected_properties` (union of source's and target's lists); the re-add can move the key in key order | `preserveEntityProperties` |
| Group names kept per link id | `preserveGroupNames` |

### Not verified

- Stream precision of a non-integer `origin` (the vec3 `operator<<` looks like six significant digits).
- Whether a pure translation rewrites the Valve rotation field. Design doc §10 saw 0 become 270 on axes the tool wrote; the source suggests only float noise. A rotation inconsistent with the stated axes may be re-derived on load.
- How TrenchBroom rotates facing keys (`angle`, `angles`, `mangle`) when it transforms an entity (`EntityRotation` or its successor). Mirroring into a rotated instance depends on it.
- `LayerClassname` and `GroupClassname` string values (both read as `func_group` in existing fixtures).

## Lock test

The owner chose region membership (positive-volume overlap) for the lock, over touching and over the region's box. A hallway that only touches a locked region at a face stays editable; authors protect a room's walls by drawing the region brush over them. One rule then serves reads and locks. The design doc's bounds test would have locked every hallway butting against a locked room.

A brush that is not a closed solid has no volume, so it belongs to no region when read and would escape a membership lock; a locked region whose own brush is not a closed solid would lock nothing.

A locked region's own `map_region` entities are not members of their region (read-surface rule), so the lock covers them by a separate clause. A region brush is not in its own region either (`meta/mod.rs` `brush_regions`), and a group is in no region, only its members are (`Meta::regions_of`); the lock test therefore reaches through containers and treats a region's own brushes as its entity (O12, O13). The owner chose an explicit `--force-lock` override over the design doc's "no flag overrides it", for objects inside a lock only. A lock's own extent, its region's entity and brushes and its name, stays the author's under every flag: a forced run that removed or grew a lock would change what later runs protect, and nothing would flag it.

## Linked mirroring

TrenchBroom's sync is a whole-instance re-clone by child position. The tool reproduces its outcome per operation instead: each operation inside an instance runs once in every instance, carried by that instance's motion relative to the selected one. Both leave the instances copies; the tool's way leaves every untouched child's bytes alone.

A selection may hold corresponding objects from several instances, as `link:<id>` does. Applying the operation once per instance would apply a relative op twice per object. Operations therefore apply once per correspondence class: the first instance in file order the selection reaches is the source.

Carrying an edit into an existing mirrored instance applies that instance's reflection to the copy, as `merge-brushes --linked-groups` already reads mirrored instances. It does not write a new mirror, so design doc §9 item 7 (the `mirror` verb) stays open and does not bind this brief.

The link proof compares geometry, not keys, so instances can disagree on a key before an edit. TrenchBroom's next sync from any instance re-clones that instance's values into the others, so an unprotected key that ends with the source's result everywhere is the state TrenchBroom would reach; the report flags an overwritten value so the agent can tell the author. An instance that lacks the key gets it the same way, since the re-clone copies the source's keys. A protected key is each instance's own, so a relative op applies per selected instance.

Precedent for refusing: `merge-brushes` skips tangled and unproved links and counts them. An edit cannot skip; it refuses the whole operation and names the link.

## Ordering

| Id | Scenario | Ordering | Expected |
|---|---|---|---|
| O1 | A `move` or `remove` selection holds a group and its members, or a brush entity and its brushes | Selection resolved as read; container operation subsumes members | Each object takes the operation once, through its outermost selected container; the report lists it once |
| O2 | Linked instances hold different values of one key; `set` with a relative op | Source is the first selected instance in file order; its result is computed, then mirrored | Unprotected: every instance ends with the source's result, and each instance whose prior value differed is flagged. Protected: each selected instance applies the op to its own value once; unselected instances keep theirs |
| O3 | `--resolve` names a note the main operation also reaches | Both resolved as read; the main operation sets, moves or removes the note, then the resolve removes it | The note is removed once; the report lists it once, as removed, never moved |
| O4 | Tool writes; author reopens, edits other objects, saves | Record from run 1; file changed by run 2's start | No warning: the recorded edit is still there |
| O5 | Tool writes; author's save drops some of its edits | — | Warns with the lost objects only |
| O6 | Tool writes; author's save drops the edit; next run is a refused or `--dry-run` write | Lost-write check before preconditions; record untouched by a run that writes no map | Warns; the record stays for the next run |
| O7 | Same, next run is a mutating write | Warn, write, replace the record | Warns, then writes; the new record replaces the old |
| O8 | Selection holds two whole instances of one link | Correspondence dedupe vs whole-instance rule | Each selected whole instance moves by the vector, once; none is mirrored |
| O9 | Link whose instances hold point entities only | No brush to solve a motion from | Recorded placement accepted only when it carries every origin and facing key; otherwise refuse, naming the link |
| O10 | `--with-refs` reference held in a locked region or in a linked instance | References resolved as read, then lock test and mirroring per holder | Locked holder refuses the run (flagged under `--force-lock`); corresponding holders rewrite once per correspondence |
| O11 | Tool writes; author reverts the file, then runs read verbs twice | Lost-write check on every run; only a tool write replaces the record | Each run warns, worded as missing or reverted; the next tool write warns, writes and replaces the record |
| O12 | `move` or `remove` of a group, or of a whole linked instance, with a member in a locked region | Container dedupe, then the lock test | The lock test runs on every member the container's operation reaches, nested groups included; one locked member refuses the run, and under `--force-lock` each is flagged |
| O13 | A selection names a brush of a locked region's own entity, not the entity | The brush is not a member of its own region | Any `move`, `remove` or `add` that takes it counts as editing the locked region's entity and refuses, under `--force-lock` too |
| O14 | One selection holds a whole instance and a member of another instance of the same link | Container dedupe and correspondence dedupe, then mirroring | The whole instance moves or is removed by the vector once; the member's operation mirrors into every remaining instance, the whole one included, in its frame; each object is reported once; the instances still prove copies |
| O15 | `move` of a group holding nested groups, one of them a linked instance | Outer group, then its descendants | Every group the move carries composes the translation into its own `_tb_transformation`, as a TrenchBroom 2026.2 save after the same move shows |
| O16 | One run drops a referenced `name` or `_tags` token from every entity carrying it, directly, through mirrored copies or by removing whole linked instances | "Carries" counted against what the run leaves | Refuses, listing the references, as a lone carrier does |
| O17 | A recorded edit, then a `merge-brushes` write that changes the edited objects | Each write records | `merge-brushes` replaces the record; the next run does not warn |
| O18 | `_tb_protected_properties` lists a key in some instances of a link and not in others | Protection decided per correspondence, before mirroring | The key counts as protected for every instance when any instance in the correspondence lists it, as TrenchBroom's union does |
| O19 | One run applies two assignments to one key | Operations in argument order; preconditions read the state the earlier operations leave | Assignments compose in order (`light=300 'light*=2'` writes 600, with no missing-key refusal) |
| O20 | One run applies a fractional or out-of-range value, or two relative ops, to one integer or `color255` key | Each operation rounds its own result and is checked when applied, against the state the earlier operations leave | `light=301 'light*=1.5' 'light*=2'` writes 904 and reports both roundings; `light=451.5 'light*=2'` refuses at the first assignment |
| O21 | A relative op on an unprotected key in a link where some instance lacks the key | Missing-key check reads the source instance only; then mirroring | Source has the key: every instance, the lacking one included, ends with the source's result and the lacking one is flagged. Source lacks it: refuses as a missing key |

## Lost-write record

The design doc puts the record beside the index. The read surface keeps no disk index, and the tool needs no project, so no project cache exists to hold it. The user cache directory keyed by canonical path serves any map. The tool resolves it through `directories::BaseDirs` under its own folder: `crates/postretro/src/startup/app_dirs.rs` keeps `ProjectDirs::from` to one chokepoint with a source-scan test, and that identity is the game's, not the tool's. The record stores what the next run needs to print the lost edit as `changes` would; one record per file, last write only.

## Commitments this brief inherits

| Commitment | Source |
|---|---|
| Mutating verbs, the lock test, the lost-write record and the friction template ship with this stride | `plans/done/E26--map-cli-read-surface/index.md` Non-goals |
| Edit model before the second mutating verb; `merge-brushes` moves with its proofs unchanged | design doc §6.2, owner decision 2 |
| Style module and edit model ship with step 3; exact geometry with step 6 | design doc §7, order as built (owner, 2026-12-02) |
| Warn while TrenchBroom runs, never refuse; every edit names the files written | `drafts/map-cli--prefab-map/index.md` Editor coexistence (owner, 2026-11-23) |
| Agent acting on a note removes it in the same transaction | design doc §4.10 |
| `// Generator:` header never rewritten | design doc owner decision 6 |
| Protected keys: owner saw one-way propagation in TrenchBroom (root pushes, others keep); the prefab draft says both directions block | design doc §10; prefab draft. The tool's rule (a protected key changes only in the instances the selection reaches, from each one's own value) satisfies both readings |
