# living-sky

Brief · resumable · reads: `context/lib/rendering_pipeline.md` §7.2, §7.3, §7.3a, §7.8, §10, §13 · `context/lib/build_pipeline.md` §Compiler pipeline, §Ray traversal, §Build Cache, §PRL section IDs · `context/lib/resource_management.md` §3, §4.5, §4.8, §5, §9 · `context/lib/networking.md` §Current contract, §Level identity · `context/lib/scripting.md` §2, §10.4 · `context/lib/player_options.md` §4 · `context/lib/testing_guide.md` §Resource bounds · `context/plans/in-progress/see-through-surfaces/` · `context/plans/ready/E25--seamless-seam/` · `context/plans/done/reflection-probes/` · `research.md` · `ip-check.md` · `mockup.html` · read at b95ea158

**Sequence:** after the first stride of `in-progress/see-through-surfaces` (class table, `materials.toml` keys, draw sweeps by class).

## Problem
Owner-raised capability. A level has no sky. A mapper who wants an open rooftop must seal it with a painted ceiling, which reads as a ceiling and blocks the sun. The owner wants a sky that looks pixelated like a 90s game, with pixels that act in ways a 90s game's could not.

When done, a brush face wearing a sky texture shows a sky: clouds lit texel by texel and drifting at different speeds, a city skyline with windows switching on and off, cloud banks between towers. The sky answers what happens in the level: a thrown switch or a destroyed transformer blacks out the city, a collapsing tower crumbles, raises dust and opens the clouds, and every player sees it. Sunlight comes in through the face. In the second stride the sky's own colour lights the level and fills its baked reflections, and follows those changes. Skies are built from shared parts and tokens, as a UI design system is.

## Decisions
Placement: layer kinds, texel rules and flash limits are engine mechanism. What a sky holds is content: script that returns plain data, and PNGs. The compiler evaluates and bakes it; a shipped game's runtime reads only the level. Control changes are host gameplay state; drawing is per peer.

**Which faces are sky**
- **The texture decides** (owner). A texture's `materials.toml` table names its sky, so one level can show different skies in different rooms. Follows `see-through-surfaces`, but per face: a brush can wear sky on one side and brick on the rest.
- **A sky face stays a wall.** Its brush stays in the tree, seals, buries, and stops movement, shots and sight as opaque does. A shot that ends on it draws no impact. `sky` beside `surface`, `shots` or `sight` wins, and warns.
- **Static world brushes only.** A mover wearing a sky texture draws the texture's own PNG and warns.
- **A broken sky never stops the build.** A missing or unreadable sky draws the texture's own PNG as an opaque wall. A layer with an unknown kind, a missing image or a bad value is dropped. Each warns, naming the sky, the layer and the field: `materials_toml` sets this policy.

**Authoring**
- **Skies are defined in script** (owner), so an author can share tokens, build parts and derive variants. A definition runs once and returns plain data. Nothing in it runs per frame.
- **The build reads them through the helper that already evaluates level scripts.** One module at the mod root lists the mod's skies; the helper evaluates that module alone, so a fault elsewhere in the mod cannot take the sky down. `prl-build` links no script engine.
- **One validator, both readers.** Compiler and engine check the same data by the same code, in a crate with no script engine. The skip map comes from there too, so live preview skips as a baked level does.
- **Development builds preview live.** Saving a sky script or image updates the running level, and warns when the baked light no longer matches. Which faces are sky still needs a recompile. A shipped game never evaluates a sky.

