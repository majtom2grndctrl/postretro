# E16--persistent-firing-modes — plan of record

mode: resumable
status: approved
read at: f3fccfc6

No source file changed between the brief's `read at` (56d149ae) and f3fccfc6; every symbol cited by Decisions and Path was re-read at f3fccfc6. No Decision premise is false.

## Corrections
- Decision "Each activation captures what its mode contributes", clarification preserving its meaning: `ActivationCursor` is POD and `WieldableState` relies on `Copy`, so the capture is the start's mode index (`ActivationCursor.mode`) into the instance's installed mode table (`WeaponComponent.attack_modes`, `WeaponActivationPrograms.modes`), not shared action handles. Every replacement of that table (`refresh_from_descriptor`, `apply_net_wieldable_tuning`) cancels execution first, so the index names the action, reach scale, damage type, projectile and splash the start resolved for the execution's life; a selection changes only `applied_mode` and never retargets it. NPC starts set `applied_mode` from the attack's mode immediately before the start, so no NPC selection persists between attacks.
- Path, Owner convergence: `press_stamped_mid_burst_waits_until_the_late_bursts_clock_reaches_it` sits in `command_queue/press_edges.rs`, not `activation_admission.rs`; it delivers the press at resolution index 3, several resolutions after its tick resolved. Planning unchanged.
- Path, Owner convergence: owner-private slot values are `f32` (`SlotValue`, `WireSlotValue`); a correlated sample is `[slot, value]`. An interned mode number fits; a host instance id or client tick does not fit exactly past 2^24. Planning around it by acknowledging selections with a reliable owner-addressed Input-channel message carrying the latest processed selection client tick, modeled on `SwitchAccepted`, and by carrying each slot's host instance id and applied mode in host tuning beside the slot's wieldable data, excluded from `net_wieldable_gameplay_matches` so a mode change never retunes or cancels (O17).
- Path, Damage type: `WieldableTuningPayload::weapon_descriptor()` sets `damage_type: None`; the payload carries no damage type, because hits type on the host. A mode's damage type likewise stays out of the payload. The owner's capture still records the mode's type, unused for hits on a client.
- Path, Intake: reload is a level on the wire (`InputCommand.reload`), not a latched edge; use and drop latch through `GameplayInputLatch` (`input/latch.rs`) and ride `WireMovementInput`. Selector presses latch through `GameplayInputLatch` and ride the press lane with use and drop, retained at 64 (`MAX_RETAINED_PRESSES`); the reload lane is uncapped and stays out of scope.
- Path, Capture: recovery is written on every non-rejected shot verdict, dry fire included (`execution.rs:392-394`), not only accepted shots. The switch hold already sits beside recovery, so planning is unchanged.
- Path, Capture: `VaultSparedCharges::of_pawn` (`pawn_gate.rs:140-161`) reads no cursor; it walks every inventory slot's lane actions. It reads each slot's mode-resolved actions through the seam. `vault_spares_activation` and the HUD charge fraction (`ui_proxy.rs:190`) read the cursor lane, and read the capture.
- Path, Capture: the host activation ledger already receives the sim-admitted program (`host_activations.rs:403-410`), and the client validates no ordinals (`client_weapon/reconcile.rs`). With the capture, `advance.program` is the captured program; no lane re-resolution remains.
- Path, Capture: `WeaponActivationCheckpoint` (AI dry run, traps) captures cursor state but not the `*_held_over_gate` fields. The capture lives in the cursor state, so the checkpoint keeps it.
- Research, Drop: `acquire_wieldable` lives in `wieldable_inventory.rs` (`acquire_wieldable_at`) and clears nothing; drop clears latches and gate holds after a successful drop (`touch.rs:371-385`). The switch hold clears there.
- Research, Lifecycle: `sweep_deaths` cancels owned activations only when the pawn can no longer fire. Consistent with death keeping the mode.
- Stat seam: `refresh_from_descriptor` (`weapon.rs:530-565`) refreshes neither `damage_type` nor `descriptor_identity`. Damage type now feeds the mode fallback through the seam, so refresh installs the weapon's damage type with the mode table; `descriptor_identity` stays as is.
- Stat seam, raw-reader inventory: beyond Path's list, `apply_net_wieldable_tuning`'s compare and writes (`net_descriptor.rs:432-508`) and the host payload build (`netcode/src/lib.rs:1982-1998`) read raw lane actions and projectile fields. Both are host tuning, which the grep gate exempts; they gain the mode table instead.
- Sounds: `WeaponSounds` has no raise, lower or switch key, and no switch cue exists. `sounds.modeSelect` is a new key; the owner cue follows the owner-local precedent `sound_events/client_reload.rs`.
- Commands: `derived_relevance` (`input/relevance.rs:61`) matches exhaustively, so the twelve commands join it. `engine_defaults_bind_every_gameplay_command_but_pad_wieldable_slots` (`defaults_tests.rs:291`) requires a keyboard default for every gameplay command and a gamepad default for all but `select_wieldable_*`; the delegated bindings below amend its exemption list.
- Content: a fifth NPC weapon, `enemy_rifle` (10 damage, 12 m, hold, 1 shot, 750 ms), is the projectile traps' single shot; no attack names it. It stays as is. Today's damage differences ride descriptor `damage`, not shot scales.
- Size flags: also past the threshold where this adds code: `crates/sim/src/weapon/mod.rs` (4020 lines; source to ~1224), `crates/netcode/src/lib.rs` (8794), `crates/netcode/src/state_slots.rs` (5058), `crates/netcode/src/seat.rs` (2641), `crates/net/src/wire.rs` (4844). Path's split rule applies to each: split a cohesive block in its own behavior-preserving commit where this adds one.

