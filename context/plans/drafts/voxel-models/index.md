# voxel-models

Brief · resumable · reads: `context/lib/rendering_pipeline.md` §7.4, §7.8 (Photosensitivity limiter, Model glow), §9, §13 · `context/lib/resource_management.md` §4.5, §7, §8.2, §9 · `context/lib/scripting.md` §1, §2 (Sky declarations) · `context/lib/build_pipeline.md` §Baked texture mips, §Distribution packaging · `context/lib/development_guide.md` §1.4, §3.7 · `context/lib/testing_guide.md` §Resource bounds · read at a67e16b7

**Sequence:** independent of `ready/E16--particle-effects`, which reads the same pixel size; whichever builds first adds the setting. `research.md` holds derivation, rivals and the flame's formulas; `ip-check.md` holds the patent rules; `voxel-fire-v2.jsx` is the owner's prototype.

## Problem
Requested capability (owner, 2026-12-26): game worlds that look pixelated like the 90s, with pixels that come to life in ways they couldn't then. Small objects traditionally drawn as sprites have no depth: a flipbook torch turns to face the player from every angle, and a health kit is a flat card. A glTF can show depth, but its clips move joints. Making blocks appear, vanish and change colour in place would take a joint per frame, and draw every frame's blocks at once. When this is done, a modder names a voxel model wherever a model path goes today. Its voxels stay in their grid, and its clips are whole frames of voxels. A wall torch burns with the right perspective from above and below, and an ammo box is pixel art with sides. A modder makes one from a MagicaVoxel file, from PNGs, or from a function that fills a grid, or reworks drawn art, cell by cell over time. One colour, defined once, can dress every model, light and particle in the mod.

## Decisions
Placement: the grid, drawing, lighting, limiter and compiler are engine mechanism. Every shape, colour and clip is mod content, a flame included. Whatever can be computed offline is.

**What a voxel model is**
- **It is a model.** A `.voxel` path works in every field that takes a drawn model: a mesh, a map prop, an attachment, a first-person weapon, a projectile body. It draws in every pass a model draws in, ghosts and the water mirror included.
- **It has no skeleton**, so no hit zones, pose masks or clip library. A field that needs one treats a voxel model as it treats a rigid glTF.
- **A clip is a run of whole frames.** `mesh.animations` picks clips by name, with `loop` and `glow` as for a glTF, and a clip's `fps` sets its speed. Voxels never move between cells, and a change of clip is a hard cut: `crossfadeMs` does nothing.
- **A voxel model with no declared animations loops its default clip**, wherever it draws. This diverges from a glTF, which stands at rest: a placed torch should burn with no script.
- **Looping copies start at different times in the loop**, so a row of torches does not burn in step.
- **The whole object still moves smoothly.** Only its voxels are held to the grid.
- **One mod-wide pixel size** (owner): `render.pixelsPerMeter` sizes sprite pixels and voxels alike, and a model may set its own. The game applies it at level load, so changing it re-bakes nothing.
- **It may carry named points** (owner), where other models attach. They are a rigid model's sockets: each faces the way the model faces and stays put in every clip.

**Colour and light**
- **These library rules widen for voxel models**, and change with this work:
  - `resource_management.md` §9 wants authored PNGs. A `.vox` carries its own palette, and a function returns colours.
  - `resource_management.md` §7 takes materials from sibling files alone. A `.vox` has no image to stand beside, and a sibling file cannot be shared.
  - `resource_management.md` §9 bars rescaling a model at load, which keeps a glTF at its authored metres. Voxel art has none.
  - `rendering_pipeline.md` §13 closes the inventory that unlit voxels and `edge` join.
  - `rendering_pipeline.md` §7.8 limits a declared `glow`. A voxel clip is limited without one.
