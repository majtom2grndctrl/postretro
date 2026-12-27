# E16--particle-effects — plan of record

mode: resumable
status: approved
read at: d011958ed

## Resume state
- **Claim:** move-only commit `d011958ed`, pushed to `origin/main` 2026-12-26. Branch `E16--particle-effects`, cut from it.
- **Source verification:** four read-only reviewers re-opened the symbols cited by Decisions, Path and `research.md` at `d011958ed`: simulation, renderer, scripting and assets, netcode. The integrator re-read the cue build and delivery, projectile retirement, hit ingestion, audience routing, the presentation step, the sprite lookup, bake and install, and the frame's pass order.
- **Baseline binaries:** `target/particle-baseline-a67e16b75/` holds the release engine (`dev-tools`), `prl-build` and `scripts-build` from the spike. No source outside `context/` changed between `a67e16b75` and `d011958ed`, so they are the "before the first commit" side of rows 65 and 69. `target/` is not committed: if it is lost, rebuild at `d011958ed`.
- **Builds on the Windows machine** take a slot from the session "Windows PostRetro Agent" first: every Cargo build, test, bake, capture and GPU run (owner, 2026-12-26). Workers run no Cargo.
- **Approved** by the owner 2026-12-26, the cue's shot origin included. Every task runs through preflight and review with no per-task check-in. Stop only for a false Decision premise or a material change to a Decision or Acceptance row.

## Corrections
No false Decision premise. Claims that moved, or that the brief leaves out, each with the approach.

**One wire addition, confirmed by the owner**
- `research.md`, an observer derives a shot's direction from "anchor to contact, or the drawn projectile's travel" → an impact cue's only anchor is its contacts, so a hitscan has no start point there. A projectile's travel is zero, or absent, when the cue comes late. Row 60 asks for the direction on every peer. → `WeaponCue` also gains one optional **shot origin** (three `f32`) on an impact cue, in the same version bump. Direction is contact minus origin, per pellet. `WeaponCueContact` stays unchanged, as §Wire format says. The host knows the origin of every shot (`AuthorizedShot::fire_origin` for a client's).

**Hits**
- `spawn_impact_effect_at` and `spawn_impact_effects_for_contacts` are the one chokepoint → holds; its six callers know unequal amounts. → The request carries identity, frozen at the push: body class, weapon, damage type, direction, surface, tick and order in the tick. The drain picks the effect. The drain runs after the frame's removals, so the entity id alone is not enough.
- **Burst requests are capped at 128 a frame** (`MAX_PENDING_IMPACT_PARTICLE_REQUESTS`), the newest dropped. Row 44 forbids that drop. → The queue grows while the particle budget has room, and keeps its storage.
- "A peer remembers what a body was" → identity is lost in three places today: `ingest_hit_declaration` turns a removed body into no target, the cue is frozen from that, and `materialize_observer_weapon_cue` turns an unknown target into the world. → `ContactHit` gains a body known by network id alone. The memory follows the bounded `MAX_PRESENTED_IMPACTS` pattern, records on the despawn path, not in `clear_identity_state` (which stale-map repair also calls), and clears after the last retirement on demotion.
- "Movers at the drawn pose" (`research.md`) → an observer presents a cue late, while movers draw at present time, so the drawn pose may have left the contact. → Cast at the mover's pose at the cue's tick, which the client's mover history keeps; then the surface default.
- Surface lookup → parry gives the triangle, but `static_ray_hit` and `StoppingMesh::cast_ray` drop it, `MoverCollider` keeps no textures, and `SurfaceTable` is private to `physics`. → The lookup lives in `physics`, casts with `StopRule::Shots` so a grate that passes shots is never the answer, and reaches one sphere radius past the contact. A zero normal throws the default.
- Cue names → an over-long name fails `WeaponCue::is_valid` and drops the whole cue, sound included. → Leave out the name alone, and warn once.
- `playSound`'s audience rule → `SystemCommandQueue::push` keys it on `PlaySound`. → `spawnParticles` joins that match. A command anchored at contacts is never forwarded; each machine runs a shot's own event, so it throws locally.

