# E20--scripted-run-capture — plan of record

mode: resumable
status: done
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
- A lightmap preload into a used pool can defer on a retiring generation, which static capture treats as fatal. Isolated captures restore both streamed pools to their first generation instead, so nothing is left to retire. Measured on two maps: at most about 0.1 s more per extra capture.
- Both capture render entries force SH to land synchronously. Streamed continuous mode needs an entry that does not. Its hold on the first view warns after 10 s without an arrival and goes on, as play does.
- SH mode is read from the environment on every frame. A mode field on `LevelStreaming` replaces that read in a capture run, and the loader gains an entry naming all three modes.

### Entry and output
- Billboard emitters never draw their authored tint: `SpriteInstance` has no colour. Fixtures tell billboards apart by sprite, not tint. Pre-existing; left alone here.
- The batch driver's animation clock reads (N−1)/60 in the state after N ticks; windowed play's reads N/60. A capture run keeps the driver's clock, because the sim poses hit zones from it and moving it would change batch dumps. A clip running since install shows one tick earlier than in play; a clip a tick starts shows the same phase.
- Headless runs exit before `--baked-root` is parsed, and `postretro run` always passes it. A batch run loads no textures, so nothing shows today. A capture run would draw placeholder materials in a bundle project, so it honours the flag.
- `level_load/gpu_gate_tests.rs` pins every production renderer construction by file and count. The run's offscreen renderer goes on that list.
- Integration capture tests skip with no adapter whatever `POSTRETRO_REQUIRE_GPU` says. Row 50 needs one shared helper that honours it.

### Merged with main at landing (`eec909a04`)
No Decision or Acceptance row changed.
- Main's level installs moved to a stage list that needs the app. A capture run calls the same stage bodies, through free functions the stages call too.
- Main holds the outgoing picture while a level settles, so play's hold draws no frame of the new level. Streamed continuous mode does the same: it settles, starts promotions whole, then streams.
- Animated model glow joined the presentation step. Its clamps step once per tick, like the emissive ones.
- The level streaming step is main's `SessionStreaming::run_level_streaming_step`, which replaces this build's `LevelStreaming::run_step`.
- Main's own headless aim change is decided and not built. A capture run aims as the batch driver does until it lands.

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
- G rows ran on Mesa's software Vulkan driver with the clamp: `scripted_capture` and all 42 `scripted_run_*` tests pass in one run with `POSTRETRO_REQUIRE_GPU` set. None has run on a hardware GPU.
- Row 39's settled angle is 144°, the outgoing clip's, as `mesh_anim.rs::build_capture` falls back to it; leaked history would give 88°.
- Row 45 needs its own map, `scripted-run-approach`: residency covers 32 m of movement, so a run that stays nearer streams nothing.
- Positive controls, each by breaking the engine once: skipped history reset fails 32–37 and 39; kept planar selection 35; kept fluid eye 38; a stale tick 0, 42; overrides first, 41; an extra held draw, 43; skipped settling 45.
- Main merged after the G run. It changed the focus step, sliders and the two command drains in `redraw`; nothing a headless run reaches.
- Final tree, `7525c82d0`: engine suite 4,026 pass, other crates pass, renderer lib 1,963 pass (only comments changed there since). Two `tools/tests/test_gen_stress_map.py` tests and one `needless_bool` clippy lint in `render-cpu/src/frame_budget.rs` fail, as they do on `main`.
- Rows 3 and 48 compare with binaries and PNGs from 47088b4d, taken before the first engine edit.

- Merged tree, onto main's `eec909a04`, same software driver and clamp. Engine suite: 4,078 pass, 0 fail. Scripted captures: 43 of 43 with `POSTRETRO_REQUIRE_GPU` set. Renderer lib: 2,141 pass, 1 fails, 33 ignored.
- That one failure, `a_declared_glow_scales_and_tints_the_glow_alone_on_both_targets`, fails on `eec909a04` itself with the same numbers. Preflight's clippy passes. The `needless_bool` lint shows only when clippy covers test code, on `main` too.
- Rows 3 and 48 ran again on the merged tree, against an engine built from `eec909a04`: 6 of 6 dumps equal, 15 of 15 scenes byte-identical.

## AC-to-proof
Rows are numbered in the brief's order. **G** needs an adapter. A renamed test updates its row.

