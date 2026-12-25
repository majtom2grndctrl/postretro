# E16--particle-effects

Brief · resumable · Epic 16 · reads: `context/lib/entity_model.md` §1, §8 · `context/lib/rendering_pipeline.md` §4 (Billboard direct scatter), §7.3a, §7.4, §7.5, §7.9 · `context/lib/networking.md` §Presentation events vs. replicated state · `context/lib/scripting.md` §2, §10.1, §12 · `context/lib/resource_management.md` §3, §6 · `context/lib/testing_guide.md` §Resource bounds · `context/lib/player_options.md` §4 · read at f39de6fdf

**Sequence:** builds after `in-progress/see-through-surfaces` (passed surfaces draw no impact), on `done/E20--scripted-run-capture` (one presentation step). `ready/E20--scripted-run-video` and `ready/E16--melee` meet this one: whichever lands later converts its particle poses or impact contacts. `research.md` holds derivation and surface rivals; `spike.md`, measured costs.

## Problem
Requested capability (owner, 2026-12-25): billboard emitters assume smoke, and mods need gore, impacts, debris and energy from the same system. Today every sprite adds light, so dark blood cannot be drawn. An authored `color` never reaches the GPU. Every contact throws one built-in burst whose sprite art does not exist. Particles pass through walls, and no script can fire a burst at a point. Highlights reflect light back at the camera, where airborne matter should glow with light passing through it. When this is done, a mod names an effect once, builds it from layers, and uses it for impacts, deaths, statuses, trails and map emitters. A bullet draws blood from a body and chips from concrete, on every peer. Solid pieces cover what is behind them and land on the world. Smoke glows when the light is behind it. All of it reads as pixel art in smooth motion.

## Decisions
Placement: simulation, collision, lighting, the pixel look and budgets are engine mechanism. Which effects exist, and what throws them, is mod content over engine defaults.

**Effects**
- **One named definition** (owner). An effect is a list of layers, registered in the manifest and referenced by handle, or by name from a map. It replaces the emitter component's fields, the trail's fields, the status emitter and the built-in impact burst, with no alias. `emitter()` and its presets go. Every consumer converts in the same change, dev maps included.
- **Effects and surfaces resolve on each machine by name**, as fluids' presentation and ghost styles do. They enter no digest.
- **A bad effect is dropped, not fatal.** A malformed layer drops its whole effect with a warning naming the key path; the rest of the manifest stands, as for ghost styles. A name this machine lacks, dropped or never listed, warns once and draws nothing.
- **Engine defaults ship** (owner): sparks, dust, chips and blood, with placeholder sprites under the engine's own content, and surfaces that throw them. A mod redirects one through `impact` or `surfaces` and leaves the rest. Their registered names carry the `postretro.` prefix, which mods are refused, so a mod's own `blood` replaces nothing by accident.
- **A running emitter changes by rate alone** (owner). `setEmitterRate` takes a scale over the authored rates. Billboard `setSpinRate` and spin tweens go: each particle draws its spin at spawn, which ends the one live value in `entity_model.md` §8.
- **An emitter's entity aims it.** The effect turns with its entity's rotation. A layer's `inheritVelocity` passes on a share of the source's velocity; the default is none.

**Two kinds of layer** (owner)
- **Airborne adds light; solid covers.** Airborne layers blend as today. Solid layers cut at half alpha at the art's full size, write depth and blend nothing, so neither needs a sort.
- **Solid layers draw with the opaque scene**: after world, movers and meshes, before anything that reads scene depth or colour for ghosts, water, reflections or fog. So water and fog cover them, and screen-space reflections show them. The planar mirror draws both kinds.
- **Distance does not thin a solid sprite.** Its share of covered texels holds down the mip chain. Airborne sprites keep their brightness.