- **Voxels are opaque.** None blends, so none needs a sort.
- **Voxels fill their cells** (owner). The prototype's thin dark seams would keep every hidden face in view (`research.md` §2).
- **A voxel is lit or unlit.** A lit one takes the scene's light through the model material's closed vocabulary: colour, glow and an optional highlight. Highlights keep the model rule, so only promoted static lights draw them. An unlit one draws its own colour times its glow strength and skips lighting.
- **Unlit voxels cast no shadow.** A torch's light sits inside its flame, which would otherwise shadow it.
- **An unlit voxel may name an `edge` colour** (owner). It shows its own colour where the surface around it faces the viewer, and turns toward `edge` where that surface turns away. The compiler reads the surface from the filled cells of the frame, so any shape gets a rim with nothing to set up. This also keeps the prototype's hot core, which no compiled frame can hold.
- **Every glowing clip goes through the flash limiter**, as `E23--accessibility` I2 asks. The compiler records how much, and in what colour, each frame glows, `edge` included. The model-glow limiter judges that times the instance's `glow`, its red rule included.
- **Two gaps in the limiter are accepted** (owner), and `drafts/E23--photosensitivity-source-floor` holds both: glow that moves within the grid while the frame's total holds, and lit voxels that swap light and dark colours.

**Making one**
- **Voxel models are defined in script** (owner), so assets share colours and materials. They follow skies (`scripting.md` §2, Sky declarations): `voxels.ts` or `voxels.luau` at the mod root lists the mod's models, and the build evaluates that module alone with the clock and random numbers pinned.
- **A material is a plain value, and a model maps painted colours to materials.** Art keeps its own colours as keys, so one map can dress every model, and changing one constant changes them all. A material that gives a `color` repaints; one that does not keeps the painted colour.
- **A model is named by its `const`**, as a sky is, and compiles to `voxels/<name>.voxel` under the mod root. A script passes the model itself; a map prop, which has no script, writes that path. The compiled file is a build product, ignored by git, as a `.prl` is.
- **The engine draws only the compiled file.** A missing one draws nothing and warns, naming the command that makes it and the module that must list it. A re-bake shows at the next level load.
- **`postretro bake-voxels` compiles the mod's models; `run` and `dist` compile what is stale first**, and so do `xtask run` and `xtask observe` in a checkout (owner). An edit that changes no value and no art, such as a comment, rewrites nothing, and a mod unedited since a clean bake evaluates nothing. An edit to art recompiles only the models that name it. Art gives the same bytes on every OS. A function's own maths may differ in the last digit between them, which costs nothing, since each machine compiles its own.
- **Models compile in parallel, and `bake-voxels <name>` compiles one** (owner), since a script edit can touch every model. Each model compiles as if it were alone, so neither changes a byte.
- **A compiled file whose model is no longer listed is deleted** by the next bake that is not of one model, which says so. Left behind, it would draw on one machine and be missing on the next.
- **The bake reports what an author without eyes needs:** each model's size, clips, faces, any painted colour its map does not name, and how far each clip's last frame is from its first.
- **Source art lives under `voxels/`**, and `dist` leaves the art there out. Luau modules still ship, since a payload reads them.
- **A clip is built from parts laid in one grid**, later parts covering earlier ones: a still bracket and a moving flame are one model.
- **A part is plain data**, so `postretro/voxel` has one function, `defineVoxelModel` (owner). A part names art (a `.vox` file, a PNG to extrude or a PNG of slices), a function, or both. MagicaVoxel is the format artists already have. PNGs are what an agent without an editor can write.
- **A `cell` function says what fills each cell at each moment** (owner). The compiler calls it, and the game never does. Its author makes it loop.
- **A `cell` function can read the part's drawn art** (owner), so a drawn health kit can glitch, dissolve or light its cross without a frame painted by hand.
- **The prototype's flame ships as content** (owner): in the dev mod, with a copy in `docs/`, since the SDK ships no game content.
- **`extrude` gives a sprite the thickness its author states.**
- **One bad model costs one model.** It keeps its last compiled file, the message names the model and the field, and the rest compile. A `cell` that throws counts as one bad model. Any other script error stops the bake and leaves every compiled file as it was.
- **After a failure, `bake-voxels` exits with an error, `run` still launches, and `dist` stops**, so no payload ships old or missing art.

**Drawing**
- **Only exposed faces are stored and drawn**, as packed records. `research.md` §2 compares the rivals.
- **In a view, the draw count follows the distinct frames shown**, not the copies. Shadow maps draw each caster on its own, as they do a glTF, so one outside a light's reach is skipped.
- **The rules in `ip-check.md` bind** (owner).

