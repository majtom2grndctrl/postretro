# living-sky

Brief · resumable · reads: `context/lib/rendering_pipeline.md` §7.2, §7.3, §7.3a, §7.8, §10, §13 · `context/lib/build_pipeline.md` §Compiler pipeline, §Ray traversal, §Build Cache, §PRL section IDs · `context/lib/resource_management.md` §3, §4.5, §4.8, §9 · `context/lib/networking.md` §Current contract, §Level identity · `context/lib/scripting.md` §10.4 · `context/lib/player_options.md` §4 · `context/lib/testing_guide.md` §Resource bounds · `context/plans/in-progress/see-through-surfaces/` · `research.md` · `ip-check.md` · `mockup.html` · read at b95ea158

**Sequence:** after the first stride of `in-progress/see-through-surfaces` (class table, `materials.toml` keys, draw sweeps by class).

## Problem
Owner-raised capability. A level has no sky. A mapper who wants an open rooftop must seal it with a painted ceiling, which reads as a ceiling and blocks the sun. The owner wants a sky that looks pixelated like a 90s game, with pixels that act in ways a 90s game's could not.

When done, a brush face wearing a sky texture shows a sky: clouds lit texel by texel and drifting at different speeds, a city skyline with windows switching on and off, cloud banks between towers. A script can black the city out district by district or throw lightning across the clouds, and every player sees it. Sunlight comes in through the face. In the second stride the sky's own colour lights the level and fills its baked reflections.

## Decisions
Placement: layer kinds, texel rules and flash limits are engine mechanism; what a sky holds is content, in a text file and PNGs. The compiler bakes it; the runtime reads only the level. Control changes are host gameplay state; drawing is per peer.

**Which faces are sky**
- **The texture decides** (owner). A texture's `materials.toml` table names its sky, so one level can show different skies in different rooms. Follows `see-through-surfaces`, but per face: a brush can wear sky on one side and brick on the rest.
- **A sky face stays a wall.** Its brush stays in the tree, seals, buries, and stops movement, shots and sight as opaque does. A shot that ends on it draws no impact. `sky` beside `surface`, `shots` or `sight` wins, and warns.
- **Static world brushes only.** A mover wearing a sky texture draws the texture's own PNG and warns.
- **A broken sky never stops the build.** A missing or unreadable sky draws the texture's own PNG as an opaque wall. A layer with an unknown kind, a missing image or a bad value is dropped. Each warns by file and line: `materials_toml` sets this policy.

**What a sky is**
- **An ordered list of layers, farthest first** (owner). Each layer covers what comes before it by its alpha. The layer is the unit later work adds to: a closed set of kinds in the engine, with no modder shaders and no placeholder kinds.
- **Two kinds.** `plane`: a flat sheet at a height, for cloud decks and stars. `strip`: an image wrapped round the horizon, for skylines, signs and cloud banks. A strip's bottom row fills everything below it.
- **Images are authored** (`resource_management.md` §9). Suffixes follow world textures: none for colour and coverage, `_n` normals, `_e` glow, `_o` order, `_c` cycle. No noise, blur or image is generated at runtime.
- **The order map is what makes the pixels act.** `_o` stores when each texel acts. A `fill` layer glows where the control has reached the texel's order; a `band` layer glows only where the control is passing it. One number thus drives a blackout in any order an artist paints. `_c` stores each texel's place in a repeating cycle, for windows, chasing signs and steam.
- **Stutter follows the paint.** Its timing is seeded from a texel's `_o` and `_c` values, so a window painted as one acts as one. The engine never looks for windows in an image (`ip-check.md` S3, S4).
- **State first, then blend.** On and off are decided per texel, and the results are blended across the pixel. Filtering `_o` or `_c` first would invent times nobody painted. Those maps are stored exactly, without mips or compression.

**Look**
- **One lit result per texel** (owner), in stepped tones. Every pixel in a cloud texel shares it, as `rendering_pipeline.md` §7.3's texel highlight does. Not authorable.
- **Fixed grid** (owner). A plane's cells stay still in space and the pattern slides beneath, so cloud edges form and dissolve cell by cell, as the water shimmer does. Not authorable.
- **One wind** (owner). The sky holds the direction; a layer sets only a speed. A drifting strip must cover 180° or less, and the build takes its scroll from the wind across its centre. A full ring would run against the wind behind the player.
- **Layers near the horizon fade** before their texels shrink below a pixel.
- **Parallax is authored.** A strip with a `distance` shifts as the camera moves; one without never does. Planes always do, by height.

