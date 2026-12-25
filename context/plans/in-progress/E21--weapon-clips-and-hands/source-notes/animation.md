# A — Animation state, sampling, modifiers, model loader (verified against today's tree)

`C/` = crates/. `PFS/` = crates/postretro/src/scripting/frame_systems/ (the brief's "postretro frame_systems/..."; module alias `scripting_systems`, main.rs:159).
Tags: [D] supports a Decision/Acceptance; [R] Path/research only. Read-only; nothing built or run.

## 1. Verdict table

| Claim | Verdict | Evidence / current fact |
|---|---|---|
| MeshAnimation: one current + one previous, entered_at, rate, rebase pair, switches, no layers [D] | HOLDS | C/entities/src/components/animation/mod.rs:52-149 (also speed_scale, fade_source:114, interrupted_outgoing, locomotion_*, zero_phase_states:149) |
| AnimationState field list [R] | STALE (minor) | state.rs:41; now also `glow: Option<GlowDescriptor>` (:106). Action layer still needs only clip+crossfadeMs; struct literals in tests must carry it |
| DEFAULT_CROSSFADE_MS is omitted-fade default [D] | HOLDS | state.rs:9 (150 ms); parser default C/scripting-core/src/data_descriptors/js/entity.rs:468 |
| animate_entity needs no registry [R] | HOLDS | C/sim/src/scripting_systems/mesh_anim.rs:204 `(&MeshAnimation, anim_time:f64, phase:f32)->Option<AnimResult{sample,capture}>` |
| MeshSampleParams = primary ClipSample + one Option<MeshFade>; rigid() names no clip [R] | HOLDS | C/model/src/sample_params.rs:39,75,86,126 rest(),144 stateless(),158 rigid() |
| sample_instance: unresolved primary w/o stack+inputs → identity per joint; skinned viewmodel under rigid() draws bind pose [D] | HOLDS (read, not run) | C/renderer/src/render/mesh_pass/pose.rs:335 ff. NB `rest()` is a different branch: node rest pose via sample_rest_pose, and it IGNORES `fade` |
| PoseModifier = AimPitchBend, UpperLowerSplit, FootIk; applied in list order on locals [D] | HOLDS | C/model/src/pose_modifier.rs:72,152 |
| solve_two_bone private, positional, annulus clamp, Failed on degenerate, no pole; orient_foot_local ground normal [R] | HOLDS | pose_modifier.rs:472,591. Bend plane already comes from the sampled pose (ca×ba; straight chain has a stable fallback axis) — "keep hold's bend plane" = feed hold pose in |
| PoseInputs Copy; aim, heading, feet; no hand target [R] | HOLDS | C/foundation/src/pose.rs:39-51; test pose_inputs_stays_copy_with_feet_populated |
| poseMask names; legL tags chain, footL foot; split only when both body masks non-empty [D] | HOLDS | C/model/src/gltf_extras.rs:260 (unknown → warn :352); gltf_loader.rs:853 build_pose_modifier_stack. Today armL/armR/handL/handR on dev arms.gltf WARN as unknown |
| sample_modified_world_pose places attachments; SocketPoseResolver "serves socket poses from the same store" [R] | HOLDS (nuance) | PFS/attachments.rs:143 (private); SocketPoseResolver:26 only wraps Option<&HitZoneStore>; used via emit_for_holder:64 |
| Interrupted-fade start pose is renderer-captured; attachment sampler uses primary pose for that window [D] | HOLDS | attachments.rs:178-182; renderer pose.rs:51 apply_capture, frame_upload.rs:151-170 |
| posed_muzzle_world: tracked clip alone, no fade/modifiers [D] | HOLDS | C/sim/src/scripting_systems/muzzle_pose.rs:49,85 |
| Hit zones: animate_entity + unmodified pose [D] | HOLDS | C/sim/src/scripting_systems/hit_zones.rs:1557,1618. ADDITION: they already rebuild a one-level interrupted pose CPU-side from the CaptureInstruction (:1674, :1690; chained → None) |
| update_player_animation_locomotion every tick, switches when selected≠current [D] | HOLDS | C/sim/src/sim/pose_inputs.rs:17 (switch at :89) |
| Other production callers of switch_animation_state [D] | HOLDS | sim/src/impact_effects.rs:288; sim/src/scripting/reactions/animation.rs:52; netcode/src/client.rs:3020; netcode/src/client/remote_presentation.rs:712; ai/src/apply.rs:678. fn: animation/transitions.rs:78 (restart_animation_clip :236 is a second mutator) |
| NPC clip clock advances by dt × mesh.rate; rate set by update_brain_animation_playback_rates via stride_playback_target; wield_event Unavailable/Pending/Reached with timer fallback [D] | HOLDS | ai/src/clip_clock.rs:87; sim/src/sim/pose_inputs.rs:150; animation/playback.rs:138; ai/src/clip_clock/wield.rs:15,34; ai/src/weapon_controller/switching.rs:141-145 |
| Brief: wield "speed is the one the lower latched" [D] | PREMISE GAP | No speed is latched anywhere; see §2 |
| ClipEvent{name,time}; end accepted and dropped; malformed → warn, no events; unique identifier names [D] | HOLDS | C/model/src/clip_events.rs:11,30,57; test read_clip_events_loads_name_and_time_and_ignores_span_end:99 |
| event_time only used by NPC clip clock [R] | HOLDS | C/model/src/skeleton.rs:244; callers ai/src/clip_clock.rs, clip_clock/wield.rs only |
| SocketBinding SkinnedJoint/RigidRest; extras list; one mesh per glTF; MAX_JOINTS [D] | HOLDS | gltf_loader.rs:74,614; mesh.rs:14 (=256), check gltf_loader.rs:1269; skinned sockets must be joints :1471; duplicate socket: first wins :1572 |
| derive_root_motion removes net X,Z of root joint, keeps Y [D] | HOLDS | gltf_clips.rs:233,439 |
| Unskinned model: channels skipped, clip loads with no length [D] | HOLDS | gltf_clips.rs:258. Consequence: any event at time>0 then exceeds duration 0 → whole list "malformed" warn |
| Rigid viewmodel collect (rigid(), no inputs/capture, resample false, key Attachment{seed, usize::MAX}, hidden from mirror, no attachments/shadow) [D] | HOLDS | PFS/mesh_render.rs:490-535. New `glow: Option<PresentedGlow>` param |
| Palette key variants, none names model; SnapshotStore keyed by bare seed; client fallback viewmodel seed = pawn id [D] | HOLDS | C/render-cpu/src/mesh_instances/input.rs:20; pose.rs:37; C/postretro/src/viewmodel/asset.rs:75 |
| Planner admits each priority's world before viewmodel; holder_group atomic; MAX_PALETTE_ENTRIES [D] | HOLDS | render-cpu/src/mesh_instances/planner.rs:18 (4096),113; input.rs:44 |
| Culled bodies skip sampling, distant thin [D] | HOLDS (nuance) | mesh_render.rs:328-465: fully culled → `continue` before any sample; thinning 1/2/4 at 20/40 m (:36-73) only when not forced; forced by state change, fade, capture, skinned attachment, precise hit zones/pose stack — so most dev player bodies resample every frame |
| Mixamo library clips/events; exo_red, limitator, trooper, warrior name it; hand_l/hand_r + body tags; fingers [R] | HOLDS | JSON parsed: idle_aiming 2.1 s, firing_rifle 0.2667 s (kick@0), reloading 3.3 s (swap@1.0); no draw/holster |
| player.ts declares only locomotion states, shadowOnly; equipment-surface plays reloading as draw_rifle wield at "swap"; reference-rifle reload keys [R] | HOLDS | player.ts:92-127; equipment-surface.ts:98,112; reference-rifle.ts:36 (viewmodel STILL rifle/model.gltf — must move to view.gltf), :57-60 (reloadComplete = weapons/rifle_bolt_release) |
| Art: rifle/view.gltf [D] | HOLDS | 1 skinned mesh, 7 joints [root, receiver, grip_r, magazine, grip_l, muzzle, slide]; sockets grip_r/grip_l/muzzle on leaf joints; draw .3, fire .1, idle 3.0, reload 1.5 s; no putAway; reload events mag_out .3, release_l .5667→.9, mag_in 1.1; draw keyed on `receiver`, below root, starts out of view |
| Art: exo_red/arms.gltf [D] | HOLDS | 1 mesh (2 prims), 49 joints, no clipLibrary; armL/armR on upper+forearm, handL/R on hands; palm_l/palm_r leaf joints under hands; `hold` 1.0 s constant pose, no events (looping is policy; the file says nothing) |
| sounds weapons/rifle_mag_out, rifle_mag_in [D] | HOLDS | content/dev/sounds/weapons/*.ogg + CREDITS.txt; tools/build_dev_viewmodels.py exists |
| WIRE_VERSION 48, SNAPSHOT_VERSION 30, tuning epoch 20 (brief Wire format + research) [D text] | STALE | WIRE 51 (net/src/handshake.rs:85); SNAPSHOT 32 (net/src/wire.rs:425); TUNING_PAYLOAD_EPOCH 22 (combat-model/src/carried_loadout.rs:133). "advance by one / epoch unchanged" still works relatively |
| WireMeshAnimationState {current_state} only [D] | HOLDS | net/src/wire/components.rs:380; applied netcode/src/client.rs:3013 |
| P21 "mount and palms match the drawn pose on every frame" is feasible [D] | FEASIBLE | Poses are CPU palettes (frame_upload.rs:176-200 → write_buffer); skinning only is GPU. Snapshot = CPU Vec<LocalTrs>, captured pre-modifier, so reproducible exactly. Needs new work, see seams |

## 2. False or shaky Decision premises

1. Acceptance bit-equal row vs P21. "With no `clips` anywhere, … every drawn palette, mount transform, hit-zone pose and NPC muzzle origin is bit-equal to today's" (index.md:193). Today a base-layer smooth interrupt (player states use crossfadeMs 50 + default `smooth`, player.ts:113 ff.) draws snapshot→clip but mounts on the primary pose (attachments.rs:178-182). Any P21 fix that makes the attachment sampler see the snapshot changes mount transforms in that window with no `clips` anywhere. Either scope the fix to fades involving the action layer (mount still pops on base interrupts, and an action fade over an interrupted base still diverges → P21 fails), or except interrupted-fade frames from bit-equality. Needs a ruling; recommend the latter (it fixes an existing divergence).
2. P22 (research.md:220): "a second `wield` in the same state at speed s2 … The clip never restarts for a scale change … the hand changes on the drawn mark both times." For a non-looping state (dev `draw_rifle`, loop:false) the second switch gets switch_animation_state → AlreadyInState (no restart), and wield_event returns Unavailable once previous_time ≥ event (wield.rs:58-68), so the composed timer ends the second lower, not the mark. "Both times" holds only for a looping state, or if the mark is still ahead, or if the build adds a restart (which the row forbids). Contradictory as written.
3. "The speed is the one the lower latched" (NPC wield Decision). Only durations are latched: switching.rs:57-75 reads switch_speed(registry,id) at press, stores lower_ms (weapon timer) and raise_ms (registry latch_npc_equipment_raise); NpcEquipmentSwitch (entities/src/registry/npc_equipment/switching.rs:22) has no speed. A re-target recomposes the raise at the speed then current. Implementable, but needs a new latched speed; and since the rate "holds past the swap to the end of the activity" it must live outside the switch record (source cleared at swap; record removed by finish_npc_equipment_raise :159). Not false; unspecified storage.
4. No other false premise found in my area. Version/epoch numbers are stale text only.

## 3. Seam map

### Base animation state (keep untouched; sit beside)
- MeshAnimation animation/mod.rs:52; transitions.rs:78 `switch_animation_state(&mut EntityRegistry, EntityId, &str)->SwitchResult`. Existing collapse rule: a switch while the stamp is still pending drops the intermediate (no fade source) — mirror it in the layer.
- resolve.rs `resolve_pending_animation_stamps(registry, now)`: called at the render seam model_glow/stage.rs:43 (and observability/driver.rs:325,529). New layer stamps must resolve there, before light bridge and collector. Tests resolve_pass_skips_steady_state_entity, serde_rebase_recovery_preserves_current_and_previous_entry_phase, animation_block_serde_round_trips_with_renames.
- Action entries must force smooth: they read only clip+crossfadeMs, not the state's `interrupt`; view entries have no state.
- Selector: sim/src/sim/pose_inputs.rs:17. Body layer driver must gate on PlayerMovement (NPC declaring rifle_* states plays nothing).

### Sampling — must change together
- Body layer composition: C/model/src/anim/blend.rs (BlendSource{Clip,Snapshot,Rest} in anim/types.rs:58, blend_local:43, capture_blend:69, resolve_blend_into:83) and anim/mod.rs entry points :113,133,178,203 + world variants :272-380. No masked or >2-source blend exists. Layer must compose on locals BEFORE apply_pose_modifier_stack. Keep thread-local BLEND_LOCAL_SCRATCH (mod.rs:43) pattern; steady state allocates nothing.
- Params: sample_params.rs:75 MeshSampleParams is Copy/POD ("no heap"); add the action leg as fixed-size Option. CaptureInstruction:107 also Copy. Fade-to-nothing (action→base, or view fire→rest pose) needs a representation: today weight/from only blends toward `primary`, and the rest() branch ignores fade.
- Loop policy: anim/types.rs:15, resolve_time:78. Wrap maps time==duration → frame 0; fitted and fire clips need Clamp; idle Wrap (ignore the state's `loop`).
- Game side: mesh_anim.rs:204 animate_entity (+build_capture:315, fade_from_source:262, snapshot_tag:154 = entered_at.to_bits()). Keep hit zones on it unchanged; produce the action leg separately. Tests mesh_anim.rs:498-900.
- Renderer: pose.rs:335 sample_instance (and :273 sample_modified_rest_instance); frame_upload.rs:80-230 (capture applied only for PLANNED instances, before sampling).
- CPU mount: attachments.rs:143 sample_modified_world_pose; signature emit_for_holder(:64-137) takes NO capture. Callers: PFS/mesh_render.rs (collect_inner), PFS/ghost_render.rs:210 rebuild_group, capture/receivers.rs:156 builds a resolver too. SocketPoseResolver::new: mesh_render.rs:309, frame_loop/mod.rs:2494, receivers.rs:156. Test collect_emits_skinned_attachment_at_modified_world_socket_pose.

### P21 (interrupted fades, both samplers)
- Snapshot store: pose.rs:21-139, HashMap<u32 seed, one StoredSnapshot>; retain map (frame_upload.rs:123,167) is seed→tag too. A base fade and an action fade on one entity need (seed, layer) keys and layer-distinct tags (same-frame switches give identical entered_at bits).
- Attachment side options: (a) pass the CaptureInstruction and reconstruct as hit_zones.rs:1618-1700 (one level only); (b) chained interrupts need persistent state: move SnapshotStore (no wgpu types; tests mesh_pass/tests.rs are GPU-free) to model/render-cpu and let one CPU owner serve both, or have the game side own composed poses. P21 names chained cases ("fire restarts", "switch just after reload", "fade that interrupts a fade" for palms), so (a) alone is insufficient.
- Interrupted-action snapshot must be of the layer (or of composed masked joints) — decide; the base under it keeps moving.
- Current fade never planned (culled) → capture falls back to the clip pair (step, unseen).

### Collector / viewmodel / ghost
- mesh_render.rs:95 MeshRenderCollector; :581 state_fingerprint hashes base entered_at only → must include the layer or action switches never force a resample; :455-465 force; :597 resolve_sample(animation, handle, tables, anim_time, seed)->(MeshSampleParams, Option<CaptureInstruction>).
- ghost_render.rs (GhostRenderCollector:119, rebuild_group:210) is a SECOND body sampler (resolve_sample, capture, emit_for_holder, own fingerprint; shares snapshot store). The brief does not mention it.
- collect_viewmodel mesh_render.rs:490; call site frame_loop/mod.rs:2457-2475 (drawn_viewmodel viewmodel/asset.rs:25 already yields the weapon archetype; seed = pawn id fallback). Test collect_viewmodel_appends_only_a_world_space_viewmodel_instance:927.
- Skinned viewmodel: resample true; key omits the model, so a weapon change on the same seed can reuse a cached run of another joint count. Arms need own attachment_index; holder must match the weapon's for holder_group atomic admission.
- Planner: planner.rs:113 per priority world→viewmodel; "weapon and arms ahead of world" = viewmodel priority-0 pass first; viewmodel must remain a suffix (tests mesh_instances/tests.rs viewmodel block).
- Clock: meshes use app.anim_time (accumulated render clock, scale + dev-tools freeze; App::frame_anim_time, postretro/src/main.rs:6253). Tick-derived action time (tick timer + alpha) is a new path.
- Body events must not live in sampling: culled bodies are never sampled and collect runs only for survivors. MeshClipTables (mesh_anim.rs:23,62) holds names/durations only; events live on HitZoneStore clips (AnimationClip), ClipMetadata (model/src/lib.rs:34) has none.

### Model loader
- clip_events.rs: add `end: Option<f32>` at :11, parse :57; rewrite the ignores_span_end test:99.
- gltf_extras.rs:260 read_pose_masks + gltf_loader.rs:63 PoseMaskSet (Copy):658 — add arm/hand masks. upper_body is NOT retained in ModelHitZones (hit_zones.rs:57-96) or UploadedModel; it survives only inside the UpperLowerSplit entry (absent when lower_body is empty). Retain PoseMaskSet in both caches for the layer mask ("every joint if untagged").
- Hand IK: new PoseModifier variant (or separate pass) → exhaustive match pose_modifiers_preserve_translation_and_scale (model/src/mesh.rs:235-242) and keep rotations-only so conservative bounds (mesh.rs:119) hold. PoseInputs must stay Copy (+ 2 fixed hand targets, Default = none).
- CPU skeleton + sockets for viewmodel and arms: HitZoneStore is filled for every swept model (startup/lifecycle_model_sweep.rs:357 insert_built), and weapon_presentation_models are swept (lifecycle_world_models.rs:46) — so grips can be posed on CPU. Add arms.model to weapon_presentation_models (sim/src/scripting/builtins/data_archetype.rs:321; test :2906), lifecycle_world_archetypes.rs:43, level_load/model_prediction.rs:138.
- Muzzle: read_muzzle_offset_in_model (model/src/mount.rs:239) REJECTS a skinned `muzzle` (SkinnedMuzzleSocket, test :609-620; CLI tool/src/mount/mod.rs:148). view.gltf's muzzle is a skinned joint, so `solve-weapon-mount`'s muzzle read fails on the new viewmodel; muzzleOffset stays valid from model.gltf but the reference-rifle.ts:45 comment and the authoring flow need a word. Not in the brief.

### NPC wield scale
- Press: ai/src/weapon_controller/switching.rs:57-75; advance :114-146 (while a source is held the timer does NOT end the lower); request_graph_switch :179.
- Source/invalidations: ai/src/npc_equipment.rs:16,31-115 (graph reseat, activity depth, flinch, knockback thrown = launch.air_ticks>0, clock interruption → clear_npc_wield_source); ai/src/lib.rs:873 apply_switches before :877 apply_outcomes; ai/src/apply.rs:658-680 state switch.
- Rate: multiply AFTER the stride clamp (RATE_MIN .5/MAX 1.5, playback.rs:12,18; speeds span 0.1-10) in sim/src/sim/pose_inputs.rs:150 (host, every tick, so clip clock and swap follow) and netcode/src/client/remote_presentation.rs:537 — which returns early when the NPC has no cached walk-playback reference (:545-550; also apply_held_... :238): the scale must not depend on that. Key the scale to the named state so flinch/knockback states play at their own rate (P32). Netcode tests around client.rs:5079-5260 assert host/client rate equality.
- Wire: WireMeshAnimationState gains the float; client.rs:3013 apply_mesh_animation_state.

### Gates and traps
- Source-grep gate model_glow/model_glow_tests.rs (ordering grep, ~:536-560) requires exactly one each of `session.mesh_render.collect_viewmodel(` , `session.model_glow.first_person()`, `collect_with_mirror(` etc. in frame_loop/mod.rs, in order. A second collect_viewmodel call for arms breaks it (fold arms into one call or update the gate).
- Allocation probes: model_glow_tests.rs:615 a_settled_frame_allocates_nothing; viewmodel/motion/layer_tests.rs:655 layer_advance_allocates_nothing; sim/src/alloc_probe.rs.
- AnimationState/MeshAnimation literals in many tests (main.rs, netcode, sim, entities).
- Acceptance "rest pose" for an entry-less view = MeshSampleParams::rest(), not rigid().
- Unknown-poseMask warning fires today on arms.gltf until tags are added.

## 4. Unknowns (UNVERIFIED)
- Nothing run: bind-pose draw of a skinned viewmodel, glTF load of view.gltf/arms.gltf through load_model (JSON parsed only; research says palm sockets resolve).
- Whether arms.gltf's identity-vs-node-rest differs (rest() vs bind pose visual).
- How conservative bounds behave with the layered pose beyond mesh.rs:119-150 (per-joint union across clips, so presumed covered; not fully read).
- context/lib sections: read only the index head and grep hits (entity_model §Weapon speed/clips, §Action layer; rendering_pipeline §9 Pose sampling + viewmodels); resource_management §7 not read.
- ai alloc-probe usage, visual_deferral field list, licences: not checked.
