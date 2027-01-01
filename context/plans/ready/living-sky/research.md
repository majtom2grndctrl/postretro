# living-sky — research

Source read at `b95ea158`. Symbols, not line numbers. The brief concludes; this file holds what it concluded from.

## 1. Mockup
`mockup.html` is self-contained WebGL2; open it in a browser. It uses the engine's texel reconstruction and tonemap formulas, stand-in art, and the owner's picks as defaults. It was run only on a software renderer, so it says nothing about cost.

What it settled:
- A flat deck seen from the ground can only hide tower tops. Roofs above cloud need an upright bank, drawn between skylines by list order.
- Wind carries the depth cue. Crossing a rooftop barely moves a deck 300 m up.
- A bank that scrolls round a full ring runs with the wind ahead of the viewer and against it behind. Crosswind at the layer's centre, over at most 180°, keeps one direction.
- State must be decided before blending: four reads a pixel for each map a layer uses.
- Analytic derivatives of the plane and the cylinder keep the horizon stable; screen derivatives break at the wrapped image's seam.
- One event drives three controls well: the tower crumbles over 4 s, dust rises at 0.9 s, clouds open from 2.5 s. Dust hides the crumble's end, and the far skyline shows through the gap.
- Clouds that only blow away need thinning as well: the pattern repeats, so speed alone never empties the sky.
- An opening must be fixed in the sky. Painted into the cloud image it would drift and repeat.
- A strike that lit the clouds broadly whited out the sky. The bolt's texels glow; the clouds round it barely do.

Not carried over: the searchlight, the noodle sign as its own billboard (it becomes a horizon layer), and the "Swallow the tops" mode.

Differences to expect: the mockup's horizon layers drift round the full ring. Its stutter is what the brief wants: a texel relights twice within about a twelfth of the control's travel past its painted place (`alive`), with no randomness.

## 2. Shape
- **Sky-face sweep** (chosen). Forward already draws glossy buckets as a second pipeline sweep (`forms.masked`, `forms.written` in `renderer_forward_frame.rs`). A sky bucket is another. Hidden pixels cost nothing, each room can differ, and depth is a wall's.
- **Full-screen sky after opaque.** One sky a level. Needs a hole in the depth buffer where the sky shows, and the compiler gives none: space outside the sealed level is flooded and dropped (`visibility::find_exterior_leaves`).
- **Second scene from a sky camera.** Real parallax and modelled buildings, for a second visibility walk, second lighting set and second streaming demand. A horizon layer with a `distance` gives most of the look. Not foreclosed: it would be a layer kind.

## 3. Compiler
- Every static face takes one path: draw, BVH (`bvh_build::collect_primitives`), one lightmap chart, collision trimesh. `BrushSide.texture` is the only per-face carrier. No texture name is reserved today.
- `materials_toml.rs` reads `<mod root>/materials.toml`; a broken file warns, names file and line, and never stops the compile. `prl-build` links no script engine. It runs `scripts-build`, which evaluates a level's `setupLevel` for light membership and follows relative imports. It reads no mod manifest.
- `light_sun` is `LightType::Directional`. Any ceiling face blocks it.
- `segment_clear_remembering` returns at the first blocker the traversal yields, or at the remembered one. Neither is the nearest. A sky test after the fact cannot tell a beam before the sky from a room beyond it.
- Tracers outside that function: `ray_clear`, `gather_hit`, `bounce_hit`, the reflection tracer's `closest_hit`.
- A bounce ray that meets a face gathers light there by the face's albedo (`sample_radiance_rgb`). An unmarked sky face would bounce sunlight in its placeholder PNG's colour. `SKY_COLOR` is the value for a ray that meets nothing, and the first stride gives a sky face the same black.
- Section ids: 63 is `E25--seamless-seam`'s, 64 is `see-through-surfaces`'. 65 is free.

### Script lifecycle
Traced from source, and run through the real `scripts-build` with a small prototype in TypeScript and Luau.