**Light**
- **Airborne matter scatters forward** (owner). It brightens as the eye looks toward a light through it, by fog's Henyey-Greenstein shape and its 0–100 `scatter_bias` scale. A bias of 0 is today's flat light. The highlights of `rendering_pipeline.md` §7.4 leave airborne layers, normal map or not.
- **Solid layers glint** when their sprite ships a normal map, as the shimmer model does today.
- **The bake sets brightness; the light list sets only direction.** Each sprite resolves one baked-light direction at its centre, from the static lights in range, blocked or not, and applies it to the baked scatter it already samples. A sprite the bake leaves dark neither glows nor glints. An animated light counts at its live brightness, so a dark one pulls nothing (owner). Runtime lights use their own directions.
- **Accepted limits:** where a lit and a blocked light overlap, the direction leans toward the blocked one. An area light or a bake-only light has no record in the list, so its light stays flat. An SDF-shadowed static light has no baked scatter, so it stops reaching sprites (owner).
- **`color` and glow work.** Tint, colour over life and emissive strength reach the screen on both kinds.
- **Layer glow and scripted throws ship outside the flash limiter** (owner). This is an exemption from `ready/E23--accessibility` I2, which counts any unclamped luminance source as a violation. `drafts/E23--photosensitivity-source-floor` takes both, and sprite animation, into the one budget it plans.

**The pixel look** (owner: the default, with an opt-out per layer)
- **Sprite pixels keep one world size.** A mod-wide pixels-per-metre sets it. A sprite larger or smaller than its art is redrawn on that grid, so a growing puff gains pixels and its pixels never grow.
- **Rotation, frames and growth step; position never does.** A particle leaves by losing whole pixels, not by fading: `opacityOverLife` is the share of the sprite's pixels drawn, each at full strength (owner). So a solid layer at a low share draws dark, stippled smoke.
- **`pixelLook: false`** on a layer scales and turns it smoothly, and fades an airborne one by brightness.

**Motion and collision**
- **Random ranges, per-burst seed.** Any numeric spawn field takes one value or a `[min, max]` pair. A burst's draws depend on its effect, point, tick and order within the tick, never on frame rate. So captures repeat, and two throws at one hit differ (owner).
- **Collision is per layer: die, stick or bounce; omitted, a particle passes through.** Its path is traced in stages, each shortly before the particle flies it, against the world and the movers' poses at that moment (owner). A mover that crosses a stretch already traced is missed.
- **A player option, particle quality, limits the collision casts in a rendered frame** (owner): low, medium or high, high by default. The limit is per frame, not per tick, since a machine that falls behind runs several ticks in one frame. It joins the graphics tiers of `player_options.md` §4 and is an exception to two rules there: tiers are never correctness switches, and a path that restores a known defect gets no option. At a crowded moment a lower tier lets more debris pass through walls. Particles are cosmetic, and each peer may differ.
- **Past the limit, the least noticeable particles lose collision first** (owner). Near, visible and solid pieces keep it longest. The burst itself always appears: losing collision never removes a particle.
- **Nothing sticks to a mover.** A piece that meets one ends there, since the mover may leave it hanging.
- **A landing knows its point, normal and surface.** The stains brief reads it; this one draws no mark.
- **Budgets split by kind**, inside the existing global budget, so blood cannot starve sparks. At the solid budget, the longest-settled piece leaves for each new one. This diverges from `entity_model.md` §8, "live particles are never evicted", for settled solid pieces only. Otherwise new spawns drop, as today.

**What a hit throws**
- **The target picks** (owner). A body throws its descriptor's effect, else the body default. A world surface or mover throws its declared surface's effect, else the surface default. `false` throws nothing.
- **A surface is declared once, and every response to a hit joins it** (owner). It names the textures it covers and holds an `impact` block; bodies and the mod defaults take the same block, and a weapon's wraps each entry in `add` or `replace`. This brief builds only `particles`; stains, marks and impact sounds join later.
- **What a hit throws reads two things: what was hit, and the damage type that hit it** (owner). The damage type is the one the shot already carries, a mode's override included. An `impact` block names a response for any hit and, under `byDamageType`, one for each type that differs. A type with no row takes the block's any-hit response, so an author writes only the pairs that matter. A row naming an unregistered type warns and is dropped.
- **A texture belongs to the surface whose entry starts its name**, collection folder dropped, letter case ignored. The longest entry wins, and a mod's beats the engine's at equal length. This diverges from the material prefix, which ends at the first underscore and misses numbered variants; shading keeps the material prefix.
- **The weapon may add an effect or replace the target's** (owner), for weapon-made contacts only. `add` is what the shot brings to every target. `replace` beats a damage-type row too.
- **One burst per contact on every peer, spawned locally, stays** (`networking.md`). Each peer reads what was hit from its own data: the contact's entity or the cue's target for a body, its own collision geometry at the contact for a surface.
- **The weapon cue names the weapon and the damage type** (owner), frozen at the shot as sounds are. Each peer reads that weapon's own descriptor. No peer reads the shooter's current weapon (`entity_model.md` §1).
- **A peer remembers what a body was after the body is gone** (owner), for as long as a contact may still name it. Network ids are never reused. A named body the peer never knew throws the body default; a contact that names no body and meets no surface throws the surface default.
- **A burst knows its shot's direction**, so a layer can spray along the shot, back off the surface or bounce off it. An observer derives it from the shot it draws. A contact with no direction uses the surface normal.
- **Impact policies and reactions can throw an effect.** A policy throws at the hit's point, else the target's centre; that is how a gib bursts, whatever killed it. A reaction throws at its event's emitter. Both follow presentation's existing delivery rules. A reaction takes an `audience`; a policy's throw goes to every peer.
- **The engine reports what each texture throws** (owner). At level install it lists every texture in the level with its surface, and the textures no surface claims, in the log and as a typed event. A wrong or missing match is then visible to an author, or an agent, who cannot see the burst.

