# E16--particle-effects

Brief · resumable · Epic 16 · reads: `context/lib/entity_model.md` §1, §2, §8 · `context/lib/rendering_pipeline.md` §4 (Billboard direct scatter), §7.3a, §7.4, §7.5, §7.9 · `context/lib/networking.md` §Presentation events vs. replicated state, §Ownership and identity maps · `context/lib/scripting.md` §2, §10.1, §12 · `context/lib/resource_management.md` §1.3, §3, §6 · `context/lib/testing_guide.md` §Resource bounds · `context/lib/player_options.md` §4 · read at 1ccedf295

**Sequence:** builds after `done/see-through-surfaces` (passed surfaces draw no impact), on `done/E20--scripted-run-capture` (one presentation step). `ready/E20--scripted-run-video` and `ready/E16--melee` meet this one: whichever lands later converts its particle poses or impact contacts. `research.md` holds derivation and surface rivals; `spike.md`, measured costs.

## Problem
Requested capability (owner, 2026-12-25): billboard emitters assume smoke, and mods need gore, impacts, debris and energy from the same system. Today every sprite adds light, so dark blood cannot be drawn. An authored `color` never reaches the GPU. Every contact throws one built-in burst whose sprite art does not exist. Particles pass through walls, and no script can fire a burst at a point. Highlights reflect light back at the camera, where airborne matter should glow with light passing through it. When this is done, a mod names an effect once, builds it from layers, and uses it for impacts, deaths, statuses, trails and map emitters. A bullet draws blood from a body and chips from concrete, on every peer. Solid pieces cover what is behind them and land on the world. Smoke glows when the light is behind it. All of it reads as pixel art in smooth motion.

## Decisions
Placement: simulation, collision, lighting, the pixel look and budgets are engine mechanism. Which effects exist, and what throws them, is mod content over engine defaults.

**Effects**
- **One named definition** (owner). An effect is a list of layers, registered in the manifest and referenced by handle, or by name from a map. It replaces the emitter component's fields, the trail's fields, the status emitter and the built-in impact burst, with no alias. `emitter()` and its presets go. Every consumer converts in the same change, dev maps included.
- **Effects and surfaces resolve on each machine by name**, as fluids' presentation and ghost styles do. They enter no digest.
- **A bad effect is dropped, not fatal.** A malformed layer drops its whole effect with a warning naming the key path; the rest of the manifest stands, as for ghost styles. A name this machine lacks, dropped or never listed, warns once and draws nothing.
- **Engine defaults ship** (owner): sparks, dust, chips and blood, with placeholder sprites under the engine's own content, and surfaces that throw them. A mod redirects one through `impact` or `surfaces` and leaves the rest. Their registered names carry the `@postretro.` prefix, as the engine's factions do (owner), which mods are refused, so a mod's own `blood` replaces nothing by accident.
- **An effect's layers can be read and copied** (owner). `defaultParticles.blood.layers` hands a mod the layers to edit into an effect of its own. The engine's sprites are drawn in greys and take their hue from `color`, so a copy can recolour them.
- **Each layer keeps its own time** (owner). `delayMs` holds a layer back; `durationMs`, counted from the end of that delay, ends its `rate`. The delay runs from the throw, or from when the emitter is first drawn. An emitter's `rate` with no `durationMs` runs on; in a thrown effect that `rate` is skipped with one warning, and the layer's `burst` and the other layers still throw (owner).
- **An emitter's time stops while it is hidden**, a status's included, and goes on once it is shown (owner). At rate scale 0 it runs on, and a burst that falls due still throws: the scale is over rates alone.
- **A particle's age counts from the moment it was thrown**, not from the frame that first draws it (owner). So a hit late in a slow frame still shows its sparks.
- **A throw stands alone once made.** It keeps its point, direction and layers until its last layer ends, whatever happens to its source; a level unload ends it. Thrown layers not yet finished, waiting or running, are held to a fixed limit, past which new ones drop with a warning (owner).
- **A running emitter changes by rate alone** (owner). `setEmitterRate` takes a scale over the authored rates. Billboard `setSpinRate` and spin tweens go: each particle draws its spin at spawn, which ends the one live value in `entity_model.md` §8.
- **Every source has a way out, and `direction: "normal"`, the default, follows it** (owner). That is a surface's normal, the top of an emitter's entity, or the back of a projectile in flight; a throw with none of these goes up. `"up"` is always the world's. A vector follows the axes of the emitter's entity, and the world's for a trail or a throw; only its direction counts, and all zeros is malformed (owner). On an emitter or a trail, `"shot"` and `"reflect"` act as `"normal"` (owner).
- **A layer's `inheritVelocity` passes on a share of the source's velocity.**
- **The dev rocket launcher is the showcase** (owner). Its smoke trail is one effect. Its blast is another, layered as fire, smoke and debris, which the weapon's `impact` adds to every target. Its flight light, impact light and exhaust glow are not particles and stay as they are. A shot's `projectileSize` scales the body and never the trail, as today.

