# E20--scripted-run-capture — plan of record

mode: resumable
status: approved
read at: 47088b4d

## Owner rulings
- 2026-12-24: `out_of_frame` in a capture run names only what that run does not play. The Decision states the rule; row 7 pins today's names (`effect_animation` and `ghost_links` drop out). The batch dump had gained `ghost_links` after the brief's last read (e9ccebb9), and a capture run plays ghost links (P28, P30).
- 2026-12-24: plan approved.

## Corrections
Source re-read at 47088b4d, 290 commits past the brief's read. No other Decision premise is false.

### Landed since the read
- "builds after the headless-run fixes land" → merged (eec804b0). The sequence gate is open.
- "If `viewmodel-motion-layer` has landed" → it has. Row 31 applies unconditionally. State is `viewmodel::motion::layer::ViewmodelMotion`; `advance` takes that tick's weapon and movement events. The run steps it once per tick at view-feel scale 0, with no look turn. It also lowers the weapon on a vault, which is a weapon action like the switch's lower.
- `viewmodel_world_transform` "private to `main.rs`" → `viewmodel/transform.rs`, `pub(crate)`, taking a `FrameEye`, the placement and a motion offset.
- "Headless tracks no pitch" → the driver now derives pitch and yaw from the aim (`camera_aim_at`). It still includes the tick's own aim, so the held view reads aims before the capture tick only.
- The driver also seats the first player and publishes player slots each tick, retiring reload endpoints. The presentation step takes that tick's events as input rather than reading the endpoints afterwards.
- The `docs/agent-runs.md` limits on teleporters, seams and respawns → already written. The no-GPU and draws-nothing corrections are still owed.
- GPU writes now go through the upload queue, with source gates on new write sites. World meshes dissolve within 0.2 m of the eye, which an override pose can show.

### The presentation step
- "`redraw` past ~800 lines" → 3,256 lines, nearly all one function. About 17 tests read its source text and break on extraction. Each moves to the file that now holds what it pins; none is dropped.
- The seam list omits stages the step must own: status presentation (feeds attached emitters), impact particle requests, ghost membership ramps, the viewmodel motion layer, the player body's placement, and rider feet.
- State bundle: one `PresentationState`, owned by `App` and by a capture run's session, not nested in `Session`. `App` clears parts of it with no session present. Clip tables and hit zones stay outside, because the sim reads them.
- The step takes net-only inputs as parameters: ghost clock source and candidate view, server render tick, frame alpha, view-feel scale. It returns no borrows. Streaming runs between particle and mesh collection today, so it becomes a hook the caller passes.
- "an extra draw must not step the clamps again" → each ghost collector steps its clamp inside `collect`, before culling, and `limiter: None` turns clamping off rather than holding it. Judging a look splits from culling it: judge once per tick, cull per view.
- The level streaming step moved from `Session` to `LevelStreaming::run_step`, since a capture run has no `Session`.
- A client's billboard clock is now read just before the view uniforms upload, not after. It is the one read that moved.
- `GhostLinks` elapsed time takes an `Instant` and gives 1/60 s on its first call. It gains a duration entry; tick 0 passes zero.

### Renderer
- Isolated reset, "one drop-view-history mechanism" → nothing clears the shadow-pool incumbents, the mirror's held seats or the two promotion clocks together. The new function covers those with the fog, palette and snapshot clears.
- Preload frames draw at time 0 in static capture. Mid-run that steps light fades and fog holds wrongly, so a scripted run's preload frames pass the run's time. Isolated mode resets after them; settled continuous keeps them as history.
- Mirror light count: the fix also updates the planar pass's cached copy of the uniform, or its change check goes stale.
- Viewmodel offscreen: SH compose skips the viewmodel's cells when there is no swapchain. The opt-in turns that on too.
- "`apply_scene_reflection` maps the quality names" → `CaptureReflectionQuality::renderer()` does. The runspec shares that type.

### Residency
- "`preload_batch` refuses once streaming has started" → it refuses only with a drain or bytes in hand. A finished synchronous preload may preload again.
- A second `preload_capture_probes` in one process fails: the renderer's pool still holds the first call's probes, so nothing lands. Isolated mode sends the earlier probes as evictions with the new installs.
- Synchronous SH never evicts, so a long settled run would hit its pool cap. The settled path needs eviction with synchronous reads.
- A lightmap preload into a used pool can defer on a retiring generation, which static capture treats as fatal. The settled path polls the device and retries.
- Both capture render entries force SH to land synchronously. Streamed continuous mode needs an entry that does not.
- SH mode is read from the environment on every frame. A mode field on `LevelStreaming` replaces that read in a capture run, and the loader gains an entry naming all three modes.

