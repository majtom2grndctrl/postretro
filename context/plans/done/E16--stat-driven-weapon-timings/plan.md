# E16--stat-driven-weapon-timings — plan of record

mode: resumable
status: done
read at: 652b63e6

Branch: `claude/confident-lovelace-7xhq5e`, cut from the claim commit. Every symbol that Decisions and Path cite was re-read there. No Decision premise is false, and no Acceptance row needs restatement. Nothing was built or run for this plan: it rests on source reading alone.

## Corrections

**Versions and wire**
- `WIRE_VERSION` is 48 → it is 49 (friendly fire took it); planning around it by advancing to 50. The tuning epoch is still 20, so 21. Both are re-checked against `main` before landing, since `viewmodel-motion-layer` is also in progress. At landing `main` had taken 50 and 21 for body spacing (and `SNAPSHOT_VERSION` 32), so this work lands as `WIRE_VERSION` 51 and tuning epoch 22.

**Joins and payloads**
- P11: a seed is written before the first payload → only a seed that waited for the pawn is. One that arrives after the client already participates is applied after the bind and the first payload; planning around it by evaluating at the seed write, so a late seed reaches the client through the ordinary resend.
- Path: "the pawn's switch speed comes from the payload", onto a component → a payload that differs only in speed keeps the tuning generation, so nothing re-applies it to the pawn; planning around it by the client reading the speed from its installed payload at each press. That holds in both landing orders (P17), and the speed drops with the payload at demotion and unload.

**The declaration**
- `client_declare_switch` can read the latched lower off the outgoing weapon → its total is zeroed when the lower ends on the press tick (a 0 ms lower, one shorter than a tick, or a re-target on the expiry tick); planning around it by the equip pass returning the latched pair it used.
- The harness proves the shipped send → its declarations are built by the fixture; planning around it by moving the shipped selection of the pair into one function that the app and the harness both call.
- The harness forces host and client apart, hot-reloads weapons and measures bytes → its timing helper sets one pair for every weapon and it has no host hot-reload helper; both are added where a task needs them.

**The latch**
- A switch ends in one place → `switch_target` is cleared at the repoint, refusal, liveness repair, release, the host mirror and resync, and `refuse_local_switch` idles weapons by writing fields directly; planning around it by one `Inventory` operation that clears the target and its latched raise together, used at each of them.
- Dropping the outgoing weapon mid-lower → the target snaps in, ready, with no raise, on today's code. That behavior stays; its latch is discarded there (P14).

**P15, the raise's share of the cooldown**
- Today a cut-short raise leaves its cooldown frozen on the holstered weapon, and `max` keeps it → the weapon tracks recovery owed from its own shot apart from the raise's share, and the raise's share ends with the raise, however it ends.
- At a 1/60 s tick (the harness and the headless driver), f32 residue admits fire one tick after the raise ends for some values, 400, 450 and 500 ms among them. At the shipped 16.667 ms tick it never does, by an arithmetic sweep of 1 to 60000 ms. Ending the share with the raise removes the residue, so a headless run can admit that shot one tick earlier than today. Switch and reload ticks do not move, and neither does shipped play.

**Authoring**
- The change list omits SDK lowering → `read(…)` keeps its expression outside the object, so `defineEntity` must lower `weaponSpeed` in both SDKs, as it does `health`.
- "Not verified": `state(name)` composes with `NumberRef` methods → it does not, in either runtime. A bare `state("x")` is a valid entry, and `runtime.add(state("x"), 1)` does arithmetic. The NPC fixture and the docs use those.
- Research: "spawn seeding writes an NPC's `@state`" → only the engine's own fields are seeded, and `components.tolerance` is the one with an authored number. Row 11's fixture reads that field, `archetype_tolerance`, and an impact policy writes it later. The row holds as written. Speeds are evaluated after that seed.
- An unset `@state` reads 0, which is no fault → `switch: state("x")` runs at 0.1 until something writes `x`. This follows the layer rules the Decision names; the docs say so and show the `runtime.add` form.
- The two parsers locate an error by `entities[i]` and source file → the new messages add the canonical name and key path, and `switch` and `reload` parse one at a time so a wrong type names its entry.
- `classify_layer_read` is shared with `sim` and its messages say "layer parameter" → the caller passes the noun; no fork.
- A hot reload adds a newly authored block to a live wielder → the refresh plan's kind loop does not; planning around it by a `weaponSpeed` pass of its own there, as equipment has.
- Docs: §`components.weapon` "calls its timings baselines" → it has no `lowerMs` or `raiseMs` rows; Task 8 adds them.

**Tick order**
- The tick-start step runs beside `recharge_defense_layers` → that call has two sites, the frame loop and `tick_start.rs`, and the harness drives its own ticks. The step goes in all three.