**Two blends** (owner)
- **Additive layers add light; cutout layers cover.** Additive ones blend as today. Cutout ones cut at half alpha at the art's full size, write depth and blend nothing, so neither needs a sort.
- **Cutout layers draw with the opaque scene**: after world, movers and meshes, before anything that reads scene depth or colour for ghosts, water, reflections or fog. So water and fog cover them, and screen-space reflections show them. The planar mirror draws both blends.
- **Distance neither thins a cutout sprite nor dims an additive one.**

**Light**
- **Additive layers scatter light forward** (owner). They brighten as the eye looks toward a light through it, by fog's Henyey-Greenstein shape and its 0–100 `scatter_bias` scale. A bias of 0 is today's flat light. The highlights of `rendering_pipeline.md` §7.4 leave additive layers, normal map or not.
- **Cutout layers glint** when their sprite ships a normal map, as the shimmer model does today.
- **The bake sets brightness; the light list sets only direction.** Each sprite resolves one baked-light direction at its centre, from the static lights in range, blocked or not, and applies it to the baked scatter it already samples. A sprite the bake leaves dark neither glows nor glints. An animated light counts at its live brightness, so a dark one pulls nothing (owner). Runtime lights use their own directions.
- **Accepted limits:** where a lit and a blocked light overlap, the direction leans toward the blocked one. An area light or a bake-only light has no record in the list, so its light stays flat. An SDF-shadowed static light has no baked scatter, so it stops reaching sprites (owner).
- **`color` and `emissive` work.** Tint, emissive strength and their curves reach the screen on both blends, so molten metal can stop glowing and stay in view (owner).
- **Each `…OverLifetime` curve multiplies the field it names**, sampled evenly from birth to death. `opacityOverLifetime` has no such field and is the share itself.
- **Layer `emissive` and scripted throws ship outside the flash limiter** (owner). This is an exemption from `ready/E23--accessibility` I2, which counts any unclamped luminance source as a violation. `drafts/E23--photosensitivity-source-floor` takes both, and sprite animation, into the one budget it plans.

**The pixel look** (owner: the default, with an opt-out per layer)
- **Sprite pixels keep one world size.** The mod-wide `render.pixelsPerMeter` sets it, and voxel models read it too (owner; `drafts/voxel-models`). Whichever builds first adds the setting. A sprite larger or smaller than its art is redrawn on that grid, so a growing puff gains pixels and its pixels never grow.
- **Rotation, frames and growth step; position never does.** A particle leaves by losing whole pixels, not by fading: `opacityOverLifetime` is the share of the sprite's pixels drawn, each at full strength (owner). So a cutout layer at a low share draws dark, stippled smoke.
- **`stretchMs` draws a particle as a streak**, that much of its travel long, on the same pixel grid and at stepped angles (owner). Faster particles draw longer. A streak's angle is its travel's, so `rotationDegrees` and spin do nothing to it.
- **`pixelLook: false`** on a layer scales and turns it smoothly, and fades an additive one by brightness.

**Motion and collision**
- **Random draws repeat.** A burst draws the same values on every run and at every frame rate, so captures repeat; two throws at one hit differ (owner). A pair in `color` gives each particle one shade between the two (owner).
- **`spawnArea` starts particles across a sphere or a box instead of a point** (owner), filled evenly. The box turns with an emitter's entity. None starts behind the surface a throw struck. For a colliding layer the step from the source to the start is part of the path, so none starts beyond a wall.
- **Collision is per layer: die, stick or bounce; omitted, a particle passes through.** Its path is traced in stages, each shortly before the particle flies it, against the world and the movers' poses at that moment (owner). A mover that crosses a stretch already traced is missed.
- **A player option, particle quality, limits the collision casts in a rendered frame** (owner): low, medium or high, high by default. The limit is per frame, not per tick, since a machine that falls behind runs several ticks in one frame. It joins the graphics tiers of `player_options.md` §4 as an exception: tiers there are never correctness switches, and a path that restores a known defect gets no option, while here a lower tier lets more debris pass through walls at a crowded moment. Particles are cosmetic, and each peer may differ.
- **Past the limit, the least noticeable particles lose collision first** (owner). Near, visible and cutout pieces keep it longest. Losing collision never removes a particle.
- **Nothing sticks to a mover.** A piece that meets one ends there, since the mover may leave it hanging.
- **A landing knows its point, normal and surface.** The stains brief reads it; this one draws no mark.
- **Budgets split by blend**, inside the existing global budget, so blood cannot starve sparks. At the cutout budget, the longest-settled piece leaves for each new one. This diverges from `entity_model.md` §8, "live particles are never evicted", for settled cutout pieces only. Otherwise new spawns drop, as today.

