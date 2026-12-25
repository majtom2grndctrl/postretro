# E21--weapon-clips-and-hands — plan of record

mode: resumable
status: approved
read at: d2d8949e

Branch: `claude/lucid-dijkstra-2h3d11`, cut from the claim commit. Every symbol that Decisions and Path cite was re-read there. No Decision premise is false, and no Acceptance row needs restatement beyond row 17, by owner call 2. Nothing was built or run for this plan: it rests on source reading alone. `source-notes/` holds the verdicts, anchors and traps by area, for builders; it is deleted at landing.

## Owner calls at the skim
Plan approved (owner, 2026-12-25), with both calls settled.

1. **A host tick on two accept messages** — accepted (owner, 2026-12-25). `InitiationAccepted` and `ServerSwitchAccepted` gain the host tick, in the snapshot's unit. A reload record that starts before it is cut; one that starts at it or later plays. It rides the wire version step this work already takes and adds no message. The brief left the ordering under *Not verified*: the accepts said whether a cut stood, not when.
2. **An old mount glitch, against row 17** — accepted (owner, 2026-12-25). When one movement clip interrupts another's fade, the drawn body and its mounted gun use different poses for up to 50 ms, so the gun leaves the hand. One fade source fixes it for every body, and row 17 excepts that mount.

## Corrections

**Versions and wire**
- `WIRE_VERSION` 48 and `SNAPSHOT_VERSION` 30 → 51 and 32; this work takes 52 and 33. The tuning epoch is 22 and stays. All are re-checked against `main` before landing.
- `PendingLower` and `RaiseGate` hold what the host knows of a remote switch → they hold client ticks only, and the gate drops the declared raise. Planning around it by recording the host ticks and both durations beside them.
- "In the unit of the snapshot's server tick" → the host seat's presented tick is one lower than the stamp of the state it shows. Planning around it by one named conversion that the record, the mount queue and the shot queue share.
- The equipment queue in `enemy_presentation.rs` is what pawns need → it drops an older due change and an equal one. Pawns get an ordered queue with a short history, for P28 and P26.
- Only a snapshot that carries movement state speaks for the action. One with metadata alone does not clear it.
- A scale change under one state name → the state queue drops it, and an NPC with no strided state skips the client's rate pass. Both carry the scale.

**Outcomes**
- The outcomes settle a cut → the app drops `InitiationAccepted` today. It is surfaced.
- "Until the host accepts or refuses" → a start dropped at intake or cleared by demotion is never answered. A pending cut also ends on a level, pawn or participation change, and after a bounded age.

**Timing**
- P29, "320 ms shells, each spanning 19 ticks" → every sixth spans 20, from the carry. Tests assert the carried series.
- Fitted elapsed for that rule is counted from the action's start and end ticks, not from the state timer, which reads up to a tick differently for raises, lowers and chained shells.
- P29's rule is applied alike on every peer: an action that ends within two ticks of its duration counts as finished. The record cannot tell a shell cut on its last tick from a finished one, so in that window the clip-end mark sounds.
- The state's timer drives the clip to its end → the timer is zeroed on the tick the state ends. The evaluator keeps the last total and completes the clip from it.
- A raise of 0 still spends one tick in `Raising` → the rule reads the latched duration, not the state.
- A shot has no tick on its emission → it is stamped where each tick's events are collected.
- P29's rule on an observer → nothing on the wire names the tick an action was cut on by a drop, a resync or a switch with both halves 0. The next snapshot's stamp stands in, so a cut exactly two ticks early can read as finished there. A put-away, a draw and a cancelling shot name their own ticks.
- P25, an answer that never comes → a start the host drops at intake is never reported, so that weapon's reloads stay hidden from its owner for up to 15 seconds. No shorter bound follows from the link.

