# Map Editor CLI — Design Exploration

**Date investigated:** 2026-11-27
**Status:** Draft for owner review. Not a spec. Fixes the feature set and the
architecture seams of `postretro-tool map` so verbs can land one at a time
without a rewrite. Owner decisions are listed once, at the end.

> **Read this when:** adding any verb to `postretro-tool map`, changing its
> document model, selectors, save path or check rules, or deciding whether a
> level task belongs in the tool, a prefab, a recipe or a project script.
> **Key invariant:** the `.map` is the only source of a level. No generator
> owns a map after hand-off. Every change, by a person or an agent, is a small
> verified edit to the author's file.
> **Related:** `context/plans/drafts/map-cli--prefab-map/index.md` (in-place
> edit requirements, `.prefab.map` prefabs, compiler rules; this doc widens its
> scope and keeps its rules) · `context/lib/build_pipeline.md` §Map editing
> (what is built) · `docs/level_design.md` §Merging Brushes.

---

## 1. Problem

One game project on the engine authors levels as Python generator scripts
over a map library. Evidence from that project (2026-11):

- Every committed level but two is owned by a generator: "regenerate it, never
  hand-edit it". A level exists twice, as script and as `.map`.
- The owner removed lights in TrenchBroom; an agent then ported the removals
  into the generator by hand. Scratch copies of maps drift from the script.
- The generators total about 5,000 lines, the prefabs 8,200, the tests 10,200.
  The library under them is 1,600.
- The library already edits maps in place and losslessly. The duplication
  comes from generator ownership, not from a missing editor.
- Generators cut brushes for reasons the author never sees. A lossless merge
  of the largest level removed about 40% of its brushes and, in a prototype
  bake, 42% of runtime portals and 16% of per-frame CPU work.

The draft plan solves in-place edits and prefabs. It rules out geometry below
the whole brush and all parametric layout. Those two are most of what the
generators do, so generators cannot retire under the draft alone.

## 2. What the generators provide

The tool must replace each of these or name where it lives instead.

| Capability | Use in the reference project | Home after the tool |
|---|---|---|
| Brush construction | Boxes (the top operation), convex hulls from points, wedges, sheared boxes, stairs | Tool verbs (§4.3) |
| Rooms from stacked boxes, holes by 2D rectangle subtraction | Walls, floors, ceilings; no CSG | Tool verbs: `carve`, `cut` (§4.3) |
| Face attributes | Texture, scale, offset, axes, quarter turns; texture lock under transform | Tool verbs (§4.2) |
| Entities and wiring | Lights, volumes, movers; tags and names, no `targetname` | Tool verbs (§4.2) |
| Prefabs | 115 prefabs; 481 instances in one level; versioned sync | `.prefab.map` files (draft plan) |
| Loops and derived coordinates | Tier stacks, bay rows, one constant moves a room | Recipes written by the agent or a project script (§5) |
| Procedural recipes | Paving with trim courses and make-up stones; faceted limbs; light sized from skylight geometry | Project scripts that emit recipes (§5) |
| Tests of design intent | 632 tests: cover heights, lights in open space, tags resolve, keys in the FGD | `check` rules and `--json` queries (§4.5, §4.6) |
| Regeneration after a rule change | Change a prefab or paving rule, rebuild every map | `update-prefabs`; recipes re-run on a region (§5) |
| Byte-stable output | Stable link ids, deterministic dumps | Tool contract (§3) |

Two capabilities do not move into the tool: checks that need a bake (leaks,
SH memory, lost mask channels) stay with `prl-build`, and project-specific
layout rules stay in the project.

## 3. Principles

- **The map belongs to its author.** Untouched bytes stay. An edit survives
  the next TrenchBroom save; an author's edit survives the next tool run.
- **One edit path.** Every verb, recipe line and future front end builds the
  same operations and goes through one plan, verify and save pipeline.
- **Refuse, never guess.** A refusal is one message that names the object and
  the fix. Never a traceback. Never a partial write.