| Where a sky module is evaluated | When | What it needs |
|---|---|---|
| Sky read, build evaluator | every bake of a level with sky faces | the whole sky |
| Sky read, engine | development, on save | the whole sky |
| Light membership, build evaluator | every bake whose level script imports a sky | `set` and `play` only |
| Level script, engine | every level load, **shipped game included** | `set` and `play` only |
| Start script, engine | if a mod-wide reaction imports a sky | `set` and `play` only |

- Importing a sky for `set` brings its whole module along. If `defineSky` runs its function at once, an error in a layer throws inside the level script. That stops the build, and in a running game costs the level all its reactions. Prototype: exit 1. This breaks two Decisions: a broken sky never stops the build, and a shipped game never evaluates a sky.
- Chosen: `defineSkyLayer` catches its function's error and returns a failed-layer note. Prototype: a broken layer left the level script building (exit 0) and the other layers whole, in both languages.
- Rival: `defineSky` takes a `setup` function and holds it until a sky is read. It isolates the whole sky, but needs the sky to hand out its controls, so each name is written twice.
- The Rust boundary is not where this fails. A script's value crosses once, whole, after the script returns; a throw before that leaves nothing to copy. Past it, Rust can drop one bad entry.
- Still fatal by the level script's own rules: a syntax error, or a throw at the top level of an imported module.
- A function argument is not new. `defineImpactEvent(filter, (impact) => [...])` runs once at definition with symbolic references, takes its name from its binding, and ships in both languages. A `defineStore` slot's `accumulate` takes one too.
- `defineSkyLayer` returns a function, as no other `define*` does. It never leaves the script engine: only the layers it returned become data. Layers carried `cloudDeck` and `downtown` as origins for warnings.
- Both languages gave identical data. An omitted prop vanishes in both.
- Luau has no module cache, so requiring a control twice gives two handles. They must match by name, never by identity, as damage types do.
- Luau writes defaults as `props.height or 300`, and does not refuse an unknown prop.
- The build evaluator pins the clock and `Math.random`; the engine does not. A sky read must pin them in both, or preview and bake differ.
- A baked level keeps the control names it was built with. Renaming a control needs a rebuild, and the existing staleness check watches only the entry script.
- Work this adds: `postretro/sky` in the import check, both Luau preludes and the typings; a binding-name rule for `defineSkyLayer`.
- `scripting.md` §1 gives the model: handles over strings, named by their binding. Equipment sets are the precedent for a binding name that content files use.
- Embedded in a level, the controls file alone is a third the size of the whole sky module.

## 4. Textures
- `.prm` slots are diffuse, specular, normal, emissive, with fixed formats (`format_allowed_for_slot`) and mips. Order maps fit none: block compression or filtering changes when a texel acts.
- Forward fragment sits at 16 of 16 sampled textures and 8 of 8 storage buffers. A sky needs its own pipeline layout.
- Example sky, decoded: overhead images of 256² and horizon images of 768×112, four or five images each: about 3 MiB. The 32 MiB bound is ten of those.
- The mockup's stand-in art, zstd level 7: 2.28 MiB to 0.20 MiB. Skyline images shrink 12 to 110 times; cloud normals hardly at all (128 KB to 115 KB). Painted art will differ.
- By 8-texel tiles, the near skyline is 69% empty and 15% solid, the far one 58% and 26%, so most tiles can be decided without reading the image.
- Solidity must be judged per texel of the `visible` order map, not per layer. The falling tower shares a layer with the city, so ruling out the layer would leave nothing solid.
- In the mockup, texels outside the collapse, outside a bolt, and with no window blink each hold a reserved value. Transparent paint is that value made visible to an artist.
- Bolts in the mockup raise a cloud texel's cover, so they show in clear sky too.
- Rival: a production-only bake that runs these steps. Development would then draw a path players never see. Both steps are cheap enough for every bake.
- BC1, 3, 4, 5 and 7 are fixed-rate and lossy in general. They would cut GPU memory four times or less on a set this small.

