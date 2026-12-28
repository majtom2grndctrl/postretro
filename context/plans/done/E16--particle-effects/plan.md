# E16--particle-effects — plan of record

mode: resumable
status: landed 2026-12-28 as a first iteration (owner); owner rows 64 to 68 not called one by one, row 67 still wants two machines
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
Final values. Task 16 measured them on both machines and changed none (*Final measurements*).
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

## Final measurements
Row 69's "after", at `207840d51`, on the GTX 1660 Super, as the baseline was taken: release with `dev-tools`, 2560×1440 native, no vsync, one minute a run, the machine otherwise idle. Milliseconds a frame. Full budget is three quarters additive and one quarter cutout; "half colliding" gives every particle of the sinking emitters `bounce`.

| Pose | Live | Colliding | Casts a frame | emit | sim | of it, environment | collect | additive, cutout, GPU | Frame |
|---|---|---|---|---|---|---|---|---|---|
| far | 10,000 | none | 0 | 0.04 | 0.64 | 0.52 | 0.72 | 0.12, none | 45–47 |
| far | 10,000 | half | 250 | 0.04 | 2.5 | 1.16 | 0.71 | 0.12, none | 45–46 |
| far | 64,900 | none | 0 | 0.11 | 3.9 | 3.1 | 4.35 | 0.10, 0.19 | 46–47 |
| far | 64,900 | half, low | 200 | 0.10 | 5.3 | 3.6 | 4.35 | 0.10, 0.19 | 45–46 |
| far | 64,900 | half, medium | 400 | 0.10 | 6.6 | 4.0 | 4.3 | 0.10, 0.19 | 45–46 |
| far | 64,900 | half, high | 750 | 0.11 | 9.4 | 4.9 | 4.4 | 0.10, 0.20 | 45–47 |
| close | 10,000 | none | 0 | 0.04 | 0.64 | 0.53 | 1.6 | 7.9, none | 50 |
| close | 64,300 | none | 0 | 0.18 | 3.7 | 2.9 | 9.2 | 44, none | 93 |
| close | 64,300 | half, high | 750 | 0.19 | 9.7 | 5.2 | 9.2 | 44.6, none | 93 |

The Intel Mac, same build and map, 2560×1440 window, scene at half resolution (1280×720). CPU figures are medians of steady windows, GPU ones of a 6 s Metal System Trace. The memory clock swung as in the baseline (run medians 881 to 1376 MHz) and never sat low. Native was skipped for it. The renderer's 178 sprite, smoke, cutout and mirror tests also pass there, on Metal.

| Pose | Live | Colliding | Casts a frame | emit | sim | of it, environment | collect | additive, cutout, GPU | Frame |
|---|---|---|---|---|---|---|---|---|---|
| far | 10,000 | none | 0 | 0.04 | 0.75 | 0.62 | 0.86 | 0.16, none | 44.0 |
| far | 10,000 | half | 237 | 0.04 | 2.78 | 1.39 | 0.83 | 0.16, none | 43.3 |
| far | 64,800 | none | 0 | 0.09 | 4.15 | 3.33 | 4.76 | 0.15, 0.21 | 43.2 |
| far | 64,800 | half, low | 200 | 0.09 | 5.69 | 3.90 | 4.78 | 0.15, 0.21 | 43.4 |
| far | 64,700 | half, medium | 400 | 0.09 | 7.24 | 4.51 | 4.77 | 0.15, 0.20 | 44.1 |
| far | 64,700 | half, high | 750 | 0.09 | 9.76 | 5.44 | 4.79 | 0.14, 0.22 | 44.5 |
| close | 10,000 | none | 0 | 0.04 | 0.72 | 0.59 | 1.85 | 4.1, none | 39.6 |
| close | 64,600 | none | 0 | 0.11 | 4.17 | 3.33 | 10.3 | 26.2, none | 58.0 |