### Entry and output
- Billboard emitters never draw their authored tint: `SpriteInstance` has no colour. Fixtures tell billboards apart by sprite, not tint. Pre-existing; left alone here.
- The batch driver's animation clock reads (N−1)/60 in the state after N ticks; windowed play's reads N/60. A capture run keeps the driver's clock, because the sim poses hit zones from it and moving it would change batch dumps. A clip running since install shows one tick earlier than in play; a clip a tick starts shows the same phase.
- Headless runs exit before `--baked-root` is parsed, and `postretro run` always passes it. A batch run loads no textures, so nothing shows today. A capture run would draw placeholder materials in a bundle project, so it honours the flag.
- `level_load/gpu_gate_tests.rs` pins every production renderer construction by file and count. The run's offscreen renderer goes on that list.
- Integration capture tests skip with no adapter whatever `POSTRETRO_REQUIRE_GPU` says. Row 50 needs one shared helper that honours it.

## Delegated answers
- **Every player option at default, and render resolution** — a capture draws at its own `resolution`, divisor 1. `rendering_pipeline.md` §7.8 already fixes that for every capture; the option's Auto default is about a window.
- **Where the presentation state lives** — see Corrections, state bundle.
- **`xtask observe`** — builds with `capture` as well as `observability`, since the runspec decides what the run needs and neither feature adds a dependency.
- **`sdk-check` without an adapter** — skips its capture step and says so; with `POSTRETRO_REQUIRE_GPU` set it fails.

## Proof environment
- The container's only adapter is lavapipe (software Vulkan). It binds 128 MiB of storage buffer where the renderer requires 2 GiB. GPU rows run here with a local clamp of that check, which is never committed (precedent: `plans/done/level-load-perf/contract.md`). Checked at 47088b4d: two processes captured `mover-closet` to byte-identical PNGs.
- Rows are same-adapter byte identity, so lavapipe proves them. One pass on the owner's machine, without the clamp, stays outstanding at landing.
- One static capture test fails at 47088b4d, before this brief: `spawner_capture_forced_alarm_reds_dynamic_receivers_and_keeps_baked_rest`. Its helper (`tests/capture_receiver_controls`) drops the mover from KinematicGeometry (id 43) and leaves its probe channel (id 57), which the loader refuses. Row 48 needs it green, so task 1 opens with that test-only fix, own commit. The other ignored GPU capture tests get a baseline run in the same step. Fixed in 1e1627b4.
- Baseline so far, at 47088b4d with the clamp. `capture_frame`: 5 pass; `sampled_row_gate_capture_matches_full_resident_at_stepped_times` needs `stress-warren-mini.prl`, not baked here. `capture_lightmap_streaming`: one passes; `forced_missing_lightmap_block_drops_exactly_…` fails, its fixture carrying no id 51. `capture_mover_probe_channel`: `d2_…` passes, `k1_…` fails: the closed closet reads brighter than its static-door reference (0.26 against 0.01). Both engines draw it alike, so it predates this build.
- Not run, for their bake times: `capture_mover_promotion_pop`, `capture_probe_depth_tiles`, `capture_shadowmask_groups`, and the campaign and hallway tests.
- Set `POSTRETRO_SH_STREAMING=sync-proof` only for static-capture runs. The engine's own `beside_load_…` test fails under it.
- Rows 3 and 48 compare with binaries and PNGs from 47088b4d, taken before the first engine edit.

## AC-to-proof
Rows are numbered in the brief's order. **G** needs an adapter. Test names are planned; a renamed test updates its row.

