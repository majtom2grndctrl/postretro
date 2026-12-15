# E10--npc-equipment-sets — plan of record

mode: resumable
status: approved
read at: cfbcaad14

## Resume state

- Claimed from clean current `main` by move-only commit `cfbcaad14`, pushed to `origin/main` on 2026-12-14. Feature branch: `codex/e10-npc-equipment-sets`.
- Checkout: `/Users/dhiester/.codex/worktrees/e10-npc-equipment/postretro`, attached to this chat. The original checkout and its E26 branch/untracked handoff are untouched.
- Owner approved plan commit `5592de2c1` in chat on 2026-12-14. Approval is recorded before implementation. Work resumed on owner request after the shutdown checkpoint. Tasks 1 and 3 are complete; continue task 2 availability/load-check integration after its recorded preparations. No complete feature acceptance pass is claimed.
- Shutdown scratch audit: `/private/tmp/postretro-e10-plan.md` was byte-identical to committed plan `5592de2c1` before this approval update. `/private/tmp/postretro-e10-plan-builder.py` is only the draft generator, with the same plan/proof mapping. Neither holds unique findings or state needed to resume; this committed file is authoritative. Both temporary files may disappear without affecting resumption.
- User constraint: read the signed-in account's 300-minute usage window between every workflow step/task, including every worker's steps; remaining = 100 minus usedPercent. Below 5% remaining, save a resumable checkpoint and pause. Owner update: at each usage pause, create or update a one-shot current-chat heartbeat through `automation_update` to resume just after the tool-reported next 300-minute reset (allow a one-minute margin), and verify scheduling succeeded. Its prompt must recheck usage/disk, read this plan and resume the first unfinished approved task; preserve owner review/manual-proof/landing stops and any explicit measurement/build hold. Never use a usage timer to override a separate owner hold. Unavailable usage is unknown, never an inferred pass. Never redeem reset credits. Each agent checks its own work for accuracy/completeness before concluding.
- Check free disk after every numbered workflow step/task. Below 15 GB clear only active/workflow-owned Cargo incremental caches, recheck, then Cargo downloaded crate archives if still low; recheck. No source, checkout, full target directory, or unrelated-file deletion.

## Corrections

- No false Decision premise found. Relevant engine/SDK implementation is unchanged from brief anchor `1f9cf67f`; the FGD changed and was re-read. Verification nevertheless re-opened the cited source definitions and consumers, as resumable mode requires.
- Research §Spawn and composition says `entity_spawner` is `base(EntitySpawn)` → current FGD is `base(EntitySpawn, MapLabel)` (`sdk/TrenchBroom/postretro.fgd:391`), still separate from `AiEnemy`; add `equipment` to both, retaining the newer base.
- Path's multi-weapon migration list omits `another_attacks_burst_shots_leave_a_hold_running_and_its_own_shot_ends_it` and `an_enclosing_activity_counts_each_attacks_hold_across_sibling_leaves` (`crates/ai/src/npc_muzzle_tests.rs:2942`, `:3204`). Both use `two_rifle_scene` (`:2739`, the latter through `enclosing_trace`). Migrate that shared fixture and all five named consumers in the same availability/one-wieldable commit, preserving hold and burst assertions.
- Path refers to the SDK defineAttack weapon-lowering precedent → the SDK constructs the attack handle, while canonical weapon conversion is in shared Rust `attack_mode_lowering.rs:196`; extend that shared lowering plus both SDK reference checks.
- Path permits putting shared attack-fireability logic in `entities` or foundation → use foundation beside `WeaponDescriptor`/`AttackModeDescriptor::resolution_over`; the development guide reserves `entities` for storage. Both load validation and AI already reach foundation. This changes ownership, not the availability rule.
- Task order clarification: task 3’s component-level timer/raise/cancel parity depends only on task 1; it can precede task 2 availability integration because it changes no graph/carried-state contract. Keep both completed before task 4.
- Path fixture correction from task 2’s dependent-code read: `a_held_request_for_another_weapon_leaves_the_burst_in_flight_firing` has its own inline two-weapon setup; migrate it as well as shared `two_rifle_scene` consumers, preserving its distinct lip/burst assertions.
- Meaning-preserving clarification of the no-equipment acceptance: “every attack weapon” means archetypes valid under the explicit one-non-built-in rule (plus any built-ins); it does not waive that rejection.
- “Settled death” is not `npc_is_dead` alone: that predicate changes immediately with HP/body (`crates/entities/src/registry/npc_lifecycle.rs:100`); `sweep_deaths` latches `HealthComponent.death_handled` at the sweep (`crates/sim/src/scripting_systems/health.rs:175`). Use a settled-death query aligned with that latch for controller retention/cancellation. Keep quiescence separately for decide/steering. This preserves E-34’s death-tick swap and E-35’s delayed-down contract, including corpse raise clearing the latch.

## Delegated answers

- Descriptor-instance-overrides reconciliation — that brief remains a draft with owner decisions pending and no variant implementation. E10 builds first; do not introduce lineage or decide that draft's surface. The later builder must make a base mount count as serving listed variants for missing/unused-entry warnings and per-set socket checks, while `carries` remains variant-identity based. Current lookup is exact-name `MeshDescriptor::mount`, not the draft's stale `weapon_mount` name.
- Remote-player switching — preserve `host_switch_timing.rs`'s parked-lower mechanism; the shared request policy is for local pawn, client prediction where applicable, and NPC requests. Adapt remote requests only if the extracted pure function fits without changing its network timing. Report the final integration explicitly.
- Capacity baseline — keep the identical 256-NPC fixture valid when `equipment` is removed: its graph names one wieldable attack weapon, while the two-weapon set also carries a second resolvable weapon used by alternating wield steps. No graph `wield` action remains in the baseline. Issue requests every 2 s outside the AI timing span on both sides; baseline requests for its uncarried second weapon take the normal warn/skip path outside that span. Report accepted switch counts, warnings, and identical scheduler/descriptor inputs. This avoids bypassing the load rules or weakening the baseline.

## Source verification

- Integrator read the router, development/testing guides, routed equipment/weapon/life-state/scripting/network/socket contracts, the complete brief/research, and current sim tick, spawn, mount, layer and lifecycle consumers. Re-read: `attach_descriptor_components`, `descriptor_mesh_component`, `placement_draw_salt`, `weapon_presentation_models`, `spawn_resolved_spawners`/`next_spawn_count`, `entity_spawner` parsing, install spawner resolution, behavior draw streams/salts, `DefenseLayersComponent::{from_descriptor,refreshed}`/parameter evaluation, `plan_defense_layers_refresh`, `npc_mounts::{compose_attachments,npc_muzzle_mount,check_npc_mount_models}`, table warnings, `posed_muzzle_world`, binding resolver and held-drop mesh reconstruction, registry queue/unload patterns, `npc_is_dead`, death sweep/latch and corpse revival. Verified the named fixture assets, node extras, `reloading` clip use and Blender-free `stamp_events_in_library` entry.
- Read-only AI/switch reviewer re-read cited behavior lowering, guards, graph selection, turns/arbitration, weapon controller/activation, clip/tier and shared-machine/request-policy sources and their boundary consumers. Read-only surface/wire reviewer re-read cited twin SDK/lowering, descriptor/mount validation, FGD, wire/codec and netcode materialize/attachment paths. Both reviewers self-checked current-source accuracy, assigned-symbol coverage and absence of edits before concluding; their final reports found no false Decision premise.
- Reviewers used GPT-6.1 Sol at high for cross-file source review; no implementation workers were dispatched. Integrator owns this plan, shared contracts, integration, Cargo execution and commits.

