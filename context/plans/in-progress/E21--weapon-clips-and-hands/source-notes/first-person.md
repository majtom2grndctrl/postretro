# E: first-person draw path, palette budget, arms seams, capture

Checked at HEAD / origin/main d2d8949e. Read-only; nothing built or run.
Path prefixes: `P/` = crates/postretro/src, `FS/` = P/scripting/frame_systems, `RC/` = crates/render-cpu/src/mesh_instances, `R/` = crates/renderer/src/render.
The brief and research say `frame_systems/...`; the real dir is `P/scripting/frame_systems/`.

## 1. Verdict table

| Claim | Verdict | Evidence / current fact | Supports |
|---|---|---|---|
| `collect_viewmodel` emits one instance: `rigid()`, no pose inputs/capture, `resample:false`, key `Attachment{holder:weapon_seed, attachment_index:usize::MAX}`, mirror hidden, no attachments/shadow | HOLDS, plus new arg | FS/mesh_render.rs:490 `collect_viewmodel(&mut self, model:&str, transform:Mat4, weapon_seed:u32, glow:Option<PresentedGlow>)`. `glow` (animated-model-glow) and `shadow_bias_scale:1.0` are new. Sole production caller P/frame_loop/mod.rs:2464 | Path + "Skinned viewmodel" |
| Key is `Entity`/`Attachment`/`Ghost`; none names the model | HOLDS | RC/input.rs:20-35 | Path |
| `SnapshotStore` keyed by bare seed | HOLDS | R/mesh_pass/pose.rs:37 `HashMap<u32,StoredSnapshot>`; R/mesh_pass/frame_upload.rs:123 `HashMap<u32,SnapshotTag>`; `CaptureInstruction.seed:u32` (crates/model/src/sample_params.rs) | **Decision** (shares no fade) |
| Client fallback viewmodel seeds with pawn id | HOLDS | P/viewmodel/asset.rs:75 `client_viewmodel`, `seed: local_pawn` when inventory holds no weapon | research |
| `plan_mesh_frame_plans` admits each priority's world before that priority's viewmodel; `holder_group` atomic; `MAX_PALETTE_ENTRIES` | HOLDS | RC/planner.rs:113-235 (loop 0..3), :247 group walk, :339 atomic admission; MAX=4096 planner.rs:21 | **Decision** (full palette) |
| Nothing culls the viewmodel plan by bounds | HOLDS (collector+planner read) | collect_viewmodel sets `forward_visible:true`, no cull | research |
| Out-of-view bodies skip sampling, distant thin | HOLDS | FS/mesh_render.rs:20-80 strides | research |
| `sample_instance` writes identity for unresolved primary with no pose stack+inputs; so skinned viewmodel under `rigid()` draws bind pose | HOLDS (read) | R/mesh_pass/pose.rs:335, identity fallback in the `let Some(primary) ... else` arm. Nothing asserts a viewmodel is rigid; renderer draws any skinned model | **Decision** |
| A fade that interrupts a fade starts from a renderer-captured pose; CPU sampler cannot see it, uses primary | HOLDS | FS/attachments.rs:143-205 (`FadeSource::Snapshot` -> `sample_primary_world_pose`) | **Decision** (palm=grip through interrupted fade) |
| `AnimationClip` events: `ClipEvent{name,time}`, no `end` | HOLDS | crates/model/src/clip_events.rs:11-16 | **Decision** |
| `rifle/view.gltf` skinned, travel below root, magazine joint, idle/fire/reload/draw, both grips, mag_out/mag_in, release_l | HOLDS | JSON: 1 skin, 7 joints; grip_r, grip_l (child of magazine), muzzle, magazine, slide, receiver, root; reload extras mag_out .3, release_l .567-.9, mag_in 1.1; no events on others. Bounds and muzzle (0,.35,-1.006) identical to model.gltf, so placement carries over | **Decision** (first art) |
| `exo_red/arms.gltf`: tagged chains, palm leaf sockets, `hold` | HOLDS (JSON) | 49 joints; armL/armR/handL/handR; palm_l/palm_r joints; one clip `hold` (loop flag is engine-side; not checked in glTF) | **Decision** |
| "Existing rigid model.gltf remains the pickup model" | HOLDS | content/dev/scripts/reference-rifle.ts:36 `viewmodel` still `rifle/model.gltf`, :63 world mesh same; :46 `muzzleOffset:[0,.3,-.9]` | research Art |
| `ready/E20--scripted-run-capture` records the viewmodel via `collect_viewmodel` at zero view feel | STALE | Plan is `context/plans/in-progress/E20--scripted-run-capture` on main (index+research only); implementation unmerged on origin/claude/clever-darwin-oa5xa8. Main capture has no viewmodel: R/renderer_render_frame.rs:829-840 returns before the viewmodel pass (:872) | row "If E20 has landed" |
| `viewmodel_world_transform` "private to main.rs" (E20 research) | STALE | P/viewmodel/transform.rs:42, `pub(crate)`, takes `(&FrameEye, &WeaponPlacementDescriptor, ViewmodelOffset)` | path |
| Versions "30 / 48 at read", epoch 20 (Wire format, research) | STALE | main: SNAPSHOT_VERSION 32, WIRE_VERSION 51, TUNING_PAYLOAD_EPOCH 22 | **Decision** (advance by one: still valid relatively) |
| Docs: "Decided, not yet built" viewmodel paragraph | HOLDS | context/lib/rendering_pipeline.md:1447 | At landing |
| Handover: motion layer signals are the read point | HOLDS | P/viewmodel/motion/signals.rs:147 region `weapon_in_hand`, layer.rs:62 | **Decision** |
| Client weapon entity has no `clips`; resolve by archetype | HOLDS in draw path | `DrawnViewmodel.weapon` already carries canonical name (asset.rs:14-22); motion layer already does archetype lookup (layer.rs `weapon_profile`) | Path |
| `weapon_presentation_models` preload, no runtime loading; `visual_deferral.rs` lists deferred fields | HOLDS | crates/sim/src/scripting/builtins/data_archetype.rs:321; P/startup/lifecycle_world_models.rs:46; P/level_load/model_prediction.rs:138; crates/scripting-core/src/runtime/visual_deferral.rs:11,66 (now also projectile assets) | Path |