**Draw**
- **Sky faces are their own sweep, with their own shader and bindings.** The forward fragment stage has no texture slot to spare. Cost is paid only where a sky face is visible, and a wall in front hides it like any other face. The face writes its own depth, so fog and every depth reader treat it as the wall it is.
- **It draws for whichever camera asks.** The planar water mirror shows the sky from the mirror's eye.
- **It takes no other light.** No lightmap, probe, dynamic light, decal or reflection lands on a sky face.

**Light**
- **Sunlight enters through sky** (owner). A `light_sun` ray that reaches a sky face is lit, whatever stands beyond the face. Every other light treats the face as a wall. This holds for every bake that traces the sun.
- **Until the second stride a sky face is black to every bake.** It bounces nothing and glows nothing, so a mapper is not lit by the placeholder PNG.
- **Second stride: the sky lights the level.** A bounce or reflection-capture ray that meets a sky face takes the sky's colour in that direction, at each control's authored value. A blackout does not change baked light: accepted.

**Control**
- **A sky declares named controls**, each a number from 0 to 1 with an authored start. Layers and the city glow read them. `setSkyControl` ramps one.
- **State, not events.** A control applies on the host at its next tick, in call order, and replicates as `setGhostAudio` does, so a late joiner sees the same blackout. Level load restores authored values. Drift and cycles run on each peer's own clock and may differ.
- **Flashes are limited from the first version.** With the flash limiter on, a `fill` control crosses its range in no less than 250 ms and flashes at most three times in any second; a `band` starts at most three sweeps in any second, and one refused is not drawn; `stutter` becomes `cut`. Always, a cycle shorter than 500 ms is raised to it, and warns. Limits are per peer and never reach a script or the wire. Extends `rendering_pipeline.md` §7.8.

**Bounds**
- A sky holds up to 16 layers and 8 controls. A level's sky images hold up to 32 MiB decoded, counted before upload. A sky that would pass it is dropped as a broken one is.

**Shipping**
- **Strides merge separately** (owner). The first is every Decision not marked second stride.
- **The rooftop sky ships as dev content**, with the owner's chosen look: Path, Example sky.
- **`ip-check.md`'s design rules bind the build.**
- `docs/level_design.md`, `docs/map-agent-guide.md`, `docs/scripting-reference.md` and SDK doc comments change with the stride that makes them false. The Build Summary lists each sky: layers, controls, bytes, face count.

**Not doing**
- Changing the sky without a recompile, or swapping skies in play: controls cover what a script needs.
- A searchlight beam, a modelled 3D skyline, split-flap displays, block clouds, a sky that reacts to the player: later kinds, none foreclosed.
- A flat cloud deck that swallows tower tops: it breaks the rule that a layer sits wholly in front of the next.
- Clouds that shadow the ground; time of day.
- A quality option: decided from the measured cost, not before it.

### Scripting surface
`<mod root>/materials.toml`:

```toml
["sky/rooftop_night"]
sky = "rooftop_night"     # skies/rooftop_night/sky.toml
```

`<mod root>/skies/rooftop_night/sky.toml`. Images sit beside it. Angles are TrenchBroom's `angle`, in degrees.

```toml
zenith = [0.01, 0.02, 0.03]    # backdrop, linear colour
horizon = [0.10, 0.04, 0.02]
wind = 0                       # the way it blows

[controls]
power = 1.0                    # value at level load
strike = 0.0

[moon]
angles = "-40 200 0"           # as light_sun
color = [0.10, 0.16, 0.17]

[glow]                         # city light on the clouds, from below
color = [0.62, 0.20, 0.075]
control = "power"              # optional: scales it

[[layer]]
kind = "plane"
image = "clouds"               # clouds.png, clouds_n.png, clouds_e.png, clouds_o.png
height = 300                   # metres
texel = 4.5                    # metres
speed = 8                      # metres a second; default 0
control = "strike"
mode = "band"                  # "fill" (default) | "band"
width = 0.1                    # band only: the share of the range lit at once

[[layer]]
kind = "strip"
image = "near_city"            # near_city.png, _e, _o, _c
distance = 240                 # metres; absent: no parallax
base = -4                      # degrees above the horizon of the bottom row
control = "power"
edge = "stutter"               # "stutter" (default) | "fade" | "cut"
cycle = 280                    # seconds; needs _c

[[layer]]
kind = "strip"
image = "bank"
distance = 160
base = 2
arc = 150                      # degrees the image covers; default 360
facing = 90                    # its centre
speed = 3
```

