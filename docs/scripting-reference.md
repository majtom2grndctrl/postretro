# Scripting Reference

## Mod entry point

Every mod has a single `start-script` at its root that runs once at engine init, before any level loads. This is where cross-level concerns — entity-type registration, game-wide setup — live.

**File location.** Place exactly one of these at the mod root (the `content/<mod>/` directory):

- `start-script.ts` — TypeScript source. Compiled to `start-script.js` automatically in debug builds; ship the compiled `.js` in release builds.
- `start-script.luau` — Luau source. Read directly.

If both `start-script.js` and `start-script.luau` exist, the engine errors at init.

**Pick one language per game.** Write the start script, every level script and the sky module in TypeScript, or all of them in Luau. A level script in the other language does load, but a game that mixes the two is not fully supported.

If neither exists: in debug builds, the engine boots normally with no mod-declared types. In release builds, the engine errors at init.

**Mod manifest contract.** The start script must provide a `ModManifest`:
TypeScript uses `export default defineMod({...})`; Luau returns `defineMod({...})`
from the chunk.

```typescript
// start-script.ts
import { defineEntity, defineMod } from "postretro";
import { playerDescriptor } from "./actors/player";

export default defineMod({
  name: "MyMod",
  id: "example.my-mod",
  version: "1.0.0",
  entities: [defineEntity(playerDescriptor)],
});
```

```lua
-- start-script.luau
local player = require("./actors/player")

return defineMod({
  name = "MyMod",
  id = "example.my-mod",
  version = "1.0.0",
  entities = { defineEntity(player.descriptor) },
})
```

`ModManifest` requires string `name`, `id`, and `version` fields. The `id`
gates multiplayer admission: peers must declare the same id to connect.
`version` is display-only and is never compared. The first successfully
committed `id` and `version` remain active across staged reloads. Entity types
belong in the optional `entities` array. The engine errors at init if the
TypeScript default manifest export is missing or not an object, the Luau chunk
returns no manifest or a non-table value, manifest initialization throws, or
the manifest lacks any required field.

**Imports and `require`.**

- TypeScript: standard ES module `import` of relative paths. The script compiler bundles all relative imports into `start-script.js` at build time. Bare-specifier imports of `"postretro"`, `"postretro/ui"`, `"postretro/audio"`, `"postretro/combat"` and `"postretro/sky"` symbols are stripped (the symbols arrive as runtime globals).
- Luau: `require("./path")` resolves relative to the mod root. `require("./actors/player")` reads `content/<mod>/actors/player.luau` (the `.luau` extension is appended automatically). `require("postretro")`, `require("postretro/ui")`, `require("postretro/audio")`, `require("postretro/combat")` and `require("postretro/sky")` return engine-owned SDK module tables before file lookup. `..` traversal and absolute paths are rejected. Module caching, init-file conventions, and upward search are not implemented.

**Names from `const` bindings.** In TypeScript, `defineStore`, `definePresentationTemplate`, `defineImpactEvent`, `defineDamageType`, `defineDefenseLayer`, `defineResource`, `defineAttackToken`, `defineAttack`, `defineAttackMode`, `defineStance`, `defineStatus`, `defineTransaction`, `definePlayerRequest`, `defineSky`, `defineSkyControl` and `defineSkyLayer` take their name from the binding they initialize: `export const progression = defineStore({ ... })` names the store `progression`. Prefer this form, so the name a map or another script uses is the identifier you import. It needs the call to be the whole initializer of a top-level `const`, `let` or `var`, exported or not. For `defineDamageType`, `defineAttack`, `defineAttackMode`, `defineStance`, `defineStatus` and `defineTransaction` the first argument must also be an object literal (exactly one object-literal argument; `const held = { ... }; export const wet = defineStatus(held)` stays unnamed and throws); `defineDefenseLayer`, `defineResource`, `defineAttackToken`, `defineSky` and `defineSkyControl` take the binding when called with no arguments or with an object literal, `defineSkyLayer` when called with its function alone, `definePlayerRequest` with no arguments, so a variable passed as the options takes no name from the binding. `defineStore`, `definePresentationTemplate` and `defineImpactEvent` need only the call shape. Otherwise pass the name as the first argument. Inside an array, a function, a destructuring pattern or a re-export, pass the name as the first argument. Luau always passes it.

**Lifecycle.** Entity types returned from `ModManifest.entities` survive level
loads — they live in the engine-global type registry. Reactions are not
registered here; those belong in per-level data scripts via `setupLevel(ctx)`.
The mod-init VM is dropped after the manifest commits; no script state persists
past that point.

**Durable store identity.** A mod-owned slot with writable `persist: true` or `persist: "run"`, or
any `network` replication scope (`"shared"` or `"ownerPrivate"`) must have an
entry in `<mod-root>/identity.json`:

```json
{
  "version": 1,
  "slots": {
    "options.master": "k0123456789abcdef"
  }
}
```

After adding such a slot, run
`bin/postretro mint-identity <mod>` — `<mod>` is the mod's name, `base`
for `content/base` — and ship the updated file with the mod. When renaming a store or slot, rename the dotted key in this file but
keep its opaque value; that retains saved data and replication identity. Missing
or invalid durable identity rejects mod initialization. This is stricter than an
ordinary missing, malformed, or incompatible saved value, which warns and leaves
the declared default active.

**Per-owner stores.** `perOwner: true` gives each player seat an independent
host-side value. Omit `network` for host-local bookkeeping or use
`network: "ownerPrivate"` to replicate each value only to its owner.
`network: "shared"` is valid only for global slots. `updateState`/legacy
`setState` cannot write per-owner slots; use an owner-addressed impact `set` or
`update`, or the `addSlot` reaction. Generic `storeRead(name)` and
`storeWrite(name, value)` also reject per-owner slots because they carry no
owner address. A per-owner slot may also set `persist: true`: each player's
value saves with their character, so progress such as an XP total follows that
player across hosts. A global slot is saved by the host only.

**Where persisted slots save.** `persist: true` on a global slot saves it in the
mod's world file: progress that outlives any run, such as an unlocked episode.
`persist: "run"` on a global slot saves it in the current run instead, so a new
run starts it from its default. `persist: true` on a per-owner slot saves it in
the player's character. `persist: "run"` on a per-owner slot is refused when the
store is declared, because a host never saves a guest's run state. See
[Characters, runs and checkpoints](#characters-runs-and-checkpoints).

**Render profile.** The optional `render` block picks the mod's bloom,
water-reflection and highlight looks once, for the whole mod:

```typescript
export default defineMod({
  name: "MyMod",
  id: "example.my-mod",
  version: "1.0.0",
  render: {
    bloom: {
      resolution: "quarter",
      pixelated: true,
    },
    reflections: { style: "smooth" },
    specular: { style: "smooth" },
  },
});
```

```lua
return defineMod({
  name = "MyMod",
  id = "example.my-mod",
  version = "1.0.0",
  render = {
    bloom = {
      resolution = "quarter",
      pixelated = true,
    },
    reflections = { style = "smooth" },
    specular = { style = "smooth" },
    particles = { pixelsPerMeter = 32 },
  },
})
```

`resolution` is the base resolution of the bloom chain, one of `"half"`
(default), `"quarter"`, or `"eighth"`. Each step down starts the chain at half
the dimensions of the previous one, which makes the glow chunkier and cuts
bloom-pass cost. `pixelated` (default `false`) switches the bloom upsample and
the final composite to blocky, texel-addressed sampling for a retro look; the
downsample and blur stages stay linear either way.

`reflections.style` sets how every fluid reflection looks. `"pixel"` (the
default) breaks the reflection into the same texel blocks the water's texture
moves in: each block reflects one direction, tilted by that block's own
shimmer and ripples, so the reflection reads as moving water. `"smooth"`
reflects the flat surface: a still mirror. Drift and a declared wave never
tilt the reflection in either style. How strongly a fluid reflects is its own
`surfaceReflectivity` (see `defineFluid`).

`specular.style` sets the shape of every highlight on world brushes and
movers. `"pixel"` (the default) takes each highlight from one point at the
centre of each texel, so highlights hold still on the texture grid as the
camera moves, softened only across the seams texture reads already blend.
`"smooth"` evaluates every pixel: highlights are round spots that slide across
a surface, and a very sharp texel's highlight moves inside the texel. Shadows
cut highlights per pixel in both styles. Sprite highlights never change.
Per-texel sharpness and tint come from a texture's `_p.png` and `_t.png` maps
(see [level_design.md](level_design.md), *Highlight Sharpness and Tint*). A
debug staged reload that changes the style applies it on the next frame,
without reloading the level.

`particles.pixelsPerMeter` is how many sprite pixels make one metre of world, for
every particle that keeps the pixel look: above 0, at most 4096, default `32`.
Match it to your world's textures. A bad value warns and uses `32`. See
[particles.md](particles.md).

`ghosts` sets how every ghost-link ghost is made translucent: `"blend"` (the
default) blends it over the scene, `"dither"` draws it as a fine screen-door
pattern. An unknown value warns and uses `"blend"`, leaving `bloom`,
`reflections` and `specular` as written. See [ghost-links.md](ghost-links.md#blend-or-dither).

Every field — and `render`, `bloom`, `reflections`, `specular` and `particles`
themselves — is optional, and omitting them selects the engine defaults:
half-resolution smooth bloom, pixel-style reflections, pixel-style highlights,
32 sprite pixels to the metre and blended (`"blend"`) ghosts. Malformed optional values degrade rather than
abort: a non-object `render` warns and falls back to the complete default
profile; a non-object `bloom`, `reflections` or `specular` warns and falls back
to that block's default without touching the others; an unrecognized
`resolution` warns and uses `"half"`, a non-boolean `pixelated` warns and uses
`false`, and a `reflections.style` or `specular.style` other than `"pixel"` or
`"smooth"` warns and uses `"pixel"`. None of these reject an otherwise valid
manifest.

The profile is static and mod-wide. It is committed at mod init and reapplied
by a debug staged reload, so it cannot vary per level, per material, or from a
reaction. It selects only the bloom *style*: whether bloom runs at all remains
controlled by the `POSTRETRO_BLOOM` diagnostic override and the dev-tools
toggle. None of it is a player option: the reflection and highlight styles are
the mod's look, and players cannot change them. A `--capture` frame loads no
manifest, so it draws the defaults, pixel-style reflections and highlights,
unless its scene sets `reflection_style` or `specular_style`. A `--headless`
run that captures loads the manifest and draws this profile.

---

## `defineEntity` and entity descriptors

`defineEntity(descriptor)` declares an entity archetype. It types the
descriptor and also lowers the references inside it: an `assistable` life-state
expression and a loadout's weapon names resolve through it, so define player
descriptors with `defineEntity` rather than passing a bare object. Return its
result from `ModManifest.entities` to register the archetype for use across all
levels.

| Field | Type | Description |
|-------|------|-------------|
| `canonicalName` | `string` (optional) | The `.map` classname this archetype matches. Omit it for descriptors that are not directly map-placeable. Built-in classnames (e.g. `billboard_emitter`) take precedence. |
| `components.emitter` | `{ particles: ParticlesHandle, rateScale?: number }` (optional) | A particle effect the entity throws for as long as it is drawn. See [Particle emitters](#particle-emitters). |
| `components.light` | `{ color: [r, g, b], range: number, intensity: number, is_dynamic: boolean }` (optional) | Light component attached at spawn. Descriptor-spawned lights are always treated as dynamic regardless of `is_dynamic`. |
| `components.mesh` | `MeshDescriptor` (optional) | The entity's model, plus optional socket `attachments`, per-weapon `mounts`, animation states and a [`glow`](#model-glow). Unknown keys fail the load. See [Character weapon mounts](#character-weapon-mounts) and [Player locomotion animation states](#player-locomotion-animation-states). |
| `components.equipment` | `EquipmentEntry[]` (optional) | An NPC's weighted equipment sets. See [NPC equipment sets](#npc-equipment-sets). |
| `components.behavior` | `BehaviorGraphDescriptor` (optional) | Authored enemy behavior statechart — hierarchical activities, motion/action verbs, candidate eligibility, and ordered transition guards. It owns acquisition and stand-down policy. See [`components.behavior`](#componentsbehavior). |
| `components.movement` | `PlayerMovementDescriptor` or `NpcMovementDescriptor` (optional) | Makes the descriptor a player: see [Player ground movement](#player-ground-movement). Beside `behavior` it takes an enemy's fields instead: see [An enemy's `movement` block](#an-enemys-movement-block). |
| `components.arms` | `{ model, placement? }` (optional) | A player's first-person arms, which hold the weapon by its grips. Requires `movement`. See [First-person arms](#first-person-arms). |
| `components.weaponSpeed` | `{ switch?, reload? }` (optional) | How fast a player or NPC switches and reloads the weapons it carries. See [`components.weaponSpeed`](#componentsweaponspeed). |
| `components.lifeStates` | life-state descriptor (optional) | Named profiles and an `initial` state. A player descriptor uses [capability profiles](#player-life-states) and can declare `rejoin`. A brain-bearing NPC descriptor uses [body profiles](#npc-life-states). |

**Manifest commit:** returned descriptors validate as a group after
the mod manifest succeeds. A failed mod init changes neither the entity registry nor
the state-store registry.

**Archetype spawn order:** after built-in classname dispatch runs at level load,
the engine sweeps `world.map_entities` a second time and spawns script-declared
archetypes for any entity whose classname matched a descriptor `canonicalName`
and was not handled as a built-in.

**KVP overrides with `initial_` prefix:** any `initial_`-prefixed key on a `.map` placement (e.g. `initial_rate_scale`, `initial_range`, `initial_is_dynamic`) overrides the matching descriptor field at spawn time. On parse failure the descriptor default is kept and a warning is logged. The key is `initial_` followed by the descriptor's field name (e.g. `initial_range` overrides `LightDescriptor.range`).

An emitter takes two: `initial_particles` names another effect, and `initial_rate_scale` sets its `rateScale`.

```typescript
// scripts/effects.ts
export const steam = defineParticles("steam", [{
  blend: "additive", sprite: "smoke_puff", rate: 8, lifetimeMs: 2000,
  spreadDegrees: 17, speed: 0.8, gravityScale: -0.2, size: 0.3,
}]);
export const embers = defineParticles("embers", [{
  blend: "additive", sprite: "ember", rate: 4, lifetimeMs: 800,
  spreadDegrees: 30, speed: 1.5, emissive: 2,
}]);

// scripts/props.ts
defineEntity({
  canonicalName: "exhaustPort",
  components: {
    emitter: { particles: steam },
  },
});

defineEntity({
  canonicalName: "campfire",
  components: {
    light: { color: [1.0, 0.5, 0.1], range: 256, intensity: 1.2, is_dynamic: true },
    emitter: { particles: embers, rateScale: 0.5 },
  },
});

// start-script.ts
export default defineMod({ /* … */ particles: [steam, embers] });
```

### Player ground movement

A player descriptor's `components.movement.ground` block sets how the player
moves on foot. Three fields shape how movement feels:

| Field | Default | Meaning |
|-------|---------|---------|
| `accel` | required | How quickly the player reaches speed and turns onto a new heading, per second: each second adds up to `accel` times the speed target. |
| `friction` | `8` | How quickly the player stops, per second. Applied every tick the player walks, runs or crouches on ground, before acceleration. Sliding and dashing use their own drag. |
| `stopSpeed` | `2.5` | When no movement key is held, friction brakes as if the player moved at least this fast, in metres/sec, so a stop ends at exactly zero instead of creeping. `0` leaves a pure exponential slow-down. |

All three must be finite and at least `0`. Because friction acts while a
movement key is held too, turning sheds the old heading's momentum. Acceleration
turns the player but never pushes ground speed past `speed.walk`, `speed.run` or
`speed.crouch`, so sweeping the aim does not make the player faster. Speed
carried above those targets, out of a dash or a slide, bleeds away at the
`friction` rate. A slide starts from the speed the player arrived with, so
landing just above `slide.minSpeed` still slides.

Keep `accel` at or above `friction`. Below it, the player never reaches the
authored speeds and settles at `accel / friction` of them: a deliberate way to
make a class feel sluggish. To make a class slower instead, lower its `speed`
values. While a knockback shove lasts, its `control` scales `accel` the same way,
so a low `control` also slows a player who keeps running. A `friction` of `60` or
more, the engine's tick rate, stops ground motion dead every tick.

Wind from push volumes is slowed by the same `friction` while the player stands on
ground, so a steady wind carries a standing player at push / `friction`. A
low-friction class is blown further; at `0` a wind keeps pushing up to terminal
velocity.

```typescript
movement: {
  ground: {
    speed: { walk: 7.0, run: 11.0, crouch: 3.0 },
    accel: 15.0,
    friction: 8.0, // omit for the default
    stopSpeed: 2.5, // omit for the default
    stepHeight: 0.5,
  },
  // ...capsule / air / fall...
},
```

The same keys work in Luau tables.

### Slopes

`components.movement.slopes` sets how steep a slope a character climbs, and what
happens past that. It works the same for a player and for an enemy, so each class
and each enemy can have its own. Leave it out for the default, written out here:

```typescript
movement: {
  slopes: {
    climbAngle: 50, // full speed up to here
    falloff: [
      { degreesPast: 0, speedScale: 1 },
      { degreesPast: 19, speedScale: 0 }, // can stand, can't climb
      { degreesPast: 20, speedScale: -0.1 }, // slips back; any steeper and gravity slides it
    ],
  },
  // ...
},
```

| Field | Default | Meaning |
|-------|---------|---------|
| `climbAngle` | `50` | Steepest slope climbed at full speed, in degrees from level. Finite and at least `0`. |
| `falloff` | as above | What happens past `climbAngle`, as a list of points. At least one point. The speed between two points changes in a straight line. |
| `falloff[].degreesPast` | required | Degrees steeper than `climbAngle`. `0` on the first point, and more than the point before it on every later one. |
| `falloff[].speedScale` | required | Share of full speed kept uphill there, in `-1..=1`. `1` on the first point. |

- **Only the climb slows.** `speedScale` applies to the uphill part of a walk, run
  or crouch, and of an enemy's steering. Moving across the slope or down it stays
  at full speed.
- **At `0` the character stands but cannot climb.** Below `0` it slips downhill at
  that share of its walk speed (an enemy's `moveSpeed`), whether or not it tries
  to climb.
- **Footing ends at the last point.** Any steeper, a surface is not floor for that
  character, and gravity slides it down. `climbAngle` plus the last point's
  `degreesPast` must be `80` or less.
- **Raising `climbAngle` alone moves the whole falloff.** The default one ends 20°
  past it, so `60` is the steepest `climbAngle` that needs no `falloff` of its own.
- **Curbs and stairs never slow anyone.** Only a face taller than the step height
  does.
- **A dash or a slide is no way up.** Where a face takes speed from the climb, one
  gets no higher than a running start would. Knockback and push volumes are not
  slowed.

For a character that climbs at full speed and then simply loses its footing, give
`falloff` its first point alone. For one that slows on every slope, set
`climbAngle: 0` and draw the whole curve.

```lua
movement = {
  slopes = {
    climbAngle = 35,
    falloff = {
      { degreesPast = 0, speedScale = 1 },
      { degreesPast = 10, speedScale = 0 },
    },
  },
  -- ...
},
```

### Jumping uphill

A jump keeps the climb the player was making. Two fields of
`components.movement.air` set how fast it leaves the ground:

| Field | Default | Meaning |
|-------|---------|---------|
| `jumpVelocity` | required | Upward speed of a jump, in metres/sec. Finite and at least `0`. A jump on flat ground launches at exactly this. |
| `climbJumpCap` | `jumpVelocity` | Most upward speed, in metres/sec, that a jump from the ground adds for running uphill. Finite and at least `0`. `0` turns it off. |

A jump from the ground adds the speed the player was rising at, up to
`climbJumpCap`, so a run up a steep ramp jumps higher than a walk up a gentle one.
Running downhill takes nothing off. A jump just after leaving an edge and a jump in
the air add nothing. With the default cap, no jump leaves the ground faster than
twice `jumpVelocity`.

```typescript
movement: {
  air: {
    jumpVelocity: 6.86,
    climbJumpCap: 3, // omit for the default, jumpVelocity
    // ...
  },
  // ...
},
```

The same keys work in Luau tables.

### An enemy's `movement` block

A descriptor with `components.behavior` is an enemy everywhere, and its
`components.movement` holds only what it shares with players. `behavior` decides
what the enemy does; `movement` says how its body moves.

| Field | Type | Meaning |
|-------|------|---------|
| `slopes` | `SlopesDescriptor` (optional) | See [Slopes](#slopes). |
| `knockback` | `KnockbackResponse` (optional) | See [Hit and blast knockback](#hit-and-blast-knockback). |
| `spacingRadius` | `number` (optional) | See [Keeping players out of a model](#keeping-players-out-of-a-model). |

```typescript
defineEntity({
  canonicalName: "brute",
  components: {
    behavior: bruteGraph,
    movement: { slopes: { climbAngle: 35 }, knockback: { scale: 0.5 }, spacingRadius: 0.8 },
    // ...
  },
});
```

An enemy also plans its routes by its own `slopes`. It never routes over ground
where its `speedScale` is `0` or less, up or down, and it weighs a slow climb by the
time it takes, so a heavy enemy goes round where a light one goes straight up. One
that starts on such ground, or is knocked there, may walk down off it. How steep the
ground is comes from the map: see
[Slopes in enemy routes](level_design.md#slopes-in-enemy-routes).

A script reload gives live enemies the edited block on the next tick, as it does
live players. An entry the reload drops, or the whole block, goes back to its
default. An enemy's `moveSpeed` lives in `behavior`, and an edit to it waits for
the enemy's next spawn.

The block is optional, and so is every field in it. Any other key fails load: a
player's `capsule` or `ground` has no place on an enemy, whose capsule comes from
the level's navigation mesh and whose speed is `behavior.moveSpeed`.

### Player locomotion animation states

A player descriptor's `components.mesh.animations` drives its third-person body
through state names the engine recognizes. You do not switch these states yourself;
the engine picks one each tick from the player's speed, direction, whether it is
crouching or sliding, and whether it is in the air.

| State | Plays when |
|-------|------------|
| `defaultState` | Standing idle: the player stands still. Also plays for crouching still and sliding when `crouch_idle` is missing. |
| `walk_forward` (or `walk`) | Moving forward at walking speed. Required for any engine-driven locomotion. |
| `walk_backward` | Backpedalling at walking speed. |
| `run_forward` (or `run`) | Moving forward nearer run pace than walk pace, e.g. while sprinting. |
| `run_backward` | Backpedalling nearer run pace than walk pace. Needs `run_forward` (or `run`) beside it. |
| `crouch_idle` | Crouching while still, and for the whole of a slide. Needs `crouch_forward` beside it. |
| `crouch_forward` | Moving forward while crouched, at any speed. Required for any crouch state. |
| `crouch_backward` | Backpedalling while crouched. Needs `crouch_forward` beside it. |
| `jump_up` | Taking off from a jump, until the apex or the clip's end. Plays once. Needs `jump_loop` beside it. |
| `jump_loop` | In the air past the apex, or falling. Required for any jump state. |
| `jump_down` | Landing at walking speed or slower, until the clip ends. Plays once. Needs `jump_loop` beside it. |

`loop` defaults to `false`, so declare `loop: true` on every state that repeats:
`defaultState`, the walk and run states, `crouch_idle`, `crouch_forward`,
`crouch_backward` and `jump_loop`. Leave `jump_up` and `jump_down` at the default;
they play once.

Travel more than 105° from where the player aims counts as backpedalling; travel
within 75° counts as forward, and anything in between keeps the previous choice.
While backpedalling the legs turn to face against travel, toward the aim, and the
backward state plays, so the upper body never twists more than 105° from the legs.
If a backward state is missing, or names a clip the model lacks, the same tier's
forward state plays instead: the player backpedals with a forward stride, a
visible reminder that the backward clip is still owed. Without a run state, or
with one whose clip the model lacks, the walk states cover every speed. The switch
to the run states happens halfway between `movement.ground.speed.walk` and
`movement.ground.speed.run`, with a margin either side so a player hovering near
that speed does not flicker between clips. Each state scales its playback rate
against its own `travelSpeed`.

Crouching, not speed, picks the crouch states: a crouched player plays
`crouch_idle` when still and `crouch_forward` or `crouch_backward` when moving,
never a run state, and they scale their rate against `travelSpeed` just as the walk
states do, falling back to `movement.ground.speed.crouch`. A slide holds
`crouch_idle` at its authored rate for as long as it lasts; `crouch_idle` and the
jump states ignore `travelSpeed`. The fallbacks follow
the same rule as backward states: a missing `crouch_backward` plays
`crouch_forward`, and a missing `crouch_idle` plays `defaultState`. Without
`crouch_forward`, or with one whose clip the model lacks, crouching and sliding
pick from the walk and run states as standing does — the player walks while
crouched until the crouch clip exists.

The jump states play in sequence. A jump plays `jump_up`, then `jump_loop` once the
player passes the top of its arc or the `jump_up` clip ends, whichever comes first.
Walking off a ledge keeps the walking or running stride for about 0.15 seconds
before `jump_loop` takes over, so stairs and small step-downs never show a fall
pose. An air jump after takeoff keeps `jump_loop`, and a launch without a jump,
such as knockback or a push volume, falls into `jump_loop` after the same delay. A
landing at or below `movement.ground.speed.walk` plays `jump_down` until
its clip ends, then returns to `defaultState` or the stride; jumping again or
speeding up past walking speed ends it early. A faster landing, such as a running
jump or a bunny hop, goes straight back to the stride. A crouched player jumps and
falls with the same states, but lands into its crouch states without `jump_down`.
Swimming, vaulting, dashing and sliding never play the jump states. Each jump state
plays at its authored rate. The fallbacks degrade one step at a time: without
`jump_up` a jump goes straight to `jump_loop`, without `jump_down` a landing goes
straight back to the ground states, and without `jump_loop` (or with one whose
clip the model lacks) there is no jump sequence at all and the player keeps its
ground states in the air.

```typescript
defineEntity({
  canonicalName: "player",
  components: {
    mesh: {
      model: "models/exo_red/model.gltf",
      animations: {
        idle: { clip: "idle", loop: true },
        walk_forward: { clip: "walk_forward", loop: true, travelSpeed: 7 },
        walk_backward: { clip: "walk_backward", loop: true, travelSpeed: 7 },
        run_forward: { clip: "run_forward", loop: true, travelSpeed: 11 },
        run_backward: { clip: "run_backward", loop: true, travelSpeed: 11 },
        crouch_idle: { clip: "idle_crouching", loop: true },
        crouch_forward: { clip: "walk_crouching_forward", loop: true, travelSpeed: 3 },
        crouch_backward: { clip: "walk_crouching_backward", loop: true, travelSpeed: 3 },
        jump_up: { clip: "jump_up" },
        jump_loop: { clip: "jump_loop", loop: true },
        jump_down: { clip: "jump_down" },
      },
      defaultState: "idle",
    },
    // movement, health, ...
  },
});
```

### Character weapon mounts

A character holds weapons and wears gear through `components.mesh.mounts`: one
entry per item, naming the props fitted to this rig. A player draws its active
weapon's `attachments` only and silently ignores `holstered`. An NPC draws its
wielded weapon, its carried holsters and its worn gear. Each
prop is a bake fitted to this character's rig; see
[`docs/weapon-mounts.md`](weapon-mounts.md) for making one and for how NPCs
carry and fire them (`weapon-mounts.md#npcs-carry-weapons-the-same-way`).
Weapons carry no third-person model of their own, only a first-person
`viewmodel`.

```typescript
import { defineEntity } from "postretro";
import { referencePistolEntity as pistol } from "./reference-pistol";
import { referenceRifleEntity as rifle } from "./reference-rifle";

defineEntity({
  canonicalName: "player",
  components: {
    mesh: {
      model: "models/exo_red/model.gltf",
      mounts: [
        { item: rifle, attachments: { hand_r: "models/cyberpunk_weapons/rifle/exo_red.gltf" } },
        { item: pistol, attachments: { hand_r: "models/cyberpunk_weapons/pistol/exo_red.gltf" } },
      ],
    },
    inventory: { loadout: [rifle, pistol] },
  },
});
```

| Field | Type | Description |
|-------|------|-------------|
| `item` | weapon `defineEntity` value or `Gear` handle | The weapon or worn prop this entry is for. Each item appears at most once. |
| `attachments` | `{ [socket]: string }` | Socket name → content-relative model path, drawn while the weapon is wielded or the gear worn. Must be non-empty when supplied. Paths use forward slashes and stay inside the content root. |
| `holstered` | `{ [socket]: string }` | Non-empty socket → model map drawn for a carried NPC weapon while it is not wielded. Optional; no map means no holstered prop. Players ignore it. |
| `muzzleSocket` | string | A socket on the character's own body model that an NPC's shots with this weapon leave from, for a weapon built into the body. The entry mounts nothing, and a player ignores it. Must be non-empty. |

A weapon entry names `attachments`, `holstered`, both maps, or `muzzleSocket`
alone. A gear entry requires `attachments`; a gear `holstered` beside it warns
and is ignored, while `holstered` alone or `muzzleSocket` fails load.

For a player, the mounted props are `mesh.attachments`, then the active
weapon's entry; the entry wins on a socket both name. For an NPC the order is
base attachments → holstered weapons → wielded weapon → worn gear, with later
items winning per socket. Only carried weapons and worn gear mount; see
[NPC equipment sets](#npc-equipment-sets). A weapon switch swaps one entry's sockets for
the other's in one step. When the weapon leaves, its sockets return to
`mesh.attachments`, or empty. An entry may name any sockets the model has, not
only `hand_r`.

A weapon built into the body, like a robot's gun arm, takes
`{ item, muzzleSocket: "<body socket>" }`: its shots leave from that posed
socket and the entry mounts nothing. Leave `mounts` out for a character with no
mounted weapon: it mounts none and logs nothing. Declaring the table, even
empty, turns missing data into warnings. Except where noted, none repeats
within one level load:

- A loadout weapon with no entry warns at level load, once per character and
  weapon.
- Any other weapon with no entry, such as a pickup, warns the first time the
  character wields it, once per character and weapon. It mounts nothing.
- A socket the character's model lacks warns once per character, weapon and
  socket, naming all three, and draws nothing there. The entry's other sockets
  still mount.
- A listed model that fails to load warns once per character, weapon and
  socket. The entry's other sockets still mount.
- If the character's own model fails to load, wielding a weapon that has an
  entry warns once per character and weapon, naming the character, weapon and
  model. Nothing from the entry mounts.
- An entry naming neither a weapon nor gear learned from a declared set warns
  once per character and name, and mounts nothing.
- An NPC with a table that lacks an entry for a declared set's weapon or gear
  warns at level load, once per character and item. Without sets this covers
  attack weapons. A missing weapon entry fires from the eye.
- Under `equipment`, a table entry no set lists warns once per mod load and on
  each hot reload, and never mounts.
- Gear covering one of its set's weapon sockets warns once per mod load and on
  each hot reload, per set, gear, weapon and socket, including holstered
  sockets. Gear draws there; the shot still leaves the weapon's posed muzzle
  from its mount table.
- An NPC's mounted bakes with no `muzzle` socket warn once per character and
  weapon, and its shots leave from the eye. If several bakes carry a `muzzle`
  socket, it warns once, naming the one used (the first in socket-name order).
- A `muzzleSocket` the character's body model lacks warns once per character,
  weapon and socket, and the weapon's shots leave from the eye.

These fail the mod's load:

- An unknown key inside `mesh`, such as a misspelled `weaponMount`. The error
  names the key and the character.
- The same item in two entries, or a gear name equal to a weapon's canonical name.
- Two weapons in one set whose `holstered` maps put different models on one
  socket, or two gear items in one set whose maps do so. Different models in
  one hand load: only one weapon is wielded. Shared sockets with the same model,
  different sockets, or items in different sets load.
- An empty supplied `attachments` or `holstered` map.
- `muzzleSocket` beside either map, no map or socket at all, or an empty
  `muzzleSocket`.
- A model path that is absolute, uses backslashes or climbs out with `..`.
- An `item` value that is neither a weapon's `defineEntity` value nor a gear handle.
- `thirdPersonModel` on a weapon descriptor, which is no longer a field.

Every listed model loads with the level, so a switch never waits on a load. A
hot-reload edit to the table logs a warning and applies at the next level load,
like any other `mesh` edit. A local player's `shadowOnly` covers its mounts too,
so you see the weapon in your body's shadow. A player's shots still start from the
first-person placement and `muzzleOffset`, whatever its entry says (a pawn ignores
`muzzleSocket`); an NPC's shots on the host leave its mounted muzzle. Hit tests
ignore mounts. In co-op each machine resolves mounts from replicated item
identities and its own descriptors. A connected player's own body does
too, so its shadow shows a new weapon once the host confirms the switch.

The same keys work in Luau tables.

---

## NPC equipment sets

`defineEquipment` bundles carried weapons, worn gear and defense-layer capacity
overrides. An NPC lists its allowed sets in `components.equipment`; instances
choose at spawn or through `npcs(...).equip(set)`. Sets are shareable across
rigs: `defineGear` names a worn prop, and each rig's `mesh.mounts` supplies its
model. Gear itself grants no armor or stats; the set's `layers` supply armor.
Neither sets nor gear need `defineMod` registration. Register defense layers
as usual under `defenseLayers`. The chosen set name is not runtime state:
guards read the items currently carried and wielded.

This example uses weapon handles and a registered layer from your project's
modules; all model paths are illustrative authored assets:

```typescript
import {
  brain, carries, defineAttack, defineEntity, defineEquipment, defineGear,
  defineReaction, npcs, wields,
} from "postretro";
import { rifle, pistol } from "./weapons"; // projectile weapon defineEntity values
import { armor } from "./defenses";       // registered DefenseLayer handle

export const visor = defineGear();
export const rifleKit = defineEquipment({ weapons: [rifle] });
export const patrolKit = defineEquipment({
  weapons: [rifle, pistol],
  wield: pistol,
  gear: [visor],
  layers: [{ layer: armor, capacity: 40 }],
});
export const unarmedKit = defineEquipment({ weapons: [] });

const rifleShot = defineAttack({ weapon: rifle });
const pistolShot = defineAttack({ weapon: pistol });

export const grunt = defineEntity({
  canonicalName: "grunt",
  components: {
    mesh: {
      model: "models/grunt/model.gltf",
      animations: {
        idle: { clip: "idle", loop: true },
        drawRifle: { clip: "draw_rifle" },
        shootRifle: { clip: "shoot_rifle", loop: true },
        shootPistol: { clip: "shoot_pistol", loop: true },
      },
      defaultState: "idle",
      mounts: [
        { item: rifle, attachments: { hand_r: "models/rifle/grunt.gltf" },
          holstered: { spine_upper: "models/rifle/grunt_back.gltf" } },
        { item: pistol, attachments: { hand_r: "models/pistol/grunt.gltf" },
          holstered: { hip: "models/pistol/grunt_hip.gltf" } },
        { item: visor, attachments: { head: "models/visor/grunt.gltf" } },
      ],
    },
    health: { max: 100, layers: [{ layer: armor, capacity: 0 }] },
    equipment: [
      { set: rifleKit, weight: 3 },
      { set: patrolKit },                    // weight defaults to 1
      { set: unarmedKit, weight: 0 },         // key or equip only
    ],
    behavior: {
      initial: "idle",
      moveSpeed: 3,
      activities: {
        idle: { animation: "idle", motion: "hold" },
        drawRifle: { animation: "drawRifle", motion: "hold", action: { wield: rifle } },
        shootRifle: { animation: "shootRifle", motion: "hold", action: { attack: rifleShot } },
        shootPistol: { animation: "shootPistol", motion: "hold", action: { attack: pistolShot } },
      },
      transitions: {
        "*": [{ to: "idle", when: brain.hasTarget.not() }],
        idle: [
          { to: "drawRifle", when: carries(rifle).and(wields(rifle).not())
              .and(brain.hasTarget).and(brain.targetDistance.gt(12)) },
          { to: "shootRifle", when: brain.hasTarget },
          { to: "shootPistol", when: brain.hasTarget },
        ],
        drawRifle: [{ to: "shootRifle", when: wields(rifle) }],
        shootRifle: [{ to: "idle", when: brain.timeInActivityMs.ge(1000) }],
        shootPistol: [{ to: "idle", when: brain.timeInActivityMs.ge(1000) }],
      },
    },
  },
});

export const rearm = defineReaction("squad.rearm", [
  npcs({ tag: "squad" }).equip(patrolKit),
  npcs({ tag: "squad" }).wield(rifle),
]);
```

TypeScript direct bindings derive `visor`, `rifleKit` and `patrolKit` as names.
Explicit names also work, such as `defineGear("visor")` or
`defineEquipment("rifleKit", { weapons: [rifle] })`. Luau always passes the
name first:

```lua
local P = require("postretro")
local weapons = require("./weapons")
local armor = require("./defenses").armor
local visor = P.defineGear("visor")
local patrolKit = P.defineEquipment("patrolKit", {
  weapons = { weapons.rifle, weapons.pistol }, wield = weapons.pistol,
  gear = { visor }, layers = { { layer = armor, capacity = 40 } },
})
local rearm = P.defineReaction("squad.rearm", {
  P.npcs({ tag = "squad" }):equip(patrolKit),
  P.npcs({ tag = "squad" }):wield(weapons.rifle),
})
```

### Choosing equipment

`weapons`, `gear` and `layers` default to empty lists. `wield` must name a listed
weapon; otherwise the first listed weapon not built into the rig starts in hand.
A `wield` naming a built-in weapon uses that same fallback. No wieldable weapon
means an empty hand. An NPC with just one wieldable weapon always wields it.

The map's `equipment` key selects a listed set by name, including a weight-0
set. On `entity_spawner` it selects that set for every copy. Without a key each
instance draws at spawn by weight from its behavior seed on the host. An unknown
name warns and draws; an unknown spawner name warns once per level load.
Renaming a TypeScript binding renames the set, so update map keys too.

An archetype without `equipment` carries every weapon its attacks name, but may
name at most one weapon not built into its rig. More fails load. A map equipment
key on such an archetype warns and leaves those weapons in place. Player pawns
continue to use `inventory.loadout`.

### Capacities and validation

A set overrides only a layer already declared by `health.layers`, and only when
its base capacity is a literal. Capacity is a finite non-negative number. A base
capacity of `0` keeps a layer present but skipped by hits until a set raises it.
Omitting an override uses the base capacity. Stack order, recharge, resistances,
health maximum, model and behavior stay owned by the archetype. Use expressions
over per-entity state when you need derived capacities instead.

Load rejects an empty equipment list, duplicate sets, negative or non-finite
weights, all-zero weights, duplicate weapons/gear/layer overrides, unknown keys,
or a `wield` not listed by its set. One set name must have the same body everywhere
in the mod. `equipment` without `behavior` warns and is dropped. A set weapon
whose name resolves to no weapon warns and is omitted; spawn wield selection
falls back to the first remaining wieldable weapon. Graph checks still reject a
set that leaves the behavior stuck.

### Availability and explicit switching

`carries(weapon)` reads current carried identity, whether in hand or holstered.
`wields(weapon)` reads true only when fully raised, or carried and built into
this rig. Both take weapon handles, never strings or gear. A guard naming a
weapon no set lists fails load; without sets it must name an attack weapon.

A weapon attack is available only while its weapon is wielded and fully raised,
or carried and built in, and fires projectiles or swings strikes in the attack's
selected/default mode. A row to an unavailable attack is skipped before animation, turn or token
requests, including offense selectors and a compound target's initial descent.
The next row runs on that decide. An active attack that becomes unavailable
leaves on the next decide through its first enabled row, else the graph's
initial activity, and frees its turn, even before a hold's release time or a
release's moment. An attack with its own `strike` is always available.
Load and hot reload check each set and possible wielded weapon: every reached
stance rest needs a way out, and the graph's initial descent from its root must
be available, since that is where an active attack falls back to. A compound
activity off that descent may start in an attack activity; a row into it is
skipped while that attack is unavailable.

An attack never switches automatically. Use an activity's own
`action: { wield: rifle }`, optionally with `at: "eventName"`, or a group
`wield` step. A graph `wield` requires `equipment` and a weapon some set lists;
it is forbidden in any selector row or beside a position-goal motion.
A row to a `wield` that would start nothing is skipped. An active wield activity
leaves on the next decide if its weapon is neither in hand nor the switch target.

Switching uses the outgoing weapon's `lowerMs` (150 when omitted), swaps the hand,
then uses the incoming weapon's `raiseMs` (200 when omitted). The swap follows `swap` (or `at`) in the clip of
the activity whose entry started or retargeted that switch, while still in that
activity, not thrown into the air by a knockback since the switch began, and
neither down nor held. Otherwise the lower's timer ends it. Leaving
the activity cannot strand the weapon lowered. A missing explicit event warns;
a missing default `swap` silently uses the timer. Group switches use timers only.
Timers advance every game tick, even in dormant AI tiers; clip events wait for
the next clip advance. With both durations zero and no clip event, the hand swaps
on the start tick and becomes ready on the next tick. The NPC's
[`weaponSpeed.switch`](#componentsweaponspeed) divides both durations. An activity
whose clip times the swap plays at that speed too, so its event comes sooner or
later with it.

Switch start cancels the outgoing burst. No wieldable weapon attack is available
until raising ends; built-in weapons and an attack's own `strike` still work.
Switching takes no attack turn. Requests follow player switching rules: the weapon in hand and
the current target start nothing; another target mid-lower keeps that lower's
remaining time, while another request mid-raise lowers the incoming weapon anew.
Holstered weapons keep their magazine and heat, and go on cooling, with
recovery frozen.

### Runtime equip and lifecycle

`npcs(...).equip(set)` replaces carried weapons, worn gear and capacity overrides.
It keeps the current weapon in hand if the set carries it, else uses the set's
spawn wield choice, without a switch. A running switch cancels. Kept weapons
keep their live state and bursts; dropped weapons lose their state and cancel
their attacks; new weapons arrive fresh. A changed layer capacity arrives full;
an unchanged capacity keeps its value. Cancelling a switch preserves any owed
recovery, including its deploy clamp.

Equip and wield steps run on the host and in single player. They apply at the
next tick's start in reaction order, before
hits, AI and switch timer advance. Thus the example equips `patrolKit` and then
requests the rifle: a pistol in hand switches, while a rifle stays in hand.
A later step sees earlier switches before any
timer advances, even at zero durations. Any applied equip/wield step suppresses
that NPC's graph `wield` for the tick. A hit or due burst shot on the reaction's
own tick still uses the old equipment.

Each subject lacking the set, or not carrying a requested weapon, warns and is
skipped while others proceed. Settled deaths and despawned subjects skip silently;
restart/unload discards queued work. Down and held NPCs can receive both steps.
Their switch timers and wielded recovery continue, and revive/release preserves
weapon state. Living NPCs at zero health awaiting a delayed down behave the same.
Death settles at zero health without life states, or in a corpse life state;
down never settles. Settling cancels the switch and preserves the hand then
shown, carried weapons and gear. Raising a corpse with `setLifeState` restores
those items with fresh weapon state and no resumed switch. Restart instead
chooses spawn equipment again.

### Equipment and hot reload

Ordinary set edits affect the next spawn or equip, preserving live carried
items, hand, gear and capacity overrides. Base layer edits still apply: kept
values clamp against worn override capacities. Mount-table edits wait for the
next level load. Running lower/raise timers keep their captured duration; future
phases use the reloaded timing. A queued equip resolves its set name against the
committed descriptors at apply, warning/skipping if no longer listed.

Adding `equipment` equips live instances by their original placement/spawner key
or draw. Removing it restores attack weapons and base layer capacities, dropping
gear/overrides and clamping values. Both cancel a switch. Removal rejects if the
implicit loadout would have two wieldable weapons or the graph retains `wield`.
A settled corpse keeps what it carried and wore through either reload.
Without sets, changing attack weapons repoints the live loadout immediately.
A co-op client already showing such an NPC keeps drawing the old weapon until
the NPC next appears to it. Dropping `behavior` leaves live NPCs' weapons as they are.

A live NPC keeps the behavior graph it spawned with. It resolves each attack by
name through the reloaded archetype, so an edited attack's weapon or mode
applies at once, and falls back to the attack it spawned with when the name is
gone. Edits to activities and rows reach an NPC when it next spawns.

Removing a descriptor with `mesh`, `viewmodel` or a base weapon `projectile` is
deferred until the next level load; its weapon remains available. Removing a
descriptor without those fields takes effect immediately: its name stays carried
and replicated, but its attacks are unavailable and wield requests start nothing.
A switch toward it cancels, keeping the current hand. A deleted weapon already
in hand stays there by name but counts as an empty hand until a later
equip/wield. A switch away from it skips lowering
and raises the new weapon on its own timing. A mode's removed projectile takes
effect immediately and cancels its burst; other fireable modes remain usable.
Removing a mode an attack names rejects reload. Graph checks reject any reload
that leaves the initial descent unavailable or a reached rest with no way out,
judging the descriptors new spawns will run after visual deferral, an empty
hand included where the reload deletes the weapon in hand. The descriptors kept
for the next level load are judged at that load: a failure there logs an error
naming the archetype, set and activity, and the level keeps the running
descriptors. The reload warns with the same names when it commits.

---

## `components.health`

Attach a `health` block to an entity descriptor to give it hit points. An entity
with health can take damage through the engine's single damage chokepoint.
Depleted or non-finite health immediately stops its AI and steering. The later
death sweep latches player death and non-player kill credit; authored lifecycle
policy controls non-player removal.

```typescript
defineEntity({
  canonicalName: "target_dummy",
  components: {
    mesh: { model: "models/grunt/scene.gltf" },
    health: {
      max: 30,
      hitbox: {
        halfExtents: [0.4, 0.9, 0.4],
        offset: [0, 0.9, 0],
      },
    },
  },
});
```

| Field | Type | Description |
|-------|------|-------------|
| `max` | `number` or a Number expression | Hit-point ceiling. A number must be finite and `>= 1.0`, or the descriptor is rejected at load. An expression, such as `read(skills.vigor).times(25).plus(100)`, is held to at least 1: when it rises nobody is healed, and when it falls health above it is cut to it, which is not damage. It reads no engine `player.*` slot: see [Expression parameters](#attaching-layers-to-health). The component materializes with `current == max` at spawn. |
| `hitbox` | `{ halfExtents, offset? }` (optional) | One world-aligned direct-impact AABB. **Present ⇒ both hitscan rays and swept projectiles can target it** through the shared hit-zone query (projectile radius expands the tested shape). **Absent ⇒ a zone-bearing skinned model can still be targeted; otherwise it cannot.** Fixed per archetype. |
| `hitbox.halfExtents` | `[x, y, z]` | Box half-size on each axis, in meters. The engine is Y-up, so the middle component is the vertical half-height. Each element must be finite and `> 0`. |
| `hitbox.offset` | `[x, y, z]` (optional) | Shifts the box center. Each element must be finite. A descriptor with `behavior` measures it from the feet, so lifting the box by its half-height (e.g. `offset: [0, 0.9, 0]` for a `0.9` vertical half-extent) makes it span the body. Anything else measures it from the entity's transform position. For a pawn with `components.movement` that is its movement capsule's centre, so a box spanning the standing capsule has `offset: [0, 0, 0]` and a vertical half-extent of `halfHeight + radius`. |
| `impact` | `{ particles, byDamageType? }` (optional) | What a hit on this body throws: an effect, or `false` for none. `byDamageType` answers one type at a time. Omitted, the mod's default for bodies. See [Particles](particles.md#4-say-what-a-hit-throws). |

**Why the hitbox is the targetability switch.** Carrying a hitbox is exactly what
makes an entity shootable. A shooting target declares both `max` and a `hitbox`.
The player pawn declares a body-spanning hitbox, so normal target queries can hit
it. A weapon excludes its firing pawn from that query, preventing self-hits.

**A health-bearing descriptor is map-placeable.** Like any `defineEntity`
archetype, an entity carrying `components.health` is placed by `canonicalName` —
`"classname" "target_dummy"` in a `.map` spawns one.

---

## Defense layers and damage types

A **defense layer** is a pool — a shield, armor, any kind you name — that
drains before health. A **damage type** says how much one point of incoming
damage takes from each pool. Both are mod vocabulary: you declare them, list
them in `defineMod`, attach layers to health, and name a type on anything that
deals damage.

### Declaring and registering

```typescript
// scripts/defenses.ts — each is named by its binding when scripts build
import { defineDefenseLayer } from "postretro";
export const shield = defineDefenseLayer();
export const armor = defineDefenseLayer();

// scripts/damage-types.ts — the matrix keys are layer names or `health`
import { defineDamageType } from "postretro";
export const ballistic = defineDamageType({ armor: 0.8 });
export const plasma = defineDamageType({ shield: 1.5, armor: 0.5 });
export const flechette = defineDamageType({ shield: "bypass", armor: 0 });

// start-script.ts
export default defineMod({
  /* … */
  defenseLayers: [shield, armor],
  damageTypes: [ballistic, plasma, flechette],
  defaultDamageType: ballistic,
});
```

Luau passes each name explicitly: `Postretro.defineDefenseLayer("shield")`,
`Postretro.defineDamageType("plasma", { shield = 1.5, armor = 0.5 })`.

- **Names.** Layers and damage types take their names from their `const`
  bindings (see [Names from `const` bindings](#mod-entry-point)). A
  `defineDamageType` call named this way also needs its matrix as an object
  literal, not a variable. A
  name is 1–64 bytes of ASCII letters, digits, `_` and `-`, for layers and
  damage types alike. Only a layer name reserves `health`; a damage type may
  be named `health`.
- **Registration.** The lists in `defineMod` are the declarations in force. A
  level script or a second `require` that re-runs a declaration only gets a
  handle: a hit typed by a level's re-declared `shock` drains by the matrix
  `defineMod` registered, whatever matrix the level wrote.
- **`defaultDamageType`** (optional) is one of `damageTypes`. Anything that
  names no type deals it: an untyped strike, crushers, `.damage(n)`. Without one,
  untyped damage is ×1 on every pool.
- **Handles cross as `{ kind, name }`.** A handle's accessors never reach the
  manifest. A bare string (`"shield"`) is not a handle.

### The matrix

Each matrix value is a multiplier in [0, 64], or `"bypass"` on a layer. A pool
the matrix omits is ×1.

| Value | On a layer | On `health` |
|-------|-----------|-------------|
| `0` | Stops the rest of the hit while the layer is above zero. | Health takes nothing. |
| `0.5`, `2`, … | One raw point costs that many of the layer's points. | One raw point costs that many hit points. |
| `"bypass"` | The hit skips the layer as if it were absent. | Rejected at load. |

### Attaching layers to health

```typescript
health: {
  max: 100,
  layers: [
    { layer: shield, capacity: 50, rechargeDelayMs: 2500, rechargeRate: 20, resist: { plasma: 0.5 } },
    { layer: armor, capacity: 120 },
  ],
  resist: { shock: 0.5 }, // health's own resistance
},
```

| Field | Type | Description |
|-------|------|-------------|
| `layer` | layer handle | The registered kind. A kind appears at most once per descriptor; list order is drain order. |
| `capacity` | number or Number expression | [0, 1 000 000]. The layer spawns full. A capacity-0 layer is present, skipped by every hit, and counts as full. |
| `rechargeDelayMs` | number or Number expression | [0, 60 000], default 3000. Time since the entity's last hit before recharge starts. |
| `rechargeRate` | number or Number expression | [0, 1 000 000] points per second, default 0 (never recharges). |
| `resist` | `{ [typeName]: number or expression }` | [0, 64]. Scales that type on this layer only. |
| `health.resist` | `{ [typeName]: number or expression }` | [0, 64]. Scales that type on health only. |

A pool's multiplier for a typed hit is its matrix entry × its own `resist`.
Nothing else scales it: a layer's `resist` never touches health.

**Expression parameters** read the global store, the entity's own `@state.*`,
and — on the player's descriptor (one with `movement` and no `behavior`) — that player's
per-owner values: `capacity: read(progression.shieldCapacity).plus(50)`. A
per-owner read on any other descriptor fails load, as does a read of an engine
`player.*` slot or of any layer. The host evaluates expressions at spawn, at
every tick start, at respawn and at every grant. A result outside the range
clamps; a fault (a missing value, non-finite arithmetic) keeps the entity's
last good value and warns once per descriptor and field.

### How a hit drains

1. The hit's raw amount (after hit zones) passes the damage gate. A hit any
   layer fully absorbs still counts as a hit.
2. Layers drain in list order. Each takes `raw × multiplier` from its value; a
   layer it empties passes on the **raw** remainder, not the scaled one.
3. Health takes what is left × its own multiplier.

The impact policy sees the result as facts:

| Fact | Meaning |
|------|---------|
| `impact.amount` | Points dealt: everything drained from layers and health. |
| `impact.raw` | The incoming amount after hit zones, before the friendly-fire row, type and layers. |
| `impact.absorbed` | The layers' share of `amount`. |
| `impact.broke` | This hit took some layer from above zero to zero. |
| `impact.damageScale` | The friendly-fire row's damage scale on this hit; 1 when no row applies. |
| `impact.type(handle)` | Whether this hit dealt that type (the default type included). |

Contributor credit and AI threat count points dealt, so shield-only damage
credits its attacker.

**Typed producers.** A weapon's `damageType`, a mode's, a strike's, a reaction's
`.damage(n, { type })`, and a mover's `crush_damage_type` key each name a
type; everything else deals the default. A client's shot takes its type from
the host's copy of the weapon.

### Recharge

At the start of each tick, before any hit, the host evaluates each layer's
parameters, clamps each layer to its capacity, and recharges a layer once
`rechargeDelayMs` has passed since the entity's last hit, at `rechargeRate`,
up to capacity.

- **Any hit with positive raw restarts the delay** for every layer, absorbed,
  bypassed or blocked included. Grants, spawn, respawn and carry never touch
  it.
- **Recharge needs a tick that begins above zero health.** Time spent at zero
  health still counts toward the delay.
- **Raising capacity never fills a layer;** lowering it clamps.
- A connected client recharges and evaluates nothing: it reads its own layers
  from the host.

### Grants

`grantLayer(layer, amount?)` refills a layer. With no amount it fills to
capacity; with one it adds, clamped to capacity. It evaluates capacity when it
applies — so a raise written earlier in the same body counts — and that
evaluation holds from then on. It never restarts the recharge delay.

| Where | Spelling |
|-------|----------|
| Every player | `players().grantLayer(shield, 25)` |
| A trigger's activators | `on.activators.grantLayer(shield)` |
| A player event's player | `on.player.grantLayer(shield)` |
| The impact's damager | `impact.source.grantLayer(shield, impact.absorbed.times(0.25))` |

A non-finite amount is rejected when the manifest loads, as it is for
`grantHealth`. A negative amount warns and does nothing; a recipient without
that layer warns and is skipped.

### Lifecycle

- **Spawn** evaluates parameters and fills every layer. A player pawn whose
  capacity reads a per-owner value fills when its seat binds.
- **Respawn** evaluates and refills every layer.
- **Level change, restart and rejoin** carry each layer's value by name,
  clamped to the capacity the seat's values give. A seat that carries 0 health
  arrives with full health and full layers.
- **A join seed** that raises a fresh joiner's capacity refills each layer
  still full at its old capacity, as the seed lands.
- **Hot reload** keeps each entity's values, last good parameters and last-hit
  time by layer name. A kept layer clamps to a lowered capacity. A layer the
  edit adds arrives full; one with an expression capacity fills at the next
  tick start, once that capacity is evaluated.
- `setHealth` and `grantHealth` never touch layers.

### Reading layers

**The player's own layers** are owner-private slots,
`player.defense.<name>` and `player.defense.<name>.capacity`, read through the
handle:

```typescript
Bar({ bind: shield.current, max: shield.capacity, fill: [0.3, 0.6, 1, 1] });
```

A plain read means the local player, as `player.health` does; in a
player-event condition it means the player being evaluated. `byPlayer` takes
`impact.source` and `on.player` only. A layer read in an interaction-pair
expression fails load. A pawn without the layer reads absent.

**A specific entity's layer** reads through the accessor its scope offers,
each with `.current` and `.capacity`:

| Scope | Spelling (TypeScript / Luau) |
|-------|------------------------------|
| Impact policy | `impact.target.defense(armor)` / `impact.target:defense(armor)` |
| Brain guard (the brain's own entity) | `defense(armor)` / global `defense(armor)` |
| Damaged-enemies overlay | `entity.defense(shield)` / `entity:defense(shield)` |

An entity without the layer reads 0. A damaged-enemies overlay's
`hideAtFull` hides an entry only when health and its shield pair are both
full.

**Bad references.** A name `defineMod` does not register, a bare string, or a
handle of the other kind is caught where it is held: a descriptor (layers,
types, parameters, brain guards) fails load naming the key path; a reaction,
impact policy or player event drops at install with a log; a UI binding warns
once when its tree registers; an overlay's shield pair is skipped with a
warning.

### Recipe: a recharging shield

A shield that soaks damage, waits after each hit, then refills — tuned by
per-player progression.

```typescript
// combat-lifecycle.ts — persisted per-player progression
export const progression = defineStore({
  shieldCapacity: { type: "number", default: 0, perOwner: true, persist: true, network: "ownerPrivate" },
  shieldTech: { type: "number", default: 0, perOwner: true, persist: true, network: "ownerPrivate" },
});

// player.ts
health: {
  max: 100,
  layers: [{
    layer: shield,
    capacity: read(progression.shieldCapacity).plus(50),
    rechargeDelayMs: 2500,
    rechargeRate: read(progression.shieldTech).times(4).plus(20),
  }],
},

// player-events.ts — a level-up raises capacity, then refills in body order
on.player.addSlot(progression.shieldCapacity, 25),
on.player.grantLayer(shield),

// hud.ts
Bar({ bind: shield.current, max: shield.capacity, fill: [0.3, 0.6, 1, 1] }),
```

Each new persisted slot needs a durable identity: run
`bin/postretro mint-identity <mod>` and ship the updated `identity.json`.
Pair shields with a `plasma` type that strips them (`{ shield: 1.5 }`) and
armor with a `corrosive` one (`{ armor: 2 }`) to give each weapon a job.

---

## Statuses

A **status** is an effect that lives on an entity for a while: damage over
time such as burning or corrosion, or with `damage: 0` a **marker** such as
wet that other rules read. You declare statuses, list them in `defineMod`,
and apply them from impact policies, reactions and fluids. Every damaging
tick is a typed hit: it drains layers and health by its damage type's matrix,
runs impact policies, and credits whoever applied it.

### Declaring and registering

```typescript
// scripts/statuses.ts — each is named by its binding when scripts build
import { defineParticles, defineStatus } from "postretro";
import { acid, fireDamage } from "./damage-types";

export const flames = defineParticles("flames", [{
  blend: "additive", sprite: "ember", rate: 24, lifetimeMs: 600,
  direction: "up", speed: 1.5, emissive: 2,
}]);

export const burning = defineStatus({
  damage: 4, type: fireDamage, tickMs: 500, durationMs: 3000,
  stacking: "stack", maxStacks: 3,
  presentation: {
    particles: flames,
    tickSound: "burn_tick",
  },
});
export const corroding = defineStatus({ damage: 2, type: acid, tickMs: 1000 }); // until cleared
export const wet = defineStatus({ damage: 0, tickMs: 500, durationMs: 5000 }); // a marker

// start-script.ts
export default defineMod({
  /* … */
  damageTypes: [fireDamage, acid],
  particles: [flames],
  statuses: [burning, corroding, wet],
});
```

Luau passes each name explicitly:
`Postretro.defineStatus("burning", { damage = 4, type = fire, tickMs = 500 })`.

In TypeScript, don't bind a declaration to a name the SDK already uses, such as
`fire`, `wait`, `players` or `glow`. The script fails to load with
`redeclaration of 'fire'`. Name the binding something else and pass the name
explicitly: `export const fireDamage = defineDamageType("fire", { health: 1.25 })`
declares a type named `fire`.

| Field | Range | What it does |
|---|---|---|
| `damage` | `0`–`1000000` | Damage per tick per stack. `0` makes a marker: its ticks deal nothing, run no impact policy and restart no layer delay. |
| `type` | a damage-type handle, optional | The type each tick deals. Leave it out to deal `defaultDamageType`. |
| `tickMs` | `1`–`60000` | Time between ticks. |
| `durationMs` | `tickMs`–`600000`, optional | How long an instance lasts after its last application. Leave it out to last until cleared. |
| `stacking` | `"refresh"` (default) or `"stack"` | What reapplying does: see below. |
| `maxStacks` | whole number `1`–`64`, default `1` | The most stacks one applier builds with `"stack"`. |
| `presentation` | optional | `{ particles?, tickSound? }`: see [Showing a status](#showing-a-status). |

- `tickMs` and `durationMs` round up to whole fixed ticks (60 per second), as
  weapon timings do: `tickMs` 1 through 16 ticks every fixed tick.
- A mod registers at most 64 statuses; more fails the load. A bad handle, or
  a value out of range, fails the load naming the field.
- Hot reload keeps live instances by status name, drops those whose status
  was removed, and applies changed fields from the next tick.

### Instances, stacking and timing

- **One instance per status, applier and faction.** The applier is the
  applying hit's damager, or with none its source: `fluid.lava` for lava,
  `script.applyStatus` for a reaction. The faction is the one the hit was
  fired with. Two players burning one enemy each own an instance: each ticks,
  stacks and lasts on its own and credits its own player. Hits from different
  factions whose damagers have left keep separate instances even when they
  share a source.
- **One application per applier per tick.** Eight pellets from one shotgun
  blast, or a rocket and its splash, apply once.
- **`"refresh"`** resets the time left. **`"stack"`** adds a stack up to
  `maxStacks` and resets the time left; a tick deals `damage × stacks`.
- **Ticks.** An instance first ticks `tickMs` after it is created, then every
  `tickMs`. Reapplying never moves the tick phase. A tick due on the tick the
  instance runs out still lands; then it ends.
- **Limits.** An entity holds at most 16 instances. A new one on a full
  entity replaces the one with the least time left.
- **Deaths.** A lethal tick kills on its own tick and credits the applier.
  A tick due on a target already at health 0 or below is skipped, so another
  hit's death plays alone. An entity at health 0 or below takes no new status.
- **What clears them.** Death, respawn, a level change, a restart and a
  rejoin clear every status. Saves record none.

### Applying, clearing and reading

| Where | Apply | Clear | Read |
|---|---|---|---|
| Impact policy | `impact.target.applyStatus(h)` | `impact.target.clearStatus(h)` | `impact.target.hasStatus(h)`, `impact.status(h)` |
| Reaction | `players().applyStatus(h)`, `npcs({ tag }).applyStatus(h)`, `on.activators.applyStatus(h)`, `on.player.applyStatus(h)` | the same subjects' `.clearStatus(h)` | — |
| Fluid | `defineFluid({ …, status: h })` | — | — |
| Brain guard | — | — | `hasStatus(h)` |
| HUD | — | — | `h.active` |

- `hasStatus(h)` holds while any applier's instance of `h` is live on that
  entity. `clearStatus(h)` removes every applier's.
- `impact.status(h)` holds when this impact *is a tick of* `h`. Every other
  hit reads it false.
- A policy's `applyStatus` applies with the impact's damager as applier. A
  reaction applies as `script.applyStatus`, on the host only; a subject
  without health is skipped with a warning. An application made outside a
  fixed tick, such as from a UI press or a `wait`, applies at the next tick.
- A fluid's `status` applies every tick to each player whose body is in that
  fluid at any depth, as `fluid.<name>`. After the player leaves, one more
  tick can land. Fluid statuses reach players only; to hurt an enemy standing
  in lava, cover the lava with a `trigger_volume` and apply the status from a
  reaction.
- In a brain transition, `{ to: "flee", when: hasStatus(burning) }` flees
  while the enemy burns. A marker read this way can knock an enemy down or hold
  it in a pose: see [Staggered activities](#staggered-activities).
- `h.active` is true while the local player carries `h`. Use it in a HUD
  widget's `visibleWhen: stateEquals(burning.active, true)`. It reads only
  your own player: it takes no `byPlayer`.

### Recipe: fire ignites

A burn tick is itself a fire hit. A policy that lights `burning` on every fire
hit would relight it from its own ticks, and the burn would never end. Guard
it with `impact.status(burning)`:

```typescript
import { defineImpactEvent, when } from "postretro";

export const ignite = defineImpactEvent("statuses.ignite", { tag: "enemy" }, (impact) => [
  // Fire lights what is not already a burn tick and not wet.
  when(
    impact.type(fireDamage).and(impact.status(burning).not()).and(impact.target.hasStatus(wet).not()),
    [impact.target.applyStatus(burning)],
  ),
  // Acid dries a wet target.
  when(impact.type(acid), [impact.target.clearStatus(wet)]),
  // A burn kill plays its own death.
  when(impact.status(burning).and(impact.target.healthAfter.le(0)), [impact.target.playAnim("burn_death")]),
]);
```

```lua
local ignite = Postretro.defineImpactEvent("statuses.ignite", { tag = "enemy" }, function(impact)
  local target = impact.target
  local isFire, burnTick, isWet = impact.type(fire), impact.status(burning), target:hasStatus(wet)
  local lights = isFire["and"](isFire, burnTick["not"](burnTick))
  lights = lights["and"](lights, isWet["not"](isWet))
  return {
    { when = lights, ["do"] = { target:applyStatus(burning) } },
    { when = impact.type(acid), ["do"] = { target:clearStatus(wet) } },
    { when = burnTick["and"](burnTick, target.healthAfter:le(0)), ["do"] = { target:playAnim("burn_death") } },
  }
end)
```

The `burn_death` row plays only if the target's animation set defines a
`burn_death` state; otherwise the row does nothing.

With the guard, one fire hit burns six times over three seconds and goes out.
Each new fire hit stacks it again, up to three stacks.

Lava that scalds, and a cure:

```typescript
export const scalding = defineStatus({ damage: 10, type: fireDamage, tickMs: 250, durationMs: 250 });
export const lava = defineFluid({
  name: "lava", viscosity: 0.6, viewTint: [1, 0.35, 0.05, 0.8], muffle: 0.9, surfaceOpacity: 1,
  status: scalding,
});
export const cure = defineReaction("statuses.cure", players().clearStatus(corroding));
```

The engine's source repository carries this example, an incendiary rifle, a lava pool and a burn
trap, in `content/dev/scripts/statuses.ts` and `status-hazards.ts`, and the
lava and trap rows in `content/dev/maps/e24-environment-test.README.md`. It is not part of the SDK bundle.

### Showing a status

`presentation` is optional and shows on every machine:

- `particles`: a `defineParticles` effect thrown from the middle of each
  afflicted entity while it carries the status. A layer's `burst` leaves once,
  as the status starts. Your own player gets none, so it never fills your view.
  Anything but a `defineParticles` handle fails the load.
- `tickSound`: a sound played at the entity every `tickMs` while it carries
  the status, starting one `tickMs` after the status appears.

A damaging tick is an impact, so your impact policies can float a damage
number for it. `impact.status(h)` picks its template and keeps the hit's
type row from floating a second number. A tick has no contact point, so its
number rises from the entity's position:

```ts
when(impact.status(burning), [present(burnNumber, impact.amount)]),
when(impact.type(fireDamage).and(impact.status(burning).not()), [present(fireNumber, impact.amount)]),
```

**In co-op,** the host runs every status; clients run none. Each entity's
statuses reach clients by name, and each client shows them with its own
declaration of that name, as fluids do. A client whose mod lacks a status
shows nothing for it. Statuses do not affect who can join.

## Attack tokens and budgets

An enemy attack starts only while its enemy holds a turn for it, so a group
takes turns instead of piling on. An **attack token** is what a turn draws:
each target allows so much of each token at once. You declare tokens, list
them in `defineMod`, and say what each attack draws.

### Declaring and registering

```typescript
// scripts/budget.ts — each object is the token's default budget
import { defineAttackToken } from "postretro";
export const melee  = defineAttackToken({ limit: 3 });
export const ranged = defineAttackToken({ limit: 2 });
export const heavy  = defineAttackToken({ limit: 1, refreshMs: 4000 });

// start-script.ts
export default defineMod({
  /* … */
  attackTokens: [melee, ranged, heavy],
  attackBudgets: {
    arena: [melee.with({ limit: 1 }), ranged.with({ limit: 1 })],
  },
});
```

Luau passes each name explicitly and calls `with` as a method:
`Postretro.defineAttackToken("heavy", { limit = 1, refreshMs = 4000 })`,
`melee:with({ limit = 1 })`.

- **`limit`** (default 3) is how much of the token may be drawn on one target
  at once: an integer of at least 1. Every target has its own allowance, so
  each co-op player, NPC ally and infighting monster counts separately.
- **`refreshMs`** (default 0) is how long a spent draw stays counted after
  its turn ends, however it ends: a finite number of at least 0. `heavy` above
  lands one heavy attack, then stays shut 4 s while lighter attacks keep
  drawing `melee`.
- **`defaultToken`** is the SDK's token at the default budget. An attack
  without `draws` draws it, so enemies take turns with no setup. Every mod has
  it: never list it in `attackTokens`, and never declare a token named
  `default`.
- **Names** follow the damage-type rules: from the `const` binding in
  TypeScript, 1–64 bytes of ASCII letters, digits, `_` and `-`. A handle
  crosses as `{ kind, name }`; a bare string (`"melee"`) is not a token.

### Draws

An attack's `draws` lists the tokens it takes. A token alone draws one;
`token.with({ cost })` draws `cost` (an integer of at least 1).

```typescript
const fist  = defineStrike({ arc: 90, reach: 2, damage: 8 });
const smash = defineStrike({ arc: 140, reach: 3.5, damage: 14 });
const nip   = defineStrike({ arc: 60, reach: 2, damage: 2 });

const jab  = defineAttack({ draws: [melee], strike: fist, cooldownMs: 1200 });
const slam = defineAttack({ draws: [melee.with({ cost: 2 }), heavy], strike: smash, cooldownMs: 1800 });
const chip = defineAttack({ draws: [], strike: nip, cooldownMs: 400 });
```

The slam counts two against `melee` and one against `heavy`, while jabs keep
queuing beside it. A request is granted only when every token it draws has
room; the enemy that has waited longest goes first. `draws: []` opts out: the
attack is never counted and never waits, which suits fodder that chips while
heavies take turns. It still holds a turn while it runs, so
`brain.hasAttackTurn` reads `true`; an enemy has room for 4 such turns apart
from its 4 drawn ones. Past that it fires holding no turn, so
`attackTurnHeld` can read `false` while it fires. An attack draws at most 8
tokens, each once.

### Profiles

`attackBudgets` declares named profiles, each a list of overrides in the same
shape: `token.with({ limit, refreshMs })`. A profile changes only the fields it
names, and a token it leaves out keeps its declared budget. A map's attack
pools (`ai_attack_pool`, [Attack pool members](#attack-pool-members)) select a
profile by name; enemies in no running pool use `default`, which is the
declared budgets unless you declare it. A pool naming a profile you do not
declare warns when the level loads and uses `default`. A profile may override
`defaultToken` too.

A profile name matches `[A-Za-z0-9_-]{1,64}`, the same rule as token names, and
a name outside it fails load. A map's `budget_profile` must name a profile in
that form.

Guards read a turn through `brain.hasAttackTurn`, `attackTurnHeld(attack)` and
`attackTurnFree(attack)`; see [Attack turn reads](#attack-turn-reads).

### Refresh

When a turn ends, its draws stay counted for each token that sets
`refreshMs`, for that long, exactly as a held turn counts: a waiting enemy
gets no room from them, and one that has waited longest still goes first once
they lapse. This holds however the turn ends. Cutting off a slam, killing its
enemy or pulling its target away buys the same 4 s as surviving it.

The delay is measured each tick against the token's current `refreshMs` in
that pool, so lowering it frees counts sooner. A count stays with the target
and pool it was counted in. It is gone when that target leaves the world,
when its attack pool stops, and on every level change.

### Hot reload

A mod reload applies its budgets from the next tick and takes no turn away.
Lowering a `limit` below what is held lets those turns end by their own rules,
and nothing more is granted until the count fits. A reload that changes what
an attack draws ends that attack's turns, which spend their refresh, and its
enemies ask again under the new draws. Draws compare after resolution, so a
change from no `draws` to `[defaultToken]` ends nothing. A reload removing a
profile a running pool uses moves that pool to `default`.

### Load errors

Each of these fails load and names the key path: a `limit` or `cost` that is
not an integer of at least 1; a `refreshMs` that is negative or not finite; a
field in the wrong place (`cost` in a profile, `limit` or `refreshMs` in a
draw); one token drawn twice by one attack or overridden twice by one profile;
a bare string, a handle of another kind, or a token `attackTokens` does not
list; two tokens with one name; `defaultToken`, or a token named `default`, in
`attackTokens`; an attack drawing more than 8 tokens; and an
`attackTurnHeld` or `attackTurnFree` guard that names no attack in its
archetype's `behavior.attacks` (the error names the guard's key path and the
read, and says it "names no attack in this archetype's `behavior.attacks`").

---

## `components.weapon`

Attach a `weapon` block to an entity descriptor to define a weapon archetype.
A weapon can be equipped by name in a loadout or placed by its canonical
classname as a world item. Add `components.mesh` for its world appearance and
[`components.touchable`](#items-componentstouchable) so a player can pick it up.
How a character holds the weapon in third person belongs to the character, not
the weapon: see [Character weapon mounts](#character-weapon-mounts).

```typescript
// Also list it in defineMod({ resources: [bullets] }).
const bullets = defineResource({ max: 120 });

defineEntity({
  canonicalName: "reference_pistol",
  components: {
    weapon: {
      damage: 12,
      range: 64,
      primary: { trigger: "press", recoveryMs: 180, steps: [activation.shot()] },
      resolution: "hitscan",
      creditSource: "player.reference-pistol:primary",
      ammo: {
        resource: bullets,
        magazine: 12,
        costPerShot: 1,
        reserve: 48,
        reloadMs: 500,
        reloadStyle: "magazine",
      },
    },
  },
});
```

| Field | Type | Description |
|-------|------|-------------|
| `damage` | `number` | Base damage payload per resolved shot, or per entity a strike hits. Must be finite and `>= 0.0`. |
| `damageType` | damage-type handle (optional) | The type each hit deals. Omitted, the hit takes the mod's `defaultDamageType`. |
| `range` | `number` | Maximum hitscan distance in meters, the second travel cap for a projectile, or the reach of a strike. Must be finite and `> 0.0`. |
| `primary` | `WeaponActivationDescriptor` | Required primary action: trigger, recovery, and a bounded shot/wait program, or a melee weapon's strikes. |
| `secondary` | `WeaponActivationDescriptor` or alt-fire route (optional) | Alternate-fire action. Both actions share weapon tuning, ammo or heat, and recovery. A route from `attackMode.cycle()` or `attackMode.select(mode)` changes the weapon's mode instead; see [Attack modes](#attack-modes). |
| `resolution` | `"hitscan" \| "projectile" \| "melee"` | How the weapon's actions hit. A projectile requires the descriptor-owned `projectile` block below. A melee weapon swings: see [Strikes and melee weapons](#strikes-and-melee-weapons). |
| `projectile` | `ProjectileDescriptor` (conditional) | Required exactly when `resolution` is `"projectile"`; omit it for hitscan and melee. This is descriptor-owned tuning, never an FGD KVP. |
| `knockback` | `{ speed, upwardBias? }` or `{ speed, direction? }` (optional) | Direct-hit push independent of damage. Applies per pellet, projectile entity contact or entity a strike hits. See [Hit and blast knockback](#hit-and-blast-knockback). Composes with `splash.knockback` when both are authored. |
| `splash` | `{ radius, minFraction?, selfDamage?, knockback? }` (optional) | Radial damage at a projectile's impact point. It is currently valid only with `resolution: "projectile"`; hitscan and melee weapons must omit it. |
| `creditSource` | `string` (optional) | Combat attribution source id for damage caused by this weapon. Must be non-empty ASCII, at most 64 bytes, and use only `A-Z`, `a-z`, `0-9`, `_`, `.`, `:`, or `-`. If omitted, the engine uses the resolved canonical weapon name; if no canonical name is available, it uses a stable engine fallback. |
| `ammo` | `{ resource, magazine?, costPerShot?, reserve?, reloadMs?, reloadStyle? }` (optional) | What each shot spends: a [resource](#resources) the player carries, through a magazine or directly. See [Ammo and heat](#ammo-and-heat). |
| `heat` | `{ perShot, overheatAt, coolPerSecond, coolDelayMs?, overheatBehavior? }` (optional) | How each shot heats the weapon. A weapon has `ammo` or `heat`, never both. Omit both for unlimited fire. See [Ammo and heat](#ammo-and-heat). |
| `lowerMs` | `number` (optional) | Whole milliseconds this weapon takes to leave the hand in a switch, `0..=60000`. Default `150`; `0` swaps at once. A larger value fails load. A baseline: the wielder's [`weaponSpeed.switch`](#componentsweaponspeed) divides it. See [Switching time](#switching-time). |
| `raiseMs` | `number` (optional) | Whole milliseconds this weapon takes to come up before it can fire. Default `200`; `0` is ready on the next tick. Same range and divisor as `lowerMs`. |
| `modes`, `defaultMode`, `modeSwitchMs` | attack modes (optional) | The configurations the player switches this weapon between. See [Attack modes](#attack-modes). |
| `viewmodel` | `string` (optional) | Content-relative path of the model this weapon shows in first person. A skinned one plays the weapon's `clips.view`, and holds its rest pose where no clip plays. |
| `clips` | `{ view?, body? }` (optional) | The animation clips this weapon plays by what it is doing. See [Weapon clips](#weapon-clips). |
| `muzzleOffset` | `[number, number, number]` (optional) | Where projectiles start, in metres from the viewmodel's origin; omitted, they start at the eye. Nothing reads it from the model or its clips: see [Viewmodel muzzle offset](weapon-mounts.md#viewmodel-muzzle-offset). |
| `viewmodelMotion` | `ViewmodelMotionDescriptor` (optional) | How the first-person weapon moves. See [First-person weapon motion](#first-person-weapon-motion). |
| `quickMelee` | melee weapon entity or `false` (optional) | What quick melee swings while this weapon is in hand. Omitted, the player's own. See [Quick melee](#quick-melee). |
| `impact` | `{ particles }` (optional) | What this weapon's hits add to, or throw instead of, their target's own effect: `{ add: effect }` or `{ replace: effect }`. See [Particles](particles.md#weapons). |
| `glow` | `WeaponGlow` (optional) | What the weapon's glowing materials do, in the hand and on a character. It can follow heat, a held charge or ammo. See [Model glow](#model-glow). |

### Weapon activations

Import `activation` from `"postretro"` in TypeScript. In Luau, use
`local Postretro = require("postretro")` and `Postretro.activation`; the bare
`activation` global is also available. The namespace builds plain data during
setup. The engine binds numeric expressions when installing the descriptor,
then executes without a live script callback.

An action has `{ trigger, recoveryMs, steps, charge?, sounds?, emits? }`:

| Field | Type | Description |
|-------|------|-------------|
| `trigger` | `"press" \| "hold"` | `press` starts once per fresh press. `hold` repeats after execution and recovery finish while held. A charged action requires `press`. |
| `recoveryMs` | `number` | Shared start-gate recovery after each accepted shot or strike, in finite milliseconds `[0, 60000]`. Zero is allowed. Remaining recovery survives completion or cancellation. |
| `steps` | `ActivationStepDescriptor[]` or `Strike[]` | At most 64 steps and 16 shots. First and last must be shots, with at least one positive wait between shots. On a melee weapon, 1 to 16 [strikes](#strikes-and-melee-weapons) instead. |
| `charge` | `{ minMs, fullMs, interruptedBy?, view?, body? }` (optional) | Finite milliseconds: `0 <= minMs <= fullMs`, `0 < fullMs <= 60000`. Press starts charge; release before `minMs` cancels without spending. Other releases execute using frozen charge. Holding at full charge does not fire. `interruptedBy` is described below; with `interruptedBy.vault: false`, a release during a climb counts as made when the climb ends, so its charge is measured to that moment and a quick tap mid-climb can pass `minMs`. `view` and `body` name its [wind-up clips](#a-wind-up-for-a-charge). |
| `sounds` | `{ fire?, impact? }` (optional) | Each authored field overrides the weapon's sound default for that action. A delayed impact uses its originating action's sound. |
| `emits` | `{ activate?, impact? }` (optional) | Adds named reaction dispatch alongside each built-in event. Aliases must be non-empty, at most 256 UTF-8 bytes, and differ from `activate` or `impact` respectively. |

Descriptor sound keys, including weapon defaults/action overrides and AI attack sounds, are limited to 256 UTF-8 bytes so reliable observer cues preserve every valid authored key.

`activation.shot({ scale? })` emits `{ kind: "shot", scale? }`.
`activation.wait(ms)` emits `{ kind: "wait", durationMs: ms }`. Waits must be
finite, positive, and at most 60000 ms. Each rounds up to whole fixed ticks,
with a minimum of one tick; total quantized waits cannot exceed 60 seconds.
There is no burst mode or repetition opcode. Assemble ordinary shot/wait steps
with author-time language composition.

```typescript
// reference_rifle: automatic primary and one three-shot secondary execution.
primary: { trigger: "hold", recoveryMs: 110, steps: [activation.shot()] },
secondary: {
  trigger: "press",
  recoveryMs: 300,
  steps: [
    activation.shot(), activation.wait(80),
    activation.shot(), activation.wait(80),
    activation.shot(),
  ],
},

// reference_plasma_bolt: base damage 10, and `costPerShot: 5` straight from a resource.
secondary: {
  trigger: "press",
  recoveryMs: 400,
  charge: { minMs: 200, fullMs: 1000 },
  steps: [activation.shot({ scale: {
    damage: activation.charge.times(9).plus(1),
    resourceCost: activation.charge.times(9).plus(1),
    projectileSize: activation.charge.plus(1),
  } })],
},
```

Luau fluent methods use `:`:

```lua
local Postretro = require("postretro")
local activation = Postretro.activation
local secondary = {
  trigger = "press",
  recoveryMs = 400,
  charge = { minMs = 200, fullMs = 1000 },
  steps = { activation.shot({ scale = {
    damage = activation.charge:times(9):plus(1),
    resourceCost = activation.charge:times(9):plus(1),
    projectileSize = activation.charge:plus(1),
  } }) },
}
```

The only numeric input in this scope is `charge`, exposed by
`activation.charge` as a `NumberRef`. It is elapsed start-to-release time divided
by `fullMs`, clamped to `[0, 1]`; an uncharged action reads 1. Scale expressions
cannot read or write the state store, use randomness, or retain callbacks. Use
`activation.shot()` to lower fluent refs into raw IR: putting a `NumberRef`
directly into a hand-built raw `{ kind: "shot" }` record does not serialize it.
Numeric `runtime.*` expressions and finite literals are also accepted by the
builder; Rust checks their result type and input scope when content installs.

| Scale field | Finite domain | Effect |
|-------------|---------------|--------|
| `damage` | `[0, 64]` | Multiplies direct or splash damage once. |
| `range` | `(0, 64]` | Multiplies hitscan distance or projectile travel cap. |
| `projectileSpeed` | `(0, 64]` | Multiplies travel speed. |
| `projectileRadius` | `(0, 64]` | Multiplies swept collision radius. |
| `projectileSize` | `(0, 64]` | Multiplies visual size independently of collision and splash radius. |
| `knockbackSpeed` | `[0, 64]` | Multiplies direct and splash knockback speed. |
| `resourceCost` | `(0, 64]` | Multiplies the ammo or heat cost per shot. A scaled ammo cost rounds up to a whole number; heat keeps its fraction. |

Omitted scales use 1. Damage, resource cost, and visual size are independent.
The full plasma example reaches 100 damage, a cost of 50, and twice the visual
size; the 10× multiplier is authored content, not an engine charge rule.
Changing only damage to `activation.charge.times(2).plus(1)` yields 3× damage,
or `activation.charge.times(5).plus(1)` yields 6×, with the other scales unchanged.

Malformed structure, non-finite numbers, invalid literal scales, unknown keys,
and expressions outside the charge scope reject content at installation. The
engine validates evaluated scales and final scaled values before spending;
invalid values, overflow, or invalid integer ammo conversion cancel execution
and warn once per descriptor/field. Resources are spent per accepted shot,
never for waits or cancelled charge.

#### A wind-up for a charge

A charging weapon shows its `idle`. Give the `charge` clips of its own to show
the wait instead: a hammer drawn back, a coil spinning up.

```typescript
const smash = defineStrike({ arc: 70, swingMs: 500, view: { clip: "smash" }, body: { state: "hammer_smash" } });

primary: {
  trigger: "press",
  recoveryMs: 900,
  charge: {
    minMs: 200,
    fullMs: 1000,
    view: { clip: "windup" },         // a clip in the weapon's own viewmodel
    body: { state: "hammer_windup" }, // a state in the player's `mesh.animations`
  },
  steps: [smash],
},
```

```lua
charge = {
  minMs = 200,
  fullMs = 1000,
  view = { clip = "windup" },
  body = { state = "hammer_windup" },
},
```

- The clip stretches to `fullMs`, so it ends as the charge fills. It then holds
  its last frame for as long as the button is down.
- On release the strike's clip fades in, or a gun's `fire`. Draw its first frame
  close to the wind-up's last. A charge that ends without firing fades back to
  `idle`.
- `view` and `body` are the [entries `clips` takes](#weapon-clips), events and
  all. An event near the end can sound the full charge.
- Any charged action takes them: on a gun or a melee weapon, `primary` or
  `secondary`, the weapon's own or a mode's. Other players see `body`.
- `view` on a weapon's own action needs the weapon to have a `viewmodel`. On a
  mode's it does not, since weapons share modes; one without a `viewmodel` ignores it.

#### What interrupts a charge

`charge.interruptedBy` is an optional map from an interrupt source to whether
that source cancels the charge while it is still charging. Every key is
optional and defaults to `true`. Once the charged shot fires, the source's
normal rules apply again.

| Key | Default | `false` means |
|-----|---------|---------------|
| `vault` | `true` | A climb with `movement.vault.allowFire` off does not cancel the charge. It keeps charging through the climb. Releasing the trigger during the climb fires the charged shot on the first tick after it ends, unless the trigger is pressed again first, in which case it keeps charging until the next release. |
| `quickMelee` | `true` | A press of `quick_melee` does nothing while the weapon charges. The charge goes on, and the press is spent. Left at `true`, the press cancels the charge without firing it and swings. See [Quick melee](#quick-melee). |

A release held over a climb counts as made on the first tick after the climb,
not when the trigger came up. Its charge is measured from the press to that
tick, capped at `fullMs`:

- Every release during the climb gains the rest of the climb as charge.
- A tap during the climb that would fall short of `minMs` on its own still
  fires a charged shot once the climb has run long enough to carry the charge
  past `minMs`. Only a charge that is still under `minMs` when the climb ends
  cancels.

```typescript
secondary: {
  trigger: "press",
  recoveryMs: 400,
  charge: { minMs: 200, fullMs: 1000, interruptedBy: { vault: false } },
  steps: [activation.shot()],
},
```

The map is closed: an unknown key, a non-boolean value, or an `interruptedBy`
that is not an object rejects content, and the error names the field. `vault`
and `quickMelee` are the sources today; more (taking damage, NPC interactions)
will join this map. Death, switching, dropping, a reload press and input suspension still
cancel any charge.

One execution owns the weapon. Secondary wins simultaneous fresh starts;
neither action interrupts an execution. A blocked press is consumed, while a
hold action can start when idle. A normal sequence continues after release.
Reload press, switching, dropping, death, input suspension, disconnect, level
change, and descriptor replacement cancel charge and remaining steps without
refunding previous shots or clearing recovery already owed.

### Attack modes

An **attack mode** is one configuration a weapon offers: semi, burst and auto
on a rifle, shock and corrosive on an elemental gun, or a high and a low
[stance](#stances-for-a-melee-weapon) on a sword. You declare a mode
once with `defineAttackMode`, list it on every weapon that offers it, and the
player switches the weapon in hand between its modes. The engine names no
modes; every mode is your data.

```typescript
// scripts/modes.ts — each mode is named by its binding when scripts build
import { activation, defineAttackMode } from "postretro";
import { shock } from "./damage-types";

const shot = activation.shot();
const pause = activation.wait; // not `wait`: that name is an SDK global

export const semi = defineAttackMode({ label: "SEMI" }); // the weapon's own actions
export const burst = defineAttackMode({
  label: "BURST",
  primary: { trigger: "press", recoveryMs: 300, steps: [shot, pause(80), shot, pause(80), shot] },
});
export const shockMode = defineAttackMode({ label: "SHOCK", damageType: shock });
export const longShot = defineAttackMode({ label: "LONG", rangeScale: 1.6 });
```

Luau passes each name first:
`Postretro.defineAttackMode("burst", { label = "BURST", primary = { … } })`.

- **Names.** In TypeScript the binding names the mode, and the argument must
  be an object literal (see [Names from `const` bindings](#mod-entry-point)).
  Otherwise, and always in Luau, pass the name first:
  `defineAttackMode("burst", { … })`. A name is 1–64 bytes of ASCII letters,
  digits, `_`, `.`, `:` and `-`.
- **One name is one mode, game-wide.** Two declarations of one name are the
  same mode when they declare the same fields, as a re-`require` makes them,
  and fail load when they differ. A rifle's burst and a cannon's
  differently tuned burst need two names.
- **Handles, not strings.** Every reference to a mode takes the handle
  `defineAttackMode` returned: a weapon's `modes` and `defaultMode`,
  `attackMode.select` and an attack's `mode`. A bare string (`"burst"`) fails
  load at its field. `attackMode.is("burst")` throws at the call instead.
- **No registration.** A weapon that lists the handle offers the mode.

Every field is optional. A field the mode leaves out takes the listing
weapon's own value:

| Field | Type | While the mode is applied |
|-------|------|---------------------------|
| `label` | `string` | The HUD label. Defaults to the mode's name. |
| `primary` | `WeaponActivationDescriptor` | Replaces the weapon's primary action. |
| `secondary` | activation or route | Replaces the weapon's whole alt-fire: an activation, or a route from `attackMode.cycle()` or `attackMode.select(mode)` (see [Alt-fire routes](#alt-fire-routes)). |
| `rangeScale` | `number` | Multiplies the weapon's `range`, then each shot's `range` scale multiplies again. Finite and `> 0`. |
| `damageType` | damage-type handle | The type every hit of the mode's shots deals, hitscan, projectile and splash alike, so impact policies keyed on that type follow the mode. The handle must be one `defineMod({ damageTypes })` lists. |
| `projectile` | `ProjectileDescriptor` | Makes every shot of the mode a projectile, shaped as a weapon's `projectile`. It replaces a projectile weapon's own. The weapon must fire one pellet. |
| `splash` | `SplashDescriptor` | Splash for the mode's projectile shots, shaped as a weapon's `splash`. It needs projectile shots: the mode's `projectile`, or a projectile weapon. |
| `clips` | `{ view?: { idle }, body?: { idle } }` | The pose the weapon rests in, in the shapes a weapon's own [`clips`](#weapon-clips) takes. Only `idle` is allowed. An entry left out plays the weapon's own `idle`. `view` does nothing on a weapon with no `viewmodel`. |

A mode that sets `projectile` or `splash` replaces the weapon's splash, so a
mode with its own projectile and no `splash` deals no splash. Like any
projectile, a mode's projectile shots never use the spread cone or grow bloom;
a hitscan mode on the same weapon keeps the bloom its own shots left.

Everything else stays weapon-wide: `damage` (scale it per mode with a shot's
`scale.damage`), pellets, spread, bloom, knockback, placement, reload and the
weapon's `sounds`. A mode's actions take their own `sounds` and `emits`, as
any action does. Every mode spends the weapon's one resource and shares its
one recovery: whichever mode fired last holds the next shot.

#### Offering modes on a weapon

| Weapon field | Type | Description |
|--------------|------|-------------|
| `modes` | `AttackMode[]` (optional) | The modes this weapon offers, in order. At most 10, each listed once. A mode's position, counted from 1, is its index: `select_attack_mode_2` reaches the second. An empty list is a weapon without modes. |
| `defaultMode` | `AttackMode` (optional) | The mode a fresh weapon starts in, a handle `modes` lists. Defaults to the first listed mode. |
| `modeSwitchMs` | `number` (optional) | How long a selection holds the weapon's next start, in whole milliseconds, from 0 to 60000; a fraction or negative fails load. Defaults to 0. |
| `sounds.modeSelect` | `string` (optional) | A sound key played once per selection that changes the mode, for the selecting player only. |

One mode may sit on several weapons, at different indices. Each weapon fires
its own bases under it: a `rangeScale` of 1.6 reaches 1.6 times each weapon's
own `range`.

#### Alt-fire routes

A weapon's or a mode's `secondary` takes a route in place of an activation:

- `attackMode.cycle()` applies the weapon's next listed mode, wrapping.
- `attackMode.select(mode)` applies `mode`, which the weapon must list.
  Pressing it while `mode` is already applied does nothing.

A route changes the mode and fires nothing: it never starts the secondary
action. It acts only on a weapon listing two or more modes. A `cycle()` route
on a weapon listing fewer, or a `select(mode)` route on a weapon whose only
mode is `mode`, installs and does nothing, so one base weapon serves games
with and without modes. Alt-fire is then unbound and unlisted unless another
weapon or mode gives it something to do.

A mode's own `secondary` replaces the weapon's, which makes a toggle:

```typescript
const hip = defineAttackMode({ label: "HIP" });
const scoped = defineAttackMode({ label: "SCOPED", rangeScale: 1.6, secondary: attackMode.select(hip) });

// On the weapon: in `hip`, alt-fire selects `scoped`; in `scoped`, it selects `hip`.
secondary: attackMode.select(scoped),
modes: [hip, scoped],
```

Leave `secondary` out and alt-fire does nothing on the weapon; the mode
commands below still select its modes.

#### Selecting a mode

The player selects with engine commands, which act on the weapon in hand:

| Command | Applies | Relevant when | Engine default |
|---------|---------|---------------|----------------|
| `cycle_attack_mode_next` | The next listed mode, wrapping | Any weapon lists 2 or more modes | `KeyN`; gamepad `right_shoulder` |
| `cycle_attack_mode_previous` | The previous listed mode, wrapping | Any weapon lists 2 or more modes | `KeyM`; no gamepad default |
| `select_attack_mode_1` … `select_attack_mode_10` | The mode at that index | Any weapon lists that many modes or more | Unbound |

The index commands are unbound because every number key and d-pad direction
already has a default; bind the ones your game uses with `configureCommand`
(see [Input commands and the `input` block](#input-commands-and-the-input-block)):

```typescript
// scripts/input.ts
import { configureCommand } from "postretro";
export const modeKey = configureCommand("cycle_attack_mode_next", { keyboardMouse: [{ input: "KeyT" }] }); // gamepad keeps the engine default
export const firstMode = configureCommand("select_attack_mode_1", { keyboardMouse: [{ input: "KeyV" }], gamepad: [{ input: "dpad_left" }] });
// dpad_left already cycles weapons backward; take it off that command.
export const freeDpadLeft = configureCommand("cycle_wieldable_previous", { gamepad: [] });
```

Relevance counts every weapon your mod defines, enemy and other NPC weapons
included, as `reload` counts any magazine weapon. In co-op, a client's
relevance also follows the host's weapon tuning.

How a selection plays out:

- **One press, one selection.** Holding a selector never repeats it. Several
  selector presses on one tick settle on one mode.
- **No-ops are silent.** Selecting the current mode, an index the weapon in
  hand lacks, or anything on a weapon without modes does nothing: no sound,
  no delay, and a trigger pressed on that tick still fires.
- **It applies on the press,** whatever the weapon is doing: charging, firing
  a burst, recovering, reloading, raising, lowering or overheated. Work
  already started finishes in the mode it started in: a burst keeps its
  program, reach and damage type to its last shot, and a projectile in flight
  keeps its mode's projectile and splash. The next start uses the new mode.
  A selection never refunds or clears recovery, and leaves ammo, heat, bloom
  and reload progress as they were.
- **It swallows that tick's fresh trigger press.** A trigger pressed on the
  tick a selection changes the mode fires nothing until it is released and
  pressed again. Alt-fire held after selecting stays idle until released, so
  cycling into a mode whose alt-fire is a `hold` activation does not fire it.
  A trigger already held before the selection keeps firing in the new mode
  when the new mode's action is `hold`, and waits for a fresh press when it
  is `press`.
- **It needs a life state that allows `fire`.** A vault's own fire block does
  not stop it, and neither does a life state that refuses weapon switching.
- **The switch delay.** With `modeSwitchMs` above 0, a selection that changes
  the mode holds every new start, in either lane, until that long after the
  press. The hold runs beside recovery: the later of the two decides. A second
  selection during the hold restarts it from its own press. Dropping the
  weapon clears it.
- **The select sound** (`sounds.modeSelect`) plays once per change, at the
  player, for that player only. Other players hear nothing.

#### Hiding the mode commands when only NPCs use modes

Because relevance counts NPC weapons, a game whose only modal weapons belong
to enemies still shows and binds the mode commands, though no player weapon
has a mode to select. Hide them with `show: false`. List the cycle commands
and one index command for each mode the largest modal NPC weapon lists; here
the enemies' rifle lists two:

```typescript
// scripts/input.ts — only enemy weapons list modes
import { configureCommand } from "postretro";
export const npcOnlyModeCommands = [
  configureCommand("cycle_attack_mode_next", { show: false }),
  configureCommand("cycle_attack_mode_previous", { show: false }),
  configureCommand("select_attack_mode_1", { show: false }),
  configureCommand("select_attack_mode_2", { show: false }),
];

// start-script.ts
import { npcOnlyModeCommands } from "./scripts/input";
export default defineMod({
  /* … */
  input: { commands: [...npcOnlyModeCommands] },
});
```

```lua
local Postretro = require("postretro")
local npcOnlyModeCommands = {
  Postretro.configureCommand("cycle_attack_mode_next", { show = false }),
  Postretro.configureCommand("cycle_attack_mode_previous", { show = false }),
  Postretro.configureCommand("select_attack_mode_1", { show = false }),
  Postretro.configureCommand("select_attack_mode_2", { show = false }),
}

return Postretro.defineMod({
  -- …
  input = { commands = npcOnlyModeCommands },
})
```

A hidden command is unbound and missing from the controls panel; enemies
still fire their modes. If an NPC weapon or one of its modes has an alt-fire
route that can act, `alt_fire` is relevant for the same reason; hide it too
when no player weapon uses alt-fire.

#### Reading the mode

Scripts read the mode but never select it. `attackMode.is(mode)` is a Boolean
condition: true while the player's weapon in hand is in `mode`, and false with
an empty hand or a weapon without modes.

```typescript
import { attackMode, becomes, players } from "postretro";
import { onStateCrossing } from "postretro/ui";
import { burst } from "./scripts/modes";

// On the host, once for each player whose weapon enters `burst`.
export const onBurst = players().on(becomes(attackMode.is(burst)), ["hud.burstFlash"]);

// On this machine, for its own player, at once.
export const burstHint = onStateCrossing(attackMode.is(burst), ["hud.burstHint"]);
```

In a player event (registered in `defineMod({ playerEvents })`) the condition
reads the player being checked, so it fires once for the player whose mode
changed. Switching to a weapon already in `burst` fires it; switching
between two weapons both in `burst` does not. A local crossing reads this
machine's player and sees a selection from the press. A reaction body cannot
read it. A mode no weapon lists does not bind: the condition does not
install, and the log says "cannot bind attackMode.is: no weapon lists attack
mode `burst`". In Luau, write `Postretro.attackMode.is(burst)`.

`player.attackMode` is an opaque number that can differ between sessions and
hosts. Never compare, store or display it: use `attackMode.is(mode)` and the
`player.weapon.mode*` slots below.

For a HUD, three local `player.weapon.*` slots describe the weapon in hand:

| Slot | Type | Value |
|------|------|-------|
| `player.weapon.mode` | `string` | The applied mode's name; empty without one. |
| `player.weapon.modeIndex` | `number` | The applied mode's index, counted from 1; `0` without one. |
| `player.weapon.modeLabel` | `string` | The applied mode's `label`, or its name when it has none; empty without one. |

```typescript
import { getGameState } from "postretro";
import { Text, bindState } from "postretro/ui";

const player = getGameState().player;
export const modeReadout = Text({ content: "", bind: bindState(player.weapon.modeLabel) });
```

They show the player's own selection from the press, and follow the weapon
in hand. A mode icon is your UI content, picked from these slots.

#### NPC attacks

A weapon attack fires one of its weapon's modes:

```typescript
import { defineAttack } from "postretro";
import { squadRifle, rifleBurst, rifleLong } from "./weapons";

const spray = defineAttack({ weapon: squadRifle, mode: rifleBurst, standoffDistance: 6 });
const snipe = defineAttack({ weapon: squadRifle, mode: rifleLong, standoffDistance: 12 });
const shoot = defineAttack({ weapon: squadRifle, standoffDistance: 6 }); // the default mode
```

- `mode` must be a mode the weapon lists. Without `mode`, the attack fires
  the weapon's default mode.
- An NPC keeps no selection: each start fires its attack's mode. It plays no
  select sound and waits no `modeSwitchMs`.
- The mode's `rangeScale` sets how far the attack reaches and how far its
  shots fly, and its damage type and projectile apply to every shot.
- NPCs fire only primary, so a mode's `secondary` never fires for one.
- Attacks on one weapon share its one resource and recovery, whatever their
  modes. An attack waits for another attack's burst on the same weapon to end.
- The attack's mode must fire projectiles, on a projectile weapon or a mode
  with its own `projectile`, or swing strikes on a melee weapon. An attack with
  a melee weapon swings the first strike of the mode's primary action.
- One modal weapon is one weapon: one `mesh.mounts` entry covers all its
  modes (see `docs/weapon-mounts.md`).

A projectile trap whose weapon lists modes fires the weapon's default mode.

#### Where the mode lives

The applied mode belongs to the weapon itself, not to the player or the slot.
Two copies of one gun select separately. Holstering, dropping, another
player's pickup and death keep the mode; a freshly spawned weapon starts in
its default mode.

The carried loadout keeps each weapon's mode by name, so it rides wherever
the loadout does: level transitions, checkpoints, disconnect and rejoin, and
character saves. Where a carried name arrives that the weapon no longer
lists, because you renamed or removed the mode, the weapon starts in its
default mode and the log warns once: "[Weapon] `selector_rifle` does not list
carried attack mode `bolt`; falling back to the default mode". A hot reload
keeps a mode the weapon still lists and falls back the same way for one it
dropped. A hot reload or a restore cancels a burst, swing or charge in
progress; it never resumes.

In co-op the selecting player's machine applies a selection at once and the
host follows it; nothing extra to author.

#### Recipe: a selector rifle

Four modes cycled on alt-fire: single shots, a three-round burst, full auto
and a slow explosive bolt. Each selection holds the next shot a quarter
second and clicks.

```typescript
// scripts/selector-rifle.ts
import { activation, attackMode, defineAttackMode, defineEntity, defineResource } from "postretro";

const shot = activation.shot();
const pause = activation.wait;
// Also list it in defineMod({ resources: [bulletsRifle] }).
export const bulletsRifle = defineResource({ max: 300 });

export const semi = defineAttackMode({ label: "SEMI" });
export const burst = defineAttackMode({
  label: "BURST",
  primary: { trigger: "press", recoveryMs: 300, steps: [shot, pause(80), shot, pause(80), shot] },
});
export const auto = defineAttackMode({
  label: "AUTO",
  primary: { trigger: "hold", recoveryMs: 110, steps: [shot] },
});
export const bolt = defineAttackMode({
  label: "BOLT",
  projectile: {
    speed: 30, radius: 0.2, lifetimeMs: 3000,
    visual: { body: { kind: "sprite", sprite: "plasma_bolt", size: 0.35, emissive: 3 } },
  },
  splash: { radius: 4, minFraction: 0.2 },
  primary: { trigger: "press", recoveryMs: 750, steps: [shot] },
});

export const selectorRifle = defineEntity({
  canonicalName: "selector_rifle",
  components: {
    weapon: {
      damage: 12,
      range: 60,
      resolution: "hitscan",
      primary: { trigger: "press", recoveryMs: 120, steps: [shot] }, // semi fires this
      secondary: attackMode.cycle(),
      modes: [semi, burst, auto, bolt],
      defaultMode: semi,
      modeSwitchMs: 250,
      sounds: { fire: "weapons/rifle_fire", modeSelect: "weapons/selector_click" },
      ammo: { resource: bulletsRifle, magazine: 30, reserve: 120 },
    },
  },
});
```

```lua
-- scripts/selector-rifle.luau
local Postretro = require("postretro")
local activation = Postretro.activation
local shot = activation.shot()
local pause = activation.wait

local M = {}

-- Also list it in defineMod({ resources = { M.bulletsRifle } }).
M.bulletsRifle = Postretro.defineResource("bulletsRifle", { max = 300 })
M.semi = Postretro.defineAttackMode("semi", { label = "SEMI" })
M.burst = Postretro.defineAttackMode("burst", {
  label = "BURST",
  primary = { trigger = "press", recoveryMs = 300, steps = { shot, pause(80), shot, pause(80), shot } },
})
M.auto = Postretro.defineAttackMode("auto", {
  label = "AUTO",
  primary = { trigger = "hold", recoveryMs = 110, steps = { shot } },
})
M.bolt = Postretro.defineAttackMode("bolt", {
  label = "BOLT",
  projectile = {
    speed = 30, radius = 0.2, lifetimeMs = 3000,
    visual = { body = { kind = "sprite", sprite = "plasma_bolt", size = 0.35, emissive = 3 } },
  },
  splash = { radius = 4, minFraction = 0.2 },
  primary = { trigger = "press", recoveryMs = 750, steps = { shot } },
})

M.selectorRifle = Postretro.defineEntity({
  canonicalName = "selector_rifle",
  components = {
    weapon = {
      damage = 12,
      range = 60,
      resolution = "hitscan",
      primary = { trigger = "press", recoveryMs = 120, steps = { shot } },
      secondary = Postretro.attackMode.cycle(),
      modes = { M.semi, M.burst, M.auto, M.bolt },
      defaultMode = M.semi,
      modeSwitchMs = 250,
      sounds = { fire = "weapons/rifle_fire", modeSelect = "weapons/selector_click" },
      ammo = { resource = M.bulletsRifle, magazine = 30, reserve = 120 },
    },
  },
})

return M
```

List `selectorRifle` in `defineMod({ entities })` as you would any weapon. `semi` sets
nothing, so it fires the weapon's own primary. `bolt` turns this hitscan
rifle's shots into exploding projectiles; its shots still spend one round
each. Alt-fire steps semi → burst → auto → bolt → semi; by default `KeyN`
and `KeyM` step forward and back too.

#### Attack-mode load errors

Each of these fails load with a message that names the field path, such as:

- More than 10 modes: "`components.weapon.modes` lists at most 10 modes,
  got 11".
- One mode listed twice: "`components.weapon.modes[2]` lists mode `burst`
  twice".
- A string where a handle belongs: "`components.weapon.defaultMode`:
  `"semi"` is a bare string; pass the attack-mode handle `defineAttackMode`
  returned". The same holds in `modes`, `attackMode.select` and an attack's
  `mode`.
- A default or `select` target the weapon does not list:
  "`components.weapon.defaultMode` names `bolt`, which
  `components.weapon.modes` does not list", and "`components.weapon.secondary`
  selects mode `bolt`, which `components.weapon.modes` does not list" (or
  `components.weapon.modes[0].secondary` for a mode's own route).
- A misspelled declaration field: "`components.weapon.modes[0].lable` is not
  an attack-mode field; `defineAttackMode` declares label, primary,
  secondary, rangeScale, damageType, projectile, splash, clips".
- One name declared two ways: "`entities[1].components.weapon.modes[0]`
  (`carbine`) declares attack mode "burst" differently from
  `entities[0].components.weapon.modes[0]` (`rifle`); one name is one mode,
  so every weapon listing it must list the same declaration".
- A bad name: "`components.weapon.modes[0].name` must be a non-empty ASCII
  identifier", "… must be at most 64 bytes, got 65", or "… must match
  [A-Za-z0-9_.:-] and be ASCII".
- "`components.weapon.modes[1].rangeScale` must be a finite value > 0.0,
  got 0".
- "`components.weapon.modes[0].splash` needs projectile shots: set
  `components.weapon.modes[0].projectile` or list the mode on a projectile
  weapon".
- "`components.weapon.modes[3].projectile` needs a weapon firing one pellet;
  `components.weapon.pelletCount` is 8".
- "`components.weapon.modeSwitchMs` must be at most 60000, got 90000".
- An attack mode its weapon does not list:
  "`components.behavior.attacks[0].mode` names attack mode "auto", which
  weapon `rifle` does not list in `components.weapon.modes`".
- An attack's `weapon` given as a name:
  "`components.behavior.attacks[0].weapon`: `"rifle"` is a bare string; pass
  the weapon's `defineEntity` value".
- A mode's `damageType` the mod does not list, named at
  `entities[0].components.weapon.modes[0].damageType`, as for a weapon's own
  `damageType`; an invalid mode `primary`, `secondary`, `projectile` or
  `splash`, named under its mode's path as the weapon's own would be.

`attackMode.is` given anything but a mode handle throws at the call:
"attackMode.is takes an attack-mode handle from defineAttackMode".

### Strikes and melee weapons

A melee weapon swings instead of shooting. Set `resolution: "melee"` and fill
each action's `steps` with **strikes**. A strike is one swing: how wide it is,
how far it reaches, when it hits and what may follow it. You declare one with
`defineStrike`, which returns a handle, as `defineAttack` does.

```typescript
// scripts/blade.ts — each strike is named by its binding when scripts build
import { attackMode, defineAttackMode, defineEntity, defineStrike } from "postretro";

const slash = defineStrike({
  arc: 100,                            // degrees, half to each side
  swingMs: 400,                        // how long the swing lasts
  window: { startMs: 120, endMs: 200 }, // when it hits
  chain: { startMs: 260, endMs: 650 }, // when a press goes on to the next strike
});
const overhead = defineStrike({
  arc: 50,
  reach: 2.6, // farther than the weapon's `range`
  damage: 55, // more than the weapon's `damage`
  swingMs: 600,
  window: { startMs: 250, endMs: 330 },
  knockback: { speed: 9, direction: { forward: 1, up: 0.6 } },
});
const rising = defineStrike({ arc: 60, swingMs: 350, window: { startMs: 90, endMs: 170 } });

// Two stances. The high one sets nothing, so it is the blade's own combo.
export const highStance = defineAttackMode({ label: "High" });
export const lowStance = defineAttackMode({
  label: "Low",
  primary: { trigger: "press", recoveryMs: 500, steps: [rising] },
  clips: { view: { idle: { clip: "low_idle" } } },
});

export const blade = defineEntity({
  canonicalName: "blade",
  components: {
    weapon: {
      resolution: "melee",
      damage: 30,
      range: 2.2, // reach in metres, from the wielder's body
      knockback: { speed: 3 }, // away from the wielder
      primary: { trigger: "press", recoveryMs: 700, steps: [slash, slash, overhead] },
      secondary: attackMode.cycle(), // alt-fire changes stance
      modes: [highStance, lowStance],
      viewmodel: "models/blade/view.gltf",
      clips: { view: { idle: { clip: "high_idle" } } },
    },
  },
});
```

Luau passes each name first:

```lua
local slash = Postretro.defineStrike("slash", {
  arc = 100,
  swingMs = 400,
  window = { startMs = 120, endMs = 200 },
  chain = { startMs = 260, endMs = 650 },
})
```

A strike's name is a label for messages. Nothing looks a strike up by it, so
two strikes may share one, and one handle may stand in many places: twice in a
combo, in a mode, in several weapons, in an enemy's attack.

| Field | Accepts | Omitted |
|-------|---------|---------|
| `arc` | degrees above 0, at most 360 | required |
| `reach` | metres above 0 | the weapon's `range`, times the mode's `rangeScale` |
| `damage` | 0 or more | the weapon's `damage` |
| `damageType` | a damage-type handle | the mode's, else the weapon's |
| `swingMs` | whole milliseconds, 0 to 60000 | the end of `window`; with no `window`, the length of its view clip |
| `window` | `{ startMs, endMs }`, inside `swingMs` | the strike hits on the tick it starts |
| `chain` | `{ startMs, endMs }`, starting no sooner than `window` ends | required before another strike |
| `knockback` | a [`knockback`](#hit-and-blast-knockback) block, replacing the weapon's whole | the weapon's |
| `scale` | `{ damage?, reach?, knockbackSpeed?, resourceCost? }`, each a number or an expression over `activation.charge` | 1 each |
| `view` | a [`view` entry](#weapon-clips): `{ clip, crossfadeMs?, events? }` | no first-person clip |
| `body` | a [`body` entry](#weapon-clips): `{ state, events? }` | no third-person clip |

An `arc`, a `reach` and a `damage` are enough to try a weapon out. It hits
before it has any art.

A melee weapon spends its `resource`, plays its `fire` sound and runs its
`activate` reactions once a strike, as a gun does once a shot. A charged action
works too: the strike starts on release, and `scale` lets the charge reach it.
Show the wait with [wind-up clips](#a-wind-up-for-a-charge).
Both actions and every mode of a melee weapon hold strikes. For a gun that can
also hit, give it a [quick melee](#quick-melee).

#### What a swing hits

- **Everyone in reach.** While its window is open, a strike hits each body with
  a part of it within `reach` and inside `arc`. It hits each one once. As for a
  shot, a body is its [`health.hitbox`](#componentshealth) or its model's hit
  zones; one with neither is never hit.
- **Reach is measured from the body.** It runs from the nearest point of the
  wielder's upright line, feet to eye, so height counts: a target on a
  catwalk overhead is out of reach.
- **The arc follows the wielder's facing.** Looking up or down does not tilt it.
- **Walls block it.** Whatever stops a shot stops a swing. A fence lets it
  through and glass does not. Other bodies never block it.
- **Allies are safe** where [friendly fire](#friendly-fire) says a shot would
  spare them.
- **Hit zones count along the aim.** A swing aimed at a head hits the head.

The drawn blade never decides a hit. If the model looks as if it should reach,
raise `reach`.

#### Combos

List several strikes in `steps`, and each press runs one. A press inside the
last strike's `chain` runs the next strike. Any other press starts again from
the first, once `recoveryMs` has passed since the last strike began. With the
blade above, three quick presses slash, slash and bring the blade down.

- Every strike but the last needs a `chain`. The last one's is never read, so a
  strike can end one combo and sit in the middle of another.
- Pressing attack again cannot cut a swing short. The next strike waits for the
  chain to open.
- A press up to 150 ms early is kept, and starts on the first tick it can.
- The other action, a mode change, a switch, a drop, a death, a climb with
  `movement.vault.allowFire` off and a hot reload that changes the strike all end
  the combo. The next press starts at the first strike.
- Pressing reload cuts the swing and ends the combo, even on a weapon with
  nothing to reload. Holding the button does it once.
- With `trigger: "hold"`, holding the button runs the combo over and over, each
  round after its recovery.

#### What times a swing

Give a strike clips with `view` and `body`:

```typescript
const slash = defineStrike({
  arc: 100,
  chain: { startMs: 260, endMs: 650 },
  view: { clip: "slash" },        // a clip in the weapon's own viewmodel
  body: { state: "blade_slash" }, // a state in the player's `mesh.animations`
});
```

Mark the part of the view clip that hits with an event named `hit`, from `time`
to `end`:

```json
{ "name": "slash", "extras": { "events": [{ "name": "hit", "time": 0.12, "end": 0.2 }] } }
```

The clip then times the strike. The swing lasts as long as the clip, and hits
while the clip is inside the span. Leave `swingMs` and `window` out. Edit the
clip and the hit moves with it.

| The strike has | Length of the swing | It hits |
|----------------|---------------------|---------|
| a `view` clip with a `hit` span | the clip's | during the span |
| a `view` clip without one, and numbers | `swingMs`; the clip stretches to fit | during `window` |
| a `view` clip without one, and no numbers | the clip's | on its first tick |
| no `view` clip | `swingMs` | during `window` |

A `hit` with no `end` is a point, and times no player's swing. `chain` is always
your own number. The `body` clip stretches to match the swing.

The host's copy of the clip decides, and it sends the numbers to every client.
An edit to a clip file takes effect at the next level load. To read what each
strike resolved to, print the [`strikes` section](agent-runs.md#strikes) of a
headless run.

A strike with a `view` clip shows it in place of the weapon's kick. One without
kicks the weapon once, by its [`fireKick`](#first-person-weapon-motion).

These never fail load. Each warns once a level, starting `[Strikes]`:

| Warning | What happens |
|---|---|
| `its weapon has no viewmodel with such a clip` | `swingMs` and `window` time the strike. A viewmodel with no skin counts as having no clips. |
| `the clip has no hit span` | The same. With neither number, the strike lasts the clip's length and hits as it starts. |
| `its hit span ends … after the chain opens` | The next strike waits for the span to end. |
| `its hit span ends … after the chain closes` | No strike can follow it. Lengthen `chain`. |

#### Stances for a melee weapon

A stance is an [attack mode](#attack-modes): its own strikes, and a pose of its
own. The blade above has two. `lowStance` replaces the primary action, so its
combo is one rising cut, and its `clips` name the pose the blade rests in.
`highStance` sets nothing, so it is the weapon's own combo and `idle`.

Alt-fire changes stance here through `attackMode.cycle()`, and the mode commands
work as on any weapon. The new pose fades in over its own `crossfadeMs`, after a
swing under way ends. Other players see the `body` pose. A combo never carries
from one stance to the other.

A mode's `rangeScale` and `damageType` change only what a strike leaves to the
weapon. A strike with its own `reach` or `damageType` keeps it.

#### Quick melee

Quick melee swings a second weapon without putting the first one away. Every
player with an `inventory` has one. Its `quickMelee` picks the weapon, so two
characters can hit differently:

```typescript
import { fists } from "postretro";
import { club } from "./club"; // your own melee weapon's `defineEntity` value

inventory: { loadout: [rifle], quickMelee: club }  // your own weapon
inventory: { loadout: [rifle], quickMelee: fists } // the SDK's; the same as leaving it out
inventory: { loadout: [rifle], quickMelee: false } // no quick melee
```

`fists` comes with the SDK: 15 damage at 2 m, one short punch. Every mod has it,
so never list it in `entities`, and never name an entity `fists`. Your own weapon
must be a melee weapon, listed in `entities` like any other. Its `ammo`, if it has
one, may not have a `magazine`.

**A weapon can bring its own.** Set `quickMelee` on a weapon, and it replaces the
player's for as long as that weapon is in hand. It takes the same values. `false`
means the command does nothing with this weapon in hand. Left out, the player's
own swings. A gun, a blade or a pair of gloves may each name one. NPCs never read
it.

**Bind the command.** `quick_melee` has no engine default input. Name one for
each device in your [`input` block](#input-commands-and-the-input-block):

```typescript
// scripts/input.ts
import { configureCommand } from "postretro";
export const quickMelee = configureCommand("quick_melee", {
  label: "Melee", category: "COMBAT",
  keyboardMouse: [{ input: "KeyV" }],
  gamepad: [{ input: "right_shoulder" }],
});
// `right_shoulder` cycles attack modes by default. Take it off that command.
export const freeShoulder = configureCommand("cycle_attack_mode_next", { gamepad: [] });
```

A mod that names a `quickMelee` weapon and no input for a device gets one
warning at load for that device. An empty list says you meant it, and logs
nothing. Either way the controls panel lists the command, so players can bind it.

How it plays:

- It swings the first strike of the weapon's primary action, in its default mode.
  A press inside the strike's `chain` goes on to the next.
- It works with any weapon in hand, or none.
- A weapon whose primary action has a `charge` winds up while the key is held, and
  swings on release.
- It cancels a charge without firing it, unless the action sets
  [`interruptedBy.quickMelee`](#what-interrupts-a-charge) to `false`.
- It ends a reload, which loses its progress. A shell reload keeps the shells
  already in. A reload that blocks a switch also blocks quick melee.
- A burst, a swing or a weapon coming up finishes first. The press is spent, unless
  it comes within 150 ms of the end.
- It is refused wherever firing is: a life state without `fire`, a climb with
  `movement.vault.allowFire` off, and a weapon going down.
- Its weapon takes no slot. No number key, cycle, drop or pickup reaches it.
- It keeps its own recovery and heat while the player carries whatever names it.
  Two weapons that name the same one share it. A swing with `ammo` spends the
  carried resource directly.

**What the player sees** depends on the quick weapon's `viewmodel`:

| Its `viewmodel` is | On screen |
|---|---|
| another model than the weapon in hand's | It is drawn beside the weapon in hand, in its own `placement`. The weapon in hand dips out of the way and comes back. |
| the same model as the weapon in hand's | Its clips play on the weapon in hand, which stays up. |
| left out | No clip. The weapon in hand shows the blow by its [`viewmodelMotion`](#first-person-weapon-motion): the pose its `quickMelee` group sets, or else one `fireKick`. |

`viewmodelMotion` has neither until you set one, and the SDK's `fists` have no
model, clip or sound. So a mod that only binds the command lands a blow that nobody
sees. Set a pose or a kick, or give the player a quick weapon of your own.

Four recipes to copy:

**A fist from off screen, while the gun dips.** Give the fist its own viewmodel.
The dip needs nothing from you.

```typescript
// scripts/fist.ts
import { defineEntity, defineStrike } from "postretro";
const hook = defineStrike({ arc: 80, view: { clip: "hook" }, body: { state: "punch" } });
export const fist = defineEntity({
  canonicalName: "fist",
  components: {
    weapon: {
      resolution: "melee",
      damage: 15,
      range: 1.8,
      viewmodel: "models/fist/view.gltf",
      primary: { trigger: "press", recoveryMs: 500, steps: [hook] },
    },
  },
});
// On the player: inventory: { loadout: [rifle], quickMelee: fist }
```

Start and end the clip with the whole arm out of view. The model appears on the
clip's first frame and is gone after its last, so anything in view then pops. Test
it on the widest screen and field of view you support.

**A rifle butt.** Make the butt a melee weapon with its own damage and timing. Give
it the rifle's viewmodel, and a strike that plays a clip inside it. Then name it on
the rifle:

```typescript
// scripts/butt_rifle.ts
import { activation, defineEntity, defineStrike } from "postretro";
const butt = defineStrike({ arc: 60, view: { clip: "butt" }, body: { state: "rifle_butt" } });
export const rifleButt = defineEntity({
  canonicalName: "rifleButt",
  components: {
    weapon: {
      resolution: "melee",
      damage: 25,
      range: 1.6,
      viewmodel: "models/rifle/view.gltf", // the rifle's own
      primary: { trigger: "press", recoveryMs: 600, steps: [butt] },
    },
  },
});
export const buttRifle = defineEntity({
  canonicalName: "buttRifle",
  components: {
    weapon: {
      resolution: "hitscan",
      damage: 12,
      range: 64,
      viewmodel: "models/rifle/view.gltf",
      primary: { trigger: "hold", recoveryMs: 110, steps: [activation.shot()] },
      quickMelee: rifleButt, // list both weapons in `entities`
    },
  },
});
```

```lua
local butt = Postretro.defineStrike("butt", { arc = 60, view = { clip = "butt" }, body = { state = "rifle_butt" } })
local rifleButt = Postretro.defineEntity({
  canonicalName = "rifleButt",
  components = {
    weapon = {
      resolution = "melee",
      damage = 25,
      range = 1.6,
      viewmodel = "models/rifle/view.gltf", -- the rifle's own
      primary = { trigger = "press", recoveryMs = 600, steps = { butt } },
    },
  },
})
-- On the rifle's weapon block: quickMelee = rifleButt
```

**An off-hand knife, with the gun kept up.** Give the knife a viewmodel that comes
in from the free side, and tell the pistol to stay:

```typescript
// scripts/knife_pistol.ts
import { activation, defineEntity, defineStrike, defineViewmodelMotion } from "postretro";
const stab = defineStrike({ arc: 45, view: { clip: "stab" } });
export const offhandKnife = defineEntity({
  canonicalName: "offhandKnife",
  components: {
    weapon: {
      resolution: "melee",
      damage: 30,
      range: 1.6,
      viewmodel: "models/knife/offhand.gltf",
      primary: { trigger: "press", recoveryMs: 450, steps: [stab] },
    },
  },
});
export const pistol = defineEntity({
  canonicalName: "pistol",
  components: {
    weapon: {
      resolution: "hitscan",
      damage: 14,
      range: 48,
      viewmodel: "models/pistol/view.gltf",
      primary: { trigger: "press", recoveryMs: 160, steps: [activation.shot()] },
      quickMelee: offhandKnife,
      viewmodelMotion: defineViewmodelMotion({ quickMelee: false }), // no dip
    },
  },
});
```

**A butt with no clip.** Leave the `view` off the butt's strike, or the whole
`viewmodel` off the butt. Then the gun swings into the pose you give it, and back:

```typescript
// On the rifle's weapon block:
quickMelee: rifleButt,
viewmodelMotion: defineViewmodelMotion({
  quickMelee: {
    positionFromCenter: { right: -0.15, up: 0.05, forward: 0.3 },
    rotation: { yaw: 60, roll: -35 },
    easeIn: 0.25, // there in the first quarter of the swing
  },
}),
```

**Hands.** The player's [first-person arms](#first-person-arms) follow the grips of
each weapon drawn. A quick weapon with a grip of its own draws a second pair beside
the pair on the gun. For one arm, model it into the quick weapon and give that no
grip.

**Make it your own.** These combine freely:

- The quick weapon's strike sets the reach, arc, damage, knockback and timing. Its
  `chain` makes a quick combo.
- A `charge` on its primary action, with a [wind-up](#a-wind-up-for-a-charge),
  makes a blow the player holds back.
- [`viewmodelMotion.quickMelee`](#first-person-weapon-motion) on the weapon in hand
  sets how it makes way: far down, tilted aside, or not at all. For a blow with no
  model or clip to show it, the same pose is the blow.
- `quickMelee` on each weapon makes the same key a butt with one gun, a blade with
  the next, and nothing with a third.

#### Strike load errors

Each of these fails load, naming the entity and the field:

- a string where a strike belongs: "`"slash"` is a bare string; pass the strike
  handle `defineStrike` returned";
- a strike on a weapon that is not melee, or a shot or wait on one that is;
- `pelletCount` above 1, a spread or bloom field, `projectile`, `splash` or
  `muzzleOffset` on a melee weapon, or `projectile` or `splash` on a mode it
  lists;
- a missing `arc`, a value outside the table above, a fraction of a millisecond,
  or a key the table does not list;
- a `window` past `swingMs`, or a `chain` that starts before `window` ends;
- no `chain` on a strike that has another after it;
- a `knockback` with both `direction` and `upwardBias`;
- a `quickMelee`, a player's or a weapon's, that names a weapon which is not melee,
  spends `ammo`, or is not in `entities`;
- an entity of your own named `fists`.

### Switching time

A switch lowers the weapon in hand for its `lowerMs`, swaps, then raises the
new weapon for its `raiseMs`. Neither weapon fires until the raise ends. A
weapon that sets neither takes 150 ms to lower and 200 ms to raise. The same
defaults apply to every wielder, NPCs included; an NPC activity whose clip has a
`swap` event [swaps on that event](#availability-and-explicit-switching)
instead. For an instant switch, set both to `0` on both weapons.

Those numbers are baselines. A wielder's
[`weaponSpeed.switch`](#componentsweaponspeed) divides them, so a stat can speed
up or slow down every switch that player or NPC makes.

Picking a third weapon while one is lowering changes where the switch ends, not
how long the lower takes. In co-op every client uses the host's `lowerMs` and
`raiseMs`, divided by the [switch speed](#componentsweaponspeed) the host last
sent it.

### First-person weapon motion

The first-person weapon moves with what it is doing and with how the player
moves, with no animation to author. Out of the box it lowers and raises on a
switch, lowers while a climb blocks fire, and dips while a
[quick melee](#quick-melee) swings beside it. Everything else is off until you
turn it on. A weapon with [clips](#weapon-clips) of its own plays those for the
actions they cover.

Build a profile with `defineViewmodelMotion`. Set it on a weapon as
`viewmodelMotion`, or for every weapon as `defaultViewmodelMotion` in
`defineMod`:

```typescript
import { activation, defineEntity, defineMod, defineViewmodelMotion } from "postretro";

const rifleMotion = defineViewmodelMotion({
  lowered: { positionFromCenter: { up: -0.45 }, rotation: { pitch: -20 } },
  fireKick: { positionFromCenter: { forward: -0.03 }, rotation: { pitch: 1.5 }, tension: 18 },
  reloadDip: { positionFromCenter: { up: -0.12 }, rotation: { roll: 12 } },
  idleDrift: false,
});

const rifle = defineEntity({
  canonicalName: "rifle",
  components: {
    weapon: {
      damage: 12,
      range: 64,
      resolution: "hitscan",
      primary: { trigger: "hold", recoveryMs: 110, steps: [activation.shot()] },
      lowerMs: 120,
      raiseMs: 160,
      viewmodelMotion: rifleMotion,
    },
  },
});

export default defineMod({
  name: "My Mod",
  id: "my-mod",
  version: "1",
  entities: [rifle],
  defaultViewmodelMotion: defineViewmodelMotion({
    lookLag: { yaw: 1.5, pitch: 1, settleRate: 14 },
    idleDrift: { positionFromCenter: { right: 0.004, up: 0.006 }, frequency: 0.25 },
  }),
});
```

```luau
local rifleMotion = defineViewmodelMotion({
  lowered = { positionFromCenter = { up = -0.45 }, rotation = { pitch = -20 } },
  fireKick = { positionFromCenter = { forward = -0.03 }, rotation = { pitch = 1.5 }, tension = 18 },
  reloadDip = { positionFromCenter = { up = -0.12 }, rotation = { roll = 12 } },
  idleDrift = false,
})
```

This rifle trails the player's look, because it leaves out `lookLag` and takes
the mod's. It does not drift, because `false` turns that group off.

**Each group resolves on its own.** The weapon's group replaces the mod's whole:
its fields do not merge. A group the weapon leaves out comes from
`defaultViewmodelMotion`, and one left out there too comes from the engine.
`false` turns a group off at that level. In Luau a `nil` field is one you left
out, so write `false` to turn a group off.

| Group | What it does | Fields | Engine default |
|---|---|---|---|
| `lowered` | The pose the weapon goes down to in a switch, and in a climb that blocks fire. | pose | `up` -0.5, `pitch` -15 |
| `vault` | When the weapon goes down and comes back during a climb. `false` keeps it up. | `easeIn`, `easeOut` | on; see below |
| `quickMelee` | How this weapon, in hand, makes way for a quick melee drawn beside it, or shows one that nothing else does. `false` keeps it where it is. | pose, `easeIn`, `easeOut` | on: the `lowered` pose |
| `lookLag` | The weapon trails the player's turn, then catches up. | `yaw`, `pitch`, `settleRate` | off |
| `fireKick` | A push on every shot, which springs back. | pose, `tension` | off |
| `landingKick` | A push when the player lands, which springs back. | pose, `tension` | off |
| `reloadDip` | A pose held through a reload, once per shell for a per-shell reload. | pose, `easeIn`, `easeOut` | off |
| `idleDrift` | A slow sway while the weapon is idle. | pose, `frequency` | off |

A pose is how far the weapon moves from its placement at full strength. Its axes
are the screen's: `up` is up on screen however the weapon is tilted. The
rotation turns the weapon about its own origin.

| Field | Units | Accepted values |
|---|---|---|
| `positionFromCenter.right`, `.up`, `.forward` | metres | finite; default 0 |
| `rotation.yaw`, `.pitch`, `.roll` | degrees | finite in [-180, 180]; default 0 |
| `vault.easeIn`, `.easeOut` | share of the climb | finite in [0, 0.5] |
| `quickMelee.easeIn`, `.easeOut` | share of the swing | finite in [0, 0.5]; default 0.3 and 0.4 |
| `reloadDip.easeIn`, `.easeOut` | share of the reload | finite in [0, 1], together at most 1; default 0.2 |
| `lookLag.yaw`, `.pitch` | degrees, the furthest the weapon trails | finite in [0, 90]; default 0 |
| `settleRate`, `tension` | per second; larger settles sooner | finite in [0.1, 240]; required in its group |
| `frequency` | cycles per second | finite in (0, 10]; required in its group |

- **Make `lowered` reach off screen.** The model swaps while the weapon is all
  the way down. If a `lowered` pose leaves the weapon in view, the player sees
  the swap.
- **`lowered: false` removes only the motion.** Fire is still blocked for
  the switch's lower and raise times. For an instant switch, set the durations to 0.
- **Automatic fire does not stack without limit.** Kicks from repeated shots
  add up to at most one and a half times a single one on each axis.
- **Climbs.** The weapon lowers only when `movement.vault.allowFire` is false. A
  share `vault` leaves out is half the player's
  [`viewFeel.pose.vault`](#vault-timed-by-the-climb) share, or half of that
  row's default where the player has none. The weapon takes at least 0.1 s to go
  down and to come back, or half the climb if that is shorter.

- **Quick melee.** The weapon in hand is back up as the swing ends. Set
  `positionFromCenter`, `rotation` or both to choose where it dips; with neither,
  it goes to its `lowered` pose. While a quick melee charges, it stays there. A quick
  weapon with a clip in this weapon's own viewmodel moves it by that clip alone. One
  with no clip and no other model moves it only to a pose set here, and then with no
  `fireKick`. Each way takes at least 0.1 s, or half the swing if that is shorter. The
  group is read from the weapon in hand, not from the one that swings.

**What the player's settings change.** Look lag, both kicks and idle drift
follow the view-feel scale, and reduce motion removes them. The lower and raise,
the quick-melee dip and the reload dip always play in full, because they show when
the weapon cannot fire.

**Co-op.** Motion is presentation: it never moves the aim, the shot or the
third-person weapon. Each machine uses its own content's profiles. A client's
reload dip follows the host's reload, so it starts a moment after the key, as
the reload sound does.

### Weapon clips

A weapon can play animation clips for what it is doing: some on its first-person
model, some on the body that other players see. Its `clips` block names them.

Start from the asset. A viewmodel that plays clips is one skinned glTF with its
clips inside, and a clip marks its moments as
[events](character-animation.md#weapon-viewmodels-and-arms). This reload clip is
1.5 s long. The magazine leaves at 0.3 s and seats at 1.1 s, and the left hand
lets go of the weapon in between:

```json
{ "name": "reload", "extras": { "events": [
  { "name": "mag_out", "time": 0.3 },
  { "name": "release_l", "time": 0.55, "end": 0.9 },
  { "name": "mag_in", "time": 1.1 }
] } }
```

The weapon then names a clip for each action, and says what the marks do:

```typescript
import { activation, defineEntity, defineMod, defineReaction, defineResource } from "postretro";
import { rumble } from "postretro/ui";

const bullets = defineResource();

// Runs on the reloading player's machine alone.
const magSeated = defineReaction("magSeated", rumble(0.3, 60));

const rifle = defineEntity({
  canonicalName: "rifle",
  components: {
    weapon: {
      damage: 12,
      range: 64,
      resolution: "hitscan",
      primary: { trigger: "hold", recoveryMs: 110, steps: [activation.shot()] },
      ammo: { resource: bullets, magazine: 30, reserve: 120, reloadMs: 1500 },
      viewmodel: "models/rifle/view.gltf",
      clips: {
        view: {
          idle: { clip: "idle" },
          fire: { clip: "fire", crossfadeMs: 0 },
          reload: {
            clip: "reload",
            events: {
              mag_out: { sound: "weapons/mag_out" },
              mag_in: { sound: "weapons/mag_in", emits: "magSeated" },
            },
          },
          draw: { clip: "draw" },
        },
        body: {
          idle: { state: "rifle_hold" },
          fire: { state: "rifle_fire" },
          reload: { state: "rifle_reload", events: { swap: { sound: "weapons/mag_in" } } },
        },
      },
    },
  },
});

export default defineMod({
  name: "My Mod",
  id: "my-mod",
  version: "1",
  resources: [bullets],
  entities: [rifle],
  reactions: [magSeated],
});
```

A `body` entry names a state, not a clip. The player's own `mesh.animations`
declares it, beside the locomotion states, so every rifle can share one set:

```typescript
animations: {
  idle: { clip: "idle", loop: true },
  // … the locomotion states
  rifle_hold: { clip: "idle_aiming" },
  rifle_fire: { clip: "firing_rifle", crossfadeMs: 40 },
  rifle_reload: { clip: "reloading" }, // its `swap` event is the magazine going in
},
```

Luau takes the same shape:

```luau
clips = {
  view = {
    reload = {
      clip = "reload",
      events = { mag_in = { sound = "weapons/mag_in", emits = "magSeated" } },
    },
  },
  body = { reload = { state = "rifle_reload" } },
}
```

**The weapon picks the action, and a clip never changes when it may fire.**

| Action | Plays | Length | What a `view` entry replaces |
|---|---|---|---|
| `idle` | whenever nothing else does, and through a charge with no [wind-up](#a-wind-up-for-a-charge) | loops at its own rate | `idleDrift` |
| `fire` | from each shot, `primary`, `secondary` and every mode alike; never from a strike, which [names its own clips](#what-times-a-swing) | its own; the next shot restarts it | nothing: `fireKick` still adds to it |
| `reload` | during a reload, once per shell for a per-shell one | stretched to the reload, or the shell | `reloadDip`, and the reload sounds below |
| `draw` | while the weapon comes up | stretched to its raise | the procedural raise |
| `putAway` | while the weapon goes down | stretched to its lower | the procedural lower |

Every entry is optional. An action with no `view` entry keeps its
[procedural motion](#first-person-weapon-motion), over `idle` if there is one. An
action with no `body` entry shows `idle` too, or else the locomotion alone. The
lower during a climb is always procedural. If a `fire` clip has its own recoil,
turn the kick off with `fireKick: false`. A `reload`, `draw` or `putAway` cuts
`fire`. A [weapon speed](#componentsweaponspeed) that shortens a reload or a
switch speeds its clip up to match.

| Field | Accepts | Omitted |
|---|---|---|
| `view.<action>.clip` | name of a clip in the weapon's own `viewmodel` | required |
| `view.<action>.crossfadeMs` | finite, 0 or more; 0 cuts | 150 |
| `body.<action>.state` | name of a state in the wielder's `mesh.animations` | required |
| `events.<name>.sound` | sound key | no sound; a `body` event requires one |
| `events.<name>.emits` | reaction name; `view` only | no reaction |

**Fades.** An action fades in over its own `crossfadeMs`: the entry's for a
`view` clip, the state's for a `body` one. An action with nothing after it fades
out over the same time. In first person, a weapon that has just come to hand starts
on its pose with no fade, so give `draw` a first frame that is out of view, and
`putAway` a last one. A body fades between two weapons' clips like any others.

**The body.** A clip moves only the joints the character's model tags
`upperBody`, so the legs keep running under it. On a model that tags none it moves
every joint. It plays on players only. An NPC plays the clips its
[behavior](#componentsbehavior) names.

**Events.** An event does nothing until an entry names it. It fires once each
time the clip passes it, and never past the point where the clip was cut short.
A `view` event sounds for the wielder alone, and a `body` event for everyone
else, at the wielder.

Marks that sound replace the weapon's `reloadStart`, `reloadShell` and
`reloadComplete` sounds. They stop for the wielder once `view.reload` gives an
event its clip has a sound that is loaded. Otherwise they play as before, so adding
a clip never silences a reload. All other weapon sounds keep playing, and events add to
them.

**`emits`** runs a named reaction on that player's machine alone, whatever
audience its commands name. Only `playSound`, `spawnParticles`, `rumble`,
`flashScreen`, `vignette` and `screenShake` run, and particles leave from the
player. A `wait` delays what follows it, and a reaction it fires
follows the same rule. Any other step is skipped with a warning, so a clip cannot
change gameplay.

**Load rules.** An unknown key, action or field fails load, naming the weapon and
the path. So does an event with neither `sound` nor `emits`, an `emits` on a
`body` event, and `clips.view` or a `charge.view` of a weapon's own on one with no
`viewmodel`.
A name the assets lack never fails load. It warns once per level, starting
`[Weapon clips]`:

| Warning | What happens |
|---|---|
| `the model has no clip …` | The entry plays nothing. For a `view` entry, the procedural motion and the reload sounds return. |
| `viewmodel … has no skin for a clip to move` | No `view` entry plays. Export the viewmodel skinned, with its clips. |
| `it declares no animation state …` | That `body` entry plays nothing. Declare the state in the player's `mesh.animations`. |
| `clip … has no event …` | That event does nothing; the clip still plays. |

A `body` entry is checked at level load for the weapons in the player's loadout,
and the first time the player wields any other.

**Hot reload.** An edit to `clips` applies at once, to a clip already playing too.
An edit to a charge's or a strike's clips shows from the next charge or swing. An
edited `viewmodel`, or an edited state in `mesh.animations`, waits for the next
level load.

**Co-op.** Each machine plays clips from its own content, at the lengths the host
gives. A client's own `fire`, `draw`, `putAway` and wind-up start at the press.
Its reload clip follows the host's reload, so it starts a moment after the key. A
client hears a teammate's reload only from `body.reload` events, so give one a
sound. The host hears a client's reload from those events too, or from the
weapon's reload sounds when they have none that can play.

### First-person arms

`components.arms` gives a player one pair of arms, whose hands hold whatever
weapon is up:

```typescript
components: {
  arms: {
    model: "models/hero/arms.gltf",
    placement: defineWeaponPlacement({ positionFromCenter: { up: -0.25 } }),
  },
  // movement, mesh, inventory …
}
```

| Field | Accepts | Omitted |
|---|---|---|
| `model` | content-relative path of the arms model | required |
| `placement` | a `defineWeaponPlacement` value, as a weapon takes | the model's origin at the eye |

The weapon leads and the hands follow. Each palm sits on the weapon's matching
grip, `grip_l` or `grip_r`, so a hand rides a grip that a clip moves, and both
follow the weapon through look lag, kicks and the lower. The arms draw only on a
weapon with at least one grip. A weapon with none, such as one with hands modelled
in, shows no arms. A [quick-melee weapon](#quick-melee) drawn beside the weapon in
hand follows the same rule, with a pair of its own. A hand with no grip keeps the
pose of the arms' `hold` clip, and so does every finger.

A `release_l` or `release_r` span in a `view` clip takes that hand off its grip
and has it back by the span's end. It needs no entry in `events`.

An arm never stretches. If a hand stops short of its grip, move the arms toward
the weapon with `placement`, or bring the grip closer. Watch the whole `draw` and
`reload`, where the grip travels furthest.

`arms` belongs on a player, a descriptor with `movement` and no `behavior`;
anywhere else it fails load. The [asset contract](character-animation.md#weapon-viewmodels-and-arms)
lists what each model must carry. What the assets lack warns once per level:

| Warning | What happens |
|---|---|
| `arms model …: it is not loaded` | No arms draw. |
| `arms model …: it has no skinned clip hold` | No arms draw. |
| `arms model …: it lacks poseMask armL …` | That hand stays in `hold` and reaches for nothing. `armR` is the right arm's. |
| `clip … frees a hand by release_l, but the model has no socket grip_l` | The span does nothing. |
| `clip … frees a hand by release_l, but the event has no end` | The hand stays on its grip. |

A weapon with no grip is not a mistake, and never warns.

On hot reload an edited `placement` applies at once, so you can tune it while you
play. An edited `model` waits for the next level load, as does adding or removing
`arms`.

### Ammo and heat

A weapon has one of two blocks, or neither:

- **`ammo`** spends a [resource](#resources) the player carries, such as shells.
- **`heat`** builds up in the weapon with each shot and cools over time.

A weapon with neither fires for free. One with both fails load. A weapon never
holds its own reserve: two guns on one resource drain the same count, and dropping
a gun leaves the player's ammo with the player.

```typescript
const shells = defineResource({ max: 50 });
const plasma = defineResource({ max: 100, refill: { perSecond: 25, delayMs: 600 } });

// A shotgun loads 8 from the shells the player carries.
ammo: { resource: shells, magazine: 8, reserve: 16, reloadMs: 400, reloadStyle: "perShell" },
// A plasma rifle has no magazine: each shot takes 5 straight from the plasma.
ammo: { resource: plasma, costPerShot: 5 },
// A coil rifle overheats instead.
heat: { perShot: 6, overheatAt: 100, coolPerSecond: 40 },
```

```lua
local shells = Postretro.defineResource("shells", { max = 50 })
local plasma = Postretro.defineResource("plasma", { max = 100, refill = { perSecond = 25, delayMs = 600 } })

ammo = { resource = shells, magazine = 8, reserve = 16, reloadMs = 400, reloadStyle = "perShell" },
ammo = { resource = plasma, costPerShot = 5 },
heat = { perShot = 6, overheatAt = 100, coolPerSecond = 40 },
```

**`ammo`**

| Field | Default | Meaning |
|---|---|---|
| `resource` | required | The handle from `defineResource`. Its name as a string fails load. |
| `magazine` | none | How much the weapon holds between reloads. Leave it out and every shot spends the carried count directly: there is no reload, and the reload button does nothing. |
| `costPerShot` | `1` | What one shot spends. |
| `reserve` | `0` | What a player who starts the game with this weapon carries for it: one in their `loadout`, or for quick melee. A weapon found in the level brings its full magazine alone. A resource with a `refill` starts full and ignores this. |
| `reloadMs` | `1000` | Length of a reload, or of one shell with `"perShell"`. Needs a `magazine`. The wielder's [`weaponSpeed.reload`](#componentsweaponspeed) divides it. |
| `reloadStyle` | `"magazine"` | `"magazine"` reloads in one go; `"perShell"` loads one at a time. Needs a `magazine`. |

`magazine`, `costPerShot` and `reloadMs` are whole numbers of at least 1. A pull the
weapon cannot pay for dry-fires.

**`heat`**

| Field | Default | Meaning |
|---|---|---|
| `perShot` | required | Heat each shot adds. Above `0` and no more than `overheatAt`. |
| `overheatAt` | required | The heat that locks the weapon. Above `0`. |
| `coolPerSecond` | required | Heat lost each second. Above `0`. |
| `coolDelayMs` | `0` | Milliseconds after the last shot before cooling starts. |
| `overheatBehavior` | `"lockout"` | What overheating does. `"lockout"` is the only value. |

- The shot that reaches `overheatAt` still fires. It then locks the weapon and fires
  the `overheat` event.
- A locked weapon cools at once, with no delay. The trigger does nothing, and makes
  no sound, until heat is back at `0`.
- A weapon keeps cooling while it is put away. Switching away and back does not
  clear the lockout.

A gun that recharges is a gun without a `magazine` on a resource with a `refill`. See
[A weapon with a battery of its own](items-and-shops.md#a-weapon-with-a-battery-of-its-own).

An enemy whose weapon has no `magazine` carries a count of its own, full when it
spawns. A limit that reads a per-player slot reads that slot's default for an enemy.

### Held ownership and retained state

A picked-up weapon belongs to its player's inventory, including while holstered.
It leaves world interaction and replication: other players cannot hit it, pick it
up, or see its old ground copy. Health and behavior components stay on the item;
pickup does not rebuild the item from its descriptor. Its health, magazine and heat
survive holstering, re-equipping and dropping. Heat keeps cooling while held or
holstered. Ammo outside the magazine is the player's, and stays with them.

Dropping returns that same item to world participation at its drop pose. Its
current state reaches peers again. A `health`-bearing weapon therefore keeps its
previous damage; dropping it is not a heal. Ordinary scripted damage or despawn
still applies to explicitly addressed held items. Use tags deliberately if a
script should reach inventory items rather than world targets.

A dropped item lands on the floor about a metre in front of the player, never
past a wall, a closed door or a
[`blocking_volume`](level_design.md#invisible-walls-blocking-volumes) that stops
players. With no clear spot there it stays in hand.

### Dropped weapons

A weapon that a player drops, or gives up in a trade, lies where it landed until
somebody takes it. It belongs to no item point and has no price. By default every
player sees it, and it never despawns. `droppedWieldables` in `defineMod` sets the
rule for the whole game:

```typescript
defineMod({ /* … */ droppedWieldables: { max: 32, despawnMs: 60000 } });
```

```lua
Postretro.defineMod({ --[[ … ]] droppedWieldables = { max = 32, despawnMs = 60000 } })
```

| Field | Default | Meaning |
|---|---|---|
| `max` | `64` | The most dropped weapons a level keeps, a whole number from 1 to 1024. One more removes the one dropped longest ago. Weapons still at their item point do not count. |
| `visibleTo` | `"everyone"` | Who sees the weapon, is prompted for it and can take it: `"everyone"`, or `"dropper"` for the player who dropped it alone. |
| `despawnMs` | `0` | Milliseconds until the weapon is removed. `0` is never. Dropping it again starts over. |
| `keep` | `"level"` | How long a save remembers the weapon: `"never"`, `"level"` until the level starts over, or `"run"` for the whole run. |

`dropped` in a weapon's `touchable` block changes the rule for that weapon. It
takes every field but `max`, and a field it leaves out keeps the game's rule:

```typescript
// The one weapon that never despawns.
touchable: { mode: "press", radius: 2, dropped: { despawnMs: 0 } },
```

```lua
touchable = { mode = "press", radius = 2, dropped = { despawnMs = 0 } },
```

- **`visibleTo: "dropper"`** hides the weapon from every other player in co-op,
  the host included. It never stands in the way of an item beside it. It waits for
  a player who leaves and comes back with the same character. To the host, a player
  without a character who comes back is somebody new: their weapon is removed once
  the 30 seconds that their place is kept run out.
- **`keep`** says which ways back into the level find the weapon where it lay, with
  its magazine and its mode. With `"level"` Continue does. With `"run"`,
  `restartLevel` and a return to the level do too. With `"never"` none does. Its
  `despawnMs` starts over each time. A weapon somebody picked up is not on the floor
  to be found. Under `visibleTo: "dropper"`, one dropped by a player without a
  character is never saved. It waits only as long as their place in the session is
  kept. When Continue happens in a later version of your mod, a weapon the mod no
  longer has is gone, and so are the ones dropped longest ago over a lower `max`. See
  [What a save remembers of items](#what-a-save-remembers-of-items).
- **A weapon keeps the rule it was dropped under** when a hot reload changes the
  rule. A changed `max` applies at once.
- **An `auto` weapon** that lands under a player is not picked up again until they
  step off it.
- **An enemy** that a player picked up and put down is no dropped weapon. None of
  these fields applies to it, and it does not count towards `max`.

A wrong value or an unknown field fails load and names the field, such as
`droppedWieldables.max` or `components.touchable.dropped.keep`.

### Projectile weapons

Projectile tuning belongs entirely to the weapon descriptor. Do not add map
KVPs for speed, radius, lifetime, body, or trail. A projectile advances in a
straight line, resolves damage only when it later contacts something, and ends
at whichever arrives first: `range` distance or `lifetimeMs` time. Projectile
weapons require `pelletCount: 1`; multi-pellet resolution remains a hitscan
feature.

```typescript
weapon: {
  damage: 36,
  range: 128,
  primary: { trigger: "press", recoveryMs: 750, steps: [activation.shot()] },
  resolution: "projectile",
  projectile: {
    speed: 40,          // metres/sec; finite and > 0
    radius: 0.25,       // swept-sphere radius in metres; finite and >= 0
    lifetimeMs: 4000,   // finite and > 0
    visual: {
      body: {
        kind: "sprite",
        // Draws textures/plasma_bolt/plasma_bolt_00.png, _01.png, and so on.
        sprite: "plasma_bolt",
        size: 0.35,
        emissive: 3.0,
        frameDurationMs: 60,
      },
      light: {
        color: [0.2, 0.7, 1.0],
        intensity: 2.5,
        falloffRange: 6,
      },
      impactLight: {
        color: [0.55, 0.85, 1.0],
        intensity: 4.0,
        radius: 5,
        fadeMs: 180,
      },
      trail: boltTrail,  // from defineParticles, listed in defineMod's `particles`
    },
  },
  splash: {
    radius: 6,          // metres; finite and > 0
    minFraction: 0.2,   // edge damage fraction; default 0, range 0..=1
    selfDamage: true,   // owner is eligible for the blast; default true
  },
}
```

### Projectile splash damage

`splash` is a peer of `projectile`, not projectile travel tuning. The current
engine applies it only when a projectile contacts world geometry (a surface that
stops shots, in the level or on a mover such as a door where it stands) or a
damageable entity. A hitscan descriptor containing `splash` is rejected at
load; omit the block to keep ordinary no-splash hitscan behavior.

The projectile contact point is the blast center. Every live damageable volume
intersecting `radius` is considered once. Damage uses the weapon's effective
`damage` at the center and falls off linearly to
`damage * minFraction` at the radius edge, measured to the nearest point on each
target's damageable volume. World geometry blocks the blast, movers included
where they stand; other entities do not. A rocket an opaque or glass door closes
on detonates at once, and its blast reaches only the side it came from. A
projectile and its blast pass a fence and stop at glass, in the level and on a
mover alike, unless the texture's `shots` rule says otherwise (see
[Fences, Grates and Glass](level_design.md#fences-grates-and-glass)).

| Splash field | Type | Default | Validation and behavior |
|--------------|------|---------|-------------------------|
| `radius` | `number` | required | Blast radius in metres. Must be finite and `> 0.0`. |
| `minFraction` | `number` | `0` | Fraction of base damage at the radius edge. Must be finite and in `0..=1`. |
| `selfDamage` | `boolean` | `true` | When true, the firing pawn can take the same falloff-scaled blast damage. When false, only that owner's damage is suppressed; blast push remains independent. |

A splash projectile does not also apply its ordinary single-target impact
damage: the struck entity receives splash once, which prevents double-counting.
A projectile without `splash` keeps direct-impact behavior. Splash damage is
host-authoritative in connected play; Health changes replicate normally, while
the firing client keeps its predicted burst and every other player sees one
impact burst at the blast point.

`visual.body` is a required discriminated union. Use either a sprite body,
`{ kind: "sprite", sprite: "projectiles/plasma_blue_orb" }`, or a rigid
glTF body, `{ kind: "model", model: "models/rocket.gltf" }`. A sprite is
[named by its folder](#sprite-folders) under `textures/`; model paths are
relative to the mod content root. Both must be non-empty portable
forward-slash paths with no parent traversal. Sprite bodies additionally accept `size`, `opacity`,
`rotation`, and `tint`; all have sensible defaults. A model body accepts a
[`glow`](#model-glow).

Sprite bodies also accept these presentation-only controls:

| Field | Type | Description |
|-------|------|-------------|
| `emissive` | `number` (optional) | Additive HDR self-light strength. It defaults to `0`, preserving the ordinary scene-lit billboard. Values around `2`–`4` make a full-bright bolt and can bloom; use a finite value `>= 0`. It affects only sprite bodies. |
| `frameDurationMs` | `number` (optional) | Per-frame hold time for a numbered collection. Omit it to keep frame zero static, even when the collection contains several images. Use a finite value `> 0`. |

A folder with one frame is a still. The frames of a longer one loop at
`frameDurationMs` while the projectile travels; without `frameDurationMs` the
body deliberately stays on the first.

`visual.light` is an optional dynamic point light that follows the projectile.
It is cosmetic, casts no entity shadows, and never changes collision or damage.

| Field | Type | Description |
|-------|------|-------------|
| `color` | `[number, number, number]` | Three finite linear-RGB multipliers. |
| `intensity` | `number` | Finite brightness multiplier `>= 0`. |
| `falloffRange` | `number` | Finite attenuation distance in metres, `> 0`. |
| `falloffModel` | `FalloffKind` (optional) | Distance attenuation model (`"Linear"`, `"InverseDistance"`, `"InverseSquared"`); omit for the `"Linear"` default. |
| `followGlow` | `boolean` (optional) | Scales `intensity` by the strength the body's `glow` shows. Defaults to `false`. Needs a `model` body that declares a `glow`. See [A projectile's light](#a-projectiles-light). |

`visual.impactLight` is an optional stationary point light spawned on a real
projectile contact. It fades locally and is cosmetic; a flight that simply
reaches its range or lifetime limit produces no impact flash.

| Field | Type | Description |
|-------|------|-------------|
| `color` | `[number, number, number]` | Three finite linear-RGB multipliers. |
| `intensity` | `number` | Finite brightness multiplier `>= 0`. |
| `radius` | `number` | Starting falloff radius in metres; finite and `> 0`. |
| `peakRadius` | `number` (optional) | Final radius in metres. It must be finite and at least `radius`; when present, the flash expands as it fades. |
| `fadeMs` | `number` | Finite fade duration in milliseconds, `> 0`. |

For example, a model rocket can combine `{ kind: "model", model:
"models/rocket.gltf" }` with a warm `light` and an `impactLight` whose
`peakRadius` is larger than `radius` for an expanding shockwave. Neither light
is replicated as projectile state: each peer materializes the same descriptor
presentation locally.

`visual.trail` is optional: a [`defineParticles`](#particle-effects) effect the
projectile throws as it flies. A layer's `"normal"` direction is the back of the
flight, and a vector keeps to the world's axes. Particles leave along the path the
projectile took, so a fast one leaves no gaps, and those already out stay when it
hits. `inheritVelocity` gives them a share of its speed. The projectile's `size`
never scales the trail.

```typescript
export const boltTrail = defineParticles("bolt_trail", [{
  blend: "additive", sprite: "smoke_puff", rate: 36, lifetimeMs: 600,
  spreadDegrees: 5, speed: 0.2, gravityScale: -0.15, drag: 0.4,
  size: 0.18, sizeOverLifetime: [1, 1.5, 0], opacityOverLifetime: [0.65, 0.25, 0],
}]);
```

The body, trail, travel light, and impact light are presentation only. They make
the flight visible but never decide whether a projectile contacts a target or
applies damage.

The authored `reloadMs` is the duration of one reload step: the whole reload
under `"magazine"`, or one shell under `"perShell"`. It is a baseline, which the
wielder's [`weaponSpeed.reload`](#componentsweaponspeed) divides.

Weapon reload outcomes can fire the reaction event names `reload_started`,
`reload_shell_loaded`, `reload_completed`, `reload_cancelled`,
`reload_blocked_full`, and `reload_blocked_empty`. A per-shell loop emits one
`reload_started` and one `reload_shell_loaded` for each credited shell. It ends
with `reload_completed` or `reload_cancelled`, except when its pawn is lost as
a step expires: the loop silently returns to idle with neither terminal event.

### Sprite folders

A particle effect's layer and a projectile's sprite body name a sprite by the
folder that holds its frames, at any depth under your mod's `textures/`. Each frame
starts with the folder's own name and ends with its number:

```
textures/gore/blood_drop/blood_drop_00.png
textures/gore/blood_drop/blood_drop_01.png
```

That sprite is `gore/blood_drop`. A folder with one frame is a still. Letter case
does not matter, and a name uses forward slashes with no `..`.

The engine brings its own under `core/textures/`: `impact/spark`, `impact/dust`,
`impact/chip` and `impact/blood`, all grey, for a layer's `color` to tint. A folder of
yours with the same name replaces the engine's whole. A folder with no frame named
after it replaces nothing.

`prl-build` bakes every sprite folder, whether or not the map uses it, so rebuild a
level after you add or change frames. Until then the engine reads the PNGs and the
log says so.

A sprite that finds no art draws nothing. When your mod loads, and again when a
script reloads, the log names each effect layer whose sprite is missing and the
nearest folder there is. A level loads its sprites when it starts, so an effect you
move to a new sprite while playing draws again from the next level load.

### Hit and blast knockback

Knockback adds velocity through the existing character collision movement. It is
independent of damage: a zero-damage weapon can push. `selfDamage: false`
suppresses only the owner's health damage; rocket jumping also requires
`splash.knockback` with positive `speed` and nonzero `selfScale`. Omit the weapon
and splash knockback blocks to preserve existing behavior.

Direct hits use `weapon.knockback: { speed, upwardBias? }`. `speed` is the added
velocity magnitude in metres/sec, finite in `0..=1000`. `upwardBias` defaults to
`0` and must be finite in `0..=1`: the engine blends the normalized shot direction
toward world up by that fraction, then normalizes again. A zero or cancelled
direction falls back to up. A hitscan weapon applies push per pellet, and a
strike once per entity it hits. A strike with no `direction` pushes straight
away from the wielder.

`direction: { right?, up?, forward? }` says which way to push instead, relative
to where the attacker faces: `forward` is level with the ground, `up` is
straight up, and a negative number points the other way. Only the proportions
count, since `speed` sets the push. Each part is a finite number, 0 when left
out, and at least one is not 0. A projectile pushes relative to the way it was
launched. `direction` replaces `upwardBias`: a block with both fails load.

```ts
knockback: { speed: 9, direction: { forward: 1, up: 0.6 } } // an uppercut
knockback: { speed: 6, direction: { right: -1 } }           // a sweep to the left
```

A splash projectile adds radial push with `splash.knockback`:

```ts
splash: {
  radius: 6,
  selfDamage: false,
  knockback: { speed: 14, upwardBias: 0.25, minFraction: 0, selfScale: 1 },
}
```

The same keys work in Luau tables. Push points outward from the impact center,
with the same upward blend. It uses the blast's radius, target-volume distance,
and the same occlusion as splash damage: movers and level geometry that stops shots block it. Its own `minFraction` sets the linear speed falloff
at the blast edge, independently of damage falloff; it defaults to `0` and must
be finite in `0..=1`. `selfScale` multiplies only the owner's received impulse,
defaults to `1`, and must be finite in `0..=10`. Set it to `0` to disable self push
regardless of the `selfDamage` setting. Splash applies once per eligible target.
If `weapon.knockback` is also authored,
a projectile entity contact receives both the direct push and radial push. Splash
still replaces direct health damage, so the struck entity takes splash damage once.

Players and enemies alike declare their response under
`components.movement.knockback`. Every response field is optional:

| Response field | Default | Meaning |
|----------------|---------|---------|
| `scale` | `1` | Received impulse multiplier, finite in `0..=10`. `0` makes this character immune to push. |
| `groundDrag` | `8` | Grounded decay rate in inverse seconds, finite in `0..=1000`. |
| `airDrag` | `0` | Airborne decay rate in inverse seconds, finite in `0..=1000`. `0` retains the push until collision or landing. |
| `control` | `1` | Fraction of normal steering while push remains, finite in `0..=1`. Abilities remain available. |

Each tick the protected impulse is multiplied by `max(0, 1 - drag * dt)`.
With positive drag, a remaining magnitude below `0.001` metres/sec is cleared.
Gravity and collision still act normally. Character movement preserves the
external impulse separately so ordinary speed caps and enemy navigation do not
erase it. Multiplayer resolves hits and pushes on the host; authoritative
movement updates carry the resulting momentum through client reconciliation.

A pushed enemy never turns toward its flight or breaks into a stride. While push
remains it keeps the facing it had when hit, though an enemy aiming at its target
keeps turning toward it. Its walk cycle follows only its own steering. A push
that lifts it plays its mesh's `jump_loop` after the same delay as a player's
fall, and it returns to its activity's clip on landing. A mesh without `jump_loop`
keeps its current clip.

### Reserved engine-fired reaction addresses

The engine owns the following 26 bare addresses. A mod may register one or more
reactions at any of them, but should not use one as a private address: the
engine may fire it whenever the listed gameplay event occurs. All other
mod-private addresses should use a namespaced name such as `myMod.doorOpened`.

| Source | Reserved addresses |
|---|---|
| Level lifecycle | `levelLoad` |
| Weapon fire | `activate`, `dry_fire`, `overheat`, `impact`, `spawned` |
| Weapon reload | `reload_started`, `reload_shell_loaded`, `reload_completed`, `reload_cancelled`, `reload_blocked_full`, `reload_blocked_empty` |
| Player death and movement | `playerDied`, `landed`, `jumped`, `dash_started`, `dash_ended`, `crouch_started`, `crouch_ended`, `slide_started`, `slide_ended`, `swim_started`, `swim_ended`, `vault_started`, `vault_ended` |
| Enemy AI | `enemyAttack` |

Movement addresses fire only for the local player pawn. A state change emits
the old state's exit address before the new state's entry address, so a
`slide_ended` reaction always precedes the next state's entry reaction. The
`landed` and `jumped` addresses retain their normal movement-tick ordering.

---

## Resources

A resource is something a player carries a limited number of: shells, charge, cash,
scrap. Declare it with `defineResource` and list it in `defineMod({ resources })`.
Weapons spend it, items give it, shops take it, and the HUD shows it.

```typescript
import { defineMod, defineResource, read } from "postretro";
import { skills } from "./skills"; // `belt` is a per-player number slot

export const bullets = defineResource(); // up to 250
export const cash = defineResource({ max: 999999 });
// 50, and 10 more for each level of the belt upgrade.
export const shells = defineResource({ max: read(skills.belt).times(10).plus(50) });
// Refills itself, starting 600 ms after the player last spent any.
export const plasma = defineResource({ max: 100, refill: { perSecond: 25, delayMs: 600 } });

export default defineMod({ /* … */ stores: [skills], resources: [bullets, cash, shells, plasma] });
```

```lua
local cash = Postretro.defineResource("cash", { max = 999999 })
local plasma = Postretro.defineResource("plasma", { max = 100, refill = { perSecond = 25, delayMs = 600 } })
```

| Option | Default | Meaning |
|---|---|---|
| `max` | `250` | The most a player can carry: a whole number from 1 to 16,777,216, or a Number expression. There is no unlimited setting. The expression reads stores, the player's own per-owner slots among them, but no engine `player.*` slot: see [Expression parameters](#attaching-layers-to-health). |
| `refill.perSecond` | none | How much comes back each second. Above `0`, or a Number expression that reads what one in `max` may. |
| `refill.delayMs` | `0` | Milliseconds after the player last spent any before the refill starts. It may be such an expression too. |

A mod can have 256 resources. Each belongs to one player; for a count the whole
party shares, use a store slot with `network: "shared"`.

**The handle** reads and names the count:

| Expression | What it is |
|---|---|
| `shells.current`, `shells.max` | The local player's count and limit, for a HUD. Inside a player event's condition, a `when` or an amount they read the player in question. |
| `shells.amount(8)` | 8 shells, for a `gives`, `ifOwned` or `cost` list. The amount may be a Number expression. |
| `shells.current.byPlayer(on.player)` | One player's count, in a player-event reaction. |

- **Nothing goes above the limit.** An item, a grant, a refill and a starting
  `reserve` all stop there. A loadout whose `reserve` is higher logs a warning.
- **When a limit drops, a player keeps the extra** until a level next starts.
- **A new player starts with none,** except that a resource with a `refill` starts
  full and a [loadout weapon's `reserve`](#ammo-and-heat) is added.
- **The refill does not care what is in hand.** It belongs to the count, so it runs
  while another weapon is out. Firing, reloading and buying restart its delay;
  `takeResource` does not. After a loading screen, a join or Continue it starts at
  once. A seamless level change keeps the wait.
- **The count goes with the player** to the next level and into their save.

To change a count from a reaction, use
[`grantResource` and `takeResource`](#granthealth-grantresource-and-takeresource).

## Items: `components.touchable`

An item is an entity with a `touchable` block: a medkit, a box of shells, a shotgun.
The script says what it gives and how it is taken. The map says where it lies, how
often it comes back and what it costs.

```typescript
import { defineEntity, getGameState, read } from "postretro";
import { armor } from "./defenses";
import { cash, shells } from "./resources";

const { player } = getGameState();

// Walk over it. It stays on the floor for a player at full health.
export const medkit = defineEntity({
  canonicalName: "medkit",
  components: {
    mesh: { model: "models/items/medkit.gltf" },
    touchable: { gives: [player.health.amount(25)], sound: "items/medkit" },
  },
});

// One player walks over it, and everyone is paid.
export const cashStack = defineEntity({
  canonicalName: "cash_stack",
  components: {
    mesh: { model: "models/items/cash.gltf" },
    touchable: { gives: [cash.amount(10)], credits: "everyone" },
  },
});

// Press use. Offered only below half health.
export const fieldKit = defineEntity({
  canonicalName: "field_kit",
  components: {
    mesh: { model: "models/items/field_kit.gltf" },
    touchable: {
      mode: "press", label: "Field kit", radius: 1.2,
      gives: [player.health.amount(100), armor.amount(50)],
      takeWhen: read(player.health).lt(50),
    },
  },
});

// A weapon gives itself. A player who has one gets 8 shells instead.
export const shotgun = defineEntity({
  canonicalName: "shotgun",
  components: {
    weapon: { /* … */ ammo: { resource: shells, magazine: 8, reserve: 16 } },
    mesh: { model: "models/shotgun.gltf" },
    touchable: { mode: "press", label: "Shotgun", ifOwned: [shells.amount(8)] },
  },
});
```

```lua
local player = Postretro.getGameState().player
local medkit = Postretro.defineEntity({
  canonicalName = "medkit",
  components = {
    mesh = { model = "models/items/medkit.gltf" },
    touchable = { gives = { player.health:amount(25) }, sound = "items/medkit" },
  },
})
```

Register items in `defineMod({ entities })` like any other entity.

| Field | Default | Meaning |
|---|---|---|
| `mode` | `"auto"` | `"auto"` is taken by walking over it, `"press"` with the [action key](#the-action-key). |
| `radius` | `1` | How far it reaches, in metres, from where it lies to the player's body. It reaches through walls. |
| `label` | the item's `canonicalName` | What a prompt calls it: `player.action.label`. |
| `gives` | none | What the taker gets: `.amount(n)` of `player.health`, a resource, a defense layer or a number slot, or a weapon's `defineEntity` value. Not beside `weapon`, which gives itself. |
| `takeWhen` | none | A Bool expression over the player that decides whether they may take it, in place of the rule below. On an item with a price it can only refuse. |
| `ifOwned` | none | Beside `weapon` only: what a player gets who has that weapon already. Any `gives` entry but a weapon. Without it they leave it there. |
| `credits` | `"taker"` | `"everyone"` gives to every player in the game, each up to their own limit. Not beside `weapon`. |
| `sound` | none | Sound cue played where the item lay, for everyone in earshot. |
| `dropped` | the mod's rule | Beside `weapon` only: what becomes of it once a player drops it. See [Dropped weapons](#dropped-weapons). |

- **An item that would change nothing stays.** When any part of `gives` would help,
  the player gets every part, each up to its limit, and the item is used up.
- **`takeWhen` replaces that rule.** False refuses a useful item, and true takes a
  useless one. It can also let a player take a second copy of a weapon they own. It
  never makes room in full weapon slots. Where the item has a
  [price](#item-points) it can only refuse: nobody pays for what does nothing for them.
- **An item with neither `gives` nor `weapon` is always taken.** Hang what it does
  on [`pickedUp`](#per-player-events) or on its
  [point's `taken`](#item-points).
- **An `auto` item is checked all the time,** so a player standing on a medkit gets
  it the moment they are hurt.
- **A player at zero health takes nothing,** and no item heals one.
- **A number slot in `gives`** must be writable and have a `range`. It must also be
  `perOwner: true`, or `network: "shared"` for a count the party shares. Any such
  slot has `.amount(n)`: `gives: [skills.xp.amount(10)]`.
- **An amount may be an expression,** such as
  `player.health.amount(read(player.maxHealth).times(0.5))`. It reads the player who
  gets it.
- **A resource comes in whole units.** Its amount is rounded down, so `shells.amount(2.5)`
  gives 2, and a number below 1 gives nothing and warns at load.

Load fails and names the field for a resource or layer the mod does not register, an
entry in `gives` that is an entity but no weapon, a slot that breaks the rule above,
a negative amount, and a key beside the wrong kind of item.

### From no item to one in your level

This takes a mod with nothing in it to a medkit on the floor. You need the SDK, a mod
of your own or the starter, and a glTF model for the medkit.

1. **Put the model in your mod,** as `models/items/medkit.gltf`. Then bake its
   textures, or it shows a placeholder:

   ```bash
   bin/postretro bake-model-textures <mod-root>/models/items/medkit.gltf
   ```

   With no model yet, leave `mesh` out below and write
   `light: { color: [0.3, 1, 0.3], range: 3, intensity: 2, is_dynamic: true }`
   instead. The item then shows as a green glow.

2. **Declare the item and a player who can pick it up,** in `start-script.ts` or a
   file it imports. Skip the player if your mod has one:

   ```typescript
   import { defineEntity, defineMod, getGameState } from "postretro";

   const { player: my } = getGameState();

   const medkit = defineEntity({
     canonicalName: "medkit",
     components: {
       mesh: { model: "models/items/medkit.gltf" },
       touchable: { label: "Medkit", gives: [my.health.amount(25)] },
     },
   });

   const player = defineEntity({
     canonicalName: "player",
     components: {
       health: { max: 100 },
       movement: {
         capsule: { radius: 0.2, halfHeight: 0.8, eyeHeight: 0.5 },
         ground: { speed: { walk: 7, run: 11, crouch: 3 }, accel: 15, stepHeight: 0.5 },
         air: {
           forwardSteer: 0.5, accel: 10, maxControlSpeed: 2,
           bunnyHop: true, jumps: 0, jumpVelocity: 6.86, jumpCeiling: 0,
         },
         fall: { terminalVelocity: 40 },
       },
     },
   });

   export default defineMod({
     name: "My Mod", id: "my-mod", version: "1.0.0",
     entities: [player, medkit],
   });
   ```

   In Luau, the same as `start-script.luau`. A mod has one or the other, so delete
   `start-script.ts` and `start-script.js`:

   ```lua
   local Postretro = require("postretro")
   local my = Postretro.getGameState().player

   local medkit = Postretro.defineEntity({
     canonicalName = "medkit",
     components = {
       mesh = { model = "models/items/medkit.gltf" },
       touchable = { label = "Medkit", gives = { my.health:amount(25) } },
     },
   })

   local player = Postretro.defineEntity({
     canonicalName = "player",
     components = {
       health = { max = 100 },
       movement = {
         capsule = { radius = 0.2, halfHeight = 0.8, eyeHeight = 0.5 },
         ground = { speed = { walk = 7, run = 11, crouch = 3 }, accel = 15, stepHeight = 0.5 },
         air = {
           forwardSteer = 0.5, accel = 10, maxControlSpeed = 2,
           bunnyHop = true, jumps = 0, jumpVelocity = 6.86, jumpCeiling = 0,
         },
         fall = { terminalVelocity = 40 },
       },
     },
   })

   return Postretro.defineMod({
     name = "My Mod", id = "my-mod", version = "1.0.0",
     entities = { player, medkit },
   })
   ```

3. **Place it, compile the map and play.** An `item_spawn` point entity with `item`
   set to `medkit` is all the map needs. [level_design.md](level_design.md#placing-your-first-item)
   goes through it from an empty map.

4. **See it work.** At full health you walk over the medkit and it stays. To see it
   taken, get hurt first, or give the item `takeWhen: read(my.health).le(100)` while
   you test (import `read` from `"postretro"`), which lets anyone take it.

If the item is not there, read the log: a level load warns about a point whose `item`
names nothing, or an entity without a `touchable` block.

From here, [items-and-shops.md](items-and-shops.md) has recipes for bringing items
back, selling them and building a shop.

## Weapon slots: `components.inventory`

A player's `inventory` says what weapons they start with and how many they can carry.

```typescript
inventory: {
  loadout: [pistol, shotgun],
  // 4, and one more for each level of the holster upgrade.
  slots: read(skills.holster).plus(4),
  whenFull: "trade",
},
```

| Field | Default | Meaning |
|---|---|---|
| `loadout` | none | The weapons they start with, as `defineEntity` values. One that does not fit in `slots` is left out, with a warning. |
| `slots` | `10` | How many weapons they can carry: a whole number from 1 to 64, or a Number expression, which is rounded down and held to that range. It reads no engine `player.*` slot: see [Expression parameters](#attaching-layers-to-health). |
| `whenFull` | `"leave"` | What `use` does with a `press` weapon when no slot is free. `"leave"` leaves it. `"trade"` takes it in hand and puts down the weapon they held. |
| `quickMelee` | the SDK's fists | See [Quick melee](#quick-melee). |

- **`trade_wieldable` trades under either rule.** It is a command of its own, with no
  key until you [bind one](#the-action-key).
- **An `auto` weapon waits for a free slot.** Walking over one never costs a weapon.
- **A weapon without a `touchable` block is never put down,** dropped or traded.
- **When `slots` goes down, nothing is dropped.** The player picks up no more weapons
  until they are below the limit.
- **A HUD** reads `player.weaponSlots.current` and `player.weaponSlots.max`.

## Particle effects

`defineParticles(name, layers)` declares an effect: 1 to 64 layers, thrown together.
List every effect in `defineMod`'s `particles`. The name is how a map refers to it,
and a name starting `@postretro.` is refused, being the engine's own. The
[particle effects guide](particles.md) covers each field, surfaces and what hits throw.

```typescript
import { defineMod, defineParticles } from "postretro";

export const ventSmoke = defineParticles("vent_smoke", [{
  blend: "additive", sprite: "smoke_puff",
  rate: 6, lifetimeMs: 3000,
  spreadDegrees: 20, speed: 0.8, gravityScale: -0.2, drag: 0.8,
  size: 0.3, sizeOverLifetime: [1, 5], opacityOverLifetime: [0, 0.8, 0.6, 0],
}]);

export default defineMod({ /* … */ particles: [ventSmoke] });
```

Each layer needs a `blend`, a `sprite` (see [Sprite folders](#sprite-folders)), a
`lifetimeMs`, and a `burst`, a `rate` or both. `ParticleLayer` in
`sdk/types/postretro.d.ts` lists every field with its unit and default. A malformed
layer drops its whole effect with a warning that names the key.

`defaultParticles` holds the engine's `sparks`, `dust`, `chips` and `blood`. Use one
as it is, without listing it, or copy its `layers` into an effect of your own.

An effect no list holds draws nothing and warns once. A script reload may add, drop
or retune effects: a running emitter keeps the particles it has out, takes the new
rates at once and does not repeat its burst.

### Particle emitters

An emitter throws one effect for as long as its entity is there and drawn:

- a `billboard_emitter` map entity, which names the effect in its `particles` key
  (see [Particle Emitters](level_design.md#particle-emitters));
- an entity's `components.emitter`, `{ particles: ventSmoke, rateScale: 1 }`;
- a projectile's `visual.trail` and a status's `presentation.particles`.

A layer's `"normal"` direction is the top of the emitter's entity, and a vector
turns with the entity. `rateScale`, from 0 to 1000, multiplies every layer's `rate`, and nothing
else; [`setEmitterRate`](#setemitterrate) changes it while the game runs. While
the entity is hidden its emitter's time stops: it goes on where it left off, with
no burst repeated.

`getMapEntities("emitter")` reads each map emitter's `component` as
`{ particles, rateScale }`, where `particles` is the effect's name.

## Model glow

A model glows where its `_e` map is painted, at the strength its glTF material
sets (see "Glow strength" in [`docs/level_design.md`](level_design.md)). That
glow is steady. Declare a `glow` to pulse it, flicker it, recolor it, or make a
weapon's glow show its heat, charge or ammo.

```typescript
import { defineEntity, glow } from "postretro";

defineEntity({
  canonicalName: "sentry",
  components: {
    mesh: {
      model: "models/sentry/sentry.gltf",
      glow: glow.pulse({ min: 0.4, max: 1, periodMs: 2000 }),
      defaultState: "idle",
      animations: {
        idle: { clip: "Idle" },
        // While this state plays, its glow replaces the mesh's.
        alert: { clip: "Alert", glow: glow.steady({ strength: 1.5, color: [1, 0.2, 0.1] }) },
      },
    },
  },
});
```

```luau
local sentryGlow = glow.pulse({ min = 0.4, max = 1, periodMs = 2000 })
```

| Builder | Options | What the glow does |
|---|---|---|
| `glow.steady` | `strength`, `color?` | Holds one strength. |
| `glow.pulse` | `min`, `max`, `periodMs`, `color?` | Swells smoothly between the two, looping. |
| `glow.flicker` | `min`, `max`, `rate`, `color?` | Stutters irregularly between the two. `rate` is runs of the pattern per second. |
| `glow.curve` | `strength` (a list), `periodMs`, `playCount?`, `color?` | Runs through your own values, blending between neighbours. It loops, or plays `playCount` times and holds the last value. |
| `glow.byHeat` | `cold`, `hot`, and `overheated?` or `visualHeat` | Weapon only. Blends from `cold` to `hot` as heat rises. |
| `glow.byCharge` | `idle` (a level, or any other weapon glow), `full` | Weapon only. Blends as the player holds a charged shot. |
| `glow.byAmmo` | `empty`, `full` | Weapon only. Blends as the magazine empties and is reloaded. Without a magazine it follows the count the player carries, up to the resource's `max`. |

| Field | Range | Notes |
|---|---|---|
| `strength` of `steady`, or of a `cold`, `hot`, `idle`, `full` or `empty` level | finite, at least `0` | |
| `min`, `max` | finite, at least `0` | A `min` above `max` is swapped with it. |
| `periodMs`, `rate` | finite, above `0` | |
| `strength` list of `curve` | at least one value, each finite and at least `0` | The values span the period from first to last. Repeat the first value last for a seamless loop. |
| `playCount` | whole number, at least `1` | Leave it out to loop. |
| `heatPerShot`, `hotAt`, `coolPerSecond` of `visualHeat` | finite, above `0` | |
| `coolDelayMs` of `visualHeat` | finite, at least `0` | Defaults to `0`. |
| `easing` of `visualHeat` | `"linear"`, `"easeIn"`, `"easeOut"` or `"easeInOut"` | Defaults to `"linear"`. |
| `color` | three channels, each in `[0, 1]` | Defaults to white. |

A key that a builder, a level or `visualHeat` does not list fails the load.

- **Strength multiplies the material's own.** `1` is the glow as the model
  authored it, `0` is dark, and `2` is twice as bright. The result is capped at 64.
- **`color` tints.** It is linear `[r, g, b]` with each channel in `[0, 1]`, and
  it multiplies the `_e` map's color. It defaults to white, which changes
  nothing. To tint freely, paint the map white or gray.
- **One glow covers the whole model.** Every glowing material on it scales
  together.
- **Copies drift apart.** Two entities with the same looping glow run out of
  step. A glow on an animation state starts from the beginning each time the
  state starts. It carries on when a looping state only changes direction, as
  from `run` to `run_left`, if both share the glow.
- **A finite weapon glow replays.** A `playCount` glow on a weapon runs from
  when that copy of the weapon appears, so drawing the weapon again replays it.
- **The model needs an `_e` map.** Without one there is nothing to light, and
  the log names the model.

### Where a glow goes

| Field | Applies to |
|---|---|
| `components.mesh.glow` | Any entity's model |
| `glow` on a state in `components.mesh.animations` | The same model, while that state plays |
| `components.weapon.glow` | The weapon in first person, and on whoever carries it |
| `glow` on a projectile's `model` body | The projectile in flight |

A weapon lying in the world shows its `mesh.glow`, or its `weapon.glow` at rest
if the mesh has none. Attachments that are not weapons, and worn gear, take no
glow. A `_left`, `_right` or `_backward` state without its own `glow` takes
its base state's.

**Hot reload.** `weapon.glow` applies at once. `mesh.glow` and a state's `glow`
apply at the next level load. A projectile body's `glow` and `followGlow` apply
from the next shot, or at the next level load when the same save changes the
projectile's model or trail.

### Glow that follows a weapon

```typescript
import { activation, defineEntity, glow } from "postretro";

defineEntity({
  canonicalName: "coil_rifle",
  components: {
    weapon: {
      damage: 9,
      range: 60,
      primary: { trigger: "hold", recoveryMs: 90, steps: [activation.shot()] },
      resolution: "hitscan",
      heat: { perShot: 6, overheatAt: 100, coolPerSecond: 40 },
      glow: glow.byHeat({
        cold: { strength: 0.2, color: [1, 0.3, 0.1] },
        hot: { strength: 1.5, color: [1, 0.9, 0.7] },
        overheated: glow.pulse({ min: 0.5, max: 1.5, periodMs: 1000 }),
      }),
    },
  },
});
```

`overheated` takes any of the first four builders and plays while the weapon is
locked out. It starts at its beginning when the weapon overheats, without the
offset that sets other looping copies out of step. Leave it out and the glow
blends back down as the weapon cools.

A weapon without a `heat` block, such as one that spends ammo, can still glow
hotter as it fires. Give the glow a `visualHeat`:

```typescript
glow: glow.byHeat({
  cold: { strength: 0.1 },
  hot: { strength: 1.2 },
  visualHeat: { heatPerShot: 10, hotAt: 100, coolPerSecond: 50, coolDelayMs: 300 },
}),
```

```luau
glow = glow.byHeat({
  cold = { strength = 0.1 },
  hot = { strength = 1.2 },
  visualHeat = { heatPerShot = 10, hotAt = 100, coolPerSecond = 50, coolDelayMs = 300 },
}),
```

- **Each shot adds `heatPerShot`.** The glow reaches `hot` at `hotAt`, and heat
  stops there. A burst counts every shot. A shot of many pellets counts once. A
  dry fire counts nothing.
- **Heat falls by `coolPerSecond`** once `coolDelayMs` has passed since the last
  shot, in hand or put away. If the delay is shorter than the time between shots,
  the glow dips between them.
- **`easing` shapes the blend.** With `"easeOut"` the first shots add the most
  brightness; with `"easeIn"` the last do. Cooling follows the same curve back, so
  an `"easeOut"` glow stays bright at first, then drops quickly.
- **It is only for show.** It never overheats the weapon or stops a shot, and
  scripts and the HUD cannot read it. The load fails if it sits beside
  `overheated`, or on a weapon that has a `heat` block.

A charge can build on another glow. Give `byCharge` a built glow as its `idle`,
and the weapon shows that glow until the player holds a shot:

```typescript
glow: glow.byCharge({
  idle: glow.byHeat({
    cold: { strength: 0 },
    hot: { strength: 0.7 },
    visualHeat: { heatPerShot: 12.5, hotAt: 100, coolPerSecond: 67, coolDelayMs: 250 },
  }),
  full: { strength: 1 },
}),
```

```luau
glow = glow.byCharge({
  idle = glow.byHeat({
    cold = { strength = 0 },
    hot = { strength = 0.7 },
    visualHeat = { heatPerShot = 12.5, hotAt = 100, coolPerSecond = 67, coolDelayMs = 250 },
  }),
  full = { strength = 1 },
}),
```

- **`idle` takes any weapon glow but `byCharge`.** Every rule of that glow still
  applies, and its load errors name `idle`.
- **It keeps running under the charge.** A hot weapon starts its charge hot, but
  goes on cooling as the shot is held, so a slow charge can dim before it climbs
  to `full`. When the shot leaves, the weapon shows `idle` again, warmed by that
  shot.

`byHeat` needs a `heat` block or a `visualHeat`, `byAmmo` needs an `ammo`
block, and `byCharge` needs a charge on the weapon or one of its modes.
Without it, the load fails and names the field.

**Co-op.** Glow is presentation: each machine uses its own content's, and
players whose glow differs can still play together. A client sees its own
weapon's heat, charge and ammo. Weapons other characters carry show their
resting level there: `cold`, `idle` or `full`. The host sees them all live. For
a moment after a client draws a weapon, before the host's values arrive, its heat
or ammo glow stays where that client last saw it.

Visual heat is the exception: every machine warms it from the shots it sees, so
it shows on other characters' weapons too. A player who joins late sees each one
cold until its next shot. A client cannot tell which weapon an NPC fired, so it
always sees `cold` on one with a weapon built into its body, or with several
weapons and no `equipment`.

### A projectile's light

Set `followGlow: true` on a projectile's `light` to make nearby surfaces
brighten and dim with its body:

```typescript
visual: {
  body: {
    kind: "model",
    model: "models/projectiles/rocket/model.gltf",
    glow: glow.pulse({ min: 0.4, max: 1, periodMs: 1000 }),
  },
  light: { color: [1, 0.5, 0.2], intensity: 3, falloffRange: 6, followGlow: true },
},
```

The light's `intensity` is scaled by the glow's strength; its color stays its
own. It needs a `model` body that declares a `glow`.

### Flashing and the photosensitivity limiter

The engine limits every declared glow, unless the player turns that off. A glow
flashes at most three times in any second, and its shown brightness takes at
least a quarter of a second to go from dark to full. A faster glow loses most of
its swing.

- A slow pulse passes exactly as written. Start at a period of one second or
  more, and longer on a material with a high `emissive`.
- Appearing counts as a flash. A red or orange pulse on a bright material can
  look duller for about its first second, then plays as written.
- `glow.flicker` dips several times in each run. On a bright material, a swing
  from 0 to 1 at `rate` 1 already moves faster than the flash limiter allows, and
  the instant jump where the pattern restarts can be softened at any `rate`.
- For a warning, change `color` or use a slow, deep pulse, not a strobe.

---

## `components.weaponSpeed`

Attach a `weaponSpeed` block to a player or NPC descriptor to change how fast
that character handles weapons. Its entries are multipliers on the durations
every weapon authors, so one perk or level-up reaches the whole loadout. The
speed belongs to the wielder: a weapon that is dropped and picked up takes its
new wielder's speed.

```typescript
import { defineEntity, defineMod, defineStore, read } from "postretro";

export const skills = defineStore({
  quickHands: { type: "number", default: 0, range: [0, 1], perOwner: true, persist: true, network: "ownerPrivate" },
  quickReload: { type: "number", default: 0, range: [0, 1], perOwner: true, persist: true, network: "ownerPrivate" },
});

export const player = defineEntity({
  canonicalName: "player",
  components: {
    /* movement, health, … */
    weaponSpeed: {
      switch: read(skills.quickHands).plus(1), // 1 to 2: up to twice as fast
      reload: read(skills.quickReload).plus(1),
    },
  },
});

// A plain number. With `reload` omitted, reloads keep their authored time.
export const veteran = defineEntity({
  canonicalName: "veteran",
  components: { /* behavior, equipment, … */ weaponSpeed: { switch: 1.25 } },
});

export default defineMod({ /* … */ stores: [skills], entities: [player, veteran] });
```

```lua
local Postretro = require("postretro")
local read = Postretro.read

local skills = Postretro.defineStore("skills", {
  quickHands = { type = "number", default = 0, range = { 0, 1 }, perOwner = true, persist = true, network = "ownerPrivate" },
  quickReload = { type = "number", default = 0, range = { 0, 1 }, perOwner = true, persist = true, network = "ownerPrivate" },
})

local player = Postretro.defineEntity({
  canonicalName = "player",
  components = {
    --[[ movement, health, … ]]
    weaponSpeed = {
      switch = read(skills.quickHands):plus(1),
      reload = read(skills.quickReload):plus(1),
    },
  },
})

local veteran = Postretro.defineEntity({
  canonicalName = "veteran",
  components = {
    --[[ behavior, equipment, … ]]
    weaponSpeed = { switch = 1.25 },
  },
})

return Postretro.defineMod({
  --[[ … ]]
  stores = { skills },
  entities = { player, veteran },
})
```

| Field | Type | Description |
|-------|------|-------------|
| `switch` | number or Number expression (optional) | [0.1, 10], default 1. Scales `lowerMs` and `raiseMs`. |
| `reload` | number or Number expression (optional) | [0.1, 10], default 1. Scales `reloadMs`. |
| `attack` | number or Number expression (optional) | [0.1, 10], default 1. Scales a [strike's](#strikes-and-melee-weapons) swing, `window` and `chain`, and the recovery or cooldown after it. |

Raise a per-owner slot with [`addSlot`](#addslot):
`on.player.addSlot(skills.quickHands, 0.25)` takes a player who had none from 1
to 1.25. The slots above are persisted, so each needs a durable identity: run
`bin/postretro mint-identity <mod>` and ship the updated `identity.json`.

**Composition.** A duration is the weapon's number divided by the speed, to the
nearest whole millisecond. At 1.25, a 1500 ms reload takes 1200 ms; at 0.5, a
250 ms raise takes 500 ms. A `lowerMs` or `raiseMs` of 0 stays 0 at any speed.
Any other duration is at least 1 ms, and a lower or raise is at most 60000 ms.
To combine several bonuses, write one expression over all of them.

**Expressions** follow the rules of
[layer parameters](#attaching-layers-to-health). An entry may read:

- any global number or boolean slot;
- the entity's own state: `state("haste")`;
- on the player's descriptor (one with `movement`), that player's per-owner
  slots.

`state(name)` has no `.plus`, so do arithmetic on it with the builders:
`switch: runtime.add(state("haste"), 1)`. A field nothing has written reads 0,
so a bare `state("haste")` runs at 0.1, the slowest speed, until something
writes it.

A slot needs no `network` to drive a speed. Only the host evaluates, so a slot
that stays on the host works for every player.

**What fails load.** Each message names the descriptor and the entry:

- a number outside [0.1, 10], or a value that is neither a number nor an
  expression;
- an expression that produces a boolean;
- a per-owner read on an NPC, a read of an engine `player.*` slot or of a
  defense layer, a `byPlayer` read, or a name no store declares;
- a key other than `switch`, `reload` or `attack`;
- a block on a descriptor with neither `movement` nor `behavior`, such as a
  weapon's.

An expression's result outside [0.1, 10] clamps instead.

**Faults.** When an expression faults (a missing value, non-finite arithmetic),
the wielder keeps its last good speed, or 1 if it never had one. The log warns
once per descriptor and entry.

**When a speed applies.**

- The host evaluates each expression at the start of every tick, and at once on
  spawn, respawn and hot reload. A slot written later in a tick counts from the
  next one.
- The next switch or reload takes the new speed. One already under way keeps
  its timing, and a switch keeps the raise it had when it was pressed.
- Each shell of a `"perShell"` reload is its own action, so the next shell takes
  the new speed.
- **Co-op.** A client learns its new switch speed from the host, about one
  network trip after it changes, and switches at the old one until then. A
  `switch` that keeps changing, such as a buff that fades, reaches the client
  at most four times a second, ending on its last value. The host times that
  player's switch by the durations the client used, so the two agree on when it
  ends. The host runs every reload.

**Attack speed.** `attack` acts on a melee weapon, quick melee and an NPC's
strikes. A gun ignores it. At `attack: 2`, a 400 ms swing takes 200 ms, its
window and chain come twice as soon, and a 700 ms recovery takes 350 ms. The
swing's clips speed up to match. A strike keeps the speed it started at, so a
change reaches the next one. In co-op a client swings at the speed the host last
sent it, and the host times that swing the same way.

**NPCs.** An NPC never reloads, so its `reload` entry does nothing and warns
once at load. `attack` speeds up an NPC's strikes: the attack's `release` and
`recover` clips play faster, and its window and cooldown shorten with them. The
hold of a [stance](#stances) keeps its time, so the warning stays as long. An
attack that shoots is unchanged, and so is the clip of an attack only a selector
row offers. `switch` divides an NPC's lower and raise. Where a clip's `swap`
event ends the lower, the whole `wield` activity plays at the switch speed
instead: at `switch: 2`, an event one second into the clip swaps the weapon after
half a second. The activity keeps the speed its switch started with. See
[Availability and explicit switching](#availability-and-explicit-switching).

**What it does not cover.** Fire rate and `modeSwitchMs` keep their authored
times. Changing [attack mode](#attack-modes) holds the weapon's next shot, so it
belongs with fire rate rather than with `switch`.

---

## Camera pose

`components.movement.viewFeel.pose` holds a camera pose while a movement state
lasts. Each row names a state and the pose held during it: pitch, roll, a dip
of the eye, and a change of field of view. The view eases into a row's pose,
holds it for the state, and eases back on every way out. Leave `pose` out for
no pose.

```typescript
viewFeel: {
  pose: {
    // Weighted by the climb's progress; releases on every early end but a reload.
    vault: {
      ledgeFocus: { strength: 0.7, maxPitch: 30 }, // share toward the ledge line; cap, degrees
      roll: 10, fov: -30,                          // literal holds; pitch, roll in degrees, + looks up
      easeIn: 0.33, easeOut: 0.33,                 // shares of the climb, [0, 1], sum <= 1
    },
    slide: { eyeDrop: 0.15, fov: 5, enterRate: 18, exitRate: 12 }, // 1/sec, [0.1, 240]
  },
}
```

```lua
viewFeel = {
  pose = {
    vault = {
      ledgeFocus = { strength = 0.7, maxPitch = 30 },
      roll = 10, fov = -30,
      easeIn = 0.33, easeOut = 0.33,
    },
    slide = { eyeDrop = 0.15, fov = 5, enterRate = 18, exitRate = 12 },
  },
}
```

The rows are `slide` and `vault`. Each is optional, and so is each channel in
a row; a missing channel is 0. `normal` has no row, since a pose there would be
a permanent offset rather than a cue for a state. Rows evaluate independently
and add, so leaving a slide straight into a vault eases one out while the other
eases in.

The block is strict. A misspelled or unknown key, a row other than `slide` or
`vault`, a field from another row's timing, or a field inherited through a
prototype (`Object.create`) or an `__index` metatable rejects the descriptor at
load time, and the error names the field (for example
`movement.viewFeel.pose.vault.easeIn`). Wrong types, non-finite numbers and
values outside these ranges reject it too.

| Field | Rows | Units | Accepted values |
|---|---|---|---|
| `pitch` | every row | degrees, positive looks up | finite in [-90, 90]; default 0 |
| `roll` | every row | degrees | finite in [-90, 90]; default 0 |
| `eyeDrop` | every row | metres downward | finite and ≥ 0; default 0 |
| `fov` | every row | horizontal degrees added to the base FOV | finite in [-90, 90]; default 0 |
| `enterRate` | `slide`, required | per second | finite in [0.1, 240] |
| `exitRate` | `slide`, required | per second | finite in [0.1, 240] |
| `easeIn` | `vault` | share of the climb | finite in [0, 1]; default 0.15 |
| `easeOut` | `vault` | share of the climb | finite in [0, 1]; default 0.2 |
| `ledgeFocus` | `vault` | see below | optional; both fields required |

### Slide: timed by rates

The `slide` row approaches its pose at `enterRate` while the player slides and
returns to neutral at `exitRate` on every exit, including crouch, stand, jump,
dash and a network correction that ends the slide. Larger rates move sooner.
`movement.slide` still controls whether the player can slide at all.

### Vault: timed by the climb

The `vault` row follows the climb itself, not a timer. It needs a
[`movement.vault`](#movementvault) block to have anything to follow. The climb
lasts `durationMs` rounded up to whole simulation ticks (433 ms for 420 at
60 Hz), and both shares are of that time. The pose is fully in after the first
`easeIn` of the climb and back to neutral exactly as the player reaches the
top. `easeIn` plus `easeOut` must be at most 1.

- **`easeIn` 0** starts the pose at full strength.
- **`easeOut` 0** holds the pose at full strength to the end of the climb, then
  eases it back over 0.1 s after the player is on the top.
- **A climb that ends early** eases back from the pose it last showed, ledge
  focus included, over the climb's time × `easeOut` (at least 0.1 s). It ends
  early when it is blocked, the player dies, or a network correction ends it.
  A new climb started meanwhile blends in from there.
- **A climb that appears already under way** eases in from neutral over the
  climb's time × `easeIn`, then follows the climb. A network correction can
  start a climb your machine did not predict, and a descriptor reload can
  reset the pose mid-climb.

### Ledge focus

`ledgeFocus` pulls the view down toward the spot the player will stand on, so
the camera settles on the ledge during the climb. It measures the line from
the eye to that spot against the aim the player had as the climb started, plus
the row's `pitch`. While that starting view is above the line, the pull is
`strength` of the gap, capped at `maxPitch` degrees; at or below the line,
there is none. A ledge at or above the eye never pulls the view up.

| Field | Units | Accepted values |
|---|---|---|
| `strength` | share of the gap | finite in [0, 1] |
| `maxPitch` | degrees | finite in (0, 89] |

The pull is added on top of the player's own look and never replaces it: from
the frame after the climb starts, moving the mouse moves the view one to one,
and looking down mid-climb adds to the pull. Ledge focus turns pitch only,
never yaw, so a strafing climb keeps its heading. Low ledges pull at once;
tall ones pull only once the eye has risen above them. On a moving platform the
spot moves with the platform. A `pitch` on the row counts toward the starting
view, so a row that already looks down far enough adds no focus.

### What the pose touches

The pose moves only the rendered camera. Aim, the shot line, collision and the
first-person weapon's placement are unchanged (the weapon has a
[motion of its own](#first-person-weapon-motion)); `eyeDrop` lowers the eye, the
weapon and the listener together. With `movement.vault.allowFire: true`, the
crosshair sits off the shot line by the presented pose during the climb, ledge
focus included, so keep the vault pose small if you allow fire.

Every row's eye drop together keeps at least 0.05 m of eye-to-feet clearance.
The view never tips past straight up or down, and the renderer clamps the final
field of view. The pose composes with bob, tilt, sway and transition impulses
(`viewFeel.impulse.states.slide` and `.vault` stay separate kicks on the
edges), and follows the player's resolved view-feel scale; reduced motion
removes it. A descriptor reload snaps the pose to neutral.

---

## Runtime values

Most descriptor fields are plain literals — you write a number, the engine reads
it once. A handful of fields accept something richer: a **`RuntimeValue`**, a
small expression the engine re-evaluates from live gameplay state.

**The one thing to internalize:** *your script runs once, at load. A `RuntimeValue`
crosses into the engine as data and is re-evaluated from live gameplay state.* You
never write a per-frame callback — there is no live VM during gameplay. Instead you
*describe* a computation with the `runtime.*` builders; that description becomes
engine-owned data, and the engine evaluates it for you at the moment the field
needs a value. A `momentumRetention` that branches on whether you're grounded, a
`steerControl` that ramps up over the course of a dash — both are authored as data,
evaluated by the engine, with no code of yours running at tick time.

### The `runtime.*` builders

`runtime` is a prelude global (like `getMapEntities`). Each builder returns a plain
`RuntimeValue` node; nest them to compose an expression. The leaves are
`runtime.read(name)` (a live input, bound by name) and `runtime.constant(value)` (a
fixed literal).

```typescript
import { runtime } from "postretro";

// 0.4 while grounded, 0.7 while airborne.
runtime.select(runtime.read("grounded"), 0.4, 0.7);
```

| Builder | Result | Meaning |
|---------|--------|---------|
| `runtime.read(name)` | input leaf | Reads a live value by name (see the table below). |
| `runtime.constant(value)` | literal leaf | A fixed `number` or `boolean`. |
| `runtime.add` / `sub` / `mul` / `div` `(a, b)` | number | Arithmetic. |
| `runtime.clamp(x, lo, hi)` | number | Clamp `x` into `[lo, hi]`. |
| `runtime.lerp(a, b, t)` | number | Linear interpolation between `a` and `b` by `t`. |
| `runtime.lt` / `le` / `gt` / `ge` / `eq` / `ne` `(a, b)` | boolean | Comparisons. |
| `runtime.and` / `or` `(a, b)`; `runtime.not(x)` | boolean | Boolean composition in the engine-owned IR. |
| `runtime.select(cond, a, b)` | number or boolean | Branchless `cond ? a : b`. `a` and `b` share a type. |

**Literal sugar.** Every builder argument also accepts a bare `number` or
`boolean` — it is auto-wrapped into a `constant` node for you. The two lines below
build identical IR:

```typescript
runtime.add(runtime.read("speed"), runtime.constant(1.0));
runtime.add(runtime.read("speed"), 1.0); // bare literal auto-wraps
```

A bare literal in the *field itself* is the same sugar: `boostSpeed: 22.0` is just
`boostSpeed: runtime.constant(22.0)`. Leave a field literal when it never needs to
vary; reach for `runtime.*` only when the value depends on live state.

### Where runtime values are accepted

Runtime values can drive movement dash fields and values written through
`updateState`. Each surface binds `runtime.read(...)` names against its own
engine-provided namespace, so a dash expression reads movement inputs while a
state reaction reads declared state slots.

#### Dash fields

On `components.movement.dash`, each of the five scalar fields accepts
`number | RuntimeValue`; `preserveVertical` accepts `boolean | RuntimeValue`.
`airDashes` stays a plain integer (it is a structural budget, not a derived
value).

```typescript
defineEntity({
  canonicalName: "player",
  components: {
    movement: {
      // ...capsule / ground / air / fall...
      dash: {
        boostSpeed: 22.0,
        // Entry-moment: keep less ground momentum than air momentum.
        momentumRetention: runtime.select(runtime.read("grounded"), 0.4, 0.7),
        // Per-tick: steering authority ramps 0 → 1 over the first 150 ms.
        steerControl: runtime.clamp(
          runtime.div(runtime.read("elapsedMs"), 150.0),
          0.0,
          1.0,
        ),
        dashDrag: 0,
        cooldownMs: 600,
        airDashes: 1,
        preserveVertical: false,
      },
    },
  },
});
```

#### Counters and derived state

`updateState` accepts either a literal or a `RuntimeValue`. Literals keep the
normal fire-time writable-slot check, coercion, and range validation. A runtime
value binds once at level install against the store. It can read any known
projectable Number or Boolean slot, including readonly slots. Its output target
must be writable. Unknown or nonprojectable inputs, readonly targets, and
type-mismatched IR are rejected before the reaction can fire. For counters, read
the target slot in the expression and write the derived result back to its state
reference. The engine evaluates the expression when that reaction writes, so
sequential writes in one frame observe the preceding write.

```typescript
import { defineStore, runtime, updateState } from "postretro";

const puzzle = defineStore({
  charge: { type: "number", default: 0, range: [0, 3] },
});
const ref = puzzle.charge;

const increment = updateState(ref, runtime.add(runtime.read(ref), 1));
const decrement = updateState(ref, runtime.sub(runtime.read(ref), 1));
const keepInBounds = updateState(
  ref,
  runtime.clamp(runtime.add(runtime.read(ref), 1), 0, 3),
);
```

Use `runtime.clamp` when the expression itself has a meaningful bound. The
declared slot range remains the final guard: every `updateState` result is
validated and clamped to that range before it is stored.

### `read` names available to dash fields

A dash expression binds against a fixed, read-only **movement** namespace — these
six names and no others. Reading any other name is a load-time error (see below).
There is no access to the state store from here; a dash field reads movement state
only.

| `read` name | Type | Meaning |
|-------------|------|---------|
| `speed` | `number` | Horizontal speed, `\|velocity.xz\|`, world-units/sec. |
| `verticalSpeed` | `number` | Vertical velocity (`velocity.y`); positive is up. |
| `grounded` | `boolean` | Whether the pawn is on the ground this tick. |
| `chargesRemaining` | `number` | Air dashes left. At dash entry this reads the **post-spend** count — the charges you have *after* committing this dash. |
| `cooldownMs` | `number` | Remaining dash cooldown, in milliseconds. |
| `elapsedMs` | `number` | Milliseconds elapsed in the **current** dash. `0` at entry and outside a dash; it accumulates each tick while dashing. |

### When each field is evaluated

The evaluation moment is engine-pinned per field — you don't choose it. This is why
`elapsedMs` is meaningful for some fields and always `0` for others.

| Field | Evaluated | Useful inputs |
|-------|-----------|---------------|
| `boostSpeed` | **at dash entry**, once | `speed`, `verticalSpeed`, `grounded`, `chargesRemaining` |
| `momentumRetention` | **at dash entry**, once | `speed`, `grounded`, `chargesRemaining` |
| `cooldownMs` | **at dash entry**, once | `chargesRemaining`, `grounded` |
| `preserveVertical` | **at dash entry**, once | `verticalSpeed`, `grounded` |
| `steerControl` | **every tick** while dashing | `elapsedMs`, `speed` |
| `dashDrag` | **every tick** while dashing | `elapsedMs`, `speed` |

Entry-moment fields see `elapsedMs == 0`; only the two per-tick fields see it climb.
Keep any ramp over `elapsedMs` inside the dash's lifetime — the `Dash` state is hard-
bounded at **200 ms** (`DASH_MAX_MS`), so a ramp that completes inside ~150 ms stays
fully observable.

### Ranges still apply

A `RuntimeValue` cannot be range-checked at load (its value isn't known until it
evaluates), so the engine **clamps the evaluated result** to the same range the
literal form enforces — silently, every evaluation: `boostSpeed`, `dashDrag`,
`cooldownMs` clamp to `>= 0`; `momentumRetention`, `steerControl` clamp to
`[0, 1]`. So `momentumRetention` evaluating to `3.0` behaves as `1.0`, and a
`cooldownMs` that goes negative arms as `0`. (One asymmetry: a *literal* `boostSpeed`
of `0` is rejected at load — boost must be positive — but an *expression* that
evaluates to `0` is allowed and yields a zero-boost dash.)

### Validation errors

An expression is type-checked and name-resolved **at load**, the same place every
other malformed descriptor field is caught. A descriptor that loads cannot fail at
tick time. Each row below rejects the descriptor with a descriptive
`InvalidShape` error:

| Situation | Result |
|-----------|--------|
| `runtime.read("notAName")` — a name outside the six movement inputs | Rejected at load: the name does not resolve in the movement scope. |
| Type-table violation — e.g. a boolean operand where a number is required (`runtime.clamp(runtime.read("grounded"), 0, 1)`) | Rejected at load: the operand type does not match the op. |
| Root-type mismatch — a boolean-rooted expression in a number field (or vice versa), e.g. `boostSpeed: runtime.gt(runtime.read("speed"), 5)` | Rejected at load: the expression's result type does not match the field. |
| Malformed node — an object that isn't a recognizable `runtime.*` node | Rejected at load as an invalid expression shape. |
| Literal out of range — a bare-literal field outside its declared bounds (e.g. literal `boostSpeed: 0`) | Rejected at load, exactly as before (unchanged by runtime values). |

---

## components.behavior

Attach a `behavior` block to an entity descriptor to give it an enemy brain. The
block is a **hierarchical behavior statechart**. Every graph uses one envelope:
`{ initial, activities, transitions }`. The root adds graph-wide policy listed
in [The block](#the-block): `moveSpeed`, `attacks`, `candidateFilter`,
`retaliation`, `patrol`, and `engagementRadius`. A nested graph layer uses the
envelope alone. How the enemy's body moves is authored beside it, in
[`components.movement`](#an-enemys-movement-block). The engine owns target
selection, steering, combat spacing, damage, animation switching, and
determinism. The graph owns its activities and guarded routes.

`activities` is a name → activity map. A leaf supplies an animation and may use
`motion` or `action` sugar. A composite supplies `layers`, which run alongside
each other. Layers are selector lists (first matching row each tick) or a nested
graph. A composite may contain **at most one nested-graph layer**; selectors are
otherwise unlimited. This produces one stateful active path, rather than
unsupported parallel state machines.

`transitions` is a source-keyed adjacency map. Each source key names an activity
at that graph level and its ordered rows select sibling destinations. The `"*"`
key is the graph-level scope: at the root it applies while the brain is active;
inside a nested graph it applies while its composite is active. Its rows target
activities in that same graph. The retired `states`, inline per-state
`transitions`, and top-level `interrupts` forms are invalid.

Fresh acquisition offers player pawns and brain-bearing peers. Hostile candidates
are eligible normally; a recent attacker that exceeds its retaliation tolerance
can also be eligible even when neutral or allied. `candidateFilter` can narrow
the engine offer but never ranks it or drops an already retained target.

Guards are [runtime values](#runtime-values) — the same `runtime.*` builders as
dash fields, bound against a brain-fact namespace instead of the movement one.
Your script still runs only at load: a guard crosses into the engine as data and
is re-evaluated every tick.

Every engagement policy is explicit in the graph. A distance clause in
`candidateFilter` bounds **fresh acquisition** only; it is never evaluated
against a retained target. Ordered transition rows own retained-target
stand-down, commonly through `brain.targetDistance`. The engine supplies no
default acquisition or disengagement range.

```typescript
import {
  brain, candidate, defineAttack, defineEntity, defineStance, defineStrike, runtime,
} from "postretro";

// A stance is the pose that warns of an attack; an attack begins in one, and
// its strike says what it hits. Each is a handle named by its binding. The
// behavior has every attack its rows name.
const raised = defineStance({ animation: "swing_windup" });
const cut = defineStrike({ arc: 100, reach: 2, damage: 8 });
const swing = defineAttack({
  strike: cut,
  cooldownMs: 1200,
  beginningStance: raised,
  release: { animation: "swing" }, // fires at the clip's `hit` event
});

defineEntity({
  canonicalName: "grunt",
  components: {
    health: { max: 40, hitbox: { halfExtents: [0.4, 0.9, 0.4], offset: [0, 0.9, 0] } },
    mesh: {
      model: "models/grunt/scene.gltf",
      animations: {
        idle: { clip: "Idle", loop: true },
        walk: { clip: "Walking_A", loop: true },
        // The start of `Melee_Slice` and the rest of it, cut with `--trim`.
        swing_windup: { clip: "Melee_Slice_windup", loop: false },
        swing: { clip: "Melee_Slice_strike", loop: false, interrupt: "snap" },
      },
      defaultState: "idle",
    },
    behavior: {
      initial: "idle",
      moveSpeed: 3,
      engagementRadius: 2,
      // Eligibility is checked only for candidates the engine offers. This
      // graph will not newly acquire corpses or candidates beyond 50 metres.
      candidateFilter: runtime.select(
        candidate.died,
        false,
        runtime.le(candidate.distance, 50),
      ),
      activities: {
        idle: { animation: "idle", motion: "hold" },
        engage: {
          animation: "walk",
          layers: {
            move: [
              { when: brain.targetDistance.le(2), motion: "hold" },
              "chaseTarget", // Required fallback.
            ],
            offense: {
              initial: "close",
              activities: {
                close: { animation: "walk" },
              },
              transitions: {
                close: [{ to: raised, when: brain.targetDistance.le(2) }], // take the pose
                // Rows out of the stance, keyed by its name.
                raised: [
                  { to: swing }, // strike once its turn comes
                  { to: "close", when: brain.targetDistance.gt(3) },
                ],
              },
            },
          },
        },
      },
      transitions: {
        // Root-scope rows preempt nested offense rows.
        "*": [
          { to: "idle", when: brain.hasTarget.not() },
          { to: "idle", when: brain.targetDied },
        ],
        idle: [{ to: "engage", when: brain.targetDistance.le(16) }],
        engage: [{ to: "idle", when: brain.targetDistance.gt(50) }],
      },
    },
  },
});
```

### The block

| Field | Type | Description |
|-------|------|-------------|
| `initial` | `string` \| `Stance` | Activity entered at spawn and when the aggro gate closes, once [a swing under way](#a-swing-is-committed) has ended. Names root `activities`, or is a stance handle to start in its rest. |
| `activities` | `{ [name]: Activity }` | Non-empty named activities. Raw JSON with duplicate keys is rejected. TypeScript reports duplicate object-literal keys (`ts1117`); JavaScript and Luau maps retain the last value before the descriptor bridge. |
| `transitions` | `{ [sourceOrStar]: Transition[] }` | Ordered source-keyed rows. A source names an activity or a stance's rest; `"*"` is graph-level scope. Every destination is an activity at this level, a stance or an attack; see [Stances](#stances). |
| `candidateFilter` | `RuntimeValue` (optional) | Boolean eligibility predicate evaluated once per candidate the engine offers during a ranking scan. It can exclude candidates but cannot rank them and is never checked against a retained target. Use `candidate.distance` here to bound **acquisition**; there is no authored descriptor range field for it. |
| `retaliation` | `{ windowMs?, damageWeight?, recencyWeight? }` (optional) | Scalar tuning for the engine-owned retaliation preference, not authored ranking logic. `windowMs` defaults to `1500` ms, `damageWeight` to `1`, and `recencyWeight` to `0.001`; all are finite and non-negative. A zero or sub-tick `windowMs` disables retaliation accrual. |
| `patrol` | `{ points, mode }` (optional) | Anchor-relative XZ route for `motion: "patrol"`. Required when an activity uses `"patrol"`. |
| `attacks` | `Attack[]` (optional) | Attack handles from `defineAttack`. Omitted, the behavior has the attacks its actions, marks and rows reference; present, the list is exhaustive: a row to an unlisted attack is dropped with a log, and an action or mark naming one fails load. Each attack names either a strike or a weapon. |
| `engagementRadius` | `number` (optional) | Graph-wide combat-slot radius for non-attack activities. |
| `moveSpeed` | `number` | Locomotion speed in metres/sec for behavior graph movement, seeding the navigation agent. Finite and `> 0`. |
| `tacticalRange` | `number` (optional) | Metres, default `100`; finite and `> 0`. An engaged enemy whose target is farther than this (horizontal distance) routes toward it under `chaseTarget`, `strafe` and `reposition` instead of claiming a combat slot, and claims slots again once the target is 10 m inside. A value below the archetype's largest attack standoff plus 10 m is raised to that, with a warning at load and on each reload. |
| `awareness` | `{ fillMs?, drainMs? }` (optional) | How fast the enemy notices each candidate when it has no target. Awareness fills over `fillMs` (default `1000`) while it sees a candidate that passes its candidacy, drains over `drainMs` (default `2000`) otherwise, and full awareness targets that candidate. Each finite and `≥ 0`; `0` acts as one check. Checked at the enemy's decide rate, about every 67 ms in view, so shorter differences are not distinguishable. See [Noticing and tick rates](#noticing-and-tick-rates). |
| `alwaysActive` | `boolean` (optional) | Default `false`. `true` keeps this archetype's enemies at full-rate AI whether or not a player can perceive them, so an unseen escort, race or scripted walker reaches its triggers on time. It costs full rate for those enemies only. A placed enemy's `always_active` map key (`0` or `1`) overrides it; enemies a spawner releases take this value. |

### Keeping players out of a model

Players and living enemies keep a short distance from each other, and so do
teammates, so a player's camera never ends up inside a model. How much room a
character needs depends on its own size, so each one can say so with
`movement.spacingRadius`: how far its head and chest reach from its centre, in
metres, finite and above `0`.

The distance runs centre to centre on the ground: `0.3` m past that reach, and
never so close that the two capsules overlap. Without `spacingRadius` the reach
is the capsule's own radius: `movement.capsule.radius` for a player, the level's
navigation agent (`0.4` m) for an enemy. That fits a character that stands
upright inside its capsule. One that hunches, runs leaning forward or is simply
bigger reaches past it, and its face breaks up when a player presses into it,
because the camera is almost touching it.

```ts
// An enemy whose face runs 0.8 m ahead of its centre.
behavior: bruteGraph,
movement: { spacingRadius: 0.8 }

// A player model that leans into its run.
movement: {
  capsule: { radius: 0.2, halfHeight: 0.8, eyeHeight: 0.5 },
  spacingRadius: 0.45,
  // ...
}
```

Measure while the character stands, runs and crouch-walks, and take the
farthest. Use the animated clips, not the rest pose, which is often upright. A
little too much is better than too little.

- **Characters may differ in size.** Between two players, the longer reach of the
  two decides. Between a player and an enemy, the enemy's does: a large player
  model never puts itself out of an enemy's reach.
- **It is a circle.** Players also stop that far from the character's back and
  sides, so a large value makes it harder to pass in a corridor.
- **Leave out arms, legs, weapons and lunges.** Those may reach the camera for a
  moment, and break up there instead of showing their inside.
- **An enemy's strike must reach past it.** A strike whose `reach` stops short of
  every player's hitbox can never land. The engine warns, naming the attack and
  the least reach that works, when the enemy spawns and again when a script
  reload changes it.
- **It changes nothing else.** Hitboxes, wall collision, navigation and the
  space between enemies stay as they are. A value below the capsule's radius has
  no effect.

### `candidate.*` inputs

`candidateFilter` reads one offered candidate at a time. Import `candidate` from
`"postretro"`; these facts are not available to transition guards.

| `candidate` property | `read` name | Type | Meaning |
|----------------------|-------------|------|---------|
| `candidate.distance` | `@candidate.distance` | `number` | XZ distance from the evaluating enemy. |
| `candidate.health` | `@candidate.health` | `number` | Current hit points, or `0` when absent. |
| `candidate.maxHealth` | `@candidate.maxHealth` | `number` | Maximum hit points, or `0` when absent. |
| `candidate.died` | `@candidate.died` | `boolean` | Whether the death sweep has handled the candidate. |
| `candidate.sentiment` | `@candidate.sentiment` | `number` | Directional sentiment toward the candidate: negative hostile, zero neutral, positive allied. |
| `candidate.damageDealtToMe` | `@candidate.damageDealtToMe` | `number` | Accumulated positive damage this candidate has dealt to this enemy, or `0` when absent from its attacker ledger. |
| `candidate.timeSinceDamageFromCandidate` | `@candidate.timeSinceDamageFromCandidate` | `number` | Milliseconds since this candidate last damaged this enemy, or `1e9` when it has not. |
| `candidate.tolerance` | `@candidate.tolerance` | `number` | Resolved retaliation tolerance: archetype override, then directional faction relationship, else `f32::MAX`. |

When a player respawns, every enemy forgets what that player did before: `candidate.damageDealtToMe` reads `0` and `candidate.timeSinceDamageFromCandidate` reads `1e9` again, and a shot the player fired before respawning that lands afterwards still deals damage but adds nothing to either. Enemies that were targeting the player drop it on the respawn tick and notice the player again through a fresh fill of their `awareness`, unless the player hits one of them first.

An activity is either a leaf or a composite:

| Field | Type | Description |
|-------|------|-------------|
| `animation` | `string` | Required on a leaf; optional locomotion animation on a composite. Names `components.mesh.animations`. |
| `motion` | `MotionVerb` (leaf sugar) | A one-entry `move` selector. |
| `action` | `{ attack: Attack, at?: string \| string[] }` (leaf sugar) | A one-entry `offense` selector (with `at` there is no selector equivalent; selector rows reject `at`). In a nested graph, it fires at most once on the first tick in its active firing leaf for which the applicable gates are open. With `at`, it fires at a clip event, or at each of a list, instead; see [Firing at a clip event](#firing-at-a-clip-event). |
| `layers` | `{ move?, offense?, ... }` | Composite-only layers. A selector row has `when` plus `motion` or `action`; a nested layer is another envelope. A `move` selector must end with a bare motion fallback. |
| `onEnter` | `string` (optional) | Named event fired on every activity entry, including initial descent, transition entry, and graph reseat. |
| `facing` | `"target"` \| `"travel"` (optional) | Which way the enemy faces while this activity is active, including the motion its own `move` layer picks. Omitted, the motion's default applies; in a staggered activity it is `"travel"`. |
| `staggered` | `boolean` (optional) | `true` staggers the enemy while this activity, or anything inside it, is active: it attacks nothing and ignores a script's animation switch. Default `false`. See [Staggered activities](#staggered-activities). |
| `reposition` | `{ arc?, minTravel? }` (optional) | Bounds for this activity's own `"reposition"` motion; see below. Only valid when `motion` is `"reposition"`. |
| `attackTurn` | `Attack` (optional) | Marks the activity for one of the behavior's attacks. While any activity marked for that attack is active, the enemy holds one attack turn for it (never while [staggered](#staggered-activities)), so a chain of hand-written activities holds a single turn. An `action` with `at` marks its activity for its attack without this field, and a stance's strike marks itself. Checked at load: a mark for an attack an explicit `attacks` list leaves out, a mark inside a mark for another attack rejects, and so does an action under a mark that fires another attack. |
| `sound` | `string` (optional) | Sound key played at the enemy when a leaf activity is entered. |
| `speed` | `number` (optional) | Multiplier on the archetype's `moveSpeed` while this is the innermost active activity that sets one. An inner activity's `speed` overrides an outer one's; one without inherits it. Omitted everywhere, it is `1`. Scales only the enemy's own steered travel, never knockback. A steering activity's walk cycle follows the faster pace against its state's `travelSpeed`. Finite and `> 0`. |

A `Transition` row picks the next activity:

| Field | Type | Description |
|-------|------|-------------|
| `to` | `string` \| `Stance` \| `Attack` | An activity in the row's own envelope, a stance handle (take the pose), or an attack handle (strike from the stance it begins in). A string never names an activity lowering generates for a stance; see [Stances](#stances). |
| `when` | `RuntimeValue` (optional) | Boolean guard. Omitted, the row is always enabled. |

Unknown sources or destinations, cross-boundary targets, empty activities,
retired flat fields, a missing move fallback, and a composite with two nested
graph layers are load errors.

### Attacks

An attack is a handle. `defineAttack` declares one, and you pass the handle
wherever the attack is meant: a row's `to`, `action: { attack }`,
`attackTurn`, the behavior's `attacks` list, `attackTurnFree` and
`attackTurnHeld`. No string names an attack, so TypeScript catches a typo when
it compiles; a bare string where a handle belongs fails load, naming its key
path.

- **Names.** In TypeScript the binding names the attack:
  `const slam = defineAttack({ ... })` declares `slam`
  (see [Names from `const` bindings](#mod-entry-point)). Elsewhere, and always
  in Luau, pass the name first: `local slam = defineAttack("slam", { ... })`.
- **Undeclared globals raise.** In a mod's Luau scripts, reading a global
  nothing declared raises at load, naming the global and the line: a
  misspelled handle or guard builder is reported there. The idiom
  `X = X or {}` raises too, because it reads `X` first; declare with
  `local X = {}`, or assign without reading. A misspelled field
  (`Attacks.slamm`) still reads `nil`: a `nil` in an `attacks` list or
  `attackTurn` is not caught, though a `nil` row `to` fails load.
- **Declaration travels with the handle.** A behavior that references a handle
  has the attack; nothing registers it separately. One handle may serve
  several archetypes. Two handles of one name in one behavior load only when
  they declare the same attack, as a re-`require` makes them.
- **The `attacks` list.** Omitted, a behavior has the attacks its rows,
  actions and marks reference. Present, `attacks: [jab, slam]` is
  exhaustive: only listed attacks exist. A row to an unlisted attack is
  dropped, with a log naming it, and so are the rows of any stance's rest no
  row reaches any more. An action, mark or kept row's guard naming an
  unlisted attack fails load. A variant can reuse its parent's graph with a
  shorter list.

`defineAttack` declares an attack in one of two forms: it names a `strike` or a
`weapon`, never both and never neither.

**An enemy that hits with its body names a strike:**

```typescript
import { defineAttack, defineStrike } from "postretro";

const smash = defineStrike({ arc: 140, reach: 3.5, damage: 14 });
const slam = defineAttack({ strike: smash, cooldownMs: 1800 });
```

[`defineStrike`](#strikes-and-melee-weapons) takes the same fields here as for a
weapon. An attack has no weapon to fall back on, so its strike needs `reach` and
`damage`. A strike with no `damageType` deals the mod's `defaultDamageType`, and
one with no `knockback` does not push.

- **It hits everyone it reaches,** not only the target: each player and each
  hostile body in the arc, once a swing. See
  [What a swing hits](#what-a-swing-hits).
- **`cooldownMs` is required,** in whole milliseconds, 0 or more. Each attack
  keeps its own.
- **The attack animates the swing.** Its `release` picks the clip, and rows in
  the behavior chain attacks. So `view`, `body`, `swingMs` and `chain` on the
  strike do nothing here. A strike that sets one, and that no weapon lists,
  warns once at load.
- **The clip can time the hit.** Give the release's clip an event named `hit`. A
  point strikes on that tick. A span, with an `end`, keeps the strike hitting
  while the clip is inside it, so a wide swing catches someone who steps in
  late. With a point or no event, the strike's own `window` counts from the
  tick the swing starts.
- **`queueRange` is optional:** how far out the enemy lines up for its turn, at
  least the strike's `reach` times its `scale.reach`. Omitted, it is that same
  distance. See
  [Reach, `queueRange`, `standoffDistance` and `engagementRadius`](#reach-queuerange-standoffdistance-and-engagementradius).
- **The kill feed and logs name it `<archetype>:<attack>`,** as `brute:slam`.

The enemy needs no equipment for it, and no `mesh.mounts` entry. It strikes
whatever weapon it holds, and a strike and a gun burst can overlap.

Every attack may list `draws`, the attack tokens a turn for it takes; omitted,
it draws `defaultToken`. See [Attack tokens and budgets](#attack-tokens-and-budgets).
Every attack may name a `sound`, played at the enemy each time the attack fires.

**An enemy that uses a weapon names the weapon,** a gun or a melee weapon.
`weapon` takes the value `defineEntity` returned for it, never its name; a string
fails load. The weapon supplies the damage, range and cooldown, so keep only
positioning on the attack:

```typescript
import { enemyRifle } from "./weapons"; // the weapon's `defineEntity` value
import { blade, lowStance } from "./blade";

const shoot = defineAttack({ weapon: enemyRifle, standoffDistance: 6 });
const cut = defineAttack({ weapon: blade, mode: lowStance });
```

With a melee weapon, the attack swings the first strike of the weapon's primary
action, in the attack's mode. The weapon's `recoveryMs` is the cooldown. The
enemy's `release` animates it, as above, and `queueRange` is allowed. With a gun,
`queueRange` fails load.

The weapon is resolved when the behavior program is built. It must fire
projectiles or swing strikes in the attack's mode. An unknown weapon, or a
hitscan one, makes the attack unavailable: its rows are skipped and the next row
runs without a turn or whiff. The engine warns about the unsupported attack.
Carried equipment and the current hand also gate availability; see
[Availability and explicit switching](#availability-and-explicit-switching).

On a weapon that lists attack modes, `mode` names the one the attack fires, a
handle the weapon lists: `defineAttack({ weapon: squadRifle, mode: rifleBurst,
standoffDistance: 6 })`. Without `mode`, the attack fires the weapon's default
mode. See [Attack modes](#attack-modes).

#### An enemy keeps its target through an attack

Once an attack begins, the enemy switches to no other target until the attack is
over: not to a nearer player, and not to one who hurts it. The player who drew
the swing gets the swing.

- An attack begins when the enemy gets its turn for it. Waiting for a turn, in a
  stance or a wind-up of your own, is not part of one, so the enemy may still
  switch there.
- It ends when its last strike or shot is done and its `recover` has played. Its
  cooldown is not part of it.
- When two attacks overlap, the enemy keeps its target until the last one ends.
- A target that dies stays the target while its body does, so a tell runs on into
  its swing. If the target leaves the game, a tell goes back to its stance's
  rest. A release that has begun still swings at whoever stands there.

The enemy picks its next target afterwards by the usual ranking.

#### A swing is committed

Once an enemy starts a swing, closing its aggro gate does not stop it. It
finishes the swing, every hit of it, and then stands down in `initial`. Opening
the gate again before then changes nothing: it still stands down, and then picks
a target afresh.

- The swing starts when the enemy enters the release, or the activity, whose clip
  plays it. It ends when the last hit's window closes. With no clip event to time
  it, it starts when the strike swings.
- A tell is not a swing yet. An enemy waiting in a stance, holding a pose or
  winding up in an activity of its own stands down at once. So does one firing a
  gun.
- While it finishes, it starts no other attack and takes no other target.
- Death, a [flinch](#flinches) and a [staggered activity](#staggered-activities)
  still end a swing at once. A knockback launch or a row of your own ends the hits
  to come, but one already landing hits until its window closes.

### Layers, verbs, and animation

Motion verbs are a closed vocabulary. A selector `move` layer evaluates rows in
order each tick; the first true row wins. Its last entry must be a bare motion
verb, so steering is always defined. A selector `offense` layer similarly picks
an action or no action. A nested offense graph has its own active activity path.

| `motion` | At runtime |
|----------|-----------|
| `"chaseTarget"` | Steer toward the target's assigned combat slot, one the enemy can reach by its own [`slopes`](#an-enemys-movement-block) and stand on without slipping. With no target this degrades to a stand-down (there is nothing to move relative to). |
| `"moveToAnchor"` | Steer toward this brain's spawn-time home anchor, then stand when it arrives. The anchor is host-only brain state; placing the entity authors its home. |
| `"moveToLastKnown"` | Steer toward the remembered last-known target position, then stand when it arrives. With no remembered position, clear the destination. |
| `"patrol"` | Steer through the graph-wide anchor-relative route, advancing its persistent cursor in `"loop"` or `"pingPong"` order. |
| `"hold"` | Stand still by **clearing** the navigation destination. |
| `"freeze"` | Touch neither destination nor steering — the agent keeps whatever it had. Terminal presentation. |
| `"strafe"` | Circle the target at combat-slot distance in one direction as a continuous orbit, aiming one 45° ring step ahead of the enemy's current bearing and re-aiming every tick. It turns back when the next slot is blocked, taken, out of sight or behind glass. Takes no parameters. |
| `"reposition"` | Move to a combat slot at least one slot spacing (the gap between neighboring slots) from the one held on entry, then hold. It never backs straight off, and holds when no slot qualifies. |
| `"leap"` | On entry, pick a landing spot the attack's `standoffDistance` short of where the target stands, then travel there to land at the activity's clip moment, and stand. Only on an activity whose own `action` names an attack with `at`; see [Combos and leaps](#combos-and-leaps). |

`strafe` and `reposition` engage the target, face it unless the activity sets
`facing: "travel"`, and can fire an `action` mid-move. An activity whose own
`motion` is `"reposition"` may bound it, both measured once on entry:

```typescript
move: { animation: "run", motion: "reposition", facing: "travel",
        reposition: { arc: [60, 120], minTravel: 4 } },   // flank sideways
```

- `arc: [min, max]` — degrees around the target from the bearing between the
  target and the enemy at entry: `0` back where it started, `90` to the side,
  `180` the far side. Either side counts. Default `[0, 180]`. It must lie within
  0–180 with `min <= max` and include a multiple of 45, because slots sit 45°
  apart.
- `minTravel` — metres the slot must be from where the enemy stood at entry.
  Finite and `>= 0`; default one slot spacing.

A `reposition` picked by a `move` selector row uses the defaults.

The `hold`/`freeze` distinction is easy to get backwards. `hold` is the one that
stops the agent: it clears the destination, so the agent settles in place.
`freeze` writes nothing, so an agent already walking somewhere keeps walking
there.

`moveToAnchor`, `moveToLastKnown`, and `patrol` are **position goals**, not
engagement. An active behavior path that resolves one of them cannot also
declare an `action` or resolve an action-producing layer; validation rejects
that coexistence. They drop a retained target, take no combat slot, and face
only their travel direction; an arrived or blocked position goal does not turn
to face a nearby pawn. Arrival is not latched: `moveToAnchor` clears its
destination while it is within the
engine's `POSITION_GOAL_ARRIVAL_EPSILON` (currently 0.5 m), then issues the
anchor goal again if something pushes it back out. If an authored transition
leaves a position-goal state on arrival, its distance threshold must be **at
least** that engine epsilon. A smaller threshold wedges: steering has already
cleared at 0.5 m and the graph can never get closer enough to satisfy the guard.

`{ attack }`, naming an attack handle, is the only action today. During its
active firing leaf, it fires at most once on the first tick for which that
attack's cooldown is ready, the target is in range, and the other applicable
gates are open. Its firing latch stays armed until it fires, so temporarily
closed gates can open later in the same dwell. Staying in the activity does not
fire it again after it has fired. A later firing-leaf dwell can fire again only
after cooldown permits it. A graph that references no attack never attacks. An
action with `at` fires at a moment in its clip instead; see
[Firing at a clip event](#firing-at-a-clip-event). A stance's strike writes
its own action; see [Stances](#stances).

**Engagement** — the engine's "this brain is fighting" test — is a selected
`"chaseTarget"`, `"strafe"`, `"reposition"` or `"leap"` motion or any active action. This current-tick engagement
controls combat-slot participation and target facing. Target retention follows
active-path engagement capability, so it continues through a committed,
actionless selector-held phase. Idle, patrol, and position-goal paths drop a
retained target, take no combat slot, and do not face it. A `hold` + action
activity stands its ground and swings while keeping its target and slot.

**Animation.** The host resolves exactly one mesh animation state each tick. An
active offense leaf that supplies `animation` wins; otherwise the active
composite's optional locomotion `animation` wins. This sole `current_state`
replicates; layers do not blend clips. Set `components.mesh.defaultState` to a
suitable root initial animation. While an enemy faces its target, an activity
animation `X` plays `X_left`, `X_right` or `X_backward` when it travels that way,
and plays `X` when the mesh declares no such state. A directional state's walk
cycle follows the enemy's speed exactly as `X`'s does, against its own
`travelSpeed`.

**Playback rate.** An enemy's walk cycle follows its speed on its locomotion
state and on every state an activity plays while it chases, strafes,
repositions or walks to a position. That rate is the enemy's speed over the
state's `travelSpeed`, kept between 0.5x and 1.5x. Every other state plays at
1x unless it sets `playbackRate`. Three optional fields on an animation state change this:

| Field | Type | Default | Effect |
|-------|------|---------|--------|
| `maxPlaybackRate` | `number` | `1.5` | The highest rate the walk cycle may reach on this state. Must be finite and at least `1.5`; it raises only this state's limit. The 0.5x floor stays. |
| `scaleWithSpeed` | `boolean` | `true` | `false` stops the walk cycle from following speed on this state. It plays at `playbackRate` however the enemy moves. |
| `playbackRate` | `number` | `1` | A fixed speed for a state that does not follow speed: one no moving activity plays, or one with `scaleWithSpeed: false`. Must be finite and above 0. The 0.5x–1.5x range and `maxPlaybackRate` do not limit it. A state that follows speed ignores it. |

Keep `maxPlaybackRate` at its default in shipped content: legs flail past 1.5x.
Raise it only on a state whose clip still reads at the faster pace, such as a
charge on a short stride.

Use `scaleWithSpeed: false` on a clip whose timing must hold while the enemy
moves, such as a leap whose `hit` must land when the body does. Use
`playbackRate` to speed up or slow down a clip without re-exporting it. Clip
moments follow the rate: at `playbackRate: 2.5`, a `hit` 400 ms into the clip
lands 160 ms after the state starts, and a looping state strikes once per pass.
A directional state (`run_left`, `run_right`, `run_backward`) takes each of
these fields it leaves out from its base state (`run`), so it plays as the base
does. The match is by name alone: any state named `<base>_left`, `_right` or
`_backward` beside a declared `<base>` inherits this way.

```ts
animations: {
  run: { clip: "Run", loop: true, travelSpeed: 2.2, maxPlaybackRate: 3 },
  leap: { clip: "Jump_Attack", scaleWithSpeed: false },
  jab_combo: { clip: "jab_quick", loop: true, playbackRate: 2.5 },
},
```

These fields never cross the network. Host and clients each read them from
their own copy of the descriptor, so both play the same rate.

### Firing at a clip event

An attack can land on a moment in its clip instead of on entry. A clip carries
named events, such as the `hit` where a fist connects; see
[character-animation.md](character-animation.md) for adding them with
`--event`. A stance's release fires at its clip's `hit` unasked (see
[Stances](#stances)). For an attack without a stance, an activity's own action
names the event with `at`:

```typescript
import { attackTurnFree, brain, defineAttack, defineStrike } from "postretro";

const fist = defineStrike({ arc: 90, reach: 2, damage: 8 });
const jab = defineAttack({ strike: fist, cooldownMs: 1200 });

const behavior = {
  initial: "stalk",
  moveSpeed: 3,
  activities: {
    stalk: { animation: "walk" },
    jab: {
      animation: "attack_jab",                   // a state playing clip "punch"
      action: { attack: jab, at: "hit" },        // fires when punch reaches `hit`;
    },                                           // holds the jab's turn from entry
  },
  transitions: {
    stalk: [{ to: "jab", when: brain.targetDistance.le(2).and(attackTurnFree(jab)) }],
    jab: [{ to: "stalk", when: brain.animationDone }], // the punch has played through
  },
};
```

In Luau the attack is `local jab = defineAttack("jab", { ... })`, the action
is `action = { attack = jab, at = "hit" }`, and the exit
reads `brain.animationDone`.

- **One chance per event.** The attack fires on the tick the activity's clip
  reaches the event. A shot needs every usual gate on that tick: range, sight,
  facing, cooldown, the attack turn, and nothing holding the shot (see
  `attacksHeldInActivity`). A strike needs only its cooldown, its turn and no
  glass in the way: the enemy is seen to swing, so it hits whoever stands
  there, even if its target has gone. A gate that fails is a miss, and that event
  fires nothing later in the entry. Leaving before the moment fires nothing.
  [Each event of a list](#several-hits-in-one-clip) is a chance of its own, and
  so is each pass of a stance release's `repeat`.
- **The clip is the animation the activity plays.** Activities that share an
  animation state share its clip, so a second activity entered partway through
  meets the moment where the clip already is. Entering a non-looping clip that
  has passed the moment fires nothing; a looping clip fires at its next pass.
- **Interruptions cancel it.** A knockback launch, or a [flinch](#flinches),
  cancels the moment for that entry.
- **A gun starts firing at the moment.** Its later shots keep the weapon's
  own timing.
- **An event with an `end` is a span.** A strike hits through all of it. A gun
  starts at its beginning.
- **`at` holds the attack's turn from entry,** as `attackTurn` would, so the
  attack budget is asked before the swing plays. An explicit `attackTurn` for
  the same attack is allowed; one for another attack fails load.
- **A missing event warns.** If the clip lacks the event, or the state's clip
  did not resolve, the engine warns once and the attack fires as without `at`,
  once in that entry. A stance's release gets [one try](#whiffs) instead, on its
  first tick.

Load rejects `at` on a selector row's action, since a row plays no animation of
its own. An event name starts with a letter or underscore and holds only
letters, digits and underscores; any other `at` fails load.

#### Several hits in one clip

Give `at` a list, and the attack fires at each event in it. Here a claw strikes
three times as the arm sweeps across the body. Every strike covers the whole
`arc` ahead, wherever the arm is by then:

```typescript
const rake = defineStrike({ arc: 90, reach: 1.8, damage: 2 });
const claw = defineAttack({ strike: rake, cooldownMs: 500 });

const activity = {
  animation: "attack_claw",
  action: { attack: claw, at: ["hit_right", "hit_front", "hit_left"] },
};
```

In Luau, `at = { "hit_right", "hit_front", "hit_left" }`. A stance's
`release.at` takes a list too.

- **Each event is a swing of its own,** with its own attack sound, so one body can
  be hit once per event: whoever stands through all three takes 6 here. Someone
  who steps in for the second takes 4.
- **They fire in the clip's order,** whatever order the list has. Two on one tick
  both hit.
- **A later event ends the window of the one before,** and so does the next pass
  of a `repeat`. A strike whose own `window` opens only after the next event never
  hits there, and the engine warns.
- **One turn, one target and one cooldown cover them all.** A strike's cooldown
  runs from the first event it swings at, so keep `cooldownMs` below the time from
  one attack's first event to the next one's. A gun's runs from its last shot.
- **A release lasts until its last event,** and `repeat` plays every event on
  each pass.
- **A gun fires at each event** it can, as it does on each pass of a `repeat`.
- **An event the clip lacks** warns once, and the others still fire. A clip with
  none of them is [a missing event](#firing-at-a-clip-event), as above.

Load rejects an empty list, a name listed twice, `false` in a list, and more
than 16 events.

### Evaluation rules

These are the rules you cannot author a graph without.

1. **Outer scope first.** At every active level, `"*"` rows precede the active
   child's source-keyed rows. The first true row wins; an outer route can preempt
   a committed nested phase.
2. **Entry seats a full initial descent.** Entering a composite immediately
   enters every nested graph at `initial`; no tick observes an unseated nested
   graph. An entered activity's own rows begin on the following tick, so even a
   zero-ms phase is visible for at least one tick.
3. **Restart on entry.** Re-entering a composite restarts nested graphs at their
   initials. Descendant timers and attack-fire counters reset before entry fire.
4. **Guards run every eligible tick.** A hand-written window is authored with
   `brain.timeInActivityMs.ge(400)`. The timer belongs to the activity whose rows
   are being evaluated, and the exit fires on the first eligible tick. The rows
   a stance generates also wait on the engine: a strike for its turn, a hold
   for its hidden release time, a release for its moment. Every `"*"` and outer
   row, and every row you write to an activity or stance, still runs every
   tick, except that a [flinch](#flinches) holds back rows into an attack.
5. **The aggro gate skips evaluation.** When disarmed, it forces root `initial`
   and clears steering, as soon as [a swing under way](#a-swing-is-committed)
   has ended. Until then your rows run as usual. Re-arming resumes ordinary
   evaluation.

### Noticing and tick rates

An enemy runs at one of three tiers, chosen on the host every fixed tick:

| Tier | Who | Decides (acquisition, guards, selectors, combat slot) | Acts (steering, attacks, clips, facing) |
|------|-----|------|------|
| Engaged | has a target, perceived or not | 15 times a second | every tick |
| Idle | perceived by a player, `alwaysActive`, or recently disturbed; no target | 15 times a second | every tick |
| Dormant | no player can perceive it, no target, not `alwaysActive` | every 2 s | its whole tick twice a second |

- **Perceived** means the enemy stands in a cell some player's cell can see, or within the level's AI wake lead of one (`ai_wake_lead` on worldspawn, default 16 m). Armed ghost links count as seeing through.
- **Decides land on the decide tick.** Transition rows, `move` and `offense` selectors, a hold's release, a release's exit and `animationDone` all evaluate on decide ticks, so they can land up to one interval (about 67 ms) after the moment they become true. Acting between decides follows the last decide's choices.
- **Moving between tiers.** An enemy moves up on the tick it becomes perceivable, gains a target, is hit, or has its aggro gate opened, with no catch-up movement. It moves down only after 2 s with none of those.
- **Noticing.** An enemy without a target notices each candidate through its `awareness`: a candidate seen on two checks in a row fills its meter by the time between the checks over `fillMs`; a first sighting fills nothing, so a reveal or a teleport into view still gives a slow first notice. The first meter to reach full is acquired (a retaliation-ranked attacker first, then the candidate the enemy selected on its previous check, then the nearest), and the others clear. A hit from an attacker fills that attacker's meter at once. Closing the aggro gate empties every meter. An enemy that already has a target ranks its candidates on each check and may switch, but [never in the middle of an attack](#an-enemy-keeps-its-target-through-an-attack); a switch empties the other meters.

### `@brain.*` guard inputs

A behavior guard binds against a fixed, read-only **brain** namespace. Import
`brain` from `"postretro"` and use its properties as operands; each is the
pre-wrapped input leaf for the matching `@brain.*` name. `brain.hasTarget` is
the sole authoritative presence test: with no target, every target-side fact
below reads its type's zero and `brain.targetDied` reads `false`. The lone
exception is `brain.targetDistance`, which keeps its `1e9` sentinel.

| `brain` property | `read` name | Type | Meaning |
|------------------|-------------|------|---------|
| `brain.hasTarget` | `@brain.hasTarget` | `boolean` | Whether the enemy has a selected target this tick. |
| `brain.targetVisible` | `@brain.targetVisible` | `boolean` | Engine's shared, debounced line-of-sight verdict for the selected target. Level geometry blocks it, and so does a mover where it stands, unless the texture there passes sight, as [fences and glass](level_design.md#fences-grates-and-glass) do by default. So a closed opaque door hides the target, and a shut gate or glass door does not. `false` with no target; independent of range, cooldown, and facing. It is the eye's verdict, which perception and the engine fire gate share; the fire gate also tests the gun's near path and whether the sightline passes shots, so it can read `true` through glass while every attack is held (see `attacksHeldInActivity`). |
| `brain.targetDistance` | `@brain.targetDistance` | `number` | Distance to the selected target in metres, along the ground — or the `1e9` no-target sentinel. It ignores height, where an attack's `queueRange` does not. **Read the trap below before using it.** |
| `brain.timeInActivityMs` | `@brain.timeInActivityMs` | `number` | Milliseconds since the activity whose transition rows are being evaluated was entered. Scope-relative in nested graphs; resets on entry. A stance's pose counts as one activity, so it keeps running from rest to hold and back. |
| `brain.attackCooldownMs` | `@brain.attackCooldownMs` | `number` | Milliseconds left on the active named attack cooldown; `0` when no action is active or the entry has elapsed. |
| `brain.acquisitionDue` | `@brain.acquisitionDue` | `boolean` | True on the enemy's decide ticks, where the engine checks acquisition: 15 times a second while it is in view, engaged, `alwaysActive` or recently disturbed, every 2 s while it is dormant. Guards run only on decide ticks, so on any tick a guard sees it reads `true`; kept for graphs written against the retired distance stride. |
| `brain.awareness` | `@brain.awareness` | `number` | The enemy's highest awareness of any candidate, `0` to `1`; `1` once it has a target. A guard reads the value this decide's acquisition check produced, so `brain.awareness.ge(0.5)` can turn the enemy to look before it acquires. |
| `brain.health` | `@brain.health` | `number` | The enemy's current hit points. |
| `brain.maxHealth` | `@brain.maxHealth` | `number` | The enemy's maximum hit points. |
| `brain.targetHealth` | `@brain.targetHealth` | `number` | The selected target's current hit points, or `0` with no target or no health component. Meaningful only when `hasTarget` is true. |
| `brain.targetMaxHealth` | `@brain.targetMaxHealth` | `number` | The selected target's maximum hit points, or `0` with no target or no health component. Meaningful only when `hasTarget` is true. |
| `brain.targetDied` | `@brain.targetDied` | `boolean` | Whether the selected target's death sweep latch has fired; `false` with no target or no health component. Meaningful only when `hasTarget` is true. |
| `brain.distanceFromAnchor` | `@brain.distanceFromAnchor` | `number` | XZ distance in metres from this brain's spawn-time home anchor. Always meaningful, including with no selected target. Use it for an authored leash or retreat; it is not an engine leash field. |
| `brain.targetHostile` | `@brain.targetHostile` | `boolean` | Whether the selected target is hostile; `false` with no target. Use this durable authored fact to stand down a retained target that turns friendly. |
| `brain.targetReachable` | `@brain.targetReachable` | `boolean` | Cached verdict from the gated, ground-aware route query (`nav::find_path_from`) for the selected target; `false` with no target or on maps without a navmesh. The route is by this enemy's own [`slopes`](#an-enemys-movement-block), so two enemies can read different answers for one target. It answers for walking the navmesh, so it says nothing of a shot, a jump or a fall that would reach the target. It reads door state: `false` while a door docked at a waypoint cuts the only route, `true` again once the door leaves. See [Doors and `targetReachable`](#doors-and-targetreachable). |
| `brain.attacksFiredInActivity` | `@brain.attacksFiredInActivity` | `number` | Successful action fires since the activity whose rows are being evaluated was entered. Scope-relative. A fire becomes visible to guards on the next tick. |
| `brain.attacksHeldInActivity` | `@brain.attacksHeldInActivity` | `number` | Attacks held since the activity whose rows are being evaluated was entered, for either of two reasons: something blocks the gun's near path, or, at any distance and for a strike too, the sightline crosses a surface that passes sight and stops shots, such as glass. It counts a clip moment that whiffed on either, a burst shot skipped on a blocked near path, or an attack with no clip moment when it becomes held (counted once per hold, and again at each activity entry while still held). A launched shot or a swing that starts ends that attack's hold. Scope-relative; visible to guards on the next tick. An eye-sight failure, a missing muzzle, a shot withheld while the enemy is [not aiming](#when-an-enemy-is-not-aiming), and an obstacle past the near distance that leaves the sightline clear count nothing. Host-only. |
| `brain.timeSinceDamageMs` | `@brain.timeSinceDamageMs` | `number` | Milliseconds since this enemy last took damage. A never-hit brain reads the `1e9` no-memory sentinel; a landed hit resets it to `0`, then later AI ticks age it back to that sentinel. |
| `brain.timeSinceTargetVisible` | `@brain.timeSinceTargetVisible` | `number` | Milliseconds since the selected target was last visible. A never-seen brain reads the `1e9` no-memory sentinel; a visible target resets it to `0`, then later AI ticks age it back to that sentinel. |
| `brain.distanceToLastKnown` | `@brain.distanceToLastKnown` | `number` | XZ distance in metres to the remembered last-known target position, or the `1e9` no-memory sentinel. A bare `gt`/`ge` is true with no memory, so pair an investigate-distance guard with recent sight, or with both recent damage and `damageSourceKnown`. |
| `brain.damageBearing` | `@brain.damageBearing` | `number` | Signed XZ yaw in radians from this enemy's visual `+Z` forward toward the attacker that landed its most recent damage. `0` is ahead and the two sides have opposite signs. Meaningful only when damage is recent **and** `damageSourceKnown` is true. |
| `brain.damageSourceKnown` | `@brain.damageSourceKnown` | `boolean` | Whether the most recent damaging hit supplied an attacker world position. Pair it with damage recency before treating shared last-known-position memory or bearing as belonging to that hit. |
| `brain.hasAttackTurn` | `@brain.hasAttackTurn` | `boolean` | Whether the enemy holds an attack turn for any attack, as of the previous tick: it reads `true` from the tick after the grant. See [Attack turn reads](#attack-turn-reads) for `attackTurnHeld` and `attackTurnFree`. |
| `brain.animationDone` | `@brain.animationDone` | `boolean` | Whether the animation the active activities play has played through: `true` from the tick after a non-looping clip reaches its end, so an event on the clip's last tick fires first. Always `false` on a looping animation, and `true` when the animation's clip did not load. A [flinch](#flinches) starts the clip over: it reads `false` until the clip has played through once more. It is one value for the whole enemy: parent and nested rows read the same answer, unlike `timeInActivityMs`. |
| `brain.activityRoll` | `@brain.activityRoll` | `number` | A roll, uniform in [0, 1), drawn when the activity whose rows are being evaluated was entered and fixed until it is left. Scope-relative like `timeInActivityMs`: each level, and its selectors, read their own roll, and every row at one level reads the same value: rows guarded `brain.activityRoll.lt(0.3)`, then `.lt(0.6)`, then nothing split one draw three ways. A stance's pose keeps one roll from rest to hold. Only the host draws it, from a seed per placement, so a replay draws the same rolls. |
| `brain.damageInActivity` | `@brain.damageInActivity` | `number` | Points drained from this enemy's defense layers and health since the activity whose rows are being evaluated was entered, from every damage source, `applyDamage` included. Scope-relative; resets to `0` on entry. A stance's pose keeps one sum from rest to hold. Suits a short activity: over a long chase it only grows. |

Plus one open namespace: `state("name")` reads the per-entity state field `name`
as a number (`@state.name`). Impact policies and reactions write these fields;
guards only read them. A field this entity never had reads `0`. This is the seam
for a number a script keeps on an enemy, such as an alarm level: an
[impact policy](#impact-policies) writes it with
`impact.target.setState("alarm", 1)`, and a row guarded on
`state("alarm").ge(1)` reads it on the enemy's next decide. Nothing clears a
field but another write. To move an enemy to another activity for a while,
apply a marker status and guard the row on `hasStatus(h)` instead: it runs out
by itself, or a script clears it (see
[Staggered activities](#staggered-activities)). To answer damage taken, read
`brain.damageInActivity` or give a stance a `breakOn`; it counts every hit,
needs no policy and clears itself on entry.

Reading any other name is a load error.

### Attack turn reads

Three guard reads report an enemy's attack turns (see
[Attack tokens and budgets](#attack-tokens-and-budgets)). All three read the
previous tick, so each reads `true` from the tick after a grant, never the same
tick.

| Read | Type | Meaning |
|------|------|---------|
| `brain.hasAttackTurn` | `boolean` | `true` while the enemy holds an attack turn for any attack. |
| `attackTurnHeld(attack)` | `boolean` | `true` while the enemy holds a turn for `attack`, one of its archetype's attacks. |
| `attackTurnFree(attack)` | `boolean` | `true` when a request for `attack`, one of its archetype's attacks, would be granted now against the previous tick's counts and reservations, leaving out the enemy's own pending request. |

`attackTurnFree` is `false` with no target, and `false` for an attack that
shares a token with a turn the enemy already holds. It is also `false` for an
attack that draws tokens while the enemy already holds its maximum of 4 drawn
turns. It predicts a grant; it does not take one. `brain.hasAttackTurn` is a
property of `brain`. `attackTurnHeld` and `attackTurnFree` are functions
taking an attack handle: TypeScript imports them from `"postretro"`, and Luau
data scripts call them as globals. Anything but an attack handle throws at the
call. Naming an attack the archetype does not declare fails load (see
[Load errors](#load-errors)).

```typescript
import { attackTurnFree, brain, defineAttack } from "postretro";
import { enemyRifle } from "./weapons"; // the weapon's `defineEntity` value

const shoot = defineAttack({ weapon: enemyRifle, standoffDistance: 6 });

// A waiting activity leaves for the firing one once a `shoot` turn is free.
const waiting = { animation: "idle", motion: "hold" };
const transitions = {
  wait: [{ to: "fire", when: attackTurnFree(shoot).and(brain.targetVisible) }],
};
```

A row that strikes from a stance asks for its own turn, so these reads are for
hand-written cycles.

### Stances

An enemy warns of a strike by taking a **stance**: a held pose. Several
attacks may begin in one stance, so the pose tells the player what kind of
threat is coming, while the exact strike, and when it lands, stay hidden. You
declare stances and the attacks that begin in them; load turns each into
activities, rows and engine gates. A stance with only an `animation`, and an
attack with only its engine fields, a `beginningStance` and a `release`, make
a fair cycle with no timing to measure.

```typescript
import { brain, defineAttack, defineStance, defineStrike } from "postretro";
import { heavy, melee } from "./budget"; // the tokens declared above

// Poses. Each is named by its binding: "overhead", "coil", "bellow".
const overhead = defineStance({
  animation: "smash_windup", // the held pose names the threat
  sound: "brute/stance_overhead", // played once per entry of the pose
  holdMs: [500, 1200], // release time drawn per strike, hidden from guards
  breakOn: { damage: 25, to: "flinch" }, // rest and holds
});
const coil = defineStance({ animation: "swipe_windup" });
const bellow = defineStance({ animation: "roar" });

// Strikes: what each attack hits.
const slamStrike = defineStrike({ arc: 140, reach: 3.5, damage: 14 });
const sweepStrike = defineStrike({ arc: 180, reach: 3.5, damage: 8 });
const lungeStrike = defineStrike({ arc: 60, reach: 3.5, damage: 10 });
const chargeStrike = defineStrike({ arc: 120, reach: 2.5, damage: 18 });

// Attacks. Two begin in `overhead`: same pose, different hit.
const slam = defineAttack({
  draws: [melee.with({ cost: 2 }), heavy],
  strike: slamStrike,
  cooldownMs: 1800,
  beginningStance: overhead,
  endingStance: coil, // lands coiled, ready to lunge
  release: { animation: "smash_strike", at: "hit" }, // the default recover runs the clip out
});
const sweep = defineAttack({
  draws: [melee],
  strike: sweepStrike,
  cooldownMs: 1200,
  beginningStance: overhead, // ends back in `overhead`
  release: { animation: "swipe_strike" }, // fires at its clip's `hit` by default
});
const lunge = defineAttack({
  draws: [melee],
  strike: lungeStrike,
  cooldownMs: 1500,
  beginningStance: coil,
  release: { animation: "swipe_strike", at: "hit" },
});
const charge = defineAttack({
  draws: [heavy],
  strike: chargeStrike,
  queueRange: 12, // roars from this far out
  standoffDistance: 1.5, // runs in well past its reach
  cooldownMs: 4000,
  beginningStance: bellow,
  release: { animation: "run", motion: "chaseTarget", speed: 2, ms: 1500, at: false }, // hits once in reach
  recover: { animation: "idle", ms: 600 }, // required after a moving release
});

// The `offense` layer of an `engage` composite. The behavior has every attack
// its rows strike.
offense: {
  initial: "approach",
  activities: {
    approach: { animation: "walk" },
    flinch: { animation: "flinch", motion: "hold" },
  },
  transitions: {
    approach: [
      { to: overhead, when: brain.targetDistance.le(3.5) }, // take the pose
      { to: bellow, when: brain.targetDistance.ge(8) },
    ],
    // Rows out of each rest. A row to an attack also waits for its turn and its range.
    overhead: [
      { to: slam, when: brain.activityRoll.lt(0.5) }, // one roll per entry of the pose
      { to: sweep },
      { to: "approach", when: brain.targetDistance.gt(4.5) },
    ],
    coil: [
      { to: lunge },
      { to: "approach", when: brain.timeInActivityMs.ge(800) },
    ],
    bellow: [
      { to: charge },
      { to: "approach", when: brain.timeInActivityMs.ge(1500) },
    ],
    flinch: [{ to: "approach", when: brain.timeInActivityMs.ge(450) }],
  },
},
```

Each `animation` names a state the archetype's mesh declares. Luau passes each
name and writes guards with method calls:

```lua
local overhead = defineStance("overhead", {
  animation = "smash_windup",
  sound = "brute/stance_overhead",
  holdMs = { 500, 1200 },
  breakOn = { damage = 25, to = "flinch" },
})
local slam = defineAttack("slam", {
  draws = { melee:with({ cost = 2 }), heavy },
  strike = defineStrike("slamStrike", { arc = 140, reach = 3.5, damage = 14 }),
  cooldownMs = 1800,
  beginningStance = overhead,
  endingStance = coil,
  release = { animation = "smash_strike", at = "hit" },
})

-- In `transitions`:
overhead = {
  { to = slam, when = brain.activityRoll:lt(0.5) },
  { to = sweep },
  { to = "approach", when = brain.targetDistance:gt(4.5) },
},
```

#### Stance options

| Option | Type | Default | Meaning |
|--------|------|---------|---------|
| `animation` | `string` | required | The state the pose holds. A non-looping windup cut with `--trim` holds its last frame. |
| `sound` | `string` | none | Sound key played at the enemy each time it takes the pose. Moving between the rest and its holds plays nothing more. |
| `holdMs` | `number` \| `[min, max]` | `[400, 1000]` | How long the pose holds before an attack releases, in milliseconds. Each attack draws its own time in the range. |
| `breakOn` | `{ damage, to }` | none | Leaves the pose for the sibling activity `to` once `damage` points have landed in it. See [Breaking a pose](#breaking-a-pose). |

#### Attack fields for a stance

An attack that begins in a stance adds these to its engine fields:

| Field | Type | Default | Meaning |
|-------|------|---------|---------|
| `beginningStance` | `Stance` | none | The pose the attack starts from. Requires `release`. |
| `endingStance` | `Stance` | `beginningStance` | The pose it rests in once its recovery ends. A slam can land coiled, ready for a lunge. |
| `release` | `{ animation, at?, ms?, motion?, speed?, repeat? }` | required with `beginningStance` | The part of the attack that swings or fires. |
| `recover` | `{ animation, ms? }` | holds the release's state | The recovery after it. |

- **`release.animation`** plays the attack's own state. It cannot be the
  beginning stance's state: that clip's time would include the wait in line,
  so the attack would whiff whenever the wait ran long.
- **`release.at`** names the clip event the attack fires on. Omitted, it is
  `hit` when the clip carries one, so a strike lands with the fist unasked. A
  `hit` with an `end` is a span, and the strike hits through all of it. A list
  fires it at [each event](#several-hits-in-one-clip).
  Otherwise, and with `at: false`, the release fires on the first tick from
  its entry that its target is in reach, in sight and ahead of it, as a
  charge does.
- **A release lasts until its moment,** the last one of a list. Its own rows wait
  until the moment has fired or whiffed. With no moment it lasts until its clip plays through
  once, one pass of a loop. `release.ms` only holds it longer; no `ms` makes an
  attack miss.
- **`release.repeat`** plays the clip that many passes back to back, a whole
  number from 1 to 8 (default 1), and strikes on each pass at its moment, or at
  each of a list.
  The release then lasts until its last pass has played, not just until its
  last moment. One turn and one cooldown cover every pass: a later pass never
  waits on the cooldown an earlier one started, each pass's first hit restarts
  it, and so it runs from the last pass. A [flinch](#flinches) cancels the passes left. A repeating
  release plays a looping state (`loop: true`), since a client replays each
  pass from the state alone; it cannot use `at: false`, which has no moment
  to strike at each pass, and it needs a `recover` with its own `animation`,
  or the recover would keep looping the strike, so the recover's `animation`
  cannot be the release's own. It stands still (`motion` left out or
  `"hold"`): a moving release restarts its clip on each change of direction,
  so its passes would not keep time. A clip with no moment to time, such as a
  defaulted `hit` the clip lacks, strikes once, and a pass (the clip's length
  over its `playbackRate`) shorter than one 1/60 s game tick makes a gun whiff
  the passes between, since it starts at most once a tick; each warns once when
  the clips load. The
  enemy keeps its turn and its target for every pass. If the target dies or
  leaves the game partway, the passes left still swing at whoever stands
  there; a gun with no one to aim at whiffs them. Its loop
  starts at the clip's beginning on entry, on the host and every client,
  rather than at the enemy's own offset into the loop, so the first pass
  follows on from the held tell and strikes on that pass. `repeat` is a Luau
  keyword: write the key as `["repeat"] = 3`.
- **`release.motion`** is `hold` (the default), `chaseTarget`, `strafe`,
  `reposition` or `leap`, and `release.speed` multiplies `moveSpeed`; for
  `leap` it is the top speed (see [Combos and leaps](#combos-and-leaps)). A moving release
  needs a `recover` with its own `animation`, since a recover without one
  holds the release's state and its stride would play in place. Its stride follows its speed against the
  state's `travelSpeed`. `release.at: false` with a fast `chaseTarget` makes a
  charge that hits as it arrives: the example's charge runs from up to 12 m
  away and strikes on the first tick its target is within 2.5 m.
- **`queueRange`** lets a moving attack start farther out than it hits. A
  row to the attack waits in line while the target is within `queueRange`,
  and its strike lands only within its own `reach`: a leap that has not closed
  the gap by its moment swings at the air. Its combat slot
  (`engagementRadius`, `standoffDistance`) still defaults from the reach, so a
  leaper settles at hitting distance.
- **`recover`** omitted holds the release's state until its clip plays
  through or 600 ms pass, whichever comes first, so a looping release still
  recovers. An authored `recover` lasts its `ms`; without one it leaves the
  same way, on its own clip.

Every activity a stance generates stands still (`motion: "hold"`), whatever
its level's motion, except a release given a `motion`.

#### Combos and leaps

A combo holds one tell, then throws several quick hits under one turn. Give
the release a looping state at a fixed `playbackRate` and a `repeat`:

```typescript
const cock = defineStance({ animation: "punch_windup", holdMs: 666 });
const quickJab = defineStrike({ arc: 90, reach: 2.5, damage: 5 }); // per jab
const combo = defineAttack({
  draws: [melee],
  strike: quickJab,
  cooldownMs: 2500, // runs from the last jab
  beginningStance: cock,
  release: { animation: "jab_combo", repeat: 3 }, // three jabs, each at the clip's `hit`
  recover: { animation: "idle" }, // a looping release needs its own recover state
});

// In the archetype's mesh:
animations: {
  jab_combo: { clip: "jab_quick", loop: true, playbackRate: 2.5 }, // an 800 ms clip, 320 ms a jab
},
```

In Luau the release is `{ animation = "jab_combo", ["repeat"] = 3 }`.

A leap starts from farther out than it hits. `queueRange` lets the tell wait
in line from there. `motion: "leap"` closes the gap while the strike plays,
and the hit lands at its moment only within the strike's `reach`:

- On takeoff the leap picks a **landing spot**: `standoffDistance` short of
  where the target stands, on the line between them. It does not re-aim
  after that. A target that moves off the spot is missed at the moment, and
  the leap still ends. A spot over a drop, off the walkable floor, or on a
  slope this enemy would not route over, moves to the nearest ground on that
  line that it would, toward the target first. If the line has none, the leap
  warns once and stands.
- It flies there to **land at the moment** (`at`, by default `hit`). Each
  tick it sets its speed from the path left and the time left, so a near and
  a far leap both land on time, and a tick lost to a corner is made up. It
  follows a route to the spot by the enemy's own
  [`slopes`](#an-enemys-movement-block). With no such route it stands.
- `release.speed` is its **top speed**, times `moveSpeed`. Omitted, it is
  the nearest enclosing activity's `speed`, else 1×. A spot too far to
  reach by the moment at that speed is not reached, and the strike misses.
  Reach is about `speed × moveSpeed × (moment − 0.05 s)`: from a standstill
  it takes about 1/8 s to reach top speed.
- It lands early only if it reaches the spot first, and then stands there
  until the moment. From the moment on it stands, even short of its spot.
- Crowding and getting unstuck push a leaper at its `moveSpeed`, not its
  top speed.
- A leap needs one moment to land by: it rejects `at: false`, a list of more
  than one event, and a `repeat` above 1. If its clip lacks the defaulted `hit`, it flies at its top speed
  and warns once. If its clip lacks an event named by `at`, the moment
  resolves on the release's first tick, so the leap stands.

Play the airborne clip on a state that does not rate-scale, so its hit keeps
its time however fast the leap moves:

```typescript
const crouch = defineStance({ animation: "smash_windup", holdMs: 666 });
const pounce = defineStrike({ arc: 140, reach: 3, damage: 20 }); // the hit
const leap = defineAttack({
  draws: [heavy],
  strike: pounce,
  queueRange: 50, // the tell waits in line from 50 m
  standoffDistance: 1.5, // lands 1.5 m short of the target
  cooldownMs: 6000,
  beginningStance: crouch,
  // Lands at `hit`, 1.2 s in, at up to 14 × 3 m/s = 42 m/s: about 48 m.
  release: { animation: "leap_strike", motion: "leap", speed: 14 },
  recover: { animation: "smash_recover" },
});

// In the archetype's mesh:
animations: {
  leap_strike: { clip: "jump_attack", scaleWithSpeed: false }, // 1x however fast it moves
},
```

Key the approach row by distance, so the leap is the long-range choice:
`{ to: crouch, when: brain.targetDistance.le(50) }`.

#### Rows to stances and attacks

- **`{ to: overhead }` takes the pose.** It enters the stance's **rest**, which
  holds the pose and no attack turn. A level's `initial` may be a stance.
- **Key the rest's rows by the stance's name,** as for any activity. A rest
  needs a way out: a row of its own, or a `"*"` or outer-level row to
  somewhere else (a `"*"` row into the stance itself is skipped). Its
  `breakOn` row does not count, since an enemy nobody shoots would hold the
  pose forever.
- **`{ to: slam }` attacks.** It is legal only in the rows of the rest of
  `slam`'s `beginningStance`.
- **A row to an attack waits in line.** It passes once the attack's turn is
  held, the target is within the attack's `queueRange` (the strike's reach,
  when it declares none), the attack is off cooldown, and its `when` passes. While its `when`, range
  and cooldown pass, the resting enemy asks for the turn and keeps the pose.
  It asks for one attack at a time, the first such row in order, and keeps its
  place in line when the request moves to another row or when it leaves the
  rest and returns on the same target. A costly attack is never starved by
  cheaper ones sharing its tokens. See
  [Attack tokens and budgets](#attack-tokens-and-budgets).
- **Height counts for the row, not for your guard.** `queueRange` is measured in
  three dimensions, as the swing is, so an enemy under a catwalk holds its pose
  and never swings at the air. `brain.targetDistance` is measured along the
  ground and ignores height. A wind-up you write yourself on
  `brain.targetDistance` still starts under that catwalk.
- **`when` is optional** on every row, not only these: omitted, the row is
  always enabled.
- A level gains only the rests its rows and `initial` reach, directly or as an
  attack's `endingStance`, and the attacks their rows reach. A level that
  targets no stance gains nothing.

#### What an attack from a stance does

Load expands each stance a level reaches, and each attack that starts from it,
into activities named for traces and debugging:

| Activity | Name | What it does |
|----------|------|--------------|
| Rest | `<stance>` (`overhead`) | Holds the pose. Holds no turn; the enemy waits in line here. |
| Hold | `<attack>_<stance>` (`slam_overhead`) | Holds the same pose, holding the attack's turn. Releases once the pose has lasted the attack's hidden release time. |
| Release | `<attack>_release` (`slam_release`) | Plays the attack and fires at its moment. Committed: it has no break row. |
| Recover | `<attack>_recover` (`slam_recover`) | Recovers, then enters the `endingStance`'s rest, where the turn ends. |

Never name these in a string: a string `to` or `initial` naming one, and an
authored activity sharing a name with one, fail load. Every chain lands in a
rest, so no turn is held across a chain or a repeated attack.

- **The release time is hidden.** Each hold draws its time from `holdMs` on
  entry. The draw is separate from `brain.activityRoll`, and no guard reads it,
  so branching on the roll in a rest never leaks which attack is coming, or
  when. Only the host draws it.
- **The tell keeps its target.** From the hold to the end of the recovery, the
  enemy [switches to no other](#an-enemy-keeps-its-target-through-an-attack). A
  target that leaves the game sends a hold back to its rest.
- **The release is committed.** Damage does not break it, and a closed aggro
  gate [waits for its swing](#a-swing-is-committed). The level's `"*"`
  rows and outer levels' rows still leave it, before its own rows, as they do
  every activity: a `"*"` row to a stance abandons an attack in progress, and
  one that passes on the moment's tick wins, so nothing fires.
- **The enemy stays engaged** from the rest through the recovery, as it does
  under an engaging activity: it keeps a target and faces it, so an attack
  outside an `engage` composite still lands.

#### The pose

A stance's rest and its holds are one activity to the engine. Moving between
them restarts no clip, plays no second stance sound, and carries
`brain.timeInActivityMs`, `brain.activityRoll` and `brain.damageInActivity`
across. A hold releases once the pose, not the hold, has lasted its time, and
`breakOn` counts every hit in the pose, so steady chip fire on a waiting enemy
eventually breaks it. Entering the pose from outside starts all of that fresh.
A `"*"` or outer row into the pose the enemy is already in is skipped, as a row
to the current activity always is; the release and recover are outside the
pose, so such a row leaves them.

#### Breaking a pose

`breakOn: { damage, to }` adds a row to the rest and every hold, ahead of
their other rows, that leaves for the sibling activity `to` once
`brain.damageInActivity` in the pose reaches `damage`. It wins over a granted
strike and a due release on the same tick. Damage taken in `to` does not
carry into the activity it resumes. The same guard breaks any short
activity, such as an aim:
`{ to: "flinch", when: brain.damageInActivity.ge(25) }`. Over a long chase the
sum only grows, so keep it for short activities.

`to` is an ordinary activity you write. It can be a short reaction, or a
knockdown that declares [`staggered`](#staggered-activities).

A script's animation switch interrupts a release or its recover as a
[flinch](#flinches). The enemy then enters the `endingStance`'s rest, playing
the stance sound, and never replays the strike or enters its recover.
`release.ms` no longer holds it, and `"*"` and outer rows still leave at once,
except rows into an attack.

#### Whiffs

The queue makes a tell a promise: a strike never starts without its turn and
never meets its own cooldown. The player can still make it miss. A whiffed
release still starts its attack's cooldown, as a hit would: the enemy
committed, so it does not throw the same strike again at once. A release cut
short by a flinch or a staggered activity is the exception: it starts no
cooldown, even after its moment whiffed. One cancelled by a knockback launch
counts as a whiff.

**A strike swings whether or not it will hit.** At its moment it goes off and
hits whoever is in reach and in its arc. Step back, step round or put a wall
between you, and the same swing hits nothing. If someone else stands there, it
hits them. With no moment, as with `at: false`, it waits for a target in reach,
and leaves without swinging if none comes.

With a list of events, each is a chance of its own: a release that misses one can
still fire at the next, and whiffs only if it fires at none. A release fires
nothing at its moment when:

- **the attack is held:** glass stands between the enemy and a target it sees,
  or cover stands at the gun (see `brain.attacksHeldInActivity`);
- **a gun has no shot:** its target is out of range, out of sight or gone, or
  the enemy is not facing it;
- **a moving release changed direction before its moment.** A moving enemy
  plays its directional state (`run_left`, `run_backward`) and restarts its
  clip on each change. A moment the clip has not reached within one pass of
  the clip, counted since the release began, whiffs, and the release leaves.

A named `at` the clip cannot time, because every event it names is missing or
the clip did not load, warns once and resolves on the release's first tick: it fires if
its gates pass then.

#### The co-op floor

A tell a remote player cannot see is no tell. The **co-op floor** is 400 ms:
the 250 ms a client's view of an enemy can trail the host, which is the
ceiling of its interpolation buffer, plus a 150 ms budget to read the pose and
react. An omitted `holdMs` starts at it, `[400, 1000]`. An authored `holdMs`
whose minimum is below it loads with one warning naming the stance, for a
stance that at least one attack strikes from. It is a
default and a warning, not a guarantee.

The floor leaves out network transit, which has no bound at load. On top of
the delay it covers, a client sees a stance about half a round trip plus one
snapshot late. Clients do not predict enemies. For players on slow links,
hold tells longer than the floor.

#### Stance and attack load errors

Each of these fails load and names the key path:

- a string, `nil`, or a handle of the wrong kind where an attack or stance
  handle belongs, including the retired name-keyed `attacks` map; in Luau, a
  misspelled global fails at its read, naming it;
- two handles of one name that declare different things;
- `beginningStance` without `release`; `release`, `recover` or
  `endingStance` without `beginningStance`; a moving `release` without
  `recover`;
- a release whose `animation` is its beginning stance's state;
- `release.at` that is not an event name (a letter or underscore, then
  letters, digits and underscores), a list of 1 to 16 different ones, or `false`;
- `release.motion` other than `hold`, `chaseTarget`, `strafe`,
  `reposition` or `leap`; a `speed` of zero or below; a negative `ms`;
- `release.motion: "leap"` with `at: false`, a list of more than one event, or a
  `repeat` above 1;
- `release.repeat` that is not a whole number from 1 to 8; a `repeat` above 1
  with `at: false`, with a `motion` other than `hold`, without a
  `recover.animation`, with a `recover.animation` naming the release's own
  state, or on an animation state that does not loop (naming the attack and
  the state);
- an attack with neither `strike` nor `weapon`, or with both; a strike attack
  with no `cooldownMs`, or with a `mode`; a strike with no `reach` or `damage`;
- `damage`, `maxRange` or `damageType` on the attack itself: put them on its
  strike, as `damage`, `reach` and `damageType`;
- `queueRange` below the reach, non-finite, or beside a `weapon` that shoots;
- `holdMs` with a negative bound or a minimum above its maximum;
  `breakOn.damage` of zero or below; `breakOn.to` naming no activity at the
  stance's level, or one load generates; any non-finite value; an unknown key
  on a stance, `breakOn`, `release` or `recover`;
- a row to an attack anywhere but in its beginning stance's rest, or to an
  attack with no `beginningStance`;
- a rest with no way out; rows keyed by a stance that no row or `initial` at
  that level reaches;
- an activity, a string `to` or an `initial` that names an activity load
  generates, or two stances and attacks whose generated names collide;
- the engine-only fields `pose`, `queue`, `afterMoment`, `atDefault`,
  `releaseAfter`, `restExits`, `flinchTo` and `passes`;
- the stance option `stance`, which is reserved for crouching enemies and
  rejects until they are supported.

`attackTurnFree` and `attackTurnHeld` given anything but an attack handle
throw at the call. A row an `attacks` list drops logs one line naming it.

### Flinches

A script can switch a living enemy's animation, with `playAnim` in an impact
policy or a `setAnimationState` reaction. The switch is a **flinch**: a short
interruption that always ends by itself.

```typescript
export const hurt = defineImpactEvent({ tag: "enemy" }, (impact) => [
  { when: impact.target.healthAfter.gt(0), do: [impact.target.playAnim("pain")] },
]);
```

While it flinches, the enemy:

- stands still, and starts no attack and strikes nothing;
- loses the attack it was in. A hit still pending never lands, and the rest of
  a burst is canceled, its unfired shots unspent;
- asks for no attack turn, but keeps one it holds;
- holds back every row, `"*"` rows included, into an activity it could attack
  from: one with an attack `action`, one with an attack in an `offense` layer on
  it or around it, or one marked with an `attackTurn` the enemy is not already
  under. The row waits until the flinch ends. Every other row you wrote still
  leaves at once.

It ends when its clip has played through, or 600 ms of game time after the
first switch, whichever comes first. A later switch changes the clip but never
moves that limit, so steady fire cannot hold an enemy still. The enemy then
draws the animation of the activity it is in, from its start, and carries on
there; a release or
recover goes to its ending stance's rest instead (see
[Breaking a pose](#breaking-a-pose)). These also end it:

- entering an activity that draws an animation;
- death: the clip a script plays on a dead enemy stays drawn.

The 600 ms cannot be changed. For a longer reaction, or one that decides where
the enemy goes next, write an activity. Naming the state the enemy already
draws does nothing. A mesh without a `behavior` has no graph to return to, so
it keeps the state a script sets.

Because the activity's clip starts over, `brain.animationDone` stays false until
it has played through once more. If your policy flinches on every hit, steady
fire can hold a row guarded on `animationDone` shut. Give such an enemy a way out
guarded on `timeInActivityMs` or on its state as well.

A `playAnim` in the same policy as a heal depends on their order; see
[Impact policies](#impact-policies).

#### When an enemy is not aiming

An enemy fires a weapon only from a pose its behavior drew. It holds its fire:

- during a flinch;
- while a knockback has it in its airborne clip;
- on the tick it draws its own animation again after either;
- after its own switch to an activity's animation failed, until one succeeds.
  An enemy whose model never loads fires nothing, though its strikes still
  land.

`brain.attacksHeldInActivity` counts none of these. An enemy with no pose at
all, because its mesh declares no animations or its activity draws none, fires
from its eye.

### Staggered activities

`staggered: true` on an activity makes the enemy **staggered** while that
activity, or anything nested in it, is active. Use it for a knockdown, a stun,
or a pose held until a reveal. The enemy is alive: hits land, drain it and run
impact policies as usual.

```typescript
stunned: { animation: "dazed", motion: "hold", staggered: true },
```

- **Entering ends the attack in progress.** The rest of a burst is canceled,
  its unfired shots unspent, and the attack turn is freed. A release cut short
  starts no cooldown unless it had already struck.
- **It attacks nothing until it leaves.** An attack or `attackTurn` on an
  activity around this one does nothing meanwhile.
- **It keeps its target,** seen or not, so it can fight on when it gets up.
- **It does not turn to its target.** `facing` defaults to `"travel"`, which
  leaves a body that stands still facing the way it was. A `facing` on an
  activity around this one is ignored; one on this activity or inside it wins.
- **`motion` has no such default.** An activity without one takes the motion of
  the activity around it, so write `motion: "hold"` to keep the enemy in place.
- **A script's animation switch does nothing to it,** so a hurt clip played on
  every hit cannot restart its fall or its rise.
- **Your rows still outrank it.** `"*"` rows and rows of the activities around
  it are checked as always, and can take the enemy out early.

Any row can enter one. To send an enemy there from a hit or a level script,
apply a marker [status](#statuses) and guard the row on `hasStatus(h)`. The row
runs on the enemy's next decide: within about 67 ms, or 2 s for an enemy with no
target that no player can perceive (see [Noticing and tick rates](#noticing-and-tick-rates)).
A marker that runs out before then does nothing.

Load rejects, naming the field:

- an attack, a stance or an `attackTurn` anywhere inside a staggered activity;
- a `staggered` that is not a boolean.

Load warns when no row leads out of a staggered activity, since an enemy in it
could not fight back until it dies. A row of its own, a row of an activity
around it, and a `"*"` row beside either all count as ways out. A row back into
it, or between its own stages, does not. Load does not judge guards, so a
row that is never true still passes.

#### Holding an enemy in a pose

A script's animation switch lasts 600 ms at most on a living enemy. To hold an
enemy in a pose until a reveal, give it a staggered activity on a marker with
no `durationMs`, and clear the marker when the scene is over:

```typescript
// scripts/statuses.ts — listed in defineMod's `statuses`
export const posed = defineStatus({ damage: 0, tickMs: 100 }); // until cleared

// in the enemy's behavior
activities: {
  // idle, engage, ...
  pose: { animation: "guard", motion: "hold", staggered: true }, // loops
},
transitions: {
  idle: [
    { to: "pose", when: hasStatus(posed) },
    { to: "engage", when: brain.hasTarget },
  ],
  pose: [{ to: "idle", when: hasStatus(posed).not() }],
  // engage, ...
},

// in the level script; list both in setupLevel's `reactions`
const strikePose = defineReaction("levelLoad", npcs({ tag: "statue" }).applyStatus(posed));
const wake = defineReaction("statues.wake", npcs({ tag: "statue" }).clearStatus(posed));
```

```lua
local posed = Postretro.defineStatus("posed", { damage = 0, tickMs = 100 })
local isPosed = Postretro.hasStatus(posed)

-- in the enemy's behavior
activities = {
  -- idle, engage, ...
  pose = { animation = "guard", motion = "hold", staggered = true }, -- loops
},
transitions = {
  idle = {
    { to = "pose", when = isPosed },
    { to = "engage", when = brain.hasTarget },
  },
  pose = { { to = "idle", when = isPosed["not"](isPosed) } },
  -- engage, ...
},

-- in the level script
local strikePose =
  Postretro.defineReaction("levelLoad", Postretro.npcs({ tag = "statue" }):applyStatus(posed))
local wake =
  Postretro.defineReaction("statues.wake", Postretro.npcs({ tag = "statue" }):clearStatus(posed))
```

Leave the enemy's aggro gate open (`enabled_on_spawn` true, or left out). An
enemy whose gate is closed checks no rows, so it ignores the marker and stands
in its graph's `initial` until the gate opens.

### Recipe: poise and a knockdown

Hits add up to a poise total. At the limit the enemy falls, sits open to free
hits until a marker runs out, gets up and fights on. The engine has no poise
meter: the total, the limit and the reset are yours to change.

You need three clips: a fall that ends seated, a seated loop, and a rise that
starts seated. Declare their states in `components.mesh.animations`, and set
`loop: false` on the fall and the rise, because `brain.animationDone` never
holds on a loop:

```typescript
animations: {
  // idle, aim, ...
  knocked_back: { clip: "knocked_back", loop: false, interrupt: "snap" },
  sit_dazed: { clip: "sit_dazed", loop: true },
  get_up: { clip: "get_up", loop: false },
},
```

Then the marker, the graph and the policy:

```typescript
import { brain, defineImpactEvent, defineStatus, hasStatus } from "postretro";
import type { BehaviorActivities, BehaviorTransitions } from "postretro";

const POISE_LIMIT = 60;
// No damage: its duration is how long the enemy stays down.
export const broken = defineStatus({ damage: 0, tickMs: 100, durationMs: 2000 });

export const activities: BehaviorActivities = {
  idle: { animation: "idle", motion: "hold" },
  engage: { animation: "aim", motion: "hold", action: { attack: blast } }, // your own fight
  knockdown: {
    staggered: true,
    layers: {
      stages: {
        initial: "fall",
        activities: {
          fall: { animation: "knocked_back", motion: "hold" },
          sit: { animation: "sit_dazed", motion: "hold" },
          rise: { animation: "get_up", motion: "hold" },
        },
        transitions: {
          fall: [{ to: "sit", when: brain.animationDone }],
          sit: [{ to: "rise", when: hasStatus(broken).not() }],
          rise: [{ to: "fall", when: hasStatus(broken) }], // broken again
        },
      },
    },
  },
};

export const transitions: BehaviorTransitions = {
  "*": [{ to: "knockdown", when: hasStatus(broken) }],
  idle: [{ to: "engage", when: brain.hasTarget }],
  engage: [{ to: "idle", when: brain.hasTarget.not() }], // not under "*"
  knockdown: [{ to: "engage", when: hasStatus(broken).not().and(brain.animationDone) }],
};

// Matches enemies tagged `champion`.
export const poise = defineImpactEvent({ tag: "champion" }, (impact) => {
  const target = impact.target;
  const standing = target.healthAfter.gt(0).and(target.hasStatus(broken).not());
  const total = target.state("poise").plus(impact.amount);
  return [
    { when: standing.and(total.lt(POISE_LIMIT)), do: [target.setState("poise", total)] },
    {
      when: standing.and(total.ge(POISE_LIMIT)),
      do: [target.setState("poise", 0), target.applyStatus(broken)],
    },
  ];
});
```

```lua
local brain, hasStatus = Postretro.brain, Postretro.hasStatus

local POISE_LIMIT = 60
-- No damage: its duration is how long the enemy stays down.
local broken = Postretro.defineStatus("broken", { damage = 0, tickMs = 100, durationMs = 2000 })
local isBroken = hasStatus(broken)
local notBroken = isBroken["not"](isBroken)

local activities = {
  idle = { animation = "idle", motion = "hold" },
  engage = { animation = "aim", motion = "hold", action = { attack = blast } }, -- your own fight
  knockdown = {
    staggered = true,
    layers = {
      stages = {
        initial = "fall",
        activities = {
          fall = { animation = "knocked_back", motion = "hold" },
          sit = { animation = "sit_dazed", motion = "hold" },
          rise = { animation = "get_up", motion = "hold" },
        },
        transitions = {
          fall = { { to = "sit", when = brain.animationDone } },
          sit = { { to = "rise", when = notBroken } },
          rise = { { to = "fall", when = isBroken } }, -- broken again
        },
      },
    },
  },
}

local transitions = {
  ["*"] = { { to = "knockdown", when = isBroken } },
  idle = { { to = "engage", when = brain.hasTarget } },
  engage = { { to = "idle", when = brain.hasTarget["not"](brain.hasTarget) } }, -- not under "*"
  knockdown = { { to = "engage", when = notBroken["and"](notBroken, brain.animationDone) } },
}

-- Matches enemies tagged `champion`.
local poise = Postretro.defineImpactEvent("poise", { tag = "champion" }, function(impact)
  local target = impact.target
  local down = target:hasStatus(broken)
  local alive = target.healthAfter:gt(0)
  local standing = alive["and"](alive, down["not"](down))
  local total = target:state("poise"):plus(impact.amount)
  return {
    {
      when = standing["and"](standing, total:lt(POISE_LIMIT)),
      ["do"] = { target:setState("poise", total) },
    },
    {
      when = standing["and"](standing, total:ge(POISE_LIMIT)),
      ["do"] = { target:setState("poise", 0), target:applyStatus(broken) },
    },
  }
end)
```

To use it:

1. Put `activities` and `transitions` in the enemy's `components.behavior`,
   beside its `initial` and `moveSpeed`. `blast` stands for an attack of your
   own; replace `idle` and `engage` with the activities your enemy fights in.
2. List the marker and the policy in `defineMod`: `statuses: [broken]` and
   `events: [poise]`.
3. Give the enemy the tag `champion` in the map: `"_tags" "champion"`. Without
   it the policy never runs.
4. Give it well over 60 health, or the hit that breaks it kills it.

What to keep when you change it:

- **`motion: "hold"` in every stage.** A stage without a `motion` takes the one
  of the activity around it. Under an activity that chases, the enemy would
  slide across the floor on its back.
- **Only the marker's row under `"*"`.** `"*"` rows run in every activity, the
  knockdown included. With `engage`'s exit under `"*"`, an enemy that loses its
  target while down has two true rows, one to `idle` and one to `knockdown`,
  and trades between them on every decide until the marker runs out. Key each
  exit by the activity it leaves.
- **A marker that outlasts the fall clip.** `brain.animationDone` is one value
  for the whole enemy, so it holds when the fall ends as well as the rise. The
  way out of `knockdown` is checked before the stages' own rows. If the marker
  is already gone when the fall ends, the enemy goes straight back to its fight,
  with no sit and no rise. Whatever is left of the marker after the fall is the
  time it sits.
- **No poise while the marker lasts.** Hits on the falling or seated enemy do
  not count. Drop `target.hasStatus(broken).not()` and they do, and can keep it
  down. Hits during the rise count again, so heavy fire can knock it straight
  back.

A level script pulls the same trigger by applying the marker. No hit is needed:

```typescript
import { broken } from "./statuses"; // wherever you declared it

const bringDown = defineReaction("boss.bringDown", npcs({ tag: "boss" }).applyStatus(broken));
```

```lua
local bringDown =
  Postretro.defineReaction("boss.bringDown", Postretro.npcs({ tag = "boss" }):applyStatus(broken))
```

List `bringDown` in `setupLevel`'s `reactions`, and fire `boss.bringDown` as
any named event, from a trigger's `onEnter` or a `fire` step.

The engine's source repository carries this as a playable enemy in
`content/dev/scripts/cannon-champion.ts`. It is not part of the SDK bundle.

### Faction and hostility

Allegiance authoring lives in the `postretro/combat` module
(`require("postretro/combat")` in Luau): `defineFaction`, `sentiment`,
`friendlyFire`, the built-in faction names `playerFaction` and
`defaultEnemyFaction`, and the live verbs `setSentiment`, `adjustSentiment` and
`setFriendlyFire`. None of them is on `postretro`, `postretro/ui` or a Luau
bare global.

Declare stable faction names in `defineMod({ factions: [...] })`, assign any
archetype a faction with `components.faction` (brain or not; see
[Friendly fire](#friendly-fire)), and declare directed relationships with
`sentiment(fromFaction, toFaction, { sentiment, tolerance?, decay? })`. Negative
sentiment is hostile, zero neutral, and positive allied. Relationships are
directional: declare both rows when each faction's view differs. `components.tolerance`
overrides the directed-pair tolerance for that archetype. Unlisted pairs retain
the compatibility rule: different factions are hostile and matching factions are
neutral. Runtime changes can ease back toward this authored baseline: set the
optional non-negative `factionSentimentDecay` manifest default, or a row's
optional non-negative `decay` override. Both default to `0`, which holds live
sentiment unchanged; a row override of `0` also holds that pair.

`@postretro.` is reserved for engine identities. Manifest validation rejects a
declared faction name in that namespace, but every faction-name argument may
name the two built-in factions: `@postretro.player` (`playerFaction`), which
every player pawn carries, and `@postretro.default-enemy`
(`defaultEnemyFaction`), which a brain without `components.faction` joins. An
NPC archetype may join the player faction; it is still an NPC. A player descriptor, one with
`components.movement` and no `components.behavior`, cannot declare
`components.faction`. Decay always eases a changed live
pair toward its immutable authored or compatibility baseline: a row's `decay`
overrides `factionSentimentDecay`, and an omitted global and row both mean `0`.

```typescript
import { defineFaction, sentiment } from "postretro/combat";

defineMod({
  // ...
  factions: [defineFaction("cabal"), defineFaction("resistance")],
  factionSentimentDecay: 0.1,
  sentiment: [
    sentiment("cabal", "resistance", { sentiment: -1, tolerance: 12, decay: 0.05 }),
    sentiment("resistance", "cabal", { sentiment: 0, tolerance: 4 }),
  ],
});

defineEntity({
  canonicalName: "cabal_grunt",
  components: { faction: "cabal", tolerance: 8 /* ... */ },
});
```

Fresh acquisition considers player pawns and brain-bearing peers. The nearest
sentiment-hostile offer is what the enemy notices, so a nearby friendly cannot
stand in for a farther hostile. Acquisition runs on the enemy's decide ticks
(see [Noticing and tick rates](#noticing-and-tick-rates)). The engine owns retaliation:
recent accumulated damage above the resolved tolerance can admit and rank an
otherwise non-hostile attacker ahead of distance candidates. The engine owns the
formula and retention policy; authors may tune the shipped `windowMs`,
`damageWeight`, and `recencyWeight` scalars, but cannot replace the ranking with
expressions.
`candidateFilter` remains a boolean narrowing predicate; it cannot rank or
replace retaliation policy. Acquisition never re-checks a retained target.
Retention is graph policy: put ordered root-scope `"*"` rows over
`brain.targetHostile` beside the ordinary lost-target route:

```typescript
transitions: {
  "*": [
    { to: "patrol", when: brain.hasTarget.not() },
    { to: "patrol", when: brain.targetHostile.not() },
  ],
},
```

The order and shared destination are load-bearing. The second expression is true
for an untargeted *or* friendly target, while `brain.targetDied` is false
untargeted; keeping the explicit `hasTarget` row first makes the policy legible,
and targeting the active untargeted state prevents an idle/patrol oscillation.

`@state.faction` is engine-owned resolved storage, not an authoring surface:
an entity's faction is written once, when it spawns, and an impact policy's
`setState("faction", …)` is refused when the policy binds. Use named
`components.faction` declarations and `sentiment(...)` rows for relationships.
Write retention guards through `brain.targetHostile`, rather than testing a
numeric faction value.

### Infighting

Infighting is the engine's retaliation rule: an enemy hit hard enough by a
non-hostile peer turns on that peer. An enemy hit in the middle of an attack
[finishes that attack](#an-enemy-keeps-its-target-through-an-attack) before it
turns. Infighting needs two things, and either one turns it off:

- **A tolerance the hits can cross.** Tolerance is damage from one attacker
  inside the retaliation window. The enemy's own `components.tolerance` wins,
  and applies to every attacker. Otherwise the `sentiment(...)` row from the
  enemy's faction toward the attacker's faction supplies it. With neither, the
  tolerance is unreachable and the enemy never retaliates.
- **A retaliation window.** The `components.behavior` root's
  `retaliation.windowMs` sets how long a hit counts. Omitting the `retaliation`
  block uses 1500 ms. `windowMs: 0` disables retaliation for every enemy on
  that behavior, whatever its tolerance.

```typescript
// Brutes infight: more than 10 damage from one brute inside 1.5 s starts a fight.
// Same-faction hits land nothing by default, so the brutes' row lets them land.
sentiment("brutes", "brutes", { sentiment: 0, tolerance: 10 }),
friendlyFire("brutes", "brutes", { damage: 1 }),

// Troopers never infight, whatever their faction rows say.
defineEntity({
  canonicalName: "trooper",
  components: {
    faction: "brutes",
    behavior: { /* initial, activities, transitions ... */ retaliation: { windowMs: 0 } },
  },
});
```

A high tolerance is a threshold, not an off switch: one large enough hit, such
as a rocket, still crosses it. Use `windowMs: 0` to rule infighting out.

A `sentiment(...)` row's `tolerance` is optional. Without one the row adds no
tolerance of its own: an archetype's `components.tolerance` still applies, and
with neither the pair never retaliates. A row with a tolerance decides whether
those enemies retaliate; to keep the relationship without infighting, give it a
tolerance above any damage your weapons deal in 1.5 s, or set `windowMs: 0` on
the behavior.

Infighting also needs the hits to land. A same-faction hit lands nothing
unless a `friendlyFire(...)` row or `friendlyFireDefaults.sameFaction` lets it
(see [Friendly fire](#friendly-fire)).

Separate factions do not need infighting to fight: an unlisted pair of
different factions is hostile by default. A new faction attacks every other
faction, the built-in enemy faction included, until a `sentiment(...)` row says
otherwise.

### Friendly fire

Sentiment decides whom an NPC targets. A separate friendly-fire table decides
what a hit that lands does. Each directed row, from the attacker's faction to
the victim's, is built with `friendlyFire(fromFaction, toFaction, values)` and
listed in `defineMod({ friendlyFire: [...] })`. A pair appears at most once.

| Key | Meaning |
|-----|---------|
| `damage` | Required. Scales the hit's damage; finite and at least 0. |
| `knockback` | Scales the hit's push. Omitted, it is `damage`. |
| `dispatch` | Whether the hit registers: impact policies, awareness, damage recency, retaliation and credit. `true`, `false`, or a list of damage-type handles, so only hits of those types register. Omitted, it is `true` when `damage` is above 0. |
| `shots` | `"pass"` or `"stop"`: whether a shot passes the victim's body to hit what is behind it. Omitted, a hit the row reduces to nothing (no damage, no push, no dispatch for its type) passes and any other stops. |

A pair without its own row takes a default row. `friendlyFireDefaults`
holds two, `sameFaction` and `crossFaction`, written with a row's keys.
Omitted, the engine's are `{ damage: 0 }` for the same faction, so nothing
lands and shots pass, and `{ damage: 1 }` across factions, so the hit lands in
full. Doom-style crossfire, where peers block shots but take nothing, is
`friendlyFireDefaults: { sameFaction: { damage: 0, shots: "stop" } }`.

The table is checked once per victim for every hit that names an attacker:
hitscan, pellets, projectiles, splash, NPC attacks and status ticks. A
projectile or status carries its attacker's faction from when it was
created, and reads the row when it lands. Hits with no attacker skip the
table and land in full: mover crush, script damage and trap shots. So does a
hit on yourself, which `selfDamage` governs, and a hit to or from an entity
with no faction, such as a breakable prop. Any descriptor's
`components.faction` puts its entities in the table, brain or not, so an
escort or an objective prop can be protected; a player descriptor declares
none, because every player pawn carries `playerFaction`.

A registered hit whose damage scale is 0 runs impact policies and nothing
else: it leaves awareness, damage recency and recharge alone, so a heal never
turns an ally toward its healer. A weapon heals through `impact.target.grantHealth`
and the `impact.damageScale` fact (see [Defense layers and damage types](#defense-layers-and-damage-types)), never through
negative damage:

```typescript
import { defineDamageType, defineImpactEvent, defineMod, when } from "postretro";
import { defineFaction, friendlyFire, playerFaction } from "postretro/combat";

export const drones = defineFaction("drones");
export const mend = defineDamageType({ health: 1 });

// A protected ally hit by a mend weapon heals by the hit's amount.
export const mending = defineImpactEvent("mending", {}, (impact) => [
  when(impact.type(mend).and(impact.damageScale.eq(0)), [impact.target.grantHealth(impact.raw)]),
]);

export default defineMod({
  name: "Example", id: "example", version: "1",
  factions: [drones],
  damageTypes: [mend],
  events: [mending],
  friendlyFire: [
    friendlyFire(drones.name, playerFaction, { damage: 0 }),                   // nothing lands; shots pass
    friendlyFire(playerFaction, drones.name, { damage: 0, dispatch: [mend] }), // only mend hits register
    friendlyFire(playerFaction, playerFaction, { damage: 0, dispatch: [mend] }),
  ],
});
```

```lua
local Postretro = require("postretro")
local Combat = require("postretro/combat")

local drones = Combat.defineFaction("drones")
local mend = Postretro.defineDamageType("mend", { health = 1 })
local mending = Postretro.defineImpactEvent("mending", {}, function(impact)
  local isMend = impact.type(mend)
  return {
    Postretro.when(isMend["and"](isMend, impact.damageScale:eq(0)), { impact.target:grantHealth(impact.raw) }),
  }
end)

return Postretro.defineMod({
  name = "Example", id = "example", version = "1",
  factions = { drones },
  damageTypes = { mend },
  events = { mending },
  friendlyFire = {
    Combat.friendlyFire(drones.name, Combat.playerFaction, { damage = 0 }),
    Combat.friendlyFire(Combat.playerFaction, drones.name, { damage = 0, dispatch = { mend } }),
    Combat.friendlyFire(Combat.playerFaction, Combat.playerFaction, { damage = 0, dispatch = { mend } }),
  },
})
```

Shots pass a body the same way on the host, in a co-op client's prediction
and when the host checks a client's hit, so a teammate's shot passes you on
every machine.

**Changing a row in play.** `setFriendlyFire(from, to, values)` is a system
reaction step that replaces the pair's live row with a row's keys and
defaults. It applies at the end of the frame, so the first hit to read it
lands on the next tick. The host owns the live table: it reaches every client,
saves with the run and resets with a new run, and a connected client's own
write changes nothing until the host's arrives. There is no reset verb: to
restore a pair, set its authored values. A write equal to the pair's authored
or default row (the mod's, or the engine's when the pair has no row of its own)
leaves no live row. An undeclared faction or `dispatch` damage type warns and
changes nothing; a malformed row skips that step, and the reaction's other
steps still run.

```typescript
import { defineReaction } from "postretro";
import { playerFaction, setFriendlyFire, setSentiment } from "postretro/combat";

// The drones turn on the players.
export const betrayal = defineReaction("drones.betray", [
  setFriendlyFire("drones", playerFaction, { damage: 1 }),
  setSentiment("drones", playerFaction, -1),
]);
```

A friendly-fire row or default row the manifest cannot read refuses the load,
naming the row: an unknown faction, damage type or key, a row without
`damage`, a `dispatch` that is neither a boolean nor a list of damage types, a
`dispatch` list of more than 256 distinct types, a negative or non-finite
scale, an unknown `shots` value, or a duplicate pair.

### The no-target trap

**This is the single most important thing in this section.**

With no selected target, `brain.hasTarget` reads `false`, every target-health
fact reads `0`, `brain.targetDied`, `brain.targetHostile`, and
`brain.targetReachable` read `false`, and
`brain.targetDistance` reads a `1e9` sentinel. Never infer target presence from
the zero values: `brain.hasTarget` is the sole presence test. The sentinel is
**one-directional**:

- `le` / `lt` guards read **false** untargeted. Safe — that is why an entry edge
  like `le(brain.targetDistance, 16)` needs no `hasTarget` conjunction.
- `gt` / `ge` guards read **true** untargeted. **A distance guard alone is not a
  "target is far away" test — it is also the "no target" test**, and it fires the
  instant the target is lost.

So a graph whose only disengagement edges are `gt`/`ge` range checks walks itself
backwards through those states one per tick when its target despawns, playing a
travel animation with nothing to travel toward. This is not hypothetical: the
shipped reference enemy did exactly that until it was fixed.

The correct pattern is a root-scope **`"*"` route gated on `hasTarget`**,
declared first so it outranks every range edge and the enemy stands down in one
tick:

```typescript
transitions: {
  "*": [
    // "No target" — use fluent IR negation rather than native `!`.
    { to: "idle", when: brain.hasTarget.not() },
  ],
},
```

Keep your `gt`/`ge` range edges as they are; the interrupt is what makes them
safe. Alternatively, gate an individual edge directly:
`runtime.select(brain.hasTarget, runtime.gt(brain.targetDistance, 50), false)`.

To stand down for a dead selected target, use the death sweep's latch after the
`hasTarget` interrupt:

```typescript
{ to: "idle", when: brain.targetDied },
```

Do **not** spell this `runtime.le(brain.targetHealth, 0)`: that expression also
fires when there is no target, because target health reads zero then, and it
does not carry the engine death sweep's complete definition.

Targets, reachability and detection refresh on the enemy's decide ticks (about
every 67 ms in view, every 2 s dormant). Between decides an enemy acts on its
last decide. Guards run only on decide ticks, so a detection or re-acquisition
guard using `targetDistance`, `targetHostile`, or `targetReachable` always sees
fresh values and no longer needs to conjunct `brain.acquisitionDue`. Doing so is
harmless:

```typescript
runtime.select(
  brain.acquisitionDue,
  runtime.le(brain.targetDistance, 16),
  false,
)
```

`targetReachable` is available for authored routing, but the shipped reference
enemy intentionally does not show a `waiting`/barrier-hold state yet. It
answers for walking the navmesh; do not treat it as a visibility test.

### Doors and `targetReachable`

`targetReachable` means reachable *now*, so it reads the state of the level's
doors and lifts:

- **A door cuts the route.** While a `kinematic_mover` door rests at a waypoint
  that blocks the only way to the target, `targetReachable` reads `false`. The
  enemy detours if another route exists. If none does, it holds where it
  stands.
- **The door leaves.** Once the door starts moving off that waypoint, the next
  decide tick reads `true` and the enemy resumes the chase. The fact updates on
  decide ticks, like every target-side fact, so it can lag by up to one decide
  interval (about 67 ms in view, 2 s dormant).
- **A door stopped between waypoints** is not a gate. The fact does not change,
  and the door blocks the enemy by collision alone.
- **A target reachable only across a lift.** The route boards a lift only
  while it rests at the enemy's landing, so `targetReachable` reads `false`
  while the lift is away from that landing or travelling, and `true` while it
  is docked there. The fact therefore flips as the lift cycles. It is
  recomputed on the enemy's decide ticks, not every tick, so it can lag a
  lift's arrival or departure by up to one decide interval (about 67 ms in view,
  2 s dormant).
- **Riding a lift.** While the enemy rides a lift, `targetReachable` holds the
  value it had when the enemy boarded, on every decide tick. It is
  recomputed on the first one after the enemy steps off. It also holds while a
  lift that rests at its stops carries the enemy between its docks, before the
  ride starts.

Only maps compiled with a current `prl-build` carry the door and lift data the
fact reads. A map compiled before that reads as if its doors never gate a route.
See [Movers](level_design.md#movers) for how doors and lifts affect enemies.

### Reach, `queueRange`, `standoffDistance` and `engagementRadius`

Four separate knobs that are easy to conflate:

- **A strike's `reach` is how far it hits,** from the enemy's body in every
  direction, height included. A strike with a `scale.reach` hits out to its `reach`
  times that, and the knobs below read the product. A state may select an attack
  at any distance; the reach is what stops a jab connecting from across the room.
  A weapon's reach is its `range`.
- **`queueRange` sets how far out a stance's tell waits in line** for a strike
  or a melee weapon. It is at least the reach, and measured the same way.
  Omitted, it is the reach. It moves no combat slot and lands no hit.
- **`standoffDistance` sets where the enemy stands to attack.** It controls the
  ring and scoring the engine uses to place engaged agents around their target.
  It must be finite and greater than zero. When omitted, it uses that action's
  resolved `engagementRadius`, including an attack-specific override. An enemy
  never stands closer than [body spacing](#keeping-players-out-of-a-model)
  allows.
- **`engagementRadius` supplies an explicit action combat distance.** When it
  is omitted, a strike or a melee weapon falls back to its reach; a gun falls
  back to the graph-level engagement behavior. Non-attack states also use the
  graph-level behavior.

**Keep a chaser's `standoffDistance` at 0.8 of its reach or less.** An enemy may
settle a little outside its standoff, as when others crowd the ring or the floor
ends there. With the standoff at the full reach, it can stop just too far away to
swing.

For a non-attack state, `engagementRadius` resolves as the graph-wide authored
field, else the engine default of **2 m**. A pure-pursuit graph (`chaseTarget`,
no `action`) therefore gets the default rather than a radius of zero — which
would generate no slots at all and pile every chaser onto the target. If your
pursuers should crowd tighter or hang back, author the graph-wide
`engagementRadius` outright.

An attack that shoots without an explicit `engagementRadius` uses the
graph-wide radius (or the 2 m engine default). Set `standoffDistance` when an
attack should stand at a different distance without changing its reach
or default action distance. Graph-wide and attack-specific positioning are
separate, so retuning one named attack does not re-space non-attack states or
other attacks.

Each named attack cooldown is independent. An attack with a `strike` uses its own
`cooldownMs`; a weapon attack uses the `recoveryMs` of its weapon. Switching states never resets another attack's timer, so a graph
can alternate attacks without bypassing those individual cooldowns.

### The level-wide pursuer

There is deliberately **no engine-owned acquisition or disengagement range.** A
`chaseTarget` state with no exit guard
validates cleanly and pursues from anywhere on the level, through the whole map,
forever.

An authored graph can still bound fresh acquisition with `candidateFilter`:
`runtime.le(candidate.distance, 50)` is its acquisition radius, not a descriptor
field and not a retained-target check. The engine offers candidates first, then
this per-graph predicate may reject them; retention and disengagement remain the
state graph's job. Import `candidate` and combine it with any policy you want,
for example rejecting dead candidates as well:

```typescript
candidateFilter: runtime.select(
  candidate.died,
  false,
  runtime.le(candidate.distance, 50),
),
```

An authored graph owns **both** engagement and disengagement. Give every pursuit
state an exit:

```typescript
chase: {
  animation: "walk",
  motion: "chaseTarget",
  transitions: [
    { to: "swing", when: runtime.le(brain.targetDistance, 2) },
    // Stand down beyond 50 m. Without this line, the chase never ends.
    { to: "idle", when: runtime.gt(brain.targetDistance, 50) },
  ],
},
```

…and pair it with the `hasTarget` interrupt above, since that `gt` guard is also
true when there is no target at all.

### Writing guards

A guard is any boolean-rooted `runtime.*` expression over `brain.*`,
`state("...")`, and literals. It must produce a boolean: a bare
`brain.targetDistance` in a `when` is a load error.

Use the fluent methods on `brain.*` and `state()` leaves. Comparisons return a
boolean guard, so they chain naturally; `.between(lo, hi)` is inclusive and
lowers to `ge(lo).and(le(hi))`.

```typescript
const inDetectionRange = brain.targetDistance.between(0, 16);
const canAcquire = brain.acquisitionDue
  .and(brain.targetHostile)
  .and(inDetectionRange)
  .and(brain.targetDied.not());
```

Use `.and()`, `.or()`, and `.not()` (or the corresponding `runtime.*` builders)
for boolean composition. Do **not** use native `&&`, `||`, or `!` on IR nodes:
those operators run while the script is declaring data, not when the engine
evaluates the guard. TypeScript rejects a native `!node` in a guard position
because it produces a plain `boolean`. TypeScript cannot reject `nodeA && nodeB`
or `nodeA || nodeB`: nodes are truthy JavaScript objects, so native operators
silently keep only one operand. There is no lint rule for this today; treat the
fluent methods as required guard syntax. In Luau, spell the keyword-named fluent
methods with brackets, for example `a["and"](a, b)` and `a["not"](a)`.

Bare `number` and `boolean` literals auto-wrap, exactly as elsewhere in
`runtime.*`.

### Worked example — a stance that breaks

```typescript
import { brain, defineAttack, defineEntity, defineStance, defineStrike } from "postretro";

const DETECTION = 16;
const REACH = 2;
const LEASH = 50;

// Heavy fire while the slam is raised breaks the pose into `flinch`.
const raised = defineStance({
  animation: "slam_windup",
  holdMs: [600, 1100],
  breakOn: { damage: 30, to: "flinch" },
});
const smash = defineStrike({ arc: 140, reach: REACH, damage: 14 });
const slam = defineAttack({
  strike: smash,
  standoffDistance: 0.8 * REACH, // so it never settles just out of reach
  cooldownMs: 1400,
  beginningStance: raised,
  release: { animation: "slam" },
});

defineEntity({
  canonicalName: "brute",
  components: {
    health: { max: 90, hitbox: { halfExtents: [0.5, 1.0, 0.5], offset: [0, 1.0, 0] } },
    mesh: {
      model: "models/brute/scene.gltf",
      animations: {
        idle: { clip: "Idle", loop: true },
        walk: { clip: "Walk", loop: true, travelSpeed: 3 },
        slam_windup: { clip: "Slam_windup", loop: false },
        slam: { clip: "Slam_strike", loop: false, interrupt: "snap" },
        pain: { clip: "Hit_React", loop: false, interrupt: "snap" },
      },
      defaultState: "idle",
    },
    behavior: {
      initial: "idle",
      moveSpeed: 3,
      engagementRadius: REACH,
      activities: {
        idle: { animation: "idle", motion: "hold" },
        engage: {
          animation: "walk",
          layers: {
            move: [
              { when: brain.targetDistance.le(REACH), motion: "hold" },
              "chaseTarget",
            ],
            offense: {
              initial: "close",
              activities: {
                close: { animation: "walk" },
                flinch: { animation: "pain", motion: "hold", onEnter: "bruteFlinched" },
              },
              transitions: {
                close: [{ to: raised, when: brain.targetDistance.le(REACH) }],
                raised: [
                  { to: slam },
                  { to: "close", when: brain.targetDistance.gt(REACH + 1) },
                ],
                flinch: [{ to: "close", when: brain.timeInActivityMs.ge(400) }],
              },
            },
          },
        },
      },
      transitions: {
        "*": [{ to: "idle", when: brain.hasTarget.not() }],
        idle: [{ to: "engage", when: brain.acquisitionDue.and(brain.targetDistance.le(DETECTION)) }],
        engage: [{ to: "idle", when: brain.targetDistance.gt(LEASH) }],
      },
    },
  },
});
```

`breakOn.to` names an activity in the stance's own level, so `flinch` sits
beside `close` in the offense graph. The brute flinches once 30 points land
while it rests or holds in `raised`, counted across the whole pose. Once the
slam releases, damage alone no longer breaks it; a script's animation switch
still does (see [Flinches](#flinches)). The `flinch` activity's own damage sum
starts at 0, so the brute resumes cleanly after 400 ms.

`onEnter: "bruteFlinched"` is received the same way any named event is:
`defineReaction("bruteFlinched", { ... })` subscribes to it (see the
`defineReaction` examples above, e.g. the hallway-light wave and `flicker`
reaction).

Note what is *not* here: death is not a graph transition. Depleted or non-finite
health immediately stops AI and steering; the later death sweep latches player
death and non-player kill credit. Playing a death clip and despawning belong to
an impact policy, and the behavior block carries no despawn field.

---

## setupLevel

Per-level data scripts export a `setupLevel(ctx)` function to register reactions and other level-scoped state. The engine calls it when the level starts; its effects apply only to that level. It returns a manifest:

| Key | Holds |
|-----|-------|
| `reactions` | Reactions built with `defineReaction`. |
| `events` | Level-local impact policies. |
| `crossings` | State-crossing watchers (`onStateCrossing`). |
| `triggerEvents` | Trigger-volume edges bound with a trigger member's `on` (see [Trigger events](#trigger-events)). |
| `teleportEvents` | Teleports bound with a teleporter member's `on("teleport", …)` (see [teleporters.md](teleporters.md#the-teleport-event)). |
| `seamEvents` | Reactions bound with a seam member's `on("arrive" \| "waiting" \| "ready" \| "cancelled", …)` (see [level-seams.md](level-seams.md#scripting)). |
| `itemEvents` | Reactions bound with an item point member's `on("taken", …)` (see [Item points](#item-points)). |
| `triggerPools` | Trigger pools (`defineTriggerPool`). |
| `playerEvents` | Per-player state edges bound with `players().on` (see [Per-player events](#per-player-events)). A `ModManifest` may return this key too. |

```typescript
import { defineReaction, getMapEntities, npcs, players, wait } from "postretro";
import type { TriggerEventParams } from "postretro";
import { playSound } from "postretro/ui";
import { shells } from "./resources";

const patchUp = defineReaction((on: TriggerEventParams) => [
  on.activators.grantHealth(25),
  playSound("sfx/test_tone"),
]);

export function setupLevel() {
  const doors = getMapEntities("mover", { tag: "closet_door" });       // members
  const closets = getMapEntities("spawner", { tag: "closet_spawner" });
  const closet = npcs({ tag: "closet" });                                 // group

  const reveal = defineReaction("closet.timedReveal", [
    wait(800, { interruptible: true }),
    doors.map((m) => m.start()),
    closets.map((s) => s.fire()),
    closet.update({ aggro: true }), // whoever exists when this step runs
    closet.damage(5),
    players().grantResource(shells, 8),
  ]);

  return {
    reactions: [reveal, patchUp],
    triggerEvents: getMapEntities("trigger", { tag: "closet_reveal_plate" })
      .flatMap((t) => [t.on("enter", [reveal]), t.on("exit", [patchUp])]),
  };
}
```

```lua
local Postretro = require("postretro")
local UI = require("postretro/ui")
local shells = require("./resources").shells

local patchUp = Postretro.defineReaction(function(on)
  return { on.activators:grantHealth(25), UI.playSound("sfx/test_tone") }
end)

-- Nested tables flatten; mapping over members still needs a loop.
local function map(members, build)
  local out = {}
  for _, member in ipairs(members) do table.insert(out, build(member)) end
  return out
end

function setupLevel(_ctx)
  local closet = Postretro.npcs({ tag = "closet" })
  local reveal = Postretro.defineReaction("closet.timedReveal", {
    Postretro.wait(800, { interruptible = true }),
    map(Postretro.getMapEntities("mover", { tag = "closet_door" }), function(m) return m:start() end),
    map(Postretro.getMapEntities("spawner", { tag = "closet_spawner" }), function(s) return s:fire() end),
    closet:update({ aggro = true }),
    closet:damage(5),
    Postretro.players():grantResource(shells, 8),
  })

  local triggerEvents = {}
  for _, t in Postretro.getMapEntities("trigger", { tag = "closet_reveal_plate" }) do
    table.insert(triggerEvents, t:on("enter", { reveal }))
    table.insert(triggerEvents, t:on("exit", { patchUp }))
  end
  return { reactions = { reveal, patchUp }, triggerEvents = triggerEvents }
end
```

A map names its data script with the `data_script` key on `worldspawn`, a path relative to the `.map` file. `prl-build` compiles the script into the `.prl`, and the engine runs that compiled copy, never the file beside it. Rebuild the map after editing its data script. When the script file is newer than the `.prl`, the engine logs an error at level load naming both. It does not notice edits to modules the script imports.

---

## Reaction bodies

`defineReaction` takes a body in one of these shapes:

| Body | Means |
|------|-------|
| One step | That step: a group or subject-token verb, or a system reaction. |
| An array of steps | A sequence. Member methods return arrays, so list them here. Arrays nested in it flatten at any depth, so a member method's steps, `wait(…)` and `fire(…)` go in unspread. |
| `{ sequence: [...] }` | The same sequence. Nested arrays in the list flatten too. |
| `(on) => …` | A tracer: it returns any of the shapes above, built from the event's tokens. |
| `{ progress: … }` and the other keyed bodies | As documented for each. |

An empty array (in Luau, an empty table) is a reaction that does nothing.

An entry in a list that is not a step raises an error when the script runs,
naming `defineReaction`, and is a type error in TypeScript: a `{ progress }`
body, a nested `{ sequence }` (list its steps instead), a reaction handle (fire
it with `fire(r)`), a step carrying `onComplete`, which only a body may, or a
runtime value such as `on.rising`. A missing entry (`undefined`, `null`, or a
`nil` between two Luau entries) raises too. The error stops `setupLevel`, so the
level installs none of its reactions.

A body of no shape above, such as a misspelled key (`{ sequnce: [...] }`) or an
empty TypeScript object `{}`, does not raise. The level load skips that one
reaction with a warning, and the script's other reactions install.

### Named and unnamed reactions

`defineReaction(name, body)` names a reaction. `defineReaction(body)` leaves it unnamed: use that when only the handle it returns refers to it.

- **Named reactions that share a name all run** when that name fires, and the level load warns.
- **Unnamed reactions with the same body are one reaction.** Each time it fires it runs once, however many times you define or return it: in a loop or not, in the level script or the mod manifest. Nothing warns. Two with different bodies are two reactions.
- To have two reactions with the same body both run, name them.
- A state crossing or an NPC event runs every entry of its `fire` list, so a list that repeats a handle runs it once per entry. List it once.
- The same body in TypeScript and in Luau makes two unnamed reactions. Name a reaction that scripts in both languages must agree on.

### System steps

A system reaction (`playSound`, `flashScreen`, `updateState`, `setGhostAudio`,
`loadLevel` and the rest of [System reactions](#system-reactions)) is a step
like any other. It does what the same reaction does as a body, on the machine
that runs it, so one body can open a door, sound a klaxon and flash the screen:

```typescript
import { defineReaction, getMapEntities } from "postretro";
import { flashScreen, playSound } from "postretro/ui";

const open = defineReaction("vault.open", [
  getMapEntities("mover", { tag: "vault_door" }).map((door) => door.start()),
  playSound("sfx/test_tone"),
  flashScreen([1, 0.3, 0.2, 0.4], 300),
]);
```

Before a `wait`, a system step sees what the fire supplied: `at: on.emitter`
resolves, and `audience` routes as it does on a body.

`fire(r)` still has its uses: a beat several reactions share, one a brush KVP
names, or one a TypeScript and a Luau script must agree on. A reaction that
only wraps one effect so a fire list can run it beside others is no longer
needed; put the effect in the body.

### Steps after a `wait`

A `wait` changes when a step happens, never who sees or hears it. It counts
from when it is issued, even if a command before it in the body still waits for
the level past a seam to finish arriving.

- A step after a `wait` presents to the audience the same step reaches before
  the wait. A step routed to a player who has left presents nowhere. A
  trigger's or teleport's default-audience sound still plays everywhere.
- After a `wait`, steps that change shared state (member and group verbs,
  `setState` on a replicated slot, `loadLevel`, `restartLevel`, `endSession`,
  sentiment, `setGhostAudio`) apply on the host only and reach clients by
  replication or level control.
- Steps that touch only one machine (sounds, flashes, shakes, rumble,
  vignettes, dialogs and menus, cell and text edits, `setState` on a slot
  that does not replicate) land on each machine the reaction fired on:
  - `levelLoad` runs on every machine. Its waits count on the host's
    timeline, so each connected machine lands them when the host does. A
    player who joins after a step was due skips its sounds, screen effects,
    rumble, `returnToFrontend` and `leaveSession`, so it stays connected, but
    still gets its dialogs and menus, text and cell edits, and `setState` on a
    slot that does not replicate. "Joins"
    means the moment that client's level was revealed: a client revealed
    before a step was due lands it, a moment late if its connection is slow.
  - A crossing over shared slots fires on every machine, and each counts its
    waits on its own clock.
  - Weapon events, NPC shots and observer cues fire on every machine too. The
    host decides, and each machine counts its waits on its own clock.
  - A crossing over your own, owner-private or local slots, a movement event
    and a UI press fire on your machine for your player only, and land there.
    A step that would change shared state from such a tail is dropped on a
    client, with one warning per reaction per level naming the first dropped
    step. The warning re-arms after a level change, a suspend or a hot reload.
  - Triggers, teleports, per-player events, movers, NPC thinking (brains and
    AI), deaths and kill-progress thresholds fire on the host; their tails park
    there, and their landings route as above.
  - `leaveSession()` and `returnToFrontend()` after a `wait` land on each
    client the reaction fired on, and do there what they do in that client's
    role (see [Session membership](#session-membership)). `endSession()` is
    the host's: a client drops it after a `wait`, and when its own input or
    state fired the reaction, the warning names `leaveSession`.
- `fire(r)` after a `wait` runs `r` on the same terms, and `r`'s own waits
  count on the same clock.
- A `wait(ms, { interruptible: true })` needs a trigger-Enter binding, and that
  trigger's Exit cancels it on the host. A reaction with an interruptible
  `wait` and no `t.on("enter", …)` binding is dropped when the level installs,
  with an error saying the wait has no cancel source. The install also refuses
  one on a teleport binding and in a player event's fire list. When an
  Enter-bound reaction fires another way (`levelLoad`, a named fire, a
  crossing, a UI press, a `fire` child), the host lands the wait as a plain wait
  with one warning. A client lands it as a plain wait and says nothing.
- Subject tokens, `on.emitter`, dispatch inputs and token audiences
  (`on.activators`, `on.trigger`, `on.player`) are gone after a `wait`. A
  reaction using one there is dropped when the level installs, with an error
  naming it. A literal audience such as `"everyone"` survives the wait.

---

## Addressing entities

A script reaches an entity in one of three ways, chosen by whether the set can change while the level runs:

- **Map members** — entities placed in the map: movers, triggers, teleporters, level seams, ghost links, lights, fog volumes, emissive volumes, emitters, spawners, item points, projectile traps, attack pools. The set is fixed when the level loads, so `getMapEntities` hands you an array to inspect, sort and address one by one. To take only those inside one map group, such as one copy of a trap, ask [getMapGroups](#getmapgroups) for that map group first.
- **Groups** — NPCs and players, which come and go. `npcs()` and `players()` are opaque handles the engine resolves each time a command takes effect, so an NPC a spawner releases mid-level is included.
- **Subject tokens** — the entity an event is about: `on.activators` and `on.trigger` inside a trigger-event reaction, `on.activators` and `on.teleporter` inside a teleport-event reaction, `on.activators` and `on.seam` inside a seam-event reaction, `on.activators` and `on.itemSpawn` inside a reaction to a taken item.

Every command is a method on its target. In TypeScript call it as `target.verb(…)`; in Luau, `target:verb(…)`. Each target carries only the verbs its kind supports — calling a verb a target lacks is a type error in TypeScript and an error in Luau.

| Target | Get it with | Verbs |
|--------|-------------|-------|
| mover member | `getMapEntities("mover")` | `start`, `stop`, `reverse`, `goToPathNode`, `setSpinRate`, `setBlockPolicy` |
| light member | `getMapEntities("light")` | `pulse`, `fade`, `flicker`, `colorShift`, `sweep` |
| fog member | `getMapEntities("fog")` | `pulse`, `fade`, `flicker`, `pulseSaturation`, `fadeSaturation` |
| emissive member | `getMapEntities("emissive")` | `pulse`, `fade`, `flicker` (brightness in `[0, 1]`) |
| trigger member | `getMapEntities("trigger")` | `arm`, `disarm`, `on` |
| teleporter member | `getMapEntities("teleporter")` | `arm`, `disarm`, `on` |
| seam member | `getMapEntities("seam")` | `arm`, `disarm`, `on` |
| ghost link member | `getMapEntities("ghostLink")` | `arm`, `disarm`, `setMembers`, `setColorFilter` |
| spawner member | `getMapEntities("spawner")` | `fire` |
| item point member | `getMapEntities("itemSpawn")` | `fire`, `on` |
| trap member | `getMapEntities("trap")` | `fire`, `start`, `stop` |
| attack pool member | `getMapEntities("attackPool")` | `start`, `stop` |
| emitter member | `getMapEntities("emitter")` | none — snapshot fields only |
| NPC group | `npcs({ tag? })` | `update`, `damage`, `applyStatus`, `clearStatus` |
| player group | `players()` | `damage`, `grantHealth`, `grantLayer`, `grantResource`, `takeResource`, `addSlot`, `setLifeState`, `respawn`, `applyStatus`, `clearStatus` |
| `on.activators` | trigger-, teleport-, seam- or item-event reaction param | `damage`, `grantHealth`, `grantLayer`, `grantResource`, `takeResource`, `addSlot`, `setLifeState`, `respawn`, `applyStatus`, `clearStatus`, `transact` |
| `on.player` | player-event reaction param | `damage`, `grantHealth`, `grantLayer`, `grantResource`, `takeResource`, `addSlot`, `setLifeState`, `respawn`, `applyStatus`, `clearStatus`, `transact` |
| `on.trigger` | trigger-event reaction param | `arm`, `disarm` |
| `on.teleporter` | teleport-event reaction param | `arm`, `disarm` |
| `on.seam` | seam-event reaction param | `arm`, `disarm` |
| `on.itemSpawn` | item-event reaction param | `fire` |

Light and fog members' `pulse`, `fade` and `flicker` take absolute values: a light's brightness multiplier, a fog's density. An emissive member's take **brightness in `[0, 1]`**, a position between the volume's authored `emissive_min` and `emissive_max`; values outside clamp. The map owns that range, so no script pushes a glowing face past what the mapper set.

`applyStatus` and `clearStatus` run on the host only. A subject without health
warns and is skipped. Fired outside a fixed tick, they apply at the next fixed
tick. See [Statuses](#statuses).

### getMapEntities

`getMapEntities(kind, filter?)` returns the map-placed members of one kind, in map order. `filter.tag` keeps only members whose `_tags` include that tag exactly. No match returns `[]`.

```typescript
getMapEntities("light");                        // every map light → LightEntityHandle[]
getMapEntities("light", { tag: "hallway_wave" }); // only lights tagged "hallway_wave"
```

```lua
Postretro.getMapEntities("light", { tag = "hallway_wave" })
```

| Kind | Member | Snapshot fields |
|------|--------|-----------------|
| `"mover"` | `MoverEntityHandle` | `id`, `position`, `tags` |
| `"trigger"` | `TriggerVolumeHandle` | `id`, `position`, `tags` |
| `"teleporter"` | `TeleporterHandle` (`arm`, `disarm`, `on("teleport", …)`; see [teleporters.md](teleporters.md#scripting)) | `id`, `position`, `tags` |
| `"seam"` | `SeamHandle` (`arm`, `disarm`, `on(event, …)`; see [level-seams.md](level-seams.md#scripting)) | `id`, `position`, `tags` |
| `"ghostLink"` | `GhostLinkHandle` (`arm`, `disarm`, `setMembers`, `setColorFilter`; see [ghost-links.md](ghost-links.md#scripting)) | `id`, `position`, `tags` |
| `"light"` | `LightEntityHandle` | `id`, `position`, `isDynamic`, `tags`, `component` |
| `"fog"` | `FogVolumeHandle` | `id`, `position`, `tags`, `component` |
| `"emissive"` | `EmissiveVolumeHandle` | `id`, `position`, `tags`, `component` ([`EmissiveVolumeComponent`](#emissivevolumecomponent)) |
| `"emitter"` | `EmitterEntity` | `id`, `position`, `tags`, `component` |
| `"spawner"` | `SpawnerEntityHandle` | `id`, `position`, `tags`, `spawnedTags` |
| `"itemSpawn"` | `ItemSpawnHandle` (`fire`, `on("taken", …)`; see [Item points](#item-points)) | `id`, `position`, `tags` |
| `"trap"` | `TrapEntityHandle` | `id`, `position`, `tags` |
| `"attackPool"` | `AttackPoolEntityHandle` | `id`, `position`, `tags` |

- Fields are a snapshot taken when the query runs. Member methods build reaction steps; they never change the entity during setup.
- Only map-placed entities appear. A light or emitter carried by a spawned NPC, or by a player, never does.
- A static light whose origin is inside solid geometry is dropped at compile time (the compiler warns, naming the entity), so it has no runtime presence and never appears in `"light"` results.
- Call it in a level's data script, during module evaluation or in `setupLevel`. In a mod start script it raises an error naming the call, because no level exists yet.
- An unknown kind is an error. NPCs and players are not members; use `npcs()` and `players()`.
- Member methods return step arrays. List them in an array body or a `sequence` as they are; nested arrays flatten, so no spread is needed (see [Reaction bodies](#reaction-bodies)).

### getMapGroups

`getMapGroups(name)` returns every **map group** with that name: each group you made in TrenchBroom and named so, in map order, groups inside other groups included. A map group is always called that here, because "group" on its own means `npcs()` and `players()`.

Each one is a `MapGroupHandle` with an `id` and its own `getMapEntities(kind, filter?)`. That takes what the global [getMapEntities](#getmapentities) takes, and returns only the members inside that map group, at any depth. It never reaches outside it.

Use it to wire copies. Here any number of map groups named `dart_trap` each hold a pressure plate, its launchers and a warning lamp. One loop wires them all, and a copy you add later needs no change to the script:

```typescript
import { defineReaction, getMapGroups } from "postretro";

export function setupLevel() {
  const traps = getMapGroups("dart_trap").map((trap) => {
    const plates = trap.getMapEntities("trigger", { tag: "plate" });
    const launchers = trap.getMapEntities("trap", { tag: "launcher" });
    const lamps = trap.getMapEntities("light", { tag: "warning" });
    const spring = defineReaction([
      lamps.map((lamp) => lamp.fade({ from: 0, to: 1, periodMs: 800 })),
      launchers.map((launcher) => launcher.fire()),
    ]);
    return { spring, steps: plates.map((plate) => plate.on("enter", [spring])) };
  });
  return {
    reactions: traps.map((t) => t.spring),
    triggerEvents: traps.flatMap((t) => t.steps),
  };
}
```

```lua
local Postretro = require("postretro")

function setupLevel(_ctx)
  local reactions, triggerEvents = {}, {}
  for _, trap in ipairs(Postretro.getMapGroups("dart_trap")) do
    local steps = {}
    for _, lamp in ipairs(trap:getMapEntities("light", { tag = "warning" })) do
      table.insert(steps, lamp:fade({ from = 0, to = 1, periodMs = 800 }))
    end
    for _, launcher in ipairs(trap:getMapEntities("trap", { tag = "launcher" })) do
      table.insert(steps, launcher:fire())
    end
    local spring = Postretro.defineReaction(steps) -- nested tables flatten
    table.insert(reactions, spring)
    for _, plate in ipairs(trap:getMapEntities("trigger", { tag = "plate" })) do
      table.insert(triggerEvents, plate:on("enter", { spring }))
    end
  end
  return { reactions = reactions, triggerEvents = triggerEvents }
end
```

- **The name** is the one the group has in TrenchBroom. `Unnamed`, TrenchBroom's name for a new group, counts as no name, so `getMapGroups("Unnamed")` finds nothing. A placed prefab is found by the prefab's own name: `getMapGroups("dart_trap")` finds a group named `prefab:dart_trap@a1b2c3d4e`, whatever its version.
- **A map group that holds nothing scripts reach is not returned,** such as one with only brushes, waypoints, props, enemies, player starts, bake-only lights or lights buried in solid.
- **Fog, emissive volumes and emitters read as empty while the map builds.** The build runs the script to learn which lights it animates, and does not know these three kinds yet. Choose lights by something else: a group picked because it holds fog is skipped at build, and its baked light does not animate in the level.
- **No match returns an empty array,** and `prl-build` warns with the name. The warning says whether no map group has the name, or one has it but holds nothing scripts reach. Renaming a group in TrenchBroom breaks a script that uses its old name, so look for this warning.
- **Call it where you call `getMapEntities`:** in a level's data script, during module evaluation or in `setupLevel`. In a mod start script it raises an error.
- **Lights a prop carries are not in the result.** Put a map light beside a lit prop, in the same map group.

For what else keeps a copy to its own parts, see [Copying a Group](level_design.md#copying-a-group).

**A reaction all the copies share.** `spring` above differs from copy to copy, because its steps name that copy's lamp and launchers. A reaction in the loop that names no member is the same in every copy. Left [unnamed](#named-and-unnamed-reactions), it counts as one reaction, so a sound defined alone in the loop plays once for each press, not once for each copy. Give it a name and every copy's runs on each press.

If a shared reaction waits, bind it straight to each copy's trigger, and return it in `reactions` with the others:

```typescript
// wait is from "postretro", playSound from "postretro/ui".
const alarm = defineReaction([wait(800), playSound("sfx/test_tone")]);
// One wait for each plate: two plates pressed close together both sound.
plates.map((plate) => plate.on("enter", [spring, alarm]));
```

```lua
-- UI is require("postretro/ui").
local alarm = Postretro.defineReaction({ Postretro.wait(800), UI.playSound("sfx/test_tone") })
table.insert(triggerEvents, plate:on("enter", { spring, alarm }))
```

Do not reach it with `fire(alarm)` from each copy's `spring`. A wait reached through `fire` runs for one press at a time, so what follows it is dropped for a second plate pressed during the first one's wait.

### npcs and players

```typescript
npcs();                       // every NPC
npcs({ tag: "closet" });      // NPCs carrying "closet"
players();                    // every player
```

- `npcs()` reaches brain-driven characters that are not players, friendly or hostile alike. `update(fields)` applies a partial update to each NPC's state; its one field is `aggro: boolean`, and spawned NPCs arrive with it set. Setting it `false` lets [a swing under way](#a-swing-is-committed) finish first. `damage(amount)` damages each NPC.
- `npcs().equip(set)` replaces equipment with a declared set; `npcs().wield(weapon)` explicitly switches to a carried weapon. Both queue for the next tick's start, in reaction order. See [Runtime equip and lifecycle](#runtime-equip-and-lifecycle).
- `players()` reaches every player bound to a seat. A player whose connection is in a disconnect hold is skipped until they reclaim their seat. In single player it reaches you.
- A group has no members and no length. `npcs().length` and `npcs().map(…)` are type errors in TypeScript; `#g`, `g[1]` and `g.length` raise in Luau.
- Each verb returns one descriptor. Use it as a reaction body, or put it — unspread — in a `sequence`, before or after a `wait`. It resolves when its step runs, so `[wait(800), npcs().damage(5)]` damages the NPCs alive when the wait ends. A group with no matches does nothing.
- Groups resolve in the same order on every run with the same inputs.
- **Host only.** Group commands apply on the host and in single player. On a connected client they do nothing and log nothing above debug, because every machine runs the same reactions and the host's results replicate. The exception is a group command after a `wait` in a tail that fires for your own player (see [Steps after a `wait`](#steps-after-a-wait)): the client drops it and warns once per reaction per level. Member steps before a `wait` still run on the client; after a `wait` they run on the host only.
- **A `wait` tail runs once per activating player.** Each player's fire parks its own instance of the reaction, so on a volume that is not `once`, a group command after a `wait` runs once for every player who fired the trigger.

### Subject tokens

A trigger-event reaction receives `on.activators` (the players that caused the edge) and `on.trigger` (the volume that fired). A teleport-event reaction receives `on.activators` (the one player who teleported) and `on.teleporter` (the teleporter that fired; `arm`, `disarm`), as described in [teleporters.md](teleporters.md#the-teleport-event). A seam-event reaction receives `on.activators` (for `arrive` the arriving player, for `waiting`, `ready` and `cancelled` every player inside the seam) and `on.seam` (the seam that fired; `arm`, `disarm`), as described in [level-seams.md](level-seams.md#scripting). A reaction to a taken item receives `on.activators` (the taker) and `on.itemSpawn` (the point; `fire`), as described under [Item points](#item-points):

```typescript
const heal = defineReaction((on: TriggerEventParams) => on.activators.grantHealth(25));
const oneShot = defineReaction((on: TriggerEventParams) => ({
  sequence: [on.activators.damage(10), on.trigger.disarm()],
}));
```

```lua
local heal = Postretro.defineReaction(function(on) return on.activators:grantHealth(25) end)
```

Each verb returns one descriptor, usable as a reaction body or, unspread, as a sequence entry. Tokens are legal only before any `wait` — the fire that supplied them is gone once the reaction resumes — so a reaction that uses a token after a `wait` is rejected when the level installs, with an error naming it. Use `players()` after a `wait` instead.

### Spawner members and `spawned_tags`

An `entity_spawner` names an archetype and a count in TrenchBroom. Its member's `fire()` spawns one batch from that spawner only, never from another spawner sharing its tag. Two `fire()` steps spawn two batches.

The spawner's own `_tags` address the spawner. To make its NPCs reachable by tag, list the tags they should carry in its `spawned_tags` key (space-delimited). `npcs({ tag })` then reaches those NPCs beside any map-placed NPCs with the same tag. The spawner's own `_tags` never pass to its spawns. The member's `spawnedTags` field reports the list.

```typescript
const closets = getMapEntities("spawner", { tag: "closet_spawner" }); // spawned_tags "closet"
const release = defineReaction("closet.release", [
  closets.map((s) => s.fire()),
  npcs({ tag: "closet" }).update({ aggro: true }),
]);
```

The NPC step reaches the NPCs those spawners just released.

A `progress` reaction counts kills among the map-placed entities carrying its tag when the level loads. An NPC counts once when its death [settles](#npc-life-states), even if its body stays or it later revives. A breakable still counts on removal. NPCs a spawner releases later with that tag neither raise the total nor count toward it. Use [NPC entry events](#recipe-count-corpse-entries) to count those spawns. Each `progress` fires at most once per level for its tag and `fire` event. An entity despawned without being killed drops out of the total, so despawning the last unkilled member can itself fire the `progress`. If no map-placed entity carries the tag, the reaction logs a warning.

### Item points

An `item_spawn` in the map hands out one item (see
[level_design.md](level_design.md#items)). Its member has two methods:

- `fire()` puts a fresh item on the point. It does nothing while the item is
  there. On a point where every player may take the item once, it also lets
  everyone who took it have it again.
- `on("taken", [reactions])` runs reactions each time the point's item is taken.
  Return the result under `itemEvents` from `setupLevel`. The point's `on_taken`
  key in TrenchBroom names a reaction to run without this.

A reaction to a taken item receives `ItemTakenParams`: `on.activators` is the
player who took it, and `on.itemSpawn` is the point, whose one verb is `fire()`.
It runs after the item has given what it gives, on the host only, and never for
an item a player walked over and left.

```typescript
import { defineReaction, getMapEntities } from "postretro";
import type { ItemTakenParams } from "postretro";

// Taking the key springs a trap on whoever took it.
const ambush = defineReaction((on: ItemTakenParams) => on.activators.damage(5));
// A crate with `on_taken` `refill` never runs out.
const refill = defineReaction("refill", (on: ItemTakenParams) => on.itemSpawn.fire());

export function setupLevel() {
  return {
    reactions: [ambush, refill],
    itemEvents: getMapEntities("itemSpawn", { tag: "vault_key" }).map((s) => s.on("taken", [ambush])),
  };
}
```

```lua
local Postretro = require("postretro")

function setupLevel(_)
  local ambush = Postretro.defineReaction(function(on) return on.activators:damage(5) end)
  local refill = Postretro.defineReaction("refill", function(on) return on.itemSpawn:fire() end)
  local events = {}
  for _, s in ipairs(Postretro.getMapEntities("itemSpawn", { tag = "vault_key" })) do
    table.insert(events, s:on("taken", { ambush }))
  end
  return { reactions = { ambush, refill }, itemEvents = events }
end
```

A crate that refills itself gives a player standing on it at most one item per
game tick.

`itemSpawns` in `defineMod` sets the rule for every point that leaves the key
blank:

```typescript
defineMod({ /* … */ itemSpawns: { respawnMs: 30000, perPlayer: true } });
```

| Field | Default | Meaning |
|---|---|---|
| `respawnMs` | `0` | Milliseconds from a take to the item's return. `0` is never. |
| `perPlayer` | `false` | Every player may take the item once, and it stays for the others. With `respawnMs`, each player waits out their own time. |
| `keepTaken` | `false` | A take is remembered for the whole run: the item is still gone after `restartLevel` and when players return to the level. See [What a save remembers of items](#what-a-save-remembers-of-items). |

An item that `credits` everyone is handed out once under `perPlayer` too.

Under `perPlayer` a taken item disappears from its taker's screen and stays on the
others'. A player who joins later may take it. One who leaves and comes back with
the same character has still taken it.

An item whose `gives` are all per-player slots without `persist`, such as a key, is
the exception, with or without `perPlayer`. When a player leaves and the 30 seconds
that their place is kept run out, those slots are lost. What they took is then there
again: for them under `perPlayer`, and otherwise for whoever comes first. So a player
who leaves with the only key does not lock the others out. `keepTaken` keeps it gone.

To bring items back after so many kills or shots, when a door opens or when a player
runs out, see [Bringing items back](items-and-shops.md#bringing-items-back).

### Transactions

A transaction is what a player pays and what they get for it. Declare one with
`defineTransaction`, list it in `defineMod({ transactions })`, and sell it from a
reaction with `transact`. One transaction can serve a vending machine and a paid
door alike.

```typescript
import {
  defineMod, defineReaction, defineResource, defineStore, defineTransaction, players, read, refused, transacted,
} from "postretro";
import type { PlayerEventParams } from "postretro";
import { playSound } from "postretro/ui";

const cash = defineResource({ max: 999 });
const slugs = defineResource({ max: 50 });
const skills = defineStore("skills", {
  vigor: { type: "number", default: 0, range: [0, 5], perOwner: true, network: "ownerPrivate" },
});

export const buySlugs = defineTransaction({ cost: [cash.amount(50)], gives: [slugs.amount(8)] });
// Each level of vigor costs more than the last, until the range ends.
export const raiseVigor = defineTransaction({
  cost: [cash.amount(read(skills.vigor).plus(1).times(100))],
  gives: [skills.vigor.amount(1)],
});

const chime = defineReaction((on: PlayerEventParams) => playSound("shop/chime"));
const buzz = defineReaction((on: PlayerEventParams) => playSound("shop/buzz"));

export default defineMod({
  name: "My Mod", id: "my-mod", version: "1.0.0",
  resources: [cash, slugs],
  stores: [skills],
  transactions: [buySlugs, raiseVigor],
  reactions: [chime, buzz],
  playerEvents: [players().on(transacted(), [chime]), players().on(refused(), [buzz])],
});
```

In a level script, a vending machine is a trigger whose reaction sells. Everyone
who set the trigger off pays for their own:

```typescript
import { defineReaction, getMapEntities } from "postretro";
import type { TriggerEventParams } from "postretro";
import { buySlugs } from "./shop";

const vend = defineReaction((on: TriggerEventParams) => on.activators.transact(buySlugs));

export function setupLevel() {
  return {
    reactions: [vend],
    triggerEvents: getMapEntities("trigger", { tag: "slug_machine" }).map((t) => t.on("enter", [vend])),
  };
}
```

```lua
local buySlugs = Postretro.defineTransaction("buySlugs", {
  cost = { cash:amount(50) },
  gives = { slugs:amount(8) },
})
local vend = Postretro.defineReaction(function(on) return on.activators:transact(buySlugs) end)
```

| Field | Default | Meaning |
|---|---|---|
| `cost` | free | What the player pays: resources and number slots, each at most once. A literal amount is above zero, and whole for a resource. |
| `gives` | required | What they get: `player.health`, a layer, a resource or a number slot, each with `.amount(…)`, or a weapon's `defineEntity` value. |
| `when` | `true` | A Bool expression over the payer that must hold. |
| `credits` | `"taker"` | `"everyone"` gives to every player while the one who asked pays. |

- **All of the cost or none.** A player short of any part pays nothing and gets
  nothing. An amount may be an expression. A part of a resource rounds up in
  `cost` and down in `gives`.
- **Nobody pays for nothing.** When no part of `gives` would change anything, the
  sale is refused. When any part would, it goes through, and the rest gives what
  it can.
- **A sale can sell out.** A `gives` on a shared slot whose range ends at 1 sells
  once: of two players on one plate, one pays. Open a paid door from
  `becomes(read(vault.open).ge(1))` and it opens again, unpaid, when a player
  comes back to the level.
- **A dead player buys nothing,** nor does one whose life state has `touch: false`.
- **Sell at one place** with `when: read(getGameState().occupancy.tag("shop").inside)`,
  over the triggers tagged `shop` (see [Occupancy by tag](#occupancy-by-tag)).
- **From a menu,** give a button the transaction itself: `onPress: buySlugs`
  (see [Asking the host](#asking-the-host)). A button whose reaction runs `transact`
  is refused like any other that [changes the game](#what-a-button-may-run).

Hear a sale with `transacted` and a refusal with `refused`
(see [Per-player events](#per-player-events)). A reaction to either may sell
again; that sale is reported on the next tick, so a loop runs once per tick and
never hangs the game.

**Price an item where it lies** with `price` and `price_resource` on its point
(see [level_design.md](level_design.md#items)).

[items-and-shops.md](items-and-shops.md) has whole recipes for a vending machine, a
shelf, a shop menu, paid doors and an upgrade.

### Projectile trap members

A `projectile_trap` names a projectile weapon, a repeat interval and a phase in TrenchBroom (see [level_design.md](level_design.md#projectile-traps)). Its member has three verbs, each returning steps:

- `fire()` runs one shot pattern of the trap's weapon. It is ignored while the weapon is firing or recovering, so two `fire()` steps with no `wait` between them fire once.
- `start(options?)` repeats on a fixed rhythm: the first pattern `phaseMs` after the start, then one every `intervalMs`. Options apply to this run only; an omitted one takes the trap's authored value. `start` on a running trap does nothing. `intervalMs` must be positive and `phaseMs` not negative, or the reaction is rejected when the level loads.
- `stop()` ends the repeats; a pattern already under way finishes.

Every trap step acts on the host only. A step that runs during a trigger's or teleporter's own tick acts that tick; every other step — after a `wait`, from a named or `levelLoad` reaction, or from a player event — acts on the next tick.

```typescript
const traps = getMapEntities("trap", { tag: "wave" }).sort((a, b) => a.position.x - b.position.x);
const sweep = defineReaction("wave.sweep", traps.map((t, i) => [i ? wait(250) : [], t.fire()]));
// One period covers the whole wave plus a pause, so the wave rolls.
const periodMs = traps.length * 250 + 1500;
const loopOn = defineReaction(
  "wave.loopOn",
  traps.map((t, i) => t.start({ intervalMs: periodMs, phaseMs: i * 250 })),
);
```

```lua
local traps = Postretro.getMapEntities("trap", { tag = "wave" })
table.sort(traps, function(a, b) return a.position.x < b.position.x end)
local periodMs = #traps * 250 + 1500
local steps = {}
for i, t in ipairs(traps) do
  table.insert(steps, t:start({ intervalMs = periodMs, phaseMs = (i - 1) * 250 }))
end
local loopOn = Postretro.defineReaction("wave.loopOn", steps) -- nested tables flatten
```

### Attack pool members

An `ai_attack_pool` gives an arena its own attack budget (see [level_design.md](level_design.md#attack-pools) and [Attack tokens and budgets](#attack-tokens-and-budgets)). Its member has two verbs, each returning steps:

- `start()` runs the pool. Every enemy carrying its `member_tag` then takes turns in it, under its `budget_profile`, and while it runs an enemy a spawner releases with the tag in its `spawned_tags` joins on spawning. `start` on a running pool assigns its current tag holders again and leaves turns, waiting enemies and refreshing counts as they are, so one step returns a group from "frenzy" to "calm".
- `stop()` returns the pool's members to the default pool and drops its refreshing counts. `stop` on a stopped pool does nothing.

Each enemy is in one pool at a time, and the latest assignment wins: starting a second pool over the same members moves them to it, and stopping that pool returns them to the default pool, not the first. An enemy spawned with tags matching two running pools joins the one started or restarted latest. Changing an enemy's tags later moves no one. A pool's members keep the turns they hold when they change pool; those turns count against the new pool until they end.

Every pool step acts on the host only, and no pool runs when a level starts or restarts. A step that runs during a trigger's or teleporter's own tick acts before that tick's attacks are decided; every other step — after a `wait`, from a named or `levelLoad` reaction, or from a player event — acts on the next tick. Steps on one tick apply in the order they were issued, beside any spawns between them.

```typescript
// A trigger with `target_tag arena` and `command start` does the same with no script.
defineReaction("arena.start", {
  sequence: getMapEntities("attackPool", { tag: "arena" }).flatMap((p) => p.start()),
});
defineReaction("arena.cleared", getMapEntities("attackPool", { tag: "arena" }).map((p) => p.stop()));
```

```lua
local steps = {}
for _, p in ipairs(Postretro.getMapEntities("attackPool", { tag = "arena" })) do
  table.insert(steps, p:start())
end
Postretro.defineReaction("arena.start", { sequence = steps }) -- nested tables flatten
```

### LightEntityHandle

Returned by `getMapEntities("light")`.

| Field | Type | Description |
|-------|------|-------------|
| `id` | `EntityId` | Stable entity id. Pass to `setLightAnimation` steps. |
| `position` | `{ x, y, z }` | Light origin in world space at query time. For an area light (`light_area`), the centre of its glowing faces, weighted by their area. |
| `isDynamic` | `boolean` | Whether the light is runtime-dynamic. Dynamic lights participate in the per-fragment GPU light loop and the shadow-slot scheduler. This is not a color-animation eligibility flag. |
| `tags` | `string[]` | The entity's tags at query time. Empty array if untagged. |
| `component` | `LightComponent` | Full component snapshot at query time. See [LightComponent](#lightcomponent) below. |

#### Example — rolling wave down a hallway

Tag the hallway lights `"hallway_wave"` in TrenchBroom. The data script queries them, sorts along the x axis, and offsets each `phase` so the pulse travels.

**TypeScript**

```typescript
import { defineReaction, getMapEntities } from "postretro";
import type { LightAnimation } from "postretro";

const pulse: LightAnimation = {
  periodMs: 10000,
  brightness: [
    0.1, 0.1, 0.1, 0.1, 0.1,
    0.3, 0.8, 1.0, 0.8, 0.3,
    0.1, 0.1, 0.1, 0.1, 0.1,
    0.1, 0.1, 0.1, 0.1, 0.1,
  ],
};

export function setupLevel() {
  const lights = getMapEntities("light", { tag: "hallway_wave" })
    .sort((a, b) => a.position.x - b.position.x);

  const wave = defineReaction("levelLoad", {
    sequence: lights.map((light, i) => ({
      id: light.id,
      primitive: "setLightAnimation" as const,
      args: { ...pulse, phase: i / lights.length },
    })),
  });
  return { reactions: [wave] };
}
```

**Luau**

```lua
local Postretro = require("postretro")

local pulse = {
  periodMs = 10000,
  brightness = {
    0.1, 0.1, 0.1, 0.1, 0.1,
    0.3, 0.8, 1.0, 0.8, 0.3,
    0.1, 0.1, 0.1, 0.1, 0.1,
    0.1, 0.1, 0.1, 0.1, 0.1,
  },
}

function setupLevel(_ctx)
  local lights = Postretro.getMapEntities("light", { tag = "hallway_wave" })
  table.sort(lights, function(a, b)
    return a.position.x < b.position.x
  end)

  local steps = {}
  for i, light in ipairs(lights) do
    steps[i] = { id = light.id, primitive = "setLightAnimation", args = {
      periodMs = pulse.periodMs,
      brightness = pulse.brightness,
      phase = (i - 1) / #lights,
    } }
  end
  return { reactions = { Postretro.defineReaction("levelLoad", { sequence = steps }) } }
end
```

### Baked-light membership

When a map data script animates a static map light with `setLightAnimation`, the
map build reserves its animated baked-light data automatically. Do not add
`_animated 1` for that light in either TypeScript or Luau. The rule applies only
to reactions returned by that map's `setupLevel`; use `_animated 1` when a
mod-global reaction can animate the static light.

Do not gate this setup on store reads. Compile-time membership evaluation has no
live or persisted store and returns neutral/nil values from store primitives,
which can differ from runtime state. If a static light is animated at runtime
without baked membership, the engine warns as a safety net. Dynamic lights
remain runtime-only, and no animation curves are baked.

### TriggerVolumeHandle

Returned by `getMapEntities("trigger")`. The snapshot exposes only
`id`, `position`, and `tags`; arming state and activation phase remain
engine-owned. The handle adds command builders for the live entity and the
volume's own event source.
Switch entities also carry a trigger component and are
indistinguishable from authored trigger volumes here; separate them with a
tag convention.

| Field | Type | Description |
|-------|------|-------------|
| `id` | `EntityId` | Stable entity id. |
| `position` | `{ x, y, z }` | Trigger origin in world space at query time. |
| `tags` | `string[]` | Trigger tags at query time. Empty array if untagged. |

For a switch, `position` is the centre of its (asymmetrically grown)
activation volume, not the visible console — expect roughly 0.3 m of offset
at default reach. Don't use `trigger.position` to place switch-attached
effects; anchor those to the switch's own geometry instead.

```typescript
trigger.arm();                   // [{ id: trigger.id, primitive: "armTrigger", args: {} }]
trigger.disarm();                // [{ id: trigger.id, primitive: "disarmTrigger", args: {} }]
trigger.on("enter", [reaction]); // { trigger: trigger.id, event: "enter", fire: [...] }
```

List `arm()` or `disarm()` in an array body or a reaction's `sequence`. Return `on(…)`
entries from `setupLevel`'s `triggerEvents` (see [Trigger events](#trigger-events)).
In Luau, call the same methods with `trigger:arm()`, `trigger:disarm()` and
`trigger:on("enter", { reaction })`:

```lua
trigger:arm()    -- { { id = trigger.id, primitive = "armTrigger", args = {} } }
trigger:disarm() -- { { id = trigger.id, primitive = "disarmTrigger", args = {} } }
```

---

## Trigger events

A trigger event runs reactions when a player enters or leaves a trigger volume.
Its reactions receive `TriggerEventParams`: the `on.activators` and
`on.trigger` [subject tokens](#subject-tokens) and the numeric `on.occupancy`,
the occupant count at that edge. There are two ways to declare one.

**In a level:** a trigger member's `on`, returned from `setupLevel`'s
`triggerEvents`. It binds that one volume, and no other volume sharing its tag.

```typescript
triggerEvents: getMapEntities("trigger", { tag: "reveal_plate" }).map((t) => t.on("enter", [reveal])),
```

**In the mod manifest:** `defineTriggerEvent({ tag, event, fire, levels? })`,
returned from `ModManifest.triggerEvents`. No level exists when the mod loads,
so the rule is keyed by tag: it binds every volume carrying `tag` in each
level whose catalog tags match `levels` (every level when omitted).

```typescript
import { defineMod, defineReaction, defineTriggerEvent, players } from "postretro";

const storyBeat = defineReaction("story.beat", players().grantHealth(10));

export default defineMod({
  name: "My Mod", id: "my-mod", version: "1.0.0",
  reactions: [storyBeat],
  triggerEvents: [defineTriggerEvent({ tag: "story_plate", event: "enter", fire: [storyBeat] })],
});
```

```lua
Postretro.defineTriggerEvent({ tag = "story_plate", event = "enter", fire = { storyBeat } })
```

- Each form is accepted only where it belongs. A tag-keyed entry returned from
  `setupLevel`, or a volume-keyed one in `ModManifest`, is skipped at load with
  a warning naming the level script or the manifest; the valid entries beside
  it still install.
- On one edge, work runs in this order: the brush's own `on_fire` / `on_exit`
  reactions, then mod-manifest trigger events, then level trigger events —
  each in the order you wrote them.
- A reaction reached through two trigger events on the same volume and edge
  runs once, with a warning naming both. Running it twice would double its
  effects and restart any `wait` in it.
- An interruptible `wait` in a reaction bound with `t.on("enter", …)` is
  cancelled when a player leaves that volume; no exit registration is needed.

---

## getGravity / setGravity

Read and write the level's default gravity at runtime: the gravity everywhere outside a `gravity_volume`. The starting value is set per-map via the `initialGravity` worldspawn KVP in TrenchBroom.

Inside a `gravity_volume` the volume's own `gravity` holds. `setGravity` never reaches inside one, and `getGravity` keeps returning the level default even while the player stands in one ([level design reference](level_design.md#environment-volumes-fluids-gravity-and-push)).

**Sign convention:** negative = downward, positive = upward. The default is `-20.32` m/s², Quake's 800 units/s² at the map scale — about twice Earth's −9.81, so jumps land quickly.

```typescript
// TypeScript
import { getGravity, setGravity } from "postretro";

const g = getGravity();   // → -20.32 at level load (from initialGravity KVP)
setGravity(-10.16);       // half the default — effect is immediate
```

```lua
-- Luau
local g = Postretro.getGravity()   -- → -20.32 at level load
Postretro.setGravity(-10.16)
```

`setGravity` rejects `NaN` and non-finite values silently (a warning is logged) so a misbehaving script cannot break particle physics. The value persists until the next level load or another `setGravity` call.

**Across a `seamless` seam**, a map's `setupLevel` runs some frames after its players arrive, so a `setGravity` in it changes the gravity under them. Set the map's own gravity with `initialGravity`, which holds from the first frame.

**TrenchBroom KVP:** optionally set `initialGravity` (float, m/s²) on the `worldspawn` entity. When absent, prl-build uses the default `-20.32`. Supplied malformed or non-finite values are compile errors. Example, Earth gravity: `"initialGravity" "-9.81"`.

**Particles:** gravity acts on each particle times its layer's `gravityScale`. At `1` it falls as a body does, at `0` it floats, and a negative value rises, faster under stronger gravity.

---

## LightAnimation

A `LightAnimation` describes one looping (or finite) animation cycle. All fields except `periodMs` are optional — omit a field to leave that channel unchanged.

| Field | Type | Default | Description |
|-------|------|---------|-------------|
| `periodMs` | `number` | required | Total duration of one cycle, in milliseconds. |
| `brightness` | `number[]` | `null` | Brightness multiplier samples. The GPU interpolates via Catmull-Rom over the period. `0` = off, `1` = full intensity. Values above `1` are valid. |
| `color` | `Vec3[]` | `null` | RGB color samples (`{ x, y, z }`). Accepted on dynamic and animated-baked static lights; the curve recolors their direct and baked-indirect contributions while preserving authored intensity. |
| `direction` | `Vec3[]` | `null` | Unit-vector direction samples for spot lights. Non-unit samples are silently normalized. Zero-length samples are rejected with `InvalidArgument`. Refused on Area lights. |
| `phase` | `number` | `null` | Offset into the cycle where this light starts, in `[0, 1)`. Use to offset lights in a sequence. Values outside `[0, 1)` are normalized automatically. |
| `playCount` | `number` | `null` | Number of complete cycles to play, then stop. `null` loops forever. |
| `startActive` | `boolean` | `null` (true) | `false` defers the animation until an event activates the entity. Mirrors the FGD `_start_inactive` flag. |

---

## LightComponent

The full component state returned in `LightEntity.component`. All fields are read-only on the snapshot; return `setLightAnimation` steps from reactions to mutate the live entity.

| Field | Type | Description |
|-------|------|-------------|
| `lightType` | `"Point" \| "Spot" \| "Directional" \| "Area"` | Light shape. `"Area"` is a `light_area`: a baked light that emits from its glowing faces (see [Area lights](#area-lights) below). |
| `intensity` | `number` | Brightness multiplier (linear, unbounded). |
| `color` | `{ x, y, z }` | Linear RGB base color, nominally `[0, 1]`. |
| `falloffModel` | `"Linear" \| "InverseDistance" \| "InverseSquared"` | Attenuation model. Always `"InverseSquared"` for an area light. |
| `falloffRange` | `number` | Attenuation radius, in meters. For an area light, its reach: the authored `_falloff_range`, or the reach the compiler worked out from its brightness and size. |
| `coneAngleInner` | `number \| null` | Inner cone half-angle in radians. `null` for non-Spot lights. |
| `coneAngleOuter` | `number \| null` | Outer cone half-angle in radians. `null` for non-Spot lights. |
| `coneDirection` | `{ x, y, z } \| null` | Normalized aim vector. `null` for Point and Area lights. |
| `isDynamic` | `boolean` | Same as `LightEntity.isDynamic`. |
| `animation` | `LightAnimation \| null` | Active animation, or `null` if none. Reflects the last executed `setLightAnimation` step. |

### Area lights

An area light (`lightType` `"Area"`) is an ordinary member of `getMapEntities("light")`, in its map order among the other lights. Its snapshot reads `position` at the centre of its glowing faces, `falloffModel` `"InverseSquared"`, `falloffRange` its reach, and no cone. Its glowing faces follow its animation: they brighten, dim and change colour with the room on the same frame.

- **Brightness and colour animate.** `pulse`, `fade`, `flicker`, `colorShift` and a raw `setLightAnimation` with `brightness` or `color` work as on any baked light. A map script that animates one reserves its animated bake, as for any static light (see [Baked-light membership](#baked-light-membership)).
- **Direction does not.** An area light has no aim, so `sweep`, or any `setLightAnimation` carrying `direction`, fails with `InvalidArgument` and leaves the light's animation unchanged.
- **A refused target stops the whole step.** A tagged or group `setLightAnimation` checks every target before it writes any. If one target refuses, for example a `sweep` over spot lights and an area light, no target changes, and nothing reaches co-op clients.
- **A refused `levelLoad` step never runs.** It does not start the light or reserve its animated bake. An area light with `_start_inactive 1` whose only `levelLoad` step is a `sweep` starts dark.
- **A `light 0` area light holds its last one-shot value.** It lights nothing, so a finished `fade` or one-shot colour change cannot be folded into its brightness. Its `animation` instead becomes a looping one-key hold at the final brightness and colour, with `playCount` `null`. Clearing that animation, or setting another one, replaces the hold, so the next animation starts from `_glow` × `_color` rather than the held value. On a lit light, a second shot starts where the first one settled.

```typescript
import { defineReaction, getMapEntities } from "postretro";

export function setupLevel(_ctx: unknown) {
  const panels = getMapEntities("light", { tag: "skylight" });
  return {
    reactions: [
      defineReaction("levelLoad", {
        sequence: panels.flatMap((p) => p.pulse({ min: 0.3, max: 1.0, periodMs: 900 })),
      }),
    ],
  };
}
```

---

## Vocabulary helpers

Light handles expose `flicker`, `pulse`, `fade`, `colorShift`, and `sweep`. Each returns a one-step `SequenceStep[]`. List those arrays in an array body or a `sequence`; nested arrays flatten. Generic keyframe utilities (`timeline`, `sequence`, the `Keyframe` type) remain usable when constructing a raw `setLightAnimation` step.

None of the helpers set `phase`. Set it at the call site to offset several lights.

### `flicker`

```typescript
light.flicker(opts: { min: number; max: number; rate: number }): SequenceStep[]
```

Builds one `setLightAnimation` step with an 8-sample irregular brightness curve. `rate` is flicker frequency in Hz; `periodMs` is `1000 / rate`.

```typescript
defineReaction("alarm", { sequence: light.flicker({ min: 0.2, max: 1.0, rate: 8 }) });
```

```lua
defineReaction("alarm", { sequence = light:flicker({ min = 0.2, max = 1.0, rate = 8 }) })
```

---

### `pulse`

```typescript
light.pulse(opts: { min: number; max: number; periodMs: number }): SequenceStep[]
```

Builds one `setLightAnimation` step with a 16-sample sine-approximating brightness curve oscillating between the given bounds over one period.

```typescript
defineReaction("pulse", { sequence: light.pulse({ min: 0.4, max: 1.0, periodMs: 2000 }) });
```

```lua
defineReaction("pulse", { sequence = light:pulse({ min = 0.4, max = 1.0, periodMs = 2000 }) })
```

---

### `colorShift`

```typescript
light.colorShift(opts: { values: Vec3[]; periodMs: number }): SequenceStep[]
```

Builds one `setLightAnimation` step that cycles uniformly through the given RGB colors over `periodMs`. Works on dynamic and authored static lights.

```typescript
defineReaction("shift", { sequence: light.colorShift({ values: [{ x: 1, y: 0, z: 0 }, { x: 0, y: 0, z: 1 }], periodMs: 3000 }) });
```

---

### `sweep`

```typescript
light.sweep(opts: { values: Vec3[]; periodMs: number }): SequenceStep[]
```

Builds one `setLightAnimation` step that sweeps a spot light's direction through the given unit vectors over `periodMs`. Samples are normalized; zero-length vectors error at the primitive. An area light refuses it with `InvalidArgument` (see [Area lights](#area-lights)).

```typescript
defineReaction("sweep", { sequence: light.sweep({ values: [{ x: 1, y: 0, z: 0 }, { x: 0, y: 0, z: -1 }, { x: -1, y: 0, z: 0 }], periodMs: 4000 }) });
```

---

### `timeline`

```typescript
timeline<T extends number[]>(keyframes: [number, ...T][]): [number, ...T][]
```

Validates and returns a list of `[absolute_ms, ...values]` keyframes. Each entry is `[timestamp, ...channelValues]` where timestamps must be strictly increasing. `timeline` does not construct a `LightAnimation` itself — it validates the keyframe shape and returns the array for you to embed in an animation.

Throws a descriptive error if any entry has the wrong arity, a non-finite value, or an out-of-order timestamp.

```typescript
const kf = timeline([
  [   0, 0.0],
  [ 500, 1.0],
  [1000, 0.0],
]);
const step = { id: light.id, primitive: "setLightAnimation" as const,
  args: { periodMs: 1000, brightness: kf.map(([, v]) => v) } };
```

---

### `sequence`

```typescript
sequence<T extends number[]>(keyframes: [number, ...T][]): [number, ...T][]
```

Same as `timeline`, but accepts `[delta_ms, ...values]` keyframes. The first entry is passed through verbatim; each subsequent timestamp is accumulated from the running sum of deltas. Returns the canonical absolute-timestamp form.

Non-positive deltas produce a non-monotonic timestamp and throw a descriptive error.

```typescript
const kf = sequence([
  [  0, 0.0],  // t = 0 ms
  [200, 1.0],  // t = 200 ms
  [300, 0.5],  // t = 500 ms
  [500, 0.0],  // t = 1000 ms
]);
```

In Luau, arrays are 1-indexed, so keyframe entries are `{timestamp_or_delta, value, ...}` tables:

```lua
local kf = sequence({
  {  0, 0.0 },
  {200, 1.0 },
  {300, 0.5 },
  {500, 0.0 },
})
```

---

## LightEntity handle methods

Methods on the handle returned by `getMapEntities("light")`. In TypeScript, called as `light.method()`; in Luau, called as `light:method()`.

### Raw install and clear steps

Handle capability methods cover common installs. For a custom animation or a clear, author a `setLightAnimation` sequence step directly. `args: null` / `nil` clears the animation when the reaction fires. The last executed step wins.

```typescript
const clear = defineReaction("clearLight", {
  sequence: [{ id: light.id, primitive: "setLightAnimation", args: null }],
});
```

---

## FogVolumeComponent

Returned in `FogVolumeHandle.component` from `getMapEntities("fog")`. All fields are read-only on the snapshot; mutate the live entity by registering a sequenced reaction whose steps invoke the fog reaction primitives below.

| Field | Type | Description |
|-------|------|-------------|
| `density` | `number` | Optical density of the volume. `0` is transparent; values above `1` saturate quickly. Wire default: `0.5`. |
| `glow` | `number` | How much the fog lights up near light sources, in `[0.0, 1.0]`. `0` stays dark under bright lights; `1` picks up full light color. Raise for misty glow, lower for thick opaque smoke. Wire default: `0.6`. |
| `edgeSoftness` | `number` | Soft falloff width at the volume boundary, in meters. `0` is a hard edge. |
| `falloff` | `number` | Radial falloff exponent. Used by `fog_lamp`, `fog_tube`, and axis-aligned `fog_volume` (ellipsoid path). Stored on plane-bounded `fog_volume` (non-axis-aligned) entities but not consulted by their shader path. Wire default per FGD: `fog_lamp` = `2.0`, `fog_tube` = `1.5`, axis-aligned `fog_volume` = `2.0`. |
| `tint` | `readonly [number, number, number]` | Per-volume RGB scatter multiplier in linear space. `[1, 1, 1]` = no tint. Each channel clamped to `[0, +∞)`. |
| `saturation` | `number` | Saturation of transmitted SH irradiance: `0` = greyscale, `1` = natural, `>1` = boosted. Default `1.0`. Clamped to `[0, +∞)`. |

---

## EmissiveVolumeComponent

Returned in `EmissiveVolumeHandle.component` from `getMapEntities("emissive")`, one per `emissive_volume` brush entity (see [Emissive Volumes](level_design.md#emissive-volumes)). A snapshot taken when the query runs; change the live volume with the emissive reaction primitives below.

| Field | Type | Description |
|-------|------|-------------|
| `min` | `number` | The authored `emissive_min`: the glow multiplier at brightness `0`. No primitive writes it. |
| `max` | `number` | The authored `emissive_max`: the multiplier at brightness `1`, and with no script. At least `min`. No primitive writes it. |
| `brightness` | `number` | The scripted position between `min` and `max`, in `[0, 1]`: `0` glows at `min`, `1` at `max`. `1` until a script writes one; while an animation runs, its current sample. |
| `color` | `readonly [number, number, number]` | The scripted linear tint, each channel in `[0, 1]`. The authored `emissive_color` until a script writes one. |

A member face glows at its texture's `_e` colour × texture strength × (`min` + `brightness` × (`max` − `min`)) × `color`.

```typescript
const signs = getMapEntities("emissive", { tag: "bar_sign" });
const reactions = signs.map((sign) =>
  defineReaction("levelLoad", { sequence: sign.flicker({ min: 0.3, max: 1, rate: 6 }) }),
);
reactions.push(defineReaction("powerCut", { primitive: "setEmissiveBrightness", tag: "bar_sign", args: { brightness: 0 } }));
reactions.push(defineReaction("doorLocked", { primitive: "setEmissiveColor", tag: "status_lamp", args: { color: [1, 0.05, 0.02] } }));
```

```lua
for _, sign in Postretro.getMapEntities("emissive", { tag = "bar_sign" }) do
  table.insert(reactions, Postretro.defineReaction("levelLoad", { sequence = sign:flicker({ min = 0.3, max = 1, rate = 6 }) }))
end
```

`pulse` loops a sine between `min` and `max` over `periodMs`; `fade` ramps from `from` to `to` over `periodMs` once and holds `to`; `flicker` loops an irregular pattern between `min` and `max`, `rate` times a second. Each returns one `setEmissiveAnimation` step.

---

## Reaction primitives

Reaction primitives run from named reactions built with `defineReaction` and
returned by `setupLevel`. You normally build them through a target's methods
(see [Addressing entities](#addressing-entities)); this section documents what
each primitive does. A member step carries `{ id, primitive, args }`; a group
command carries `{ primitive, kind, tag?, args }`. The scripting VM is not live
at runtime — primitives execute entirely in Rust against the entity registry.

A hand-written descriptor may still name a `tag` and no `kind`. It reaches every
entity carrying that tag, of any kind, each time the reaction fires. The fog
primitives below have no typed builder yet, so they are written this way.

The fog reaction primitives are tag-targeted: when the surrounding reaction's `tag` filter resolves to a list of fog-bearing entities, every match receives the update. Entities matched by tag but lacking a `FogVolumeComponent` are skipped with `log::warn!` (typo guard). Empty target sets are a debug-log no-op.

### `setEmitterRate`

```typescript
{ scale: number }
```

Sets the `rateScale` of every emitter on a target: `0` stops it, `1` is the effect's authored `rate`, `2` twice that. It takes the place of a map entity's `rate_scale`. Particles already out live on, and a `burst` neither repeats nor scales. A scale outside 0 to 1000 takes the nearer end with a warning, and an entity without an emitter is skipped with one. No typed builder exists yet: name a `tag`, as the fog primitives do.

### `setFogDensity`

```typescript
{ density: number }
```

Overwrites `FogVolumeComponent.density` on every target. `density` must be finite and `>= 0`; out-of-range values clamp to `0.0` with a `log::warn!`. There is no upper clamp — large values saturate the shader.

### `setFogGlow`

```typescript
{ glow: number }
```

Overwrites `FogVolumeComponent.glow` on every target. `glow` must be finite and within `[0.0, 1.0]`; out-of-range values clamp into range with a `log::warn!`.

### `setFogEdgeSoftness`

```typescript
{ edgeSoftness: number }
```

Overwrites `FogVolumeComponent.edgeSoftness` on every target. `edgeSoftness` must be finite and `>= 0`; out-of-range values clamp to `0.0` with a `log::warn!`.

### `setFogFalloff`

```typescript
{ falloff: number }
```

Overwrites `FogVolumeComponent.falloff` on every target. `falloff` must be finite and strictly `> 0`; out-of-range values are dropped (the target's existing `falloff` is preserved) with a `log::warn!`. Accepted on every fog entity type — `fog_volume` plane-sweep volumes store the value but their shader path does not read it.

### `setFogParams`

```typescript
{
  density?: number,
  glow?: number,
  edgeSoftness?: number,
  falloff?: number,
  tint?: readonly [number, number, number],
  saturation?: number,
  minBrightness?: number,
  lightRange?: number,
}
```

Combined partial-update primitive. Any subset of the eight fields may be present. Each field is validated independently per the rules above (out-of-range `density` / `glow` / `edgeSoftness` / `tint` channel / `saturation` / `minBrightness` clamp; a non-positive or non-finite `lightRange` clamps to `0.001`; out-of-range `falloff` is dropped). Absent fields preserve the target's current component value. The component is mutated once per target with the merged result; if all supplied fields fail validation, no write occurs for any target.

Use `setFogParams` when an author wants to change two or more fields atomically — adjacent single-field steps would briefly observe a partial update on the GPU.

### Emissive primitives

Three primitives write an emissive volume, and none writes its authored `min` or `max`. Each is tag-targeted like the fog primitives: every tagged volume receives the write, a tagged entity that is not an emissive volume is skipped with a warning while the rest are still written, and a tag matching nothing does nothing. Values are brightness in `[0, 1]` and linear colour channels in `[0, 1]`.

| Write | Brightness | Running animation | Colour |
|-------|------------|-------------------|--------|
| `setEmissiveBrightness` | set | **cleared** | kept |
| `setEmissiveColor` | kept | kept, timing and all | set |
| `setEmissiveAnimation` | the curve's samples | installed, or cleared by `null` | kept |

Within one reaction body, writes apply in order, so the later of a brightness write and an animation install wins.

### `setEmissiveBrightness`

```typescript
{ brightness: number }
```

Holds `brightness` on every target and stops any running brightness animation. A finite fade it interrupts never settles over the written value. A value outside `[0, 1]` clamps, with one warning per write.

### `setEmissiveColor`

```typescript
{ color: readonly [number, number, number] }
```

Sets the linear tint on every target. A channel above `1` reads `1` and a negative channel reads `0`, with one warning per write. Brightness and any running animation are left alone: a flicker keeps its timing and samples in the new colour.

### `setEmissiveAnimation`

```typescript
{ periodMs: number, playCount?: number, brightness: number[] } | null
```

Installs a brightness curve on every target: `brightness` holds samples in `[0, 1]`, evenly spaced over `periodMs` and blended linearly. `playCount` absent loops forever; a finite count plays that many periods, then holds the last sample as the volume's brightness. `null` clears the curve and holds the brightness it last sampled (before the flash limiter).

- Samples outside `[0, 1]` clamp, with one warning.
- A `periodMs` at or below `0`, or an empty `brightness`, warns and installs nothing; the volume keeps its animation and brightness.
- A `flicker` at `rate: 0` builds an infinite period. Like any `NaN` or infinite number a script returns, it is an error naming the field: authored numbers must be finite.
- `playCount: 0` reads `1`, with a warning.
- Installing the curve that is already running keeps its timing, so a repeated `levelLoad` install does not restart it. Any other install starts from the first sample, including the same curve after a `setEmissiveBrightness` or a `null` clear, even within one reaction or drain. Re-installing a finite curve on the frame it finishes restarts it from the first sample rather than letting it settle.

### `applyDamage`

```typescript
const trap = defineReaction("trap.sprung", npcs({ tag: "pit_dwellers" }).damage(35));
const shock = defineReaction((on: TriggerEventParams) => on.activators.damage(10));
const purge = defineReaction("purge", players().damage(20));
```

`damage(amount)` on an NPC group, the player group or `on.activators` routes a
fixed `amount` of damage through the engine's damage chokepoint for every
resolved target that carries a health component. Use it to script scene damage
(a trap, a collapsing floor, a retaliation strike); for damage over time, apply
a [status](#statuses) instead.

`amount` must be **finite and `>= 0`**. Damage lowers HP and runs applicable
impact policies. Author life-state changes, healing and immediate removal in
those policies. The death sweep records deaths and enforces the NPC corpse
budget. See [NPC life states](#npc-life-states).

`damage(amount, { type })` names the damage type the hit deals — a registered
handle, such as `npcs({ tag: "turret" }).damage(40, { type: shock })`. Without
one it deals the mod's `defaultDamageType`. A bad type reference or an unknown
option key drops that reaction at install. See
[Defense layers and damage types](#defense-layers-and-damage-types).

A `progress` reaction can fire a damage reaction by name, or a `trigger_volume`
can name it through `on_fire` or `on_exit`. When a trigger fires, its top-level
consequential steps — including `applyDamage` — run in that fixed tick.
Presentation, system, and lifecycle steps drain app-side afterward. Work reached
through `onComplete` is retained as a deferred residual and drains through that
app-side path on the same fire. A `progress` reaction behaves differently:
naming one from a trigger does **not** fire its target — progress is tracked
independently, and its target fires only when the kill threshold is reached,
however many ticks later that is. The canonical progress use is a threshold that
fires an event of the same name. The engine source repository's
`content/dev/maps/combat-demo.README.md` walks through one; it is not part of
the SDK bundle.

### `grantHealth`, `grantResource` and `takeResource`

For defense layers, `grantLayer(layer, amount?)` takes the same targets: see
[Grants](#grants).

```typescript
import { defineReaction, players } from "postretro";
import type { TriggerEventParams } from "postretro";
import { cash, shells } from "./resources";

const ammoStation = defineReaction((on: TriggerEventParams) => on.activators.grantResource(shells, 24));
const toll = defineReaction((on: TriggerEventParams) => on.activators.takeResource(cash, 10));
const healStation = defineReaction("healStation", players().grantHealth(25));
```

```lua
local ammoStation = Postretro.defineReaction(function(on)
  return on.activators:grantResource(shells, 24)
end)
local healStation = Postretro.defineReaction("healStation", Postretro.players():grantHealth(25))
```

On `players()` they reach every player once. On `on.activators` they reach only the
players whose trigger edge fired, and on `on.player` the player of the event.

- **`grantHealth(amount)`** adds health, up to the player's maximum.
- **`grantResource(resource, amount)`** adds a [resource](#resources), up to the
  player's limit. Pass the handle, not its name.
- **`takeResource(resource, amount)`** takes what is there and stops at zero. It is a
  toll, not a price: a player with 4 cash loses 4. To refuse a player who cannot pay,
  sell with a [transaction](#transactions).

Amounts are plain finite numbers, and a negative one does nothing. A player without
the part a grant fills is skipped with a warning, and the others still get theirs.
A resource the mod does not register fails load in a mod's reaction.

These reaction grants are separate from impact policies. Script damage has no
damager, so `impact.source` grants on it reach no one (see
[Impact policies](#impact-policies)).

### `addSlot`

```typescript
import { defineReaction } from "postretro";
import type { TriggerEventParams } from "postretro";

// progression.xp is a writable numeric `perOwner: true` slot.
const objectiveAward = defineReaction((on: TriggerEventParams) =>
  on.activators.addSlot(progression.xp, 100),
);
```

`addSlot(slot, delta)` on `players()` or `on.activators` adds a finite `delta`
to each selected player's current slot value on the host. The slot must be a
writable numeric `perOwner: true` slot; global, readonly, and non-numeric slots
are rejected.

The addition is per selected owner, so repeated or overlapping awards compose
additively (subject to the slot's normal range validation). A target set with no
matches is a no-op.

### Impact policies

`const reward = defineImpactEvent(filter, build)` declares what an in-tick hit means; its binding, `reward`, is its authored ID (see [Names from `const` bindings](#mod-entry-point)). Inside helpers and other expression positions, and in Luau, pass the ID first: `defineImpactEvent("reward", filter, build)`. The authored ID is one portable ASCII segment: 1–64 bytes using only letters, digits, `_`, `.`, or `-`. Do not include `:`: when the event is composed, the engine qualifies it as `<modId>:<authoredId>`. An override must add a `tag`; it can only narrow the base target set.

Every fire evaluates gates and effect operands from one pre-effect snapshot, then applies the selected effects in the order you wrote them: event by event, group by group, first to last. Order matters where one effect changes what the next one meets. `playAnim` after a `setHealth` that heals a killed enemy plays on a living one; before it, on a dead one. `healthAfter` is the unfloored result and may be negative even though stored health floors at zero. Unset `target.state(name)` reads `0`. `playAnim(name)` requires that name in the target mesh's declared animation states. `despawn`, `setHealth`, and the NPC target's `setLifeState` accept `{ afterMs }`. Omitting it applies the effect immediately. `{ afterMs: 0 }` still enters the deferred queue.

On a living enemy, `playAnim` is a short flinch, as a reaction's `setAnimationState` is; on a staggered one it does nothing. See [Flinches](#flinches). On an enemy at health 0 or below, the clip plays and stays drawn, as a death animation should. To hold a living enemy in a pose or a knockdown, apply a marker status instead: see [Staggered activities](#staggered-activities).

`setHealth` clamps its evaluated value to `[0, maxHealth]`. A finite positive stored result re-arms HP death detection and clears pending and live kill credit from the recovered down. A value stored as zero preserves the latch and credit. An NPC with no named states refuses a write that would revive it after its death settles. Health writes leave any named life state in place. Numeric literals must be finite. If IR arithmetic produces a non-finite result, the evaluator converts it to zero before `setHealth` runs.

`impact.source.grantHealth(amount)` and `impact.source.grantResource(resource, amount)` credit the damager; `impact.source.takeResource(resource, amount)` takes from them. `impact.target.grantHealth(amount)` adds health to the entity that was hit, through the same chokepoint, so a weapon can heal allies while it damages foes: under a friendly-fire row that lets mend hits register but deal nothing, `when(impact.type(mend).and(impact.damageScale.eq(0)), [impact.target.grantHealth(impact.raw)])` heals by the hit's amount. Health is the only target grant: a `grantResource` or `grantLayer` addressed to `@impact.target` is rejected while the policy binds. A target grant follows `players().grantHealth`: it clamps to max health, a dead player without life states comes back through health, a player's or NPC's named life state stays where it is, and a settled NPC without life states refuses revival. Amount expressions still read the impact target's snapshot (`@impact.*` and `target.state(...)`), plus the damager's own per-player values: `impact.source.inLifeState(name)` and `slot.byPlayer(impact.source)`. An absent or stale source skips that one effect, and a source that cannot hold what it is given warns and skips it without aborting sibling effects.

`impact.source.inLifeState(name)` is a Boolean read that holds while the damager's pawn is in state `name`; it reads `false`, without a warning, for a damager that is not a player. `impact.source.setLifeState(name)` puts the damager's pawn into that state in the same tick, exactly as `on.player.setLifeState(name)` does: elapsed time restarts, and naming the current state does nothing. A state name absent from the mod skips that policy when it binds, with a warning naming the policy and the state; the mod's other policies still bind. The effect applies in order with its sibling effects, so one row can revive its damager and then `grantHealth` it. A kill made by a downed player is the natural use; see *Assisting a teammate* below for the full recipe.

Impact policies use `Ref<T>` for writable slots and `ComputedRef<T>` for
read-only slots. `read(ref)` lifts a numeric or boolean ref into an impact
expression; `set(ref, value)` writes an absolute value; and
`update(ref, current => current.plus(delta))` is snapshot read-modify-write,
not an atomic increment. Use `when(condition, effects)` to defer a group until
its boolean expression is true. If one fire writes the same slot more than
once, every operand reads the same starting value and the last applied write
wins. Every impact runs its policies, whatever produced it: weapon damage, AI
damage, `kinematic_mover` crush damage, status ticks and script damage.
Script damage (an `applyDamage` reaction) is evaluated on the host where it
lands, in landing order. Inside a fixed tick it is evaluated right after its
damage (trigger- and teleporter-bound reactions); outside a tick it is evaluated
at the start of the next tick, or at the end of the frame before the
end-of-frame removal pass, whichever comes first. Connected clients discard
script impacts unevaluated.

`impact.target.adjustSentimentToward(impact.source, delta)` adjusts the target
faction's live sentiment **toward** the source faction; calling the method on
`impact.source` reverses that direction. Negative deltas degrade the
relationship and positive deltas strengthen its bond. The SDK method lowers to
the impact-policy wire primitive `adjustSentiment` (not
`adjustSentimentToward`). It is a no-op when the impact has no live source, a
recipient is gone, or either recipient has no faction; it never changes the
authored baseline.

`impact.target.spawnParticles(effect)` throws a particle effect where the hit
landed. See [Throwing a particle effect](#throwing-a-particle-effect).

Source grants credit whoever dealt the damage. Script damage has no damager, so
`impact.source.grantHealth` and `impact.source.grantResource` on it reach no one.
A status tick credits its applier: an `impact.source.grantHealth` row on a burn
tick heals the applier. Weapon, AI and crush impacts credit their damager.

The type definitions for this area carry committed `@ts-expect-error` cases, so unsafe narrowing and forged effects fail a type check. Nothing here installs or downloads `tsc` — supply your own, and run `tsc --noEmit` against your scripts.

#### NPC life states

Give an NPC with `components.behavior` a `components.lifeStates` table, or
provide `defaultNpcLifeStates` in `defineMod`. An NPC's own table replaces the
mod default in full. A table has `initial` and `states`, and `initial` must
name a living state. The mod can declare up to 255 distinct names across its
player and NPC tables. Brain-bearing NPCs use the following profiles.

| Profile | Behavior |
|---|---|
| `{}` | Living. Shots stop and damage applies. AI and steering pause at zero HP. |
| `{ body: "down" }` | Quiescent at any HP. Shots, splash and crush can damage it. |
| `{ body: "corpse" }` | Quiescent at any HP. Shots pass, and splash and crush can damage it. |

A [`blocking_volume`](level_design.md#invisible-walls-blocking-volumes) that
stops NPCs holds a down body and lets a corpse fall through. Give an NPC that
gets up again a `down` state: one that rises from a corpse state inside a volume
is stuck there.

Down bodies and corpses ride movers without blocking them. A corpse profile
can use `shots: "stop"` to stop hitscan, pellets and projectiles, and
`splash: "pass"` to ignore splash. These rules also apply while a corpse waits
for a delayed `despawn`. A level's corpse budget includes ordinary dead NPCs
and excludes down bodies.

An NPC spawns in `initial` without firing an entry event. Only an impact
policy's `target.setLifeState(name, { afterMs? })` changes the state.
`target.inLifeState(name)` reads the state at the start of that impact. Setting
the current state does nothing. A target that lacks a requested state warns and
skips the write. A policy naming a state absent from the mod's tables warns and
skips binding.

The death sweep runs after damage policies settle for the tick. It counts an
NPC with states when it occupies a corpse state, including at positive HP. It
counts a stateless NPC at zero HP. A same-tick rescue can prevent a death from
settling. After a stateless death settles, health effects that would revive the
NPC warn and skip. A declared NPC that despawns at zero HP outside a corpse
state leaves `progress` uncounted and warns once per descriptor. Declare a
corpse before calling `despawn()` for an immediate gib.

The engine keeps up to eight counted corpses by default. Set a mod limit with
`corpses: { budget: 12 }` in `defineMod` or override it with worldspawn's
`corpse_budget`. Both clamp to sixteen counted corpses.
When the budget fills, the engine removes the oldest corpse outside the
players' perception. If all corpses are perceived, it removes the oldest.
`keep_corpse 1` exempts a placed enemy or every NPC created by an
`entity_spawner`. A zero budget removes each counted corpse the tick its death
settles. You can also give a corpse a fixed lifetime with `target.despawn({ afterMs: 4000 })`.

##### Recipe: revive a downed enemy or finish it off

Register this table and policy in the mod manifest. A lethal hit on an `alive`
enemy enters `down` and queues full health and a return to `alive` after three
seconds. A later hit that overkills the downed enemy enters `dead` and removes
the body, clearing its queued recovery. The two hits can be pellets from one
shotgun shell. Award XP inside the impact policy with
`update(progression.xp.byPlayer(source), (xp) => xp.plus(amount))` when the
reward belongs to the damager.

```typescript
import { defineImpactEvent, type NpcLifeStatesDescriptor } from "postretro";

export const defaultNpcLifeStates = {
  initial: "alive",
  states: { alive: {}, down: { body: "down" }, dead: { body: "corpse" } },
} satisfies NpcLifeStatesDescriptor;

export const zombieDeath = defineImpactEvent("zombie-death", { tag: "zombie" }, ({ target }) => [
  {
    when: target.inLifeState("alive").and(target.healthBefore.gt(0)).and(target.healthAfter.le(0)),
    do: [
      target.setLifeState("down"),
      target.setHealth(target.maxHealth, { afterMs: 3000 }),
      target.setLifeState("alive", { afterMs: 3000 }),
    ],
  },
  {
    when: target.inLifeState("down").and(target.healthAfter.le(-3)),
    do: [target.setLifeState("dead"), target.despawn()],
  },
]);

// In defineMod: defaultNpcLifeStates, events: [zombieDeath]
```

For a corpse that stays, enter `dead` on the killing hit and omit the removal
effect. You can request a death clip in the same row if the mesh declares it.

##### Recipe: count corpse entries

The host fires `entersLifeState(name)` once per matching NPC entry in tick order.
Put `npcs({ tag }).on(...)` subscriptions in the mod manifest or in
`setupLevel` under `npcEvents`. Omit the tag to receive entries from every NPC.
The tag is captured when the NPC enters the state, so a gib still fires its
entry reaction. The event carries no killer. This count includes later spawns
and counts repeated entries after revives. Use `progress` for a one-time count
of map-placed NPC deaths that settle.

```typescript
import { defineReaction, defineStore, entersLifeState, npcs, read, updateState } from "postretro";

const waves = defineStore("waves", { kills: { type: "number", default: 0, network: "shared" } });
const countKill = defineReaction("waves.countKill", updateState(waves.kills, read(waves.kills).plus(1)));
const waveDeaths = npcs({ tag: "wave" }).on(entersLifeState("dead"), [countKill]);

// In defineMod: stores: [waves], reactions: [countKill], npcEvents: [waveDeaths]
```

Mint the shared `waves.kills` identity with `postretro mint-identity <mod>`.
In Luau the matching subscription is
`Postretro.npcs({ tag = "wave" }):on(Postretro.entersLifeState("dead"), { countKill })`.
Write `target:setLifeState("alive", { afterMs = 3000 })` and
`target:inLifeState("down")` in a Luau impact policy.

#### Gibbing a crushed corpse

A `kinematic_mover` crush hit can reach a living enemy or a corpse. Give the
crusher its own damage type. On a lethal crush, enter your declared corpse
state and despawn the target.

```typescript
export const crush = defineDamageType({ health: 1 });

export const gibCrushed = defineImpactEvent({ tag: "enemy" }, (impact) => [
  {
    when: impact.type(crush).and(impact.target.healthAfter.le(0)),
    do: [impact.target.setLifeState("dead"), impact.target.despawn()],
  },
]);

// In the manifest: damageTypes: [crush], events: [gibCrushed]
```

On the mover, set `crush_damage_type` to `crush`, the binding's name. Every
crush hit on a corpse can run the policy. [Mover crush settings](level_design.md#gibbing-a-crushed-corpse)

### `armTrigger` and `disarmTrigger`

```typescript
const pads = getMapEntities("trigger", { tag: "security_pad" });
const unlockPads = defineReaction("unlockPads", pads.map((t) => t.arm()));
const lockPads = defineReaction("lockPads", pads.map((t) => t.disarm()));
const lockBehind = defineReaction((on: TriggerEventParams) => on.trigger.disarm());
```

A trigger member's `arm()` / `disarm()` target that volume; `on.trigger.arm()` /
`on.trigger.disarm()` target the volume whose edge fired. Matching entities
without trigger state are skipped.

`armTrigger` fully re-arms its target: it enables firing, clears a `once`
latch, and cancels any running re-arm timer so the next valid enter can fire
immediately. `disarmTrigger` blocks future enter activations but does not cancel
an exit already paired with an earlier enter.

---

## System reactions

System reactions are the HUD-dynamics half of the reaction surface.
Unlike the tag-targeted primitives above, they carry **no `tag`**: they touch no
entities. Instead each enqueues a typed engine command — audio, force feedback, a
screen flash, or a UI-stack push/pop. The SDK exposes them as pure body builders
that pair with `defineReaction`; the builder returns a system reaction step
and has no FFI side effect (the boundary is the `return`). Each is a whole body
on its own, or a step in an array body or `sequence`, unspread, before or after
a `wait` (see [Reaction bodies](#reaction-bodies)). Optional arguments are
omitted from the emitted `args` entirely when not supplied — they are never sent as
`undefined`/`nil`.

| Helper | Emitted body | Notes |
|--------|--------------|-------|
| `playSound(sound, { bus?, at?, audience? }?)` | `{ primitive: "playSound", args: { sound, bus?, at?, audience? } }` | Plays `sound` on the optional mixer `bus` (SFX when omitted). In a reaction fired by a weapon, reload, impact, enemy, movement or mover event, `at: on.emitter` positions the sound where that event happened, on the SFX bus: `defineReaction("door.open", (on: EmitterParams) => playSound("sfx/door_open", { at: on.emitter }))`. A source that publishes no emitter (level load, crossings, triggers, deaths, follow-ups) skips such a reaction with a warning. A teleport publishes none either, but there `at` skips only the positioned sound, with a warning logged once; the rest of the reaction runs. `at` with a non-SFX bus is rejected when the level installs. |
| `spawnParticles(effect, { at, audience? })` | `{ primitive: "spawnParticles", args: { effect, at, audience? } }` | Throws a particle effect once where the event happened; `at: on.emitter` is required. Import it from the root `postretro` module. See [Throwing a particle effect](#throwing-a-particle-effect). |
| `rumble(strong, durationMs, weak?, { audience? }?)` | `{ primitive: "rumble", args: { strong, weak?, durationMs, audience? } }` | Drives gilrs gamepad force feedback. `strong`/optional `weak` are 0–1 motor intensities; `durationMs` is the rumble length. Warn-once no-op when force feedback is unsupported. |
| `flashScreen(color, durationMs, { audience? }?)` | `{ primitive: "flashScreen", args: { color, durationMs, audience? } }` | Writes the engine-owned `screen.flash` RGBA slot, which decays back to transparent. `color` is `[r, g, b, a]` (0–1); `durationMs` is the decay time. |
| `vignette(strength, durationMs, color?, { audience? }?)` | `{ primitive: "vignette", args: { color?, strength, durationMs, audience? } }` | Writes the engine-owned `screen.vignette` slot, which rises to peak then decays back to rest. `strength` is the peak edge-darken amount; `durationMs` is the total rise-plus-decay time. Optional `color` is an `[r, g, b]` linear-RGB tint (omitted → black, a pure strength-only edge-darken). |
| `screenShake(amplitude, durationMs, frequency?, { audience? }?)` | `{ primitive: "screenShake", args: { amplitude, durationMs, frequency?, audience? } }` | Writes the engine-owned `screen.shake` offset slot, a decaying oscillation that fades to rest. `amplitude` is the peak displacement in logical-reference px; `durationMs` is the total decay time. Optional `frequency` is the oscillation rate in Hz (omitted → the engine applies its default frequency). |
| `showDialog(tree, onCommit?, { audience? }?)` | `{ primitive: "showDialog", args: { tree, onCommit?, audience? } }` | Opens the dialog UI `tree` for its audience; optional `onCommit` names a reaction fired on commit, on the machine the dialog opened on, or is a transaction or player request to ask for. See [Opening a menu for a player](#opening-a-menu-for-a-player). |
| `openTextEntry(onCommit?, target?)` | `{ primitive: "showDialog", args: { tree: "keyboard", onCommit?, commitTarget? } }` | Opens the engine-shipped on-screen keyboard (a capturing modal editing `ui.textEntry`). A `showDialog` wrapper targeting the `keyboard` tree. `target` is the String slot the entry is for. See the text-entry walkthrough below. |
| `openMenu(tree, { audience? }?)` | `{ primitive: "openMenu", args: { tree, audience? } }` | `showDialog` without the `onCommit` hook. |
| `closeDialog()` | `{ primitive: "closeDialog", args: {} }` | Pops the top UI tree off the modal stack. |
| `loadLevel(id)` | `{ primitive: "loadLevel", args: { map: id } }` | Queues a catalog map load by id. |
| `restartLevel()` | `{ primitive: "restartLevel", args: {} }` | Requeues the currently-active level source. No-ops when no level is active. |
| `returnToFrontend()` | `{ primitive: "returnToFrontend", args: {} }` | Queues a return to the frontend menu, including its optional background level. Navigation outside a session: a host and a connected client refuse it (see [Session membership](#session-membership)). |
| `continueRun(i)` | `{ primitive: "continueRun", args: { index } }` | Continues run slot `i` from its last level start or checkpoint, selecting its character. Frontend only. See [Characters, runs and checkpoints](#characters-runs-and-checkpoints). |
| `newRun(i, level)` | `{ primitive: "newRun", args: { index, map: level } }` | Starts a new run in slot `i` at catalog map `level` with the selected character as it stands. Frontend only. |
| `deleteRun(i)` | `{ primitive: "deleteRun", args: { index } }` | Deletes run slot `i`. Frontend only, not while hosting. |
| `selectCharacter(i)` | `{ primitive: "selectCharacter", args: { index } }` | Selects character slot `i` and reloads its progress. Frontend only, not while hosting. |
| `createCharacter(i)` | `{ primitive: "createCharacter", args: { index } }` | Creates a character in empty slot `i`, named from `ui.textEntry` when the step fires, and selects it. Frontend only, not while hosting. |
| `deleteCharacter(i)` | `{ primitive: "deleteCharacter", args: { index } }` | Deletes character slot `i`. Frontend only, not while hosting. |
| `saveRun()` | `{ primitive: "saveRun", args: {} }` | Saves the active run, then the character and the world file, without moving where Continue arrives. Outside an active run it saves the character and the world file only. Run by the host or a single player in a played level. Anywhere else it does nothing and warns once. |
| `checkpoint(name)` | `{ primitive: "checkpoint", args: { name } }` | Saves the active run at checkpoint `name`, then the character and the world file. Outside an active run it saves the character and the world file only. Run by the host or a single player; does nothing on a connected client or in the frontend backdrop. |
| `leaveSession()` | `{ primitive: "leaveSession", args: {} }` | Leaves the co-op session on a connected client, which lands at the frontend as single-player. Membership only. See [Session membership](#session-membership). |
| `endSession()` | `{ primitive: "endSession", args: {} }` | Ends the co-op session on a host, which stays in its level as single-player. Membership only. See [Session membership](#session-membership). |
| `setSentiment(from, to, value)` | `{ primitive: "setSentiment", args: { from, to, value } }` | Sets the live directional `from` → `to` relationship. Negative values degrade it; positive values bond it. Import it from `postretro/combat` (`require("postretro/combat")` in Luau). |
| `setGhostAudio({ volume?, highPassHz?, lowPassHz?, drive?, periodMs? })` | `{ primitive: "setGhostAudio", args: { volume?, highPassHz?, lowPassHz?, drive?, periodMs? } }` | Changes the mod-wide Ghost bus mix. Import it from `postretro/audio` (`require("postretro/audio")` in Luau), not from the root module. Names no target: a whole body or a step. Each named field ramps on its own over `periodMs` (default 0); at least one of `volume`, `highPassHz`, `lowPassHz` or `drive` is required. See [ghost-links.md](ghost-links.md). |
| `adjustSentiment(from, to, delta)` | `{ primitive: "adjustSentiment", args: { from, to, delta } }` | Adds `delta` to the live directional `from` → `to` relationship, starting from the authored baseline when unchanged. Negative deltas degrade it; positive deltas bond it. Import it from `postretro/combat`. |
| `setFriendlyFire(from, to, { damage, knockback?, dispatch?, shots? })` | `{ primitive: "setFriendlyFire", args: { from, to, damage, knockback?, dispatch?, shots? } }` | Replaces the live friendly-fire row from `from` toward `to`; see [Friendly fire](#friendly-fire). Import it from `postretro/combat`. |
| `updateState(ref, value)` | `{ primitive: "setState", args: { slot: ref.slot, value } }` | Writes a global slot at the game-logic stage. Import it from the root `postretro` module (`require("postretro")` or the bare global in Luau), not from `postretro/ui`. Per-owner slots reject this legacy path. Literals use the normal readonly-gated coercion and range path. A `RuntimeValue` can read known projectable Number/Boolean slots, including readonly slots; its Number/Boolean output target must be writable. Unknown/nonprojectable inputs, readonly targets, and type-mismatched IR reject before firing. |
| `appendText(ref, text)` | `{ primitive: "appendText", args: { slot: ref.slot, text } }` | Appends `text` to the current string value of a writable String state reference. |
| `backspaceText(ref)` | `{ primitive: "backspaceText", args: { slot: ref.slot } }` | Removes the last character (one Unicode scalar value — never splits a UTF-8 sequence, but does not segment grapheme clusters). Empty is a silent no-op. |
| `clearText(ref)` | `{ primitive: "clearText", args: { slot: ref.slot } }` | Empties a writable String state reference. |

### Presentation audience

The six presentation builders (`playSound`, `spawnParticles`, `rumble`,
`flashScreen`, `vignette`, `screenShake`), `openMenu` and `showDialog` accept an
optional `audience`. Omit it for the source's default:

| Source that fires the reaction | Default sound and particle audience | Default flash, vignette, shake, rumble and menu audience |
|---|---|---|
| Trigger enter or exit | Everyone | The players who activated that edge |
| Teleport | Everyone | The player who teleported |
| Item taken from a point | Everyone | The player who took it |
| Per-player event | That player | That player |
| Host-only AI cues, death, movers, kill progress, and follow-ups of those host-only sources | Everyone | Host only |
| Each-machine level load, crossing, UI press, movement, weapon or AI activate/observer presentation, and follow-ups of those sources | This machine | This machine |

Particles need an event that has an emitter, as a hit does. A trigger, a teleport
and a per-player event have none, so `spawnParticles` in their reactions throws
nothing, and its `audience` is `"everyone"` or left out.

`audience: "everyone"` reaches every participating player. In a trigger callback,
`audience: on.activators` selects that edge's activators;
`audience: on.trigger` selects the players inside that trigger at the fire.
In a teleport callback, `audience: on.activators` selects the player who
teleported.
In a player-event callback, `audience: on.player` selects its player. These are
source tokens, not entity positions. An absent or disconnected player adds no
recipient. Every recipient plays the command once, including the host when
selected. In single player, legal presentation plays locally even when no seat is
selected. A token whose source does not publish it is skipped.

```typescript
import { defineReaction, type TriggerEventParams } from "postretro";
import { playSound, flashScreen, screenShake } from "postretro/ui";

const alarm = defineReaction("plate.alarm", playSound("sfx/test_tone"));
const flash = defineReaction("plate.flash", flashScreen([0.2, 0.7, 1, 0.35], 250));
const shake = defineReaction("plate.shake", (on: TriggerEventParams) =>
  screenShake(6, 350, 18, { audience: on.trigger }));
const click = defineReaction("plate.click", (on: TriggerEventParams) =>
  playSound("fixtures/land", { audience: on.activators }));
// Return plate.on("enter", [alarm, flash, shake, click]) in triggerEvents.
```

A named `fire` or `onComplete` follow-up has no activator/player/occupant token.
Register its own default-audience or `"everyone"` reaction instead of forwarding
a source-token reaction. A step after a `wait` presents to the audience the same
step reaches before it, but cannot name a source token; see
[Steps after a `wait`](#steps-after-a-wait).
The TypeScript surface and level install checks reject unsupported token sources.
`"everyone"` works from any source; each-machine sources still present locally,
so they do not multiply a cue across the network.

### Opening a menu for a player

A shop counter opens its menu for whoever used it, on their own screen:

```typescript
import { defineReaction, type TriggerEventParams } from "postretro";
import { openMenu, showDialog } from "postretro/ui";

// Bound to the counter's "enter": opens for the player who used it.
const openShop = defineReaction("counter.shop", openMenu("shop"));
// Opens for everyone standing in the trigger.
const askAll = defineReaction("counter.ask", (on: TriggerEventParams) =>
  showDialog("readyCheck", "ready.yes", { audience: on.trigger }));
```

```lua
local Postretro = require("postretro")
local Ui = require("postretro/ui")

local openShop = Postretro.defineReaction("counter.shop", Ui.openMenu("shop"))
local askAll = Postretro.defineReaction("counter.ask", function(on)
  return Ui.showDialog("readyCheck", "ready.yes", { audience = on.trigger })
end)
```

- A button opens a menu on its own machine. So does a level load or a crossing,
  on every machine that runs it.
- In co-op the menu always arrives, later if the connection is poor. A player who
  left, or whose level changed on the way, gets nothing. The tree must be in the
  mod or level of every machine.
- An event does not open a menu that is already up, so using the counter twice
  opens one.
- A level seam closes the menus that events opened, with anything opened on top
  of them. A menu the player opened, such as the pause menu, stays up. `loadLevel`
  and `restartLevel` close every menu as the level ends. A menu opened by the next
  level's `levelLoad`, or a seam's `arrive`, stays.
- A menu opened through a named `fire` has no player to open for. Give it
  `audience: "everyone"`, or open it in the reaction the event itself fires.
- `openTextEntry` opens the keyboard on the machine running the reaction only.

### Throwing a particle effect

An impact policy and a reaction can each throw an effect once. Pass a handle from
`defineParticles`, or one of `defaultParticles`; a name alone is refused.

| Where | Call | Lands | Who sees it |
|---|---|---|---|
| Impact policy | `impact.target.spawnParticles(effect)` | Where the hit landed. A hit with no point, such as script damage, lands at the target's body centre. | Every player |
| Reaction | `spawnParticles(effect, { at: on.emitter, audience? })` | Where the reaction's event happened. A shot's `impact` event throws at each contact. | Whoever a `playSound` there would reach |

```typescript
import {
  defaultParticles, defineImpactEvent, defineReaction, spawnParticles,
  type EmitterParams,
} from "postretro";

export const wreck = defineImpactEvent({ tag: "robot" }, ({ target }) => [
  { when: target.healthAfter.le(0), do: [target.spawnParticles(defaultParticles.sparks), target.despawn()] },
]);

const doorDust = defineReaction("door.open", (on: EmitterParams) =>
  spawnParticles(defaultParticles.dust, { at: on.emitter }));
```

```lua
local Postretro = require("postretro")
local effects = Postretro.defaultParticles

local wreck = Postretro.defineImpactEvent("wreck", { tag = "robot" }, function(impact)
  local target = impact.target
  return {
    Postretro.when(target.healthAfter:le(0), { target:spawnParticles(effects.sparks), target:despawn() }),
  }
end)

local doorDust = Postretro.defineReaction("door.open", function(on)
  return Postretro.spawnParticles(effects.dust, { at = on.emitter })
end)
```

- **`despawn` may come first.** The throw lands at the same place either way.
- **`direction` in a layer** follows the hit: its surface normal, and the shot's
  direction where one is known. With neither, the throw goes up.
- **A reaction needs `at`.** One without it is dropped with an error in the
  log when the level installs. A source that publishes no emitter, such as a trigger or a
  `fire`, skips the throw with a warning, as it skips a positioned sound.
- **List your own effects** in `defineMod({ particles: [...] })`. An effect
  your mod does not list draws nothing and warns once.
- **In co-op** a throw sent to another machine can be lost, as a sound can. It
  never shows twice. Each machine draws its own burst, so the pieces differ.

### Co-op

Damage numbers authored with impact-policy `present` appear on every participating
player's machine, including hits between enemies. They are transient: a late joiner
does not replay earlier hits. Damaged-enemy health and shield bars share one
host-selected set across participating players, using your authored maximum
visible count and linger. A joining player sees only still-live bars with their
remaining lifetime. Each machine anchors them to its local view; clients display
the host's facts without simulating enemy health. XP and rewards still belong to
the player your policy credits.

World descriptor entities carrying a mesh, health, a touchable component, or enemy behavior
reach connected clients automatically. Light-only and emitter-only descriptors
stay local until a host-only reaction changes their presentation. Every light,
fog or emitter change from a host-only source reaches clients; any change to the
light or emitter of an already-networked world entity does too. Emissive volumes
replicate as fog volumes do: a host-only brightness, colour or animation write
reaches clients, and a brightness write clears a running animation on every
machine, a joiner's own `levelLoad` animation included. A late joiner
gets the current state. Finite animations resume at their current age and settle
when finished; looping animations keep their phase. For co-op replication, keep
each animation channel to 64 samples or fewer. A write that cannot be encoded
warns and leaves clients on the last valid replicated override; local primitive
validation and behavior are unchanged. Sounds, flashes, shakes, vignettes and
rumble are momentary cues and are not replayed to a late joiner.

Prefer a member verb where one exists, and use raw descriptors for scalar fog
and emitter writes:

```typescript
const fade = defineReaction("mist.fade", {
  sequence: fog.fade({ from: 0.6, to: 0.1, periodMs: 5000 }),
});
const density = defineReaction("mist.density", {
  primitive: "setFogDensity", tag: "mist", args: { density: 0.6 },
});
const stop = defineReaction("smoke.stop", {
  primitive: "setEmitterRate", tag: "smoke", args: { scale: 0 },
});
```

A descriptor light may not exist while `setupLevel` is building reactions.
Use a raw tag-targeted `setLightAnimation` reaction to resolve those placements
when it fires, including the light of a mesh prop:

```typescript
const pulseProp = defineReaction("prop.pulse", {
  primitive: "setLightAnimation", tag: "lit-prop",
  args: { periodMs: 2000, brightness: [0.2, 1, 0.2] },
});
```

`closeDialog` and cell/text edits operate on the machine running them. They have
no `audience` option and are not forwarded. A hosted session warns at install when a trigger can reach one,
naming the reaction and binding; it still runs on the host. Use the presentation
builders above for shared gameplay feedback. Client accessibility settings still apply to
forwarded flashes and shakes.

The three UI-stack helpers (`showDialog` / `openMenu` / `closeDialog`) route to
the modal stack: `showDialog` and `openMenu` open a tree the same way (only
`showDialog` carries the optional `onCommit`), and `closeDialog` closes the top one. An unknown tree name warns and no-ops. A pop on an empty stack warns and
no-ops.

`setSentiment`, `adjustSentiment` and `setFriendlyFire` take declared faction
names, or `playerFaction` and `defaultEnemyFaction`, and queue their write for
the frame-end system-reaction drain, so AI and hits observe it on the next
fixed tick. Pairs are directional. For sentiment, `from` is the faction whose
opinion changes and `to` the faction it changes toward; for friendly fire,
`from` is the attacker's faction and `to` the victim's. Unknown names and non-finite values
warn and no-op. The host owns this shared state; a connected client evaluates
the reaction locally but makes no overlay write and sends no client-to-host
reaction uplink.

A button's `onPress` takes a reaction, a transaction or a player request. The last
two are [asked of the host](#asking-the-host). Strings have two paths. Ordinary
strings are named reactions.
Reserved `ui.*` strings are engine actions intercepted before named-reaction
dispatch. Use `CLOSE_DIALOG_ACTION` for the reserved `"ui.closeDialog"` value,
`EXIT_TO_DESKTOP_ACTION` for `"ui.exitToDesktop"`, `QUIT_TO_MENU_ACTION` for
`"ui.quitToMenu"`, `OPEN_ACCESSIBILITY_ACTION` for `"ui.openAccessibility"`, or
`accessibilityAction(field, op)` for an accessibility field action (see
[The accessibility panel](#the-accessibility-panel-and-accessibility-slots))
instead of spelling them by hand.

#### What a button may run

A button runs on the machine of the player who pressed it, so it cannot change
the game for everyone. The same goes for a dialog's `onCommit`, whatever opened
the dialog. From either, a reaction may:

- play sounds and effects, and change lights, fog, emitters and emissive surfaces
- open and close menus, and edit text
- write a slot with no `network`
- start or leave a level or session, and save or load
- ask the host for a transaction or a player request with `fire(handle)`

It may not grant, damage, move a door, change factions or friendly fire, move a
sky control, set the Ghost bus, or write a per-player slot. The engine follows
every `fire`, every `onComplete` and the steps after a `wait`, and looks when your
mod loads. A debug engine refuses to start with one error that names each button
and each step, and a hot reload with such a button is refused while the last good
version runs on. A release engine logs the error and the button does nothing.

A level script's button is checked as its level loads. One that breaks the rule
logs an error and does nothing when pressed, but the same reaction still runs
from a trigger. Your mod's own buttons are checked again at each level load,
since a level's reactions can share a name with yours.

**Shared slots.** A slot with `network: "shared"` belongs to the host. A button,
slider or text field can set one at the frontend, where it works as a game option.
In a level, or on a machine that has joined a host, the write is refused with an
error naming the widget and the slot, and the slot keeps its value.

### Asking the host

To change the game, a button asks for it. Give `onPress` a transaction, which the
host sells to the player who pressed, or a player request, which your own player
event answers:

```typescript
import { defineMod, definePlayerRequest, defineReaction, defineStore, players, read, requested } from "postretro";
import type { PlayerEventParams } from "postretro";
import { Button, Tree } from "postretro/ui";

const gear = defineStore("gear", {
  lamp: { type: "number", default: 0, range: [0, 1], perOwner: true, network: "ownerPrivate" },
});
export const useLamp = definePlayerRequest();

const lampOn = defineReaction((on: PlayerEventParams) => on.player.addSlot(gear.lamp, 1));
const lampOff = defineReaction((on: PlayerEventParams) => on.player.addSlot(gear.lamp, -1));

export default defineMod({
  name: "My Mod", id: "my-mod", version: "1.0.0",
  stores: [gear],
  playerRequests: [useLamp],
  reactions: [lampOn, lampOff],
  playerEvents: [
    players().on(requested(useLamp, { when: read(gear.lamp).lt(1) }), [lampOn]),
    players().on(requested(useLamp, { when: read(gear.lamp).ge(1) }), [lampOff]),
  ],
  uiTrees: [{
    name: "gear",
    tree: Tree(
      { anchor: "center", offset: [0, 0], captureMode: "capture", initialFocus: "lamp" },
      Button({ id: "lamp", label: "Lamp", onPress: useLamp }),
    ),
  }],
});
```

```lua
local useLamp = Postretro.definePlayerRequest("useLamp")
local lampOn = Postretro.defineReaction(function(on) return on.player:addSlot(gear.lamp, 1) end)
local heard = Postretro.players():on(
  Postretro.requested(useLamp, { when = Postretro.read(gear.lamp):lt(1) }), { lampOn })
local button = Ui.Button({ id = "lamp", label = "Lamp", onPress = useLamp })
```

- **Register it.** List requests in `defineMod({ playerRequests })`, at most 256.
  A button or event that names one you left out stops the load.
- **A dialog asks too.** `showDialog(tree, request)` and `openTextEntry(request)`
  ask when the player commits.
- **Do something beside asking** by giving the button a reaction with
  `fire(useLamp)` in it. That `fire` works only in what a button or text entry
  runs. From a trigger, a player event, a crossing or `levelLoad` it is refused when
  your mod loads, and a level script's logs an error and does nothing.
- **`when` decides who is answered.** It reads the player who asked, like a
  player event's condition. All of a request's conditions are read before any of
  its reactions runs, so the two above switch the lamp once per press.
- **Dead and downed players can ask,** so a death screen can offer a respawn. Its
  button also closes the screen, since a respawn leaves open menus alone: give it
  a reaction running `[fire(respawnMe), closeDialog()]`. Add a `when` where the
  dead or downed may not ask.
- **In co-op** a guest's press reaches the host and is never lost, though it takes
  effect after a round trip. A guest can ask only for what some button or dialog
  of yours names. Nothing is asked in a level behind the frontend menu.

### Game-flow reactions

`loadLevel(id)`, `restartLevel()`, and `returnToFrontend()` are engine-owned
system reactions. They are still authored as named reactions, so a frontend menu
button starts a catalog map by firing a named reaction:

```typescript
import { defineReaction } from "postretro";
import { loadLevel } from "postretro/ui";

defineReaction("startE1M1", loadLevel("e1m1"));
```

In co-op, only the host changes level; connected players follow it to any map
in the mod's map catalog. A host's `restartLevel()` on a catalog map reloads it
on every connected machine, so `levelLoad` reactions run again everywhere and no
`wait` from the previous attempt carries over. A level loaded by file path
outside the catalog is not followed.

In single-player, `returnToFrontend()` and the reserved `QUIT_TO_MENU_ACTION`
button action land on the same engine routine. In co-op they differ: the button
action quits to the menu in every role, while `returnToFrontend()` is
navigation outside a session (see [Session membership](#session-membership)).
Use the reserved button action for a quit button that should work in any role
without depending on a registered reaction; use `returnToFrontend()` when an
authored event should route through the reaction system.

### Characters, runs and checkpoints

A player picks a **character** and a **run** at the frontend. The character
holds the player's per-owner `persist: true` slots, their display name and
everything they carry: health, weapons, magazines, ammo and defense layers. Gear
always belongs to the character, so it goes with them into any run and to any
co-op host. A run holds the level and checkpoint it last reached, the
`persist: "run"` global slots, faction sentiment, live friendly-fire rows, and the
items taken and weapons dropped in each level.
A run ended at the frontend keeps its live sentiment and friendly-fire rows
until the next new run, Continue, or the end of the session. The mod's world file holds
`persist: true` global slots, which no run resets.

Declare how many slots of each the menu offers with a `saves` block:

```typescript
export default defineMod({
  saves: { characterSlots: 4, runSlots: 3 },
  // stores, reactions, maps, frontend, uiTrees ...
});
```

```lua
return defineMod({
  saves = { characterSlots = 4, runSlots = 3 },
})
```

| Field | Default | Meaning |
|---|---|---|
| `characterSlots` | none | How many characters the menu offers. |
| `runSlots` | none | How many runs the menu offers. |
| `onQuit` | `"keep"` | What quitting does to the run in play. See [Quitting](#quitting). |

The engine caps each count at 16 and warns when it clamps one. A mod that gives one
count offers a single slot of the other kind. A mod that gives neither, with or
without a `saves` block, gets one character and one run, created and selected
automatically, and its run lasts the whole time the game runs. An `onQuit` that is
neither of its two values fails load, and so does any other key. A hot reload
applies a changed `onQuit`; changed counts need a restart.

**When saves happen.** The run and the character save together at every level start,
every `checkpoint` and every `saveRun`, and when the player quits, unless the mod
says otherwise ([Quitting](#quitting)). The character also saves at a leave. It
holds exactly what the player carries at that moment. A run is active from `continueRun` or `newRun` until the frontend is entered
again by any path. `loadLevel` starts no run, so its level starts save the
character and world but no run. A crash loses only the play since the last of
them. A
character never saves downed or dead: they continue in their initial life state,
and at full health if they had none.

**The menu rows.** `getGameState().saves` holds what the menu shows:

- `characters`: one row per declared character slot, each `{ present, occupied,
  readable, name }`.
- `runs`: one row per declared run slot, each `{ present, occupied, readable,
  levelName, characterName, savedAt }`. `savedAt` reads like `2026-11-18 21:04
  UTC`.
- `character` and `run`: the selected slot index, or `-1` for none. Both are
  0-based in both languages, so Luau compares them with `i - 1` (rows from
  `UI.forEach` count from 1).

Rows past the declared count are not `present`. `readable` is false for an
empty row as well as for a file this build cannot read. A slot whose file this
build cannot read stays `occupied` but not `readable` until it is deleted; only
a delete touches it.

**The verbs.** Import them from `postretro/ui` (`require("postretro/ui")` in
Luau, as `UI.continueRun` and so on). Each takes the row index as that
language's `forEach` gives it: from 0 in TypeScript, from 1 in Luau.

- `selectCharacter(i)` selects a character. The store reloads: every mod slot
  returns to its default, then the world file and the character apply.
- `createCharacter(i)` creates a character in an empty slot, naming it from
  `ui.textEntry` as it stands when the step fires, and selects it. Open the
  text entry with no target field and fire it from the entry's commit. Empty
  `ui.textEntry` with `clearText` in the reaction that opens the entry, since a
  cancelled entry leaves its text there; emptying it after `createCharacter`
  is not needed. An occupied slot is refused.
- `deleteCharacter(i)` and `deleteRun(i)` delete a slot, readable or not.
  Deleting the selection sets it to `-1`.
- `continueRun(i)` selects the run's character, reloads the store with the run
  and loads its level, arriving at its checkpoint if it reached one. A run
  whose character was deleted, or whose level the mod no longer has, is refused;
  you can still delete it.
- `newRun(i, level)` starts a run at catalog map `level` with the selected
  character as it stands, so a new run with an existing character keeps its
  gear and progress (New Game Plus). It resets the run's slots and faction
  sentiment and keeps world slots. It writes into an empty slot or the selected
  character's own run only. A mod that wants a fresh start offers New game after
  `createCharacter`.

Select, create, Continue and `newRun` save the live world file before they
reload, so a `persist: true` global written at the frontend (a difficulty
toggle before New game, say) survives. Run-scoped and per-owner values written
at the frontend still reset. The slot numbers in the engine's refusal warnings
for these verbs count from 0 in both languages.

Save verbs run only at the frontend. Inside a played level and on a connected
client each is refused with a warning, changing nothing. Once `continueRun` or
`newRun` queues its level, later verbs in the same reaction are refused. While
hosting at the frontend, `continueRun` on the host's own character's run and
`newRun` are allowed, and connected players follow into the level; the other
verbs are refused. With a `saves` block, `hostSession()`, `joinSession()` and
`newRun` need a selected character.

**Checkpoints.** `checkpoint(name)` in a level script saves the run at that
checkpoint and saves the character. Spawns whose `checkpoint` key matches the
name become where players respawn and late joiners arrive, and where Continue
arrives later (see the level design reference's checkpoint spawns). The next
level start clears it. A checkpoint outside an active run saves the character and the world file,
never a run. A level seam crossing is a checkpoint too, at the destination seam,
holding where the host crossed (see [level-seams.md](level-seams.md#seam-checkpoints)).

**Saving at any moment.** `saveRun()` saves what `checkpoint(name)` does and leaves
the checkpoint alone: Continue still arrives where the run last started a level or
reached a checkpoint, with everything as it was when `saveRun` ran. Use it for a
save station, a save button in a pause menu, or after something the player must not
lose.

```typescript
import { defineStore, defineReaction } from "postretro";
import { continueRun, newRun, deleteRun, checkpoint } from "postretro/ui";

const run = defineStore("run", {
  generatorOn: { type: "boolean", default: false, persist: "run" },
});
const reachBridge = defineReaction("level.bridge", checkpoint("bridge"));
```

#### Quitting

Quitting is a return to the menu, joining another game, or a clean exit. What it does
to the run in play is the mod's choice:

```typescript
export default defineMod({
  saves: { characterSlots: 4, runSlots: 3, onQuit: "revert" },
});
```

```lua
return defineMod({
  saves = { characterSlots = 4, runSlots = 3, onQuit = "revert" },
})
```

- **`"keep"`**, the default, saves the run and the character as they stand. Continue
  arrives at the last level start or checkpoint, but with the cash, gear, slots, taken
  items and dropped weapons of the moment the player quit.
- **`"revert"`** saves neither. Continue finds both as the last save left them, and
  the menu shows nothing of what was lost. Call `saveRun()` or `checkpoint(name)`
  wherever progress should stick.

Under either rule a crash goes back to the last save, and the world file is saved, so
a `persist: true` global slot keeps its change. The run is written first. If it cannot
be written, the character is not written either, so what a player paid and what they
got for it stay together. A player who quits while the run could not be written finds
both as the last save left them.

Two things can still come apart. Under `"revert"`, a pickup or a purchase that also
writes a `persist: true` global slot keeps that write and loses the rest. Under either
rule, a guest's character is on their own machine and saves there, so a guest may keep
what the host's run has forgotten.

#### What a save remembers of items

Continue loads the level fresh, with its doors shut and its enemies back. The run adds
what the engine remembers of the items:

- **A taken item stays gone** when it lists something a save holds in its `gives`
  (health, a resource, a defense layer, a weapon, or a slot with `persist`), when it is
  a weapon itself, or when it had a price. Otherwise Continue would hand it out twice.
- **Any other item is back.** A key whose reaction opens a door is there again, and so
  is the shut door.
- **A dropped weapon** lies where it was, by its rule
  (see [Dropped weapons](#dropped-weapons)).

`restartLevel`, and leaving a level and coming back, start it over: every item is at its
point again. A point with `keep_taken` is the exception. Its item stays gone for the
whole run, whatever it gives, until something fires the point, its `respawn_ms` passes
or a new run begins. `respawn_ms` starts over when the level loads.

A `per_player` point remembers which characters took from it. The engine knows a point
by its item and its place in the map, so moving one in a later version of your map
fills it in players' saves.

**Keep a pickup's steps before any `wait`.** A quit saves the take and every step that
ran so far, and loses the steps still waiting. The level load warns about a reaction that
a pickup or a sale runs and that, after a `wait`, writes a slot with `persist` or changes
what a player carries:

```typescript
// Warns: quit in the two seconds, and the key is gone with the door still locked.
defineReaction("takeKey", [wait(2000), updateState(run.hasKey, true)]);
// Does not: the slot is written with the take, and only the message waits.
defineReaction("takeKey", [updateState(run.hasKey, true), wait(2000), showDialog(opened)]);
```

**Co-op.** A joining player brings their character's gear. The host keeps each
weapon, resource and defense layer only if this mod registers it, clamps
resources, magazines and health to their maximums, drops the rest with a warning, and never
saves a guest's gear or progress. It sends each player their gear back at every
level start, checkpoint and `saveRun` and when they leave or the host ends the session,
and the player's own machine saves it.

### Session membership

`leaveSession()` and `endSession()` change who is in a co-op session. They never
navigate on their own, and navigation never changes membership: the frontend
menu is outside every session. Each takes no arguments and imports from
`postretro/ui` (`require("postretro/ui")` in Luau).

```typescript
import { defineReaction } from "postretro";
import { endSession, leaveSession, returnToFrontend } from "postretro/ui";

// A client's "Leave game" button.
export const leave = defineReaction("pause.leaveSession", leaveSession());
// A run's end on a map-end crossing: every role runs the same steps.
export const runEnd = defineReaction("run.end", [endSession(), returnToFrontend()]);
```

```lua
local Postretro = require("postretro")
local UI = require("postretro/ui")

local leave = Postretro.defineReaction("pause.leaveSession", UI.leaveSession())
local runEnd = Postretro.defineReaction("run.end", { UI.endSession(), UI.returnToFrontend() })
```

What each step does depends only on the role of the machine that runs it:

| Role | `leaveSession()` | `endSession()` | `returnToFrontend()` | `QUIT_TO_MENU_ACTION` |
|---|---|---|---|---|
| Single-player | nothing | nothing | returns to the frontend | returns to the frontend |
| Host | nothing; warns, since a host ends instead | ends the session and stays in its level, now single-player | refused, with a warning | ends the session, then returns to the frontend |
| Connected client | leaves the session | refused | refused | leaves the session |

- **Leave.** The client closes its connection, then unloads to the frontend menu
  as single-player. It is the one membership change that lands somewhere,
  because a client cannot keep a world the host owns. The rest of that frame's
  queued steps drop at debug: those after it in the same reaction, the `fire`
  targets the reaction reaches, and anything else queued in the level it is
  leaving. Store writes (`setState`) and grants have already applied when
  their reaction ran. After a `wait`, the steps after it drop the same way.
- **End.** The host closes every client's connection and keeps running its
  level as single-player. A step after `endSession()` in the same reaction runs
  as single-player, so `[endSession(), returnToFrontend()]` ends a co-op run at
  the frontend in every role: the host ends and returns, a client is refused
  both and returns when the host's end reaches it, and single-player returns.
- **Warnings.** A host warns once per firing source and verb. A client warns
  when its own input or own state fired a step only its host can take (a UI
  press, a crossing over its own slots) and logs at debug when the host fires
  the same step (`levelLoad`, a crossing over shared slots). A refused
  `returnToFrontend()` names the membership verb to use; a client's refused
  `endSession()` names `leaveSession()`, also after a `wait` when it is the
  first step the landing drops. Single-player no-ops log at debug only.
- **After a `wait`.** A client lands `leaveSession()` and `returnToFrontend()`
  after a `wait`, and drops `endSession()`, which only the host lands. A player
  who joins after a `leaveSession()` was due skips it and stays connected.

### Firing system reactions on a state crossing

`onStateCrossing(ref, condition, fire)` is the watcher that drives system
reactions from live state. It is a pure builder — place its result in
`setupLevel`'s returned `crossings` array. The engine watches `ref.slot` after each
frame's slot writes and, on a crossing in the condition's direction (from
at-or-past the threshold to across it), fires every named reaction in `fire`
exactly once; it re-arms only after a crossing back. A registration against a
non-Number slot warns and is skipped at load.

The condition is `{ below: number, max?: number }` or `{ above: number, max?: number }`;
`max` is the denominator the threshold is a fraction of (`threshold / max` vs
`value / max`), defaulting to `1.0` for a raw comparison.

For a derived condition over one or more slots, use the predicate overload
`onStateCrossing(predicate, fire)`. Its `predicate` is a Bool-valued
`RuntimeValue`; it fires on a false-to-true edge and re-arms when the predicate
returns false. A non-Bool predicate is rejected when the level binds its state
references.

The canonical HUD-dynamics pattern — flash red when health drops below 20%:

```typescript
import { defineReaction } from "postretro";
import { flashScreen, getGameState, onStateCrossing } from "postretro/ui";

export function setupLevel(): LevelManifest {
  const { player } = getGameState();

  return {
    reactions: [
      defineReaction("lowHealth", flashScreen([1, 0, 0, 0.5], 250)),
    ],
    crossings: [
      // health is 0–100; cross below 20% of `max` fires "lowHealth" once.
      onStateCrossing(player.health, { below: 20, max: 100 }, ["lowHealth"]),
    ],
  };
}
```

### Session players

`getGameState().session` tells every machine who is in the session. The host
works each player out once per tick; clients receive the host's values.

Each player has one status:

| Status | Meaning |
|---|---|
| `loading` | Connected, with no live pawn the last tick saw: still loading the level, waiting to come back in after a level change, or spawned since that tick. |
| `inPlay` | Pawn spawned and counted: a pawn whose life state declares `occupancy`, or an undeclared pawn whose health is above zero or that has no health at all. |
| `down` | Pawn spawned but not counted: dead, or in a life state without `occupancy`. |
| `reconnecting` | Disconnected, with the seat held for their return. |

`session.playerCounts` holds readonly Numbers: `loading`, `inPlay`, `down`,
`reconnecting`, and `connected` (`loading + inPlay + down`). Gameplay conditions
read these. They read 0 on a machine with no session level, which includes the
frontend menu and its backdrop.

`session.players` is a list for display, not for gameplay. It holds one row per
player in seat order, up to the session's capacity, and every machine holds the
same rows. Each row has:

| Field | Type | Notes |
|---|---|---|
| `present` | Boolean | `false` for a row with no player. |
| `name` | String | The player's name; `Player N` when it has none, N being the seat number plus 1. |
| `status` | `"loading" \| "inPlay" \| "down" \| "reconnecting"` | As above. |
| `isLocal` | Boolean | `true` on this machine's own row. |

All of these are engine state: a script `setState` on any of them warns and
changes nothing.

#### Showing the list: `forEach`

`forEach(list, (row, i) => widget)` from `postretro/ui` builds the widget once
per row, up to the list's capacity, and returns the rows as an array for a
container's `children`. In Luau `i` counts from 1, as `ipairs` does.

- A row shows only while its `present` flag is true and any `visibleWhen` it
  declares holds too.
- Every `id` inside a row gets the suffix `.<row>`, the row's index counted
  from 0 in both runtimes (in Luau, `i - 1`). A `labelledBy` or
  `focusNeighbors` that names an id in the same row follows it; one that names
  an id outside the row is left alone.
- A `localState` scope declared inside a row is one scope shared by every row.
- The tree is built once: players joining and leaving only show and hide rows.
- `forEach` takes engine lists only, such as `session.players`.

```typescript
import { getGameState } from "postretro";
import { HStack, Text, VStack, bindState, forEach, stateEquals } from "postretro/ui";

const { session } = getGameState();
const roster = VStack({ gap: 4 }, forEach(session.players, (p) =>
  HStack({ gap: 8 }, [
    Text({ content: "", bind: bindState(p.name) }),
    Text({ content: "loading", visibleWhen: stateEquals(p.status, "loading") }),
    Text({ content: "down", visibleWhen: stateEquals(p.status, "down") }),
  ])));
```

```lua
local UI = require("postretro/ui")
local session = getGameState().session
local roster = UI.VStack({ gap = 4 }, UI.forEach(session.players, function(p)
  return UI.HStack({ gap = 8 }, {
    UI.Text({ content = "", bind = UI.bindState(p.name) }),
    UI.Text({ content = "loading", visibleWhen = UI.stateEquals(p.status, "loading") }),
    UI.Text({ content = "down", visibleWhen = UI.stateEquals(p.status, "down") }),
  })
end))
```

### Occupancy by tag

`getGameState().occupancy.tag(tag)` (`game.occupancy:tag(tag)` in Luau) reads
two readonly Numbers about the trigger volumes carrying `tag`, and a readonly
Bool that is each player's own. A `switch` is a trigger volume, so it counts too,
and so does a level seam carrying the tag, by its own brushes rather than a box
(see [level-seams.md](level-seams.md#waiting-for-everyone)).

- `occupiedCount`: how many of those volumes have at least one counted player
  inside.
- `occupants`: how many distinct counted players stand inside any of them.
- `inside`: whether this player's body is inside any of them.

A counted player is one in play, so a downed player on a plate holds nothing.
`inside` follows the body instead: a downed or dead player lying on the plate is
inside it.
Arming and latching play no part. Two players on one plate read 1 and 2; one
player on each of two plates sharing the tag reads 2 and 2.

The engine watches the tags your scripts actually reference: the mod's, plus
the current level's `setupLevel`. A tag built at run time counts, because the
engine reads what the scripts evaluated to, not their source text.

- A tag no trigger volume in the level carries reads 0, and nobody is inside it.
  When a level's `setupLevel` references one, it warns once at install. A mod
  reference to it stays silent, so a mod-wide counter works on levels that lack
  its volumes.
- A tag that is empty or contains `.` or `:` cannot name a state slot. It warns
  once and reads nothing.
- `occupancy` is reserved: a store named `occupancy`, or `occupancy.<anything>`,
  is rejected at load. A name such as `occupancyBoard` is fine.

The counts update once per host tick, before stored values update and before
crossings run. A set that completes on a tick fires its crossing in that frame.
Trigger and teleporter reactions run inside the tick, before the update, so a
condition there reads the previous tick's counts: watch these facts with
`onStateCrossing` instead. Peers must run the same mod files: every machine works
out which tags to watch from the scripts it runs.

`inside` does not wait for that update. Every trigger volume and seam settles who
is inside it before any of them fires. What is asked as a trigger fires already
counts the player who set it off in, or out as they leave, whichever trigger
comes first in the map. Name the player as you do for `player.health`:

- In a player event's condition it is the player being evaluated.
- In a player event's reaction write `inside.byPlayer(on.player)`, and in an
  impact policy `inside.byPlayer(impact.source)`.
- In a UI tree or a crossing it is the player at that machine, on a guest's
  screen too.

Nobody is inside anything as a level begins. This opens a shop for whoever comes
up to the counter and tells them goodbye as they leave:

```typescript
const { occupancy } = getGameState();
const atCounter = runtime.read(occupancy.tag("shop").inside);
const playerEvents = [
  players().on(becomes(atCounter), [openShop]),
  players().on(ceases(atCounter), [sayGoodbye]),
];
```

```lua
local occupancy = getGameState().occupancy
local atCounter = runtime.read(occupancy:tag("shop").inside)
local playerEvents = {
  players():on(becomes(atCounter), { openShop }),
  players():on(ceases(atCounter), { sayGoodbye }),
}
```

Two plates that must be held together:

```typescript
const { occupancy } = getGameState();
onStateCrossing(occupancy.tag("vault-plates").occupiedCount, { above: 1 }, [solve]);
```

A King-of-the-Hill score that drains while anyone holds the hill (a mod store):

```typescript
export const hill = defineStore("hill", {
  control: {
    type: "number", default: 100, range: [0, 100], network: "shared",
    accumulate: (t) => runtime.mul(t.dt, runtime.mul(runtime.read(occupancy.tag("hill").occupants), -1)),
  },
});
```

#### Everyone is in

`occupants` never exceeds `inPlay`. A gate that waits for every player in play
to stand inside, and for nobody to still be loading:

```typescript
const counts = getGameState().session.playerCounts;
const room = runtime.read(occupancy.tag("airlock").occupants);
const inPlay = runtime.read(counts.inPlay);
onStateCrossing(
  runtime.and(runtime.eq(runtime.read(counts.loading), 0),
    runtime.and(runtime.gt(inPlay, 0), runtime.ge(room, inPlay))),
  [allIn],
);
```

```lua
local counts = getGameState().session.playerCounts
local room = runtime.read(occupancy:tag("airlock").occupants)
local inPlay = runtime.read(counts.inPlay)
UI.onStateCrossing(
  runtime["and"](runtime.eq(runtime.read(counts.loading), 0),
    runtime["and"](runtime.gt(inPlay, 0), runtime.ge(room, inPlay))),
  { allIn })
```

A downed player outside does not hold the gate shut. A player who joins after
it opens turns it false until they come in too. After a level change it stays
closed until the last client has loaded and stands inside. With nobody in play
it never opens.

---

## Constraints and errors

| Situation | Result |
|-----------|--------|
| Empty `color` or `brightness` animation channel | Rejected by `setLightAnimation` with `InvalidArgument`; use `null` to omit a channel. |
| Zero-length vector in `direction` samples | Rejected by `setLightAnimation` with `InvalidArgument`. |
| Non-unit direction vectors | Silently normalized by the engine. |
| `direction` samples (`sweep`) on an area light | Rejected by `setLightAnimation` with `InvalidArgument`; the light keeps its animation. A tagged or group step with any such target changes no target. |
| Fog reaction primitive targets a tag with no matching entities | Debug-log no-op. |
| Fog reaction primitive targets an entity lacking `FogVolumeComponent` | Skipped with `log::warn!` (tag-typo guard). |
| `applyDamage` `amount` is negative or non-finite | The whole dispatch is a `log::warn!` no-op — no target takes damage (healing is out of scope). |
| `applyDamage` targets an entity lacking a health component | Skipped with `log::warn!` (tag-typo guard); other matched targets still take damage. |
| A `grantHealth` / `grantResource` / `takeResource` / `grantLayer` / `addSlot` reaction body names not exactly one recipient: a group `kind` (with or without a tag), a non-empty tag, or the `@activators` target | Rejected with its whole manifest while its descriptors load: the setup manifest in a level script, the mod manifest in a mod-global reaction. |
| `grantHealth` / `grantResource` / `takeResource` amount, a given `grantLayer` amount, or `addSlot` delta, is not a finite `f32`-representable JSON number | Rejected while its descriptor loads (see below). |
| `grantResource` / `takeResource` names a resource the mod does not register | A mod-global reaction fails load, naming it. |
| A grant recipient lacks the required component | The chokepoint emits one `log::warn!` and skips that recipient; sibling targets still receive their grants. |
| A `setLifeState` / `respawn` state name is malformed, or `respawn` `health` is not a number | Rejects the manifest while the descriptor loads. |
| A `setLifeState` / `respawn` reaction names a state no player descriptor declares | Logs an error at load and the reaction becomes an empty no-op. |

The amount rule applies to the command whether it is a reaction body or a sequence step, for group and subject-token commands alike. What a failure rejects depends on where the command sits:

- A bad `grantHealth`, `grantResource`, `takeResource`, `grantLayer` or `addSlot` **reaction body** rejects its whole manifest: the setup manifest in a level script, the mod manifest in a mod-global reaction.
- A bad **sequence step** in a level script skips that one reaction, with a warning naming it; the level's other reactions install.
- In a **mod-global** reaction, any failing step rejects the whole mod manifest.

---

## Player events and slots

### Player life states

**Declaring life states hands zero-HP liveness to your mod.** The engine never
changes a life state because health reaches zero. If you declare states but
author no death reaction, a zero-HP pawn keeps its current profile, including
permission to fire. Author the health edge and its consequences together.

Add `components.lifeStates` alongside the player descriptor's existing
`movement` and `health` blocks:

```typescript
lifeStates: {
  initial: "alive",
  states: {
    alive: {},
    down: {
      movement: { speedScale: 0.3, abilities: false, posture: "crouch" },
      use: false,
      touch: false,
      occupancy: false,
    },
  },
  rejoin: { down: "alive" },
},
```

`alive` and `down` are authored names, not engine keywords. Names must be
identifiers; the mod can declare at most 255 distinct names across all player
descriptors. `initial` and both sides of every `rejoin` entry must name a state
on that descriptor. Unknown keys, invalid values and a block without player
movement reject the manifest, with the full key path. Both TypeScript and Luau
use this shape (Luau uses `=` and colon method calls).

Every omitted capability permits its action. Omitted movement values mean
`speedScale: 1`, `abilities: true`, `posture: "stand"`.

| Profile key | Meaning |
|-------------|---------|
| `movement.speedScale` | Finite multiplier in `[0, 1]` for movement speed targets. Zero stops driven movement; it does not remove gravity or external impulses. |
| `movement.abilities` | Allows jump, dash, input-driven crouch, slide and vault entry. Setting it false also ends an active vault; a forced crouch profile still applies. |
| `movement.posture` | `"stand"` leaves crouch to normal input and clearance; `"crouch"` forces crouch and requires a crouch configuration in `movement`. |
| `look` | Allows view input on the owning machine. |
| `fire` | Allows weapon activations, including held, burst and charge actions, at any HP. Vault's separate fire gate still applies. |
| `switchWeapon`, `reload` | Allow weapon switching and reload input respectively. `switchWeapon: false` also refuses weapon drop. |
| `use` | Allows Use interactions. |
| `touch` | Allows new Touch entries, pickups and teleporter entry. Refusal keeps existing physical volume membership and emits no artificial Exit. |
| `occupancy` | Includes the pawn in trigger occupant counts and makes it take up space: players and NPCs keep a short distance from it instead of walking through it. `occupancy: false` lets everyone walk through it, and it through them. A downed or dead state normally sets it false, so a body on the floor never blocks a doorway. |
| `damageable` | Includes the pawn in spatial damage eligibility, including projectile/splash targets, AI attack checks and hitscan knockback. It does not filter AI target selection. It does not gate hitscan or pellet damage, explicit script damage or mover crush, which keep their existing behavior. |

In co-op, a client learns its life state from the host, a moment after the
change. `look`, `fire`, `switchWeapon`, `reload`, the `movement` keys, `touch`
(teleporter entry) and `use` (holding `assist`) are also applied on the
player's own machine, so each one that differs between two states can briefly
misjudge input around a change: a weapon switch pressed just as a player goes
down plays and then snaps back, and one pressed just after a revive is ignored.
The host alone judges `occupancy` and `damageable`. For `occupancy` it sends
each player the result, so a player going down can stay solid on a teammate's
screen for a moment. Make a state differ in the others only where the difference
is the point, such as a downed crawl.

A descriptor with no life states keeps the original zero-HP behavior: fire
stops and activations cancel, vault and teleporter entry are barred, and the
pawn leaves occupant counts and spatial damage eligibility, and others walk
through it. Movement, look, switching, reload, Use, Touch and pickups keep
their ordinary behavior.

### Changing state and respawning

| Method | Effect |
|--------|--------|
| `on.player.setLifeState(name)` | Changes that player's state during the reaction and resets elapsed time. Repeating the current name does nothing; elapsed continues. |
| `on.player.respawn({ health?, lifeState? })` | Queues that player's relocation for the start of the next fixed tick. Omitted options restore max health and `initial`. |
| `on.activators.setLifeState(name)`, `on.activators.respawn(options?)` | Apply the same operations to a trigger's or teleporter's subjects. |
| `players().setLifeState(name)`, `players().respawn(options?)` | Apply to all participating players, including from a reaction's `wait` tail. |

These commands run only on the host or in single player. A reaction naming a
state absent from the mod logs an error naming the reaction and state, and becomes an empty no-op. A malformed state name or non-number `health` rejects the manifest.
A runtime target whose descriptor lacks a requested state, or declares none,
warns and skips that named-state command. Plain `respawn()` also works on an
undeclared player. Subject tokens are legal only before `wait`;
use a group for a delayed operation. A hot reload cancels parked reaction tails.

Respawn preserves inventory, resets velocity and movement boosts, cancels
weapon activations and vault, restores the target posture, re-arms the death
latch and faces the seat placement's yaw. If another pawn overlaps that
placement, the engine picks the first free placement in map order. A
placement is free when no pawn stands on it and no other player holds it, the
same rule joining and reconnecting players use. Requests on the same tick
resolve in seat order against positions left by earlier picks. If none is free, the seat placement is used with a warning. Any non-finite,
zero-or-negative or above-max `health` warns and uses max health. Several requests for one pawn
before the drain coalesce to the last request.

The owner snaps to the respawn and observers cut to it. Respawn plays no
teleporter arrival sound. Ordinary life-state changes ease movement correction
and forced-crouch eye height on connected clients.

### Life-state reads and reconnects

| Read | Scope |
|------|-------|
| `inLifeState("down")` | Boolean expression for the player being checked in a player-event condition, or the local player in an `onStateCrossing` predicate. Unknown names fail binding. |
| `getGameState().player.lifeStateMs` | Readonly Number of whole milliseconds in the state. Player-event conditions read the exact host tick count; the 15,000 ms threshold first holds at tick 900. |
| `getGameState().player.lifeState` | Readonly local String for HUD visibility and labels; `""` for an undeclared pawn or when you have no pawn (between levels, while joining). |

The HUD's elapsed value advances every positive-duration game frame through
network delay, loss and backlog corrections. Its playback rate adjusts smoothly
to converge; it never holds or moves backwards except at a real reset (state,
pawn, teleport generation or a falling authoritative elapsed sample). This
presentation clock does not change gameplay conditions. No authored tween is
needed for a bleed-out bar:

```typescript
import { Bar, bindState, getGameState, stateEquals } from "postretro/ui";

const { player } = getGameState();

Bar({
  bind: bindState(player.lifeStateMs),
  max: 15000,
  fill: [0.9, 0.15, 0.1, 1],
  background: [0.1, 0.1, 0.1, 1],
  visibleWhen: stateEquals(player.lifeState, "down"),
});
```

Fresh spawn, join, restart and level change enter `initial` at elapsed zero.
On disconnect or slot demotion, the host carries the leaving state's name.
A return within the seat hold enters `rejoin[leavingName]` at elapsed zero;
an absent mapping, removed state or expired hold uses `initial`. Nonpositive
carried health restores max. A host suspend preserves its own state and every
held seat's record; a level change clears carried names even for held seats.

`rejoin: { down: "alive" }` makes reconnecting players return alive. To make a
downed player return unable to act, declare a target profile and map to it:

```typescript
states: {
  alive: {},
  down: { movement: { speedScale: 0.3, posture: "crouch" } },
  spectating: {
    movement: { speedScale: 0, abilities: false, posture: "stand" },
    look: false, fire: false, switchWeapon: false, reload: false,
    use: false, touch: false, occupancy: false, damageable: false,
  },
},
rejoin: { down: "spectating" },
```

This profile does not add a spectator camera or remove collision with the
level. Hot reload keeps a materialized pawn's state by name and elapsed time,
using its new profile. A removed name falls back to the new `initial` with one
warning; removing the block restores undeclared behavior. A remote slot
demoted by a digest change follows the rejoin rule when it returns.

### Assisting a teammate

A life state that declares `assistable` can be helped by a teammate holding the
`assist` command. The engine decides who is in range and how long the hold has
lasted; your mod decides what a completed assist does. Nothing about a revive is
built in: the state it leads to, the health, the bonuses and the cues are all
reactions you author.

```typescript
down: {
  movement: { speedScale: 0.3, abilities: false, posture: "crouch" },
  use: false, touch: false, occupancy: false,
  assistable: {},                       // 1.5 m reach, 3000 ms hold
},
```

| Key | Meaning |
|-----|---------|
| `assistable.radius` | Reach in metres between pawn origins. A literal in `(0, 16]` or a Number expression. Omitted: `1.5`. |
| `assistable.holdMs` | How long a helper must hold `assist`, in milliseconds. A literal in `[0, 60000]` or a Number expression. Omitted: `3000`. `0` completes on the first held tick. |

`assistable: {}` takes both defaults. Luau spells it `assistable = {}`. A literal
outside its range, a non-finite one, an unknown key or an invalid expression
rejects the manifest with the full key path. The hold counts whole fixed ticks
(rounded up, at least one), so a constant `holdMs` completes on exactly its
required-count-th held tick on the host and on the helper's predicted bar alike.

**Who assists whom.** A helper holding `assist` works on the nearest other pawn
whose current state declares `assistable` and is within the pair's radius, ties
broken in `players()` order. A pawn never assists itself, and a helper's own
state must permit `use`. There is no line-of-sight or facing test. The helper's
progress resets when it releases, switches target, moves out of range, when
either pawn changes or re-enters a life state, on respawn and on completion; a
completion ends the hold until the helper releases. At most one assist
completes on a target per tick.

**Expressions over the pair.** `radius` and `holdMs` may be expressions over the
helper and the target, evaluated on the host every tick for each pair.
`assist.helper` and `assist.target` name the two sides:

```typescript
import { assist, defineStore, read } from "postretro";

export const stats = defineStore({
  heal: { type: "number", default: 0, perOwner: true, network: "ownerPrivate" },
});

assistable: {
  holdMs: read(stats.heal.byPlayer(assist.helper)).times(-20).plus(3000),
  radius: assist.target.inLifeState("downMedic").select(3, 1.5),
},
```

```lua
assistable = {
  holdMs = Postretro.read(stats.heal:byPlayer(Postretro.assist.helper)):times(-20):plus(3000),
  radius = Postretro.assist.target:inLifeState("downMedic"):select(3, 1.5),
},
```

An expression may read:

- an engine per-player slot at a side's seat, as `player.health.byPlayer(assist.target)` (`player.health:byPlayer(Postretro.assist.target)` in Luau);
- a per-owner store value at a side's seat, as `stats.heal.byPlayer(assist.helper)` (`stats.heal:byPlayer(Postretro.assist.helper)` in Luau);
- `assist.helper.inLifeState(name)` or `assist.target.inLifeState(name)` (`Postretro.assist.helper:inLifeState(name)` or `Postretro.assist.target:inLifeState(name)` in Luau);
- global store values.

It may not read per-entity `@state.*` values, `player.assistProgress` or
`player.assistReceivedProgress`, a local-only player slot, or a per-player value
with no owner address (a plain `stats.heal` on a per-owner slot). Those reject
the manifest. A store
write a reaction makes in tick N is seen by tick N+1's evaluation.

| Evaluated value | Result for that pair |
|-----------------|----------------------|
| `radius` above 16 | Clamped to 16 m |
| `radius` at or below 0 | This helper cannot assist this target |
| `radius` non-finite, or a value it reads is missing | Out of range, with one warning |
| `holdMs` above 60000 | Clamped to 60 s |
| `holdMs` equal to 0 | Completes on the first held tick |
| `holdMs` negative or non-finite, or a value it reads is missing | Progress is kept but does not advance, with one warning |

Each warning appears once per descriptor, state and field, and re-arms on hot
reload and on every level install. The healer expression above goes negative once `heal` passes 150; wrap it
in `.clamp(500, 3000)` to keep it in range.

**The `assist` command.** `assist` is an engine command like `use`. Its engine
default is `press` on `KeyE` and gamepad `west`, the same inputs Use takes by
default. When such a key goes down with a teammate in reach to revive, it revives
them until it is let go, and nothing else bound to it acts. With nobody in reach
it acts as if `assist` were not there. What the press chose stays: a teammate who
goes down while the key is held waits for the next press. The revive starts at
key-down, so it takes `holdMs`. [The action key](#the-action-key) has the whole
order.

On a [key of its own](#giving-revive-its-own-key) `assist` is a level: a player who
holds it on the way starts the revive on arrival. `assist` bound as `press` may share a key with any command
but `shoot`, `alt_fire` and `quick_melee`, a hold included. Bound as `hold` it
follows the rule of every tap and hold on one key (see *Activators*), and the
revive then takes the threshold plus `holdMs`.

`assist` is relevant, and therefore bound, listed in the controls panel and drawn
as a glyph, exactly when some player descriptor declares an `assistable` state,
or, in co-op, when the installed host tuning declares one. A mod with none leaves
E as an ordinary Use press. A mod that wants a label in the controls panel adds an
entry with `label` and `category` and no bindings, and inherits the default:

```typescript
input: { commands: [configureCommand("assist", { label: "Revive teammate", category: "COMBAT", order: 45 })] },
```

**Sources and slots.**

| Name | Meaning |
|------|---------|
| `assistReceived()` | A player-event source. Fires for the target when an assist on them completes; `on.player` is the target. |
| `assistGiven()` | A player-event source. Fires for the helper right after, in the same pass; `on.player` is the helper. |
| `getGameState().player.assistProgress` | Readonly Number in `0..1`: the local player's progress as a helper. |
| `getGameState().player.assistReceivedProgress` | Readonly Number in `0..1`: the highest progress among the helpers on the local player; `0` with none, or while their state declares no `assistable`. |

The sources take no condition: `players().on(assistReceived(), [revived])`. They
fire only on the host or in single player, once per completed assist, and obey
the player-event rules above (`on.player`, `byPlayer(on.player)`, presentation on
that player's machine). A completion is re-checked just before it applies: if the
target left the recorded state first (a self-revive in the same tick, say) it
is dropped and neither source fires. The two progress slots drive HUD bars. On a
connected client the helper's own bar starts on its first held tick without
waiting for the host, then follows host samples; success consequences appear only
once the host confirms. Conditions, crossings and store reads see host values only.

**Recipe: Borderlands.** A teammate can revive, and a kill made while down is a
second wind. This is the policy of the engine source repository's dev mod (`content/dev/scripts/player-death.ts` and
`.luau`, with the bars in `hud.ts`; not in the SDK bundle), on top of the down and bleed-out
reactions in *Death-policy recipes* below.

```typescript
import { assistGiven, assistReceived, defineImpactEvent, defineReaction, players, update } from "postretro";
import type { PlayerEventParams } from "postretro";
import { progression } from "./combat-lifecycle";

const revived = defineReaction("life.revived", (on: PlayerEventParams) => [
  on.player.setLifeState("alive"),
  on.player.grantHealth(30),
]);
const assistBonus = defineReaction("life.assistBonus", (on: PlayerEventParams) =>
  on.player.addSlot(progression.xp, 25),
);

// Its own impact event, so another event's override cannot evict it.
export const secondWind = defineImpactEvent({ tag: "enemy" }, (impact) => {
  const { target, source } = impact;
  const killed = target.healthBefore.gt(0).and(target.healthAfter.le(0));
  return [{
    when: killed.and(source.inLifeState("down")),
    do: [source.setLifeState("alive"), source.grantHealth(40),
         update(progression.xp.byPlayer(source), (xp) => xp.plus(50))],
  }];
});

// In the manifest: reactions: [revived, assistBonus], events: [secondWind],
// playerEvents: [players().on(assistReceived(), [revived]),
//                players().on(assistGiven(), [assistBonus])],
```

Give `down` the empty `assistable: {}` shown above. The HUD bars bind
`player.assistProgress` (a "Reviving" bar, `max: 1`) and
`player.assistReceivedProgress` (a "Being revived" bar), built like the
bleed-out bar. Gate each label and bar on its own progress with
`stateCompare(player.assistProgress, "greaterThan", 0)` and
`stateCompare(player.assistReceivedProgress, "greaterThan", 0)`, so each shows
only while a revive is under way.

**Recipe: L4D-style.** Only a teammate revives: no second wind, no bonus, a
longer hold from farther away.

```lua
-- down = { ..., assistable = { radius = 2, holdMs = 5000 } }
Postretro.players():on(Postretro.assistReceived(), { revived })
-- revived: on.player:setLifeState("alive"), on.player:grantHealth(30)
```

**Recipe: healer.** A per-owner `heal` stat shortens the helper's revive, and a
target in a `downMedic` state can be revived from farther away. This is the
expression pair in *Expressions over the pair* above. `holdMs` goes through the
table there: it clamps to 60 s above, and a negative or faulted result keeps the
helper's progress without advancing it, with one warning. Raise `heal` with an
ordinary `addSlot` reaction.

### Death-policy recipes

- **Doom restart:** bind the legacy `playerDied` reaction to `restartLevel()`
  as below. In co-op this restarts the level for everyone.
- **Quake co-op:** declare a `dead` state (for example `dead: { fire: false }`),
  then register
  `players().on(becomes(read(player.health).le(0).and(inLifeState("dead").not())), [dead])`
  and `players().on(becomes(inLifeState("dead")), [respawn])`. The named
  `dead` reaction calls `on.player.setLifeState("dead")` and `respawn` calls
  `on.player.respawn()`. Each affected player returns two ticks later
  without restarting the level.
- **Borderlands-lite:** declare the `down` crawl profile above, then register
  the following host decisions. Use local crossings for a downed vignette,
  and bind the bleed-out bar to the reads above. The source repository's
  `content/dev/scripts/player-death.ts` and `.luau` (not in the SDK bundle) are complete twins of this policy,
  extended with revive and second wind in *Assisting a teammate* above.

```typescript
import { becomes, defineReaction, getGameState, inLifeState, players, read } from "postretro";
import type { PlayerEventParams } from "postretro";
const player = getGameState().player;
const down = defineReaction("life.down", (on: PlayerEventParams) => on.player.setLifeState("down"));
const respawn = defineReaction("life.respawn", (on: PlayerEventParams) => on.player.respawn());

export function setupLevel() {
  return {
    reactions: [down, respawn],
    playerEvents: [
      players().on(becomes(read(player.health).le(0).and(inLifeState("down").not())), [down]),
      players().on(becomes(inLifeState("down").and(read(player.lifeStateMs).ge(15000))), [respawn]),
    ],
  };
}
```

Guard each zero-health edge with the state it leads to, as both recipes do.
A plain `becomes(read(player.health).le(0))` edge stays true from the last
death, so lethal damage in the tick a respawn lands never fires it and the
player stays up at zero health. Respawn from the guarding state's own edge,
never from the health edge, so the guard holds for at least one tick.

### The `playerDied` event

When the player pawn's HP reaches zero, the death sweep fires the `playerDied`
event **exactly once** — it is latched, so a pawn that lingers at zero HP never
re-fires it. Unlike a non-player entity, the player is not despawned by the sweep.
This legacy event is host-local and has no player parameter. When several pawns
first reach zero in one sweep, it fires once for the sweep; use per-player
events below when each pawn needs its own consequence. Positive health re-arms
that pawn's latch.
Bind a named reaction to `playerDied` to script the death sequence (a HUD fade, a
respawn prompt, a level restart). The engine ships no default death policy.

For a simple restart-on-death level script:

```typescript
import { defineReaction } from "postretro";
import { restartLevel } from "postretro/ui";

export function setupLevel(): LevelManifest {
  return {
    reactions: [
      defineReaction("playerDied", restartLevel()),
    ],
  };
}
```

For a death screen, bind `playerDied` to `openMenu("deathScreen")`, then put
buttons in the registered `deathScreen` UI tree that fire `restartLevel()` or
`returnToFrontend()` reactions. In co-op both are refused (`restartLevel()` on a
client, `returnToFrontend()` on a host and a client), so a quit button there
uses `QUIT_TO_MENU_ACTION`, which resolves by role. A reaction running
`[endSession(), returnToFrontend()]` ends a run from the host's timeline, such
as a map-end crossing; from a client's own button press both steps are
refused. The tree must be registered like any other mod UI
tree; an unknown tree name warns and no-ops. Level-complete flows use the same
reaction vocabulary through `onStateCrossing`; there is no built-in
`levelComplete` event.

### Per-player events

`players().on(becomes(condition), fire)` fires `fire` once for each player whose
`condition` turns true; `ceases(condition)` fires when it turns false. Return the
entries under `playerEvents` from `setupLevel`, or from your `ModManifest` to
apply them in every level. To limit a mod-wide entry to some levels, pass
`{ levels: [...] }` with their map tags as the third argument; a level script's
entry must omit it.

```typescript
import { players, becomes, read, defineReaction } from "postretro";
import type { PlayerEventParams } from "postretro";
import { playSound } from "postretro/ui";
import { progression } from "./combat-lifecycle";
import { leveling } from "./leveling";

const levelUp = defineReaction("leveling.levelUp", (on: PlayerEventParams) => [
  on.player.addSlot(leveling.level, 1),
  playSound("sfx/test_tone"), // the fanfare, on that player's machine
]);

export function setupLevel() {
  return {
    reactions: [levelUp],
    playerEvents: [
      players().on(becomes(read(progression.xp).ge(100).and(read(leveling.level).lt(2))), [levelUp]),
    ],
  };
}
```

- **The host decides.** Conditions are checked once per game tick, on the host
  or in single player. A connected client never evaluates them.
- **Reads in the condition mean that player.** A per-player slot read inside the
  condition (`progression.xp` above, or an engine slot such as `player.health`)
  reads the player being checked. A shared slot reads its one value.
- **Reactions reach the player through `on.player`.** `on.player` targets that
  player's pawn with the same verbs as `on.activators`, and
  `slot.byPlayer(on.player)` reads that player's value. A plain per-player read
  inside a fired reaction is rejected at load; use `byPlayer(on.player)`. Both
  forms work only in reactions a player event fires, and only before any `wait`.
- **Presentation plays on that player's machine.** `playSound`, `rumble`,
  `flashScreen`, `vignette` and `screenShake` in a fired body play only for the
  player the event is about, on their own machine. `openMenu` and `showDialog`
  open there too.
  A machine-local effect that cannot be sent to another player — `closeDialog`, a text edit, a cell write
  (a `createLocalState` cell's `.set(…)`, `:set(…)` in Luau), or `setState` on a
  slot without `network` — is rejected at load.
- **A player not yet seen counts as false.** When a player first appears, or
  comes back after a disconnect or respawn, `becomes` fires if the condition
  already holds and `ceases` never does. For a one-time milestone, put the guard
  in the condition and have the fire clear it (the `level < 2` term above), so a
  rejoin does not award it twice.
- **Pick the right tool.** Feedback on a player's own replicated state — a
  low-health vignette, an ammo warning — belongs in a local `onStateCrossing`;
  it plays immediately with no round trip to the host. Use a player event for
  outcomes the host decides, such as a level-up or a penalty.

Some player events happen at a moment. Only `requested` takes a condition. `on.player` is the
player the event names:

| Source | Fires |
|--------|-------|
| `pickedUp(item?)` | For a player who took an item, after it gave. Hears dropped weapons too. Pass an item's `defineEntity` value to hear that one alone. |
| `shotFired(weapon?)` | Once per shot, however many pellets it throws, and once per melee swing, whether or not it hits. A dry fire is no shot. Pass a weapon's `defineEntity` value to hear that one alone. |
| `transacted(transaction?)` | For a player who bought something, after everyone's counts moved. Pass a transaction to hear that one alone. Without one it also hears an item bought off its point, which fires `pickedUp` as well. |
| `refused(what?)` | For a player who tried to buy and was sold nothing: short of the price, no use for it, dead, or another player got it first. Pass a transaction, or the `defineEntity` value of an item for sale, to hear that alone. A free item left lying is no refusal. |
| `requested(request, { when? })` | For a player whose button or dialog asked for a [player request](#asking-the-host), if `when` holds for them. |
| `assistReceived()`, `assistGiven()` | When an assist completes (see [Assisting a teammate](#assisting-a-teammate)). |

```typescript
import { defineReaction, pickedUp, players } from "postretro";
import type { PlayerEventParams } from "postretro";
import { playSound } from "postretro/ui";
import { medkit } from "./items";

// Each only for the player who took the medkit, on their own machine.
const thanks = defineReaction((on: PlayerEventParams) => playSound("voice/thanks"));
export const itemSounds = [players().on(pickedUp(medkit), [thanks])];
```

Within one game tick these run first, in the order assists, takes, shots, sales and
refusals, then what buttons asked for, so a `becomes` condition on that tick already
reads what they changed. A sale made by a `becomes` or `ceases` reaction is heard right
after those.

### The readonly `player.health` slot

`player.health` is a readonly, engine-owned HUD store slot. The engine publishes
the live pawn HP into it every frame, and the slot's range is `[0, max]`, where
`max` is the player's current `health.max`, also published as `player.maxHealth`. A HUD widget binds to it
to draw the health readout; the slot follows automatically as the player takes
damage (e.g. from an `applyDamage` reaction). It is **read-only from scripts** —
the engine is its sole producer, so a script reads it to drive UI but cannot
write it. If the player descriptor declares no `health` block, no HP is published
and the slot keeps its prior range.

### The readonly `player.reloadProgress` and `player.reloadActive` slots

`player.reloadProgress` and `player.reloadActive` are readonly, engine-owned HUD
store slots. The engine publishes `player.reloadProgress` as the current reload
step's progress from `0` to `1`: one step covers a whole magazine reload, while a
per-shell reload repeats the progress ramp for each shell. It publishes
`player.reloadActive` as `true` for the whole reload, including the boundary
between per-shell steps. Both slots are **read-only from scripts**; HUD authors
bind to them for presentation, but scripts cannot write reload state. Endpoint
samples are publication-cadence signals, not an unbounded event log. Several
identical boundaries produced in one simulation tick may publish as one endpoint;
if production outruns a consumer's bounded backlog, older samples may be dropped
so stale feedback does not replay indefinitely. Ammo always publishes the latest
authoritative count.

On connected co-op clients, UI reads of `player.weaponCooldownMs` and
`player.heat` use display targets that fall smoothly between host samples. Existing HUD
bindings need no changes. The engine derives the rate from agreeing host samples
and holds after a bounded gap. A weapon switch retargets to the host's new sample.

UI reads of `player.reloadProgress` and `player.reloadActive` there follow the
reload the host is running, on the same clock, so the meter ends with the
first-person reload clip or dip. When the player cuts a reload, by a switch or by
a shot that stops a shell, first person shows the cut at once. The meter runs on
until the host's news of it arrives, about one round trip later.

Bindings, visibility predicates, and a Bar's state-bound `max` read the same
target. An authored tween eases toward that target; reduce motion shows it
directly. Script reads and state-crossing reactions still see host samples.
Host and single-player HUDs keep their existing values.

### What the next press would do

These readonly slots say what the local player's `use` and `trade_wieldable`
would do if pressed now, so a HUD can prompt for it.

| Slot | Value |
|------|-------|
| `player.action.kind` | `"item"`, `"use"` or `"none"`: `use` would take an item, work a trigger or a seam, or do nothing. |
| `player.action.item` | The item's descriptor name, or `""`. |
| `player.action.label` | The item's `touchable.label`, or its descriptor name without one, or `""`. |
| `player.action.trades` | True when taking the item would put down the weapon in hand. |
| `player.action.price` | What that item costs, or `0` when it is free. |
| `player.action.priceResource` | Name of the resource the price is in, or `""`. |
| `player.trade.available` | True when `trade_wieldable` would take a weapon for the one in hand. |
| `player.trade.label` | That weapon's label, or `""`. |
| `player.trade.price`, `player.trade.priceResource` | What that weapon costs, as for `player.action`. |
| `player.assistAvailable` | True when a teammate is in reach to revive. |

[The action key](#the-action-key) says which item a press takes, and when a switch or
a revive comes first.

A price shows whether or not the player can pay. To show a player short of cash,
compare `player.action.price` with the resource it names.

While `assistAvailable` is true and `assist` shares a key with `use` on the device
in hand, `action.kind` reads `"none"`: the key would revive. A player who gave
revive its own key sees both prompts. `player.trade` keeps its value, so a HUD for
a trade on the revive key checks `assistAvailable` as well.

```typescript
const { player } = getGameState();

HStack({ visibleWhen: stateEquals(player.assistAvailable, true) }, [
  Glyph({ command: "assist" }),
  Text({ content: "REVIVE" }),
]);
HStack({ visibleWhen: stateEquals(player.action.kind, "item") }, [
  Glyph({ command: "use" }),
  Text({ content: "", bind: bindState(player.action.label) }),
]);
```

The names are the same in Luau. The slots are for display: a player-event
condition, `when`, `takeWhen`, or an item's amounts and limits that read one fail
the load. On a co-op guest they say what the host would do for that guest's press,
about a round trip late.

### The readonly ammo and heat slots

These slots describe the weapon in hand, for its owner's HUD. Show the readout that
fits with `visibleWhen` on `player.weaponFeed`.

| Slot | Type | Meaning |
|---|---|---|
| `player.weaponFeed` | `"none" \| "magazine" \| "direct" \| "heat"` | How the weapon is fed: nothing, or empty hands; a magazine; the carried count directly; heat. |
| `player.ammo` | `number` | Rounds in the magazine. Empty for a weapon without one. |
| `player.ammoReserve` | `number` | How much the player carries of the weapon's resource. |
| `player.ammoReserveMax` | `number` | The player's limit for that resource. |
| `player.heat` | `number` | Current heat, from `0` to `overheatAt`. |
| `player.overheatAt` | `number` | The held heat weapon's `overheatAt`. |
| `player.overheated` | `boolean` | True from the overheating shot until heat is back at `0`. |

The slots that do not apply to the weapon in hand are cleared, and `overheated` reads
`false`. For one resource whatever weapon is in hand, bind its handle:
`shells.current` and `shells.max`.

```typescript
const chargeBar = Bar({
  bind: bindState(player.ammoReserve),
  max: player.ammoReserveMax,
  visibleWhen: stateEquals(player.weaponFeed, "direct"),
  fill: color.ok,
  background: color.hud.panel,
});
```

`player.weaponSlots.current` and `player.weaponSlots.max` count the weapons the
player carries and how many they can.

**Charging.** `player.weaponCharging` is a local readonly boolean for the active
weapon's charging action. `player.weaponChargeProgress` is its readonly progress from
`0` to `1`, sampled from fixed simulation ticks on both host and connected client.
Bind a `Bar` to the progress with `max: 1` and show it with
`visibleWhen: stateEquals(player.weaponCharging, true)`. Release, cancellation,
switching, death, and becoming unarmed clear both values. Input suspension hides
the captured charge immediately even when a rendered frame runs no simulation
tick; render-only frames never advance progress. A charging shot has nothing to do
with a resource that refills.

### The readonly `player.weapon.*` slots

`player.weapon.current`, `player.weapon.pending`, and `player.weapon.switching`
are local, engine-owned display slots for weapon HUDs. `current` is the canonical
archetype name of the committed active wieldable, so it remains the outgoing
weapon during lowering and changes when the inventory repoints. `switching` is
true while that inventory has an accepted in-flight target. `pending` is the
input cursor's selection and is initially the empty string until the input
producer supplies it. They are readonly from scripts and are published locally
on every role rather than replicated from the host. `player.weapon.mode`,
`player.weapon.modeIndex` and `player.weapon.modeLabel` describe the attack
mode of the weapon in hand the same way (see [Reading the mode](#reading-the-mode)).

## Skies: `postretro/sky`

A sky module declares a mod's skies, and level scripts move the controls they
use. Start with [Skies](skies.md), which builds one from nothing.

**The sky module.** `skies.ts` or `skies.luau` at the mod root gives a list of
skies: TypeScript `export default [rooftop]`, Luau `return { rooftop }`. With
both files, the build warns and reads neither. A texture shows a sky when
`materials.toml` names it:

```toml
["sky/rooftop"]
sky = "rooftop"
```

The module is data. Split it as you like: colour tokens, controls and layer
functions are ordinary values in ordinary files. The build reads it, and so
does the SDK engine when you save it (see
[Edit the sky while the game runs](skies.md#edit-the-sky-while-the-game-runs)).

### Functions

| Function | Returns |
|---|---|
| `defineSkyControl(options?)` | A control: a number from 0 to 1. `options.start` is its value when a level loads, default `1`. |
| `defineSky(sky)` | A sky. `materials.toml` names it. |
| `defineSkyLayer(build)` | A function that takes `build`'s props and gives the layers `build` returns. |
| `overheadLayer(layer)` | A flat sheet of an image overhead. |
| `horizonLayer(layer)` | An image standing round the horizon. |
| `drivenBy(control, { from, to })` | A number that is `from` with the control at 0 and `to` at 1. For `speed` and `cityGlow.strength`. |
| `drivenBy(control, options?)` | A helper on `glow` or `visible`: texels switch as the control falls. |
| `streak(control, options)` | A helper on `glow`: only the texels the control is passing are lit. |
| `blink(options)` | A helper on `glow` or `visible`: texels switch on a loop of their own. |

**Names.** A control's and a sky's name is up to 64 bytes of
`[A-Za-z0-9_.:-]`. In TypeScript, `defineSky`, `defineSkyControl` and
`defineSkyLayer` take their name from a top-level `const`
(see "Names from `const` bindings" under [Mod entry point](#mod-entry-point)),
or take it as the first argument. Luau always passes it:
`defineSkyControl("dust", { start = 0 })`, `defineSky("rooftop", { ... })`.
`defineSkyLayer` works without a name, and its warnings say so.

### A sky

Every field is required. Colours are linear RGB, each channel 0 or more.

| Field | Meaning |
|---|---|
| `zenith` | The colour straight up. |
| `horizon` | The colour at the horizon. |
| `wind` | Degrees the wind blows toward. |
| `moon` | `{ angles, color }`. `angles` are `"pitch yaw roll"` as three numbers, those a `light_sun` shining from the moon would have: a pitch of `-40` puts it 40° up, and it stands opposite the yaw. |
| `cityGlow` | `{ color, strength }`: the glow of the city on the horizon and on the layers. `strength` is 0 or more, or `drivenBy`. |
| `layers` | The layers, farthest first. Lists nest at any depth. |

Every bearing (`wind`, `facing`) is a TrenchBroom `angle`: degrees counter
clockwise seen from above, 0 along the map's +X.

### Layers

Both kinds take:

| Field | Default | Meaning |
|---|---|---|
| `image` | required | An image under `textures/`, named with no extension. `name_n.png` beside it holds its normals, which the moon and city glow light it by. `name_e.png` holds its glow. Both are the image's size. |
| `dither` | none | A small grayscale tile, named like an image. It stays still in the sky while the image drifts beneath, and frays its soft edges: where paint is partly clear, black cells go first and white ones last. Clear paint stays clear, and solid paint stays solid but at the ends of a drifting horizon layer. |
| `speed` | `0` | Metres a second along the sky's `wind`, or `drivenBy(control, { from, to })`. |
| `emissive` | `1` | Scales the `_e` image, from 0 to 64. With no `_e` image it is ignored, with a warning. |
| `glow` | none | A helper, or a list: which texels glow. |
| `visible` | none | A helper, or a list: which texels show. A `streak` goes on `glow` alone. |

An **overhead layer** is a flat sheet that repeats its image:

| Field | Default | Meaning |
|---|---|---|
| `height` | required | Metres above the sky's centre. |
| `texel` | required | Metres one texel covers. |
| `tilt` | `0` | Degrees the sheet leans, 0 to 80. |
| `facing` | `0` | The bearing a leaning sheet comes down toward. With no `tilt` it changes nothing. |

A **horizon layer** stands its image round the player, all the way round unless
`arc` narrows it. Its bottom edge lies on the horizon or, with a `distance`,
level with the sky's centre. Below that edge its bottom row goes on down, and
above its top there is nothing.

| Field | Default | Meaning |
|---|---|---|
| `distance` | none | Metres away, for parallax. With none, the layer never shifts. |
| `arc` | `360` | Degrees the image spans, above 0 to 360. Texels are square, so a wider image for its height stands lower. |
| `facing` | `0` | The bearing of the image's centre. |

A horizon layer drifts by the part of the wind that crosses its centre. One
with an `arc` over 180 cannot drift: it stands still, and the build warns if it
has a `speed` across the wind. One that drifts thins out over the last tenth of
its width at each end, since its image slides past ends that stay put. Its
`dither` frays the paint there, solid paint too. A layer whose `speed` a control
can move is thinned even while it stands still; one that never drifts is drawn
to its ends. Give a drifting image 64 texels of width or more: a narrower one
has too few columns to thin out in.

**Where a sky is measured from.** Distances, heights and overhead order maps
are measured from the centre of the bounds of the faces that wear the sky.
Parallax stops half a horizon layer's `distance` from there, and an overhead
sheet comes no nearer than half its distance, which is half its `height` when
level. So nobody walks through a skyline. The build warns when a sky's faces
reach past that.

### What the helpers do

An **order map** is a grayscale PNG with alpha, named like an image. Black
texels come first as a control falls and white ones last; on the way back up
they return in reverse. A transparent texel is outside the effect.

| Call | Options |
|---|---|
| `drivenBy(control, { order?, transition? })` | A texel is on while the control has not fallen past its place in `order`. With no `order`, every texel switches together. `transition` is `"cut"` (default, switch once), `"stutter"` (relight twice on the way) or `"fade"` (ease). |
| `streak(control, { order, width, color? })` | Only texels the control is passing are lit, in `color`, default white. `width` is the share of the control's travel lit at once, above 0 to 1. `order` is one map or a list: a `play` uses one of them, and a `set` always uses the first. |
| `blink({ seconds, share?, order? })` | A loop of `seconds`, each texel on for `share` of it (default `0.8`, above 0 and below 1), starting at its place in `order`. A loop under 0.5 s runs at 0.5 s, and the build warns. |

A list of helpers is on where all of them are.

On a horizon layer an order map lies on the image. On an overhead layer it
covers `span` metres of sky centred straight overhead, turned so its top points
toward `facing`; texels outside go last. With no `span` it covers the whole
layer.

On an overhead layer a streak also lights the clouds round it, by their `_n`
normals, as one light of the streak's colour placed where its map is painted
darkest. On a horizon layer a streak only glows.

### Layer functions

`defineSkyLayer` wraps a function that returns one layer or a list, so one
function makes several. An error inside it costs that layer alone: the sky
builds without it.

```typescript
// skies/layers.ts
import { defineSkyLayer, drivenBy, overheadLayer, type SkyControl } from "postretro/sky";

type CloudDeckProps = { clear: SkyControl; height?: number; speed?: number };

export const cloudDeck = defineSkyLayer(({ clear, height = 300, speed = 8 }: CloudDeckProps) =>
  overheadLayer({
    image: "skies/clouds",
    height,
    texel: 4.5,
    speed,
    visible: drivenBy(clear, { order: "skies/opening", span: 4000 }),
  }));
```

In Luau, give the props a type, so the checker knows what a caller passes:

```lua
-- skies/layers.luau
local Sky = require("postretro/sky")

local cloudDeck = Sky.defineSkyLayer("cloudDeck", function(props: {
  clear: SkyControl,
  height: number?,
  speed: number?,
})
  return Sky.overheadLayer({
    image = "skies/clouds",
    height = props.height or 300,
    texel = 4.5,
    speed = props.speed or 8,
    visible = Sky.drivenBy(props.clear, { order = "skies/opening", span = 4000 }),
  })
end)

return { cloudDeck = cloudDeck }
```

Luau's checker catches neither an unknown field on a layer nor a `streak` on
`visible`. The build warns of both.

### Moving a control

A control has two verbs. Each returns steps, so a reaction body holds them
beside `wait`, sounds and screen shakes. In Luau they are called with `.`.

| Verb | Meaning |
|---|---|
| `control.set(value, { periodMs? })` | Ramp from where it stands to `value` (0 to 1) over `periodMs`. With no `periodMs`, at once. |
| `control.play({ periodMs })` | Run from 0 to 1 over `periodMs`, once, and rest at 0. A `periodMs` of 0 draws no streak. |

A step with a `value` outside 0 to 1, or a `periodMs` below 0, warns and is
dropped.

```typescript
// scripts/storm.ts
import { defineReaction, wait } from "postretro";
import { screenShake } from "postretro/ui";
import { storm, strike, tower } from "../skies/controls";

export function setupLevel(_ctx: unknown) {
  return {
    reactions: [
      defineReaction("lightning", strike.play({ periodMs: 400 })),
      defineReaction("towerFalls", { sequence: [
        tower.set(0, { periodMs: 4000 }),
        screenShake(8, 1500),
        wait(900),
        storm.set(1, { periodMs: 8000 }),
      ] }),
    ],
  };
}
```

```lua
-- scripts/storm.luau
local Postretro = require("postretro")
local Ui = require("postretro/ui")
local controls = require("skies/controls")

function setupLevel(_ctx)
  return {
    reactions = {
      Postretro.defineReaction("lightning", controls.strike.play({ periodMs = 400 })),
      Postretro.defineReaction("towerFalls", { sequence = {
        controls.tower.set(0, { periodMs = 4000 }),
        Ui.screenShake(8, 1500),
        Postretro.wait(900),
        controls.storm.set(1, { periodMs = 8000 }),
      } }),
    },
  }
end
```

How controls behave:

- A level holds the controls its skies use. Moving any other does nothing.
- A level load restores start values, but for a `seamless` seam (below). A `set`
  with no `periodMs` from `levelLoad` lands before the host's first frame, so a
  level can open dark.
- One control used by two skies moves both. One name with two `start` values
  warns, and the first stands.
- Calls in one tick build on each other: each starts from where the last left
  the control, so snapping to 1 and then fading works.
- In co-op the host owns a control's value and every player sees it. Someone
  who joins later sees the value as it stands. Drift and blinks run on each
  player's own clock and may differ.
- Every player in the level sees a whole play. One who joins after it started,
  or is still loading when `levelLoad` starts it, sees none of it. A streak
  shows one of its maps for each play.

**Seams.** Across a `seamless` [seam](level-seams.md), a control that both maps'
skies use keeps its value, with a change under way, even if the players cross
behind a loading screen after all. Any other control starts fresh, and so does
every control across a `classic` seam. Roof a `seamless` seam with something
solid: where the two maps' skies differ, one seen through it changes at the
crossing. A script step still waiting when the level changes never runs.

### The flash limiter

With the flash limiter on, no control crosses its range in under 250 ms, no
texel a control drives flashes more than three times a second, and at most
three streaks start in one. A stutter's two relightings count toward the three.
Fewer may show than you asked for: strikes that follow each other closely lose
their light on the clouds, a layer whose blink is quick cuts instead of
stuttering, and a control that drives a streak and the same layer's texels
shows fewer streaks. A slow blink is not counted: beside a control that never
rests it can add a fourth flash, so let a control settle between changes. The
limiter changes only what a player sees, never what a script set.

A blink under 500 ms runs at 500 ms, always.

### Limits and bad values

A bad value warns, names the sky, the layer and the field, and costs what this
table says. A number that is not finite is out of range everywhere.

| Value | Accepted | Otherwise |
|---|---|---|
| `height`, `texel`, `span`, `distance` | above 0 | layer dropped |
| `arc` | above 0, to 360 | layer dropped |
| `tilt` | 0 to 80 | layer dropped |
| `emissive` | 0 to 64 | clamped; not finite reads 1 |
| streak `width` | above 0, to 1 | layer dropped |
| streak `order` | at least one map | layer dropped |
| streak `color` | 0 or more | layer dropped |
| blink `share` | above 0, below 1 | layer dropped |
| blink `seconds` | 0 or more | layer dropped; under 0.5 raised to 0.5 |
| helpers on one property | up to 4 | layer dropped |
| layers in a sky | up to 16 | the nearest extras dropped |
| an image's side | up to 8192 texels | layer dropped |
| the sky's colours and `cityGlow.strength` | 0 or more | sky dropped |
| control `start` | 0 to 1 | clamped |
| `set` value | 0 to 1 | step dropped |
| `periodMs` | 0 or more | step dropped |
| controls in a level | up to 16 | the sky that passes it is dropped |
| a level's sky images, decoded | up to 32 MiB | the sky that passes it is dropped |

A missing image drops its layer. A missing or dropped sky leaves its texture
drawing its own PNG as a wall that blocks the sun.

## Fluids and swimming

A map places water and other fluids with `fluid_volume` brushes
([level design reference](level_design.md#environment-volumes-fluids-gravity-and-push)).
The volume names a fluid; the mod says what that fluid is like, and the player
descriptor says how the player swims.

```typescript
// start-script.ts
import {
  becomes, defineEntity, defineFluid, defineMod, defineReaction, defineStore, getGameState, players, read,
} from "postretro";
import type { PlayerEventParams } from "postretro";
import { onStateCrossing, playSound } from "postretro/ui";

const player = getGameState().player;

// Host-local count of each player's dives.
const swimStats = defineStore({
  dives: { type: "number", default: 0, perOwner: true },
});
const markSwimming = defineReaction("swim.markSwimming", (on: PlayerEventParams) =>
  on.player.addSlot(swimStats.dives, 1),
);
const splashSound = defineReaction("swim.splash", playSound("sfx/splash"));

export default defineMod({
  name: "MyMod",
  id: "example.my-mod",
  version: "1.0.0",
  fluids: [
    defineFluid({
      name: "water",
      viscosity: 2.0,
      viewTint: [0.1, 0.3, 0.4, 0.35],
      muffle: 0.8,
      surfaceOpacity: 0.6,
      enterSound: "sfx/splash_in",
      exitSound: "sfx/splash_out",
    }),
  ],
  entities: [
    defineEntity({
      canonicalName: "player",
      components: {
        movement: {
          // ...capsule, ground, air, fall...
          swim: {
            speed: 4.5,
            accel: 6.0,
            sinkSpeed: 0.8,
            enterDepth: 0.5,
            exitDepth: 0.35,
            fluidJumpVelocity: 9.35,
          },
        },
      },
    }),
  ],
  stores: [swimStats],
  reactions: [markSwimming, splashSound],
  // The host decides, once per player.
  playerEvents: [players().on(becomes(read(player.swimming)), [markSwimming])],
  // Feedback on your own state stays on your machine.
  crossings: [onStateCrossing(read(player.swimming), [splashSound])],
});
```

```lua
-- start-script.luau
local Postretro = require("postretro")
local UI = require("postretro/ui")
local player = Postretro.getGameState().player
local read = Postretro.read

local swimStats = Postretro.defineStore("swimStats", {
  dives = { type = "number", default = 0, perOwner = true },
})
local markSwimming = Postretro.defineReaction("swim.markSwimming", function(on)
  return on.player:addSlot(swimStats.dives, 1)
end)
local splashSound = Postretro.defineReaction("swim.splash", UI.playSound("sfx/splash"))

return Postretro.defineMod({
  name = "MyMod",
  id = "example.my-mod",
  version = "1.0.0",
  fluids = {
    Postretro.defineFluid({
      name = "water",
      viscosity = 2.0,
      viewTint = { 0.1, 0.3, 0.4, 0.35 },
      muffle = 0.8,
      surfaceOpacity = 0.6,
      enterSound = "sfx/splash_in",
      exitSound = "sfx/splash_out",
    }),
  },
  -- entities: the same `movement.swim` block, with `=` for `:`.
  stores = { swimStats },
  reactions = { markSwimming, splashSound },
  playerEvents = { Postretro.players():on(Postretro.becomes(read(player.swimming)), { markSwimming }) },
  crossings = { UI.onStateCrossing(read(player.swimming), { splashSound }) },
})
```

### `defineFluid`

Declare fluids under the manifest's `fluids` array. A `fluid_volume` names one
through its `fluid` key. Each field is checked when the mod loads:

| Field | Type | Range | What it does |
|---|---|---|---|
| `name` | string | non-empty | The name a map's `fluid_volume` uses. |
| `viscosity` | number | `≥ 0` | Drag while swimming, per second. Higher is thicker: speed bleeds off faster, and a current drifts a swimmer at about push ÷ viscosity. |
| `viewTint` | `[r, g, b, strength]` | each `0`–`1` | Full-screen tint while the camera is inside the fluid. `strength` `0` is no tint. |
| `muffle` | number | `0`–`1` | Low-pass on world sounds while the camera is inside. `0` is none, `1` the most. Music and UI sounds are never muffled. |
| `surfaceOpacity` | number | `0`–`1` | How opaque the fluid's surface draws. |
| `surfaceReflectivity` | number | `0`–`50`, optional | How strongly the surface reflects the room around it, strongest at a glancing view and faintest looking straight down. `0` reflects nothing, `1` is water (the default when left out), about `2` reads as glass, about `10` as wet polished stone, and `50` is a mirror at every angle. Opacity never dims the reflection: a clear fluid still mirrors fully at a glancing view. |
| `status` | status handle | optional | Applied every tick to each player whose body is in this fluid at any depth, as `fluid.<name>`; a handle of a status `defineMod` does not register fails the load. See [Statuses](#statuses). |
| `enterSound` | sound key | optional | Plays when the player starts swimming in this fluid. |
| `exitSound` | sound key | optional | Plays when the player stops swimming in this fluid. |
| `fogDistance` | metres | above `0`, optional | How far you see into the fluid from outside it: at this depth of view 95% of what lies beyond is hidden. Leave it out for a clear fluid. Never applies to the view from inside, which `viewTint` alone covers. |
| `fogColor` | `[r, g, b]` | each `0`–`1`, optional | The murk's colour, picked like `viewTint`'s rgb; the engine lights it with the surface's own lighting. Leave it out to use `viewTint`'s rgb. |
| `wavePeriod` | seconds | `≥ 6`, optional | Turns on a slow surface wave: seconds per cycle of an average crest. Leave it out for no wave. |
| `waveAmplitude` | texels | `0`–`16`, optional | How far the wave shifts the surface texture sideways at its peak. `0` is no wave; leave it out for `8`. |
| `waveLength` | texels: a number or `[min, max]` | above `0`, min ≤ max, max ≤ `128`, min ≥ 8 × `waveAmplitude`; optional | Crest to crest. One number `L` means every crest is `L` long; a `[min, max]` range gives each crest its own length within it. The minimum must be at least 8 × `waveAmplitude`, the default `8` included. Leave it out for `[64, 80]` at the default amplitude; in general `[max(48, 8A), max(80, 8A)]` for amplitude `A`. |

The wave fields count the face's texture texels at its texture scale, so
swapping a 64 px texture for a 128 px one keeps the wave's size, and a face at a
finer scale carries a finer wave. The surface stays flat: the wave slides the
texture's pixels sideways in whole-texel steps. In Luau a range is a positional table:
`waveLength = { 48, 80 }`; a keyed `{ min = 48, max = 80 }` is rejected.

```typescript
defineFluid({
  name: "canal",
  viscosity: 2.0,
  viewTint: [0.1, 0.3, 0.4, 0.35],
  muffle: 0.8,
  surfaceOpacity: 0.75,
  fogDistance: 1.0, // walls show near the surface; the floor 1 m down is hidden
  fogColor: [0.08, 0.2, 0.16],
  wavePeriod: 63,
  waveAmplitude: 6,
  waveLength: [48, 80],
}),
```

A `surfaceOpacity` of `0` with a `fogDistance` draws the murk alone, and with a
`surfaceReflectivity` above `0` it draws the reflection alone wherever the map
gives the water a reflection.

A field out of range, an unknown field, or a second fluid with a name already
declared rejects that one declaration, with a warning naming the field. The
first declaration of a name stands, and the rest of the manifest loads. The
`fluids` array holds at most 4,096 entries, holes included; a longer one, or a
value that is not an array, declares no fluids, with one warning. A
`fluid_volume` naming a fluid the mod does not declare loads dry, with a
warning.

**In co-op,** everyone swims by the host's fluids: the host's `viscosity`
drives movement on every machine. The tint, muffle, surface opacity,
reflectivity, fog, wave and sounds come from each machine's own declaration of
that name, the way sound keys do, so a player whose mod lacks the fluid still
swims in it but sees no tint. Fluid declarations do not affect who can join.

### `movement.swim`

Add a `swim` block to the player descriptor's `movement` to let the player swim.
Without one the player cannot swim and walks along the bottom of any fluid,
which suits a wade-only game; loading a level with fluids for such a player
logs one warning. Every field but `fluidJumpVelocity` is required:

| Field | Units | Range | What it does |
|---|---|---|---|
| `speed` | m/s | `≥ 0` | Target swim speed. |
| `accel` | m/s² | `≥ 0` | How fast the swimmer reaches that speed. |
| `sinkSpeed` | m/s | `≥ 0` | Drift with no up or down input, at the default level gravity (−20.32 m/s²). It scales with the local gravity: half gravity sinks at half speed, a weightless pool floats, and a pool whose gravity pulls up rises. |
| `enterDepth` | fraction | above `0`, up to `1` | How much of the body, feet to head, must be in the fluid to start swimming. |
| `exitDepth` | fraction | above `0`, below `enterDepth` | Swimming stops once immersion falls below this. The gap keeps a swimmer treading at the surface from flickering in and out. |
| `fluidJumpVelocity` | m/s | above `0`, optional | Upward speed of a jump out of the fluid. Leave it out for no fluid jump: jump at the surface then only treads, and the player leaves the water by wading out or, with a [`movement.vault`](#movementvault) block, by climbing out. |

A swim block with a missing required field, a field that is not a number, a field out of
range, or `exitDepth` at or above `enterDepth` is dropped with a warning naming
the field (for example `movement.swim.exitDepth`). The rest of the descriptor
and the mod still load, and the player wades, as if the descriptor had no
`swim` block.

How swimming plays:

- **Entering.** Reaching `enterDepth` starts swimming from any state. A
  crouching, sliding or dashing player stands up as they start swimming, when
  there is headroom.
- **Steering.** The swimmer moves toward where they look. Jump swims up and
  crouch swims down. The fluid's `viscosity` is the drag.
- **Jumping out.** Pressing jump while swimming, with the eye above the
  surface, sets the upward speed to `fluidJumpVelocity` and ends the swim, with
  no ground needed. It fires only when the jump would rise far enough for
  immersion to drop below `exitDepth`: its height under the local gravity and
  any upward or downward push, with headroom above the player for that rise.
  Otherwise jump at the surface does nothing; tune `fluidJumpVelocity` high
  enough for the gravity and currents your fluids sit in. A jump never fires
  on the tick swimming starts. Swimming cannot start again until immersion has
  dropped below `exitDepth`, so the jump is never cancelled by the water it
  leaves. Fully under the surface, jump only swims up.
- **Currents.** A `push_volume` over the fluid pushes swimmers along.
- **Maps cannot change swim tuning.** It belongs to the descriptor.

Starting and stopping a swim fire the reserved `swim_started` and `swim_ended`
addresses, and play the fluid's `enterSound` and `exitSound`.

### `movement.vault`

Add a `vault` block to the player descriptor's `movement` to let the player
climb onto ledges, from the air or out of a fluid. Without one the player
never vaults.

```typescript
movement: {
  // ...capsule, ground, air, fall...
  vault: {
    maxHeight: 1.6,
    swimMaxHeight: 0.9,
    durationMs: 320,
    from: { air: "auto", swim: "auto" },
    allowFire: false,
  },
},
```

```lua
vault = {
  maxHeight = 1.6,
  swimMaxHeight = 0.9,
  durationMs = 320,
  from = { air = "auto", swim = "auto" },
  allowFire = false,
},
```

| Field | Units | Range | What it does |
|---|---|---|---|
| `maxHeight` | m | more than 0.01 above `ground.stepHeight` | Highest ledge top a vault reaches from the ground or the air, measured from the feet. Anything the player can step up stays a step. |
| `swimMaxHeight` | m | above `0` | Highest ledge top a vault reaches out of a fluid, measured from the fluid's surface, so pool edges tune apart from land ledges. |
| `durationMs` | ms | above `0` | Time from starting the climb to standing on the top, rounded up to whole simulation ticks. |
| `from` | object | optional | Where a vault may start, each place naming what starts it. Defaults to `{ air: "auto", swim: "auto" }`. |
| `allowFire` | boolean | optional | Whether the player may start firing while climbing. Defaults to `false`. With it on, a [camera pose](#camera-pose) moves the crosshair off the shot line during the climb. |

The places in `from` are `air` (in the air, walking or dashing), `ground` (on
the ground, walking or dashing) and `swim` (swimming with the eye above the
surface). Each takes `"auto"`, which climbs when the player moves into a ledge
within reach, or `"jump"`, which climbs when jump is held or was pressed just
before reaching it. A place left out cannot vault, and a `from` you write
replaces the default whole: `from: { ground: "jump" }` vaults only with a jump
from standing. Crouching and sliding never vault.

A vault block with a missing required field, a field of the wrong type, a value
out of range, a place other than `air`, `ground` or `swim`, or a trigger other
than `"auto"` or `"jump"` is dropped with a warning naming the field (for
example `movement.vault.from.air`). The rest of the descriptor and the mod
still load, and the player cannot vault.

How vaulting plays:

- **Reach.** The ledge's top must be within reach, with room for the standing
  player on it. Ledges at or below the step-up height are steps, not vaults.
- **The climb.** The player rises, and starts moving over the lip while the
  rise is finishing, as soon as the body clears it, along a path the engine
  checked is clear. The move onto the top speeds up to the speed the player had
  when the climb started and stands them on the top after `durationMs`, still
  moving at that speed. Dash, jump and crouch do nothing until it ends. A climb that is blocked part way, or whose ledge stops
  existing, ends at once and the player falls.
- **Moving ledges.** A ledge on a moving platform is climbed where it is when
  the climb ends, and the player ends standing on the platform.
- **Out of the water.** With `swim` in `from`, a swimmer with the eye above the
  surface climbs out of a pool at an edge within `swimMaxHeight`. At such an
  edge the climb wins over `fluidJumpVelocity`'s jump; elsewhere jump at the
  surface behaves as before. Swimming cannot restart until the player is clear
  of the water.
- **Firing.** With `allowFire` false, firing cannot start during a climb, and
  a burst already firing stops when the climb starts. Holding the trigger
  through the climb fires again once it ends. A charge stops too, unless its
  weapon action sets `charge.interruptedBy.vault: false`: it then keeps
  charging, and a release during the climb fires once it ends (see
  [What interrupts a charge](#what-interrupts-a-charge)). With `allowFire`
  true, shots follow the player's aim, so a [camera pose](#camera-pose) on the
  climb puts the crosshair off the shot line while it lasts.
- **Maps cannot change vault tuning.** It belongs to the descriptor.

Starting and finishing a climb fire the reserved `vault_started` and
`vault_ended` addresses. `viewFeel.impulse.states.vault` adds a camera kick on
either edge, and [`viewFeel.pose.vault`](#camera-pose) holds a camera pose
through the climb. A climb cut short by the player's death ends without
`vault_ended`, so a reaction that pairs the two (a looping climb sound, say)
should also stop on `playerDied`. A descriptor hot reload does the same but
fires no `playerDied`; it is a development-time event, so a paired reaction may
stay started until the next climb after one.

### The readonly `player.swimming` and `player.immersion` slots

| Slot | Type | Meaning |
|---|---|---|
| `player.swimming` | `boolean` | True while the player is swimming. |
| `player.immersion` | `number`, `0`–`1` | How much of the player's body, feet to head, is in a fluid. It reads while wading too, before the player swims. `0` when dry. |

Both are engine-owned and readonly. They are per-player: the host has one value
for each player, and each client sees only its own player's values.

- **A plain read means your player.** A HUD bind, `bindState`, or a local
  `onStateCrossing` reads the player on that machine.
- **In a player event's condition, a read means the player being checked.**
  `players().on(becomes(read(player.swimming)), …)` fires on the host once for
  each player who starts swimming, and `ceases(…)` once for each who stops.
- **In a reaction a player event fires, read with `byPlayer(on.player)`:**
  `read(player.immersion.byPlayer(on.player))`.
- **Own-state feedback is a local crossing.** A splash sound or an
  underwater HUD for a player's own swim is
  `onStateCrossing(read(player.swimming), […])`. It runs on each machine, for
  that machine's player, with no round trip to the host.

### Drowning and air meters

The engine has no air supply and no fluid damage. A mod builds them from the
pieces above:

- **Hurt a player who goes under.** A player event decided on the host:

  ```typescript
  const gasp = defineReaction("air.gasp", (on: PlayerEventParams) => on.player.damage(5));
  // In the manifest:
  playerEvents: [players().on(becomes(read(player.immersion).ge(1)), [gasp])],
  ```

  It fires each time a player's head goes fully under.
- **A fluid that burns.** Put a `trigger_volume` on the same brush as the
  `fluid_volume` and damage its activators from its enter event (see
  [Trigger events](#trigger-events)).
- **Warn the player locally.** `onStateCrossing(read(player.immersion).ge(1), [holdBreath])`
  plays a vignette or sound on the submerged player's own machine.

A countdown that drains each player's air over time is not buildable yet: it
needs a per-player slot with `accumulate`, and `defineStore` rejects
`perOwner` together with `accumulate`.

## Input commands and the `input` block

Players act through a closed set of engine **commands**, each with a stable
ID: `move_forward`, `jump`, `dash`, `shoot`, `nav_confirm`, `nav_cancel`,
`nav_menu`, and the rest (the `CommandId` type lists all of them). Mods cannot
add commands. Every command has engine default bindings for keyboard and mouse
and for gamepad, and the player can rebind any of them in the engine's
controls panel (see *The controls panel* below).

A mod adjusts commands through the optional `input` block of its manifest.
`configureCommand(command, settings)` builds one entry: the command it
configures, and that command's default bindings and controls-panel
presentation. The command already exists; the call only configures it. Call
it from any file, beside the content that needs the setting, and list the
results in `input.commands`:

```typescript
// weapons/attack-modes.ts — beside the content that needs it
import { configureCommand } from "postretro";
export const altFireHidden = configureCommand("alt_fire", { show: false }); // force-hide a derived-relevant command

// input.ts
import { configureCommand } from "postretro";
export const dash = configureCommand("dash", {
  label: "Dash", category: "MOVEMENT", order: 31,
  keyboardMouse: [{ input: "ShiftLeft", activator: "tap", threshold: 0.2 }],
  gamepad: [{ input: "left_stick_press", activator: "tap", threshold: 0.2 }],
});
export const jump = configureCommand("jump", { label: "Jump", category: "MOVEMENT", order: 20 });

// start-script.ts
import { defineMod } from "postretro";
import { dash, jump } from "./input";
import { altFireHidden } from "./weapons/attack-modes";
export default defineMod({
  name: "Neon", id: "acme.neon", version: "1.0.0",
  input: {
    commands: [jump, dash, altFireHidden],
    glyphs: { keyboardMouse: "ui/glyphs/kbm", xbox: "ui/glyphs/xbox",
              playstation: "ui/glyphs/ps", nintendo: "ui/glyphs/nx" },  // asset = <dir>/<input>
  },
});
```

```lua
local Postretro = require("postretro")
local altFireHidden = Postretro.configureCommand("alt_fire", { show = false })
local dash = Postretro.configureCommand("dash", {
  label = "Dash", category = "MOVEMENT", order = 31,
  keyboardMouse = { { input = "ShiftLeft", activator = "tap", threshold = 0.2 } },
  gamepad = { { input = "left_stick_press", activator = "tap", threshold = 0.2 } },
})
local jump = Postretro.configureCommand("jump", { label = "Jump", category = "MOVEMENT", order = 20 })

return Postretro.defineMod({
  name = "Neon", id = "acme.neon", version = "1.0.0",
  input = {
    commands = { jump, dash, altFireHidden },
    glyphs = { keyboardMouse = "ui/glyphs/kbm", xbox = "ui/glyphs/xbox",
               playstation = "ui/glyphs/ps", nintendo = "ui/glyphs/nx" },
  },
})
```

The `commands` field is itself optional. Both SDKs type `configureCommand`'s
first argument as `CommandId`, so a misspelled command is a type error in an
editor that reads the SDK types, in TypeScript and in Luau. The call is pure:
it returns the entry and registers nothing, so a result you never list
configures nothing. An entry is a plain object, `{ command, ...settings }`, so
you can also write one directly.

**List order is manifest order**, in both languages. Of two entries that
conflict, the later one loses the input (see *Validation*), and controls-panel
rows with equal `order` list in list order. An override counts at its
command's first place in the list (below).

**Listing a command again overrides it.** The later entry replaces the earlier
one whole, in the earlier one's place in the list, so a base list can be
extended with overrides (`[...baseCommands, configureCommand("dash", { … })]`).
Settings only the earlier entry carried do not survive: a device class the
later entry leaves out keeps the engine default. The engine logs one info
line, not a warning, for each command listed more than once, naming its
entries and the one that applies. A defect in a replaced entry stays visible:
its own problems, and any conflict or other cross-command problem the list had
before its overrides, log at info level, marking the entry as replaced.

**Per command**, every setting is optional:

- `label`, `category`, `order` — how the controls panel lists the command.
  Rows group by category and sort by `order`, then by list order. Without a
  label the panel shows the command ID in words.
- `keyboardMouse`, `gamepad` — the default bindings for that device class. A
  list replaces the engine default; an empty list leaves the command unbound
  there; leaving the field out keeps the engine default.
- `show` — `true` lists and binds the command, `false` hides and unbinds it,
  overriding what the engine derives from the mod's data. The engine ignores
  `show` (with a warning) on every UI command and on the dev-only `move_up`
  and `move_down`.

**Inputs** are named as strings:

- Keys use W3C `KeyboardEvent.code` names: `KeyW`, `Digit1`, `ShiftLeft`,
  `Space`, `ArrowUp`, `Escape`.
- Mouse inputs: `mouse_left`, `mouse_right`, `mouse_middle`, `mouse_back`,
  `mouse_forward`, `wheel_up`, `wheel_down`, and the axes `mouse_x`, `mouse_y`.
- Gamepad inputs name positions, not letters: `south`, `east`, `west`, `north`,
  `left_shoulder`, `right_shoulder`, `left_trigger`, `right_trigger`,
  `select`, `start`, `left_stick_press`, `right_stick_press`, `dpad_up` …
  `dpad_right`, stick halves `left_stick_up` … `right_stick_right`, and the
  whole axes `left_stick_x` … `right_stick_y`.

Whole axes bind only to analog commands (`look_x`, `look_y`); every other
command takes keys, buttons and stick halves. A stick half on a movement
command carries how far the stick is pushed.

**Activators** say when a binding fires: `press` (the default), `release`,
`tap` (released within `threshold` seconds), or `hold` (still down after
`threshold`). `threshold` defaults to 0.2 s, is clamped to 0.05–5 s, and
scales with the player's HOLD TIMING accessibility setting. One key may carry a tap and a hold for two
commands, as Shift does above; the engine resolves which fired. A `press` of
`assist` may join them (see *Assisting a teammate*). `shoot`,
`alt_fire`, `quick_melee` and analog commands accept only `press`; `sprint`, `crouch`, and
the movement commands (`move_forward`, `move_back`, `move_left`,
`move_right`) accept `press` and `hold`. A movement `hold` moves only once
its threshold passes.

**Relevance.** A command the mod's data never uses — `dash` with no movement
descriptor carrying dash, `reload` with no magazine weapon — is unbound,
missing from the controls panel, never part of a conflict, and draws no glyph.
`show` overrides that. `assist` is relevant while any player descriptor
declares an `assistable` life state, and in co-op while the installed host
tuning declares one; its engine default is `press` on `KeyE`
and gamepad `west` (see *Assisting a teammate*). The attack-mode cycle commands are
relevant while any weapon, NPC weapons included, lists two or more modes, and
`select_attack_mode_N` while any lists N or more; `alt_fire` is relevant while
a weapon or mode has a secondary activation or an alt-fire route that can
act (see [Attack modes](#attack-modes)). `quick_melee` is relevant while a
player descriptor with an `inventory` leaves its `quickMelee` on, which it is by
default, or while any weapon names one. The engine gives it no default input, so
[bind it yourself](#quick-melee). `trade_wieldable` is relevant while any weapon
has a `touchable` block. It takes the weapon in reach nearest the player's line of
sight and, when no slot is free, puts down the one they hold, whatever
`inventory.whenFull` says. It never works a trigger or a seam. The engine gives it
no default input either: see [Hold to trade](#hold-to-trade).

**Validation.** Each command and device class is checked on its own.
`commands` must be a list: anything else, the retired object keyed by command
ID included, is reported and no author commands apply. So is a list longer
than 4096 entries, and in Luau a table with any key other than a whole number
from 1. A block holding more than 65,536 values in all, as when many entries
share one long binding list, is ignored with one warning. An entry that is not
an object, or has no `command` string, is reported naming its position in the
list (`entry 2`) and skipped; so is a hole (a JS `undefined` or `null`, or a
Luau `nil`), once for each run of holes. A trailing `nil` in a Luau list is invisible to the engine, so only a
trailing `undefined` is reported. A binding that is not an object
with an `input` string, an unknown command ID, an unknown input name, an
activator the command refuses, a `threshold` that is not a positive finite
number, an activator other than `press` on a wheel notch, a `tap` whose
`threshold` runs past a `hold`'s on the same input (any command's),
two of the block's bindings that conflict, or defaults that would leave
`nav_confirm`, `nav_cancel` or `nav_menu` unbound are each reported at load.
In every case but a conflict, that command's class falls back to the engine
default. For a conflict, the later entry in list order is unbound on that
input and the earlier one keeps it; an override ranks at its command's first
entry. A binding that
takes the default input `nav_confirm`, `nav_cancel` or `nav_menu` needs is
unbound on that input too: `use` on `start` would leave the pause menu with no
gamepad button, so `use` loses `start` and the menu keeps it. This holds with
the player's confirm/cancel swap off and on: with it on, `nav_cancel`'s gamepad
bindings drive confirm, which conflicts with `nav_menu`, so `nav_cancel` on
`start` is unbound there too. Conflicts are checked per context: `south` on both `jump` and `nav_confirm` is fine, since
one acts in play and the other in menus. `nav_menu` opens the pause menu from
play, so it conflicts with gameplay commands too; on one input with
`nav_cancel` it does not.

**Glyph art** is optional. For each device family, `glyphs` names a directory
under the mod root holding one PNG per input name: `ui/glyphs/xbox/south.png`,
`ui/glyphs/kbm/KeyW.png`. See the `glyph` widget below.

**Player bindings** are saved per game, under the mod's `id`, and only where
the player changed something. A player binding wins over a later change to the
mod's defaults; the controls panel flags a command whose new default lost that
way. The one exception is the guard: if saved bindings would leave
`nav_confirm`, `nav_cancel` or `nav_menu` unbound on a device, that command
gets its default back and the player binding holding it is flagged instead.

The player's options also include gamepad look speed and dead zone, gamepad
invert Y, hold or toggle sprint, and a confirm/cancel swap for pads with
confirm on the right. Mods read them as `options.gamepadLookSensitivity`,
`options.gamepadLookDeadZone`, `options.gamepadInvertY`, `options.sprintMode`
and `options.swapConfirmCancel`, and may offer them in their own menus.

### The action key

E on a keyboard, and the west button on a gamepad, is the key for everything in
reach. Two commands share it by default: `assist`, which revives, and `use`, which
does the rest.

**What a press does.** It does the first of these that applies, and only that one:

1. **Revive a teammate** in reach who is down. Hold the key until it is done. The
   revive starts as the key goes down, not after a hold, so it takes exactly the
   state's `holdMs`.
2. **Take, buy or trade for an item** in reach. Of several it takes the one nearest
   the centre of the player's view, and passes over any that would change nothing.
3. **Use a switch or a use-activated trigger or level seam** the player stands in.

Three things bend that order:

- **An item for sale that the player looks at comes before every free item.** "Looks
  at" means within 20 degrees of the centre of the view. That press buys it or does
  nothing. It never falls through to a free item or a switch, so a player short of
  cash cannot open a door by mistake. A player who looks further away than that
  cannot buy it.
- **A trade waits.** With full weapon slots and `whenFull: "trade"`, a weapon that
  would cost the one in hand comes after a switch, trigger or seam in reach.
- **The press decides.** What it chose stays until the key is let go. A teammate who
  goes down while the key is held needs a new press.

In a [life state](#player-life-states) with `touch: false` a player takes no items,
and in one with `use: false` they work no switches and revive nobody. An `auto` item
needs no key.

To show what the key would do, bind a prompt to
[`player.action`](#what-the-next-press-would-do).

#### Giving revive its own key

A mod can move `assist` off the shared key. A player can do the same in the controls
panel.

```typescript
import { configureCommand } from "postretro";

export const revive = configureCommand("assist", {
  label: "Revive teammate", category: "COMBAT", order: 45,
  keyboardMouse: [{ input: "KeyF" }],
  gamepad: [{ input: "dpad_down" }],
});
```

```lua
local revive = Postretro.configureCommand("assist", {
  label = "Revive teammate", category = "COMBAT", order = 45,
  keyboardMouse = { { input = "KeyF" } },
  gamepad = { { input = "dpad_down" } },
})
```

List it in `defineMod({ input: { commands: [revive] } })`. E then takes items and
works switches beside a downed teammate too. On its own key a revive also starts for
a player who was already holding the key as they arrived.

#### Hold to trade

To tap for what fits and hold to swap weapons, bind `trade_wieldable` to the same key
as a long hold:

```typescript
import { configureCommand } from "postretro";

export const trade = configureCommand("trade_wieldable", {
  label: "Trade weapon", category: "COMBAT", order: 46,
  keyboardMouse: [{ input: "KeyE", activator: "hold", threshold: 1 }],
  gamepad: [{ input: "west", activator: "hold", threshold: 1 }],
});
```

```lua
local trade = Postretro.configureCommand("trade_wieldable", {
  label = "Trade weapon", category = "COMBAT", order = 46,
  keyboardMouse = { { input = "KeyE", activator = "hold", threshold = 1 } },
  gamepad = { { input = "west", activator = "hold", threshold = 1 } },
})
```

The tap acts as the key goes down. The trade follows once the key has been down for a
second. Beside a downed teammate the key revives and never trades. Leave
`inventory.whenFull` at `"leave"`, or the tap trades as well.

## Operable UI

The UI is operable: a closed nav-intent vocabulary, focusable
interactive widgets, a slot-write reaction, and an engine-owned interaction-mode
slot. The whole surface is keyboard-, mouse-, and gamepad-interchangeable — the
same widget reacts to a gamepad confirm, an Enter key, or a mouse click.

### Nav intents

Navigation reads the player's bindings for the UI commands, so a player who
rebinds `nav_down` to the right stick navigates menus with it. Each intent has a
stable `nav.*` wire name UI authors reference in `capturesNav` and focus
policy. The `NavIntent` type (template-literal in TS, string union in Luau)
constrains those strings so a typo is a compile error. Default bindings:

| Intent | Wire name | Keyboard | Gamepad |
|--------|-----------|----------|---------|
| Up / Down / Left / Right | `nav.up` … `nav.right` | Arrow keys | D-pad, left stick |
| Next / Prev | `nav.next` / `nav.prev` | Tab / — | — |
| Tab next / prev | `nav.tabNext` / `nav.tabPrev` | E / Q | Right / left shoulder |
| Confirm | `nav.confirm` | Enter | South (A / Cross) |
| Cancel | `nav.cancel` | Escape *(inside a capturing tree)* | East (B / Circle) |
| Menu | `nav.menu` | Escape *(from gameplay)* | Start |
| Options | `nav.options` | — | Select / Back |

Escape is context-sensitive: from gameplay it is `nav.menu` (opens a menu); inside
a capturing UI tree it is `nav.cancel` (backs out). A stick produces one
directional intent per push past its dead zone (a flick to the opposite direction
re-fires); holding a direction repeats on a delay→interval timer, not per frame.
In a tree with no tablist, the tab intents step Next and Prev.

#### The `NavIntent` type

The nav vocabulary is **closed** — those twelve `nav.*` wire names and no others.
Wherever an author names a nav intent (a `slider`'s `capturesNav`, a
`focusNeighbors` direction key), the value is typed `NavIntent` so a misspelled
wire name is a compile error rather than a silently-ignored field at load.

The type is spelled to fit each runtime's idiom; both constrain to the identical
closed set:

```typescript
// TypeScript — a template-literal type. The `nav.` prefix is part of the type,
// so `"nav.up"` checks and `"up"` / `"nav.upp"` do not.
type NavDirection = "up" | "down" | "left" | "right";
type NavIntent =
  | `nav.${NavDirection}`
  | "nav.next" | "nav.prev"
  | "nav.tabNext" | "nav.tabPrev"
  | "nav.confirm" | "nav.cancel" | "nav.menu" | "nav.options";
```

```lua
-- Luau — a string-literal union (Luau has no template-literal types). Same
-- closed set, spelled out.
type NavIntent =
  "nav.up" | "nav.down" | "nav.left" | "nav.right"
  | "nav.next" | "nav.prev"
  | "nav.tabNext" | "nav.tabPrev"
  | "nav.confirm" | "nav.cancel" | "nav.menu" | "nav.options"
```

> **Status — documented, deferred as implementation.** The `NavIntent` *type*
> is the authoring contract above; today `capturesNav` / `focusNeighbors` accept
> the wider `string` in the emitted typedefs, and a typo degrades at load
> (an unknown nav wire name is logged and the field is skipped). Narrowing the
> emitted prop types to `NavIntent` is a later pass — the wire names and the
> closed set are frozen by this table, so author code written against the union
> above stays correct when the narrowing lands.

### Focus and repeat props

Focusable widgets (`button`, `slider`) form a focus ring the player moves with
directional nav. Directional nav resolves geometrically against the laid-out
rects; authored `focusNeighbors` (a `{ "nav.up": "<id>", … }` map) override the
geometric pick per direction. A tree's `initialFocus` names the node focus starts
on when the tree becomes the top of the modal stack. When a tree pushed above
closes, focus returns to the control it left; set `restoreOnReturn: false` on the
`Tree` to land on `initialFocus` instead. A fresh push always lands on
`initialFocus`, so a reopened confirmation starts on its safe choice. Held
directional nav repeats on a delay-then-interval timer (400 ms, then every
100 ms, unless a container's `focus` policy authors its own `repeat`), so a held
stick or arrow steps focus steadily, and a held slider steps its value and
speeds up the longer it is held.

**Nested groups.** A container with a `focus` policy inside another one is a
nested group. A direction its own group cannot answer continues in the
enclosing group, where the nested group counts as one candidate by its bounds;
entering it lands on the member last focused there, else its first. A
`linear` group answers only its own axis (a `VStack` steps up and down, an
`HStack` left and right), except the outermost group, which answers both so a
menu with no enclosing group steps on either axis. Next and Prev stay within the group, and
`focusNeighbors` still overrides everything.

**Tabs.** Give a container `role: "tablist"` and its buttons `role: "tab"` with
a `selected` predicate. The bumpers (`nav.tabNext` / `nav.tabPrev`) activate
the adjacent tab, wrapping, and move focus to it, from anywhere in the tree.
Make the strip its own wrapping linear group so Right on the last tab wraps
and Down enters the panel below:

```typescript
HStack({ role: "tablist", focus: { policy: "linear", wrap: true } }, tabButtons);
```

**Scrolling.** `scroll: { maxHeight }` on a `VStack` or `Grid` sizes the
container to its content up to `maxHeight`, then clips and scrolls vertically.
Focus moving outside the viewport scrolls it into view by the least distance,
and the pointer wheel scrolls the container under the cursor. `scroll` opens
no focus group: its children belong to the enclosing group unless the
container also declares `focus`. On an `HStack` it is reported and ignored.

```typescript
VStack({ scroll: { maxHeight: 320 }, focus: { policy: "linear" } }, levelButtons);
```

The clip follows the container's edge on all four sides. Italic letters lean past
the width their text is laid out at, so give a scroll container that holds italic
text some `padding`, or its last letter can be cut off.

### Interactive widgets

- **`button`** — `{ kind: "button", id, label, onPress, disabled?, focusNeighbors? }`.
  Focusable. Activation (a focus-engine confirm **or** a pointer click) resolves
  `onPress` the same way. Ordinary names fire through the named-reaction registry.
  A transaction or a player request is [asked of the host](#asking-the-host).
  Reserved `ui.*` actions, such as `CLOSE_DIALOG_ACTION`, are handled by the
  engine before named-reaction dispatch. `id` is required (activation resolves
  the focused node id back to `onPress`). While `disabled` is true, no device
  can move focus to the button or press it. Give it `true`, `false` or a
  [Bool expression](#expressions-in-widgets). A slider takes `disabled` too. See
  [What a button may run](#what-a-button-may-run).
- **`slider`** — `{ kind: "slider", id, label, bind, min, max, step, capturesNav?, focusNeighbors? }`.
  Focusable. Pressing the track with the left mouse button sets the value there,
  and dragging keeps adjusting it until release. For keyboard and gamepad, list
  the nav names the slider takes in `capturesNav`, an **array** (e.g.
  `["nav.left", "nav.right"]`, not a bool): right and up step the value up, left
  and down step it down, and focus stays on the slider. Without it, only a mouse
  can change the value. Every device lands on the same values: `min` plus whole
  steps, and always `max` at the end of the track. With `step: 0`, the mouse sets
  any value in the range and nav changes nothing. Each change is written to the
  bound slot as `setState` would write it (applied on the next frame). `bind` is
  `{ slot, tween? }`. A slider bound to a local cell displays it, but input
  cannot change it.
- **`bar`** — `{ kind: "bar", bind, max, fill, background, id?, styleRanges? }`.
  Passive (not focusable). Renders a `background` quad with a `fill` quad whose
  width is `value/max` clamped to `[0, 1]`. On a bar, `styleRanges` recolors the
  fill from the displayed fill fraction, so normalized health bands use
  `styleRanges.max = 1.0`. Horizontal only in v1.
- **`ring`** — `{ kind: "ring", diameter, radius, thickness, fill, startAngle?, sweep?, track?, id? }`.
  Passive annulus or arc. Angles are degrees: `0°` is 12 o'clock and increases
  clockwise. `diameter` fixes its layout box; each
  geometric property is either a literal or a bound state/local value read 1:1
  in that property's own units (px for `radius`/`thickness`, degrees for
  `startAngle`/`sweep`). It performs no value mapping. A cooldown arc or
  bullet-spread crosshair therefore awaits the successor
  **UI-computed-bindings (Behavior IR)** spec; spread also needs a gameplay
  producer that does not exist yet. Until then, any bound source must already
  provide the desired px or degree value.

- **`glyph`** — `{ kind: "glyph", command, id?, visibleWhen? }`, built with
  `Glyph({ command })`. Passive. Draws the glyph for a command on the device
  the player last used: the mod's art for the input bound to it (see *Glyph
  art* above), else that input's label (`east` draws "EAST", `KeyW` draws
  "W"), and nothing when the command is unbound
  on that device or irrelevant. It follows the player's rebinding and the
  confirm/cancel swap with no extra authoring. A pad with Sony's vendor id
  draws `playstation` art, Nintendo's draws `nintendo`, any other `xbox`.

  ```typescript
  HStack({ gap: 8 }, [Glyph({ command: "nav_confirm" }), Text({ content: "SELECT" })]);
  ```

### `updateState`

`updateState(ref, value)` is a pure SDK helper that emits the existing `setState`
system reaction body for a **writable** state reference. It writes game state, so
it lives in the core `postretro` module, not `postretro/ui`: import it from
`postretro` in TypeScript, and in Luau call `require("postretro").updateState` or
the bare global `updateState`. It is **readonly-gated**
at runtime: a write to a readonly slot (e.g. the
engine-owned `player.health`, `input.mode`) logs a warning and no-ops; an
engine-owned but writable slot, or any mod-declared writable slot, is a valid
target when it has global cardinality. Per-owner slots require an owner-addressed
write and reject `updateState`. The value is coerced to the slot's declared type (number / boolean /
string / number array) with the same range/enum validation a script store write
applies. This is the path a `slider` takes to publish its new value, whether nav
stepped it or the mouse dragged it.

```typescript
import { defineMod, defineReaction, defineStore, updateState } from "postretro";

const options = defineStore({
  master: { type: "number", default: 1, range: [0, 1] },
});

export default defineMod({
  name: "MyMod",
  id: "example.my-mod",
  version: "1.0.0",
  stores: [options],
});

defineReaction("resetVolume", updateState(options.master, 1));
```

### Text-edit reactions and the `ui.textEntry` slot

`appendText(ref, text)`, `backspaceText(ref)`, and `clearText(ref)` are system
reactions that edit the current **string** value of a **writable** state reference at
the game-logic stage. They share `setState`'s **readonly gate**: a write to a
readonly slot logs a warning and no-ops. `backspaceText` pops one `char` (one Unicode scalar value), so it never splits
a UTF-8 sequence but does not segment grapheme clusters; an empty value is a
**silent no-op** (no warning, no write).

`ui.textEntry` is the engine-declared, **writable** String slot these reactions
target by default — the shared text-edit surface both the hardware-keyboard path
and the on-screen-keyboard asset drive. It defaults to an empty string and is a
valid `setState`/text-edit target (unlike the readonly engine slots).

### Text entry end-to-end (the on-screen keyboard)

Text entry is the gamepad accessibility accommodation: the engine ships an
on-screen keyboard (a capturing modal, registered under the name `keyboard`),
built entirely from `button`/`grid`/`focus: "spatial"` primitives plus the
text-edit reactions above. A player types either on the **hardware keyboard**
(routed straight into `ui.textEntry`) or on the **on-screen keyboard** via gamepad
— both edit the same `ui.textEntry` slot, so a field bound to it reflects either
path.

`openTextEntry(onCommit?, target?)` is the canonical opener — it wraps
`showDialog("keyboard", onCommit)`. Wire it to a `button`'s `onPress`. With a
`target`, a writable String slot, one screen can hold several fields: the keyboard
opens with that slot's text, a commit writes the entry into the slot before
`onCommit` runs, and a cancel leaves the slot as it was. Both empty `ui.textEntry`. The
keyboard is a capturing modal: while open, player controls are suppressed and the
opener screen's focus restores on close.

- The keyboard's letter / digit / space keys fire `appendText(getGameState().ui.textEntry, …)`
  named reactions; its backspace key fires `backspaceText(getGameState().ui.textEntry)` and
  opts into `repeatOnHold` (holding it repeats; holding a letter fires once).
- The keyboard's **`done`** key and the **hardware Enter** key both **commit**:
  the engine fires the opener's `onCommit` reaction, then closes the keyboard.
- **`nav.cancel`** (Escape / gamepad B) closes the keyboard **without** firing
  `onCommit` — the edits stay in `ui.textEntry`; the opener simply does not act on
  them.

A bound `text` widget reads the live entry directly (no copy); fire an observable
reaction (a `playSound`) from `onCommit` so commit and cancel are distinguishable.

```typescript
export function setupLevel(): LevelManifest {
  return {
    reactions: [
      // The button that opens the keyboard, carrying a commit reaction.
      defineReaction("openName", openTextEntry("onNameEntered")),
      // The observable confirmation fired on commit (done / Enter), not on cancel.
      defineReaction("onNameEntered", playSound("sfx/confirm", { bus: "sfx" })),
    ],
  };
}
```

Author the screen with a `text` bound to `ui.textEntry` and a button firing the
opener:

```jsonc
{ "kind": "text", "content": "NAME --", "fontSize": 28,
  "color": "ok", "bind": { "slot": "ui.textEntry", "format": "NAME {}" } },
{ "kind": "button", "id": "enterName", "label": "ENTER NAME", "onPress": "openName" }
```

The keyboard layout itself is an engine-shipped JSON asset at
`core/ui/keyboard.json`, loaded from disk at boot. Editing it (adding or
removing keys, retiming the backspace repeat) and reloading changes the keyboard
with no engine change — keys are data. Each key's `onPress` names a reaction the
mod registers (the `appendText` / `backspaceText` reactions above), except the
`done` key, whose reserved `onPress` (`ui.commitTextEntry`) the engine intercepts
to reach the shared commit seam.

**Gamepad shortcuts.** While a text-entry tree is on top, `text_backspace`
(West), `text_space` (North) and `text_commit` (Start) press the keyboard's
`key_backspace`, `key_space` and `key_done` keys without moving focus, so
they do whatever those keys author. A held backspace shortcut repeats as the
held key does. A reskinned keyboard keeps those three key ids. On a keyboard,
keys type their characters while text entry is open, even keys bound to nav
commands.

> **Keyboard asset is layout-only.** `core/ui/keyboard.json` ships the key grid but no reactions — it is inert until a mod declares the matching named `appendText` / `backspaceText` reactions each key's `onPress` references (the engine source repository's `content/dev/scripts/arena-lights.ts` has a registration loop; it is not in the SDK bundle). It lives under `core/` rather than in a content tree because it belongs to the engine: mounting a game never replaces it.

### Pause menu

Register a mod pause menu by returning a pushed-only tree named `pauseMenu` from
`ModManifest.uiTrees`. The engine keeps a minimal fallback with the same name, so
Escape / gamepad Start still opens and closes a menu when a mod omits it. A mod
tree shadows that fallback; removing the mod tree reveals the fallback on the next
open.

```typescript
import {
  Button,
  CLOSE_DIALOG_ACTION,
  EXIT_TO_DESKTOP_ACTION,
  Text,
  Tree,
  VStack,
  defineTheme,
  defineUiTree,
  getDesignTokens,
} from "postretro/ui";

const pauseTheme = defineTheme({
  color: { ok: [0.12, 0.72, 0.40, 1], panel: { default: [0.02, 0.03, 0.04, 0.92] } },
  font: { primary: "Space Grotesk", mono: "Space Grotesk" },
  spacing: { m: 8, l: 16 },
});
const { color, font, spacing } = getDesignTokens(pauseTheme);

export const pauseMenu = defineUiTree({
  name: "pauseMenu",
  tree: Tree(
    {
      anchor: "center",
      offset: [0, 0],
      captureMode: "capture",
      initialFocus: "pauseResume",
      accessibleName: "Pause menu",
      role: "group",
    },
    VStack(
      {
        gap: spacing.m,
        padding: spacing.l,
        align: "stretch",
        focus: { policy: "linear", wrap: true },
        fill: color.panel.default,
      },
      [
        Text({ content: "PAUSED", font: font.mono, color: color.ok }),
        Button({
          id: "pauseResume",
          label: "RESUME",
          onPress: CLOSE_DIALOG_ACTION,
        }),
        Button({
          id: "pauseExitDesktop",
          label: "EXIT TO DESKTOP",
          onPress: EXIT_TO_DESKTOP_ACTION,
        }),
      ],
    ),
  ),
});

export default defineMod({
  name: "MyMod",
  id: "example.my-mod",
  version: "1.0.0",
  uiTrees: [pauseMenu],
});
```

`CLOSE_DIALOG_ACTION` is the reserved `"ui.closeDialog"` button action.
`EXIT_TO_DESKTOP_ACTION` is the reserved `"ui.exitToDesktop"` button action.
Pointer click, keyboard confirm, and gamepad confirm all activate the
focused/targeted button through the same engine path.

Pause-menu input policy is fixed: `nav_menu` (Escape from gameplay or gamepad
Start by default) opens `pauseMenu` only when no other modal is active; the
same inputs close it when it is active. `nav_cancel` inside the menu cancels
it. Those inputs are ignored
for pause-menu toggling while another modal is active.

The pause menu captures input, releases the cursor, and suppresses player
controls. It is not a true simulation pause: world simulation, particles, audio,
and UI animation continue. Hot reload replaces the mod UI-tree tier only after a
successful current staged result. Failed or stale results preserve the current
tree/theme, and an already-open pause menu keeps its cloned descriptor until it
closes.

### Confirmation dialogs

Confirm a destructive choice with a small dialog tree whose `initialFocus` is
the safe choice, opened with `openMenu` or `showDialog`. A fresh push always
lands on `initialFocus`, so a player who presses confirm twice lands the
second press on CANCEL and nothing happens:

```typescript
const exitConfirm = defineUiTree({
  name: "exitConfirm",
  tree: Tree(
    { anchor: "center", offset: [0, 0], captureMode: "capture", initialFocus: "exitCancel" },
    VStack({ gap: 14, padding: 20, focus: { policy: "linear" } }, [
      Text({ content: "EXIT TO DESKTOP?" }),
      HStack({ gap: 12 }, [
        Button({ id: "exitCancel", label: "CANCEL", onPress: CLOSE_DIALOG_ACTION }),
        Button({ id: "exitConfirm", label: "EXIT", onPress: EXIT_TO_DESKTOP_ACTION }),
      ]),
    ]),
  ),
});
const askExit = defineReaction("askExit", openMenu("exitConfirm"));
// The menu's EXIT button: Button({ id: "exit", label: "EXIT", onPress: askExit })
```

### The readonly `input.mode` slot

`input.mode` is a readonly, engine-owned enum slot (`"pointer"` | `"focus"`)
reporting the current pointer-vs-focus interaction mode. The engine writes it from
App-side input observation: mouse motion switches it to `"pointer"`, while any
nav input (stick / D-pad / nav key) switches it to `"focus"` (debounced so jitter
doesn't flap it). While a capturing UI tree is on the stack the mode also drives
the OS cursor (visible in `pointer`, hidden in `focus`) and the focus ring (hidden
in `pointer`, visible in `focus`); it is inert when no capturing tree is up. A
`text` widget can `bind` it to display the live mode. It is **read-only from
scripts** — the engine is its sole producer.

### The accessibility panel and `accessibility.*` slots

The engine ships an accessibility panel that holds every accessibility
preference. Players see it once on first launch, before any level loads. After
that it opens from any button whose `onPress` is `OPEN_ACCESSIBILITY_ACTION`
(`"ui.openAccessibility"`); the engine's fallback frontend and pause menus carry
one. The panel closes with cancel (**Escape** or gamepad **B**) or its close
button. There is no reserved key or button that opens it, so your menus are the
way back in.

Offer accessibility from a menu players can reach — an entry that opens the
panel, or your own controls built with `accessibilityAction` (below), such as an
accessibility tab in your options screen. If none of your UI trees offers either,
the mod draws a load-time warning naming the fix. The panel's registry name,
`accessibilityPanel`, is reserved: a tree you register under it is rejected and
the engine panel stays.

**Reading preferences.** Content that honors a preference reads the readonly
`accessibility.*` slots from `getGameState()`. Each carries the player's
resolved value, live during play whether or not a menu is open:

| Slot | Type | Meaning |
|---|---|---|
| `accessibility.reduceMotion` | boolean | Reduce motion. Follows the OS setting until the player chooses. |
| `accessibility.reduceMotionFollowsSystem` | boolean | True while reduce motion follows the OS. |
| `accessibility.screenShakeScale` | number, 0–1 | Screen-shake scale. |
| `accessibility.viewFeelScale` | number, 0–1 | View-feel (bob, tilt, sway, impulses, camera pose, ledge focus, and the first-person weapon's look lag, kicks and idle drift) scale. |
| `accessibility.flashLimiter` | boolean | Photosensitivity flash limiter. Limits `screen.flash`, `screen.vignette` and declared [model glow](#model-glow). |
| `accessibility.masterVolume`, `sfxVolume`, `musicVolume`, `uiVolume` | number, 0–1 | Volumes. |
| `accessibility.monoAudio` | boolean | Mono audio. |
| `accessibility.holdTimingScale` | number, 1–3 | Multiplier on tap and hold thresholds. Lengthens them, never shortens. |

Scripts cannot write these slots; a `setState` on one warns and changes nothing.
The engine already applies each preference to what it presents: reduce motion
zeroes screen shake and view feel and makes UI tweens reach their targets at
once. Read the slots to honor a preference in your own content.

**Editing preferences in your own menus.** Every field except the flash limiter
has a writable `options.*` working copy (`options.reduceMotion`,
`options.screenShakeScale`, `options.masterVolume`, …) that behaves like the
existing options: bind a `Slider` to it, or write it with `updateState`. For a
button, `accessibilityAction(field, op)` builds the reserved action the panel's
own controls fire: toggles (`reduceMotion`, `flashLimiter`, `monoAudio`)
`cycle` — reduce motion cycles System → On → Off — and numeric fields
`increase` or `decrease` by one step. The flash limiter has no working copy: a
button firing `accessibilityAction("flashLimiter", "cycle")` is the only way a
menu changes it.

A toggle reads best as one button showing its current value, named by a label
beside it. `valueText` makes a button's visible text follow state: the first
case whose `when` predicates all hold is shown, and a case with no `when` is the
default. The button keeps its id as its text changes, so focus stays on it after
a press, and `labelledBy` gives it the field's name.

```typescript
import { Button, HStack, Slider, Text, getGameState, stateEquals, OPEN_ACCESSIBILITY_ACTION, accessibilityAction } from "postretro/ui";

const { options, accessibility } = getGameState();

Button({ id: "openA11y", label: "ACCESSIBILITY", onPress: OPEN_ACCESSIBILITY_ACTION });
HStack({ gap: 16, align: "center" }, [
  Text({ id: "reduceMotionLabel", content: "REDUCE MOTION" }),
  Button({
    id: "reduceMotion",
    labelledBy: "reduceMotionLabel",
    onPress: accessibilityAction("reduceMotion", "cycle"),
    valueText: [
      { when: [stateEquals(accessibility.reduceMotionFollowsSystem, true), stateEquals(accessibility.reduceMotion, true)], text: "SYSTEM (ON)" },
      { when: [stateEquals(accessibility.reduceMotionFollowsSystem, true)], text: "SYSTEM (OFF)" },
      { when: [stateEquals(accessibility.reduceMotion, true)], text: "ON" },
      { text: "OFF" },
    ],
  }),
]);
Text({ id: "shakeLabel", content: "SCREEN SHAKE" });
Slider({ id: "shake", labelledBy: "shakeLabel", bind: options.screenShakeScale, min: 0, max: 1, step: 0.1, capturesNav: ["nav.left", "nav.right"] });
Text({ content: "MOTION REDUCED", visibleWhen: stateEquals(accessibility.reduceMotion, true) });
Text({ content: "FOLLOWING SYSTEM", visibleWhen: stateEquals(accessibility.reduceMotionFollowsSystem, true) });
```

Preferences are the local player's: in co-op each machine applies its own, and
none of these slots replicate.

### The controls panel

The engine ships the controls panel, where players rebind commands. It opens
from any button whose `onPress` is `OPEN_CONTROLS_ACTION` (`"ui.openControls"`):

```typescript
Button({ id: "controls", label: "CONTROLS", onPress: OPEN_CONTROLS_ACTION });
```

The panel lists every relevant command by the `input` block's categories,
order and labels, one row per command: its label, its binding slots, and
RESET. The slots are those of the device the player used last, keyboard and
mouse or gamepad, and they switch as soon as the player uses the other one; a
caption under the title names the device shown. Each row has at least two
slots, more when a command has more defaults on that device, and each binding
shows its activator. Players cannot change
activators: a default input keeps its own activator wherever it sits, an
input that replaces one of the mod's defaults takes that default's activator,
any other input fires on press, and a wheel notch always fires on press. RESET
returns the command's keyboard-and-mouse and gamepad bindings to the mod's
defaults, and RESET ALL does so for every command.

Choosing a slot opens a prompt that captures the next key, button, stick
push, or mouse movement (for look), Escape and Start included. It has no time
limit. Pressing the slot's current input again keeps it. A press on the other
device cancels (any key on a gamepad slot, a gamepad button on a keyboard
slot), as do unplugging the gamepad during a gamepad capture and switching
away from the game. An input the settings file has no name for, such as an
extra mouse button or a media key, is ignored and the prompt keeps waiting. If the input already drives another command in the same
context, the player chooses to replace it there or keep the current bindings.
A change that would leave `nav_confirm`, `nav_cancel` or `nav_menu` with no
binding on a device is refused, RESET included. RESET removes only the
command's own bindings: a default another of the player's bindings holds stays
with that binding, and the command stays flagged. With the confirm/cancel swap on, the prompt
binds the button to the command the row shows.

The panel's names (`controlsPanel`, `controlsCapture`, `controlsDialog`) are
reserved like the accessibility panel's: a mod or level tree registered under
one is rejected at load. It uses the mod's theme.

## Authoring UI with the SDK

Scripts build UI as **descriptor trees** using SDK factory functions, register
them by name from `ModManifest` / `setupLevel`, and theme them. The scripting VM
drops after each registration pass — the engine then owns the live UI every
frame, with no script callback running at draw time. You describe the UI; Rust
renders it.

### Factories

Each widget kind has a capitalized factory. Containers take a **props object
first** and **children as a positional second argument** (the Compose / SwiftUI
shape); leaf widgets take only props. All factories return a plain descriptor.

```typescript
import { Tree, VStack, Text, Bar, Ring, defineTheme, getDesignTokens, getGameState } from "postretro/ui";

const hudTheme = defineTheme({
  color: { ok: [0.12, 0.72, 0.40, 1] },
  font: { primary: "DisplaySans" },
  spacing: { s: 4, m: 8 },
});
const { color, spacing } = getDesignTokens(hudTheme);

const { player } = getGameState();
const hud = Tree(
  { anchor: "topLeft", offset: [16, 16] },
  VStack({ gap: spacing.s, padding: spacing.m }, [
    Text({ content: "HP", fontSize: 18, color: color.ok }),
    Bar({ bind: player.health, max: player.maxHealth, fill: color.ok, background: [0.1, 0.1, 0.1, 1] }),
  ]),
);
```

- **Containers:** `VStack` / `HStack` / `Grid` — `(props, children)`.
- **Leaves:** `Text`, `Panel`, `Image`, `Spacer`, `Bar`, `Ring`, `Glyph`, and
  non-visual `Announce`; interactive `Button` / `Slider` (see *Operable UI*
  above) — `(props)`.
- **Envelope:** `Tree({ anchor, offset, captureMode?, initialFocus?, textEntryTarget?, restoreOnReturn?, background? }, root)`
  places the whole tree once on the window. A corner or edge anchor sits on the
  window's corner or edge at any aspect ratio, and `center` stays centered.
  Positions and sizes are in layout pixels. Layout scales uniformly to fit a
  1280×720 frame in the window (exactly 1280×720 at 16:9), and a wider or
  taller window gives the layout extra room on that side. Large text puts its
  letters on whole screen pixels, so text and a box sized to it can differ in
  width by up to about 3% between resolutions. `captureMode`
  defaults to `"passthrough"` (a HUD never captures input); `"capture"` routes
  UI input to the tree, suppresses player controls, and freezes lower UI trees.
  `restoreOnReturn` defaults to `true`: when a tree pushed above closes, focus
  returns to the control it left (see *Focus and repeat props*).
  `background: { image }` draws one UI image (the same keys as `Image`'s
  `asset`) behind the whole tree, filling the entire window. It scales to
  cover the window and crops the overflow, so it
  never stretches or leaves bars at any aspect ratio. It ignores `anchor` and
  `offset` and is purely decorative. If the image isn't loaded, nothing is drawn
  behind the tree. An empty `image` or any key other than `image` is an error.

Color props accept a color token from `getDesignTokens(theme)` or an inline
literal `[r, g, b, a]`. Spacing props accept a spacing token or a number. Font
props accept font tokens only.

`Text` picks its face with three separate props:

```typescript
const theme = defineTheme({
  font: { primary: "Inter", mono: "Space Grotesk", story: "Chronicle" },
  fontWeight: { regular: 400, strong: 700, hud: { value: 600 } },
});
const { font, fontWeight } = getDesignTokens(theme);

Text({ content: "PAUSED", fontWeight: fontWeight.strong });
Text({ content: "87", font: font.mono, fontWeight: fontWeight.hud.value });
Text({ content: "The gate is shut.", font: font.story, fontStyle: "italic" });
Text({ content: "NEW", fontWeight: 650 });
```

- **`font`** — a font token. Absent means the theme's `primary`.
- **`fontWeight`** — a weight token, or a whole number from 1 to 1000. Absent
  means the theme's `regular`, which button and slider labels also use; it is
  400 unless your theme sets it. `getDesignTokens` returns only the tokens your
  theme declares, so declare each one you use. Call your heavier weight
  `strong`, the name the engine's own theme uses (700). Prefer tokens: a theme
  cannot restyle a number written into a widget.
- **`fontStyle`** — `"normal"` or `"italic"`. Absent means normal.

Text that is not inside a filled container also draws a shadow. See
*Text shadows* below.

If the family has no file for the weight and style asked for, the engine draws
the nearest one it has and logs a warning. *Registering trees, theme, and fonts*
below says which.

For numeric `Text` bindings, `decimalPlaces` rounds only the displayed text to
that many fixed decimal places (`0` through `6`); it never alters the bound
state or a paired `Bar`. For example,
`bindState(player.health, { format: "HP {}", decimalPlaces: 0 })` displays
`HP 87` while the health bar still uses the full-precision value.

Token leaves are SDK-authenticated records. TypeScript gives exact path
completion for a concrete theme; Luau exposes an open token tree for category
checking, but runtime still verifies that each record came from
`getDesignTokens(theme)`. Hand-built `{ __postretroToken, token }` records are
rejected in both runtimes, and `tokens.color.missing` throws when authored
through the SDK instead of falling back to widget defaults. Lower-level raw
descriptor strings still use the engine's visible unknown-token fallback.

### Modder components are plain functions

A reusable component is just **a plain function that returns a descriptor
subtree** — there is no `defineComponent`, no decorator, no base class, no
registration. A component takes the same **props-first(-then-children)** shape an
SDK factory takes and nests inside SDK containers exactly like a factory call:

```typescript
// A modder component: a plain function returning a subtree.
import {
  type ComputedRef,
  Button,
  HStack,
  Text,
  VStack,
  bindState,
  defineTheme,
  getDesignTokens,
  getGameState,
  ui,
} from "postretro/ui";

const statsTheme = defineTheme({
  color: {
    ok: [0.12, 0.72, 0.40, 1],
    panel: { default: [0.02, 0.03, 0.04, 0.92] },
    text: [0.82, 0.95, 0.98, 1],
  },
  font: { primary: "Space Grotesk" },
  spacing: { s: 4, m: 8 },
});
const tokens = getDesignTokens(statsTheme);

function StatRow(props: { label: string; ref: ComputedRef<number | string | boolean> }) {
  return HStack({ gap: tokens.spacing.s, align: "center" }, [
    Text({ content: props.label, fontSize: 16, color: tokens.color.text }),
    Text({ content: "", fontSize: 16, color: tokens.color.ok, bind: bindState(props.ref, { format: "{}" }) }),
  ]);
}

const { player } = getGameState();
const panel = VStack({ gap: tokens.spacing.s, padding: tokens.spacing.m }, [
  StatRow({ label: "HP", ref: player.health }), // nests like any factory
  StatRow({ label: "MAX", ref: player.maxHealth }),
]);
```

The bridge sees no difference between a factory call and a plain-function
component — both produce the same descriptor objects. Compose components by
calling them; share them by `import` / `require` like any other function.

**A component that uses `ui.createLocalState()` must declare the scope on its
root container.** The cell scope is resolved against the *nearest declaring
ancestor*, so a self-contained component splices its `localState` onto the
container it returns:

```typescript
function Counter(props: { start: number }) {
  const { scope, cells } = ui.createLocalState({ count: props.start });
  return VStack({ localState: scope }, [               // scope declared on the root
    Text({ content: "", fontSize: 18, color: tokens.color.text, bind: cells.count.get() }),
    Button({ id: "inc", label: "+1", onPress: "counterInc" }),
  ]);
}
```

Each `Counter(...)` call gets its own cell scope, so two instances keep
independent counts.

### Registering trees, theme, and fonts

`ModManifest` (mod scope) and `setupLevel` (level scope) return UI registrations
alongside their other fields:

```typescript
export default defineMod({
  name: "MyMod",
  id: "example.my-mod",
  version: "1.0.0",
  uiTrees: [
    defineUiTree({ name: "hud", alwaysOn: true, tree: hud }), // alwaysOn = base layer
  ],
  theme: hudTheme,
  fonts: { DisplaySans: "fonts/display.ttf" },       // family → font files (loaded at boot)
});
```

- **`uiTrees`** — each entry is `{ name, tree, alwaysOn?, hideBelow? }`. `name` is how the
  engine resolves the tree (and how a `showDialog` / `openMenu` reaction targets
  it). `alwaysOn: true` composes the tree as a base layer every frame (the HUD
  case); the default (`false`) means the tree only shows when pushed onto the
  modal stack. `hideBelow: true` hides lower pushed trees while retaining their
  navigation and presentation state, so popping restores the prior tree; it does
  not hide always-on base layers. A mod tree registered under an engine built-in's
  name **shadows** it. `defineUiTree({ name, tree, alwaysOn?, hideBelow? })` is the
  SDK helper for building this same manifest entry without changing the wire
  shape. Omitting the mod tree later reveals the engine fallback with the same
  name. Already-pushed modals keep their cloned descriptor until closed.
- **`theme`** — per-token overrides merged over the engine default: only the
  tokens you name change; everything else keeps its default. Unknown tokens
  referenced by a widget degrade visibly (unknown color → magenta, unknown font →
  `primary`, unknown font weight → `regular`, unknown text shadow → `default`,
  unknown spacing → 0) with a warning each time the tree is built, never a crash.
- **`fonts`** — family name → its TTF/OTF files, with paths relative to the mod
  root. A theme `font` token then names the family. See *Font files* below.

A malformed registration is contained: a single malformed `uiTrees` entry is
logged and skipped (the rest register), and a structurally broken `theme` /
`fonts` field surfaces a named load-time diagnostic the engine logs before
continuing — a bad UI registration never aborts boot or level load.

### Font files

A family is one file, a file for each weight, or either of those split into
upright and italic:

```typescript
fonts: {
  Grotesk: "fonts/grotesk-variable.ttf",                          // one file
  Pixel: { 400: "fonts/pixel.ttf", 700: "fonts/pixel-bold.ttf" }, // one per weight
  Chronicle: {                                                    // with italics
    normal: { 400: "fonts/chronicle.ttf", 700: "fonts/chronicle-bold.ttf" },
    italic: { 400: "fonts/chronicle-italic.ttf" },
  },
},
```

In Luau the weight keys are numbers:
`Pixel = { [400] = "fonts/pixel.ttf", [700] = "fonts/pixel-bold.ttf" }`. Write
them out: a plain list counts from 1, so its first file would be weight 1.

- A plain path to a variable font supplies every weight in the file. A plain path
  to a static font supplies the one weight the file declares.
- A file under a weight key draws only at that weight, a variable font included.
- `normal` is required when you give `italic`, and `normal` / `italic` cannot sit
  beside weight keys. A family that breaks either rule is skipped with a warning,
  and TypeScript reports it as a type error.
- Your names win over the file's own: the family, weight, and style you write are
  the ones that draw, whatever the file says about itself. Nothing warns if a path
  points at the wrong font, so check the result on screen.

Text stays in a family you register. When the family has no exact match, the engine
picks a file by these rules. It warns once for each weight and style it had to
replace, and again after a hot reload, naming what was asked for and what drew:

- Style comes first. Italic text uses an italic file at any weight before an
  upright one. With no italic file, the upright one is drawn slanted.
- Then the nearest weight. Halfway between two files, the heavier one draws. A
  weight past the end of a variable font's range draws at that end.
- A character the chosen file lacks comes from another font, alone.

The default `primary` token selects `Inter` (100–900). The default `mono` token
selects the proportional `Space Grotesk` (300–700). The engine supplies both
families upright. A mod family with the same name replaces the engine's.
A `font` token that names a family neither your mod nor the engine supplies draws
from the player's installed fonts, if they have it.

A font file that is missing or damaged is skipped with a warning, and the rest of
the family still loads. If no upright file loads, the family is not registered.
Font files load when the game starts, so a hot reload keeps the ones already
loaded: a new or changed file draws after a restart.

### UI images (`uiImages`)

`uiImages` maps an image name to a PNG inside your mod. Each entry loads into
the engine's UI image registry under its name, so any tree — HUD, menu, or
loading screen — draws it with `Image({ asset: name })`, around a panel with
`border: { texture: name, ... }`, or across the whole window with
`Tree({ background: { image: name } })`:

```typescript
export default defineMod({
  // ...
  uiImages: {
    "loading/skyline": "ui/loading/skyline.png", // name → path under the mod root
    "hud/portrait": "ui/portrait.png",
  },
});
```

- Paths are relative to the mod root and may not leave it: an absolute path or
  one containing `..` is skipped with a warning.
- Names beginning `engine/` belong to the engine and are skipped with a warning.
  The engine's own images live there — `engine/splashLogo` is the boot splash
  logo, which your trees may draw too.
- A missing file or a PNG that does not decode is skipped with a warning naming
  the entry. The rest still load; a bad image never stops the game.
- Images load at mod init and again whenever a hot reload commits, except an
  image only loading screens draw — one named by a loading tree (a map's
  `loadingTree`, `loading.tree`, or your own `loadingScreen`) and by no other
  tree or presentation template. That image loads in the background when a load
  shows its tree and is released when the load ends, so a large screenshot costs
  nothing while you play. Until it finishes loading, the tree's other widgets
  draw without it; on a very short load it may never appear. If a level's own
  trees (`setupLevel().uiTrees`) draw it too, it loads with the level instead
  and stays loaded.
- An image whose name matches a glyph image (`input.glyphs`) is drawn as the
  glyph, with a warning.
- A tree `background` naming an image that is neither in `uiImages`, an
  engine image, nor a glyph image draws nothing and logs a warning naming the
  tree.

In Luau the field is the same table: `uiImages = { ["loading/skyline"] = "ui/loading/skyline.png" }`.

### Image size

An `Image` draws at its PNG's natural size unless you give it one, in layout
pixels (1280×720 at 16:9):

```typescript
Image({ asset: "loading/skyline", width: 640, decorative: true });         // height follows the art
Image({ asset: "hud/portrait", width: 64, height: 64, label: "Portrait" }); // exactly 64×64
```

Give `width` alone or `height` alone and the other follows the image's aspect
ratio; give both for an exact box. Sizes must be positive numbers.

### Text shadows (`textShadow`)

Text that is not inside a filled container draws with a dark outline and a soft
shadow, so it stays readable over any scene. You write nothing to get this. It
applies to `Text`, to `Button`, `Slider` and `Glyph` labels, and to text in
presentation templates. A container counts as filled when it, or any container
around it in the same tree, has a `fill`. Text inside one draws plain.

`textShadow` changes the look for a whole theme or for one widget:

```typescript
const theme = defineTheme({
  color: { panel: { default: [0.02, 0.03, 0.04, 0.92] } },
  textShadow: {
    default: { color: [0, 0, 0, 0.9], outline: 1, blur: 4, strength: 1.6 }, // the engine's values
    hud: {
      alert: { color: [0.2, 0, 0, 1], outline: 2, blur: 6, offset: [0, 2] }, // groups nest
    },
  },
});
const { color, textShadow } = getDesignTokens(theme);

Text({ content: "OPEN SEATS 2" });                                  // not in a filled container: `default`
VStack({ fill: color.panel.default }, [Text({ content: "AMMO" })]); // on a fill: none
Text({ content: "LOW AMMO", textShadow: textShadow.hud.alert });    // a token, on a fill or not
Text({ content: "NEW", textShadow: { color: [0, 0, 0, 1], outline: 1 } }); // outline only
Text({ content: "watermark", textShadow: "none" });                 // no shadow
```

| Field | Range | When left out | What it does |
|---|---|---|---|
| `color` | `[r, g, b, a]` | required | Colors the outline and the blur. In a widget's own shadow it also takes a color token. |
| `outline` | 0 to 8 | 0 | Width of the crisp edge around each letter. |
| `blur` | 0 to 32 | 0 | How far the soft shadow spreads, as in CSS. At 0 its edge is hard. |
| `offset` | −32 to 32 on each axis | `[0, 0]` | Moves the blur right and down. The outline stays put. |
| `strength` | 0 to 4 | 1 | Darkens the blur. Thin letters blur to a faint shadow, so small text often wants more than 1. At 0 only the outline draws. |

`outline`, `blur` and `offset` are in layout pixels and scale with the UI. The
SDK refuses a value outside its range.

- **Put long passages on a filled container.** A mission log or a page of story
  reads better on a tinted `VStack` than as shadowed letters over the scene, and
  the fill gives it a shape on screen.
- **Keep wide blurs for short text.** The GPU draws every letter's shadow on
  every frame, and a wide blur covers far more of the screen than its letter. At
  4K on a GTX 1660 SUPER, 1,000 letters cost about 0.2 ms a frame in the default
  style, and 3.3 ms at the widest outline and blur.
- **Only a container's `fill` counts as a fill.** Text drawn over a `Panel`, an
  `Image` or the tree's `background` keeps its shadow. So does text in a
  container with a `border` and no `fill`, or a `fill` whose alpha is zero. Use
  `"none"` where the art behind the text already makes it readable.
- **Prefer tokens.** A theme cannot restyle a shadow written into a widget.
- Two names are refused in a theme: a shadow called `none` at the top of
  `textShadow`, and a shadow or group called `color` at any depth.
- Each letter casts its own shadow. Where the outlines of two letters overlap, a
  color with an alpha below 1 draws darker, which shows on wide outlines. Give
  those an alpha of 1.
- A shadow takes no room in the layout, and a scroll area cuts it at its edge.
  When text fades, its shadow fades with it. A shadow cannot be bound to a value
  or tweened.
- On a `Glyph`, `textShadow` applies when the glyph draws as a text label, not
  as art.

### Framed panels (`border`)

`Panel`, `VStack` and `HStack` take a `border`: one image cut into nine regions,
so a single piece of art frames a panel of any size. The four corners keep their
size, the edges stretch along their length, and the middle stretches both ways.

```typescript
VStack(
  {
    padding: 20,
    fill: [0.02, 0.03, 0.05, 0.9],
    border: {
      texture: "ui/frame",     // a uiImages name
      slice: [24, 24, 24, 24], // left, top, right, bottom, in the PNG's pixels
      tint: [0.1, 0.8, 0.9, 1],
      scale: 0.5,              // optional; these corners draw 12 layout pixels wide
      drawCenter: false,       // optional; the middle shows `fill`
    },
  },
  [Text({ content: "LOADOUT", fontSize: 24 })],
);
```

- **`slice`** says how far in from each side to cut the art, in the PNG's own
  pixels. A negative value is refused.
- **`scale`** says how many layout pixels one PNG pixel draws as. Leave it out
  and it is 1, so a 24-pixel corner draws 24 layout pixels wide, as an `Image`
  would. For art that stays sharp on a 4K screen, draw it larger and give a
  smaller `scale`: at `scale: 0.5`, 48-pixel corners take the same room as
  24-pixel ones and hold twice the detail. `scale` must be greater than zero.
- **`tint`** multiplies the art, so white art takes any color, a theme token
  included. `[1, 1, 1, 1]` draws the art as it is.
- **`drawCenter`** decides the middle. Leave it out, or `true`, and the art's
  middle draws over `fill`; `false` leaves the middle out, so `fill` shows, and
  a `bind` or `styleRanges` that recolors a `Panel` stays visible.
- `fill` covers the panel's whole rectangle beneath the art. If your corners are
  cut or rounded, `fill` shows through the gap: leave it off a stack, or give a
  `Panel` a `fill` with zero alpha, and paint the middle in the art.
- A border takes no room of its own. Give a stack enough `padding` to keep its
  children off the frame.
- On a panel too small for its corners, all four sides shrink together.
- If the image is missing, the panel gets a magenta rim and the log names the
  image. A loading screen's own image may arrive a moment after the screen; its
  frame appears with it.

### Loading screens

While a level loads, the engine shows a UI tree: the load's level name, whatever
art you like, a progress bar if you want your players to see one. A loading
screen is an ordinary tree you register in `uiTrees`; the manifest says which
ones to show.

You do not need a bar to see how a load is going while you build your game. The
SDK's authoring engine, which `bin/postretro run` starts, draws a thin progress
bar of its own along the bottom of the window, over every loading screen, yours
included. A player payload's engine never draws it, so your players see only
what your loading screen draws. The example below includes a bar for players;
leave the `Bar` out if you do not want one.

```typescript
import { Bar, Image, Text, Tree, VStack, bindState, defineUiTree, getGameState } from "postretro/ui";

const { loading } = getGameState();

export const loadingSkyline = defineUiTree({
  name: "loadingSkyline",
  tree: Tree(
    { anchor: "center", offset: [0, 0] },
    VStack({ gap: 16, align: "center" }, [
      Image({ asset: "loading/skyline", width: 640, decorative: true }),
      Text({ content: "", fontSize: 28, bind: loading.levelName }),
      Bar({
        bind: bindState(loading.progress, { tween: { durationMs: 200, easing: "easeOut" } }),
        max: 1,
        fill: [0.1, 0.8, 0.9, 1],
        background: [0.04, 0.05, 0.07, 1],
        width: 640,
        height: 8,
      }),
    ]),
  ),
});

export default defineMod({
  // ...
  uiTrees: [loadingSkyline, loadingAlley],
  loading: { tree: ["loadingSkyline", "loadingAlley"] }, // mod-wide pool
  maps: [
    { id: "e1m1", path: "maps/e1m1.prl", name: "Entryway", loadingTree: "loadingEntry" },
  ],
});
```

**Which tree shows.** Each load picks once, when it begins:

1. the map's catalog entry `loadingTree`, if it names any registered tree;
2. otherwise the mod-wide `loading.tree`;
3. otherwise the tree registered as `loadingScreen` — the engine's fallback (the
   PostRetro logo), or your own tree if you register one under that
   name.

`tree` and `loadingTree` take one tree name or an array. With an array, each load
picks one of its registered names at random. Names that are not registered are
skipped with a one-time warning. A level loaded by path rather than by catalog id
(a map given on the command line, for example) has no catalog entry and starts at
the mod-wide pool. A level's own `setupLevel` trees are never loading screens.

**The two loading values.** `getGameState().loading` holds two readonly values
for loading screens to bind:

- `loading.levelName` — the loading level's catalog `name`, or the map file's
  name for a load by path. Empty when nothing is loading.
- `loading.progress` — `0` to `1`. It rises as the engine reads the level file,
  prepares and uploads the level, then waits for the first view's lighting to
  stream in, and it never goes backward within a load. It reaches `1` on the
  last frame before the level appears. `0` when nothing is loading.

If another level is requested while one is loading, the loading screen stays
up with its tweens still running: `loading.levelName` changes to the new
level and `loading.progress` starts again from `0`.

Both are local to each player's machine: they are never saved or sent over the
network.

**What a loading screen can do.** A loading screen is display-only: it draws
every frame of the load, and its tweens and fades run, but it never takes input
— a button on it cannot be pressed. No HUD or menu draws with it. The screen
clears to the boot splash's background color, so keep your art's edges on that
color, `[28, 33, 39]` in 8-bit sRGB, if you want a seamless hand-off from the
splash. To fill the window with a picture instead, give the tree a
`background: { image }` (see the `Tree` envelope under *Factories*).

In Luau, the same manifest fields are `loading = { tree = { "loadingSkyline", "loadingAlley" } }`
and `loadingTree = "loadingEntry"` on a map entry.

### Presentation templates and world overlays

Some UI is not a tree you push: it is a small template the engine stamps at a
world position and projects to the screen each frame. Floating damage numbers,
damaged-enemy bars and the revive marker all work this way. They are passive:
no focus, no input, and no state of their own.

`definePresentationTemplate` declares the template. Its root may use `Text`,
`Bar`, `Image`, `Glyph`, `VStack` and `HStack`; interactive widgets are
rejected. Bind a value the engine supplies with `fact.number("name")` or
`fact.bool("name")`; facts are valid only inside templates. `worldAnchor`
lifts the template above its target: `socket` is an optional model socket and
`offsetY` raises the anchor in world units. With no socket, or a model that has
none, the fallback anchor depends on the source. `damagedEnemies` uses the
hitbox top, or the model's bound top. `assistableTeammates` uses the pawn's
origin plus `offsetY`.

An overlay's template must declare `worldAnchor`. Without it, the overlay is
skipped with a warning.

`defineOverlay` binds a template to a source of targets that the engine
tracks for you:

| Source | Marks | Facts |
|---|---|---|
| `damagedEnemies({ lingerMs, hideAtFull })` | Enemies hurt within `lingerMs` | `healthFraction`, plus shield facts when configured |
| `assistableTeammates()` | Other players in a state that can be assisted (downed), at any distance. At most `maxVisible` markers show: the teammate a hold would revive always keeps its marker, and others fill the rest in player order | `inRange` (Bool) |

`assistableTeammates()` never marks your own pawn, and it adds nothing to the
network: each machine works the marker out from what it already knows. A
marker draws through walls, since the projection does no depth test.
`inRange` is true only on the one teammate that holding `assist` would revive
right now. If two are close enough, only the nearer one is true, and it is
false while you are down yourself.

`ModManifest.presentationOverlays` takes one overlay or an array, with at
most one overlay per source. A repeated source keeps the first and logs a
warning.

`Glyph({ command })` inside a template draws the same art or label as a HUD
glyph, follows rebinding and the device you last used, and draws nothing when
the command is unbound. Pair it with `visibleWhen: fact.bool(...)` to show a
prompt only when it applies. A glyph label is drawn at 16 pt regardless of the
text size next to it.

```typescript
import {
  Glyph, HStack, Text, VStack, assistableTeammates, defineOverlay,
  definePresentationTemplate, fact,
} from "postretro/ui";

export const reviveMarker = definePresentationTemplate({
  root: VStack({ gap: 2 }, [
    Text({ content: "DOWNED", fontSize: 14, color: [1, 0.3, 0.3, 1] }),
    HStack({ gap: 4, visibleWhen: fact.bool("inRange") }, [
      Text({ content: "Hold", fontSize: 14, color: [1, 1, 1, 1] }),
      Glyph({ command: "assist" }),
      Text({ content: "to revive", fontSize: 14, color: [1, 1, 1, 1] }),
    ]),
  ]),
  lifetimeMs: 1,
  motion: { rise: 0, easing: "linear" },
  fade: { startMs: 1 },
  spawnScatter: { radius: 0 },
  worldAnchor: { offsetY: 0.6 },
});

export const reviveMarkerOverlay = defineOverlay({
  over: assistableTeammates(),
  template: reviveMarker,
  maxVisible: 8,
});

// defineMod({
//   presentationTemplates: [reviveMarker, damagedEnemyBar],
//   presentationOverlays: [damagedEnemyOverlay, reviveMarkerOverlay],
// })
```

In Luau the source is `UI.assistableTeammates()` and the manifest field is
`presentationOverlays = { damagedEnemyOverlay, reviveMarkerOverlay }`.

"Hold" is plain text you write yourself; the engine does not word the prompt.

## Reactive UI (selection, visibility, a11y)

The reactive-UI layer makes **selection-driven** widgets — tabs, segmented
controls, radio groups, toggles — buildable from declarative data, plus the
**accessibility metadata** a screen reader needs. The unifying idea: a single
author **predicate** drives both the visual highlight (via `styleRanges`) and the
a11y state (`selected` / `checked`). One expression, resolved deterministically in
two places, so the highlight and the announced state can never disagree.

> **Scripts declare; Rust resolves.** A predicate crosses the FFI as plain data
> and the engine re-evaluates it from live UI state each frame. There is no script
> callback at draw time — you describe *when* a widget is selected; the engine
> reads it. This is the UI twin of the [`RuntimeValue`](#runtime-values)
> contract.

### The predicate `bind` — author-wired highlight

A **`Predicate`** is a bind source (a `{ local }` cell or a `{ slot }` store
reference) plus an optional `equals` comparand or an optional numeric `compare`
(never both). It resolves to `1.0` (true) or `0.0` (false):

- **Neither** — the source must be a boolean cell/slot; the predicate is its
  truthiness.
- **With `equals`** — the resolved value is compared to the comparand (`1.0` iff
  equal). Comparands are **number / boolean / string** only (strings/enums match by
  name); an array/color comparand is a load-time error.
- **With `compare`** — `{ op, value }` tests a Number source against a finite
  threshold. `op` is `"greaterThan"`, `"lessThan"`, `"atLeast"` (≥) or `"atMost"`
  (≤). A missing value, a non-number value, or NaN resolves false.

Construct one with a local-state handle's `.is(v)`, with `stateEquals(ref, v)`
for authoritative state refs, or with `stateCompare(ref, op, value)` for a
Number state ref:

```typescript
const sel = ui.createLocalState({ tab: "loadout" });
sel.cells.tab.is("loadout");        // { local: "tab", equals: "loadout" }
stateEquals(opts.muted, true); // { slot: "fixtureOpts.muted", equals: true }
stateCompare(player.assistProgress, "greaterThan", 0);
// { slot: "player.assistProgress", compare: { op: "greaterThan", value: 0 } }
```

`stateCompare` throws when the ref is not a number ref, the op is unknown, or the
value is not finite. Loading a tree also rejects a `compare` on an engine slot
that is not a Number (say, `player.lifeState`), a non-finite threshold, or a
predicate carrying both `equals` and `compare`. The error names the widget path,
such as ``UI tree `root`.children[0].visibleWhen.compare``. A comparison reads the
slot's target value, the same value `stateEquals` and a bound bar read, so a
revive bar's label can show only while its progress is above 0:

```typescript
const reviveTheme = defineTheme({
  color: { ok: [0.12, 0.72, 0.40, 1], panel: { default: [0.02, 0.03, 0.04, 0.92] } },
  font: { primary: "Space Grotesk" },
});
const { color } = getDesignTokens(reviveTheme);

VStack({ visibleWhen: stateCompare(player.assistProgress, "greaterThan", 0) }, [
  Text({ content: "REVIVING", color: color.ok }),
  Bar({
    bind: bindState(player.assistProgress),
    max: 1,
    fill: color.ok,
    background: color.panel.default,
  }),
]);
```

In Luau the constructor is `UI.stateCompare(ref, op, value)` from
`require("postretro/ui")`, with the same ops and the same errors.

#### Expressions in widgets

Wherever a `Predicate` works (`visibleWhen`, `selected`, `checked`, a `valueText`
case's `when`, a button's `bind`), a Bool expression works too. So it does in
`disabled`, on a button or a slider. A `Text` `bind` and a `Bar`'s `bind` and `max`
take a Number expression. Use one when a condition needs more than one slot:

```typescript
import { defineStore, read } from "postretro";
import { Button, Text, getGameState } from "postretro/ui";

const { player } = getGameState();
const shop = defineStore({ price: { type: "number", default: 50 } });

Button({
  id: "buy",
  label: "Buy",
  onPress: "shop.buy",
  disabled: read(player.health).ge(read(player.maxHealth)).or(read(player.health).lt(read(shop.price))),
});
Text({ content: "-", bind: read(player.maxHealth).minus(read(player.health)) });
```

```lua
local player = UI.getGameState().player
UI.Button({
  id = "buy",
  label = "Buy",
  onPress = "shop.buy",
  disabled = read(player.health):ge(read(player.maxHealth)),
})
UI.Text({ content = "-", bind = read(player.maxHealth):minus(read(player.health)) })
```

The engine works each one out once a frame. A per-player slot reads the value of
the player at this machine, on a co-op client too. While a slot it reads has no
value yet, a condition is false and a shown value looks like an unset bind. A tree
whose expression reads an unknown slot, or gives a Number where a Bool belongs,
does not load, and the error names the widget. Presentation templates, a panel's
or slider's `bind` and a ring take no expressions.

To format an expression, copy a `runtime` node and add the options:
`bind: { ...runtime.mul(runtime.read("shop.price"), 2), format: "{} coins" }`.

A `Predicate` is a valid **`bind` source for `styleRanges`-capable widgets**
(`Text` / `Panel` / `Bar` / `Button`). The predicate resolves to a `0/1` number
the existing `styleRanges` extractor consumes, so the author drives a highlight
with a `max: 1` band — **no new visual primitive**. The engine itself draws *no*
selected/checked styling; the highlight is always author-wired (consistent with
the deferred `disabled` dim).

```typescript
Button({
  id: "t-loadout", label: "Loadout", role: "tab",
  bind: sel.cells.tab.is("loadout"),     // 0/1 → styleRanges
  styleRanges: { max: 1, entries: [
    { upTo: 0, color: tokens.color.panel.default }, // value 0 (inactive) → dim
    { color: tokens.color.ok },                      // value 1 (active)   → highlight
  ] },
  selected: sel.cells.tab.is("loadout"), // SAME predicate, a11y
  onPress: "selectLoadout",
});
```

The `.is(v)` comparand is **typed to the local cell's value type** — a string
cell's `.is(3)` is a compile error. For state refs, `stateEquals(ref, v)` carries
the ref's value type instead.

### `selected` / `checked` (a11y state)

`selected` and `checked` are **reactive a11y state**, each an optional
`Predicate`. There is **no static-boolean form** — a `selected: true` would
duplicate the runtime selection and desync from the highlight, so the API refuses
it. They resolve in the focus-rect build and ride the renderer→app focus readback,
where a screen reader reads them. Wire them from the **same predicate** as the
highlight `bind` (as above) and the two agree by construction.

`checked` is the toggle/checkbox/radio analogue; pair it with `role: "checkbox"` /
`role: "radio"`.

### `valueText` (a button that shows its value)

`valueText` is an optional array of `{ when?, text }` cases on a `Button`. The
first case whose `when` predicates **all** hold supplies the button's visible
text; a case with no `when` always holds, so a last case can be the default. When
no case holds, the button shows its `label` (empty for a `labelledBy` button).
Use it for a setting that cycles: one button, named by a `Text` beside it through
`labelledBy`, showing the current value (`"ON"`, `"SYSTEM (ON)"`). The button
keeps its id while its text changes, so focus stays on it after a press. A text
change relays out like a bound text change; a settled frame does no work.

```typescript
Text({ id: "monoLabel", content: "MONO AUDIO" });
Button({
  id: "mono",
  labelledBy: "monoLabel",
  onPress: accessibilityAction("monoAudio", "cycle"),
  valueText: [{ when: [stateEquals(accessibility.monoAudio, true)], text: "ON" }, { text: "OFF" }],
});
```

### `visibleWhen` and `Switch`

`visibleWhen: Predicate` on **any** widget conditionally hides it. A false
predicate sets the node `Display::None`: it is excluded from layout size, draws
zero rects/glyphs, and its focusables become unreachable (and are never picked as
initial focus). A `true` predicate restores all three.

Hiding a subtree does **not** tear down `localState` cells declared above the
toggle — a cell's value round-trips across a hide/show. (Visibility is applied in
the layout/draw/focus walks, never in the reconcile walk that owns cell scopes.)

`Switch(cell, map)` is **pure SDK sugar** over `visibleWhen`. It expands a
string-cell's `{ value → subtree }` map into an array, injecting
`visibleWhen: cell.is(key)` onto each subtree. Splice the result into a
container's `children`; exactly the subtree whose key equals the cell value is
visible:

```typescript
VStack({ localState: sel.scope }, [
  HStack({ role: "tablist" }, [tab("loadout", "Loadout"), tab("stats", "Stats")]),
  ...Switch(sel.cells.tab, {
    loadout: LoadoutPanel(),
    stats: StatsPanel(),
  }),
]);
```

Keys expand in **lexicographically-sorted order** so the emitted array is
byte-identical between TypeScript and Luau (Luau table iteration order is
undefined, so the sort is load-bearing for cross-runtime wire identity). A subtree
that already carries a `visibleWhen` is rejected — `Switch` owns that field. The
canonical end-to-end example is the tabs demo in the engine's source
repository (`content/dev/scripts/tabs-demo.ts`, not in the SDK bundle).

### Accessible name, role, and `disabled`

- **Name (one-of).** An interactive widget (`Button` / `Slider`) and `Image`
  require **exactly one** of `label` (the accessible name) or `labelledBy` (the
  id of an authored node that names it). Neither or both is a factory throw and a
  named load-time bridge error — never a panic. Passive widgets (`Bar`, `Text`,
  containers) need no name.
- **`role`.** An optional `role` override; absent, a widget keeps its implicit
  role (`Button`→button, `Slider`→slider, `Bar`→progressbar, `Image`→image,
  containers→group, `Text`→none). The closed `Role` set adds the selection-aware
  roles `tab` / `tablist` / `checkbox` / `radio` / `listitem`. A `role` override
  does **not** introduce a name requirement.
- **`disabled`.** `disabled` is the one a11y bit with teeth: a disabled widget is
  skipped by focus navigation and initial-focus, ignored by the pointer/hover
  paths, and cannot be activated. Write `true`, or a
  [Bool expression](#expressions-in-widgets) that turns it on and off with state.
  The visual dim is author-wired (theme / `styleRanges`), not engine-drawn: give a
  button's `bind` the same expression and a `styleRanges` band for 1. Omitted
  (`false`) by default and skip-serialized.

```typescript
Button({ id: "save", label: "Save", onPress: "save", disabled: true });
Slider({ id: "vol", labelledBy: "volumeTitle", bind: options.master,
         min: 0, max: 1, step: 0.05, capturesNav: ["nav.left", "nav.right"] });
```

### Image alt vs. decorative

An `Image` requires exactly one of:

- `label: "..."` — alt text (the accessible name), for a meaningful image; or
- `decorative: true` — the image is purely ornamental and is hidden from the a11y
  tree (no alt text).

Neither or both is a factory throw + named bridge error.

```typescript
Image({ asset: "ui/portrait", label: "Player portrait" }); // meaningful
Image({ asset: "ui/divider", decorative: true });           // ornamental
```

### Modal naming (`accessibleName` / `role` on the tree)

The `Tree` envelope carries optional `accessibleName` and `role` that annotate
the tree's root group — the name a screen reader announces when a modal (dialog /
menu) takes focus. Both are optional and skip-serialized when absent, so a tree
without them deserializes byte-identically to its pre-G2 wire form.

```typescript
Tree(
  { anchor: "center", offset: [0, 0], captureMode: "capture",
    role: "group", accessibleName: "Pause menu" },
  pauseMenuRoot,
);
```

### `Announce` — live-region messages

`Announce(props, text)` is a **non-visual** widget: a live-region message routed
to the platform a11y layer. `text` is the **positional second argument**;
`priority` (`"polite"` | `"assertive"`) lives in props and defaults to `"polite"`
(round-tripping to omission). Layout reserves zero space and draw emits zero
glyphs — it exists only for assistive technology. A garbled `Announce` is a named
load-time error, not a panic.

```typescript
Announce({}, "Settings saved");                       // polite (default)
Announce({ priority: "assertive" }, "Connection lost"); // interrupts
```

### Proving the type-safety surface

There is no `tsc` CI; per-kind narrowing is proven two ways, both committed:

- **Typedef snapshot tests**, in the engine's own test suite, assert
  the emitted `.d.ts` / `.d.luau` narrows per kind — `content` is a `Text`-only
  prop (so a `Button({ content })` is a type error), `Bar` requires no name, the
  interactive widgets carry the `label` xor `labelledBy` union, `Image` narrows
  to `label` xor `decorative`, local-cell `.is(v)` is typed to the cell value
  type, and `stateEquals(ref, v)` is typed to the state-ref value type.
- **`@ts-expect-error` fixtures** (the engine source repository's `content/dev/scripts/reactive-ui-fixture.ts`, not in the SDK bundle)
  are a documented review gate: each marked line MUST be a type error in an IDE;
  if a future change makes one compile cleanly, `tsc --noEmit` flags the now-unused
  directive and the gate fails.