## Shared contracts and cost constraints

1. Registry storage holds per-instance carried names, wielded name, pending switch request/target and request-source bookkeeping, worn gear, capacity overrides and durable spawn selection provenance. It never retains the selected set identity. Per-weapon live `WeaponComponent`s remain host-only in `AiWeaponControllers`; no `Inventory`, item entities or upward crate dependency.
2. Extract one Inventory-free request policy. Expose component timer/expiry, begin-raise and cancel-with-recovery entries through sim; keep local pawn timing unchanged. Start tick advances lower once; swap begins raise without advancing it; readiness begins on the next advance, including zero durations. Clip timing belongs only to the activity entry that set the target; exiting/down/held uses timer fallback. Preserve captured active timers and the deploy clamp.
3. One fireability resolver in foundation feeds load and runtime checks. Gate before row recording, turn/token request or clip entry, including selectors and whole initial descents. Active-path exit is checked on the next decide. Built-in detection is rig-local; rest/initial checks enumerate every declared set and each non-built-in wielded permutation, plus the valid no-equipment case. On reload validate the post-deferral union before any live mutation.
4. One ordered equip/wield queue resolves subjects at reaction time and names against the live descriptor table at apply. Drain before `tick_deferred_effects` at the next tick's start, before any switch timer. Recheck generational liveness and settled death, clear on level lifetime changes, and mark only reached/applied subjects for script priority. Missing-subject skips are silent. Multiple requests see zero elapsed lower until the whole queue drains.
5. Worn capacities reapply before kept values clamp on reload; equip fills only capacity-changed layers. Seed selection before attach using final placement/spawner salt; preserve the spawner key or link for reload that adds equipment. Spawner unknown-key warnings are per level, never per copy.
6. One sim mount composer/rebind path serves spawn, swap, equip, no-equipment reload repoint and held drop. Compose base → holstered → wielded → gear, deterministic by socket; shot origin reads the weapon table even if gear hides it. Extend model enumeration for holstered props at install. Client state composes locally from identities, without host paths.
7. NPC wire field uses presence + wielded name + byte-sorted unique carried/worn lists. Net validates structure, including tombstone metadata; netcode rejects the whole snapshot for non-`descriptor:` use before mutation. Check the literal prefix, since the existing class decoder also accepts untagged values as Descriptor. Thread metadata through raw/typed baseline and delta records, dirty equality, encoding, client identity cache/recovery and retirement. Empty/absent remain distinct. Bump wire 47→48 and snapshot 29→30 after rechecking the branch head; preserve the digest. Latest state persists in every subsequent relevant snapshot, including lost first change/late join.
8. Hot paths: switch/passive/recovery work visits carried instances with reusable storage, independent of decide tier; no per-frame sorting, bind, model upload or new GPU work. Controller sync keys on equipment revision as well as graph/generation; mount recomposition and binding run only on changes, including client updates. Reuse queue and scratch allocations. Bound metadata by authored sets/carried item counts and report snapshot cost; this brief introduces no new arbitrary content limit.

## AC-to-proof

IDs enumerate every Acceptance bullet at source `cfbcaad14`: A001–A108 are Automated (A108 is the explicitly non-gating capacity report), M01–M03 are Manual. The source line and full requirement in `index.md` are authoritative; short test filters below identify planned proof and do not replace any clause. Every automated row is achievable as stated; no restatement is proposed. Nothing in this table is a test result yet.

Proof harnesses (all tests are planned additions/extensions):

- **SW:** sim component-switch parity harness beside `weapon_stage` tests, driving the same request through a local pawn and NPC components; preserve existing `o*` tests unchanged. Cover 0, one tick and several ticks, asymmetric timings, retarget/refusal and recovery.
- **AV/AI:** `postretro-ai` graph/turn/selector, `npc_muzzle_tests`, clip clock and tier tests; synthetic descriptors/models. Assert rows, animation, turns, token use and projectile count, not just final hand. Add focused `npc_equipment` modules where needed.
- **DS:** `postretro-scripting-core` descriptor tests in both VMs, behavior lowering and mod-wide/staged preflight. Assert required diagnostic identity and exactly-once/negative warnings through `postretro-test-log-capture`.
- **SP:** sim archetype/spawner placement fixtures through the real attach path with fixed authored identities; restart via level teardown/reinstall; foundation draw tests for deterministic 1,000-copy weights.
- **MT:** sim NPC mount/muzzle/binding tests with in-memory rigs/bakes; weapon_mounts netcode path tests for the pawn/display-copy seams.
- **EQ:** sim tick integration through real reactions/group resolution, ordered queue, impact producers, attack controller and scheduler; vary frame splits and pre-/post-AI killing-hit phase. Include no-snapshot and spawn-tick observers where required.
- **RL:** scripting-core staged reload/refresh tests plus sim/AI/netcode integration, exercising commit or rejection with the actual visual deferral and retained state.
- **NW:** net encode/decode/metadata validation plus netcode host→client `remote_materialize`, weapon_mounts path and snapshot-apply harnesses, through materialize/live update/relevance re-entry/late join/lost update. Reject malformed input atomically. Dormant case uses actual tier scheduling.
- **SDK:** script-compiler binding-name insertion, twin SDK/load tests, typed exports/generated declarations, FGD check and file-backed TS/Luau surface fixture IR equality.
- **CAP:** opt-in isolated 256-enemy registry measurement; median AI ns/tick over 7 reported runs after 2 warmups, 1,200 fixed ticks/run at 60 Hz; alternate requested hand every 120 ticks for the two-weapon half. Same seed/fixture/scheduler/default dev profile/features/worker count on both sides, no concurrent bakes. Report machine, accepted switches, per-record bitcode bytes by cohort and full snapshot bytes against baseline. No performance ceiling is invented; row does not gate. Keep fixture outside normal full-test cost and remove session measurement output on landing.
- **MAN:** owner, in engine; inspect the rendered result and conditioned co-op. Automated mount-data proof never substitutes for these rows.

