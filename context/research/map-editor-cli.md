# Map Editor CLI — Design Exploration

**Date investigated:** 2026-11-27
**Status:** Draft for owner review. Not a spec. Fixes the feature set and the
architecture seams of `postretro map` so verbs can land one at a time
without a rewrite. Owner decisions are listed once, in §9.

> **Read this when:** adding any verb to `postretro map`, changing its
> document model, selectors, save path or check rules, or deciding whether a
> level task belongs in the tool, a prefab, a recipe or a project script.
> **Key invariant:** the `.map` is the only source of a level. No generator
> owns a map after hand-off. Every change, by a person or an agent, is a small
> verified edit to the author's file.
> **Related:** `context/plans/in-progress/E26--map-cli-authoring/index.md` (the
> next strides: new maps and groups, recipes, `check`, prefabs; where it and
> this doc differ, it is newer) · `context/lib/build_pipeline.md` §Map editing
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
| Brush construction | Boxes (the top operation), convex hulls from points, wedges, sheared boxes, stairs, ramps, faceted limbs, trim courses | Tool verbs (§4.3) |
| Rooms from stacked boxes, holes by 2D rectangle subtraction | Walls, floors, ceilings; no CSG | Tool verbs: `carve`, `cut` (§4.3) |
| Face attributes | Texture, scale, offset, axes, quarter turns; texture lock under transform | Tool verbs (§4.2) |
| Entities and wiring | Lights, volumes, movers; tags and names, no `targetname` | Tool verbs (§4.2) |
| Prefabs | 115 prefabs; 481 instances in one level; versioned sync | `.prefab.map` files (draft plan) |
| Loops and derived coordinates | Tier stacks, bay rows, one constant moves a room | Recipes written by the agent or a project script (§5) |
| Procedural recipes | Paving with make-up stones; light sized from skylight geometry | Project scripts that emit recipes (§5) |
| Tests of design intent | 632 tests: cover heights, lights in open space, tags resolve, keys in the FGD | `check` rules and `--json` queries (§4.5, §4.6) |
| Regeneration after a rule change | Change a prefab or paving rule, rebuild every map | `update-prefabs`; recipes re-run on a region (§5) |
| Byte-stable output | Stable link ids, deterministic dumps | Tool contract (§3) |

Two capabilities do not move into the tool. Checks that need the compiler
(leaks, SH memory, lost mask channels) stay with `prl-build`; the tool runs
it and reports its findings by region (§4.7). Project-specific layout rules
stay in the project.

## 3. Principles

- **The map belongs to its author.** Untouched bytes stay. An edit survives
  the next TrenchBroom save; an author's edit survives the next tool run. A
  region the author locks refuses every edit.
- **Author and agent talk through the map.** The author leaves instructions
  as notes. The tool reports what the author changed since a revision.
- **An agent sees its work.** After any edit it can ask for an image, an
  object diff and a compile report. None needs an editor.
- **One edit path.** Every verb, recipe line and future front end builds the
  same operations and goes through one plan, verify and save pipeline.
- **Refuse, never guess.** A refusal is one message that names the object and
  the fix. Never a traceback. Never a partial write.
- **Address by identity, never by position.** TrenchBroom renumbers entities
  and brushes on every save.
- **Game-neutral.** Engine rules are built in. Project conventions are data
  the project supplies. No game name in code, defaults or docs.
- **The tool models TrenchBroom; it never decides for it.** Where they
  disagree, the editor is right and the tool changes. One owner exception: a
  new face's scale follows the map's own faces of its texture before the
  project default, where TrenchBroom uses config defaults only.
- **Agents are a primary user.** `--help` is complete alone; `--json` is
  stable; an agent guide ships with the binary.

## 4. Feature set

Build order is §7. Each section is useful alone.

### 4.1 Read and address

| Verb | Does |
|---|---|
| `ls` | Layers, groups, prefab instances, entities by class, brush counts |
| `show` | One object in full: keys, bounds, faces, group, link set |
| `get` | One value as plain text or JSON, pipeable back into `set` |
| `find` | Objects matching a selector, across a file or a directory |
| `textures` | Textures used, with face counts |
| `stats` | Counts that predict bake cost: brushes, faces, entities per class, reflection volumes, fog volumes against their cap |
| `measure` | Bounds, volume, distance, clearance between selections |
| `diff` | Two maps compared object by object, not line by line |
| `changes` | `diff` against a git revision of the same map, grouped by region |
| `render` | Plan, section or elevation image of a selection |
| `refs` | Every use of a name or tag: in the map, its data script, project scripts |
| `notes` | Author notes (§4.10), with region and nearest objects |

