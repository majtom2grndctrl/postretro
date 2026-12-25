# E25--seamless-seam — plan of record

mode: resumable
status: approved
read at: caf2a1aa1

**This plan covers checkpoint 1 only**, in one pull request into `main`. Branch `e25-seam-settle-before-commit`. Checkpoints 2 to 4 each extend this file and get their own approval and pull request.

Every source symbol the Decisions and Path of checkpoint 1 cite was re-read at caf2a1aa1. No Decision premise is false. No Acceptance row needs restatement. Between the brief's read (983985bd3) and here, the headless-run work changed the install files only in comments, one widened visibility and one re-export; the brief's Path claims about them hold.

## Owner rulings
- **Approval (2026-12-22).** Plan approved, with one change: players see no loading bar. A bar in developer and SDK builds helps design and development, so the two separate.
  - The engine's fallback loading screen loses its bar and keeps the logo.
  - Developer and SDK engines draw an engine-owned bar over whichever loading tree shows, so a game's own tree needs none. The gate is `any(debug_assertions, feature = "dev-tools")`; a player payload's release engine has neither.
  - `loading.progress` stays, and stays bindable: a game that wants a player-facing bar can still author one. The dev content's trees drop theirs.
  - The progress counter, the settle share and the frame that decides the commit do not change. No Decision or Acceptance row changes.

## What a player sees change
- **The commit's pause moves to the end of the load.** Today it falls part-way through. After this it comes last and that frame draws the level. Over a still loading screen the pause does not show; an animated one stops for it. Its length is measured before and after (Task 14). In a developer build the bar is already full when it comes.
- **A mover closed at spawn now blocks an arrival.** Today no arrival check at install sees a mover, because mover poses are published only by a tick, so a classic seam crossing can land a player inside a closed door. The brief's Decision resolves with movers at spawn state, so that player now falls back to a player start, with today's warning.

## Scope and landing
- Not here: window resizes, PRL id 63, prefetch, the blind check, the swap, the fit guard, the stepper's cap.
- After this lands, the brief stays in `in-progress/` and U3 stays unticked in `roadmap.md`: three checkpoints remain. This replaces the skill's "move to done" step. `status` returns to `proposed` when checkpoint 2 is planned.
- Landing updates `boot_sequence.md` §1, §3, §4, §9, `rendering_pipeline.md` §4 and `networking.md` §Slot lifecycle for what checkpoint 1 built. What later checkpoints build stays marked not built.

## Corrections
Source facts the brief or `research.md` states differently, and how the build plans around each.

