# voxel-models — research

Derivation behind `index.md`. Counts are from a port of the owner's prototype and from simulations, not GPU timings.

## 1. Source facts

| Fact | Where |
|---|---|
| A glTF clip drives joints. With no skin, no clip moves the model | `LoadedModel::skinned`; `resource_management.md` §7 |
| An entity with no animation block draws at rest | `resolve_sample`, `MeshComponent::stateless` |
| Looping states take a phase per entity | `instance_phase`, `current_state_phase` |
| The game side reads a model's clips as names and durations, and its bounds | `ModelClipEntry` |
| One draw group per model, over the instance buffer | `ModelDrawGroup`, `plan_instance_group` |
| Draw sites that walk a model's ranges | `mesh_pass/record.rs`, `mesh_depth.rs` (`record_skinned_depth`, one draw per caster), `mesh_ghost.rs` (`record_ghost_spans`) |
| Models take highlights from promoted static lights alone | `rendering_pipeline.md` §9, Specular |
| The model fragment shader always runs the light path | `skinned_mesh.wgsl` `skinned_shade` |
| Lit cost on a model: 0.74 ms for a close character at 720p, GTX 1660 Super, of which the probe walk is 0.56 | `rendering_pipeline.md` §9, Cost |
| A model glow source is one peak per model, from its textures | `model_glow_source` |
| Payload copy uses a deny list with no `.vox` or `.png`; `.ts` is already on it | `dist/payload.rs` `should_exclude` |
| `prl-build` resolves every `prop_mesh` model as glTF and warns on failure | `prop_mesh_model_handles`, `bake_model_textures_with` |
| `run` starts one helper, the engine; `bake-model-textures` cooks in process | `run.rs` `RUN_HELPERS`, `model_textures.rs` |
| Skies are defined in script and evaluated alone by the build | `scripting.md` §2; `sky_document.rs`, `mod_skies`, `crates/sky` |
| A name comes from the `const`, for a literal argument or by argument count | `binding_name_sugar.rs` |
| Every pickup touch grants a weapon | `TouchEffect::Acquire` |
| Bake code takes transcendentals from `bake_math` | `development_guide.md` §3.7 |

Surface Depth is a per-pixel march on flat triangles (`resource_management.md` §4.6). It changes no silhouette, so it cannot stand in for a voxel model.

## 2. Technique

The prototype's flame, 20 s at 12 frames a second, 240 frames. Per frame: 98 to 147 voxels, mean 126; 188 to 240 exposed faces, mean 219. About a tenth of the voxels appear or vanish each frame. Thirty flames are about 13,000 triangles; the dev `mutant` is 11,271.

| Technique | Cost for the prototype's flame | Verdict |
|---|---|---|
| **Packed faces, corners built in the vertex shader** | 0.42 MB at 8 bytes a face; about 440 triangles | Chosen |
| An ordinary mesh per frame | 7.99 MB at 32 bytes a vertex; same triangles | Strongest rival: no new shader. Loses on memory, and stores vertex positions |
| One glTF joint per frame, scaled 0 or 1 in steps | No engine work; every copy submits all 240 frames, about 105,000 triangles | Rejected on cost; it also collapses unused faces, against `ip-check.md` rule 1 |
| An instanced cube per voxel | Fewest records, about 30,000 against 52,584 faces; hidden faces drawn; draw ranges per copy | Loses on faces drawn |
| Grid march in the pixel shader | 0.16 MB; 5 to 7 grid reads per box pixel, 61 to 65% of which hit nothing; must write depth | First alternative for a very dense object. Needs its own IP check |
| Ray-box splats | One quad per voxel; must write depth | Pays off in huge scenes of tiny voxels |
| Slice planes | 7 to 10 samples per pixel; shows gaps at some angles | Rejected on look |

Seams between cubes keep every voxel's hidden faces in view: 181,380 faces in the loop against 52,584, about 3.5 times.

The flame's 8 MB as ordinary meshes is small against the 2 GiB budget. The ratio matters for dense clips: a solid 256-cell cube is 3 MB a frame packed and about 60 MB as ordinary meshes. Packed faces cost a second geometry path in every pass that draws models.

Each combination of model and frame on screen is one draw per view; shadow maps draw each caster. Sixteen shared start points cap a looping clip near sixteen. States entered at arbitrary moments can reach the clip's frame count.

## 3. Functions, and the flame as content

The owner's prototype (`voxel-fire-v2.jsx`, beside this file) evaluates this per cell per rendered frame. `x`, `z` are cells from the centre, `y` cells from the base, `h = y / (height − 1)`, `d = length(x, z)`, `t` seconds. The dev mod's `voxels/flame.ts` carries it as a `cell` function, and the compiler calls that at the clip's frame times.