**What a hit throws**
- **The target picks** (owner). A body throws its descriptor's effect, else the body default. A world surface or mover throws its declared surface's effect, else the surface default. `false` throws nothing.
- **A surface is declared once, and every response to a hit joins it** (owner). It names the textures it covers and holds an `impact` block; bodies and the mod defaults take the same block, and a weapon's wraps each entry in `add` or `replace`. This brief builds only `particles`.
- **What was hit and the damage type that hit it pick the throw** (owner). The damage type is the shot's own, a mode's override included, or the mod's default type when the weapon names none (owner). The firing client reads it from its own descriptor of the weapon and mode, as it does sounds and glow (owner). An `impact` block names a response for any hit and, under `byDamageType`, one for each type that differs. A type with no row takes the block's any-hit response. A row naming an unregistered type warns and is dropped.
- **A texture belongs to the surface whose entry starts its name**, collection folder dropped, letter case ignored. The longest entry wins, and a mod's beats the engine's at equal length. This diverges from the material prefix, which ends at the first underscore; shading keeps that prefix.
- **The weapon may add an effect or replace the target's** (owner), for weapon-made contacts only. `add` is what the shot brings to every target. `replace` beats a damage-type row too.
- **One burst per contact on every peer, spawned locally, stays** (`networking.md`). Each peer reads what was hit from its own data: the contact's entity or the cue's target for a body, its own collision geometry at the contact for a surface.
- **The weapon cue names the weapon and the damage type** (owner), frozen at the shot as sounds are. Each peer reads that weapon's own descriptor, never the weapon in the shooter's hand, for the burst and for the weapon glow a shot warms (owner).
- **A peer remembers what a body was after the body is gone** (owner), for as long as a contact may still name it. A named body the peer never knew throws the body default; a contact that names no body and meets no surface throws the surface default.
- **A burst knows its shot's direction**, so a layer can spray along the shot, back off the surface or bounce off it. A contact with no direction uses the surface normal.
- **Impact policies and reactions can throw an effect.** A policy throws at the hit's point, else the target's centre. A reaction throws at its event's emitter; a shot's impact event throws at each of its contacts (owner). A policy's throw goes to every peer. A reaction takes an `audience`, and without one reaches whom `playSound` would (owner).
- **The engine reports what each texture throws** (owner). At level install, and after a reload that changes a surface or an impact default, it lists every texture in the level with its surface, and the textures no surface claims, in the log and as a typed event. An author, or an agent who cannot see the burst, then finds a wrong match.

**Assets**
- **An effect's sprite is a collection folder**, one frame or many, at any depth under a texture root (owner). `gore/blood_drop` names the folder `textures/gore/blood_drop/`, whose frames are `blood_drop_00.png` and on. Letter case counts in neither the name nor the files (owner). This diverges from `resource_management.md` §1.3, whose example names its frames apart from their folder. The build bakes every collection it finds in the mod and engine texture roots, since a map no longer names its sprites. Every registered effect's sprites load at level install, so none falls back to another sprite.
- **A mod's collection replaces the engine's of the same name**, whole (owner). So a mod can redraw a default effect by its sprite alone. Frames and maps from the two never mix, and a mod folder with no matching frame replaces nothing.
- **A sprite name is a string, checked when the mod loads** (owner), and again after a script reload. A layer whose name finds no folder with matching frames, the mod's or the engine's, warns then with its effect, its layer and the closest folder name. That layer draws nothing; the effect's other layers still throw.

**Not doing**
- Stains, bullet marks and 3D chips: the next brief (owner).
- Sub-emitters and dripping trails, turbulence, soft particles: each can join later as a layer field.
- Particles locked to a moving source or a model socket, as a shield or an aura needs: `inheritVelocity` covers steady motion, and a layer field can add the rest without breaking a mod.
- Lights inside an effect: projectile impact lights and light components exist.
- A player gore setting: its own brief. A mod turns gore off with `false`.
- Smoothly blended dark smoke: it needs a sort.
- Bursts scaled by damage, or by hit zone: no cue carries either, and an impact policy can already gate on damage.
- Projectile bodies: they stay on their own sprite path.
- Bursts for splash victims, mover crush and status ticks: a blast already throws at its own contact, and a policy can throw for the rest.
- Bursts for enemy contact attacks: they have no contact point until `ready/E16--melee` replaces them with strikes.