**Emitters and timing**
- P4 and P10, a status's emitter → its state is keyed on the drawn list, so hiding drops it. → Key it on the status track.
- `running_tick_boundary_secs` places a tick in its frame → only inside the tick loop. A client's predicted hitscan, an observer's cue and capture runs drain outside it. → The request carries its age, set by each producer.
- Drag is applied once per frame, so the path itself depends on frame rate → a trace cannot agree with it. → A colliding layer integrates in fixed steps from its throw and draws between them, so the traced and the drawn path are the same points.
- Trail → a remote copy has no `ProjectileComponent`, so its flight direction comes from how its drawn position moves, and from its launch direction for the first particle.
- "Else the target's centre" → `body_centre` is in the app crate. → It moves down to `sim`.
- `PresentationWorld` holds no collision world, movers or poses. → The windowed and the capture host both supply them.
- `ProjectileTrailVisual` accepts unknown keys, so a removed trail field would pass silently (row 3). → The handle replaces it whole.
- Status and faction lists refuse the whole manifest on a bad entry. → Effects and surfaces copy ghost styles, which drop one entry. A descriptor that names a dropped effect stands.
- Movers have their own `setSpinRate` and `spin_rate`. → They stay.

**Assets**
- `prl-build` knows no engine content root → it gains `--core-root`, as the engine has, and every launcher passes it: the `postretro` tool, `dist`, `sdk-dist`, `sdk-check`, `xtask`.
- Only a map emitter's collection reads its baked file today, a missing sprite borrows the level's first one, and no frames draw a white square. → All three go, with row 13 checked on the baked file.
- `content/dev` names some sprites by a direct `.png` path, which never bakes. → They become collection names.
- `sprite_collection` lookup keeps the case of the name asked for, so a name with capitals finds nothing on any disk. → One resolver for build and runtime.

**Renderer**
- Draw order in `research.md` omits the sky (end of the world pass), glass and mover panes (sorted with fluid) and the projectile ghosts (after additive sprites). → The cutout pass goes between `record_skinned_mesh_pass` and `record_glossy_overlay_pass`. The sky needs nothing.
- A glossy floor reflects the highlight-free colour, which each opaque pass also writes on frames that draw one. → The cutout pass has a one-target and a two-target form, or the floor would show the background at the sprite's depth.
- `record_draws` plans, uploads and draws in one call → split into one upload and a draw per blend. The mirror draw has its own buffer and splits the same way.
- `ModRenderProfile` derives `Eq` and `Uniforms` has no free slot → pixels-per-metre goes in a small uniform the sprite pass owns.
- Vertex storage buffers go from 6 to 8, the limit, and the fragment stage is at 8 now → all new per-particle data goes in the instance.
- `billboard_cone_aim` gives point and directional lights half strength in the highlight. → The new direction resolve does not reuse it.
- **The sun is in every cell's light list.** On a map with sunlight, an indoor sprite's glow leans toward the sun wherever a baked light also reaches it. This is the brief's accepted limit, but it covers a whole sunny map. → Build as decided. Row 64's read includes a sunny map, so the owner can judge it.

**Neighbours**
- `E16--melee` is being built now and also advances `WIRE_VERSION` (53) and `SNAPSHOT_VERSION` (34). → This branch takes 54 and 35. Whichever lands second takes the next numbers. If melee lands first, its strike contacts carry the new identity.
- `TUNING_PAYLOAD_EPOCH` (23) advances too, since the trail inside a projectile changes shape.

## Delegated answers
Starting values. Task 16 tunes them, and the report gives the final ones.
- Pixels per metre — **32**, as in the brief's example. Rotation in **16 steps**. Scatter bias **60**.
- Budget split of 65,536 — **16,384 cutout, 49,152 additive**.
- Thrown layers waiting or running — **1,024**.
- Casts for one colliding particle — **12**, where the spike timed 4. A traced stretch is one straight chord, and the particle is drawn on it, so its count follows from how far a chord may leave the true path: one sprite pixel. Each stage covers at most **a quarter of the life**, and the last covers the rest of it.
- Cast limits a frame — **200, 400 and 750**.
- Row 21's tolerance — the share of the quad covered, or light added, stays **within 10 percentage points** of the full-size art. The mip chain stops at 4 texels on the short side, since a 1-texel level can only be all or nothing.
- Where engine sprites live — `core/textures/`, which every payload and bundle already ships.
- How the default effects ship — data in Rust, mirrored in the SDK, with a test that the two agree.