| AC / source line | Proof (harness: planned test/filter) | Status |
|---|---|---|
| A001 · `index.md:243` | SP+AI+MT: `keyed_instances_fire_drain_and_mount_their_own_equipment` | achievable as stated; not run |
| A002 · `index.md:244` | MT+NW: `shared_set_resolves_each_rigs_weapon_and_gear` | achievable as stated; not run |
| A003 · `index.md:245` | SP+EQ: `zero_base_layer_drains_only_when_equipment_raises_it` | achievable as stated; not run |
| A004 · `index.md:246` | AV+MT: `no_equipment_preserves_valid_attack_weapons_and_mounts` | achievable as stated; not run |
| A005 · `index.md:247` | SP+EQ: `equipment_items_create_no_inventory_or_registry_entities` | achievable as stated; not run |
| A006 · `index.md:250` | MT: `gear_wins_socket_independent_of_item_order` | achievable as stated; not run |
| A007 · `index.md:251` | DS+MT: `gear_overlap_warns_once_but_shot_uses_displaced_muzzle` | achievable as stated; not run |
| A008 · `index.md:252` | DS: `conflicting_gear_rejects_only_when_models_coexist` | achievable as stated; not run |
| A009 · `index.md:255` | AI+MT: `leaf_stance_and_wildcard_rows_skip_holstered_attacks` | achievable as stated; not run |
| A010 · `index.md:256` | AI: `selector_skips_unavailable_rows_before_turn_request` | achievable as stated; not run |
| A011 · `index.md:257` | AI: `contact_attacks_work_with_empty_equipment` | achievable as stated; not run |
| A012 · `index.md:258` | AV: `no_equipment_skips_unresolved_and_unfireable_modes` | achievable as stated; not run |
| A013 · `index.md:259` | DS+AI: `carries_and_wields_read_live_state_and_validate_handles` | achievable as stated; not run |
| A014 · `index.md:260` | DS+AV: `no_equipment_carries_checks_attack_weapon_names` | achievable as stated; not run |
| A015 · `index.md:261` | EQ+AI: `dropped_active_attack_leaves_mark_hold_or_release` | achievable as stated; not run |
| A016 · `index.md:264` | SP+DS+MT: `spawn_wield_uses_explicit_then_list_order_default` | achievable as stated; not run |
| A017 · `index.md:265` | AI+MT: `built_in_cannon_stays_ready_across_mixed_rig_switches` | achievable as stated; not run |
| A018 · `index.md:266` | AI+NW: `built_in_only_set_has_no_wielded_name` | achievable as stated; not run |
| A019 · `index.md:267` | AI+EQ: `lone_wieldable_weapon_never_holsters_or_switches` | achievable as stated; not run |
| A020 · `index.md:268` | DS+MT: `two_hand_models_coexist_only_as_alternatives` | achievable as stated; not run |
| A021 · `index.md:269` | DS+MT: `holstered_only_weapon_draws_no_hand_model_and_uses_eye` | achievable as stated; not run |
| A022 · `index.md:270` | DS+AV: `no_equipment_rejects_two_non_builtin_attack_weapons` | achievable as stated; not run |
| A023 · `index.md:271` | SW+AI+MT: `clip_moment_swaps_hand_before_or_after_lower_timer` | achievable as stated; not run |
| A024 · `index.md:272` | SW: `zero_one_and_many_tick_switches_match_local_pawn` | achievable as stated; not run |
| A025 · `index.md:273` | SW+EQ+AI: `step_and_graph_count_start_tick_once` | achievable as stated; not run |
| A026 · `index.md:274` | AI+NW: `dormant_switch_swaps_and_replicates_on_full_rate_tick` | achievable as stated; not run |
| A027 · `index.md:275` | AI: `switching_skips_wieldable_rows_without_turns_or_tokens` | achievable as stated; not run |
| A028 · `index.md:276` | AI: `switch_start_cancels_burst_before_its_due_shot` | achievable as stated; not run |
| A029 · `index.md:277` | DS+EQ+AI: `wield_placement_validation_and_subject_skips` | achievable as stated; not run |
| A030 · `index.md:278` | EQ+AI: `ordered_equip_wield_steps_override_graph_on_apply_tick` | achievable as stated; not run |
| A031 · `index.md:279` | AI: `abandoned_draw_finishes_on_timer_and_dropped_draw_exits` | achievable as stated; not run |
| A032 · `index.md:280` | AI+EQ: `down_and_held_switches_preserve_live_weapon_state` | achievable as stated; not run |
| A033 · `index.md:281` | AI+EQ: `delayed_down_keeps_switch_and_resources_at_zero_health` | achievable as stated; not run |
| A034 · `index.md:282` | AI+EQ: `down_recovery_counts_down_before_revive_decide` | achievable as stated; not run |
| A035 · `index.md:283` | EQ: `queued_wield_handles_death_despawn_unload_and_down` | achievable as stated; not run |
| A036 · `index.md:284` | AI+EQ: `late_clip_falls_back_on_exit_down_or_pickup_tick` | achievable as stated; not run |
| A037 · `index.md:285` | EQ+NW: `corpse_keeps_current_hand_and_raise_starts_fresh` | achievable as stated; not run |
| A038 · `index.md:286` | EQ+NW: `death_tick_lower_swaps_before_settled_cancel` | achievable as stated; not run |
| A039 · `index.md:287` | AI: `draw_rows_skip_every_request_policy_noop` | achievable as stated; not run |
| A040 · `index.md:288` | EQ+AI: `any_applied_script_step_suppresses_graph_wield_this_tick` | achievable as stated; not run |
| A041 · `index.md:289` | EQ+AI: `retargeted_or_cancelled_draw_leaves_on_next_decide` | achievable as stated; not run |
| A042 · `index.md:290` | MT+NW: `held_drop_rebuilds_from_live_carried_equipment` | achievable as stated; not run |
| A043 · `index.md:291` | EQ+SW: `multiple_steps_observe_zero_elapsed_lower_in_issue_order` | achievable as stated; not run |
| A044 · `index.md:292` | AI: `abandoned_or_step_started_draw_never_replays_clip_swap` | achievable as stated; not run |
| A045 · `index.md:293` | AI+DS: `missing_explicit_swap_event_warns_once_default_stays_silent` | achievable as stated; not run |
| A046 · `index.md:294` | DS: `rest_exit_checks_each_wielded_permutation` | achievable as stated; not run |
| A047 · `index.md:295` | SW+AI: `retarget_requests_match_player_in_lower_and_raise_states` | achievable as stated; not run |
| A048 · `index.md:296` | AI+SW: `holstered_passive_resources_advance_recovery_freezes` | achievable as stated; not run |
| A049 · `index.md:297` | EQ+SW: `equip_cancels_switch_but_keeps_hand_and_owed_recovery` | achievable as stated; not run |
| A050 · `index.md:298` | NW: `snapshots_before_and_after_swap_show_exact_hand` | achievable as stated; not run |
| A051 · `index.md:299` | RL+SW: `reload_keeps_running_timer_but_new_states_use_new_duration` | achievable as stated; not run |
| A052 · `index.md:302` | DS: `rest_and_initial_checks_cover_sets_wielded_and_builtin_states` | achievable as stated; not run |
| A053 · `index.md:303` | DS: `removing_bad_set_restores_reachable_rest_exit` | achievable as stated; not run |
| A054 · `index.md:304` | DS: `root_and_nested_initial_attacks_require_availability` | achievable as stated; not run |
| A055 · `index.md:305` | DS: `rest_check_resolves_fireability_per_attack_mode` | achievable as stated; not run |
| A056 · `index.md:306` | DS+AV: `no_equipment_graph_rejects_unfireable_rest_or_initial` | achievable as stated; not run |
| A057 · `index.md:307` | RL+DS: `graph_preflight_checks_post_deferral_descriptor_union` | achievable as stated; not run |
| A058 · `index.md:310` | SP: `placement_and_spawn_salts_replay_across_loads_and_order` | achievable as stated; not run |
| A059 · `index.md:311` | SP: `weighted_draw_3_1_0_matches_distribution_and_excludes_zero` | achievable as stated; not run |
| A060 · `index.md:312` | SDK+SP: `ts_binding_and_luau_explicit_names_match_map_keys` | achievable as stated; not run |
| A061 · `index.md:313` | SP: `explicit_zero_weight_and_spawner_keys_select_set` | achievable as stated; not run |
| A062 · `index.md:314` | SP: `unknown_spawner_key_warns_once_per_level_not_per_copy` | achievable as stated; not run |
| A063 · `index.md:315` | SP: `equipment_key_without_descriptor_block_warns_once` | achievable as stated; not run |
| A064 · `index.md:316` | SP+EQ: `restart_resets_equipment_and_switch_to_spawn_selection` | achievable as stated; not run |
| A065 · `index.md:319` | EQ+AI: `dropped_burst_fires_reaction_tick_only` | achievable as stated; not run |
| A066 · `index.md:320` | AI: `compound_initial_descent_skips_unavailable_attack_or_wield` | achievable as stated; not run |
| A067 · `index.md:321` | EQ+MT: `newly_equipped_weapon_uses_its_own_posed_muzzle` | achievable as stated; not run |
| A068 · `index.md:322` | EQ+AI: `kept_weapon_resources_burst_and_unchanged_layer_survive` | achievable as stated; not run |
| A069 · `index.md:323` | EQ+AI: `kept_modal_burst_finishes_in_captured_mode_before_next_mode` | achievable as stated; not run |
| A070 · `index.md:324` | EQ+AI: `dropping_modal_weapon_cancels_burst_and_waiting_attack` | achievable as stated; not run |
| A071 · `index.md:325` | EQ+AI: `equivalent_equipment_preserves_live_state_and_burst` | achievable as stated; not run |
| A072 · `index.md:326` | EQ+AI: `selector_activity_survives_loss_of_one_attack` | achievable as stated; not run |
| A073 · `index.md:327` | EQ: `queued_equip_ignores_settled_dead_stale_ids_and_old_level` | achievable as stated; not run |
| A074 · `index.md:328` | EQ+AI: `dropped_weapon_stops_while_dormant_turn_ends_next_decide` | achievable as stated; not run |
| A075 · `index.md:329` | EQ+NW: `spawn_then_equip_keeps_spawn_state_until_next_tick` | achievable as stated; not run |
| A076 · `index.md:330` | EQ+MT: `mixed_rig_group_equip_removes_old_gear_and_skips_missing_set` | achievable as stated; not run |
| A077 · `index.md:331` | EQ: `two_equips_apply_sequentially_and_restore_dropped_items_fresh` | achievable as stated; not run |
| A078 · `index.md:332` | EQ: `settled_corpses_skip_equip_but_down_and_held_subjects_apply` | achievable as stated; not run |
| A079 · `index.md:333` | EQ: `all_impacts_read_one_stack_across_apply_and_frame_splits` | achievable as stated; not run |
| A080 · `index.md:334` | EQ+NW: `unseen_set_models_are_preloaded_for_first_equip` | achievable as stated; not run |
| A081 · `index.md:337` | RL: `reload_preserves_worn_state_and_override_before_clamp` | achievable as stated; not run |
| A082 · `index.md:338` | RL+SP: `add_remove_equipment_reselects_with_retained_spawner_key` | achievable as stated; not run |
| A083 · `index.md:339` | DS: `equipment_load_rejections_and_warn_drop_match_both_runtimes` | achievable as stated; not run |
| A084 · `index.md:340` | RL+EQ: `removed_switch_target_cancels_unless_visual_deferral_keeps_it` | achievable as stated; not run |
| A085 · `index.md:341` | RL+DS: `removing_equipment_rejects_invalid_weapons_or_graph_wield` | achievable as stated; not run |
| A086 · `index.md:342` | RL+AI: `missing_outgoing_descriptor_swaps_without_lower_or_clip_wait` | achievable as stated; not run |
| A087 · `index.md:343` | RL+MT: `no_equipment_attack_repoint_replaces_hand_and_mounts_at_once` | achievable as stated; not run |
| A088 · `index.md:344` | RL+EQ: `queued_equip_resolves_same_name_against_committed_table` | achievable as stated; not run |
| A089 · `index.md:345` | SDK: `fgd_enemy_and_spawner_declare_equipment_string_key` | achievable as stated; not run |
| A090 · `index.md:346` | DS+AI: `unfireable_set_attack_warns_at_load_and_no_set_warns_at_runtime` | achievable as stated; not run |
| A091 · `index.md:347` | DS: `holstered_socket_collisions_check_only_one_sets_coexisting_models` | achievable as stated; not run |
| A092 · `index.md:348` | MT: `gear_missing_socket_warns_once_and_other_sockets_mount` | achievable as stated; not run |
| A093 · `index.md:349` | DS+MT: `gear_holstered_with_attachments_warns_and_is_ignored` | achievable as stated; not run |
| A094 · `index.md:350` | DS+MT+NW: `pawn_ignores_holstered_and_draws_only_active_attachments` | achievable as stated; not run |
| A095 · `index.md:351` | DS+SP: `unresolved_set_weapon_warns_omits_and_falls_back_or_rejects_stuck_graph` | achievable as stated; not run |
| A096 · `index.md:352` | DS+MT: `unused_equipment_mount_warns_only_when_sets_declared` | achievable as stated; not run |
| A097 · `index.md:353` | DS+MT: `missing_set_item_entry_warns_once_and_uses_eye_without_table_silence` | achievable as stated; not run |
| A098 · `index.md:354` | SDK+DS: `every_new_weapon_reference_accepts_handle_and_rejects_string` | achievable as stated; not run |
| A099 · `index.md:355` | RL+NW: `removed_weapon_identity_survives_but_availability_follows_deferral` | achievable as stated; not run |
| A100 · `index.md:356` | RL+AI: `removed_mode_projectile_cancels_attack_and_frees_turn` | achievable as stated; not run |
| A101 · `index.md:359` | NW: `live_lists_compose_on_materialize_equip_join_and_relevance_reentry` | achievable as stated; not run |
| A102 · `index.md:360` | NW: `equip_survives_snapshot_cadence_catchup_and_packet_loss` | achievable as stated; not run |
| A103 · `index.md:361` | RL+NW: `equipment_presence_toggle_redraws_client_and_removes_old_gear` | achievable as stated; not run |
| A104 · `index.md:362` | NW: `mixed_rig_clients_resolve_local_weapon_and_gear_bakes` | achievable as stated; not run |
| A105 · `index.md:363` | NW: `missing_local_entry_or_model_skips_mount_with_required_warning` | achievable as stated; not run |
| A106 · `index.md:364` | NW: `malformed_metadata_or_wrong_record_class_rejects_whole_snapshot` | achievable as stated; not run |
| A107 · `index.md:367` | SDK: `dev_surface_fixture_runs_in_both_vms_with_equal_ir` | achievable as stated; not run |
| A108 · `index.md:370` | CAP: `registry_256_equipment_tick_cost_and_snapshot_bytes` | achievable as stated; not run |
| M01 · `index.md:372` | MAN: `owner_checks_two_keyed_placements_and_trigger_equip` | manual-visual; outstanding |
| M02 · `index.md:373` | MAN: `owner_checks_reloading_swap_clip_without_double_or_empty_hand` | manual-visual; outstanding |
| M03 · `index.md:374` | MAN: `owner_checks_two_client_150ms_rtt_equipment_and_switch` | manual-visual; outstanding |