## Delegated answers
- Whether speed-only resends need a rate cap — no cap is planned: the resend check runs once per rendered frame, so writes within one frame already merge into one payload. Task 7 measures the bytes. If they are out of line with today's control traffic, the figure and the options go to the owner; no cap is added to chase it. **Owner ruling, 2026-12-23, on the measured figure: cap the resends at four a second**, since an effect that moves the speed continuously is expected to be rare. Built as `SentTuning` in `crates/netcode/src/tuning_resend.rs`: a change after a quiet spell goes at once, a run of speed-only changes goes every 15 host ticks and always ends on the last value, and any other tuning change goes at once with the speed of that moment.
- Which NPCs the tick-start evaluation may skip — none: a dormant NPC's switch timers still advance and a script can start its switch. A plain number is never evaluated and a global-only expression costs one evaluation per descriptor, so only entries that read `@state` scale with NPC count. Task 7 times that case.

## AC-to-proof

Rows are numbered in the brief's order.

| AC | Proof | Result |
|---|---|---|
| 1 Example loads alike in both languages; player follows both slots; veteran at 1.25, never evaluated | `weapon_speed_scripting_example_loads_to_the_same_descriptors_in_ts_and_luau`, `player_speeds_follow_their_store_slots` | pending the landing run |
| 2 Parsing, refusals, bounds, one NPC `reload` warning | `weapon_speed_parsers_accept_and_refuse_alike`, `weapon_speed_is_refused_on_a_descriptor_that_wields_nothing`, `weapon_speed_refusals_name_descriptor_and_entry`, `lower_and_raise_reject_60001`, `npc_reload_speed_warns_once` | pending the landing run |
| 3 Clamp, last good value, one warning, hot reload re-evaluates | `speed_clamps_faults_and_warns_once`, `hot_reload_reevaluates_speeds`, `an_action_in_flight_across_a_hot_reload_keeps_its_end_tick`, `a_staged_reload_of_only_the_speeds_reaches_live_wielders_before_any_tick` | pending the landing run |
| 4 Regression guard at speed 1 | `speeds_at_one_change_no_tick` in `sim` and on the co-op harness; the existing switch-timing suites, no pinned tick edited | pending the landing run |
| 5 Composition (P8) | `composition_table`, `one_switch_speed_divides_two_weapons_baselines`, `player_speeds_follow_their_store_slots` | pending the landing run |
| 6 Fire on the tick the raise ends (P15) | `fire_is_admitted_on_the_tick_a_raise_ends`, `fire_is_admitted_on_the_tick_a_shortened_raise_ends`, `own_shot_recovery_outlasts_a_raise`, `own_shot_recovery_outlasts_a_shortened_raise`, `cut_short_raise_owes_nothing_to_the_next` | pending the landing run |
| 7 Writes before and after the evaluation (P1) | `stat_write_applies_from_the_next_evaluation`, `tick_start_evaluates_before_begins` | pending the landing run |
| 8 Nothing in flight moves (P2, P5) | `speed_change_moves_no_running_action` | pending the landing run |
| 9 Re-target, re-select, press mid-raise (P3, P4) | `a_retarget_keeps_the_lower_and_raises_at_the_speed_it_was_pressed_at`, `reselecting_at_a_new_speed_changes_no_latch`, `a_press_mid_raise_lowers_at_the_speed_of_that_press`; NPC: `an_npc_retarget_keeps_the_lower_and_raises_at_the_new_speed`, `an_npc_reselecting_its_weapon_changes_no_latch` | pending the landing run |
| 10 Refusal and drop leave no latch (P14) | `a_dropped_or_refused_switch_leaves_no_composed_raise`, `refused_or_dropped_switch_leaves_no_latched_raise`; host side: `first_shot_after_a_switch_refused_mid_raise_is_admitted_on_its_tick`, `first_reload_after_a_switch_refused_mid_raise_starts`, `a_refusal_that_ended_no_raise_keeps_the_hosts_gate` | pending the landing run |
| 11 NPC speed from `@state`; clip `swap` | `npc_switch_follows_seeded_then_written_state`, `clip_swap_ignores_speed_and_keeps_the_latched_raise`, `lower_ends_on_its_timer_when_the_activity_ends` | pending the landing run |
| 12 Stat change on each tick around a switch, delayed and lossy (P6, P13) | `peers_agree_across_a_stat_change_on_every_tick_*`: delayed and lossy links, each with a shot, a reload at the raise's end and a later reload | pending the landing run |
| 13 Host times from the declared pair (P6, P8, P9) | `host_times_a_switch_from_the_declared_pair`, `host_times_a_switch_from_a_pair_declared_at_the_clients_speed`, `declared_durations_past_the_range_clamp_and_still_switch`, `first_shot_and_reload_after_the_declared_raise_are_the_owners` | pending the landing run |
| 14 Host-local slot sets a remote client's speed; client gets neither slot nor expression | `host_local_slot_speed_reaches_only_its_owner` | pending the landing run |
| 15 A speed change arriving mid-action (P12) | `speed_only_payload_cancels_and_rebuilds_nothing_mid_*`: charge, burst, lower and raise; `switch_speed_change_is_a_new_payload_with_the_same_pawn_tuning` | pending the landing run |
| 16 Re-target with a different raise; superseded refusal (P3, P18) | `retarget_keeps_the_hosts_repoint_and_raises_by_its_own_declared_raise`, `superseded_refusal_keeps_the_retarget_latch`, `superseded_refusal_keeps_the_retarget_latched_at_the_clients_speed` | pending the landing run |
| 17 Re-target after a forced repoint (P7) | `late_retarget_runs_its_own_declared_lower_and_raise`, `late_retarget_takes_its_raise_at_the_speed_it_was_pressed_at` | pending the landing run |
| 18 Resync ignores its duration fields (P10) | `resync_reads_no_durations` | pending the landing run |
| 19 The shipped client's declaration | `shipped_declaration_carries_the_latched_pair`, `shipped_declaration_carries_the_pair_latched_at_the_payloads_speed`, `shipped_resync_declares_no_durations` | pending the landing run |
| 20 Hot reload mid-lower: host, client, NPC (P16) | `baseline_reload_mid_lower_keeps_the_latched_pair` (local, co-op, NPC), `baseline_and_speed_change_mid_lower_keep_the_latched_pair` | pending the landing run |
| 21 Remote reload at the host's value; client meter follows | `remote_reload_runs_composed_and_meter_follows` | pending the landing run |
| 22 Codec round trip, versions, weapon rows byte-equal, nothing to teammates | `switch_declarations_and_outcomes_round_trip_on_the_input_envelopes`, the version pins, `payload_rejects_epoch_21_before_the_switch_speed`, `payload_round_trips_the_switch_speed_and_refuses_one_the_host_never_sends`, `speed_change_leaves_weapon_rows_byte_equal`, `speed_goes_to_its_owner_alone`, `a_stat_changes_nothing_sent_to_a_client_it_does_not_reach` | pending the landing run |
| 23 A dropped weapon takes its new wielder's speed | `picked_up_weapon_uses_the_new_wielders_speed` in `sim` and on the co-op harness, switch and reload | pending the landing run |
| 24 Join with seed, level change, respawn; both landing orders; demotion and unload (P11, P17) | `first_switch_runs_at_the_stats_speed_after_*`: a seeded join, a late seed, a level change, a respawn; `a_join_seed_applies_to_the_joiners_speed_at_once`, `a_level_change_arrives_at_each_seats_own_speed`, `speed_drops_at_demotion_and_unload` | pending the landing run |
| 25 Control bytes per second; tick-start time with many NPCs | `switch_speed_control_bandwidth`, `weapon_speed_step_stress_by_npc_count` (ignored; run by hand); the cap: `a_speed_moving_every_tick_is_resent_four_times_a_second_and_peers_agree`, `tuning_resend` tests | measured, then capped by the owner: a speed that moves every tick costs its owner 40–123 kB/s (0.6–1.8 MB/s before the cap), one change 10–30 kB; the tick-start step takes 62–87 µs at 512 NPCs. See *Measured* |
| 26 Co-op playtest | owner, in-engine | pass: owner, 2026-12-23, before the last merge with `main` |
| 27 Docs coverage; every command and path works from a bundle | owner reads the entry | outstanding manual; `sdk-check` passed, which proves the bundle but does not read the entry |

