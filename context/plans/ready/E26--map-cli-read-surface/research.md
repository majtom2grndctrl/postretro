# E26--map-cli-read-surface — research

Read at a478322a. Derivation behind the brief's Decisions.

## Stride order
- The edit model (design doc §6.2) exists so that several operations compose in memory. Moving `merge-brushes` onto it proves only byte parity: `merge-brushes` is one operation and has no reported defect. Owner decision 2 already ties the move to "before the second mutating verb", so it ships with that verb.
- Read verbs mutate nothing, so they do not need the edit model. Selectors and descriptors are the grammar every later verb addresses objects with, and the part of the CLI that is hardest to change once agents and project scripts depend on it. They go first.
- Exact rational geometry (§6.3) has no consumer before `clip`, `carve` and the `brush` verbs. `merge-brushes` is correct in `f64` with its scaled tolerance. Descriptor coordinates round to 1/1000 unit, so `f64` vertex error (around 1e-10 on integer-point planes) cannot change the printed text except within 1e-10 of a rounding boundary. Real maps put vertices on a grid, nowhere near one.

## Label key
- `parse.rs` `is_runtime_map_entity_key` passes every key except `RESERVED_MAP_ENTITY_KEYS` and `_tb_*` into `MapEntityRecord::key_values`. That bag is written to PRL section 29 (`level-format/src/map_entity.rs`) for runtime classname dispatch. An unstripped `label` would reach runtime and scripts, so the adapter must drop it.
- The compiler has no unknown-key warning for entity keys (searched under `format/` and `parse*`), so declaring `label` adds no compiler noise.
- The FGD has base classes (`EntitySpawn`, `AiEnemy`, `Light`, `DynamicLight`), but most `@PointClass` and `@SolidClass` entries use no base. Every class gains one shared base; classes with an existing base list both.
- TrenchBroom 2026.2 checks (design doc §10): an undeclared `label` survives a save. A key changed in one linked instance changes in every instance, which is why labels in linked groups resolve within one instance. Protection is one-way (owner, 2026-12-02): a protected key changed on the root instance still pushes to every instance, while one changed on another instance stays there. So a label set on the root repeats across instances (scoped descriptors), and one set on another instance is unique (a bare `label:`); both are uniqueness cases the brief already covers. Where the entity-edit stride writes a label decides which instance it may write.

## Descriptors
- **Owner omitted from brush descriptors.** The design doc proposed `brush@world[...]`. Grouping, ungrouping or moving a brush to another layer in TrenchBroom changes its owning `func_group` without moving it. Bounds change only when the brush itself changes. Ties are not rare: co-located volume brushes and diagonal wedge pairs share bounds (Source notes). The `~N` tiebreak covers them, at the cost that `~N` follows file order.
- **Every tie gets a suffix.** If the first duplicate were left bare, adding a second copy would silently retarget the bare descriptor. Suffixing all copies makes the bare form ambiguous, so it is refused, as any ambiguous selection is.
- **Worldspawn** is unique by definition, so it prints `worldspawn` and always pairs with itself in `diff`; otherwise a grown level would report it removed plus added (R-32).
- **`~N` is not identity.** A TrenchBroom save reorders, so a held `~2` can name its twin after the author's save. Harmless while nothing writes. The entity-edit stride decides whether mutating verbs refuse a `~N` selection.
- **Precedence.** Label, then `name` (printed `region:` on a `map_region`), then `_tb_id`, then geometry. Names and labels are the bridge to data scripts (`refs`), so they fall through only where the grammar cannot hold them. Labels exist only for tooling, so they win. `name` is the scripting identity (`scripting.md` §12) and is usually unique, but nothing checks it yet (`check` is step 4), so uniqueness is tested per file.
- **Largest reference level** (design doc §6.8): 6,741 brushes, 1,160 entities, 640 unnamed lights. Lights get `light@x,y,z`. Two lights at one origin are the tie case.