## Tasks

Owner approval is recorded above; implementation is in progress. Tasks 1–3 are the first thin slice: request-policy reuse, availability without sets, and switch-tick parity, before carried-state/wire/equip expansion. The integrator owns shared seams and commits. Bounded SDK and wire workers may run concurrently only after task 7 freezes the Rust/queue/composer contracts, with disjoint files and the whole brief/research/Acceptance list; each self-checks, edits neither this plan nor commits, and leaves Cargo to the integrator after concurrent edits finish.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Extract Inventory-free local request policy/refuse/retarget/repoint bookkeeping in a behavior-preserving commit; adapt local and prediction call sites; prove request parity with existing switch regressions unchanged. Preserve remote parked-lower timing. | integrating executor | — | done: shared identity admission/origin/target and raise clamp; 106 weapon-stage tests + 1 local/client life-capability test passed; sim fmt and diff checks passed |
| 2 | Shared fireability, unavailable direct/selector/initial-descent row skip and active-path exit on today's archetypes; built-in detection, one-wieldable validation and no-equipment graph checks. Migrate shared two-rifle fixture/all affected tests and descriptor/socket composer regressions in the same behavior commit. | integrating executor | 1 | done: bind-time fireability gates rows/selectors/initial descents and next-decide active/turn exits; no-equipment one-wieldable and rest/initial checks run on initial load and post-deferral staged union; migrated fixtures/oracle; AI 669 passed + 4 existing ignored, scripting-core 1,207 passed, sim npc_mounts 16 passed; touched test targets compile |
| 3 | Expose component-level timer/raise/cancel entries and prove the NPC/local pawn swap and ready ticks with no Inventory or item entity. Cover asymmetric/zero/one/many-tick timing, retargeting and retained recovery before expanding state. | integrating executor | 1 | done: registry-free timer/raise/cancel entries; 3 parity tests (36 duration pairs + retarget traces); 106 existing weapon-stage + 1 life-capability regressions passed |
| 4 | Rust equipment/gear descriptors, closed validation, canonical registry carried storage, settled-death helper, seeded placement/spawner selection/provenance, spawn wield and layer overrides. Add per-set/per-wielded graph checks using the shared resolver. | integrating executor | 2, 3 | in progress: extractions and canonical carried storage verified (4 lifecycle/revision tests); settled-death query verified (4 real-sweep tests); normalized descriptor types/local and shared-body checks verified (8 tests); entity field, twin bridges, mod-wide availability and seeded spawn/layer integration pending |
| 5 | Host mount composition over carried state, holstered/gear maps, deterministic precedence and model preload; shared recompose/rebind for changes and held drop. Keep muzzle query table-based. | integrating executor | 4 | pending |
| 6 | AI Wield action, carries/wields inputs, shared-policy no-op skips, active-path fallback, clip ownership/fallback and every-tick switch advance. Preserve down/held/depleted controller state; freeze holstered recovery, advance in-hand recovery, cancel only on settled death and reset on corpse raise. | integrating executor | 4, 5 | pending |
| 7 | Ordered host-only equip/wield queue at next-tick start; per-subject validation/script priority; state-preserving equip, burst cancellation/retention, capacity writes and level-lifetime cleanup. Prove E-1–E-41 scenarios relevant so far through real tick seams and frame splits. | integrating executor | 6 | pending |
| 8 | Twin SDK declarations/handles/lowering/guards/commands, compiler naming and generated types; all load diagnostics; FGD and runnable TS/Luau dev surface fixture. Add head/spine socket extras and stamp reloading swap using existing bakes/placeholder, no Blender dependency. | integrating executor; bounded SDK worker eligible | 7 | pending |
| 9 | Wire field/versions, structural and class validation, host serialization, client materialize/live mount composition, late join/relevance/loss/cadence and held-drop proof. | integrating executor; bounded network worker eligible | 7 | pending |
| 10 | Staged-reload checks after visual deferral; same-body-set validation, kept layer overrides before clamp, equipment block toggle/repoint exceptions, missing weapon/controller transitions and queued-name resolution. Integrate host/client reload proof. | integrating executor | 8, 9 | pending |
| 11 | Run/report capacity measurement; complete human-facing scripting, level-design and weapon-mount docs with SDK-bundle-only commands; prepare the dev-map/manual runbook. Update every AC proof reference to actual test name and matched count. | integrating executor | 10 | pending |
| 12 | Review-readiness fmt/check/focused tests, then review-panel → fix-review-findings → focused retest for concrete findings, then preflight once. Record per-AC results and manual gaps; stop test-ready until blocking owner proof arrives. | integrating executor | 11 | pending |