**Selectors.** By classname, key and value, label, group name, prefab name,
layer, texture, bounds, region (`in:<name>`), containing group, and "inside
this selection". Selectors combine. A selection matching more than one
object refuses unless the verb takes `--all`.

**Descriptors.** Every result prints a string that selects the same object
again. The largest reference level shows why this needs design: only groups
carry an id and a name. Its 640 lights and 37 volume entities carry no name,
tag or id, and 84 groups share one prefab name.

| Object | Descriptor |
|---|---|
| Group | `_tb_id`; link set by `_tb_linked_group_id` |
| Region | Its `name` |
| Labelled entity | Its label (§4.10) |
| Scripted entity | Its `name` |
| Unnamed point entity, note | Classname plus origin |
| Unnamed brush entity | Classname plus bounds |
| Brush | Owning entity plus bounds; a tiebreak when bounds repeat |
| Face | Brush plus outward normal (`+z`), or plane for oblique faces |

A geometric descriptor changes when the object moves. The edit report prints
the new one. `// Proposed design`:

```
region:arrival_hall
label:east_door_lamp
light@1024,512,304
brush@world[0,0,0..256,256,16]:+z
group#212
link{6f1c…}
```

**Changes.** Answers "what did the author do since I last wrote this map".
Default revision: the map's last commit. Output is per region, then per
object: added, removed, moved, keys changed, faces retextured. A moved object
pairs with its old descriptor; an unpaired move reads as remove plus add.

**Render.** Orthographic only. Plan cuts at a stated height; section and
elevation cut along a stated axis line. PNG for an agent to look at, SVG for
exact reading. Brushes draw as outlines filled by texture family; entities
draw as class glyphs; regions draw as named outlines. `--marks` numbers each
selected object on the image and the output maps each number to its
descriptor, so an agent can name what it sees.

**References.** A rename breaks any script that addresses the old name.
`refs` lists matches in the map (trigger targets, `carrier` keys, waypoint
paths) and text matches in the map's data script and the project's script
roots.

### 4.2 Entity and face edits

| Verb | Does |
|---|---|
| `set`, `unset` | Entity keys. Relative ops (`*=`, `+=`) for numbers. Checked against the FGD. A name or tag with references refuses and prints them; `--with-refs` rewrites those in the map, never in scripts |
| `add` | A point entity, or a brush entity around existing brushes |
| `remove` | Entities, groups or brushes |
| `clone` | Copy a selection by a step. `--count` repeats it; a turned copy is a clone, then a `rotate` |
| `drop` | Lower a selection until it rests on the solid below |
| `attach` | Move a point entity onto a face, offset along its normal; sets facing where the class has one |
| `move`, `rotate`, `mirror` | Rigid transforms with texture lock. `rotate` turns by quarter turns only; face edits carry into linked instances an author turned at any angle |
| `retexture`, `rename-texture` | One selection in one map, or a name across every map under the paths |
| `face set` | Scale, offset, rotation on selected faces. Axes directly: no consumer yet |
| `face align` | Default alignment (`reset`), face plane (`plane`, Valve 220), `fit`. Named offsets and other world-aligned modes: no consumer yet |
| `to-group`, `to-layer`, `ungroup` | Membership |
| `protect`, `unprotect` | Per-instance keys in linked groups |

### 4.3 Brush geometry

The draft plan lists this as a non-goal. It is required to retire generators
(owner decision 1).

| Verb | Does | Replaces |
|---|---|---|
| `brush box` | Axis-aligned box from mins and maxs, with per-side faces | The top generator operation |
| `brush convex` | Convex brush from points or planes, exact arithmetic, grid check | Hulls, wedges, sheared boxes |
| `brush stairs` | A flight from rise, run and count | The stairs helper |
| `brush ramp` | A wedge from run and rise, or between two edges | Sheared-box ramps |
| `brush cylinder` | A faceted prism: axis, radius, side count | Columns, faceted limbs |
| `brush arch` | Faceted arch segments over a span, one convex brush each | Hand-built voussoirs |
| `brush trim` | A profile swept along a polyline, mitred at corners | Trim courses, kerbs, rails |
| `push` | Move one face along its normal | Resizing a wall or slab |
| `clip` | Split brushes by a plane; keep one or both sides | Manual cuts |
| `carve` | Subtract a box from brushes; the remainder is boxes | Rectangle subtraction for doors and holes |
| `cut` | Split faces on a grid | The 256-unit face cuts |
| `merge-brushes` | Lossless merge. Built | Accidental fragmentation |
| `hollow` | A sealed room shell from a box and a wall thickness | Stacked wall, floor and ceiling boxes |