- **Address by identity, never by position.** TrenchBroom renumbers entities
  and brushes on every save.
- **Game-neutral.** Engine rules are built in. Project conventions are data
  the project supplies. No game name in code, defaults or docs.
- **The tool models TrenchBroom; it never decides for it.** Where they
  disagree, the editor is right and the tool changes.
- **Agents are a primary user.** `--help` is complete alone; `--json` is
  stable; an agent guide ships with the binary.

## 4. Feature set

Tiers are build order. Each tier is useful alone.

### 4.1 Read and address (tier 1)

| Verb | Does |
|---|---|
| `ls` | Layers, groups, prefab instances, entities by class, brush counts |
| `show` | One object in full: keys, bounds, faces, group, link set |
| `get` | One value as plain text or JSON, pipeable back into `set` |
| `find` | Objects matching a selector, across a file or a directory |
| `textures` | Textures used, with face counts |
| `stats` | Counts that predict bake cost: brushes, faces, entities per class, fog and reflection volume counts against their caps |
| `measure` | Bounds, volume, distance, clearance between selections |
| `diff` | Two maps compared object by object, not line by line |

**Selectors.** By classname, key and value, group name, prefab name, layer,
texture, bounds, containing group, and "inside this selection". Selectors
combine. A selection matching more than one object refuses unless the verb
takes `--all`.

**Descriptors.** Every result prints a string that selects the same object
again. The largest reference level shows why this needs design: only groups
carry an id and a name. Its 640 lights and 37 volume entities carry no name,
tag or id, and 84 groups share one prefab name.

| Object | Descriptor |
|---|---|
| Group | `_tb_id`; link set by `_tb_linked_group_id` |
| Named entity | Its `name` |
| Unnamed point entity | Classname plus origin |
| Unnamed brush entity | Classname plus bounds |
| Brush | Owning entity plus bounds; a tiebreak when bounds repeat |
| Face | Brush plus outward normal (`+z`), or plane for oblique faces |

A geometric descriptor changes when the object moves. The edit report prints
the new one. `// Proposed design`:

```
light@1024,512,304
brush@world[0,0,0..256,256,16]:+z
group#212
link{6f1c…}
```

### 4.2 Entity and face edits (tier 2)

| Verb | Does |
|---|---|
| `set`, `unset` | Entity keys. Relative ops (`*=`, `+=`) for numbers. Checked against the FGD |
| `add` | A point entity, or a brush entity around existing brushes |
| `remove` | Entities, groups or brushes |
| `clone` | Copy a selection with an offset or quarter turn |
| `move`, `rotate`, `mirror` | Rigid transforms with texture lock. Quarter turns only on Valve 220 |
| `retexture`, `rename-texture` | One selection, or every map in a directory |
| `face set` | Scale, offset, rotation, axes on selected faces |
| `face align` | World-aligned or face-aligned projection; fit; a named offset |
| `to-group`, `to-layer`, `ungroup` | Membership |
| `protect`, `unprotect` | Per-instance keys in linked groups |

### 4.3 Brush geometry (tier 3)

The draft plan lists this as a non-goal. It is required to retire generators
(owner decision 1).

| Verb | Does | Replaces |
|---|---|---|
| `brush box` | Axis-aligned box from mins and maxs, with per-side faces | The top generator operation |
| `brush convex` | Convex brush from points or planes, exact arithmetic, grid check | Hulls, wedges, sheared boxes |
| `brush stairs` | A flight from rise, run and count | The stairs helper |
| `push` | Move one face along its normal | Resizing a wall or slab |
| `clip` | Split brushes by a plane; keep one or both sides | Manual cuts |
| `carve` | Subtract a box from brushes; the remainder is boxes | Rectangle subtraction for doors and holes |
| `cut` | Split faces on a grid | The 256-unit face cuts |
| `merge-brushes` | Lossless merge. Built | Accidental fragmentation |
| `hollow` | A sealed room shell from a box and a wall thickness | Stacked wall, floor and ceiling boxes |