**Assets**
- **An effect's sprite is a collection folder**, one frame or many. The build bakes every collection it finds in the mod and engine texture roots, since a map no longer names its sprites. This settles the discovery question `drafts/sprite-png-retirement` holds open, for collections. Every registered effect's sprites load at level install, so none falls back to another sprite.

**Not doing**
- Stains, bullet marks and 3D chips: the next brief (owner).
- Timing the machine to set the cast limit (owner): at level load it would weigh on seamless loading, and a benchmark the player starts, recommending every setting, is its own brief.
- Sub-emitters and dripping trails, turbulence, soft particles, attaching to a model socket.
- Lights inside an effect: projectile impact lights and light components exist.
- A player gore setting: its own brief. A mod turns gore off with `false`.
- Smoothly blended dark smoke: it needs a sort.
- Bursts scaled by damage, or by hit zone: no cue carries either, and an impact policy can already gate on damage.
- Projectile bodies: they stay on their own sprite path.
- Bursts for splash victims, mover crush and status ticks: the blast's own contact bursts, and a policy covers the rest.

### Scripting surface
```ts
import { activation, defaultParticles, defineDamageType, defineEntity, defineImpactEvent, defineMod, defineParticles, defineSurface } from "postretro";

export const robotHit = defineParticles("robotHit", [
  {
    kind: "solid", sprite: "bolt_scrap",
    burst: [4, 7], lifeMs: [900, 1600],
    speed: [3, 7], aim: "reflect", spreadDegrees: 35,
    gravity: 1, drag: 0.2,
    collide: { bounce: 0.4 }, // or "die" | "stick"
    spinDegrees: [-540, 540], frames: "random",
  },
  {
    kind: "airborne", sprite: "spark",
    burst: 12, lifeMs: [120, 260],
    speed: [6, 12], aim: "normal", spreadDegrees: 60, gravity: 1,
    stretch: 0.03, // drawn this many seconds of travel long
    colorOverLife: [[1, 0.9, 0.5], [1, 0.3, 0.05]], glow: 3,
  },
]);

export const ventSmoke = defineParticles("ventSmoke", [
  {
    kind: "airborne", sprite: "smoke_puff",
    rate: 6, lifeMs: 3000,
    speed: 0.5, spreadDegrees: 12, gravity: -0.2, drag: 0.5,
    size: 1, sizeOverLife: [0.3, 1.5], // metres; omitted, the art's own pixel size
    opacityOverLife: [0, 0.8, 0.6, 0],
    scatterBias: 70,
  },
]);

export const plasmaSplash = defineParticles("plasmaSplash", [
  { // what a plasma shot brings, whatever it hits
    kind: "airborne", sprite: "plasma_bolt", burst: 8, lifeMs: [150, 300],
    speed: [2, 5], aim: "shot", spreadDegrees: 90, color: [0.3, 0.8, 1], glow: 4,
  },
]);

export const moltenSpray = defineParticles("moltenSpray", [
  {
    kind: "solid", sprite: "molten_drop", burst: [3, 6], lifeMs: [400, 900],
    speed: [2, 6], aim: "reflect", spreadDegrees: 40, gravity: 1, collide: "stick", glow: 2,
    inheritVelocity: 0, // the default; 0.5 passes on half the source's speed
    frames: "life", // the default, once across the lifetime; or "random", or { fps: 12 }
  },
]);

export const plasma = defineDamageType("plasma", { shield: 1.5 });

export const metal = defineSurface("metal", {
  textures: ["metal", "Metal-Panel"], // how a texture's name starts; the longest match wins
  impact: {
    particles: defaultParticles.sparks, // any hit; `false` throws nothing
    byDamageType: { plasma: { particles: moltenSpray } }, // keyed as `resist` is
  },
});

export const robot = defineEntity({
  canonicalName: "robot",
  components: {
    health: { max: 60, impact: { particles: robotHit } },
    emitter: { particles: ventSmoke },
  },
});

export const plasmaRifle = defineEntity({
  canonicalName: "plasma_rifle",
  components: {
    weapon: {
      resolution: "hitscan", damage: 12, damageType: plasma, range: 60,
      primary: { trigger: "hold", recoveryMs: 90, steps: [activation.shot()] },
      impact: { particles: { add: plasmaSplash } }, // or { replace: plasmaSplash }
    },
  },
});

// Overkill bursts the body.
export const overkill = defineImpactEvent({ tag: "robot" }, ({ target }) => [
  { when: target.healthAfter.le(-40), do: [target.spawnParticles(robotHit), target.despawn()] },
]);

export default defineMod({
  id: "example", name: "Example", version: "1.0.0",
  entities: [robot, plasmaRifle],
  events: [overkill],
  damageTypes: [plasma],
  particles: [robotHit, ventSmoke, plasmaSplash, moltenSpray],
  surfaces: [metal],
  impact: { // each key is optional; an omitted one keeps the engine's
    surface: { particles: defaultParticles.dust }, // a texture no surface claims
    body: { particles: defaultParticles.blood }, // a body that names none
  },
  render: { particles: { pixelsPerMeter: 32 } },
});
```
A reaction throws one with `spawnParticles(robotHit, { at: on.emitter })`, exported from `postretro`. `defaultParticles` holds `sparks`, `dust`, `chips` and `blood`. A map's `billboard_emitter` keeps its classname and takes `particles "ventSmoke"`, `rate_scale` and `angles`.

