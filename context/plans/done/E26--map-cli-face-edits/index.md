# E26--map-cli-face-edits

Brief · resumable · Epic 26 · reads: `context/lib/build_pipeline.md` §Map editing, §Read surface, §Edit verbs, §The project marker · `context/research/map-editor-cli.md` §3, §4.2, §4.5, §6.5, §10 · read at b1f76eee7

**Sequence:** sixth stride of Epic 26, after Brush geometry and the TrenchBroom install brief. `E26--map-cli-rigid-transforms` follows and builds on this brief's texture-lock transform.

## Problem
A game team trialled `postretro map` 0.3.0 on its levels (2026-12) and kept its large maps generated for two face-level reasons. No verb writes a face: `set` refuses a face with "keys belong to entities", and nothing changes a face's texture, offset, scale or rotation, so texture-swap rounds and kit stone swaps still run through a generator. Every face a geometry verb creates takes scale `1 1`, a literal in the face writer, while that team's maps use `2 2` and its editor makes new faces `2 2`. Both are capability gaps, not defects in shipped behaviour. When done, an agent retextures, realigns and checks faces, and renames a texture across a map tree. A new face takes the scale the map already uses for its texture, else the project's face defaults, the same on every machine an agent runs on. Face edits inside linked groups reach every instance, turned and mirrored ones included, as TrenchBroom's sync leaves them.

## Decisions
- **Verbs.** `retexture`, `rename-texture`, `face set`, `face align`. Each is an edit verb under `build_pipeline.md` §Edit verbs, unchanged: one map, one transaction, `--dry-run`, `--json`, `--resolve`, `--force-lock`, locks, report, lost-write record, exit statuses. `rename-texture` differs where its sub-bullet says.
  - A selected brush, entity or group stands for its faces in every verb here. A `region:` term refuses and names `in:<name>`, which selects the region's members (owner, 2026-12-13): in `move` and `remove`, `region:` means the region's own entities, and one term means one thing across verbs.
  - `retexture <map> <selection> <texture>` sets the texture name on every selected face. Alignment fields are kept, as TrenchBroom's replace keeps them. The report counts the faces changed per old texture name, so a selection that caught more than intended shows under `--dry-run` before anything is written.
  - `rename-texture <old> <new> <path>...` renames across `.map` files and directories, recursively, matching `<old>` without regard to case, as TrenchBroom and the compiler both read names. It writes `<new>` as typed. Paths deduplicate by canonical path. Every file is planned first, and any refusal in any file writes nothing anywhere; each file then saves atomically on its own, and an I/O failure partway reports which files were written. A run that matches no face refuses, exit 1, with close matches. `<old>` byte-equal to `<new>` is a bad argument. `--resolve` is a bad argument. `--force-lock` flags per file. `--json` prints one object holding a per-file list.
  - `face set <map> <selection> <field>=<value>...` with fields `offset`, `scale`, `rotation`, and the `+=` and `*=` relative ops entity `set` has. Two-number values take commas, as every vector this tool types does. A typed zero scale is a bad argument; a zero scale the map holds reads as 1, as TrenchBroom draws it (owner, 2026-12-13). `rotation` on a Valve 220 face turns its axes about the normal and records the field, as TrenchBroom's rotate does; on a Standard face it sets the field.
  - `face copy <map> <source> <selection> [--wrap rotation]` gives each selected face the source face's texture name, offset, scale and rotation, as TrenchBroom v2026.2's Alt-click transfer writes them (`BrushFace::copyUVCoordSystemFromFace`). On a Valve 220 face the axes wrap across the edge the two planes share: by projection, or with `--wrap rotation` by turning about that edge, as Alt-Shift-click does. The offset keeps the texture coordinate where the faces meet at TrenchBroom's anchor point, the target's centre projected onto that edge; with `--wrap rotation`, along the whole edge. A Standard face takes the source's fields, as TrenchBroom's does. A source that selects no face or more than one refuses, exit 1, with the count; the source face, if selected, keeps its line. It replaces `face align plane`: TrenchBroom has no align-to-face command, and copying from a neighbouring face is how it aligns a sloped face. The verb need not match TrenchBroom's; the bytes must (owner, 2026-12-13).
  - `face align <map> <selection> reset|fit [u,v]`. `reset`: the face's default alignment (below), axes from the face's normal. `fit`: scale so the texture repeats `u,v` times across the face (default `1,1`), sized by `diff`'s texture rule; a texture not found, or found with no readable size, refuses; a count of 0 is a bad argument (owner, 2026-12-13).
  - A new texture name not found by `diff`'s texture rule warns with close matches and is written (geometry verbs' precedent).