Every geometry verb refuses a result that is not a closed convex solid, has a
vertex off the stated grid, or has a face within a few degrees of an axis
without lying on it (a known compiler hazard).

### 4.4 Groups and prefabs (tier 4)

As the draft plan: `place`, `update-prefabs`, `extract`, `unlink`, the
registry of `*.prefab.map` files, instance fingerprints, ad-hoc linked group
notices. One addition from the merge work: every edit inside a linked group
goes through the linked-set policy of §6.5.

### 4.5 Check (tier 5)

`check` reports errors and warnings; exit 1 on errors only. Structural edits
refuse a result that adds a new error, unless forced.

**Built-in rules** (engine facts, true for every project):

- Brush is a closed convex solid. No patches or brush primitives.
- Classname and keys exist in the FGD with valid values. Lights carry their
  required keys.
- A light's origin is not inside a solid brush.
- Tags a trigger targets exist on some entity. Names are unique.
- Fog entity count and reflection volume count within engine caps. A tilted
  fog volume owns one brush.
- Fog volumes whose bounds one contains or mostly overlaps another are
  reported: each overlapping volume adds a membership test to every fog step
  in that room (cost not yet measured).
- Linked instances are copies of each other. Group keys are only the ones
  TrenchBroom keeps. Group ids are unique.
- Oblique faces near an axis; vertices where four or more faces meet.
- Coplanar overlapping faces with different textures.
- Texture exists; name differs only in case.
- Every prefab rule from the draft plan.

**Project rules** (data in the project, not code in the tool): vertex and
bounds grids, face scale per texture family, height bands nothing may occupy
on a walked floor, maximum face size, required header lines.
`// Proposed design`:

```
# postretro.toml
[map.check]
vertex_grid = 4
bounds_grid = 16
max_face_extent = 256

[[map.check.texture_scale]]
match = "concrete_*"
scale = 2
```

**Not in `check`:** leaks, SH memory, lost mask channels, cell and portal
counts. They need the compiler. `prl-build` owns them and already warns.

### 4.6 Spatial queries (tier 5)

For project tests and agents, all with `--json`: point in solid, brush
overlap, ray cast to first hit, clearance above a floor, open volume of a
box. The reference project reimplemented point-in-brush five times.

### 4.7 Batch and scaffold (tier 6)

- `apply <recipe>`: many operations, one verify, one save. `--dry-run` prints
  the object diff.
- Multi-file edits are all-or-nothing: plan every file, then write.
- `new`: an empty sealed map with the project header and worldspawn.
- Layers and hand-off as the draft plan: a recipe may own one layer or region
  and nothing else.

### 4.8 Agent surface (every tier)

- `--json` on every verb: deterministic order, stable field names.
- `postretro-tool map --agent-guide` prints the guide bundled with the binary.
- Exit status: 0 done; 1 refused or check errors; 2 bad input.
- Close-match suggestions on a missing key, class or texture.
- A friction report template in `docs/` so agents record commands they wanted.

### 4.9 Index, regions and labels (tier 1, grows with each tier)

Owner idea, 2026-11-27: a metadata file per map, rebuilt when stale, that
makes the map queryable. It is a cache; names themselves live in the map.

**Index: derived, never committed.** Everything a query needs that costs a
parse to learn: each object's descriptor, bounds, class, keys, group and link
set, face planes and textures, brush vertices, and a spatial index.

- Lives under `.build-caches/`, keyed by the map's path. Deleting it costs
  speed only. Nothing that decides correctness lives in it, as for the prefab
  index in the draft plan.
- Stale when the map's size, modified time or content hash differs. The hash
  decides; the timestamp only skips hashing an unchanged file. A git checkout
  changes timestamps without changing content.
- Every verb opens the index, rebuilds it when stale, and reads through it.
  An edit updates it in the same transaction as the save.
- A TrenchBroom save needs nothing from the author: the next tool run sees a
  stale index and rebuilds.

