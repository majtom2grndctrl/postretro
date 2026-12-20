# E10 implementation review triage

Target: `cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30` on `codex/e10-npc-equipment-sets`.

Steps 1–3 only. 28 stat-first coherent slices; 315 changed paths; 27,157 additions + deletions. Every changed path assigned once in the companion scope.json; no deleted/renamed file paths in this comparison. Moved function bodies remain in both old and new path assignments, not erased from scope.

## Status and method

No depth/breadth review, code finding, approval verdict or reviewer dispatch has occurred. Stat/numstat determined partitions before source inspection. Bounded triage used changed hunk headings, function/test names and selected entrypoint bodies. This names review work; it does not certify execution or mechanically prove extractions. Reviewers must read their complete diffs and adjacent consumers.

Target size is approximately 1–1.5k changed lines; smaller slices retain coherent module or proof boundaries instead of mixing unrelated subsystems. No slice exceeds 1,500. Several underfilled slices are test-only proof boundaries or the remainder of a large module family. Path lists and exact sizes below are authoritative, including additions/deletions.

## Context and evidence

Read router, review-panel, code-review and project model guidance; development/testing conventions; brief Decisions and scripting/non-goal sections; relevant research/plan portions, headings and latest proof inventory. Large combined context reads were truncated, so this is not a claim to have read the entire research/brief/plan text. Review workers must finish the relevant sections for their named flow. Governing routed contracts: entity_model §2/4/7c; scripting §2/11/12 and hot reload; networking snapshot ordering/version gates; resource_management §7. These are reading requirements for review, not already-completed contract verification.

Root reports fmt and all 10 touched-target checks passed. No Cargo executed by this coordinator. Proof inventory still marks rendered owner proofs M01–M03 outstanding; CPU tests do not close those. Capacity A108 is measured/non-gating.

## Dispatch requirements

Every slice gets hygiene+drift using the full code-review skill and exact live-comment verification. Only S02 qualifies as mechanical (Luna medium breadth only). All other slices include executable behavior, runtime logic, public contracts or executable proof logic: Sol medium breadth plus the depth lenses proposed below (Sol xhigh default). No behavioral test slice is classified mechanical. SDK generated declarations/snapshots are mechanical subregions inside S16, but S16 also contains builders/compiler logic. Source extractions in S03/S07/S16/S17/S19/S21/S22/S24/S26 are not proven pure moves by this triage; breadth must compare old/new bodies and wiring and depth must follow their named flow.

Read current model availability before dispatch, follow model-guidance fallbacks, and check quota first. Parent owns remaining dispatch and review aggregation. Counts below propose one worker per named depth lens, never paired lenses in one worker. Where a slice names multiple related paths, choose at most three independently briefed correctness traces.

## S01 — Author docs and executable dev fixture (950 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: verifier (plus required breadth).

- Flow: Fixture start-script → equipment-surface TS/Luau reactions → keyed map NPCs and clip library swap event.
- Contract: Human authoring: equipment key, defineGear/defineEquipment, holstered mounts, equip/wield examples.
- Exits: S16 SDK; S17 lowering; S26 spawn; S06 clip timing.

Paths:

- `content/dev/maps/npc-equipment-test.README.md` — A, +28/−0
- `content/dev/maps/npc-equipment-test.map` — A, +157/−0
- `content/dev/models/clip_libraries/mixamo_rifle/library.gltf` — M, +9/−1
- `content/dev/models/limitator/model.gltf` — M, +4/−2
- `content/dev/scripts/equipment-surface.luau` — A, +154/−0
- `content/dev/scripts/equipment-surface.ts` — A, +148/−0
- `content/dev/start-script.ts` — M, +3/−0
- `docs/level_design.md` — M, +34/−0
- `docs/scripting-reference.md` — M, +281/−24
- `docs/weapon-mounts.md` — M, +74/−31

## S02 — Ephemeral plan and acceptance inventory (816 changed lines)

Classification: mechanical documentation only. Proposed depth: mechanical (plus required breadth).

- Flow: None: historical plan, capacity report, lifecycle notes, owner manual runbook and proof index only.
- Contract: No executable public surface; claims and linked evidence require drift checking.
- Exits: Proof links leave to every production/test slice; M01–M03 explicitly remain owner proof.

Paths:

- `context/plans/in-progress/E10--npc-equipment-sets/capacity.md` — A, +22/−0
- `context/plans/in-progress/E10--npc-equipment-sets/manual-runbook.md` — A, +56/−0
- `context/plans/in-progress/E10--npc-equipment-sets/plan.md` — A, +553/−0
- `context/plans/in-progress/E10--npc-equipment-sets/proof-map.md` — A, +168/−0
- `context/plans/in-progress/E10--npc-equipment-sets/task6-lifecycle-notes.md` — A, +17/−0

## S03 — AI equipment controller and lifecycle (1,477 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: tracer+adversarial (plus required breadth).

- Flow: brain_programs/equipment.rs::EquipmentSnapshot → brain_scope/equipment.rs guard refresh → projectile_attacks fireability and attack_turns/lifecycle.rs arbitration; weapon_controller/lifecycle.rs reconciles per-carried resources through descriptor/death changes.
- Contract: carries/wields facts, attack readiness, no-equipment fallback, held/down/death resource retention.
- Exits: S09 registry; S10 mode resolution; S04 switching; S07 graph; S28 queued mutations.

Paths:

- `crates/ai/src/ai_tests.rs` — M, +35/−0
- `crates/ai/src/apply.rs` — M, +9/−1
- `crates/ai/src/attack_turns/lifecycle.rs` — M, +37/−17
- `crates/ai/src/attack_turns/tests/tick/lifetime.rs` — M, +1/−0
- `crates/ai/src/attack_turns/tests/tick/mod.rs` — M, +1/−0
- `crates/ai/src/attack_turns/tests/tick/queued_rows.rs` — M, +13/−2
- `crates/ai/src/attack_turns/tests/tick/refresh.rs` — M, +1/−0
- `crates/ai/src/attack_turns/tests/tick/reload.rs` — M, +1/−0
- `crates/ai/src/brain_programs.rs` — M, +20/−4
- `crates/ai/src/brain_programs/equipment.rs` — A, +207/−0
- `crates/ai/src/brain_programs/equipment/tests.rs` — A, +233/−0
- `crates/ai/src/brain_programs/projectile_attacks.rs` — M, +29/−20
- `crates/ai/src/brain_scope.rs` — M, +7/−66
- `crates/ai/src/brain_scope/binding.rs` — A, +79/−0
- `crates/ai/src/brain_scope/equipment.rs` — A, +47/−0
- `crates/ai/src/clip_clock.rs` — M, +13/−1
- `crates/ai/src/clip_timed_tests.rs` — M, +10/−0
- `crates/ai/src/held_world_participation_tests.rs` — M, +4/−3
- `crates/ai/src/lib.rs` — M, +8/−2
- `crates/ai/src/npc_equipment.rs` — A, +108/−0
- `crates/ai/src/npc_muzzle_tests.rs` — M, +71/−21
- `crates/ai/src/stance_pose_tests.rs` — M, +1/−0
- `crates/ai/src/targeting.rs` — M, +1/−0
- `crates/ai/src/weapon_controller.rs` — M, +29/−135
- `crates/ai/src/weapon_controller/lifecycle.rs` — A, +240/−0

## S04 — AI equipment controller and lifecycle (197 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: tracer+adversarial (plus required breadth).

- Flow: weapon_controller/switching.rs::replay_operations → advance_switch → swap_hand/settle_switch/request_graph_switch → readiness and released turns.
- Contract: Lower/raise start tick, captured duration, request refusal/retarget and graph versus script source semantics.
- Exits: S09 registry phases/operations; S24 shared component switch policy; S06 clip event; S03 controller.

Paths:

- `crates/ai/src/weapon_controller/switching.rs` — A, +197/−0

## S05 — AI clip-clock queue and switch timing (1,417 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: tracer (plus required breadth).

- Flow: npc_equipment_runtime_tests tick_run and npc_equipment_reload_tests tick_reload_run → real AI controller switch/fire; queue_resource_tests full_tick → retained/dropped bursts and resource state.
- Contract: Executable proofs of timers, missing/repointed descriptors, captured recovery and reaction-tick versus apply-tick firing.
- Exits: S03/S04 implementation; S19/S21 reload; S28 request application.

Paths:

- `crates/ai/src/clip_clock/npc_equipment_reload_tests.rs` — A, +482/−0
- `crates/ai/src/clip_clock/npc_equipment_runtime_tests.rs` — A, +502/−0
- `crates/ai/src/clip_clock/queue_resource_tests.rs` — A, +433/−0

## S06 — AI clip-clock queue and switch timing (592 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: tracer+verifier (plus required breadth).

- Flow: clip_clock/wield.rs::wield_event → per-entry event window; warn_unclipped_wields → explicit-event diagnostics; queue_stage_timing_tests exercise pre/post-AI down, pickup and death.
- Contract: Default swap silence, explicit at warning once, entry/loop window and timer fallback.
- Exits: S04 settles returned WieldEvent; S24 death sweep/held changes; S01 glTF authored event.

Paths:

- `crates/ai/src/clip_clock/queue_stage_timing_tests.rs` — A, +211/−0
- `crates/ai/src/clip_clock/wield.rs` — A, +129/−0
- `crates/ai/src/clip_clock/wield_tests.rs` — A, +252/−0

## S07 — AI graph entry and availability (1,317 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: tracer+adversarial (plus required breadth).

- Flow: compute.rs::evaluate → compute/behavior_step.rs::evaluate → graph_eval/transitions.rs::first_enabled_target/selection → graph_eval/availability.rs whole initial descent and active-path eligibility.
- Contract: Unavailable attack/wield rows skipped before selection; active invalid path exits on decide; selectors do not evict enclosing activity.
- Exits: S03 bound facts and turns; S04 graph switch start; S20 load-time matching availability.

Paths:

- `crates/ai/src/compute.rs` — M, +42/−207
- `crates/ai/src/compute/behavior_step.rs` — A, +269/−0
- `crates/ai/src/graph_eval.rs` — M, +21/−347
- `crates/ai/src/graph_eval/availability.rs` — A, +56/−0
- `crates/ai/src/graph_eval/transitions.rs` — A, +375/−0

## S08 — AI graph entry and availability (415 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: tracer (plus required breadth).

- Flow: npc_availability_tests::tick_generation → direct/wildcard/queued/nested transition, selector, active mark/hold/release and burst cancellation proofs.
- Contract: Runtime unavailable rows, mode-specific projectile fireability, turn release and stable-tick allocation evidence.
- Exits: S07 implementation; S03 projectile resolver/turns; S10 shared mode contract.

Paths:

- `crates/ai/src/npc_availability_tests.rs` — A, +415/−0

## S09 — Canonical descriptors and carried storage (1,424 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: verifier+tracer+adversarial (plus required breadth).

- Flow: validate_equipment_entries/set_bodies → canonical descriptors; registry/npc_equipment.rs install/replace → requests.rs ordered queue and switching.rs phase/operation state; behavior_draws/equipment.rs weighted selection.
- Contract: Canonical set/gear/layer descriptors; per-instance carried/worn/hand identities, request lifetime and behavior-draw stream.
- Exits: S16/S17 authored producers; S26 spawn; S28 apply; S03/S04 AI consumers; S11 wire identities.

Paths:

- `crates/entities/src/attack_mode_numbers.rs` — M, +1/−0
- `crates/entities/src/components/brain.rs` — M, +1/−0
- `crates/entities/src/data_descriptors/mod.rs` — M, +2/−0
- `crates/entities/src/data_descriptors/types/entity.rs` — M, +40/−2
- `crates/entities/src/data_descriptors/types/equipment.rs` — A, +293/−0
- `crates/entities/src/data_descriptors/types/mounts.rs` — M, +67/−58
- `crates/entities/src/data_registry.rs` — M, +1/−0
- `crates/entities/src/lib.rs` — M, +3/−1
- `crates/entities/src/life_state_table.rs` — M, +1/−0
- `crates/entities/src/registry.rs` — M, +12/−0
- `crates/entities/src/registry/npc_equipment.rs` — A, +347/−0
- `crates/entities/src/registry/npc_equipment/requests.rs` — A, +75/−0
- `crates/entities/src/registry/npc_equipment/switching.rs` — A, +321/−0
- `crates/entities/src/registry/npc_lifecycle.rs` — M, +12/−0
- `crates/foundation/src/behavior_draws.rs` — M, +20/−2
- `crates/foundation/src/behavior_draws/equipment.rs` — A, +109/−0
- `crates/foundation/src/brain.rs` — M, +51/−5

## S10 — Canonical descriptors and carried storage (388 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: verifier (plus required breadth).

- Flow: behavior/clip_timed_actions.rs::validate_action → ActionVerb::Wield admissibility; combat/projectile_attack.rs::ResolvedProjectileMode → shared resolved firing mode.
- Contract: Serialized action schema/at field/row restrictions; per-mode projectile fireability and behavior input vocabulary.
- Exits: S16 types/builders; S17 lowering; S20 validation; S03/S07 runtime.

Paths:

- `crates/foundation/src/data_descriptors/types/behavior.rs` — M, +79/−25
- `crates/foundation/src/data_descriptors/types/behavior/attack_turn_marks.rs` — M, +3/−1
- `crates/foundation/src/data_descriptors/types/behavior/clip_timed_actions.rs` — M, +109/−4
- `crates/foundation/src/data_descriptors/types/behavior/recursive.rs` — M, +11/−26
- `crates/foundation/src/data_descriptors/types/behavior_lints.rs` — M, +1/−0
- `crates/foundation/src/data_descriptors/types/combat.rs` — M, +2/−0
- `crates/foundation/src/data_descriptors/types/combat/projectile_attack.rs` — A, +122/−0
- `crates/foundation/src/lib.rs` — M, +3/−2

## S11 — Wire schema and ingest (1,029 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: verifier+tracer+adversarial (plus required breadth).

- Flow: net/replication/ingest.rs::ingest_tick → equality dirty baseline → encode/records; wire/npc_equipment.rs::validate_npc_equipment → validated identities, including tombstones.
- Contract: WireNpcEquipment ordering, duplicates, empty versus absent, hand membership; version gates, payload and raw/typed record roundtrip.
- Exits: S12 capture producer and client apply consumer; S13/S14 loss/late-join proofs.

Paths:

- `crates/net/src/handshake.rs` — M, +2/−1
- `crates/net/src/harness.rs` — M, +2/−0
- `crates/net/src/replication.rs` — M, +11/−105
- `crates/net/src/replication/assist_facts_tests.rs` — M, +1/−0
- `crates/net/src/replication/encode.rs` — M, +4/−0
- `crates/net/src/replication/ingest.rs` — A, +115/−0
- `crates/net/src/replication/npc_equipment_tests.rs` — A, +60/−0
- `crates/net/src/wire.rs` — M, +25/−254
- `crates/net/src/wire/assist_tests.rs` — M, +2/−0
- `crates/net/src/wire/npc_equipment.rs` — A, +185/−0
- `crates/net/src/wire/records.rs` — A, +262/−0

## S12 — Snapshot capture and client attachment lifecycle (1,168 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: tracer+adversarial (plus required breadth).

- Flow: replication/capture.rs::capture_npc_equipment → EntitySnapshot; snapshot_apply/client prevalidation → client/attachments.rs cached identities → remote_materialize/weapon_mounts retry and rig-local composition.
- Contract: Whole-snapshot class rejection before mutation; authoritative current identities, stale local descriptors, relevance reentry and missing-resource retry.
- Exits: S11 codec/dirty tracking; S27 composition; S15 app binding/drain; S13/S14 end-to-end proofs.

Paths:

- `crates/netcode/src/attack_mode_convergence_harness_test.rs` — M, +1/−0
- `crates/netcode/src/client.rs` — M, +47/−110
- `crates/netcode/src/client/assist_facts_tests.rs` — M, +3/−0
- `crates/netcode/src/client/assist_retention_tests.rs` — M, +1/−0
- `crates/netcode/src/client/attachments.rs` — A, +291/−0
- `crates/netcode/src/client/deferred_mover_sample_tests.rs` — M, +2/−0
- `crates/netcode/src/client/emergence_tests.rs` — M, +2/−0
- `crates/netcode/src/client/ghost_link_tests.rs` — M, +2/−0
- `crates/netcode/src/client/late_baseline_tests.rs` — M, +1/−0
- `crates/netcode/src/client/presentation_tests.rs` — M, +2/−0
- `crates/netcode/src/client/teleporter_tests.rs` — M, +1/−0
- `crates/netcode/src/client_tuning_install_tests.rs` — M, +2/−0
- `crates/netcode/src/e18_timed_reaction_replication_harness_test.rs` — M, +1/−0
- `crates/netcode/src/enemy_replication_harness_test.rs` — M, +7/−0
- `crates/netcode/src/enemy_walk_rate_loopback_tests.rs` — M, +3/−0
- `crates/netcode/src/ingest_hit_harness_test.rs` — M, +2/−0
- `crates/netcode/src/lib.rs` — M, +15/−0
- `crates/netcode/src/lifecycle.rs` — M, +2/−0
- `crates/netcode/src/loadout_wire_tests.rs` — M, +2/−0
- `crates/netcode/src/predict_reconcile_harness.rs` — M, +1/−0
- `crates/netcode/src/predict_reconcile_harness_teleport_join.rs` — M, +1/−0
- `crates/netcode/src/predict_reconcile_harness_test_fixtures.rs` — M, +1/−0
- `crates/netcode/src/predict_reconcile_relay_test_fixtures.rs` — M, +1/−0
- `crates/netcode/src/presentation/overlay_tests.rs` — M, +2/−0
- `crates/netcode/src/projectile_presentation.rs` — M, +1/−0
- `crates/netcode/src/remote_materialize.rs` — M, +24/−0
- `crates/netcode/src/replication.rs` — M, +10/−251
- `crates/netcode/src/replication/capture.rs` — A, +296/−0
- `crates/netcode/src/replication/status_presence_tests.rs` — M, +2/−0
- `crates/netcode/src/snapshot_apply.rs` — M, +39/−9
- `crates/netcode/src/timed_slot_receive_crossing_test.rs` — M, +1/−0
- `crates/netcode/src/timed_slot_receive_test.rs` — M, +3/−0
- `crates/netcode/src/trigger_state_channel_harness_test.rs` — M, +1/−0
- `crates/netcode/src/weapon_mounts.rs` — M, +4/−0
- `crates/netcode/src/weapon_mounts_path_tests.rs` — M, +1/−0
- `crates/netcode/src/weapon_mounts_tests.rs` — M, +21/−2