- **Envelope.** `R = radius × (1 − h)^(1 / taper)`. A cell is empty past `R`; where `R < 0.3`, past 0.8.
- **Radial share.** `q = min(d / R, 1)`, 0 where `R` is under 0.01.
- **Lean.** Angle `2π × turnsPerSecond × t`, offset `cells × (cos, sin) × h²`, added to the noise position.
- **Noise position.** `(x × 0.5 + lean.x, y × 0.4 − rise × t, z × 0.5 + lean.z) × frequency`.
- **Density.** `1 − 0.7q − 0.3h + strength × fbm(position)`, three octaves, each `value noise − 0.5`, halving amplitude and doubling frequency from 0.5 and 1.
- **Flicker.** `0.25 × value noise(2x + flicker × t, 1.5y + 0.7 × flicker × t, 2z)`.
- **Billow.** `s = sin(2π × perSecond × t)`; offset `sign(s) × |s|^sharpness × depth × (0.3 + 0.7h)`.
- **Filled** where `density + flicker ≥ cutoff + billow`.
- **Ramp.** `h + (1 − view) × viewShift`, clamped to 0..1, read linearly through `colors`.
- **View.** `0.75 × |r · v| + 0.25 × (1 − q)`, with `r` the cell's horizontal direction from the axis (view term 1 on the axis) and `v` the horizontal eye direction.
- **Brightness.** Colour × `0.7 + 1.5 × (density − cutoff)`.
- **Colour space.** The prototype hands its ramp to the renderer as linear values and tone-maps with ACES. Script colours are linear too, so its numbers carry over; the engine's tone map differs, so the look is still tuned by eye. Past its fourth colour the prototype darkens toward `tip × (0.3, 0.2, 0)`.

The prototype's values:

| Value | Prototype |
|---|---|
| Grid | 7 × 14 × 7 cells |
| `radius`, `taper`, `cutoff` | 2.8 cells, 1.6, 0.38 |
| Noise `frequency`, `strength`, `rise`, `flicker` | 1.8, 0.6, 3, 4 |
| Billow `perSecond`, `depth`, `sharpness` | 0.7, 0.18, 1.5 |
| Lean `turnsPerSecond`, `cells` | 0.15, 0.8 |
| `viewShift` | 0.25 |
| `colors` | `colors.fire` in the script example, core to tip, at ramp 0, 0.15, 0.45 and 0.75 |

The 20 s loop at 12 frames a second is this brief's choice, and so is a glow of 2 before *Brightness*.

Its lattice hash, smoothed with `t² (3 − 2t)` on each axis:
```js
let h = (x * 374761393 + y * 668265263 + z * 1274126177) | 0;
h = ((h ^ (h >> 13)) * 1103515245) | 0;
return (h & 0x7fffffff) / 0x7fffffff;
```

In TypeScript the prototype's own hash runs unchanged, so a port matches it cell for cell once both use the repeating noise below. A Luau port needs its own hash.

**Ramp as two colours.** The prototype moves a voxel along the ramp by at most `viewShift`. Its `color` is the ramp at `h + 0.25 × q × viewShift`, and its `edge` the ramp 0.75 × `viewShift` further on. Between them the engine blends in a straight line, by the surface rule below, where the prototype follows the ramp's bends and measures from the flame's axis: small differences, judged by eye. Brightness goes into `emissive`, since it passes 1.

**Time.** All 240 frames take about 0.6 s in a release QuickJS, on a cloud machine: 30,230 filled cells of 164,640 asked, in about 3,400 shades at 8 bits a channel.

**Closing the loop.** 20 s holds 14 billows and 3 lean turns, so both close. The noise does not: `rise` and `flicker` move through an endless field. Making the lattice repeat along the direction of travel, with the distance covered in one loop a whole number of repeats at every octave, closes it without changing its character. The function's author does this, and the bake's report shows whether it worked.

**Flashing.** Seen from the front, the flame's brightness swings by more than 10% about 1.35 times a second, some 0.7 flashes a second against a limit of three. Each frame's total, measured roughly, makes at most two transitions in any one second against the six allowed. The acceptance row runs the real limiter. The limiter's rate cap still eases some steps: none at 30 Hz, 0.5% of display frames at 60 and 4.5% at 240, each caught up within about 25 ms.

**The `edge` rule.** For each voxel, add the offsets to the empty cells within about two cells. The sum's direction `n` is the surface direction, and its length over that of a flat face, at most 1, is the strength `s`. With `v` the direction from the voxel to the eye, the share of `edge` is `s × (1 − max(n · v, 0))`. A sheet one cell thick sums to nothing and keeps its `color`.

| Rule | An orb | The flame | A key |
|---|---|---|---|
| **Which way the surface faces** | A round rim | Close to the prototype | A rim along its outline |
| The prototype's: distance from a vertical centre line | A bright vertical stripe | The prototype | Shaded by distance from the middle of the model |
| Distance from the part's centre | A faint rim | Close to the prototype | Shaded by distance from the middle of the model |

Compared in mock-ups, not in the engine. A record holds a cell in 24 bits, a face direction in 3 and a material in 16. That leaves 21 of 64 for the surface: 16 for its direction and 5 for its strength.

**Cost of `cell` past the flame.** A glitch over drawn art takes 0.9 s in a release QuickJS for 32³ cells and 24 frames, and 2.4 s for 48³, on a cloud machine. Thirty of the first kind take near half a minute one after another, which is why models compile in parallel and one can be baked alone.