- **`show` on a face reads its alignment as numbers:** texels per map unit and repeats across the face, per axis, sized by `diff`'s texture rule; a texture not found says so. An agent cannot see a texture, so it checks a realignment by these numbers.
- **New-face alignment.** A new face, from any create or cut verb or `face align reset`, takes:
  - scale: the most common scale among the map's faces with the same texture name, names compared without regard to case and scales by value (owner, 2026-12-13), counted in the map as read, so a map's art direction holds per texture (architecture at `2 2`, metal accents at `1 1`). A texture the map does not yet hold, or a tie, takes the project's default;
  - offset and rotation: the project's defaults;
  - outside a project, or where the project sets none: TrenchBroom's built-in defaults, offset 0, rotation 0, scale `1 1`.
  The per-texture map rule goes beyond TrenchBroom, which gives a new face its config defaults only: an owner choice, diverging from design doc §3, "the tool models TrenchBroom".
- **Project face defaults live once, in `postretro.toml`** (owner, 2026-12-13), under `[trenchbroom.face_defaults]`: the `offset`, `scale` and `rotation` keys of TrenchBroom's `faceattribs.defaults`. TrenchBroom's game config is generated from them, so it is output, not a second source. The tool never reads TrenchBroom's per-user games folder, so an agent in CI or a cloud sandbox writes the same bytes as the author's machine. The tool finds the project by walking up from the map; map edits take no `--manifest`. Every edit verb reads the manifest through the install brief's reader before planning, and one the reader refuses stops the edit, exit 1, as `install`, `run` and `refs` refuse it; no manifest found means built-in defaults; read verbs do not read it (owner, 2026-12-13).
- **Same bytes on every machine covers default alignment only.** Offset wraps, linked carries, `fit` and `show` size textures from the PNGs found from the map's folder (`diff`'s texture rule), as shipped `move` does. A carry or a move that wraps an offset by a texture it could not find warns, naming the texture: shipped `move`, which wraps by 1 silently, gains the warning (owner, 2026-12-13).
- **The report names the rule that fired** for each field of a new face's alignment (owner, 2026-12-13): the map (texture and face count), the project (the file read), or built-in. Text and `--json`.
- **One texture-lock transform for every rigid motion.** A port of TrenchBroom v2026.2's texture-lock rule: `ParallelUvCoordSystem::transform` for Valve 220 and `ParaxialUvCoordSystem::transform` for Standard, under any rotation or mirror plus translation. Translation lock (`build_pipeline.md` §Edit verbs) becomes the pure-translation case of this one rule.
- **Linked groups.** A face edit inside a linked instance lands in every instance: the edited face in each instance's frame, carried by that instance's motion through the transform above, turned and mirrored instances included, at any angle TrenchBroom allows. Valve 220 carries exactly, to the precision the face line is written at, pinned against v2026.2 (owner, 2026-12-13). Standard carries by TrenchBroom's paraxial rule, which is inexact off quarter turns, so it is matched against TrenchBroom's output, not the projection. The quarter-turn limit (design doc §8) binds the `rotate` verb, not carries into instances an author turned. A link whose instances are not proved copies refuses and names it (entity-edits policy, `build_pipeline.md` §Edit verbs); `rename-texture`, which carries nothing, renames in place in every instance without proof (owner, 2026-12-13).
- **The Valve rotation field is written as TrenchBroom writes it,** under every edit here: TrenchBroom recomputes it on a move, so an edit that rewrites it matches the next editor save (design doc §10).
- **Layer placement.** TrenchBroom vocabulary, inside the tool crate. No compiler, PRL or FGD change. The project-defaults reader is the tool's; the engine and compiler never read it.
- **Docs.** `docs/map-agent-guide.md` and `--help` gain the verbs, the `kind:face` form for texture swaps, `--dry-run` before a retexture, and checking alignment with `show`. The guide's lines that a new face takes TrenchBroom's default alignment and that no map command needs a project are rewritten for the new-face rule and the manifest read (owner, 2026-12-13). Promotion amends `build_pipeline.md` §The project marker, which names only the walk from the working directory.
- **Non-goals.**
  - `rotate`, `mirror`, `clone`, and geometry verbs inside turned instances: `E26--map-cli-rigid-transforms`.
  - A per-run scale flag on the create verbs: `face set` follows in a second run, and a second source of the value is what the owner rejected.
  - Reading TrenchBroom's per-user games folder, for defaults or for `tags` and material excludes: its contents differ per machine. `render` and `diff` keep the embedded SDK config.
  - Setting a face's axes directly, `face align` named offsets, world-aligned modes beyond `reset`, and texture-lock toggles: no consumer yet, and every edit here locks.
  - `rename-texture` renaming texture files, scripts or PRL data: it edits maps only.
  - The `[trenchbroom.face_defaults]` schema, its reader and its refusals, and the command that writes the value into TrenchBroom's game config: the roadmap's TrenchBroom install brief, which lands first.
  - Surface flags and content flags: the Postretro config declares none.
  - Per-texture scale as project rule data (design doc §4.5 `[[map.check.texture_scale]]`): the map's own faces carry per-texture art direction, and a future `check` reads them. Promotion amends the design doc.