## S13 — Co-op equipment integration proofs (1,404 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: tracer+adversarial (plus required breadth).

- Flow: npc_equipment_lifecycle_tests::FullSession → full tick/capture/receive: dormant hand swap, cadence/loss, pickup/drop and death; reload_combat_tests → staged deletion/deferral then actual firing; capacity_tests → paired 256-NPC measurement.
- Contract: End-to-end hand/gear identities and readiness; retained live carried state; non-gating measurement methodology.
- Exits: S03/S04/S06 AI; S12 replication; S19/S21 staged commit; S24 death/held lifecycle.

Paths:

- `crates/netcode/src/npc_equipment_capacity_tests.rs` — A, +215/−0
- `crates/netcode/src/npc_equipment_lifecycle_tests.rs` — A, +628/−0
- `crates/netcode/src/npc_equipment_reload_combat_tests.rs` — A, +561/−0

## S14 — Co-op equipment integration proofs (859 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: tracer (plus required breadth).

- Flow: npc_equipment_reload_tests::ReloadSession → staged descriptor presence/add/remove and queued set refresh → capture/client; npc_equipment_tests::Session → different rig-local models, empty/absent, loss and late join.
- Contract: Identity preservation through reload and relevance; client diagnostics and authoritative list presence.
- Exits: S19/S21 reload; S11 wire; S12 cache/materialize; S27 composition.

Paths:

- `crates/netcode/src/npc_equipment_reload_tests.rs` — A, +529/−0
- `crates/netcode/src/npc_equipment_tests.rs` — A, +330/−0

## S15 — Application integration and adjacent fixture migration (59 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: tracer (plus required breadth).

- Flow: postretro/frame_loop/mod.rs::redraw and startup/staged_manifest_lifecycle.rs → drain_equipment_changes and mount rebinding; agent_diagnostics/mod_digest call-site data changes.
- Contract: App stage ordering and post-reload/frame binding; remaining one-line fixture migrations are adjacent compile-surface coverage.
- Exits: S27 mount drain; S12 remote updates; S19/S21 reload; renderer consumes bound meshes outside changed scope.

Paths:

- `crates/physics/src/kinematic_mover/blocking_tests.rs` — M, +1/−0
- `crates/postretro/src/agent_diagnostics.rs` — M, +3/−1
- `crates/postretro/src/app/bindings_tests.rs` — M, +1/−0
- `crates/postretro/src/client_assist/markers_tests.rs` — M, +1/−0
- `crates/postretro/src/client_weapon/tests.rs` — M, +1/−0
- `crates/postretro/src/frame_loop/mod.rs` — M, +6/−0
- `crates/postretro/src/frame_loop/named_drains_tests.rs` — M, +1/−0
- `crates/postretro/src/ghost_links/interaction_tests.rs` — M, +1/−0
- `crates/postretro/src/ghost_links/opt_ins_test_fixtures.rs` — M, +1/−0
- `crates/postretro/src/ghost_links/replication_test_fixtures.rs` — M, +1/−0
- `crates/postretro/src/host_activations/conditioned_tests/life_states.rs` — M, +1/−0
- `crates/postretro/src/host_activations/conditioned_tests/life_states/late_baseline_tests.rs` — M, +1/−0
- `crates/postretro/src/host_activations/conditioned_tests/receive_alternate.rs` — M, +1/−0
- `crates/postretro/src/host_activations/conditioned_tests/switch_order.rs` — M, +1/−0
- `crates/postretro/src/host_activations/conditioned_tests/switch_timing_fixture.rs` — M, +1/−0
- `crates/postretro/src/host_activations/presentation_conditioned_fixture.rs` — M, +1/−0
- `crates/postretro/src/host_activations/presentation_conditioned_tests.rs` — M, +1/−0
- `crates/postretro/src/level_load/model_tests.rs` — M, +1/−0
- `crates/postretro/src/level_load/weapon_mount_content_tests.rs` — M, +2/−0
- `crates/postretro/src/main.rs` — M, +5/−0
- `crates/postretro/src/mod_digest.rs` — M, +2/−0
- `crates/postretro/src/observability/mod.rs` — M, +1/−0
- `crates/postretro/src/respawn_placements/tests.rs` — M, +1/−0
- `crates/postretro/src/scripting/frame_systems/mesh_render.rs` — M, +1/−0
- `crates/postretro/src/scripting/frame_systems/presentation_capture_tests.rs` — M, +1/−0
- `crates/postretro/src/sound_events/descriptors.rs` — M, +1/−0
- `crates/postretro/src/spawn_pose/tests.rs` — M, +1/−0
- `crates/postretro/src/startup/assist_rebind_tests.rs` — M, +1/−0
- `crates/postretro/src/startup/closet_reveal_surface_tests.rs` — M, +1/−1
- `crates/postretro/src/startup/lifecycle_install_tests.rs` — M, +1/−1
- `crates/postretro/src/startup/lifecycle_spawners.rs` — M, +1/−1
- `crates/postretro/src/startup/lifecycle_test_fixtures.rs` — M, +1/−0
- `crates/postretro/src/startup/staged_manifest_lifecycle.rs` — M, +9/−1

