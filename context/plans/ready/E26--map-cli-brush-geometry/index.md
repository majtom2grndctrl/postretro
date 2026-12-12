# E26--map-cli-brush-geometry

Brief · resumable · Epic 26 · reads: `context/lib/build_pipeline.md` §Map editing, §Read surface, §Edit verbs · `context/research/map-editor-cli.md` §3, §4.3, §6.3, §6.5, §10 · read at 1f9cf67f0

**Sequence:** fifth stride of Epic 26, after Entity edits and `E26--map-cli-leaks`. This is design doc §7's step 6, built ahead of steps 4 and 5 (`check`, `compile`, `apply`) once `leaks` has taken `compile`'s leak finding (owner, 2026-12-11). Promotion records that order in the roadmap.

## Problem
Owner-requested capability, Epic 26 (design doc §4.3, owner decision 1). `postretro map` can retune, add, move and remove what a map holds, but no verb makes a brush or changes one's shape: `add` only wraps brushes that exist, and the edit tree has no way to construct one. An agent therefore cannot build a room, cut a doorway or resize a wall. Level geometry still comes from a whole-map generator or from the author's hands, and the epic's outcome, "an agent builds a room", is out of reach. When done, an agent builds boxes, convex solids, ramps, stairs, prisms and sealed room shells, and pushes, clips, carves and intersects brushes an author made, under the edit verbs' contract: untouched bytes stay, TrenchBroom 2026.2 re-saves the result unchanged, locks and linked groups hold, and every result is a closed convex solid, decided without a tolerance.

## Decisions
- **Verbs** (owner, 2026-12-11). Create: `brush box`, `brush convex`, `brush ramp`, `brush stairs`, `brush cylinder`, `brush room`. Reshape: `push`, `clip`, `carve`, `intersect`. Each is an edit verb: one map, one transaction, `--dry-run`, `--json`, `--resolve`, `--force-lock`, the report, the lost-write record and the exit statuses of `build_pipeline.md` §Edit verbs, unchanged.
  - `brush box` takes two corners in any order. `brush convex` takes points and builds their hull; a point inside the hull or within a face is dropped and noted; fewer than four points out of one plane refuse.
  - `brush ramp`, `brush stairs` and `brush cylinder` take a bounding box. `--rise ±x|±y` names the side a ramp or flight climbs toward. A ramp is one wedge filling the box. Stairs are `--steps` boxes, each solid from the box's floor to its tread, equal rise and run. A cylinder is a prism of `--sides` faces along `--axis`, inscribed in the box's cross-section.
  - `brush room` takes a box, the room's open interior, and `--wall <thickness>`, and writes six slabs outside the box that seal it: floor and ceiling over the full outer extent, walls between them. The room a player gets is the box typed (owner, 2026-12-11). Design doc §4.3 calls it `hollow`; the name changed because TrenchBroom's hollow builds its walls inside the brush.
  - `push` takes face selections and a distance along the outward normal, negative inward. An axial face takes the distance; any face takes `--by x,y,z`, which translates its plane; an oblique face needs `--by`. A push that leaves another plane with no face drops that face and notes it. A push to or past the opposite side refuses.
  - `clip` takes brush selections and a plane, as `x=<n>` (or `y`, `z`) or three points, and `--keep front|back|both`, default `both`. Front is the side the axis grows toward, or the side the three points wind clockwise from. A plane that misses a brush, or lies on one of its faces, leaves that brush untouched and notes it. Keeping a side that holds nothing of a brush refuses and names `remove`.
  - `carve` takes brush selections and a cutter and removes the cutter's volume from each brush. Each brush splits by the cutter's planes in a fixed order: axial planes first, x then y then z, low before high, so vertical cuts run full height and a doorway leaves two jambs and a lintel; then oblique planes, in the order the cutter's face lines stand in the file. A brush the cutter does not overlap with positive volume is untouched and noted. A brush wholly inside the cutter refuses and names `remove`.
  - `intersect` takes brush selections and a cutter and cuts each brush down to its overlap with the cutter. A brush wholly inside the cutter is untouched and noted. A brush the cutter does not overlap with positive volume refuses and names `remove`.
  - A cutter is a box, `x,y,z..x,y,z`, or `--cutter <descriptor>` naming one sound brush; a run gives one or the other, never both. A brush cutter is removed in the same run: left in place, it would fill the hole a carve opens and duplicate what an intersect keeps. A cutter that is also selected refuses. One cutter per run; several cutters take several runs.
  - `clip`, `carve` and `intersect` act on the selection only, never on whatever else the plane or cutter crosses. An entity, group or region selected stands for its brushes, as in `move`.