### Agent surface
Normative for verb names, argument order and field names. `// Proposed design`.

```sh
postretro map retexture maps/e1m1.map kind:face 'texture:stone/kit_a_*' --all stone/kit_b_wall
postretro map rename-texture stone/kit_a_wall stone/kit_b_wall maps/ prefabs/
postretro map face set maps/e1m1.map 'brush[0,0,16..512,16,192]:+y' scale=2,2 offset+=16,0
postretro map face copy maps/e1m1.map 'brush[0,-128,-16..128,0,0]:+z' 'brush[0,0,0..128,128,48]:(0,-0.6,0.8)'
postretro map face align maps/e1m1.map 'group#212' fit 2,1
postretro map show maps/e1m1.map 'brush[0,0,16..512,16,192]:+y'
```

## Acceptance

### Automated
**Face verbs**
- [ ] `retexture` on a brush changes the texture name on each of its faces and no other byte of the face lines; alignment fields keep their text. The report counts faces changed per old name.
- [ ] `retexture` of `kind:face 'texture:a/*'` changes only faces named `a/*`; of `'texture:a/*'` it changes every face of each matching brush, and the report counts them by old name.
- [ ] `retexture` of `in:hall` changes its members' faces and leaves the `map_region` brush's faces; of `region:hall` it refuses and names `in:hall`.
- [ ] `retexture` to a name the texture rule does not find warns with close matches and writes it.
- [ ] `rename-texture` over a directory of three maps renames every match, `STONE/Kit_A_Wall` included, writes the new name as typed, and reports per file in one `--json` object (research RT-3).
- [ ] `rename-texture` with one map holding the name inside a locked region writes nothing anywhere and names that map; with `--force-lock` it writes and flags that file.
- [ ] `rename-texture` over three maps, the second read-only: nothing is written anywhere and the refusal names that map (research RT-1).
- [ ] `rename-texture` given a map's folder and a symlink to that map writes it once and reports it once (research RT-2).
- [ ] `rename-texture` over three maps whose second folder cannot be written writes the first, reports which maps were written, and exits 1 (research RT-6).
- [ ] `rename-texture` over three maps, the third read-only with no match, renames the first two, reports the third unchanged, and exits 0 (research RT-4).
- [ ] `rename-texture` over a map with a lost earlier write warns naming that map, and records a write for each map it wrote and no other (research RT-5).
- [ ] `rename-texture` to a name the texture rule does not find warns with close matches, once, and writes it.
- [ ] `rename-texture` matching no face refuses, exit 1, with close matches. Old byte-equal to new, or `--resolve`, is a bad argument, exit 2. Old and new differing only in case renames.
- [ ] `face set scale=2,2` and `offset+=16,0` change only those fields. `rotation+=90` on a Valve face turns its axes a quarter about the normal and the projected texture turns with it; on a Standard face only the field changes. `face set` on a brush sets every face of it.
- [ ] TrenchBroom v2026.2's `testCopyUVCoordSystem` (`tst_BrushFace.cpp`), ported, passes for both wrap styles. `face copy` from a floor face onto a sloped Valve face keeps the texture coordinate at TrenchBroom's anchor point, the target's centre projected onto their shared edge, and with `--wrap rotation` at every point of that edge; onto a Standard face it writes the source's fields; a source selecting no face or more than one refuses, exit 1 (owner, 2026-12-13). `fit 2,1` on a 256-wide face of a 64-texel texture sets scale so two repeats span it; on a missing texture, or a found PNG whose size cannot be read, it refuses (research FT-1).
- [ ] A face edit inside a locked region refuses; with `--force-lock` it lands and is flagged.
- [ ] `face set offset+=16,0` on a selection holding a brush entity and its brushes shifts each face by 16 once, and `retexture`'s report counts each face once (research SL-1).
- [ ] `face set rotation=0` on a Valve face whose axes are turned but whose field reads 0 changes no byte; `rotation=90` there gives what `rotation+=90` gives (research FS-2).
- [ ] `face align fit` with no counts gives one repeat on each axis.
- [ ] `face set scale=0,2`, `scale*=0` and `face align fit 0,1` are bad arguments, exit 2; `show` on a face held at scale 0 reports it as scale 1 (research FS-1).
- [ ] `show` on a 256-wide face of a 64-texel texture at scale `2 2` reports 0.5 texels per unit and 2 repeats on that axis; on a texture not found it says so.
- [ ] `show` on a face whose PNG is found but cannot be read says so and prints no texel numbers; a linked carry of that face warns, naming the file (research FT-2).

