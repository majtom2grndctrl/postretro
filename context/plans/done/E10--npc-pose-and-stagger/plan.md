# E10--npc-pose-and-stagger — plan of record

mode: resumable
status: done (landed 2026-12-25; owner checks 41–45 outstanding, row 25 waits for `E16--melee`)
read at: 90ff0306
branch: claude/trusting-wright-ivmlhj

Every source symbol Decisions and Path cite was re-read at `90ff0306`. No Decision premise is false, and no Acceptance row needs restatement. Row numbers below count the brief's Acceptance rows in order: 1–40 automated, 41–45 manual.

## Corrections

- The brief was read at `ead7ca2c0`, 146 commits earlier → the AI files it cites changed since only to carry model glow. Behavior is as the brief describes.
- "Whichever lands second adds the window rows marked **[melee]**" → `E16--melee` is still in `ready/` and no swing window exists in source. Row 25 and the swing-window clause of the entry Decision are not built here. `E16--melee` adds them. Landing this brief adds a line to that brief saying so.
- "Split first: `graph_eval.rs` passes 800 lines" → about 400 of its 1285 lines are code; the rest are tests. Its tests move to their own file. `clip_clock.rs`, `apply.rs` and `compute.rs` split by code as planned.
- "`npc_launch::classify` carries the interim rule" → today a failed own switch reads as *no pose*, so the enemy fires from the eye. The final rule makes it *not aiming*. Row 18 changes that result, and the existing test for it changes with it.
- "Only the script's switch is ignored under a stagger" → scripts reach the mesh by two routes: `impact_effects::play_animation` and `scripting/reactions/animation.rs`. Both need the check, so it lives in one shared function.
- "`resume_recovered_brain_presentation` serves the engine's own revive draw" → only a life-state change and a *deferred* heal call it. An immediate `setHealth` recovery has no hook. A policy can also kill and heal an enemy between two AI runs, so the AI never sees it dead. Every recovery route therefore calls one hook that hands ownership back to the brain at the moment of recovery (rows 10, 11).
- Contact strikes are committed in `apply` before it re-checks for a switch made after compute → the re-check moves ahead of the strike (row 16, ES-11).
- Rows 7 and 38, "across a save and restore" → a save file holds the level, run, slots and seats, and no enemy state (`save_files/document.rs`). The proof is the one the clip clock's restore pins already use: serialize the enemy's components, restore them, and compare with an unsaved run. In a shipped game, no save restores a knockdown yet.
- Row 11, "with the two effects the other way round, the enemy goes straight back to its own animation" → `ImpactPolicyRuntime` applied every health, life-state and status effect of an impact before any `playAnim`, whatever the authored order, a rule from `E16--impact-policy-substrate`. **Owner ruling, 2026-12-25: keep the row as written and change the engine.** An impact's effects now apply in authored order: policies in their selected order, then groups, then effects. Every gate and operand still reads the one snapshot taken before any of them. The change lands in task 3 as its own commit, consumers fixed with it.
- Row 12, "assertions unchanged" → one test in `release_exit_tests.rs` asserted that entering a release draws over a flinch. ES-20 makes that row wait, so the release now enters on the first decide after the redraw. The other assertions are unchanged.
- An enemy whose model never loads fires no shot, where it fired from the eye before. NM-27 asks for this. Its contact strikes still land.
- Stale text the Path does not list: the reference behavior in `sdk/behaviors/reference/entities.ts` and its Luau twin name a flinch activity `stagger`. Row 44 reserves that word, so it becomes `flinch`. `context/lib/entity_model.md` §7c, `context/lib/scripting.md` and `tools/README.md` also describe the old state.
- `limitator.ts` says `playAnim` "never recovers" → false once task 2 lands. Fixed in task 5.
- Landing merged `see-through-surfaces` and `movement--blocking-volumes` from main → glass holds are proposed in `compute/attack.rs` and recorded in `apply`. A flinching or staggered enemy proposes no attack, so it counts no glass hold either.
- `closet-reveal` champion fights from the doorway, short of the room → **owner ruling, 2026-12-25: leave its placement alone in this build.**

## Delegated answers

- Authored name for the flinch route in Rust — `stagger_to` / `staggerTo` becomes `flinch_to` / `flinchTo`. Lowering alone writes it, so no mod can author it and no alias is kept. Save files hold no brain state, so none breaks.
- What makes a row "a row into an attack" (ES-20) — a property of the graph, computed per row when the graph is built, not on each decide. The three cases are an activity that could attack from where the row leads, a stance's hold or release, and a mark the enemy is not already under. Only the last reads the live path.
- How `staggered` reaches code outside the AI crate — `BrainComponent` answers one question, "is the active path staggered", used by entry, the attack gates, target keeping, facing and the script switch check. No caller walks the path itself.
- Where the no-way-out warning lives — in `behavior_lints.rs`, beside the unreachable-activity lint, and through the same log.
- Reveal champion's faction — `closet-reveal` places `closet_champion`, the same enemy on the default enemy faction. On the brute's trooper faction it and the closet's residents fight each other.
- Reveal pose length — the script clears the marker 1.5 s after the door starts to open, so the pose shows in the open doorway.
- Champion health — 300, three times the stock brute. It outlives several knockdowns at the example's limit of 60. The owner tunes it at the playtest.