- "The SH term of `Session::settle_report` … before commit it reads installed, with its sampleable words landed, instead" → the controller's `Sampleable` already means that the renderer's promotion landed (`sh_streaming/outcome.rs`). The renderer promotes an unpublished set's settle clusters on landing, and the settle report keeps its test. Same meaning, no new state.
- "Settling is post-commit, so the drains reach B once it publishes" → a lightmap drain that finds no published set answers `NotStreaming`, which declines lightmap streaming for the whole level (`apply_lightmap_drain`). No interim commit may run a bundle's lightmap drain against the published set.
- "`install_prepared` retires the previous SH session first" (`research.md` §1) → it retires every session and the issuer. Per-load state removes that path.
- "A's drains all run before B's" → A's SH drain runs inside `render_frame_indirect`, after its lightmap and probe drains and just before the surface acquire. It moves out, ahead of the frame call, for every caller, capture included. The mover depth-tile write that shares its wrapper stays once a frame.
- "A drain of B's whose fixed work no longer fits its share does not run", "B takes no unit" → both are new. `FrameBudget` always gives a pass its first unit, and SH's budget never drops below its base. The skip is decided before B's batch is handed over: a batch refused late counts as a rollback, and eight in a row decline the resource (P68).
- "one read issuer" → routes are keyed by resource alone, the queue's capacity is fixed at spawn, one cancel flag stops the whole thread, and a failed delivery ends it. The engine-owned issuer keys routes by load, retires one load's routes on its own thread with no join, and never coalesces or orders by offset across two files.
- "`start_reads` … thread join" → the frame thread never joins; a new level's reads wait until the old threads have finished. With one issuer that wait goes, in the loading-screen order too.
- "one read issuer" keeps its meaning, on two threads that take turns. One thread cannot meet P24: an OS read cannot be cancelled, so a retired load's blocked read would hold up the other load. The second thread idles unless that happens. One queue, one order, and one read at a time otherwise.
- "Streaming reads `script_time`" → true, and during Settling that clock stands at 0. On a running clock, SH's timed re-ask after a whole-map cap refusal can fire during a settle. The set stays unsettled until it lands, as today. Read failures retry on demand returning, not on time, so the failed-read row is unaffected.
- "`spawn_pose.rs` resolves from … mover colliders" → it passes the colliders with an empty pose table, so movers block nothing at install. One source of spawn-state mover poses serves the pre-commit resolution, the commit's and the host's hints; otherwise P15's warning would fire on every map with a closed door at its arrival.
- "one resolver" for the presented pose → no function computes it today: install's camera step writes `App::camera`. The held pose becomes a value of the load, which a hint can move, and `App::camera` is written at the commit.
- A pawn's eye height and the host's hint already differ for a descriptor whose spawn life state crouches: the hint always uses the standing height. One helper serves the spawn, the hint and the resolver, which corrects the hint.
- `--start-pose`, Continue's saved seam pose and a client's hint are each taken once, and an unknown checkpoint name warns. The pre-commit resolution peeks, and warns nothing the commit will warn.
- "The identity stage sends the relevel" → that stage also publishes the level's parity and identity, which admission, hints and the reveal read. Its net half moves to the host's bundle-ready frame and the commit mints no second life. The rest stays at the commit.
- Relevel at bundle-ready keeps a client held, not refused: participation already requires the host's reveal, which publishes at the commit (`participation_cause`). Same meaning as P88.
- "A cancelled load emits no geometry-install event" → today that event goes out when the bundle is taken, since nothing can cancel it afterwards. It moves to the commit.
- "Resume does not restore it" (*Every entry*, row 12) → the held bundle is never restored. A command-line boot map loads again from the start after a resume, as it does today, because resume re-drives boot to its destination. Same meaning.
- §3's table and `research.md` §1 omit install steps that the stage list must hold: environment volumes and planar candidates, `session_players.begin_level`, the join seed, segment A's resets, spawner resolve, traps and trigger pools, the weapon-mount and zone checks, the seat bind before `levelLoad`, `progress_already_met`, the binding tables built after `levelLoad`, player events, the own pawn's weapon attachment and host registration, playback's hooks, and the clock resets. The full list goes in the stepper's module.
- Host registration ahead of `levelLoad` (Decision, Commit stepper) shifts network ids where `levelLoad` itself spawns something replicated: movers, teleporters and ghost links now number before those spawns, and go ahead of them in a join's baselines. Placements and the own pawn keep theirs, and a level whose `levelLoad` spawns nothing keeps every id. Accepted: ids are per session, never saved or shown to a script, and registration ends before the first snapshot.
- The headless driver runs the world-CPU stages through `install_world_cpu`, guarded by byte-identity tests. It keeps one call that runs every stage at once, over the same list.
- Camera-route playback replaces the held pose during Settling and arms at install. It moves with the settle: a route holds its first pose before the commit, and a route that does not match its level still stops the run before any world frame.

