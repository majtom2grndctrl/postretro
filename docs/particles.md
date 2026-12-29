# Particle effects

An effect is one or more layers of small sprites thrown together: a blast is fire,
smoke and debris. You define it once, in a script, and give it a name. Hits, weapons,
map emitters, entities, projectile trails, statuses and policies then throw it by
that name.

This page takes a mod from no effects to a rocket that adds a blast to whatever it
strikes, in TypeScript or in Luau. [Particle effects](scripting-reference.md#particle-effects)
in the scripting reference covers emitters, and `ParticleLayer` in
`sdk/types/postretro.d.ts` is the full type.

## How it fits together

| Piece | Where | What it does |
|---|---|---|
| Sprite folder | `textures/fire_puff/` | The frames one layer draws. |
| `defineParticles` | any script | Names an effect and lists its layers. |
| `defineSurface` | any script | Says which textures are metal, and what a hit on them throws. |
| `impact` block | a surface, a body's `health`, a weapon, or `defineMod` | Says what a hit throws. |
| `defineMod` | the start script | Lists the effects and surfaces your mod has. |
| `billboard_emitter` | the map | Throws one effect for as long as it is shown. |

With none of this, hits already throw the engine's own effects: sparks from metal,
chips from concrete and wood, dust from earth and from textures nothing claims, and
blood from bodies.

## 1. Draw the sprites

A layer names a sprite by the folder that holds its frames, at any depth under your
mod's `textures/`. Each frame starts with the folder's own name:

```
textures/fire_puff/fire_puff_00.png
textures/fire_puff/fire_puff_01.png
```

- Frames are square and small: 32 × 32 for a puff, 8 × 8 for a scrap. One frame is
  enough for anything that does not change.
- At 32 pixels to the metre, a 32 × 32 frame is a metre across until `size` says
  otherwise. Set `render: { particles: { pixelsPerMeter: 32 } }` in `defineMod` to match
  your world's textures.
- Draw in grey to tint the art with `color`. Draw in colour where the hue is the point,
  as with fire.
- For a streak, draw the bright head at the top. The top leads.
- A normal map beside a frame, `bolt_scrap_00_normal.png`, gives cutout debris a glint
  that moves as the player does.

Rebuild your levels after you add or change frames. Folder rules, and the engine's own
sprites, are under [Sprite folders](scripting-reference.md#sprite-folders).

## 2. Define an effect

```typescript
import { defineParticles } from "postretro";

export const boltSparks = defineParticles("bolt_sparks", [{
  blend: "additive", sprite: "spark",
  burst: [8, 12], lifetimeMs: [120, 260],
  speed: [6, 12], spreadDegrees: 60, gravityScale: 1,
  stretchMs: 30, emissive: 3,
}]);
```

In Luau:

```lua
local Postretro = require("postretro")

local boltSparks = Postretro.defineParticles("bolt_sparks", { {
  blend = "additive", sprite = "spark",
  burst = { 8, 12 }, lifetimeMs = { 120, 260 },
  speed = { 6, 12 }, spreadDegrees = 60, gravityScale = 1,
  stretchMs = 30, emissive = 3,
} })
```

List it in `defineMod({ particles: [boltSparks] })`. An effect you do not list draws
nothing and warns once. An effect holds 1 to 64 layers, and one malformed layer drops
the whole effect with a warning that names the key.

### The four a layer needs

| Field | Unit | What it does |
|---|---|---|
| `blend` | | `"additive"` adds its light and hides nothing: fire, sparks, glow, pale smoke. `"cutout"` covers what is behind it, with hard edges: blood, debris, dark smoke. |
| `sprite` | | The sprite folder. |
| `lifetimeMs` | ms | How long each particle lives. Above 0, up to 600000. |
| `burst`, `rate` or both | count, count a second | `burst` leaves at once. `rate` keeps on. |

### Every other field

*Range* fields take one number, or `[min, max]` and each particle draws its own.
`burst` and `delayMs` take a pair too, drawn once for the whole layer. An
`…OverLifetime` curve is a list of 1 to 256 values spread evenly from birth to death,
each multiplying the field it is named for.

| Field | Unit | Default | What it does |
|---|---|---|---|
| `delayMs` | ms | 0 | Holds the layer back. A pair is allowed. |
| `durationMs` | ms | no end | Ends `rate`. |
| `spawnArea` | m | a point | `{ radius }` fills a sphere; `{ box: [x, y, z] }` fills a box with those full sides. |
| `direction` | | `"normal"` | The middle of the cone particles leave in. See below. |
| `spreadDegrees` | degrees | 0 | Half-angle of that cone. 180 is every way. |
| `speed` | m/s, range | 0 | Starting speed. |
| `inheritVelocity` | share | 0 | How much of the source's own velocity it leaves with. |
| `gravityScale` | × gravity, range | 0 | 1 falls, 0 floats, a negative number rises. |
| `drag` | per second, range | 0 | How fast it slows: 1 leaves about a third of its speed after a second. |
| `collide` | | passes through | `"die"`, `"stick"`, or `{ bounce: 0.4 }`, the share of its speed it keeps. |
| `size` | m, range | the art's own | How wide it is drawn. |
| `sizeOverLifetime` | × `size` | flat | |
| `rotationDegrees` | degrees, range | 0 | Starting turn. A streak ignores it. |
| `spinDegreesPerSecond` | degrees/s, range | 0 | Turn rate. A streak ignores it. |
| `stretchMs` | ms | 0 | Draws a streak as long as the particle travels in that time. |
| `frames` | | `"overLifetime"` | Once through over its life; `"random"` holds one; `{ fps: 12 }` loops. |
| `color` | red, green, blue | white | Tints the art. Two colours give each particle a shade between them. |
| `colorOverLifetime` | × `color` | flat | |
| `opacityOverLifetime` | 0 to 1 | 1 | Share of the sprite drawn. It thins by whole pixels. |
| `emissive` | × its colour, range | 0 | Light of its own. At 0 the level alone lights it. |
| `emissiveOverLifetime` | × `emissive` | flat | End it at 0 for metal that cools. |
| `scatterBias` | 0 to 100 | tuned | How far an additive layer glows toward a light behind it. |
| `pixelLook` | | `true` | Keeps to the world's pixel grid. `false` turns, grows and fades smoothly. |

`direction` is one of:

- `"normal"`: off the surface that was struck, out of the top of an emitter's entity,
  or out of the back of a projectile.
- `"up"`: the world's up.
- `"shot"`: on along the shot. `"reflect"`: as the shot would bounce. With no shot,
  both are `"normal"`.
- `[x, y, z]`: a way of your own, turned with an emitter's entity.

A hit is a moment, so a layer it throws needs a `burst`, or a `rate` with a
`durationMs`. A `rate` with no end only runs on an emitter, a trail or a status; thrown,
it is skipped with a warning.

### Making it read

- Fire: additive, short lives, high `drag`, `emissive` 3 or more falling to 0, and a
  `colorOverLifetime` from white to a dull red.
- Pale smoke: additive, `sizeOverLifetime` growing, `colorOverLifetime` ending at black.
  Black adds no light, so the layer dims evenly. `opacityOverLifetime` thins it to
  scattered pixels instead.
- Dark smoke: cutout, a short `delayMs` and a slightly negative `gravityScale`. It
  cannot dim away: end `sizeOverLifetime` at 0 to shrink it, or
  `opacityOverLifetime` at 0 to break it up.
- Debris: cutout, `gravityScale: 1`, `frames: "random"`, a spin and a `collide`.
- Sparks: additive, a 4 × 4 sprite, and `stretchMs` around 30.

## 3. Start from the engine's

`defaultParticles` holds `sparks`, `dust`, `chips` and `blood`. Use one as it is,
without listing it, or copy its layers. The layers are frozen, so copy each before you
change it:

```typescript
import { defaultParticles, defineParticles } from "postretro";

export const alienBlood = defineParticles("alien_blood",
  defaultParticles.blood.layers.map((layer) => ({ ...layer, color: [0.3, 1, 0.2] as const })));
```

In Luau, `table.clone(layer)` gives you a copy you can change.

Names that start `@postretro.` are the engine's. Yours may not.

## 4. Say what a hit throws

An `impact` block answers a hit. `particles` is any hit, `false` throws nothing, and
`byDamageType` answers one type at a time:

```typescript
impact: {
  particles: defaultParticles.sparks,
  byDamageType: { plasma: { particles: boltSparks }, acid: { particles: false } },
}
```

The keys are damage types your mod registers. A row that names any other is dropped with
a warning, and the rest of the block stands.

| Where the block goes | What it answers |
|---|---|
| `defineSurface(name, { textures, impact })` | Hits on those textures. List it in `defineMod({ surfaces: [...] })`. |
| `components.health.impact` | Hits on that body. |
| `defineMod({ impact: { surface, body } })` | Textures no surface claims, and bodies that say nothing. Either may be left out. |

### Surfaces

`textures` lists how texture names start. The folder is dropped and letter case does
not matter, so `"metal"` covers `cyberpunk/Metal_Grate_02`. Where two entries fit, the
longest wins, and yours beats the engine's of the same length. The engine declares:

| Surface | Textures starting | Throws |
|---|---|---|
| `metal` | `metal`, `grate` | sparks |
| `concrete` | `concrete`, `stone`, `brick` | chips |
| `wood` | `wood` | chips |
| `earth` | `dirt`, `sand`, `plaster` | dust |

When a level loads, the log lists each texture with its surface, and the ones that no
surface claims.

### Weapons

A weapon's `impact` changes what its target throws:

- `impact: { particles: { add: rocketBlast } }` throws the blast beside the target's
  own effect, on every target.
- `impact: { particles: { replace: rocketBlast } }` throws the blast instead.

A melee strike's hits throw like a shot's, an enemy's own strikes included. A strike
hits bodies only, so one that meets a wall throws nothing.

A projectile that runs out of range or time throws neither. Its `visual.trail` names an
effect that streams from it in flight.

## 5. Throw it from elsewhere

- **A map:** place a `billboard_emitter` and put the effect's name in `particles`. See
  [Particle Emitters](level_design.md#particle-emitters).
- **An entity:** `components.emitter: { particles: ventSmoke }`.
- **A status:** `presentation: { particles: burningEmbers }`.
- **An impact policy:** `target.spawnParticles(robotHit)` throws at the hit, even as the
  policy despawns the body.
- **A reaction:** `spawnParticles(robotHit, { at: on.emitter })`. `at` is required.

In co-op each player's machine throws effects from its own copy of the mod. They are
never part of the game's outcome.

## Budgets

| Limit | Amount | Past it |
|---|---|---|
| Live cutout particles | 16,384 | The ones longest at rest leave first. With none at rest, new ones are dropped. |
| Live additive particles | 49,152 | New ones are dropped. |
| Live particles of one emitter | 4,096 | It pauses. |
| Thrown layers still waiting or running | 1,024 | New ones are dropped. |
| Wall checks of one colliding particle | 12 | The last covers the rest of its path, and it stops where that lands. |
| Wall checks in a frame | 200, 400 or 750 | The least noticeable debris passes through walls from then on. |

The last is the player's choice: the low, medium and high of the particle quality
option, high unless they change it. Put `options.particleQuality` on your options menu.
It changes nothing but debris in a crowded moment.

An effect costs about `rate` × its lifetime in live particles. Leave `collide` off
sparks and smoke, which nobody sees land.

## A worked example

One mod with a robot that throws bolts, an alien that bleeds green, metal that answers
plasma its own way, a rocket that adds its blast, and a policy that bursts what it
overkills.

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
  render: { particles: { pixelsPerMeter: 32 } },
});
```

In Luau the same mod uses `=` for `:` and `{ }` for lists, and names its impact event:
`Postretro.defineImpactEvent("overkill", { tag = "robot" }, function(impact) … end)`.
A policy row's `do` is a keyword there, so write `["do"]`.

## When nothing shows

| The log says | Do this |
|---|---|
| no effect of that name is registered | List it in `defineMod`'s `particles`. |
| a sprite is missing, with the nearest folder | Fix the layer's `sprite`, then load the level again. |
| a `rate` with no `durationMs` | Give the thrown layer a `durationMs` or a `burst`. |
| an emitter names no effect | Fill in its `particles` key in the map. |
