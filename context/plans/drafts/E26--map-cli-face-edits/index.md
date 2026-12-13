# E26--map-cli-face-edits

Brief · resumable · Epic 26 · reads: `context/lib/build_pipeline.md` §Map editing, §Read surface, §Edit verbs · `context/research/map-editor-cli.md` §4.2, §6.5, §10 · read at 2aed80523

**Sequence:** sixth stride of Epic 26, after Brush geometry. `E26--map-cli-rigid-transforms` follows and builds on this brief's texture-lock transform.

## Problem
A game team trialled `postretro map` 0.3.0 on its levels (2026-12) and kept its large maps generated for two face-level reasons. No verb writes a face: `set` refuses a face with "keys belong to entities", and nothing changes a face's texture, offset, scale or rotation, so texture-swap rounds and kit stone swaps still run through a generator. Every face a geometry verb creates takes scale `1 1`, a literal in the face writer, while that team's maps use `2 2` and its TrenchBroom game config makes new faces `2 2` in the editor. Both are capability gaps, not defects in shipped behaviour. When done, an agent retextures and realigns faces, and renames a texture across a map tree. A new face takes the scale the map already uses for its texture, else the defaults of the game config TrenchBroom loads for the map. Face edits inside linked groups reach every instance, turned and mirrored ones included, as TrenchBroom's sync leaves them.

## Decisions
- **Verbs.** `retexture`, `rename-texture`, `face set`, `face align`. Each is an edit verb under `build_pipeline.md` §Edit verbs, unchanged: one transaction, `--dry-run`, `--json`, `--resolve`, `--force-lock`, locks, report, lost-write record, exit statuses.
  - `retexture <map> <selection> <texture>` sets the texture name on every selected face. A selected brush, entity, group or region stands for its faces. Alignment fields are kept, as TrenchBroom's replace keeps them.
  - `rename-texture <old> <new> <path>...` renames exact, byte-equal names across `.map` files and directories, recursively. Every file is planned first. Any refusal in any file writes nothing anywhere. Each file then saves atomically on its own; an I/O failure partway reports which files were written.
  - `face set <map> <faces> <field>=<value>...` with fields `offset`, `scale`, `rotation` (and `+=` and `*=` relative ops, as entity `set` has). `rotation` on a Valve 220 face turns its axes about the normal and records the field, as TrenchBroom's rotate does; on a Standard face it sets the field.
  - `face align <map> <faces> reset|plane|fit [u,v]`. `reset`: the face's default alignment (below), axes from the face's normal. `plane`: Valve 220 only, axes in the face's own plane, as TrenchBroom's align-to-face; on a Standard face it refuses and names the format. `fit`: scale so the texture repeats `u,v` times across the face (default `1,1`), sized by `diff`'s texture rule; a texture not found refuses.
  - A new texture name not found by `diff`'s texture rule warns with close matches and is written (geometry verbs' precedent).
- **New-face alignment follows the author's editor** (owner, 2026-12-13). One source of truth: the game config TrenchBroom loads for the map. A map may override it by what it already holds. A new face, from any create or cut verb or `face align reset`, takes:
  - scale: the most common scale among the map's faces with the same texture name, so a map's art direction holds per texture (architecture at `2 2`, metal accents at `1 1`). A texture the map does not yet hold, or a tie, takes the game config's default;
  - offset and rotation: the game config's defaults;
  - where no game config is found: TrenchBroom's built-in defaults, offset 0, rotation 0, scale `1 1`.
  No value is copied into `postretro.toml` or any other file: a second copy of the value drifts (owner).
  The per-texture map rule goes beyond TrenchBroom, which gives a new face its config defaults only: an owner choice, diverging from design doc §3, "the tool models TrenchBroom".