| AC | Row | Proof | Status |
|---|---|---|---|
| 1 | Two ticks, two processes, equal PNGs | G `scripted_capture_repeats_byte_identically` | green |
| 2 | Two capture runs, equal dumps, settled writes shown (P8) | G `capture_run_dump_repeats_and_shows_settled_writes` | green |
| 3 | Capture-free dump equals the starting commit's, no adapter | recorded comparison against the 47088b4d binary, adapter hidden: 6 of 6 maps equal; again after the merge, against main | green |
| 4 | Build without `capture` refuses by name (P4) | `capture_section_without_feature_fails_before_map_load`; `headless_byte_identity` | green |
| 5 | Capture-list and field parse failures (P12) | `runspec` unit tests, one per field; G tick-`ticks` and `ticks: 0` runs | green |
| 6 | Bad output paths fail before tick 0 | `capture_outputs_are_checked_before_the_first_tick` | green |
| 7 | Same dump across modes, marker, ids, `out_of_frame` (P20) | G `capture_run_dump_ignores_modes_and_views` | green |
| 8 | A tick-0 capture changes nothing else (P26) | G `tick_zero_capture_leaves_run_unchanged` | green |
| 9 | Waits and crossings stay skipped | G `capture_run_skips_waits_and_crossings_as_batch_does` | green |
| 10 | Second capture fails, first PNG stays (P17) | G `failed_capture_names_itself_and_keeps_earlier_pngs` | green |
| 11 | Tick 0 draws the installed level (P1) | G `tick_zero_draws_install_time_light_and_no_particles` | green |
| 12 | Emitter and burst lifetimes (P15) | G `emitter_and_burst_billboards_follow_ticks` | green |
| 13 | Dynamic light and fog volume at k+1 (P12) | G `effects_of_tick_k_draw_at_k_plus_one` | green |
| 14 | Map's `fog_pixel_scale` | G `capture_run_uses_the_maps_fog_scale` | green |
| 15 | Mover position and removals at tick N (P14) | G `capture_draws_the_dumped_mover_pose` | green |
| 16 | Mover-carried light | G `carried_light_follows_its_mover` | green |
| 17 | Skinned entity, two poses, repeatable | G `skinned_entity_animates_between_captures` | green |
| 18 | Reaction-spawned enemy draws its clip (P27) | G `spawned_enemy_draws_its_clip_pose` | green |
| 19 | NPC equip timing (P32) | G `npc_equip_shows_two_ticks_after_the_request` | green |
| 20 | Body throws its weapon's shadow (P29) | G `player_body_shadow_carries_the_held_weapon` | green |
| 21 | Body aim and facing (P33) | `player_body_instance_follows_the_applied_aim`, `player_body_runs_forward_facing_where_it_aims`, on the step's output | green |
| 22 | Ghost arm and colour ramp (P30) | G `ghost_link_steps_apply_at_the_next_tick` | green |
| 23 | Mod profile, saved options, reflection quality | G `capture_run_draws_the_mod_profile_at_player_defaults`, own test mod | green |
| 24 | Emissive limiter on tick time (P24) | G `emissive_clamp_steps_once_per_tick`, `emissive_clamp_ignores_preload_frames` | green |
| 25 | Ghost fade on tick time (P28) | G `ghost_fade_steps_once_per_tick` | green |
| 26 | Player pose equals the override | G `player_pose_equals_the_dumped_eye_override` | green |
| 27 | Aim at N, spawn facing, teleport (P13) | G `player_pose_ignores_the_ticks_own_aim` | green |
| 28 | No local pawn (P5) | G `player_pose_without_a_pawn_fails_by_name` | green |
| 29 | Same tick, same pose (P2) | G `same_tick_same_pose_captures_match` | green |
| 30 | Viewmodel on and off (P6) | G `viewmodel_flag_draws_only_an_equipped_weapon` | green |
| 31 | Reload dip shows, view feel does not (P25) | G `viewmodel_shows_weapon_actions_and_no_view_feel` | green |
| 32 | Two distant areas (P3, P16) | G `isolated_captures_ignore_residency_history` | green |
| 33 | Promotion weight 1 (P7) | G `isolated_promotion_starts_whole` | green |
| 34 | No trace of an earlier promotion (P9) | G `isolated_capture_drops_an_earlier_promotion` | green |
| 35 | Planar plane and fog upload (P10) | G `isolated_capture_drops_planar_and_fog_history`; G renderer `drop_view_history_uploads_no_fog_volume_the_next_view_hides` | green |
| 36 | Entity shadow in the mirror (P31) | G `isolated_mirror_shows_the_entity_shadow` | green |
| 37 | Far resample stride (P11) | G `isolated_far_entity_resamples_its_pose` | green |
| 38 | Fluid eye (P22) | G `isolated_override_fogs_at_settled_weight` | green |
| 39 | Interrupted blends (P23) | G `isolated_interrupt_uses_the_fallback_clip` | green |
| 40 | Continuous crossfade (P18) | G `continuous_promotion_crossfades_over_ticks` | green |
| 41 | Override order on a tick (P21) | G `continuous_player_pose_ignores_same_tick_overrides` | green |
| 42 | Continuous tick 0 equals isolated (P19) | G `continuous_tick_zero_equals_isolated` | green |
| 43 | Earlier player-pose captures add no history | G `continuous_player_pose_captures_add_no_draw` | green |
| 44 | Continuous with no pawn | G `continuous_run_without_a_pawn_names_the_mode` | green |
| 45 | Settled misses nothing; streamed completes | G `settled_views_miss_nothing_and_streamed_runs_complete` | green |
| 46 | Streaming variables ignored, one warning each | G `streaming_environment_is_ignored_with_one_warning`; cap half under `dev-tools` | green |
| 47 | One presentation step | source gate `collectors_have_one_per_frame_caller` | green |
| 48 | Static capture and frame-loop tests hold | existing tests; G PNG comparison against 47088b4d | green: 15 of 15 baked scenes byte-identical on the final tree, and again after the merge, against main; `mover-setpiece` not baked |
| 49 | Mirror light count equals the main view's | G renderer test, promotion frame included | green |
| 50 | Capture rows fail with no adapter when required | shared helper; the gate pass sets `POSTRETRO_REQUIRE_GPU` | green |
| 51 | Bundle runs a capture runspec outside the repository | G `xtask sdk-check` capture step, release-engine refusal included | green |
| 52 | Captures beside windowed screenshots | owner, in-engine; captures in `captures/play-comparison.jpg` | manual, open |
| 53 | Bone-socket attachment capture on the PR | owner reads it; the executor takes it: `anim-demo` at ticks 30, 60 and 90, tick 60 in `captures/bone-socket-attachment.jpg` | manual, taken; the owner's read is open |

