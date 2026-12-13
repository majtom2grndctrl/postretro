# E26--map-cli-rigid-transforms

Brief · resumable · Epic 26 · reads: `context/lib/build_pipeline.md` §Map editing, §Read surface, §Edit verbs · `context/research/map-editor-cli.md` §4.2, §6.5, §9 (decision 7), §10 · read at 2aed80523

**Sequence:** seventh stride of Epic 26, after `E26--map-cli-face-edits`, whose texture-lock transform it consumes. `drafts/map-cli--prefab-map` follows: its `place` builds on `clone`.

## Problem
The same 0.3.0 trial (`E26--map-cli-face-edits` §Problem) found two more gaps that keep prefab-heavy maps generated. No verb turns, flips or copies anything: placing a row of eight lights took eight `add` runs, and a turned copy of a fixture cannot be made at all. Geometry verbs refuse inside any linked instance turned or mirrored against the selected one, which covers most kit prefab placements. The tool lacked TrenchBroom's texture-lock rule for rotations; face edits supply it. When done, an agent rotates by quarter turns, mirrors and clones selections, repeating a clone along a step. Geometry verbs land in every exact instance of a link, turned and mirrored alike. A `label:` term with a wildcard, which the trial asked for, points the agent at the form that matches many.

## Decisions
- **Verbs.** `rotate`, `mirror`, `clone`. Each is an edit verb under `build_pipeline.md` §Edit verbs, unchanged. Selections take entities, brushes, groups and whole linked instances, as `move` does.
  - `rotate <map> <selection> <90|180|270> [--about x,y,z]`: about the vertical only. Default pivot: the one TrenchBroom's rotate uses (Open questions).
  - `mirror <map> <selection> x|y|z [--about <coordinate>]`: flips across the plane normal to that axis, by default where TrenchBroom's flip puts it. Settles design doc owner decision 7 (owner, 2026-12-13).
  - `clone <map> <selection> --by x,y,z [--turn 90|180|270 --about x,y,z] [--count N]`: writes N copies, copy *i* carried by *i* steps. Each step is a translation, or a turn about the pivot then the translation. Default count 1.
  - Every vertex a run moves lies on `--grid` (default 1, `none` skips it), or the run refuses and names it (geometry verbs' rule).
- **Texture lock always.** Every face carried takes `E26--map-cli-face-edits`'s transform: one rule for move, rotate, mirror, clone and linked copies. No unlocked mode.
- **Entities carry their facing.** Origins and `angle`, `angles` and `mangle` turn and mirror by the rule entity edits pinned from TrenchBroom (`edit::facing::turned`). A class whose facing rule is unpinned refuses a turn or mirror and names the class.
- **Groups and linked instances.** A whole group or instance turns, mirrors or clones as one. Its `_tb_transformation` composes with the motion, as TrenchBroom writes it. A member inside a linked instance turns or mirrors in every instance, in each instance's frame (entity-edits policy). A clone writes fresh `_tb_id`s for every group it copies, unique in the file. Whether a cloned linked instance keeps its link id follows TrenchBroom's own Duplicate (Open questions). The other form is a flag.
- **Cloned keys are copied verbatim,** as TrenchBroom's duplicate copies them. A `label` or `name` a clone duplicates is listed as a warning; the original's descriptor may fall through to its geometric form, which the report shows as readdressed.
- **Geometry verbs land in turned and mirrored instances.** The refusal in `exact_counterparts` narrows to instances whose motion is not exact: a linear part outside signed axis permutations, or a translation that does not carry members exactly.
- **Wildcard labels.** `label:` stays an exact address (`build_pipeline.md` §Read surface: descriptors select exactly one object). A `label:` term holding `*` or `?` that matches no printed descriptor refuses and gives `key:label=<glob>`, which already matches labels by glob. A label spelled with a literal `*` still selects its entity, since descriptors match first.
- **Layer placement.** TrenchBroom vocabulary, inside the tool crate. No compiler, PRL or FGD change.
- **Docs.** `docs/map-agent-guide.md` and `--help` gain the verbs, the clone-a-row pattern, and `key:label=<glob>` for many labels. The clone-a-row pattern says that cloning a labelled entity stops its label addressing the source, and gives the form that still does.
- **Non-goals.**
  - Arbitrary angles (design doc §8), and quarter turns about horizontal axes: no consumer yet.
  - Prefab files, `place`, `update-prefabs`, `extract`, `unlink`: `drafts/map-cli--prefab-map`.
  - Renaming labels or names on clones: no rule is clearly right, and the warning names each duplicate.
  - `drop`, `attach`, `to-group`, `to-layer`, `ungroup`, `protect`: later steps of design doc §4.2.

### Agent surface
Normative for verb names, argument order and flag names. `// Proposed design`.

```sh
postretro map clone maps/e1m1.map label:hall_sconce_1 --by 128,0,0 --count 7
postretro map rotate maps/e1m1.map group#212 90 --about 512,512,0
postretro map mirror maps/e1m1.map 'group#212' x --about 1024
postretro map clone maps/e1m1.map group#212 --by 0,512,0 --turn 180 --about 512,512,0
postretro map carve maps/e1m1.map 'group#212/brush[0,0,16..64,16,128]' 16,0,16..48,16,96
postretro map set maps/e1m1.map 'key:label=hall_sconce_*' --all light*=0.8
```

## Acceptance

### Automated
**Verbs**
- [ ] `clone --by 128,0,0 --count 7` of a light writes seven lights at 128-unit steps; keys equal the source's; the report warns once per duplicated `label`.
- [ ] `clone --count 0`, a negative count, or a fraction is bad arguments, exit status 2; `--count 1` writes what no `--count` writes (research RG-1).
- [ ] A clone step that returns a copy onto its source refuses and names the copy: `--by 0,0,0` with no turn, and a 180 step's second copy. Copy *i* of a turned clone is the source under the step applied *i* times, pivot fixed in the world (research RG-2).
- [ ] Cloning a selection that holds a group, a linked instance among them, and one of its members writes one copy of each: the member inside the group's copy, never twice.
- [ ] Cloning a member inside a linked instance adds the copy to that member's group in every instance, each carried by that instance's motion, the step turned into its frame; the instances still prove copies (research RG-3).
- [ ] After `clone` of an entity labelled `hall_sconce_1`, the report lists the source as readdressed to its geometric form, and that form selects it. After a clone duplicates the label `lamp*`, `label:lamp*` refuses and names `key:label=lamp*`.
- [ ] `rotate 90` four times returns a brush to its starting solid and its faces to the same projection, modulo texture size; Valve 220 and Standard.
- [ ] `rotate` turns a light's `mangle` and a spawn's `angle` by the pinned rule; a class with an unpinned facing rule refuses and names it.
- [ ] `mirror x` and `mirror z` write a light's `mangle` and a spawn's `angle` as the pinned rule writes them; a class with an unpinned facing rule refuses `mirror` and names it (research RG-7).
- [ ] `rotate` and `mirror` with no `--about` turn about the pivot TrenchBroom 2026.2 uses, as recorded in the plan of record, on a selection whose bounds centre is off the grid.
- [ ] A rotate whose selection holds a member and its counterpart in a turned or mirrored instance turns each once: the copy first in file order leads, the other takes the carried turn, and the report lists it once; the instances still prove copies (research RG-4).
- [ ] `mirror x` of a brush gives the mirrored solid, faces in TrenchBroom's order, projection preserved.
- [ ] A pivot that puts a moved vertex off the grid refuses and names the vertex; `--grid none` lets it through.
- [ ] Cloning a group writes fresh `_tb_id`s unique in the file; nested groups too.
- [ ] Rotating a whole linked instance changes it alone and composes its `_tb_transformation`; rotating a member inside it lands in every instance.
- [ ] `rotate` or `mirror` of an object in a locked region refuses, and so does one that carries an object into it; a clone whose copy lands in it refuses. A clone of a source inside a locked region whose copies land outside it writes, unflagged. With `--force-lock` each lands and is flagged (research RG-5).
- [ ] Cloning a group that holds a locked `map_region` refuses unless `--force-lock`, since the copies sit in the copied lock; the copied region's `name` warns as a duplicate. A `map_note` copies as any entity (research RG-8).

**Turned instances**
- [ ] In a link with one instance a quarter turn and one mirrored, `brush box --into`, `push`, `clip`, `carve` and `intersect` in one instance land in all three; each copy's solid is the result carried by that copy's motion; carried faces equal the transform's output; the instances still prove copies.
- [ ] An instance whose motion is not a signed axis permutation, or whose translation is off by 0.00005, refuses and names the link.

**Wildcard labels**
- [ ] `label:hall_*` refuses and names `key:label=hall_*`; `key:label=hall_*` selects every matching label. An entity labelled `lamp*` still selects by `label:lamp*`.

**Surface**
- [ ] Every new command in `docs/map-agent-guide.md` runs from a bundle and passes its test; `--help` lists each verb.

### Manual
- [ ] Owner, TrenchBroom 2026.2: a rotated, a mirrored and a cloned brush and group re-save with no face line changed; textures look as before the turn.
- [ ] Owner: a carve inside a turned linked instance opens with no unlink notice, and the copies show the cut in place.
- [ ] Owner: a linked instance made by `clone` behaves in TrenchBroom as one made by Duplicate.

## Path
- Seams: the face-edits transform; `merge::linked::Motion` (rigid motion and proof); `verbs::edit::moves` (selection expansion and lock test for a moved object, both places); `edit::facing::turned`; `verbs::edit::linked_exact::Links::exact_counterparts` (the refusal to narrow); `exact` kernel (translation only today: `Plane::translated`, `Solid::translated`; a signed-permutation map beside them is new work).
- Shape: one motion-application path that `move`, `rotate`, `mirror` and `clone` share, parameterised by a rigid motion. Rival: a verb-per-transform path copying `move`; rejected, the lock, linked and grid rules would fork.
- Rival to `--count`: `apply` (design doc §5, §7 step 5), one transaction over many operations, keeping loops in recipes. `--count` stays: design doc §4.2 names it, it is bounded arithmetic, and `apply` covers neither turns nor turned instances. Rows with varied keys or uneven spacing take N runs until `apply` lands.
- First slice: lift the turned-instance refusal for `push` alone, proving the transform on exact geometry before any new verb.
- Clone face order: copy face lines in the source's order, then rewrite only carried fields; TrenchBroom reorders on save only when a turn changes which face sorts first.

## Open questions
- TrenchBroom's Duplicate of a whole linked instance: a new instance of the same link, or a new link? — **delegated**: read v2026.2's duplicate path; `clone`'s default follows it, the flag gives the other; record it in the plan of record.
- TrenchBroom's pivot for rotate and flip: the bounds centre rounded to grid, or something else — **delegated**: match it; record it.