## Acceptance

### Automated
Effects
- [ ] The surface example loads in TypeScript and in its Luau mirror, and throws each effect it names.
- [ ] A malformed field in one layer drops that effect alone and warns with its key path. An unlisted name warns once however often it is thrown.
- [ ] No removed emitter, trail, spin or preset field parses anywhere, and no dev map or script carries one.
- [ ] A mod that declares no effects throws the engine defaults, and every default's sprite resolves to shipped art.
- [ ] Rate scale 0 stops an emitter and 1 resumes it, on host and client; live particles finish.
- [ ] An emitter's burst layers throw once, when it is first drawn, or when its status attaches. A rate change, hiding and showing, or a reload never throws them again (pin P4).
- [ ] After a reload edits an effect or a surface, the next burst and the next emitted particle use the edit; live particles finish as they were. An effect moved to a sprite this level never loaded draws nothing and warns once, until the next level install (pin P5).
- [ ] A sprite folder that only a registered effect names is baked by the build and draws its own art in play. No map need mention it.
- [ ] A client whose effects and surfaces differ from the host's still joins. A thrown name it lacks draws nothing there and warns once. Its own weapons' and bodies' impact blocks decide what it throws, never the host's.
- [ ] Turning an emitter's entity turns its next particles and none already live.

Draw and light
- [ ] A dark solid sprite in front of a bright wall lowers those pixels. The same art on an airborne layer never lowers a pixel.
- [ ] A solid sprite under water is covered by the surface; one above it covers the surface; one inside fog is fogged by its own depth.
- [ ] Two overlapping solid sprites draw the same pixels in either spawn order.
- [ ] A solid sprite covers the same share of its quad, within a tolerance the plan states, at every mip.
- [ ] An airborne sprite between eye and light is brighter than with the light behind the eye, for a baked and for a runtime light. At bias 0 the two match.
- [ ] A sprite behind a wall from every static light gets no glow and no glint from them.
- [ ] As one of two animated lights goes dark, the glow turns toward the other.
- [ ] An airborne sprite under a directional light brightens as the eye looks up the light's own direction, wherever its entity stands.
- [ ] An SDF-shadowed light beside a baked one neither brightens a sprite nor turns its glow or glint.
- [ ] A layer that inherits half its source's velocity leaves a moving emitter at half that speed beyond its own; the default inherits none.
- [ ] A lit solid sprite with a normal map shows a highlight that shifts as the eye moves. The same sprite without the map shows none, and neither does an airborne sprite with one.
- [ ] On both kinds, changing `color` alone changes the drawn colour, colour over life changes it as the particle ages, and `glow` lights a sprite that no light reaches.
- [ ] A solid sprite shows in water's screen-space reflection and in a glossy floor's, at a tier that draws each; an airborne one shows in neither. Both show in the planar mirror, where a solid one covers what is behind it.
- [ ] Every row that reads pixels runs in a pass with `POSTRETRO_REQUIRE_GPU` set, and fails rather than skips with no adapter.