## S16 — SDK identities and generated surfaces (1,483 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: verifier+tracer (plus required breadth).

- Flow: script-compiler/binding_name_sugar.rs::apply_binding_name_sugar → SDK equipment TS/Luau identity builders → entity_references twin lowering and group/brain builders; typedef templates → generated declarations/snapshots.
- Contract: Binding-name forms, handle kind rejection, defineEquipment/defineGear, carries/wields/equip/wield signatures, FGD equipment string.
- Exits: S17 native VM readers; S09 canonical data; S24 group reaction registry; S01 docs/fixture.

Paths:

- `crates/script-compiler/src/binding_name_sugar.rs` — A, +65/−0
- `crates/script-compiler/src/lib.rs` — M, +35/−62
- `crates/scripting-core/src/luau_prelude.rs` — M, +18/−0
- `crates/scripting-core/src/luau_require.rs` — M, +4/−0
- `crates/scripting-core/src/luau_virtual_modules.rs` — M, +75/−7
- `crates/scripting-core/src/typedef/common.rs` — M, +6/−0
- `crates/scripting-core/src/typedef/templates/sdk_lib.d.ts` — M, +27/−0
- `crates/scripting-core/src/typedef/templates/sdk_lib.luau` — M, +17/−0
- `crates/scripting-core/src/typedef/templates/virtual_module.luau` — M, +4/−0
- `crates/sim/src/scripting/typedef/tests/fixtures/expected.d.luau` — M, +28/−17
- `crates/sim/src/scripting/typedef/tests/fixtures/expected.d.ts` — M, +34/−17
- `crates/sim/src/scripting/typedef/tests/surface.rs` — M, +1/−5
- `sdk/TrenchBroom/postretro.fgd` — M, +2/−0
- `sdk/lib/brain.luau` — M, +22/−0
- `sdk/lib/brain.ts` — M, +10/−0
- `sdk/lib/data_script.luau` — M, +8/−153
- `sdk/lib/data_script.ts` — M, +3/−128
- `sdk/lib/data_script/commands.luau` — M, +3/−0
- `sdk/lib/data_script/commands.ts` — M, +5/−0
- `sdk/lib/data_script/entity_references.luau` — A, +195/−0
- `sdk/lib/data_script/entity_references.ts` — A, +192/−0
- `sdk/lib/data_script/equipment.luau` — A, +111/−0
- `sdk/lib/data_script/equipment.ts` — A, +71/−0
- `sdk/lib/index.ts` — M, +3/−1
- `sdk/type-tests/e10-equipment.ts` — A, +54/−0
- `sdk/type-tests/e10-typed-attacks.ts` — M, +2/−2
- `sdk/types/postretro.d.luau` — M, +28/−17
- `sdk/types/postretro.d.ts` — M, +34/−17

## S17 — QuickJS Luau descriptor lowering (1,421 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: verifier+adversarial (plus required breadth).

- Flow: data_descriptors/js/equipment.rs::equipment_from_js and lua/equipment.rs::equipment_from_lua → equipment_lowering.rs::equipment_entries_from_json → entity descriptor; behavior lowering preserves authored exits and wield action.
- Contract: Twin closed keys, handle identity/kind, undefined/default behavior, order, weight/layer capacity and mesh mount shapes.
- Exits: S16 SDK outputs; S09/S10 canonical validation; S20/S23 load checks.

Paths:

- `crates/scripting-core/src/data_descriptors/attack_mode_lowering.rs` — M, +1/−1
- `crates/scripting-core/src/data_descriptors/behavior_lowering/expand.rs` — M, +18/−1
- `crates/scripting-core/src/data_descriptors/behavior_lowering/fixtures/stance_overhead_slam.lowered.json` — M, +1/−0
- `crates/scripting-core/src/data_descriptors/behavior_lowering/lowering_only.rs` — M, +1/−0
- `crates/scripting-core/src/data_descriptors/behavior_lowering/mod.rs` — M, +19/−0
- `crates/scripting-core/src/data_descriptors/behavior_lowering/stance_tests.rs` — M, +15/−0
- `crates/scripting-core/src/data_descriptors/behavior_lowering/tests.rs` — M, +1/−0
- `crates/scripting-core/src/data_descriptors/equipment_lowering.rs` — A, +208/−0
- `crates/scripting-core/src/data_descriptors/js/entity.rs` — M, +16/−0
- `crates/scripting-core/src/data_descriptors/js/equipment.rs` — A, +119/−0
- `crates/scripting-core/src/data_descriptors/js/mesh_mounts.rs` — M, +15/−5
- `crates/scripting-core/src/data_descriptors/lua/behavior.rs` — A, +228/−0
- `crates/scripting-core/src/data_descriptors/lua/entity.rs` — M, +20/−214
- `crates/scripting-core/src/data_descriptors/lua/equipment.rs` — A, +97/−0
- `crates/scripting-core/src/data_descriptors/lua/mesh_mounts.rs` — M, +13/−5
- `crates/scripting-core/src/data_descriptors/mod.rs` — M, +5/−0
- `crates/scripting-core/src/data_descriptors/tests/equipment.rs` — A, +418/−0

## S18 — QuickJS Luau descriptor lowering (584 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: verifier (plus required breadth).

- Flow: data_descriptors/tests/equipment_sdk.rs actual twin SDK execution → canonical descriptor/group/guard IR; tests/mounts.rs twin mount shape and preload enumeration; primitive_dispatch registration changes.
- Contract: Executable twin parity and bad string/kind cases; holstered-only versus built-in muzzle combinations; dispatch surface.
- Exits: S16 builders; S17 readers; S23 checks; S27 preload/mount consumers; S24 reactions.