## 5. Control
- `setGhostAudio` is the precedent for a level-wide setter with no target: a system reaction; host applies at its next tick in call order; ramps by `periodMs` on script time; one level-scoped envelope record; a client rebases a ramp only when the host's changes; level unload restores the declared value (`networking.md` §Current contract, `scripting.md` §10.4).
- Rival: a bound presentation target, as emissive volumes are (`WirePresentationBinding`, kinds 0–3). It is keyed by an authored origin, which a sky has none of, and every-machine writes would need its override rules.
- Rival: controls bound to replicated store slots, so one value drives sky, lights and conditions. Slots outlive the level and have no ramp. Worth revisiting if scripts need to read a control.
- Rival: named events ("strike"). A late joiner misses an event; a value survives.
- `ValueClamp`: at most 4 of full range a second, so 250 ms across, and 3 flashes a second. Judged as a full-screen change, so it is conservative for a sky that fills part of the view.
- The flash limiter is on by default and only the player can turn it off (`player_options.md`).
- A seam drops steps parked behind a `wait` (`E25--seamless-seam`, owner). Dust waiting to settle therefore hangs in the next level. That level's `levelLoad` can clear it. Rejected: landing each control's last waiting `set` at the crossing. It breaks that rule for one feature, and has to define which waits count.
- Controls cross the wire by name: presentation is outside the level digest, so two peers' levels may hold different control lists and still pass parity.
- A `play` ends where nothing shows, so a client that placed a short one on the host's clock would see its tail or nothing. Hence drawing it whole on arrival.
- Two relightings make two flashes, inside WCAG 2.0's three a second. The limiter counts them; that is not a proof of conformance.

## 6. The later strides
- Sky light was first planned as bounced light, read by probe rays and kept out of the lightmap. On 2026-12-31 the owner chose sky faces that light as area lights do: direct light with shadows, which a script may fade. The cost: a shut door no longer darkens the walls behind it, since no mover changes a lightmap. The owner accepted that the same day; the roadmap's *World-surface channel* would cure it for every lamp.
- Bounce stays fixed, baked at the controls' start values. Rejected: one stored contribution per control, scaled live. `context/research/gi-rtx-lite/ip-check.md` rates a unit response times a live value risky (US12293451B2), and other plans that need it wait on counsel. A binary swap of absolute baked states is rated out-leaning there; it stores a whole second bake, so one control a level is the likely limit.
- Light probes weigh themselves down past a wall by stored distance. A miss there is four cell diagonals, so a sky face stored as a miss would stop holding light back.
- `done/reflection-probes` stores distance 0 for a miss and holds it for a sky. A sky face stored as a hit would pin the reflected sky to the brush.
- Colour, images, order maps, horizon layer placement, moon, city glow and each control's start value feed the light cache key. So do a control's transition, a blink's `share`, and whether a horizon layer of 180° or less drifts at all, by its speed, a control that can move it, or the wind: one that does thins at its ends. A wider one stands still. A blink's `seconds`, and one drifting speed for another, do not.
- By layout arithmetic, the third stride grows a capture by about 20% on a glossy face and 17% on water. A picture takes about 22 KB.
- In the mockup one point light stands in for the bolt: cloud normals and thinness shape it, and it falls off with the square of distance. The streak's light copies that.

## 7. API choices
Settled by the owner: controls are their own named definitions, shared by the mod, and own their verbs; reusable layers are `defineSkyLayer` functions with listed props; names come from the `const`. Rivals passed over: controls declared inside a sky and handed to a `setup` function (each name twice), typed strings (mistakes surface far from their cause), a sky that owns the verbs (a level script must import the whole sky), a type in place of `defineSkyLayer` (no name for warnings, and no place to catch an error), and `defineMod({ skies })` in place of `skies.ts` (the build would have to evaluate the whole start script).

Conventions the choices weigh: `defineFluid` and `defineGhostStyle` are identity functions over plain data; `defineTheme` keeps nested tokens and `getDesignTokens` returns typed references that only UI resolves; `defineStore` types its keys; ghost-link handles own verbs that return steps; UI theme colours are linear RGB.

