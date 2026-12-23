# viewmodel-motion-layer — plan of record

mode: resumable
status: done
read at: d4144a6a
branch: claude/busy-cori-dag7gr

Every source symbol Decisions and Path cite was re-read at `d4144a6a`. No Decision premise is false, and no Acceptance row needs restatement. Row numbers below count the brief's Acceptance rows in order: 1–46 automated, 47–51 manual.

## Corrections

- "The archetype fallback is the client's window before the inventory exists" → it also fires on a client whenever the active weapon has no `viewmodel` (`local_viewmodel_asset(..).or_else(..)` in `redraw`). It then draws the *host's* active weapon, which for a round trip after a switch is the previous one. The layer would raise that wrong model. Planning around it by letting the fallback draw only while the local inventory has no active weapon, so a client shows nothing for such a weapon, as a host does. This makes the brief's reading of the window true.
- "Weapon state on a client: reloading and shell loading from the host" → a client's `WeaponComponent` never enters `Reloading` or `ShellLoading`; only the replicated reload flag says so. Idle drift therefore reads the merged signal, never the component state alone.
- `reload_active` and `reload_progress` need the same slot test the reload sounds use: every projected field names the slot, that slot is active, and no switch is pending (`observe_client_weapon_edges`). The signal applies that whole test.
- Research, "each shell's old envelope is at 0 at the boundary" → only nearly. Progress drops within one tick, the presented timer trails by up to a tick, and an `easeOut` of 0 leaves the envelope full. The helper's rewind release covers the remainder, so no Decision changes.
- Research, "respawn changes the active weapon with no Raising" → respawn keeps the pawn, inventory and equip timers. The research lifecycle table and row 9 already say so.
- Research, "pickup auto-switch" → a pickup changes the active slot only when the inventory was empty. Same handling: any weight left releases.
- Host-side switches of a *remote* pawn never enter `Raising` (`host_switch_timing.rs`). Only the local pawn drives the layer, so nothing changes.
- The engine's UI meter projection does not fit the client reload dip: it needs two agreeing slopes, and shows the raw sample, which can step backwards, when they disagree. The layer keeps its own smoother (Delegated answers).
- Vault lower reuses `CycleWeight` → it cannot: that timing tolerates a small rewind as a step and releases over `easeOut`, both of which the camera pose needs. The vault lower uses the same `PresentedWeight` with a handover onto the climb's envelope, so the pose row is untouched.
- A connected client whose active weapon has a model but no tuning row for its slot drew the replicated archetype; under the gated fallback it draws nothing until the row arrives.
- Path, "not verified: that a shot event reaches the frame exactly once" → verified. A client's predicted shots enter at one place on forward ticks and drain once per frame; replay runs no weapon stage, and host answers only correct state or retract queued shots.
- Path, groups split across phases → the whole profile surface lands in one task: one validator, one SDK, typedef and fixture pass instead of two. The behaviour phases keep the brief's split.
- Clarification of rows 2 and 17: a weapon with `raiseMs` 0 is at rest on the frame it appears when no vault is lowering the weapon. If a vault held weight at that switch and the new weapon's shares differ or are `false`, the vault's weight moves to the new weapon's envelope over 0.1 s, never past the vault's end. Row 17 asks for no step there.
- Durations defaulting to 0 stop same-tick switches in fixtures that omit the fields. Known to assume one: `npc_equipment/priority_tests.rs`, `weapon_stage/mode_selection_tests.rs`, `conditioned_tests.rs` and `conditioned_tests/switch_order.rs`; likely also `client_switch_relay_test.rs`. Fixtures that mean an instant switch will author 0; assertions stay.

## Delegated answers