Before the stage that first significantly extends an oversized file, extract a cohesive block in its own behavior-preserving commit and record that preparation in the task row. Applicable seams: data-archetype composition; net descriptor/replication metadata; wire metadata validation; graph row selection; spawner materialization; brain-program availability; compute gating; layer refresh; mod-wide equipment checks from `runtime/types.rs`; staged deferral/preflight from `runtime/core.rs`. Respect the guide's ~600-line threshold for any additional touched source, including SDK monoliths. Do not split tests by arbitrary size. Keep every status update with its actual preparation/feature commit; no task-complete status-only commit.

## Verification and landing gates

- During implementation: dependent source read → edit/integrate → focused tests with nonzero matched counts → row/proof update → coherent commit; usage/disk checkpoint between each step/task. Use default dev plus dev-tools where the crate exposes it. No full workspace suite before the final preflight.
- Worktree build disk policy: current 23 GiB free permits planning, not a cold full debug/preflight build while preserving the guide's 15 GB reserve. Before task 1's Cargo work, recheck disk and use only permitted cache cleanup. Build a minimal package set with `CARGO_INCREMENTAL=0` in this worktree's own target. Never share the original checkout's target. Before broad final gates, ensure enough space for the selected target and the separate preflight-clippy target; if still insufficient after permitted cleanup, checkpoint and report the actual block instead of deleting unrelated targets/checkouts.
- Readiness: `cargo fmt --check`, check each touched crate, and the SW/AV/AI/DS/SP/MT/EQ/RL/NW/SDK focused filters with counts. Cargo commands are sequential after workers finish. Re-run only for changed behavior or concrete unresolved failures.
- Then use `review-panel` and `fix-review-findings` as a focused review/fix/retest loop. Every reviewer/worker checks its own work for accuracy and completeness. Findings that alter Decisions/Acceptance return to the owner; mechanical corrections proceed. Run `preflight` once after the loop, with required touched features; record its actual results, not merely command exit codes.
- Report every A/M row with a result column (pass/fail/outstanding manual), branch, review findings/fixes and runbook. A108 is non-gating. The brief grants no permission to land ahead of its Manual rows: remaining M01–M03 proof sets `status: test-ready`, keeps the brief in `in-progress`, and waits for owner results. No visual/co-op pass is inferred from unit tests.
- After blocking proof arrives, still wait for “land the plane.” Only then update durable context, move to done/roadmap, commit, remove session-owned worktree/build/temp files without deleting the active branch checkout, clean only churned crates and push feature. Keep the feature checkout until its final changes/commit are safe elsewhere; honor the skill's merged-main verification and cleanup on a later “we're merged.”