- **Exact arithmetic decides** (design doc §6.3; step order, owner 2026-12-02). These verbs read coordinates as the decimals written and compute exactly. Closed, convex, a face on every plane, on the grid, overlap with a cutter: none depends on a tolerance. A typed coordinate is a plain decimal; exponent form, or a value the printed number cannot state exactly, is a bad argument. The read surface, the lock test and `merge-brushes` keep their `f64` reading: their tolerances are proved against existing maps, and no consumer here needs them changed.
- **Written planes are exact.** Every face line a verb writes states three points that lie exactly on its plane: typed points, points of the source face moved by a typed vector, or computed vertices. A cylinder's rim snaps to the grid before the solid is built, and the solid is then checked like any other; other computed vertices, such as a stair's treads, are tested against the grid, not snapped. Every point a written face line states must be one the printed number states exactly; a point that is not refuses and names its face. Under `--grid none` nothing snaps, and a vertex no face line prints may take any value.
- **Grid.** `--grid <step>`, default `1`, the prefab draft's default. Every vertex a run creates or moves must lie on it; a run that breaks it refuses and names the vertex. Vertices the run leaves where they were are not tested, so an author's off-grid brush stays editable. `--grid none` skips the test and the snap; every other check runs. The flag is the per-run override; a project default waits on design doc owner decision 5.
- **Reshape takes sound brushes only.** A brush that is not, read exactly, a closed convex solid with a face on every plane refuses and is named, as `merge-brushes` leaves such brushes alone.
- **Kept faces keep their bytes** (`merge-brushes` precedent, `build_pipeline.md` §Map editing, Bytes). A face whose plane a verb does not move keeps its source line, so its texture stays where it was in the world. A pushed face's points move by exactly the push, unsnapped. Its texture fields follow `move`'s texture lock for the push's component along the face's normal, so two pushes that leave the same plane write the same face. A brush a verb writes or changes holds its faces in TrenchBroom's order.
- **New faces.** `--texture <name>` is required by the create verbs. A word `+z=<name>` (any signed axis) overrides it on faces with that normal. A face `clip`, `carve` or `intersect` exposes takes `--texture`; else, on a brush cutter's plane, that cutter face's texture; else the texture, as spelled, covering most of the source brush's face area. Areas compare in `f64` rounded to 1/1000 of a square unit, as `render` compares them, and names byte for byte; equal areas go to the first name in byte order. A new face takes TrenchBroom's default alignment in the dialect of its brush; a new brush takes the dialect most of the map's faces use, Standard in a map with none or an even split. A texture not found by `diff`'s texture rule warns with close matches and is written; a name TrenchBroom could not read back refuses, as `set` refuses such a value.
- **Where a new brush goes.** Worldspawn in the default layer, or `--into` a group, a layer or a brush entity, appended after its last brush. What a clip, carve or intersect leaves of a brush stays in its entity, in its place in the file.
- **Locks and linked groups.** The lock test runs on every solid a run adds, changes or removes, the old shape and the new (`build_pipeline.md` §Edit verbs). A reshape inside a linked instance, or a create `--into` one, lands in every instance that is a pure translation of the one selected (owner, 2026-12-11). An instance turned or mirrored against the selected one refuses the run and names the link: carrying a face through a rotation needs TrenchBroom's texture-lock rule for rotations, which lands with `rotate`. A cut lands in another instance with its cutter or plane moved by that instance's translation; a brush cutter inside the linked instance is removed from every instance. The translation must be exact: one that does not carry the selected instance's members (its brushes, or the origins its point entities write) exactly onto their copies refuses the run and names the link. A `clip`, `carve` or `intersect` that selects two copies of one linked brush refuses and names the link; a `push` of a face and its copy moves each once, as `move` does.
- **Verify.** The written text is re-parsed and each written brush is compared, exactly, with the solid planned. Every cut conserves volume exactly: a clip's pieces sum to the source, a carve's pieces to the source less its overlap with the cutter, and an intersect leaves exactly that overlap.
- **Report.** A brush that stays one brush (a push, a clip keeping one side, an intersect, a carve leaving one piece) reports as changed, with old and new descriptor. A brush split into several reports its source removed and its pieces added, each piece naming its source. A brush cutter reports as removed. `diff` across two saves still reads a resized brush as removed plus added.
- **Layer placement.** TrenchBroom vocabulary throughout, inside the tool crate. No compiler stage, PRL section or FGD entry changes.
- **Seam with `drafts/map-cli--prefab-map`.** This brief owns making and reshaping brushes, which that draft lists as a non-goal and design doc owner decision 1 overrides. That draft keeps prefab files, instances, `place`, `update-prefabs`, `extract`, `unlink` and the compiler's prefab rules. These verbs treat a `prefab:` instance as any linked group; when prefabs land, an edit inside one answers to that draft's instance fingerprint. A prefab parameter still never sets a brush's shape.
- **Diverges from the design doc and `build_pipeline.md`, on purpose.**
  - `build_pipeline.md` §Edit verbs prints moved points snapped as TrenchBroom snaps them; `push` writes its points unsnapped (Kept faces keep their bytes). Promotion amends that sentence to except `push`.
  - §3, "the tool models TrenchBroom": the exact reading is stricter than the editor's, so a brush TrenchBroom accepts can refuse a reshape. Exactness is the owner's step-6 commitment; the first slice measures the cost, and the refusal names the brush.
  - §4.3 shapes: stairs and cylinder take a bounding box, not rise, run and radius, so every typed number is a grid coordinate. `brush convex` takes points, not planes, and `brush ramp` a box, not two edges: points and a box cover the room, doorway and stair flows, and no consumer needs planes or edges yet. `carve` cuts with any convex brush, not only a box, and leaves convex pieces, not boxes only; §4.3 has no `intersect` (owner, 2026-12-11).
  - §4.5 and §6.6 make a grid a project rule; this brief builds in `--grid`, default 1, until owner decision 5 settles a project default. At grid 1 many oblique clips and carves put a vertex off the grid and refuse: clipping a 128-unit ramp that rises 48 at `x=100` puts one at z=37.5. `--grid none` or a finer grid passes them. Accepted: a vertex off the author's grid is what the test exists to catch, and the refusal names it.
  - §5 migration: proof is "TrenchBroom re-saves it unchanged", not byte parity with a game project's reference library, which this repo cannot run.
  - §6.3 moves `merge-brushes` onto exact arithmetic; this brief keeps it, with the lock test and the read surface, on `f64` (Exact arithmetic decides).
  - §6.5 and the entity edits mirror into every instance; this brief refuses turned ones. Cost: a reshape inside a quarter-turned prefab instance refuses until `rotate` lands. Building rooms happens outside instances.