Every geometry verb refuses a result that is not a closed convex solid, has a
vertex off the stated grid, or has a face within a few degrees of an axis
without lying on it (a known compiler hazard). Faceted shapes obey the same
rule: the verb snaps vertices to the grid and refuses a side count the grid
cannot hold.

No verb sets a brush's occluder role. Classification is automatic, with no
author key. `compile` reports it per brush (§4.7); the author changes it by
changing geometry.

### 4.4 Groups and prefabs

As the draft plan: `place`, `update-prefabs`, `extract`, `unlink`, the
registry of `*.prefab.map` files, instance fingerprints, ad-hoc linked group
notices. One addition: every edit inside a linked group goes through the
linked-set policy of §6.5.

### 4.5 Check

`check` reports errors and warnings; exit 1 on errors only. Structural edits
refuse a result that adds a new error, unless forced.

**Built-in rules** (engine facts, true for every project).

Must hold:

- Brush is a closed convex solid. No patches or brush primitives.
- Classname and keys exist in the FGD with valid values. Lights carry their
  required keys.
- A light's origin is not inside a solid brush.
- Tags a trigger targets exist on some entity. Names are unique.
- Fog entity count is within the engine cap. A tilted fog volume owns one
  brush.
- Linked instances are copies of each other. Group keys are only the ones
  TrenchBroom keeps. Group ids are unique.
- Every texture exists, spelled in its file's case.
- Every prefab rule from the draft plan.

Reported when found:

- A fog volume that contains or mostly overlaps another. Each overlap adds a
  membership test to every fog step in that room (cost not measured).
- Oblique faces near an axis; vertices where four or more faces meet.
- Coplanar overlapping faces with different textures.
- A mover's hull, swept along its waypoint path, that overlaps a world brush
  or another mover (warning: a door retracts into its pocket by design).
  Spinning movers are not checked and are reported as such.

**Project rules** (data in the project, not code in the tool): vertex and
bounds grids, height bands nothing may occupy
on a walked floor, maximum face size, required header lines.
`// Proposed design`:

```
# postretro.toml
[map.check]
vertex_grid = 4
bounds_grid = 16
max_face_extent = 256
```

Face scale per texture is no project rule: the map's own faces carry it, and
a new face takes the most common scale of its texture (`build_pipeline.md`
§Edit verbs). A future `check` reads them.

**Not in `check`:** leaks, SH memory, lost mask channels, cell and portal
counts, the reflection probe cap. They need the compiler; `compile` reports
them (§4.7).

### 4.6 Spatial queries

For project tests and agents, all with `--json`.

**Geometric**, from the map alone: point in solid, brush overlap, ray cast to
first hit, clearance above a floor, open volume of a box. The reference
project reimplemented point-in-brush five times.

**Play-space**, about the player, not the brushes:

| Query | Answers | Needs |
|---|---|---|
| `fit` | Does the player hull pass this opening, or along this segment | Map; hull size from project data |
| `reach` | Can a walker get from A to B; path length; the gap or step that blocks | Navigation pass (§4.7) |
| `sightline` | Longest open line inside a region, or between two regions | Structure pass (§4.7) |

A query that needs a compiler pass runs it as `compile` does (§4.7) and says
so. `sightline` exists because one long line through aligned doorways, not
room adjacency, set the reference level's peak SH demand.

### 4.7 Compile feedback

An agent that builds rooms leaks maps. It must learn that without an author.
The tool compiles nothing; these verbs run `prl-build` and the engine found
beside its executable, and translate what comes back.

| Verb | Runs | Reports |
|---|---|---|
| `compile` | The structure pass: parse through portals and runtime cells, no lighting | Leaks with the leak path; cells and portals per region; SH demand estimate per region; occluder classification per brush; every compiler warning |
| `compile --full` | The whole bake | The above, plus SH memory and lost mask channels |
| `shot` | A full bake, then one headless engine frame | A PNG from a named pose: a note, a point entity, or position and angles |