### Scripting surface
```ts
import { activation, defaultParticles, defineDamageType, defineEntity, defineImpactEvent, defineMod, defineParticles, defineSurface } from "postretro";

export const robotHit = defineParticles("robotHit", [
  {
    blend: "cutout", sprite: "bolt_scrap",
    burst: [4, 7], lifetimeMs: [900, 1600],
    speed: [3, 7], direction: "reflect", spreadDegrees: 35, // half-angle, as a weapon's; 180 is every way
    gravityScale: 1, drag: 0.2,
    collide: { bounce: 0.4 }, // or "die" | "stick"
    rotationDegrees: [0, 360], spinDegreesPerSecond: [-540, 540], frames: "random",
  },
  {
    blend: "additive", sprite: "spark",
    burst: 12, lifetimeMs: [120, 260],
    speed: [6, 12], spreadDegrees: 60, gravityScale: 1,
    stretchMs: 30, // drawn this much travel long
    colorOverLifetime: [[1, 0.9, 0.5], [1, 0.3, 0.05]], emissive: 3,
  },
]);

export const ventSmoke = defineParticles("ventSmoke", [
  {
    blend: "additive", sprite: "smoke_puff",
    rate: 6, lifetimeMs: 3000,
    spawnArea: { box: [1.2, 0, 0.4] }, // metres, side to side; or { radius: 0.5 }
    speed: 0.5, spreadDegrees: 12, gravityScale: -0.2, drag: 0.5,
    rotationDegrees: [0, 360],
    size: 1, sizeOverLifetime: [0.3, 1.5], // metres, then multiples of it; no size keeps the art's own
    opacityOverLifetime: [0, 0.8, 0.6, 0],
    scatterBias: 70,
  },
]);

export const rocketSmoke = defineParticles("rocketSmoke", [
  { // leaves by the back of the rocket
    blend: "additive", sprite: "smoke_puff", rate: 60, lifetimeMs: 1750,
    speed: 0.9, spreadDegrees: 100, drag: 1, rotationDegrees: [0, 360],
    size: 2.5, sizeOverLifetime: [0.13, 0.64, 0.8, 0.9, 1], opacityOverLifetime: [0.9, 0.3, 0],
    inheritVelocity: 0, // the default; 0.5 passes on half the source's speed
  },
]);

export const rocketBlast = defineParticles("rocketBlast", [
  {
    blend: "additive", sprite: "fire_puff", burst: 14, lifetimeMs: [180, 320],
    spawnArea: { radius: 0.6 }, speed: [2, 6], spreadDegrees: 180, size: [0.8, 1.6],
    emissive: 4, emissiveOverLifetime: [1, 0.4, 0],
    frames: "overLifetime", // the default, once through; or "random", or { fps: 12 }
  },
  { // smoke follows the fire, for half a second
    blend: "additive", sprite: "smoke_puff", delayMs: 120, rate: 40, durationMs: 500,
    lifetimeMs: [1200, 2200], spawnArea: { radius: 1 }, speed: [0.5, 1.5],
    direction: "up", spreadDegrees: 50, size: [1, 2], color: [[0.5, 0.5, 0.5], [0.9, 0.85, 0.8]],
  },
  {
    blend: "cutout", sprite: "molten_drop", burst: [10, 16], lifetimeMs: [900, 1800],
    speed: [5, 11], spreadDegrees: 70, gravityScale: 1, collide: "stick",
    emissive: 2, emissiveOverLifetime: [1, 0], // cools and stays in view
  },
]);

// Anyone's layers can be copied and changed.
export const alienBlood = defineParticles("alienBlood",
  defaultParticles.blood.layers.map((layer) => ({ ...layer, color: [0.3, 1, 0.2] as const })));

export const plasma = defineDamageType("plasma", { health: 1.5 });

export const metal = defineSurface("metal", {
  textures: ["metal", "Metal-Panel"], // how a texture's name starts; the longest match wins
  impact: {
    particles: defaultParticles.sparks, // any hit; `false` throws nothing
    byDamageType: { plasma: { particles: robotHit } }, // keyed as `resist` is
  },
});

export const robot = defineEntity({
  canonicalName: "robot",
  components: {
    health: { max: 60, impact: { particles: robotHit } },
    emitter: { particles: ventSmoke },
  },
});

export const alien = defineEntity({
  canonicalName: "alien",
  components: { health: { max: 40, impact: { particles: alienBlood } } },
});

export const plasmaRocket = defineEntity({
  canonicalName: "plasma_rocket",
  components: {
    weapon: {
      resolution: "projectile", damage: 36, damageType: plasma, range: 128,
      primary: { trigger: "press", recoveryMs: 750, steps: [activation.shot()] },
      projectile: {
        speed: 30, radius: 0.25, lifetimeMs: 4000,
        visual: { body: { kind: "model", model: "models/rocket.gltf" }, trail: rocketSmoke },
      },
      splash: { radius: 5 },
      impact: { particles: { add: rocketBlast } }, // or { replace: rocketBlast }
    },
  },
});

// Overkill bursts the body.
export const overkill = defineImpactEvent({ tag: "robot" }, ({ target }) => [
  { when: target.healthAfter.le(-40), do: [target.spawnParticles(robotHit), target.despawn()] },
]);

export default defineMod({
  id: "example", name: "Example", version: "1.0.0",
  entities: [robot, alien, plasmaRocket],
  events: [overkill],
  damageTypes: [plasma],
  particles: [robotHit, ventSmoke, rocketSmoke, rocketBlast, alienBlood],
  surfaces: [metal],
  impact: { // each key is optional; an omitted one keeps the engine's
    surface: { particles: defaultParticles.dust }, // a texture no surface claims
    body: { particles: defaultParticles.blood }, // a body that names none
  },
  render: { pixelsPerMeter: 32 },
});
```
A layer needs `blend`, `sprite`, `lifetimeMs`, and `burst`, `rate` or both. Of the rest, an omitted number is 0, except `size`, which keeps the art's own, `durationMs`, which sets no end, and `scatterBias`, whose default is tuned. An omitted `color` is white, an omitted curve is flat, and `pixelLook` is on unless a layer sets it `false`.

`lifetimeMs`, `speed`, `size`, `gravityScale`, `drag`, `rotationDegrees`, `spinDegreesPerSecond` and `emissive` take one value or a `[min, max]` pair, drawn for each particle. `burst` and `delayMs` take a pair too, drawn once for each throw or emitter. Every other number takes one value. `direction` also takes `"shot"` and a vector, `[x, y, z]`.