## Delegated answers
- Canonical names and defaults — chosen so no retired name survives and the trap rifle keeps its behavior:
  - Modal rifle `squad_rifle`: the weapon's own primary is today's long shot (10 damage, 20 m, `hold`, one shot, 750 ms); modes `rifleBurst` (default; `press`, three shots 120 ms apart, 1000 ms recovery, step damage scale 0.6, `rangeScale` 0.6 → 6 damage, 12 m) and `rifleLong` (label only). Today's numbers hold within f32 tolerance.
  - Modal cannon `arm_cannon`, the single-shot cannon becoming the modal one: own primary today's single shot (14, 20 m, `press`, 1500 ms); modes `cannonBurst` (default; three shots 150 ms apart, 1200 ms, damage scale 8/14, `rangeScale` 0.7) and `cannonShot` (label only).
  - Elemental rifle `elemental_rifle`: weapon damage type shock, so `dev_weapons_name_their_damage_types` holds; modes `shockMode` (default) and `corrosiveMode`, each with its damage type. No secondary.
  - Dev selector rifle `selector_rifle`: modes `semi` (default), `burst`, `auto`, `bolt`; `secondary: attackMode.cycle()`, `modeSwitchMs` 250, `sounds.modeSelect`. `bolt` reuses an existing dev projectile weapon's `projectile` and `splash` values, picked at build.
  - Reason: mode names are game-wide, so each gun's differently tuned burst gets its own name; `enemy_rifle` stays the trap's single shot.
- Engine default bindings: `cycle_attack_mode_next` KeyN and gamepad right shoulder (`RightTrigger`, gameplay-free); `cycle_attack_mode_previous` KeyM, no gamepad default; `select_attack_mode_1`…`_10` unbound on both classes. Every number row and d-pad direction is taken, so index commands are game choices (`configureCommand`); the defaults test exempts `select_attack_mode_*` on both classes and `cycle_attack_mode_previous` on gamepad. None conflicts with the example's KeyT, KeyV, KeyB, `dpad_left`, `dpad_down`.
- HUD facts: `player.weapon.mode` (String, mode name, empty with none), `player.weapon.modeIndex` (Number, 1-based, 0 with none), `player.weapon.modeLabel` (String). Projectile class for a mode's projectile: `projectile:<weapon>#<mode>`; `#` is outside both the mode-name and canonical-name alphabets.
- Versions: `WIRE_VERSION` 46 → 47 once for the branch (selection press, owner acknowledgement, `CarriedLoadoutWire` per-slot mode, projectile class). `TUNING_PAYLOAD_EPOCH` 19 → 20 (modes, routes, `modeSwitchMs`, interning table, per-slot instance and mode). The new owner-private per-player slot changes the state-schema fingerprint. `SNAPSHOT_VERSION` stays 29 unless the acknowledgement lands on the snapshot record. The character save's `LoadoutRecord` gains an optional per-slot mode name with a serde default, so `CURRENT_SAVE_VERSION` stays 1; a save without one restores the default with one warning, as Decisions require.