Clarifications, same meaning:
- **Row 54, a client's hitscan at a body the host already removed.** The host refuses that record today and shows no burst. It throws as the projectile does, checked for range and line of sight as a wall contact is. Damage stays refused.
- **Row 63, "once per peer".** The lane that carries presentation commands does not resend. A lost packet loses that throw on that peer, as it loses a screen shake. None ever repeats.
- **Row 69, native resolution on the Mac.** The owner doubts that Mac can run it (2026-12-26), and the spike discarded both native runs there. Its GPU time is taken at half resolution (1280×720), before and after alike, and the report says so. Native is an extra, reported only from a run with a steady memory clock.
- **Row 56, an audience on a shot's own event.** `playSound` skips a targeted audience there with a warning, since every machine runs the event. A throw does the same.
- **The least noticeable debris passes through walls first.** The ranking compares only the particles that need a check in that frame, not every live one.
- **Row 36, a policy's throw.** It covers hits the tick itself resolves. An observer may see a policy's throw a moment before the same hit's own effect, which waits for the shot's cue.
- **What a moving thing throws from.** Sprites and emitters read an entity's tick pose, not the pose blended between ticks, as `entity_model.md` says of sprites.
- **A shot whose body is being removed.** A shotgun's later pellets still show their hits when an earlier one's policy removes the body, now or after a delay.

## Baseline
Row 69's "before", at `d011958ed`, release with `dev-tools`, no vsync, start pose `114.60,2.44,-138.99,45,0`, nothing colliding. Milliseconds a frame.

| Machine, map | Live | emit | sim | of it, environment | collect | sprite pass, GPU | Frame |
|---|---|---|---|---|---|---|---|
| Mac, `stress-env-volumes` | 9,955 | 0.061 | 0.838 | 0.535 | 0.566 | 0.142 | 43.6 |
| Mac, full budget | 64,616 | 0.113 | 4.932 | 3.072 | 3.265 | 0.266 | 43.7 |
| GTX 1660 Super, `stress-env-volumes` | 9,950 | 0.058 | 0.68 | 0.445 | 0.50 | 0.09 | 46–48 |
| GTX 1660 Super, full budget | 64,700 | 0.12 | 4.09 | 2.62 | 3.00 | 0.27 | 45–47 |

- **GTX 1660 Super:** 2560×1440 borderless, native. Two full-budget runs agree within 2%. The script and its settings file stay in `target/spike-runs/`.
- **Mac:** 2560×1440 window, scene at half resolution (1280×720). CPU figures are medians of 7 steady windows; GPU ones of about 200 passes in a Metal System Trace. The frame waits on the GPU, so particle CPU cost does not show in frame time. The memory clock swung between 442 and 1462 MHz, median about 960, without staying low.
- **Only about 133 of 10,000 particles are on screen at this pose** (`spike.md`), so its sprite-pass time says little. Close to an emitter, the GTX 1660 Super's pass took 6.7–7.6 ms with highlights and 2.8–2.95 ms without. The "after" run takes the close pose on both machines.
- **Full-budget map:** `python tools/gen_stress_map.py --preset env-volumes --emitter-rate 330 --emitter-lifetime 5 -o content/dev/maps/spike-env-full.map`, baked with `--sh-probe-spacing 10.0 --lightmap-density 0.25`.
- The Mac keeps its worktree and both maps at `d011958ed` for the "after" run.

## AC-to-proof
Rows are numbered in the brief's order. Kinds:
- **unit**: a `#[test]` in the owning crate.
- **gpu**: a pixel readback through the renderer's headless harness, `POSTRETRO_REQUIRE_GPU=1`.
- **app**: the engine crate's frame loop or level install, in process.
- **peers**: host, firing client and observer in one process, over the conditioned link.
- **bake**: `prl-build` on a small fixture.
- **run**: a scripted-run capture.

Every row not marked otherwise is achievable as stated.