## 2. False or shaky Decision premises

No Decision premise in this area is false or already built. Shaky/underspecified, real for builders:

1. **"`fire` | from each shot | ... at rate 1" + "Clip time runs on the game tick"**: the shot signal carries no shot tick. `WeaponEmission` (crates/entities/src/reactions/emitter.rs:75) has `shot_id`, whose `start_tick` is the *initiating* tick "including across held cursor ticks" (crates/foundation/src/weapon_activation.rs:40-46), so burst shots share it. The frame loop batches emissions across all of a frame's ticks (frame_loop/mod.rs:415,1191). Buildable (stamp the tick where ticks are collected; client predicted shots come post-loop at :1300), not free.
2. **Scripted-run row** ("If `E20--scripted-run-capture` has landed ... If not ... that brief takes the capture row"): E20 is in flight (claimed on main, PR branch unmerged), so which arm applies depends on merge order. Not a contradiction; orchestrator should pin it.
3. **Asset contract "skinned with clips" viewmodel vs muzzle tooling** (not a Decision contradiction, a doc/tool gap the brief does not mention): view.gltf's `muzzle` is a skinned joint. `read_muzzle_offset_in_model` (crates/model/src/mount.rs:239) rejects that (`SkinnedMuzzleSocket`); docs/weapon-mounts.md:171-184 tells authors to use a rigid `muzzle`; SDK field doc (crates/sim/src/scripting/primitives/mod.rs:564) says the same. Runtime is unaffected (below). The dev rifle can still read from model.gltf (same value); a third party shipping only a skinned weapon cannot use `--read-muzzle-offset`. Decide: tool reads rest pose of a joint muzzle, or docs say so.

### Muzzle answer
Nothing at runtime reads a socket off the first-person model. Fire origin = descriptor/tuning `muzzleOffset` through `muzzle_world_origin` (crates/sim/src/weapon/mod.rs:450: placement + aim basis; no sway/bob/clip). Observed launch uses constant `HELD_GUN_OFFSET` (P/projectile_emergence.rs). No muzzle-flash/muzzle-light subsystem exists (grep: only a renderer test name). Skinning the viewmodel or moving the muzzle joint with a clip changes nothing; missing socket on the viewmodel breaks only the authoring read. view.gltf does carry `muzzle`.