**Not doing**
- Pickup behaviour: health, ammo and powerup effects, removal, respawn, spin and bob. `TouchEffect` grants weapons alone today, so it is its own brief.
- Embers, and a light that follows the frames: a particle layer and an ordinary animated light stand beside the flame.
- A voxel gun fitted to a character's hand. The mount fields draw one unturned: each rig needs its own turn, which the mount solver bakes into a glTF (`resource_management.md` §7). A turn can be added later without changing a script.
- Collision from voxels: no placed model stops a body today, so a mapper builds the solid part of a pedestal.
- Voxel characters, and voxels broken or changed in play.
- 3D chips (`roadmap.md` Epic 16): thrown pieces need their own motion and budget, and may draw through this path later.
- Recolouring one model from play: each colour variant is its own model, made by an ordinary function in the mod. A mesh's `glow` already tints glow live.
- Live preview on save, which skies have.
- Coarser versions for distance: the stress run shows whether they earn it.

### Scripting surface
**Settled by the owner.** `research.md` §4 lists the rivals. New script module `postretro/voxel`. Colours are linear RGB, as sky and particle colours are. A key in a materials map is the colour as an image editor shows it.

```ts
// scripts/colors.ts: shared with lights, particles and skies
export const colors = {
  brass: [0.28, 0.20, 0.09],
  healing: [0.04, 1, 0.25],
  healingRim: [0, 0.3, 0.2],
  fire: { core: [1, 0.97, 0.85], body: [1, 0.82, 0.12], outer: [1, 0.45, 0.02], tip: [0.7, 0.08, 0] },
} as const;

// scripts/voxel-materials.ts: what each painted colour becomes, for the whole mod
import type { VoxelMaterials } from "postretro/voxel";
import { colors } from "./colors";

export const painted: VoxelMaterials = {
  "#8f97a3": { color: colors.brass, specular: 0.4 },
  "#38ff8a": { color: colors.healing, emissive: 3, unlit: true },
};
```
```ts
// voxels/torches.ts
import { defineVoxelModel } from "postretro/voxel";
import { colors } from "../scripts/colors";
import { painted } from "../scripts/voxel-materials";
import { flame } from "./flame";                 // the mod's own: returns a part like the orb's below

const bracket = { vox: "bracket.vox" };          // voxels/bracket.vox

export const wallTorch = defineVoxelModel({
  voxelsPerMeter: 11,                            // absent: the mod's render.pixelsPerMeter
  materials: painted,
  defaultClip: "burn",                           // needed only with more than one clip
  clips: {
    burn: { fps: 12, parts: [bracket, { ...flame(colors.fire), at: [1, 6, 1] }] },
    out: { parts: [bracket] },
  },
});

// voxels/pickups.ts
import { defineVoxelModel } from "postretro/voxel";
import { colors } from "../scripts/colors";
import { painted } from "../scripts/voxel-materials";

const kit = { extrude: "medkit.png", depth: 5 };

export const medkit = defineVoxelModel({
  materials: painted,
  defaultClip: "idle",
  clips: {
    idle: { parts: [kit] },
    glitch: {
      parts: [{
        ...kit,
        seconds: 1,
        cell: ({ x, y, z, t, art }) => {         // art: what the PNG holds at a cell
          if ((y + Math.floor(t * 3)) % 3 === 0) return null;              // rows drop out, rolling down
          const here = art(x, y, z);
          return here?.painted === "#38ff8a" ? { ...here, emissive: 5 } : here;    // the cross burns brighter
        },
      }],
    },
  },
});
export const coin = defineVoxelModel({
  materials: painted,
  defaultClip: "spin",
  clips: {
    spin: { fps: 8, parts: [{ slices: "coin", depth: 9 }] },         // a folder: coin_00.png, coin_01.png …
    flip: { parts: [{ vox: "coin.vox", frames: [12, 23] }] },        // the file's own frames, both ends included
  },
});
export const orb = defineVoxelModel({
  clips: {
    pulse: {
      parts: [{
        size: [9, 9, 9],
        seconds: 1,                              // absent: one still frame
        cell: ({ x, y, z, t }) => {              // t in seconds
          const radius = 3.5 + 0.5 * Math.sin(2 * Math.PI * t);
          if (Math.hypot(x - 4, y - 4, z - 4) > radius) return null;       // empty
          return { color: colors.healing, edge: colors.healingRim, emissive: 2, unlit: true };
        },
      }],
    },
  },
});

// voxels/pedestal.ts
import { defineVoxelModel } from "postretro/voxel";
import { painted } from "../scripts/voxel-materials";

export const pedestal = defineVoxelModel({
  materials: painted,
  points: { top: [7.5, 11.5, 7.5] },             // cells; a half is the boundary between two
  clips: { still: { parts: [{ vox: "pedestal.vox" }] } },
});

// voxels.ts, at the mod root
import { pedestal } from "./voxels/pedestal";
import { coin, medkit, orb } from "./voxels/pickups";
import { wallTorch } from "./voxels/torches";
export default [coin, medkit, orb, pedestal, wallTorch];
```
```ts
// scripts/props.ts
import { defineEntity } from "postretro";
import { pedestal } from "../voxels/pedestal";
import { medkit } from "../voxels/pickups";
import { wallTorch } from "../voxels/torches";

export const torchEntity = defineEntity({
  canonicalName: "wall_torch",
  components: {
    mesh: {
      model: wallTorch,                          // in a map prop: voxels/wallTorch.voxel
      animations: { lit: { clip: "burn", loop: true }, out: { clip: "out" } },
      defaultState: "lit",
    },
  },
});
export const medkitStand = defineEntity({
  canonicalName: "medkit_stand",
  components: { mesh: { model: pedestal, attachments: { top: medkit } } },
});

// start-script.ts
import { defineMod } from "postretro";
import { medkitStand, torchEntity } from "./scripts/props";

export default defineMod({
  id: "voxel-example",
  name: "Voxel Example",
  version: "1.0.0",
  render: { pixelsPerMeter: 32 },                // sprites and voxels alike
  entities: [medkitStand, torchEntity],
});
```
Luau passes the name first, and an empty cell returns `nil`:
```lua
local Voxel = require("postretro/voxel")
local medkit = Voxel.defineVoxelModel("medkit", {
  materials = painted,
  clips = { idle = { parts = { { extrude = "medkit.png", depth = 5 } } } },
})
```
- Places are in cells: right, up, toward the front. A whole number is a cell's centre, and a place outside the art is allowed. A part's cell 0 is the left, bottom, back corner of its art, empty border included.
- A part holds one of `vox`, `extrude` and `slices`, or `cell`, or one of the three with `cell`. Each takes `at`, in whole cells, default `[0, 0, 0]`.
- Art paths start at `voxels/`, whichever module names them. `extrude` and `slices` take one PNG, or a folder whose numbered PNGs are the part's frames, and need `depth`, in cells. A slices image lays that many layers side by side, front first. A pixel under half alpha is empty.
- `cell` runs once for each cell of `size` and each frame, in no promised order, with `t` counted from 0. It returns a material with a `color`, or nothing. `size`, in cells, defaults to the art's and is required without art. `seconds` defaults to the art's length, or one still frame.
- `art(x, y, z)` gives the material the model would show there at that moment, plus `painted`, the art's own colour as a materials key. It gives nothing for an empty cell, a cell outside the art, or a part with no art. `cell` may return that value as it is, or a changed copy.
- `origin` is `"base"` (bottom centre, the default) or `"center"`, both of the box that holds every clip, or a place. Places count from where a part with no `at` puts its cell 0, so growing the box moves none. `points` maps names to places. `fps` defaults to 12. A clip is as long as its longest part, and shorter parts repeat.
- A material takes `color`, `emissive`, `specular`, `smoothness`, `unlit` and, with `unlit`, `edge`. `emissive` defaults to 1 with `unlit` and 0 without. `specular` defaults to 0. An absent `smoothness` is that of a model material with no smoothness map.
- `materials` may be absent. Glow set in a `.vox` file stays unless the map names its colour.
- `defineVoxelModel` takes one argument in TypeScript, so a function can build it: `defineVoxelModel(keycard(colors.red))`.
- A name is up to 64 characters of `[A-Za-z0-9_-]`, since it names a file.