## Tasks
Task 1 is the brief's named first slice. Its three commits follow the brief's Path; nothing is added.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | First slice. (a) Split `redraw`, behavior-preserving, own commit. (b) Extract the shared presentation step and `PresentationState`; rows 21, 47, 48. (c) A capture-bearing runspec on a fixture with one emitter, one dynamic light, one fog volume and one promotable light near a skinned mesh, captured at tick 0 and a later tick | integrating executor; workers for (a), (b), (c) | — | landed. Two processes write equal PNGs of an emitter, a fog volume, lights and a skinned prop at ticks 0 and 60 |
| 2 | Mirror light count, own commit; row 49 | renderer worker | 1b | landed. Renderer lib with the clamp: 1,953 pass. With the fix off, the row's test fails |
| 3 | Run contract: full `capture` vocabulary and parse failures, feature refusal, output checks before tick 0, named failures, dump marker and `out_of_frame`; rows 3–7, 10, 28, 50 | runspec worker; executor integrates | 1 | landed |
| 4 | Presentation parity: install passes, weapon on the body, ghost commands and history, limiter and fades on tick time with judging split from culling, mod profile and player defaults, `--baked-root`; rows 2, 8, 9, 11–20, 22–25 | integrating executor | 3 | landed |
| 5 | Player pose and viewmodel: held view, override parity, opt-in first-person pass, motion layer per tick; rows 26, 27, 29–31 | worker | 4 | landed |
| 6 | Isolated mode: renderer history reset, app-side clears, repeatable per-capture preloads, streaming modes from the runspec, resolution per capture; rows 1, 32–39, 46 | renderer worker for the reset; executor for residency | 2, 4 | landed |
| 7 | Continuous mode: a frame every tick, overrides as extra draws, settled residency with eviction, streamed residency; rows 40–45, rest of 7 and 46 | integrating executor | 6 | landed |
| 8 | Bundle and docs: `sdk-check` capture step, `xtask observe`, `docs/agent-runs.md` capture section, fixture README; row 51 | worker | 7 | landed |
| 9 | Evidence: fixture captures for row 52, bone-socket capture for row 53 | integrating executor | 5, 7 | captures taken; they go on the PR |

Highest-risk points, in order: the extraction in 1b, a reused lightmap pool matching a fresh one byte for byte in 6, and synchronous eviction in 7. If the pool in 6 cannot match, the fallback rebuilds the level set per capture.

Merge risk: `claude/transparency-translucency-textures-52c79b` edits static capture's scene and setup, `claude/adoring-cray-0oc1qk` trims `redraw`'s input stage, and `ready/movement--eye-easing` will edit the pawn eye. Main merges into this branch after task 1 and before the review.