## 3. Seam map

### Collect + composition
- Frame loop block frame_loop/mod.rs:2450-2475: `followed_player_pawn` (P/main.rs:1724) -> `drawn_viewmodel` (asset.rs:25) -> `collect_viewmodel(model, viewmodel_world_transform(&eye,&placement,app.viewmodel_motion.offset()), seed, session.model_glow.first_person())` -> `renderer.set_mesh_draws` :2475. Arms hook: between 2464 and 2475, so both are contiguous viewmodel-suffix inputs.
- `drawn_viewmodel(registry, pawn, content, endpoint) -> Option<DrawnViewmodel{seed,weapon,model,placement}>`; second consumer: model glow (P/model_glow/stage.rs:46). `host_viewmodel`/`client_viewmodel` private; client placement comes from host tuning.
- Transform order (transform.rs:14-64):
  `world = view^-1 * motion.apply( T(place_off + bob) * R(sway * place_rot) )`
  bob = (eye_offset·camera_right, eye_offset.y, 0) (eye_offset includes pose eye drop, which carries crouch/landing view feel, P/frame_eye.rs:167-256); sway = Ry(yaw_offset)*Rx(pitch_offset)*Rz(roll) (view-feel sway/impulses; held pose pitch/roll deliberately excluded).
  motion (offset.rs): `swing * T(origin+shift) * turn * T(-origin) * base` = first turn about the weapon's origin + shift, then swing about the camera (look lag). Pose summed before that (layer.rs:101-126): `lowered(switch.max(vault)) + reload_dip + (fire_kick + landing_kick + idle_drift)*view_feel_scale`; swing = look_lag.
  FOV/aspect: fixed 70° hfov, near .01 far 2 (R/renderer_frame.rs:12-24); `update_viewmodel_view_projection(app.camera.aspect(), render_camera.view_matrix)` (frame_loop:2322). Same view matrix as the transform; arms need nothing extra.
- **Arms composition trap**: "every offset applied to the weapon after its own placement" must be a rigid delta, not a re-run of the function with arms placement. `motion.apply(arms_base)` pivots on `arms_base.w_axis` (the eye for default placement) and sway would turn about the arms origin, so the hands leave the grips. Correct: `Δ = drawn_cam * (T(wp_off)*R(wp_rot))^-1`; `arms_world = view^-1 * Δ * T(ap_off)*R(ap_rot)`. Existing test `offset_value_reproduces_the_drawn_transform` (transform.rs:302) proves this rigid-delta form for the motion layer only.
  IK hand targets must be computed from placements alone: `arms_placement^-1 * weapon_placement * grip_pose`; this gives the "bit/solve equal at rest and with channels active" row. Never derive from drawn matrices.
  `arms.placement` omitted = `WeaponPlacementDescriptor::default()` (zero; crates/foundation/src/data_descriptors/types/combat.rs:327-334, `camera_space` :377), NOT `resolve_weapon_placement` (legacy non-zero).
- Skinned weapon sample: unskinned keep `MeshSampleParams::rigid()`; skinned with no action/idle needs `MeshSampleParams::rest()` (rigid = identity = bind). Behaviour of `rest()` on the synthetic one-joint skeleton: UNVERIFIED, so branch on skin.
- `resample`: `PaletteCache::must_sample` = `resample || !cached` (pose.rs:184). A playing clip needs `resample:true` every frame (simplest: always for skinned viewmodel+arms). Key omits model, so fallback viewmodel (seed=pawn) changing archetype would otherwise reuse a stale run of a different joint count; same for arms.
- Keys: arms need e.g. `Attachment{holder: weapon_seed, attachment_index: usize::MAX-1}` — same holder gives one atomic group. Put the weapon FIRST: an uncached group head suppresses the whole group (planner.rs:339 area). `presentation: Viewmodel` (also sets `skips_near_dissolve`), `dynamic_shadow_visible:false`, `mirror: Hidden`, `glow: None` for arms. With no weapon: no arms.
- Seed changes pawn->weapon id when client inventory arrives: any action-layer/fade state keyed on seed restarts there.