## External proof runbook to finish in task 11

- Build required helpers first. From this workspace use `cargo run -p postretro-cli -- run --install-root . <equipment-fixture.prl>` once the fixture is compiled; task 11 records the actual map path and build command. These maintainer commands belong here, not in shipped `docs/`.
- M01: view two keyed instances of one class, one armored/visored, and trigger an equip; record map, seed, trigger and visible hand/gear result.
- M02: view a two-gun grunt entering drawRifle/reloading; inspect immediately before/at/after stamped swap. Confirm outgoing placeholder→slung, rifle back→hand and no double/empty-hand frame. The owner-supplied draw clip remains optional.
- M03: run host plus two client seats with the existing `POSTRETRO_NET_LAG` harness conditioned to 150 ms RTT, pin jitter/loss settings, and observe keyed spawn, trigger equip and graph/step switch on each client. Record before/after identities, timing and any mismatch. Task 11 supplies exact current launcher/lag syntax after reading its live help.

## Planning self-check

- Acceptance inventory: 108 automated/capacity bullets and 3 manual bullets mapped once each in original order; requirement text digest: `sha256:58fa9b87987338e6b38fc3ec7aaa1a4fbf449de87409dc1622e7f9f01a50e89f`.
- No acceptance reworded or marked passed; no implementation/test execution implied. Task dependencies, early-risk slice, split commits, disjoint-worker rules, lifetime cleanup, cost constraints and manual landing gate checked against the brief and skill.
- Reviewer final self-checks: AI/switch reviewer checked all assigned definitions/consumers and existing parity/hold fixtures; surface/wire reviewer checked both SDK bridges, compiler inventory, shared validation, record/codec/tracker/cache/client paths, digest and variant draft. Both confirmed no edits/builds/commits and no owner contract changes. Integrator independently checked source corrections and the settled-death boundary, all 111 proof mappings and task dependencies.

## Implementation checkpoints

- Task 1: `CARGO_INCREMENTAL=0 cargo test --offline -p postretro-sim --lib --features dev-tools sim::weapon_stage::tests:: --no-fail-fast` matched 106, all passed; unchanged `o*` and client equip boundaries included. `life_state_switch_capability_gates_host_local_and_client_equip_at_zero_hp` matched 1, passed. `cargo fmt -p postretro-sim --check` and `git diff --check` passed. Initial cold focused build took 7m26s. The host remote-player parked-lower path is unchanged. Integrator checked admission/filter/retarget bookkeeping and deploy-clamp equivalence before committing. Own worktree target, incremental disabled, 26 GiB free; latest 5h allowance 28% remaining.

- Task 2 preparation: bounded worker extracted unchanged transition/row/turn selection into `crates/ai/src/graph_eval/transitions.rs`, self-checked moved logic and reported completeness. First compile exposed test-wrapper import visibility; integrator restored crate-visible re-export. `CARGO_INCREMENTAL=0 cargo test --offline -p postretro-ai --lib graph_eval` then matched 11, all passed; `cargo fmt -p postretro-ai --check` and diff whitespace passed. No availability changes or fixture migrations yet. Remaining runtime seams: whole-initial-descent and selector skips before requests/recording; unavailable active own-action/mark exits only on decide; filter unavailable turn requests and free stale holds on decide; shared foundation resolver. Synthetic built-in body muzzle under hand_r can preserve two-rifle near-path origins. Task 2’s load validation/lowering metadata remains integrator-owned.

- Task 3: component holder keyed by weapon name, with no Inventory/registry, drives the same request policy, countdown and state dispatch as a local pawn. `switching_tests` matched 3, all passed: 36 lower/raise duration pairs, 12 retarget/refusal traces and cancel/recovery/resource retention; full raise starts after swap and zero raise waits until next tick. Existing weapon-stage filter matched 106 and life-capability filter matched 1 again, all passed. Sim formatting and whitespace checks passed. Integrator checked the equip-only guard prevents registry-free reload expiry, the existing state dispatch owns expiry, cancellation retains recovery, public exports are present, and original o-test bodies remain unchanged. These are component proofs; graph/AI/fire/wire acceptance still awaits integration.

- Task 2 fireability preparation: `WeaponDescriptor::resolve_projectile_attack_mode(Option<&str>) -> Option<ResolvedProjectileMode>` now lives in foundation (`combat/projectile_attack.rs`); result fields are `index: Option<u8>` and `projectile: &ProjectileDescriptor`. AI binding calls it; rule/mode/default/warning semantics unchanged. Foundation filter `projectile_attack_mode` matched 2, AI `brain_programs::tests::sync_` matched 4, and shipped modal-rifle firing regression matched 1, all passed. Foundation/AI formatting and whitespace checks passed. Integrator checked the extracted predicate against the prior AI predicate and confirmed no per-tick resolution or allocation was added. The mod-wide availability pass must call this helper next.

- Task 2 validation preparation: moved existing entity defense/mode/guard checks unchanged from `runtime/types.rs` into `runtime/entity_checks.rs`; existing types re-exports preserve mod-init and test consumers. Integrator compared extracted bodies against HEAD, ignoring only formatting and required helper visibility. `runtime::types::` filter matched 5, all passed. `cargo check --offline -p postretro-scripting-core`, scripting-core fmt check and diff whitespace passed. No new graph/weapon validation rule is implemented by this move.