- Engine `lowered` pose and dev strengths — start from `research.md` §Default values: `up` −0.5, `pitch` −15. Dev content starts from the brief's example strengths, through `defaultViewmodelMotion`. Final values are the owner's at the playtest.
- Bound on stacked fire kicks — each shot adds the group's delta to a critically damped spring, and each axis is clamped to 1.5× one shot's delta. Clamping the state, not only the output, makes the return start as soon as fire stops.
- Client reload smoothing — a layer-owned clock starts on the host's reload edge and runs at the rate measured from the host's own samples. Its speed is nudged toward the newest sample and never goes backwards, so a sample changes speed, not position. `reload_ms` is never read. A flag that rises at progress 1.0 starts nothing.
- Look source — `apply_look` returns the yaw and pitch it actually applied, after sensitivity, the `Look` capability and the pitch clamp. Mover carry, teleport, respawn and host adoption write the camera elsewhere, so they are excluded by construction and nothing is subtracted.
- What a hot reload of a profile does to live weapons — the edit commits through the existing refresh, which re-applies every weapon descriptor and so cancels a charge or burst, as any committed reload does today. A lower or raise in progress keeps its timer. Narrowing that refresh is outside this brief.

## Design notes for a resuming session

- New code lives in `crates/postretro/src/viewmodel/` (asset lookup and transforms, moved from main.rs) with `viewmodel/motion/` for the layer: one module each for signals, switch weight, vault lower, reload dip, look lag, kick, idle drift and composition. The shared presented-weight helper lives in `view_feel/`. `frame_loop/mod.rs` gets the call only.
- Ran out or ended early: totals are zeroed in both cases, so the layer compares the last seen remaining time, or vault progress, with the ticks elapsed since. Exhausted means 0 with no release; anything else releases.
- The lower's last tick is never drawn: the repoint swaps the model in it. The weight therefore reaches 1 on the swap frame by at most that tick's share (about 0.03 at 150 ms and 60 Hz). Row 7's "does not step" is judged against one tick of motion.
- Vault weight follows progress through the path's end and reads `allow_fire`, not `vault_blocks_fire`: the gate can open a tick before the vault state ends.
- Kick springs hold an offset, not a weight, so a repoint keeps settling from what was presented (P9).
- The offset is one rigid camera-space transform. At rest the base transform is returned untouched, not multiplied by an identity, for bit equality.
- State clears where `view_feel_state` clears at level install, and on a pawn change. A descriptor refresh does not clear it (P3).
- Hot path: one evaluation per frame for one weapon. Fixed-size `Copy` state and profile, no per-frame allocation, no GPU work. An allocation-probe test covers it.
- Validation follows the `viewFeel.pose` block: a shared validator over a raw value tree, so arrays and inherited keys also reject. That tree needs a boolean variant for `false`.

## AC-to-proof

Test names are planned. "Conditioned" is the connected-client harness (`Fixture::with_switch_timing`).