### SnapshotStore collision ("body sharing the viewmodel seed keeps its own fade")
- Today no viewmodel captures. Once it does, client fallback seed == pawn id == body's `phase_seed`: one store entry per u32, `apply_capture` idempotent by tag, one `active_fades` slot -> they clobber. Raw EntityId has no spare namespace bit. Change the store key (pose.rs:37,125,143; frame_upload.rs:123-170; `sample_instance` `seed`/`InstancePoseSample`), e.g. key by `MeshPaletteCacheKey` or a plan namespace. Tests using the u32 store live in R/mesh_pass/tests.rs.
- Palette keys already distinct (`Entity` vs `Attachment{..MAX}`); body attachments use `Attachment{pawn, i}` small i: no clash. `holder_group` collides for fallback seed but plan kind separates (test `plans_separate_adjacent_same_holder_world_and_viewmodel_inputs`).

### Interrupted-fade CPU pose (arms IK)
`sample_modified_world_pose` (attachments.rs:143, private) is the only CPU path; it substitutes primary during snapshot fades, so palms would leave grips. Builder needs a CPU-side capture equivalent (`postretro_model::anim::capture_blend` is pure) that agrees with the renderer, including the renderer's miss->fallback degrade (culled frame, isolated capture). Grips on a rigid weapon arrive as `AttachmentBinding/SocketBinding::RigidRest`, skinned as joint: handle both. Model data source: `HitZoneStore` (retains skeleton, clips, sockets, pose_stack; crates/sim/src/scripting_systems/hit_zones.rs:145-180), filled by the level model sweep.

### Palette admission: put viewmodel first
- Today: order per priority world-then-viewmodel, so a forward-world flood drops the weapon. Change RC/planner.rs:113-200: plan the viewmodel group(s) (all priorities) before the world priority loop; keep dense instance offsets (world, viewmodel, ghost) as is. Keep `viewmodels_are_a_suffix` split. Update doc comment frame_plan.rs (`MeshFramePlans`, "for each of three priorities, world then viewmodel").
- Tests pinning order/bases (RC/tests.rs): `plans_partition_world_and_viewmodel_with_shared_buffer_offsets` :471 (viewmodel palette_base 6 -> 0), `plans_apply_visibility_priority_globally_across_world_and_viewmodel` :500 (base asserts and dropped world), `plans_separate_adjacent_same_holder_world_and_viewmodel_inputs` :540 (base 5 -> 0). Offsets asserts stay. Also ghost/mirror-only rank tests :920,:964,:1020,:1101 (should be unaffected).
- `planned_forward_sample_bounds` includes viewmodel bounds when windowed; skinned bounds are a bind/envelope box per model. IK can move arm vertices outside it (SH sample cells only; no viewmodel cull). UNVERIFIED whether the envelope covers clips for these assets.

### Mirrors, shadows, ghosts, own body
- Viewmodel excluded by: `MirrorReach::Hidden`; planner forces Hidden for non-world (planner.rs ~:285); shadow depth and promotion receive only `plans.world` (renderer_render_frame.rs:250-275); ghosts come from a separate list (`set_ghost_mesh_draws`), never include viewmodel inputs.
- Own body: `shadow_only` only for the local role (crates/netcode/src/remote_materialize.rs:29-63); `forward_visible=false`, `dynamic_shadow_visible=true`, mirror reach from mirror cells (mesh_render.rs:370-395). Planar reflection draws the world plan.

### Frame loop, events, clocks
Order in P/frame_loop/mod.rs: ticks (:1241 host) -> presentation samples -> client fire path :1300 (predicted shots) -> `observe_client_weapon_edges` :1307 -> **"Audio" stage** :1318: descriptor sounds gathered, `audio.play` :1428 -> script drain / named reactions :1446 -> frame-end removal ~:1690 -> eye :~1830, `viewmodel_motion.advance` :1878 -> `audio.update` :1950 -> `app.anim_time = frame_anim_time` :1978 -> `GlowStage` :2180 -> viewmodel VP :2322 -> mesh collect :2436, viewmodel :2464 -> render.
- Clip-event evaluation must run after ticks/client fire path and **before :1420-1428** so sounds reach the same frame's audio and `emits` reach the :1446 drain. It cannot be done in the collect step (too late: next-frame sound). It runs on zero-tick frames too; use tick state + `frame_result.alpha`.
- Tick-derived time ignores `anim_time_scale` and dev `frozen` (only `anim_time` is held: main.rs:6246-6258, frame_loop:120-123, :1978); ticks keep running. No gameplay pause: menu-captured frames still tick. Connected clients scale the tick accumulator (prologue.rs:38-42). Whether dev-freeze should hold weapon clips is unspecified.
- State timers have no previous-tick copy; reuse `StateTimer::presented_progress` = elapsed - (1-alpha)*tick (motion/signals.rs) so clip and dip agree.