| AC | Row | Proof | Status |
|---|---|---|---|
| 1 | Two ticks, two processes, equal PNGs | G `scripted_capture_repeats_byte_identically` | green |
| 2 | Two capture runs, equal dumps, settled writes shown (P8) | G `capture_run_dump_repeats_and_shows_settled_writes` | achievable as stated |
| 3 | Capture-free dump equals the starting commit's, no adapter | recorded comparison against the 47088b4d binary, adapter hidden | achievable as stated |
| 4 | Build without `capture` refuses by name (P4) | `capture_section_without_feature_fails_before_map_load`; `headless_byte_identity` | achievable as stated |
| 5 | Capture-list and field parse failures (P12) | `runspec` unit tests, one per field; G tick-`ticks` and `ticks: 0` runs | achievable as stated |
| 6 | Bad output paths fail before tick 0 | `capture_outputs_are_checked_before_the_first_tick` | achievable as stated |
| 7 | Same dump across modes, marker, ids, `out_of_frame` (P20) | G `capture_run_dump_ignores_modes_and_views` | achievable as reworded |
| 8 | A tick-0 capture changes nothing else (P26) | G `tick_zero_capture_leaves_run_unchanged` | achievable as stated |
| 9 | Waits and crossings stay skipped | G `capture_run_skips_waits_and_crossings_as_batch_does` | achievable as stated |
| 10 | Second capture fails, first PNG stays (P17) | G `failed_capture_names_itself_and_keeps_earlier_pngs` | achievable as stated |
| 11 | Tick 0 draws the installed level (P1) | G `tick_zero_draws_install_time_light_and_no_particles` | achievable as stated |
| 12 | Emitter and burst lifetimes (P15) | G `emitter_and_burst_billboards_follow_ticks` | achievable as stated |
| 13 | Dynamic light and fog volume at k+1 (P12) | G `effects_of_tick_k_draw_at_k_plus_one` | achievable as stated |
| 14 | Map's `fog_pixel_scale` | G `capture_run_uses_the_maps_fog_scale` | achievable as stated |
| 15 | Mover position and removals at tick N (P14) | G `capture_draws_the_dumped_mover_pose` | achievable as stated |
| 16 | Mover-carried light | G `carried_light_follows_its_mover` | achievable as stated |
| 17 | Skinned entity, two poses, repeatable | G `skinned_entity_animates_between_captures` | achievable as stated |
| 18 | Reaction-spawned enemy draws its clip (P27) | G `spawned_enemy_draws_its_clip_pose` | achievable as stated |
| 19 | NPC equip timing (P32) | G `npc_equip_shows_two_ticks_after_the_request` | achievable as stated |
| 20 | Body throws its weapon's shadow (P29) | G `player_body_shadow_carries_the_held_weapon` | achievable as stated |
| 21 | Body aim and facing (P33) | `player_body_instance_follows_the_applied_aim`, on the step's output | achievable as stated |
| 22 | Ghost arm and colour ramp (P30) | G `ghost_link_steps_apply_at_the_next_tick` | achievable as stated |
| 23 | Mod profile, saved options, reflection quality | G `capture_run_draws_the_mod_profile_at_player_defaults`, own test mod | achievable as stated |
| 24 | Emissive limiter on tick time (P24) | G `emissive_clamp_steps_once_per_tick` | achievable as stated |
| 25 | Ghost fade on tick time (P28) | G `ghost_fade_steps_once_per_tick` | achievable as stated |
| 26 | Player pose equals the override | G `player_pose_equals_the_dumped_eye_override` | achievable as stated |
| 27 | Aim at N, spawn facing, teleport (P13) | G `player_pose_ignores_the_ticks_own_aim` | achievable as stated |
| 28 | No local pawn (P5) | G `player_pose_without_a_pawn_fails_by_name` | achievable as stated |
| 29 | Same tick, same pose (P2) | G `same_tick_same_pose_captures_match` | achievable as stated |
| 30 | Viewmodel on and off (P6) | G `viewmodel_flag_draws_only_an_equipped_weapon` | achievable as stated |
| 31 | Reload dip shows, view feel does not (P25) | G `viewmodel_shows_weapon_actions_and_no_view_feel` | achievable as stated; its condition is met |
| 32 | Two distant areas (P3, P16) | G `isolated_captures_ignore_residency_history` | achievable as stated |
| 33 | Promotion weight 1 (P7) | G `isolated_promotion_starts_whole` | achievable as stated |
| 34 | No trace of an earlier promotion (P9) | G `isolated_capture_drops_an_earlier_promotion` | achievable as stated |
| 35 | Planar plane and fog upload (P10) | G `isolated_capture_drops_planar_and_fog_history` | achievable as stated |
| 36 | Entity shadow in the mirror (P31) | G `isolated_mirror_shows_the_entity_shadow` | achievable as stated |
| 37 | Far resample stride (P11) | G `isolated_far_entity_resamples_its_pose` | achievable as stated |
| 38 | Fluid eye (P22) | G `isolated_override_fogs_at_settled_weight` | achievable as stated |
| 39 | Interrupted blends (P23) | G `isolated_interrupt_uses_the_fallback_clip` | achievable as stated |
| 40 | Continuous crossfade (P18) | G `continuous_promotion_crossfades_over_ticks` | achievable as stated |
| 41 | Override order on a tick (P21) | G `continuous_player_pose_ignores_same_tick_overrides` | achievable as stated |
| 42 | Continuous tick 0 equals isolated (P19) | G `continuous_tick_zero_equals_isolated` | achievable as stated |
| 43 | Earlier player-pose captures add no history | G `continuous_player_pose_captures_add_no_draw` | achievable as stated |
| 44 | Continuous with no pawn | G `continuous_run_without_a_pawn_names_the_mode` | achievable as stated |
| 45 | Settled misses nothing; streamed completes | G `settled_views_miss_nothing_and_streamed_runs_complete` | achievable as stated |
| 46 | Streaming variables ignored, one warning each | G `streaming_environment_is_ignored_with_one_warning`; cap half under `dev-tools` | achievable as stated |
| 47 | One presentation step | source gate `collectors_have_one_per_frame_caller` | green |
| 48 | Static capture and frame-loop tests hold | existing tests; G PNG comparison against 47088b4d | green for 1(a), 1(b) and the renderer pieces: 13 of 13 scenes byte-identical; rerun on the final tree |
| 49 | Mirror light count equals the main view's | G renderer test, promotion frame included | green |
| 50 | Capture rows fail with no adapter when required | shared helper; the gate pass sets `POSTRETRO_REQUIRE_GPU` | achievable as stated |
| 51 | Bundle runs a capture runspec outside the repository | G `xtask sdk-check` capture step, release-engine refusal included | achievable as stated |
| 52 | Captures beside windowed screenshots | owner, in-engine | manual |
| 53 | Bone-socket attachment capture on the PR | owner reads it; the executor takes it | manual |