**Default alignment**
- [ ] A map whose `stone/a` faces are mostly `2 2`: `brush box --texture stone/a` writes `2 2` and reports the map rule with its face count. A texture the map does not hold takes the project's default scale and reports the project file.
- [ ] A texture held at `2 2` and `1 1` equally takes the project's default scale.
- [ ] A map whose `STONE/A` faces are `2.0 2.0`: `brush box --texture stone/a` writes `2 2` and counts them (research DA-2).
- [ ] `face align reset` over every `stone/a` face, mostly `2 2` and some `1 1`, gives every one `2 2`; over two at `2 2` and two at `1 1`, in a project whose default scale is `4 4`, it gives every one `4 4` (research DA-1).
- [ ] Project defaults that set offset and rotation: a new Valve face and a new Standard face take the offset, rotation and axes TrenchBroom v2026.2's brush builder gives for the same defaults, from its tests or a map it saved, never the port's own output.
- [ ] A map outside any project, and a project that sets no defaults, write `1 1` and report built-in. A project whose `postretro.toml` the shared reader refuses stops the edit, exit 1, with the reader's message: `[trenchbroom.face_default]`, a misspelled key under `[trenchbroom.face_defaults]`, and `scale = [0, 2]` each refuse by name. `set` on a map in that project refuses the same way; `show` there runs.
- [ ] The same map and command give the same bytes with TrenchBroom's user games folder empty, absent, or holding a config whose defaults differ; a grep gate finds no path under `crates/tool` that names TrenchBroom's per-user games folder.
- [ ] A cut verb's exposed face takes the same rule, by its chosen texture.
- [ ] A project setting only offset `16,0`, and a map holding `stone/a` at `2 2`: `brush box --texture stone/a` writes scale `2 2`, offset `16 0`, rotation 0, and the report, in text and `--json`, names map, project and built-in for those fields (research DA-3).
- [ ] A linked carry of a face whose texture is not found warns, naming the texture, and wraps its offset by 1; `move` of such a face warns the same way and writes the bytes shipped `move` writes.

**Texture lock**
- [ ] Projection invariant, Valve 220: for every vertex of a brush carried by a quarter turn, a half turn, and a mirror in each axis, plus a translation, the texture coordinate after equals the one before, modulo texture size, within the precision the face line is written at.
- [ ] Standard: TrenchBroom v2026.2's paraxial lock tests (`tst_BrushFace.cpp` `testAlignmentLock_Paraxial`), ported, pass: each vertex of a cube face keeps its texture coordinate under translation, 90° and 180° turns, and single-axis 30° and 45° turns. A quarter turn and a half turn about the vertical, and a mirror in each axis, give the fields TrenchBroom wrote for the same motion in a map it saved (owner, 2026-12-13).
- [ ] `face set rotation`, `face align reset`, `face copy` and a linked carry, on a Valve face, write the rotation field TrenchBroom v2026.2 writes for the same operation: `testValveRotation`'s for `face set rotation`, and a map TrenchBroom saved for the rest. `face copy`, by projection and with `--wrap rotation`, writes the face line TrenchBroom saved after the same Alt-click and Alt-Shift-click (owner, 2026-12-13).
- [ ] Pure translation through the new rule writes shipped `move`'s bytes on every `content/dev/maps` brush, except Standard offsets where shipped `move` departed from TrenchBroom v2026.2 (`vm::correct`, the `f32` scale, `rotateAxes`), which take TrenchBroom's bytes; the regression digest is recorded from the new rule (regression guard: one rule replaced two; owner, 2026-12-13).
- [ ] Fixtures ported from TrenchBroom v2026.2's own UV coordinate-system tests give TrenchBroom's numbers.