A level script:

```ts
import { defineReaction, setSkyControl } from "postretro";

export function setupLevel(_ctx: unknown) {
  return {
    reactions: [
      defineReaction("cityBlackout", setSkyControl({ sky: "rooftop_night", control: "power", value: 0, periodMs: 6000 })),
      defineReaction("lightning", setSkyControl({ sky: "rooftop_night", control: "strike", from: 0, value: 1, periodMs: 400 })),
    ],
  };
}
```

`from` absent starts at the current value; `periodMs` absent changes at once. An unknown sky or control, or a number that is not finite or lies outside its range, warns and drops the reaction.

## Acceptance

### Automated
**Faces and build**
- [ ] A room sealed on one side only by a sky face builds without a leak; its walls keep their faces.
- [ ] A brush with one sky side and five brick sides lights, charts and draws its brick sides as before.
- [ ] Movement, a hitscan shot, a projectile, splash and an NPC's sightline all stop at a sky face. The shot and the projectile leave no impact on any peer.
- [ ] A missing sky, a syntax error, an unknown layer kind, a missing image and a value out of range each finish the build, warn with file and line, and leave the result Decisions names.
- [ ] A level whose sky images pass the bound drops the sky that crosses it. Peak decoded bytes in the compiler and the loader stay within the bound.
- [ ] A level with no sky bakes the same bytes as before, apart from the class table's version.
- [ ] Editing a sky file or any of its images rebuilds that sky; editing an unused sky rebuilds nothing.
- [ ] Order and cycle values reach the shader byte for byte.

**Sun**
- [ ] A floor under a sky ceiling is lit by the sun; under a brick ceiling it is dark; and it is lit with a solid room built above the sky face.
- [ ] A brush between the floor and the sky face casts its shadow.
- [ ] A point light beyond a sky face lights nothing through it.
- [ ] Lightmap, probes, movers' probes and billboard scatter agree on each row above.

**Texels** (shader against a CPU reference, by readback)
- [ ] With control at 1 every ordered texel is lit; at 0 none is; between, exactly those the control has reached. A band shows nothing at 0 and nothing at 1.
- [ ] Between two texels of orders 0 and 255, no pixel shows a state belonging to an order between them.
- [ ] Texels painted with the same order and cycle values change on the same frame, stutter included.
- [ ] All pixels of one cloud texel get one light value.
- [ ] After drift by half a cell, cell edges have not moved.
- [ ] A drifting strip scrolls with the wind at its centre for facings all round the compass, and stands still where the wind blows straight along its facing. A drifting strip over 180° warns and stands still.

**Control**
- [ ] The Scripting surface example builds and runs, in TypeScript and in Luau.
- [ ] Two ramps on one control in one tick: the later wins, from the value at that tick. A zero `periodMs` lands at once.
- [ ] A client that joins mid-ramp and one that joins after it both show the host's value. A client's own call changes nothing.
- [ ] A level restart during a ramp starts at authored values on every peer.
- [ ] Limiter on: a control toggled every tick flashes at most three times in any second, and sweeps fired every tick start at most three. Limiter off: both pass unchanged. The replicated value is the script's in both.

**Second stride**
- [ ] A white room open to a red sky takes red bounce light; with a black sky the bake equals the first stride's.
- [ ] A baked reflection of a sky face holds the sky's colour in that direction.
- [ ] Changing a sky's colours rebakes light; changing only its speed does not.