## AC-to-proof

Rows numbered by Acceptance section: A Authoring, I Input composition, P Apply on press and delay, C Captured execution, L Instance lifetime, N Co-op convergence, V Per-player value and presentation, E NPC attacks, F First consumers, B Bounds and delivery, M Manual. Test names are proposed; each lands with its task.

| AC | Proof | Status |
|---|---|---|
| A1 surface installs TS + Luau, every rejection with field path, equal decls merge, inert routes, string `weapon` fails | `attack_mode_surface_example_lowers_identically_in_both_runtimes`, `attack_mode_validation_*` fixtures (scripting-core) | achievable as stated |
| A2 shared mode at two indices scales each weapon's bases; `is` true on either; step × mode reach | `shared_mode_scales_each_weapons_own_bases` (sim), `step_range_scale_composes_with_mode_reach` | achievable as stated |
| A3 resolved stats carry the applied mode; NPC resolution equal; raw-reader grep gate | `effective_stats_resolve_the_applied_mode` (entities), `npc_attack_resolution_matches_instance_resolution` (ai), `no_raw_weapon_reader_outside_the_stat_seam` (source-scan test) | achievable as stated |
| A4 mode damage type reaches hitscan, projectile, splash; status applies; NPC | `mode_damage_type_types_every_hit_kind`, `npc_attack_mode_deals_its_damage_type` | achievable as stated |
| A5 mode projectile from hitscan weapon; replaces on projectile weapon; NPC | `projectile_mode_fires_its_projectile_from_a_hitscan_weapon`, `npc_attack_mode_fires_its_projectile` | achievable as stated |
| A6 projectile mode grows no bloom; hitscan mode keeps its bloom, host and owner | `projectile_mode_shots_leave_hitscan_bloom_untouched` (sim, host and predicted paths) | achievable as stated |
| I1 command relevance, no wheel default, wrap, index reach, inert misses, configureCommand rebind | `mode_command_relevance_follows_mode_counts` (postretro input), `mode_cycle_wraps_both_ways`, `index_selection_ignores_missing_index` | achievable as stated |
| I2 no-op selector on a fresh-primary tick fires the shot, host and owner | `inert_selector_press_leaves_the_fresh_shot` (sim, local and remote paths) | achievable as stated |
| I3 alt-fire held through a cycle into a hold secondary stays inert | `held_selector_stays_inert_after_selecting` | achievable as stated |
| I4 life-state gating; vault does not block | `selection_needs_a_fire_capable_life_state` | achievable as stated |
| I5 O22 host applies after downing | `host_applies_selection_after_downing_behind_a_burst` (netcode harness) | achievable as stated |
| I6 O14 vault replay never reselects | `vault_replay_never_repeats_a_selection` | achievable as stated |
| I7 O21 held alt-fire through a switch | `held_selector_stays_inert_across_a_switch` | achievable as stated |
| I8 O15 several selector inputs on one tick; none sends nothing | `one_tick_selector_inputs_resolve_to_one_mode` (postretro input + sim) | achievable as stated |
| I9 client relevance follows host tuning, incl. mode-only route | `mode_relevance_follows_host_tuning` (postretro app/bindings) | achievable as stated |
| I10 example `configureCommand` entries bind as stated, TS + Luau | `attack_mode_example_bindings_resolve_as_commented` (postretro input) | achievable as stated |
| P1 apply in every weapon state; consecutive steps; resources untouched; with reload or cancel | `selection_applies_in_every_weapon_state` (sim) | achievable as stated |
| P2 O3 held trigger: hold mode starts, press mode waits | `selection_precedes_the_ticks_start_decision` (local + remote) | achievable as stated |
| P3 O4 selection on a switch tick and while lowering | `selection_on_a_switch_tick_changes_the_firing_instance` | achievable as stated |
| P4 `modeSwitchMs` hold beside recovery | `switch_hold_sits_beside_recovery` | achievable as stated |
| P5 O11, O12 sub-tick delay; second selection re-holds | `sub_tick_switch_delay_holds_one_tick`, `second_selection_extends_the_hold` | achievable as stated |
| P6 O13 late host apply holds to the same tick | `late_applied_selection_holds_to_the_press_tick` (netcode harness) | achievable as stated |
| P7 O18 drop clears the hold for the next holder | `drop_clears_the_switch_hold` (sim + netcode harness) | achievable as stated |
| C1 burst and charge keep their capture; projectile in flight keeps its mode; secondary-only mode; correction | `live_execution_keeps_its_captured_mode` (sim), `correction_cancels_without_replay` (postretro client_weapon) | achievable as stated |
| C2 reach applied once, player and NPC; O23 due burst shot keeps the started mode | `mode_reach_scale_applies_once`, `due_shot_keeps_the_started_modes_contribution` | achievable as stated |
| L1 independent instances; lifetime policy; serialized executions never resume | `selection_belongs_to_the_instance` (sim), `restored_weapon_never_resumes_execution` (entities) | achievable as stated |
| L2 O5 selection and drop on one tick | `selection_and_drop_on_one_tick_carry_the_mode` (sim + netcode harness) | achievable as stated |
| L3 client picks up a non-default-mode weapon into a holstered slot | `client_acquired_weapon_fires_its_host_mode` (netcode harness) | achievable as stated |
| L4 O16 drop and same-weapon pickup in one tick | `same_canonical_reacquire_adopts_the_picked_up_mode` (netcode harness) | achievable as stated |
| L5 join seed, level transition, checkpoint carry a holstered mode to a client | `carried_mode_reaches_a_client_holstered_slot` (netcode harness) | achievable as stated |
| L6 carry paths, character save round-trip, fallback warnings, reordered modes | `carried_mode_survives_every_carry_path`, `unlisted_carried_mode_falls_back_with_one_warning` (netcode seat, save_files) | achievable as stated |
| L7 O6, O20 unapplied selection at carry; exit-tick selection carried | `unapplied_selection_yields_to_the_carried_mode` (netcode harness) | achievable as stated |
| L8 trap fires the weapon's default mode | `trap_fires_its_weapons_default_mode` (sim traps) | achievable as stated |
| N1 co-op convergence matrix (rapid select→fire, burst, charge O7, several, held behind, duplicate, ignored, repair, re-materialization, differing content, wrap, session replacement) | `mode_convergence_*` suite (netcode harness) | achievable as stated |
| N2 O1 late burst never rewinds owner | `late_applied_selection_never_rewinds_the_owner` | achievable as stated |
| N3 O2 delayed switch never leaks a mode | `switch_under_delay_keeps_each_weapons_mode` | achievable as stated |
| N4 O17 tuning resends keep the owner's prediction | `tuning_resend_keeps_the_predicted_mode` | achievable as stated |
| N5 observers see a mode's projectile presentation | `remote_projectile_presents_its_modes_projectile` (netcode presentation) | achievable as stated |
| N6 select then start next tick under delay and cadence hold | `start_after_selection_fires_the_new_mode_under_delay` | achievable as stated |
| N7 O25 host start aim follows the mode's charge | `host_start_aim_follows_the_modes_charge` (postretro host_activations) | achievable as stated |
| N8 O26 refused projectile-mode shot gets the prompt correction | `refused_projectile_mode_shot_is_corrected_promptly` (sim remote + netcode) | achievable as stated |
| V1 per-player value; `becomes` fires once per changing player; unlisted mode fails install | `attack_mode_condition_fires_for_the_changing_player` (sim player_events) | achievable as stated |
| V2 O9 repoint semantics; empty hand and modeless read false | `attack_mode_value_follows_the_repoint` | achievable as stated |
| V3 O19 hot reload keeps numbers; joiner selects correctly | `interned_mode_numbers_survive_hot_reload`, `late_joiner_selects_through_host_numbers` | achievable as stated |
| V4 O27 reload removes the applied mode; pending selection still applies | `reload_removing_the_applied_mode_falls_back_on_both` (netcode harness) | achievable as stated |
| V5 HUD facts follow the active weapon; dev HUD shows the label | `hud_mode_facts_follow_the_active_instance` (sim ui_proxy), `dev_hud_reads_the_mode_label` (content HUD script test) | achievable as stated |
| V6 one owner cue per applied change; none for observers or acknowledgement | `mode_select_cue_plays_once_for_the_owner` (postretro sound_events) | achievable as stated |
| E1 NPC attack fires its mode; reach gate scales both ways | `npc_attack_fires_its_mode`, `npc_reach_gate_reads_the_mode_scale` (ai) | achievable as stated |
| E2 scaled range hits just inside; `longshot` reaches 20 m | `npc_mode_shot_flies_the_scaled_range` | achievable as stated |
| E3 O24 every burst shot keeps the attack's mode | `npc_burst_keeps_its_attacks_mode_to_the_last_shot` | achievable as stated |
| E4 two modes share resource and recovery; omitted mode fires default | `npc_attacks_in_two_modes_share_one_recovery` | achievable as stated |
| E5 O8 request in another mode waits for the burst | `npc_request_waits_for_the_same_weapons_burst` | achievable as stated |
| E6 charged mode releases at its own full charge | `npc_charge_release_reads_the_modes_program` | achievable as stated |
| E7 no cue, no hold for NPC starts; whiff cools by the mode's recovery | `npc_start_plays_no_cue_and_skips_the_hold`, `npc_whiff_cools_by_the_modes_recovery` | achievable as stated |
| F1 limitator, rifle squads, arm-cannon mutant on one modal gun with today's numbers; one mount entry | `clip_timed_shipped_tests` migrated, `modal_npc_guns_keep_todays_numbers`, `weapon_mount_content_tests` migrated | achievable as stated |
| F2 elemental rifle modes deal today's damage and types, TS + Luau fixture | `e16_content_tests` migrated, Luau fixture test | achievable as stated |
| F3 dev selector rifle cycles four modes on alt-fire | `selector_rifle_cycles_its_modes_on_alt_fire` (content test) | achievable as stated |
| F4 retired names and `FireMode` grep gate | `retired_weapon_names_stay_retired` (source-scan test; plans exempt) | achievable as stated |
| B1 O10 overflow converges within a round trip | `selection_overflow_converges_on_the_next_press` (netcode press_edges + harness) | achievable as stated |
| B2 boundary-size fixtures; render-only frames; SDK types, docs, contracts ship; docs commands run from a bundle | `attack_mode_boundary_fixtures`, `render_only_frames_advance_no_selection`, `cargo run -p xtask -- sdk-check` | achievable as stated |
| M1 conditioned-link co-op playtest at 150 ms RTT | owner, in-engine | manual |
| M2 NPC sighting, long-shot and burst pacing re-tune on a dev map | owner, in-engine | manual |