A reaction throws an effect with `spawnParticles(robotHit, { at: on.emitter })`, exported from `postretro`; `at` is required and `audience` optional. `defaultParticles` holds `sparks`, `dust`, `chips` and `blood`. A map's `billboard_emitter` keeps its classname and takes `particles "ventSmoke"`, `rate_scale` and `angles`.

## Acceptance

### Automated
Effects
- [ ] The surface example loads in TypeScript and in its Luau mirror, and throws each effect it names.
- [ ] A malformed field in one layer, a zero `direction` vector among them, drops that effect alone and warns with its key path. An unlisted name warns once however often it is thrown.
- [ ] No removed emitter, trail, spin or preset field parses anywhere, and no dev map or script carries one.
- [ ] A mod that declares no effects throws the engine defaults, and every default's sprite resolves to shipped art. One that sets only the surface default changes it, and bodies still throw the engine's.
- [ ] Rate scale 0 stops an emitter's rates and 1 resumes them, on host and client; live particles finish.
- [ ] A map's `billboard_emitter` throws the effect its `particles` key names, at its `rate_scale`, and a placed entity's `initial_` keys override its descriptor's. One that names no effect draws nothing and warns with its place in the map. A level script reads back the effect's name and the live rate scale.
- [ ] An emitter's bursts and timed rates run once, counted from when it is first drawn. A rate change, hiding and showing, or a reload never runs them again, on a status's emitter as on an entity's (pin P4). Hidden partway through a delay or a timed rate, an emitter goes on from there once shown. At rate scale 0 its time runs on, and a burst that falls due still throws (pin P10).
- [ ] A delayed layer starts its delay after the throw, and a timed rate ends on its duration. A layer with both emits for its whole duration after its delay. Each throws the same particles at two frame rates, and in a stalled frame longer than the whole layer. A delay of 0 is no delay; a duration of 0 is malformed.
- [ ] A thrown rate with no duration emits nothing and warns once; its layer's burst and its effect's other layers throw. The same effect on an emitter runs on.
- [ ] A thrown effect's waiting layer still throws at its own point after its source is gone or a reload edits its effect, and throws the layers it was thrown with. An emitter, a status's or a trail included, throws nothing more once it is gone, its waiting layers included. A level unload drops every waiting layer (pin P9). Past the limit on unfinished thrown layers, new ones drop with a warning and none already waiting or running is lost. Sustained fire of a timed effect stays within it.
- [ ] An effect made from a default's copied layers with one `color` changed draws the default's shapes in that colour, and the default is unchanged.
- [ ] After a reload edits an effect or a surface, the next throw and the next emitted particle use the edit; live particles finish as they were. An effect moved to a sprite this level never loaded draws nothing and warns once, until the next level install (pin P5).
- [ ] A sprite folder that only a registered effect names is baked by the build and draws its own art in play. No map need mention it. The same holds for a folder inside another, and two folders of one name under different parents stay apart. Capitals in the name, the folder or the files change nothing, on a case-sensitive disk too.
- [ ] A mod collection named as an engine one draws in every effect that names it, engine defaults included, and with fewer frames than the engine's shows none of the engine's, nor its normal map. With no such mod folder, or an empty one, the engine's draws.
- [ ] A misspelled sprite name warns when the mod loads, before anything throws the effect, naming the effect, the layer and the nearest folder. A name whose only folder has no matching frame warns too, and a good name does not. The effect's other layers still throw. Correcting the name and reloading the script gives no such warning again; the layer draws from the next level install (pin P5).
- [ ] A client whose effects and surfaces differ from the host's still joins. A thrown name it lacks draws nothing there and warns once. Its own weapons' and bodies' impact blocks decide what it throws, never the host's.
- [ ] Turning an emitter's entity turns its next particles and none already live.

Draw and light. Rows that read pixels run with `POSTRETRO_REQUIRE_GPU` set, so they fail rather than skip with no adapter.
- [ ] A dark cutout sprite in front of a bright wall lowers those pixels. The same art on an additive layer never lowers a pixel.
- [ ] A cutout sprite under water is covered by the surface; one above it covers the surface; one inside fog is fogged by its own depth.
- [ ] Two overlapping cutout sprites draw the same pixels in either spawn order.
- [ ] A cutout sprite covers the same share of its quad, within a tolerance the plan states, at every mip. The same art on an additive layer adds the same light, within that tolerance, at every mip.
- [ ] An additive sprite between eye and light is brighter than with the light behind the eye, for a baked and for a runtime light. At bias 0 the two match.
- [ ] A sprite behind a wall from every static light gets no glow and no glint from them.
- [ ] As one of two animated lights goes dark, the glow turns toward the other.
- [ ] An additive sprite under a directional light brightens as the eye looks up the light's own direction, wherever its entity stands.
- [ ] An SDF-shadowed light beside a baked one neither brightens a sprite nor turns its glow or glint.
- [ ] A lit cutout sprite with a normal map shows a highlight that shifts as the eye moves. The same sprite without the map shows none, and neither does an additive sprite with one.
- [ ] On both blends, changing `color` alone changes the drawn colour, its curve changes it as the particle ages, and `emissive` lights a sprite that no light reaches. A cutout particle whose emissive curve ends at 0 ends lit by the room alone, still covering what is behind it. A pair of colours gives one burst's particles different shades, each between the two.
- [ ] A cutout sprite shows in water's screen-space reflection and in a glossy floor's, at a tier that draws each; an additive one shows in neither. Both show in the planar mirror, where a cutout one covers what is behind it.