- Every finding names its object by descriptor and its location by region.
  The compiler reports coordinates; the tool resolves them through the index
  (§4.10).
- `compile` findings join `check` findings in one report and one `--json`
  shape. Structural edits may run it as a postcondition (`--compile`).
- Results cache beside the index under the map's content hash.
- `shot` is slow. `render` is the fast look; `shot` is for light and scale.
- Needs from the compiler: a mode that stops after runtime cells; a
  navigation pass that runs on through the navigation bake and skips
  lighting, for `reach`; a leak diagnostic with its path; an SH demand
  estimate without lighting; a per-brush occluder report; findings as
  structured records with coordinates. None exists yet.
- Needs from the engine: a capture entry that takes a map and a pose. The
  authoring engine has headless frame capture; this entry is unverified.

### 4.8 Batch and scaffold

- `apply <recipe>`: many operations, one verify, one save. `--dry-run` prints
  the object diff.
- Multi-file edits are all-or-nothing: plan every file, then write.
- `new`: an empty sealed map with the project header and worldspawn.
- Scaffold layer and hand-off as the draft plan. A recipe owns one region
  and nothing else (§5).

### 4.9 Agent surface

- `--json` on every verb: deterministic order, stable field names.
- `postretro map --agent-guide` prints the guide bundled with the binary.
- Exit status: 0 done; 1 refused or check errors; 2 bad input.
- Close-match suggestions on a missing key, class or texture.
- A friction report template in `docs/` so agents record commands they wanted.

### 4.10 Index and in-map metadata

Two parts: a derived index that makes the map queryable, and metadata the
author keeps in the map itself (regions, labels, notes, locked regions).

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

**Names live in the map, not beside it.** The author names things in
TrenchBroom itself. The editor keeps custom keys on entities and keeps group
and layer names; it drops keys on groups and layers, and brushes carry none.
That decides where each name goes.

| Named thing | Kept in the map as | Author edits it by |
|---|---|---|
| Region (a room, a zone) | A `map_region` brush entity with a `name` key; its brushes are the volume | Dragging the brush; editing the key |
| Point or brush entity | A label key on the entity | Editing the key |
| Group, prefab instance | Group name and `_tb_id` | Renaming the group |
| World brush, face | Nothing. Geometric descriptor, usually inside a region: `in:arrival_hall` plus bounds or normal | — |

**No sidecar for names.** A committed labels file beside the map would be
one more file to drift. It is the fallback only if the label key fails in the
editor (owner decision 3).

**Regions are brush entities.** The engine already has compiler-only brush
volumes (`stream_split_volume`, `reflection_volume`). A region is one more:
peeled before BSP, so it never shapes cells, portals or faces.

- Spatial, not membership: a light dropped into the room in TrenchBroom is in
  the region with no further step. A group or a layer would need the author
  to file every new object, and a group captures clicks on the whole room.
- Several brushes make an L-shaped room. Regions may nest (a room inside a
  wing) and may overlap; an object in two regions is in both.
- A region takes clicks meant for the room. Authors hide regions while
  building.
- `in:<region>` selects by location. Recipes own a region. Rules run per
  region: one fog volume per room, a ceiling on a room's open volume, a light
  budget.
- The compiler can use the same names: "SH demand peaks in `arrival_hall`"
  instead of a coordinate.
- Needs an FGD entry and a peel in the compiler's `format/` adapter. Until
  then the tool can read regions, but a map holding them might not compile.

**Layers stay free** for the draft plan's scaffold layer and for what the
author hides or locks in TrenchBroom.

**Volumes must draw see-through in the editor.** A region is useless if
it hides the room it names. The FGD cannot change how a brush entity draws.
TrenchBroom's game configuration can: a `tags` entry matching a classname
with the `transparent` attribute. The engine's `sdk/TrenchBroom/GameConfig.cfg`
has an empty `tags` section.

- Ship a transparent tag for `map_region` and for every existing brush class
  that marks a volume, not a surface: fog, fluid, reflection, trigger and
  emissive volumes among them. Authors see into them today only by flying
  inside.
- Each tag gives the author a View-menu toggle to hide that class.
- A see-through volume still takes every click on what it holds (§10).
- A project that generates its own game config must carry the same tags.

**Notes carry instructions.** A `map_note` point entity holds free text in a
`text` key. The author drops one where the change belongs: "widen this
doorway". The compiler must discard it (owner decision 9).