- **Finding the game config.** The map's `// Game: <name>` first line names the game, as TrenchBroom reads it. The tool looks in TrenchBroom's user games folder (the per-platform path `docs/level_design.md` names) for a game config whose `name` matches. `--game-config <path>` overrides the search. A header naming the SDK's game, with no installed match, reads the SDK config embedded in the tool. A header naming any other game with no match warns, naming the game and the folder searched, and uses built-in defaults. The config's `faceattribs.defaults` keys (`offset`, `scale`, `rotation`) are the only fields this brief reads.
- **New-face output now depends on the machine.** A run that writes a new face reports where its defaults came from: the config's path, `embedded` or `built-in`, in the report and under `--json`. A per-machine difference is then visible in the report, not silent.
- **One texture-lock transform for every rigid motion.** A port of TrenchBroom v2026.2's texture-lock rule: `ParallelUvCoordSystem::transform` for Valve 220 and `ParaxialUvCoordSystem::transform` for Standard, under any rotation or mirror plus translation. Offsets wrap by the texture size `diff`'s texture rule finds. Translation lock (`build_pipeline.md` §Edit verbs) becomes the pure-translation case of this one rule.
- **Linked groups.** A face edit inside a linked instance lands in every instance: the edited face in each instance's frame, carried by that instance's motion through the transform above, turned and mirrored instances included. A link whose instances are not proved copies refuses and names it (entity-edits policy, `build_pipeline.md` §Edit verbs).
- **The Valve rotation field is written as TrenchBroom writes it,** under every edit here: TrenchBroom recomputes it on a move, so an edit that rewrites it matches the next editor save (design doc §10).
- **Layer placement.** TrenchBroom vocabulary, inside the tool crate. No compiler, PRL or FGD change. The game config reader is the tool's; the engine and compiler never read it.
- **Docs.** `docs/map-agent-guide.md` and `--help` gain the verbs. `docs/level_design.md` §TrenchBroom setup says a project sets new-face defaults in its game config's `faceattribs.defaults`, and that `postretro map` reads the same file.
- **Non-goals.**
  - `rotate`, `mirror`, `clone`, and geometry verbs inside turned instances: `E26--map-cli-rigid-transforms`.
  - A per-run scale flag on the create verbs: `face set` follows in a second run, and a third source of the value is what the owner rejected.
  - Reading the game config's `tags` and material excludes from the installed config: `render` and `diff` keep the embedded SDK config. The resolver is the seam if a project's own tags ever need it.
  - `face align` world-aligned modes beyond `reset`, and texture-lock toggles: every edit here locks.
  - Surface flags and content flags: the Postretro config declares none.
  - Per-texture scale as project rule data in `postretro.toml` (design doc §4.5 `[[map.check.texture_scale]]`, §9 decision 5): closed by the no-second-copy rule. A future `check` reads the game config and the map, as new faces do. Promotion amends the design doc.

### Agent surface
Normative for verb names, argument order and field names. `// Proposed design`.

```sh
postretro map retexture maps/e1m1.map 'texture:stone/kit_a_*' --all stone/kit_b_wall
postretro map rename-texture stone/kit_a_wall stone/kit_b_wall maps/ prefabs/
postretro map face set maps/e1m1.map 'brush[0,0,16..512,16,192]:+y' scale=2,2 offset+=16,0
postretro map face align maps/e1m1.map 'brush[0,0,0..128,128,48]:(0,-0.6,0.8)' plane
postretro map face align maps/e1m1.map 'group#212/kind:face' --all fit 2,1
```

## Acceptance

### Automated
**Face verbs**
- [ ] `retexture` on a brush changes the texture name on each of its faces and no other byte of the face lines; alignment fields keep their text.
- [ ] `rename-texture` over a directory of three maps renames every exact match, leaves a name differing only in case, and reports per file. With one map holding the name inside a locked region, nothing is written anywhere and the refusal names that map.
- [ ] `rename-texture` over three maps, the second read-only: nothing is written anywhere and the refusal names that map (research RT-1).
- [ ] `rename-texture` given a map's folder and a symlink to that map writes it once and reports it once (research RT-2).
- [ ] `rename-texture` over three maps whose second folder cannot be written writes the first, reports which maps were written, and exits 1.
- [ ] `retexture` to a name the texture rule does not find warns with close matches and writes it.
- [ ] `face set scale=2,2` and `offset+=16,0` change only those fields. `rotation+=90` on a Valve face turns its axes a quarter about the normal and the projected texture turns with it; on a Standard face only the field changes.
- [ ] `face align plane` on an oblique Valve face gives axes in the face's plane; on a Standard face it refuses and names the format. `fit 2,1` on a 256-wide face of a 64-texel texture sets scale so two repeats span it; on a missing texture, or a found PNG whose size cannot be read, it refuses (research FT-1).
- [ ] A face edit inside a locked region refuses; with `--force-lock` it lands and is flagged.

**Default alignment**
- [ ] A map whose `stone/a` faces are mostly `2 2`: `brush box --texture stone/a` writes `2 2`. A texture the map does not hold takes the game config's default scale.
- [ ] A map headed `// Game: X` with `--game-config` pointing at a config whose `faceattribs.defaults.scale` is `[2,2]`: new faces of a new texture take `2 2`.
- [ ] With the games folder pointed at a fixture folder holding a config named `X` whose scale default is `[2,2]`, a `// Game: X` map's new face of a new texture takes `2 2` and reports that config's path.
- [ ] A texture held at `2 2` and `1 1` equally takes the config's default scale.
- [ ] A config whose defaults set offset and rotation: a new Valve face and a new Standard face take the offset, rotation and axes TrenchBroom v2026.2's brush builder gives for that config.
- [ ] `face align reset` over every `stone/a` face, mostly `2 2` and some `1 1`, gives every one `2 2` (research DA-1). The same map with no config found warns, naming `X` and the folder searched, and writes `1 1`.
- [ ] With the games folder pointed at an empty folder, a `// Game: Postretro` map reads the embedded SDK config and does not warn.
- [ ] A cut verb's exposed face takes the same rule, by its chosen texture.
- [ ] Every run that writes a new face reports its defaults' source: a config path, `embedded` or `built-in`, in text and `--json`.