Pixel look, under the same setting.
- [ ] A growing sprite covers more grid pixels and each keeps its world size. With `pixelLook: false` the count holds and each grows, the sprite turns through every angle, and an additive one dims without losing pixels. Doubling `pixelsPerMeter` halves a pixel's world size.
- [ ] A particle's rotation takes only stepped values while its position changes on every frame it moves. It starts at its authored angle, and a range starts one burst's particles at different ones.
- [ ] A sprite's frames play once through over each particle's own life, at both ends of a lifetime range; or hold one frame, which differs within a burst; or step at the authored rate, whatever the life.
- [ ] A stretched particle covers more grid pixels along its travel the faster it moves, and its angle takes only stepped values.
- [ ] As its opacity falls at a held size, a particle covers fewer whole pixels and regains none. Each pixel left draws as strongly as at full opacity, on both blends.

Motion
- [ ] A layer that inherits half its source's velocity leaves a moving emitter at half that speed beyond its own; the default inherits none.
- [ ] One run at two frame rates throws bursts with the same particle count, velocities and lifetimes, from contacts, a policy and a reaction alike, delayed and timed layers included. One effect thrown twice at one point on one tick throws two different bursts, and the run repeats both exactly (pin P2).
- [ ] A particle that keeps its collision never draws beyond a static wall, at 20 and at 240 frames a second, dragged and falling. Die, stick and bounce each end or continue it at the wall; an uncolliding one passes through. It holds too across one stalled frame of half a second, with a landing or a bounce inside it, while casts stay under the limit. A piece that has made all its own casts never leaves through the next wall (pin P3).
- [ ] A `spawnArea` fills its sphere or box evenly, and the box turns with its emitter. Thrown at a wall or a floor, no particle starts behind it, and the part in front still fills evenly. In an emitter whose area reaches past a wall, no particle that keeps its collision appears on the far side.
- [ ] A piece that lands on a closed door ends there, and so does one whose untraced stretch a closing door crosses. One thrown past an open door does not.
- [ ] A landing on a wall reports its point, the wall's normal and the wall's declared surface.
- [ ] With the cutout budget full of settled pieces, a new burst lands whole and the longest-settled pieces leave. Sparks thrown in that frame all draw. With it full of pieces still in flight, the new ones drop and none in flight vanishes.
- [ ] Spawning, stepping, landing and expiry allocate nothing per particle once warm.
- [ ] Casts in one rendered frame never pass the chosen tier's limit, however many ticks or bursts it holds. In a crowded frame a lower tier casts less, and changing the tier in play applies without a reload. The tier survives a restart.
- [ ] While the particle budget has room, a crowded frame past the limit still draws every particle of every burst whose life has not ended by then, a stalled frame's many ticks of shotgun fire included. A hit on the last tick of a frame longer than a spark's life still shows its sparks (pin P11). Those that lose collision in a frame are farther, hidden or additive beside those that keep it in that frame, and none regains it (pin P6).
- [ ] In a scripted run past the limit, a capture's bytes stay the same when another capture or a placed camera joins the run, with a player and without one (pin P8).