## Region membership
- Bounds overlap alone misplaces diagonal brushes, so the test uses each solid: separating-axis on two convex polytopes, with face normals and edge-cross axes. Both are small.
- Positive volume excludes walls that only touch a region drawn as the room's air. An author who wants the walls inside draws the region around them.
- An unnamed region still protects: an author who sets `locked` and forgets the name still means the room is theirs, so it stays a region for membership and, next stride, locks.
- The design doc's lock test (§4.10) is looser: it refuses any object whose bounds intersect a locked region, so the walls around a region drawn as the room's air stay protected. The entity-edit stride decides the lock test; it does not inherit this one.

## In-memory index
- The largest `content/dev` map is about 2.9 MB; the reference level is 5 MB and 72,800 lines. A line-oriented parse in Rust is expected in the tens of milliseconds, and descriptors and a bounds index are linear. At ten times that size, a cold query stays well under a few seconds. That is an estimate; the measure row confirms it.
- A persisted index needs a serialization format, a staleness rule (size, mtime, content hash) and a location for maps outside a project. None of that changes a result, only speed. Deferred until the measurement or a `serve` mode asks for it.

## refs
- The worldspawn `data_script` key resolves relative to the map's directory (`level-compiler/src/main.rs` `resolve_data_script_source`), with extensions `.ts`, `.js` or `.luau`. The mod root comes from `project::Project::mod_root`.

## Pins