| AC | Proof | Status | Result |
|---|---|---|---|
| 1 | `switch_weight_rises_and_falls_and_ends_at_zero_without_release` | achievable as stated | pass: `switch_weight_rises_and_falls_and_ends_at_zero_without_release` |
| 2 | `switch_weight_zero_durations_never_flicker` | achievable as stated | pass: `switch_weight_zero_durations_never_flicker` |
| 3 | `switch_weight_is_monotonic_across_tick_rates` | achievable as stated | pass: `switch_weight_is_monotonic_across_tick_rates` |
| 4 | `lower_starts_from_the_presented_weight` (raise, refusal, drop, vault ramp-out) | achievable as stated | pass: `lower_starts_from_the_presented_weight` |
| 5 | Conditioned: `retarget_leaves_the_weight_trajectory_unchanged` | achievable as stated | pass: `retarget_leaves_the_weight_trajectory_unchanged` |
| 6 | Conditioned refusal, mid-lower and mid-raise, varied `raiseMs` | achievable as stated | pass: `refused_switch_releases_the_lowered_weight_without_a_step`, `ended_switch_releases_the_presented_weight_over_a_tenth_of_a_second` |
| 7 | `repoint_keeps_weight_and_swaps_pose` | achievable as stated | pass: `repoint_keeps_weight_and_swaps_pose` |
| 8 | `drop_mid_switch_releases_the_weight` through real inventory release | achievable as stated | pass: `drop_mid_switch_releases_the_weight` |
| 9 | Level-install clear test; pawn-change unit test; respawn-mid-switch sim test | achievable as stated | pass: `level_install_returns_the_first_person_weapon_to_rest`, `change_of_followed_pawn_starts_from_rest`, `respawn_mid_switch_leaves_the_switch_and_its_weight_running` |
| 10 | `duration_refresh_mid_transition_moves_nothing` (hot reload and tuning install) | achievable as stated | pass: `duration_refresh_mid_transition_moves_nothing`, `tuning_install_of_new_durations_mid_transition_moves_nothing` |
| 11 | `vault_lowers_only_when_fire_is_blocked` | achievable as stated | pass: `vault_lowers_only_when_fire_is_blocked` |
| 12 | `vault_lowers_while_a_spared_charge_keeps_charging` | achievable as stated | pass: `vault_lowers_while_a_spared_charge_keeps_charging` |
| 13 | `vault_lowers_without_a_pose_row_or_view_feel` | achievable as stated | pass: `vault_lowers_without_a_pose_row_or_view_feel` |
| 14 | `vault_shares_halve_the_pose_row_unless_authored` | achievable as stated | pass: `vault_shares_halve_the_pose_row_unless_authored` |
| 15 | `vault_ramps_have_a_floor_and_end_with_the_gate` | achievable as stated | pass: `vault_ramps_have_a_floor_and_end_with_the_gate` |
| 16 | `reconciled_vault_never_steps_the_weapon` | achievable as stated | pass: `reconciled_vault_never_steps_the_weapon` |
| 17 | `switch_and_vault_overlap_presents_the_larger_weight` (share, `false`, zero-duration cases) | achievable as stated | pass: `switch_and_vault_overlap_presents_the_larger_weight` |
| 18 | `partial_vault_group_fills_from_the_pose_row` | achievable as stated | pass: `partial_vault_group_fills_from_the_pose_row` |
| 19 | `view_feel::pose::tests` and `frame_eye` pose tests, files unedited | achievable as stated | pass: `view_feel::pose::tests` (40 tests) |
| 20 | `apply_look` return test; `look_lag_ignores_carry_teleport_and_respawn` | achievable as stated | pass: `apply_look_returns_only_what_the_pitch_limit_let_through`, `look_lag_ignores_carry_teleport_and_respawn` |
| 21 | Shot-count filter test over real emissions (host, trap, remote, dry, silent); replay emits none | achievable as stated | pass: `each_local_shot_kicks_once`, `another_pawns_shot_on_a_host_kicks_nothing`, `client_predicted_shots_each_kick_once_whatever_the_host_answers`, `client_dry_and_silent_pulls_kick_nothing`, `a_remote_players_shot_on_a_client_kicks_nothing`, `volley_sentry_starts_on_spawn_with_attackerless_mirrored_shots` |
| 22 | `sustained_fire_kick_is_bounded_and_settles`; `kick_survives_a_repoint` | achievable as stated | pass: `sustained_fire_kick_is_bounded_and_settles`, `kick_survives_a_repoint` |
| 23 | Landing filter test over real movement emissions; replay emits none | achievable as stated | pass: `local_landing_kicks_once`, `another_pawns_landing_kicks_nothing`, `reconcile_replay_across_a_landing_adds_no_landed_emission` |
| 24 | `reload_dip_follows_magazine_and_per_shell_progress` | achievable as stated | pass: `reload_dip_follows_magazine_and_per_shell_progress` |
| 25 | `cancelled_reload_releases_and_switch_takes_over` | achievable as stated | pass: `cancelled_reload_releases_and_switch_takes_over`, `reload_after_a_cancelled_one_leaves_its_release_alone` |
| 26 | `client_reload_dip_is_smooth_between_samples`; `echoed_completion_starts_no_dip` | achievable as stated | pass: `client_reload_dip_is_smooth_between_samples`, `client_reload_dip_never_runs_backwards_within_a_cycle`, `reload_soon_after_a_cancelled_one_dips_without_a_step`, `echoed_completion_starts_no_dip`, `reload_dip_without_an_ease_out_is_released_from_full_weight` |
| 27 | `idle_drift_fades_with_weapon_state` | achievable as stated | pass: `idle_drift_fades_with_weapon_state` |
| 28 | `rest_transform_is_bit_equal` | achievable as stated | pass: `rest_transform_is_bit_equal`, `layer_settles_to_a_bit_equal_rest_after_every_channel_moved` |
| 29 | `offsets_act_in_camera_axes_on_rotated_placement` | achievable as stated | pass: `offsets_act_in_camera_axes_on_rotated_placement` |
| 30 | `offset_value_reproduces_the_drawn_transform` | achievable as stated | pass: `offset_with_every_channel_active_reproduces_the_drawn_transform` |
| 31 | Active-versus-rest comparison of fire origin, muzzle, aim, eye camera and mount; the layer borrows the registry read-only | achievable as stated | pass: `active_motion_leaves_aim_eye_muzzle_and_mount_unchanged` |
| 32 | `view_feel_channels_scale_and_resume` | achievable as stated | pass: `view_feel_channels_scale_and_resume` |
| 33 | `weapon_actions_ignore_the_scale` | achievable as stated | pass: `weapon_actions_ignore_the_scale`, `weapon_actions_present_in_full_beside_scaled_view_feel` |
| 34 | Example loaded through both runtimes, profiles compared | achievable as stated | pass: `viewmodel_motion_example_loads_to_the_same_profiles_in_both_runtimes` |
| 35 | Validator tests through both parsers | achievable as stated | pass: `motion_accepts_each_group_alone_in_both_runtimes`, `motion_accepts_every_range_endpoint_in_both_runtimes`, `motion_rejects_*` (5 tests) |
| 36 | `resolve_viewmodel_motion` tier tests | achievable as stated | pass: `each_group_resolves_to_its_own_highest_tier`, `weapon_setting_one_group_keeps_the_mod_defaults_others` |
| 37 | Both-VM `false` and omitted tests; fire-lockout sim test | achievable as stated | pass: `motion_false_in_either_runtime_stops_a_default_that_an_omitted_group_inherits`, `motion_groups_set_to_false_leave_the_switch_and_vault_fire_lockouts_unchanged` |
| 38 | `lowered_false_and_missing_viewmodel_switches` | achievable as stated | pass: `lowered_false_and_missing_viewmodel_switches` |
| 39 | `unauthored_content_lowers_to_the_engine_pose_only` | achievable as stated | pass: `unauthored_content_lowers_to_the_engine_pose_only` |
| 40 | Existing payload fixture and epoch tests; new descriptor-with-profile case | achievable as stated | pass: `tuning_payload_built_from_a_weapon_with_a_motion_profile_is_byte_identical` |
| 41 | Conditioned, differing client descriptors | achievable as stated | pass: `client_with_other_content_shows_its_own_profile_over_the_hosts_durations` |
| 42 | Descriptor default test through both parsers; sim same-tick test at 0 | achievable as stated | pass: `weapon_switch_durations_default_when_omitted_and_keep_authored_zero_in_both_runtimes`, `script_weapon_authoring_zero_durations_switches_in_the_select_tick` |
| 43 | NPC controller switch tests, omitted and 0 | achievable as stated | pass: `npc_equipment_runtime_omitted_durations_take_the_defaults_and_authored_zero_stays_instant` |
| 44 | `host_signals_ignore_other_pawns` | achievable as stated | pass: `host_signals_ignore_other_pawns` |
| 45 | `client_reload_sample_for_another_slot_is_ignored` | achievable as stated | pass: `client_reload_sample_for_another_slot_is_ignored` |
| 46 | Conditioned: `predicted_switch_lowers_smoothly_before_the_host_confirms`; fallback-window test | achievable as stated | pass: `predicted_switch_lowers_smoothly_before_the_host_confirms`, `client_viewmodel_falls_back_to_the_replicated_archetype_only_without_a_local_weapon`, `client_before_its_inventory_exists_presents_no_weight` |
| 47 | owner, in-engine | manual | pass, owner playtest 2026-12-23 ("looked great"): the duration defaults, lowered pose and dev strengths stay as built |
| 48 | owner, in-engine | manual | accepted by the owner at landing, 2026-12-23; no separate result reported for this row |
| 49 | owner, in-engine | manual | accepted by the owner at landing, 2026-12-23; no separate result reported for this row |
| 50 | owner, in-engine, real link or latency harness | manual | accepted by the owner at landing, 2026-12-23; no separate result reported for this row |
| 51 | read-through against a bundle; owner confirms | manual | accepted by the owner at landing, 2026-12-23: the section is written, names no command or `content/dev` path, and a reviewer checked each sentence against the code by reading |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | First slice: extract the presented-weight helper with `view_feel::pose::tests` green, then drive the switch lower through it on a connected-client harness | worker, integrating executor reviews | — | done: both assumptions held. `view_feel::pose::tests` unedited and green; `predicted_switch_lowers_smoothly_before_the_host_confirms`, `refused_switch_releases_the_lowered_weight_without_a_step`; 124 focused tests pass |
| 2 | Split: move the viewmodel asset and transform functions, with their tests, out of main.rs. Behaviour-preserving, own commit | worker | 1 | done: 7 tests moved and pass; engine suite 3616 passed |
| 3 | Duration defaults 150/200: serde default, "defaults to 0" text, typedefs, fixtures, NPC and switch tests (rows 42, 43) | worker | 2 | done: suites of foundation, scripting-core, sim, ai, netcode, combat-model and engine pass; fixtures that mean an instant switch author 0, no assertion changed |
| 4 | Profile surface: types, shared validator, both parsers, builder, manifest key, hot reload, typedefs, per-group resolver (rows 34–37, 40) | worker | 3 | done: both VMs parse the example to one typed profile, one validator serves both surfaces; foundation, scripting-core, entities, sim, ai, netcode, combat-model, script-compiler and engine suites pass |
| 5 | Switching: signals read point, raise, release, repoint, vault lower, composition, `redraw` wiring, fallback gate (rows 1–19, 28–31, 33, 38, 39, 41, 44, 46) | worker; executor owns the `redraw` seam | 4 | done: engine suite 3647 passed; eleven deliberate breaks each fail a test; look lag's clause of row 29 waits for task 7 |
| 6 | Reload dip, with the client smoother (rows 24–26, 45) | worker | 5 | done: engine suite 3665 passed; dip read through one slot test shared with reload sounds; six deliberate breaks each fail a test |
| 7 | Look lag, fire and landing kicks, idle drift, scaling (rows 20–23, 27, 32) | worker | 6 | done: engine suite 3693 and netcode 1476 passed; six deliberate breaks each fail a test |
| 8 | Dev content strengths, `docs/scripting-reference.md`, stale fallback comments (rows 47, 51 prepared) | integrating executor | 7 | done: dev strengths through `defaultViewmodelMotion`; docs cover the profile, its defaults and the duration defaults; feel and docs read-through stay with the owner |