**What a sky is**
- **An ordered list of layers, farthest first** (owner). Each layer covers what comes before it by its alpha. The layer is the unit later work adds to: a closed set of kinds in the engine, with no modder shaders and no placeholder kinds.
- **Two kinds.** `plane`: a flat sheet at a height, for cloud decks and stars. `strip`: an image wrapped round the horizon, for skylines, signs and cloud banks. A strip's bottom row fills everything below it.
- **Images are authored** (`resource_management.md` §9). Beside `name.png`, `name_n.png` holds normals and `name_e.png` glow, as for world textures. No noise, blur or image is generated at runtime.
- **A layer has three things a control can drive** (owner): its **glow**, its **presence** (whether a texel is there at all), and its **speed**. Lights in the sky can be driven too.
- **The order map is what makes the pixels act.** It is a grayscale image that stores when each texel goes: black first, white last. One control thus drives a blackout, a collapse or a clearing sky in any order an artist paints. Each use names its own map, so one skyline can lose power in one order and fall in another. With no map, every texel goes together.
- **Transparent in an order or cycle map means outside the effect** (proposed, A6). `reveal` and `cycle` leave the texel on; `sweep` never lights it. An artist paints the tower that falls, and the rest of the city stays.
- **A strip's order map lies on its image. A plane's is fixed in the sky.** Clouds drift and repeat; an opening in them must do neither.
- **Clouds go from their edges inward.** Presence on a layer with soft alpha thins each texel by its thickness before removing it.
- **Stutter follows the paint.** Its timing is seeded from a texel's painted values, so a window painted as one acts as one. The engine never looks for windows in an image (`ip-check.md` S3, S4).
- **State first, then blend.** On and off are decided per texel, and the results are blended across the pixel. Filtering an order or cycle map first would invent times nobody painted. Those maps reach the shader exactly.
- **Sky images are stored losslessly** (owner): in the level, zstd by the codec the lightmap uses, one copy however many layers or skies use an image. On the GPU they are plain texels without mips. Block formats would smear hard texel edges and corrupt order values.
- **A damaged image counts as a missing one.** The loader checks sizes before it decodes, decodes one image at a time, and keeps no copy after upload.

**Look**
- **One lit result per texel** (owner), in stepped tones. Every pixel in a cloud texel shares it, as `rendering_pipeline.md` §7.3's texel highlight does. Not authorable.
- **Fixed grid** (owner). A plane's cells stay still in space and the pattern slides beneath, so cloud edges form and dissolve cell by cell, as the water shimmer does. Not authorable.
- **One wind** (owner). The sky holds the direction; a layer sets only a speed. A drifting strip must cover 180° or less, and the build takes its scroll from the wind across its centre. A full ring would run against the wind behind the player.
- **Layers near the horizon fade** before their texels shrink below a pixel.
- **Parallax is authored.** A strip with a `distance` shifts as the camera moves; one without never does. Planes always do, by height.

**Draw**
- **Sky faces are their own sweep, with their own shader and bindings.** The forward fragment stage has no texture slot to spare. Cost is paid only where a sky face is visible, and a wall in front hides it like any other face. The face writes its own depth, so fog and every depth reader treat it as the wall it is.
- **The bake maps where each layer is empty and where it is solid** (owner), and drawing skips what cannot show. Empty means neither its image nor its glow can show there: lightning crosses clear sky. Solid means nothing can thin it: no soft alpha, no horizon fade, no texel its presence can remove.
- **Skipping never changes a pixel**, and only a test can turn it off, as with the lightmap's exact skips (`build_pipeline.md`). Every bake writes the map; there is no production-only bake.
- **It draws for whichever camera asks.** The planar water mirror shows the sky from the mirror's eye.
- **It takes no other light.** No lightmap, probe, dynamic light, decal or reflection lands on a sky face.

**Light**
- **Sunlight enters through sky** (owner). A `light_sun` ray that reaches a sky face is lit, whatever stands beyond the face. Every other light treats the face as a wall. This holds for every bake that traces the sun.
- **To every bake a sky face is infinitely far** (owner): it ends the ray and stores the distance of a miss. This keeps the substrate `done/reflection-probes` reserved for a sky. Until the second stride it is also black, so the placeholder PNG lights nothing.
- **Second stride: the sky lights the level.** Bounce and reflection-capture rays that meet a sky face take the sky's colour in that direction. A reflection whose stored distance is a miss reads the capture by direction, with no box correction.
- **Second stride: baked sky light follows the controls** (owner). The bake stores the sky's light at its authored values, plus one contribution for each control that changes it, scaled live as animated baked lights are. A control's end states are right; part-way, and where two controls drive one layer, the light is an approximation. The stride opens with a bake test of this rule, and its cost goes to the owner before the rest is built.