| Id | Scenario | Input | Expected outcome |
|---|---|---|---|
| R-1 | A map rewritten without an object change | Face-point numbers respelled (`64.0` → `64`, `-0` → `0`), keys reordered within an entity, face lines reordered within a brush, CRLF working copy against an LF blob | No descriptor changes; `diff` and `changes` report nothing |
| R-2 | One light, then two translated copies of it | a holds light A at p; b holds X at p+t and Y at p+s; run `diff a b` and `diff b a` | `diff a b`: A removed, X and Y added; `diff b a` is its mirror; nothing pairs as moved |
| R-3 | Identical objects in unequal numbers | a holds three identical lights at p, b holds two; then 0 against 1 and 1 against 0 | Two unchanged and one removed, nothing added or moved; 0→1 one added; 1→0 one removed |
| R-4 | `changes` on one tracked map from four places | Map at `<repo>/content/dev/maps/x.map`. Run from the repo root with a relative path; from `content/dev` with `maps/x.map`; with an absolute path from outside the repo; from another repository's work tree | Each compares against the same blob in the repository that holds the map; none reports every object added. `git show <rev>:<path>` reads the path from the repository root unless it starts with `./` |
| R-5 | One label in two maps of a walk | dir holds a.map and b.map, each with one `label:lamp`; run `show dir label:lamp`, `find dir label:lamp`, `show dir/a.map label:lamp` | `show` over dir exits 1 listing both, each with its file; `find` lists both and exits 0; `show` on a.map selects one |
| R-6 | Walk meets a link to its own parent | `dir/loop` → `dir` | The walk finishes and lists each map once |
| R-7 | A brush with a plane that carries no face | `combat-demo.map` `ammo_pickup_volume`; `kinematic-platform.map` `west-hip-roof`. `geometry::Solid::from_planes` refuses both today | The brush prints the bounds of the solid its other planes bound and selects itself; each face line, the faceless one included, prints a face descriptor that selects that line |
| R-8 | Partial and edge contact | A two-brush trigger with one brush inside the region and one outside; a brush meeting the region along one edge; one meeting it at one vertex | The trigger is in the region, its outside brush is not; the edge and vertex brushes are not |
| R-9 | Data script under the mod root | `refs` on a `content/dev` map whose `data_script` resolves under `content/dev/scripts` | Each script match prints once |
| R-10 | Map and working directory in different projects | Map in project A; run `refs` from inside project B | Scans A's mod root only |
| R-11 | Spellings of one descriptor | Vertex at -0.0004, vertex at 16.5; typed `light@1024.0,512,304.0004`; typed `:(0,0,1)` and `:(0.00004,0,1)` on a box's top face | Prints `0` and `16.5`; each typed form selects what `light@1024,512,304` and `:+z` select; a normal that rounds to an axis prints as the axis |
| R-12 | Two boxes, then two overlapping brushes of one entity | Boxes 0..64 on each axis and 96..160 on x, 0..64 on y and z; a brush entity of two 64-unit cubes overlapping by 32 on x | Distance 96; gaps x 32, y -64, z -64; the entity's volume is 524,288, both brushes summed |
| R-13 | Labels under nested links | A labelled light in link L2, whose instances sit inside both instances of link L1, each L2 instance a group named `fixture`; separately, one label on two entities of one instance | The light prints `group#<L1 instance _tb_id>/fixture/label:<l>` and each such form selects one entity; the in-instance repeat prints the geometric form |
| R-14 | Author groups world brushes, then ungroups them | Save 1: three worldspawn brushes; save 2: the same brushes inside a new `func_group` group; save 3: ungrouped | 1→2: one group added, no brush changed or moved, brush descriptors unchanged; 2→3: one group removed, likewise |
| R-15 | A labelled object in a geometric tie | Two lights at one origin p, the first labelled `lamp` | The first prints `label:lamp`; the second prints a suffixed `light@p~N` that selects it alone; bare `light@p` is refused, listing both |
| R-16 | Label and name values that hold descriptor syntax | Entities labelled `lamp~2`, `hall/east`, `east door` and `a:b`, a light labelled `lamp`, and a `func_door` named `x@y` | Each entity's printed descriptor selects exactly that entity; `lamp~2` and `hall/east` print their geometric form; `east door` prints shell-quoted; nothing selects the light labelled `lamp` but its own descriptor |
| R-17 | A name repeated in both files | a holds two entities named `door`, at A (red) and B (blue); b lists them in reverse order with A recoloured green | A reports keys changed; B is unchanged; nothing moved, added or removed |
| R-18 | One of many identical objects moved | a holds five identical lights and five identical pillar brushes; b moves one light and one pillar by t | Four lights and four pillars unchanged; one light and one pillar moved; nothing added or removed |
| R-19 | Author groups point entities, then moves one to a layer | Save 1: three unlabelled lights; save 2: the three in a new group; save 3: one light moved to a new layer | 1→2: one group added, no light changed, moved, added or removed; 2→3: one layer added and that light's layer change, no key change |
| R-20 | The level grows | b adds one world brush past a's world bounds | One brush added; worldspawn neither removed nor added |
| R-21 | Containers and a region | A region drawn around a room's walls in a larger map; a world pillar inside it; a group of two lights inside it | `find in:<r>` lists the walls, the pillar and the lights, not worldspawn or the group; `render in:<r>` windows on those objects, not the whole map |
| R-22 | `refs` over a directory of one project | dir holds a.map and b.map in one project, sharing one data script under the mod root | Each script match prints once; each map's key matches print with their file |
| R-23 | Fog count at and past the cap | Map 1: fog entities at the engine's cap, mixing `fog_volume`, `fog_lamp` and `fog_tube`; map 2: the same plus one `fog_tube` | Map 1 is not flagged; map 2 is flagged |
| R-24 | Region names that collide | A `map_region` and a `func_door` both named `hall`; two `map_region` entities named `yard` | `region:hall` and `name:hall` each select one entity; `region:yard` selects the one region both entities form; each `yard` entity also prints its geometric form, which selects it |
| R-25 | Reshape within the bounds | b bevels one edge of a box unique in both files, keeping its bounds | `diff` reports the brush reshaped, with its bounds; never unchanged or only retextured |
| R-26 | Fill of a two-texture brush | A brush with a concrete top and metal sides, cut by a plan; then the same map with its face lines reversed | Both renders write identical bytes |
| R-27 | `bounds:` at its faces | Box 0..64 on each axis; a brush 64..128 on x; a light at x 64 | The brush is not matched; the light is |
| R-28 | Containers and twins near a note | A note inside a group, in a custom layer, in a map whose worldspawn holds it; 16 units from a `func_door` of one brush, 32 from a light, 48 from a world crate brush, 64 from a second light | The note lists the door, the light and the crate, in that order; never worldspawn, a group, a layer, a face or the door's brush |
| R-29 | Region in a map of spanning brushes | A region around one room; the room's floor is one world brush spanning the whole map | `render in:<r> --plan <z>` windows on the region's bounds plus the margin, not on the floor's |
| R-30 | Render from a checkout and from a bundle | One map holding a cut `fog_volume`; `render` with the same flags from a checkout build with no `--install-root`, then from an SDK bundle | Both exit 0 and write identical bytes; the `fog_volume` draws as an outline in both |
| R-31 | Brush moved between brush entities | a: `func_door` named `door_a` with two brushes; b: one of them moved, unchanged, into worldspawn; c: a world brush tied to a new unnamed `func_door` | a→b: that brush reports an owner change from `name:door_a` to `worldspawn`; nothing added, removed or moved. b→c: one `func_door` added and that brush's owner change |
| R-32 | The level grows and its world keys change | b adds one world brush past a's world bounds and changes worldspawn `data_script` | `worldspawn` reports `data_script` changed; one brush added; `worldspawn` neither removed nor added |
| R-33 | A recoloured light in a tie | a: two lights at p, red then blue; b: the same with the red one green | The blue light is unchanged; the red one reports keys changed; nothing added, removed or moved |
| R-34 | Regions a name cannot reach | An unnamed locked `map_region` around a light; a `map_region` named `hall/east` around a crate | `in:` with each region's printed descriptor lists that light and that crate; `in:hall/east` is not read as a scope |
| R-35 | Pasting printed descriptors | Entities labelled `it's`, `lamp*` and `$x`; a box brush and its top face; run from a directory holding a file each glob would match | Each descriptor, pasted from text output as one word into `sh -c`, selects its object; the same descriptors in `--json` are unquoted |
| R-36 | Containers that own brushes | A region around a room in a larger map; the room's walls sit in a custom layer that also holds walls outside the region; a group holds two world brushes inside the room | `find in:<r>` lists the walls inside and both grouped brushes, not the layer, the group, `layer#default` or worldspawn |
| R-37 | Unnamed region in `changes` | Old: a lamp inside an unnamed region U. New: the lamp moved out of every region; a chair added inside U | The chair lists under U's geometric descriptor; the lamp lists under U and under the no-region group; U's group and the no-region group are distinct |
| R-38 | One plane spelled by other points | b rewrites every face line of one brush with three other points on the same plane, surface fields unchanged; once in Standard, once in Valve 220 | No descriptor changes; `diff` reports nothing |
| R-39 | Empty label and name values | A light with `"label" ""`, a `func_door` with `"name" ""` and a `map_region` with `"name" ""`, each the only such key in its map | Each prints its geometric form, which selects it; no descriptor ends in `label:` or `name:`; the region counts as unnamed and `ls` flags it |
| R-40 | A sibling sync renumbers nested groups | b is a with every group nested inside one linked instance given a new `_tb_id`, names, geometry and keys unchanged, as TrenchBroom's sync leaves it | No descriptor changes; `diff` reports nothing |
| R-41 | One `_tb_id` on two groups | Two `func_group` groups both with `_tb_id 5`, each holding brushes, and a light whose `_tb_group` is 5 | The first is group 5; the light is its member; the second's brushes are in the default layer; `ls` and `show` warn that TrenchBroom drops the second group on its next save |
| R-42 | A reused id | a holds group 9 named `crate`; b has deleted it and holds a new group 9 named `lamp`; then the same with both named `Unnamed` | First case: `crate` removed and `lamp` added. Second case: the two pair, the limitation the agent guide names |
| R-43 | A path step beside a filter | Linked instance group 212 holds two groups directly: `fixture`, holding two lights, and `door:north`, holding one brush | `group#212/fixture` selects the `fixture` group alone; `group#212/group:fixture` lists the two lights and not the group; `door:north` prints `group[…]`; `group#212/door:north` exits 2 as a malformed term |