Tasks run in sequence on the feature branch: 1, 2 and 5–7 share the same modules, and 3 and 4 share the weapon descriptor and typedef fixtures. Each commits with its row here. Preflight, review and the report follow task 8.

## Review and gate

Run on the branch with `origin/main` merged at `a360759f`.

Panel: three correctness tracers, a contract verifier, an adversarial tester and two hygiene passes; then one reviewer over the fixes, which found one test nit.

Fixed:
- A reload that followed a cancelled one stepped the weapon: the new cycle changed the length of the release still stored. A release now fixes its length as it begins. Three tests, each failing with the old behaviour restored.
- A camera route drew the weapon with view feel. It now passes scale 0. Checked by reading; the frame loop's wiring has no automated test.
- The type docs said a landing kick scales with the landing, and misdescribed idle drift. The reference overlooked an NPC clip's `swap` event.
- Two tests proved less than their names: the scale test now proves a climb and a switch overlap, and the isolation test lost a comparison that could not fail.

Left, for the owner to know:
- A `raiseMs` that fits in one tick ends in one step. Row 1's "never takes the release" and "no step" cannot both hold there.
- Hot-reloading a pose while it is presented moves the weapon to the new pose in one frame.
- A client that holds a weapon with no tuning row yet, or with no `viewmodel`, draws nothing (see Corrections).

Gate: fmt, clippy with `-D warnings`, the release check, the crate graph and both reducer suites pass. The workspace test run passed apart from two source scans that took the motion test rig for production code by its file name. The rig was renamed to the `_test_fixtures` suffix they skip, and the entities, sim and engine suites then passed in full. The engine suite also passes with `dev-tools`. The GPU-gated tests cannot run in the build container.

## Landing

The code merged to `main` through PR 771 before the landing edits. The context updates, this move and the roadmap tick follow in their own PR.
