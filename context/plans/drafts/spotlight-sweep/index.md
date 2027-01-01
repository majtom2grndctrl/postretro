# spotlight-sweep

Brief · compact · reads: `context/lib/rendering_pipeline.md` §4 · `context/lib/scripting.md` · `context/lib/networking.md` (Presentation state) · `context/lib/testing_guide.md` · read at 5bacf4c09

## Problem

`light.sweep({ values, periodMs })` is documented to swing a spotlight's aim, and draws nothing. So does any `setLightAnimation` step with a looping `direction`. Found by reading source while planning `living-sky`; no one has reported it, and no map or script in the repo uses it. The cause: the light bridge packs a light's brightness and colour keys for the GPU and never its aim keys, so every shader sees an aim count of 0 and keeps the resting aim. One with a `playCount` snaps to its last key when it ends. When this is done, a sweep on a dynamic spotlight turns its light, its shadow and its fog beam together, and a light that cannot turn says so.

## Decisions

- **The engine works out the aim once a frame, on the CPU, and puts it in the light's packed record.** The engine-only radius channel already works this way (`eval_animated_radius`). Every reader of a light's aim takes it from that record: shading on walls, movers, characters, water and sprites, the shadow's view, and fog. They cannot disagree. Sprites have no animated path at all, so only this way reaches smoke and sparks.
- **Aim keeps the timing of the other channels:** period, phase, play count, waiting to start, and the same curve through the keys. The result is made unit length. Where it has no length, as halfway between two opposite keys, the aim holds the nearer key, or the resting aim if that key has none either. It is never NaN.
- **A sweep whose time is up stays on its last key, whatever step lands next.** Today a step that lands on the same frame sends the aim back to rest, so the frame rate decides.
- **Co-op follows the rule every light has** (`networking.md`, Presentation state). A sweep the host alone starts, as a trigger does, is the host's on every machine, and so is one that follows a `wait` in a `levelLoad` reaction. One started straight from `levelLoad`, a crossing or a UI press runs on each machine by its own clock, so two players may see it point different ways. The docs say so, and show the `wait`.
- **Only a dynamic spotlight turns** (`light_dynamic_spot`). An entity's own light is always a point light. A baked spot's light is in the lightmap at its authored aim, and its promoted shadow is frozen there on purpose (`plans/done/animated-light-shadow-promotion`). The FGD already sends mappers to `light_dynamic_spot` for a cone that sweeps.
- **Any other light refuses a step that carries `direction`** (proposed, Open question 1). It fails with `InvalidArgument`, as an area light does today, and the message names `light_dynamic_spot`. This overturns a choice in `animated-light-shadow-promotion`, where a baked light with `direction` keeps its brightness and ignores the aim: that silence is what hid this bug. The existing rules follow: the light keeps its animation, and a tagged or group step with one such target changes none. The build refuses the same steps, so a baked spot is not baked as an animated light for a sweep that never runs. Where the step names its light, the build warns, naming the light and `light_dynamic_spot`; today it drops the step without a word.
- **The map key `direction_curve` goes** (proposed, Open question 2). It works on no light: a baked spot cannot turn, `light_sun` drops its curves, and a dynamic light's curves never leave the compiler. Set on any light, it stops the compile and names `light_dynamic_spot` with `sweep`. A blank value counts as unset. `light_area` refuses it already.
- **The level file does not change.** With `direction_curve` gone, the aim list in its animated light record is always empty. Taking the list out is a format change for a few bytes.
- **Order with `living-sky`'s second stride.** That stride gives brightness, colour and aim a run each. Either can land first. The second to land makes the aim's own run the clock the CPU reads. If this one lands first, it corrects Track 8 of `ready/living-sky-contract.md` and the `sweep` line under "Not doing" in that brief.
- **`drafts/single-source-animated-light-brightness` leaves aim on the GPU** because it does "not gate shadows". For aim that fails, since it sets the shadow's view. Landing this corrects that draft.
- **Not doing:** brightness or colour curves authored in the map on a dynamic light, which are dropped the same silent way. That is a new map feature, not this defect. Also not doing: a spot that turns with the mover it rides, which the FGD already defers.

## Acceptance

### Automated
**The aim moves, and everything reads the same one**
- [ ] A looping sweep on a dynamic spot changes the aim in its packed record from frame to frame, with nothing else in the scene changing. It passes through each authored key at that key's time.
- [ ] On those frames the shadow's view and the fog beam use the packed aim, not the resting one. The records come from the light bridge running the sweep, not from a test that writes the aim itself.
- [ ] Drawn through the real pipelines on a wall, a mover, a character, water and a sprite, a spot halfway through a sweep matches a still spot aimed the same way. Its record comes from the bridge too.
- [ ] A light with no `direction` packs the same bytes as before. No shader samples an aim curve any more.