**Control**
- **A sky declares named controls**, each a number from 0 to 1 with a value at level load. 1 is whole and 0 is gone. A level script moves them; one event can move several, each at its own pace.
- **State, not events.** A control applies on the host at its next tick, in call order, and replicates as `setGhostAudio` does, so a late joiner sees the same blackout. Level load restores authored values. Across a seamless seam, a control keeps its value and its running ramp where both levels show a sky of that name with that control (owner). Drift and cycles run on each peer's own clock and may differ.
- **Flashes are limited from the first version.** With the flash limiter on, a control crosses its range in no less than 250 ms and flashes at most three times in any second; at most three sweeps start in any second, and one refused is not drawn; `stutter` becomes `cut`. Always, a cycle shorter than 500 ms is raised to it, and warns. Limits are per peer and never reach a script or the wire. Extends `rendering_pipeline.md` §7.8.

**Bounds**
- A sky holds up to 16 layers, 8 controls and 4 bindings on a property. A level's sky images hold up to 32 MiB decoded, counted before upload. A sky that would pass it is dropped as a broken one is.

**Shipping**
- **Strides merge separately** (owner). The first is every Decision not marked second stride.
- **The rooftop sky ships as dev content**, with the owner's chosen look: Path, Example sky.
- **`ip-check.md`'s design rules bind the build.**
- `docs/level_design.md`, `docs/map-agent-guide.md`, `docs/scripting-reference.md` and SDK doc comments change with the stride that makes them false. The Build Summary lists each sky: layers, controls, image bytes decoded and stored, share of tiles empty and solid, face count.

**Not doing**
- Merging layers in the bake: flattening still art is the author's choice.
- Swapping skies in play: controls cover what a script needs.
- Physical debris: a falling tower in the sky vanishes texel by texel behind dust.
- A searchlight beam, a modelled 3D skyline, split-flap displays, block clouds, a sky that reacts to the player: later kinds, none foreclosed.
- A flat cloud deck that swallows tower tops: it breaks the rule that a layer sits wholly in front of the next.
- Clouds that shadow the ground; a sun that brightens as clouds clear; time of day.
- Reading a control from script.
- A quality option: decided from the measured cost, not before it.

### Scripting surface
**Proposed; the owner is shaping it.** Open questions A1 to A7 name the choices, and `research.md` §7 shows each rival in code. Names that already exist in the SDK: `defineReaction`, `wait`, `playSound`, `screenShake`.

Tokens and parts are ordinary modules:

```ts
// skies/tokens.ts — linear RGB, as UI theme colours are
export const night = { moon: [0.10, 0.16, 0.17], sodium: [0.62, 0.20, 0.075], zenith: [0.01, 0.02, 0.03], haze: [0.10, 0.04, 0.02] } as const;

// skies/parts.ts
import { type Control, type PlaneLayer, reveal, skyPlane } from "postretro/sky";

export const cloudDeck = ({ clear, ...over }: Partial<PlaneLayer> & { clear: Control }) =>
  skyPlane({
    image: "skies/clouds",       // clouds.png, clouds_n.png
    height: 300,                 // metres
    texel: 4.5,                  // metres
    speed: 8,                    // metres a second
    presence: reveal(clear, { order: "skies/opening", span: 4000, facing: 17 }),
    ...over,
  });
```

A sky declares its controls and hands them to its parts. Layers run farthest first:

```ts
// skies/rooftop.ts
import { cycle, defineSky, ramp, reveal, skyPlane, skyStrip, sweep } from "postretro/sky";
import { cloudDeck } from "./parts";
import { night } from "./tokens";

export const rooftop = defineSky({
  name: "rooftop_night",
  controls: { power: 1, clouds: 1, tower: 1, dust: 0, strike: 0, storm: 0 },
  build: ({ power, clouds, tower, dust, strike, storm }) => ({
    zenith: night.zenith,
    horizon: night.haze,
    wind: 0,                                      // degrees, as TrenchBroom's angle
    moon: { angles: [-40, 200, 0], color: night.moon },
    cityGlow: { color: night.sodium, strength: ramp(power, 0.14, 1) },
    layers: [
      skyPlane({ image: "skies/stars", height: 2000, texel: 23 }),
      cloudDeck({ clear: clouds, height: 780, texel: 8, speed: 3 }),
      cloudDeck({
        clear: clouds,
        speed: ramp(storm, 8, 60),
        glow: sweep(strike, { order: ["skies/bolt_a", "skies/bolt_b"], width: 0.1 }),
      }),
      skyStrip({ image: "skies/far_city", distance: 900, glow: reveal(power, { order: "skies/far_power" }) }),
      skyStrip({
        image: "skies/near_city",                 // near_city.png, near_city_e.png
        distance: 240,                            // metres; absent: no parallax
        glow: [
          reveal(power, { order: "skies/near_power", edge: "stutter" }),
          cycle({ map: "skies/near_life", seconds: 280 }),
        ],
        presence: reveal(tower, { order: "skies/near_fall" }),
      }),
      skyStrip({ image: "skies/dust", distance: 200, arc: 90, facing: 17, presence: reveal(dust, { order: "skies/dust_rise" }) }),
    ],
  }),
});

// skies.ts, at the mod root
import { rooftop } from "./skies/rooftop";
export default [rooftop];
```