- An agent that acts on a note removes it in the same transaction. Git keeps
  the history.
- A note is also a camera: `shot` and `render` accept one as a pose or centre.

**Locked regions protect the author's work.** A `map_region` with
`locked "1"` is the author's alone.

- Every mutating verb refuses an operation that adds, changes or removes an
  object whose bounds intersect a locked region. No flag overrides it.
- An edit the linked-set policy mirrors into a locked region refuses the
  whole operation.
- The tool never sets or clears the key. The author does, in TrenchBroom.
- Reads are unaffected. A recipe cannot own a locked region.
- Only a region carries the key. TrenchBroom drops keys on groups and
  layers.

## 5. Where procedure lives

An in-place editor has no loops. Three homes replace the generator.

| Need | Home | Why |
|---|---|---|
| A fixed piece reused many times | `.prefab.map` | The author edits it in TrenchBroom; instances update by version |
| A layout computed from numbers | A recipe an agent or project script writes | The tool stays game-neutral; the script stays small |
| A shape every project needs | A built-in verb (`brush stairs`, `hollow`, `carve`) | Too common to script each time |

**The recipe is the contract.** A recipe is a text file of operations in the
verb grammar. Any language can write one. A project's paving rule becomes a
short script that reads the room's bounds with `measure --json` and emits box
and face operations. It no longer owns the map.

**Ownership.** A recipe declares the `map_region` it writes. Re-running it
replaces the objects in that region only. If the author edited them since,
the tool refuses with a diff: the draft plan's layer fingerprint, taken over
the region's objects.

**Migration.** The reference library stays as a test oracle. For each
operation the tool gains, the tool and the library must write identical bytes
on the same input. A generator retires when its level's recipes and prefabs
reproduce the committed map, or when the owner declares the map hand-owned.

## 6. Architecture

Module boundaries under `crates/tool/src/map/`. What exists: `document`,
`edit`, `geometry`, `selection`, `save`, and `merge/`.

### 6.1 Modules

| Module | Owns | Depends on |
|---|---|---|
| Document | Lossless syntax tree: every item keeps its source text and span | — |
| Style | TrenchBroom's conventions: face order, point layout, number text, key order, group block order, comment numbering, header | Document |
| View | Typed reads: entities, brushes, faces, groups, link sets, exact geometry | Document |
| Project | `postretro.toml`, FGD, texture collections, prefab registry, rule data, script roots, player hull | — |
| Map metadata | Regions, locked regions, notes and entity labels, read from the map | View |
| Index | Derived per-map cache: descriptors, bounds, region membership, spatial index; staleness by content hash | Document, View, Map metadata |
| Selection | Selector grammar, descriptor parsing, ambiguity refusal | View, Index, Map metadata |
| Operations | One module per operation: inputs, preconditions, mutation, report | Document, View, Style, Index, Map metadata, Project |
| Linked-set policy | Mirrors or refuses edits inside linked instances | View, Operations |
| Rules | `check` findings keyed by descriptor | View, Index, Map metadata, Project |
| Transaction | Runs operations in order, verifies, serialises, saves | All above |
| Drawing | Orthographic images from the view; selected objects numbered on request, with a legend | View, Index, Map metadata, Project |
| Compile bridge | Runs the compiler and engine beside the tool; turns their output into findings with descriptors and regions | Index, Map metadata, Project, Rules |
| Queries | Read verbs: listings, `measure`, object diff, references, spatial and play-space queries | View, Index, Map metadata, Project, Compile bridge |
| Front ends | Verb parsers, recipe reader, output writers | Selection, Transaction, Drawing, Compile bridge, Queries |

A module depends only on modules above it.

A verb is a thin front end. A mutating verb parses arguments, resolves
selectors, builds one or more operations and hands them to a transaction. A
read verb calls a query, the drawing module or the compile bridge. No verb
writes a file itself.

### 6.2 Edit model: mutate nodes, print dirty ones

`merge-brushes` plans byte-range edits against the original text. That suits
one operation per file read. It does not compose: a recipe's second operation
must see the first's result, and re-parsing a 5 MB map per operation is too
slow for a thousand-line recipe.

Target model: operations mutate the document tree. Each node keeps its source
text and a dirty flag. Serialising prints clean nodes verbatim and dirty nodes
through the Style module. The byte-preservation contract is unchanged, and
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