- **Beside the baseline, nothing colliding.** At 10,000 the simulation holds at 0.64 against 0.68 and collection rises to 0.72 from 0.50. At full budget the simulation falls to 3.9 from 4.1 and collection rises to 4.35 from 3.0. On the Mac the simulation falls (0.75 from 0.84, 4.15 from 4.93) and collection rises (0.86 from 0.57, 4.76 from 3.27). The frame waits on the GPU on both machines, and does not move at the far pose. The full-budget runs are not quite alike: the old one was all additive, on a map generated for it.
- **A cast costs 3 to 7 µs here, against the spike's 0.7.** The spike timed the cast alone. A stage also works out the path it traces, in up to 75 steps for this map's smoke, which drifts for five seconds and hardly bends. Debris under full gravity (1.5 s, 4 m/s, same live count) took 2.2 ms for 750 casts; the smoke took 5.5 ms.
- **The limits stay at 200, 400 and 750.** Only a crowd reaches them. The options, if high should cost less: lower the limits, or work slow paths out in longer steps.
- **The pixel look is the close pose's cost.** The pass takes 7.9 ms with it and 3.7 to 4.2 ms with `pixelLook: false`; the baseline took 6.7 to 7.6 with highlights and 2.8 to 2.95 without. Forward scatter costs nothing measurable. At full budget the close pose stands inside 1,600 overlapping puffs from each nearby emitter, and the pass takes 44 ms. Neither machine has a baseline at that pose and budget, nor the Mac one at that pose at all. An option not tried: read the art at a given mip instead of by derivatives.

## Known limits
- **An `initial_particles` override on a host's replicated placement is not sent to clients,** which draw the descriptor's effect. The brief gives the emitter's wire record one number, the rate scale.
- **An observer reads a projectile's radius from its descriptor, unscaled.** A shot whose `scale.projectileRadius` is above 1 can miss its surface there and throw the surface default.
- Above the tick rate a moving emitter's particles bunch, since it throws from its tick pose.
- A burst that ends inside its own long frame may push out settled pieces.
- **The vertex stage has no storage buffer to spare.** Sprites follow an animated light's live brightness, which takes two more. The sprite, forward, fluid and glass layouts now hold 8 of the downlevel 8; movers hold 3.
- **The dev rocket's trail sets `scatterBias: 0`.** The shooter looks down the whole trail at the blast, and every puff passed its light on, so the screen flashed orange. Seen while filming, compared at 60, 30 and 0. Row 65 is the owner's look at it.

## Filmed for the owner's rows
Rows 64 to 68 were filmed on 2026-12-28 on the Windows machine: offscreen captures of the gallery, the old engine beside the new for row 65, and two co-op sessions on that one machine for row 67, with 45 to 105 ms of lag each way and 5% loss. The rows stay the owner's to call, and row 67 still wants two machines.

- **Rocket smoke** (owner, 2026-12-28: "Fix smoke and chips"). Its additive layers faded by `opacityOverLifetime`, so they thinned to a pattern of dots, large up close. They now fade by `colorOverLifetime` to black and dim evenly, as before the brief. The dark smoke is cutout and cannot dim, so it shrinks away. No setting was added.
- **Chips** (same ruling). Grey chips were lost against grey stone, so the engine's default is paler. The dev mod declares a `wood` surface that throws brown ones. The engine's own wood surface still throws the default chips: a fifth engine effect would change a Decision.
- **Filmed again** with both fixes: the rocket from the side and head on, one fired at a dummy across the walkway, and the shotgun on each panel.
- **Gate after both fixes, with main merged through PR 811:** fmt and clippy clean; `cargo test --workspace --no-fail-fast` with `POSTRETRO_REQUIRE_GPU=1` passed 25,441, failed 0, ignored 225.
- **The gallery's place** (owner, 2026-12-28: "redesign this map using the textures from the cyberpunk gallery"). It is now a shut market on a canal under the rooftop sky, with ten new cyberpunk textures. The stations, their effects and their coordinates are as they were. The court's `light_sun` is now a moon in the east, where that sky shows one, so row 64's sunny read is made there.
- **Landing checks.** After that gate only dev content and docs changed: the gallery map, its script and textures. The generators' tests pass (gallery 6, cyberpunk textures 16), the map bakes without a leak, and every station was captured. `xtask sdk-check` passed all 8 steps before the smoke fix. The ignored capture and scripted-run tests (37 files) ran before the smoke fix: 7 failed, in 6 files. Three want a baseline or a baked map this machine lacks: `sampled_row_gate_capture…`, `c10_…`, `one_fluid_volume…`. `encoded_file_holds_the_take` finds no colour primaries in this ffmpeg's output. `forced_missing_lightmap_block…`, `k1_closet_closed…` and `kinematic_receiver_behind_the_static_door…` match failures on record from before this branch. None was rerun on main.