## Tasks

The integrating executor owns shared contracts, seams, tests run and commits. Workers get the whole brief, research and this plan. Tasks 2 and 3 share no files and run at the same time, in separate worktrees.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | First slice, as the brief names it: declared durations alone, with no `weaponSpeed` anywhere. Add the declaration fields, make the host mirror time from them, and run the `coop--host-switch-timing` harness with the host's `lowerMs` and `raiseMs` forced to differ from the client's. | integrating executor | — | done: `switch_timing_declared` (5 tests) and the existing switch harness green; the premise holds, see *First slice result* |
| 2 | The latch, still without speeds: baselines through `effective()`; durations passed into each lower and raise begin; the latched raise on `Inventory` and the NPC switch record, with its discards; the raise's share of the cooldown (P15); the equip pass returning its pair; the one function the shipped send and the harness share. Rows 6, 9, 10, 16–20 in their speed-free form. | sim worker | 1 | done: `switch_latch_tests`, `switch_timing_latched`, `switch_timing_shipped`, NPC `npc_equipment_reload_tests`; all suites of the six touched crates green, no pinned tick edited |
| 3 | Authoring surface: the descriptor block, both parsers, bounds on `lowerMs` and `raiseMs`, SDK lowering and generated types, expression checks and messages, the NPC `reload` warning. Row 2. | authoring worker | 1 | done: `weapon_speed_load_tests`, parser twins, generated types regenerate byte-equal |
| 4 | Speeds and composition, each in its own module: the evaluator, a host-only component on the wielder, the tick-start step, the on-demand sites (spawn, seat bind, respawn, seed write), the hot-reload pass, the composition function. Rows 3 and 5 (table). | evaluator worker | 3 | done: `weapon_speed_tests`, `weapon_speed_surface_tests`, `composition_table`; the layer tests pass on the shared evaluator |
| 5 | Host-started actions take the speed: local switch and reload, per-shell restart, a remote player's reload, NPC switches by script and by graph. Rows 1, 4–11, 21, 23 (host side). | sim worker | 2, 4 | done: `weapon_speed_tests/{action,npc,client_pass}`, `npc_switch_speed_tests`, harness `switch_timing_speed`; suites of the four touched crates green, no pinned tick edited |
| 6 | Delivery and agreement: `weapon_switch_speed` in the payload, epoch 21, the client composing at the press, and every co-op and lifecycle row on the harness. Rows 12–24. | co-op worker | 5 | done: harness `switch_timing_speed_{agreement,delivery,latched,lifecycle}`, codec tests; combat-model 11, entities 411, netcode 1476, engine 3452 passed; three deliberate breaks each caught. The payload grew 26 bytes past one 1200-byte slice, so three netcode tests' idle pawns dropped their unused slide block |
| 7 | Measure control bytes per second and the tick-start step, and report both. Row 25. | measurement worker | 6 | done: ignored tests `switch_speed_control_bandwidth` and `weapon_speed_step_stress_by_npc_count`; figures under *Measured* |
| 8 | `docs/scripting-reference.md`: `components.weaponSpeed` and the weapon timing baselines. Row 27. | docs worker | 5 | done: section, table rows and changelog; reread "When a speed applies" once 5 and 6 land |