## Delegated answers
- **Commit-edge Line C marks** — `load_dispatch, bundle_ready, commit_checks, settle_hold, commit_frame, first_level_frame`. Beside a running level, `bundle_held` and `running_release` sit before `commit_frame`. `commit_checks` leaves the `commit_frame` group because it runs at bundle-ready. `reveal` retires, since the edge is inside the commit frame. `settle_hold` runs to the start of the commit frame, so the stages still sum to the load.
- **The entry line** keeps its name, `[Settling] entry`, and its fields. "Reveal frame" fields read the commit frame.
- **When the commit runs** — the frame after the settle answers. The deciding frame paints the bar at 1.0; the next redraw drains requests first, then commits and draws. This is today's two-frame shape, and it is what P20 needs.
- **The beside verb's edge** — until checkpoint 4 it applies the loading-screen column. It stays test-only, and its tests name B's settle cells.
- **Commit-frame compose cost, B's settle progress beside A** — measured and reported in Task 14 (the second offscreen only, since no production verb loads beside a level yet).
- **Stepper cap, generated distance, six-face walk cost** — checkpoints 3 and 4.
- **File splits** — `settling.rs`, `lifecycle_world_cpu.rs`, `sh_streaming.rs`, and the streaming step out of `frame_loop/mod.rs`. `session/mod.rs` is not split: this work leaves it shorter, since two streaming fields become one, and three open branches edit it (PR #771, E16's weapon timings, headless release runs on `claude/nice-curie-ti2ezg`).

## AC-to-proof

Rows are numbered within their heading. "Offscreen GPU" tests skip without an adapter; this Mac runs them with `POSTRETRO_REQUIRE_GPU` set.

### Closes in checkpoint 1

| AC | Row (short) | Proof | Status | Result |
|---|---|---|---|---|
| Entry 1 | Five entries each commit after settle or timeout; no tick before; no miss fallback on the first frame | one App test per entry, offscreen GPU, reading tick count and miss counters | achievable as stated | **Pass.** `every_entry_commits_only_once_settled_and_first_draws_no_miss`, `an_entrys_first_frame_draws_every_lightmap_block_and_probe_resident`, `a_set_short_at_the_deadline_times_out_there_and_not_before`. That no tick runs before the commit is pinned by source order, since a redraw needs an event loop |
| Entry 2 | Installed SH with landed words and no compose answers settled | renderer test on an unpublished set; App test that an SH level's entry settles well short of the timeout with no compose run | achievable as stated | **Pass.** `a_settle_cluster_is_sampleable_with_no_compose_and_another_is_not` |
| Entry 3 | A 200 ms held frame adds no tick (P1) | App test with scripted instants | achievable as stated | **Pass.** `a_commit_frame_ticks_nothing_after_a_long_hold_and_a_slow_commit`, `both_interpolation_endpoints_hold_the_presented_pose` |
| Entry 4 | Commit-edge table, one entry line, none when cancelled | one assertion per table row; log capture. Loading-screen column only | partly open: seam-swap column and swap line, checkpoint 4 | **Pass** for the loading-screen column, one test a row; `an_entry_logs_one_settle_line_after_its_commit_frame`, `a_cancelled_hold_logs_no_settle_line`. **Open:** seam-swap column and swap line, checkpoint 4 |
| Entry 5 | World-less frames clear only what no load owns | App test over a Loading frame mid-settle and a Frontend frame | achievable as stated | **Pass.** `a_loading_paint_and_a_frontend_frame_release_no_streaming` |
| Entry 6 | Client settles from its hint; a later hint moves it, timeout unchanged (P3) | in-process host and client pair | achievable as stated | **Pass.** `a_hint_mid_settle_moves_the_settle_set_the_client_enters_on`, `a_hint_mid_settle_leaves_the_timeout_running` |
| Entry 7 | Pre-commit pose over the bundle, blocked arrival, mirror-only block, P15 | App tests on a door fixture and the planar fixture; log capture for one warning | achievable as stated | **Pass.** `a_door_closed_at_spawn_state_blocks_the_arrival_on_both_sources_and_warns_once`, `a_held_frames_mirror_settles_the_rooms_only_it_shows`, `a_commit_that_presents_another_pose_warns_once_naming_both` |
| Entry 8 | No `BootState::Settling`; source pins moved | source test plus the re-pointed pins | achievable as stated | **Pass.** `settling_is_no_boot_state`, `only_a_held_frame_drains_as_settling` (source pins) |
| Entry 9 | Failed read holds to the timeout, then commits and counts | App test with a failing block source and scripted instants | achievable as stated | **Pass.** `a_failed_read_holds_to_the_timeout_then_commits_with_misses` |
| Entry 10 | Commit frame composes and draws its settle set (P21, P25, P69, P80) | offscreen GPU: composed rows read back with a `levelLoad` light change; injected no-surface and compose failure; eviction reuse | partly open: P21's stepper-last-frame half, checkpoint 4 | **Pass** for P25, P69, P80 and P21's loading-screen half: `the_commit_frame_composes_the_light_its_level_load_changed`, `a_failed_first_compose_is_a_miss_until_one_covers_it`. **Open:** P21's stepper-last-frame half, checkpoint 4 |
| Entry 11 | Checks at bundle-ready; relevel and hints then (P44, P88, P91) | in-process pairs, one per pin; a failing check asserts no settle began | achievable as stated | **Pass.** `a_check_that_refuses_a_bundle_fails_its_load_and_touches_nothing_else`, `a_host_names_only_a_bundle_that_passed_its_checks_and_beside_a_running_level_at_the_commit`, and the P44, P88 and P91 tests |
| Entry 12 | Request or suspend cancels a settle (P2, P20) | App tests on each route: set, streaming state, seats, telemetry event | achievable as stated | **Pass.** `a_cancel_on_any_held_frame_or_after_the_decision_commits_nothing`, `every_cancel_of_a_held_bundle_releases_its_set_and_its_streaming`, `telemetry_load_cancelled_while_held_emits_nothing` |
| Load 1 | Shared cap, admission rank, A's reads and decodes first (P77) | issuer and decode-pool model tests; beside-verb test against a run with no second load | partly open: the planar exception past A's window size (P38), checkpoint 2 | **Pass** through the beside verb: `a_settle_beside_a_running_load_drains_to_the_play_budget`, `a_beside_loads_settle_leaves_a_settled_running_loads_residency`. **Open:** P38, checkpoint 2 |
| Load 2 | A's drains first, B's skip and resume, lane rank, shared limits, B's waits (P66, P68, P78, P79) | test-clock tests through the beside verb | partly open: a resize step A waits on (P75), checkpoint 2; a D8 settle lifting the budgets and the door's wait, checkpoint 4 | **Pass** through the beside verb: `a_held_level_streams_on_what_the_running_one_leaves_and_its_commit_keeps_it`, `the_running_levels_gpu_work_comes_out_of_the_frames_one_set_of_counts`, `a_settle_lifts_its_drains_bounds_only_with_no_other_load`. **Open:** P75, checkpoint 2; the D8 clauses, checkpoint 4 |
| Load 3 | One monotonic streaming clock; probe fades (P47, P50, P58) | tests across unload, install and a beside commit | partly open: across a swap and D8 (P47, P58), checkpoint 4 | **Pass** for unload, install and a beside commit: `streaming_time_runs_on_across_an_unload_and_an_install`, `a_landed_probe_fades_only_when_a_frame_already_draws_its_load`. **Open:** swap and D8, checkpoint 4 |
| Load 4 | Releasing one load leaves the other (P24) | beside-verb cancel and commit with reads in flight | achievable as stated; re-run on real prefetch and swap at checkpoints 3 and 4 | **Pass** through the beside verb: `a_beside_load_comes_and_goes_with_the_running_loads_reads_in_flight`, `an_ended_loads_second_route_starts_no_read_while_its_first_retires` (a gap the review found). Re-run at checkpoints 3 and 4 |
| Stepper 1, part | At `levelLoad` every placement is registered; what it spawns registers that frame (P87); a loading-screen commit runs the whole list on one frame | registry, host and sprite state read at the `levelLoad` stage; stage-by-stage run equals the all-at-once run | loading-screen clauses close; the rest, checkpoint 4 | **Pass** for the loading-screen clauses: `stage_by_stage_equals_one_whole_run`, `a_client_sees_what_level_load_spawned_once`. **Open:** the rest, checkpoint 4 |
| Manual 5 | A classic level entry still reads as one | owner, in-engine: boot map, catalog load, restart, menu backdrop, and a co-op relevel if a second machine is at hand | manual; provable here, since every classic entry takes the new path | **Pass** (owner, 2026-12-24): play-tested by hand, nothing looked broken. Which entries were tried, and whether co-op was, is not recorded. What the machine showed before 0.4.0 merged in: 73 of 73 still pictures match the starting build byte for byte, and Task 14's load times |

### Stays open, by checkpoint

| Rows | Closes at |
|---|---|
| *Seam window and fit guard* 1–16; clauses of 1, 4, 8–12 and 16 that need a prefetch target or a swap | 2; those clauses 3 or 4 |
| *Blind check and holds* 1; the walk and compiler-warning clauses of 2 | 3 |
| *Blind check and holds* 3–7; row 2's `levelLoad` warning | 4 |
| *Swap commit* 1, 2 | 4 |
| *Commit stepper* 1 (swap-frame, cap and two-sweep clauses), 2–10. Row 10's "neither does a loading-screen commit" is tested with the warning | 4 |
| *Swap presentation* 1–8. Row 1's "a loading-screen entry resets both level clocks as today" also holds here, under Load 3's tests | 4 |
| Manual 1, 2, 4 | 4 |
| Manual 3. Task 14 reports the Mac's loading-screen commit frame; every other figure needs a swap or a window | 4 |
| Hub AC 13, its "first frame draws settled" half for classic entries | here, by Entry 1 and 10 |
| Hub AC 10–12, 14–21, and the rest of 13 | 2 to 4, with the rows above |

## Tasks

Tasks run in order on the feature branch, one commit or more each, with this file updated in the same commit. The Path names the whole checkpoint as its first slice and nothing thinner, so tasks follow dependency at full scope. Each builder gets the brief, `research.md`, the routed docs, the Acceptance rows and R1–R4 word for word, and does one self-review and fix round. The executor integrates, runs Cargo and commits.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Baseline pictures from the saved starting-commit engine over the baked dev maps, for byte comparison later. Pilot first | measurement agent | — | done: 73 scenes over 19 maps, two runs byte-identical. Baked maps read their level scripts from the live `content/dev/scripts`, so Task 14 first checks those have not changed |
| 1a | Loading bar in developer and SDK builds only (Owner rulings): tests for both sides of the gate, dev trees, `docs/` and `boot_sequence.md` §1 | builder | — | done: `player_build_draws_only_the_chosen_tree_and_a_developer_build_adds_the_bar_on_top` and three more. Also fixed: the fallback drew the logo at 489 px where the splash draws 640, so it shrank at the hand-off (`fallback_loading_tree_draws_the_logo_where_the_splash_does`) |
| 2 | Behaviour-preserving splits (Delegated answers), each its own commit, source-text pins re-pointed | builder | 1a | done in four commits: 3438 engine and 1972 renderer tests listed before and after, same names; state dumps of 12 maps at 60 ticks byte-identical between old and new engines |
| 3 | Renderer drains take a set id. SH's drain leaves the frame call. An unpublished set opens its own stream and growth lanes; the growth nets run on it. Test: its growth's bytes land on its own ledger rows | builder | 2 | done: `level_resource_set/drain_tests.rs` covers each resource on an unpublished set, publish, release with work out, growth on its own ledger rows, and a gone set reading apart from one that does not stream. 73 of 73 pictures match the baseline. Two capture tests that fail do so at the starting commit too: `forced_missing_lightmap_block_…` (fixture lacks id 51, already recorded) and `kinematic_receiver_behind_the_static_door_darkens_with_tiles` (0.141 of its brightness, over its ceiling; not recorded before) |
| 4 | One engine-owned issuer and decode pool that outlive a level: routes keyed by load, retired without a join, a failed delivery ending only its own route, load rank ahead of class and offset, read live | builder | 2 | done: `streaming/load_tests.rs` covers order across loads, a live rank flip, equal requests of two loads, retirement with work in flight (P24) and P77's decodes; `level_streaming/route_tests.rs` one resource's route replaced alone. 73 of 73 pictures match |
| 5 | Streaming state per load: sessions, demand, hints, settle and retirement under one owner per `LevelSetId`; one shared drain and install cap with load rank; each release path drops only its own | builder | 3, 4 | done: one owner on the session holds each load's streaming state by level set; install, promote and release each name one. Engine suite 3456 passed, 0 failed; dev-tools streaming filters 786 passed; headless byte identity 2 passed; clippy (default, dev-tools, capture) clean; 73 of 73 pictures match |
| 6 | Streaming's own clock, advanced on every frame that streams, frozen or world-less frames included. Probe fade stamps take the frame's `script_time` at landing; probes installed before a commit are marked settled | builder | 5 | done: the streaming owner keeps the clock and every redraw advances it. Tests cover an unload and install after 300 s (P47), loads coming and going, and the fade start per load (P50). Engine suite 3460 passed, 0 failed; headless byte identity 2 passed; clippy (default, dev-tools, capture) clean; 73 of 73 pictures match |
| 7 | Two loads in one frame: one spend ledger per resource, A before B, B's skip decided ahead of its batch, shared landing and GPU counts, stream-lane rank that a commit changes, B's waits uncounted until its commit. The beside verb settles B on test-named cells | builder | 5, 6 | done: `streaming_ledger_tests`, `every_frame_path_drains_the_load_beside_after_the_running_levels_sh`, the `leftover` tests per resource, `stream_thread/tests/ranks.rs`, `beside_tests` and `a_held_level_streams_on_what_the_running_one_leaves_and_its_commit_keeps_it`; engine 3475 passed; 73 of 73 pictures match. SH growth zeroing is not shared across two loads: checkpoint 2, with resizes |
| 8 | SH promotes an unpublished set's settle clusters on landing. The commit frame composes every such row before the draw; rows stay forced until a compose commits, and a failed compose leaves none of them sampleable | builder | 3, 5 | done: renderer `first_compose_tests` (P21, P25, P69, P80), `first_draw_tests`, engine `controller_first_compose_tests`, `sh_settled_beside_is_composed_on_the_first_frame_that_draws_it`, `a_failed_first_compose_is_a_miss_until_one_covers_it`; engine 3480 passed; 73 of 73 pictures match. Rows the first frame composes in each pass, one cell drawn: campaign-test 320, hallway-inspection 2,962, mini-glossy 4,204; not timed |
| 9 | Presented pose and held view from a bundle or the installed level: spawn-state mover poses and sealed portals, one eye helper, the load's own planar instance and environment volumes, peeked one-shot inputs | builder | 2 | done: `bundle_pose_tests` (P91, P15, one-shots), `bundle_reservation_tests`, `held_bundle_view_tests`, `lifecycle_beside_view_tests`, `spawn_state_tests`, `posture_tests`; engine 3605, sim 2483, renderer 1979 passed; 73 of 73 pictures match. Movers now block an arrival where they spawn, until their first tick |
| 10 | The commit's stage list as a resumable stepper with an owned cursor, run uncapped by the commit and by the headless call. Host registration and sprite collections move ahead of `levelLoad`, with a pass after it for what it spawns | builder | 2 | done: one ordered list of 57 named stages, run whole each commit; stepped equals whole, a half-run list unloads clean, ids and sprites pinned around `levelLoad`. Engine 3617 passed, renderer 1988, headless identity 2, pictures 73/73. Open: no test pins a `levelLoad` light or emitter write that cannot be encoded (Task 13) |
| 11 | In two commits: (a) checks and streaming state at bundle-ready in both orders, still committing that frame; (b) the hold. Pre-commit hold for every entry: checks at bundle-ready, settle, then the commit edge on a frame that ticks nothing and draws. `BootState::Settling` retires. Cancel routes, bar, timeout, entry log, Line C, telemetry, playback | builder; the executor owns the frame-loop seam | 5–10 | (a) done: each bundle is checked once, on the frame it is ready, and streams from then on into its own set, in both orders; a cancel or a GPU error before the commit releases both. Engine 3623 passed, renderer 1988, headless identity 2, pictures 73/73. An intermittent ledger test from Task 7 fixed (0 of 80 runs fail). (b) done: a checked bundle holds in Loading, settles its presented pose into its own set, and commits on the redraw after the decision, which ticks nothing and draws. `BootState::Settling`, the reveal edge and the compose-only frame are gone. Engine 3647 passed, renderer 1988, headless identity 2, pictures 73/73. Until Task 12 a client starts its load at its host's commit |
| 12 | Net half of identity at the host's bundle-ready: relevel, parity and hints once each; admission between bundle-ready and commit; hints that move a client's held pose; cancel clears seats | builder | 9, 11 | done: a host behind its loading screen names the level once, on the frame its checks pass: relevel, parity and each seat's hint. The commit hints only a pose that moved; a cancel withdraws the name and frees the reserved starts. `lifecycle_level_name_tests` (P15, P44, P88 and the cancel routes), `spawn_pose_handoff_tests`. Engine 3709 passed, netcode 1499, net 401, sim 2543, renderer 1988, headless identity 2, pictures 73/73. A client already loading a level its host then cancels goes on until the next relevel |
| 13 | Row sweep: every row above has its named test, and each pin its own case | builder that wrote none of 11 or 12 | 12 | done: every closing clause has a named test, and all but three source pins were shown to fail under a break in production code. Nine tests added, two folded into others. They close six gaps: a hint's settle set and timeout, a held frame's mirror-only rooms, a request queued after the deciding drain, the splash clear, first-frame lightmap and probe misses, and a `levelLoad` write no peer can take. No production bug found. Tick order and drain order are read from source, since `redraw` needs an event loop. Engine 3716 passed, netcode 1499, net 401, sim 2543, renderer 1988, headless identity 2, pictures 73/73; dev-map oracles pass on 19 maps |
| 14 | Same pictures against the baseline. Load, settle and first-frame times on five maps, the starting engine and the new one interleaved in one sitting; needs the screen unlocked and the Mac idle, so ask first. The commit frame's CPU time and compose cost; frame time while B streams beside A, offscreen | measurement agent | 13 | done: 73 of 73 pictures match on every task's tree and on the merged one; timings below, `main` at f27501c62 against this branch merged to it. The level scripts did change since the baseline, but on `main`; the picture tree is frozen, so the comparison holds |
| 15 | `/preflight`, then the review panel and fix loop | executor | 14 | done: preflight passed (22,543 workspace tests). A panel of eleven found nothing that had to block; every finding about this branch is fixed. The most serious: ending a load could put both reading threads on that load's own leftover reads, so the next load waited; a load now stops all its routes before the first retires (`retire_tests`). Also fixed: a classic load's settle is back in its first streaming log windows, a session that ends on the commit frame still logs its entry line, and a camera route ends with the right reason when its level fails. The gates of Tasks 6 to 14 left out the engine's dev-tools tests; three still expected the old load order and are updated. After the fixes: engine 3760 passed, 3961 with dev-tools, 3954 with capture and observability; netcode 1499, net 401, sim 2543, renderer 1988, render-cpu 1154, headless identity 2; clippy clean; pictures 73/73 |
| 16 | Land: merge 0.4.0, rerun every check on the merged tree, open the pull request | executor | 15 | done: `7687f0450` merges 0.4.0 (`717ed6ba7`). Whole workspace: 22,715 tests passed and three failed. One was already broken on main: a docs test looked for released changelog entries under `## Unreleased`; `main`'s own fix (#788) drops those assertions and is the one that landed. The other two, `telemetry_run`, timed out in that run and passed when rerun alone. Engine: 4,020 with `dev-tools` and 4,016 with `capture,observability`, none failing. 73 of 73 pictures match the starting build. Standard clippy is clean; with `--all-targets` and a feature set it stops on two lints in main's `model_glow` tests, left alone |

**Starting engine's load times** (Mac 5300M, release, 5 runs a map after one warm-up, median and range in ms, from line C). The commit frame resolves a 10 ms change on every map; the total resolves 50 ms on all but the two stress warrens, which need more runs.

| Map | Load total | Commit frame | Settle hold | First level frame, from the commit's end |
|---|---|---|---|---|
| campaign-test | 935 (908–954) | 37 (36–40) | 246 (227–265) | 342 |
| stress-warren-hallway-inspection | 1886 (1855–1949) | 35 (29–39) | 281 (249–286) | 367 |
| stress-warren-mini-glossy | 1742 (1692–1838) | 26 (24–28) | 505 (441–608) | 614 |
| seam-pair-a | 453 (445–474) | 30 (30–32) | 70 (54–87) | 159 |
| movement-feel | 777 (754–798) | 17 (16–18) | 300 (285–316) | 390 |

**Old engine against new** (Task 14; same Mac, release, windowed, engines alternating, medians in ms; 7 runs an engine, 15 on the stress warrens). "Longest pause" is the longest single frame of the entry: the new engine commits and first draws in one redraw, the old one did not.

| Map | Load total | Bundle ready to first frame | Longest pause |
|---|---|---|---|
| campaign-test | 955 → 936, not resolved | 400 → 375, not resolved | 99 → 109 |
| seam-pair-a | 442 → 422 | 190 → 161 | 91 → 93, not resolved |
| movement-feel | 794 → 768, not resolved | 408 → 403, not resolved | 91 → 79 |
| stress-warren-hallway-inspection | 1956 → 1927, not resolved | 413 → 390 | 89 → 113 |
| stress-warren-mini-glossy | 1772 → 1709 | 657 → 584 | 108 → 114 |

The commit's own work is unchanged (16 to 39 ms, within 2 ms of the old). No entry timed out on either engine. The first compose now falls on the commit frame, which lengthens that frame where the settle set is large.

**First compose, on the frame that first draws the level** (`first_compose_cost`; offscreen, 1280×720, real spawn view, medians; submit-to-done time, since this adapter reports no pass timing).

| Map | Rows a pass | Commit frame GPU | Steady frame GPU | Of the excess, compose |
|---|---|---|---|---|
| campaign-test | 1,476 | 57.8 ms | 13.3 ms | about 12 ms |
| stress-warren-hallway-inspection | 2,560–3,320 | 66.3 ms | 12.6 ms | about 35 ms |
| stress-warren-mini-glossy | 5,085 | 95.9 ms | 14.2 ms | about 53 ms |

Compose costs about 4 µs a row over all passes. The rest of the excess is other first-draw work, not separated.

**A load beside a running level** (`frame_cost_beside_a_load`; offscreen, paced at 60 Hz, 10 runs). It has no simulation, scripts, meshes or surface, and each frame waits for its own GPU work. Milliseconds, p50 / p95 / max.

| Running, then beside | Phase | CPU | GPU |
|---|---|---|---|
| campaign-test, mini-glossy | alone | 2.9 / 3.7 / 5.8 | 13.2 / 14.7 / 20.6 |
| | stages | 2.1 / 2.8 / 5.5 | 12.9 / 17.0 / 51.2 |
| | settling | 4.6 / 5.9 / 7.7 | 13.5 / 18.6 / 21.4 |
| | held, settled | 4.4 / 5.1 / 7.1 | 14.7 / 18.5 / 21.6 |
| | commit frame | 61.5, max 68.2 | 82.3, max 91.1 |
| seam-pair-a, seam-pair-b | alone | 1.1 / 1.3 / 2.0 | 10.9 / 11.7 / 35.8 |
| | stages | 1.0 / 2.5 / 3.5 | 10.6 / 13.5 / 13.9 |
| | settling | 1.4 / 1.7 / 1.7 | 10.8 / 12.3 / 13.4 |
| | held, settled | 1.3 / 1.5 / 2.0 | 11.0 / 11.5 / 26.2 |
| | commit frame | 26.1, max 27.7 | 21.5, max 29.8 |

Mini-glossy settles beside campaign-test in 2.2 s over 114 frames; seam-pair-b in 61 ms over 4. The running level drew no SH or lightmap miss on any frame; probe misses were not counted.

**What this leaves for later checkpoints:**
- An uncapped swap takes 47 ms on the seam pair and 144 ms on the campaign pair, CPU and GPU added, against 16.7. Capping the stage list alone cannot reach that: the first compose and other first-draw work are GPU time on the same frame (checkpoints 3 and 4).
- A held, settled level still costs 1.3 ms of CPU a frame to stream on the campaign pair, for as long as a prefetch holds it.
- The last frame before mini-glossy's bundle is ready takes 28 to 30 ms on the GPU, in all 10 runs. Not traced; it fits the bundle's uploads sharing the queue.

**Highest risks.** Task 11 edits the top of `redraw`, where tick count, frame time and the client's lead scale are fixed before a commit can run; the commit frame must reset each. Task 4 rewrites a shared thread whose failure stops all streaming. Task 8 is the one place where a mistake draws wrong light instead of late light.

**Overlap with open work.** PR #771 and E16's weapon timings edit `frame_loop/mod.rs` and `session/mod.rs`, #771 also the commit files. The branch merges `origin/main` before Tasks 2, 11 and 15.

**IP.** Checkpoint 1 resizes nothing, so R1–R4 bind no code here; builders still get them, because Tasks 3 and 7 touch growth and the shared drain order. Task 3's probe drain edit stays inside `the_sums_ip_fences_hold`, which is not changed.

**Disk.** 38 GB free at the baseline build. Free space is checked after each task; below 15 GB, only caches and this worktree's old test objects go.