**Texture lock**
- [ ] Projection invariant, Valve 220: for every vertex of a brush carried by a quarter turn, a half turn, and a mirror in each axis, plus a translation, the texture coordinate after equals the one before, modulo texture size, within float32 error.
- [ ] Standard: the same motions give the fields TrenchBroom v2026.2's paraxial coordinate-system tests give.
- [ ] `face set rotation`, `face align reset` and `plane`, and a linked carry, on a Valve face write the rotation field TrenchBroom v2026.2 writes for the same operation, from its own tests.
- [ ] Pure translation through the new rule writes the same bytes as shipped `move` on every `content/dev/maps` brush (regression guard: one rule replaced two).
- [ ] Fixtures ported from TrenchBroom v2026.2's own UV coordinate-system tests give TrenchBroom's numbers.

**Linked groups**
- [ ] In a three-instance link, one instance a quarter turn and one mirrored: `face set`, `face align` and `retexture` in one instance land in all three. Every vertex of each copy's face has the texture coordinate of the matching vertex of the edited face, modulo texture size, within float32 error. The instances still prove copies.
- [ ] `offset+=16,0` selecting one face in two instances of a link shifts it by 16 once, in every instance (research LK-1).
- [ ] A copy whose rotation field differed before a `face set` takes the whole carried face and is flagged in the report (research LK-2).
- [ ] `rename-texture` over a turned linked instance changes only texture names in every instance (research LK-3).
- [ ] A face edit in a link whose instances are not proved copies refuses and names the link.
- [ ] A geometry verb in a turned instance still refuses and names the link.

**Surface**
- [ ] Every new command in `docs/map-agent-guide.md` runs from a bundle and passes its test; `--help` lists each verb.

### Manual
- [ ] Owner, TrenchBroom 2026.2: after `face set`, `face align plane` and `retexture` in a turned and a mirrored linked instance, the map opens with no unlink notice, the textures look as the tool reported, and a save changes no face line.
- [ ] Owner: on a project whose game config sets scale 2, a new brush made in TrenchBroom and one made by `brush box`, with a texture the map does not yet hold, read the same alignment.

## Path
- Seams: `exact::write::new_surface` (the `1 1` literal; takes the resolved default instead); `edit::translate::{translate_face, locked_surface, lock_rotation}` (translation lock to fold into the general rule); `verbs::edit::linked::{prove, Rigid}` and `merge::linked::Motion` (instance motions, already rotation and mirror aware); `edit::facing::turned` (precedent for porting a TrenchBroom rule with a pinned source); `game_config::GameConfig` (embedded parse, to grow a resolver); `query::diff::textures::TextureSizes` (texture sizes for wrap and `fit`).
- Shape: a UV module holding TrenchBroom's two coordinate systems, with one `transform(face, motion, size)` entry that translation, linked copies and later rotate share.
- Rival: the texture-lock port moves to `E26--map-cli-rigid-transforms`; `retexture` and `rename-texture` change only a name and reach turned instances with no transform, while `face set` and `face align` refuse in turned instances until then. Roughly even. This brief keeps the port because turned copies are most kit prefab placements and the next stride needs it anyway.
- Order so the name verbs never wait on the transform: `retexture` and `rename-texture` first, with default alignment; then the transform's first slice; then `face set` and `face align`. A stop on the third open question then halts only the alignment verbs.
- Transform's first slice: port it with its TrenchBroom tests, then run the pure-translation regression row over `content/dev/maps`. A byte difference there falsifies "one rule" before an alignment verb exists.
- Face correspondence across instances: `Motion::face_order` (private, reached through `match_instances`) pairs faces by moved plane and equal texture name, so take correspondence from the map as read, before any retexture.

## Open questions
- Which config version introduced `faceattribs.defaults`, and the exact key spellings in v2026.2's `ParseGameConfig.cpp` — **delegated**: read the source, record it in the plan of record.
- TrenchBroom's per-platform user games folder, and whether it also searches its bundled games — **delegated**: follow `docs/level_design.md` and TrenchBroom's source; record it.
- TrenchBroom's `computeRotationAngle` for a pure translation: design doc §10 observed `0` become `270`; a read of current master suggests a delta near 0 — **delegated**: pin it from v2026.2 source and the shipped `move`; if shipped `move` is wrong, stop for the owner.