**Animation**
- `sample_instance` and `sample_modified_world_pose` are the two samplers → the ghost collector is a third, and the capture receivers place mounts too. All compose alike.
- The renderer owns the fade snapshots, keyed by entity alone → one CPU-side store serves the renderer and the mount sampler, keyed by drawn thing and layer.
- The `upperBody` mask is not kept after load → both model caches keep it.
- P22, a second `wield` in the same state → a one-shot already past its mark cannot time a second swap, and today's timer rule ends that lower. The row is proved on a looping state, and the one-shot case is pinned to the timer.
- The NPC's latched switch speed → only durations are latched. The speed is latched at the press beside them, and outlives the swap until the activity ends.

**Reactions**
- `emits` is "resolved as an activation's is" → only the name is. An activation runs every step on every machine. The clip rule needs a marker that follows `fire`, `onComplete` and `wait`, with an audience path of its own.
- `emits` is bounded as an activation's → it is non-empty and at most 256 bytes. The rule against the built-in address has nothing to match on a clip mark.
- P31's "no second set" covers the steps after the wait. Those before it run each time, as P31 says.

**First person**
- The arms take every offset the weapon takes → as one rigid delta from the weapon's placement. Running the motion on the arms' own placement would pivot at the eye and pull the hands off.
- `ready/E20--scripted-run-capture` → it landed after this work's review ([postretro#783](https://github.com/majtom2grndctrl/postretro/pull/783)), so row 51 takes its first arm. A run drives weapon clips and arms as play does. Its clip marks play no sound and run no reaction, as that brief rules for sounds and gameplay-event reactions.
- P15, no motion-layer weight for a half a clip plays → a stand-in raise cut by an authored `putAway` still eases its weight out over 0.1 s under the clip. Dropping it at once would step the weapon.
- The new viewmodel's `muzzle` is a joint → nothing at runtime reads it, but `solve-weapon-mount --read-muzzle-offset` refuses it. The docs say to read the offset from the rigid pickup model.

**Authoring**
- The stat-driven brief's player test serves `arms` → that test accepts an NPC. `arms` requires `movement`.
- Unknown keys fail load → serde errors name no key path, and the placement errors name the weapon's. `clips` and `arms` parse through the strict block that `viewmodelMotion` uses.
- Asset checks at level install → they run after the models bind; the mount-table check runs before.
- Hot reload of `arms` covers a changed `placement` or `model` → adding or removing the block also waits for the next level load, since nothing preloaded a new model.
- "Docs" → `docs/changelog.md` also takes an Unreleased line.
- The dev NPC in `research.md` §Dev fixture does not exist: no dev content sets `weaponSpeed`. It is added in TypeScript and Luau.

## Delegated answers
- Bend plane — keep the plane of `hold`, and report row 63 to the owner.
- Ease of a release span, and of a grip that appears or goes — the hand eases out over the span's first quarter and back over its last, smoothstep, so it scales with the clip. A new weapon's grip applies at full weight on its first frame, as row 55 asks.
- How the owning client advances a host-started clip — on the clock the HUD's reload meter uses (`TimedSlotTargets`). The procedural dip moves onto it too, so all three end together.
- An action shorter than its fade — shortens the fade to the action's length, so the clip's last pose always shows.

## AC-to-proof

Rows are numbered in the brief's order. "Harness" is the co-op harness in `host_activations/conditioned_tests`. Test names are planned.