**Names live in the map, not beside it.** Owner direction, 2026-11-27: name
things in TrenchBroom itself. The editor keeps custom keys on entities and
keeps group and layer names; it drops keys on groups and layers, and brushes
carry none. That decides where each name goes.

| Named thing | Carrier in the map | Author edits it by |
|---|---|---|
| Region (a room, a zone) | A `map_region` brush entity with a `name` key; its brushes are the volume | Dragging the brush; editing the key |
| Point or brush entity | A label key on the entity | Editing the key |
| Group, prefab instance | Group name and `_tb_id` | Renaming the group |
| World brush, face | No carrier. Geometric descriptor, usually inside a region: `in:arrival_hall` plus bounds or normal | — |

**Regions are brush entities.** The engine already has compiler-only brush
volumes (`stream_split_volume`, `reflection_volume`). A region is one more:
peeled before BSP, so it never shapes cells, portals or faces.

- Spatial, not membership: a light dropped into the room in TrenchBroom is in
  the region with no further step. A group or a layer would need the author
  to file every new object, and a group captures clicks on the whole room.
- Several brushes make an L-shaped room. Regions may nest (a room inside a
  wing) and may overlap; an object in two regions is in both.
- Authors keep regions in their own TrenchBroom layer and hide it while
  building.
- `in:<region>` selects by place. Recipes own a region. Rules run per region:
  one fog volume per room, a ceiling on a room's open volume, a light budget.
- The compiler can use the same names: "SH demand peaks in `arrival_hall`"
  instead of a coordinate.
- Needs an FGD entry and a peel in the compiler's `format/` adapter. Until
  then the tool can read regions, but a map holding them may not compile.

**See-through volumes in the editor (requirement).** A region is useless if
it hides the room it names. The FGD cannot change how a brush entity draws.
TrenchBroom's game configuration can: a `tags` entry matching a classname
with the `transparent` attribute. The engine's `sdk/TrenchBroom/GameConfig.cfg`
has an empty `tags` section.

- Ship a transparent tag for `map_region` and for every existing volume
  class: fog, fluid, reflection, trigger, emissive and streaming-hint
  volumes. Authors see into them today only by flying inside.
- Each tag gives the author a View-menu toggle to hide that class.
- A project that generates its own game config must carry the same tags.
- Unverified until tried in TrenchBroom 2026.2 (§10).

**Layers stay free** for what the draft plan uses them for: which part of a
map a recipe or scaffold owns, and what the author hides or locks.

**No sidecar for names.** A committed labels file beside the map was the
first design. It is not needed once regions and labels sit in the map, and
it would be one more file to drift. Keep it as the fallback only if the label
key fails in the editor (owner decision 3).

## 5. Where procedure lives

An in-place editor has no loops. Three homes replace the generator.

| Need | Home | Why |
|---|---|---|
| A fixed piece reused many times | `.prefab.map` | The author edits it in TrenchBroom; instances update by version |
| A layout computed from numbers | A recipe an agent or project script writes | The tool stays game-neutral; the script stays small |
| A shape every project needs | A built-in verb (`stairs`, `hollow`, `carve`) | Too common to script each time |

**The recipe is the contract.** A recipe is a text file of operations in the
verb grammar. Any language can write one. A project's paving rule becomes a
short script that reads the room's bounds with `measure --json` and emits box
and face operations. It no longer owns the map: it owns one named region and
can be re-run on it.