1. Run preconditions per operation; refuse on the first failure. The lock
   test (§4.10) is a precondition of every mutating operation.
2. Mutate; collect the report.
3. Serialise to text.
4. Re-parse the text. Check it against the mutated tree, check each
   operation's postconditions (volume kept, entity keys kept, link sets still
   copies), and run the rules that guard against new errors.
5. Refuse if the file changed on disk. Write a temp file, sync, rename.
6. Across several files: steps 1–4 for all, then step 5 for all.

**The author may have the map open.** Step 5 keeps the tool from overwriting
an editor save made during the run. Nothing protects the tool's write in
return: TrenchBroom does not reload a file changed on disk
(`build_pipeline.md` §Map editing), and the draft plan records that its next
save overwrites the tool's edit. The author closes the map before a run and
reopens it after. The editor gives no warning before that overwrite (§10).
The tool cannot prevent the loss; it makes it loud:

- **Warn before a write while TrenchBroom runs.** The editor holds no lock,
  so the tool cannot tell which map is open. A warning, never a refusal: the
  author often has another map open.
- **Report a lost write on the next run.** The tool records the content hash
  of each file it writes, beside the index. A later run that finds the file
  changed and the last edit gone says so and prints the lost edit as
  `changes` would. The record is advisory; deleting it loses only the report.

### 6.5 Linked sets are one policy

TrenchBroom unlinks instances that stop being copies. An operation never
decides this alone. The policy takes an operation that touches a linked
instance and either applies the same operation to every instance in its
local frame, or refuses and says so. `merge/linked` holds the first proof of
"these instances are rigid copies"; it becomes the shared one.

### 6.6 Rules are data-shaped

A rule has an id, a severity, a scope and a function from the view, the map
metadata and the project to findings. A finding names its object by
descriptor, never by position, so an unrelated edit does not make an old
finding look new. Rule options come from the project file. A rule that needs
a game's convention is a project rule with parameters, never a built-in.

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
- **Other formats.** Valve 220 and Standard today. The Style module is the
  only writer, so a third format adds a style, not a verb.
- **Watch mode.** `map watch` rebuilds the index and runs `check` on every
  editor save, so an author gets tool feedback without leaving TrenchBroom.
  It reads only.
- **Findings from outside.** The rule interface takes findings it did not
  compute; the compile bridge is the first source. A later one (a playtest
  log, a nav audit) adds no verb.

## 7. Build order

| Step | Adds | Unlocks |
|---|---|---|
| 0 | Lossless document, save path, `merge-brushes` | Built |
| 1 | Edit model of §6.2, exact geometry, Style module | Every later verb |
| 2 | Index, in-map metadata, selectors, descriptors, every §4.1 verb, `--json` | Agents read maps, see them, and pick up the author's changes and notes |
| 3 | Every §4.2 verb, linked-set policy | Light retunes, retextures, and objects set on floors and walls |
| 4 | `check` with built-in rules, project rule data, spatial queries, `compile`, `shot` | Project tests assert on `--json`; agents catch their own leaks |
| 5 | `apply`, recipe-owned regions, `new` | Scripts emit recipes; generators shrink |
| 6 | Brush geometry verbs | New rooms without a generator |
| 7 | Prefabs per the draft plan | Prefab code retires |

Order as built (owner, 2026-12-02): step 2 first, read-only; step 1's edit
model and Style module ship with step 3, their first composing consumer;
exact geometry ships with step 6. Steps 3 and 4 can swap. Step 7 is independent of 5 and 6 and can come
earlier if prefab drift hurts more than geometry.

## 8. Non-goals

- A GUI, a TrenchBroom plugin, or live sync with a running editor.
- A perspective or lit view drawn by the tool. `render` is orthographic and
  unlit; the engine draws the rest through `shot`.
- Vertex-level editing, non-convex results, patches, brush primitives.
- Arbitrary-angle `rotate` on Valve 220 maps. Face edits still carry into
  linked instances an author turned at any angle.
- A scripting language inside the tool. Recipes are flat; logic lives in
  whatever writes them.
- Bake logic in the tool. It runs the compiler and reports (§4.7).
- Editing or parsing scripts. `refs` is a text scan.
- Game-specific layout rules in engine code.

## 9. Owner decisions

Settled 2026-11-27: 1, 2, 4 and 6, and the names in 8 and 9; 3 on
2026-12-02; 7 and 9 on 2026-12-13. The rest are open.