| AC | Proof | Status | Result |
|---|---|---|---|
| 1 Example loads alike in both languages | `weapon_clips_example_loads_to_the_same_descriptors_in_ts_and_luau`; type test | achievable as stated | pass |
| 2 Host reload plays `rifle_reload` on the body | `example_rifle_reload_plays_its_body_state` | achievable as stated | pass, on the dev content |
| 3 Host reload plays in the view; `mag_in` runs `magSeated` | `example_rifle_reload_plays_its_view_clip_and_runs_mag_seated` | achievable as stated | pass, on the dev content; and whole through the app's frame |
| 4 Parsers accept and refuse alike, load and reload | `clips_and_arms_parsers_accept_and_refuse_alike`, `clips_refusals_name_descriptor_and_key_path`, `a_refused_reload_keeps_the_live_clips` | achievable as stated | pass |
| 5 Asset errors warn once with their outcome | `each_clip_asset_error_warns_once_and_degrades`, `a_missing_grip_warns_nothing` | achievable as stated | pass; `the_dev_mods_clips_resolve_on_its_own_models_and_sounds` checks the shipped content |
| 6 No `clips` in the tuning payload | `tuning_payload_carries_no_clips`; harness: `a_client_plays_its_own_clips_over_the_hosts_durations` | achievable as stated | pass |
| 7 Spans and points load | `read_clip_events_keeps_a_span_end`, `a_bad_span_end_drops_the_clips_events` | achievable as stated | pass |
| 8 Fitted clip ends with its state | property test `fitted_clip_time_ends_with_its_state` at 30, 60 and 240 Hz | achievable as stated | pass |
| 9 Speed change between and during reloads (P6) | `a_reload_keeps_its_latched_pace` | achievable as stated | pass |
| 10 Event windows and loop wraps (P1, P2) | `events_fire_once_in_order_across_any_step`, `a_loop_fires_each_event_once_per_pass` | achievable as stated | pass |
| 11 Owed events before the next action (P18, P29) | `a_finished_action_pays_its_events_first`, `a_cut_action_fires_nothing_later`; both again on the harness | achievable as stated | pass |
| 12 Per-shell reload, cancelled by fire (P3) | `each_shell_plays_once_and_fire_cancels_the_rest` | achievable as stated | pass |
| 13 Switch mid-reload (P4) | `a_switch_press_cuts_the_reload_without_a_step` | achievable as stated | pass, into a `putAway` clip and into the procedural lower |
| 14 Zero halves (P5) | `a_zero_half_plays_no_clip_and_no_event` | achievable as stated | pass |
| 15 `fire` for every shot source | `every_shot_restarts_fire`, `charge_wait_dry_and_silent_shots_play_no_fire` | achievable as stated | pass; `a_dry_and_a_silent_pull_show_no_shot` on the harness |
| 16 Only `idle`, only `reload` | `idle_holds_under_every_unauthored_action`, `a_reload_only_weapon_rests_elsewhere` | achievable as stated | pass |
| 17 Bit-equal without clips | `without_clips_every_pose_is_bit_equal`, against the claim commit's samplers restated in the test on pose kernels unchanged since it | achievable as restated by owner call 2 | pass |
| 18 Legs and locomotion untouched | `a_body_action_leaves_legs_and_locomotion_alone` | achievable as stated | pass |
| 19 Modifiers over the composed pose | `modifiers_run_over_the_composed_pose`, `hit_zones_and_muzzle_ignore_the_action_layer` | achievable as stated | pass |
| 20 No `upperBody` tag | `an_untagged_model_takes_the_action_on_every_joint` | achievable as stated | pass |
| 21 Fades, and a fade cut by a fade (P21) | `action_fades_follow_the_incoming_entry`, `an_interrupted_fade_continues_from_the_drawn_pose`, `the_mount_stays_in_the_drawn_hand` | achievable as stated | pass; `a_change_told_late_leaves_from_the_pose_last_drawn`, and on a lossy link |
| 22 NPC plays nothing on its layer | `an_npc_with_the_states_plays_no_body_action` | achievable as stated | pass |
| 23 Observer follows the shipped record | harness: `an_observer_follows_the_record_on_delayed_and_lossy_links` | achievable as stated | pass |
| 24 Late join mid-reload (P7, P19) | harness: `a_late_joiner_starts_at_the_current_phase` | achievable as stated | pass |
| 25 Event at time 0 on arrival (P24) | harness: `a_first_event_fires_once_on_arrival_but_not_for_a_joiner` | achievable as stated | pass; `a_reload_lost_behind_an_unacked_baseline_starts_on_its_tick_and_pays_every_event` |
| 26 `fire` starts with its sound (P8) | harness: `fire_clip_starts_with_the_cue` | achievable as stated | pass |
| 27 Cue against record (P8, P20) | harness: `a_later_cue_ends_the_record_for_good` | achievable as stated | pass |
| 28 Client pawn's shot on the host seat | harness: `the_host_seat_plays_fire_on_the_presented_tick` | achievable as stated | pass |
| 29 Cue for a weapon not drawn (P26) | harness: `a_cue_for_another_weapon_sounds_but_plays_no_clip` | achievable as stated | pass |
| 30 Remote switch on both peers (P11) | harness: `a_remote_switch_shows_put_away_then_draw` | achievable as stated | pass |
| 31 Mount changes at the presented repoint (P17) | harness: `mount_entries_and_draw_change_on_one_frame` | achievable as stated | pass; `a_shot_before_the_lower_plays_the_outgoing_weapons_fire`. Limit: an observer can show the mount without its `draw` one tick late, longer after loss |
| 32 Every other weapon change (P28, P33) | harness: `every_weapon_change_waits_for_its_tick_in_order` | achievable as stated | pass |
| 33 Unseen and distant bodies still sound | `body_events_do_not_depend_on_the_body_being_sampled` | achievable as stated | pass; `a_body_out_of_sight_sounds_like_one_in_view` over real mesh collection. No body is thinned while its clip moves, so a thinned one is shown at rest and on a held last frame |
| 34 Owning client's view starts on the record (P9) | harness: `the_view_reload_starts_from_the_record` | achievable as stated | pass |
| 35 Prediction outranks the record until answered (P25) | harness: `a_pending_cut_outranks_the_record` | achievable as stated | pass; `a_refused_shot_returns_to_the_shell` |
| 36 Reload of a weapon not in hand (P30) | harness: `a_reload_of_another_weapon_shows_nothing` | achievable as stated | pass |
| 37 Meter ends with the clip or the dip | harness: `the_meter_ends_with_the_clip_or_the_dip` | achievable as stated | pass. After a predicted cut the HUD meter runs on for about a round trip |
| 38 Refused while lowering (P10) | harness: `a_refusal_mid_lower_returns_to_the_record` | achievable as stated | pass; `a_press_on_the_tick_of_a_refusal_cuts_the_weapon_given_back` |
| 39 Refused after the draw began (P27) | harness: `a_refusal_after_the_draw_restores_the_old_weapon` | achievable as stated | pass |
| 40 Held fire and a blocked switch (P23) | harness: `a_reload_the_client_never_cut_plays_to_its_end` | achievable as stated | pass |
| 41 Who hears what, locally and as an observer | `no_mark_sounds_twice_on_one_machine`; harness for the observer | achievable as stated | pass; `only_a_sound_that_can_play_voices_a_reload` |
| 42 Host hears a client's reload once | harness: `the_host_hears_keys_or_marks_never_both` | achievable as stated | pass |
| 43 Client's own mirror body | harness: `a_clients_own_body_follows_the_record` | achievable as stated | pass |
| 44 `emits` runs on one machine under its own rule | `a_clip_mark_runs_presentation_steps_only`, `a_clip_mark_ignores_audience`; harness for host and client | achievable as stated | pass |
| 45 A `wait` outlives the action (P31) | `a_clip_marks_wait_outlives_the_action_and_dies_with_the_level` | achievable as stated | pass |
| 46 Codec and versions | `weapon_action_and_rate_scale_round_trip`, `an_action_off_a_pawn_is_refused`, `a_scale_out_of_range_is_held` | achievable as stated | pass; wire 52, snapshot 33, tuning epoch 22 |
| 47 Skinned viewmodel is posed | `a_skinned_viewmodel_plans_its_clip_pose` | achievable as stated | pass |
| 48 Handovers (P15) | `each_clip_replaces_only_its_own_stand_in`, `a_vault_lowers_a_fully_authored_weapon` | achievable as stated | pass |
| 49 View-feel scale and reduced motion | `clips_ignore_view_feel_scale` | achievable as stated | pass; `clips_present_alike_at_every_view_feel_setting` |
| 50 Full palette, shared seed | `the_first_person_group_survives_a_full_palette`, `a_body_sharing_the_viewmodel_seed_keeps_its_fade` | achievable as stated | pass |
| 51 Capture, or tick-only sampling | `viewmodel_draws_the_reload_clip_and_the_arms_at_its_tick` (needs a GPU adapter); without one, `a_capture_mid_reload_draws_the_reload_at_its_tick` | achievable as stated, first arm | pass, equal bytes from two processes, on a software Vulkan adapter, rerun after the last merge; `manual-tests.md` part C runs it on a hardware GPU |
| 52 Palms meet grips | `each_palm_meets_its_grip_at_rest_in_clips_and_through_fades`, `hands_without_grips_hold_and_no_weapon_plans_no_arms` | achievable as stated | pass |
| 53 Motion layer does not change the solve | `the_arm_solve_ignores_the_motion_layer` | achievable as stated | pass |
| 54 Reach limits | property test `any_grip_distance_gives_finite_unstretched_arms` | achievable as stated | pass |
| 55 Release spans (P12) | `a_release_span_returns_the_hand_without_a_step`, `a_weapon_change_carries_no_release_over` | achievable as stated | pass |
| 56 NPC `wield` at switch speed (P13, P22, P32) | `a_wield_swaps_at_its_mark_over_the_latched_speed`, `a_flinch_plays_at_its_own_rate`; netcode test for the client and a late joiner | achievable as stated | pass at 0.5, 1, 2, 4 and 10; `a_client_draws_a_hosts_wield_at_the_speed_its_lower_latched` |
| 57 Drop, level install, pawn change, pickup (P16) | `drop_install_and_pawn_change_end_the_action`; harness for every peer | achievable as stated | pass |
| 58 Downed or killed and back (P16) | harness: `a_downed_pawn_returns_to_the_current_phase` | achievable as stated | pass; `a_reload_outlasts_the_downed_state_and_the_respawn` |
| 59 Hot reload (P14) | `a_renamed_clip_keeps_its_progress`, `a_removed_entry_returns_the_stand_in`, `arms_placement_applies_and_model_waits` | achievable as stated | pass |
| 60 Snapshot bytes and frame cost | figures from the harness and from a CPU timing of the sampling | measure and report | measured, no target set: 209 B/s for one reload, 747 B/s for nine; a playing body 9.5 µs a frame, a fading one 23.2 µs, first person at most 5.1 µs, all in a dev build (`measurements.md`) |
| 61 Co-op playtest | owner, two machines | manual | outstanding: `manual-tests.md` part D |
| 62 First person with rifle and arms | owner, in-engine | manual | outstanding: `manual-tests.md` part A |
| 63 Extreme grips, elbow through the reload | owner, in-engine | manual | outstanding: `manual-tests.md` part A; the left wrist bent 81–89° in the dev reload, which the owner rejected; `grip_l` re-authored, and it now peaks at 39° |
| 64 Fast NPC draw | owner, in-engine | manual | outstanding: `manual-tests.md` part B |
| 65 Docs from a bundle | commands run from a bundle built by `sdk-check`; owner reads | manual | outstanding: the owner reads the pages. `sdk-check` passed before the last two merges of `main`; rerun it at landing |