### Motion handover (per signal -> channel)
| signal | channel | turn off for |
|---|---|---|
| `WeaponInHand.equip` Lowering/Raising -> `SwitchWeight` | `lowered` pose (shared with vault via `lowered_weight = switch.max(vault)`) | putAway / draw |
| `fire_blocking_vault` -> `VaultLower` | same | never |
| `reload_cycle` (local timer or host clock) -> `ReloadDip` | dip | reload |
| `idle && reload.is_none()` -> `IdleDrift` | drift | idle |
| shots/landings -> `Kick`; `look` -> `LookLag` | feel/swing | never |
Join point: `ViewmodelMotion::advance` (layer.rs:62) — add per-weapon "resolved" flags (from `content` by archetype, like `weapon_profile`).
Traps: (a) merely passing `equip=None` makes `SwitchWeight` release over MIN_RELEASE_S (switch_weight.rs `advance`), so a clip-authored draw after a procedural lower would still show the offset; P15 "no weight for a half a clip plays" needs `weight.rest()`-like handling. (b) `lowered_weight` feeds back as the next lower's rise-from, including vault. (c) Vault must still lower a fully authored weapon. (d) The dip releases when its input goes None; a switch carries the old pose out. (e) `layer_advance_allocates_nothing` (layer_tests.rs:655) — the lookup must not allocate.

### Assets/preload/reload
Add arms model to `weapon_presentation_models` (data_archetype.rs:321; consumers lifecycle_world_archetypes.rs:43, model_prediction.rs:138; test :2906 region) or a sibling list; add `arms.model` to `defer_visual_asset_descriptor_refreshes` (only compares mesh/weapon today). New `arms` field on `EntityTypeDescriptor` will hit every struct literal.

