# voxel-models

Brief · resumable · reads: `context/lib/rendering_pipeline.md` §7.4, §7.8 (Photosensitivity limiter, Model glow), §9 · `context/lib/resource_management.md` §4.5, §7, §8.2 · `context/lib/build_pipeline.md` §Baked texture mips, §Distribution packaging · `context/lib/development_guide.md` §1.4, §3.7 · `context/lib/testing_guide.md` §Resource bounds · read at eabf451a

**Sequence:** independent of `ready/E16--particle-effects`; whichever lands second makes an omitted voxel size follow the mod's sprite pixel size. Pickup behaviour is the next brief. `research.md` holds derivation, rivals and the flame recipe; `ip-check.md` holds patent rules that bind every builder.

## Problem
Requested capability (owner, 2026-12-26): game worlds that look pixelated like the 90s, with pixels that come to life in ways they couldn't then. Small objects traditionally drawn as sprites have no depth: a flipbook torch turns to face the player from every angle, and a health kit is a flat card. A glTF can show depth, but its clips move joints. Making blocks appear, vanish and change colour in place would take a joint per frame, and draw every frame's blocks at once. When this is done, a modder names a voxel model wherever a model path goes today. Its voxels stay in their grid, and its clips are whole frames of voxels. A wall torch burns with the right perspective from above and below, and an ammo box is pixel art with sides. A modder makes one from a MagicaVoxel file, from PNGs, or from a few numbers that describe a flame.

## Decisions
Placement: the grid, drawing, lighting, limiter and compiler are engine mechanism. Every shape, colour and clip is mod content. Work that can be done offline is.

**What a voxel model is**
- **It is a model.** A `.voxel` path works in every field that takes a drawn model: a mesh, a map prop, an attachment, a weapon in view, a projectile body. It draws in every pass a model draws in, ghosts and the water mirror included.
- **It has no skeleton**, so no hit zones, pose masks or clip library. Fields that need one treat it as they treat a rigid glTF without them.
- **A clip is a run of whole frames.** `mesh.animations` picks clips by name, with `loop`, playback rate and `glow` as for a glTF. Voxels never move between cells, and a change of clip is a hard cut: `crossfadeMs` does nothing.
- **A voxel model with no declared animations loops its default clip.** This diverges from a glTF, which stands at rest: a placed torch should burn with no script.
- **Looping copies start at spread-out points in the loop**, so a row of torches does not burn in step.
- **The whole object still moves smoothly.** Only its voxels are held to the grid.

**Colour and light**
- **Three rules of the library widen for voxel models**, and change with this work. A flame is grown from noise and a `.vox` carries its own palette, where `resource_management.md` §9 wants authored PNGs: the noise runs in the compiler, never in a shader. Materials come from recipe rows, where its §7 allows sibling files alone: a `.vox` has no image to stand beside. Unlit voxels and the flame ramp join the closed inventory of `rendering_pipeline.md` §13, for voxel models only.
- **Voxels are solid.** None blends, so none needs a sort.
- **A voxel is lit or unlit.** A lit one takes the scene's light through the model material's closed vocabulary: colour, glow and an optional highlight. Highlights keep the model rule, so only promoted static lights draw them. An unlit one draws its own colour times its glow strength and skips lighting.
- **Unlit voxels cast no shadow.** A torch's light sits inside its flame, which would otherwise shadow it.
- **A flame's colour leans on the viewing angle.** Height sets a voxel's place in the colour ramp; facing away from the viewer cools it. This fakes a hot core seen through the flame, as the owner's prototype does, and here it holds from every angle, straight above included. The effect assumes an upright flame, so only a `flame` part has it.
- **Every glowing clip passes the flash limiter.** The compiler records how much each frame glows, and the model-glow limiter judges that times the instance's `glow`. This follows `E23--accessibility` I2, and is narrower than the sprite exemption in `ready/E16--particle-effects`. Accepted limit: it judges a frame's total, so glow that moves within the grid at one total is not seen. Nor are lit voxels that swap light and dark colours: `drafts/E23--photosensitivity-source-floor` takes them with sprite animation, and the compiler warns on a clip that would break the limit in white light.