**Timing**
- [ ] With a `playCount`, the aim ends on the last key and stays. No frame after the end shows another aim, and a second sweep then runs in full.
- [ ] A `phase` shifts the aim as it shifts brightness. A light that waits to start holds its resting aim and is dark.
- [ ] One key aims the light there. Two opposite keys, and a loop whose last key is opposite its first, give a finite unit aim on every frame.
- [ ] A sweep that is cleared partway, or replaced by a brightness step, returns to the resting aim: the authored one, or the last key of the last sweep that finished. Once `living-sky`'s second stride is in, its rules hold instead: the clear leaves the aim where it was, and the sweep runs on under the brightness step.
- [ ] A one-shot sweep, a `wait` of the same length, then a brightness step, and again with a clear: the aim stays on the last key, with the clock set so the step lands on the sweep's last frame, before the light settles, and after.
- [ ] For a sweep a trigger starts, and one `levelLoad` starts after a `wait`, a guest and a player who joins partway through see the host's aim, looping or with a `playCount`.
- [ ] A guest sent a sweep with a zero key, or one too large to normalise, still draws a finite unit aim.

**Lights that cannot turn** (Open questions 1 and 2)
- [ ] A step with `direction` on a point light, a baked spot, a sun and an area light fails with `InvalidArgument`, changes nothing and sends nothing to guests. The same step on a dynamic spot succeeds. A tagged step that reaches one of each changes neither.
- [ ] A map script that sweeps a baked spot leaves the bake byte for byte as it is without the step, in TypeScript and Luau, and the build warns once, naming the light.
- [ ] `direction_curve` on `light`, `light_spot`, `light_sun`, `light_dynamic` and `light_dynamic_spot` stops the compile and names the light and the key. Blank, it compiles.

**Docs**
- [ ] The example in `docs/scripting-reference.md` §sweep runs as a test in TypeScript and Luau, on a dynamic spot. Its loop has no two neighbouring keys opposite each other; today's does, between the last and the first.
- [ ] Nothing in `docs/`, `context/lib/`, the FGD or the SDK comments still offers `direction_curve`, or a sweep on a light that cannot turn. Together they say which lights turn, what the others do, and to keep neighbouring keys well under half a turn apart.

### Manual
- [ ] In a dev map, a searchlight sweeps past pillars, a mover and a character, in fog: pool of light, shadows and beam move as one, and smoothly. Watch the moment it points straight up or down, where the shadow's view changes which way is up.
- [ ] Two players, host and guest, watch a searchlight a trigger started, and agree where it points.
- [ ] Reported, not gated: GPU and CPU frame time with one and with eight sweeping spots against the same spots still, and with one still spot beside the eight, which may lose its cached shadow to them. A spot that turns redraws the level into its shadow every frame, as one on a mover does, and the docs say so.

## Path

- **The seam:** `LightBridge::update` in `scripting/frame_systems/light_bridge.rs`. Beside `eval_animated_radius`, sample `direction` and write `map_light.cone_direction` before the record is packed. Mark the bridge dirty while an aim runs, as the radius branch does, or the record goes stale between changes. The radius branch does not check `startActive`; the aim must. `check_play_count_completion` settles the last key, but is skipped on a frame where the component changed.
- **Shadows need no work of their own.** `refresh_shadow_candidates_from_uploads` copies the aim from the uploaded record before ranking, `light_space_matrix` builds the view from it, and `collect_fog_spot_lights` reads the refreshed light. The world-depth cache keys on the matrix, so it goes cold by itself.
- **`collect_all_as_map_lights` needs no aim.** It feeds fog's point lights only.
- **The sampler:** `sample_brightness_at` and its open twin take scalars. Sample three channels, then normalise, or reuse a vector sampler if one fits. One key sits at `t = i / n` in a loop and `i / (n - 1)` in a finite run.
- **Shaders to trim:** nothing reaches their aim sampling, and a second path could drift from the first: `light_eval_animated_direction` and its callers in `forward`, `kinematic_brush`, `skinned_mesh` and `fluid_surface`. Keep the descriptor's stride. The frozen copies used as test references stay as they are.
- **The two gates that must agree:** `validate_and_normalize` in `crates/lighting` and `runtime_refuses_step_for_light` in `crates/script-compiler`. Both know the light's type and whether it is dynamic. Two bridge tests hold the resting aim of a baked light with `direction`. Such a step is now refused, but a level file can still be built by hand, so keep the aim at rest there and keep the tests.
- **Tests that hold the old rule and change with it:** in `script_primitives.rs` and `light_membership.rs`, the ones that sweep a point light or a baked spot; in `quake_map/light/tests.rs`, the one that parses `direction_curve`.
- **Rival:** pack the aim keys and let the shaders sample them. That was the original design. It still needs the CPU aim for the shadow and fog, so it computes the same thing twice and can disagree by a frame.
- **First slice:** the bridge change and the packed-record test. It proves the shadow follows before anything is removed.
- `light_bridge.rs` is over 6,000 lines. Put the aim sampling in a module of its own.

## Open questions

- **1. What should a light that cannot turn do with a sweep?** Recommended: refuse, as Decisions proposes. The rival: ignore the `direction`, play the rest, and warn. The cost of refusing: a raw step that mixes `brightness` with `direction` on a baked spot works in part today, and would stop. — owner: Dan — **blocks build**
- **2. Should `direction_curve` go, or be made to work on `light_dynamic_spot`?** Recommended: it goes. Making it work means carrying map-authored curves for dynamic lights into the level file, a feature that should cover brightness and colour too. — owner: Dan — **blocks build**
- Which dev map hosts the searchlight — **delegated**