## Source notes
- `MAX_FOG_VOLUMES` counts `fog_volume`, `fog_lamp` and `fog_tube` together (`parse.rs`, fog collection). `stats` counts all three against the cap.
- Dev content (review probe, 2026-12-02): 26 of 5,495 brushes share bounds with another brush, from co-located volumes and a diagonal wedge pair. No dev map holds a region, note or label yet; fixtures must.

## Diff pairing
- Identity keys pair objects across any change; content-identical objects pair whatever their order.
- Each step pairs only what earlier steps left, and uniqueness counts among the unpaired, so moving one of many identical objects pairs as moved: the unmoved copies pair as unchanged first, leaving one old and one new copy (R-18). Two copies moved leave two of each, and nothing guesses (R-2).
- Identity keys pair only when unique in both files. Labels repeat across linked instances by construction, and `name` repeats in 6 dev maps (review probe), so a key held twice falls through to content pairing rather than guessing (R-17).
- An author dragging a wall changes the brush's bounds and so its descriptor, so most brush edits read as removed plus added. `changes` groups by region, which keeps that readable.

## Render classification
- The SDK's `GameConfig.cfg` tags volume classes `transparent` (#713), and authors see those see-through in TrenchBroom. Reading the same patterns keeps the image matching the editor and stays game-neutral: doors fill, volumes outline, and a class list never lives in tool code. The tool embeds the file at build time: map verbs take no install root, and a checkout build has no `sdk/` beside it (R-30).