## Usage pause — 2026-12-14

- User's 5-hour floor reached: tool reported 4% remaining. Reset reported as 2026-12-14 14:22 PST. Paused after completed checks and this commit; status remains approved, with no owner decision block. On resume first read usage and disk, then resume unfinished task 2. No Cargo process or worker remains active. No reset credit redeemed.
- Completed: task 1 shared request/deploy-clamp extraction; task 3 component timer/raise/cancel entries and local-pawn parity; task 2 behavior-preserving preparations (row-selection module, foundation fireability resolver already used by AI binding, mod-wide entity-check module). Latest disk: 22 GiB free, separate worktree target, incremental disabled.
- Next: implement availability skip for direct/wildcard/queued/selector/whole initial descents, next-decide active own-action/mark exit and turn cleanup; no-equipment one-wieldable/built-in validation and matching per-mode rest/initial checks in the mod-wide pass, including staged post-deferral validation. Record rest ways out during lowering so synthetic breakOn rows never falsely provide an escape; lowering currently still has only its structural rest check. Migrate all named two-weapon regressions together, preserving muzzle/cover assertions. The foundation resolver and extracted modules are ready for these consumers.
- Task 4 requires both tasks 2 and 3 despite task 3 running first. Carried components, sets/gear SDK, equip/wield queues, replication, reload exceptions, fixtures, docs, capacity run, review-panel and final preflight are still pending. No feature acceptance row or manual proof has been declared passed.
- Temporary switch-spike and projectile-resolver generator scripts in `/private/tmp` have been applied; committed source/proof and this plan contain the resumption state. No task state depends on those scripts or the earlier temporary plan/generator.

## Owner measurement hold

- Owner cleared the measurement hold in chat: measurement done; resume E10 and builds/tests authorized. Prior hold and draft handoff are retained below for history.
- Task 2 AI runtime worker was reactivated for source work only, then instructed to stop at a safe boundary immediately after this steering. Integrator initially observed a clean worktree; the worker’s final handoff then reported an uncommitted, incomplete runtime draft in `crates/ai/src/graph_eval/availability.rs` (new), `graph_eval/transitions.rs`, `graph_eval.rs`, `brain_programs/projectile_attacks.rs` and `attack_turns/lifecycle.rs`. It adds bound availability/whole-descent/action/mark helpers, row and selector skips, next-decide active fallback and turn cleanup. Worker self-check reports no per-tick allocation or descriptor resolution and a passing whitespace check. No Cargo, rustfmt, bake, fixture/test migration or compilation proof was performed. Preserve this draft; after the hold clears, review it and finish fixtures, descriptor literal migrations and focused regressions before building. No completed task or new acceptance proof is claimed. The first unfinished task remains task 2.
- The automatic-resume preference above applies to future usage-floor pauses. This measurement hold is owner-controlled and has no resume timer.

## Task 2 completion

- Runtime availability uses the shared foundation mode resolver at bind time. Direct/wildcard/queued rows, selector fallthrough and whole initial descents skip unavailable own attacks/marks before turn requests or attack recording. An unavailable active own action or mark leaves on the next decide, releasing stale turns; selector policy never evicts its enclosing activity. Contact attacks remain available. The hot-path regression measured zero new allocations.
- Mesh-local built-in detection and the one-wieldable rule now apply without equipment. The no-equipment mod-wide pass validates root/nested initial descents and reached rest exits. Lowering retains authored `restExits` separately from generated `breakOn` rows; the strict root reader and nested envelope round-trip it, and authoring rejects the reserved key. Wildcard same-pose and unenterable ancestor exits do not excuse a stuck rest.
- Initial mod-init checks run before stores change. Staged reload checks run after visual deferral and retained-descriptor union construction, before refresh/live writes. Three integration tests exercise both VMs: initial rejection preserves store state, staged mode rejection preserves descriptor generation/stores/deferred state, and a retained base projectile allows an otherwise unavailable raw incoming graph to commit.
- Migrated both two-rifle muzzle fixtures to one held rifle plus a built-in second rifle with an equivalent synthetic animated body muzzle. Preserved the five existing muzzle assertions; added nine sampled clip/time equivalence checks. Migrated the independent shipped graph oracle by hand (authored exit order and duplicate exits preserved), the no-max-range queue fixture to a real 1 m projectile weapon against its unchanged 9 m target, and the composer/twin-VM mount regressions. Added default metadata to every affected Rust envelope literal.
- Proof: scripting-core `npc_availability` matched 9, `behavior_lowering` 40, mounts 10 and existing staged preflight 1, all passed. Broader scripting-core lib: 1,207 passed. AI lib: 669 passed, 4 pre-existing ignored, including the new availability and animated-muzzle tests. Sim `npc_mounts` matched 16, all passed. `cargo check --offline --tests` passed for foundation, entities, scripting-core, sim, AI, netcode, physics and engine. Formatting and diff whitespace passed. No full workspace suite or preflight was run.
- Worker self-checked its runtime/fixture changes, then fixed the concrete compile/fixture failures and repeated its accuracy/completeness check. Integrator reviewed the shared load/runtime predicate, initial-descent and selector ownership rules, next-decide turn cleanup, lowering-only provenance, post-deferral ordering, fixture invariants and literal migrations before accepting the passing results. No whole-feature Acceptance or manual proof is claimed.
- Next: task 4 (tasks 1–3 complete). Measurement hold is cleared. Usage at the end of task 2 is recorded by the commit-time tool check; last disk check: 46 GiB free. The original checkout and its unrelated E26 work remain untouched.

## Task 4 preparation

- Moved the existing component attach/mesh materialization and placement-policy helpers from oversized `data_archetype.rs` into the focused `data_archetype/materialize.rs` (364 lines), retaining parent import paths. The worker compared moved bodies with HEAD, allowing only visibility and module-path changes, checked retained spawn/body-frame/test code was unchanged and self-checked accuracy/completeness. Integrator reviewed the parent paths and removed a newly test-only import warning.
- Moved existing Luau raw behavior/handle/sound validation and selector-container normalization from oversized `lua/entity.rs` into `lua/behavior.rs`. Integrator compared both extracted blocks byte-for-byte before formatting, allowing only required helper visibility; entity conversion now stays below the source-size threshold. No equipment fields, parsing or spawn behavior changed in either extraction.
- Proof: scripting-core `behavior` matched 64, sim `--features dev-tools` data-archetype tests matched 75, entity-spawner 4 and host-replicated 11; all passed. Sim `cargo check --offline --tests --features dev-tools` passed. Formatting/diff whitespace passed. Final warning cleanup is an import annotation only and is checked again before commit. Disk: 46 GiB free.
- An unreferenced, uncompiled draft at `crates/entities/src/registry/npc_equipment.rs` is deliberately excluded from this preparation commit. Next wire and test that storage module; it owns carried identities/capacity overrides, revision and original selection inputs, with no selected-set identity or weapon-resource state. Descriptor models/validation, settled-death query, seeded selection and spawn/layer integration remain task 4 work.