Paths:

- `crates/scripting-core/src/data_descriptors/tests/equipment_sdk.rs` — A, +312/−0
- `crates/scripting-core/src/data_descriptors/tests/mod.rs` — M, +2/−0
- `crates/scripting-core/src/data_descriptors/tests/mounts.rs` — M, +208/−46
- `crates/scripting-core/src/group_resolution.rs` — M, +1/−0
- `crates/scripting-core/src/ir/attack_mode_inputs_tests.rs` — M, +1/−0
- `crates/scripting-core/src/ir/layer_validation.rs` — M, +1/−0
- `crates/scripting-core/src/ir/pair_scope_tests.rs` — M, +1/−0
- `crates/scripting-core/src/life_state_remap/tests.rs` — M, +1/−0
- `crates/scripting-core/src/reaction_dispatch/mod.rs` — M, +2/−0
- `crates/scripting-core/src/reaction_dispatch/primitive_dispatch.rs` — M, +5/−1
- `crates/scripting-core/src/reaction_dispatch/tests.rs` — M, +2/−0
- `crates/scripting-core/src/staged_manifest/weapon_mount_manifest_tests.rs` — M, +1/−0

## S19 — Reload component refresh builders (1,389 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: tracer+adversarial (plus required breadth).

- Flow: refresh_plan.rs::plan_descriptor_refresh/apply_descriptor_refresh_plan → equipment.rs::plan_equipment/apply_equipment → combat/movement/presentation refresh builders.
- Contract: Reload never re-equips surviving declarations; equipment presence add/remove; original spawn provenance, effective layer capacities and retained health/resources.
- Exits: S21 staged commit; S09 registry; S26 spawn rules; S24 parameter evaluation/spawner caches; S14 reload proofs.

Paths:

- `crates/scripting-core/src/refresh_plan.rs` — M, +251/−444
- `crates/scripting-core/src/refresh_plan/combat.rs` — A, +109/−0
- `crates/scripting-core/src/refresh_plan/equipment.rs` — A, +227/−0
- `crates/scripting-core/src/refresh_plan/movement.rs` — A, +149/−0
- `crates/scripting-core/src/refresh_plan/presentation.rs` — A, +209/−0

## S20 — Load graph availability validation (1,102 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: verifier+tracer (plus required breadth).

- Flow: runtime/attack_availability.rs::check_attack_availability → references checks → each equipment hand envelope initial descent and rest-exit validation; integration_tests actual initial/staged mod build.
- Contract: Load and reload rejection atomicity, archetype/set/activity errors, per-mode fireability and authored row reachability.
- Exits: S23 equipment/mount checks; S10 resolver; S07 runtime gate; S21 effective deferred descriptors.

Paths:

- `crates/scripting-core/src/runtime/attack_availability.rs` — A, +355/−0
- `crates/scripting-core/src/runtime/attack_availability/integration_tests.rs` — A, +667/−0
- `crates/scripting-core/src/runtime/attack_availability/references.rs` — A, +80/−0

## S21 — Staged reload and commit lifecycle (1,339 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: tracer+adversarial (plus required breadth).

- Flow: runtime/staged_commit.rs ScriptRuntime staged commit → preflight/effective descriptors → entity_checks → refresh apply and manifest/store installation; core.rs removed bodies route into new modules.
- Contract: Atomic staged rejection, live store/brain/seed stability and descriptor validation before live mutations.
- Exits: S22 visual deferral; S19 refresh plan; S20 availability; S15 app reload follow-up.

Paths:

- `crates/scripting-core/src/runtime/core.rs` — M, +11/−629
- `crates/scripting-core/src/runtime/entity_checks.rs` — A, +175/−0
- `crates/scripting-core/src/runtime/mod.rs` — M, +6/−0
- `crates/scripting-core/src/runtime/mod_init.rs` — M, +6/−0
- `crates/scripting-core/src/runtime/mod_init_exec.rs` — M, +4/−0
- `crates/scripting-core/src/runtime/staged_commit.rs` — A, +499/−0
- `crates/scripting-core/src/runtime/staged_preflight.rs` — M, +9/−0

## S22 — Staged reload and commit lifecycle (317 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: tracer (plus required breadth).

- Flow: runtime/visual_deferral.rs::defer_visual_asset_descriptor_refreshes → retained mesh/projectile presentation descriptors; runtime/types.rs removed checks route to entity_checks.rs.
- Contract: Presentation retention versus ordinary weapon tuning; deleted descriptor and retained asset policy.
- Exits: S21 staged order; S20 effective graph checks; S19 live refresh; S03 controller reconciliation.

Paths:

- `crates/scripting-core/src/runtime/types.rs` — M, +4/−170
- `crates/scripting-core/src/runtime/visual_deferral.rs` — A, +141/−0
- `crates/scripting-core/src/runtime/weapon_mount_reload_tests.rs` — M, +2/−0

## S23 — Load equipment validation (884 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: verifier+adversarial (plus required breadth).

- Flow: runtime/equipment_checks.rs::check_equipment_declarations → mounts.rs::check → per-set weapons/gear/layers and socket conflicts; equipment_surface_tests actual file-backed full-mod load.
- Contract: Unknown references omit/warn, layer declaration and capacity limits, gear/weapon name collision, built-in and holstered shapes, overlap/unused warning identity and dedup.
- Exits: S09 data validation; S20 graph checks; S17 VM shapes; S27 mount consumer; S01 fixture.

Paths:

- `crates/scripting-core/src/runtime/equipment_checks.rs` — A, +134/−0
- `crates/scripting-core/src/runtime/equipment_checks/mounts.rs` — A, +117/−0
- `crates/scripting-core/src/runtime/equipment_checks/tests.rs` — A, +554/−0
- `crates/scripting-core/src/runtime/equipment_surface_tests.rs` — A, +79/−0

## S24 — Queued group commands and simulation integration (1,472 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: tracer+verifier+adversarial (plus required breadth).