Pixel look
- [ ] A growing sprite covers more grid pixels and each keeps its world size. With `pixelLook: false` the count holds and each grows.
- [ ] A particle's rotation takes only stepped values while its position changes on every frame it moves.
- [ ] As its opacity falls at a held size, a particle covers fewer whole pixels and regains none. Each pixel left draws as strongly as at full opacity, on both kinds.

Motion
- [ ] One run at two frame rates throws bursts with the same particle count, velocities and lifetimes, from contacts, a policy and a reaction alike. One effect thrown twice at one point on one tick throws two different bursts, and the run repeats both exactly (pin P2).
- [ ] A particle that keeps its collision never draws beyond a static wall, at 20 and at 240 frames a second, dragged and falling. Die, stick and bounce each end or continue it at the wall; an uncolliding one passes through. It holds too across one stalled frame of half a second, with a landing or a bounce inside it, while casts stay under the limit. A piece that outlives the casts one particle may make stops or ends inside the room; it never leaves through the next wall (pin P3).
- [ ] A piece that lands on a closed door ends there, and so does one whose untraced stretch a closing door crosses. One thrown past an open door does not.
- [ ] A landing on a wall reports its point, the wall's normal and the wall's declared surface.
- [ ] With the solid budget full of settled pieces, a new burst lands whole and the longest-settled pieces leave. Sparks thrown in that frame all draw. With it full of pieces still in flight, the new ones drop and none in flight vanishes.
- [ ] Spawning, stepping, landing and expiry allocate nothing per particle once warm.
- [ ] Casts in one rendered frame never pass the chosen tier's limit, however many ticks or bursts it holds. In a crowded frame a lower tier casts less, and changing the tier in play applies without a reload. The tier survives a restart.
- [ ] While the particle budget has room, a crowded frame past the limit still draws every particle of every burst, a stalled frame's many ticks of shotgun fire included. Those that lose collision in a frame are farther, hidden or airborne beside those that keep it in that frame, and none regains it (pin P6).
- [ ] In a scripted run past the limit, a capture's bytes stay the same when another capture or a placed camera joins the run, with a player and without one (pin P8).

