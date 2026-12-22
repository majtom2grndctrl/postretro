# living-sky — research

Source read at `b95ea158`. Symbols, not line numbers. The brief concludes; this file holds what it concluded from.

## 1. Mockup
`mockup.html` is self-contained WebGL2; open it in a browser. It uses the engine's texel reconstruction and tonemap formulas, stand-in art, and the owner's picks as defaults. It was run only on a software renderer, so it says nothing about cost.

What it settled:
- A flat deck seen from the ground can only hide tower tops. Roofs above cloud need an upright bank, drawn between skylines by list order.
- Wind carries the depth cue. Crossing a rooftop barely moves a deck 300 m up.
- A bank that scrolls round a full ring runs with the wind ahead of the viewer and against it behind. Crosswind at the strip's centre, over at most 180°, keeps one direction.
- State must be decided before blending: four reads a pixel for each map a layer uses.
- Analytic derivatives of the plane and the cylinder keep the horizon stable; screen derivatives break at the strip's seam.
- One event drives three controls well: the tower crumbles over 4 s, dust rises at 0.9 s, clouds open from 2.5 s. Dust hides the crumble's end, and the far skyline shows through the gap.
- Clouds that only blow away need thinning as well: the pattern repeats, so speed alone never empties the sky.
- An opening must be fixed in the sky. Painted into the cloud image it would drift and repeat.
- A strike that lit the clouds broadly whited out the sky. The bolt's texels glow; the clouds round it barely do.

Not carried over: the searchlight, the noodle sign as its own billboard (it becomes a strip), and the "Swallow the tops" mode.

Differences to expect: the mockup hashes stutter per texel; the brief seeds it from the painted values. Its strips drift round the full ring.

## 2. Shape
- **Sky-face sweep** (chosen). Forward already draws glossy buckets as a second pipeline sweep (`forms.masked`, `forms.written` in `renderer_forward_frame.rs`). A sky bucket is another. Hidden pixels cost nothing, each room can differ, and depth is a wall's.
- **Full-screen sky after opaque.** One sky a level. Needs a hole in the depth buffer where the sky shows, and the compiler gives none: space outside the sealed level is flooded and dropped (`visibility::find_exterior_leaves`).
- **Second scene from a sky camera.** Real parallax and modelled buildings, for a second visibility walk, second lighting set and second streaming demand. A `strip` with a distance gives most of the look. Not foreclosed: it would be a layer kind.

## 3. Compiler
- Every static face takes one path: draw, BVH (`bvh_build::collect_primitives`), one lightmap chart, collision trimesh. `BrushSide.texture` is the only per-face carrier. No texture name is reserved today.
- `materials_toml.rs` reads `<mod root>/materials.toml`; a broken file warns, names file and line, and never stops the compile. `prl-build` links no script engine. It runs `scripts-build`, which evaluates a level's `setupLevel` for light membership and follows relative imports. It reads no mod manifest.
- `light_sun` is `LightType::Directional`. Any ceiling face blocks it.
- `segment_clear_remembering` returns at the first blocker the traversal yields, or at the remembered one. Neither is the nearest. A sky test after the fact cannot tell a beam before the sky from a room beyond it.
- Tracers outside that function: `ray_clear`, `gather_hit`, `bounce_hit`, the reflection tracer's `closest_hit`.
- A bounce ray that meets a face gathers light there by the face's albedo (`sample_radiance_rgb`). An unmarked sky face would bounce sunlight in its placeholder PNG's colour. `SKY_COLOR` is the value for a ray that meets nothing; a sky face is met, so the second stride needs no change to it.
- Section ids: 63 is `ready/E25--seamless-seam`'s, 64 is `see-through-surfaces`'. 65 is free.

## 4. Textures
- `.prm` slots are diffuse, specular, normal, emissive, with fixed formats (`format_allowed_for_slot`) and mips. Order and cycle maps fit none: block compression or filtering changes when a texel acts.
- Forward fragment sits at 16 of 16 sampled textures and 8 of 8 storage buffers. A sky needs its own pipeline layout.
- Example sky, decoded: planes of 256² and strips of 768×112, four or five images each: about 3 MiB. The 32 MiB bound is ten of those.
- The mockup's stand-in art, zstd level 7: 2.28 MiB to 0.20 MiB. Skyline images shrink 12 to 110 times; cloud normals hardly at all (128 KB to 115 KB). Painted art will differ.
- Three quarters of the near skyline image is empty, so skipping by tile has room to pay.
- BC1, 3, 4, 5 and 7 are fixed-rate and lossy in general. They would cut GPU memory four times or less on a set this small.