**Linked groups**
- [ ] In a three-instance link, one instance a quarter turn and one mirrored: `face set`, `face align` and `retexture` in one instance land in all three. Every vertex of each copy's face has the texture coordinate of the matching vertex of the edited face, modulo texture size, within the precision the face line is written at. The instances still prove copies.
- [ ] `offset+=16,0` selecting one face in two instances of a link shifts it by 16 once, in every instance (research LK-1).
- [ ] A copy that draws its texture differently, before a `face set`, from the source's face carried into its frame takes the whole carried face and is flagged. One that draws the same, its Valve 220 rotation field or a whole-texture offset aside, takes it unflagged (research LK-2; owner, 2026-12-21).
- [ ] `rename-texture` over a turned linked instance changes only texture names in every instance (research LK-3); over a link whose instances are not proved copies it renames in every instance and refuses nothing (research LK-7).
- [ ] In a link with one instance turned 30° about the vertical: a Valve face edit lands in it with the projection invariant holding (research VX-1); a Standard face edit lands with the fields TrenchBroom v2026.2 writes for that carry, read from a map TrenchBroom saved.
- [ ] A face edit in a link whose instances are not proved copies refuses and names the link.
- [ ] A `face set` in an unlocked instance whose linked copy lies in a locked region refuses and names that region; with `--force-lock` it lands in every instance and flags the copy (research LK-4).
- [ ] `retexture --dry-run` of one face in a three-instance link counts three faces under its old name (research LK-5).
- [ ] `retexture` in one instance of a TrenchBroom-saved link with a quarter-turned and a mirrored copy changes only the texture name on each copy's face line (research LK-6).
- [ ] A geometry verb in a turned instance still refuses and names the link.

**Surface**
- [ ] Every new command in `docs/map-agent-guide.md` runs from a bundle and passes its test; `--help` lists each verb.
- [ ] The guide's texture-swap example selects with `kind:face 'texture:…'`, and its test asserts only faces of the old name change.
- [ ] Grep gate: no file under the compiler, level-format or engine crates calls the face-defaults reader, and the diff touches no FGD.

### Manual
- [ ] Owner, TrenchBroom 2026.2: after `face set`, `face copy` and `retexture` in a turned and a mirrored linked instance, the map opens with no unlink notice, the textures look as the tool reported, and a save changes no face line.
- [ ] Owner: in a project whose `postretro.toml` sets scale 2, with TrenchBroom set up by the install command, a new brush made in TrenchBroom and one made by `brush box`, with a texture the map does not yet hold, read the same alignment.

## Path
- Seams: `exact::write::new_surface` (the `1 1` literal; takes the resolved default instead); `edit::translate::{translate_face, locked_surface, lock_rotation}` (translation lock to fold into the general rule); `verbs::edit::linked::{prove, Rigid}` and `merge::linked::Motion` (instance motions, already rotation and mirror aware); `edit::facing::turned` (precedent for porting a TrenchBroom rule with a pinned source); `query::diff::textures::TextureSizes` (texture sizes for wrap, `fit` and `show`); `verbs::walk` (directory walk, deduplicates within one root only); `crate::manifest` (the shared `[trenchbroom.face_defaults]` reader the TrenchBroom install brief adds); `crate::project` and the walk from a map to its project that `refs` already makes (`refs_scans_the_maps_project_not_the_working_directorys`).
- Shape: a UV module holding TrenchBroom's two coordinate systems, with one `transform(face, motion, size)` entry that translation, linked copies and later rotate share.
- Rival: the texture-lock port moves to `E26--map-cli-rigid-transforms`; `retexture` and `rename-texture` change only a name and reach turned instances with no transform, while `face set` and `face align` refuse in turned instances until then. Roughly even. This brief keeps the port because turned copies are most kit prefab placements and the next stride needs it anyway.
- Order so the name verbs never wait on the transform: `retexture` and `rename-texture` first; then the transform's first slice; then `face set`, `face align` and `show`. A stop on the `computeRotationAngle` question then halts only the alignment verbs.
- Transform's first slice: port it with its TrenchBroom tests, then run the pure-translation regression row over `content/dev/maps`. A byte difference there falsifies "one rule" before an alignment verb exists.
- Face correspondence across instances: `Motion::face_order` (private, reached through `match_instances`) pairs faces by moved plane and equal texture name, so take correspondence from the map as read, before any retexture.
- `save` tests read-only and changed-on-disk at write time; `rename-texture` must run both tests for every file before its first write (research RT-1). This multi-file plan-then-save (design doc §6.4) is a seam `update-prefabs` will reuse; build it as one, not inside the verb.

## Open questions
- TrenchBroom's `computeRotationAngle` for a pure translation: design doc §10 observed `0` become `270`; a read of current master suggests a delta near 0 — **delegated**: pin it from v2026.2 source and the shipped `move`; if shipped `move` is wrong, stop for the owner.
