# Animated Model Glow — Design Contract

Branch `animated-model-glow`, from `main` at `f802b3cde`. Every agent reads this first, then its brief.

## Goal

A model's glow tells a player what a weapon or NPC is doing. Scripts declare it: a steady level, a pulse, a flicker, a curve, or a level that follows a weapon's heat, charge or cell. An animation state can carry its own glow. Every animated glow passes the photosensitivity limiter. The rocket's one-off flicker retires into this system.

## Decisions

Owner, 2026-12-23, unless marked *session*.

1. **Glow is declared in script, not in the glTF.** `glow` sits on `mesh`, on each `mesh.animations` state, on `weapon`, and on a projectile's `model` body. The glTF keeps `extras.emissive`: the authored strength that glow multiplies.
2. **One glow per drawn model, per instance.** It scales every material of that instance alike. Two instances of one model animate independently.
3. **The rocket's implementation retires in full.** No alias, no fallback. See Retired, below.
4. **The rocket's UV ripple goes too** (*session*; reverses what the owner was told on 2026-12-23). It moves the glow ±6% at 11 Hz per texel. Keeping it keeps the material flag, uniform word and shader clock that decision 3 retires, and the limiter cannot see variation inside a texture.
5. **A projectile's light can follow its body's glow.** `light.followGlow: true` multiplies the light's authored intensity by the presented glow strength, after the limiter. Colour stays the light's own. Only a `model` body with a `glow` can be followed.
6. **An animation state's glow replaces the mesh's glow while that state is current.** The state is already on every peer, so this adds nothing to the wire.
7. **Other characters' weapon state does not cross the wire here.** The owner made it conditional on scope. It needs a field beside the record the weapon-clips brief reserves, and NPC weapon state lives only on the host. It becomes its own brief.
   - One function answers "what are this holder's heat, charge and cell for this weapon?". That brief supplies its missing answers and changes nothing else in this system.
   - A machine that runs the simulation answers for every holder, NPCs included. A connected client answers for its own pawn only.
   - An unanswered heat or cell keeps the last answer this machine had for that holder's weapon, overheat latch included (owner, 2026-12-24): rest would claim a cold gun the machine knows nothing about. One never answered shows rest: `cold`, `full`. Memory lasts while the holder exists, in hand or not.
   - Charge is never held over: no answer means no held shot, so `idle`.
   - A weapon whose own state lacks the resource its glow follows has answered. It shows rest: a client keeps its own `glow` while the host tunes the weapon.
8. **`charge` is a held shot; `cell` is the battery** (*session*). Both drive glow, under separate names.
9. **`byHeat` can run on visual heat** (owner, 2026-12-24). A weapon with no heat resource may state its own in the glow, so an ammo gun warms as it fires and cools when it stops. No new builder: it is the heat idea modders know.
   - Presentation only. It never gates a shot, and nothing in gameplay, scripts or the HUD reads it.
   - Each shot adds `heatPerShot`, up to `hotAt`. A burst of three is three shots; one shot of many pellets is one. After `coolDelayMs` with no shot it falls by `coolPerSecond`. It cools in hand or put away.
   - The fraction is heat ÷ `hotAt`, shaped by an optional `easing` (owner, 2026-12-24, to shape how the plasma vents build). It takes the engine's existing easing words and curves; absent is `linear`. It shapes cooling as well as warming, since it maps the heat and keeps no history.
   - Nothing overheats, so `overheated` beside `visualHeat` is rejected.
   - A shot counts once, whatever prediction, replay or reconciliation does to it.
   - It answers for every holder whose shots this machine already observes. Where no signal carries them, the glow shows rest. No wire change is made for it.
   - A client knows a remote holder's shot but not its weapon, so it warms the one drawn in that holder's hand. Where that is ambiguous, the glow shows rest.
   - The reference rifle is the first consumer; the weapons that spread it inherit the glow.
