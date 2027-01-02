# E16--item-pickups — plan of record

mode: resumable
status: approved
read at: df0d883f6

Every source symbol cited by Decisions, Path, Boundary inventory, and Wire format was re-read at `df0d883f6`. No Decision premise is false, and every Acceptance row is achievable as stated. Row numbers count the brief's Acceptance checkboxes in order: 1–116 automated, 117–119 capacity (measure and report), and 120–125 manual.

## Corrections
- **Wire, snapshot, and tuning versions (`E16--melee` landed at `efb7ae487`)** → `PROTOCOL_ID` is `"PRLH"` (`0x5052_4C48`, protocol 17), `WIRE_VERSION` is `55`, `SNAPSHOT_VERSION` is `36`, and `TUNING_PAYLOAD_EPOCH` is `25`. Appending `Ask` to `ClientMessage` and `OpenMenu` to `ServerMessage`, adding `trade_pressed` to `WireMovementInput`, `through_seam` to `ServerControlMessage::Relevel`, action/trade prompt facts to local-pawn records, removing `cell` from `WireQuickMelee`, and reshaping tuning JSON advances `PROTOCOL_ID` to `"PRLI"` (protocol 18), `WIRE_VERSION` to `56`, `SNAPSHOT_VERSION` to `37`, and `TUNING_PAYLOAD_EPOCH` to `26`.
- **Two slot-capacity arrays on `Inventory` and 129 start slots (`E16--melee` Task 13)** → `research.md` §Slot ceiling names serde and `Default` on `Inventory::wieldables` alone and assumes `"the quick lane belongs to one slot"` (`195` bits in `VaultSparedCharges`), whereas `Inventory` (`crates/entities/src/components/inventory.rs`) now serializes both `wieldables: [Option<EntityId>; WIELDABLE_SLOT_CAPACITY]` and `hand_quick_melee: [HandQuickMelee; WIELDABLE_SLOT_CAPACITY]`, and `START_SLOT_CAPACITY` (`crates/entities/src/components/inventory/quick_melee.rs`) is `QUICK_MELEE_SLOT + 1 + WIELDABLE_SLOT_CAPACITY` (`129` at 64 slots, up from `21`); planning around it by providing 64-element serde and `Default` adapters for both `Inventory` arrays (plus `SlotSamples` and `HostInstances`) and splitting `VaultSparedCharges` (`crates/sim/src/weapon/pawn_gate.rs`) by lane (`primary: u64`, `secondary: u64`, `quick: [u64; 2]`).
- **`TuningPayload` quick-melee shape (`E16--melee` Task 13)** → Wire format §Tuning describes `"quick_melee, one row, where null means none"`, whereas `TuningPayload` (`crates/combat-model/src/carried_loadout.rs`) now carries `quick_melee: Option<String>` (the pawn's own quick-melee archetype name) and `quick_weapons: Vec<WieldableTuningPayload>` (every quick weapon named by the pawn or a wieldable row, deduplicated); planning around it by encoding `quick_melee: Option<Option<String>>` (changed pawn quick-melee name) and `quick_weapons: Vec<WieldableTuningPayload>` (only newly referenced or changed quick-weapon rows, with client-side pruning and deterministic ordering from live `quick_melee` references) in partial updates so a changed quick-melee weapon sends only its own row and the client's installed payload equals the host's (AC 113–114).
- **Attack-mode selection pre-pass on trade ticks (`crates/sim/src/sim/tick.rs`)** → `apply_local_selection_before_drop` and `apply_remote_selection_before_drop` currently run before `TouchSystem` only when `drop_pressed` is set; planning around it by running the same pre-pass when a tick trades the held weapon (`trade_pressed`, or `use_pressed` trading under `whenFull: "trade"`) so a same-tick mode selection lands on the outgoing dropped weapon.
- **`E25--seamless-seam` landed (PR 820, merged into this branch at `dc5e3f60b`)** → the earlier correction said no held-for-swap level runs in `TouchSystem`; it does now. `touch.rs` skips entities `registry.is_held`, the tick's stages are gated by `HeldTick` (`crates/sim/src/sim/hold.rs`, whose table every new stage must join), `entity_model.md` §7e's table says what a swap keeps, and `crates/postretro/src/seam_carry/` hands it over. Weapon charge moved from the gun to the carrier, so the swap now carries each resource's refill wait (`AmmoReserve::go_on_refilling`) where it carried a cell's. Planning around it by giving every new per-level state (timers, drop order, asks, `inside` sets, event-opened menus) a row in that table, and by harvesting takes and drops in the swap's save as in a plain unload. Wire, snapshot and protocol versions did not move on `main`.
- **Existing reserve write-site gate (`crates/entities/src/components/grant.rs`)** → `ammo_reserve_writes_have_only_grant_seed_and_carry_restore_non_test_call_sites` already scans `crates/` for `.reserve` mutations alongside `crates/postretro/src/defense_layer_write_gate_tests.rs`; planning around it by retiring the `.reserve` scan when `AmmoReserve` becomes `ResourceCounts` and replacing it with a full resource-count write gate modeled on `defense_layer_write_gate_tests.rs` (AC 15).
- **Dev content bare-string ammo and `cell` users** → Beyond `reference-pistol.ts` (`reserve: 600`) and `reference-projectiles.ts` (`reserve: 400` and `kind: "cell"`), `content/dev/scripts/mend-weapon.{ts,luau}`, `content/dev/scripts/scripted-run/weapons.luau`, and `content/dev/scripts/hud.ts` reference bare ammo strings, `weapon.resource`, or `player.cell*` / `player.weaponResource`; planning around it by migrating all dev scripts and HUD trees to `defineResource` handles, `weapon.ammo` / `weapon.heat`, `player.weaponFeed`, and `player.ammoReserveMax` in Task 2.
- §Wire format's `OpenMenu.on_commit: Option<String>` → it also carries whether the name is a reaction, a request or a transaction, since one of each may share a name; no Decision or Acceptance row changes
- "Remembered only while their seat is held" for a player with no character → the host knows them by seat alone, so one who reconnects has a new seat and may take a `per_player` item again at once; the old seat's take still stands until its release
- Wire format lists the save record's fields per point → each map's record also carries a `keepTaken` flag on a point, written only when true; a fresh level start must drop the takes of points that do not keep them before the map that would say so is read
- Wire format §Action prompt sends `price` as a resource index `u16`, and an index out of range is invalid → it carries the resource's name: a host's hot reload can reorder, add or remove resources without the guest's mod changing, so an index named the wrong resource or made the guest drop whole snapshots. A guest offers no item priced in a resource its own mod lacks
- "Recorded by taker, never by connection" when a player rejoins before the host has noticed their old connection is dead (up to 15 s) → the new seat is known by seat until the old connection ends, then takes over the character with what it took and dropped in the level; within that wait it can take a `per_player` item again

## Delegated answers
- **How `sound` reaches other peers: an observer cue or the despawn record** — An observer cue (`PresentationCommand::PlaySound` on the `sfx` bus at the item's captured world position, routed to `"everyone"`), because a `per_player` item sends no `Despawn` record to non-takers who must still hear the pickup in earshot (AC 121) and a point that refills on the same tick never despawns for observers.

## AC-to-proof

| AC | Proof | Task | Status |
|---|---|---|---|
| 1 | `scripting_surface_parity_tests`: full brief example in `content/dev` TS and Luau lowers to identical descriptors and exercises every item's take rule | 9 | achievable as stated |
| 2 | `item_and_resource_load_validation_tests`: every listed bad key/value/handle/read fails load naming the key path in TS and Luau; bad `price` / `price_resource` warns once naming the point and leaves it empty | 2, 4, 5, 6, 8, 9 | achievable as stated |
| 3 | `touch_medkit_tests::medkit_refused_at_full_and_clamped_when_hurt` | 1 | achievable as stated |
| 4 | `touch_medkit_tests::standing_overlap_takes_on_first_pass_after_damage` | 1 | achievable as stated |
| 5 | `touch_medkit_tests::two_medkits_one_tick_takes_one_leaves_second` | 1 | achievable as stated |
| 6 | `touch_resource_tests::shells_refused_at_max_clamped_below_and_partial_multi_give_taken` | 1, 4 | achievable as stated |
| 7 | `touch_take_when_tests::take_when_overrides_usefulness_and_owned_copy_and_empty_item_takes_once` | 4 | achievable as stated |
| 8 | `inventory_slots_tests::over_limit_save_restores_all_and_blocks_acquisition_until_below_slots` | 3 | achievable as stated |
| 9 | `touch_life_gate_tests::forbid_touch_life_state_and_undeclared_zero_hp_take_nothing_and_show_no_prompt`; co-op: `a_guest_who_is_down_or_dead_is_offered_nothing_and_takes_nothing` | 1, 4, 5 | achievable as stated |
| 10 | `touch_radius_tests::default_one_metre_radius_reaches_half_metre_and_misses_two_metres` | 1 | achievable as stated |
| 11 | `resource_limits_tests::all_growth_paths_clamp_to_max_warn_on_seed_restore_join_keep_drop_until_next_level_and_p7_per_player_max`; co-op: `a_belt_raises_its_owners_limit_on_their_own_screen_and_a_refused_box_then_fits`; saves: `saved_player_limits_tests` | 2, 7, 8 | achievable as stated |
| 12 | `resource_limits_tests::falling_max_keeps_excess_blocks_grants_and_refill_and_rising_max_adds_nothing` | 2 | achievable as stated |
| 13 | `coop_resource_limits_tests::mid_level_belt_upgrade_raises_one_players_shell_max_replicates_unblocks_pickup_and_saves`; co-op: `a_belt_raises_its_owners_limit_on_their_own_screen_and_a_refused_box_then_fits`; saves: `saved_player_limits_tests` | 2, 7, 8 | achievable as stated |
| 14 | `dynamic_health_max_tests::vigor_expression_scales_max_clamps_down_to_at_least_one_without_damage_events_and_p7_p17_npc_state`; co-op: `a_tonic_raises_its_owners_maximum_health_on_their_own_screen_and_heals_nothing`; saves: `saved_player_limits_tests` | 2, 7, 8 | achievable as stated |
| 15 | `resource_counts_tests::take_clamps_at_zero` and `resource_count_write_gate_tests` | 2 | achievable as stated |
| 16 | `resource_hot_reload_tests::reordering_resources_preserves_player_enemy_and_carried_counts_by_name` (P33) | 2 | achievable as stated |
| 17 | `resource_refill_tests::delay_rate_cap_holstered_dropped_unheld_and_spend_vs_take_reset_rules` (P10, P32) | 2, 5 | achievable as stated |
| 18 | `resource_seed_and_carry_tests::refill_starts_full_others_use_loadout_reserve_and_unspent_cash_persists_across_save_level_join`; co-op: `a_guest_starts_with_what_refills_full_and_keeps_their_cash_and_the_rest`; saves: `saved_player_limits_tests` | 2, 7, 8 | achievable as stated |
| 19 | `direct_ammo_weapon_tests::magazineless_fire_dry_fire_once_ignore_reload_shared_pool_and_drop_retake_invariance` | 2, 4 | achievable as stated |
| 20 | `npc_resource_spending_tests::independent_enemy_pools_refill_mag_empty_stop_p9_blocked_sight_and_per_player_slot_defaults` (P9) | 2 | achievable as stated |
| 21 | `dev_plasma_and_heat_parity_tests::plasma_rifle_shots_and_refill_match_retired_cell_and_heat_unchanged` | 2 | achievable as stated |
| 22 | `coop_resource_prediction_tests::owner_private_counts_limits_hud_match_host_and_client_dry_fires_locally`; co-op: `coop_resource_prediction_tests` (`every_count_and_reading_on_a_guests_screen_is_the_hosts_and_their_own`, `a_pull_the_count_cannot_pay_for_clicks_before_the_host_answers`) | 7 | achievable as stated |
| 23 | `give_amount_expression_tests::per_taker_evaluation_floor_rounding_and_sub_one_or_non_finite_no_change` | 2, 4 | achievable as stated |
| 24 | `weapon_feed_and_resource_hud_tests::weapon_feed_variants_and_held_independent_resource_reads_in_hud_and_conditions` | 2 | achievable as stated |
| 25 | `model_glow_by_ammo_tests::magazine_and_direct_count_interpolation` | 2 | achievable as stated |
| 26 | `weapon_if_owned_tests::owned_weapon_grants_if_owned_until_full_and_stays_without_if_owned` | 4 | achievable as stated |
| 27 | `weapon_slot_ceiling_tests::default_ten_and_sixty_fourth_slot_cycle_fire_vault_charge_save_level_reconnect`; co-op: `a_guest_cycles_to_their_sixty_fourth_weapon_fires_it_and_still_holds_it_later`; saves: `saved_player_limits_tests` | 3, 7, 8 | achievable as stated |
| 28 | `weapon_when_full_tests::trade_vs_leave_preserves_magazine_and_mode_auto_stays_and_untouchable_held_never_trades`; co-op: `coop_action_key_tests` | 4, 5 | achievable as stated |
| 29 | `trade_wieldable_tests::trades_under_both_rules_acquires_into_free_slot_ignores_non_weapons_and_triggers_and_hides_when_irrelevant`; co-op: `coop_action_key_tests` | 4, 5 | achievable as stated |
| 30 | `trade_wieldable_tests::simultaneous_use_and_trade_press_makes_single_exchange` (P2) | 4 | achievable as stated |
| 31 | `inventory_slots_tests::expression_growth_shrink_retention_floor_rounding_and_clamp_warning` | 3 | achievable as stated |
| 32 | `quick_melee_ownership_tests::fills_no_slot_never_drops_or_trades_and_does_not_count_as_owned` | 4 | achievable as stated |
| 33 | `quick_melee_ammo_tests::direct_ammo_spends_carrier_count_on_host_and_client_dry_fires_and_refuses_magazine` | 2, 7 | achievable as stated |
| 34 | `inventory_slots_tests::loadout_longer_than_slots_truncates_and_warns_once` | 3 | achievable as stated |
| 35 | `action_key_recipe_tests::tap_pickup_one_second_hold_trade_sub_threshold_tap_and_immediate_revive_on_host_and_client`; co-op: `coop_action_key_tests::one_key_taps_to_take_holds_to_trade_and_revives_beside_a_fallen_teammate` | 5, 7 | achievable as stated |
| 36 | `dropped_wieldables_cap_tests::fifo_eviction_prompt_clear_re_drop_order_spawn_immunity_default_64_and_p1_oldest_trade` (P1) | 4, 5 | achievable as stated |
| 37 | `dropped_wieldables_persistence_tests::keep_level_run_never_across_continue_restart_seam_trade_loadout_and_crash` (P43) | 8 | achievable as stated |
| 38 | `dropped_wieldables_despawn_tests::timer_boundary_reset_on_retake_and_p44_take_wins_tie_tick` (P44) | 4 | achievable as stated |
| 39 | `dropped_wieldables_visibility_tests::dropper_only_hides_prompts_and_takes_survives_rejoin_continue_and_clears_anonymous_on_release`; co-op: `coop_dropped_weapon_tests`, sim `player_release_tests`; saves: `a_weapon_found_after_continue_is_taken_by_walking_back_to_it`, `a_droppers_kept_weapon_is_on_their_screen_alone_after_a_return` | 4, 7, 8 | achievable as stated |
| 40 | `dropped_wieldables_override_tests::per_weapon_dropped_overrides_only_named_keys` | 4 | achievable as stated |
| 41 | `pickupable_enemy_exclusion_tests::enemy_ignores_item_spawn_and_dropped_rules_warns_on_point_keys_and_p46_continue_rules` (P46); co-op: `an_enemy_a_guest_puts_down_is_on_every_screen`; saves: `a_saved_run_finds_it_at_its_place_or_in_hand_and_never_twice` | 4, 8 | achievable as stated |
| 42 | `dropped_auto_guard_tests::overlapping_pawns_at_drop_or_level_load_must_exit_before_auto_retakes` (P45); saves: sim `dropped_auto_guard_tests` | 4, 8 | achievable as stated |
| 43 | `press_choice_tests::nearest_line_of_sight_wins_over_distance_and_skips_useless_items` | 5 | achievable as stated |
| 44 | `press_routing_tests::item_beats_trigger_and_seam_trade_yields_to_switch_trades_flag_and_p11_contention` (P11) | 5 | achievable as stated |
| 45 | `action_key_revive_tests::keydown_revive_priority_p12_latch_separate_assist_key_and_shared_reload_west` (P12) | 5 | achievable as stated |
| 46 | `action_prompt_hud_tests::action_kind_on_host_and_client_revive_suppression_and_noop_press_on_none`; co-op: `a_guest_reads_item_use_or_none_and_a_press_on_none_changes_nothing` | 5, 7 | achievable as stated |
| 47 | `transaction_vending_tests::exact_short_full_partial_two_player_independent_and_client_count_sync`; co-op: `of_two_on_one_machine_the_one_with_cash_buys_and_the_other_alone_is_refused` | 5, 7 | achievable as stated |
| 48 | `transaction_multi_give_tests::field_kit_sells_when_either_part_helps_and_refuses_when_both_full` | 5 | achievable as stated |
| 49 | `transaction_cost_tests::multi_resource_cost_is_all_or_nothing` | 5 | achievable as stated |
| 50 | `transaction_upgrade_tests::dynamic_vigor_cost_scales_refuses_at_range_top_and_updates_bound_menu_text`; co-op: `a_menus_price_follows_its_readers_own_level_and_the_host_refuses_past_the_last` | 5, 6 | achievable as stated |
| 51 | `transaction_weapon_tests::buy_shotgun_slot_hand_no_trade_if_owned_and_bundled_shells` | 5 | achievable as stated |
| 52 | `transaction_vault_tests::p21_two_players_one_tick_pays_once_and_persists_across_continue_restart_return_reset_on_new_run` (P21); saves: `transaction_vault_tests` (three tests) | 5, 8 | achievable as stated |
| 53 | `transaction_shared_and_everyone_tests::shared_pool_debit_credits_everyone_zero_hp_heal_refusal_and_stock_floor`; co-op: `coop_sales_tests` | 5, 7 | achievable as stated |
| 54 | `transaction_ordering_tests::sequential_gives_see_prior_limit_changes_and_cost_paid_before_gives` | 5 | achievable as stated |
| 55 | `transaction_preread_tests::all_amounts_read_before_payment_or_first_give` (P25) | 5 | achievable as stated |
| 56 | `transaction_net_gain_tests::paying_twenty_shells_for_owned_shotgun_giving_eight_is_refused_on_button_and_shelf` | 5, 6 | achievable as stated |
| 57 | `transaction_reentry_and_order_tests::p22_once_per_tick_loop_guard_p42_transacted_before_load_level_and_p23_trigger_before_ask` (P22, P23, P42) | 5, 6 | achievable as stated |
| 58 | `transaction_cost_rounding_tests::fractional_cost_ceils_zero_free_and_negative_or_non_finite_refuses_with_warning` | 5 | achievable as stated |
| 59 | `transaction_life_gate_tests::dead_or_touch_forbidden_player_buys_nothing_by_button_trigger_or_shelf` | 5, 6 | achievable as stated |
| 60 | `transaction_events_tests::transacted_and_refused_filtering_shelf_fires_picked_up_and_unfiltered_transacted_and_free_leave_silent` | 5 | achievable as stated |
| 61 | `transaction_hot_reload_tests::removed_transaction_warns_once_and_reordered_list_still_sells` (P34) | 5 | achievable as stated |
| 62 | `shelf_selling_tests::priced_shotgun_prompt_cant_afford_blocks_trigger_when_full_leave_and_trade_wieldable_purchase` | 5, 6 | achievable as stated |
| 63 | `shelf_selling_tests::priced_take_when_only_narrows_and_priced_key_sells_unless_take_when_false` | 5 | achievable as stated |
| 64 | `shelf_selling_tests::p27_same_tick_trigger_spend_or_heal_evaluated_against_live_tick_state` (P27) | 5 | achievable as stated |
| 65 | `shelf_selling_tests::behind_eye_ignored_and_trade_yields_to_switch_while_leave_blocks_switch` | 5 | achievable as stated |
| 66 | `shelf_selling_tests::twenty_degree_look_cone_boundary_and_priority_over_free_items` | 5 | achievable as stated |
| 67 | `ui_expression_button_tests::disabled_expression_tracks_limits_blocks_mouse_key_pad_exposes_a11y_on_host_and_client` | 6, 7 | achievable as stated |
| 68 | `ui_expression_validation_tests::unknown_slot_or_wrong_type_fails_tree_load_naming_widget_local_per_player_read_and_absent_fallback` | 6 | achievable as stated |
| 69 | `shelf_selling_tests::unaffordable_aimed_gun_blocks_adjacent_affordable_medkit_while_useless_free_item_never_blocks` | 5 | achievable as stated |
| 70 | `shelf_selling_tests::p13_two_buyers_contention_eligible_buyer_wins_dropped_gun_free_and_per_player_each_pays` (P13) | 5 | achievable as stated |
| 71 | `shelf_selling_tests::priced_auto_item_never_sells_on_overlap` | 5 | achievable as stated |
| 72 | `menu_ask_shop_tests::counter_opens_for_activator_only_and_buy_button_sells_or_buzzes_for_presser_only` | 6, 7 | achievable as stated |
| 73 | `menu_ask_shop_tests::host_and_guest_at_counter_each_charge_and_supply_themselves` | 7 | achievable as stated |
| 74 | `menu_ask_rate_tests::two_presses_on_sixty_cash_sell_once_and_p15_repeat_on_hold_asks_per_repeat` (P15) | 6 | achievable as stated |
| 75 | `menu_ask_stock_tests::p26_two_players_one_tick_last_shared_stock_charges_winner_only` (P26) | 6, 7 | achievable as stated |
| 76 | `menu_ask_fire_step_tests::click_fire_close_and_delayed_wait_fire_sell_once_even_with_no_player_events` | 6, 7 | achievable as stated |
| 77 | `menu_ask_leave_tests::p35_guest_buy_and_immediate_leave_is_atomic_with_saved_character` (P35) | 7 | achievable as stated |
| 78 | `menu_ask_queue_tests::hundred_guest_asks_cap_at_sixty_four_with_one_warning_without_dropping_other_player` | 6, 7 | achievable as stated |
| 79 | `menu_ask_crossing_tests::p31_same_tick_last_shell_spend_and_purchase_fires_no_empty_becomes` (P31) | 6 | achievable as stated |
| 80 | `occupancy_inside_tests::shop_walk_off_refuses_downed_body_counted_seam_tag_counted_replicated_and_p16_level_change_clears` (P16) | 6, 7 | achievable as stated |
| 81 | `occupancy_inside_tests::p24_step_on_off_same_tick_and_p28_nested_brushes_either_map_order` (P24, P28) | 6 | achievable as stated |
| 82 | `player_request_tests::p20_opposite_when_subscriptions_toggle_once_per_press` (P20) | 6 | achievable as stated |
| 83 | `player_request_tests::dead_and_downed_requests_unhandled_warning_p39_frontend_refusal_misplaced_fire_error_and_unlisted_guest_ask_drop` (P39) | 6, 7 | achievable as stated |
| 84 | `button_reaction_validation_tests::debug_stops_boot_and_headless_rejects_hot_reload_release_disables_and_level_script_isolates` | 6 | achievable as stated |
| 85 | `button_reaction_validation_tests::mod_button_rechecked_against_level_reactions_on_level_load_and_hot_reload` | 6 | achievable as stated |
| 86 | `button_reaction_validation_tests::show_dialog_on_commit_validated_and_routes_requests_and_transactions_for_guest` | 6, 7 | achievable as stated |
| 87 | `shared_slot_ui_write_tests::button_slider_text_entry_allowed_at_solo_or_host_frontend_refused_on_guest_and_in_level_and_dev_menus_pass` | 6, 7 | achievable as stated |
| 88 | `open_menu_audience_tests::trigger_and_player_event_audiences_post_wait_lossy_link_delivery_departed_guest_and_dialog_on_commit` | 6, 7 | achievable as stated |
| 89 | `open_menu_lifecycle_tests::p18_duplicate_suppression_p19_seam_closes_event_menus_and_children_keeps_pause_and_load_closes_all` (P18, P19) | 6, 7 | achievable as stated |
| 90 | `open_menu_lifecycle_tests::p40_same_tick_open_menu_and_load_level_clears_while_level_load_and_seam_arrive_stay_up` (P40) | 6 | achievable as stated |
| 91 | `item_spawn_tests::compiles_without_project_fgd_start_empty_fire_idempotent_while_full_and_unknown_or_untouchable_warns_once` | 1, 4 | achievable as stated |
| 92 | `item_spawn_respawn_tests::timer_tick_boundary_standing_take_dropped_never_respawns_shared_ownership_and_p3_defaults` (P3); co-op: `coop_point_rules_tests` | 4 | achievable as stated |
| 93 | `item_spawn_respawn_tests::p4_fire_during_wait_refills_immediately_and_next_take_starts_fresh_wait` (P4); co-op: `coop_point_rules_tests` | 4 | achievable as stated |
| 94 | `item_spawn_respawn_tests::p30_self_refilling_on_taken_crate_yields_at_most_one_per_tick` (P30); co-op: `coop_point_rules_tests` | 4 | achievable as stated |
| 95 | `item_spawn_classname_tests::classname_placement_starts_filled_and_honors_point_keys_and_mod_defaults`; co-op: `coop_point_rules_tests` | 4 | achievable as stated |
| 96 | `item_spawn_return_rules_tests::kill_shot_fired_and_timer_refill_pellet_burst_melee_dry_fire_counts_and_per_player_fire_reset`; co-op: `coop_point_rules_tests` | 4 | achievable as stated |
| 97 | `item_save_keep_taken_tests::seam_return_restart_continue_new_run_and_p14_keep_vs_revert_across_item_shapes` (P14) | 8 | achievable as stated |
| 98 | `item_save_level_takes_tests::saved_give_or_priced_items_remembered_keys_reset_p36_checkpoint_crash_per_player_and_trigger_refire` (P36) | 8 | achievable as stated |
| 99 | `item_save_quit_routes_tests::p38_menu_then_exit_join_and_return_and_mid_load_exit_with_or_without_backdrop_and_saves_block` (P38) | 8 | achievable as stated |
| 100 | `item_save_atomic_quit_tests::p41_failed_run_write_skips_character_write` (P41) | 8 | achievable as stated |
| 101 | `item_save_transaction_tests::buy_shells_and_raise_vigor_stay_atomic_across_quit_checkpoint_and_crash` | 8 | achievable as stated |
| 102 | `save_run_verb_tests::host_save_run_pushes_guest_character_loadout_for_crash_rejoin` | 8 | achievable as stated |
| 103 | `reaction_post_wait_save_warning_tests::p37_warns_on_post_wait_persisted_write_or_grant_including_fire_and_example_stays_clean` (P37) | 8, 9 | achievable as stated |
| 104 | `saves_on_quit_revert_tests::revert_discards_unsaved_gear_skills_run_slots_keeps_world_slots_and_save_run_preserves_seam_pose` | 8 | achievable as stated |
| 105 | `ledger_takes_and_drops_compat_tests::pre_change_save_and_moved_or_removed_map_points_load_cleanly` | 8 | achievable as stated |
| 106 | `item_events_tests::on_taken_member_on_taken_and_picked_up_fire_once_after_gives_with_filter_and_never_on_refusal` | 4 | achievable as stated |
| 107 | `weapon_world_attachments_tests::taken_weapon_removes_light_and_emitter_and_dropped_weapon_restores_both` | 4 | achievable as stated |
| 108 | `coop_item_contention_tests::two_player_single_take_and_credits_everyone_partial_limit_and_zero_hp_teammate`; co-op: `coop_item_contention_tests` (four tests) | 7 | achievable as stated |
| 109 | `coop_per_player_point_tests::per_player_visibility_rejoin_seat_hold_p6_non_persisted_slot_exception_p29_simultaneous_buy_and_everyone_override` (P6, P29); co-op: `coop_per_player_point_tests` (seven tests); saves: `whoever_took_from_a_kept_point_finds_nothing_there_on_their_return`, `a_host_finds_no_second_item_of_a_kept_point_for_each` | 7, 8 | achievable as stated |
| 110 | `coop_per_player_point_tests::p5_returned_per_player_item_rematerializes_under_unacked_despawn_and_late_prior_ack` (P5); co-op: netcode `a_returned_item_is_there_under_an_unacked_removal_and_a_late_ack_of_the_old_copy`, net `recipient_hiding_tests`, `returned_item_over_loss_tests` | 7 | achievable as stated |
| 111 | `coop_action_prompt_tests::owner_private_item_and_price_prompt_clears_on_other_take_updates_affordability_and_canonical_fallback`; co-op: `coop_action_prompt_tests`, net `action_prompts_tests`, netcode `press_choice_tests` | 7 | achievable as stated |
| 112 | `coop_hud_slots_tests::weapon_slots_ammo_reserve_max_charge_bar_and_priced_action_trade_readings_on_host_and_client`; co-op: `coop_hud_slots_tests` | 7 | achievable as stated |
| 113 | `tuning_partial_update_tests::pickup_drop_trade_mode_send_touched_slots_only_speeds_and_gravity_send_no_rows_and_quick_melee_isolated` | 3 | achievable as stated |
| 114 | `tuning_partial_update_tests::p8_combined_and_queued_updates_resend_same_name_replacement_and_demotion_match_full_payload_without_interrupting_other_slots` (P8) | 3 | achievable as stated |
| 115 | `tuning_partial_update_tests::malformed_or_uninstalled_update_clears_client_prediction` | 3 | achievable as stated |
| 116 | `version_gate_tests::previous_wire_55_snapshot_36_and_tuning_epoch_25_are_refused` | 3, 7 | achievable as stated |
| 117 | `#[ignore]` release benchmark `touch_thousand_items_four_players_zero_non_overlap_allocs_and_tick_time` | 9 | measure and report |
| 118 | `#[ignore]` release benchmark `refill_four_players_two_hundred_enemies_tick_time` | 9 | measure and report |
| 119 | `#[ignore]` release benchmark `tuning_10_and_64_weapons_bytes_and_host_diff_time` | 9 | measure and report |
| 120 | owner, in-engine on the new dev items/shop map | 9 | manual |
| 121 | owner, two machines at 150 ms RTT (`POSTRETRO_NET_LAG` / conditioned link) | 9 | manual |
| 122 | human-facing `docs/` recipes + `sdk-check` verification; owner review | 9 | manual |
| 123 | human-facing `docs/` *What quitting keeps* section covering all eight author rules; owner review | 9 | manual |
| 124 | human-facing `docs/scripting-reference.md` action-key order, key-down revive, and separate `assist` key guide; owner review | 9 | manual |
| 125 | human-facing `docs/level_design.md` and `docs/scripting-reference.md` bundle-only zero-to-placed-item walkthrough + `sdk-check`; owner review | 9 | manual |

## Tasks

In order on feature branch `E16--item-pickups`. Each completed task commits with its `plan.md` update. Per `## Path`, before Task 1's slice commit lands, `crates/sim/src/sim/touch.rs` and `crates/sim/src/sim/tick.rs` split in their own no-behavior-change commit. Tasks 3 and 4 touch disjoint code (`## Path`: *"The slot ceiling and tuning updates touch no item code, so they can be built alongside"*) and may run concurrently in isolated worktrees, with the integrating executor merging and running Cargo checks on the warm target. New code goes into focused submodules rather than growing already-large files.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | First slice: single player, a medkit and shells through `item_spawn`, refused when useless (preceded by a pure-move split of `sim/touch.rs` and `sim/tick.rs` in its own commit) | integrating executor | — | done (split `cef73f453`; verified `touch_medkit_tests`, `touch_resource_tests`, `touch_life_gate_tests`, `touch_radius_tests`, `item_spawn_tests`, `predicted_models_match_the_real_sweep`, `resources::tests`, `target_scope::tests`, `typedef::tests`) |
| 2 | Second slice: the plasma rifle in a player's and an enemy's hands — carrier-owned `defineResource` counts (`max`, `refill`, hot-reload reorder, write gate), direct spending and rollback through the shared weapon executor, `quickMelee` direct ammo, retiring weapon `resource` / `cell` across dev scripts, `health.max` expressions, `glow.byAmmo`, and `player.weaponFeed` / `player.ammoReserveMax` | integrating executor | 1 | done (verified `postretro-foundation`, `postretro-entities`, `postretro-scripting-core`, `postretro-combat-model`, `postretro-render-cpu`, `postretro-ai`, `postretro-sim`, `postretro-netcode`, and `postretro-engine --features dev-tools` Task 2 suites; `gen-script-types` regenerated `sdk/types/postretro.d.{ts,luau}`); those runs were filtered, and whole suites later found stale fixtures and two defects, repaired in `ce575aa92`: the host tick never evaluated `inventory.slots`, and held carriers still had limits evaluated |
| 3 | 64-slot weapon ceiling (`WIELDABLE_SLOT_CAPACITY = 64`, `Inventory` serde/`Default`, lane-split `VaultSparedCharges`, `inventory.slots` literal/expression, `player.weaponSlots`) and partial tuning updates (`TUNING_PAYLOAD_EPOCH = 26`, per-slot and quick-melee diffs without per-frame 64-row clones, `SentTuning` / `replace_client_tuning`) | bounded worker (`slots-and-tuning`) or integrating executor | 2 | done (verified `postretro-foundation` 311, `postretro-entities` 438, `postretro-combat-model` 14, `postretro-scripting-core` 1501 incl. `invalid_inventory_slots_fail_load_naming_key_path`, `postretro-sim` 218 incl. `inventory_slots_tests`, `postretro-netcode` 202 incl. `tuning_partial_update_tests`, `weapon_slot_ceiling_tests`, `player_slot_lookup_test`, and `postretro-engine --features dev-tools` 13; `gen-script-types` regenerated `sdk/types/postretro.d.{ts,luau}`; `tuning_payload.expected.json` re-blessed; whole suites later found a whole payload sending a `null` for each empty slot, repaired in `ce575aa92`) |
| 4 | Full item & weapon rules: `gives` (health, resource, layer, weapon, slot), `takeWhen`, `ifOwned`, `credits`, `inventory.whenFull`, `trade_wieldable`, quick-melee non-ownership, `droppedWieldables` (`max`, `visibleTo`, `despawnMs`, `keep`, `touchable.dropped`, auto-retake guard, light/emitter restore), enemy pickup exclusion, classname point keys, `itemSpawns`, `respawn_ms`, `on_taken` / `getMapEntities("itemSpawn")`, `pickedUp`, and `shotFired` | integrating executor | 2 | done — `gives`, `takeWhen`, `ifOwned`, `credits` and the settlement module in `crates/sim/src/sim/settlement/` that Task 5 sells through (`touch_resource_tests`, `touch_take_when_tests`, `touch_life_gate_tests`, `touch_credits_tests`, `weapon_if_owned_tests`, `give_amount_expression_tests`, `gives_surface_tests`, `item_and_resource_load_validation_tests`, `settlement::tests`); `whenFull`, `trade_wieldable` and `droppedWieldables` (`crates/sim/src/sim/touch/tests/`, `trade_selection_tests`, `dropped_weapons_surface_tests`), where a client's press and drawing wait on Task 7 and restoring from a save on Task 8; item points and item events (`item_spawn_tests`, `item_spawn_respawn_tests`, `item_spawn_classname_tests`, `item_spawn_return_rules_tests`, `item_events_tests`, `pickupable_enemy_exclusion_tests`), where row 41's Continue clauses and acting on `keep_taken` wait on Task 8 and hiding a taken item from its taker on Task 7 |
| 5 | Choosing, the action key, transactions, and shelf selling: line-of-sight `press` selection ahead of triggers, `assist` default `press` and key-down revive choice in `ActivatorResolver::input_down` (with hold-to-trade recipe), `player.action` / `player.trade` / `player.assistAvailable`, `defineTransaction` (`cost`, `gives`, `when`, `credits`, `transact`, `transacted`, `refused`), and shelf `price` / `price_resource` (20° cone) | integrating executor | 3, 4 | done — choosing by line of sight, the action key and its readings (`press_choice_tests`, `press_routing_tests`, `action_key_revive_tests`, `action_prompt_hud_tests`, `action_key_recipe_tests`), where `player.action` and `player.trade` read as nothing on a co-op guest until Task 7; transactions and shelf prices (`transaction_ask_tests`, `crates/sim/src/sim/settlement/tests/`, `crates/postretro/src/startup/transaction_tests/`, `shelf_selling_tests`, `transactions_surface_tests`), where buying from a menu (row 57's P23, the button clauses of 56 and 59, row 50's bound text) waits on Task 6, the guest clauses of 47 and 53 on Task 7, and what a save keeps of a sale on Task 8 |
| 6 | UI expressions, `occupancy.tag(...).inside`, asking from a menu, and widget safety: UI `BoolRef` / `RuntimeValue` evaluator and strict widget load errors, live body-overlap `inside` across triggers and seams, `definePlayerRequest` / `requested` / ask queue (`onPress`, `onCommit`, `fire(handle)`), boot/reload/level button & `onCommit` game-change rejection, frontend-only shared-slot writes, and audience-routed `openMenu` / `showDialog` with seam modal closing | bounded worker (`ui-and-asks`) or integrating executor | 5 | done — widget expressions and widget safety (`ui_expression_button_tests`, `ui_expression_validation_tests`, `button_reaction_validation_tests`, `shared_slot_ui_write_tests`); menus opened for a player, when menus close, and `inside` (`open_menu_audience_tests`, `open_menu_lifecycle_tests`, `occupancy_inside_tests`), which brought `WIRE_VERSION` 56, `PRLI` and `ServerMessage::OpenMenu` forward from Task 7; player requests and asks from a menu, a guest's included (`menu_ask_tests/`, `menu_transaction_tests`, `misplaced_ask_tests`), with `ClientMessage::Ask` brought forward from Task 7 |
| 7 | Co-op wire and replication: `PROTOCOL_ID = "PRLI"`, `WIRE_VERSION = 56`, `SNAPSHOT_VERSION = 37`; `trade_pressed`, local-pawn action/trade prompt facts, owner-private resource/slot/inside projections and client dry-fire prediction, `ClientMessage::Ask`, `ServerMessage::OpenMenu`, `Relevel::through_seam`, pickup `sound` observer cue, and per-taker `Despawn` / host hiding for `per_player` points and `"dropper"` weapons | integrating executor | 5, 6 | done — bounded worker; `startup/coop_items_tests/` (43 tests over the real host and guest path), net `recipient_hiding_tests` and `action_prompts_tests`, netcode `press_choice_tests`, `version_gate_tests`. Save and Continue halves of rows 11, 13, 14, 18, 27, 39, 41 and 109 belong to Task 8 |
| 8 | Saves and durable ledger: `saves.onQuit` (`"keep"` vs `"revert"`, optional slot counts), `saveRun()`, per-map takes-and-drops section in `LedgerDocument`, atomic run-before-character quit writes, seam harvest integration, and load warnings for post-`wait` persisted writes or grants on take/sale reactions | integrating executor | 4, 5, 7 |  done — bounded worker; the rows' tests as named, in `startup/item_save_tests/`, `item_save_atomic_quit_tests`, `dropped_wieldables_persistence_tests` and `coop_items_tests/` |
| 9 | Full TS & Luau example parity and load-error sweep, dev items/shop showcase map, Capacity measurements (AC 117–119), human-facing `docs/` recipes and *What quitting keeps* guide (AC 122–125), and `sdk-check` | integrating executor | 7, 8 | done — bounded workers; `scripting_surface_parity_tests`, `supply_yard_tests`, `item_and_resource_load_validation_tests/`, the three stress tests, `xtask sdk-check`, and every doc recipe loaded in both languages. Measured: [Capacity](#capacity-measurements) |

## Capacity measurements

Release build in the cloud container, two runs each, nothing tuned. Measured before the review fixes.

| Row | Case | Result |
|---|---|---|
| 117 | Touch pass, 4 players, no items | 2.1 / 2.3 µs a tick, 24 allocations |
| 117 | 1,000 items, nobody on one | 122.5 / 121.7 µs, 24 allocations |
| 117 | 1,000 items, each player on one | 130.4 / 126.5 µs, 95 allocations |
| 118 | Refill, 4 players and 200 enemies, 3 resources each, literal `max` | 46.3 / 46.0 µs, 0 allocations |
| 118 | The same, `max` read per player | 64.5 / 65.4 µs, 0 allocations |
| 119 | First tuning send to a client, 10 / 64 weapons | 11,750 / 73,688 bytes |
| 119 | One pickup, 10 / 64 weapons | 1,171 / 1,173 bytes |
| 119 | Switch speed changing every tick | 173 bytes a second |
| 119 | Host compare a frame, 10 / 64 weapons | 3.7 / 25.6 µs |