## Acceptance

### Automated
Scripts and compile
- [ ] The script example compiles in TypeScript and in its Luau mirror to the same files, with one plain `cell` part in place of the flame in both. Its torch shows each of its clips, and its medkit sits on the pedestal. Shared colours type-check on a light, a sky and a particle effect.
- [ ] Changing one shared colour changes every model that uses it, and rewrites no other model's file. A model built by a function takes its `const`'s name.
- [ ] A map prop that writes the compiled path draws the model a script gets by passing it.
- [ ] A throw in the mod's start script leaves its voxel models compiling. A module that reads the clock or draws random numbers gives the same files on every run. Random numbers drawn inside a `cell` do not depend on which other models exist or compile.
- [ ] Two names that differ only in letter case, two models with one name, a name the rule refuses, and a mod with both `voxels.ts` and `voxels.luau` are each refused by name.
- [ ] The bake's report gives each model's size in cells and metres, its clips with their lengths, its face count, and how many cells change from each clip's last frame to its first beside the largest step within it. It lists each painted colour the map does not name, and stays quiet about map rows a model does not use.
- [ ] A `.vox` with animated, moved, rotated and layered parts, and one with a single model, compile to the frames expected cell by cell, facing the engine's model front. A glass voxel compiles solid, and the bake warns, naming the model and the colour.
- [ ] A PNG extruded, a slices sheet, and a numbered folder of either give the expected cells, front and up included. A sheet whose width does not divide by `depth` is refused.
- [ ] A `cell` part fills the cells its function returns, at the times its frames show. No level script or running game calls it.
- [ ] A `cell` on drawn art that returns `art(x, y, z)` unchanged gives the same model as the art alone, for a `.vox`, an extruded PNG, a slices sheet and a numbered folder. `art` follows the art's own frames, repeating a shorter one, and gives nothing outside it. `painted` matches the key a materials map would use, for a colour the map names and one it does not. A changed copy shows its change, even for a colour the map names. A `size` larger than the art gives the function room around it.
- [ ] Later parts cover earlier ones. A part placed at negative cells extends the grid instead of being cut, and moves no point or placed origin. A shorter part repeats, and one that does not end with the clip warns.
- [ ] `voxelsPerMeter` sets the drawn size and bounds in metres, an omitted one takes `render.pixelsPerMeter`, or the engine's default with none set. Changing that setting leaves a running level as it is, even through a hot reload (V2). The next level load resizes every such model with no compile, one kept from the last level included (V3). Drawing, bounds and points always agree on one size. Each form of `origin` puts that point on the entity.
- [ ] A material gives its painted colour the new colour, glow, highlight, unlit state and `edge` wherever it appears, over what a `.vox` file says. Without a `color` the painted one stays. An unlit material with no `emissive` shows its colour. Colours the map does not name keep the file's look.
- [ ] Each malformed model names itself and its field, leaves its previous compiled file unchanged and lets the others compile: an unknown field, a missing source, a source outside `voxels/`, no clips, a rate, length, depth or size of zero or less, a frame range that is reversed or runs past the file, a part with two art sources, or with neither art nor `cell`, a `cell` with no `size` and no art, an `edge` without `unlit`, a `cell` that throws or returns a bad material (named with its cell and time), a clip with no voxels in any frame, a grid or file past its limit. A module that throws changes no file.
- [ ] With one bad model, `bake-voxels` compiles the rest and exits with an error, `run` names the model and still launches, and `dist` stops and leaves the last payload whole. A second run with nothing edited does the same (V5), and so does a module that throws, except that nothing compiles.
- [ ] Renaming or unlisting a model deletes its old compiled file and reports it, and removing the mod's model list deletes them all. A rename that changes only letter case keeps the new file, on Windows and macOS too, and also when a single-model bake wrote it first (V6). A module that throws deletes none, and the bake deletes nothing it did not write.
- [ ] Every example model compiles twice to identical bytes. One with a `.vox` and a PNG also matches one checked-in digest on Windows, macOS and Linux. The compiler's own maths is under the lint that `development_guide.md` §3.7 names, since no CI job runs all three.
- [ ] `bake-voxels medkit` compiles that model, leaves every other compiled file as it was and deletes none. An edit that touched other models, or dropped one from the list, still takes effect at the next `run` or `dist` (V7). Another model's fault does not fail it, and still stops the next `dist`. A name the mod does not list is refused, with the names it does list.
- [ ] A model compiles to the same bytes alone, beside others, and on one core or many, even when its `cell` changes a variable that another model's reads. The report lists models in one order every time.
- [ ] An interrupted compile leaves the old file or the new one, never part of one. Whatever an interrupted bake left behind, the next `run` or `dist` ends with the files a clean bake would write, even when the edit was undone in between (V8). An edit saved while a bake runs is compiled by the next one (V9).
- [ ] In both languages, `run` and `dist` recompile after an edit to a shared constant or to any art a model names, after a PNG is added to or removed from a folder it names, and when a compiled file is missing, damaged or from another version of the compiler (V4). A comment-only edit rewrites no file. With nothing edited since a clean bake, `run` calls no `cell`. After an edit to one model's art, it calls no other model's. In a fresh checkout, `xtask run` and `xtask observe` draw the dev mod's voxels. A headless run that compiles voxels first, or reports a bad one, still prints its JSON document alone on standard output.
- [ ] A `dist` payload holds each compiled file and none of the art behind it. A Luau mod's payload still loads an entity whose script passes a voxel model. The payload draws its voxel models with the project folder gone.
- [ ] A map with a voxel prop bakes with no warning about the model.