## First slice result

The host drops its own numbers at every site without disturbing a pinned ordering. Beyond the new tests, the whole `switch_timing` suite ran three times with the host's lower and raise forced to 0, 1 and 1500 ms through a throwaway switch, not committed: 38 of 39 tests held each time. The other, `conditioned_switch_during_raise_starts_a_fresh_lower_and_replaces_the_raise_gate`, copies the host's rows onto the client itself, so its client was retimed too and its hardcoded ticks moved; the host followed the client there as well.

`context/lib` changes at landing: `entity_model.md` §Components, `scripting.md` §11, `networking.md` (§What gates, §Remote equip follows client ticks, §Version gates).

## Measured

Shared cloud container, 4 vCPUs, Xeon at 2.10 GHz: the times are not the owner's hardware. Byte counts do not depend on the machine.

**Control bytes to the owning client** (renet datagrams; a moving speed is resent four times a second; *before* is the same run without that cap, at 60 a second):

| Stat | Link | 4 weapons (9.9 kB payload) | 7 weapons (14.8 kB payload) |
|---|---|---|---|
| still | any | 0 | 0 |
| moves once | perfect | 10 kB | 15 kB |
| moves once | 75 ms each way | 20 kB | 30 kB |
| moves every tick | perfect | 40 kB/s (before: 599) | 60 kB/s (before: 897) |
| moves every tick | 75 ms each way | 80 kB/s (before: 1,199) | 120 kB/s (before: 1,794) |
| moves every tick | 45–105 ms, 5% loss | 82 kB/s (before: 1,230) | 123 kB/s (before: 1,841) |

A quiet downlink is about 9.4 kB/s in all. A slow link doubles the figure because Control resends what is unacknowledged after 100 ms, as it does for every tuning send.

A stat that moves rarely (gear, levels) costs little and is sent at once. One that moves continuously cost 0.6–1.8 MB/s, out of line with today's control traffic, so the owner had it capped at four resends a second (*Delegated answers*).

**Tick-start step**, release build, 20,000 ticks, three runs, 1,000 unrelated entities present; median / p99 in µs, worst run:

| NPCs with an expression | Global read | Own `@state` read | Layer step, same entities |
|---|---|---|---|
| 32 | 5.6 / 17 | 6.9 / 22 | 53 / 81 |
| 128 | 16 / 39 | 22 / 46 | 84 / 132 |
| 512 | 62 / 111 | 87 / 152 | 206 / 305 |

512 NPCs cost 0.5% of a 16.667 ms tick at the median, so evaluating every NPC stands.