`materials.toml` links a texture to a sky by name:

```toml
["sky/rooftop_night"]
sky = "rooftop_night"
```

A level script moves the controls:

```ts
import { defineReaction, wait } from "postretro";
import { playSound, screenShake } from "postretro/ui";
import { rooftop } from "../skies/rooftop";

export function setupLevel(_ctx: unknown) {
  return {
    reactions: [
      defineReaction("transformerDestroyed", rooftop.set({ power: 0 }, { periodMs: 6000 })),
      defineReaction("towerFalls", { sequence: [
        rooftop.set({ tower: 0 }, { periodMs: 4000 }),
        playSound("collapse"),
        screenShake(8, 1500),
        wait(900),
        rooftop.set({ dust: 1 }, { periodMs: 4000 }),
        wait(1600),
        rooftop.set({ clouds: 0 }, { periodMs: 10000 }),
        wait(3500),
        rooftop.set({ dust: 0 }, { periodMs: 8000 }),
      ] }),
      defineReaction("lightning", rooftop.sweep("strike", { periodMs: 400 })),
    ],
  };
}
```

- `build` runs once, inside `defineSky`. It receives one value per declared control; its result is stored as plain data, with controls by name.
- Order and cycle maps are grayscale PNGs with alpha. A transparent texel is outside the effect.
- `reveal(control, { order?, edge? })`: a texel is on while the control has not fallen past its place in the order. `edge`: `"stutter"`, `"fade"` or `"cut"`; default `"cut"`.
- On a plane, an order map covers `span` metres of sky, centred in the direction `facing`; outside it, texels go last. Default: the whole plane, overhead.
- `sweep(control, { order, width })`: only texels the control is passing are on. A list of maps gives one per sweep.
- `cycle({ map, seconds, share? })`: a texel is on for `share` of each cycle, default 0.8, starting at its painted place in it.
- `ramp(control, at0, at1)`: a number that follows a control. Taken by `speed` and light `strength`.
- An array of bindings is on where all of them are.
- `sky.set(values, { periodMs? })` ramps each named control from its current value; absent `periodMs` lands at once. `sky.sweep(control, { periodMs })` runs it from 0 to 1 and rests it at 0. Each returns one step.
- A control the sky does not declare is a type error in `build`, `set` and `sweep`, and warns and drops at load. A part refuses a plain string where it wants a control.

## Acceptance

### Automated
**Faces and build**
- [ ] A room sealed on one side only by a sky face builds without a leak; its walls keep their faces.
- [ ] A brush with one sky side and five brick sides lights, charts and draws its brick sides as before.
- [ ] Movement, a hitscan shot, a projectile, splash and an NPC's sightline all stop at a sky face. The shot and the projectile leave no impact on any peer.
- [ ] A missing sky, a script that throws, an unknown layer kind, a missing image, an undeclared control and a value out of range each finish the build, warn with the names Decisions asks for, and leave the result Decisions names.
- [ ] A throw in the mod's start script leaves its skies building.
- [ ] One sky module gives identical data in the build and in the engine, in TypeScript and in Luau.
- [ ] A level whose sky images pass the bound drops the sky that crosses it. The compiler's peak stays within the bound; the loader's stays within the stored section plus one decoded image, and nothing remains after upload.
- [ ] An image shared by two layers and two skies is stored once and counts once.
- [ ] A zstd build and a raw build of one level draw the same frame.
- [ ] A level with no sky bakes the same bytes as before, apart from the class table's version.
- [ ] Editing a token a sky imports, or any of its images, rebuilds that sky. Editing an unused sky, or a comment, rebuilds nothing.
- [ ] In a development build, saving a token changes the running sky with controls kept, and warns when baked light is stale. A release build evaluates no sky.
- [ ] Every sky image reaches the shader exactly as authored; in order and cycle maps painted white and the shade below it may share a value, and transparent stays distinct from both.
- [ ] A cut-short image, a flipped byte, and a declared size the stored bytes cannot reach each drop that layer with a warning, and allocate nothing large.
- [ ] A frame drawn with skipping equals one drawn without it: at rest, mid-drift, mid-collapse, mid-strike over clear sky, at the horizon fade, at an image's wrap, and in the water mirror.
- [ ] In the example's near skyline, buildings that cannot fall count as solid and the falling tower does not.