- **Docs.** `docs/map-agent-guide.md` and `--help` gain the verbs. The guide states what `push --by` does to an oblique face: it translates the face's plane, the brush's other faces trim it, and the texture does not slide. `--help` and the guide state where `carve` and `intersect` differ from TrenchBroom's subtract and intersection: `carve` cuts the selection, not with it, and `intersect` refuses a brush its cutter misses rather than deleting it.
- **Non-goals.**
  - `brush arch`, `brush trim` and `cut` of design doc §4.3: breadth over the same kernel, taken later.
  - A CSG union verb: `merge-brushes` already joins brushes whose union is convex, and any other union is a set of brushes.
  - `retexture`, `face set`, `face align`: a new face has default alignment until those land (design doc §4.2).
  - `rotate`, `mirror`, `clone`, and with them mirroring a reshape into turned instances.
  - `apply`, `new`, `check`, `compile`: one verb per run until recipes land (design doc §7, steps 4 and 5).
  - Vertex or edge editing, non-convex results, patches, brush primitives (design doc §8).
  - The design doc's refusal of faces "within a few degrees of an axis": no compiler rule behind it was found (`research.md`).

### Agent surface
Normative for verb names, argument order and flag names. `// Proposed design`. One sequence: each line names what the lines before it leave.

```sh
postretro map brush box maps/e1m1.map 0,0,0..512,384,16 --texture concrete/floor_01
postretro map brush box maps/e1m1.map 0,0,16..512,16,192 --texture concrete/wall_02 +z=trim/cap
postretro map brush box maps/e1m1.map 96,-8,16..160,24,144 --texture concrete/reveal
postretro map carve maps/e1m1.map 'brush[0,0,16..512,16,192]' 224,0,16..288,16,112 --texture concrete/reveal
postretro map carve maps/e1m1.map 'brush[0,0,16..224,16,192]' --cutter 'brush[96,-8,16..160,24,144]'
postretro map push maps/e1m1.map 'brush[288,0,16..512,16,192]:+z' 32
postretro map clip maps/e1m1.map 'brush[288,0,16..512,16,224]' x=400 --keep both
postretro map brush ramp maps/e1m1.map 0,64,16..128,128,64 --rise +x --texture metal/plate
postretro map push maps/e1m1.map 'brush[0,64,16..128,128,64]:(-0.3511,0,0.9363)' --by 0,0,6
postretro map brush stairs maps/e1m1.map 0,256,16..128,320,80 --rise +x --steps 4 --texture concrete/step
postretro map brush cylinder maps/e1m1.map 384,192,16..448,256,192 --axis z --sides 8 --texture metal/column
postretro map brush convex maps/e1m1.map 256,64,16 320,64,16 320,128,16 256,128,16 256,64,48 256,128,48 --texture metal/plate
postretro map brush box maps/e1m1.map 600,600,48..632,632,56 --texture trim/cap --into group#212
postretro map brush room maps/e1m1.map 0,1536,0..512,1920,192 --wall 16 --texture concrete/wall_02
postretro map intersect maps/e1m1.map 'brush[0,0,0..512,384,16]' 0,0,0..256,384,16
```