**Regions.** A recipe declares the group or layer it writes. Re-running it
replaces that region only. If the author edited the region since, the tool
refuses with a diff (the draft plan's layer fingerprint).

**Migration.** The reference library stays as a test oracle. For each
operation the tool gains, the tool and the library must write identical bytes
on the same input. A generator retires when its level's recipes and prefabs
reproduce the committed map, or when the owner declares the map hand-owned.

## 6. Architecture

Module boundaries under `crates/tool/src/map/`. What exists: `document`,
`edit`, `geometry`, `selection`, `save`, and `merge/`.

### 6.1 Layers

| Layer | Owns | Depends on |
|---|---|---|
| Document | Lossless syntax tree: every item keeps its source text and span | — |
| Style | TrenchBroom's conventions: face order, point layout, number text, key order, group block order, comment numbering, header | Document |
| View | Typed reads: entities, brushes, faces, groups, link sets, exact geometry | Document |
| Selection | Selector grammar, descriptors, ambiguity refusal | View |
| Operations | One module per operation: inputs, preconditions, mutation, report | View, Style |
| Linked-set policy | Mirrors or refuses edits inside linked instances | View, Operations |
| Transaction | Runs operations in order, verifies, renders, saves | All above |
| Rules | `check` findings keyed by descriptor | View, Project |
| Project | `postretro.toml`, FGD, texture collections, prefab registry, rule data | — |
| Index | Derived per-map cache: descriptors, bounds, spatial index; staleness by content hash | Document, View |
| Names | Regions (`map_region` volumes) and entity label keys, read from the map | View, Index |
| Front ends | Verb parsers, recipe reader, output writers | Transaction |

A verb is a thin front end: parse arguments, resolve selectors, build one or
more operations, hand them to a transaction. No verb writes a file itself.

### 6.2 Edit model: mutate nodes, print dirty ones

`merge-brushes` plans byte-range edits against the original text. That suits
one operation per file read. It does not compose: a recipe's second operation
must see the first's result, and re-parsing a 5 MB map per operation is too
slow for a thousand-line recipe.

Target model: operations mutate the document tree. Each node keeps its source
text and a dirty flag. Rendering prints clean nodes verbatim and dirty nodes
through the Style layer. The byte-preservation contract is unchanged, and
operations compose in memory. The reference library works this way.

Move `merge-brushes` to this model before the second mutating verb lands
(owner decision 2). Its rule, pool and linked proofs do not change; only
`rewrite` and `edit` do.

### 6.3 Geometry is exact

Map coordinates are decimal text, usually integers. Convexity, coplanarity
and grid checks decide whether an edit is lossless, so they must not depend
on a tolerance. Brush construction and clipping use exact rational
arithmetic, as the reference library does. `merge-brushes` computes in `f64`
with a fixed tolerance today; it moves with §6.2.

### 6.4 Verify, then save

Every transaction, one path:

1. Run preconditions per operation; refuse on the first failure.
2. Mutate; collect the report.
3. Render to text.
4. Re-parse the text. Check it against the mutated tree, check each
   operation's postconditions (volume kept, entity keys kept, link sets still
   copies), and run the rules that guard against new errors.
5. Refuse if the file changed on disk. Write a temp file, sync, rename.
6. Across several files: steps 1–4 for all, then step 5 for all.

### 6.5 Linked sets are one policy

TrenchBroom unlinks instances that stop being copies. An operation never
decides this alone. The policy takes an operation that touches a linked
instance and either applies the same operation to every instance in its
local frame, or refuses and says so. `merge/linked` holds the first proof of
"these instances are rigid copies"; it becomes the shared one.

### 6.6 Rules are data-shaped

A rule has an id, a severity, a scope and a function from the view and the
project to findings. A finding names its object by descriptor, never by
position, so an unrelated edit does not make an old finding look new. Rule
options come from the project file. A rule that needs a game's convention is
a project rule with parameters, never a built-in.

### 6.7 Parser stays separate from the compiler

The compiler's parser drops comments and number text and reads `f32`. The
tool cannot use it. They must still agree on what a map means. A shared test
corpus holds them together: for every fixture, the tool's planes and entity
keys equal the compiler adapter's. Sharing code is not required.

### 6.8 Performance bounds

The largest reference level: 5 MB, 72,800 lines, 1,160 entities, 6,741
brushes, 96% of them axis-aligned boxes, group nesting depth one. Size
selection and overlap queries for ten times that with a spatial index over
brush bounds, built on first use. A query must not pay for geometry it does
not read: the view computes vertices lazily.

### 6.9 Seams to keep open

- **A long-lived session.** An agent making fifty queries re-parses fifty
  times. Operations and results are serialisable, so a later `serve` mode
  over stdin changes no operation.