## Group and layer ids in TrenchBroom
Read from TrenchBroom's source (`lib/TbMdlLib/`, v2026.2 and main at dcdf4ad), 2026-12-02. Confidence high unless noted.
- **Round trip.** `MapReader::createGroupNode` and `createLayerNode` set the persistent id from `_tb_id`; `WorldNode::doDescendantWasAdded` assigns a new id only to a node without one; `NodeSerializer` writes the stored id. Nothing renumbers on save.
- **Other edits.** Grouping, ungrouping, merging and moving to a layer reparent the same nodes (`ReparentNodesCommand`), so untouched groups and layers keep their ids. Renaming and layer reordering (`_tb_layer_sort_index`) leave the id alone.
- **New ids.** `GroupNode::doClone` drops the id, so a duplicate or linked duplicate gets new ids for itself and every nested group. Copy-paste reassigns an id only when it collides (`fixRedundantPersistentIds`): a paste in the same map gets a new id; cut-paste or a paste into another map keeps it.
- **Nested groups in linked copies.** `updateLinkedGroups` rebuilds the children of every other copy (`cloneAndTransformRecursive`), keeping names but not ids. A group nested inside a linked copy takes a new `_tb_id` whenever a sibling copy is edited. Outer linked groups keep theirs.
- **Duplicate ids on load.** `validateDuplicateLayersAndGroups` keeps the first group or layer with an id in file order and drops later ones; members naming the id join the first, and the dropped container's own brushes fall to the default layer.
- **Reuse (medium-high).** The id counter restarts at max+1 on load, so a deleted highest id can name a new group in a later session.
- **Default layer.** Written as worldspawn with no `_tb_id`; its members carry no `_tb_layer`.
- **Consequences for the brief.** Group names survive a sync while nested ids do not, so a nested group's address is a name path from its outermost linked instance, whose id is stable. Reads model the editor's load of duplicate ids, because that is what the author will see next; edits keep refusing, as merging does. Id reuse is narrow (delete the highest id, reload, create), so a name match is guard enough, and the guide names the unnamed case.