### Gates and traps
- `the_frame_resolves_glows_before_the_lights_and_draws_that_read_them` (model_glow_tests.rs:531) reads frame_loop/mod.rs source: exactly ONE `session.mesh_render.collect_viewmodel(` and one `session.model_glow.first_person()`, in order. A second call for arms breaks it: use a separate method (`collect_arms`) or an extended signature.
- ~15 other tests `include_str!` frame_loop/mod.rs (startup/held_frame_tests.rs, lifecycle_*tests, app/render_extents.rs, window_modes, fluid_presentation/tests.rs, emissive_volume_bridge_tests.rs, ghost_links).
- `collect_viewmodel_appends_only_a_world_space_viewmodel_instance` mesh_render.rs:927; model_glow_tests.rs:473 also calls it.
- `rest_transform_is_bit_equal` transform.rs:212.
- R/mesh_pass/material_tests.rs:191 `windowed_bloom_follows_the_viewmodel_and_capture_keeps_its_order` pins "capture never reaches the viewmodel" (E20 changes it).
- Alloc probes: layer_tests.rs:655; model_glow_tests.rs ~:650 (steady-state glow frames allocate 0); collectors intern model handles (`viewmodel_model_handles`) — do the same for arms.
- `MeshSampleParams`, `PoseInputs` are `Copy`; `MeshInstanceInput` is carried verbatim into `PlannedInstance` (planner literal at :400 region; many test literals in RC/tests, R/*_frame_test.rs, ghost_render, attachments).
- Clock/feature gates: viewmodel GPU timing pass `viewmodel`; capture behind `capture` feature.

## Scripted-run capture (origin/claude/clever-darwin-oa5xa8, unmerged PR 783)
Main today: static capture only (P/capture/driver.rs:861 receiver collect; no viewmodel, offscreen returns before the pass).
Branch (26 ahead, 93 behind main, merge base ecd5d37a; plan.md says tasks 1-9 landed/captures taken):
- Splits `redraw` into `frame_loop/{fixed_ticks,posed_frame,sounds,eye,render_prep,submit,...}.rs` (mod.rs -2950 lines).
- New `scene_presentation/`; the viewmodel collect moves to `scene_presentation/scene_draws.rs` `collect_meshes` (viewmodel chosen by a closure), shared by windowed and capture. `viewmodel_motion` moves to `PresentationState` (`app.presentation.viewmodel_motion`), advanced in `frame_loop/eye.rs` and `observability/capture_run/advance.rs::step_viewmodel_motion` (view_feel_scale 0, `alpha: TICK_END`).
- Capture draw (`capture_run/draw.rs`) uses `host_viewmodel` directly, opt-in `FirstPersonPass::Record`; renderer gets `renderer_viewmodel_frame.rs`; `alpha=1`; its animation clock reads (N-1)/60 (tick-derived clip time is unaffected; `anim_time`-derived fades would be one tick off play).
- Isolated mode clears palette cache and snapshot store per capture (an interrupted fade falls back; CPU IK must degrade the same way).
Conflicts to expect: `git merge-tree` with main already reports many (frame_loop/mod.rs, frame_loop/planar.rs, capture/{lightmap,prepared}.rs, main.rs, renderer_capture.rs, session/, startup/). Semantic: the branch's `collect_viewmodel` is 3-arg (no `glow`); it imports `host_viewmodel` which main has since made private behind `drawn_viewmodel`. E21 clip-event/audio hook and arms collect would have to be redone in `frame_loop/sounds.rs` and `scene_presentation/scene_draws.rs` if E20 lands first. Recommend landing E20 first or keeping E21's frame-loop touch to one call per seam.

## Open PR branches
main: WIRE 51 / SNAPSHOT 32 / epoch 22.
| branch (claude/…) | ahead/behind | version constants | likely-file touches (production unless noted) |
|---|---|---|---|
| clever-darwin-oa5xa8 (E20 capture) | 26/93 | none changed (51/32/22) | main.rs +30/-108, frame_loop/* split, capture/*, viewmodel/motion/mod.rs, renderer capture/viewmodel; no gltf_loader/wire/netcode src |
| exciting-sagan-0vypvy (slope following) | 23/209 | **epoch 21->22** on branch; main is already 22, so must re-number to 23 (branch WIRE 50, stale vs 51) | main.rs +5/-4, mesh_render.rs +1, sound_events/descriptors.rs, netcode (movement_state, prediction, reconcile, replication, tuning_payload), entities descriptors/types/entity.rs +19/-3, scripting-core descriptors; no wire.rs/gltf_loader/attachments |
| great-darwin-k8c1px (blocking volumes) | 22/93 | none | main.rs +17, frame_loop/mod.rs +5, mesh_render.rs +1, netcode (prediction, reconcile, presentation, many tests), sim/weapon/mod.rs |
| trusting-carson-kdo3tu (group-scoped names) | 9/93 | none of wire/snapshot/epoch (only a compiler FINGERPRINT_EPOCH 4->6) | main.rs +19/-20, mesh_render.rs +1, reactions descriptors, sound_events, capture/driver.rs, netcode tests |
| determined-meitner-k1n5u0 (map CLI) | 27/121 | none | only crates/tool/src/main.rs |
| gifted-bohr-orc48a (portal cut retirement) | 7/43 | none | only level-compiler/src/main.rs |
None touches gltf_loader.rs, crates/net wire.rs, attachments.rs or combat.rs weapon descriptors. (The mesh_render.rs +1 lines were not opened.)

## 4. Unknowns (UNVERIFIED)
- `rest()` output on an unskinned model's synthetic skeleton.
- That a skinned view.gltf draws in-engine at the same frame as model.gltf (only JSON bounds/socket positions compared; skinning matrices not evaluated).
- Skinned model bounds envelope covering clips / IK.
- `hold` clip loop behaviour; arms orientation (-Z forward) visually.
- Whether record_draws applies any per-instance cull to the viewmodel beyond `forward_visible`.
- E20 branch build state (only its plan.md and sources read).