**Making one**
- **A text recipe names the sources, and `postretro` compiles it to one binary file** beside it. `x.voxel.toml` makes `x.voxel`. The recipe holds what no source carries: clip names, frame rate, voxel size and materials. The compiled file is a build product, ignored by git, as a `.prl` is.
- **The engine opens only the compiled file.** A missing one draws nothing and warns with the command that makes it.
- **`postretro bake-voxels` compiles one recipe or the whole project; `run` and `dist` compile what is stale first.** So an edited recipe shows on the next launch. An unchanged source compiles to the same bytes on every OS.
- **`dist` ships the compiled file and leaves out the recipe and every file only recipes use.**
- **A clip is built from parts laid in one grid**, later parts covering earlier ones: a still bracket and a moving flame are one model.
- **Four kinds of part:** `vox`, `extrude`, `slices` and `flame`. MagicaVoxel is the format artists already have. PNGs are what an agent without an editor can write.
- **A flame is grown from noise by the compiler**, never in the game, and its loop closes. It is always unlit. The owner's prototype supplies the defaults and the look.
- **`extrude` gives a sprite the thickness its author states.** Depth is never guessed from colour.
- **A bad recipe fails its compile** and leaves the last compiled file in place; the message names the file and key. Other recipes still compile.

**Drawing**
- **Packed faces.** Each frame stores only its exposed faces, a few bytes each, and the vertex shader builds the corners. It is the smallest in memory of the techniques that cost no per-pixel search (`research.md` §2).
- **Copies showing one frame draw together**, so the draw count follows distinct frames shown, not copies.
- **The rules in `ip-check.md` bind** (owner).

**Not doing**
- Pickup behaviour: health, ammo and powerup effects, removal, respawn, spin and bob. `TouchEffect` grants weapons alone today, so it is its own brief.
- Embers, and a light that follows the frames: a particle layer and an ordinary animated light stand beside the flame.
- Voxel characters, collision from voxels, voxels broken or changed in play.
- See-through voxels: they need a sort.
- 3D chips (`roadmap.md` Epic 16): thrown pieces need their own motion and budget, and may draw through this path later.
- Coarser versions for distance: the stress run shows whether they earn it.

### Scripting surface
No SDK function or field is added. The recipe is the new surface.

```toml
# content/<mod>/models/wall_torch/wall_torch.voxel.toml
voxels_per_meter = 11    # omitted: the size of the mod's sprite pixels
origin = "base"          # the default, bottom centre; or "center", or a cell [x, y, z]
default_clip = "burn"    # needed only with more than one clip

[clips.burn]
fps = 12                 # the default
parts = [
  { vox = "bracket.vox" },
  { flame = "fire", at = [1, 6, 1] },    # cells: right, up, toward the front
]

[clips.out]
parts = [{ vox = "bracket.vox" }]

[flames.fire]            # every key is optional; these are the defaults
size = [7, 14, 7]        # cells
loop_seconds = 20
seed = 1
radius = 2.8             # cells, at the base
taper = 1.6
cutoff = 0.38            # higher is thinner
noise = { frequency = 1.8, strength = 0.6, rise = 3.0, flicker = 4.0 }
billow = { per_second = 0.7, depth = 0.18, sharpness = 1.5 }
lean = { turns_per_second = 0.15, cells = 0.8 }
colors = [[0.0, "#fff7d9"], [0.15, "#ffd11f"], [0.45, "#ff7305"], [0.75, "#b31400"], [1.0, "#360400"]]
view_shift = 0.25        # 0 paints it one way from every side
emissive = 2.0

[[materials]]            # a colour in the art, and what it is made of
color = "#8f97a3"
specular = 0.4
```
```toml
# models/pickups/medkit.voxel.toml
[clips.idle]
parts = [{ extrude = "medkit.png", depth = 5 }]

[[materials]]
color = "#38ff8a"
emissive = 3.0
unlit = true
```
```toml
# models/pickups/orb.voxel.toml: other ways to name frames
[clips.spin]
fps = 8
parts = [{ slices = "orb", depth = 9 }]          # a folder: orb_00.png, orb_01.png …
[clips.pulse]
parts = [{ vox = "orb.vox", frames = [12, 23] }] # the file's own frames, both ends included
```
```ts
import { defineEntity } from "postretro";

export const wallTorch = defineEntity({
  canonicalName: "wall_torch",
  components: {
    mesh: {
      model: "models/wall_torch/wall_torch.voxel",
      animations: { lit: { clip: "burn", loop: true }, out: { clip: "out" } },
      defaultState: "lit",
    },
  },
});
```
A part takes one of `vox`, `extrude`, `slices` or `flame`, and an optional `at`. `extrude` and `slices` need `depth`, in cells; a `slices` image lays that many layers side by side, front first. A pixel under half alpha is empty. Paths are relative to the recipe. A clip is as long as its longest part, and shorter parts repeat. A material may also set `smoothness`, and glow set in a `.vox` file is kept unless a material row names its colour.