## Design notes for a resuming session

- One entry, one cut. A flinch and an entry into a staggered activity both end the attack in progress. They share one cut that cancels the burst, spends the clip moment and marks the release as not whiffed. Its brain half runs in compute and its world half in apply, joined by one outcome flag. Only a staggered entry also frees the turn that tick (ES-18). A flinch withdraws a waiting request but leaves a granted turn to its owner (ES-24, ES-26). Task 1 creates the cut and task 2 reuses it.
- `AttackCut` (`crates/ai/src/attack_cut.rs`) is read from the settled path on every tick, never on the entry edge, so no way into a staggered activity can miss it. `BrainComponent::is_staggered` is the one path question.
- Order within a tick: clock begin sees a foreign switch → row selection skips rows into attacks → arbitration grants no turn to a flinching or staggered enemy → apply re-checks for a late switch before any strike or shot → redraw.
- A redraw tick is never an aiming tick. An entry tick is, unless the enemy is staggered.
- 600 ms stays `DEFAULT_RECOVERY_MS`, counted in game time from the first switch. At that limit a new reaction does not extend or restart the flinch (ES-14).
- New modules: `clip_clock/{flinch,release,warnings}.rs`, `apply/{draw,commit,steer}.rs`, `compute/{attack,target,sight}.rs`, `attack_cut.rs`. New tests: `flinch_tests.rs`, `flinch_attack_tests.rs`, `stagger_entry_tests.rs`, `staggered_activity_tests.rs`, each in `crates/ai/src/`. Nothing is added to `ai_tests.rs`.
- Both SDK languages, the typedef templates and their fixtures change in one task.
- A staggered activity that authors no `motion` inherits the outer one, so the recipe and docs say to write `motion: "hold"`.
- A guard inside a staggered activity still reads the outer attack's cooldown, and losing an outer attack's weapon does not evict the enemy.
- `docs/` holds only what a person with the SDK bundle can run.

## AC-to-proof

Unless its result names others, a row passes by the tests in its Proof column.