### How a script changes reflections
Settled by the owner, 2027-01-01. The shape follows the map state plan (roadmap, *Revisited-map state and resets*): an event runs a reaction, the reaction passes plain data to a verb, and a fact anything else needs is a slot. A control is not a slot: it lasts as long as its level, moves over time, and no script reads it.
```ts
// Chosen: one step, given values. The build finds the lists in the level's reactions.
setSky([power.at(0)], { periodMs: 6000 })

// Rival: a state as its own definition. A type, a list on each sky and two verbs, for what a reaction already holds.
export const blackout = defineSkyState({ controls: [power.at(0)] }); // and states: [blackout] in the sky
blackout.show({ periodMs: 6000 }); blackout.hide({ periodMs: 6000 });

// Rival: states inside the sky. Every level script imports the whole sky, and a name is a string.
rooftop.show("blackout", { periodMs: 6000 });

// Rival: reflections on a call of their own. One forgotten line, and a puddle disagrees with its sky.
power.set(0, { periodMs: 6000 }); // and a second step for the reflection
```
A reflection that changed on `control.set` alone would need no new word. The patent check turned it down (`ip-check-reflections.md` §Later checks).

### What a control does
```ts
// Chosen: helpers on the property. A shared layer can take one as a prop.
glow: [drivenBy(power, { order: "skies/near_power" }), blink({ order: "skies/near_life", seconds: 280 })],
visible: drivenBy(tower, { order: "skies/near_fall" }),

// Rival: flat keys. Fewer ideas; every new pairing of property and helper is another key.
glowControl: power, glowOrder: "skies/near_power", glowBlink: "skies/near_life", glowBlinkSeconds: 280,
visibleControl: tower, visibleOrder: "skies/near_fall",
```

### Words
The owner found the first set muddy. Two were taken: `attackMode.cycle()` switches a weapon's mode, and a light's `ramp` is a one-shot change over time. `sweep` named both a pattern and a control's verb. The rule for the new set: a property and its helper read as a phrase.

| First | Chosen | Means | Also weighed |
|---|---|---|---|
| `reveal(c, { order })` | `drivenBy(c, { order })` | texels switch as the control falls past each one's painted place | `follow`, `dissolve` |
| `ramp(c, a, b)` | `drivenBy(c, { from, to })` | a number that moves with the control | `follow`, `mix` |
| `sweep(c, …)` | `streak(c, …)` | a texel is lit only as the control passes it | `trace` (ray tracing), `pulse` (taken by lights) |
| `cycle({ map })` | `blink({ order })` | on, off, repeat, with no control | `loop`, `twinkle`, `schedule` |
| `presence` | `visible` | whether a texel is there | `opacity` (a number elsewhere in the SDK) |
| `skyPlane` | `overheadLayer` | a flat sheet above | `cloudLayer` (stars use it too) |
| `skyStrip` | `horizonLayer` | an image round the horizon | `skyline` (dust uses it too) |
| `edge` | `transition` | how a texel switches: stutter, fade, cut | `style` |
| `control.sweep` | `control.play` | run 0 to 1 once, then rest at 0 | `fire`, `run` |

### Painting "never"
Chosen: transparent. It keeps every grey for timing, and an image editor shows it at a glance. Rival: white held back. It needs no alpha channel, but an artist who paints white for "last" gets "never".

### Lightning's colour
Chosen: `color` on `streak`. Rival: read it from a `clouds_e.png`, which would drift with the clouds while the bolt stays put.

### Tokens
UI tokens from `getDesignTokens` are references the UI theme resolves, not numbers, so a sky cannot take one. A constant can feed both: `defineTheme({ color: { sodium: [...tokens.sodium, 1] } })`. Resolving UI tokens inside a sky would tie baked light to a theme that can change in play.