## AC-to-proof
Rows are numbered in the brief's order. Kinds:
- **unit**: a `#[test]` in the owning crate.
- **gpu**: a pixel readback through the renderer's headless harness, `POSTRETRO_REQUIRE_GPU=1`.
- **app**: the engine crate's frame loop or level install, in process.
- **peers**: host, firing client and observer in one process, over the conditioned link.
- **bake**: `prl-build` on a small fixture.
- **run**: a scripted-run capture.

Every row not marked otherwise is achievable as stated.

| AC | Proof | Task | Status | Result |
|---|---|---|---|
| 1 | app: the brief's example in TypeScript and Luau, each named effect thrown | 2, 14 | achievable as stated | pass: `both_particle_examples_declare_the_same_effects_surface_and_answers`, `every_effect_the_particle_example_names_throws_every_layer_it_has` |
| 2 | unit: both VMs, warning text by key path; once-only warning | 2 | achievable as stated | pass: `a_malformed_layer_drops_its_effect_alone_and_names_the_key_path`, `a_missing_name_is_reported_once_and_the_record_stays_bounded` |
| 3 | unit: each removed field refused; gate over `content/`, `sdk/` and generators | 12 | achievable as stated | pass: `content_gate_tests` (2) |
| 4 | app: bare mod; every default resolves to a baked file | 3, 11 | achievable as stated | pass: `a_shot_at_an_undeclared_wall_throws_the_engines_dust`, `every_engine_effects_sprite_is_shipped_art`, `a_target_that_names_nothing_takes_the_mods_default_and_then_the_engines` |
| 5 | peers: rate scale on host and client | 12 | achievable as stated | pass: `a_rate_scale_of_zero_stops_an_emitter_on_every_machine_and_one_resumes_it` |
| 6 | app: map fixture, `initial_` overrides, read-back | 12 | achievable as stated | pass: `a_map_emitter_throws_its_effect_where_the_map_puts_it`, `emitter_placement_overrides_the_effect_and_its_rate_scale`, `an_emitter_that_names_no_effect_spawns_and_warns_with_its_place`, `world_query_emitter_reads_back_its_effect_and_live_rate_scale`. On clients, see *Known limits* |
| 7 | app: entity and status emitters through scale, hide and reload (P4, P10) | 12 | achievable as stated | pass: `a_hidden_emitter_holds_its_burst_and_owes_nothing_when_shown`, `a_reload_restarts_nothing_and_a_new_place_begins_now`, `a_status_throws_its_burst_once_for_as_long_as_it_lasts`, `a_rate_scale_of_zero_stops_rates_while_time_and_bursts_run_on` |
| 8 | unit: two frame rates and one stalled frame | 4 | achievable as stated | pass: `a_delayed_and_a_timed_layer_throw_the_same_particles_at_every_frame_rate`, `a_late_throw_enters_as_if_it_had_been_on_time` |
| 9 | unit: thrown against emitted | 4 | achievable as stated | pass: `a_thrown_rate_with_no_duration_emits_nothing_and_warns_once`, `an_endless_rate_runs_on_from_an_emitter` |
| 10 | unit and app: despawn, reload, unload, limit, sustained fire (P9) | 4, 12 | achievable as stated | pass: `a_waiting_layer_outlives_its_effect_and_an_unload_drops_it`, `a_gone_emitter_throws_nothing_more_and_its_particles_live_on`, `unfinished_layers_past_the_limit_drop_and_those_waiting_all_throw`, `sustained_fire_stays_within_the_limit` |
| 11 | unit: copied layers; gpu: same shape, new hue | 2, 7 | achievable as stated | pass: `a_copied_layer_changes_alone_and_no_write_reaches_a_default`, `sprite_color_alone_changes_the_drawn_colour_on_both_blends` |
| 12 | app: staged reload (P5) | 12 | achievable as stated | pass: `a_reload_changes_what_is_thrown_next_and_throws_no_spent_burst_again`, `staged_commit_replaces_particles_surfaces_and_impact_defaults`, `a_sprite_the_level_never_loaded_draws_nothing_and_warns_once` |
| 13 | bake and app: nested, capitals, two parents; asserts the baked file is read | 3 | achievable as stated | pass: `the_mods_and_the_engines_sprites_bake_whatever_the_map_places`, `install_loads_an_effects_sprites_from_their_baked_files_and_leaves_missing_ones_out`, `a_nested_collection_is_named_by_its_folder_and_stays_apart_from_its_namesake`, `letter_case_counts_in_neither_the_name_nor_the_disk` |
| 14 | bake and app: replace whole, fewer frames, empty folder | 3 | achievable as stated | pass: `every_collection_of_both_roots_bakes_and_a_replaced_one_keeps_its_frames_apart`, `an_earlier_roots_collection_replaces_a_later_ones_whole`, `a_folder_without_a_matching_frame_replaces_nothing` |
| 15 | app: load and reload warnings, nearest folder | 3 | achievable as stated | pass: `a_misspelled_sprite_warns_with_its_effect_layer_and_the_nearest_folder`, `a_folder_whose_frames_do_not_match_is_named_with_the_frame_it_lacks` |
| 16 | peers: differing content joins and throws its own | 11, 15 | achievable as stated | pass: `each_peer_throws_what_its_own_content_says`, `digest_ignores_particles_surfaces_and_every_impact_answer`, `an_effect_this_peer_lacks_draws_nothing_and_warns_once`. That it joins follows from the equal digest, and the one warning is a unit test |
| 17 | unit: turned emitter | 12 | achievable as stated | pass: `a_turned_emitter_throws_by_its_top_and_its_own_axes` |
| 18 | gpu: wall behind, both blends | 6 | achievable as stated | pass: `dark_sprite_before_a_bright_wall_darkens_it_as_a_cutout_and_never_as_an_additive_one` |
| 19 | gpu: under, over, inside fog | 1, 6 | achievable as stated | pass: `water_covers_a_cutout_sprite_below_it_and_is_covered_by_one_above`, `fog_ends_at_a_cutout_sprite_as_it_does_at_a_wall` |
| 20 | gpu: both spawn orders, byte-equal | 6 | achievable as stated | pass: `overlapping_cutout_sprites_draw_the_same_frame_in_either_spawn_order`, and at one depth |
| 21 | gpu: every drawn mip, tolerance above | 6 | achievable as stated | pass: `sprite_covers_and_lights_the_same_share_of_its_square_at_every_drawn_mip` |
| 22 | gpu: baked and runtime light, bias 0 equal | 7 | achievable as stated | pass: `additive_sprite_glows_between_the_eye_and_a_light_baked_or_runtime` |
| 23 | gpu: walled sprite, both blends | 7 | achievable as stated | pass: `sprite_the_bake_leaves_dark_neither_glows_nor_glints` |
| 24 | gpu: two animated lights | 7 | achievable as stated | pass: `glow_turns_to_one_animated_light_as_the_other_goes_dark` |
| 25 | gpu: directional light, two entity positions | 7 | achievable as stated | pass: `directional_glow_follows_the_light_direction_wherever_its_entity_stands` |
| 26 | gpu: SDF light beside a baked one | 7 | achievable as stated | pass: `sdf_shadowed_light_neither_lights_a_sprite_nor_turns_its_glow_or_glint` |
| 27 | gpu: with and without the map, both blends | 7 | achievable as stated | pass: `cutout_glint_follows_the_eye_and_needs_a_normal_map` |
| 28 | gpu: colour, curves, emissive end at 0, colour pair | 5, 7 | achievable as stated | pass: `sprite_look_frame_test` (4), `a_burst_draws_shades_between_its_colours_that_age_along_their_curves_on_both_blends` |
| 29 | gpu: water, glossy floor, mirror | 6 | achievable as stated | pass: `cutout_sprite_reflection_frame_test` (2), `planar_mirror_draws_cutout_sprites_over_what_is_behind_them_and_additive_ones_as_light` |
| 30 | gpu: growth, opt-out, doubled density | 8 | achievable as stated | pass: `pixel_look_sprite_gains_whole_grid_pixels_of_one_size_as_it_grows`, `sprite_off_the_grid_scales_and_turns_smoothly_and_only_a_cutout_one_loses_pixels` |
| 31 | unit and gpu: stepped angle, free position | 8 | achievable as stated | pass: `pixel_look_sprite_turns_by_sixteenths_and_moves_freely` |
| 32 | unit: three frame modes at both ends of a life range | 5 | achievable as stated | pass: `over_lifetime_frames_play_once_through_at_both_ends_of_a_lifetime_range`, `random_frames_differ_within_a_burst_and_hold_as_it_ages`, `per_second_frames_step_at_their_rate_whatever_the_life` |
| 33 | gpu: streak length and angle | 8 | achievable as stated | pass: `stretched_sprite_trails_its_travel_at_stepped_angles_and_ignores_its_own_turn` |
| 34 | gpu: pixels only leave, each at full strength | 8 | achievable as stated | pass: `fading_pixel_look_sprite_only_loses_whole_pixels_and_keeps_the_rest_at_full_strength` |
| 35 | unit: moving source | 4 | achievable as stated | pass: `a_layer_passes_on_only_the_share_of_the_sources_velocity_it_names` |
| 36 | app: contacts, policy and reaction at two frame rates, run twice (P2) | 13 | achievable as stated | pass: `a_shot_a_policy_and_a_reaction_throw_the_same_bursts_at_any_frame_rate`, `throws_at_one_point_on_one_tick_differ_and_repeat_exactly` |
| 37 | unit: 20 and 240 frames a second, stalled frame, drag and gravity volumes (P3) | 1, 9 | achievable as stated | pass: `nothing_that_collides_draws_beyond_a_wall_at_any_frame_rate_or_once_out_of_casts`, `the_traced_path_follows_finely_stepped_motion_through_drag_and_volumes` |
| 38 | unit: evenness by octant, turned box, clipped by a wall | 9 | achievable as stated | pass: `a_spawn_area_fills_evenly_and_its_box_turns_with_the_source`, `a_spawn_area_starts_nothing_behind_the_struck_surface_or_past_a_wall` |
| 39 | unit: closed, closing and open door | 9 | achievable as stated | pass: `a_piece_ends_on_a_door_that_is_closed_when_it_gets_there` |
| 40 | unit: landing record | 9, 11 | achievable as stated | pass: `a_landing_names_its_point_normal_surface_and_layer` |
| 41 | unit: settled and in-flight budgets | 4, 9 | achievable as stated | pass: `a_new_burst_lands_whole_as_the_longest_settled_pieces_leave`, `a_cutout_budget_full_in_flight_turns_new_pieces_away_and_loses_none` |
| 42 | unit: allocation probe with a positive control | 4, 9 | achievable as stated | pass: `throwing_stepping_landing_and_expiry_allocate_nothing_once_warm`, `a_warm_drain_allocates_nothing` |
| 43 | unit and app: limit per frame, live tier change, saved tier | 9 | achievable as stated | pass: `a_long_frame_counts_each_cast_and_serves_the_ranks_in_turn`, `a_lower_cast_limit_takes_hold_on_the_chips_already_flying`, `particle_quality_persists_each_tier_and_loads_as_high_from_an_older_file` |
| 44 | app: crowded and stalled frames (P6, P11) | 9 | achievable as stated | pass: `a_crowded_step_takes_collision_from_the_least_noticeable_for_good`, `a_stalled_frames_hits_all_queue_in_order_and_the_queue_keeps_its_storage`, `a_particles_age_counts_from_its_throw_and_not_from_its_frame` |
| 45 | run: byte-equal captures, with a player and without (P8) | 9 | achievable as stated | pass: `a_crowd_past_the_cast_limit_draws_the_same_whoever_else_looks` |
| 46 | peers: hitscan and projectile, three targets | 11, 15 | achievable as stated | pass: `a_ray_and_a_bolt_throw_what_the_thing_they_strike_declares_on_every_peer` |
| 47 | unit: matching rules | 11 | achievable as stated | pass: foundation `surface` tests: longest entry, equal length, contained name, folder and case |
| 48 | app: log line and typed event, then a reload | 11 | achievable as stated | pass: `a_level_reports_its_textures_and_reports_again_when_a_reload_changes_them` |
| 49 | unit: reserved prefix, plain `blood` | 2 | achievable as stated | pass: `an_effect_may_not_take_the_engines_names`, `the_engines_prefix_is_its_own_and_a_mods_blood_leaves_the_engines` |
| 50 | unit and app: dropped surface | 2, 11 | achievable as stated | pass: `a_malformed_surface_drops_alone_and_its_textures_go_unclaimed`, `a_dropped_surfaces_wall_throws_as_if_undeclared` |
| 51 | peers: moving mover, unresolved face | 11, 15 | achievable as stated | pass: `a_sliding_doors_face_throws_its_effect_and_the_default_on_a_peer_without_the_door` |
| 52 | unit and peers: `add`, `replace`, `false` | 11, 15 | achievable as stated | pass: `a_weapon_adds_to_whatever_the_target_throws_or_stands_in_its_place`, `damage_type_rows_and_what_a_weapon_brings_hold_on_every_peer` |
| 53 | peers: killing shot, enemy and prop (P1) | 10, 15 | achievable as stated | pass: `a_killing_shot_names_its_body_once_on_every_peer` |
| 54 | peers: removed, unknown and unnamed body (P7) | 10, 15 | achievable as stated; clarified above | pass: `a_body_removed_first_throws_its_own_effect_and_one_nobody_knows_the_default`, `a_shot_at_a_body_the_host_removed_first_still_names_it_on_every_peer`. A contact with no body and no surface is a unit test |
| 55 | unit: bound over a long run; empty after unload, demotion, leave | 10 | achievable as stated | pass: `removed_bodies_stay_bounded_and_none_outlive_an_unload_or_a_demotion` |
| 56 | peers: each audience, enemy event, shot contacts; unit: missing `at` | 13 | achievable as stated; clarified above | pass: `presentation_thrown_effect_tests` (4). A missing `at` and a targeted audience are unit tests: `a_throw_with_no_at_is_refused_at_install`, `a_shots_own_event_refuses_a_targeted_audience_as_play_sound_does` |
| 57 | unit: damage-type rows on surface, body and defaults | 11 | achievable as stated | pass: `a_damage_types_row_answers_for_its_type_alone_on_every_target`, `an_unregistered_damage_type_drops_its_row_alone` |
| 58 | peers: mode override and mod default on a client | 10, 15 | achievable as stated | pass: `a_mode_or_the_mods_default_names_the_type_on_every_peer` |
| 59 | peers: switched weapon, enemy, trap, glow | 10, 15 | achievable as stated | pass: `a_shot_whose_weapon_is_put_away_before_it_lands_throws_that_weapons_own_on_every_peer`, `a_shot_heard_after_a_switch_warms_the_weapon_that_fired_it`; traps and enemies on the host and its clients |
| 60 | peers: three directions, two contacts, late cue; policy and reaction | 10, 13, 15 | achievable as stated, with the cue's shot origin | pass: `each_contact_throws_its_own_ways_once_on_every_peer_over_a_lossy_link`; no shot direction is a unit test |
| 61 | unit and peers: every source's way out, first trail particle | 12, 15 | achievable as stated | pass: `an_observer_sees_a_trail_leave_by_the_back_of_the_flight_from_its_first_particle`, `trails` (5), `each_direction_resolves_and_falls_back_to_the_way_out`; the turned emitter is a unit test |
| 62 | app: dev rocket's effects, art, single throw, expiry | 14 | achievable as stated | pass: `dev_rocket_tests` (3) |
| 63 | peers: throw and despawn in both orders, script damage | 13 | achievable as stated; clarified above | pass: `a_policys_throw_shows_once_on_every_machine_whichever_side_of_its_despawn`, `a_policy_that_throws_and_despawns_throws_at_the_hit_whichever_it_lists_first` |
| 64 | owner, in-engine, a sunny map included | 14 | manual | filmed and shown; not called by the owner on its own |
| 65 | owner, in-engine, beside the baseline engine | 14 | manual | filmed and shown; not called by the owner on its own |
| 66 | owner, in-engine | 14 | manual | filmed and shown; not called by the owner on its own |
| 67 | owner, two machines | 12, 15 | manual | outstanding: filmed on one machine with lag and loss, wants two |
| 68 | owner, in-engine | 14 | manual | filmed and shown; not called by the owner on its own |
| 69 | measured on both machines, beside the baseline; the Mac's GPU time at half resolution, not native | 0, 16 | manual, measure and report; clarified above | measured on both, *Final measurements* |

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
| 6 | **Cutout everywhere.** Both target forms, mirror, water and floor reflections, a cut per mip, GPU timing and memory rows | W | 5 | done: `cutout_sprite_{blend,mip,reflection}_frame_test`, `planar_reflection::frame_sprite_tests`, `sprite_mip_tests` |
| 7 | **Light.** One direction per sprite with live brightness, forward scatter, cutout glint; the per-pixel light walk and additive highlights go | W | 6 | done: `sprite_light_frame_test` |
| 8 | **Pixel look.** World grid, stepped turn and growth, whole-pixel fade, streaks, opt-out, pixels per metre | W | 7 | done: `sprite_pixel_look_frame_test`, `particle_render::tests::look` |
| 9 | **Collision.** Stages, die, stick and bounce, movers, spawn area, landing record, ranking and limit, the particle quality option | W | 4 | done: `particle_pool::{flight,landing,ranking}_tests`, `particle_queries_tests`, the particle quality option tests |
| 10 | **Contact identity and wire.** Sole owner of `crates/net`: cue weapon, damage type and shot origin, the throw command, the rate-only emitter record, version bumps. Remembered bodies; the client's own damage type; glow by the named weapon | W | 2 | done: netcode `struck_body_tests`, `removed_body_shot_tests`, `weapon_cues::shot_tests` |
| 11 | **What a hit throws.** Surface and mover face lookup, name matching, target, damage type and weapon rules, the level's texture report | W | 4, 10 | done: `weapon::impact::{pick,throw}_tests`, `lifecycle_surface_report_tests`, foundation `surface` |
| 12 | **Emitter cutover.** Component, map entity, statuses and trails on named effects; rate scale; hidden time. Removes `emitter()`, its presets, spin and the built-in burst. Converts every map, script, generator and doc. Then offers the owner an early two-machine session with added lag | W | 3, 4, 11 | done: `emitter_bridge::tests`, `content_gate_tests`, `billboard_emitter`; the early two-machine session is offered in the report |
| 13 | **Policy and reaction throws,** with audiences | W | 11, 12 | done: `spawn_particles_tests`, `throws_tests`, `script_throw_tests`, `presentation_thrown_effect_tests` |
| 14 | **Showcase.** The dev rocket, a dev area for the owner's reads, author docs, the brief's example as a fixture | W | 8, 9, 12, 13 | done: `particles_surface_tests`, `dev_rocket_tests`; `particle-gallery.map` for the owner's reads |
| 15 | **Three-peer proofs** for the Hits rows | W | 13 | done: `watched::{thrown_effect,struck_body,shot_source,throw_direction,trail}_tests`, `emitter_rates` |
| 16 | **Measure and tune.** Stress map on both machines; final delegated values | I | 9, 14 | done: measured on both machines, *Final measurements*; no value changed |

Tasks 3, 4, 5 and 10 can run at once in their own worktrees. Tasks 5 to 8 share `billboard.wgsl`, so they run in order.
