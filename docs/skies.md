# Skies

A sky is drawn from small, pixelated images you paint: stars, cloud banks, a
skyline. Level scripts change it while the game runs, so a city can lose its
power, a tower can fall, and a storm can build.

This page takes a mod from no sky to a sky that answers a switch, in
TypeScript or in Luau. Every function and property is listed in
[Skies](scripting-reference.md#skies-postretrosky) in the scripting reference.
The mapping side is in [Skies](level_design.md#skies) in the level design
guide.

## How it fits together

| Piece | Where | What it does |
|---|---|---|
| Sky texture | `textures/sky/dusk.png` | What you paint on a brush face in TrenchBroom. |
| `materials.toml` | the mod root | Says which sky that texture shows. |
| Sky module | `skies.ts` or `skies.luau` at the mod root | Lists the mod's skies. |
| Controls | any file, such as `skies/controls` | Numbers from 0 to 1 that level scripts move. |
| Level script | the map's `data_script` | Moves the controls. |

Paths here are under your mod's folder, written `<mod-root>` below.

## 1. Paint the images

Keep them small. Big texels are the look, and a small image is quick to paint.

| File under `textures/` | Size to try | What to paint |
|---|---|---|
| `sky/dusk.png` | 32 × 32 | Anything. TrenchBroom shows it, and the game draws it only if the sky is missing. |
| `skies/stars.png` | 128 × 128 | A few bright texels, transparent elsewhere. It tiles. |
| `skies/city.png` | 512 × 64 | A skyline standing on the bottom edge, transparent above. It wraps round the horizon, so its left and right edges meet. |
| `skies/city_e.png` | 512 × 64 | The lit windows of `city.png`, on black. |
| `skies/city_power.png` | 512 × 64 | An order map: the order the windows go dark. |

An **order map** is a grayscale PNG with alpha, laid over the layer's image. As
a control falls from 1 to 0, black texels switch first and white texels last.
Transparent texels are outside the effect and never switch. Paint the district
by the power plant black and shade outward, and the blackout runs from it.

## 2. Name the sky on a texture

In `<mod-root>/materials.toml`:

```toml
["sky/dusk"]
sky = "dusk"
```

## 3. Define the controls and the sky

A control is a number from 0 to 1. 1 is whole and 0 is gone. It starts at 1
unless you give it a `start`.

In TypeScript:

```typescript
// skies/controls.ts
import { defineSkyControl } from "postretro/sky";

export const power = defineSkyControl();
```

```typescript
// skies.ts
import { defineSky, drivenBy, horizonLayer, overheadLayer } from "postretro/sky";
import { power } from "./skies/controls";

const dusk = defineSky({
  zenith: [0.01, 0.02, 0.03],
  horizon: [0.1, 0.04, 0.02],
  wind: 90,
  moon: { angles: [-40, 200, 0], color: [0.1, 0.16, 0.17] },
  cityGlow: { color: [0.62, 0.2, 0.075], strength: drivenBy(power, { from: 0.14, to: 1 }) },
  layers: [
    overheadLayer({ image: "skies/stars", height: 2000, texel: 23 }),
    horizonLayer({
      image: "skies/city",
      distance: 240,
      emissive: 2.4,
      glow: drivenBy(power, { order: "skies/city_power", transition: "stutter" }),
    }),
  ],
});

export default [dusk];
```

In Luau, a control and a sky take their names first, and `.` calls their
functions:

```lua
-- skies/controls.luau
local Sky = require("postretro/sky")

return {
  power = Sky.defineSkyControl("power"),
}
```

```lua
-- skies.luau
local Sky = require("postretro/sky")
local controls = require("skies/controls")

local dusk = Sky.defineSky("dusk", {
  zenith = { 0.01, 0.02, 0.03 },
  horizon = { 0.1, 0.04, 0.02 },
  wind = 90,
  moon = { angles = { -40, 200, 0 }, color = { 0.1, 0.16, 0.17 } },
  cityGlow = {
    color = { 0.62, 0.2, 0.075 },
    strength = Sky.drivenBy(controls.power, { from = 0.14, to = 1 }),
  },
  layers = {
    Sky.overheadLayer({ image = "skies/stars", height = 2000, texel = 23 }),
    Sky.horizonLayer({
      image = "skies/city",
      distance = 240,
      emissive = 2.4,
      glow = Sky.drivenBy(controls.power, { order = "skies/city_power", transition = "stutter" }),
    }),
  },
})

return { dusk }
```

A mod has one sky module. With both `skies.ts` and `skies.luau`, the build
warns and reads neither.

Layers are listed farthest first. Colours are linear RGB, as UI theme colours
are.

### Add drifting clouds

Paint `skies/clouds.png`, 128 × 128 and tiling, with soft alpha: solid in the
middle of a cloud and fading out over several texels at its edge. The sky's
cells stay still while the image slides beneath them, so edges form and
dissolve cell by cell.

For ragged edges, paint `skies/cloud_dither.png` too: a 64 × 64 grayscale tile
of evenly mixed grays. Where a cloud is partly clear, its black cells go first
and its white ones last. Keep that grain out of `clouds.png`, or it drifts with
the cloud and the edges pulse between crisp and blurred.

```typescript
overheadLayer({
  image: "skies/clouds",
  dither: "skies/cloud_dither",
  height: 300,
  texel: 4.5,
  speed: 8,
}),
```

## 4. Move the control from a level script

The level script imports the control, not the sky. Here it is for a map saved
as `<mod-root>/maps/roof.map`.

```typescript
// scripts/roof.ts
import { defineReaction } from "postretro";
import { power } from "../skies/controls";

export function setupLevel(_ctx: unknown) {
  return {
    reactions: [
      defineReaction("lightsOut", power.set(0, { periodMs: 6000 })),
      defineReaction("lightsOn", power.set(1, { periodMs: 6000 })),
    ],
  };
}
```

```lua
-- scripts/roof.luau
local Postretro = require("postretro")
local controls = require("skies/controls")

function setupLevel(_ctx)
  return {
    reactions = {
      Postretro.defineReaction("lightsOut", controls.power.set(0, { periodMs = 6000 })),
      Postretro.defineReaction("lightsOn", controls.power.set(1, { periodMs = 6000 })),
    },
  }
end
```

## 5. Put the sky in a level

In TrenchBroom:

1. Seal the level as usual, and paint `sky/dusk` on the faces that should show
   the sky. A ceiling and the tops of the walls make an open roof.
2. Set `data_script` on `worldspawn` to the script's path from the map, such as
   `../scripts/roof.ts`.
3. Make two switches. Draw a small brush against a wall, tie it to `switch`,
   and set `on_fire` to `lightsOut` on one and `lightsOn` on the other. Set
   `fire_mode` to `multiple` to press them more than once.

Build and run it:

```bash
bin/prl-build <mod-root>/maps/roof.map \
  --baked-root baked --cache-dir .build-caches/prl-cache \
  -o <mod-root>/maps/roof.prl
bin/postretro run <mod-root>/maps/roof.prl
```

The Build Summary lists each sky: its layers, the layers it dropped, its
images and the faces that show it. A broken value warns and names the sky, the
layer and the field, and the build goes on without it.

Press the first switch. The windows stutter out in the order you painted, and
the glow over the city fades with them.

## Edit the sky while the game runs

In the engine the SDK runs (`bin/postretro run`), save any of these and the
running level's sky changes within a moment, with every control left where it
stands:

- `skies.ts` or `skies.luau`, or a file it imports, such as colour tokens or
  layer functions
- a sky image or an order map

A save that cannot be read warns, naming the file and the fault, and the sky
stays as it was. So does a save that would drop a layer or a whole sky from the
level.

The preview changes the picture only. It writes nothing into the `.prl`, so
rebuild the level before you ship it (`bin/postretro dist` does). These also
need a rebuild:

- which faces show a sky: a brush edit, or a change to `materials.toml`
- the sunlight, when a texture gains or loses its sky. The engine warns and
  says so.

Each player's engine reads its own files: a preview changes nothing on another
player's screen. A release engine reads no skies while it runs.

## Light from the sky

A `light_sun` shines in through sky faces, so a roof under a sky is sunlit and
a room under a brick ceiling is dark. The sky itself lights nothing: to baked
bounce light and baked reflections a sky face is black. On-screen reflections
and mirroring water show the sky as it is now.

Sunlight is baked, so clouds don't shade the ground and a blackout doesn't
darken a room. Move an ordinary light in the same reaction. See
[Skies](level_design.md#skies) for the sun's rules.