1. **Geometry verbs in scope.** Settled: in scope. The draft plan excludes
   edits below the whole brush; this doc overrides it with construction,
   `push`, `clip`, `carve` and `cut`. Without them generators stay.
2. **Edit model.** Settled: move from byte-range splices to dirty-node
   serialising before the second mutating verb.
3. **Label key on entities.** Settled 2026-12-02: `label`, declared for
   every class but `worldspawn` through one FGD base, distinct from the
   scripting `name`, and stripped by the compiler's adapter. A label shared
   across a link's instances resolves within one instance.
4. **Recipes over generators.** Settled: project procedure moves to scripts
   that emit recipes for one region. No whole-map generator owns a map.
5. **Project rule data in `postretro.toml`**, or in a separate rules file.
6. **`// Generator:` header.** Settled: never rewritten. TrenchBroom stamps
   it on its own save, so it cannot record the last writer; git does.
7. **`mirror`.** Settled 2026-12-13: in scope, across an axis plane where
   TrenchBroom's flip puts it, with texture lock (`build_pipeline.md`
   §Edit verbs).
8. **`map_region` entity.** Classname and its `name` key settled. Open:
   whether regions may overlap, and whether the compiler reports by region
   name.
9. **`map_note` entity and the `locked` key.** Names settled: `map_note`
   with `text`; `locked` on `map_region`. Settled 2026-12-13: nothing short
   of the author clearing the key overrides a locked region; a clone never
   copies one.
10. **Compiler and engine work for `compile`, `reach` and `shot`.** The
    needs listed in §4.7 are changes outside the tool crate.
11. **Player hull for `fit`.** Project data in `postretro.toml`, or read from
    the project's movement descriptors.

## 10. TrenchBroom checks

Run in TrenchBroom 2026.2 on a scratch game config and the showcase map,
2026-11-27 and 2026-11-28.

| Check | Result |
|---|---|
| A `tags` brush entry with `"match": "classname"`, a `"pattern"` and `"attribs": ["transparent"]` draws those brushes see-through | Passes. Config version 9 accepts this spelling |
| The pattern takes wildcards (`*_volume`) | Passes |
| The tag applies to volumes already in a map, with no edit to the map | Passes |
| Each tag adds a View-menu toggle | Passes |
| Clicking an object inside a see-through volume | Fails: the volume takes the click |
| `name` and `locked` on `map_region`, `text` on `map_note`, and an undeclared `label` key on a point entity survive a save | Passes |
| The inspector shows declared keys, `locked` as a choice | Passes |
| The editor warns before its save overwrites a file changed on disk | Fails: it overwrites silently |
| Hiding a tag in the View menu lets clicks reach objects inside | Passes |
| A key changed on an entity in one linked-group instance | Changes in every instance |
| A protected `label` survives a save and reopen | Passes |
| A protected key changed in a linked group (owner, 2026-12-02) | One-way: a change on the root instance pushes to every other instance; a change on another instance stays there and never reaches the root |
| A group's or layer's `_tb_id` across saves and edits (TrenchBroom source, v2026.2, 2026-12-02) | Read and written back unchanged; survives regrouping, moving or deleting other objects, renaming and layer reordering. New ids: duplicates, linked duplicates, copy-paste within one map, and every group nested inside a linked copy each time a sibling copy syncs. A file holding one id twice loses the later group or layer on load; its members join the first. After delete and reload the highest id can be reused |
| The showcase after `merge-brushes --linked-groups` loads, keeps its linked groups linked, and shows no unlink notice | Passes, on one prefab's instances |
| Saving a merged map leaves its brushes as written | Fails on order only: the first save reorders faces inside merged brushes; every face line survives unchanged |

Consequences:

- A room-sized region blocks every click in its room. Authors hide the
  Region tag in the View menu while building; `docs/level_design.md` must
  say so.
- A blank row added in the inspector saves as an empty key (`"property 1"
  ""`). `check` reports keys of that form.
- A label inside a linked group is copied to every instance, so it names
  several entities. Selectors resolve such a label within one group
  instance and refuse it bare.
- The first editor save after `merge-brushes` reorders faces, a one-time
  diff. The Style module writes faces in the editor's order.
- Moving a brush rewrites the rotation field of its Valve 220 faces from the
  texture axes (0 became 270 on axes the tool had written). Untouched brushes
  keep their text. The Style module derives rotation as the editor does.