- Flow: scripting/reactions/npc_equipment.rs::parse_request/queue_request → subject capture; sim tick → equipment apply before impacts; health.rs::sweep_deaths → settled-death cancellation; weapon_stage/switching.rs shared request/timer policy and spawner refresh.
- Contract: Host-only group commands, subject generation, script priority, down/held versus corpse semantics; shared pawn/NPC lower/raise parity; spawner key/provenance retention.
- Exits: S25 trigger binding; S09 queue; S28 apply; S04 AI policy consumer; S26 spawn; S19 descriptor refresh.

Paths:

- `crates/sim/src/life_state_commands/tests.rs` — M, +1/−0
- `crates/sim/src/npc_lifecycle/tests.rs` — M, +6/−2
- `crates/sim/src/player_events/attack_mode_slot_tests.rs` — M, +1/−0
- `crates/sim/src/respawn_commands/tests.rs` — M, +1/−0
- `crates/sim/src/scripting/entity_world_primitives.rs` — M, +1/−0
- `crates/sim/src/scripting/player_event_sdk_tests.rs` — M, +1/−0
- `crates/sim/src/scripting/primitives/action_types.rs` — A, +12/−0
- `crates/sim/src/scripting/primitives/entity_types.rs` — A, +38/−0
- `crates/sim/src/scripting/primitives/mesh_types.rs` — A, +60/−0
- `crates/sim/src/scripting/primitives/mod.rs` — M, +9/−81
- `crates/sim/src/scripting/reactions/mod.rs` — M, +1/−0
- `crates/sim/src/scripting/reactions/npc_equipment.rs` — A, +63/−0
- `crates/sim/src/scripting/reactions/npc_state.rs` — M, +1/−0
- `crates/sim/src/scripting/reactions/registry.rs` — M, +1/−0
- `crates/sim/src/scripting_systems/group_command_tests.rs` — M, +101/−0
- `crates/sim/src/scripting_systems/health.rs` — M, +127/−0
- `crates/sim/src/scripting_systems/spawner_member_tests.rs` — M, +1/−0
- `crates/sim/src/scripting_systems/weapon_mounts.rs` — M, +42/−7
- `crates/sim/src/scripting_systems/weapon_mounts_tests.rs` — M, +1/−0
- `crates/sim/src/sim/activity_speed_tests.rs` — M, +1/−0
- `crates/sim/src/sim/assist_pairs_tests.rs` — M, +1/−0
- `crates/sim/src/sim/assist_pass_tests.rs` — M, +1/−0
- `crates/sim/src/sim/attack_mode_lifetime_tests.rs` — M, +1/−0
- `crates/sim/src/sim/damage_in_activity_tests.rs` — M, +1/−0
- `crates/sim/src/sim/damage_type_tests.rs` — M, +1/−0
- `crates/sim/src/sim/defense_parameter_tests.rs` — M, +1/−0
- `crates/sim/src/sim/defense_parameters.rs` — M, +17/−7
- `crates/sim/src/sim/determinism_tests.rs` — M, +6/−0
- `crates/sim/src/sim/determinism_tests/npc_muzzle_frame_split.rs` — M, +4/−0
- `crates/sim/src/sim/life_state_restore_tests.rs` — M, +1/−0
- `crates/sim/src/sim/member_tick_test_fixtures.rs` — M, +1/−0
- `crates/sim/src/sim/mod.rs` — M, +13/−7
- `crates/sim/src/sim/player_life_tests.rs` — M, +1/−0
- `crates/sim/src/sim/respawn_tests.rs` — M, +1/−0
- `crates/sim/src/sim/teleport_tick_tests.rs` — M, +1/−0
- `crates/sim/src/sim/tick.rs` — M, +1/−0
- `crates/sim/src/sim/touch.rs` — M, +11/−2
- `crates/sim/src/sim/weapon_stage.rs` — M, +10/−2
- `crates/sim/src/sim/weapon_stage/commands.rs` — M, +1/−1
- `crates/sim/src/sim/weapon_stage/commands/local.rs` — M, +18/−16
- `crates/sim/src/sim/weapon_stage/switching.rs` — A, +75/−0
- `crates/sim/src/sim/weapon_stage/switching_tests.rs` — A, +179/−0
- `crates/sim/src/spawner.rs` — M, +64/−31
- `crates/sim/src/spawner/refresh_tests.rs` — A, +365/−0
- `crates/sim/src/traps/tests.rs` — M, +1/−0
- `crates/sim/src/traps/trap_test_fixtures.rs` — M, +1/−0
- `crates/sim/src/trigger_bindings/command_binding.rs` — M, +3/−17
- `crates/sim/src/trigger_bindings/group_tick_tests.rs` — M, +3/−0
- `crates/sim/src/trigger_bindings/mod.rs` — M, +1/−0
- `crates/sim/src/trigger_bindings/npc_commands.rs` — A, +44/−0
- `crates/sim/src/trigger_bindings/partition.rs` — M, +2/−0

## S25 — Queued group commands and simulation integration (183 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: verifier+tracer (plus required breadth).

- Flow: trigger_bindings/npc_commands.rs bind → trigger_commands/npc_commands.rs execution → queue_request; binding tests pin bad args and fire-time subject capture.
- Contract: Trigger-bound equip/wield argument validation, host execution/subject capture and next-tick queue semantics.
- Exits: S24 reaction parser/queue; S09 request storage; S28 apply.

Paths:

- `crates/sim/src/trigger_bindings/tests.rs` — M, +95/−0
- `crates/sim/src/trigger_commands.rs` — M, +21/−26
- `crates/sim/src/trigger_commands/npc_commands.rs` — A, +37/−0
- `crates/sim/src/trigger_direct_commands/tests.rs` — M, +1/−0
- `crates/sim/src/trigger_system/tests.rs` — M, +2/−0
- `crates/sim/tests/e10_enemy_death_horde.rs` — M, +1/−0

