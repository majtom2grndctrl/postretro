# E16--particle-effects — research

Read at f39de6fdf; the brief's premises rechecked at 1ccedf295. Source reading only; `spike.md` holds what was run. Items marked *unverified* need a check at build.

## Today, by symbol

| Fact | Where |
|---|---|
| Additive, no depth write | `SmokePass::new`, `billboard.wgsl` header |
| Tint stored, never drawn | `ParticleParameters::tint`; `pack_sprite_instance` ("Tint has no GPU channel") |
| Built-in burst: nine particles, fixed curves and fan | `ParticlePool::new`, `drain_impact_particle_requests` |
| Its sprite is `impact`; no such art is in the repo | `IMPACT_SPRITE_COLLECTION`; `plan_sprite_array` turns no frames into a 1×1 placeholder |
| Contact data reaching the burst: point and normal | `ImpactParticleRequest`, `spawn_impact_effects_for_contacts` |
| No world collision; the resolver returns acceleration only | `ParticlePool::step_batched` |
| Burst seeding from entity, origin and a per-frame step count | `emitter_seed`, `EmitterBridge::update` (`state.step`) |
| World-space velocity, entity rotation ignored | `spawn_one` |
| Highlight peaks with the light behind the eye | `blinn_phong` with `N = V` |
| A connected client's weapon and frozen shot hold no damage type; the host's tuning leaves it out | `WieldableTuningPayload::modes_from_weapon`, `WieldableTuningPayload::weapon_descriptor`, `freeze_weapon_shot` |
| The build knows one texture root, the map's own mod; no flag or caller names the engine's; an unbaked sprite falls back to its PNG without failing | `resolve_texture_root`, `bake_sprite_textures` |
| A status's emitter is dropped while its body is undrawn, and its burst repeats when the body shows again | `StatusPresentation`, `EmitterBridge::update_attached` |
| Map sprites bake by the emitter's `sprite` key | `billboard_sprite_collections` in `level-compiler` |

The per-frame step count means today's random stream depends on frame rate. Per-burst seeds fix that.

## What each peer knows about a contact

| Producer | Body | Surface | Shot direction |
|---|---|---|---|
| Host's own hitscan and projectile | entity | nothing | projectile only; the fire aim is in scope for hitscan |
| Client's predicted shot | entity | nothing | same |
| Host, for a client's shot | entity from the declaration | nothing | from the shot |
| Observer cue | `WeaponCueContact::target`, optional | nothing | derivable: anchor to contact, or the drawn projectile's travel |

- `target` maps to a local entity and its class. It can be absent, or already despawned. Network ids are never recycled (`NetworkIdAllocator`), so a remembered body is never confused with a new one.
- Static triangles: `SurfaceTable` holds triangle to texture name. `level_content_digest` does not hash texture names, so two peers with different textures may draw different bursts. Cosmetic.
- Movers: per-face texture lives in `KinematicGeometry`; `MoverCollider` drops it, and the cue names no mover. The observer casts at the mover's drawn pose and falls back to the surface default.
- parry3d 0.31.1: `RayCast for TriMesh` returns `hit.with_subshape(triangle_id)`. `RayIntersection::feature` is the triangle's own face side, not its index.

## Draw order

Opaque world, movers, meshes → **cutout sprites** → glossy floors' colour chain → glossy overlay → Ghost Pass (copies scene depth) → planar group → SSR → fluid → additive sprites → fog.

- Today the planar mirror already draws billboards and particles, and SSR never does (`rendering_pipeline.md` §7.3a). Cutout sprites join water's SSR and the glossy floor's because they enter the opaque scene. The floor's colour chain records after every opaque pass and before the overlay, from a highlight-free colour each opaque pass also writes. Additive ones stay out.
- `rendering_pipeline.md` §7.3a says the fluid mask and SSR read scene depth, so a cutout sprite above water masks it correctly only if drawn before both.

## Light direction from the list, brightness from the bake

Baked scatter (PRL 47/48) is RGB with no direction. The chunk light list has positions and no visibility. Direction alone from the list makes a wall leak, as shimmer does now. So:

1. Weight each listed light by its unoccluded contribution at the sprite's centre.
2. Resolve one mean direction and how strongly the lights agree on it.
3. Scale the baked colour by the phase at that direction, blended toward flat as agreement falls.

Zero baked light gives zero glow. One direction per sprite also replaces shimmer's fragment loop. That is worth having for close smoke, where shimmer costs several times more per covered pixel (`spike.md` H1, H3).