## Task 4 carried-storage checkpoint

- `registry/npc_equipment.rs` is now wired into the registry. `NpcEquipmentItems` owns authored-order carried weapon names, the wielded name, worn gear and capacity overrides (`BTreeMap<String, f64>`). `NpcEquipmentSpawn` retains the original draw seed, authored key and optional source-spawner id solely for spawn-rule reload exceptions. It never stores the resolved/drawn set; attack gates, guards and wire must read current items, never that provenance. Per-weapon resource state remains outside the registry in AI controllers. No new Inventory, weapon entity or component-wire discriminant was introduced.
- Registry install checks generational liveness. Current items are immutable through readers and change through registry replacement; the revision advances only for changed items (or a new install), with original selection inputs preserved by item replacement. Despawn and level unload remove entries; recycled slots start without equipment. Future switch/request bookkeeping belongs in this module, with explicit revision changes at availability boundaries.
- Proof: entities `npc_equipment_storage` matched 4, all passed: no Inventory/item entities; changed/unchanged revisions and retained selection inputs; stale-id/slot-reuse isolation; level-unload cleanup. Entities `cargo check --offline --tests`, formatting and diff whitespace passed. Integrator self-checked the single ownership authority, public exports, registry lifetime hooks, absence of set/resource duplication and change-only revision behavior. This is a completed storage slice of task 4, not completion of task 4 or a whole-feature AC.
- The earlier unreferenced draft is now integrated and tested. Next: settled-death helper aligned with the health sweep latch; Rust descriptor models and twin parsing/validation; shared per-set/per-wielded availability checks; seeded placement/spawner selection before attach; spawn wield/layer overrides. No equipment authoring or materialization is active yet.

## Task 4 settlement checkpoint

- Added `EntityRegistry::npc_death_has_settled`. Health-bearing NPCs must be dead under the existing life-state/stateless predicate and have the death sweep's `death_handled` latch. This keeps a death-tick switch eligible until the sweep, and keeps delayed-down living zero-health and down states unsettled. Entering a living/down state from a corpse clears the existing latch, so raising stops reporting settlement. Player pawns are excluded even if they also have a brain.
- Meaning-preserving edge clarification: an explicitly declared corpse without a Health component has no health-sweep latch; its corpse body is settled directly. The health sweep only visits Health components, while the Decision defines a corpse life state as death. No health-bearing timing or owner Decision changed.
- Proof: sim `--features dev-tools npc_equipment_settled_death` matched 4, all passed through the real sweep: stateless before/after sweep; living zero/down/corpse/raise; positive-health corpse plus player exclusion; healthless explicit corpse. Integrator checked the helper against sweep collection/latching and life-state revival, and confirmed this query does not cancel or change controllers yet. Formatting/diff whitespace passed; disk 46 GiB free.
- Next is normalized descriptor types/local validation, then the actual entity field, twin bridges and mod-wide/per-set graph checks. An unreferenced draft exists at `data_descriptors/types/equipment.rs`; it is not exported, compiled or accepted as proof yet. It keeps capacity overrides/weights as finite f64 authoring values; do not reject overrides using the health base-parameter ceiling. Runtime finite-float conversion must stay at the application boundary. Spawn selection/materialization, layer application and switch integration remain pending.

## Task 4 normalized-descriptor checkpoint

- Added/exported `EquipmentSetDescriptor`, `EquipmentEntryDescriptor` and `EquipmentLayerOverride` in `entities/data_descriptors/types/equipment.rs`. These are normalized identity names; VM handle lowering and the entity's `equipment` field are not wired yet. Set body comparison retains the declaration, before unresolved weapons are omitted from effective carry lists, so missing descriptors cannot hide a same-name body mismatch. Weights belong to per-archetype entries, not set bodies.
- Local validation covers nonempty/unique choice lists, finite nonnegative weights and a nonzero total, duplicate weapons/gear/layers, unlisted `wield`, declared literal base layers and finite nonnegative capacity overrides. The serde schema is closed at entry/set/layer boundaries. Empty bundles are valid; weapons/gear/layers default empty and weight defaults to one. Set/gear handle identity validation and global weapon/gear resolution remain bridge/mod-pass responsibilities.
- Shared-body validation accepts one identical set across archetypes with different choice weights and rejects different weapon/wield/gear/layer bodies, naming the set and both archetypes. No live/runtime call is claimed yet.
- Proof: entities `npc_equipment_schema` matched 8, all passed; `cargo check --offline -p postretro-entities --tests`, formatting and diff whitespace passed. Tests include native NaN/infinity/negative inputs, all-zero weights, closed keys, expression/undeclared/duplicate layer errors and a finite capacity above the base-layer parameter ceiling. Integrator self-checked the owner diagnostic paths, preserved weapon ordering and raw declared identities, f64 finite checks, layer-handle identity matching and choice-weight exclusion from set bodies.
- The prior descriptor draft is now exported/tested. Next is the actual entity descriptor field plus all Rust literal migrations, shared identity-handle lowering and twin VM bridges (including empty Luau containers and warn/drop without behavior), mod-wide set/gear validation and per-set/per-wielded graph checks, seeded selection before attach and spawn/layer application. Equipment authoring is still inactive. Task 4 remains in progress; no whole-feature AC is marked passed.

## Task 4 weighted-selection checkpoint

- Added `equipment_draw_index(seed, weights)` in foundation and the independent Equipment behavior-draw stream. It draws once at counter zero, excludes zero weights, and normalizes finite f64 weights by their maximum before summing to avoid overflow. It allocates nothing and consumes no activity/hold counters. Invalid/empty/all-zero lists return None; descriptor validation owns load diagnostics.
- Expanded host-only behavior counters to three. A prefix-preserving deserializer zero-fills newly introduced streams, retaining old two-counter host brain state and rejecting more counters than known streams. Existing activity/hold stream ids and draw arithmetic are unchanged. No wire component/version change is involved.
- Proof: foundation `behavior_draws` matched 9, all passed (4 new equipment tests plus 5 existing draw tests); foundation `cargo check --offline --tests`, formatting and diff whitespace passed. New cases include 1,000-draw zero/weight/extreme-value and reverse-order checks, independent streams and old/new host-state round-trip. Integrator self-checked overflow/zero handling, stable stream ids/counter migration and absence of allocation or mutation of entry counters; a test-only unnecessary clone was replaced by a Copy assignment before commit.
- Placement/spawner callers are not integrated yet. They must compute the final authored/spawner salt before attachment and use this helper with that instance's behavior seed. The table keeps original seed/key/spawner provenance for reload additions. Task 4 remains in progress.