## S26 — Spawn materialization and NPC mounts (1,397 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: tracer+verifier (plus required breadth).

- Flow: data_archetype.rs::spawn_descriptor_instance → materialize.rs::attach_descriptor_components → npc_equipment.rs::equip_at_spawn → defense layer initialization and descriptor mesh construction.
- Contract: Placed/spawned equipment key, zero-weight explicit selection, unknown-name fallback, default hand/built-ins, deterministic draw/provenance and first-hit layer capacities.
- Exits: S09 descriptor/weighted draw/storage; S27 mount compose; S24 spawner; S19 reload addition rules.

Paths:

- `crates/sim/src/scripting/builtins/data_archetype.rs` — M, +47/−349
- `crates/sim/src/scripting/builtins/data_archetype/materialize.rs` — A, +415/−0
- `crates/sim/src/scripting/builtins/data_archetype_test_fixtures.rs` — M, +22/−0
- `crates/sim/src/scripting/builtins/host_replicated.rs` — M, +2/−0
- `crates/sim/src/scripting/builtins/mod.rs` — M, +1/−0
- `crates/sim/src/scripting/builtins/net_descriptor.rs` — M, +9/−0
- `crates/sim/src/scripting/builtins/npc_equipment.rs` — A, +157/−0
- `crates/sim/src/scripting/builtins/npc_equipment/tests.rs` — A, +395/−0

## S27 — Spawn materialization and NPC mounts (616 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: tracer+verifier (plus required breadth).

- Flow: npc_mounts.rs::compose_carried_attachments → recompose_attachments_from_items/apply_attachments; drain_equipment_changes → resolver rebind; preload and muzzle paths remain table-based.
- Contract: Base→holstered→hand→gear socket precedence, no uncarried props, built-in/missing-muzzle behavior, missing socket/model diagnostics, player active-only behavior.
- Exits: S09 carried state; S26 spawn mesh; S12 client local composition; S15 drain/rebind; renderer asset resolver outside slice.

Paths:

- `crates/sim/src/scripting/builtins/npc_mounts.rs` — M, +258/−14
- `crates/sim/src/scripting/builtins/npc_mounts_tests.rs` — M, +320/−10
- `crates/sim/src/scripting/builtins/real_dummy_hit_tests.rs` — M, +8/−3
- `crates/sim/src/scripting/builtins/wieldable_inventory.rs` — M, +3/−0

## S28 — Tick-start equipment apply and combat proofs (1,458 changed lines)

Classification: logic or executable behavioral proofs. Proposed depth: tracer+adversarial (plus required breadth).

- Flow: sim/npc_equipment.rs::apply_requests → equip → retained hand/weapon state, changed-capacity fill, switch cancellation and mount invalidation; impact_mount/priority/tests run real next-tick sequencing.
- Contract: Reaction order, stale-subject skip, apply before crush/deferred damage, script wins graph tick even no-op, remove/readd resource history and mixed rig mounts.
- Exits: S09 queue/state; S24 tick entry and shared switch; S03/S04 weapon replay; S27 mounts; S12 capture.

Paths:

- `crates/sim/src/sim/npc_equipment.rs` — A, +174/−0
- `crates/sim/src/sim/npc_equipment/impact_mount_tests.rs` — A, +413/−0
- `crates/sim/src/sim/npc_equipment/priority_tests.rs` — A, +410/−0
- `crates/sim/src/sim/npc_equipment/tests.rs` — A, +461/−0

## Cross-slice seam pass — three required tracers

1. **Ordered command through first observable combat and hand state.** Entry SDK `npcs(...).equip/wield` and trigger-bound counterparts (S16/S25) → parse/subject capture (S24) → ordered registry queue (S09) → next-tick apply (S28) → shared switch policy and AI controller operations/clip settlement (S24/S03/S04/S06) → graph/attack gate/turns (S07/S08) → first damage/projectile/mount and post-tick capture (S28/S27/S12). Include reaction-tick versus apply-tick damage, no-op script priority, zero-duration retarget, held/down/death timing. FullSession/queue proofs S05/S13 corroborate this flow.

2. **Staged effective descriptor set through surviving live equipment.** Entry actual TS/Luau mod reload (S16/S17) → staged visual deferral (S22) → availability/equipment checks against effective descriptors (S20/S23/S21) → atomic refresh (S19/S21) → live registry/resources/spawner provenance (S09/S24/S26) → next AI readiness/burst (S03/S04/S07) and snapshot/client mount reconstruction (S12/S27). Include equipment presence add/remove, prequeued set edits, missing/deferred weapon targets, capacity-expression preservation. S13/S14 exercise full staged paths.

3. **Host current identities through lossy snapshot delivery and local rendering bindings.** Entry equip or clip/timer hand swap (S28/S04/S06) → capture (S12) → equality dirtiness/resend/versioned codec/validation (S11) → atomic class validation/cache/materialize/relevance recovery (S12) → per-rig composition (S27) → frame/reload bind drain (S15). Include empty versus absent equipment, missing descriptor/model retries, late join, tombstones and wrong-class rejection before clock/identity mutations; use S13/S14 integration proofs.

These seam briefs are additional end-to-end traces; slice-local panels still run. Avoid creating one generic mega-reviewer for all three.

## Self-check / remaining work

- Coverage: companion JSON verified exact set equality with git diff --name-status --no-renames; no duplicate assignment. All stat counts computed from +/− totals; no binary numstat entries.
- No current source or plan edits, no commits, no tests, no reviewer work executed. Only review/triage.md and review/scope.json are deliverables.
- Triage complete for all 28 slices at bounded routing depth. Remaining: full relevant context reading by workers, every slice breadth/depth panel, three seam tracers, aggregation and any fix loop.
- Last observed quota before final persistence: ordinaryUsageAllowed=true; primary 76% remaining, weekly 3% remaining. Stop/checkpoint if primary <5%, weekly <3%, or ordinaryUsageAllowed=false; never redeem reset credits. Root must re-read live quota before any dispatch.