| AC | Proof | Status | Result |
|---|---|---|---|
| 1 | `an_idle_enemy_redraws_its_own_state_when_the_reaction_ends`; `a_death_clip_on_a_killed_enemy_stays_drawn` | achievable as stated | pass |
| 2 | `a_moving_enemy_stops_and_redraws_for_its_stride` (chase, strafe) | achievable as stated | pass |
| 3 | `a_flinch_ends_at_600_ms_from_its_first_switch` (long, looping, second reaction, shorter than a tick) | achievable as stated | pass |
| 4 | `reactions_on_every_tick_still_redraw_each_600_ms` | achievable as stated | pass |
| 5 | `set_animation_state_flinches_a_brain_and_holds_on_a_plain_mesh` | achievable as stated | pass |
| 6 | `animation_done_counts_from_the_redraw`; `the_enemys_own_switch_back_onto_its_clip_restarts_clip_time` changes with it | achievable as stated | pass |
| 7 | One test each: dormant, closed gate, save and restore, switched back to its own state | achievable as stated | pass: `a_dormant_enemys_flinch_ends_on_its_first_run_past_the_end`, `a_closed_gate_or_a_tick_between_decides_never_delays_the_end`, `a_restored_flinch_ends_on_the_tick_an_unsaved_one_does`, `a_flinch_switched_back_to_the_brains_own_state_ends_the_same_way` |
| 8 | `naming_the_drawn_state_changes_nothing` | achievable as stated | pass |
| 9 | `a_flinch_and_launch_show_reaction_then_airborne_then_own_state` | achievable as stated | pass, with `a_flinched_and_launched_gunner_fires_nothing_until_it_has_landed_and_redrawn` and `a_flinch_ending_early_in_a_launch_draws_the_airborne_clip_at_once` |
| 10 | `a_revived_enemy_drops_its_flinch` (deferred heal, immediate heal, life-state change) | achievable as stated | pass, with `a_revived_enemy_fades_out_of_its_death_pose` and `a_strike_its_death_cut_short_ends_on_revival` |
| 11 | `heal_and_reaction_on_the_killing_hit_read_in_order`, both orders through a real impact policy | achievable as stated | pass. The engine now applies an impact's effects in authored order (Corrections) |
| 12 | Existing `release_exit_tests.rs`, assertions unchanged | achievable as stated | pass |
| 13 | `a_flinch_cancels_a_burst_unspent` (with route, without route) | achievable as stated | pass |
| 14 | `rows_into_attacks_wait_and_others_leave` (plain, `"*"`, rest, hold; attack, windup, selector sibling; retreat, knockdown) | achievable as stated | pass |
| 15 | `a_flinching_enemy_in_line_is_granted_no_turn` (decide tick, between decides) | achievable as stated | pass |
| 16 | `a_contact_strike_does_not_land_during_or_after_a_flinch`; `an_earlier_enemys_strike_flinches_this_one_in_time` | achievable as stated | pass |
| 17 | `nothing_fires_on_a_redraw_tick_and_an_entry_tick_fires` | achievable as stated | pass |
| 18 | `a_failed_own_switch_withholds_shots_until_one_succeeds`; `a_mesh_with_no_animation_fires_from_the_eye` | achievable as stated | pass |
| 19 | `an_activity_with_no_animation_waits_out_the_flinch`, on a hand-built graph | achievable as stated | pass |
| 20 | The brief's example as a TS and a Luau fixture, type-checked and run through real hits | achievable as stated | pass: `the_recipe_as_scripted_puts_the_enemy_down_once_and_it_re_engages`, TS and Luau. `tsc` checks the TS example; the Luau one is checked by running it |
| 21 | `every_route_into_a_staggered_activity_behaves_the_same` (hit, level script, `breakOn`, health guard) | achievable as stated | pass |
| 22 | `entering_ends_each_attack_in_progress`, one case per listed state | achievable as stated | pass |
| 23 | `only_staggered_stops_the_burst`, at the shipped decide rate | achievable as stated | pass |
| 24 | `a_launching_break_gives_one_knockdown` | achievable as stated | pass |
| 25 | — | **[melee]**: not applicable here; `E16--melee` adds it | not applicable: no swing window exists yet. `E16--melee` adds the case |
| 26 | `cover_does_not_end_a_knockdown`, with a control without `staggered` | achievable as stated | pass |
| 27 | `a_staggered_enemy_holds_its_facing` (root, nested, own `"target"`, outer `"target"`) | achievable as stated | pass |
| 28 | `authored_rows_outrank_a_stagger` (`"*"`, outer, `damageInActivity`) | achievable as stated | pass |
| 29 | `pellets_of_one_shot_cause_one_knockdown`, through a real shot | achievable as stated | pass |
| 30 | `a_live_marker_does_not_restart_the_activity`; `broken_while_rising_falls_again` | achievable as stated | pass |
| 31 | `marker_and_play_anim_draw_the_activity` (both orders) | achievable as stated | pass |
| 32 | `markers_across_death_and_revival` (zero health, settled death, `down`, heal on the killing hit) | achievable as stated | pass |
| 33 | `script_switches_leave_a_knockdown_alone`, compared tick by tick with a run without them; the killing-hit and queued-despawn cases draw | achievable as stated | pass |
| 34 | Load rejection in TS and Luau, for an attack, a stance and a mark, shallow and deep | achievable as stated | pass: `an_attack_a_stance_or_a_mark_in_a_staggered_activity_rejects_in_both_runtimes`, `an_attack_a_stance_or_a_mark_at_any_depth_rejects_naming_field_and_activity` |
| 35 | `a_staggered_activity_with_no_way_out_warns_once_naming_it`, one case per kind of row | achievable as stated | pass: `a_staggered_activity_with_no_way_out_warns_once_naming_it`, `a_staggered_activity_with_no_way_out_is_reported_once`, `a_row_of_an_activity_around_a_staggered_one_is_a_way_out` |
| 36 | `an_outer_attack_waits_for_the_stagger_to_end` (attack, mark) | achievable as stated | pass, for an attack, a mark and a selector row |
| 37 | `a_knockdown_without_a_target_ends_in_idle` (never had one, disconnects) | achievable as stated | pass |
| 38 | `a_restored_knockdown_gets_up_through_its_rise` | achievable as stated | pass |
| 39 | `a_marker_with_no_duration_holds_until_cleared` (dormant, targeted, closed gate); `a_marker_that_ends_before_the_decide_does_nothing` | achievable as stated | pass |
| 40 | `WIRE_VERSION` stays 51; no diff to a wire record in `crates/net` or `crates/netcode` | achievable as stated | pass: `WIRE_VERSION` is 51, `crates/net` has no diff, and `crates/netcode` changes only test fixtures |
| 41 | owner, in-engine, `movement-feel` | manual | outstanding: owner. `hits_bring_the_champion_down_and_it_gets_up_and_fights_on` and windowed runs at about two frames a second show the sequence, a cannon burst cut short included; how it reads at full speed is unproven |
| 42 | owner, two peers under the dev lag profile | manual | outstanding: owner |
| 43 | owner, in-engine, `closet-reveal`; the existing surface test still passes for the residents | manual | outstanding: owner. `reveal_champion_holds_its_pose_until_the_script_clears_it_and_then_fights` passes, and so do the residents' existing tests. A windowed run shows the pose held through the door's opening; the champion then fights from the doorway and comes no further |
| 44 | Text check of the reference and SDK comments, then the owner's read | manual | text check passes; the owner's read is outstanding |
| 45 | `the_reference_prints_the_recipe_the_proofs_run` loads the docs' own blocks in both languages and matches them to the proven recipe; then the owner's read | manual | `the_reference_prints_the_recipe_the_proofs_run` passes; the owner's read is outstanding |