10. **A charge can build on another glow** (owner's ask, 2026-12-24: plasma vents glow as the gun fires, and brighter as it charges). `byCharge.idle` takes a level, or any other weapon glow. No new name.
   - With no charge held the weapon shows `idle` as that glow stands. A held charge blends strength and colour from there to `full`, so a warm gun charges up from warm.
   - The inner glow keeps its own rules: its resource or `visualHeat`, its latch, its clock, its held-over reading. `byCharge` inside `idle` is rejected; it would follow one charge twice.
   - `full` stays a level, as do the ends of `byHeat` and `byCell`: nothing needs more.
   - The reference plasma rifle is the first consumer. Its vents are dark at rest.

## Scripting surface

```ts
// Proposed design
import { glow } from "postretro";

glow.steady({ strength, color? })
glow.pulse({ min, max, periodMs, color? })
glow.flicker({ min, max, rate, color? })
glow.curve({ periodMs, strength: [..], playCount?, color? })

// `weapon.glow` only. Each level is { strength, color? }.
glow.byHeat({ cold, hot, overheated? })  // overheated: any glow from the first group
glow.byHeat({ cold, hot, visualHeat: { heatPerShot, hotAt, coolPerSecond, coolDelayMs, easing? } })
glow.byCharge({ idle, full })  // idle: a level, or any weapon glow but byCharge
glow.byCell({ empty, full })
```

The Luau mirror has the same names, fields and defaults. Samples come from the shared pulse and flicker shapes that emissive volumes use; do not write a third copy.

| Rule | Value |
|---|---|
| `strength`, `min`, `max`, samples | Finite, ≥ 0, a multiplier on `extras.emissive`. The product clamps at `EMISSIVE_VALUE_CEILING` |
| `color` | Linear, three channels in `[0, 1]`; default white |
| `periodMs`, `rate` | Finite, > 0 |
| `playCount` | Absent loops. A whole number ≥ 1 settles on the last sample |
| Weapon-state glow outside `weapon.glow` | Rejected at parse |
| `byHeat` with neither a heat resource nor `visualHeat`, `byCell` without a cell | Rejected at parse. The `byHeat` error names both remedies |
| `visualHeat` on a weapon with a heat resource, or beside `overheated` | Rejected at parse |
| `heatPerShot`, `hotAt`, `coolPerSecond` | Finite, > 0; all required |
| `coolDelayMs` | Finite, ≥ 0; optional, default 0, as on the heat resource |
| `heatPerShot` above `hotAt` | Accepted: one shot reaches full |
| `byCharge` where no lane of the weapon or its modes charges | Rejected at parse |
| `byCharge.idle` holding a glow | Every rule of that glow applies, and its errors name `idle`. `byCharge` there is rejected |
| `followGlow` on a sprite body, or a body without `glow` | Rejected at parse |
| `min` above `max` | Accepted and swapped, as emissive volumes do |
| Unknown keys | Rejected inside a glow |
| `glow` on a model whose materials have no glow | Warns once per model per level; draws nothing |

## Invariants

- **No declared glow, no change.** Such an instance draws byte for byte as before. "Declared at strength 0" and "not declared" are different states on the GPU.
- **The instance record stays 80 bytes.** Glow fits the spare bits of its trailing vector. The skinned mesh, depth and ghost shaders share the record; the ghost look keeps its own packing. No new binding.
- **Linear interpolation.** Heat fraction is heat ÷ `overheatAt`, cell is charge ÷ capacity, charge is the HUD's held fraction. Strength and colour each interpolate linearly between the two levels.
- **`overheated` plays while the overheat latch holds**, not while the fraction is 1. Its clock starts when the latch sets. Without it, the `cold`–`hot` blend continues as the weapon cools.
- **Clock.** Curves run on the animation clock that poses use. Looping curves take a per-instance phase. A finite curve starts at spawn. A state's glow starts when the state is entered, looping or not, and takes no phase. A looping state's glow carries on when the mesh moves between a base state and its directional variants that share one glow (owner, 2026-12-24): steering is not a new state to the author. A one-shot restarts, as its clip does.
- **Order.** Glow resolves once a frame, after animation stamps resolve and before the light bridge packs, so a following light and its body show one value.
- **Who glows with what.**
  - Body: current state's glow, else `mesh.glow`, else none. A directional variant (`_left`, `_right`, `_backward`) without its own glow takes its base state's.
  - A mounted, holstered or first-person weapon: its `weapon.glow`, else none.
  - A weapon entity lying in the world: its `mesh.glow`, else its `weapon.glow` at rest.
  - Base attachments and worn gear: none.
- **A mount knows its weapon.** An attachment that came from a weapon mount records which weapon. Two weapons that share a socket and model still count as a change. Each peer derives it; it never persists or replicates.
- **Limiter** (`rendering_pipeline.md` §7.8).
  - One clamp per glowing instance, keyed by that instance. The first-person and third-person copies of a weapon hold separate clamps.
  - Every declared glow is limited each frame, drawn or not.
  - An entity that declares a glow only at times (one animation state has one, the next and the mesh do not) presents `AUTHORED_GLOW` at the others. It draws like undeclared and keeps the clamp's history.
  - A glow that a light follows is also judged on the light's own swing: a white source that saturates at the brightest strength the glow declares, or at 1 if that is dimmer. A following light is never capped (owner, 2026-12-23): caps stay high enough for deliberate excess. Body and light both show the final value. A bright exhaust reads as white throughout, so the body's clamp alone would pass a strobe the light shows.
  - The judged input is strength × the luminance of the mean glow colour under the tint, capped at 1, on the model's brightest untinted material. The light's judge is untinted. The mean is taken over non-black texels at full resolution. One function computes it for the bake and the model loader.
  - It uses the ghosts' presented-frame time, enable flag and unpresented-frame merge. Capture bypasses it.
  - Scripts and gameplay never read a limited value.
  - A red swing counts when the colour at either end of it is saturated, however many frames it takes (owner, 2026-12-24). The rule is shared: screen effects, emissive volumes, model glow, following lights and ghosts all take it.
  - Emissive volumes are judged as models are, by shown luminance with the tint in it (owner, 2026-12-24; narrows the 2026-11-20 rulings on colour strobes).
- **Presentation only.** `glow` and `followGlow` follow `viewmodelMotion`: absent from the wire, the tuning payload and the mod digest. No replicated light intensity changes. Neither version constant moves.
- **Hot reload.** `weapon.glow` applies live. `mesh.glow` and a state's glow wait for the next level load, as the rest of `mesh` does.
- **Layering.** `layering_invariants_hold`. Evaluation and clamping live in `render-cpu`, which stays free of wgpu.
- **No steady-state allocation** on the frame path. No `unsafe`.

## Retired

Removed with their tests, docs and library text:

- `extras.emissiveFlicker` and its parser. A glTF that still carries the key gets a warning that names `glow`.
- The flicker flag on submeshes, material identity and the model uniform; its shader branch.
- `ProjectileLight.flicker` and the hand-written exhaust pulse sampler.

Kept, because nothing here replaces them: the rocket's model, textures and smoke, and the shared constructor that builds a projectile's light for local shots and observers. The rocket declares its old pulse as a `glow.curve` in dev content, and its light follows.

## Tracks

Sequential on this branch, one build at a time. Track 1 landed at `da5ec34f2`, track 2 at `fe0be989a`.

| Track | Owns | Model |
|---|---|---|
| 1. Surface | `foundation`, `entities` descriptors, `scripting-core`, typedefs, `sdk/`, mod digest and tuning strip | opus |
| 2. Glow and limiter | `render-cpu` evaluation, packing and clamp; the shared mean-colour function; `renderer` instance record and mesh shader; retiring the flicker in `model`, `render-cpu`, `renderer` | opus |
| 3. Wiring | `postretro` frame order, weapon-state lookup, mount identity, first person, projectile light; rocket and dev content | opus |
| 4. Prose and proof | `docs/`, `context/lib/`, proof capture, roadmap, the follow-up brief's seed | orchestrator |

Compile-forced edits outside a row are allowed and reported. New work lands in new modules, never appended to a file past the size threshold (`development_guide.md` §2).

## Acceptance

Record test counts. A filter matching nothing prints `0 passed` and exits `ok`.

| Track | Check | Expected |
|---|---|---|
| 1 | Descriptor tests, both runtimes | Every form parses alike from TypeScript and Luau. Each rejection rule refuses its case and permits the nearest legal one |
| 1 | Typedef snapshots; `sdk` type tests | Pass. `byHeat` on `mesh.glow` is a type error |
| 1 | Digest and tuning tests | Peers that differ only in `glow` or `followGlow` agree |
| 2 | `cargo test -p postretro-render-cpu --lib glow` | Interpolation at 0, ½ and 1; latch on and off; finite curve settles; phase separates two instances; strength 0 differs from undeclared |
| 2 | Limiter tests, with the independent transition counter | A full-swing flicker presents at most 3 flashes in any second at 30, 60 and 240 Hz. A slow pulse passes unchanged. Limiter off passes all. A failed frame restores every clamp. A despawned key is dropped |
| 2 | GPU frame test | Undeclared is byte-identical to before. Declared scales and tints the glow alone, and the highlight-free target matches |
| 2 | `cargo test -p postretro-renderer dx12_fxc -- --ignored`; `pipeline_budget` | Pass, limits unedited |
| 2 | `git grep -n -i -E 'emissive_?flicker\|exhaust_pulse' -- crates sdk docs content` | Only the retired-key warning and its test, once track 3 lands |
| 3 | Weapon-state lookup | Host answers for local, remote and NPC holders. A client answers for its own pawn, and gives rest for others |
| 3 | Mounts | A switch between two weapons that share a model changes the glow on that frame |
| 3 | State glow | Starts on entry, ends on exit, restarts on re-entry; falls back to `mesh.glow` |
| 3 | Projectile | Light intensity equals authored × presented strength on the same frame, on the host and an observer |
| 3 | Rocket, limiter on and off | Both glow series reported. Any softening is stated, not tuned away |
| 1–3 | `cargo test -p xtask layering_invariants_hold` | Pass |
| 4 | Capture: two NPCs out of phase, and a prop at two times | Opened and looked at |

**Manual, owner or a windowed run:** a hot, overheated and charging weapon in first person, bloom included, since capture excludes the viewmodel; the rocket in flight with its light; reduced flashing on and off.

## Results

At `70bfa43fd`, Windows, GTX 1660 Super, 2026-12-24. One function was renamed after the full suite ran, and the engine crate's tests were run again on it.

| Row | Result |
|---|---|
| 1, 2, 3: tests | Pass. Full suite with the capture feature, less the `postretro-cli` crate: 21,460 passed, 3 failed, 221 ignored. Three network delay tests failed while other suites ran beside them, and passed alone. None of the three failures is this branch's: `smooth_specular_matches_the_frozen_pre_change_function` fails on `main`, and two `xtask` `mover_shot_gates` tests fail on mixed Windows path separators |
| 2: `dx12_fxc`, `pipeline_budget` | Pass, limits unedited |
| 2: retired keys | Only the warning and its test |
| 3: rocket | Limiter off, the swing is 0.864, within 0.01 of the old pulse. Limiter on, 0.792: about 8% softer |
| 1–3: layering | Pass |
| Decisions 9, 10: visual heat and charge | Pass. The plasma vents, on the owner's own numbers, reach 0.216 after 8 bolts and 1 after 14, and 1.33 in a 2 s charge. With the limiter on, each of the last bolts' jumps takes up to 0.05 s and a full-charge release up to a third of a second; the fade is unchanged |
| 4: capture | Looked at. Two warriors pulse out of phase. The shotgun and the rifle, posed as a player holds them, show their charge and heat |

Preflight: fmt, clippy, the release check, the crate graph and both reducers pass. `postretro-cli`'s tests do not compile on Windows, on `main` as here.

Changed while building:

- After the first full run, reviews and the owner's playtests added decisions 9 and 10, held-over readings, one glow clock across directional variants, one red-flash rule for every limited value, and volumes judged by shown luminance.
- The dedicated digest test went: `digest_ignores_declared_entity_descriptor_lanes` covers that row.
- A following light was first judged at strength 1. It is now judged at its glow's own peak, so no light is capped.
- The charge demo moved from the pistol to the shotgun, and the heat demo from the SMG to the rifle. Almost none of the first pair's glow faces the player.
- The rocket's smoke is fuller, spreads wider and swells sooner, and the reference pistol and rocket carry more reserve ammo. The owner asked for both.

The owner played the rifle's heat glow, and tuned the vents' build-up and charge glow in play. The full suite ran before that tuning; the engine crate's tests ran again after it. Not verified: the other manual rows below the acceptance table, a real host and client session, the Mac's AMD GPU, the Luau type checker, and `sdk-check`.

## Non-goals

- Replicating heat, charge or cell to observers: the follow-up brief.
- Changing glow from a running script or reaction.
- Separate glow for parts of one model. Every shipped weapon has one material.
- Glow that lights the world, apart from `followGlow`.
- Glow on ghosts, which draw unlit.
- The limiter gaps `E23--photosensitivity-source-floor` owns: dim saturated red (which `main` limited on volumes), colour strobes of equal luminance, a following light's dim swings, budgets shared across sources, and a strobe made by swapping weapons.

## Open questions

None.