## Acceptance

### Automated
Recipes and compile
- [ ] Every recipe in the surface example compiles, and the descriptor loads in TypeScript and in its Luau mirror and shows each named clip.
- [ ] A `.vox` with animated, moved, rotated and layered parts, and one with a single model, compile to the frames expected cell by cell, facing the engine's model front.
- [ ] A PNG extruded, and a slices sheet, give the expected cells, front and up included. A sheet whose width does not divide by `depth` is refused.
- [ ] Later parts cover earlier ones. A part placed at negative cells extends the grid instead of being cut. A shorter part repeats, and one that does not end with the clip warns.
- [ ] `voxels_per_meter` sets the drawn size and bounds in metres, an omitted one takes the default size, and each form of `origin` puts that point on the entity.
- [ ] A material row gives its colour the authored glow, highlight and unlit state wherever it appears in the art, over what a `.vox` file says; other colours keep the file's.
- [ ] Each malformed recipe case names its file and key, leaves the previous compiled file unchanged and lets other recipes compile: an unknown key, a missing source, no clips, a clip with no voxels in any frame, a grid or file past its limit, a material colour the art lacks (a warning, not a failure).
- [ ] One recipe compiles to identical bytes twice, on Windows, macOS and Linux.
- [ ] An interrupted compile leaves the old file or the new one, never part of one.
- [ ] `run` recompiles after an edit to the recipe or any source it names, and touches nothing when none changed.
- [ ] A `dist` payload holds each compiled file, and no recipe or recipe-only source; a PNG a glTF also uses still ships. The payload draws its voxel models with the project folder gone.
- [ ] A map with a voxel prop bakes with no warning about the model.

Loading and clips
- [ ] A missing, truncated, wrong-version or corrupt compiled file never crashes the load; the entity draws nothing, one warning names the file and the remedy, and the rest of the level loads.
- [ ] A voxel prop with no script loops its default clip. A one-shot clip holds its last frame. A single-frame clip stands still.
- [ ] A clip change shows only whole frames of one clip or the other, whatever `crossfadeMs` says, on host and client.
- [ ] Time freeze and slow motion hold and slow frames as they do a skeleton's poses.
- [ ] A level change that keeps a voxel model re-uploads nothing; one that drops it frees its memory.

Drawing
- [ ] Every frame stores exactly the faces between a filled and an empty cell, and a drawn frame submits exactly those: no hidden, collapsed or padding face.
- [ ] One voxel model draws in the main view, in view as a weapon, on a socket, as a ghost, in the water mirror and into spot and point shadow maps. In each, the frame shown is the main view's.
- [ ] Unlit faces enter no shadow map, and the lit faces of the same model do.
- [ ] A lit voxel box and a glTF box of the same size and colour, at one spot, shade alike under baked, probe and moving light.
- [ ] An unlit voxel shows its colour times its strength in a dark room and a bright one, and runs no light loop.
- [ ] Copies of one looping clip add no draw calls once every frame in it is on screen, and copies spawned together do not all show one frame.
- [ ] glTF models draw byte for byte as before (regression guard).

Flame
- [ ] The default flame's frames match the prototype's filled cells and ramp positions for given times, apart from the change that closes the loop.
- [ ] The step from the last frame to the first changes no more cells than the largest step inside the loop. A rate that does not fit the loop is moved to the nearest that does, and the compile says so.
- [ ] A flame's colours change smoothly as the eye circles it and passes overhead, with no jump at the pole; `view_shift = 0` gives one colour from every side.

Flash limiter
- [ ] A clip that strobes its glow faster than the limiter allows is held to the limit, with and without a declared `glow`, and a clip and `glow` that strobe only together are held too. With the limiter off it passes unchanged.
- [ ] The default flame passes the limiter unchanged.
- [ ] A lit clip that alternates white and black cells too fast warns at compile, naming the clip; a slow one and the default flame do not.

### Manual
- [ ] Owner look: the showcase wall torch, from below, eye level and above, in motion and beside the prototype. A health kit and an ammo box in a dark and a bright room.
- [ ] Owner look: a distant torch does not sparkle or crawl enough to distract, at each render resolution.
- [ ] A torch and a pickup exported from MagicaVoxel itself, animation and glow included, compile and look as they do in the editor.
- [ ] Measure and report, on both owner machines: a stress level with hundreds of animated torches and lit pickups in one view. Report frame time with and without them, draw calls, GPU memory, and load and compile time. Name the fixture, build and settings.
- [ ] A build agent with no editor authors a new animated pickup from PNGs and `docs/` alone.