**Sun**
- [ ] A floor under a sky ceiling is lit by the sun; under a brick ceiling it is dark; and it is lit with a solid room built above the sky face.
- [ ] A brush between the floor and the sky face casts its shadow.
- [ ] A point light beyond a sky face lights nothing through it.
- [ ] Lightmap, probes, movers' probes and billboard scatter agree on each row above.

**Texels** (shader against a CPU reference, by readback)
- [ ] With a control at 1 every texel it reveals is on; at 0 every painted texel is off; between, exactly those the painted order leaves, for glow and for presence. A sweep shows nothing at 0 and nothing at 1.
- [ ] A transparent texel stays on under `reveal` and `cycle` at every value, and never lights under `sweep`. With the example's tower at 0, every other building stands.
- [ ] A texel whose presence is gone shows the layer behind it, and its glow is gone with it.
- [ ] Two bindings on one glow light a texel only where both do.
- [ ] A plane's order map stays put while its clouds drift; a strip's moves with its image.
- [ ] A speed that follows a control changes pace without the pattern jumping.
- [ ] Between a texel painted black and one painted white, no pixel shows a state belonging to an order between them.
- [ ] Texels painted with the same order and cycle values change on the same frame, stutter included.
- [ ] All pixels of one cloud texel get one light value.
- [ ] After drift by half a cell, cell edges have not moved.
- [ ] A drifting strip scrolls with the wind at its centre for facings all round the compass, and stands still where the wind blows straight along its facing. A drifting strip over 180° warns and stands still.

**Control**
- [ ] The Scripting surface example builds and runs, in TypeScript and in Luau. A misspelled control fails the type tests in a definition and in `set`.
- [ ] One reaction that moves three controls with waits lands each on the host's timeline on every peer.
- [ ] Two ramps on one control in one tick: the later wins, from the value at that tick. A zero `periodMs` lands at once.
- [ ] A client that joins mid-ramp and one that joins after it both show the host's value. A client's own call changes nothing.
- [ ] A level restart during a ramp starts at authored values on every peer.
- [ ] Across a seamless seam a half-finished blackout goes on where both levels show that sky; into a level with another sky it does not.
- [ ] Limiter on: a control toggled every tick flashes at most three times in any second, and sweeps fired every tick start at most three. Limiter off: both pass unchanged. The replicated value is the script's in both.

**Second stride**
- [ ] First stride: a capture ray that meets a sky face stores a miss's distance and black.
- [ ] A white room open to a red sky takes red bounce light; with a black sky the bake equals the first stride's.
- [ ] A baked reflection of a sky face holds the sky's colour in that direction, and does not shift as the viewer crosses the room.
- [ ] With a control at each end, sky light in the room matches a bake made at that value.
- [ ] Changing a sky's colours rebakes light; changing only its speed does not.