## Tasks

Task 0 is the brief's "rename first" and "split first". It changes no behavior and lands as separate commits. Task 1 is the brief's named first slice and nothing more.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 0 | Rename the flinch from "stagger" to "flinch" in engine code (one commit), then split `clip_clock.rs`, `apply.rs`, `compute.rs` and move `graph_eval.rs`'s tests (one commit). Existing tests pass unedited except for names. | worker | — | rename done: the six touched crates pass with unchanged counts. Split done: `postretro-ai` 720 passed, `postretro-sim` 2549 passed, as before |
| 1 | First slice: `staggered` on a root activity entered mid-burst by a marker, using the dev brute clips. | integrating executor | 0 | done: `stagger_entry_tests.rs`, four tests on the real brute body (burst cut between shots and on a due shot, turn freed that tick, control without `staggered`, attacks again after). `postretro-ai` 724 passed. The premise holds. |
| 2 | Flinch ownership and the final aiming rule: every flinch ends and redraws, rows into attacks wait, contact strikes and turn grants hold, revival hands the pose back. Rows 1–19. | worker; executor owns the clock/apply seam | 1 | done: `flinch_tests.rs`, `flinch_attack_tests.rs`, `flinch_recovery_tests.rs`, `attack_turns/tests/tick/flinch_turns.rs`. ai 764, entities 417, sim 2549, netcode 1503, engine 3819 passed. Row 11's one-policy order landed with task 3 |
| 3 | The rest of `staggered` at run time: all attack systems cut on entry, target kept, facing, outer attacks and marks inert, script switches ignored, save and dormancy. Impact effects apply in authored order (owner ruling). Rows 11, 21–24, 26–33, 36–39. | worker; executor owns the shared cut | 2 | done: `staggered_{activity,attack,target,lifecycle}_tests.rs`, `stagger_turns.rs`, `npc_switch_stagger_tests.rs`, `effect_order_tests.rs`. ai 795, entities 417 (all features), sim 2551, netcode 1503, engine 3819 passed |
| 4 | `staggered` as authored: load rejections, the no-way-out warning, TS and Luau types, SDK comments, typedef fixtures, the example running in both languages. Rows 20, 34, 35. | worker | 3 | done: `staggered_attacks.rs` and `behavior_lints.rs` (foundation), `behavior_lowering/staggered.rs` and `tests/staggered.rs` (scripting-core), `staggered_script_tests.rs` (ai), `sdk/type-tests/staggered-knockdown.{ts,luau}`. foundation 265, scripting-core 1365, sim 2551, ai 798, engine 3819 passed; `tsc` clean. The Luau example runs, but no tool here type-checks it whole: `luau-analyze` cannot load the declaration file, so only its activity tables were checked |
| 5 | Content and docs: the champion and poise policy on `movement-feel`, the posed champion on `closet-reveal` in both languages, the poise recipe, scripting reference (including that a hit's effects run in the order written), stale comments, changelog. Rows 43–45 prepared. | worker | 4 | done: `cannon-champion.ts`, both maps, `closet-reveal.{ts,luau}`, reference sections and recipe, changelog, `champion_surface_tests.rs`. engine 3822, ai 799, sim 2551, netcode 1503 passed |
| 6 | Integration: compile both maps, capture stills for the owner's checks where the container can render, the row 40 diff gate, the full relevant test run. | integrating executor | 5 | both maps compile with no new warnings. Stills and a clip came from windowed runs on a software GPU, on a scratch build with the renderer's storage-buffer limit lowered; the knockdown ones used a relit copy of `movement-feel` with only the champion. Headless engine runs show the champion fall, sit, rise and fight on `movement-feel`, and hold its pose on `closet-reveal`. Row 40 holds. Review: two rounds, no must-fix finding, fixes committed. Preflight passes on `4a001411`: fmt, clippy, both release checks, crate graph, 22,832 tests. Landing reruns it on the merge with main; PR 797 holds that result |