## 5. Control
- `setGhostAudio` is the precedent for a level-wide setter with no target: a system reaction; host applies at its next tick in call order; ramps by `periodMs` on script time; one level-scoped envelope record; a client rebases a ramp only when the host's changes; level unload restores the declared value (`networking.md` §Current contract, `scripting.md` §10.4).
- Rival: a bound presentation target, as emissive volumes are (`WirePresentationBinding`, kinds 0–3). It is keyed by an authored origin, which a sky has none of, and every-machine writes would need its override rules.
- Rival: controls bound to replicated store slots, so one value drives sky, lights and conditions. Slots outlive the level and have no ramp. Worth revisiting if scripts need to read a control.
- Rival: named events ("strike"). A late joiner misses an event; a value survives.
- `ValueClamp`: at most 4 of full range a second, so 250 ms across, and 3 flashes a second. Judged as a full-screen change, so it is conservative for a sky that fills part of the view.
- The flash limiter is on by default and only the player can turn it off (`player_options.md`).

## 6. Second stride
- Sky light reaches surfaces as indirect light through the probes. The lightmap holds direct light from authored lights only.
- Light is linear in what each texel emits, so a control that changes glow alone needs one stored contribution, not a bake per state. A control on presence also uncovers what is behind; its two ends are exact and the middle is not.
- `done/reflection-probes` stores distance 0 for a miss and holds it for a sky. A sky face stored as a hit would pin the reflected sky to the brush.
- Colour, images, order maps, strip placement, moon and city glow feed the light cache key. Speed, cycle, edge and wind do not.

## 7. API choices
Each block shows the proposed shape first. Conventions the choices weigh: `defineFluid` and `defineGhostStyle` are identity functions over plain data; `defineTheme` keeps nested tokens and `getDesignTokens` returns typed references that only UI resolves; `defineStore` types its keys; ghost-link handles own verbs that return steps; UI theme colours are linear RGB.

### A1. What a control does
```ts
// Bindings on the property. Reads like a component's props; parts can take a binding as an argument.
glow: [reveal(power, { order: "skies/near_power" }), cycle({ map: "skies/near_life", seconds: 280 })],
presence: reveal(tower, { order: "skies/near_fall" }),

// Flat keys. Fewer concepts; every new pairing of property and behaviour is another key.
glowControl: "power", glowOrder: "skies/near_power", glowCycle: "skies/near_life", glowCycleSeconds: 280,
presenceControl: "tower", presenceOrder: "skies/near_fall",
```

### A2. How parts get a control
```ts
// The sky hands its controls out. Names stay on the sky, so the wire and set() keep them.
controls: { power: 1 }, build: ({ power }) => ({ layers: downtown({ power }) })

// Typed strings. Flatter, and no function in the definition.
controls: { power: 1 }, layers: downtown({ power: "power" })

// Values made apart from any sky. Two skies can share one, so it needs an identity of its own on the wire.
const power = skyControl("power", 1); layers: downtown({ power }); power.to(0, { periodMs: 6000 })
```
The first form type-checks against a sketch of the declarations (TypeScript, strict): a misspelling fails in `build`, `set` and `sweep`, and a part refuses a plain string. Strings are checked only where the layers meet the sky, so a mistake inside a part surfaces far from it. The first form also matches how UI parts take state: a reference passed in, not one reached for. Luau's editor checks were not tried.

### A3. Where skies are registered
```ts
// skies.ts alone. The build and the engine read one small module, and one place lists skies.
export default [rooftop, alley];

// Also in defineMod, beside fluids and ghost styles. Familiar, but the build would have to
// evaluate the whole start script, or the author would list each sky twice.
export default defineMod({ skies: [rooftop, alley] });
```

### A4. How a level script moves it
```ts
// The sky owns its verbs. Autocomplete lists that sky's controls. The level imports the sky module.
rooftop.set({ power: 0, clouds: 0 }, { periodMs: 6000 })

// One function. No import, but the names are loose strings unless the sky is passed in.
setSky({ sky: "rooftop_night", set: { power: 0 }, periodMs: 6000 })
```

### A5. Words

| Proposed | Means | Others considered |
|---|---|---|
| `build` | the function that receives the controls | `compose`, `layers` |
| `controls` | named numbers a sky exposes | `states`, `dials`, `params`, `variables` |
| `reveal` | on until the control falls past it | `wipe`, `dissolve`, `ordered` |
| `sweep` | on only as the control passes | `band`, `pulse`, `trace` |
| `cycle` | on for part of a repeating loop | `loop`, `blink` |
| `ramp` | a number that follows a control | `follow`, `mix`, `range` |
| `presence` | whether a texel is there | `cover`, `visible`, `mask` |
| `skyPlane`, `skyStrip` | layer constructors | `cloudLayer`, `skyline`, `horizon` |

### Tokens
UI tokens from `getDesignTokens` are references the UI theme resolves, not numbers, so a sky cannot take one. A constant can feed both: `defineTheme({ color: { sodium: [...tokens.sodium, 1] } })`. Resolving UI tokens inside a sky would tie baked light to a theme that can change in play.
