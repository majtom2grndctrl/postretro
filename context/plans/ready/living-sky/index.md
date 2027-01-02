# living-sky

Brief · resumable · reads: `context/lib/rendering_pipeline.md` §7.2, §7.3, §7.3a, §7.3b, §7.8, §10, §13 · `context/lib/build_pipeline.md` §Compiler pipeline, §Ray traversal, §Build Cache, §PRL section IDs · `context/lib/resource_management.md` §3, §4.5, §4.8, §4.9, §5, §9 · `context/lib/networking.md` §Current contract, §Level identity · `context/lib/scripting.md` §1, §2, §10.4, §12 · `context/lib/player_options.md` §4 · `context/lib/testing_guide.md` §Resource bounds · `context/lib/boot_sequence.md` §2, §3, §4 · `context/lib/entity_model.md` §7e · the plans `see-through-surfaces` and `E25--seamless-seam` · `context/plans/done/reflection-probes/` · `../living-sky-contract.md` · `research.md` · `ip-check.md` · `ip-check-reflections.md` · `mockup.html` · read at b95ea158

## Status
The first stride is on `main` (PR #805) and shipped in 0.5.0. A row ticked under Acceptance passed on that pull request's record. The owner signed off the second stride on 2026-12-31, and the brief went to `ready/` for what is left. Build the second stride next, then the third. Comments in code name this brief under `in-progress/`, where a claim puts it back.

| Left | Waits for | Whose |
|---|---|---|
| Second stride: sky light in rooms | The owner's word to build. Signed off 2026-12-31, its light fades added 2027-01-01. Not started | A builder of this brief |
| Third stride: the sky in baked reflections | The second stride | A builder of this brief |
| With the seam, first row: the build warning | Nothing. E25's checkpoint 2 is on `main` (PR #808): `seam_own_cells` is the list to read | A builder of this brief |
| With the seam, the other five rows | Nothing. The swap is on `main` and runs the carry (PR #820). Match each row to its test, add what is missing, then tick it | A builder of this brief |
| Manual | The owner's eye, a two-machine session, load time, and Mac timings with fewer layers and with skipping off | Owner |

Two first-stride rows stay open, each for a known gap:
- *A flipped byte.* A raw-coded image has no checksum, so there it goes unseen. zstd, the default, catches it.
- *The type tests.* Luau's checker accepts an unknown prop; only the build warns.

**The later strides' plan** was reviewed and signed off with the rest on 2026-12-23, as one stride. On 2026-12-30 it took in what the first stride's builders found and three rounds of detail review against source, and the owner split it in two: light in rooms did not wait for the reflections' script words. On 2026-12-31 the owner changed how both work (Decisions), and three reviews of that form ended with no Blockers. On 2027-01-01 the owner settled the third's script words, one call, `setSky`, in place of named states, and added to the second how lights fade: one that fades out can come back, and a fade can start where the light stands. `ip-check-reflections.md` binds both. `living-sky-contract.md` lists the code each one touches.

The sky's cost has its own brief, `living-sky--performance`.

**Depends on** (owner): `see-through-surfaces`, first stride only: the class table, the `materials.toml` keys and the draw sweeps by class. On `main`.

**Built beside `E25--seamless-seam`.** Neither waits for the other (owner, 2026-12-24). The first stride can merge with rows under Acceptance, With the seam, still open; this brief goes to `done/` only when they close. The swap is on `main` since PR #820.
- **The build warning** reads the compiler's list of a seam's own cells, from E25's checkpoint 2. Section 63 will not do, since a seam whose window has no camera cell has no record there.
- **The carry** runs at the swap and at a seam's fallback. E25 is done and ticked none of this brief's rows, so the sky's builder closes them.
- **Memory.** Sky textures hold claims on the memory ledger, which E25's fit guard reads. The whole-load bytes checkpoint 2 prices also count a level's sky images, as allocated on the GPU (`LoadTerm::SkyImages`).

## Problem
Owner-raised capability. A level has no sky. A mapper who wants an open rooftop must seal it with a painted ceiling, which reads as a ceiling and blocks the sun. The owner wants a sky that looks pixelated like a 90s game, with pixels that act in ways a 90s game's could not.

When done, a brush face wearing a sky texture shows a sky: clouds lit texel by texel and drifting at different speeds, a city skyline with windows switching on and off, cloud banks between towers. The sky answers what happens in the level: a thrown switch or a destroyed transformer blacks out the city, a collapsing tower crumbles, raises dust and opens the clouds, and every player sees it. Sunlight comes in through the face. In the second stride its faces light the level in the sky's own colour, and a script can fade the faces an author takes over. In the third the level's baked reflections show the sky, and one script call changes the sky and its reflections together. Skies are built from shared parts and tokens, as a UI design system is.

## Decisions
Placement: layer kinds, texel rules and flash limits are engine mechanism. What a sky holds is content: script that returns plain data, and PNGs. The compiler evaluates and bakes it; a shipped game's runtime reads only the level. Control changes are host gameplay state; drawing is per peer.

**Which faces are sky**
- **The texture decides** (owner). A texture's `materials.toml` table names its sky, so one level can show different skies in different rooms. Follows `see-through-surfaces`, but per face: a brush can wear sky on one side and brick on the rest.
- **A sky face stays a wall.** Its brush stays in the tree, seals and buries, and the face stops movement, shots and sight, as opaque does. A shot that ends on it draws no impact. `sky` beside `surface`, `shots` or `sight` wins, and warns.
- **On a see-through brush, see-through wins** (owner). A brush with a sky side and a fence or glass side seals nothing, as `see-through-surfaces` rules. The sky side still draws as sky and still stops movement, shots and sight, but neither sunlight nor sky light enters through it. The build warns, naming both textures, and says to split the brush. Rejected: letting sky win, which would turn a window solid for a texture on another side.
- **Static world brushes only.** A mover wearing a sky texture draws the texture's own PNG and warns.
- **A broken sky never stops the build.** A missing or unreadable sky draws the texture's own PNG as an opaque wall. A layer with an unknown kind, a missing image or a bad value is dropped. Each warns, naming the sky, the layer and the field: `materials_toml` sets this policy.

**Authoring**
- **Skies are defined in script** (owner), so an author can share tokens, build shared layers and derive variants.
- **The build reads them through the script evaluator that already runs level scripts.** `skies.ts` at the mod root lists the mod's skies (owner); it evaluates that module alone, so a fault elsewhere in the mod cannot take the sky down.
- **One validator, both readers.** Compiler and engine check the same data by the same code, in a crate with no script engine. The skip map comes from there too.
- **Everything is named by its `const`** (owner), as damage types are: a control, a sky layer, a sky. `materials.toml` uses the sky's name. Luau passes the name first.
- **One bad layer costs one layer** (owner). A script error inside a `defineSkyLayer` function becomes a note in the data; the validator drops that layer and warns with its name. Without this, an error would reach any level script that imports the sky, stop the build, and in play cost the level all its reactions. An error outside a layer function follows the importing script's own rules.
- **Development builds preview live.** Saving a sky script or image updates the running level, and warns when the baked light no longer matches. Which faces are sky still needs a recompile. Reloading an image in a running level is a development-only exception (owner; `resource_management.md` §9).

**What a sky is**
- **An ordered list of layers, farthest first** (owner). Each layer covers what comes before it by its alpha. The layer is the unit later work adds to: kinds live in the engine, with no modder shaders and no placeholders.
- **A closed set of kinds.** Overhead: a flat sheet at a height, for cloud decks and stars. Horizon: an image wrapped round the horizon, for skylines, signs and cloud banks. A horizon layer's bottom row fills everything below it.
- **Images are authored** (`resource_management.md` §9). Beside `name.png`, `name_n.png` holds normals and `name_e.png` glow, as for world textures. No noise, blur or image is generated at runtime.
- **`emissive` sets how bright a layer's glow image is, as it does for a world texture** (owner, 2026-12-25, after the reviews). Same name, same rules: a number that scales `_e`, 1 when absent, 0 with no `_e`. `glow` decides which texels are lit; `emissive` how brightly. A streak's brightness is its `color`'s.
- **A property says what changes; a helper on it says what decides it** (owner): `glow: drivenBy(power)`. A control can drive a layer's glow, whether each texel is **visible** at all, its speed, and the strength of the sky's lights. A new property or helper adds one word.
- **The order map is what makes the pixels act.** It is a grayscale image that stores when each texel goes: black first, white last. Each use names its own, always as `order`, so one skyline can lose power in one order and fall in another. With no map, every texel goes together.
- **Transparent in an order map means outside the effect** (owner). `drivenBy` and `blink` leave the texel on; `streak` never lights it. An artist paints the tower that falls, and the rest of the city stays.
- **A horizon layer's order map lies on its image. An overhead layer's is fixed in the sky.** Clouds drift and repeat; an opening in them must do neither.
- **Clouds go from their edges inward.** `visible` on a layer with soft alpha thins each texel by its thickness before removing it.
- **Stutter is a flicker** (owner). As a texel goes, it relights twice within a short, fixed stretch of the control's travel past its painted place. A window painted as one shade flickers as one. Nothing about it is random, and the engine never looks for windows in an image (`ip-check.md` S3, S4). Every transition has finished with the control at 0 and has not begun at 1.
- **State first, then blend.** On and off are decided per texel, and the results are blended across the pixel. Filtering an order map first would invent times nobody painted.
- **Sky images are stored losslessly** (owner), one copy however many layers or skies use one, and reach the GPU uncompressed: block formats would smear hard texel edges and corrupt order values.
- **A damaged image counts as a missing one.** The loader checks sizes before it decodes, decodes one image at a time, and keeps no copy after upload.

**Look**
- **One lit result per texel** (owner), in stepped tones. Every pixel in a cloud texel shares it, as `rendering_pipeline.md` §7.3's texel highlight does.
- **Fixed grid** (owner). An overhead layer's cells stay still in space and the pattern slides beneath, so cloud edges form and dissolve cell by cell, as the water shimmer does.
- **Neither has a setting yet** (owner). Highlights offer `render.specular.style`, `pixel` or `smooth`; a sky is pixel only, because its texel rules are what it is for. A smooth style can be added later without changing a sky's script.
- **`dither` frays soft edges** (owner, 2026-12-26, after the brief's reviews). A small painted tile on either kind of layer, still on the grid: where paint is partly clear, black cells go first and white last. It gives the mockup's ragged edges. Grain painted into the cloud image drifts with it, and the edges pulse.
- **One wind** (owner). The sky holds the direction; a layer sets only a speed. A drifting horizon layer must cover 180° or less, and the build takes its scroll from the wind across its centre; a wider one stands still and warns (owner). A full ring would run against the wind behind the player.
- **Layers near the horizon fade** before their texels shrink below a pixel.
- **An overhead sheet can lean** (owner, 2026-12-25, after the brief's reviews). `tilt` lowers it toward the layer's `facing`, so a storm front can come down to one side of the horizon. The sheet stays flat and pivots on the point `height` above the sky's centre. Its texels, drift, order maps and streak light lie on the sheet; the wind blows along it. On the low side it runs down to the horizon and is cut there; on the high side the sky below it is clear. Fading goes by how edge-on the sheet is seen.
- **Parallax is authored.** A horizon layer with a `distance` shifts as the camera moves; one without never does. Overhead layers always do, by height.
- **A sky is placed from its own faces.** Distances, heights and overhead order maps are measured from the centre of the bounds of the faces that wear it. Parallax stops at half a layer's `distance` from there, and an overhead sheet comes no nearer than half its distance from there, which is half its `height` when level. So nobody walks through a skyline. The build warns when a sky's faces reach past that.
- **A streak lights the clouds round it** (owner). On an overhead layer it is also one light, of the streak's colour, placed where its map is painted darkest: the point the bolt starts from. It lights its own layer only, by the cloud normals and in the stepped tones, and fades with distance. It is gone when the control is at 0 or 1. On a horizon layer a streak only glows.

**Draw**
- **Sky faces are their own sweep, with their own shader and bindings.** The forward fragment stage has no texture slot to spare. Cost is paid only where a sky face is visible, and a wall in front hides it like any other face. The face writes its own depth, so fog and every depth reader treat it as the wall it is.
- **Screen-space reflections show the live sky, as if painted on that wall** (owner, every stride): a few degrees off, worst under a low sky, and sliding as the player walks. Where one finds no sky on screen, the baked reflection shows black until the third stride, then the sky state showing.
- **The bake maps where each layer's own image is empty and where it is solid** (owner), and drawing skips what cannot show. Empty: neither paint nor glow can show. Solid: nothing on the image can thin it, by soft alpha or by a horizon layer's `visible`. Anything fixed in the sky or set by the view is tested when drawn: a streak or `visible` on an overhead layer, and the horizon fade.
- **Skipping never changes a pixel**, and only a test can turn it off, as with the lightmap's exact skips (`build_pipeline.md`). Every bake writes the map; there is no production-only bake.
- **It draws for whichever camera asks.** The planar water mirror draws the sky from the mirror's eye, so its picture is exact.
- **It takes no other light.** No lightmap, probe, dynamic light, decal or reflection lands on a sky face.

**Light**
- **Sunlight enters through sky** (owner). A `light_sun` ray that reaches a sky face is lit, whatever stands beyond the face. Every other light treats the face as a wall. This holds for every bake that traces the sun. A sun with `_shadow_type sdf` is traced in play instead: a sky face still blocks it, and the build warns (owner).
- **A sky face ends every other baked ray, and to a reflection it is infinitely far** (owner). A reflection capture stores the distance of a miss there, which `done/reflection-probes` reserved for a sky. A light probe stores the real distance, which is what keeps light from leaking into a room above or beside the sky (owner). The face is black to each of them, so the placeholder PNG lights nothing. Its light and its reflection arrive by the later strides' own paths, and a ray that read it too would count it twice.
- **Second stride: a sky face is a surface light** (owner, 2026-12-31). It lights what it faces as an area light does, with soft shadows: walls, probes, characters, movers. A script may fade light that comes straight from a surface, and Quake III's tools let a sky shader light a level this way. It replaces sky light read by bounce rays, which cast no shadow and could never change.
- **Second stride: every sky face does it unasked.** An author, or an agent without eyes, gets a lit room from the texture alone. A face gives one even colour: the sky's mean over the directions out through it, weighted by how squarely they leave. An orange horizon and a dark zenith still differ, being different faces; within one face they blend. It lights as brightly as the sky draws: an open white floor draws at the sky's own colour (owner, 2026-12-31). Each flat side of a sky is a light of its own (owner, 2026-12-31), so cutting it into more faces changes nothing: how far it reaches, how it fades and how it faces a sprite are the whole side's. A side is all of a sky's unasked faces on one plane, facing one way.
- **Second stride: unasked light is fixed** (owner). It is baked with every control at its start value, a streak dark, and no control changes it. Its first bounce counts in full and `_bounce_fill` scales what follows, as for a lamp.
- **Second stride: an author may take a sky face over** (owner, 2026-12-31). Sky faces on a `light_area` with no `_e` face give that light instead, and a script may fade it. `light` and `_color` left out mean the sky's own; with one set, the other stays the sky's. The face still draws the sky, on screen and in reflections, never a glowing panel.
- **Second stride: a light has one colour,** so one over several sides of a sky gives their mean by area. An author who wants the horizon and the zenith apart makes them two lights.
- **Second stride: a shut door darkens what is behind it as it does for a lamp.** It takes sky light off characters, props and movers. Lightmapped walls and floors stay lit (owner, 2026-12-31), since no mover changes a lightmap today, and the docs say so. Curing that is not this brief's: the roadmap's *World-surface channel* leg, under door and mover light flow, would do it for every lamp. Baked reflections show every door open too, which `drafts/mover-aware-reflection-captures.md` holds.
- **Second stride: a script, or the light's own curve, changes a sky light's direct part. Its bounce stays as baked,** at the strength the light opens with, door shut or open. Quake 2 and Half-Life switched lights this way, and it keeps clear of the claim a lamp's fading bounce raises (`ip-check-reflections.md` S46). A blackout leaves a dim room, not a black one. One that starts dark, by `_start_inactive`, bakes no bounce, and lighting it later adds none. The docs say both.
- **Second stride: for a sky a script fades, the docs teach two lights,** one overhead and one for the sides round the horizon. The owner likes a light per side best, and a surface holds at most four scripted lights, so a sky with five sides cannot have that. Two keep the overhead colour apart from the horizon's and leave two for lamps. One for the whole sky makes the smallest level.
- **Second stride: a light that fades out can come back** (owner, 2027-01-01), every light, a panel at `light 0` included. A brightness curve is a share of the brightness the light was authored with, and the light stays where a finished one ended. Today a finished fade becomes the light's own strength, so one to 0 is for good: a blackout's lights could never return. A lamp with a flicker of its own comes back steady; a script that wants the flicker plays it again.
- **Second stride: a fade may start where the light stands** (owner, 2027-01-01), as `control.set` does. `fade` with no `from` starts at the light's brightness at that moment. Power that returns halfway through a blackout lifts the lamps from half, and a blackout fired twice does nothing the second time. A `from` still jumps there, for scripts that want it. The docs and dev content leave it out unless the jump is the point, as in a lamp that lights from dark at level load.
- **Second stride: an animation changes only what it carries** (owner, 2027-01-01). Brightness, colour and aim each run on their own. A colour change leaves a fade running at its own pace, and a fade leaves a colour cycle turning. Today any animation replaces the whole of the last, so a light jumps.
- **Second stride: waiting to start is the whole light's** (`_start_inactive`, `startActive: false`). Any animation wakes it. What the step does not carry takes its own waiting curve, or the authored value if it has none. A clear leaves it dark.
- **Second stride: a clear stops a light where it stands** (owner, 2027-01-01), as it does an `emissive_volume`. A loop stops there too, so a script that ends a pulse fades the lamp to 1 instead. One that ends a colour cycle alone sets one colour, since a clear would stop a fade too.
- **Second stride: the docs warn of two clears.** A `wait` can end a frame before a fade of the same length, and a clear then leaves the lamp just short; a finished fade needs no clear. On a step every machine runs, such as a crossing's, a clear may stop a loop at a different brightness on each, and nothing evens them out; a fade does.
- **Second stride: old light scripts may read differently,** and nothing bridges them. Fades no longer stack, a fade no longer ends a colour cycle, and a clear no longer brings a pulsing lamp back to full.
- **Second stride: a mismatched sky and room is the author's to make** (owner, 2026-12-31). A script may fade one and leave the other. Nothing warns. The docs and the rooftop level fade both.
- **Second stride: a level with animated or scripted baked lights and no static light bakes a lightmap, sky or not** (owner, 2026-12-30). Its static part is black, so those lights light walls as they do in any level. Today such a level bakes none: its walls draw flat white.
- **Second stride: a level that shows a sky is never drawn white** (owner, 2026-12-30), even under a sky too dark to light it. A level with no sky and no baked light keeps the white.
- **Third stride: a reflected sky is a picture of its own** (owner, 2026-12-31). It shows the whole sphere with no wall in the way, and has blurred copies for glossy faces. Each sky has one for its opening look and one for each state a script asks for, and every reflection capture that sees that sky shares them. A capture keeps its walls, and beside them the share of its rays that left by the sky, blurred alike. Drawing adds the two: the walls, and the sky's picture at that share, read by plain direction with no box correction.
- **Third stride: no light scales a reflected sky,** on a blurred face either (owner, 2026-12-30). Water and glossy faces scale a capture's walls as the lights in it change. One number could not serve a texel that blurs wall and sky together, which is why the two are stored apart. Sky light on a wall is part of the wall and is scaled with it.
- **Third stride: one script call changes the sky and its reflections** (owner, 2027-01-01). `setSky` lists values for controls, such as a blackout's `power.at(0)`. It moves each as `control.set` would, leaves every other control alone, and turns the reflections of each sky that uses one of them. An agent has no eyes to catch a puddle that disagrees with its sky. A room's light stays a step of its own (`ip-check-reflections.md` S43).
- **Third stride: a sky's state is its opening look with the values one call lists** (owner, 2027-01-01). Each state has a whole picture. A call that lists only start values shows the opening look again, which is how a blackout ends. A sky takes the values of the controls it uses, and its picture holds every other control at its start. So a blackout in a storm lists both, and the docs say so.
- **Third stride: the build finds the states** (owner, 2027-01-01) in the `setSky` steps of the reactions `setupLevel` returns, as it finds the lights a script animates. It does not see a mod-wide reaction. A call with values no picture was baked for moves its controls, leaves the reflections and warns; the same values in the level's own script cure it. It still counts as the last call, so it drops one that is waiting (pin K26). A sky no capture sees has no reflection to change, and gives no warning.
- **Third stride: `control.set` and `control.play` change no reflection.** One that followed a control's value would sit nearer a patent (`ip-check-reflections.md` §Later checks). The docs teach `setSky` for a change that lasts, such as a blackout or a fallen tower, and `control.set` for one that passes, such as dust. The rooftop level's blackout moves to `setSky` with this stride.
- **Third stride: the state showing is host state,** as a control is: every peer sees it, a late joiner too. A seamless seam keeps it where the next level has a sky of the same name with a picture for the same values; any other sky shows its start. Level load shows the start. A map that remembers its controls (roadmap, *Revisited-map state and resets*) must remember this beside them: whichever lands second adds it.
- **Third stride: each sky runs one fade at a time, and its last call wins.** One reaction can black out two skies. A call made during a fade waits for its end, and a newer call takes its place. A call for the state coming in drops the one waiting. Of two calls for one sky in one tick only the later counts. At most two of its pictures are ever mixed. Only reflections wait: a call's controls move at once, so the reflection follows behind. It ends on the last call's state. That matches the sky on screen if the call listed every control now away from its start.
- **Third stride: the flash limiter covers states.** With it on, a fade takes at least 250 ms on that peer, a cut included. A state shown before the first drawn frame has nothing to fade.
- **Third stride: a capture reflects one sky,** the one most of its sky rays met, counting only rays on the side its water or glossy face looks toward. The build warns when that side sees two (owner, 2026-12-30): an agent would not see the wrong one.

**Control**
- **A control is its own definition, shared by the mod** (owner): a number from 0 to 1 with a start value. 1 is whole and 0 is gone. Two skies that use one control change together.
- **A level holds the controls its skies use.** Moving any other does nothing. One name with two start values warns, and the first stands.
- **State, not events.** A control applies on the host at its next tick and replicates as `setGhostAudio` does, so a late joiner sees the same blackout. Drift and blinks run on each peer's own clock and may differ.
- **Calls in one tick build on each other** (owner), unlike `setGhostAudio`'s: each starts from what the last one left, so snapping to 1 and then fading works.
- **Level load restores start values.** A `set` without `periodMs` from `levelLoad` lands before the host's first drawn frame, with nothing for the limiter to fade (owner), so a level can open dark. At a seam `levelLoad` runs a few frames after the swap, so a change it makes there shows.
- **Every player in the level sees a whole play** (owner). A client draws a play from its start when it hears of it, a network delay late. One that joins after a play started draws none of it.
- **A seamless seam keeps the sky going** (owner). A control that skies in both levels use keeps its value, a change under way, and a call already made. That call lands ahead of every call the next level makes, so its `levelLoad` has the last word. Waiting script steps are dropped, as at every seam: dust due to settle hangs until the next level clears it, and the docs say so. A `seamless` seam that falls back to a loading screen carries the same, so load speed never decides what a player sees.
- **A sky seen through a seam jumps at the swap** (owner). `prl-build` warns when a sky face touches a `seamless` seam's cells, and the docs say to roof a seam with something solid.
- **Flashes are limited from the first version.** With the flash limiter on, a control crosses its range in no less than 250 ms, and no texel it drives flashes more than three times in any second. A stutter's two relightings count toward the three (owner), so a blackout flickers for everyone, and a control that moves again within that second switches texels as `cut` does. At most three streaks start in any second, and one refused is not drawn. Always, a blink shorter than 500 ms is raised to it, and warns. Limits are per control and per peer, and never reach a script or the wire. A budget shared by a whole sky joins the open list in `rendering_pipeline.md` §7.8, which this extends.

**Bounds**
- A level holds up to 16 controls. A level's sky images hold up to 32 MiB decoded, counted before upload. While a next level waits beside the running one, each holds its own. A sky that would pass the control or image bound is dropped as a broken one is.
- A bad value warns and costs what this table says (owner). A number that is not finite is out of range everywhere, `speed` and angles included.

| Value | Accepted | Otherwise |
|---|---|---|
| `height`, `texel`, `span`, `distance` | above 0 | layer dropped |
| `arc` | above 0, to 360 | layer dropped |
| `tilt` | 0 to 80 | layer dropped |
| `emissive` | 0 to 64 | clamped; not finite reads 1, as in `materials.toml` |
| `emissive` with no `_e` image | — | ignored, with a warning |
| `streak` `width` | above 0, to 1 | layer dropped |
| `streak` `order` | at least one map | layer dropped |
| `blink` `share` | above 0, below 1 | layer dropped |
| `blink` `seconds` | 0 or more; Control raises a short one | layer dropped |
| helpers on a property | up to 4 | layer dropped |
| layers in a sky | up to 16 | nearest extras dropped |
| an image's side | up to 8192 texels | layer dropped |
| `streak` `color` | 0 or more | layer dropped |
| the sky's own colours and light `strength` | 0 or more | sky dropped |
| control `start` | 0 to 1 | clamped |
| states of one sky in a level, its start aside (third stride) | up to 16 | later ones get no picture |
| `setSky` list (third stride) | at least one value, each 0 to 1, no control twice | step dropped whole |
| a control in a `setSky` list that no sky in the level uses (third stride) | — | passed over; the build warns |
| `set` value | 0 to 1 | step dropped |
| `brightnessTo` (second stride) | 0 or more; never with `brightness`, `phase` or `startActive: false`, nor a `playCount` but 1 | step refused, as other bad light animations are |
| `periodMs` | 0 or more; a play of 0 draws no streak | step dropped |

**Shipping**
- **Strides merge separately** (owner). The first is every Decision not marked with a later stride, less what waits for the seam (Built beside `E25--seamless-seam`). The second ships without waiting for the third (owner, 2026-12-30).
- **One rooftop sky ships as dev content** (owner): the Scripting surface's `rooftop`, with three layers from the mockup added. A far cloud bank (5 m/s) goes between the skylines; signs and then a near bank (3 m/s) go in front of the near skyline, behind the dust. Each bank is two layers of 180° facing opposite ways, so the whole horizon has cloud (owner). The blackout order runs out from the power plant.
- **The design rules in `ip-check.md` and `ip-check-reflections.md` bind the build.**
- `docs/level_design.md`, `docs/map-agent-guide.md`, `docs/scripting-reference.md` and SDK doc comments change with the stride that makes them false. The Build Summary lists each sky: layers, dropped layers, controls, image bytes decoded and stored, share of tiles empty and solid, face count.

**Not doing**
- Making `sweep` turn a light. Its aim keys never reach the GPU today (`pack_animation_descriptor`), so it draws nothing. Here they only keep their place when a fade lands.
- A room's light or a reflection that follows a sky control by itself. `setSky` changes the reflection, and a script fades the light in a step of its own (`ip-check-reflections.md` S40, S43).
- Sky light that varies across one face, or moves with the clouds: an area light has one colour. A mapper who wants two splits the brush and ties each part to its own `light_area`.
- Merging layers in the bake: flattening still art is the author's choice.
- Swapping skies in play: controls cover what a script needs.
- Physical debris: a falling tower in the sky vanishes texel by texel behind dust.
- A searchlight beam, a modelled 3D skyline, split-flap displays, block clouds, a sky that reacts to the player: later kinds, none foreclosed.
- A flat cloud deck that swallows tower tops: it breaks the rule that a layer sits wholly in front of the next.
- Clouds that shadow the ground, or a sun that brightens as they clear: sunlight is baked.
- Reading a control from script: the script that sets it can keep its own store slot.
- A quality option: decided from the measured cost, not before it.
- Shadows that characters cast in sunlight: no directional light casts them today. The docs say so.

### Scripting surface
**Settled by the owner.** `research.md` §7 lists the rivals. `defineReaction`, `wait`, `playSound` and `screenShake` already exist.

Tokens are ordinary values. Controls and layers are defined once and shared:

```ts
// skies/tokens.ts — linear RGB, as UI theme colours are
export const night = { moon: [0.10, 0.16, 0.17], sodium: [0.62, 0.20, 0.075], zenith: [0.01, 0.02, 0.03], haze: [0.10, 0.04, 0.02], bolt: [0.74, 0.90, 1] } as const;

// skies/controls.ts
import { defineSkyControl } from "postretro/sky";

export const power = defineSkyControl();            // starts at 1
export const clouds = defineSkyControl();
export const tower = defineSkyControl();
export const dust = defineSkyControl({ start: 0 });
export const strike = defineSkyControl({ start: 0 });
export const storm = defineSkyControl({ start: 0 });

// skies/layers.ts
import { blink, defineSkyLayer, drivenBy, horizonLayer, overheadLayer, type OverheadLayer, type SkyControl } from "postretro/sky";

type CloudDeckProps = { clear: SkyControl } & Partial<Pick<OverheadLayer, "height" | "texel" | "speed" | "glow">>;

export const cloudDeck = defineSkyLayer(({ clear, height = 300, texel = 4.5, speed = 8, glow }: CloudDeckProps) =>
  overheadLayer({
    image: "skies/clouds",                        // clouds.png, clouds_n.png
    height,                                       // metres
    texel,                                        // metres
    speed,                                        // metres a second
    glow,
    visible: drivenBy(clear, { order: "skies/opening", span: 4000, facing: 343 }),
  }));

export const downtown = defineSkyLayer(({ power, tower }: { power: SkyControl; tower: SkyControl }) => [
  horizonLayer({ image: "skies/far_city", distance: 900, glow: drivenBy(power, { order: "skies/far_power" }) }),
  horizonLayer({
    image: "skies/near_city",                     // near_city.png, near_city_e.png
    distance: 240,                                // metres; absent: no parallax
    emissive: 2.4,                                // scales near_city_e.png, as in materials.toml
    glow: [
      drivenBy(power, { order: "skies/near_power", transition: "stutter" }),
      blink({ order: "skies/near_life", seconds: 280 }),
    ],
    visible: drivenBy(tower, { order: "skies/near_fall" }),
  }),
]);
```

A sky lists its layers farthest first:

```ts
// skies/rooftop.ts
import { defineSky, drivenBy, horizonLayer, overheadLayer, streak } from "postretro/sky";
import { clouds, dust, power, storm, strike, tower } from "./controls";
import { cloudDeck, downtown } from "./layers";
import { night } from "./tokens";

export const rooftop = defineSky({
  zenith: night.zenith,
  horizon: night.haze,
  wind: 90,                                       // degrees, as TrenchBroom's angle
  moon: { angles: [-40, 200, 0], color: night.moon },
  cityGlow: { color: night.sodium, strength: drivenBy(power, { from: 0.14, to: 1 }) },
  layers: [
    overheadLayer({ image: "skies/stars", height: 2000, texel: 23 }),
    cloudDeck({ clear: clouds, height: 780, texel: 8, speed: 3 }),
    cloudDeck({
      clear: clouds,
      speed: drivenBy(storm, { from: 8, to: 60 }),
      glow: streak(strike, { order: ["skies/bolt_a", "skies/bolt_b"], width: 0.1, color: night.bolt }),
    }),
    downtown({ power, tower }),
    horizonLayer({ image: "skies/dust", distance: 200, arc: 90, facing: 343, visible: drivenBy(dust, { order: "skies/dust_rise" }) }),
  ],
});

// skies.ts, at the mod root
import { rooftop } from "./skies/rooftop";
export default [rooftop];
```

`materials.toml` links a texture to a sky by name:

```toml
["sky/rooftop"]
sky = "rooftop"
```

A level script moves controls, and needs only their file:

```ts
import { defineReaction, wait } from "postretro";
import { playSound, screenShake } from "postretro/ui";
import { clouds, dust, power, strike, tower } from "../skies/controls";

export function setupLevel(_ctx: unknown) {
  return {
    reactions: [
      defineReaction("transformerDestroyed", power.set(0, { periodMs: 6000 })),
      defineReaction("towerFalls", { sequence: [
        tower.set(0, { periodMs: 4000 }),
        playSound("collapse"),
        screenShake(8, 1500),
        wait(900),
        dust.set(1, { periodMs: 4000 }),
        wait(1600),
        clouds.set(0, { periodMs: 10000 }),
        wait(3500),
        dust.set(0, { periodMs: 8000 }),
      ] }),
      defineReaction("lightning", strike.play({ periodMs: 400 })),
    ],
  };
}
```

In the third stride, `setSky` changes the sky and its reflections in one step:

```ts
import { defineReaction, getMapEntities } from "postretro";
import { setSky } from "postretro/sky";
import { power, storm } from "../skies/controls";

export function setupLevel(_ctx: unknown) {
  const skyLights = getMapEntities("light", { tag: "sky_light" });
  return {
    reactions: [
      defineReaction("blackout", [
        setSky([power.at(0)], { periodMs: 6000 }),
        skyLights.map((light) => light.fade({ to: 0, periodMs: 6000 })),
      ]),
      defineReaction("powerBack", [
        setSky([power.at(1)], { periodMs: 6000 }),  // power starts at 1: the opening look
        skyLights.map((light) => light.fade({ to: 1, periodMs: 6000 })),
      ]),
      // Lists both, or the puddles would show a lit city under the storm.
      defineReaction("stormInTheDark", setSky([power.at(0), storm.at(1)], { periodMs: 8000 })),
    ],
  };
}
```

Luau passes the name and reads props from a table:

```lua
local cloudDeck = Sky.defineSkyLayer("cloudDeck", function(props)
  return Sky.overheadLayer({
    image = "skies/clouds",
    height = props.height or 300,
    texel = props.texel or 4.5,
    speed = props.speed or 8,
    glow = props.glow,
    visible = Sky.drivenBy(props.clear, { order = "skies/opening", span = 4000, facing = 343 }),
  })
end)
```

- `defineSkyControl({ start? })`: `start` defaults to 1.
- `control.at(value)` (third stride) is plain data: a control and a value from 0 to 1. `setSky(values, { periodMs? })` takes a list of them and returns steps, as `control.set` does. With no `periodMs`, it acts at once. Luau: `Sky.setSky({ controls.power.at(0) }, { periodMs = 6000 })`.
- `defineSkyLayer(fn)` returns a function that takes `fn`'s props. `fn` returns one layer or a list. Lists nest at any depth in `layers`.
- A name comes from a direct top-level `const`; TypeScript may pass it first. `defineSkyLayer` without one still works, and its warnings say so. `defineSky` and `defineSkyControl` refuse, as the other named definitions do.
- An image or order map is named by its path under the mod's `textures/`, with no extension, as `materials.toml` names a texture.
- On a horizon layer, `arc` is the degrees its image spans, default 360, and `facing` is the bearing of its centre, default 0. Every bearing reads as `wind` does.
- On an overhead layer, `tilt` is the degrees the sheet leans, default 0, and `facing` is the bearing it comes down toward, default 0. With no `tilt`, `facing` changes nothing. An order map's own `facing` is separate.
- `dither` names an image on either kind of layer; absent, edges stay smooth. A missing or damaged one drops the layer, as an order map does.
- `emissive` is a number on either kind of layer, default 1. It scales the layer's `_e` image, helpers included.
- An order map is a grayscale PNG with alpha. A transparent texel is outside the effect.
- `drivenBy(control, { order?, transition? })`, on `glow` and `visible`: a texel is on while the control has not fallen past its place in the order. `transition` is how it switches: `"stutter"` relights it twice on the way, `"fade"` eases it, `"cut"` switches it once; default `"cut"`.
- `drivenBy(control, { from, to })`, on `speed` and light `strength`: a number, `from` at 0 and `to` at 1. Each form on the other's property is a type error; untyped, its layer is dropped with a warning.
- `streak(control, { order, width, color? })`, on `glow`: only texels the control is passing are lit, in `color`, default white. A list of maps gives one per play; a `set` always uses the first.
- `blink({ order, seconds, share? })`, on `glow` and `visible`: a texel is on for `share` of each loop, default 0.8, starting at its painted place in it.
- On an overhead layer, an order map covers `span` metres of sky, centred straight overhead; `facing` turns it, so its top points that way. Outside it, texels go last. Default: the whole layer.
- An array of helpers is on where all of them are.
- A control's and a sky's name is up to 64 bytes of `[A-Za-z0-9_.:-]`, as an attack mode's is.
- `control.set(value, { periodMs? })` ramps from the current value; absent `periodMs` lands at once. `control.play({ periodMs })` runs from 0 to 1 and rests at 0. Each returns steps, as a member's verbs do.
- `light.fade({ from?, to, periodMs })` (second stride): with no `from`, it starts where the light stands. A raw `setLightAnimation` step says the same with `brightnessTo`, one number, in place of `brightness`. It plays once. The fades of fog and `emissive_volume` still need `from`.
- A plain string where a control belongs is a type error; untyped, its layer is dropped with a warning.

## Acceptance

### Automated
**Faces and build**
- [x] A room sealed on one side only by a sky face builds without a leak; its walls keep their faces.
- [x] A sky texture whose own PNG has clear texels still seals, stops shots and sight, and builds as a wall. With its sky missing, the PNG draws with no holes.
- [x] A brush with a sky side and a glass side seals nothing and warns once, naming both textures. Its sky side draws the sky and stops a shot and a sightline; its glass side draws as glass; the sun lights nothing through the sky side. Split into two brushes, the warning goes and the sun enters.
- [x] A brush with one sky side and five brick sides lights, charts and draws its brick sides as before.
- [x] Movement, a hitscan shot, a projectile, splash and an NPC's sightline all stop at a sky face. The shot and the projectile leave no impact on any peer.
- [x] A missing sky, a sky script that throws outside a layer function, an unknown layer kind, a missing image and each sky value the Bounds table refuses finish the build of a level whose script imports no sky, warn with the names Decisions asks for, and leave the result Decisions names.
- [x] Each value at the edge of its accepted range builds without a warning.
- [x] A throw in the mod's start script leaves its skies building.
- [x] A layer function that throws drops its own layer with a warning that names it; the other layers draw, and a level script that imports that sky keeps all its reactions, in both languages.
- [x] A control, a layer and a sky take their `const`'s name in TypeScript. Renaming the sky's `const` alone warns at the texture that still uses the old name.
- [x] A nested list of layers gives the same sky as a flat one.
- [x] `defineSky` and `defineSkyControl` with no name are refused. `defineSkyLayer` with none still works, and a warning about its layer says it has no name.
- [x] `sky` beside `surface`, `shots` or `sight` makes the texture sky and warns once. A mover wearing a sky texture draws that texture's PNG and warns. Two controls with one name and two start values warn, and the first start stands.
- [x] A sky module that reads the clock and draws random numbers gives the same data in the build and in the engine, on every read, in TypeScript and in Luau.
- [x] The Build Summary gives each sky's layers, dropped layers, controls, image bytes decoded and stored, share of tiles empty and solid, and face count.
- [x] The loader refuses, naming the fault, a surface class above 3, a skip value above 2, and a level whose sky textures and texture map disagree.
- [x] One sky module gives identical data in the build and in the engine, in TypeScript and in Luau.
- [x] A level whose sky images pass the bound drops the sky that crosses it. The compiler's peak stays within the stored section plus one image's decode and encode buffers; the loader's stays within the stored section plus one decoded image, and nothing remains after upload.
- [x] An image shared by two layers and two skies is stored once and counts once.
- [x] A zstd build and a raw build of one level draw the same frame.
- [x] A level with no sky bakes the same bytes as before, apart from the class table's version.
- [x] Editing a token a sky imports, or any of its images, rebuilds that sky. Editing an unused sky, or a comment, rebuilds nothing.
- [x] In a development build, saving a token, or an image, changes the running sky with controls kept, and warns when baked light is stale. The sky read is compiled out of a release build, checked by one test run with `--release`.
- [x] Every sky image reaches the shader exactly as authored; in order maps painted white and the shade below it may share a value, and transparent stays distinct from both.
- [ ] A cut-short image, a flipped byte, and a declared size the stored bytes cannot reach each drop that layer with a warning, and allocate nothing large.
- [x] A frame drawn with skipping equals one drawn without it: at rest, mid-drift, mid-collapse, mid-strike over clear sky, at the horizon fade, at an image's wrap, and in the water mirror.
- [x] In the example's near skyline, buildings that cannot fall count as solid and the falling tower does not.

**Sun**
- [x] A floor under a sky ceiling is lit by the sun; under a brick ceiling it is dark; and it is lit with a solid room built above the sky face.
- [x] A brush between the floor and the sky face casts its shadow.
- [x] A point light beyond a sky face lights nothing through it.
- [x] Lightmap, probes, movers' probes, billboard scatter, chunk light lists and reflection captures agree on each row above.
- [x] The shadow mask and a scripted sun's animated weight maps agree with the lightmap on each row above.
- [x] A reflection-capture ray that meets a sky face stores a miss's distance and, until the third stride, black. A light probe beside one stores the distance to the face.
- [x] A sunlit room under a low sky adds no light to a room built above it or beside it.
- [x] A sun with `_shadow_type sdf` stays blocked by a sky face, and the build warns.

**Texels** (shader against a CPU reference, by readback)
- [x] With a control at 1 every texel it drives is on; at 0 every painted texel is off; between, with `cut`, exactly those the painted order leaves, for `glow` and for `visible`. A streak shows nothing at 0 and nothing at 1.
- [x] With `stutter`, a texel relights twice just past its place, then stays off, in the same pattern on every run; coming back it runs in reverse. At 0 and at 1 it matches `cut`. Moving a painted patch elsewhere in the image changes nothing about when it switches.
- [x] A transparent texel stays on under `drivenBy` and `blink` at every value, and never lights under `streak`. With the example's tower at 0, every other building stands.
- [x] A texel that is not visible shows the layer behind it, and its glow is gone with it.
- [x] Two helpers on one glow light a texel only where both do.
- [x] `emissive` scales a layer's glow and nothing else: 1 draws as absent does, 0 leaves the layer's colour alone, and a streak keeps its own brightness.
- [x] An overhead layer's order map stays put while its clouds drift; a horizon layer's moves with its image.
- [x] A streak across cloud lights cloud texels beside its path in its own colour, less with distance; it lights no other layer, and nothing at 0 or 1. With no `color` it is white.
- [x] A speed that follows a control changes pace without the pattern jumping.
- [x] Between a texel painted black and one painted white, no pixel shows a state belonging to an order between them.
- [x] Texels painted with the same values in every order map change on the same frame, stutter included.
- [x] All pixels of one cloud texel get one light value.
- [x] A blink texel is on for its share of each loop, 0.8 when none is given, starting at its painted place in the loop.
- [x] A light whose strength follows a control is at `from` with the control at 0 and at `to` with it at 1.
- [x] Outside an order map's span, cloud texels go last. The map is centred overhead, and `facing` turns it without moving it.
- [x] As a control on `visible` falls, a thin cloud texel fades out before a thick one with the same painted order.
- [x] As the camera moves, a horizon layer with a `distance` shifts by what that distance gives, and one without never shifts. Below the image, every pixel takes its column's bottom texel.
- [x] Moving a whole level away from the map's origin changes no pixel of its sky. Past half a layer's `distance` from the anchor its shift stops, and an overhead sheet, level or tilted, comes no nearer than half its distance from the anchor. A sky whose faces reach past either warns at the build.
- [x] A dynamic light and a static light beside a sky face leave its pixels unchanged. Fog in front of the face covers it as it covers a wall there.
- [x] After drift by half a cell, cell edges have not moved. Over any small part of a cell's drift, no cell changes by more than that part of the way to its next colour: the layer never hops as one.
- [x] A `dither` thins its first cells of partly clear paint most, leaves clear and solid paint alone, and stays put while the image drifts.
- [x] A `tilt` of 0 draws the same frame as none, whatever its `facing`. A tilted sheet meets the horizon on the side it faces, for facings all round the compass, and leaves the sky clear below its angle on the other. Its cells, its order maps and its streak's light stay on the sheet, and no pixel below the horizon shows it.
- [x] A tilted layer passes the skipping row and the fixed-grid row above, and shows in the water mirror where the screen shows it.
- [x] A drifting horizon layer scrolls with the wind at its centre for facings all round the compass, and stands still where the wind blows straight along its facing. One over 180° warns and stands still.
- [x] A drifting horizon layer thins to nothing at both ends, and the thinning stays put while its image drifts. One that never drifts is drawn to its ends.

**Control**
- [ ] The Scripting surface example builds and runs, in TypeScript and in Luau. A misspelled control, a string for a control, an unknown prop and a missing prop each fail the type tests.
- [x] Two skies in one level that use one control change together, and it is stored once.
- [x] Moving a control no sky in the level uses changes nothing.
- [x] One reaction that sets three controls with waits lands each on the host's timeline on every peer.
- [x] Two ramps on one control in one tick: the later wins, from the value the tick began with. A `set` to 1 with no period and then a ramp to 0, in one tick, fades from 1. A zero `periodMs` lands at once.
- [x] A `set` above 1 and a negative `periodMs` each warn and drop that step; the rest of the reaction runs.
- [x] A `set` to 0 from `levelLoad`: the host's first drawn frame is dark, with the limiter on and off.
- [x] A client that joins mid-ramp and one that joins after it both show the host's value. A client's own call changes nothing.
- [x] A level restart during a ramp returns to start values on every peer.
- [x] A level restarted with one set queued and another behind a wait opens at start values and stays there, on every peer (pin K5).
- [x] A play that meets a play, a set that meets a play, a play that meets a set, and two plays in one tick each end where their pin says, on the host and on a client (pins K1–K4).
- [x] Over many plays, a streak with two maps uses both, and for each play every peer uses the same one, a client whose clock differs from the host's included. A streak stepped by `set` uses the first.
- [x] A client 200 ms from the host draws a 100 ms play whole, once. A client that joins partway through a play, or after it, draws none.
- [x] A client whose level lists its controls in another order moves the control the host moved, and ignores one its level lacks.
- [x] The carry, given two levels' controls: a half-finished blackout goes on where skies in both use that control, the same sky or not; where the next level's skies do not use it, nothing carries. A play under way, levels that list controls in different orders, and a call made on the crossing frame each end where their pin says (pins K6–K8).
- [x] A plain level load carries nothing.
- [x] Limiter on: a six-second blackout with `stutter` relights each window twice. A control toggled every tick, with `stutter` and without, flashes no texel more than three times in any second, and streaks played every tick start at most three. Limiter off: both pass unchanged. The replicated value is the script's in both.
- [x] Limiter on: a control set from 1 to 0 at once takes at least 250 ms to get there on screen, at 30 and at 240 frames a second. When a streak ends it goes dark at once, and never runs back along its path.
- [x] Limiter on or off: a blink authored under 500 ms runs at 500 ms, with a warning that names its layer.

**With the seam** (may close after the first stride merges; what they waited for in E25 is on `main`)
- [ ] A sky face that touches a `seamless` seam's cells warns at the build; one elsewhere does not.
- [ ] A half-finished blackout goes on through a `seamless` seam, and through one that fell back to a loading screen. A `set` still waiting behind a `wait` never lands.
- [ ] A co-op client that reloads for the host's crossing ends on the host's value (pin K9).
- [ ] The swap frame draws the next level's sky whole, at the carried values. No sky image is decoded or uploaded on it or on the commit frames after it. That level's baked light stays at its controls' start values, and its reflections too unless a sky state carried (pin K12).
- [ ] Across a swap, a control under the flash limiter presents no jump, and flashes from before the swap still count toward the three.
- [ ] A mod-wide reaction that sets a control between the swap and the next level's `levelLoad` lands, and `levelLoad` still wins (pin K10).

**Second stride**
- [ ] A white room open to a red sky turns red where it faces the sky, with a soft shadow behind a pillar. With a sky black in every colour and no layers, its light equals the first stride's.
- [ ] Under an even sky filling everything above it, an open white floor draws at the sky's own colour, less what the area light's reach takes by hand and what its storage loses. A flat side of a sky gives the same light as one face or cut into many, on a floor, a character and a smoke sprite, under a dim sky too.
- [ ] Under a sky of two colours, a face's colour is the mean over the directions out through it, weighted by how squarely they leave.
- [ ] A probe ray that ends on a sky face still reads black. In a room with `_bounce_fill` 0, a probe with no sight of the sky or of a wall it lights holds none of its light.
- [ ] No sky face gives light to the far side of its brush. A dropped sky's face, the sky side of a see-through brush and a mover wearing a sky texture give none.
- [ ] A sky face that gives light unasked raises no warning that names a light the author did not place.
- [ ] In a level whose one light is a flickering lamp, the lamp lights the wall beside it and goes out with it, with a sky and without one. The wall matches the same level with a static light added that cannot reach it. A scripted lamp does the same. None of these levels draws white or warns of it.
- [ ] A level with a black sky and no baked light is as dark as the ambient floor, and that build does not warn of white. One with no sky and no baked light still draws white, and warns.
- [ ] A reflection capture's walls hold the sky light the room's walls hold, and its sky faces stay black until the third stride.
- [ ] Moving any control changes no baked light: with the sky off screen, no pixel of the room it lights changes.
- [ ] Changing a control's start value rebakes light, and the room matches the sky as the level opens.
- [ ] One control, starting at 1, drives a streak on one layer and windows on another. The bake holds the windows lit and no streak (pin K11).
- [ ] A level whose `levelLoad` sets a control to 0 opens with that part of its sky dark. Its baked light stays at the control's start value (pin K12).
- [ ] A blink bakes as it stands when the level opens. Changing its `share` rebakes light; changing only its `seconds` does not (pin K15).
- [ ] An edit that changes a face's colour rebakes light. One that leaves every face's colour alone, such as one drifting speed for another, does not.
- [ ] A build over a warm cache equals a cold one, byte for byte, in the lightmap, probes, a mover's poses and reflection captures. It holds after each of these alone: a sky's colour, one of its images, a control's start value, a door's brushes, a face added to the sky (pin K13).
- [ ] Two rooms, one open to a red sky and one to a green, each take light from their own sky. Swapping the two names in `materials.toml` swaps them on a warm build (pin K14).
- [ ] A sky that no longer builds takes its light with it, on a warm build as on a cold one. A dropped layer takes only its own (pin K17). With no baked light left, the level then draws white, and the build warns of both. A light whose only sky is gone does not count as baked light.
- [ ] In a development build, a save that changes what the bake read, an image included, warns that baked light is stale. Saving the first sky back ends the warning, and a save that leaves the baked light right gives none (pin K16).
- [ ] In a room open to a sky, an animated light's own bake is the same with a red sky as with a black one. With that light off, the room keeps the sky's light.
- [ ] A door shut across a sky takes its light off characters, props, movers and probes behind it by as much as it takes a lamp panel's of the same size and place, at every pose and at every `light_bounces`. It holds for unasked light against a steady panel and scripted against scripted.
- [ ] With a mover in a room lit by a scripted sky, at every pose, every probe holds that sky's bounce once, as it does with no mover. The exception is a probe the mover encloses partway along its path, which stays dark.
- [ ] A `light_area` on every face of a flat sky, with no `light` or `_color`, lights the room as those faces did unasked. On a sky of several sides it gives their mean colour by area. Sky faces outside it still light unasked, and none lights twice.
- [ ] `light` set alone gives the sky's hue at that brightness. `_color` set alone gives that colour at the sky's brightness. Under a black sky, `light` alone gives no light.
- [ ] A `light_area` with sky faces alone still builds when that sky is missing or dropped. It gives no light and warns, naming the light and the sky.
- [ ] In water and on a glossy floor, a scripted sky light faded to 0 takes its direct light from the reflected walls and leaves its bounce, to within a lobe's averaging. One that flickers by its own keys does the same.
- [ ] A script that fades that light to 0 takes its direct light from walls, characters and movers, leaves its bounce, and changes nothing in the sky on screen. With `_start_inactive` the level holds no bounce from it either. Moving a control then changes the sky and not the light (pin K18).
- [ ] A scripted sky light with its own brightness curve bakes its bounce at the curve's value as the level opens, `_curve_phase` included. One that opens at half bakes half the bounce.
- [ ] A light fades to 0 and, once that is done, back to 1. Walls, characters and movers are then as they were before the first fade. It holds for a sky light, a lamp panel, a panel at `light 0`, and an ordinary baked and a dynamic lamp, in both languages. Two fades from 1 to half leave half, not a quarter.
- [ ] A `fade` with no `from` shows no jump on the frame it lands: at rest at half, halfway through another fade, and in a pulse. It ends at its `to` after its full `periodMs`. Fired again at its end, it changes nothing. In a group step each light starts from its own brightness.
- [ ] Of two steps in one tick the later runs from where the first left the light: its `from`, where it had one (pins K30, K35). A fade with a `from`, fired again halfway, starts again at its `from`.
- [ ] On a light that waits to start, a `fade` with no `from` rises from dark, at `levelLoad` too. A colour change wakes it at its own curve, or at its authored brightness if it has none. A clear leaves it dark (pin K33).
- [ ] A colour change halfway through a fade to 0 takes the new colour at once. Brightness falls as it would have, to the same end at the same time (pin K31). A fade over a `colorShift` leaves the colours turning at their own pace.
- [ ] A light that faded to 0 stays dark through a colour change and through a clear, a panel at `light 0` included. One turned red by a colour curve with a `playCount` stays red through a later fade.
- [ ] A light faded to 0 takes no shadow slot from a lit one, while a colour cycle turns on it and after a clear.
- [ ] A clear halfway through a fade or a pulse leaves the light at the brightness and colour of that moment, and neither changes again. Made by a trigger, it leaves a guest, and a player who joins later, at the host's.
- [ ] A colour change or a clear that lands on the frame a fade to 0 ends leaves the light at 0, not near it (pin K28).
- [ ] A player who joins after a trigger's fade to 0, or after that and a trigger's colour change, sees the light dark. A later fade, from the host or run on their own machine, brings it to the host's brightness. It holds for a level's light and for a networked prop whose placement sets its strength (pin K27). One who joins halfway through a fade that a colour change met sees what the host sees, then and at the end, whether a trigger or a crossing began the fade (pins K32, K34).
- [ ] The rooftop level, with its sky on two scripted lights, overhead and horizon, builds with no surface over the four-light limit. Its size is reported beside one light's.
- [ ] A `light_area` with both sky faces and `_e` faces warns, naming both textures. Its `_e` faces give its light and its sky faces light unasked. `_glow` on one with sky faces alone warns that it does nothing.

**Third stride**
- [ ] With screen-space reflections off, a baked reflection of a sky face holds the sky's colour in that direction: in water to within a picture's texel and block compression, and on a glossy floor as that sky blurred by the floor's own lobe. It does not shift as the viewer crosses the room.
- [ ] One capture holds a sky and an evenly lit wall. An animated light goes from the strength it was captured at to off, and to twice that. In water and on a glossy floor, at every blur and across the edge between the two, the sky's part does not change. The wall's changes by as much as it does with the same bake and the sky's picture alone made black, to within a lobe's averaging and block compression.
- [ ] A capture that saw no sky draws exactly as it did before the stride.
- [ ] A floor or pool that the capture point cannot see gains no baked reflection of the sky.
- [ ] Every capture that sees one sky reads the same pictures. A second room under that sky adds no picture to the level.
- [ ] Moving any control by `set` or `play`, in `levelLoad` too, changes no baked reflection: with the sky off screen, no pixel of a glossy floor that reflects it changes (pin K12).
- [ ] The Scripting surface's `setSky` example loads and runs in both languages, on a level that tags a sky light `sky_light`. After `powerBack` the sky, its reflections and the room are as the level opened.
- [ ] `setSky` moves each control it lists as `control.set` would, and no other. It turns the reflection to the opening look with those values, at once or evenly over `periodMs`. Halfway, a reflected pixel is half of each. The walls in the reflection and the room's light do not change. Listing only start values turns it back.
- [ ] A call that lists a control two skies use changes both. One of them that uses none of a call's controls keeps its state.
- [ ] The build bakes one picture for each state of each sky in the level script's `setSky` steps, one after a `wait` included. Lists that differ only in order, in a start value or in a control that sky does not use share one. A list of start values alone takes the opening picture.
- [ ] A mod-wide reaction's `setSky` with values the level script never lists moves its controls, leaves the reflection and warns with the values. With the same values in a reaction of the level script, it changes both. In a level where no capture sees the sky, `setSky` moves its controls and does not warn.
- [ ] Calls made mid-fade: the fade ends, then only the newest runs. One for the state coming in drops any that waits. Of two in one tick the later alone starts, and one for the state already showing leaves the reflection as it is (pins K19 to K21). The controls of every call move at once (pin K25). A call with no picture drops the one waiting (pin K26).
- [ ] `setSky`, `control.set` and `control.play` on one control in one tick land in the order they were called (pin K29).
- [ ] Host and client show the same state, and a peer that joins during or after a fade sees what the host sees, and then what was waiting. On a client 200 ms from the host, a waiting call replaced just before the fade ends never shows (pin K24). A client's own `setSky` moves no control and changes no reflection.
- [ ] A state shown at once from `levelLoad` is in the host's first drawn frame, with the limiter on and off. A restart mid-fade, with one call waiting and another queued for the next tick, opens at the start and stays there on every peer, one running behind by the flash limiter included.
- [ ] Through a `seamless` seam, and through one that fell back to a loading screen, a fade goes on from where it stood and a waiting call still waits. A state the next level's sky has no picture for becomes its start. The next `levelLoad` has the last word (pin K22). So it has over a state shown on the crossing frame, fade or no fade, which otherwise lands in the next level (pin K23).
- [ ] With the flash limiter on, a cut takes 250 ms, and when calls that go round three states every tick stop, that peer ends on the host's state, and no frame on the way jumps. With it off, a cut is one frame. The state on the wire is the script's in both.
- [ ] An empty list, a value outside 0 to 1, a control listed twice and a `periodMs` below 0 each drop the whole step with a warning, and no control moves. A listed control that no sky in the level uses is passed over, and the build warns with its name. A state past the limit gets no picture, and the build warns with the sky and the values; the earlier ones stand.
- [ ] For the sky a capture sees, a warm build equals a cold one after a sky's colour, one of its images, a control's start value or a state's values change alone (pin K13). An edit to something a picture does not read, such as one drifting speed for another, draws none again.
- [ ] Two rooms under two skies each reflect their own, before and after the names are swapped (pin K14). A sky that no longer builds reflects as the lit wall it draws, and a dropped layer goes from the reflection while the rest of that sky stays (pin K17).
- [ ] A capture that sees two skies on the side its faces look toward warns, naming both, and reflects the one more of those rays met, whichever the level lists first. A warm build does the same as a cold one. A capture that sees a single sky through two openings does not warn, nor does a glossy wall's that meets the next room's sky behind the wall, and that wall reflects its own room's sky.
- [ ] In a development build, a save that changes a sky's picture, a state's included, warns that baked reflections are stale.

### Manual
- [ ] The rooftop level matches `mockup.html` at its defaults: drift, stepped light, cloud banks between towers, window life (owner's eye).
- [ ] The collapse matches the mockup: the tower crumbles from the top, dust rises and settles, clouds open outward from it, stars show.
- [ ] The blackout spreads out from the power plant, each window flickers as it dies, with the flash limiter at its default, and the glow under the clouds dies with it.
- [ ] Lightning runs along the clouds, lights the ones round it as in the mockup, and does not white out the sky.
- [ ] The planar water mirror shows the on-screen sky in the right place as the camera moves. In other water and on glossy floors, report how far off the sky looks under a low and a high ceiling. Third stride: the baked reflection shows it in the right place, and on a blurred floor a flickering lamp beside a sky shows no seam where the two meet.
- [ ] No shimmer or crawl at the horizon while walking.
- [ ] Two machines: a blackout started on one is seen on the other; a late joiner sees it finished.
- [ ] Measure and report GPU time with the sky filling the screen, at one, four and all example layers, with skipping on and, through the test switch, off, on the GTX 1660 Super and the Mac, at the owner's usual resolutions.
- [ ] Measure and report the example sky's image bytes, decoded and stored, and its load time.
- [ ] Second stride: the rooftop level reads as lit by its sky, and no side of it reads as a lamp panel (owner's eye).
- [ ] Second stride: measure and report bake time, level size and lighting memory on the rooftop level and on a large open one, with the sky's light unasked and with it scripted, before and after.
- [ ] Third stride: in the blackout, sky, room and reflections go dark as one event (owner's eye). Measure and report the pass's GPU time, and a picture's and a capture's memory.

## Path
- **First slice:** one sky face, one hard-coded overhead layer and one ordered horizon layer, drawn in the forward pass and timed on the Mac. It tests the riskiest assumption: that several layers, each reading the texels round a pixel, are affordable over a full screen.
- **Too slow is over 3 times a lit brick wall filling the same view** (owner). Then work pauses to look for savings. One is to light each sky texel once into a cache and let its pixels share the result.
- **Image codec:** `coded_plane.rs`: `store_plane`, `max_decoded_len` before allocating, `decode_plane`. `--section-codec raw` should cover the section, and its memo key folds `CodecIdentity`, as id 22's does.
- **Skip map:** a pixel blends the texels round it, so test every tile they touch. Look an overhead layer up in its drifting pattern. An overhead layer with a streak skips empty tiles only while the streak rests, and one with a `visible` control hides what is behind it only where that control removes nothing. A horizon layer's fill below its bottom row takes that row's class.
- **Drawing order for skipping:** find the nearest solid layer first, then draw from there forward.
- **Rival shapes:** a full-screen sky after opaque, and a second scene from a sky camera (`research.md` §2).
- **Class:** `TextureSurface::is_see_through` means "not opaque", and a brush with any such side leaves the tree. Sky must answer no. In `surface_classes.rs`, `classify` makes a texture with holes a cutout, so a `sky` key has to be read before its alpha.
- **Draw sweep:** `ForwardGlossySweeps` and `see-through-surfaces`' class sweeps are the precedent. The planar mirror has its own bucket runs.
- **Sun rays:** `segment_clear_remembering` stops at any hit, not the nearest. Cut a sun segment at its nearest sky hit, leave sky faces out of its occluders, and the remembered occluder stays valid. Not every sun caller branches on `LightType::Directional`: probe bounce, direct probes, surface radiance, billboard scatter and mover bounce trace any light through one closure. Chunk light lists trace from the sun toward the receiver, so their nearest hit is the sky face's far side.
- **Names:** `apply_binding_name_sugar` gains `defineSky` and `defineSkyControl`, keyed on an object literal or no argument as `defineDefenseLayer` is, and `defineSkyLayer`, keyed on arity as `defineImpactEvent` is.
- **Wiring `postretro/sky`:** the import check, both Luau preludes, and the typings.
- **Pin the clock and `Math.random`** when the engine reads skies, as the build's script evaluator does, or preview and bake differ.
- **Reading skies:** `scripts-build` evaluates `setupLevel` today for light membership (`light_membership.rs`); a second mode evaluates the sky module and writes versioned JSON. Its Luau prelude is a hand-kept mirror of the engine's, so the parity row matters. Cache keys take the evaluated data and image bytes, never script text.
- **Live preview:** level scripts do not reload, so the engine evaluates the sky module itself, as the staged manifest path does.
- **Sky states:** `light_membership.rs` in `script-compiler` already walks the reactions `setupLevel` returns, for `setLightAnimation`. A step it does not know drops the whole reaction, its lights' bake included, so `setSky` joins `SYSTEM_REACTION_PRIMITIVES` first. A state's identity is its values as `f32`, sorted by control name, with start values left out; the build and the host must derive it alike. At a seam, a control left out stands for the start of the level that baked it.
- **Control state:** `setGhostAudio` end to end: SDK constructor, host-tick apply, level-scoped envelope record, client rebase on change only. Its bus gives every call in a tick the value from before it; a control must not.
- **The carry** is one function: old controls, calls already queued and the next level's controls in; new controls out. Run it in the swap frame's commit, before that frame draws. A swap drains level requests before the next tick, so a call from a seam's `ready` is still queued then. The limiter's window and presented value go with a control; a plain load starts them fresh. The first stride builds and tests the function; checkpoint 4 runs it.
- **The carry on a fallback:** a swap keeps the level clocks running, so a carried start time stays valid. A loading screen resets them, so move every carried time back by the same amount: ramp and play starts, and the limiter's flash times. A play's streak map is picked from its host start time, so a moved start must not pick another (pin K6).
- **Images load off the main thread**, in the renderer resource set the upload thread builds, so a sky is ready before its level commits in either order.
- **Opening dark:** a loading-screen commit frame runs no tick, dispatches `levelLoad`, then draws. A `set` from there must land without waiting for a tick.
- **Flash limits:** `ValueClamp` fits `set`. It would run a streak backwards at its reset, so `play` needs a counter over `FlashWindow`. A flicker happens in the shader, where the clamp cannot count it: charge each stuttering move its texels' switches, and tell the shader when to cut instead.
- **Speed:** integrate drift from the replicated ramp. Multiplying time by a changing speed makes the pattern jump.
- **Impacts:** the collision world keeps a rule per triangle (`crates/physics/src/collision/surfaces.rs`); the no-impact fact sits beside it.
- **Charts:** a sky face needs no lightmap chart. Skipping it saves pool space and touches every pass that expects one chart a face.

## Open questions
- What the third stride costs on screen — **delegated**, measured first. A water or glossy pixel reads a share and up to two more pictures. `research.md` §6 has the sizes.
- Whether a side of a sky that spans many rooms is split for culling — **delegated**. The split must give the light the whole side gives, sprites included.
- Whether a scripted sky's light can be stored smaller — **delegated**, measured first (`research.md` §9). Any scripted light that reaches a whole level costs as much.
- The skip map's tile size — **delegated**; 8 texels is assumed in Wire format, and the on/off measurement settles it.
- Whether sky faces drop their lightmap chart in the first stride — **settled**: they keep it, since a dropped sky falls back to a lit wall.
- The horizon fade's start and width, and how far a streak's light reaches — **delegated**, tuned against the manual rows.

## Boundary inventory

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| texture's sky | `MaterialEntry.sky` | `sky` in `materials.toml` | n/a | n/a | none |
| sky definition | shared descriptor | camelCase JSON from the script evaluator | `defineSky`, module `postretro/sky` | `defineSky(name, …)` | none |
| sky control | shared descriptor | `{ "kind": "skyControl", "name", "start" }` | `defineSkyControl`, type `SkyControl` | `defineSkyControl(name, …)` | none |
| sky layer function | none | never crosses; its layers carry `from` with its name | `defineSkyLayer` | `defineSkyLayer(name, …)` | none |
| failed layer | dropped with a warning | `kind`: `"failed"`, `from`, `reason` | made by `defineSkyLayer` | same | none |
| sky list | shared descriptor | JSON array | default export of `skies.ts` | returned table of `skies.luau` | none |
| layer | closed enum | `kind`: `"overhead"`, `"horizon"`; u8 0, 1 | `overheadLayer`, `horizonLayer` | same | none |
| texel helper | closed enum | `bind`: `"drivenBy"`, `"streak"`, `"blink"`; u8 0, 1, 2 | `drivenBy`, `streak`, `blink` | same | none |
| driven number | control and two ends | `{ "bind": "drivenNumber", "control", "from", "to" }` | `drivenBy` with `from`, `to` | same | none |
| transition | closed enum | `"stutter"`, `"fade"`, `"cut"`; u8 0, 1, 2 | same strings | same strings | none |
| control verbs | system reactions | `"setSkyControl"`, `"playSkyControl"` | `control.set`, `control.play` | same | none |
| light glide (second stride) | light animation step | `"setLightAnimation"`, `brightnessTo`: a number | `light.fade` with no `from`; `LightAnimation.brightnessTo` | same | none |
| control value (third stride) | entry of `setSky`'s list | `{ "control", "value" }` | `control.at` | same | none |
| sky step (third stride) | system reaction | `"setSky"`, `{ "controls", "periodMs" }` | `setSky`, module `postretro/sky` | same | none |
| surface class | class 3 | id 64, `u8` 3 | n/a | n/a | none |

## Wire format
**SurfaceClass (id 64), next version.** Class 3 is sky, with rules 0. The loader refuses a class above 3.

**Sky, id 65.** Absent when no drawn face is sky. Mirrors the Emissive section's shape: a versioned header, then per-texture records in TextureNames order.
- Little-endian; unsigned unless named; `f32` finite. `u16` version, an exact-match epoch.
- `u8` control count, then each control's name (`u8` byte length, ASCII) and `f32` start value.
- `u16` sky count, at least 1. Then per sky: name, encoded the same way, its anchor as three `f32` in engine metres, backdrop, wind, moon and city glow; `u8` layer count and layers in draw order; an empty list is a zero count.
- A driven number is a `u8` index into the level's controls, 255 for none, then `f32` at 0 and `f32` at 1; with no control the two are equal.
- Per layer: `u8` kind, the kind's numbers (an overhead layer's: height, texel, tilt, facing), speed as a driven number, `f32` `emissive` (0 with no glow image), image indices for colour, normals, glow and dither (65535 absent), then two helper lists, glow and visible, each a `u8` count. A helper is `u8` type, `u8` control index with 255 for none, `u8` transition (2, `cut`, on a streak or a blink), its span (0 for absent) and facing, its numbers, and a `u8` count of image indices. A streak's numbers are its width, its colour, and for each map the `f32` pair where its light sits, in the map's texels. A horizon layer's scroll is stored signed, as the build resolved it. An absent `distance` stores 0.
- Then one image table for the level: `u16` count, then per image `u8` format, `u16` width, `u16` height, `u32` codec (0 raw, 1 zstd), `u32` stored length, then the stored bytes. Raw length follows from format and size. Texels are tightly packed, no mips. Colour and glow are RGBA8 sRGB, normals RG8, order maps R8, where 255 is transparent and painted white is stored as 254. Helpers and layers name images by `u16` index, with 65535 for absent; colour may not be absent.
- Each layer ends with its skip map, sized by its colour image: a `u32` tile count, then one `u8` per tile of 8 by 8 texels, rounded up at the edges, row-major from the image's top left. 0 is mixed, 1 empty, 2 solid. The loader refuses another value.
- `u32` texture map count, equal to the number of class 3 textures: `u32` texture index, `u16` sky index, ascending.
- The loader refuses a level whose class 3 textures and this map disagree.

**Sky pictures and shares (third stride), a section of their own** at the next free id, absent when no capture sees a sky, so id 54 and every level without a sky keep their bytes. One track writes and reads it, so its field order is that track's, recorded in `plan.md`. Fixed here:
- Little-endian, unsigned unless named, `u16` version first as an exact-match epoch, `f32` finite, as the Sky section.
- Per sky seen, by Sky section index ascending: a `u8` state count, the opening look first and always present, then the others in the order the level script first lists them. A state is a `u8` value count, 0 for the opening look, then per value a `u8` index into the level's controls, ascending, and its `f32`.
- A picture is in id 54's atlas format, and so are its blurred copies. A share is BC4 beside BC6H and R8 beside RGBA16F, in its capture class's edge, border and mip chain.
- Each capture that sees a sky names that sky. One that sees none stores no share.
- The loader refuses an index past its table, a repeated state, and a picture or share of the wrong length.

**Snapshot envelope.** One level-scoped record of controls a script has set, mirroring the ghost-audio record: control name (`u8` byte length, ASCII), `u8` 0 set or 1 play, ramp start value, target, host start time, period. By name, since two peers' levels may list controls differently; a client ignores a name its level lacks. A play's streak map is picked from its host start time, so every peer draws the same one. Empty when none is set. Takes a `SNAPSHOT_VERSION` bump.

**Light record (second stride).** `WireLightState` gains the light's authored strength, an `f32`, finite and not below 0, beside `intensity`. In place of one animation and one start it holds up to three, for brightness, colour and aim, each with its own keys, period, phase, play count and start. `start_active` is one for the light. Every run that is under way carries its true start, one that no record held included. A glide crosses as the keys the host worked out. Takes a `SNAPSHOT_VERSION` bump.

**Snapshot envelope, sky states (third stride).** One level-scoped record beside the controls', for skies a script has changed: sky name, encoded as a control's; the state left and the state coming in, each a `u8` value count, 0 for the opening look, then control name and `f32`, ascending by name; host start time and period as the controls' record stores them. A client ignores a sky its level lacks, and a state its level has no picture for leaves that reflection. A state holds at most 16 values. The record bounds its count of skies and is refused when malformed, as the controls' record is. The waiting call is never sent. Empty when none has changed. Takes a `SNAPSHOT_VERSION` bump.