## Acceptance

### Automated
**Create**
- [ ] Each create verb writes brushes that read back, exactly, as the solid its arguments name; every other byte of the map is unchanged apart from renumbered comments.
- [ ] A box with equal corners on one axis refuses; a box one grid step thick is written. Corners given in either order write the same bytes.
- [ ] `brush convex`: four points in one plane refuse; a fifth point off the plane makes it pass; an interior point is dropped and noted.
- [ ] Stairs whose rise or run per step is off the grid refuse; `--steps 1` writes one box. A cylinder whose snapped rim loses a side refuses, naming the side count. Under `--grid none`, stairs rising 64 in 3 steps, and an 8-sided cylinder, refuse and name a vertex the printed number cannot state.
- [ ] `brush room`: the slabs' inner faces lie exactly on the typed box; floor and ceiling span the outer extent and the walls stand between them; no ray from the box's centre leaves the shell (the slabs tile the shell exactly, with no overlap).
- [ ] A create verb without `--texture` is a bad argument; `+z=<name>` textures only the faces whose normal is +z. A new brush in a map mostly Valve 220 is written Valve 220; in a map with no face, or one split evenly, Standard. A `--texture` or `+z=` name holding a quote refuses, exit 1, and writes nothing.
- [ ] The agent-surface block, in order, runs in the guide test on the guide's fixture, each command exiting 0; the box `--into group#212` lands in both booth instances.
- [ ] A create with no `--into` appends its brushes after worldspawn's last brush in the default layer; `--into` a layer, a group or a brush entity appends them after that container's last brush, and the brush entity's keys are unchanged.
- [ ] `carve --help`, `intersect --help` and the guide state that `carve` cuts the selection, not with it, and that `intersect` refuses a brush its cutter misses; the guide states that an oblique `push --by` translates the plane and the brush's other faces trim it; the guide test checks each sentence.