Loading and clips
- [ ] A missing, truncated, wrong-version or corrupt compiled file, one flipped byte included, never crashes the load; the entity draws nothing, one warning names the file and the remedy, and the rest of the level loads.
- [ ] With no declared animations the default clip loops on a map prop, an attachment, a first-person weapon and a projectile body. A one-shot clip holds its last frame. A single-frame clip stands still.
- [ ] A clip change shows only whole frames of one clip or the other, whatever `crossfadeMs` says, on host and client.
- [ ] Time freeze and slow motion hold and slow frames as they do a skeleton's poses.
- [ ] A model attached at a point sits there, facing the holder's front, in every frame of every clip and as the holder turns. A voxel model attached to a glTF, and a glTF attached to a voxel model, do the same. A point name the model lacks warns as a missing socket on a glTF does.
- [ ] After a re-bake with the game open, the running level keeps what it drew, and reloading that level shows the new model. A model that was missing or damaged at the last load draws once it is baked.
- [ ] A level change that keeps a voxel model at one pixel size re-uploads nothing; one that drops it frees its memory.

Drawing
- [ ] Every frame stores exactly the faces between a filled and an empty cell, and a drawn frame submits exactly those: no hidden, collapsed or padding face.
- [ ] One voxel model draws in the main view, as a first-person weapon, on a socket, unturned in a character's mount, as a ghost, in the water mirror and into spot and point shadow maps. In each, the frame shown is the main view's. Its ghost shows no glow, as a glTF's shows none.
- [ ] Unlit faces enter no shadow map, and the lit faces of the same model do. Lit voxels under unlit ones cast their whole shadow, from a light inside the unlit ones too.
- [ ] A lit voxel box and a glTF box of the same size and colour, at one spot, shade alike under baked, probe and moving light.
- [ ] An unlit voxel shows its colour times its strength in a dark room and a bright one, and runs no light loop. A declared `glow` scales and tints the glow of lit and unlit voxels alike.
- [ ] On an orb, a flame and a key with a hole, a voxel with an `edge` colour is nearest to its `color` where the surface faces the eye, and nearest to `edge` where it turns away. It changes smoothly as the eye circles and passes overhead. A voxel open alike on opposite sides, as in a sheet one cell thick, keeps its `color`. All of this holds on a turned model, in every frame of a clip, and wherever the part sits in the grid. Two parts that touch shade as one shape, with no rim where they meet. Without `edge`, an unlit voxel looks the same from every side.
- [ ] Copies of one looping clip add no draw calls to the main view once every frame in it is on screen, and copies spawned together do not all show one frame.
- [ ] Captures of one map with glTF props, taken by the build before this work and the build after it on one adapter, are byte-identical (regression guard).