## 8. Pins
Each is `(id, scenario, ordering, expected outcome)`.
- (K1, a play during a play, the first at 0.5 when the second lands, the control restarts from 0 and rests at 0 one full period after the second)
- (K2, a set during a play, the set lands with the play at 0.5, the control ramps from 0.5 to the set's target and stays; the play's return to 0 never lands)
- (K3, a play during a set, the play lands with a ramp in flight, the control starts from 0 and rests at 0; the ramp's target never lands)
- (K4, two plays in one tick, both queued before it, one streak starts)
- (K5, a restart with a set queued for the next tick and another behind a wait, set queued then restart then first tick, every control opens at its start value and stays there past the wait's due time)
- (K6, a crossing during a play, swap with the play at 0.5, it finishes in the next level and rests at 0 with the same streak map throughout)
- (K7, both levels use a control their lists place differently, swap with it mid-ramp, value and ramp follow its name)
- (K8, a seam's `ready` event calls `power.set(0)`, the call is queued then the maps swap then the next level's `levelLoad` runs, the blackout starts in the next level unless its `levelLoad` sets `power`, which wins)
- (K9, a co-op client reloads while the host crosses, host swaps then the client's load restores start values then the host's record lands, the client shows the host's carried value)
- (K10, a mod-wide reaction calls `power.set(0)` during the frames that finish a swap's commit, swap then the call then the next tick then `levelLoad`, the call lands on that tick and a `levelLoad` set on `power` wins)
- (K11, a control that starts at 1 drives a streak on one layer and windows on another, the bake reads the sky, the windows bake lit and the streak dark)
- (K12, `levelLoad` sets a control to 0 or a seam carries it in at 0 from a `control.set`, bake at the start value then load then the set or carry then the first drawn frame, the sky draws at 0 and the room's baked light and the sky state in reflections stay at the start)
- (K13, a sky, a door or which faces wear the sky is edited after a bake, a warm build runs over that cache, the lightmap and probes and every pose and the captures and sky pictures take the new sky and equal a cold build)
- (K14, two rooms under two skies, bake then `materials.toml` swaps which texture names which sky then a warm build, each room takes its own sky before and after)
- (K15, a sky with a blink is baked, bake then load then the clock runs on, the bake holds the blink as the level opens and never changes)
- (K16, a running level previews a sky, save a new colour then an unrelated change then the first colour again, the first two saves warn and the third does not, and baked light never moves)
- (K17, a sky that baked is then dropped with a warning or loses one layer, bake then the edit then a warm build, a dropped sky's face is a lit wall and its light is gone, a dropped layer's part alone is gone)
- (K18, one reaction fades a sky's light entity and a second moves its control, the fade lands then the set, the room's direct light falls and its bounce stays, the sky changes only at the set)
- (K19, a state fade is halfway when calls for two other states land, the fade ends then the later call's fade starts, the earlier call never shows)
- (K20, a fade is halfway and a call waits when a call lands for the state coming in, the waiting call is dropped and the fade ends where it was going)
- (K21, two calls for states in one tick, neither has started, the later alone starts)
- (K22, a fade is halfway with a call waiting when the level crosses a seam, swap or loading screen then `levelLoad`, the fade goes on and the call still waits unless `levelLoad` calls `setSky`, which replaces the waiting one)
- (K23, a seam's `ready` event calls `setSky`, the call is queued then the maps swap then the next level's `levelLoad` runs, the controls move in the next level and its reflection changes where its sky has that picture, unless its `levelLoad` calls `setSky`, which wins on the controls it lists and on the reflection)
- (K24, a newer call takes a waiting one's place just before a fade ends, the host takes the call then the fade ends then the client hears of it, the client never shows the replaced state and ends on the host's)
- (K25, a fade is halfway when a `setSky` for another state lands, its controls start at once then the fade ends then the next begins, the reflection ends on the second call's state and matches the sky where that call lists every control the first moved)
- (K26, a fade is halfway and a call waits when a `setSky` with no picture lands, its controls move and it warns then the fade ends, the waiting call never shows)
- (K27, a light's fade to 0 is done and a colour change follows when a player joins, the colour change's record then a fade up run on the joiner's machine alone, it rises to the authored brightness and not from 0)
- (K28, a fade to 0 over 100 ms then a `wait` of 100 ms then a clear, and again with a colour change, the clock set so that the wait lands on the frame the fade ends and before the light settles, the light is at 0 and stays there)
- (K29, `power.set(1)` with no period and `setSky([power.at(0)])` over 6 s in one tick, once in that order and once swapped, the first fades the sky from 1 to 0 and the second leaves it at 1, and the reflection goes to the blackout both times)
- (K30, a light at rest at 1, `fade({ to: 0 })` then `fade({ to: 0.5 })` in one tick, neither has run, it goes from 1 to 0.5)
- (K31, a fade to 0 over 6 s is halfway when a looping `colorShift` lands, the colour starts then the fade ends then the colour goes on, the light is at half as the colour lands and dark 3 s later)
- (K32, a trigger starts a fade to 0 and a second changes the colour halfway, a player joins after the colour change and before the fade ends, the joiner's light falls with the host's and ends dark)
- (K33, a light waits to start with a brightness curve of its own, a colour change lands then a clear halfway through the curve, it starts that curve in the new colour and then holds; cleared while still waiting, it stays dark)
- (K34, a crossing starts a fade to 0 over 6 s on every machine and a trigger changes the colour halfway, a player joins after the colour change and before the fade ends, the joiner's light falls with the host's and does not start again)
- (K35, a light at rest at 0, in one tick a fade from 1 to 1 over 1 ms then `fade({ to: 0 })` over 6 s, and again with a clear second, the first falls from 1 to 0 and the second holds at 1)

## 9. Sky faces as area lights: a trial
2026-12-31, GTX 1660 Super PC, `prl-build` release at `3aaed860a`, cold bakes, nothing else building. The rooftop level with its five sky sides turned to glowing panels tied to `light_area`; no engine change. Seconds are the stage's own.

| Bake | Level | Lightmap bake | Weight maps |
|---|---|---|---|
| As shipped | 2.8 MB | 1.6 s | none |
| Steady, a light per side | 3.7 MB | 34 s | none |
| Steady, one light | 3.3 MB | 20 s | none |
| Scripted, a light per side | 150 MB | 1.1 s | 28 s |
| Scripted, one light | 34 MB | 0.9 s | 10 s |
| As shipped, twice the detail | 3.9 MB | 5.6 s | none |
| Steady, a light per side, twice the detail | 7.8 MB | 114 s | none |
| Scripted, a light per side, twice the detail | 560 MB | 2.3 s | 101 s |

- Steady light is cheap to ship and slow to bake.
- A scripted light stores 8 bytes a texel and 12 more for each light on it. A sky reaches nearly every texel. The 34 MB file squeezes to 17 under a general compressor; the section is stored raw.
- Probe memory rises from 13 to 25 MiB with one scripted light. Its fading bounce is part of that, which S46 leaves out.
- Not run: two scripted lights, overhead and horizon. At 8 bytes a texel and 12 a light, about 50 MB where one takes 34.
- Fewer shadow samples (16) took the steady bake from 20 s to 17, so the samples are not most of the cost.
- Five steady lights raised 90 texel-step warnings; one raised 23. Five scripted ones passed `MAX_ANIMATED_LIGHTS_PER_CHUNK` and cut the level into 535,116 chunks at the smallest size; one did not.
- How it looks, same day and PC: offscreen captures of the rooftop, its real sky drawn, lit by unseen panels just inside it. Their colour was the sky's mean, estimated from pictures of it. At the brightness this brief sets, shadows that were black show dim warm detail and the lit roof barely changes. One light and a light per side look alike here. Three times brighter, as the light would be without the π, still reads as night and shows more of the textures. The owner chose the matched brightness and a light per side.
- This sky lights warm from overhead: the city's glow on its clouds outweighs the blue above them.
- Not learned: a large open level, and smoke.