## Path
- **Seam.** `parse_sweep_model`, `ModelSources`, `model_content_key`, `prep_model` and `ModelMissFallback` assume glTF. Clip names and durations already pass through `ModelClipEntry`, so states and phases can follow unchanged. `resolve_sample` is where an entity with no animations rests.
- **Bindings.** The mesh vertex stage has room under its storage-buffer ceiling (`mesh_pass/pipeline.rs`). `rendering_pipeline.md` §9 bars `first_instance`; check base vertex and base instance in the shader on DX12 before relying on either.
- **Frame groups.** `ModelDrawGroup` keys on the model; a voxel group adds the frame. Sixteen shared start points hold the groups down.
- **Faces ordered lit then unlit** let shadows skip the unlit tail by range.
- **Limiter input.** `model_glow_source` supplies one peak per model; a voxel frame scales it.
- **Rival.** One ordinary mesh per frame needs no new shader, at about nineteen times the memory: small for one flame, large for dense clips. It stores vertex positions, which `ip-check.md` rule 2 bars.
- **First slice.** The default flame compiled, loaded and drawn in the main view beside the prototype: it tests vertex-built faces and the look together. Then shadows, then lit voxels.
- `dot_vox` (MIT) reads `.vox` frames and materials; it does not flatten transforms.
- `gltf_loader.rs` is long; voxel loading belongs in its own module or crate.

## Boundary inventory

| Name | Rust | File | TS / Luau | FGD KVP |
|---|---|---|---|---|
| Voxel model path | model handle | `<name>.voxel` | any drawn-model field | `prop_mesh` `model` |
| Recipe | recipe type | `<name>.voxel.toml`, `snake_case` keys, unknown keys refused | n/a | n/a |
| Clip name | clip name | UTF-8, case-sensitive | `animations.<state>.clip` | n/a |
| Command | subcommand | `bake-voxels [<recipe>]` | n/a | n/a |

## Wire format
`.voxel` follows the `.prm` sidecar's conventions: 4-byte magic, little-endian, unsigned integers, exact version match, checked lengths, atomic replace.

| Order | Block | Contents |
|---|---|---|
| 1 | Header | magic, `u32` version, digest of recipe and sources, `u32` grid size per axis, `f32` voxels per metre (0 means the mod's sprite pixel size), `f32` origin in cells, `u32` counts of materials, ramps, clips, frames and faces |
| 2 | Materials | colour, glow strength, specular, smoothness, flags (unlit, ramp) |
| 3 | Ramps | colour stops and view shift |
| 4 | Clips | `u16`-prefixed UTF-8 name, `f32` frames per second, first frame, frame count; the default clip is first |
| 5 | Frames | first face, lit face count, unlit face count, `f32` glow total |
| 6 | Faces | fixed-size packed records: cell, direction, material, ramp position, brightness |

No block is empty but ramps, which writes a zero count. A frame may hold no faces. Every index is checked against its block before use.

## Open questions
- Named points on a voxel model, such as a `muzzle`, so a voxel gun can fire from its barrel or a prop can carry another? A rigid glTF has them. Recommended: yes, as `[points]` rows of a name and a cell, since a rigid model's points already bind without a skeleton (`build_rigid_sockets`) — owner — **blocks build**
- Voxels and sprites sharing one mod-wide pixel size: `ready/E16--particle-effects` ships it as `render.particles.pixelsPerMeter`. Recommended: rename it `render.pixelsPerMeter` in that brief before either builds, since the name becomes a mod's art scale — owner — **blocks build**
- Does the recipe above read right: one TOML per model, clips made of parts, materials matched by colour? Rivals in `research.md` §4 — owner — **blocks build**
- The prototype draws its cubes at 0.92 size, so thin dark seams show between them. Recommended: ship solid cubes, since seams multiply the faces drawn about 3.5 times, and compare both in the first slice before adding a `gap` key — owner — **blocks build**
- Grid, frame and file limits — **delegated**: high enough for deliberate excess, enforced before allocation.
- How MagicaVoxel's glow settings map to `emissive` — **delegated**: matched by eye against the manual export row.
- One light value per voxel face, or per pixel as models do — **delegated**: build per pixel, and try per face if the stress run is bound by lit pickups; a visible change goes to the owner.
- The flame's shipped colours and glow — **delegated**: the prototype's digits are the start, tuned in the engine beside it, then shown in the owner's look read.
- The fixed size an omitted `voxels_per_meter` takes until particle effects land — **delegated**: tuned beside the dev level's textures.