- **Other formats.** Valve 220 and Standard today. The Style layer is the
  only writer, so a third format adds a style, not a verb.
- **Watch mode.** `map watch` rebuilds the index and runs `check` on every
  editor save, so an author gets tool feedback without leaving TrenchBroom.
  It reads only; the editor still does not reload files the tool writes.
- **Compile-backed checks.** `check --compile` can call `prl-build` beside
  the tool and fold its warnings into one report. The rule interface already
  allows findings from outside.

## 7. Build order

| Step | Adds | Unlocks |
|---|---|---|
| 0 | Lossless document, save path, `merge-brushes` | Built |
| 1 | Edit model of §6.2, exact geometry, Style layer | Every later verb |
| 2 | Index, regions, entity labels, selectors, descriptors, `ls` `show` `get` `find` `stats` `diff`, `--json` | Agents read maps without a script |
| 3 | `set` `unset` `add` `remove` `move` `retexture` `rename-texture`, face verbs | Light retunes and retextures in place |
| 4 | `check` with built-in rules, project rule data, spatial queries | Project tests assert on `--json` |
| 5 | `apply`, regions, `new` | Scripts emit recipes; generators shrink |
| 6 | Brush geometry verbs | New rooms without a generator |
| 7 | Prefabs per the draft plan | Prefab code retires |

Steps 3 and 4 can swap. Step 7 is independent of 5 and 6 and can come
earlier if prefab drift hurts more than geometry.

## 8. Non-goals

- A GUI, a TrenchBroom plugin, or live sync with a running editor.
- Vertex-level editing, non-convex results, patches, brush primitives.
- Arbitrary-angle rotation on Valve 220 maps.
- A scripting language inside the tool. Recipes are flat; logic lives in
  whatever writes them.
- Bake-dependent checks.
- Game-specific layout rules in engine code.

## 9. Owner decisions

1. **Geometry verbs in scope.** The draft plan excludes edits below the whole
   brush. This doc includes construction, `push`, `clip`, `carve` and `cut`.
   Without them generators stay.
2. **Edit model.** Move from byte-range splices to dirty-node rendering before
   the second mutating verb. The alternative keeps splices and re-parses
   between recipe operations.
3. **Label key on entities.** One non-semantic key, declared for every class
   in the FGD, distinct from the scripting `name`. To verify in TrenchBroom:
   it survives a save on point and brush entities, and inside linked groups
   it needs protecting or every instance shares one label.
4. **Recipes over generators.** Project procedure moves to scripts that emit
   recipes for one region. The alternative keeps whole-map generators and
   uses the tool only for hand-owned maps.
5. **Project rule data in `postretro.toml`**, or in a separate rules file.
6. **`// Generator:` header.** The draft plan says an edit sets it;
   `merge-brushes` leaves it alone.
7. **`mirror`.** The reference library refuses it. `merge-brushes` already
   reads mirrored linked instances; writing a mirror is the open part.
8. **`map_region` entity.** Classname, whether regions may overlap, and
   whether the compiler reports by region name. Needs an FGD entry and a
   compiler peel before any map carries one.

## 10. Verify in TrenchBroom before build

Owner requirement, 2026-11-27: test these in the editor before any map
carries a region. Record the result here.

- A `tags` brush entry with `"match": "classname"` and
  `"attribs": ["transparent"]` draws those brushes see-through. Which key
  spelling 2026.2 accepts, and whether the pattern takes wildcards
  (`*_volume`).
- A transparent brush entity is still selectable by clicking it.
- Selecting an object inside a transparent volume: by click-through, by the
  tag's View filter, or only after locking the volume's layer. Write the
  working method into `docs/level_design.md`.
- The tag applies to fog and reflection volumes already in a map, with no
  edit to the map.
- A `map_region` brush entity with a `name` key survives a save unchanged.
- The entity label key of owner decision 3 survives a save, and behaves
  inside a linked group as protected properties do.