**Baked glow direction** (fallback): bake a direction beside the scatter colour. It honours walls and bake-only lights and needs no light walk at runtime. Its memory, bake time and animated deltas are not costed. Taken up only if the first lighting read rejects the light list; the spike found the light list cheap enough.

## Collision cost

- Measured on the Intel Mac: 0.25–0.65 µs a cast, movers included (`spike.md` H5). A cast per particle per frame at the global budget would be tens of milliseconds, so each particle casts a few times in its life.
- Rival, the whole path at spawn: simplest, but it puts a crowded tick's cost in one frame and misses every later mover. Staging was not prototyped (`spike.md` H5).
- Rival, a time limit by the clock: it adapts to the machine, but one hiccup drops collisions and no run repeats.
- Rival, a limit measured at level load: rejected by the owner, since seamless loading leaves no quiet moment. A benchmark the player starts, recommending every setting, is its own brief (owner).
- Precedent: DarkPlaces traces rain once at spawn, and casts every step for any particle with `bounce`.
- The trace must include drag, gravity and force volumes, or the drawn path and the traced hit disagree. The invariant is the Acceptance row, not the method.

## Surface rivals

**A. Ships:** `defineParticles(name, layers)`, plain objects with `blend`. It says *particles* because `Effect` already names an impact policy's step in the SDK. One shape for every consumer, readable as data.

**B. Layer builders:**
```ts
export const robotHit = defineParticles("robotHit", [
  cutout("bolt_scrap", { burst: [4, 7], collide: bounce(0.4) }),
  additive("spark", { burst: 12 }),
]);
```
Shorter, and each builder types only its own fields. Adds four exports and two generic words, `cutout` and `bounce`, to the SDK root.

**C. Name from the binding,** as `defineStatus`: `const robotHit = defineParticles([ … ])`. Shorter, but a map then depends on a TypeScript variable name, and Luau still passes one.

**D. Keep `emitter()` and add fields.** Least churn. Leaves one layer per effect, so an impact needs several emitters, and leaves the trail and the emitter as two spellings of one thing.

## Layer fields against other engines

Read from source: Godot `ParticleProcessMaterial` and `GPUParticles3D`, Unity's particle modules, DarkPlaces `cl_particles.c`.

| Control | Elsewhere | Here |
|---|---|---|
| Spawn volume | Godot `emission_shape`; Unity Shape; DarkPlaces `originjitter` | `spawnArea`, sphere or box |
| Start angle and turn | Godot `angle`, `angular_velocity`; DarkPlaces `rotate` | `rotationDegrees`, `spinDegreesPerSecond` |
| Random start colour | Godot `color_initial_ramp`; DarkPlaces `color` | a pair in `color` |
| Curves over life | Godot and Unity, most fields | size, opacity, colour, emissive |
| Drag, bounce, streak, inherited velocity | all three, in part | `drag`, `collide`, `stretchMs`, `inheritVelocity` |
| Turbulence, sub-emitters, following a source | Godot and Unity | not in this brief; each can join as a field |

**Names.** The SDK already says `lifetimeMs`, `…OverLifetime`, `spreadDegrees` for a half-angle, and `emissive` for a sprite's own light; `glow` there is an animated object on models. *Aim* there is a weapon's, and *gravity* is metres per second squared, so a multiplier is `gravityScale`. `blend` says what the draw does. A name for the matter misleads: flying blood is airborne and covers.

## Hit mapping

The brief ships a surface declaration. `resource_management.md` §3 already hangs footsteps, impact effects, ricochet and decals off one material, `audio.md` plans impact sounds by surface, and the roadmap picks surface decals as it picks the burst.

`parse_prefix` keeps everything before the first underscore, so `Metal-Panel-004_Section-003` has the prefix `Metal-Panel-004`. Matching the start of the name spares an author one entry per numbered variant.

**The kind of impact is the damage type.** Weapons, modes, enemy attacks, statuses and crushers already carry one, and `resist` already keys by its name. A second noun would make authors state one fact twice.
- Where look and damage differ, as a fist and a bullet may, the mod declares another type. A type with an empty matrix costs nothing in play.
- Rival: a separate `impactKind` on each weapon and attack. It parts look from damage at the price of one more thing to declare and keep in step.
- Rival: a full table of surface by type. It grows with every surface and every weapon. Rows for the exceptions, over a default on each side, do not.

**Particles-only map:** `impactParticles: { surfaces: { metal: … }, surface, body }`. Smaller, but stains, marks and impact sounds would each repeat the list of textures.

**`materials.toml` key per texture:** only prl-build reads that file, so it needs a baked section and a recompile to try an effect. The declaration hot-reloads.

## Commitments this changes