Hits, on the host, on the firing client and on an observing client alike
- [ ] A hitscan and a projectile each throw the body's effect from a body, the declared effect from a declared surface, and the surface default from an unclaimed texture, exactly once per contact.
- [ ] Of two entries that start one texture's name, the longer wins, in either declaration order. A mod entry equal to an engine one wins. A name that only contains an entry does not match. Letter case and the collection folder change nothing, and one entry covers every numbered variant.
- [ ] Installing a level reports, in the log and as a typed event, each texture with its surface and lists those no surface claims. Adding one entry moves a texture from the second list to the first.
- [ ] A mod effect named with the `postretro.` prefix is refused with a warning, and one named `blood` leaves the engine's blood in place.
- [ ] A malformed surface is dropped alone with a warning; its textures throw as if it were never declared.
- [ ] A hit on a moving mover throws its face's effect on the firing peer. An observer that cannot resolve the face throws the surface default, never none.
- [ ] `add` throws both effects, `replace` only the weapon's, and `false` on a body throws none unless the weapon adds one.
- [ ] The shot that kills and removes a body throws that body's own effect on every peer: its shooter's, the host's and an observer's, hitscan and projectile, enemy and plain prop (pin P1).
- [ ] A contact that names a body the peer has removed throws that body's effect. One that names a body the peer never knew throws the body default. One that names none and meets no surface throws the surface default. Each throws once.
- [ ] A client's projectile that hits a body the host has already removed throws that body's effect on the client, the host and an observer (pin P7).
- [ ] What a peer remembers of removed bodies stays bounded through a long run of spawns and kills, and is empty after a level unload, a demotion or a leave.
- [ ] A reaction's throw lands at its event's emitter, once on each machine its audience names and on no other.
- [ ] Two damage types on one surface throw their own rows, and a third with no row throws the any-hit effect. The same holds for a body and for the mod defaults. A shot from a mode that overrides the damage type throws by the mode's type. A weapon's `replace` beats the type's row and its `add` joins it. A type row of `false` throws none while other types still throw. A body or surface with an any-hit effect and no row for the type throws that effect, never the mod default's row. A row naming an unregistered type warns and is dropped, and the rest of its block stands.
- [ ] A weapon switched away before its shot lands still throws its own `add` and its own damage type's row. An enemy's and a trap's shot do the same, on the host and on an observer.
- [ ] Two contacts on one tick throw two bursts, and a layer aimed along the shot leaves along it on every peer. One aimed to reflect leaves as the shot would bounce, one aimed along the normal leaves the surface, and with no shot direction all three use the normal.
- [ ] A policy that throws and despawns on one hit throws at the hit's point, once per peer, whichever step it lists first. On script damage it throws at the body's centre.

### Manual
- [ ] Owner read in the dev level: smoke with a light behind it glows, and smoke lit from behind the eye does not flash.
- [ ] Owner read: blood, chips, sparks and dust each read as pixel art beside the world's textures, in motion and still.
- [ ] Two machines in co-op: each sees blood from bodies and the right burst from metal and concrete, for its own shots and the other's.
- [ ] Owner read of water and glass with gore in front, behind and beneath.
- [ ] Stress map, on the Intel Mac and the GTX 1660 Super, measured and reported: simulation, collection, collision casts at each tier, and GPU time at native resolution, at 10,000 and at full budget, half of it colliding, beside a baseline taken before the first commit at the same live counts, with nothing colliding.

## Path
- **Shape:** two pipelines over one pool and one instance upload. Strongest rival: sorted alpha blending for everything, which gives soft dark smoke and costs the free pool order.
- **First slice:** one solid layer thrown by one hitscan at a concrete wall, chosen by a declared surface and landing with `stick`. It tests the riskiest pair: draw order against water and fog, and a staged trace that agrees with frame-stepped motion through drag and gravity volumes.
- **Seams:** `spawn_impact_effect_at` and `spawn_impact_effects_for_contacts` are the one chokepoint for bursts; `ImpactParticleRequest` is what must grow. `ParticlePool::spawn_impact` and its permanent blocks retire into ordinary parameter blocks. `ServerPresentationPayload::Command` carries a policy's throw.
- **Surface lookup:** `research.md` §What each peer knows about a contact. A projectile contact's point is its sphere's centre, one radius off the surface.
- **Renderer:** `SmokePass::record_draws` uploads from offset 0 and may reallocate, so a second call in a frame overwrites the first. One direction per sprite with live brightness leaves the vertex stage no spare storage buffer (`spike.md` H3). The planar pass attaches depth read-only for sprites. A cut value per mip would hold solid coverage without touching the baked chain airborne sprites share.
- **Capture fixture:** Scripted-run capture's determinism fixture carries a spin tween; swap it for a rate change.
- **Split first,** behaviour-preserving, own commit: `render/smoke.rs`, `particle_render.rs`, `emitter_bridge.rs`.