Clips from functions
- [ ] A clip that ends between frames is moved to the nearest whole frame, never to fewer than one, and the compile says so.
- [ ] The dev mod's flame fills the cells the prototype's formulas fill, with both run on the same repeating noise. Its step from the last frame to the first changes no more cells than its largest step within the loop. The copy in `docs/` compiles to the same model.

Flash limiter
- [ ] A clip that strobes its glow faster than the limiter allows is held to the limit at 30 and 240 Hz, whether it goes dark, drops to half its glowing cells, turns red, or changes only its `edge` colour. So is a strobe made by a clip and a declared `glow` together, or by a script switching clips (V1). It holds with and without a declared `glow`, on a map prop, an attachment that is no weapon, a first-person weapon and a projectile body. With the limiter off, each shows as authored.
- [ ] The dev mod's flame never reaches the flash limit at 30, 60 or 240 Hz. The limiter's separate rate cap may ease a step, for no more than 50 ms.

### Manual
- [ ] Owner look, at the first slice: the dev mod's flame with solid cubes and with the prototype's seams, side by side in the engine. Solid ships unless the owner picks seams.
- [ ] Owner look: the script example's wall torch, placed in a dev map, from below, eye level and above, in motion and beside the prototype. The orb's rim from the same angles. A health kit, still and glitching, and an ammo box, in a dark and a bright room.
- [ ] Owner look: a distant torch does not sparkle or crawl enough to distract, at each render resolution.
- [ ] A torch and a pickup exported from MagicaVoxel itself, animation and glow included, compile and look as they do in the editor.
- [ ] Measure and report, on both owner machines: a stress level with hundreds of animated torches and lit pickups in one view. Report frame time with and without them, draw calls, GPU memory, load time, and compile time on one core and on all. Name the fixture, build and settings.
- [ ] A build agent with no editor authors two animated pickups from `docs/` alone, one from PNGs and one from a `cell` function over a PNG, and puts both on the mod's shared colours.