### Manual
- [ ] The rooftop level matches `mockup.html` at its defaults: drift, stepped light, cloud banks between towers, window life (owner's eye).
- [ ] The collapse matches the mockup: the tower crumbles from the top, dust rises and settles, clouds open outward from it, stars show.
- [ ] The blackout spreads out from the power plant, each window stutters, and the glow under the clouds dies with it.
- [ ] Lightning runs along the clouds and does not white out the sky.
- [ ] Still water and glossy floors show the on-screen sky in the right place as the camera moves. Second stride: so does what the baked reflection supplies.
- [ ] No shimmer or crawl at the horizon while walking.
- [ ] Two machines: a blackout started on one is seen on the other; a late joiner sees it finished.
- [ ] Measure and report GPU time with the sky filling the screen, at one, four and all example layers, with skipping on and off, on the GTX 1660 Super and the Mac, at the owner's usual resolutions.
- [ ] Measure and report the example sky's image bytes, decoded and stored, and its load time.
- [ ] Second stride: measure and report bake time and level size on the rooftop level, before and after, and per control.

## Path
- **First slice:** one sky face, one hard-coded plane and one ordered strip, drawn in the forward pass and timed on the Mac. It tests the riskiest assumption: that several layers, each reading the texels round a pixel, are affordable over a full screen.
- **If the first slice is too slow:** light each sky texel once into a cache and let its pixels share the result.
- **Image codec:** `coded_plane.rs`: `store_plane`, `max_decoded_len` before allocating, `decode_plane`. `--section-codec raw` should cover the section, and its memo key folds `CodecIdentity`, as id 22's does.
- **Skip map:** a pixel blends the texels round it, so test every tile they touch. Look a plane up in its drifting pattern. A sweep's map is fixed in the sky instead, so a plane with one skips empty tiles only while the sweep rests. A strip's fill below its bottom row takes that row's class.
- **Drawing order for skipping:** find the nearest solid layer first, then draw from there forward.
- **Second stride's light:** the probe share table and `AnimatedDirectShDeltaVolumes` are the two precedents for a baked term scaled live.
- **Rival shapes:** one full-screen sky behind everything pays for hidden pixels and allows one sky a level; a second scene rendered from a sky camera brings a second visibility walk (`research.md` §2).
- **Sweep:** `ForwardGlossySweeps` and `see-through-surfaces`' class sweeps are the precedent. The planar mirror has its own bucket runs.
- **Sun rays:** `segment_clear_remembering` stops at any hit, not the nearest. Cut a sun segment at its nearest sky hit, leave sky faces out of its occluders, and the remembered occluder stays valid. Sun callers are the ones that branch on `LightType::Directional`.
- **Reading skies:** `scripts-build` evaluates `setupLevel` today for light membership (`light_membership.rs`); a second mode evaluates the sky module and writes versioned JSON. Its Luau prelude is a hand-kept mirror of the engine's, so the parity row matters. Cache keys take the evaluated data and image bytes, never script text.
- **Live preview:** level scripts do not reload, so the engine evaluates the sky module itself, as the staged manifest path does.
- **Control state:** `setGhostAudio` end to end: SDK constructor, host-tick apply, level-scoped envelope record, client rebase on change only.
- **Flash limits:** `ValueClamp` fits `set`. It would play a sweep backwards at its reset, so sweeps need a counter over `FlashWindow`.
- **Speed:** integrate drift from the replicated ramp. Multiplying time by a changing speed makes the pattern jump.
- **Impacts:** `see-through-surfaces` gives world hits a per-triangle rule; the no-impact fact sits beside it.
- **Charts:** a sky face needs no lightmap chart. Skipping it saves pool space and touches every pass that expects one chart a face.
- **Example sky**, from the owner's picks. Back to front: stars; high deck (780 m, 8 m texels, 3 m/s); main deck (300 m, 4.5 m texels, 8 m/s, lightning); far skyline (900 m); far bank (5 m/s); near skyline (240 m, 280 s cycle); signs; near bank (3 m/s). Blackout order runs out from the power plant.

## Open questions
- **A1.** How does a layer say what a control does: bindings on the property (`glow: reveal(power)`, proposed), or flat keys on the layer? — owner — **blocks build**
- **A2.** How do parts get a control: `defineSky` hands them out to `build` (proposed), layers name them by string, or an author creates them apart from a sky? — owner — **blocks build**
- **A3.** Where are skies registered: `skies.ts` alone at the mod root (proposed), or also in `defineMod`, as fluids are? — owner — **blocks build**
- **A4.** Does the sky own its verbs, `rooftop.set(...)` (proposed), or is there one `setSky({ sky, ... })`? — owner — **blocks build**
- **A5.** The words themselves: `build`, `reveal`, `sweep`, `cycle`, `ramp`, `presence`, `controls`, `skyPlane`, `skyStrip` — owner — **blocks build**
- **A6.** How does an artist paint "never"? Transparent in the map (proposed), or white held back to mean it? — owner — **blocks build**
- **A7.** What colour is lightning, and does it light the cloud round it as in the mockup? Nothing in the API says. Proposed: a `color` on `sweep`, white by default, that also lights nearby cloud texels. — owner — **blocks build**
- Do the claims of US10380790B2 / EP3238179A1 (window lighting) and US9582929B2 (sky lighting) read on this design? No claim text was reachable when `ip-check.md` was written — owner: owner, once the claims are read — **blocks build**
- The skip map's tile size — **delegated**; 8 texels is assumed in Wire format, and the first slice's timing settles it.
- Whether sky faces drop their lightmap chart in the first stride — **delegated**.
- The horizon fade's start and width — **delegated**, tuned against the manual row.

## Boundary inventory

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| texture's sky | `MaterialEntry.sky` | `sky` in `materials.toml` | n/a | n/a | none |
| sky definition | shared descriptor | camelCase JSON from the build helper | `defineSky`, module `postretro/sky` | same | none |
| sky list | shared descriptor | JSON array | default export of `skies.ts` | returned table of `skies.luau` | none |
| layer | closed enum | `kind`: `"plane"`, `"strip"`; u8 0, 1 | `skyPlane`, `skyStrip` | same | none |
| binding | closed enum | `bind`: `"reveal"`, `"sweep"`, `"cycle"`, `"ramp"`; u8 0 to 3 | `reveal`, `sweep`, `cycle`, `ramp` | same | none |
| edge | closed enum | `"stutter"`, `"fade"`, `"cut"`; u8 0, 1, 2 | same strings | same strings | none |
| control verbs | system reactions | `"setSkyControls"`, `"sweepSkyControl"` | `sky.set`, `sky.sweep` | same | none |
| surface class | class 3 | id 64, `u8` 3 | n/a | n/a | none |

## Wire format
**SurfaceClass (id 64), next version.** Class 3 is sky, with rules 0. The loader refuses a class above 3.

**Sky, id 65.** Absent when no drawn face is sky. Mirrors the Emissive section's shape: a versioned header, then per-texture records in TextureNames order.
- Little-endian; unsigned unless named; `f32` finite. `u16` version, an exact-match epoch.
- `u16` sky count, at least 1. Then per sky: name (`u16` byte length, UTF-8), backdrop, wind, moon and city glow; `u8` control count and each control's name and start value; `u8` layer count and layers in draw order; an empty list is a zero count.
- A driven number is a `u8` control index, 255 for none, then `f32` at 0 and `f32` at 1; with no control the two are equal.
- Per layer: `u8` kind, the kind's numbers, speed as a driven number, then two binding lists, glow and presence, each a `u8` count. A binding is `u8` type, `u8` control index with 255 for none, `u8` edge, its numbers, and a `u8` count of image indices. A strip's scroll is stored signed, as the build resolved it. An absent `distance` stores 0.
- Then one image table for the level: `u16` count, then per image `u8` format, `u16` width, `u16` height, `u32` codec (0 raw, 1 zstd), `u32` stored length, then the stored bytes. Raw length follows from format and size. Texels are tightly packed, no mips. Colour and glow are RGBA8 sRGB, normals RG8, order and cycle R8, where 255 is transparent and painted white is stored as 254. Bindings and layers name images by `u16` index, with 65535 for absent; colour may not be absent.
- Each layer ends with its skip map, sized by its colour image: one `u8` per tile of 8 by 8 texels, rounded up at the edges, row-major from the image's top left. 0 is mixed, 1 empty, 2 solid. The loader refuses another value.
- `u32` texture map count, equal to the number of class 3 textures: `u32` texture index, `u16` sky index, ascending.
- The loader refuses a level whose class 3 textures and this map disagree.

**Snapshot envelope.** One level-scoped record of controls a script has set, mirroring the ghost-audio record: sky index, control index, `u8` set or sweep, ramp start value, target, host start time, period. A sweep's map is picked from its start time, so every peer draws the same one. Empty when none is set. Takes a `SNAPSHOT_VERSION` bump.