## Boundary inventory

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| Effect handle | named effect in the data registry | `{ kind: "particles", name }` | `defineParticles(name, layers)` | same | `particles` (string) |
| Layer kind | two-variant enum | `"solid"`, `"airborne"` | `kind` | `kind` | n/a |
| Layer fields | snake_case | camelCase | camelCase | camelCase | n/a |
| Aim | enum | `"normal"`, `"shot"`, `"reflect"` | `aim` | `aim` | n/a |
| Emitter component | replaces `BillboardEmitterComponent` fields | `components.emitter` | `{ particles, rateScale? }` | same | `rate_scale` (float, 1), `angles` |
| Surface | named surface in the data registry | `{ kind: "surface", name, textures, impact }` | `defineSurface(name, { textures, impact })`; `impact` is `{ particles, byDamageType? }` | same | n/a |
| Damage-type row | keyed map | camelCase | `impact.byDamageType`: type name to `{ particles }` | same | n/a |
| Layer extras | snake_case | camelCase | `inheritVelocity` (number), `frames`: `"life"`, `"random"` or `{ fps }` | same | n/a |
| Engine defaults | reserved prefix | `postretro.sparks`, `.dust`, `.chips`, `.blood` | `defaultParticles.*` | same | the same strings |
| Placement overrides | descriptor overrides | n/a | n/a | n/a | `initial_particles`, `initial_rate_scale` |
| Character impact | health descriptor | camelCase | `health.impact.particles`: handle or `false` | same | n/a |
| Weapon impact | weapon descriptor | camelCase | `weapon.impact.particles`: `{ add }` or `{ replace }` | same | n/a |
| Pixel size | render profile | camelCase | `render.particles.pixelsPerMeter` | same | n/a |
| Particle quality | `PlayerOptions` field | `particle_quality` in `settings.toml`: `low`, `medium`, `high` | `options.particleQuality` | same | n/a |
| Effect and surface lists | manifest | camelCase | `defineMod({ particles, surfaces })` | same | n/a |
| Impact defaults | manifest | camelCase | `defineMod({ impact: { surface, body } })`, each `{ particles }` | same | n/a |
| Trail, status | projectile, status descriptors | camelCase | `visual.trail`, `presentation.particles`: handle | same | n/a |
| Policy throw | impact effect | `spawnParticles` | `target.spawnParticles(handle)` | same | n/a |
| Reaction throw | system reaction | `spawnParticles` | `spawnParticles(handle, { at, audience })` | same | n/a |
| Rate reaction | reaction primitive | `setEmitterRate`, `{ scale }` | raw descriptor | same | n/a |

## Wire format
- `PresentationCommand` appends one variant after `ScreenShake`: effect name as a string, point as three `f32`, direction as three `f32` with all zeros meaning none. The receiver drops a non-finite value.
- `WireEmitterState` becomes one `f32`, the rate scale. Its spin fields leave.
- `WeaponCue` appends two optional strings, the weapon's canonical name and the damage type's name, under the cue's existing name bound. Absent means none. `WeaponCueContact` is unchanged.
- `WIRE_VERSION` and `SNAPSHOT_VERSION` both advance.
- No PRL section changes. Existing maps recompile for the new emitter keys.

## Open questions
From the second review. Each carries the proposed answer; all owner, all **blocks build**:
- **O1.** Where does a client learn its own shot's damage type? The host's tuning leaves it out, and the shooter gets no cue for its own shot, so *What a hit throws* is false there. Proposed: from its own copy of the weapon and mode, as for sounds and glow. No wire change.
- **O2.** Does a weapon that names no damage type use the row for the mod's default type? Proposed: yes, as damage does (`entity_model.md` §2, Defense layers and damage types).
- **O3.** Does `stretch` stay? No Decision or row covers it. Proposed: keep, so sparks draw as streaks: along the travel, on the same pixel grid, at stepped angles.
- **O4.** A reaction throws at a shotgun blast's `impact` event. Once, or at each contact? Proposed: each.
- **O5.** Does the texture report repeat after a reload that changes a surface or an impact default? Proposed: yes.
- **O6.** Corrections to blocks only the owner may change. The example's `plasma` names a `shield` layer it never registers, so it fails load: use `{ health: 1.5 }`. The inventory's body and mod-default blocks gain `byDamageType`, and its *Layer extras* row folds into *Layer fields*. *Not doing* names enemy contact attacks, which have no contact point until `ready/E16--melee`.

Settled at build:
- Default pixels per metre, scatter bias, rotation steps and frame rate — **delegated**: tuned against the dev level's textures, then shown to the owner in the manual reads.
- The split of the global budget between kinds, casts per colliding particle, and how far ahead a stage traces — **delegated**: set from the stress map and reported.
- Each tier's cast limit — **delegated**: starts at 200, 400 and 750 (`spike.md` H5), re-measured once staged tracing exists, and reported.