## Path
- **Seam.** `parse_sweep_model`, `ModelSources`, `model_content_key`, `prep_model` and `ModelMissFallback` assume glTF. Clip names and durations already pass through `ModelClipEntry`, so states and phases can follow unchanged. `resolve_sample` is where an entity with no animations rests.
- **Bindings.** The mesh vertex stage has room under its storage-buffer ceiling (`mesh_pass/pipeline.rs`). `rendering_pipeline.md` §9 bars `first_instance`; check base vertex and base instance in the shader on DX12 before relying on either.
- **Frame groups.** `ModelDrawGroup` keys on the model; a voxel group adds the frame. A small set of shared start times holds the groups down (`research.md` §2).
- **Faces ordered lit then unlit** let shadows skip the unlit tail by range. That leaves the lit voxels open where they touch unlit ones, so their shadow pass must not cull back faces: the far side then closes the shadow, and `ip-check.md` rule 1 holds.
- **Limiter input.** `model_glow_source` supplies one peak per model; a voxel frame scales it. Its caller, `model_glow` `resolve`, skips an attachment that is no weapon and a body that declares no glow today.
- **Rival.** One ordinary mesh per frame needs no new shader and far more memory (`research.md` §2). It stores vertex positions, which `ip-check.md` rule 2 bars.
- **First slice.** The prototype's flame, as a `cell` function, compiled, loaded and drawn in the main view beside the prototype: it tests vertex-built faces and the look together. The seams are a throwaway compiler switch for that comparison: shrunken cubes with all their faces. Then shadows, then lit voxels.
- `dot_vox` (MIT) reads `.vox` frames and materials; it does not flatten transforms.
- `gltf_loader.rs` is long; voxel loading belongs in its own module or crate.
- **Script side.** Skies are the template: `scripts-build --sky-document` (`script-compiler` `sky_document.rs`), `level-compiler` `mod_skies`, and `crates/sky`, which holds descriptors and validation and runs no script. As there, `defineVoxelModel` never throws: a bad model is reported by the validator, or it would cost every script that imports it. A second document kind is the moment to share the evaluator. `binding_name_sugar.rs` must key `defineVoxelModel` on argument count, since its argument may be a call. `run` lists only the engine as a helper (`RUN_HELPERS`); it needs `scripts-build` when the mod has voxel models. `cell` runs inside the evaluator, so what crosses out of it is filled cells, not a JSON list of parts alone. `art` needs decoded art inside the evaluator: list the models first, decode what they name, then call `cell`.
- **Cost of `cell`.** A flame is slow enough in QuickJS to make the skip worth having (`research.md` §3). The key that skips it needs every script the module reads, since Luau has no bundle, and the list of files in each folder a model names. It cannot live in the compiled files, since a comment edit rewrites none. Kept per model (every script, and that model's art) and stored only when that model compiles, one rule covers a failure, a single-model bake and an art-only edit. The list of models needs a key of its own, so that a dropped one is noticed. Check limits before the first call. Each model needs its own evaluation of the module, or one `cell` could see what another left behind.
- **Edge.** The surface direction is a bake-time gradient of the filled cells around a voxel, kept in the face record, so the shader needs no neighbour and no part data. `research.md` §3 has a candidate formula.
- **Shared colours.** `emitter()` takes a mutable `color` type today, which refuses `as const` values. `ready/E16--particle-effects` replaces it; if voxels build first, make it readonly.
- **Modders' `.gitignore`.** The one `docs/external-projects.md` suggests needs a line for compiled models.
- **Points.** `SocketBinding::RigidRest` already carries a static point to attachments (`mesh_bindings`).
- **Pixel size.** The game side needs it for bounds and points as well as drawing. Capture loads no manifest, so it needs a scene key, as `specular.style` does.
- **Handles.** The engine needs only the name from a passed model; keep the model's data and its functions out of the mesh descriptor.

## Boundary inventory

| Name | Rust | File | TS / Luau | FGD KVP |
|---|---|---|---|---|
| Script module | n/a | n/a | `postretro/voxel`: import, or `require` in Luau | n/a |
| Mod's model list | module lookup, as `sky_module` | n/a | `voxels.ts` / `voxels.luau`, default export or return: a list of models | n/a |
| Model | model handle | `voxels/<name>.voxel` | `defineVoxelModel` value, or that path, in any drawn-model field | `prop_mesh` `model`: that path |
| Fields | `snake_case` | `camelCase` in the document the evaluator writes, versioned | `camelCase` in both; unknown fields refused | n/a |
| Painted colour | 8-bit RGB | `"#rrggbb"`, either case | key of a materials map | n/a |
| Point | socket name, rigid binding | UTF-8, case-sensitive | key of `points`; `attachments` names it | n/a |
| Pixel size | render profile | n/a | `render.pixelsPerMeter`, shared with `ready/E16--particle-effects` | n/a |
| Clip name | clip name | UTF-8, case-sensitive | key of `clips`; `animations.<state>.clip` | n/a |
| Command | subcommand | `bake-voxels`, or `bake-voxels <name>` | n/a | n/a |

## Wire format
`.voxel` follows the `.prm` sidecar's conventions: 4-byte magic, little-endian, unsigned integers, exact version match, checked lengths, atomic replace.

| Order | Block | Contents |
|---|---|---|
| 1 | Header | magic, `u32` version, digest of the bytes that follow the header, `u32` grid size per axis, `f32` voxels per metre (0 means `render.pixelsPerMeter`), `f32` origin in cells, `u32` counts of materials, points, clips, frames and faces |
| 2 | Materials | colour, edge colour, glow strength, specular, smoothness, flags (unlit, edge) |
| 3 | Points | `u16`-prefixed UTF-8 name, `f32` place in cells |
| 4 | Clips | `u16`-prefixed UTF-8 name, `f32` frames per second, first frame, frame count; the default clip is first |
| 5 | Frames | first face, lit face count, unlit face count, `f32` glow total, `f32` mean glow colour (linear RGB) |
| 6 | Faces | fixed-size packed records: cell, direction, `u16` material, surface direction and its strength (zero without an edge) |

Only points may be empty, and then writes a zero count. A frame may hold no faces, and its glow colour is then zero. Every index is checked against its block before use.

## Open questions
- Grid, frame and file limits — **delegated**: high enough for deliberate excess, enforced before allocation.
- How MagicaVoxel's glow settings map to `emissive` — **delegated**: matched by eye against the manual export row.
- One light value per voxel face, or per pixel as models do — **delegated**: build per pixel, and try per face if the stress run is bound by lit pickups; a visible change goes to the owner.
- The dev flame's colours and glow — **delegated**: the prototype's numbers are the start, tuned in the engine beside it, then shown in the owner's look read.
- How the change toward `edge` falls off, and how many cells around a voxel decide its surface — **delegated**: `research.md` §3 is the start, tuned by eye on the orb and the flame.
- More distinct materials in one model than a face record can name — **delegated**: merge the closest and say so in the report.
- The engine's default pixels per metre — **delegated**: tuned beside the dev level's textures by whichever brief adds the setting.