**Reshape**
- [ ] `push` by one grid step passes; to the opposite face, and past it, refuses. An oblique face without `--by` refuses. A push that erases a neighbouring face writes the brush without it and notes it.
- [ ] `clip`: a plane that misses, and one lying on a face, change nothing and exit 0; a plane through the brush with `--keep both` writes two brushes whose volumes sum exactly to the source. Keeping an empty side refuses.
- [ ] `clip --keep both` then `merge-brushes` leaves one brush with the source's planes and surfaces.
- [ ] `carve`: a cutter touching a brush at a face changes nothing; a cutter through it writes pieces that, with the overlap, tile the source exactly; a brush wholly inside the cutter refuses. A box doorway through a wall leaves two full-height jambs and a lintel. A wedge brush cutter through a wall opens a hole with a sloped side, and the cutter brush is gone. A carve that leaves one piece reports it changed; one that leaves several reports the source removed and the pieces added.
- [ ] `intersect`: a brush wholly inside the cutter is unchanged; one the cutter crosses becomes exactly the overlap; one the cutter misses, or touches only at a face, refuses and names `remove`. The cutter brush is gone.
- [ ] A `--cutter` that is also selected, names anything other than exactly one brush, or is not a closed solid refuses; a box with `--cutter` is a bad argument. A face exposed on a brush cutter's plane takes that cutter face's texture, and `--texture` overrides it.
- [ ] A face a box-cutter carve exposes takes the texture covering most of the source brush's face area, spelled as the brush spells it (`Concrete/Wall_02` stays so); equal areas go to the first name in byte order.
- [ ] `carve` on a group, or on a brush entity, cuts each of its brushes the cutter crosses and notes the rest, as if each brush were selected.
- [ ] Every face on an unmoved plane of a reshaped brush keeps its line byte for byte; a reshaped brush's faces stand in TrenchBroom's order.
- [ ] A brush that is not a closed solid refuses under every reshape verb and is named.
- [ ] `clip x=256 --keep front` keeps the piece at x ≥ 256 and `--keep back` the piece at x ≤ 256; three points wound clockwise seen from +x keep the same pieces as `x=256`.
- [ ] A brush the clip plane or the cutter crosses but the selection does not name keeps its bytes.
- [ ] A pushed face's texture fields equal what `move` writes for that face moved by the push's component along its normal, in a Standard and a Valve 220 map. `push --by 5,0,32` on a floor's top face writes the same line as `push 32`; on the agent-surface ramp, `--by 0,0,6` and `--by -16,0,0`, which leave the same plane, write the same face. Under `--grid none`, a face whose points lie at z=37.9995, pushed by `0,0,16`, is written at z=53.9995, not snapped to 54.
- [ ] Two faces of one brush, selected together (`kind:face` and a `texture:` term, `--all`), pushed in one run both land and the brush reports changed once; when the first push erases the second face, the run refuses and names it (research R7).
- [ ] A `--cutter` that is the last brush of a brush entity refuses, as `remove` refuses it, and writes nothing (research R2).
- [ ] A `--cutter` that is a selected brush's copy in another linked instance refuses as a cutter that is also selected, and names the link (research R4).
- [ ] A brush cutter inside a linked instance, cutting a brush outside the link, is removed from every instance, each copy reported removed, and the instances still prove copies (research R3).
- [ ] A brush split into pieces leaves them, in split order, where the source stood in its entity; in a map numbered 0..n the brush comments run 0..n afterwards, and in one that was not, every comment stays as written (research R5).
- [ ] A reshape over several brushes where one refuses writes nothing and names that brush; a brush noted as untouched does not refuse the run; a descriptor matching several brushes without `--all` refuses and lists them (research R6).
- [ ] After a carve that splits a brush and removes its cutter, restoring the earlier file makes the next run warn of a lost write; `--dry-run` leaves the record as it was (research R8).
- [ ] A split's report names its source in each added piece, under `--json` too; a brush cutter is listed removed.