## Tasks
Task 1 is the brief's named first slice. Its three commits follow the brief's Path; nothing is added.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | First slice. (a) Split `redraw`, behavior-preserving, own commit. (b) Extract the shared presentation step and `PresentationState`; rows 21, 47, 48. (c) A capture-bearing runspec on a fixture with one emitter, one dynamic light, one fog volume and one promotable light near a skinned mesh, captured at tick 0 and a later tick | integrating executor; workers for (a), (b), (c) | — | landed. Two processes write equal PNGs of an emitter, a fog volume, lights and a skinned prop at ticks 0 and 60 |
| 2 | Mirror light count, own commit; row 49 | renderer worker | 1b | landed. Renderer lib with the clamp: 1,953 pass. With the fix off, the row's test fails |
| 3 | Run contract: full `capture` vocabulary and parse failures, feature refusal, output checks before tick 0, named failures, dump marker and `out_of_frame`; rows 3–7, 10, 28, 50 | runspec worker; executor integrates | 1 | |
| 4 | Presentation parity: install passes, weapon on the body, ghost commands and history, limiter and fades on tick time with judging split from culling, mod profile and player defaults, `--baked-root`; rows 2, 8, 9, 11–20, 22–25 | integrating executor | 3 | |
| 5 | Player pose and viewmodel: held view, override parity, opt-in first-person pass, motion layer per tick; rows 26, 27, 29–31 | worker | 4 | |
| 6 | Isolated mode: renderer history reset, app-side clears, repeatable per-capture preloads, streaming modes from the runspec, resolution per capture; rows 1, 32–39, 46 | renderer worker for the reset; executor for residency | 2, 4 | |
| 7 | Continuous mode: a frame every tick, overrides as extra draws, settled residency with eviction, streamed residency; rows 40–45, rest of 7 and 46 | integrating executor | 6 | |
| 8 | Bundle and docs: `sdk-check` capture step, `xtask observe`, `docs/agent-runs.md` capture section, fixture README; row 51 | worker | 7 | |
| 9 | Evidence: fixture captures for row 52, bone-socket capture for row 53 | integrating executor | 5, 7 | |

Highest-risk points, in order: the extraction in 1b, a reused lightmap pool matching a fresh one byte for byte in 6, and synchronous eviction in 7. If the pool in 6 cannot match, the fallback rebuilds the level set per capture.

Merge risk: `claude/transparency-translucency-textures-52c79b` edits static capture's scene and setup, `claude/adoring-cray-0oc1qk` trims `redraw`'s input stage, and `ready/movement--eye-easing` will edit the pawn eye. Main merges into this branch after task 1 and before the review.