## Tasks

Each task lands as its own commit with this plan's row update. A file this extends past the size threshold first takes a behavior-preserving split in its own commit.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Thin slice, falsifying the capture seam. Rust only: `AttackModeDescriptor` (name, label, primary/secondary overrides, `rangeScale`, damage type, projectile, splash) and weapon `modes`/`defaultMode`/`modeSwitchMs` with validation; `WeaponComponent` applied mode; `EffectiveStats` gains `secondary` and resolves the applied mode over the base; the start captures the resolved action, compiled program and mode contribution in the cursor state, and execution reads only the capture. Proven by a single-player test helper that changes mode mid-burst and mid-charge, and one limitator-shaped NPC attack carrying a mode name (`AttackParams.mode`). Retire `FireMode`. | integrating executor | — | done: `weapon::attack_mode_tests` (8), `attack_mode::tests` (4, foundation), `npc_attack_fires_its_named_mode_and_its_reach` (ai); foundation, entities, combat-model, ai, sim, scripting-core lib suites green |
| 2 | Stat seam routing: every raw reader in the inventory (`freeze_weapon_shot`, `action_program`/`action_descriptor`, bloom gate, remote start gates, host `action_charges`, trap refusal and component, vault spared charges, HUD charge fraction, `refresh_from_descriptor` damage type) reads `effective()` or the capture; `resolve_activation_shot_owned` resolves the mode once (O23); mode damage type, projectile and splash reach every hit; source-scan grep gate. | integrating executor | 1 | |
| 3 | NPC attacks: per-(attack, mode) resolution in `resolve_projectile_attacks` (a hitscan weapon's projectile mode resolves), reach gate and whiff cooldown from the mode, start resolves the attack's mode, a request on the same weapon's live burst waits (O8), charge release from the captured program, no cue or hold. | integrating executor | 2 | |
| 4 | Authoring surface: TS and Luau `defineAttackMode`, binding-name sugar, `attackMode.cycle()`/`select(m)` as a closed secondary-route variant in the Rust descriptor, `defineAttack` `weapon` handle and `mode`, inert-route install rules, every field-path rejection, SDK types. `attackMode.is` lowers once task 6 lands. | delegable worker (SDK + descriptor validation), integrated by the executor | 1 | |
| 5 | Single-player selection: the twelve commands (`Command`, `COMMAND_IDS`, defaults, relevance from mode counts and routes, defaults-test exemptions); `GameplayInputLatch` selector presses resolving to one resulting mode per tick (O15); weapon stage applies selection before the start decision, consumes the command's fresh starts, keeps held selectors inert, never replays over a vault, gates on `Fire`; `modeSwitchMs` hold stamped in client ticks, cleared on drop; owner `modeSelect` cue; HUD facts and dev HUD label. | integrating executor | 2, 4 | |
| 6 | Interning and the per-player value: game-wide append-only mode numbers, IR binding for `attackMode.is`, owner-private per-player slot through `player_slot_value`, repair on admission and resume, hot-reload stability, unlisted-mode install failure. | integrating executor | 4, 5 | |
| 7 | Co-op: selection press on the press lane carrying the resulting interned mode (bounded 64); host applies to the instance wielded at the client tick whatever the life state; owner acknowledgement by latest processed selection tick; tuning carries modes, routes, `modeSwitchMs`, the interning table, and per-slot host instance and applied mode outside the gameplay compare; client adopts only on instance change; host start aim and refused-projectile correction judged by mode (O25, O26); projectile class `projectile:<weapon>#<mode>` through presentation, asset enrolment, ghost opt-in and impact light; version bumps. | integrating executor | 5, 6 | |
| 8 | Carry and lifetime: per-slot mode name in `CarriedState`, `carried_fields`, `harvest_pawn`, `CarriedLoadoutWire`, the join-seed check and `LoadoutRecord`; inventory composition restores it with the one-warning fallback; hot replacement keeps a still-listed mode; participation changes drop pending owner selections (O6, O20). | integrating executor | 7 | |
| 9 | Content migration: `squad_rifle`, modal `arm_cannon`, `elemental_rifle`, `selector_rifle`; limitator, rifle squads, cannon brute, mounts-surface TS and Luau, damage-triangle, `start-script.ts`, the `e16-luau-mod` fixture and every test call site; retired-name grep gate. | delegable worker, integrated by the executor | 3, 4, 5 | |
| 10 | Delivery: boundary-size fixtures, render-only-frame proof, author docs in `docs/` (including hiding mode commands in an NPC-only game), regenerated SDK types, `sdk-check`. | delegable worker for docs; executor runs gates | 8, 9 | |