| Commitment | Change |
|---|---|
| `entity_model.md` §8: spin is live; live particles are never evicted; particles take gravity and push only | spin fixed at spawn; settled cutout pieces yield; optional collision |
| `player_options.md` §4: tiers are cost levers, never correctness switches | particle quality decides how much debris collides in a crowded frame |
| `rendering_pipeline.md` §7.4: every sprite adds; highlight with `N = V`; shimmer walks every light per pixel | two blends; forward scatter; one direction per sprite |
| `scripting.md` §10.1: `emitter()`, presets, `setSpinRate` | one effect definition; rate scale only |
| `networking.md` §Ownership and identity maps: cue receivers never re-read weapon descriptors; `entity_model.md` §2: a remote shot's cue names no weapon | the cue names the weapon and damage type, and each peer reads that weapon's `impact` and glow from its own descriptor |
| `networking.md`: one built-in burst | one burst per contact stands; the burst is chosen locally |
| `resource_management.md` §1.3: its example puts `fireball_NN` frames in `explosions/`, which the loader does not find | a collection's frames carry their own folder's name, at any depth, letter case ignored; a mod's collection beats the engine's |
| `resource_management.md` §3: hooks hang off the material prefix | impact hangs off a declared surface; the material prefix keeps shading |
| `drafts/sprite-png-retirement`: how the build finds its sprites is open | for collections, the build bakes every folder it finds |
| `ready/E23--accessibility` I2: every luminance source passes a clamp | layer `emissive` and scripted throws exempt until the source floor |

## Pinned orderings

| Id | Scenario | Ordering | Expected |
|---|---|---|---|
| P1 | A hit's policy removes the body on the hit's tick. The burst is drawn later: at the frame's drain, at a client projectile's arrival on the host, or when the observer's render tick reaches the cue. | A simulating peer reads what was hit at the contact, before the policy runs. A cue's peer reads the live body, else the one it remembers. | The body's own effect plays. The surface default never plays for a contact that named a body. |
| P2 | A contact and the policy it fires throw one effect at one point on one tick. | Throws take their order within the tick. A reaction drains after all of a frame's ticks, and its throw takes the tick and order of the event that fired it. | Two bursts with different draws, the same on every run and at every frame rate. |
| P3 | A bouncing piece has made every cast one particle may make, with life left, in a frame under the limit. | Its own cast count runs out before its lifetime. | It rests or ends at or before that last contact. |
| P4 | An emitter with a burst layer goes to rate scale 0 and back, is hidden and shown, or lives through a reload. | The burst is spent before the change. | No second burst. An emitter hidden from the start holds its burst until shown. The same holds for a status's emitter while the status lasts. A reload that edits the effect's layers restarts nothing: a layer in the same place in the list that has thrown its burst stays spent, whatever its new delay. |
| P5 | A reload lands between an effect's throw and its particles' end, or names a sprite the level did not load. | Reload commits before the next throw. | Old particles keep the old layers. New throws take the new ones. A missing sprite never borrows another's. A mod folder added over an engine sprite in use takes over at the next level install; until then the engine's art draws. |
| P6 | The limit is spent in a frame where a piece in flight is due its next stage and a new burst spawns. | One ranking covers both, by how noticeable each is, not by age. | A piece that loses collision passes through from there on and never regains it, so none wakes inside a wall. |
| P7 | The host removes a body while a client's projectile is flying at it. The client still draws the body and declares the hit. | Removal comes before the declaration. | The host reads the declared id against the bodies it remembers, and its cue keeps the id. Damage is still refused. Every peer throws the body's effect. |
| P8 | A scripted run passes the cast limit on a tick no capture draws, or on one that several draw. | Presentation advances before any view of the tick is drawn. | The ranking never reads a capture's camera. The same pieces keep collision whatever the run captures. |
| P9 | A thrown effect's delayed or timed layer is waiting when its source despawns, a reload edits its effect, or the level unloads. | The throw comes before each. | It keeps its point, direction and layers through a despawn and a reload. An unload drops it, and none throws in the next level. |
| P10 | An emitter, a status's included, is hidden, or its rate scale goes to 0, while a layer's delay or timed rate is running. | The change comes before the layer is done. | Hidden, its time stops and goes on when shown. At scale 0 its time runs on: the rate's window can pass unused, and a due burst still throws. |
| P11 | A hit lands on the last tick of a frame longer than its particles live. | The burst is drained, then every particle steps by the frame's time. | A new particle steps only by the time since its own tick, so it is drawn near the hit. One thrown on the frame's first tick may have ended, and is not drawn. |