Hits, on the host, on the firing client and on an observing client alike
- [ ] A hitscan and a projectile each throw the body's effect from a body, the declared effect from a declared surface, and the surface default from an unclaimed texture, exactly once per contact.
- [ ] Of two entries that start one texture's name, the longer wins, in either declaration order. A mod entry equal to an engine one wins. A name that only contains an entry does not match. Letter case and the collection folder change nothing, and one entry covers every numbered variant.
- [ ] Installing a level reports, in the log and as a typed event, each texture with its surface and lists those no surface claims. Adding one entry and reloading reports again, with that texture moved from the second list to the first.
- [ ] A mod effect named with the `@postretro.` prefix is refused with a warning, and one named `blood` leaves the engine's blood in place.
- [ ] A malformed surface is dropped alone with a warning; its textures throw as if it were never declared.
- [ ] A hit on a moving mover throws its face's effect on the firing peer. An observer that cannot resolve the face throws the surface default, never none.
- [ ] `add` throws both effects, `replace` only the weapon's, and `false` on a body throws none unless the weapon adds one.
- [ ] The shot that kills and removes a body throws that body's own effect, hitscan and projectile, enemy and plain prop (pin P1).
- [ ] A contact that names a body the peer has removed throws that body's effect, a client's projectile at a body the host removed first included (pin P7). One that names a body the peer never knew throws the body default. One that names none and meets no surface throws the surface default. Each throws once.
- [ ] What a peer remembers of removed bodies stays bounded through a long run of spawns and kills, and is empty after a level unload, a demotion or a leave.
- [ ] A reaction's throw lands at its event's emitter, once on each machine its audience names and on no other. With no audience, one on an enemy's event shows on every machine. One with no `at` is refused as malformed. At a shot's impact event it throws once per contact.
- [ ] Two damage types on one surface throw their own rows. A third with no row throws the surface's any-hit effect, never the mod default's row. The same holds for a body, and a mod default's own rows and any-hit effect work alike. A row of `false` silences its type alone. A row naming an unregistered type warns and is dropped, and the rest of its block stands.
- [ ] The type is the mode's when the mode overrides it, and the mod's default type when the weapon names none, on a client connected to another machine's host too. A weapon's `replace` beats the type's row and its `add` joins it.
- [ ] A weapon switched away before its shot lands still throws its own `add` and its own damage type's row. An enemy's and a trap's shot do the same. The weapon glow a shot warms is the fired weapon's, on an observer whose shooter has switched too; a shot whose cue names no weapon warms none.
- [ ] Two contacts on one tick throw two bursts, and a `"shot"` layer leaves along the shot on every peer. A `"reflect"` one leaves as the shot would bounce and a `"normal"` one leaves the surface. With no shot direction all three use the normal. A policy's throw at a hit, and a reaction's at a shot's contacts, take these directions too.
- [ ] `"normal"` leaves an emitter by its entity's top, turned with it, and a projectile's trail by the back of its flight, for a sprite and a model body, fired in any direction, from the trail's first particle, on an observer too. `"up"` rises from all of them. A vector turns with an emitter's entity and keeps the world's axes on a trail and a throw, and doubling its length changes nothing. `"shot"` and `"reflect"` match `"normal"` on an emitter and a trail.
- [ ] The dev rocket launcher's trail and blast each come from one named effect, and every sprite they name resolves to art in the dev mod. Its blast throws once per contact, with what it hit throwing its own effect too, and a rocket that expires in flight throws none.
- [ ] A policy that throws and despawns on one hit throws at the hit's point, once per peer, whichever step it lists first. On script damage it throws at the body's centre.

### Manual
- [ ] Owner read in the dev level: smoke with a light behind it glows, and smoke lit from behind the eye does not flash.
- [ ] Owner read of the dev rocket launcher: the trail reads at least as well as it did before the first commit, and the blast reads as fire, then smoke, with debris that cools where it lands.
- [ ] Owner read: blood, chips, sparks and dust each read as pixel art beside the world's textures, in motion and still.
- [ ] Two machines in co-op: each sees blood from bodies and the right burst from metal and concrete, for its own shots and the other's.
- [ ] Owner read of water and glass with gore in front, behind and beneath.
- [ ] Stress map, on the Intel Mac and the GTX 1660 Super, measured and reported: simulation, collection, collision casts at each tier, and GPU time at native resolution, at 10,000 and at full budget, half of it colliding, beside a baseline taken before the first commit at the same live counts, with nothing colliding.

## Path
- **Shape:** two pipelines over one pool and one instance upload. Strongest rival: sorted alpha blending for everything, which gives soft dark smoke and costs the free pool order.
- **First slice:** one cutout layer thrown by one hitscan at a concrete wall, chosen by a declared surface and landing with `stick`. It tests the riskiest pair: draw order against water and fog, and a staged trace that agrees with frame-stepped motion through drag and gravity volumes.
- **Seams:** `spawn_impact_effect_at` and `spawn_impact_effects_for_contacts` are the one chokepoint for bursts; `ImpactParticleRequest` is what must grow. A seed from a burst's effect, point, tick and order within the tick meets the repeat rule. `ParticlePool::spawn_impact` and its permanent blocks retire into ordinary parameter blocks. `ServerPresentationPayload::Command` carries a policy's throw.
- **Nested sprites:** `collection_frame_paths` expects the whole collection name at the start of each frame's file name, so a nested one finds no frames today. The build and the runtime both read through it. The build also knows no engine texture root yet, and an unbaked sprite falls back to its PNG without failing, so give it one and test the baked file.
- **Surface lookup:** `research.md` §What each peer knows about a contact. A projectile contact's point is its sphere's centre, one radius off the surface.
- **Renderer:** `SmokePass::record_draws` uploads from offset 0 and may reallocate, so a second call in a frame overwrites the first. One direction per sprite with live brightness leaves the vertex stage no spare storage buffer (`spike.md` H3). The planar pass attaches depth read-only for sprites. A cut value per mip would hold cutout coverage without touching the baked chain additive sprites share. `SpriteInstance` carries no colour or emissive, and both vary with age; emissive strength is per collection today.
- **Trail axes:** only a model body's entity turns to its flight (`projectile_model_body_rotation`); a sprite body's does not. Take a trail's way out from the flight direction, not the entity.
- **Client's damage type:** the weapon a connected client fires is built from the host's tuning, which leaves the type out. Read it from the client's own descriptor, by weapon and mode name.
- **Frames:** the shader times them by one lifetime per sprite collection, which a lifetime range breaks.
- **Letter case:** `collection_frame_paths` lowercases file names but not the name asked for. The folder must match too, on a case-sensitive disk, where two that differ by case alone need one fixed winner and a warning.
- **Glow:** with the weapon named in the cue, `FrameShots::each` needs no guess, so its `weapon_in_hand` and `HandFirers` retire.
- **Particle age:** a frame drains its bursts, then steps every particle by the frame's whole time. `FrameTiming::running_tick_boundary_secs` already places a tick within its frame.
- **Contacts:** `ImpactContact` carries no shot direction, which a reaction's throw needs.
- **Capture fixture:** Scripted-run capture's determinism fixture carries a spin tween; swap it for a rate change.
- **Split first,** behaviour-preserving, own commit: `render/smoke.rs`, `particle_render.rs`, `emitter_bridge.rs`.