## 4. Surface rivals

**A. Script, listed in one module (chosen by the owner for shared colours).** In `index.md`. An earlier draft proposed a text file per model, holding that the command line would have to run a mod's whole script to find its models. Skies already answer that: the build runs one listed module, alone. The cost is one extra line per model in `voxels.ts`, and a helper binary for `run`.

**B. A text file per model.**
```toml
# models/wall_torch/wall_torch.voxel.toml
palette = "../../palette.toml"
[clips.burn]
parts = [{ vox = "bracket.vox" }, { flame = "fire", at = [1, 6, 1] }]
```
Needs no script to compile. A palette file would share colours between voxel models, but not with lights, particles, skies or the interface, which are script. Variants need a second mechanism.

**C. File names alone.** `torch_burn_12fps.vox`. No place for materials, parts or a flame.

**D. Voxels typed as text.** Exact for an agent, but unreadable past a few cells deep. A PNG of slices carries the same information and opens in any image editor.

Smaller choices inside A:

| Choice | Proposed | Rival |
|---|---|---|
| How art meets shared colours | A map from painted colour to material, one rule for `.vox` and PNG | `_e`, `_s` sibling images as textures use: exact per pixel, but silent for `.vox` and not shareable |
| A material | A plain object | `defineVoxelMaterial`: a name nothing would look up |
| Key colour | `"#rrggbb"`, read straight from an image editor | A palette index: PNG has none that survives every editor |
| Value colour | Linear RGB, as every other script colour | Hex: a second convention for one token file |
| Where the compiled file lives | `voxels/<name>.voxel`, a path a map can write | Under `baked/`, addressed by content: a map prop could not name it |
| An effect on drawn art | `cell` beside the art, reading it through `art` | A list of named effects, `glitch` or `dissolve`: each is one look the engine owns. Painting each frame: works today, by hand |
| A part | Plain data: `{ vox: "a.vox" }` | Builder functions, `vox("a.vox")`: each name becomes a global in every TypeScript mod script, so a model named `flame` stops its script loading |
| A flame | A `cell` function in the mod | An engine part with some fifteen options: one effect, tuned by the engine's names. A mod wanting a pulse or a hologram waits for the engine |
| What a script passes | The model | The path: a typo surfaces at level load |

## 5. MagicaVoxel files

From the published format text and `ogt_vox.h`. No real animated export has been opened, which is why a manual row asks for one.

- Up to 256 cells an axis per model, z up. Cell `(x, y, z)` maps to engine `(x, z, −y)`, a rotation, so the file's front (−y) meets a model's front (+z).
- Animation is per node: a transform's `_f` picks its moment, with a position `_t` and one of the grid rotations `_r`; a shape lists its models by `_f`. Held until the next entry.
- No clip names or frame rate, so the script supplies both.
- Glow is per palette entry (`MATL`, type `_emit`, with strength and flux). Glass and other see-through types compile as solid and warn.
- Hidden layers and nodes are left out.

## 6. Lifetime and bounds

| Stage | Large data | Bound |
|---|---|---|
| Compile | Source images, dense cells of one frame, packed faces of all | One dense frame at a time; faces up to the file limit |
| Load | File bytes, then the upload | File limit, checked against the header before allocation |
| Resident | Packed faces and small tables, one copy per distinct model | Shared model cache, priced in the memory ledger |
| Frame | Instances and groups | Existing instance budget; no steady-state allocation |

A dense 256-cell cube shows 393,216 faces, 3 MB at 8 bytes.

## 7. Orderings

| Id | Scenario | Ordering | Expected |
|---|---|---|---|
| V1 | A clip or a state changes to a brighter frame | The limiter judges before meshes are collected (`scene_presentation`) | It judges the frame each copy draws, on the display frame that draws it. No bright frame takes a dark frame's result |
| V2 | A hot reload commits a new `render.pixelsPerMeter` | During a level, or between a load's start and its commit | The running level keeps its size. A load uses one value for drawing, bounds and points |
| V3 | The next level keeps a model at the new size | The model is found in the shared cache, with the bounds of its first load | Drawing, bounds and points take the new size |
| V4 | The SDK's compiler changes; the mod's script and art do not | Stale check, then load | The file is rebuilt before the engine or a payload reads it |
| V5 | A model or the module fails, then `bake-voxels`, `run` or `dist` runs again with nothing edited | The failed bake, then the stale check | The failure is reported again. `bake-voxels` exits with an error, `run` launches and `dist` stops, as the first time |
| V6 | A rename that changes only letter case, on a disk that ignores case | One bake writes the new file and deletes the old name, or a single-model bake writes and a later bake deletes | The new file stays |
| V7 | A shared constant changes, one model is baked by name, then `run` or `dist` | The single bake, then the stale check | Every other model the edit reaches is recompiled, and a model it dropped loses its file |
| V8 | An edit, a bake killed partway, then the edit is undone | The kill falls between writing a model's file and recording it as fresh | The next `run` or `dist` recompiles that model |
| V9 | Art or a script is saved while a bake runs | The save falls between the compiler's read and its record of what it read | The next bake recompiles the models it reaches |
