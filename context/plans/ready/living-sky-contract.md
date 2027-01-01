# living-sky — design contract

Read this first, then your track's rows in `living-sky/index.md` ("the brief"). The brief owns behaviour, names, the wire format and acceptance. This file owns what the brief leaves open, who edits what, and each track's gate. Where the two disagree, stop and report.

## Goal
A brush face wearing a sky texture shows a living pixel sky: layers from script and PNGs, baked into the level, moved by controls every player sees. The first stride is on `main` (PR #805). The second (sky light in rooms) and the third (the sky in baked reflections) follow, each on a branch of its own.

The look: games that looked pixelated in the 90s, with pixels that come alive in ways they could not then. Images are small on purpose. A texel is a visible thing.

## Decisions since the brief
| Decision | Consequence |
|---|---|
| Every stride is built here (owner). | Nothing in one may be shaped so the next must undo it: a sky colour by direction has a CPU form from the start (Track 1). |
| Cost gate (owner): over 3 times a lit brick wall, work pauses. | Method under Cost gate. A track never picks the fallback itself. |
| Screen-space and planar reflections show the live sky (owner). | The sky writes every colour target forward writes, or a glossy floor reflects a hole. |
| Seam rows wait for `E25--seamless-seam` (owner). | The carry is built and tested here as one pure function. E25's swap and its fallback run it (PR #820). |
| An image is at most 8192 texels a side. | It is the GPU's guaranteed limit, not a target. A larger one drops its layer with a warning. Docs teach small images and do not lead with the limit. |
| Characters cast no sun shadow. | Directional lights never promote to the entity shadow pool. The docs say so. Not fixed here. |
| Example art is exported from `mockup.html` once; only PNGs are committed. | Done: `content/dev/textures/skies/`. The generator fills order maps by window. `tools/` ships in every SDK bundle, so a committed generator breaks rule S13. |
| Each sky has an anchor: the centre of the bounds of the faces that wear it, stored in its record. | Layers with a `distance`, overhead heights and overhead order maps are placed from it, not from the map origin. |
| Parallax stops at half a layer's `distance` from the anchor. An overhead sheet comes no nearer than half its distance from the anchor. | Without it a player walks through the skyline. The build warns when a sky's faces reach past that. |
| Overhead layers take a `tilt` (owner, 2026-12-25). | It was added after the brief's reviews, so no reviewer has read it. The sheet is still one flat plane hit analytically (S1). |
| The example's tower stands at bearing 343, not 17, and its wind is 90, not 0. | Bearings turn counter-clockwise and the tower is right of centre. Wind along bearing 0 would hold both cloud banks still, by the brief's own drift rule. |
| A layer takes `emissive` (owner, 2026-12-25). | It means what it means in `materials.toml`: scales `_e`, 1 by default, 0 to 64, clamped with a warning. One name and one rule for every surface that glows. |
| A drifting cell blends the image texels under it, on both kinds of layer (2026-12-26). | It was built holding the slide to whole texels, so the whole layer hopped a cell at once. The fixed grid means still cells, not still paint. |
| A layer takes `dither` (owner, 2026-12-26). | A painted tile, still on the grid, frays soft edges. Fray is one engine constant (S9, S23). Grain never goes in a cloud image. The Sky section is version 2. |
| A horizon layer that drifts thins out over the last tenth of its width at each end (owner, 2026-12-26). | Its image slides past ends that stay put, and was cut off there. The share is one engine constant, and `dither` frays it. One whose `speed` a control can raise from 0 is thinned throughout. |
| An overhead order map is centred over the anchor; its `facing` turns it and never moves it. | It is how `opening.png` is painted and how the mockup draws. `facing` places things only on a horizon layer. |
| New cyberpunk surface textures are part of this work (owner). | They dress the rooftop level's walls, roof and machinery. A generator in `tools/` writes them; the PNGs are committed. It makes level surfaces only: no sky image, no order map, and no facade with lit or unlit windows (S3, S13, S14). |
| A sky face keeps its lightmap chart. | A sky that is dropped falls back to a lit wall, which needs one, and no pass that expects a chart per face changes. The unseen pool space is accepted. |
| A flipped byte in a raw-coded sky image is not caught. | The format has no checksum of its own; zstd, the default, has one. `--section-codec raw` is a diagnostic build. |

## Invariants
Hard constraints. Breaking one breaks the build or the design; turn each you touch into a test.

**Patent rules.** S1–S14 in `living-sky/ip-check.md` bind every track. Read them in full. Two are easy to break here:
- No hash, noise or random function in any sky shader or its CPU reference. `mockup.html` uses `h21` for cloud edges, dust and gradient dither; port none of it.
- No code groups texels into windows, floors or buildings, the skip map and tests' helpers included.

**Layering.** No upward crate edge; `layering_invariants_hold` enforces it. All wgpu stays in `crates/renderer`. No `unsafe`. A shipped engine evaluates no sky and decodes no PNG for one.

**No-sky levels.** A level with no sky bakes the same bytes, apart from the class table's version, and keeps every existing cache key. Sky facts enter a key only when the level has a sky face.

**Class.** Sky is class 3 and is not see-through: `is_see_through` answers false, so its brush stays in the tree. Every `!= Opaque` or see-through test that would catch it is an error.

**Clocks and time.** Ramps run on presentation script time. Drift and blinks run on the peer's own animation clock, so a scripted capture reproduces them. Drift is integrated on the CPU in `f64` and wrapped to the image before upload.

### Conventions
| Thing | Reading |
|---|---|
| Lengths, speeds, time | Metres, metres a second. `periodMs` milliseconds; `seconds` seconds. |
| Bearings (`wind`, `facing`) | Authored degrees, read as TrenchBroom's `angle`, on the wire too. One conversion to engine space, the one entity yaw uses. |
| `wind` | The direction clouds travel toward. |
| `moon.angles` | Parsed as `light_sun`'s: the direction the light travels. |
| Image rows | Row 0 is the top, in PNG, section and skip map. |
| Horizon layer | The bottom edge of the image sits on the horizon seen from the anchor's height. |
| Layer order | Index 0 is farthest, in script, section and shader. |
| Compositing | Farthest first: `c = c × (1 − a) + lit × a + glow`, where `a` is the colour image's alpha after `visible`. Glow adds whatever the alpha is, so stars and a streak show on clear sky. `_e` alpha is ignored. |
| Horizon projection | A cylinder round the anchor. Texels are square at the horizon: a row and a column span the same angle there. Columns run left to right for someone looking out, so clockwise seen from above, while bearings turn counter-clockwise: a tower right of the image's centre has a smaller bearing than the layer's `facing`. |
| A horizon layer with no `distance` | Shows no parallax, and drifts as if 1000 m away. |
| Overhead image | Laid out as a ground plan: its top points along bearing 0, or `facing` for an order map; its right is the right hand of someone facing that way. A layer's `texel` sets one image texel's size. |
| `tilt` | Degrees. With `h` the height, `F` the `facing` direction and `U` up: the sheet's normal is `n = F sin(tilt) + U cos(tilt)` and its distance from the anchor `D = h cos(tilt)`. A ray hits where `n · d > 0`, and draws only above the horizon. |
| On a tilted sheet | Metres are measured along the sheet from the point `h` above the anchor. Ground-plan directions, wind included, turn with the sheet about its level axis and keep their length. |
| Overhead normals | +X image right, +Y image down, +Z toward the ground, square to the sheet. Horizon normals: +Z toward the viewer. |
| An order map with no `span` | Covers one repeat of its layer's colour image, centred over the anchor. |
| Order values | 0 first, 254 last, 255 outside. A texel's place is `t = v / 254`. |
| `drivenBy` | With `p = 1 − control` and a fixed stretch `S = 1/12`: `cut` turns a texel off where `p > t·(1 − S)`. `stutter` and `fade` finish within `S` after that. All off at 0, all on at 1. |
| `streak` | Lit where the control lies strictly inside `t·(1 − width)` to `t·(1 − width) + width`. Nothing at 0 or 1. |
| Beyond an overhead order map's edge | A texel goes last. A streak never lights there. |
| Light on a layer with no normals | `moon × 5.1 + glow × 0.75`, the same for every texel. `moon` is the authored colour. `glow` is `cityGlow`'s colour times its strength now, and on an overhead layer times `min(300 / height, 1)`. |
| Light on a texel with a normal `n` | One result per texel, at its middle: `L = moon × (0.2 + max(n·m, 0)^1.5) + glow × (0.05 + 1.05 × max(n·g, 0)) × reach`. `m` points to the moon, flattened onto the image plane and made unit length. On a horizon layer `g` is (0, 1, 0.3) made unit, in the normal's axes, and `reach` is 1. On an overhead layer, `u` is the texel's place from the pivot in heights: `g` is (u, 0.5) made unit, so light comes from the city all round, and `reach = 0.3 + 0.7 × min(length(u) / 2.4, 1)`. |
| A streak's light on its own overhead layer | Before stepping, adds `color × F × (0.55 × max(n·s, 0)^1.5 + 0.05) / (0.45 + 1.5 r²)`. The light hangs 0.35 heights behind the sheet over the order map's darkest texel; `r` is its distance in heights and `s` the way to it. `F = smoothstep(0, 0.15, c) × (1 − smoothstep(0.3, 1, c))`, with `c` the control. |
| Stepped tones | `L`'s largest channel `p` goes to `((floor(11 √p) + 0.5) / 11)²` and the other two scale with it. Light with no normal is not stepped. |
| Backdrop | From `horizon + glow / 2` to `zenith` in bands of 1/11 of `0.815 × tan(elevation)`, eased by `smoothstep(−0.05, 0.6)`. No dither. |
| Colours | Linear RGB in script and section. Colour and glow images are sRGB. Normals follow the world normal-map convention. |
| Counts and indices | 0-based. Absent image 65535, absent control 255. |

## Where code lives
- **`crates/sky`, new, over `level-format` alone.** Descriptors, the one validator, image checks, skip map and section assembly. Compiler and development engine both call it, so they cannot disagree. PNG decode sits behind a feature a release engine leaves off. It is its own crate because `level-format` and `foundation` have over ten dependents each.
- **The seam between Tracks 2 and 3 is one versioned JSON document**, the brief's Boundary inventory: a mod's skies, controls, layers and failed layers. `crates/sky` owns its Rust types and reads it. Track 2 feeds it from fixtures through one function in the compiler, "this mod's skies"; Track 3 makes that function run the script evaluator, and adds nothing to the types.
- **The seam between Tracks 2 and 5 is the decoded section.** Track 2's loader hands over checked, decoded sky data. Track 5 turns it into `render-cpu`'s `LevelSky` and installs it. No engine build reads sky PNGs to draw a compiled level; only a development build's live preview does.
- **The seam between Tracks 3 and 6 is a parsed, checked command.** `control.set` returns a list of one step, `{ primitive: "setSkyControl", args: { control, value, periodMs? } }`, and `control.play` a list of one `{ primitive: "playSkyControl", args: { control, periodMs } }`, with `control` the control's name. Track 3 owns the constructors and one parser each, shaped as `setGhostAudio`'s is: a bad argument warns and drops that step. Both are host consequences. Until Track 6, applying one does nothing.
- **The seam between Tracks 3 and 7 is one function in `crates/scripting-core`** that evaluates a mod's sky module and returns the same document the build gets. It is compiled out of a release engine. The clock and random pins both evaluators run are one text in `foundation`, and which file is the sky module is one function in `crates/sky`; a mod with both `skies.ts` and `skies.luau` warns and shows neither, as two start scripts are refused. Track 3 builds it and tests the two against each other; Track 7 calls it.
- **`crates/level-format`:** the id 65 section and class 3. Bytes only.
- **`crates/render-cpu`:** texel rules as the shader's CPU reference, GPU packing, the control limiter beside `flash_clamp`.
- **`crates/renderer`:** the sweep, pipelines, upload and timing pair.
- **`crates/net`, `netcode`:** the envelope record. **`crates/postretro/src/sky/`:** control state, host apply, client intake, the carry.
- New modules are split at creation (`development_guide.md` §2). `main.rs`, `wire.rs` and `light_membership.rs` are already far too long: add a call or a `mod` line there, never a body.

### What Track 2 left for later tracks
- **Track 5.** `LevelWorld.sky` holds the section with its images still compressed. `decode_skies` hands images over one at a time by table index; drop the section after. Indexes stay valid when a layer is dropped, and an image only a dropped layer used is still handed over.
- **Track 5.** A horizon layer's speed is already the signed scroll across its centre, and 0 past 180° of arc. The skip map ignores an overhead layer's `visible` maps and streaks, which are fixed in the sky: test them when drawing.
- **Track 6.** The 500 ms blink floor is written in both `crates/sky` and `render-cpu`. Give it one home.
- **Track 7.** Release builds name the engine package, so `sky` compiles without `png`. A whole-workspace build turns it on for everyone. Prove the shipped binary with the release row, not a workspace build.
- **Track 7.** Luau's checker refuses neither an unknown prop nor a `streak` on `visible`; only the build warns. In a `--!strict` file, a `defineSkyLayer` function whose props carry no type fails at its second use, so the docs' Luau examples annotate them.
- **Track 7.** The docs say: a sun with `_shadow_type sdf` never comes in by a sky; a scripted sun changes baked light only in a level that shows a sky and has some static light.
- **Track 8, what the light is.** An area light made from a sky face. `area_light/` bakes one into the lightmap, probes, characters, movers and scatter already; the track gives it an emitter it does not know about today.
  - *Every ray that ends on a sky face stays black.* The light arrives as direct light, and its bounce through the walls it strikes. `SKY_COLOR`, and the readers that find no patch there, do not change. Giving one of them the sky's colour lights the room twice.
  - *Emission.* A face's radiance is the sky's mean over the directions out through it, weighted by the cosine to its normal. Parallax is read at the sky's anchor, so faces with one normal have one colour. Work it out once per sky and normal. Divide it by π for the light's radiance. A lit surface draws albedo × irradiance with no 1/π, and `reflected_radiance` in `sh_bake/bounce.rs` takes that π back out when the surface gives bounce. A sky drawn at C must light as a wall drawn at C does. Without it a white floor under an open sky draws at about three times the sky.
  - *Brightness and hue.* Reach reads a light's intensity and never its colour. Take intensity as the largest channel and hue as the colour over that, black giving no light.
  - *Sprites.* Billboard scatter turns a sprite to face each light in turn and adds them up. Under a sky of five even sides a white sprite draws brighter than the sky, up to 2.8 times by arithmetic; under one light over all five, at about the sky. Lamps do this today. Measure smoke on the rooftop both ways and tell the owner. Do not change the π to hide it.
  - *Which sides emit.* `light_area` takes sides with an `_e` map, and stops the build with none. Sky sides are a second way in. Exposure, one-sidedness and overlap should follow what the `_e` sides get. A side whose texture names a sky is a sky side, `_e` map or not.
  - *Captures.* `resource_management.md` §5.2 shows every `light_area` face at its glow. A sky face is the exception: a miss, as now (S48).
  - *Unasked lights are not entities.* A script finds none by tag, and no message names one as if the author placed it. In a trial the texel-step check did, many times over (`living-sky/research.md` §9).
  - *Scripted lights* bake direct weights as any animated area light does, but not its bounce (S46). That joins id 34 through a bounce-only list: the static list would bake its direct part too, in id 35, scatter and the mover channel. In id 27 the light keeps its roster slot and has no entries, in the plan and the bake alike.
  - *How lights fade.* This stands alone and can land alone. Two rules carry it: brightness is a share of the authored strength, and brightness, colour and aim are three channels with a clock each.
  - *Authored strength.* Only brightness is lost today: `check_play_count_completion` multiplies the last key into `intensity`, while colour, aim and radius replace. Give `LightComponent` its authored strength beside `intensity`, set wherever a light is made and where a hot reload replaces `intensity`. Every reader multiplies `intensity` by the running curve, so while one runs `intensity` holds the authored strength, and the step that installs the curve puts it back. At rest the share is `intensity` over authored. Scripts do not see the field: a serde skip covers both `handles_to_json` and `ffi.rs`.
  - *Where the light stands.* A glide, a clear and a colour change each need the brightness at the moment the step lands, and a clear the colour too. Sample at the step's own script time (`presentation_script_time`, the clock the bridge settles by), never last frame's value: a 100 ms fade falls a sixth in one frame (pin K28). Work it out before `after_apply` captures the write, so the record carries it. `eval_effective_brightness` has the arithmetic, but it sits above `lighting`, needs a start that only the bridge holds, and says 1 for a light at rest. So move the sampling down, add colour, and record each run's start as its step lands. A run started this tick is at its first key. Floor a sample at 0, since the spline dips below.
  - *Shadow slots.* Shadow ranking and promotion take a light with an animation and no brightness curve as full, and lose the settled value when a component changes. Give them the strength at rest, whether a colour runs, a clear landed or a guest was seeded.
  - *One clock in the shaders.* A descriptor has one period and phase, and brightness and colour both read it, in every compose pass, forward, movers, characters, sprites and water. Either the descriptor grows by a clock for colour, or the bridge samples one channel on the CPU and repacks each frame while both run, as the radius channel does. Its last 8 bytes are not spare: shaders read them as the aim keys' place, though nothing fills them yet. Measure the CPU way with a crowd of lights before choosing it.
  - *Keys.* `buildFade` makes 16 keys because the curve is a spline; a glide makes the same 16 from where the light stands, or a fade would ease.
  - *The build* reads light steps as plain data (`collect_membership`) and passes `brightnessTo` already. But any `levelLoad` step with no `startActive` marks a waiting light lit, over `_start_inactive`. One with `brightnessTo`, or a clear, must leave its start as the map set it, or the light opens full and the glide has nothing to do.
  - *Fades in co-op.* A light record carries `intensity`, folded if a fade was done. A guest applies it and never takes it as the authored strength, which its own level gives. Crossings, UI presses and others run on every machine (`networking.md` §Presentation state), so a guest needs that strength too. On a networked entity the placement may set it (`initial_intensity`), and a guest builds its copy from the descriptor alone (`materialize_net_descriptor_presentation`). So the light record carries it. These judge one run and must judge three, or a colour change restarts the fade: `same_animation` and `anim_start` in the capture, `LightBridge::update`, `runs_animation`, `seed_light`, and `start_installed_presentation_animations` on a swap. The capture knows a start only from its own records. Ask the run itself, or a joiner replays a fade that a crossing began (pin K34).
  - *Panels at `light 0`.* Strength 0 loses the share, so its settled brightness stays a one-key hold, now in the brightness channel alone. A colour change no longer replaces it, and a clear makes one.
  - *Small ones.* A clear drops a running aim and leaves the cone where it was drawn. An equal animation written again keeps its clock today; a fade with a `from` must restart.
  - *What says otherwise today.* `docs/scripting-reference.md` §LightAnimation, §LightComponent (`animation`, which must say what it shows when several run), §Area lights (the `light 0` and "second shot" sentences), `fade`, and §Raw install and clear steps ("The last executed step wins"); `docs/level_design.md` and `rendering_pipeline.md` on `light 0`; `fade` in the typing templates; the doc comments on `setLightAnimation`, `LightAnimation` and `LightSnapshot`; the comments in `switch-demo.ts`, `reflection-probes-test.ts`, `after_apply` (`presentation_capture.rs`) and on `check_play_count_completion`. Walk every dev script that animates one light twice, in both languages: `coop-presentation-test`, `airlock-seam`, `switch-demo` and `reflection-probes-test` at least. `docs/level-seams.md` copies the airlock's.
  - *Movers and that bounce.* A pose's stored bounce replaces id 34, so each pose sum adds the scripted sky light's mover-absent bounce unchanged, all its bounces and once. Add it at the probe. A pose also takes id 34's later bounces (`mover_probe_channel/absent_bounces.rs`): keep those and the posed bounce static only, or the sky's later bounces count twice. Added to patch radiance instead, the door would block it. A probe enclosed at a mid pose stays dark (`mid_pose.rs`), this bounce included. Leaving it out elsewhere would take it from every probe a mover touches. It is fixed and no mover gates it, which keeps the rule that no mover term covers a light with a curve; say so beside that rule in `rendering_pipeline.md`.
  - *Keys left out.* The parser fills in `light` 300, white and `_glow` 4. Carry whether each was written, or the sky's own colour and the `_glow` warning cannot be told from the defaults.
  - *A dropped sky.* `area_light/exposure.rs` stops the build on a light with no `_e` face. One with sky faces must pass it, whatever becomes of the sky.
  - *Which sky.* `SkyFaces` records that a face shows a sky, not which one. The bake needs the index.
  - *Keys.* Light keys take the emission alone, so a sky edit that leaves every face's colour alone rebakes nothing.
  - *Order.* The sky stage cannot simply move up. It takes geometry, which needs the light namespaces, which need the area lights resolved. It uses geometry for drawn texture names and face corners, which the partition's faces should supply, and for the Build Summary's face counts and `flag_faces`, which can stay late. The white warning waits for the sky too.
  - *Tests that will turn.* `a_warm_build_serves_the_sky_and_an_edit_rebuilds_it_alone` asserts that a colour edit bakes no light, and `sky_sun_compile.rs` that a coloured sky bakes like a wall. Three assert that an animated-only level has no blocks: `animated_only_map_compiles_at_sh_budget_with_empty_static_lightmap`, `levels_without_static_lightmap_lights_complete_and_analyse_every_mover`, and `single_animated_fixture_uses_weights_only_with_a_static_block_frame`, which is ignored by default.
  - *Levels with no static light.* Do this first: it stands alone and can land alone. Where `static_lights` is empty, `atlas_layout.rs` plans no charts and `lightmap_stage.rs` bakes no blocks, so animated lights get no weight maps (`build_placed_animated_light_chunks`) and the runtime will not compose them (`AnimatedLightmapPlan::NoBlockFrame`). Gate each on whether the level has any static or animated baked light, SDF-shadowed ones too: a level of static SDF lights already bakes black blocks this way. The same test sits in `gate_runtime_pool`, `bakes_nothing` in the stage's memory estimate, `fused_lighting_stage.rs`'s finished-or-skipped report, `bake_prepared_lightmap_controlled` and `light_setup_stage.rs`'s warning. A level whose sky is all scripted is one of these.
  - *What that costs.* Measure the black blocks in level size and lightmap memory, and report it. Such a level now meets the limits every lit level meets: the animated block cap, the pool's layer limit and the chart size limit. One that builds today can fail, so the docs say so.
  - *White.* With no blocks, `upload_placeholder_irradiance` fills the lightmap with white. A level that shows a sky needs black there, a pool the GPU refuses included. Pass the renderer whether the level shows a sky.
  - *Docs.* `docs/level_design.md` says the sky lights nothing and that bounce light and reflections see it as black, and its `light_area` section says a light with no `_e` face stops the compile. It also says a scripted sun needs some static light, which stops being true. `context/lib/build_pipeline.md` states the white rule twice, under the mover light gate and at id 22, and says that a map with no static light cuts no charts, plans no placements and skips the bake. `area-lights-demo.README.md` tells of the white too.
  - *Preview.* Its rebuild warning speaks only of sunlight, and `PreviewLevel` keeps the baked skies without their images, so it cannot see a repainted one.
- **Track 9, the patent rules in `living-sky/ip-check-reflections.md`** bind it, beside S1–S14. Hand them to the builder whole. What they settle:
  - *Three stored things, one sum.* The capture's walls, with black where a ray left by the sky; the share of rays that did; the sky's picture. `walls(corrected) × live-light ratio + share(corrected) × picture(plain)`. `fluid_reflection_sample` and `glossy_overlay_sample` multiply the whole capture by the ratio today.
  - *The share is baked, and nothing chooses.* No test of the stored distance, of the plain direction or of a wall in the way. The picture has no walls in it, so there is nothing to stand in for.
  - *States.* Two pictures at most, weights that add to 1, mixed at the pixel. The fade runs on the clock. No control, light or curve enters it.
- **Track 9, blurred faces.** `prefilter.rs` blurs walls and share by the face's lobe, and drops texels behind the face. A picture is shared by faces that point different ways, so it blurs over the whole sphere by the same lobe. Near a face's horizon the two differ: the glossy-floor test states its tolerance there. A glossy face never reads an unblurred copy.
- **Track 9, light shares.** `ShareSums::add` leaves out of the captured total a sample that ends on a sky face: it adds nothing to the walls. A scripted sky light is one of the lights the ratio follows, by its direct light alone: counting its bounce in its share would fade that bounce in reflections (S48). Track 8 sets this, since shares exist already.
- **Track 9, state on the host.** `setSky`'s argument check sits in a crate that `script-compiler` and `sim` both depend on, or build and host would judge a step differently; `setSkyControl`'s is in `sim`. `setSkyControl` covers the host tick, the wire, late join and the seam carry. It has no waiting call, and a new call starts from a mixed value. Each sky's state needs the one left, the one coming, when the fade began and how long it takes, in the record and the carry. The one waiting is the host's alone: it goes in the carry and not on the wire, and a client starts a fade when the record says the host did. A client that kept it and ran it by the clock could show a state the host had replaced (pin K24). A peer with the limiter on runs behind the host and keeps the newest record it has not shown. It fades to that record's coming state from the state it shows, never from the one the record left, which would jump. A restart clears it.
- **Track 9, bindings.** Water's fragment stage has no storage buffer free. The share and the pictures fit as textures; a capture's sky and the fade go in a uniform.
- **Tracks 8 and 9, read before starting.** `colour_in_direction` (`render-cpu`) gives the sky's colour in one direction, from its anchor, but is not ready to bake through:
  - It uses std `sin_cos`, `atan2` and `powf`. Bakes need `libm` (`development_guide.md` §3.7), and `render-cpu` has no clippy list to catch it.
  - `level-compiler` has `render-cpu` as a dev-dependency only. A normal edge must pass `layering_invariants_hold`.
  - It packs a sky frame on every call. Split that out: a bake calls it per ray.
  - It reads the clock at 0, so blinks bake in their opening state.
  - It darkens a streak by setting the streak's control to 0, which also moves everything else that control drives. `DrawnControls` keeps `streaks` apart from `values`: zero those alone (pin K11).
  - For a sky picture's cache key, digest what this function reads, not a hand-kept list of fields. Beside the list in `living-sky/research.md` §6 it reads `tilt`, `dither` and `emissive`.
  - A ray that hits nothing stays black. Only one that ends on a sky face has a sky to read.
- **Known and left.** A shot that hits a mover within about 1 mm of a sky face leaves no impact.

## Draw
- Sky faces keep the depth pre-pass and draw in forward with depth `Equal`, as a sweep of their own.
- Forward has one, two or three colour targets. The sky has a pipeline for each: colour everywhere, D_static masked off, and the same colour in the highlight-free target.
- At most 16 sampled textures and 8 storage buffers for the stage, whatever a level holds. Sixteen layers with several images each cannot bind one texture apiece, so images share textures and are read by integer fetch.
- The sweep has its own GPU timing pair.

## Cost gate
On a test map, one view filled by a single face, at 1920×1080, on the GTX 1660 Super. Two bakes: the face wears brick, lightmapped, with normal and specular maps and no dynamic light, relief or gloss; then the face wears the full nine-layer rooftop sky. The view is pitched so overhead and horizon layers overlap most. Ratio: the sky pass over forward's brick pass, medians of at least 300 frames after a pilot run, skipping on. Measure at rest and mid-collapse.

- At or under 3 in both: continue.
- Over 3 in either: stop, and report the per-layer cost and the options.
- **Result, 2026-12-25:** 1.13 at rest and 1.16 mid-collapse. Without skipping, about 2.2. Re-measured 2026-12-26 on the compiled, drifting sky with its 256-texel bolt images: 1.11 at rest and 1.17 mid-collapse. The 8-texel skip tile stays: it halves the full sky's cost and adds about 0.01 ms to one layer. With both decks tilted 20 degrees the pass is no dearer. Blending the drift under each cell, with `dither`, doubled the pass (2026-12-26, GTX 1660 Super, 1080p, two rounds): 2.24 and 2.25 at rest, 2.36 and 2.34 mid-collapse, 3.6 and 3.8 ms against 1.6. Within the gate, with little left for a heavier sky. A second pair of cloud banks (2026-12-26, eleven layers, same machine, two rounds): 2.46 and 2.43 at rest, 2.53 and 2.52 mid-collapse, 3.9 and 4.0 ms against 1.6. The rooftop's view straight at the new pair took 4.5 ms with it and 4.2 without: start the performance follow-up from that view, which costs more than the gate's own. Later tracks keep `tools/measure_sky.py` running and stay under the gate.
- **Mac result, 2026-12-26** (Radeon Pro 5300M, Metal System Trace, median of two runs, commit 8e1e1fa97): at 3840×2160, 1.53 at rest and 1.59 mid-collapse, 25.9 and 26.8 ms against 16.9. At 1920×1080, 1.93 and 2.00, 8.5 and 8.8 ms against 4.4; the sky ran at a core clock about 12% higher there, so at equal clocks it is nearer 2.2. The 1080p brick's mid-collapse runs idled at a low clock, so both 1080p ratios divide by the brick at rest, which is the same view. Within the gate. Fewer layers and skipping off were not timed on the Mac.
- **Performance follow-up:** `living-sky--performance`, its own brief. A leaner shader with the same picture is on `main` (PR #806) and takes the rooftop's cloud-bank view from 4.5 to 3.2 ms on the GTX 1660 Super. The ratios above predate it.

## Tracks
Tracks 8 and 9 run in order, each on a new branch from `main`. Builds never overlap: the machine is disk-bound. Tracks leave their work uncommitted and list the files they changed; the orchestrator commits. No track stashes, resets or checks out. Files stay LF.

| # | Track | Owns | Brief rows | Model |
|---|---|---|---|---|
| 0 | Cyberpunk surface textures for the rooftop | `tools/` generator and its test, `content/dev/textures/cyberpunk/` | none; owner's eye | sonnet |
| 1 | Cost slice: nine hard-coded layers through the real sweep, layout and CPU reference | `render-cpu` sky, `renderer` sky | none closed; Cost gate | opus |
| 2 | Format, class 3, `crates/sky`, compiler faces and bake, loader | `level-format`, `sky`, `level-compiler` except ray tracing, `level-loader`, `physics` impacts | Faces and build, less script and preview rows | opus |
| 3 | Script surface: `postretro/sky` in both languages, name sugar, evaluator mode | `sdk`, `script-compiler`, `scripting-core`, `sim` typings | script rows of Faces and build; first row of Control | sonnet |
| 4 | Sun through sky faces, in every bake that traces it | `level-compiler` ray tracing and its callers | Sun | opus |
| 5 | Full drawing from the section: helpers, streak light, skip map, mirror | `render-cpu` sky, `renderer` sky, installs | Texels; the skipping rows | opus |
| 6 | Controls: host apply, wire, client, limiter, carry | `net`, `netcode`, `postretro/src/sky`, limiter | Control | opus |
| 7 | Live preview, rooftop content, docs | `postretro` preview, `content/dev`, `docs` | preview row; Manual, made ready | sonnet |
| 8 | Second stride: sky faces as area lights | `level-compiler` area lights, atlas and lightmap gates, `render-cpu` sky colour by direction, `renderer` lightmap placeholder, the preview's warning; for fades, `entities`, `lighting`, `sim`, `net`, `netcode`, `scripting-core` and the light bridge | Second stride | opus |
| 9 | Third stride: a sky's own picture, and its states | `level-compiler` capture and pictures, `level-format`, `renderer` probe read and its `render-cpu` reference, `script-compiler` to find states, `sdk`, `foundation`, `entities`, `sim`, `postretro/src/sky`, `net` and `netcode` for `setSky` | Third stride | opus |

Tracks 0 to 7 are done, reviewed and on `main`. Tracks 8 and 9 have not started. One row holds only for compressed builds: a raw section has no checksum, so a flipped byte in a raw sky image goes unseen.

Review runs once before each pull request.

## Gate for every track
Set `CARGO_INCREMENTAL=0`; build in this worktree's own `target/`.

| Command | Expected |
|---|---|
| `cargo test -p <crate> <filter>`, narrowed to one target, for each crate touched | `ok`, and a count above 0 |
| `cargo test -p xtask layering_invariants_hold` | 1 passed |
| `cargo run -p xtask -- crate-graph --check` | exit 0 |
| `cargo clippy -p <crate> --all-targets -- -D warnings` | exit 0 |
| `rg -n "h21\|hash\|noise\|random" <sky shader and reference files>` | no match |

Each brief row a track owns has a test that fails without the work, named in its report. A row it cannot close is reported open, with the reason.

## Open
- The horizon fade and a streak's reach stay as Track 5 left them: the stills showed no fault in either. The owner judges both in motion.
- `E25--seamless-seam` is on `main` (PR #820).