### Manual
- [ ] The rooftop level matches `mockup.html` at its defaults: drift, stepped light, cloud banks between towers, window life (owner's eye).
- [ ] The blackout spreads out from the power plant, each window stutters, and the glow under the clouds dies with it.
- [ ] Lightning runs along the clouds and does not white out the sky.
- [ ] Still water and glossy floors show the sky in the right place as the camera moves.
- [ ] No shimmer or crawl at the horizon while walking.
- [ ] Two machines: a blackout started on one is seen on the other; a late joiner sees it finished.
- [ ] Measure and report GPU time with the sky filling the screen, at one, four and all example layers, on the GTX 1660 Super and the Mac, at the owner's usual resolutions.
- [ ] Second stride: measure and report the bake-time change on the rooftop level.

## Path
- **First slice:** one sky face, one hard-coded plane and one ordered strip, drawn in the forward pass and timed on the Mac. It tests the riskiest assumption: that several layers, each reading the texels round a pixel, are affordable over a full screen.
- **Rival shapes:** one full-screen sky behind everything pays for hidden pixels and allows one sky a level; a second scene rendered from a sky camera brings a second visibility walk (`research.md` §2).
- **Sweep:** `ForwardGlossySweeps` and `see-through-surfaces`' class sweeps are the precedent. The planar mirror has its own bucket runs.
- **Sun rays:** `segment_clear_remembering` stops at any hit, not the nearest. Cut a sun segment at its nearest sky hit, leave sky faces out of its occluders, and the remembered occluder stays valid. Sun callers are the ones that branch on `LightType::Directional`.
- **Control state:** `setGhostAudio` end to end: SDK constructor, host-tick apply, level-scoped envelope record, client rebase on change only.
- **Flash limits:** `ValueClamp` fits `fill`. It would play a `band` backwards when the control resets, so a band needs a sweep counter over `FlashWindow`.
- **Impacts:** `see-through-surfaces` gives world hits a per-triangle rule; the no-impact fact sits beside it.
- **Charts:** a sky face needs no lightmap chart. Skipping it saves pool space and touches every pass that expects one chart a face.
- **Example sky**, from the owner's picks. Back to front: stars; high deck (780 m, 8 m texels, 3 m/s); main deck (300 m, 4.5 m texels, 8 m/s, lightning); far skyline (900 m); far bank (5 m/s); near skyline (240 m, 280 s cycle); signs; near bank (3 m/s). Blackout order runs out from the power plant.

## Open questions
- Do the claims of US10380790B2 / EP3238179A1 (window lighting) and US9582929B2 (sky lighting) read on this design? No claim text was reachable when `ip-check.md` was written — owner: owner, once the claims are read — **blocks build**
- Image storage: inside the sky section, or as sidecars keyed by content — **delegated**; the section is assumed in Wire format.
- Whether sky faces drop their lightmap chart in the first stride — **delegated**.
- The horizon fade's start and width — **delegated**, tuned against the manual row.

## Boundary inventory

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| sky key | `MaterialEntry.sky` | `sky` in `materials.toml` | n/a | n/a | none |
| sky file | sky definition | `skies/<name>/sky.toml`, keys as in the example | n/a | n/a | none |
| layer kind | closed enum | `"plane"`, `"strip"`; u8 0, 1 | n/a | n/a | none |
| layer mode | closed enum | `"fill"`, `"band"`; u8 0, 1 | n/a | n/a | none |
| layer edge | closed enum | `"stutter"`, `"fade"`, `"cut"`; u8 0, 1, 2 | n/a | n/a | none |
| control setter | system reaction | `"setSkyControl"` | `setSkyControl({ sky, control, value, from?, periodMs? })` | `setSkyControl({ sky =, control =, value =, from =, periodMs = })` | none |
| surface class | class 3 | id 64, `u8` 3 | n/a | n/a | none |

## Wire format
**SurfaceClass (id 64), next version.** Class 3 is sky, with rules 0. The loader refuses a class above 3.

**Sky, id 65.** Absent when no drawn face is sky. Mirrors the Emissive section's shape: a versioned header, then per-texture records in TextureNames order.
- Little-endian; unsigned unless named; `f32` finite. `u16` version, an exact-match epoch.
- `u16` sky count, at least 1. Then per sky: name (`u16` byte length, UTF-8), backdrop, wind, moon and glow; `u8` control count and each control's name and start value; `u8` layer count and layers in draw order; an empty list is a zero count.
- Per layer: `u8` kind, `u8` mode, `u8` edge, `u8` control index with 255 for none, then the kind's numbers. A strip's scroll is stored signed, as the build resolved it. An absent `distance` stores 0.
- Per layer, each image: `u16` width, `u16` height, texels tightly packed, no mips. Colour and glow are RGBA8 sRGB, normals RG8, order and cycle R8. An absent image stores 0 by 0; colour may not be absent.
- `u32` texture map count, equal to the number of class 3 textures: `u32` texture index, `u16` sky index, ascending.
- The loader refuses a level whose class 3 textures and this map disagree.

**Snapshot envelope.** One level-scoped record of controls a script has set, mirroring the ghost-audio record: sky index, control index, ramp start value, target, host start time, period. Empty when none is set. Takes a `SNAPSHOT_VERSION` bump.