**Shared contract**
- [ ] A vertex a run creates off the default grid refuses and names it; the same run passes under a finer `--grid` and under `--grid none`. A brush with off-grid vertices the run does not move still reshapes.
- [ ] A create, a push, a clip, a carve or an intersect whose old or new solid, or whose brush cutter, overlaps a locked region refuses; one that only touches the region at a face passes; `--force-lock` writes and flags.
- [ ] A reshape or create inside a linked instance whose copy in another instance lies in a locked region refuses and names that copy; `--force-lock` writes every instance and flags the copy (research R1).
- [ ] A create `--into` a locked `map_region` refuses, with or without `--force-lock`; a brush cutter, or a reshaped brush, that is a locked region's own brush refuses the same way.
- [ ] In a link of translated instances, each verb lands in every instance, each copy's solid exactly the selected instance's result moved by that instance's translation, each copy's unmoved faces keeping their own lines, and the instances still prove copies. With one instance turned a quarter, or mirrored, the run refuses and names the link. An instance whose translation does not carry the brushes exactly onto their copies (one copy off by 0.00005, inside the copy proof's tolerance) refuses and names the link. A `clip x=400` in one instance lands at x=600 in an instance 200 units over.
- [ ] A create `--into` a linked group holding only point entities lands in every instance, moved by the exact difference of the members' written origins (616.1 to 816.3 moves it 200.2); members whose origins differ by different amounts refuse and name the link.
- [ ] A `carve` that selects two copies of one linked brush refuses and names the link; a `push` of a face and its copy moves each once (research R9).
- [ ] A printed reshape whose face line is corrupted after planning fails the exact compare as an internal error and writes nothing; so does a cut whose pieces do not conserve the source's volume.
- [ ] A typed coordinate in exponent form, or one such as `100.00000000000000001` that the printed number cannot state, is a bad argument, exit status 2.
- [ ] Under `--grid none`, clipping a ramp that rises 64 over 192 at `x=100` writes both pieces, though a vertex lies at z=33.33…; pushing a face whose points need all 17 significant digits by a vector that needs more refuses and names the face, and nothing reaches the verify as an internal error.
- [ ] Running any verb's output through parse and print changes no byte; the compiler's own map parse reads each plane within one `f32` step of the tool's.
- [ ] A texture not found warns and is written; `--dry-run` writes nothing and prints the same report.
- [ ] Measure and report: over `content/dev/maps`, how many brushes the exact reading refuses that the `f64` reading accepts.

### Manual
- [ ] Owner, TrenchBroom 2026.2: the output of each verb opens, and a save with no edit leaves the file unchanged.
- [ ] Owner, TrenchBroom 2026.2: new faces show the alignment TrenchBroom gives a brush it makes, in a Standard and a Valve 220 map.
- [ ] A `brush room` with a carved doorway, a spawn and a light: `leaks` (`E26--map-cli-leaks`) reports none; it compiles and runs; the player walks through the doorway and no leak or hole shows.
- [ ] A fresh agent holding only `--help` and `--agent-guide` builds a room with a doorway and a flight of stairs and shows `leaks --from` a point inside the room reporting none; record its tool-call count and each command it wanted and lacked.

## Path
- Seams: the run's shared state and ending (`verbs/edit/session.rs` `Session`); postconditions (`edit/mod.rs` `Post`, `structure_fault`), which hold no shape yet; brush insertion (`document/mutate.rs` `Entity::push_brush`, which only appends), with no constructor for a new brush and no insert at a position, which a split's pieces need; face printing and order (`style.rs` `face_line`, `edit/translate.rs` `face_order`, `translate_face`, whose moved points snap within 0.001 of an integer through `style.rs` `correct`, so `push` takes its texture rule and not its points); locks on a planned solid (`edit/lock.rs` `Locks::solid`); translation-only counterparts (`verbs/edit/linked.rs` `Links::counterparts`, `Rigid`); `--into` (`verbs/edit/add.rs` `into`, which takes groups and layers only).
- Chosen shape: a small exact kernel beside the `f64` one, used only where a verb decides. Rival: one exact kernel for everything, which re-proves `merge-brushes` and the read surface for no consumer.
- Rival stride: axis-aligned shapes only first. Rejected: clipping or carving an author's non-box brush needs the exact kernel anyway, and linked groups, locks, face order and default alignment cost the same.
- First slice: the exact kernel reading every `content/dev/maps` brush, with the measure row above. Maps TrenchBroom rotated hold points snapped within 0.001, so their planes may not meet exactly where `f64` says they do; if many brushes fail the exact reading, "Reshape takes sound brushes only" is too tight and goes back to the owner.
- `num-bigint` and `num-rational` are already in `Cargo.lock` through other crates; the tool's `Cargo.toml` names neither.
- Precedents to check, not mandates: `merge/verify.rs` rebuilds a written brush and compares it with the plan, within a tolerance; the exact compare replaces the tolerance, not the step. `query/diff/lock.rs` `paraxial_axes` gives Standard's default axes. `draw/colour.rs` picks a brush's most-area texture for `render`, but lowercases the name: a precedent for area and tie, not for spelling.

## Open questions
- TrenchBroom 2026.2's default alignment for a new face, per dialect — **delegated**: the executor reads the v2026.2 source and pins it in the plan of record; the manual row confirms it.
- The exact kernel's number type and whether it is a new direct dependency — **delegated**.