| AC | Proof | Task | Status |
|---|---|---|---|
| 1 | app: the brief's example in TypeScript and Luau, each named effect thrown | 2, 14 | achievable as stated |
| 2 | unit: both VMs, warning text by key path; once-only warning | 2 | achievable as stated |
| 3 | unit: each removed field refused; gate over `content/`, `sdk/` and generators | 12 | achievable as stated |
| 4 | app: bare mod; every default resolves to a baked file | 3, 11 | achievable as stated |
| 5 | peers: rate scale on host and client | 12 | achievable as stated |
| 6 | app: map fixture, `initial_` overrides, read-back | 12 | achievable as stated |
| 7 | app: entity and status emitters through scale, hide and reload (P4, P10) | 12 | achievable as stated |
| 8 | unit: two frame rates and one stalled frame | 4 | achievable as stated |
| 9 | unit: thrown against emitted | 4 | achievable as stated |
| 10 | unit and app: despawn, reload, unload, limit, sustained fire (P9) | 4, 12 | achievable as stated |
| 11 | unit: copied layers; gpu: same shape, new hue | 2, 7 | achievable as stated |
| 12 | app: staged reload (P5) | 12 | achievable as stated |
| 13 | bake and app: nested, capitals, two parents; asserts the baked file is read | 3 | achievable as stated |
| 14 | bake and app: replace whole, fewer frames, empty folder | 3 | achievable as stated |
| 15 | app: load and reload warnings, nearest folder | 3 | achievable as stated |
| 16 | peers: differing content joins and throws its own | 11, 15 | achievable as stated |
| 17 | unit: turned emitter | 12 | achievable as stated |
| 18 | gpu: wall behind, both blends | 6 | achievable as stated |
| 19 | gpu: under, over, inside fog | 1, 6 | achievable as stated |
| 20 | gpu: both spawn orders, byte-equal | 6 | achievable as stated |
| 21 | gpu: every drawn mip, tolerance above | 6 | achievable as stated |
| 22 | gpu: baked and runtime light, bias 0 equal | 7 | achievable as stated |
| 23 | gpu: walled sprite, both blends | 7 | achievable as stated |
| 24 | gpu: two animated lights | 7 | achievable as stated |
| 25 | gpu: directional light, two entity positions | 7 | achievable as stated |
| 26 | gpu: SDF light beside a baked one | 7 | achievable as stated |
| 27 | gpu: with and without the map, both blends | 7 | achievable as stated |
| 28 | gpu: colour, curves, emissive end at 0, colour pair | 5, 7 | achievable as stated |
| 29 | gpu: water, glossy floor, mirror | 6 | achievable as stated |
| 30 | gpu: growth, opt-out, doubled density | 8 | achievable as stated |
| 31 | unit and gpu: stepped angle, free position | 8 | achievable as stated |
| 32 | unit: three frame modes at both ends of a life range | 5 | achievable as stated |
| 33 | gpu: streak length and angle | 8 | achievable as stated |
| 34 | gpu: pixels only leave, each at full strength | 8 | achievable as stated |
| 35 | unit: moving source | 4 | achievable as stated |
| 36 | app: contacts, policy and reaction at two frame rates, run twice (P2) | 13 | achievable as stated |
| 37 | unit: 20 and 240 frames a second, stalled frame, drag and gravity volumes (P3) | 1, 9 | achievable as stated |
| 38 | unit: evenness by octant, turned box, clipped by a wall | 9 | achievable as stated |
| 39 | unit: closed, closing and open door | 9 | achievable as stated |
| 40 | unit: landing record | 9, 11 | achievable as stated |
| 41 | unit: settled and in-flight budgets | 4, 9 | achievable as stated |
| 42 | unit: allocation probe with a positive control | 4, 9 | achievable as stated |
| 43 | unit and app: limit per frame, live tier change, saved tier | 9 | achievable as stated |
| 44 | app: crowded and stalled frames (P6, P11) | 9 | achievable as stated |
| 45 | run: byte-equal captures, with a player and without (P8) | 9 | achievable as stated |
| 46 | peers: hitscan and projectile, three targets | 11, 15 | achievable as stated |
| 47 | unit: matching rules | 11 | achievable as stated |
| 48 | app: log line and typed event, then a reload | 11 | achievable as stated |
| 49 | unit: reserved prefix, plain `blood` | 2 | achievable as stated |
| 50 | unit and app: dropped surface | 2, 11 | achievable as stated |
| 51 | peers: moving mover, unresolved face | 11, 15 | achievable as stated |
| 52 | unit and peers: `add`, `replace`, `false` | 11, 15 | achievable as stated |
| 53 | peers: killing shot, enemy and prop (P1) | 10, 15 | achievable as stated |
| 54 | peers: removed, unknown and unnamed body (P7) | 10, 15 | achievable as stated; clarified above |
| 55 | unit: bound over a long run; empty after unload, demotion, leave | 10 | achievable as stated |
| 56 | peers: each audience, enemy event, shot contacts; unit: missing `at` | 13 | achievable as stated; clarified above |
| 57 | unit: damage-type rows on surface, body and defaults | 11 | achievable as stated |
| 58 | peers: mode override and mod default on a client | 10, 15 | achievable as stated |
| 59 | peers: switched weapon, enemy, trap, glow | 10, 15 | achievable as stated |
| 60 | peers: three directions, two contacts, late cue; policy and reaction | 10, 13, 15 | achievable as stated, with the cue's shot origin |
| 61 | unit and peers: every source's way out, first trail particle | 12, 15 | achievable as stated |
| 62 | app: dev rocket's effects, art, single throw, expiry | 14 | achievable as stated |
| 63 | peers: throw and despawn in both orders, script damage | 13 | achievable as stated; clarified above |
| 64 | owner, in-engine, a sunny map included | 14 | manual |
| 65 | owner, in-engine, beside the baseline engine | 14 | manual |
| 66 | owner, in-engine | 14 | manual |
| 67 | owner, two machines | 12, 15 | manual |
| 68 | owner, in-engine | 14 | manual |
| 69 | measured on both machines, beside the baseline; the Mac's GPU time at half resolution, not native | 0, 16 | manual, measure and report; clarified above |