## Boundary inventory

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| Effect handle | named effect in the data registry | `{ kind: "particles", name, layers }`; `layers` is read only from `defineMod`'s list | `defineParticles(name, layers)`; the handle's `layers` is readable | same | `particles` (string) |
| Blend | two-variant enum | `"additive"`, `"cutout"` | `blend` | `blend` | n/a |
| Layer fields | snake_case | camelCase | camelCase; the example fixes the names and values | same | n/a |
| Direction | enum with a vector variant | `"normal"`, `"up"`, `"shot"`, `"reflect"`, `[x, y, z]` | `direction` | `direction` | n/a |
| Spawn area | two-variant enum | `{ radius }`, `{ box: [x, y, z] }`, full side lengths | `spawnArea` | `spawnArea` | n/a |
| Frames | enum | `"overLifetime"`, `"random"`, `{ fps }` | `frames` | `frames` | n/a |
| Emitter component | replaces `BillboardEmitterComponent` fields; the component kind stays `"billboard_emitter"` | `components.emitter` | authored `{ particles, rateScale? }`; `getMapEntities("emitter")` reads back `{ particles, rateScale }`, `particles` as the effect's name | same | `rate_scale` (float, 1), `angles` |
| Surface | named surface in the data registry | `{ kind: "surface", name, textures, impact }` | `defineSurface(name, { textures, impact })`; `impact` is `{ particles, byDamageType? }` | same | n/a |
| Damage-type row | keyed map | camelCase | `impact.byDamageType`: type name to `{ particles }` | same | n/a |
| Engine defaults | reserved prefix | `@postretro.sparks`, `.dust`, `.chips`, `.blood` | `defaultParticles.*`, each a handle with `layers` | same | the same strings |
| Placement overrides | descriptor overrides | n/a | n/a | n/a | `initial_particles`, `initial_rate_scale` |
| Character impact | health descriptor | camelCase | `health.impact`: `{ particles, byDamageType? }`, each effect a handle or `false` | same | n/a |
| Weapon impact | weapon descriptor | camelCase | `weapon.impact.particles`: `{ add }` or `{ replace }` | same | n/a |
| Pixel size | render profile | camelCase | `render.pixelsPerMeter` | same | n/a |
| Particle quality | `PlayerOptions` field | `particle_quality` in `settings.toml`: `low`, `medium`, `high` | `options.particleQuality` | same | n/a |
| Effect and surface lists | manifest | camelCase | `defineMod({ particles, surfaces })` | same | n/a |
| Impact defaults | manifest | camelCase | `defineMod({ impact: { surface, body } })`, each `{ particles, byDamageType? }` | same | n/a |
| Trail, status | projectile, status descriptors | camelCase | `visual.trail`, `presentation.particles`: handle | same | n/a |
| Policy throw | impact effect | `spawnParticles` | `target.spawnParticles(handle)` | same | n/a |
| Reaction throw | system reaction | `spawnParticles` | `spawnParticles(handle, { at, audience? })` | same | n/a |
| Rate reaction | reaction primitive | `setEmitterRate`, `{ scale }` | raw descriptor | same | n/a |

## Wire format
- `PresentationCommand` appends one variant after `ScreenShake`: effect name as a string, then the point, the surface's normal and the shot's direction, each three `f32`, all zeros meaning none for the last two. The receiver drops a non-finite value.
- `WireEmitterState` becomes one `f32`, the rate scale. Its spin fields leave.
- `WeaponCue` appends two optional strings, the weapon's canonical name and the damage type's name, under the cue's existing name bound, on an activate cue and an impact cue alike. The type is the resolved one, the mod's default included. Absent means none. `WeaponCueContact` is unchanged.
- `WIRE_VERSION` and `SNAPSHOT_VERSION` both advance.
- No PRL section changes. Existing maps recompile for the new emitter keys.

## Open questions
- Default pixels per metre, scatter bias, rotation steps and frame rate — **delegated**: tuned against the dev level's textures, then shown to the owner in the manual reads.
- The split of the global budget between blends, how many thrown layers may wait or run at once, casts per colliding particle, and how far ahead a stage traces — **delegated**: set from the stress map and reported.
- Each tier's cast limit — **delegated**: starts at 200, 400 and 750 (`spike.md` H5), re-measured once staged tracing exists, and reported.