## Tasks

Task 1 is the slice the brief's Path names. The integrating executor owns shared contracts, seams, Cargo and commits. Workers implement one task each and self-review before reporting.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | First slice: in single player, the action layer plays the library's `reloading` clip on the dev player's body from local weapon state, under the waist split, aim bend and foot IK, with the rifle in the hand, without touching the base layer's clock or the hit-zone pose | worker | — | done — the masked layer composes under split, aim bend and foot IK on the real dev body; `anim/layer_tests.rs`, `weapon_actions/{tests,dev_body_tests}.rs`, `hit_zones_action_layer_tests.rs`. Hips stay with the legs, so a reload over crouch-walk lifts the torso 10–30° and walking sways the shoulders about 21° instead of 7°: a look for the owner to judge on screen |
| 2 | Authored surface: `weapon.clips` and `components.arms` in both parsers, shape errors, SDK types and type tests, preload and hot-reload deferral of the arms model | worker | 1 | done — `weapon_clips*` tests in scripting-core, netcode and the engine; generated types match |
| 3 | Clip spans, fitted clip time and the event windows, as pure functions with their property tests | worker | 1 | done — `model/src/clip_playback/`; `clip_playback`, `clip_events` and sim `clip_time_tests` |
| 4 | NPC `wield` rate on the host: the latched speed, the clip clock, flinch and throw | worker | 1 | done — `MeshAnimation::rate_scale`, `sim/wield_pace.rs`; ai `speeds` tests, entities `rate_scale` tests |
| 5 | Body actions complete on the local pawn: selection, link, fades with one CPU fade store, all three body samplers, asset warnings | integrating executor and worker | 2, 3 | done — fade store and samplers (`model/src/fade_store.rs`, `anim/drawn.rs`; `the_mount_stays_in_the_drawn_hand*`, `a_body_with_no_action_draws_exactly_as_before`); the driver is `postretro/src/weapon_actions/` (`track/`, `clip_links.rs`, `local.rs`), 52 tests with the names above |
| 6 | Wire: the action record, the NPC scale, the accept ticks, one version step; the host's record filler; the client's NPC rate | worker | 4, 5 | done — `net/wire/weapon_action.rs`, `netcode/{host_ticks,weapon_action_records,client_accepts}.rs`, `client/enemy_rate_scale.rs`; `switch_timing_weapon_actions` on the harness; wire 52, snapshot 33 |
| 7 | Other pawns: mount changes on the presented tick, records and cues on an observer and the host seat, late join, body event sounds, reload keys on the host; the harness gains a render clock, cues and a mid-run joiner | integrating executor and worker | 6 | done — `netcode/pawn_weapons.rs`, `weapon_actions/peers.rs`; 24 harness tests in `conditioned_tests/watched/` with the names above |
| 8 | Skinned viewmodel: view entries, fades, first in the palette, motion-layer handover, view event sounds and reload keys | worker | 5 | done — `weapon_actions/{view,view_links}.rs`, `frame_systems/viewmodel_render.rs`; `view_tests`, `clip_handover_tests`, `viewmodel_render_tests` |
| 9 | Clip-mark reactions: the presentation-only rule through `fire`, `onComplete` and `wait` | worker | 8 | done — `FireOrigin::ClipMark`, `reaction_dispatch/clip_mark.rs`, `weapon_actions/clip_marks.rs`; `clip_mark*` tests |
| 10 | Owning client's view and own body: prediction against the record, refusals, the shared reload clock | integrating executor and worker | 7, 8 | done — `weapon_actions/{client.rs,host_reload/}`, the own pawn in `netcode/client/pawn_weapons.rs`; owner tests in `conditioned_tests/watched/` with the names above |
| 11 | Arms and hand IK: masks, palm and grip frames, the arm solve, release spans, the arms instance | worker | 8 | done — `model/hand_ik.rs`, `frame_systems/viewmodel_arms.rs`, `weapon_actions/arms.rs`; `hand_ik`, `viewmodel_arms` and `arms` tests |
| 12 | Lifecycle and hot reload across peers and views | worker | 9, 10, 11 | done — five holes fixed; `weapon_actions/{hot_reload,lifecycle,app}_tests.rs`, `watched/hot_reload_tests.rs`. `no_store_outlives_its_level` walks every store |
| 13 | Dev content (rifle, shotgun, player, NPC in both languages), docs, changelog, measurements, a manual test script | worker | 12 | done; `measurements.md` holds row 60's figures |

Tasks 2, 3 and 4 may run at once in worktrees. So may 9, 10 and 11.