## Tasks
The integrating executor (**I**) owns shared contracts, Cargo, commits and this file. A worker (**W**) gets the whole brief, edits its own files, reviews its own diff once, and runs no Cargo.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 0 | **Before any change.** Baseline on the stress map at 10,000 and full budget, nothing colliding: GTX 1660 Super here, the Intel Mac through its own session. Then the splits the Path orders first, behaviour-preserving, one commit: `render/smoke.rs`, `particle_render.rs`, `emitter_bridge.rs` | I | — | done: splits tested alone; baseline above |
| 1 | **First slice, as the Path words it:** one cutout layer thrown by one hitscan at a concrete wall, chosen by a declared surface and landing with `stick`. Tests draw order against water and fog, and a staged trace that agrees with frame-stepped motion through drag and gravity volumes | I | 0 | done: `cutout_sprite_frame_test`, `particle_pool::flight_tests`, `hit_effect_tests` |
| 2 | **Declarations.** Effects, surfaces, impact blocks and `render.particles` in both VMs, on first load and on reload. Registry, engine defaults, reserved prefix, SDK builders, generated types, Luau mirror | W | 1 | done: `particle_manifest_tests`, `particles_sdk`, `impact_block`, foundation `particles` and `surface` |
| 3 | **Sprite assets.** One case-blind nested lookup, engine texture root in the build and its launchers, every collection baked and loaded, mod replaces engine, name checks, no borrowed sprite, placeholder art and its generator | W | 2 | done: `sprite_collection::tests`, `sprites_tests`, `effect_sprites`, `lifecycle_sprite_collections_tests` |
| 4 | **Pool and throws.** Per-particle draws, repeatable seeds, age from the throw, delays and durations, inherited velocity, budgets by blend, settled eviction, warm allocation | W | 2 | done: `particle_pool::{throw,run,budget,tests}` |
| 5 | **Sprite instance.** Colour, emissive and frame per particle; one upload, a draw per blend | W | 2 | done: `sprite_look_frame_test`, `smoke::tests`, `particle_render::tests::look` |
| 6 | **Cutout everywhere.** Both target forms, mirror, water and floor reflections, a cut per mip, GPU timing and memory rows | W | 5 | done: `emitter_bridge::tests`, `content_gate_tests`, `billboard_emitter`; the early two-machine session is offered in the report |
| 7 | **Light.** One direction per sprite with live brightness, forward scatter, cutout glint; the per-pixel light walk and additive highlights go | W | 6 | done: `spawn_particles_tests`, `throws_tests`, `script_throw_tests`, `presentation_thrown_effect_tests` |
| 8 | **Pixel look.** World grid, stepped turn and growth, whole-pixel fade, streaks, opt-out, pixels per metre | W | 7 | done: `particles_surface_tests`, `dev_rocket_tests`; `particle-gallery.map` for the owner's reads |
| 9 | **Collision.** Stages, die, stick and bounce, movers, spawn area, landing record, ranking and limit, the particle quality option | W | 4 | done: `watched::{thrown_effect,struck_body,shot_source,throw_direction,trail}_tests`, `emitter_rates` |
| 10 | **Contact identity and wire.** Sole owner of `crates/net`: cue weapon, damage type and shot origin, the throw command, the rate-only emitter record, version bumps. Remembered bodies; the client's own damage type; glow by the named weapon | W | 2 |  |
| 11 | **What a hit throws.** Surface and mover face lookup, name matching, target, damage type and weapon rules, the level's texture report | W | 4, 10 |  |
| 12 | **Emitter cutover.** Component, map entity, statuses and trails on named effects; rate scale; hidden time. Removes `emitter()`, its presets, spin and the built-in burst. Converts every map, script, generator and doc. Then offers the owner an early two-machine session with added lag | W | 3, 4, 11 |  |
| 13 | **Policy and reaction throws,** with audiences | W | 11, 12 |  |
| 14 | **Showcase.** The dev rocket, a dev area for the owner's reads, author docs, the brief's example as a fixture | W | 8, 9, 12, 13 |  |
| 15 | **Three-peer proofs** for the Hits rows | W | 13 |  |
| 16 | **Measure and tune.** Stress map on both machines; final delegated values | I | 9, 14 | |

Tasks 3, 4, 5 and 10 can run at once in their own worktrees. Tasks 5 to 8 share `billboard.wgsl`, so they run in order.
