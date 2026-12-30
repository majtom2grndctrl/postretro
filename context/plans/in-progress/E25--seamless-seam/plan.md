# E25--seamless-seam — plan of record

mode: resumable
status: approved
read at: dfc5f5867

**Checkpoints 3 and 4 are the current work, as one plan and one pull request** into `main` (owner, 2026-12-27). Branch `e25-seam-swap`. Checkpoint 1 landed in PR #784 and checkpoint 2 in PR #808; their records are below.

The source these checkpoints' Decisions and Path rest on was re-read at dfc5f5867. No Decision premise is false. No Acceptance row needs restatement. The owner approved this plan on 2026-12-27, with its three readings and one addition (*Confirmed readings*).

## Scope
- **Builds:** the swap and its capped stepper, loading ahead during play, the blind check, door waits with their events, the D8 fallback, what a swap carries, host-side co-op, the lighting-parity warning and four dev pairs.
- **Order:** the swap comes first, because its cost is the main unknown. Today's uncapped commit beside a running level takes 26.1 ms of CPU and 21.5 ms of GPU on the seam pair, and 61.5 and 82.3 on the campaign pair, at 1280 × 720. The limit is 16.7 ms each. The stepper moves CPU off the swap frame and moves no GPU time, so the GPU is measured and cut first. The test-only beside verb already holds B, so none of this needs a prefetch. Tasks 1 and 8 are gates: past the limit, work stops and the owner chooses.
- **What a player sees change:** a `seamless` seam crosses with no loading screen. Classic seams and every other level entry stay as they are.
- **What an author or agent sees change:** three seam events with their FGD keys, typed events and a live answer for each transition, new compiler warnings, a measured prefetch distance, and `mode` `seamless` documented as working.
- **Not here:** client prefetch (U4), seam movers (U5), scripted transitions (U6), the seam-pair check command.
- **Landing** finishes the brief: it moves to `done/`, U3 is ticked in `roadmap.md`, and the test-only markers on the beside verb go.

## Confirmed readings
Owner, 2026-12-27. Reading 2 adds to hub AC 11 and invariant I3; Task 20 amends both.

1. **Id 61 gains three strings.** `on_waiting`, `on_ready` and `on_cancelled` are in the Boundary inventory, but the Wire format block does not say where they are stored. `on_arrive` lives in the seam record (`level-format/src/seams.rs`), so they join it there, in the order waiting, ready, cancelled, after `on_arrive`. `SEAMS_VERSION` becomes 2 and the loader refuses version 1 by name. Every map with a `level_seam`, classic ones included, then needs a rebuild.
2. **A swap also carries a reload in progress, weapon heat and running statuses.** Hub AC 11 says a swap carries what a classic crossing does: health, life state, ammo, weapons with their magazines and modes, and defense layers (`CarriedState`). A classic crossing drops the other three behind its loading screen. At a swap a player would see a reload stop, or burning end, with nothing on screen to explain it, and an airlock is where players reload. A swap carries the three; a classic crossing still drops them. Anything else the brief does not name follows a classic crossing.
3. **Checkpoints 3 and 4 merge.** The Path's *Checkpoints* bullet split them. Path is not binding, and no Decision or Acceptance row depends on the split.
4. **An agent can observe a transition** (the owner's addition). The log lines this plan already writes get typed telemetry events beside them, and the live channel answers what a crossing is doing now (*Delegated answers*, Observing a transition).

5. **Ready means drawable** (2026-12-28, after the gate). The swap frame composed its settle set's SH rows all at once, 5 to 7 ms on the Mac, and that grows with the seam. The owner chose the rule over the patch: a level is ready when its first frame would be an ordinary one. A held level composes its own light, no cluster is sampleable early, and shadow maps fall under the rule after a spike. Three sizes of seam prove it. Seam and region size are the designer's to balance, so the build reports what they cost. This replaces Checkpoint 1's early promotion.

## Corrections
- "`check_level_bundle` moves to bundle-ready", "make the stages a resumable list", "streaming reads `script_time`" → all built in checkpoint 1. `COMMIT_STAGES` (`startup/lifecycle_commit_stages.rs`) holds the stages and `StageRun::run_next` runs one. What is missing: a cursor inside a stage, a cap, and an owner for the run between frames. `run_all` is the only production caller.
- "Game logic can reach the docked-closed rule through the visibility crate" → false. `seal_blocked_portals` is in the engine crate (`scene_presentation/view.rs`) and reads `mover_is_docked_closed` from `physics`. The evaluation lives in the engine crate and calls it there.
- **The engine's docked-closed rule is looser than the Decision's.** `mover_is_docked_closed` ignores `started`, so it reads a `start_on_spawn` door as closed at spawn. B's blind check adds the Decision's own exclusion. The settle's held visibility keeps the engine's rule, since it draws the frame before that door moves.
- `resolve_waypoint_chain` is gone. `SpawnStateMovers::of_level` (`runtime_movers/spawn_state.rs`) builds B's movers from map data.
- "Swap frame commits the world mesh" → no such stage exists. Geometry arrives with `set_publish`.
- **The swap frame is not a prefix of the stage list.** Some stages a carried player needs on its first tick sit after `level_load`: `respawn_placements`, `fluid_drift`, `weapon_attachment`, `camera_pose`, `fog_masks`, `level_sounds`, `streaming_sessions`, and the half of `tick_state` that hands the mover table and spawn points to the App. Its other half hands over trigger, teleporter and seam bindings, which wait for arming, so it splits. Each stage says whether it runs on the swap frame, in the stepper or at arming. A loading-screen commit keeps today's order.
- `PreparedModelSweep::install` no longer clears the clip and hit-zone tables; the `model_tables` stage does. It still takes every prepared model on its first run and releases the unlisted ones.
- "The seam's spawn-set mark is made inside the level-start save" → true, and capture and write are one call there too (`session/saves/save_points.rs`, `save_on_level_start`). All three come apart. The same engine call then returns each guest's carried loadout to it (`send_character_loadouts`). A swap sends it once, with the harvest, as a classic crossing does.
- **`living-sky` built its carry** (`sky/carry.rs`, `carry`), and nothing calls it. The swap and D8 do.
- **`seam_pools`' `Crossing` holds two flags and no seam or load.** A queued swap must end with the load it was queued for, and an open wait must outlive that load's release (P17, P57). The wait moves to the seam's own state; the queued swap names its load.
- **The guard's one release is per dispatch** (`guard_load_beside` clears `release_told`), so P52 needs a mark that outlives a re-dispatch.
- **No Running frame settles a beside load in production.** Only test fixtures drive it. Task 9 adds the drive.
- **A classic request cancels a held B today** (`drain_level_requests`). D8 keeps it, so conversion is a new path.
- **The shadow-tier option has no live effect today**, and a load in flight ignores it. The restart rule is new work. No code compares the tier B's materials were written under with the current one.
- **The audio crate cannot move a live voice.** A positional voice resolves its key each frame and freezes when the key stops resolving; own-pawn voices hold no position.
- **The offscreen rig runs no tick, script, sound or mesh** (`lifecycle_beside_frame_cost_measurement.rs`), so today it would time a horde swap with no NPC in it. The Mac's adapter reports no pass timing either: its GPU figure is submit-to-done time a frame.
- **View feel resets when the followed pawn's id changes** (`sync_view_feel_driver`), and a swap always changes it.
- "`GENERATED_PREFETCH_METERS` mirrors `lead_map::MAX_LEAD_METERS`" → that constant is 32. Its 15 m/s is a literal; the comment is corrected with the measured figure.

## Delegated answers
- **The hold during the stepper: decided by entity, answered for each step of the tick.** Only carried players and what they spawned are ticked. Nothing of B's that is map-placed or reaction-spawned moves, thinks, fires, is touched, takes damage or dies.
  - Carried players keep every part of the tick that acts on them: tick-start respawn, deferred effects, movement and teleport, pose inputs, weapons and projectiles, fluids, statuses, the death sweep, assist and mod-wide player events.
  - The seam stage still tracks carried capsules, so a latch clears on leaving (P90), and fires nothing.
  - The tick's stages do not divide on this line. The trigger scope holds the seam run and the touch system; Steering holds agents, player pose and the movers' blocking pass. Task 7 lists every step of the tick, and of the host's tick start and settle, with one of three answers: runs, skipped, or carried only.
  - Held entities are known in one place, which the tick and the damage chokepoint both ask.
  - The App's mover table holds B's spawn poses from the swap frame, so carried players collide with B's doors.
- **Spawn order: reserved slots.** Each placement's slot is reserved in map order when the swap frame starts. Early and late spawns fill their own, and what a carried player spawns takes slots past the range. Before `levelLoad`, free slots past the range go back in ascending order, so what `levelLoad` spawns also takes slots as it does after a loading-screen install (the free list is last-freed first today). Registry order then matches, which map queries and `npcs` read. Every placement makes one entity or none, so it reserves one slot or none (Task 4, from source). No entity slot crosses the wire, and network ids follow slot order, so reserving changes neither.
- **Left by Tasks 4 to 7 for later tasks.**
  - Task 8: composing the level's set and binding its triggers moved to the last frame. Time that frame.
  - Task 12: a disarm still swaps (P34).
  - Task 12: a tick with a player in the doorway still asks for a loading screen, since no seam activates seamlessly yet.
  - Task 13b: `tools/telemetry_reduce.py` does not know `transition_swap`.
  - Task 14: a player who crosses arrives at full health.
  - Task 14: session player counts and occupancy read 0 from the unload to the first tick, so a mod crossing on them could fire on a swap frame with no tick.
  - Task 14: a trigger held across the swap goes on firing, as the brief's input row says. An earlier line here asked for a new press.
  - Task 14: the mod's set composes twice on a swap, so its validation warnings may log twice.
  - A waiting command's `onComplete` fires when the command is issued, not when it runs. No row covers it; the preflight review judges it.
- **Deferred commands.** A mod reaction's command to a group, tag or spawner of B's joins a list on the stepper run and resolves on the last frame. An unload drops the list with the run.
- **Where the evaluation runs.** After the last fixed tick returns and before `script_drain::drain_events`, as hub D6 says. `LevelStreaming::settle_report` answers from the last frame's targets, so the evaluation asks a new question: whether the set for this tick's poses is resident (P55).
- **View carry.** The harvest takes the local view's motion with the arrival, and the arriving pawn's id is adopted without a reseed. The flash, vignette and shake decays skip their reset on a swap.
- **Voice carry.** Candidate: one audio verb that maps the positions of chosen live voices. Own-pawn voices skip the fade.
- **Level clocks.** Unload and every commit stage that zeroes a level clock take the entry's kind. Install-time animations take the current clock as their start in place of `0.0`. `ReactionScheduler` gains a clock-only restart, since `clear` also drops waits.
- **A cap on the stepper** starts at 4 ms, streaming's figure, and Task 8 sizes it.
- **The gate's rule** is the brief's, as the owner restated it on 2026-12-29: CPU a frame, the longest interval, late frames in a hundred, and the GPU over six frames. Crossing and approach are judged apart, their frames pooled over a pair's runs. Steady-play figures come from the same runs, more than ten frames after a swap. It is looser on a single GPU reading and stricter on waits for the display; the runs of 2026-12-29 fail it.
- **The stall's fix is approved if its cause is confirmed** (owner, 2026-12-29): background GPU work never makes a frame wait, on any level load. Any other cause goes to the owner before a build.
- **Observing a transition.** Four event kinds, each naming the seam, both maps and B's load generation, so one crossing's events join. The envelope's own level stays the running one.
  - `transition_prefetch`: started, ready, released, failed or restarted, with the reason and the time since dispatch.
  - `transition_wait`: opened, holders changed, or ended, with every holder and how it ended.
  - `transition_swap`: written on the stepper's last frame. The swap frame's stage times, the stepper's frame count, slowest frame and slowest stage, late spawns, incomplete entries, and what stopped it early if anything did.
  - `transition_fallback`: a D8, with what the wait was still held on.
  - The live channel keeps the latest of each kind for a client that connects late. Its `dump` takes `transition: true`, off by default as `memory` is, and answers with the held level, the open wait with its holders, and the stepper's progress.
  - `tools/telemetry_reduce.py` prints one summary a crossing, and `docs/agent-runs.md` documents all of it.
  - **Deferred: a crossing in a headless run.** Those runs skip seams, trigger volumes, the use input and player events, so a scripted crossing needs that groundwork first. It becomes a roadmap item.
- **GPU time on the swap frame.** The brief decides that the settle set composes there, from post-commit state. What else that frame does for the first time is ours to move or remove, and it is most of the excess on the map with the fewest rows: campaign-test's commit frame runs 44.5 ms over a steady one, about 12 of it compose. Task 3 finds the causes and cuts them.
- **Sprite sheets ahead of the swap** (Task 3; built, not yet measured). A load asks for every sprite its install will register, read at dispatch as the model prediction is, and its set is built with them on the upload thread, one part each. The commit asks the set what it holds and only binds. A sprite the load missed still loads at the commit, counted.
  - A load through a seam uploads its sprites before it is priced. The price leaves them out and the fit guard counts each once held, so B's share can pass its estimate by what they take.
  - A swap clears the collector's table with A, before B's sprites register, so a sprite both levels use registers again from B's set.
  - The "before" is `0a0a80038`, the merge with its fixes.
- **Six-face cost, prefetch distance, compose cost, mark names** — Tasks 10, 17, 1 and 6.

## AC-to-proof

Only what checkpoints 1 and 2 left open. Rows count within their heading. "App" tests drive the real frame steps; GPU tests run with `POSTRETRO_REQUIRE_GPU=1`.

| AC | Row (short) | Proof | Task | Status |
|---|---|---|---|---|
| Entry 4 | Seam-swap column of the commit-edge table; one swap line, none when cancelled (P71) | one App test per table row; log capture | 6 | achievable |
| Entry 10 | A `levelLoad` light change composes on the stepper's last frame (P21) | GPU test, composed rows read back | 6 | achievable |
| Load 2 | A D8 settle lifts the budgets; the door's wait lifts none (P66) | test-clock App tests | 12, 13 | achievable |
| Load 3 | Streaming clock across a swap and D8; probe fades (P47, P50, P58) | App tests across both | 6, 13 | achievable |
| Load 4 | One load's end leaves the other (P24), on a real prefetch and swap | rerun through production verbs | 9, 12 | prefetch passes: `a_level_loads_and_settles_ahead_of_its_seam_while_the_running_one_plays`; the swap, 12 |
| Window 1 | The pair swaps; P48's and P54's waits | small pair routinely; the stress pair on demand | 12 | achievable |
| Window 2, 5 | P36's activation; a swap and a D8 meeting a resize (P76) | App tests | 12, 13 | achievable |
| Window 4 | B regrows after a real swap and after D8 (P26) | App tests | 12, 13 | achievable |
| Window 8 | Entering a region starts a prefetch; a wait or queued swap delays release (P16, P42) | App tests with scripted eyes | 9, 12 | the start passes: the same test, and `an_eye_entering_a_region_starts_its_load_at_the_next_boundary_and_only_once`; the wait, 12 |
| Window 9 | One release and warning across a re-dispatch (P52); P17, P29, P56, P57 | App tests, log capture | 9, 12, 13 | P52 passes: `a_level_released_for_a_need_loads_again_and_the_same_need_releases_it_no_more`; the waits, 12, 13 |
| Window 10, 12 | A client's activation (P14); a real remote dispatch (P37, P45) | in-process host and client | 15 | passes: `a_guest_near_the_door_alone_loads_the_next_level`, `a_guests_eye_loads_the_next_level_and_its_pools_wait_for_the_hosts` |
| Window 11 | Return seam's allocation; tier restart in a blind hold (P18, P22) | App tests, ledger read | 9, 12 | the restart passes: `a_shadow_tier_change_loads_the_held_level_again_once_its_pools_have_left`; the return seam's ledger read and the blind hold, 12 |
| Window 15 | Blind check and spawn order read the one seam-cell list | one source test for each reader | 5, 10 | achievable |
| Window 16 | A one-sided `seamless` seam's activation warns once (P97) | App test, log capture | 12 | achievable |
| Blind 1 | Six faces; capped, empty and solid read not blind | walk tests on a door fixture, eye turned away | 10 | the walk passes (`blind/tests.rs`); the engine's use, 10 |
| Blind 2 | `start_on_spawn` and single-waypoint movers; the compiler and `levelLoad` warnings | walk, compiler and App tests | 10, 12 | achievable |
| Blind 3 | A live or `down` NPC holds; a corpse does not; no D8 | App test, one case each | 12 | achievable |
| Blind 4 | A blocked host arrival holds, then D8 (P19); a remote one does not hold (P35) | App and host-client tests | 12, 13, 15 | passes: the two `a_wall_where_…` tests |
| Blind 5 | Wait lines name every holder and each change (P100) | log capture | 12 | achievable |
| Blind 6 | Remote eyes; a remote player keeps B (P14) | host-client tests | 15 | passes: `a_guest_who_sees_past_the_seam_holds_the_swap_until_they_do_not`, `lifecycle_seam_guest_tests` |
| Blind 7 | The settle answer for this tick's poses (P55) | App test; first frame's misses read | 12 | achievable |
| Swap 1 | One commit check per bundle; streaming identity kept (P5); a disarm still swaps (P34) | check counter, session identity | 6, 12 | achievable |
| Swap 2 | A classic seam on the same frame wins (P12) | App test | 12 | achievable |
| Stepper 1 | Swap-frame contents; no placement twice; one unit past the cap (P81, P87, P93) | registry read after each frame under a test clock | 4, 5, 6 | achievable |
| Stepper 2 | First shot sounds, draws and lands (P81) | App test | 6 | achievable |
| Stepper 3 | Mod events fire once; parked waits drop; commands wait (P83, P85, P94, P95, P102) | App tests, one per pin | 7, 14 | achievable |
| Stepper 4 | The hold and the arming (P64, P70, P72, P73, P82, P90, P92) | App tests, one per pin | 7 | achievable |
| Stepper 5 | A request or suspend mid-stepper (P59) | App test per route | 6, 15 | achievable |
| Stepper 6 | Late-spawn and incomplete-entry counts (P60) | App test with a scripted eye | 6 | achievable |
| Stepper 7 | Nearest first within a stage | spawn log against the order | 5 | achievable |
| Stepper 8 | Map queries and `npcs` match a loading-screen install (P65, P86, P96) | both orders run, results compared; a `levelLoad` that spawns three tagged NPCs after shots have come and gone | 4, 7 | achievable |
| Stepper 9 | Respawn, spawn set and a client admitted mid-stepper (P61, P62, P89) | App and host-client tests | 6, 15 | the late client passes: `a_guest_admitted_while_the_stepper_runs_is_told_on_its_last_frame_and_loads_once`. Respawn and spawn set: 18 names their tests |
| Stepper 10 | One warning for a frame over 16.7 ms, none for a loading-screen commit (P63) | test clock, log capture | 6 | achievable |
| Presentation 1 | Clocks, tweens, cells, roster, the tree warning (P33, P84) | App tests; a relevelling client | 14, 15 | passes: `lifecycle_swap_keep_tests`, `a_wait_ends_with_the_level_it_began_in` |
| Presentation 2 | A's trees and world presentation go; B's come with its data script | App test | 14 | achievable |
| Presentation 3 | No step in the view (P99) | presented view compared across the swap | 14 | achievable |
| Presentation 4 | Voices re-anchor or fade | audio-state test | 14 | achievable; how it sounds is manual |
| Reading 2 | A reload, heat and a burning status carry on across a swap, and end at a classic crossing as today | App test on both orders | 14 | achievable |
| Presentation 5 | The save holds the harvest and writes later (P40); guests get their loadouts | App test, files read; a host-client test counts one loadout message a guest | 14, 15 | passes: `swap_save_tests`, `each_guests_loadout_reaches_it_once_as_a_classic_crossing_sends_it` |
| Presentation 6 | Lighting-parity warning, on and silent | compiler tests | 11 | passes: `seam_lights/tests.rs`, 13 tests |
| Presentation 7 | **cancelled** once, and never otherwise (P13, P16, P28, P39, P43) | App tests, one per pin | 12 | passes: `a_wait_given_up_with_the_level_running_on_tells_cancelled_once`, `a_seam_and_its_window_that_empty_at_once_tell_cancelled_and_then_let_the_level_go`, `a_wait_that_ends_any_other_way_never_tells_cancelled` |
| Presentation 8 | The scripting example on the airlock pair; lamps back at authored brightness | App test in both languages; wire compared | 16 | passes: `seam_pair_scripts_surface_tests`, the docs' own scripts among them, 6 breaks caught |
| Reading 4 | Each transition writes its events beside its log lines; `dump` names a wait's holders while it is open; the reducer joins one crossing | App tests per kind, a live-channel test, a reducer test on a recorded file | 6, 9, 12, 13, 13b | `transition_prefetch` passes: `a_load_ahead_tells_its_start_ready_and_end_once_each_and_names_both_levels`; the rest achievable |
| Hub AC 10, 14, 18, 20 | The target table, D7's tables and clock, the timeout, tier changes | one table-driven test per table; every pinned ordering of U3's has a named test | 9, 12, 13 | 10 passes: `a_pick_takes_the_first_rule_that_holds`; the rest achievable |
| Hub AC 11 | No loading state between the two levels' frames; a seam blind on an early tick and not on the last does not swap; the rest by Swap 1 and Blind 7 | App test over the frames of a swap; App test of several ticks | 6, 12 | achievable |
| Hub AC 12, rest | Held movement with no re-press; the tick clock left alone, no time dropped; a zero-tick swap frame draws at the arrival eye | App test with scripted instants, at zero, one and several ticks; tick count and presented pose read | 6 | achievable |
| Hub AC 13 | The first frame draws settled light, turning on that frame included | Entry 10's and Blind 7's tests, with a turn on the swap frame | 6, 12 | achievable |
| Hub AC 15 | An open door waits and a docked one swaps; a bent hallway swaps from its blind cells only; B's door spawning open never swaps | App tests on a door fixture and a bent fixture | 10, 12 | passes: `only_the_middle_of_a_bent_hallway_sees_neither_end`, `a_bent_hallway_swaps_as_its_player_passes_the_bend`; doors by the airlock walk |
| Hub AC 16, 17 | A tripped walk never swaps; the two compiler warnings | Blind 1's and Blind 2's tests | 10 | the warnings pass (`seam_sight/tests.rs`); the tripped walk at a swap, 12 |
| Hub AC 19 | A superseded B leaves the ledger before the next uploads; the peak | App test reading the ledger; the peak is reported | 9, 17 | passes: `another_seams_level_loads_once_the_held_one_has_left_and_starts_no_regrow`; the peak, 17 |
| Hub AC 21 | Each client relevels once and arrives by D4 or D5 | Window 10's and Stepper 9's host-client tests | 15 | passes: `each_guest_is_told_of_the_level_once_on_the_steppers_last_frame` |
| Manual 1 | Playtest the pairs | owner, in-engine | 18 | manual |
| Manual 2 | AC 12 on the horde pair, its approach included, both graphics cards, pass or fail | the offscreen rig at the gate, then a window on the finished build | 8, 17 | machine-measured |
| Manual 3 | Figures to report | measured | 17 | Mac: reported (*Finished build*). PC: the gate's records only |
| Manual 4 | A straight run arrives with B ready | measured on the Mac 5300M | 17 | **passes**, worked out: the player runs at 11 m/s, so no walk reaches 15. Horde: 3.5 s to cross the region, held after 0.50 at worst. Stress: 3.7 and 4.1 s, held after 2.12 (*Finished build*) |
| Manual 5 | Classic entries still read as one | owner, in-engine, since the stage list changes again | 18 | manual |

## Tasks

In order, one commit or more each, this file updated in the same commit. Every builder gets the brief, `research.md`, the routed docs, its rows and pins in full, and R1–R4 word for word, and does one self-review and fix round. The executor integrates, runs Cargo and commits. A file past about 800 lines gets the part a task extends split out first, in its own commit; `main.rs` only gains calls into new modules.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | **Where the GPU time goes.** The rig first learns to run what a Running frame runs from the poll to the submit: ticks, the posed frame with its meshes, sounds and the script drain. Then today's uncapped commit on the seam and campaign pairs, which exist: CPU by stage; GPU a frame; compose alone, by `first_compose_cost`'s comparison, for the seam's own cells; and each other first-time cost, found by removing it. Also `main`'s pictures, for Task 17. **Gate:** a seam-sized compose that is past the limit beside a steady frame is a Decision, so work stops for the owner. The horde pair is measured as Task 2 lands | builder, then measurement agent | — | done, but for `main`'s pictures, which Task 17 takes. **Gate passed:** compose is at most about 5 ms (*Measured*) |
| 2 | **Horde pair**, from the map generator: an open seam, at least 256 map-placed NPCs in B, sized to fit the memory target in a window beside its twin. B spreads them near and far from the seam. A speed bump on the approach | builder | — | written: `--preset horde-seam`, 270 NPCs in B and none in A; the generator's 42 seam tests pass. Both baked: shares of at least 112 and 141 MiB, no share, leak or budget warning. The plain sightline test finds 8 m of the hallway blind; the engine's own walk is Task 10's |
| 3 | **Cut the swap frame's other first-time GPU work,** by what Task 1 found, inside the brief's Decisions. The GPU part is answered: the swap verb submits right after its commit work, without waiting (H1, *Measured*). Task 6 builds that in. The sprite sheets, about 9 ms of reading and uploading in one stage, now load with the level (*Sprite sheets ahead of the swap*). Before and after figures on the same pairs, five commits each at least | builder | 1, 2 | done: both measured, `sprite_collections` under 0.04 ms (*Gate, first round*) |
| 3b | **A pool change can hold more than the guard projected.** On the GTX 1660 Super, `seam_pools` tests run in parallel fail now and then at `lifecycle_seam_pair_test_fixture.rs`'s peak check, 78 to 145 MB past the projection, and pass one at a time. The bytes come from each test's own ledger, so tests do not count each other's. Cause, from the byte counts and source: a pool job that fails for lack of memory is retried before what it made has left the ledger, so three generations are held where the guard prices two. The lane now waits for them to leave | builder | — | built. Its two new tests fail without the wait and pass with it, as do the memory crate's and the renderer's. H4 confirmed the cause on Windows, and the fix held there both times a growth job failed. An SH cluster that once waited 25 drains against 24 depends on wall time and is left |
| 4 | **Stages that pause.** A cursor inside each stage that grows with entity count, and reserved slots. A loading-screen commit runs the same list whole and gives the same registry | builder | 3 | done. `StageRun::run_unit` runs one unit; seven stages are cut per entity. Its order tests fail with slots taken in visiting order |
| 5 | **Swap frame against stepper.** Which stages and placements go on the swap frame, by the seam-cell list; the nearest-first order from the load's worker, with the portal-distance metric moved to a crate the runtime can use; the model sweep that runs twice | builder | 4 | done. Each stage names its part (`OnSwap`); `StageRun::swapping_in` runs the three. Placement cells are the seam's own; Task 9 adds player-start views through `ArrivalCells::also_placing`. `seam-pair-a` and `-b` bake to the same bytes as before. The tests catch entities left visible to the script, the whole map on the swap frame, and models released early. No test reads the swap frame's pixels: Task 8's rig and Manual 1 do |
| 6 | **The swap verb and its stepper.** Release through the seam-carrying unload, whose freeing of A's data leaves the swap frame (11 to 18 ms on the stress pair), arrival and latch, the seam's spawn-set mark made at the release, the commit-edge column, the run held between frames, the cap, the swap line with its counts, the over-limit warning, unload mid-stepper, and a submit with no wait right after the commit work (H1). The clock rules land here, since the edge writes them | builder | 5 | done: `App::swap_through_seam`, which only tests and the rig call; `App::swap_under_way` answers Task 7. The stepper runs after the request drain and before the ticks (P59, P73, P84). The cap is `STEPPER_CPU_CAP`, 4 ms until Task 8. A's world, collision, navigation and renderer set are freed on the load pool once the GPU finished its last frame. The edge is one table with a column for each entry (`commit_edge.rs`). Seven of seven planted bugs caught |
| 7 | **The hold.** Every step of the tick answered, the damage chokepoint, spawns and commands that wait, arming and `arrive` on the last frame. Arming must not run every NPC's AI at once (*Measured*): unseen NPCs take their first runs a capped number a tick (owner, 2026-12-28), and a perceived one runs at once. That holds for every level entry, since a loading-screen entry has the same burst | builder | 6 | done: the registry holds the level (`level_hold.rs`) and names what goes on, so an unmarked entity stands still. Each step of the tick and of the host's frame has its answer in one table (`sim/hold.rs`, `frame_loop/held_steps.rs`), and a test fails on a call in no row. Commands to a held level wait in `HeldCommands`. The mod's own set composes on the swap frame, the level's on the last. Eight of eight planted bugs caught, one after its test was fixed. Its commit left one AI test failing, since the AI crate's suite was not run. 7c brings back the first run on the spawn tick, and that test with it |
| 7b | **NPCs of one archetype share their behavior graph** (H7's cause). The descriptor owns the graph behind an `Arc`, a spawn takes it without a copy, and `BrainPrograms` binds each graph's guards once for every NPC that holds it | builder | 7 | done: H9 confirmed (*Measured*). Three per-NPC walks of the graph remain at spawn, reported and unchanged: `RateScaledStatesMemo::of`, `ZeroPhaseStates::of` and `validate_brain_animation_states`. `EquipmentSnapshot::bind` still runs twice for each new NPC |
| 7c | **Fix what the review of Tasks 3 to 7b found**, in the eight groups listed there, the measuring rig first. Each fix gets a test that fails without it | executor, builders | 7b | done: all eight groups. Four of the panel's findings were false on a second reading: A's collision was never freed on the swap frame, a skipped frame does close its memory epoch (the fault was a hidden loading screen that submits nothing), a classic load never walked the portal graph, and no install restarts a light or fog animation that ended. Unit tests: engine 4,361, simulation 2,743, renderer 2,343, netcode 1,575, scripting core 1,419, AI 867, entities 451, none failing. 41 bugs planted in two builds: 39 caught, each by the test written for it. Two had a second guard: a held target also refuses a hit through its health, and a player who arrives through a seam also publishes the respawn points; with both respawn sources planted that test fails too. Proof still thin: the runtime's portal graph is compared with the compiler's on a level with one portal, the only baked level in git |
| 8 | **Gate: does the swap fit?** At least 10 crossings of the horde pair at 1920 × 1080 on the Mac 5300M, in the offscreen rig as Task 1 extended it, since nothing starts a swap in a window until Task 12; the GTX 1660 Super too when the Windows machine has a slot. The figures name what the rig still leaves out, the display resolve and the surface. Judged on every frame from the swap frame to the stepper's last, on first crossings from several processes, with the GPU work of the early submit counted and the CPU at one tick a frame. The cap is set here. **Past the limit, stop:** the owner gets the CPU figures by stage, the GPU figure a frame and the options | measurement agent, then executor | 7c | two rounds run; the 1660 Super's GPU fits, the Mac's does not (*Gate, second round*); H18 took the CPU under the limit (*Gate, third round*). The swap frame's GPU on the Mac went to the owner, who changed what ready means (2026-12-28, *Ready means drawable*). 8f runs the gate again |
| 8b | **A held level composes its own light.** The unpublished set gets its own light and mover inputs; its rows compose on held frames under a cap, after A's, in both orders; its clusters promote by play's rule; the settle answers composed; the publish hands the planner over whole. `first_compose.rs` and the withdrawn-cluster path go | builder | 8 | done. The pace, caps and promotion rule are in `compose_pace.rs`; the held compose in `renderer_held_compose.rs`. The horde pair's swap frame composes no row for the first time, from 325 in and 270 out. The oversized pair found a hang the fixtures did not: promoting a large cluster walked all its rows inside the drain's time limit, never finished and kept no progress. The frame now keeps the count; 16 of 16 crossings settle, some with a build running beside. Both caps are provisional until 8f |
| 8c | **The three sizes.** The horde pair gains flickering lights, a moving door or lift and a shadow-casting light in the arrival's view. A new oversized pair: a seam that sees a large lit hall, with an authored region too small for it. The airlock pair is Task 16's | builder | 8 | done, baked without a parity, leak or never-blind warning: `--preset horde-seam` and `oversized-seam`. The oversized seam is the hall itself, 98 × 98 × 20 m, with a door at each end so it can go blind; 628.6 MiB of the 817.5 a side may use. An eye that is blind on the horde pair sees only the seam, so its lift and casting light come into view on the way out, not on the swap frame. The oversized pair puts both in the first view |
| 8d | **Spike: shadow maps and promoted lights on a first frame** (H20). What fills, what it costs, and which of it the arrival pose and the spawn-state placements predict. The owner picks the way; its build is a task of its own | executor | 8b, 8c | done (*Spike: what the first frame's shadows cost*). The owner chose per-light recompose, then prediction: 8g and 9b |
| 8e | **The designer's figures.** The Build Summary prints each seam's composed rows, the frames they take at the shipped cap, and the region's crossing time, from the runtime's own row rule and cap | builder | 8b | done. The cap and the row rule moved to `level-format` (`sh_held_compose.rs`), read by the renderer and the compiler. Printed rows equal the runtime's on the horde and oversized pairs: 270, 325 and 3,505. The oversized pair prints 1.8 s of composing at least against 0.9 to 1.1 s of region, as meant. Level-format 9, compiler 78, render-cpu 10 and renderer 493 focused tests pass |
| 8h | **A seam holds only the cells its brushes reach into.** A brush that ended flush with a doorway took in the room past it, so the blind check would have read that room as inside | builder | 8e | done. Seams and authored regions count a cell a brush reaches into by more than 1 mm; teleporters still count a touch, since a cell too few there is a hole in what an arrival sees. Seam cells fell from 6 to 3 on each airlock map, 15 to 6 and 6 to 3 on the horde pair, 21 to 19 and 20 to 18 on the oversized pair, 7 to 5 on each stress map. The oversized pair now starts its load 0.2 s before its seam, from about 1 s. Maps with no seamless seam bake byte for byte as before. Compiler 95 focused tests pass |
| 8f | **Gate again** (H19), in a window with real presentation: *Way forward* item 6 and `contract.md` §8 say what it counts. The horde pair is lightened first. Its approach passes or fails too (owner, 2026-12-29). **Past the limit on the horde pair, stop.** If the approach is what fails, a Fable agent researches other ways to build it before the owner chooses | measurement agent, then executor | 12, 8j | **missed on the horde pair, 2026-12-29** (*Gate, in a window*). The design stays (owner); 8i and 8j come first, then this runs again under the restated rule **Second gate, 2026-12-30:** **passes on the 5300M** for both pairs, under the rule as the owner settled it that day (*Second gate*). The GTX 1660 Super **misses on CPU**; most of it was the log, and H34 is out |
| 8i | **Find what a frame waits for near a seam.** The recorder tells the acquire's wait from the present's, flags a GPU reading its clock took late, and logs each background wgpu call over 1 ms. One horde walk, with an approach begun in steady play; one walk with vsync off. Measures only | builder, then executor | 8f | done: H27 and H28 confirmed (*Gate, in a window*) |
| 8j | **Background GPU work never makes a frame wait.** No wgpu call off the frame thread holds a lock the present takes for over 1 ms. 8i found one that does: creating mapped staging, on the upload and stream threads. For every level load, not only a seam's | builder | 8i | built: `mapped_staging.rs` makes every mapped staging buffer and fills it 128 KiB at a time off the frame thread; `copy_encoders.rs` finishes an encoder at 32 copies, since a finish holds the same lock while it encodes. Source gates hold both. Renderer 2,512 passed. Headless on the 5300M: a fill 0.22 ms, 0.4 at worst, where a whole block took 7.1. Vulkan and DX12 read in wgpu's source, not run. **H29 confirmed** |
| 8g | **A light that switches recomposes only its own rows** (P109). *Way forward* item 1 | builder | 8e | done; H23 has its figures. One index from light to rows, fixed at level install (`light_rows.rs`, 22 KB on the oversized map), read by both direct passes; the blanket weight triggers are gone and bounce gained none. The widest light of the oversized hall reaches 187 rows, so five reach 933 at most, from 3,006. The atlases equal a full recompose byte for byte after each step of a fade, and three deliberate breaks each fail the property test and the GPU test. Renderer suite 2,394 passed |
| 9 | **Loading ahead.** The hub's target table each tick, the dispatch at the redraw boundary, B's matching seam checked at bundle-ready, the settle set from the seam-cell list plus player-start views, the settle beside A on Running frames, failure memory, supersede, cancel, the shadow-tier restart, the Surface Depth rewrite, P52's mark and the diagnostics. Two commits: dispatch and settle, then failure, supersede and restart. Trace the 28 to 30 ms GPU frame before B is ready, which players would now meet | builder | 8g | done. `seam_transition/` owns the target, the prefetch, its ends and what it reports. A seam that fails or has no window loads once and is not retried. Two faults in the fit guard are fixed: a growth the running level needed let go of a load that held nothing, again on each frame, and a load at another shadow tier was priced 81 MB short. Engine suite 4,421 passed, renderer 2,394. A load is now priced with each shadow cache its lights need that no level has made, by the sizes the build creates them at (9b). The long frame before a level is ready is gone (H25) |
| 9b | **Prediction.** B's promoted lights picked while it is held, by play's own pick and lifecycle; two commits (`contract.md` §4) | builder | 9 | in part: the pick is a pure function (`promotion_pick.rs`) that play calls. It agrees with the order of steps it replaced over 20,000 generated frames and 116 frames of the renderer's own tests. A held level makes the same pick for its arrival (`promotion_prediction.rs`, `seam_transition/promotions.rs`), and the rows it changes compose ahead, 100 row-passes at most left for the swap frame. A loaded, swapped and drawn level promotes the lights it predicted, in a seam and at a start. The renderer's half takes 1 to 11 µs a frame at the median on four maps, 91 at worst, and allocates nothing once warm. **An old bug fixed:** the replaced level's cube shadow seats reached the next level's first pick. Left out: attachments on bodies, and light changes a `levelLoad` script makes. `SWAP_ROW_PASSES` is sized at 8f |
| 9c | **A small airlock pair**, from the map generator: the ideal seam, for the first crossing in a window. Task 16 finishes it | builder | 8 | built: `airlock-seam-a` and `-b`, 3 seam cells each, 100 and 101 rows to compose. Doors, triggers and the blind hold are not yet run in the engine. The horde pair's 12 room lights are baked only now, which takes the NPCs in reach of a casting light from 190 to 8 of 270; crowd, changing lights and lift stay |
| 10 | **Blind check.** The six-face walk, A's side from live movers and B's from map data with the stricter rule, the solid and capped cases, the two compiler warnings, and its cost on the street stress map. **A cell counts whole, so a seam's cells can run on past its brushes into space a player there still sees:** 18.4 m into the approach on `horde-seam-a`, 8.8 m on `stress-seam-a`, none on the other six maps. Settle it here. Weigh splitting cells at the seam brushes' faces first, since an author can do little about a warning; else warn where a seam cell reaches more than about 1 m in plan past every brush. A mover that spins between two waypoints is a test case | builder | 8 |  in part: the walk is `postretro_visibility::blind`, 4 to 55 µs on average and 150 µs at worst on the seam maps. Both compiler warnings are built, and no dev map draws one. The compiler now cuts a cell at the side of a seam brush where open space straight ahead runs more than 1 m past it (`seam_splitter.rs`), last of the tier's splitters. An airlock whose brushes ran 24 units past its doors read blind with the doors open from all 552 eyes; now from none. Horde A and stress A hold no seam space outside their brushes, from 491 and 215 m³, and horde A inset 16 units still crosses. The other nine maps compared bake byte-identical. Seam brushes that end in open air, or are turned across a hall, never cross, and warn. Compiler and visibility suites 4,643 passed. The engine asks per player, in both levels (`seam_transition/sight.rs`), behind the doors as they stand after the frame's last tick; the last frame's copy would swap on the tick a door starts to open. Both walks for one player take 3 to 36 µs on average on the seam maps, 155 at worst. **Left:** the cost on `stress-street`, which is not baked; one full walk of `stress-warren-hallway-inspection` takes 38 µs on average, 365 at worst. A spinning door stopped at its first waypoint while turned reads shut, as it draws; older than this work |
| 11 | **Lighting parity.** The compiler warning, from the lightmap's and SH bake's own reach data where it answers | builder | 8 | done: one warning a seam names up to four lights with the faces and probes each reaches. Faces come from the lightmap's per-light records; probes take the direct bake's per-light term again, since its sections store sums. A light behind a shut door counts on faces, because the bake lights through doors. The airlock, horde and oversized pairs draw no warning and bake byte for byte as before. Compiler suite 4,537 passed |
| 12 | **Activation, waits and events.** D7's tables, the wait's clock, NPC and blocked-arrival holds, holder lines, the queued swap that names its load, multi-seam and classic precedence, the `levelLoad` door warning. Events and FGD keys through id 61, both script languages, the SDK types and their docs. Two commits: tables and holds, then events and SDK | builder | 6, 7, 9b, 9c, 10 | done: tables, holds, the wait and the queued swap (`seam_transition/{table,wait,evaluate,queued_swap,fallback}.rs`). A player walks the airlock pair both ways offscreen with no loading state between. Engine suite 4,637 passed; 21 deliberate breaks caught. A swap ends a camera route, as a level request does. Until 13, a wait past 10 s loads again behind a loading screen. The door tells its level `waiting`, `ready` and `cancelled`, from brush keys and from both script languages; the seam section is version 2 and refuses version 1 by name. `levelLoad` starting a door of the seam warns. `App::change_levels` holds the order of a request, a swap and a stepper frame, and a test now fails on either exchanged. Engine suite with the developer features 5,192 passed. `seam-pair` and `stress-seam` still need a rebake |
| 13 | **D8.** A held B becomes a loading-screen load without reloading: one bundle load, sky carried, budgets lifted, the settle's timeout fresh, relevel and hints at the conversion (P11) | builder | 12 | done: `lifecycle_convert.rs`. A seam that gives up goes on with its load, queued, staged or ready, and one bundle load is counted across it. A staged load's pools are made once the left level's are gone (P56, P76), so its parked geometry waits for that, not for the conversion itself. The sky's controls carry through a seamless seam's fallback; the swap's carry is 14's. `transition_fallback` tells why. Engine suite with `dev-tools` 4,907 passed; three source-reading tests that listed the old names were corrected and pass. 19 deliberate breaks caught. **Open:** the `render-stream` thread panicked once in an early run, in `create_command_encoder` on a device already gone; not seen since |
| 13b | **Observing a transition.** Tasks 6, 9, 12 and 13 write each event with its log line. This task adds the live `dump` section, the pinned latest events, the reducer's summary and the docs. Tasks 15 and 17 read their figures from it | builder | 13 | done: `dump { transition: true }` answers what is held, what holds the door and how far the stepper is (`seam_transition/dump.rs`); the reducer sums up each crossing (`tools/telemetry_parts/crossings.py`) from a file a real App test writes. `transition_swap` gained `since_dispatch_ms`, since a swap writes no prefetch end. The dump also takes the loads and the stepper, where `contract.md` §1 gives it `&self` alone. Engine suite with four features 5,260 passed, one failed on contract C4 and was fixed; 1,545 rerun passed, the whole suite not since. **Not checked:** a windowed run, a guest's machine |
| 14 | **What a swap keeps.** Mod cells, tweens, reactions, crossings and player events; view motion; voices; sky; roster; what Reading 2 adds; the save's capture at the harvest and its write after the swap frame. A table in the unload code states keep, drop or classic for every item it clears, and a source test fails on one with no entry | builder | 6, 12 | done: `startup/unload_table.rs` holds 72 rows (17 keep, 4 drop, 51 as classic); the unload, a suspend and the install's resets run it, and a source test fails on a clear outside it. A new stage, `carried_player`, gives the next pawn what the last one had (`seam_carry/`). The save is read at the harvest and written the next frame. Engine suite with four features 5,295 passed. 150 breaks: 22 rows are held by the source tests alone, since the next commit replaces them, no client swaps, or a test cannot see them. **Not checked:** play in a window, voices on a real backend, what the late save costs its frame. The owner settled what was open on 2026-12-30: 14b, and a swimmer's ease up stays as it is |
| 14b | **Four more things a swap keeps** (owner, 2026-12-30): a weapon switch under way, input mode, underwater tint and muffling, the pawn's movement timers. A dead host's crossing is checked with them | builder | 14, 15 | done: `Inventory::go_on_switching`, `carry_through_swap` (names every movement field, so a new one does not compile undecided), `FluidEye::pass_seam`, and the input mode kept; `lifecycle_swap_restart_tests` proves each on the swap frame and after. A shield's recharge wait crosses too. A host who is dead, or in any life state but the starting one, stands up with none of it. Engine 5,325 passed with four features. **Not checked:** in a window; a vault through the App. A mod's own numbers on the pawn and its weapons carry too (owner, 2026-12-30), in a stage before the seat bind reads them: `lifecycle_swap_numbers_tests` |
| 15 | **Co-op until U4.** One relevel and one hint per client on the last frame, remote eyes and arrivals, clients admitted mid-stepper, each guest's loadout once. Then a playtest on the real PC and Mac with injected latency and identical `.prl` files, before the pairs are polished | builder, then owner | 13b, 14 | built: all of it worked but one thing, and now has tests with real in-process guests, 15 breaks caught. **Fault found and fixed:** the harvest read guests where the host drew them, a few ticks late, so one who had just stepped into a seam arrived at a player start. Classic seams have it too, 0.5.0 included, by reading. Engine 5,312 passed, before 8j was in; the whole suite runs again on the final tree. **Open:** the playtest on both machines, `coop-playtest.md` beside this |
| 16 | **Airlock, bent hallway and docked platform pairs**, with the scripting example in both languages and `docs/level-seams.md`. No script verb shows or hides an entity, so the airlock's button sits behind a cover plate that a mover slides away on the last kill | builder | 12 | built: `airlock-seam`, `puzzle-seam` and `dock-seam`, made by the map generator. Real maps and scripts, drawn offscreen, cross both ways by their own doors, button and platform, with a turn back, a fall, a death and a late guest among them: `lifecycle_{airlock,puzzle,dock}_walk_tests`, `seam_pair_party_tests`. No loading screen. They are ignored by default, since they need baked maps. **Not proved:** the airlock's fight as a fight, for its walk sets the guards dead; the look of a swap in motion; a guest carried by the platform. The owner's walk covers all three. The frame gate's airlock walk fits the maps of `3fe374920` only |
| 17 | **Measure on both machines.** Dispatch to Ready on the reference pairs, then the shipped distance and a rebake; Manual 2 again on the finished build; Manual 3's figures; Manual 4. Pictures against `main` | measurement agent | 15, 16 |  in part: the Mac is measured (*Finished build*), 12 of 73 pictures aside. The PC missed on CPU (8f), so its gate runs again after H34 |
| 18 | **Row sweep** by a builder of none of the tasks above: each row, pin and U3 ordering has its named test, shown to fail with its production code broken. The owner's playtests run beside it | builder, owner | 17 |  in part, paused with the Mac: about 450 breaks run in ten crates, no fault found in production code. Two dozen tests are new or extended for clauses no test held, most not compiled yet; the renderer's breaks and most of the compiler's are still to run. Four tests the checkpoint 1 and 2 tables name are gone since 8b and 9: held-compose tests in `renderer` and `a_guests_eye_loads_the_next_level_and_its_pools_wait_for_the_hosts` replace them |
| 19 | `/preflight`, then the review panel and fix loop | executor | 18 | |
| 20 | `context/lib` text, the hub's amended rows, the roadmap with its headless-crossing item, this file's results, the pull request, on "land the plane" | executor | 19 | |

Tasks 1 and 2 may run together, and Tasks 10 and 11 beside Task 9, with one Cargo job at a time on the Mac and none during a measurement.

## Risks
- **The swap frame's GPU fits with little to spare.** With an early submit it is 12 to 15 ms at 720p into the horde level, but 17 to 18.5 on the way back, against 16.7 (*Measured*). Task 8 reads both directions. Task 8's gate is at 1920 × 1080, where a steady frame costs more. The stepper should win back a further 1 to 3 ms, since the GPU no longer idles through a long commit and slows its clock.
- **The hold reaches many systems.** A new tick stage added elsewhere would tick held entities. A source test fails on a step of the tick with no answer in Task 7's list.
- **A flat-water mirror could show past the seam.** The six-face walk follows straight sightlines only. The bent-hallway playtest looks for it; an author's remedy is no mirror in the seam.
- **The stress pair may not cross in a window at 1080p.** Its computed total, 2,077 MiB, is past the target. PR #809, merged here, takes 192 MiB off it: the levels now share 413 MiB and each side has 817.5. Until a window is tried, this stands. The horde pair is sized without relying on that.
- **Size.** One branch carries what two would have. The review before Task 8 and merging `main` before Tasks 4, 9 and 17 keep it checkable.

## Measured
2026-12-27, Mac 5300M, 1280 × 720, offscreen, with PR #809 merged. Both pairs crossed through their seam with the player in its blind stretch, B at its window's size. Raw runs are in `target/swap-gate/`.

| Commit frame, median (range) | Horde pair | Stress pair |
|---|---|---|
| GPU | 24.2 (20.8 to 30.5), 7 runs | 22.1 (18.4 to 31.4), 5 runs |
| GPU, a submit and wait right after the commit | 16.5 (16.1 to 17.8), 5 runs | 19.2, 1 run |
| GPU, the same with no shadows | 15.3 (14.4 to 18.5), 3 runs | 14.5 (13.5 to 17.9), 3 runs |
| GPU, all five causes off | 15.8 (13.7 to 15.8), 3 runs | not run |
| Steady GPU after it | about 7.2 | about 6.0 |
| CPU | 50.7 | 28.3 |

- **Shadows are not a cause on these pairs.** The `no-shadows` runs overlap the plain ones. An offline walk from the pose finds no light in either B near enough to cast: the nearest falls 5 m short on the stress pair and 11 m on the horde pair.
- **"Copies" is not a cause as first read.** The only copies the commit queues are sprite sheets, about 250 KB, and the wait is about as long on both pairs. Part of the gain appears on frames with no commit too: a GPU left idle through a long commit starts the draw slowly.
- **Compose fits.** With that wait and no shadows, the stress commit is about 5 ms over a frame whose CPU ran as long, for 582 rows. That bounds compose. `first_compose_cost` alone gives 10.7 ms for 381 rows there and 7.2 ms for 261 on the horde pair, yet 2.3 ms for all 649. Its two frames are not alike at a seam, so its seam figure is not used.
- **One commit a run is noisy.** Equal runs differ by up to 13 ms, so nothing here rests on one run. Reflections, meshes and fog are inside that noise.
- **CPU by stage, horde:** spawning 25 to 29 ms, sprite sheets about 9, releasing A 4 to 5. Releasing A takes 11 to 18 ms in the stress pair, by the level's size.
- **The first tick after the commit takes 34 to 46 ms** in the horde pair, since every NPC runs its AI in full once. A steady one takes about 4. The stepper does not spread it by itself: NPCs arm together on its last frame.
- The release build of the engine's tests fails 22, all of them staged script reloads, which only debug builds have.
- `campaign-test` did not load, so its pair was not measured. Rebake it before Task 17's pictures.

### Runs from a hypothesis
Horde pair through its seam, 8 crossings by turns in one process for each case, same machine and setup.

| Commit frame GPU, median (range), 4 crossings each | Plain | Early submit, no wait |
|---|---|---|
| Into the horde level, 649 rows composed | 29.5 (23.6 to 36.2) | 14.3 (11.9 to 15.1) |
| Back out, 540 rows | 21.8 (18.0 to 24.0) | 17.9 (17.0 to 18.5) |

- **H1 confirmed.** An early submit brings the draw down as far as a submit and wait did (limit set beforehand: 17.8 ms). It costs the CPU 0.07 ms.
- **H3 confirmed.** No shadow map was filled on any of the 16 commit frames.
- **H2 refuted from source.** The upload thread zeroes every pool and atlas of B's as it is made, which leaves at most 354 KB of buffers to clear on first use.
- **Why it works is not separated.** The submit both starts the commit's copies and wakes the GPU. Telling them apart changes no next step.

The swap by its verb (Task 6), same pair, machine and size, 8 crossings by turns, 4 each way. Milliseconds, median (range).

| | Into the horde level | Back out |
|---|---|---|
| Swap frame, commit work | 12.7 (10.2 to 18.0) | 13.3 (12.9 to 13.9) |
| Swap frame, whole CPU | 18.3 (13.8 to 23.7) | 30.3 (29.9 to 31.4) |
| Swap frame, GPU | 13.3 (11.2 to 19.2) | 12.1 (11.9 to 22.2) |
| Stepper frames | 6 to 8 | 1 |
| Stepper frame, commit work, longest | 4.6 | 5.7 |

- **Stepper frames were past the limit too** (read from H5's run on 2026-12-28, after the review). 11 of 31 took over 16.7 ms of GPU, 20.6 at worst, all on the way into the horde level; steady frames there have a p99 of 10. The cause is unknown. 4 took over 16.7 ms of CPU, but with two ticks in the frame. Acceptance holds every stepper frame to the limit, and the table above gives only their commit work.
- **H5 refuted.** The swap frame's whole CPU is past 16.7 ms both ways. The commit work alone fits but for one crossing. Two things carry the rest:
  - `sprite_collections` takes 7.2 to 9.3 ms, two thirds of the commit work. Task 3 cuts it.
  - The first tick after leaving the horde level takes 12.8 to 13.6 ms, once, in a level with no NPC. A whole commit's first tick took as long (13.7 to 14.5), so it is older than the swap. Cause unknown: H7.
- **H6 confirmed.** Every stepper frame ended within 8 ms. `navigation` needs no cut on this pair.
- **H4 confirmed,** on the GTX 1660 Super with `main`'s code. The one peak failure in 10 runs came 8 ms after the same test logged a failed growth job and gave the resize up. The logged cause is an invalid pool texture; that an allocation failed behind it is inferred. Another of the 10 runs failed on a level upload that raised the same error, which the fix does not touch: 87 GPU tests run at once on that card. With the fix, 2 of 15 runs logged a failed growth job and neither passed the peak: one ran clean to its end, the other failed 32 ms later on a level upload, so it is weaker evidence. A small sample, but the fix met its case twice and held.
- **H7 half right.** 12 crossings sampled with Task 7 in. The first tick now falls in the last stepper frame, and the samples of both directions share one call site. Of its 84 samples, 48 bind behavior graphs and equipment for the NPCs entered (`BrainPrograms::sync`), and about 12 free the tables of the NPCs left behind. One cause feeds both: `BrainComponent::from_graph` deep-copies the archetype's graph for every NPC. Those copies are also 24 of the 54 samples in the stepper's own units.
- **H7's timings do not count.** Frames alone in each level ran 3.5 to 4.8 times slower on the GPU than in H5's run. They read 1.6 to 2.4 times slower on the CPU, but most of that is the rig: it waits for the GPU inside the frame, so a slow GPU makes each frame owe more ticks. Shares of a profile stand; milliseconds do not.
- **H8 refuted: still slow** 10 minutes later. Frames alone took 1.9 and 11.0 ms on the CPU, 21.1 and 31.8 ms on the GPU. The GPU read over 90% busy for most of the run while its memory clock moved between 228 and 932 MHz, its core clock fell as low as 415 MHz and it drew 12 to 22 W at 74 to 81 °C. macOS reported no CPU limit. The Mac had been up 13 days. No older rig binary was left to run beside this one, so Task 7 is not cleared by a control yet: H10. No timing from this Mac counts until then.
- Stepper frames into the horde level spend a further 3 to 11 ms ticking NPCs, which Task 7's hold ends.
- **H10 confirmed.** After a restart the rig H7 used read 6.2 and 7.4 ms of GPU alone, and 1.2 and 6.5 ms of CPU. The GPU slowdown was the Mac's state. Task 7 is cleared.
- **H9 confirmed,** 8 crossings each, same quiet Mac:

| Median (range), ms | One graph per NPC | Shared graphs |
|---|---|---|
| Last stepper frame's tick, into the horde level | 30.2 (29.8 to 31.8) | 11.2 (11.1 to 12.8) |
| The same, back out | 14.3 (13.8 to 14.6) | 0.9 (0.8 to 1.0) |
| Stepper frames, into | 5 to 7 | 2 or 3 |
| Swap frame, whole CPU, into | 16.0 (14.0 to 20.5) | 17.0 (12.0 to 20.6) |
| Swap frame, whole CPU, out | 16.2 (15.5 to 17.8) | 16.2 (14.5 to 16.5) |
| Swap frame, GPU, into | 20.1 (13.1 to 28.6) | 16.2 (12.9 to 27.7) |
| Swap frame, GPU, out | 20.2 (16.7 to 23.4) | 24.9 (14.9 to 33.6) |
| Stepper frame, longest CPU, into | 38.8 | 19.6 |

- **What that leaves for the gate.** The swap frame's CPU sits at the limit, two thirds of it sprite sheets into the horde level. Its GPU passes the limit on 5 of 8 crossings and varies by 20 ms between equal ones, more than in H5's run. No stepper frame passed the GPU limit in either run. The last stepper frame's tick is the one CPU frame over the limit after the swap frame.

### Gate, first round
2026-12-28, Mac 5300M, 1920 × 1080, `72cf682d0`, both levels rebaked. First crossings, 5 processes each way. **Past the limit: the owner chooses what comes next.** Milliseconds, median (range).

| | Into the horde level | Back out |
|---|---|---|
| Swap frame, CPU | 21.1 (16.6 to 24.5) | 8.7 (7.6 to 9.4) |
| Swap frame, GPU | 22.1 (19.7 to 40.8) | 17.9 (12.3 to 22.8) |
| Last stepper frame, CPU | 20.5 (19.2 to 24.8) | 6.6 (5.0 to 6.9) |
| Last stepper frame, GPU | 18.4 (13.7 to 30.0) | 10.0 (7.3 to 12.7) |
| Steady frame of the level left, GPU | 11.8 | 13.5 |

- **H14: sprite sheets are off the swap frame,** 0.03 ms against 7 to 9. `placements` now takes 10 to 17 ms into the horde level, against 4 to 8 on first crossings before the merge. This change did not raise it: on the 1660 Super it takes 8.3 (7.9 to 9.2) before and 8.6 (8.4 to 10.5) after.
- **`placements` is the entity registry growing.** Each new slot adds a cell to all 22 component columns. It is a first arrival's cost only: the second in a process takes 0.3 ms, and the whole swap frame then takes 6 to 8 ms of CPU.
- **The last stepper frame's tick is the crowd's first.** It takes 11.2 to 14.9 ms against a later tick's 4.3, on every arrival. Of its 47 samples in a profile, 26 place feet, 12 are AI and 7 steering. `update_foot_ground_probes` poses every legged body on every tick, seen or not, and is about two fifths of a steady tick as well.
- **H11 half right.** The 8 ticks after that one also carry 32 first runs each and take 5.1, under 1 ms more than later ones. The first one breaks the bound, by the crowd and not by the first runs. The cap stands.
- **H13 refuted, narrowly.** Waiting for the early submit's work took 0.3, 0.4, 0.4 and 2.3 ms. The gate adds it.
- **The GPU follows the CPU part of the way.** Where the swap frame's CPU was 6 to 8 ms, its GPU into the horde level was 18.0 to 18.8 on 4 of 4 crossings, with no spike. That leaves about 6.5 ms over a steady frame, cause not separated, and 1 to 2 past the limit before a window's own work.
- One process of 7 out of the horde level ran every stage slowly for some 40 frames, 157 ms at worst. All stages slowed together, so it reads as other work on the Mac. Its swap frame counts above.

**GTX 1660 Super**, same maps and size, Balanced power plan, before (`0a0a80038`) and after (`6a701c258`) by turns, 5 processes each way:

| | Into, before | Into, after | Out, before | Out, after |
|---|---|---|---|---|
| Swap frame, CPU | 35.3 (34.2 to 35.8) | 14.4 (13.8 to 16.8) | 26.3 (25.8 to 28.0) | 5.8 (5.7 to 6.0) |
| Swap frame, GPU | 10.8 (10.6 to 11.5) | 10.6 (10.5 to 11.4) | 10.7 (10.5 to 11.0) | 10.7 (10.5 to 11.1) |
| Slowest stepper frame, CPU | 16.7 (16.4 to 17.0) | 17.2 (16.4 to 19.6) | 5.5 (5.1 to 17.3) | 7.5 (7.0 to 18.1) |

- **H12 and H14 confirmed there.** Sprite sheets took 19.8 to 21.0 ms and now take under 0.04. The swap frame's median CPU fell by as much both ways.
- **Its GPU fits,** by 5 ms at worst. The GPU question is the Mac's alone.
- **Its CPU is at the limit into the horde level,** by the same two causes. That power plan slows a CPU coming out of idle, so its misses may read high.

### Gate, second round
2026-12-28, `c464d4694`: room for the held level's entities made while it loads, feet probed only where a player may see them. Same maps, size and counts as the first round. Milliseconds, median (range).

| | Mac, into | Mac, out | GTX 1660 Super, into | GTX 1660 Super, out |
|---|---|---|---|---|
| Swap frame, CPU | 6.4 (5.7 to 7.3) | 8.4 (7.6 to 9.1) | 5.6 (5.5 to 6.2) | 6.1 (5.7 to 6.5) |
| Swap frame, GPU | 18.6 (18.0 to 19.2) | 17.7 (17.5 to 18.0) | 10.9 (10.7 to 11.4) | 11.1 (10.7 to 11.6) |
| Last stepper frame, CPU | 18.8 (17.9 to 20.3) | 6.8 (6.3 to 7.9) | 15.7 (15.2 to 18.0) | 7.3 (6.8 to 7.7) |
| Last stepper frame, GPU | 20.7 (13.2 to 27.0) | 12.5 (11.4 to 12.9) | 5.9 (5.6 to 7.3), the worst stepper frame | 6.1 (6.0 to 6.9) |

- **H15 confirmed on both.** `placements` takes 0.3 to 0.4 ms, and the worst held frame into the horde is 0.2 ms longer at most.
- **H16 half right.** A steady horde tick fell from 4.3 to 2.9 ms on the Mac and from 3.1 to 1.9 on the 1660 Super. The last stepper frame, which runs the crowd's first tick, fell by under 2 ms: over the limit on every crossing on the Mac, and on 2 of 5 on the 1660 Super.
- **What the first tick still does: each NPC resolves its archetype's tables for itself.** In a profile, `BrainPrograms::sync` is about 10 of the 22 samples in that tick: weapon attacks, draws and weapon names, the same for all 270.
- **H17 confirmed, by a Metal System Trace,** since the adapter has no pass timing. The swap frame composes 649 rows in 6.9 ms into the horde level (indirect 3.1, direct 3.8) and 540 in 5.4 out of it. The rest of the frame costs what a steady one does. Two swap frames were readable in the trace.

### Gate, third round
2026-12-28, Mac 5300M, `90d80fa87`: each archetype's AI tables resolved once for its crowd. Same maps, size and counts. **The CPU fits. The swap frame's GPU does not: the owner chooses what comes next.** Milliseconds, median (range).

| | Into the horde level | Back out |
|---|---|---|
| Swap frame, CPU | 6.9 (6.7 to 7.1) | 8.7 (7.1 to 8.9) |
| Swap frame, GPU | **18.6 (17.5 to 18.9)** | **17.6 (17.2 to 17.9)** |
| Last stepper frame, CPU | 12.5 (11.5 to 12.6) | 6.7 (6.5 to 7.3) |
| Last stepper frame, GPU | 13.9 (13.0 to 14.8) | 12.1 (11.6 to 12.7) |
| Steady frame of the level left, GPU | 11.7 | 13.3 |

- **H18 confirmed.** The crowd's first tick takes 4.2 ms, from 10.9, against a steady 2.9. No frame passed the CPU limit on any crossing.
- **No stepper frame passed the GPU limit** in these ten processes. The pilot before them read 33.9 ms on one last stepper frame. The second round read up to 27.0 there, though the trace shows no pass that costs more on that frame. The rig times from submit to done, so waits count. Cause unknown.
- **The swap frame's overage is the light rows** (H17), composed all at once. On this pair no row composes again in the 60 frames after, so none of them read anything the commit changed.
- **Still not counted:** a window's resolve, UI, billboards and first-person weapon.

**GTX 1660 Super**, into the horde level only, same size, Balanced power plan, before (`c464d4694`) and after (`90d80fa87`) by turns, 5 processes each. Milliseconds, median (range).

| | Before | After |
|---|---|---|
| Swap frame, CPU | 5.7 (5.7 to 10.6) | 5.5 (5.2 to 5.5) |
| Swap frame, GPU | 12.2 (5.0 to 27.3) | 11.7 (10.3 to 27.5) |
| Last stepper frame, CPU | 16.1 (15.7 to 20.5) | 10.0 (9.8 to 10.5) |
| The crowd's first tick | 9.5 (9.3 to 12.2) | 3.6 (3.4 to 3.7) |
| Steady tick | 1.9 (1.9 to 2.1) | 1.9 (1.9 to 2.1) |

- **H18 holds here too.** The last stepper frame passed the CPU limit in 1 of 5 processes before, in none after.
- **The swap frame's GPU passed the limit in 3 of the 10,** at 25 to 28 ms, on both builds. Cause unknown. Task 8f runs here again and has to explain it, or show that it is gone.

### Spike: what the first frame's shadows cost
2026-12-28, Mac 5300M, 1280 × 720, Task 8b's code. One process a line unless a count is given, so these place the cost; they do not judge the gate. GPU milliseconds.

| Swap frame | GPU | Frames after | Cached shadow maps filled | Direct rows over an ordinary frame's |
|---|---|---|---|---|
| Horde, in / out | 8.9 / 8.6 | 10.6 / 8.7 | 12 | 0 |
| Horde, no light may cast, in / out | 8.9 / 8.7 | 10.4 / 8.5 | 0 | 0 |
| Oversized, in, 2 processes | 47.0, 46.1 | 18.6, 16.1 | 15 | 2,969 static, 2,245 animated |
| Oversized, no light may cast, 2 processes | 23.9, 22.8 | 14.8, 15.2 | 0 | 0 |

- **Filling shadow maps costs next to nothing.** A Metal System Trace of the oversized swap frame shows no shadow pass over 0.15 ms.
- **The lights that switch to live shadows cost it.** Five baked lights promote at full weight on that frame, so their share leaves the probes. The trace puts Direct SH Promotion at 13.0 ms (0.7 on an ordinary frame) and Animated Direct SH at 14.0 (5.0).
- **Most of those rows hold none of the five.** One changed weight stales every row that carries any static light (`compose_staleness.rs`). By the generator's own light positions, five neighbouring lights reach 720 to 850 of about 2,900 rows.
- **Play pays it too, by the same rule,** on each frame of a promotion's 0.3 s crossfade, for the rows in view. Read from the code, not timed.
- **About 8 ms is left with no light casting.** In the trace the indirect pass takes 13.8 ms for the rows that take 8 to 10 on the frames around it. The rest is not placed.
- **H20 half answered.** The maps need no preparing, so no dry run was built. Whether one names the promoted lights is open until the owner wants it.

### Gate, fourth reading
2026-12-28, Mac 5300M, 1920 × 1080, one first crossing a process. Taken before 8d's build, to see what 8b left. The rebaked horde maps hold more than the third round's: two changing lights, a lift and a casting light. So both builds ran on them by turns: before is `90d80fa87`, 4 processes each way; after is `ec277e5cf`'s code, 9 each way. GPU milliseconds, median (range).

| | Before, in | After, in | Before, out | After, out |
|---|---|---|---|---|
| Swap frame | 22.5 (20.0 to 39.6) | 16.0 (15.2 to 19.3) | 20.1 (18.9 to 21.9) | 15.8 (15.0 to 16.7) |
| Last stepper frame | 24.6 (17.3 to 36.0) | 17.6 (17.0 to 36.5) | 14.4 (9.9 to 20.4) | 14.7 (13.9 to 15.8) |
| Ordinary frame of the level entered | 16.1 | 16.1 | 12.6 | 12.7 |

- **The CPU fits:** 16.1 ms at worst over 18 crossings.
- **H19 holds going in. Coming out, the rig cannot say.** The swap frame composes no row for the first time either way. Going in it costs an ordinary frame's GPU. The level outside is lighter, and its frames swing between about 7 and 15 ms on the same rows and meshes, one after the other, so a median of them is no ruler for 2 ms. The horde level's frames do not swing.
- **The horde level's ordinary frame is now at 16.1 ms,** so it leaves the swap no room. The shading pass alone takes about 10. That is the map's cost, on both builds.
- **Spikes of 20 to 37 ms** land on the swap or a stepper frame in 4 of 9 crossings in, and on under 0.4 % of ordinary frames. In a trace, those frames' passes cost an ordinary frame's, and the GPU starts them late. H21 and H22 did not explain them. The frame that spikes most is both the first to draw the crowd and one whose CPU work runs about 14 ms, and the rig never overlaps CPU and GPU as play does. The gate in a window answers which it is.

### Gate, in a window

2026-12-29, Mac 5300M, commit `af7f1142b`, a window with real presentation. Surface and scene 1920 × 1080, by a measuring-only window size. Model textures baked first; no placeholder drawn. No loading screen in any run. GPU time runs from a submission to its end, waits behind earlier work left out.

| Pair | Crossings | CPU over the limit | GPU over the limit | GPU limit, a → b, b → a |
|---|---|---|---|---|
| horde | 60, three runs | 0 of 242 frames, worst 15.0 ms | **10 of 242 frames, in 9 crossings,** worst 23.3 ms | 18.9, 18.8 |
| airlock | 20, one run | 0 of 60 frames, worst 14.7 ms | 0 of 60 frames, worst 18.8 ms | 19.2, 19.3 |
| oversized, reported only | 20, one run | 15 of 60 frames, all swap frames, worst 19.9 ms | 1 of 60 frames, 33.7 ms | 32.9, 32.2 |

- **The horde crossing misses its limit on the GPU, as the rule is written.** Equal stretches of steady play have a frame over it in 2 of 60 at the median, 5 at the 97.5th percentile. Six of the ten frames are middle stepper frames into b, three are last stepper frames into a, one is a swap frame into a. Cause unknown. Each composed 12 or 24 rows and promoted two lights, but so did the usual crossing frame.
- **The approach misses its rule as written:** 10 of 57 horde approaches, and 2 of 19 airlock ones, have a 99th percentile over the GPU limit. Steady play does as badly: equal stretches give 8 at the median (3 to 14), and 2 (0 to 5). An approach here is about 20 frames, so its 99th percentile is its longest frame. No approach's CPU passed the limit on either pair.
- No horde or airlock crossing frame took over 25 ms from the one before.
- The CPU ended slowed by heat in every run but the first, to 84 and 56% in the second and third horde runs. Seven of the ten frames come from the first two.
- **Not measured:** the GTX 1660 Super, an approach that begins in steady play, a fading predicted light. Every approach here is a return load, begun a few frames after a swap.

**Read again the same day,** by the Fable agent; the executor checked the figures below against the records.

- **Eight of the ten slow GPU readings are the clock's.** Each is followed by a reading of 1.6 to 5.3 ms, less than any real frame takes. None of 299 slow steady frames has such a follower. The clock saw those frames end late, so one reading ran long and the next short. The other two read 19.3 and 22.0 ms.
- **The horde crossing adds no GPU load.** Six frames from the swap on average 11.9 ms at the median and 12.8 at most; steady play averages 12.2, with a 99th percentile of 13.4. On the airlock pair they average 13.2 and 16.6 at most, against 12.0 and 14.6.
- **A single GPU reading is a poor judge here.** Steady frames alternate between about 8 and 16.5 ms. A low GPU clock under vsync is the likely reason; no run has tested it. A limit at steady play's 99th percentile, asked of 242 frames, fails nine times in ten with nothing wrong.
- **The gate missed a stall.** Some frames near a seam reach the display's queue 3.5 to 6 ms late, and the next comes that much early. On the horde pair the interval passes 19.5 ms on 12% of loading frames, 20% of middle stepper frames and 23% of first frames after, against 0.1% in steady play. The time is in the wait for the display, not in work. None passed 25 ms.
- **Two runs next,** written before either (2026-12-29). The record now splits the wait and logs long background calls (8i).
  - **H27: a background thread's wgpu call holds the lock the present takes.** One horde walk, vsync on, approaches from steady play and returns both. If right: at least 8 in 10 late frames near a seam have their lateness in the present, and overlap a background call of 1 ms or more that began before the present did, far above the share of on-time frames that do. If wrong: the lateness is in the acquire, or no such call is there, or it began after. The done clock's own polls take the same lock, so a call of its thread counts apart: if they are what overlaps, the run repeats without GPU timing.
  - **H28: the 8 and 16.5 ms alternation is a low GPU clock under vsync.** The short horde walk, vsync off. If right: steady GPU time has one mode, at 8 to 10 ms, and lag-1 correlation near 0. If wrong: the two modes stay.
- **H27 confirmed, and narrower than guessed** (commit `aa0656289`, 20 crossings, ten approaches from steady play). Of 54 late frames near a seam, 53 have a long present that a background call was already under way for; 83 of 716 on-time frames there do too. In 51 the present ends within 0.1 ms of that call. The call is `create_buffer` of a staging buffer mapped at creation: wgpu-core zero-fills it under the snatch lock's read half, and the present takes the write half. An upload block is 4 MiB and takes 5.9 ms at the median, 8.5 at worst. No submit did it, so bounding submits in time would have cured nothing. The done clock's polls began first in one of 67 late frames: it waits too, it does not cause.
- **H28 confirmed.** With vsync off, steady GPU time has one mode at 8 to 10 ms, 8.6 at the median, and lag-1 correlation 0.01. The CPU ended at 36% speed, which may be the 6% of frames past 14 ms.
- **H29, written before the run: with 8j in, no background call makes a present late.** The walk of `horde-steady-1` again: vsync on, 20 crossings, approaches from steady play.
  - If right: no `create_buffer`, `poll` or `encoder_finish` of 1 ms or more on the upload or stream thread overlaps a present; presents over 2 ms fall from 90 to a handful; late frames near a seam fall from 54 to steady play's share; the approach takes about as long as before.
  - If wrong: a long present still overlaps a call, which names the next holder, or late frames stay with no such call and the cause is elsewhere.
  - Counted apart: the done clock's own polls, and whole missed refreshes.
- **H29 confirmed** (commit `a1e69a54b`, 20 crossings). Late frames whose lateness is in the present fell from 42 to 0, and no upload or stream call that overlaps a late frame is left. While a level loads, neither approach has a late frame: 0 of 274 and 0 of 168, from 14 and 4. b→a passes whole. The a→b crossing has 2 late of 50, from 14: 19.7 and 20.2 ms against a limit of 19.67, each a stepper frame queued late by its own work, with no refresh missed. One in 100 allows none of 50, so it still fails.
- **The GPU clock died 20 seconds in**, so H29's run judges the GPU on few frames. wgpu-core asserts in a `Wait` with a time limit when another thread's poll empties the queue between its two looks, and 8j polls more often. Only the done clock and the playback timer's shutdown wait that way: no frame of a player's does. Being fixed before the gate runs again.
- **Fixed:** the clock hears of a submission's end from a callback (`2d986626e`).
- **Predictions for the gate at `2d986626e`**, written before it: `horde-steady` twice, `airlock`, `horde` and `oversized` once each.
  - H30: a whole missed refresh is the GPU's lateness, near a seam or not. If right: at least 8 in 10 frames over 25 ms have a GPU time over 25 ms on them or up to two frames before, and their share is no higher in crossings or while a level loads than in steady play. If wrong: they come with ordinary GPU times, or crowd round the seam.
  - H31: what is left late in the crossing is a stepper frame's own CPU work, queued a little late. If right: every one is under 21 ms, with 8 ms of work or more, and a refresh is not missed. The airlock has none. If wrong: a late one waits on the acquire or the present.
- **Second gate** (`2d986626e`, 5300M, 1920x1080, 100 crossings, no loading screen, a GPU time for every frame):

  | Pair | Crossing | Approach, while the level loads | Approach, dispatch to swap |
  |---|---|---|---|
  | Horde, 60 crossings | **passes** both ways: 0 late of 152 and 90, CPU at most 14.4 ms | passes: 1 late of 768 and 1 of 497 | misses: 8 frames over 25 ms of 31,007; 6 six-frame GPU averages over, 18.3 ms at worst |
  | Airlock, 20 | **passes** both ways: 0 late of 60, CPU at most 10.0 ms | passes: 0 late of 248 | misses: 10 over 25 ms of 21,264; 6 averages over, 17.6 at worst |
  | Oversized, 20, report only | misses: 8 late of 60, 34.7 ms at worst | misses: 333 late of 5,534 | misses: 1,314 late of 19,753. Its steady play is over budget too: the GPU's own p99 is 23 ms |

  - H30 confirmed. 30 of 35 whole missed refreshes come with a GPU time over 25 ms on that frame or up to two before. Ordinary play has 9.5 in 10,000 frames, a held level 2.8, and the 2,318 frames of loading, settling, crossing and the frame after, none.
  - H31: nothing is left late in a crossing, so there was nothing to judge.
  - What still misses is the wait with the next level held ready, for minutes in these walks. That is ordinary play: nothing is at work. **The owner ended the approach where the level is held** (2026-12-30), so the third column is no longer judged. **The horde and airlock pairs pass on the 5300M.** The skipped refreshes of ordinary play are not the seam's; they want a look of their own.
- **The gate on the GTX 1660 Super** (`3fe374920`, 2026-12-30; i5-9400F, 60 Hz, Balanced plan with "Best performance", warm maps, 100 crossings, no loading screen): **missed, on CPU.**

  | Pair | Crossing | Approach |
  |---|---|---|
  | Horde, 60 crossings | misses: 19 of 724 frames over 16.7 ms, 57.9 at worst, in 4 crossings of 60. GPU passes, 15.1 ms at worst | A to B misses on 1 CPU frame, 32.3 ms, and a GPU average of 16.7; B to A passes |
  | Airlock, 20 | A to B misses on 1 frame, 18.2 ms; B to A passes | A to B passes; B to A misses on 1 frame, 18.7 ms |
  | Oversized, 20, report only | 1 frame over each way, 18.8 at worst | GPU averages over, 17.6 at worst |

  - H33: the frame thread writes about 270 warnings, one an NPC with no `enabled_on_spawn`, to the log as B's placements spawn, and the log is a file on a slow disk. If right, silencing them takes a crossing into B from 16 to 22 stepper frames to 8 or fewer, and no frame over the limit names `archetype_sweep`. **Confirmed**, 40 crossings: 3 to 4 frames, none. A run's filter was `info`; a player's shows errors alone, and pays none of it.
  - H34: 3 frames in 40 crossings are still 15 to 17 ms over, in `model_install` and `trigger_pools`. If they are log writes too, a run at `RUST_LOG=error` has none in 60 crossings. If not, the load's own threads push the frame thread off its core as the level left is freed and the next load starts: ordinary play has such a frame about once in 10,000.
  - **Fault found, on every scripted run on Windows:** a run that ends in `about_to_wait` calls `exit()` and returns, and winit then waits for a window message that an idle desktop never sends. 2 runs of 7 hung; a posted message ended the second at once, its report whole.
- **Finished build** (`cb5c97729`, 5300M, 2026-12-30):

  | Pair | Dispatch to held, warm, worst | Cold, one load | Swap frame CPU | Stepper frames | Slowest stage |
  |---|---|---|---|---|---|
  | Airlock | 0.27 s | 0.31 s | 7.3 to 10.0 ms | 2 | `level_set`, 1.6 ms |
  | Horde | 0.50 s | 0.47 s | 8.2 to 12.4 ms | 4 or 5 into B, 2 back | `archetype_sweep`, 4.1 ms |
  | Stress | 2.10 s | 2.12 s | 7.3 to 10.2 ms | 2 | `level_set`, 2.7 ms |
  | Oversized | 5.27 s | 4.95 s | 8.8 to 11.5 ms | 2 | `level_set`, 2.3 ms |

  - **Two levels** on the stress pair peak at 1,612 MiB with what they share, of 2,048. A second test reads 1,575 without it, about 60 more than the first; not traced.
  - **While B loads and settles** beside stress A, no frame of 594 passes 7.7 ms of CPU or a 25 ms interval.
  - **Loading-screen commit frame:** campaign-test 26 to 31 ms, from 50 to 53 on `main`; the seam maps 4.5 to 7.7.
  - **Classic entries** are as fast as `main`'s, 5 runs each: campaign-test 887 ms to the first frame against 892, stress-seam-a 1,322 against 1,308. The longest pause is shorter on both.
  - **Pictures:** 61 of 61 scenes on 16 maps equal `main`'s byte for byte. 12 scenes on 3 maps are still to take. `stress-seam-a` bakes differently from `main`, as it should: its cells are cut where the seam ends (Task 10).
  - **Resize steps** are as at checkpoint 2, within 10%; B's settle after them is 233 ms, from 120 to 150. **Blind walk:** 3 to 40 µs a player on average, 0.4 ms at worst on the hallway map.
  - The log's `ready at N ms` marks the end of the load, before the settle.
- **Whole missed refreshes come in ordinary play too.** Nine frames of 28,779 took 32 to 38 ms, the run's second frame among them, all waiting to acquire with no long background call. Three fell while the next level was held. An approach held for minutes meets one by chance, so the rule's 25 ms clause can fail with nothing wrong at the seam. For the owner, once the gate has run again. Seven of the nine come with a GPU time of 30 to 39 ms on that frame or up to two before it, so the GPU was late, in ordinary play as near a seam. H29's run had 28: 24 of them in 1.9 seconds while a level was held, with no GPU times to match.

### Way forward
Approved by the owner, 2026-12-28, after an independent reviewer read the code and the raw frames and agreed it with the executor. The next release ships without this branch, so it can take the time to be right (owner). `contract.md` binds Tasks 9 to 14: what each may assume of the others. Items 1 and 2 do not wait for it.

1. **A light that switches recomposes only its own rows.** Today one changed promotion weight stales every row holding any static light that can promote (`PassStaleness::fire`), against `rendering_pipeline.md` §4: "the direct rows carrying its term". An index from light to rows, built from the light list each id-41 row brings at install plus the mover channel's promotable rows, replaces the blanket trigger. Direct passes only: bounce gains no weight trigger, and the index stays out of `MoverChannelRows`. Proof: the compose-plan oracle with a weight per light, untouched rows byte for byte, then one before-and-after run on the oversized pair that takes in a promotion during play.
2. **8e finishes.** Rows and frames are printed as facts, the time as "composing takes at least". Nothing compares it with the crossing time until window runs show what a whole settle costs.
3. **Task 9 no longer waits for the gate,** and takes the 30 ms frame before B is ready. Task 10 runs beside it if a builder is free.
4. **A held level picks its promoted lights ahead,** from the arrival view, the placements at spawn state and the carried players, whose pose in B the seam gives. A wrong pick costs that light's rows, never the level's.
5. **A small airlock map, then Task 12,** so the first crossing in a window is the ideal pair.
6. **The gate (8f) moves into a window.** Its limit is relative, as *Delegated answers* states. Held and settling frames get a row. `transition_swap` carries each stepper frame's count of meshes drawn for the first time. The horde pair is lightened first by extent or surface count, to about 12 ms, and keeps its lights and lift.
7. Then 11 and 13 to 20.

Not in this brief: the indirect pass recomposes every lit row each frame while any light's curve runs, 8 to 10 ms of the oversized hall's ordinary frame, and the horde level's shading pass takes about 10.

## Review of Tasks 3 to 7b
2026-12-28, at ef5db3684: 12 read-only reviewers over about 16,600 changed Rust lines, before the gate instead of after it, since reading needs no quiet Mac. No breach of R1 to R4. Every row of these tasks is met in code. A loading-screen entry installs what `main` does, in the same order. Its one difference in play was the NPC first run, below.

**The rig, before any figure counts**
- Print the worst CPU and GPU over the swap frame and every stepper frame, for each crossing, with ticks beside every CPU figure.
- Count the GPU work of the early submit. The clock starts after it, so up to about 3 ms is in no figure.
- Pace frames so a slow GPU adds no ticks.
- `measure.sh` takes its binary and extent as arguments, prints both, and refuses a label already used.
- Judge first crossings, from several processes. Take from the limit what a window draws and the rig does not: resolve, UI, billboards and the first-person weapon, measured once at 1080p. Name the level sounds it does not register.

**Faults, all through the swap only**
- An emitter the stepper places fires before its sprite sheet is bound, and its particles keep the wrong sheet.
- A mesh the stepper places is drawn before its clips and attachments are bound.
- A's freeing queues behind a next load's long tasks, and its lanes keep the running level's rank.
- The mod's own set is validated against a level that is not there yet: valid steps are cut for the length of the hold, with false warnings.
- `onComplete` runs when its command is queued. It moves to when the command runs. A `wait` still counts from issue; document it.
- `occupancy.<tag>` reads 0 through the hold, so a mod condition ends and fires again.
- A swap ended early leaves `App::level_load` set.
- ~~A guest whose pawn spawns in the hold loses carried health.~~ Cannot happen: no guest takes part until the stepper's last frame (Task 15).
- Part of the placement order is worked out on the swap frame; the Decision puts it on the load's worker.

**Faults a classic entry or ordinary play meets**
- Two sequence-step warnings lost the step's number.
- A hidden frame that submits nothing never learns what the GPU finished, so on a loading screen a failed growth's retry waits while the window is hidden.
- An NPC's first dormant run spans one tick in the AI and up to 29 in steering.

**Read again and found false:** that A's collision is freed on the swap frame. `release_level` moves it into `RetiredLevel` before it clears the fields. And that every seam load walks the portal graph: one behind a loading screen names no seam, so it never does; a test now pins it.

**Proof missing for rows marked done:** a carried player and a real projectile advance on each stepper frame; the first shot on the swap frame (P81); a respawn mid-stepper (P61, P81); no pickup in the hold (P70), and each other per-entity gate; full-weight light on a swap; the source-reading tests, which miss a second ungated call.

**Docs:** `boot_sequence.md` §9 calls the hold unbuilt, and `rendering_pipeline.md` §4 the swap. Smaller comment fixes go with the code they sit in.

**How Task 7c splits them.** Groups 2 and 3 share the swap's file, and 3 and 5 the commit stages, so those run one after another.
1. The rig, first.
2. Release and retirement: A's queue rank and lanes, the retry while hidden, a swap ended early.
3. What a held level shows: emitters and meshes until they are bound, arrivals counted as entering a cell, and whether a light or fog animation started by a stepper-placed entity stops the last frame's pass.
4. Scripts in the hold: what the mod's set is checked against, `onComplete`, occupancy, the step numbers in warnings, and docs.
5. Load order: placement order and the portal walk on the load's worker, for loads beside a level only.
6. The hold and NPCs: a guest's carried health, body splash damage, map-placed descriptors with movement.
7. The missing proofs above.
8. Docs and comments.

SH needs nothing like `settle_lightmap_plan` for a failed growth job. Capture grows SH pools on the frame thread, with no job to fail, and its preload submits a frame a pass.

**For later tasks**
- Task 12: whoever sets `swap_queued` clears it on a finished and an abandoned swap. The swap runs from the request drain only.
- Task 14: `viewmodel/motion` keys on the pawn's and weapon's ids.
- Task 15: the host sends no level-tick reading while its level is held, or a client admitted then keeps a join tick from the old clock. Holds: with no client taking part, no snapshot leaves the host.

**Answered by the owner, 2026-12-28**
- **The tick clock at a swap: left alone.** Asked for the answer that serves the engine longest. The brief re-armed the clock and the code left the commit's time out; both drop real time. The next frame then shows less motion than its time, and a host's ticks slip against its clients' at every swap. Dropping it guarded against commits of tens of milliseconds, which the frame limit now rules out. So a swap frame is timed as any other: `leave_out_until` is gone, and the brief's row and the hub's table, AC 12, AC 23 and client commit say so.
- **An NPC's first run: at once.** The owner does not want enemies to wait half a second on purpose. A spawned or revived NPC runs on that tick again, as on `main`. Only a crowd waits: past `FIRST_RUNS_PER_TICK` (32) on one tick, those no player perceives run on the next ticks, so 270 are done in 9, or 0.15 s. H11 checks the cap. This also ends the one fault above where a first run spanned one tick in the AI and up to 29 in steering.

## Next runs
Written before the run, per `development_guide.md` §6.3.

The GTX 1660 Super runs H12, H13 and H14 first. The Mac runs all four, and its figures decide the gate.

| Hypothesis | Run | Confirmed if | Refuted if | What it changes |
|---|---|---|---|---|
| H11. With shared graphs, 32 first runs a tick cost little enough to hide | The rig after Task 7c, the horde pair, first crossings | No tick that carries 32 first runs takes over 2 ms more than a steady one | One does | Confirmed: the cap stands, and may rise. Refuted: lower it until it holds |
| H12. The swap frame misses the limit at 1920 × 1080 before sprite sheets move off it, on CPU by about what they cost (7 to 9 ms) and on GPU on some first crossings | The rig after Task 7c, the horde pair, 5 processes each way, one crossing each | The swap frame's CPU is over 16.7 ms on most crossings and `sprite_collections` is the largest stage; any GPU miss is on the swap frame alone | The CPU fits with the sheets still in it, or a stepper frame misses on GPU | It is the "before" of Task 3's second half. Confirmed: build that, then gate. A stepper frame over on GPU is a cause not yet named, so trace it first |
| H13. The early submit's own GPU work is small | The same, 2 processes each way with the copies waited for before the frame | The waited time is under 2 ms | It is more | Refuted: add it to the swap frame's GPU figure in the gate |
| H14. Sprite sheets that load with the level leave the swap frame, and nothing takes their place | H12's run on the build with the change, by turns with H12's | `sprite_collections` is under 0.5 ms, and the swap frame's median CPU falls by at least 80% of what the stage cost before | The stage stays, or its cost shows up in another stage or in a frame before the swap | Confirmed: the gate judges this build. Refuted: find where the work went before gating |

**After the gate's first round.** The owner chose to fix both CPU causes, time again on both machines, then trace what is left on the Mac's GPU (2026-12-28).

| Hypothesis | Run | Confirmed if | Refuted if | What it changes |
|---|---|---|---|---|
| H15. Making room in the entity registry while the level is held takes that cost off the first arrival | The gate again, 5 processes each way, on the build with both changes | `placements` is under 1 ms on first crossings, the swap frame's CPU into the horde level is under 10, and no held frame is over 2 ms slower than before | The stage stays over 1 ms, or the held frames pay it in one piece | Refuted: profile the stage again before anything else |
| H16. Feet probed only where a player may see them cut the crowd's first tick, and every later one | The same runs | The last stepper frame's CPU is under 16.7 ms on every crossing, and a steady tick in the horde level is at least 1 ms shorter | Most of the horde is perceived from the seam, so the ticks barely move | Refuted: the owner chooses between a held frame more and a slower one |
| H17. With the CPU short, the swap frame's GPU passes the limit by the light rows it composes | A Metal System Trace of crossings both ways, since the 5300M has no pass timing: each pass's time on the swap frame against the median of the frames around it | The compose passes hold most of what the swap frame has over a steady one | Another pass does, or the passes do not add up to it | Names the pass to work on. Not the gate's figure: tracing slows frames |
| H18. Resolving each archetype's AI tables once for its whole crowd cuts the first tick | The gate again on the Mac, 5 processes each way, on the build with the change | The first tick into the horde level is at least 3 ms shorter than its 10.9, and the last stepper frame's CPU is under 16.7 on every crossing | The tick falls by less, or the frame still passes the limit | Confirmed: the CPU fits, and the owner gets the GPU question alone. Refuted: profile the tick again |
| H19. A held level that composes its own light leaves the swap frame an ordinary frame's GPU cost | The gate again, 5 processes each way, before and after on the rebaked horde pair; then the oversized pair | The swap frame's GPU is within 2 ms of B's ordinary frame at the arrival pose, no row composes for the first time on it, and A's frames while B is held stay under 16.7 ms | Other first-time work is left on the frame, or the held compose pushes A's frames over | Confirmed: Task 9. Refuted: trace the frame before anything else |
| H20. What shadow work a first frame owes is known from the arrival pose and the placements at spawn state | One traced swap each way on the rebaked horde pair and the oversized pair, listing each shadow map filled and light promoted, against what a dry run of the light slots picks while B is held | The dry run names every map the swap frame fills | The slots depend on state the commit makes | Confirmed: fill them while held. Refuted: the owner chooses among the spike's options. **The spike:** the maps cost next to nothing; the promoted lights' rows are the cost |
| H21. The spikes beside a swap are the crowd's first use of staging and bone memory | The horde pair, 6 processes in, that level entered once before | No swap or stepper frame passes 20 ms | One does | **Not confirmed:** 2 of 6 did |
| H22. The spikes are the freeing of the level left behind, which lands on the frames after the swap | The same crossing, 10 processes with the freeing put off by 3 s, by turns with 10 without | None with it put off; some without | Spikes in both | Confirmed: free in shares, or later. Refuted: trace a spiking frame's waits. **Refuted:** 7 of 10 spiked with it put off, 5 of 10 without. Both arms ran one program, built while Task 8e's edits were in the tree |
| H23. A fade during play costs what its own lights' rows cost (8g) | `light_fade_cost` on `oversized-seam-b` at its seam, 1080p, 10 fades, once with the renderer of `7885e109c` and once with 8g's | Before: about 3,000 rows in each direct pass on every frame of a fade. After: 933 at most, and the fade's added GPU time down by two thirds or more | The same rows, or time that does not fall with them | Confirmed: 8g is done. Refuted: read which trigger still stales the rest. **Confirmed:** direct rows on a fade frame fell from 3,006 and 3,006 to 402 and 1,031, of which 37 and 761 compose on any frame there. GPU on a fade frame fell from 39.5 to 22.9 ms, against 20.1 and 20.7 ms with no fade: 19.4 ms added before, 2.2 after. On `campaign-test`, from two places, both renderers compose the same rows, so the fix pays only where most of a view's rows hold none of the moving lights. The next release does not need it |
| H24. The 12 room lights now baked only bring `horde-seam-b`'s ordinary frame to about 13 ms (9c) | The horde pair, 2 crossings each way in 3 processes, 1080p | Median of ordinary frames 12 to 13.5 ms in B, and near it in A | 14 ms or more in B | Confirmed: this is the gate's pair. Refuted: the textured pass is what is left, so change the shared hallway or accept the figure. **Refuted:** B 14.8 ms, A 12.9, over 900 frames each. B draws 14 to 15 meshes there and A 3. Accepted: a hallway thinned until the gate passes would not be the expected case, and the limit is relative. Swap frames 15.8, 19.1 and 31.1 ms in, 14.9 to 15.3 out, so the spikes coming in remain for the window gate |
| H25. The 28 to 31 ms GPU frame before the next level is ready comes from zeroing that level's new pools. The upload thread submits the clears with nothing to hold them back, so they queue ahead of one drawn frame. On the oversized pair that is up to about 500 MiB | The oversized pair, 1080p, 3 processes with one crossing each way: every frame's GPU time beside the times the pools' job starts, submits and ends. Then the same with those submits held to the GPU's pace, as staged writes are | The long frame overlaps the clears in every run, and with them paced no frame before the level is ready is over 3 ms above the ordinary median | The long frame falls outside the clears, or pacing leaves it | Confirmed: pace the clears, in Task 9. Refuted: trace that frame's passes and the uploads beside it. **Confirmed:** one frame of 33.8 to 39.3 ms in each of 6 crossings, on the clears each time, against about 19 ms around it. With no more than two of those submits waiting on the GPU, the worst frame before the level is ready was 20.3 to 21.7 ms in 6 of 6. The pools' job takes 181 to 205 ms, from 74 to 89, so the load is about 0.12 s longer |
| H26. Entering the horde level, the stepper's last frame takes about 21 ms of CPU because the first full tick wakes its 270 NPCs at once. The stepper's own work there is about 4 ms | `walks/horde.json` in a window, 1080p, 10 crossings each way: that frame's CPU split into the tick by stage, the return load's dispatch, posing and the draw's preparation, beside the frames after it | The tick takes 10 ms or more of the 17 left over, and a few ms on the frames after | The tick takes under 5 ms | Confirmed: spread or prepare what the first tick does for each NPC. Refuted: the split names the part to cut. **Confirmed:** 14.4 ms of tick work, 10.5 of it each NPC building its own copy of every weapon, its strikes' included. Weapons are now built once a tick and copied. Ten crossings each way, scene at 1280 × 720: that frame went from 20.8 (23.1 worst) to 14.6 (20.2), still past the limit on the three crossings that ran two ticks in it. So the last frame no longer shares its time with stepper work: a trial read 11.1 (13.6) in ten crossings, none with two ticks. Each swap takes one more frame for it |

## Overlap with open work
Read on 2026-12-27; recheck at each merge of `main`.

| Work | Touches |
|---|---|
| `E16--particle-effects` (merged, #812) | Merged here on 2026-12-28. A mod declares every effect, so all its sprites register in one stage, on the swap frame. The second sprite stage after `levelLoad` and the emitters' wait for their sheets are gone. No frame writes an emitter any more, so a data script needs only its lights shown as placed. The level's surfaces resolve on the swap frame, ahead of the first hit |
| `E20--sdk-agent-surfaces` (draft) | The live channel's client verb and its docs. It passes dumps through unread, so the new section needs nothing from it |
| `movement--eye-easing` (ready) | The eased eye joins the view carry. Whichever lands second checks the swap on screen |
| `portal-area-cut-retirement` | Regions and windows change: rebake the pairs after it lands |

# Checkpoint 2 (landed: PR #808, merge dfc5f5867)

approved; read at: 1a7097f87; what `see-through-surfaces` changed re-read at 9382b5952; `main` merged up to 1054ea303

**This plan covers checkpoint 2 only**, in one pull request into `main`. Branch `e25-seam-windows`.

Every source symbol checkpoint 2's Decisions and Path cite was re-read at 1a7097f87. No Decision premise is false. One Acceptance row changed meaning during the build, on the owner's ruling of 2026-12-25: lightmap resizes hold (row 6). The owner approved this plan and how three passages read (*Confirmed readings*).

## Scope
- **Builds:** seam windows (PRL id 63), generated and authored prefetch regions, resizes of the SH, lightmap and mask pools, the fit guard, the Build Summary's window lines and the stress seam pair.
- **Not here:** prefetch targeting, the measured distance and the blind check (3); the swap, the capped stepper, the wait and D8 conversion (4). No production code loads beside a level yet, so the test-only beside verb holds B, and tests supply B's matching seam and whose eyes are where.
- **What a player sees change:** nothing. `seamless` seams still cross as classic, and pools grow as before.
- **What an author sees change:** the `level_seam_prefetch` brush, new build errors and warnings, and window lines in the Build Summary.
- **Foundation (owner, 2026-12-24):** this work builds on `see-through-surfaces` (PR #792), its SH probe lookup fix included. The owner accepted merging it here before it reached `main`; #792 has since landed (a6925cc9b) and `main` is merged in. The task order did not change for it.
- After landing, the brief stays in `in-progress/` and U3 stays unticked.

## Confirmed readings
Approved by the owner with this plan, 2026-12-24. Each keeps its rule's meaning. R2's is now written into the rule itself (`ip-recheck.md`, `rendering_pipeline.md` §4).

1. **R2, "copies whole records byte for byte".** An SH sparse row stores where its tiles sit as absolute addresses. When a shrink moves a row, its tiles and light list copy byte for byte, and its address table is rewritten. That table is read as the map entry R2 already lets repoint, and it repoints only once the tiles are in place.
2. **Wire format, id 63's SH figures.** The brief gives their units, not how a reader finds the count of leads and families. The record holds id 49's bound tail in its existing layout, which carries its own counts, so one codec serves both. The loader refuses a record whose leads or families differ from id 49's.
3. **P7, "no install lands in the old pool once it is swapped out".** A batch asked for before the swap can land after it. It writes both pools, nothing samples the old one, and the old one drops only after that batch lands. The pin is read as: no install lands *only* in the old pool. This is SH's case; a lightmap resize holds, so no batch spans its swap.

Approved by the owner, 2026-12-27, before landing:

4. **R4 and P75, the step A waits on.** A resize step of B's that a growth of A's waits on goes before A's requests on the stream thread, with only what it must follow. This is the order a resize depends on, not a ranking of demand, so R4 stands. Evidence and limits: `ip-recheck.md`, *Second read*.

## Corrections
- "Warns as today's net does" → growth during play logs no warning; the "outgrew" lines sit on the synchronous path only capture and tests take. The warning is new, logged where a growth is granted, once per ask (P74).
- "A growth after a jam already reuses the last size, and a waiting growth can too" → true of the lightmap after a jam only. SH holds its plan while an old generation drops, which serves a waiting growth. The lightmap needs a new state, sized and not begun, that returns the seats it planned past the live layers.
- "The growth's waiters stay counted misses under the 24-frame ceiling" → the lightmap ceiling counts held drains only (`note_hold`). A guarded growth's wait gets its own count under the same ceiling.
- "A step's transient peak is its family's old and new pools" → true of planned steps. One need growth can cover the lightmap and mask pools together, so the guard projects every pool a change creates.
- "`HubGraph::within_distances`" → it is on `Neighbors`, which stops at 32 m. Regions use `HubGraph::settle_from`, which has no cap.
- "Map an authored brush to cells as `teleport_routes.rs` does" → that code is private, needs cell hulls that never reach packing, and sits behind a cache whose key ignores seams. The brush-to-cell test moves to a shared function, run in its own step before packing.
- "Hold that allocation until it fits" → one geometry job builds the SH, lightmap, mask and probe pools with the world mesh, and `finish` fails if it arrives first. Both are parked in the build, before they queue, and the main thread releases them in order. The upload thread stays free, because A's shrink needs it to make B's room.
- A lightmap and mask block's addresses share one table entry, so either pool's shrink needs a second table covering both.
- A planar mirror's cells are mandatory in both the lightmap and SH paths today. P38 needs a new optional class for cells only a mirror shows, used while A is at window size.
- "Drive it with the walk harness" → the harness never turns on sliced growth, so today's walks show no growth hold. It learns that first, and its growth figures move.
- `done/spatial-residency--lightmap-bounded-pool`'s sizing keeps a 96 MiB floor, and SH takes every family whole once its dense pool reaches the whole map. On a small map a window is then no smaller than the full pool, and the shrink is no step at all.

## Delegated answers
- **SH shrink: clear the tail, then copy.** Growth's copy needs every address equal in both pools, and dense addresses live in one shared table. So a shrink first empties the slots past the new size inside the live pool: placement is capped, undemanded residents there are evicted, and demanded ones copy down and recompose before their words repoint. Then today's growth copy runs into the smaller pool. The clearing creates nothing and can stop at any drain (P46, P49). Evicting and re-reading instead was rejected: it darkens surfaces A still needs.
- **SH words of one node change together.** The SH probe lookup fix on the `see-through-surfaces` branch makes the shader read a merged node through its first valid word. A move that repoints part of a node before a draw would sample the wrong slot, so a node's words repoint in one write or are zeroed first. A test moves nodes live and checks it.
- **A guarded growth in the pool model.** Today's hold keeps the seats a growth plans past the live layers, so it cannot wait. While a level is held beside, the model sizes a growth apart (`GrowthHold::OnceBegun`), waits unheld for the arbiter, then holds from its start to its swap. Alone, a level keeps `ThroughSwap` as it is. A growth open when the other level arrives finishes as it began.
- **A shrink's evictions are bounded.** A landed layout leaves some band blocks out. They leave at a fixed number a drain, under the hold, before the first copy.
- **A pair waiting for a swap** is set aside and charged nothing against the install cap, as a held pair is today.
- **Planning a shrink again** waits on its own gate, which lifts only when demanded texels fall. Today's repack gate also lifts on any eviction.
- **The guard's reading** is the ledger's running total (`held_bytes`), projected from sizing code, not rows. Lightmap generations are relabelled retiring at their swap, as SH's are, so "an old pool has left" needs no level id while one resize runs at a time. A released level has left once its set holds no bytes and its build has ended.
- **Where the policy lives.** A pure function of the held bundle, eye cells and window records, run just before the streaming step; checkpoint 3 only feeds it. The arbiter that grants one change at a time sits in the renderer beside the frame's streaming spend, since both levels' drains pass there. A refusal returns in the drain's outcome, and the app releases B at the next poll.
- **P75 on a spent clock.** Where B's drain is skipped, a resize-only entry lands and asks for its next slice, and nothing else.
- **P75's step on the stream thread, under R4.** The first build raised all of B's queued requests while A waited, which reprioritised B's demand. Now the awaited step's own requests go before A's, and with them only the requests of their lane that the step must follow, because its copies read what those write. Some of these are B's installs, bounded by its in-hand caps: 32 MiB or one oversized cluster for SH, four placed batches for the lightmap. This is read as the order a resize depends on, not a ranking of demand. The bound is read from source. Task 17 saw no delay to A beyond a frame, on a small demand; the bound comes to 26 to 86 ms, computed (*Measured*). The owner accepted this reading on 2026-12-27 (*Confirmed readings* 4).
- **A failed load at the seam a level was entered by** (P26 beside P101). The level stays at its window size until the local eye leaves that region. Its pools were made that size and never shrunk for the failed load, so P101's regrow has nothing to undo.
- **Shared sizing.** SH's headroom, layer shape and whole-family rule move into `level-format`, beside the lightmap's, so the build and the runtime price from one source. Whole-load pricing goes there too, where the CLI can call it on a built `.prl`.
- **Generated distance:** provisional. The rule's speed times 4.1 s: the slowest load total measured on the 5300M (1.9 s) plus the slowest settle beside a level (2.2 s). Checkpoint 3 measures it. **Measured 2026-12-30, kept at 4.1 s:** the stress pair, the slowest a generated region serves, takes 2.12 s cold on the 5300M, which leaves room for a slower disk. The oversized pair takes up to 5.27, nearly all of it composing rows; its region is authored, and the build prints its figures.
- **Author docs:** `docs/level-seams.md` describes `level_seam_prefetch` and the window lines as reserved, as it does `mode` `seamless`.

## AC-to-proof

"GPU" tests run here with `POSTRETRO_REQUIRE_GPU=1`. Rows count within *Seam window and fit guard*. *Partly open* names what a later checkpoint proves; Task 16 found the rest proved.

| AC | Row (short) | Proof | Status | Result |
|---|---|---|---|---|
| 1 | Stress pair fits window-sized; one step at a time; measured peak within projection; routine tests on a small pair (P9, P32, P48, P54) | policy and GPU tests on the small pair against a test-set target, with a per-step peak read; the stress pair on demand, `#[ignore]` | partly open: "swaps", and P48's and P54's waits, 4 | **Pass** for what is built: `a_crossing_shrinks_a_family_at_a_time_and_both_levels_stay_within_the_target`, `a_load_that_reaches_its_pools_during_the_first_shrink_waits_for_both_and_is_held`; on the stress pair, on demand, `two_levels_too_big_to_hold_whole_cross_within_the_engines_own_target`. **Open:** "swaps", and P48's and P54's waits, 4 |
| 2 | Regrow on leaving the region; leaving the window fires no warning; failed supersede regrows (P31, P36, P41, P46, P49, P101) | one policy test per pin, driven through the real drains; log capture | proved; P36's activation, 4 | **Pass:** `the_running_level_regrows_beside_the_held_one_where_it_fits_and_shrinks_back`, `an_eye_gone_from_the_window_counts_its_misses_and_warns_of_nothing_until_the_regrow`, `a_shrink_begun_as_the_eye_leaves_the_region_finishes_goes_back_and_starts_no_other`, `a_superseding_level_with_no_window_leaves_the_running_one_regrowing_where_the_eye_is`. **Open:** P36's activation, 4 |
| 3 | A mirror past window size draws misses, grows nothing (P38) | App test on the planar fixture with A shrunk | proved | **Pass:** `a_mirror_past_the_windows_size_never_stops_the_shrink_and_what_is_missing_is_counted`, `a_mirrors_clusters_past_the_windows_size_are_refused_counted_and_stop_no_shrink` |
| 4 | B regrows after the swap or a D8 commit (P26) | beside verb's commit of a window-sized B, then the eye leaves its region | partly open: the swap and D8, 4 | **Pass** through the beside verb: `the_level_entered_regrows_both_families_once_the_level_left_has_let_go`, `a_level_entered_keeps_its_windows_size_while_the_eye_stays_in_its_region`. **Open:** the swap and D8, 4 |
| 5 | Resizes charge no installs, keep per-drain counts, never overlap (P6–P9, P23, P76) | counts read per drain; ledger read per step; compose during a copy read back on the GPU | partly open: P76's swap and D8, 4 | **Pass:** `every_kind_of_change_waits_a_byte_short_and_peaks_within_its_projection`, `nothing_starts_beside_a_change_in_flight_or_bytes_on_their_way_out`, `every_probe_sampled_shows_its_own_tile_through_a_shrink_and_a_regrow`, `a_superseding_level_makes_its_pools_only_once_the_first_ones_are_gone`. **Open:** P76's swap and D8, 4 |
| 6 | The level holds while a lightmap or mask pool changes size, and holds nothing while one waits (P103–P108) | model property tests; GPU read-back of every resident block after the swap; walk harness figures reported | proved; restated on the owner's ruling of 2026-12-25 | **Pass:** `a_planned_resize_holds_from_its_first_drain_and_waiting_holds_nothing`, `a_growth_made_to_wait_holds_nothing_and_once_begun_holds_to_its_swap`, `a_shrink_and_its_regrow_carry_every_resident_texel_whole`. Longest hold measured: 30 drains, 506 ms |
| 7 | A family that does not stream never resizes (P27) | guard and policy tests on such a map | proved | **Pass:** `a_level_that_streams_only_sh_moves_that_family_alone`, `a_level_with_no_pool_to_resize_holds_no_other_back` |
| 8 | Release by window, by eye cell, clipped eye holds (P16, P42, P98) | policy tests with scripted eye cells | partly open: an open wait, P16, 4; region entry starting a prefetch, 3 | **Pass:** `the_held_level_goes_once_no_players_eye_is_in_the_window`, `an_eye_clipped_into_a_wall_past_the_window_keeps_the_held_level`, `a_second_seam_reached_from_the_firsts_hop_ring_starts_no_regrow_to_the_whole_map`. **Open:** P16's wait, 4; region entry that starts a prefetch, 3 |
| 9 | A refusal never fails the seam; a need releases B with one warning (P17, P29, P30, P52, P56, P57, P67, P74, P75) | guard tests per pin, log capture | partly open: re-dispatch, 3; P17's and P57's waits, P29, P56 and the swap, 4 | **Pass:** `a_need_in_the_window_releases_the_held_level_once_and_later_shrinks_keep_its_size`, `an_sh_need_in_the_window_releases_the_held_level_once_and_later_shrinks_keep_its_size`, `a_need_that_does_not_fit_with_a_swap_queued_releases_nothing`. **Open:** dispatching B again, 3; P17's and P57's waits, P29, P56 and the swap, 4 |
| 10 | A client keeps B while the host needs growth (P14, P51) | policy test with two eyes; warning on and off by the eye's cell | partly open: the client's activation, 4 | **Pass:** `a_joined_player_in_the_window_keeps_the_held_level_and_the_running_one_whole`, `a_need_past_the_window_grows_beside_a_held_level_that_is_kept_without_a_warning`, `a_need_past_the_window_that_does_not_fit_releases_a_level_kept_for_another_reason`. **Open:** the client's activation, 4 |
| 11 | Allocation waits for retiring pools (P18, P22) | release, then a new beside load, reading the ledger at its allocation | partly open: the return seam and the blind hold, 4 | **Pass:** `a_loads_pools_wait_until_the_load_it_replaces_has_left`. **Open:** the return seam and the blind hold, 4 |
| 12 | A remote-only prefetch leaves A whole (P37, P45) | policy test, then the local eye enters | partly open: a real remote dispatch, 3 | **Pass:** `a_level_held_for_someone_else_waits_until_the_local_eye_enters_the_region`, `a_joined_players_dispatch_keeps_the_next_levels_pools_waiting_for_the_local_eye`. **Open:** a real remote dispatch, 3 |
| 13 | Build Summary bytes, share and warning; bytes never below the runtime's (P53) | compiler tests on both sides of the threshold; one test compares printed bytes with what the runtime allocates in each role | proved | **Pass:** `the_build_summary_prices_a_seamless_window_as_the_runtime_sizes_it_and_no_classic_one`, `a_window_costs_the_ledger_what_it_is_priced_at_in_either_role`, `a_held_level_settling_past_its_window_grows_in_its_own_turn_and_warns_of_nothing` |
| 14 | Generated and authored regions; build errors and warnings | compiler tests, one per clause | proved | **Pass:** `an_authored_region_for_the_seam_compiles_and_one_for_no_seam_fails_the_build`, `two_regions_naming_one_seam_fail_the_build_and_two_seams_may_have_one_each`, `a_region_naming_a_classic_seam_warns_once_and_is_ignored` |
| 15 | No record crosses classic with one warning; loader refusals; one seam-cell list | loader tests per refusal; a crossing test with and without the section | partly open: the blind check and spawn order reading the list, 3 and 4 | **Pass:** `a_seamless_seam_on_a_level_with_no_windows_crosses_classic_and_names_a_rebuild_once`, `a_seams_own_cells_are_one_list_for_classic_and_seamless_seams_alike`, and one loader test a refusal. **Open:** the blind check, 3, and the spawn order, 4, reading the list |
| 16 | One side `seamless` crosses classic, no pool, no shrink (P97) | beside load whose matching seam has no record; no pool rows appear | partly open: the activation's own warning, 3 | **Pass:** `a_level_without_a_window_at_the_seam_is_dropped_with_one_warning_and_makes_no_pool`, `a_seam_the_running_level_has_no_window_at_starts_no_load_beside_it`. **Open:** the activation's own warning, 3 |
| Load 1, rest | A's residency matches a run with no prefetch, a mirror past its window aside (P38) | as row 3 | proved | **Pass,** by row 3's tests |
| Load 2, rest | B's resize keeps moving when A waits on it (P75) | test clock with A's budget spent | proved | **Pass:** `a_needed_growth_waits_for_the_change_in_flight_and_goes_ahead_of_the_rest` and the `awaited` tests of the renderer's fit guard. The frame's own call is pinned in source text |

## Tasks

In order on the feature branch, one commit or more each, this file updated in the same commit. The Path names one thing to build first, the lightmap shrink in the wgpu-free model, so it comes straight after the splits. Every builder gets the brief, `research.md`, the routed docs, its rows and pins in full, and R1–R4 word for word, and does one self-review and fix round. The executor integrates, runs Cargo and commits.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Baselines from this branch's starting engine on freshly baked maps: 73 pictures, and the walk harness on `stress-pool-compaction`. Needs the Mac free | measurement agent | — | done at a282689ed: 20 maps baked fresh; 73 pictures, two runs byte-identical; the walk reads 90 late block-frames outside the stream wait and 293 holds, longest 14 drains, the same at five price scales. This walk does not model sliced growth yet (Task 5) |
| 2 | Splits with no behaviour change, each its own commit: `level_build.rs` (1,366), `sh_streaming/growth.rs` (795), `memory/src/ledger.rs` (867), `pack.rs` (854) | builder | 1 | done: four commits, moves only, checked by comparing every line. The largest file left is 476 lines. Memory 48, renderer 2,051 and pack 162 tests pass |
| 3 | Lightmap model: unheld growth with both pools written, the sized-and-waiting state, the size-change guard against repacks (P67, P74, P103, P104, P106, P108) | builder | 2 | done: `sized_growth.rs`, `second_writes.rs`, `swap_wait.rs`; one test per pin and 512 random cases under each hold. The renderer still passes today's hold (`GrowthHold::ThroughSwap`) until Task 6. A growth needs no slice skip for P104, since its slices read the live pool in order at equal addresses; the shrink will. Found and fixed apart: a compaction that seated one plane of a two-plane mask block crashed |
| 4 | Lightmap model: the shrink. Second allocator and slots, packing into a smaller pool, the demand gate, aborts (P105, P107) | builder | 3 | done: `resize.rs` (the ask), `shrink_layout.rs`, `shrink.rs`, `shrink_copy.rs`, `next_generation.rs`; 30 new tests, and random sequences of shrink, regrow, growth and repack that check who owns every texel in both pools. Landing a layout evicts every left-out band block in one drain, unbounded: Task 5 measures it |
| 5 | Walk harness learns sliced growth, a region switch, and a shrink-and-regrow walk. **Report late block-frames before any GPU work on the shrink** | builder | 4 | done: letting installs go on was not clearly better by the rule set before the runs, so the owner ruled that a resize holds (2026-12-25) |
| 6 | Lightmap model: a growth sized apart, waiting unheld, then held to its swap (P67, P74, P106); a shrink's evictions bounded a drain. Renderer: the guarded growth's wait count. A level alone behaves as before | builder | 3, 5 | done: `GrowthHold::OnceBegun`, `permit_growth`, `SHRINK_EVICTIONS_PER_DRAIN` (128); on `Renderer`, `hold_lightmap_growth` and `permit_lightmap_growth`. The longest, count and past-ceiling count of unheld growth waits are in the window event; a planned resize's hold past the ceiling is counted apart and not warned of. Tests: `held_resize_tests`, `sized_growth_proptests`, `stream/tests/growth_wait.rs`, `hold_tests`. A level alone plans the same 120,000 random drains as before, and the release walk repeats the baseline: 90 late, 293 holds. render-cpu 1324, level-loader 465, renderer 2079 passed and the one known failure; engine 3852 on default features (its one failure, a telemetry sample, fixed and its tests rerun), 4217 with dev-tools, capture and observability; both `telemetry_run` tests timed out at 30 s, as they do with the display asleep, and are owed a rerun. 34 of 34 deliberate breaks caught. Nothing in play calls the new hold until Task 14, which must permit growth before going back to `ThroughSwap` |
| 7 | Lightmap renderer, all under the hold: shrink job, second block table and its swap, full-bound size kept for the regrow; GPU read-back | builder | 4, 6 | done: `lightmap_streaming/resize.rs` holds the asks, permits, step figures and ends; textures and block table swap as one generation, and groups 4 and 6 rebind together. Also fixed: putting pools back to their first generation (`restore_first_generation`) left asked, open or retiring resizes standing, in SH as well, and `reload_while_a_generation_retires_…` raced the GPU. Tests: `resize_texels`, `resize_rebind`, `resize_ends`, `resize_restore`, `resize_random` (6 seeds of 60 drains) and `pool_resize_restore_tests`. 19 of 19 deliberate breaks caught, two after a test was added. On Rust 1.101: level-format 1009, level-loader 466, render-cpu 1325, renderer 2230 passed with the one shared-cost failure fixed apart; engine 3896, and 4330 with dev-tools, capture and observability; both `telemetry_run` tests pass when rerun alone. For Task 14: `DoesNotFit` and `Abandoned` leave the ask standing, one growth permit starts both pools' sized growths, and a level that plans inside its drain never starts a shrink |
| 8 | SH sizing and whole-load pricing move into `level-format`; the renderer and the Build Summary call them. Pool sizes unchanged, pinned by test | builder | 2 | done: old and new sizing agree on the 9 pinned bounds and 11,000 random ones |
| 9 | SH shrink and planned regrow: capped placement, clearing the tail, the copy down, the node-word rule and its live-move test, warnings where a growth is granted (P6–P9, P23) | builder | 8 | done: `ask_sh_pool_resize`, `permit_sh_pool_resize` and `permit_sh_pool_growth` on `Renderer`, with the pool's step, its held bytes and how the resize ended. SH installs go on while a pool resizes. `sh_streaming` 452 tests pass; 38 of 38 deliberate breaks caught. Merged tree on Rust 1.101: the workspace suite had three failures, the shared-cost figure corrected in Task 11's row and both `telemetry_run` timeouts. `reload_while_a_generation_retires_…` failed once before the merge and in none of 10 runs alone; Task 7 makes it deterministic. One drain moves a whole node: in release, about 0.06 ms for scale 1, 0.15 ms for scale 2 and 0.9 ms for scale 3, against a 0.6 ms drain budget. Left as is: normal bakes stop at scale 1 (`sh_density/base_levels.rs`), and none of the 20 baseline maps holds a larger node. Raising that cap to 3 would need the move spread over drains |
| 10 | Id 63: codec, registry, loader and its refusals. Compiler: brushes to cells, regions, windows and their bounds, `level_seam_prefetch` with its errors, FGD, editor gates | builder | 8 | done: two maps with no seamless seam compile byte for byte as before; level compiler 4,201 tests pass |
| 11 | Build Summary window lines, share and warning; author docs | builder | 10 | done: the two maps share 605 MiB, which leaves each side 721.5 MiB; `main`'s UI text shadow atlas took 8 MiB of what was 597 and 725.5. Row 13's shrink-role comparison lands with Tasks 7 and 9 |
| 12 | Ledger answers, retiring lightmap rows, per-step peak read. B's geometry job parked until released; cancelling a parked build frees everything | builder | 2 | done: memory 51 and renderer 2,076 tests pass, and the engine's suite three ways; 22 of 23 deliberate breaks caught, the last a redundant guard. Also fixed: a lightmap that stopped streaming mid-growth kept the half-made generation until the level ended |
| 13 | Fit guard and arbiter in the renderer, need growth first, P75's entry, shared zeroing bound; the need that releases B with one warning | builder | 7, 9, 12 | done: `render-cpu`'s `fit_guard` decides from bytes and causes alone; the renderer's `fit_guard` weighs, permits and releases. Nothing in production calls it until 14a. Tests: render-cpu 1335, renderer 2262, level-loader 466, memory 52, engine 3897, and 4331 with `dev-tools,capture,observability`; clippy clean. 58 deliberate breaks: 56 caught, one led to dead code removed, one cannot arise. Review found one fault, fixed: B's whole queue rose with the step A waits on (see *Delegated answers*, P75 under R4). Two unreliable tests also fixed: Task 7's staging count outran the GPU, and a guarded-load test deleted its own level file. Behaviour to know: B's first pools also wait until its build is wholly queued; a change let start that has not begun loses its turn after 8 weighings, or at once if A needs a growth; a shrink of B's that waits on optional clusters steps aside. Not covered: B's price holds a provisional 4 MiB for small buffers, leaves out growth of the shared shadow cache and counts models shared with A twice; a streamed B at window size is priced by the same code but not measured; the frame cost of weighing is not measured (17); nothing has run in the engine or on real maps |
| 14a | Resize policy: eye membership, A's moves, B's allocation at window size and growth, release with one warning, a need raising the window size; the guard called in each frame's order | builder | 10, 13 | done: `postretro/src/seam_pools/` holds a pure policy (`policy.rs`), turns that take one family at a time (`turns.rs`), and the frame's step, which also calls the guard. `SetBuild::ThroughSeam` reads the level's window as it is assembled, sizes its first pools from it and prices the load; only the test-only beside verb uses it. `at_window_size` is 14b's hook; `set_crossing` takes checkpoint 4's wait and swap. Fixed on the way: an SH resize the pools already met never ended while the guard refused resizes. Tests: level-compiler 475, level-format 1013, level-loader 466, render-cpu 1336, renderer 2265, memory 52, engine 3952, and 4386 with `dev-tools,capture,observability`; clippy clean. `telemetry_run` timed out in the full run and in 2 of 23 repeats; launched in turn, 120 times each, this engine and the one from before checkpoint 2 both hung in the same minute and at no other time, so the Mac stalls windowed starts and the change does not. About 70 deliberate breaks; those that survived led to dead code removed or a new test, but for one still uncaught: SH asked before a replaced lightmap pool has left, which matters only with nothing guarded. Not covered: no app test resizes real SH pools or streams both families, which 15's pair is to cover, that break included; P31, P36 and P41 assert no warning but not the counted misses (16); P53, P57 and D8 commits have no test here; nothing has run in the engine or on real maps |
| 14b | The mirror's optional class: cells only a planar mirror shows, while the level is at window size (P38) | builder | 14a | done: optional from the first shrink's ask, not its landing, until every family is whole again or an unbegun ask is taken back; an entered level starts in it. `DrainClass::Mirror` ranks behind mandatory work and ahead of what serves no pixel. The lightmap pool knows it as a band pair with lead 0, which no baked band has; SH gets `TargetClass::Mirror`, with one try a horizon at making room. P38 excuses only misses past window size, so a mirror's cell may take the place of band, seam-warm and hysteresis residents, never of a mandatory or drawn one, nor another mirror cell's. Its misses are `mirror_misses`, apart from the rest, in the log line, window events, debug tab and reducer. Tests: render-cpu 1346, renderer 2265, level-loader 466, telemetry 35, engine 3987, and 4440 with `dev-tools,capture,observability` (the engine's two counts now include its integration tests); clippy clean. 24 deliberate breaks, all caught, two of them only after a new test. An unreliable check of 14a's fixed: a change's peak passed its bound by up to two 16 KiB buffers under load. Each offscreen capture makes two, and the ledger still counts the last frame's until the GPU is done; forcing that timing gave the same excess, so the bound now allows two frames' captures. Not covered: no test reaches the one line of `render_prep.rs` that passes the switch in the windowed frame; SH is proved at the controller alone, because the App fixture's SH has one cluster (15's pair to cover) |
| 15 | Small seamless fixture pair for routine tests, and the stress pair from the map generator. Pilot the generator small first | builder | 11, 14b | done. **Small pair:** two levels the tests write themselves, streaming SH and lightmap both, because a small compiled map cannot shrink its lightmap pool (96 MiB floor); bounds are checked against the runtime's residency plan and prices against the ledger. 16 App tests walk the crossing and P9, P26, P32, P38, P42, P48 (allocation) and P54 (size); one reads the sampled SH tiles back off the GPU through a shrink and a regrow. They close the SH and unguarded-ask gaps of 14a and 14b. **Guard fault found and fixed:** staging the device had yet to make counted only against a level's first pools; every change is now weighed with it. 22 deliberate breaks, all caught, three only after a stronger test. Each test 20 of 20 alone, and 8 of 8 suite runs with every core busy. Tests: render-cpu 1348, renderer 2264, engine 4188, and 4628 with `dev-tools,capture,observability`; clippy clean. **Stress pair:** `stress-seam-a` and `-b`, priced only (Working notes). Not covered: the mask pool's shrink through the App, the swap, P48's and P54's waits (4); nothing has crossed the stress pair in the engine (16) |
| 16 | Row sweep: every row and pin above has its own named test, each shown to fail with its production code broken | builder that wrote none of 13, 14a or 14b | 15 | done: 89 clauses and pins read: 76 proved, 13 open for checkpoints 3 and 4 (named in *AC-to-proof*). 17 were weak or missing before this task. **Guard fault found and fixed:** the stress pair, crossed for the first time, made B's pools before A's mask and SH shrinks, failing 3 runs of 3. The guard noted a finished change as passed over, and a level's lightmap and mask pools share one key, so A's second shrink went to the back. Only a change that did not begin, or was set aside, is noted now. With all 605 MiB of shared cost the old order would have refused A's mask shrink. The crossing has passed 23 of 23 since. 28 deliberate breaks, 27 caught; the survivor raises the lightmap's slices with an awaited SH step, which changes nothing while one resize runs at a time. New tests 20 of 20 alone, and 8 of 8 suite runs with every core busy. Tests: render-cpu 1348, renderer 2266, engine 4202, and 4661 with `dev-tools,capture,observability`; clippy clean. Not covered: the windowed and held frames' calls to the policy, the guard and the awaited step are pinned in source text, since no test runs a windowed frame; the App's ask for a mask shrink is proved by the stress crossing alone, which is `#[ignore]` |
| 17 | Pictures against `main`. Then, on a quiet Mac: each resize step's frames, the longest lightmap hold, the two-level peak on the stress pair, a held level's cost at window size | measurement agent | 16 | done: see *Measured*. Six of six maps bake the same as on `main` and 73 of 73 pictures match. Every figure is inside its limit but one frame of the seam policy, 0.102 ms against 0.1. No production code changed |
| 18 | `/preflight`, then the review panel and fix loop | executor | 17 | done. **Panel:** 12 read-only reviewers found one serious fault, about ten medium ones and small ones, and no breach of R1–R4. The serious one: a growth's copy could name an SH slot past a shrink's cap, which would have ended the game. Also fixed: the guard left out models only a script names; textures and models went up before the load was priced; an ask that came up short, or was refused, blocked the other family; a suspended level's turn attached to the resumed one. `GrowthHold::WhilePlanning` is removed (*Risks*). Declined, each trivial: an early way out of a step that costs 1.8 µs, counters only tests read, and small allocations while a guard is open. **The fixes, reviewed again** by three: five smaller findings, one a regrow asked for without end, all fixed. **Gate,** on the tree with `main` at 1054ea303 merged: format, clippy, release builds, crate graph and the Python suites pass. The workspace passed 25,310 tests and failed one, the engine with `dev-tools,capture,observability` 4,806 and one. Both were checks that scan the source for a name; two renames fixed them. Rerun after that: entities 435, renderer 2,335, engine 4,268, and 4,807 with those features, none failing |
| 19 | `context/lib` text for what is now built, this file's results, push and pull request, on "land the plane" | executor | 18 | done: PR #808, on the owner's word |

**The gate at Task 5.** The shrink is the one mechanism nothing has proved. Task 5 walks the same route three ways: no resize, a shrink and regrow with installs held as growth holds today, and the same unheld. If unheld is not clearly better than held, the work stops there and the owner sees the figures before the GPU half is built. Tasks 8, 10, 11 and 12 do not depend on it.

**The gate's result (2026-12-25).** Late block-frames are outside the stream wait, on the far-point route. Held keeps today's hold to the swap; unheld was Task 3 and 4's model, removed at Task 18. Hypotheses, logs and scripts: `target/baseline-cp2/walk-gate/`.

| Walk | Pool sizing | No resize | Held | Unheld |
|---|---|---|---|---|
| Small map, 16 m lead, 6 regions | as shipped, less the 96 MiB floor | 0 | 0, 0, 0, 0, 1, 66 | the same six |
| Small map, 16 m lead, 12 regions | tighter: no margin | 0 each | 680 summed | 675 summed: 5 better, 2 ties, 5 worse |
| Small map, no lead, 6 regions chosen first | tighter: no margin | 21 | median 516 | median 508.5: 4 better, 2 worse |
| Small map, no lead, all 12 regions | tighter: no margin | 21 each | 8,991 summed | 6,273 summed: 9 better, 3 worse |
| Hallway, 16 m lead, 1 region | as shipped, less the floor | 11 | 10 | 10 |
| Hallway, longest pause, drains | as above | 5 | 28; 42 when creating a pool takes 10 frames | 5; 5 |
| A game project's map, 16 m lead, 6 regions, at 8 and at 15 m/s | as shipped, less the floor | 0 | 0 in all | 0 in all |
| The same, no lead | as shipped, less the floor | 0 | 0 in five, 2 to 3 in one | the same six |
| The same, longest pause at 16 m, drains | as above | 0 | 15 to 16; 29 when creating a pool takes 10 frames | 3 to 6; 3 |

- With the floor, no window on the small map would shrink. The walks move at 8 m/s, below the 11 to 15 m/s of sustained play.
- Held's pause grows with the pool and with creation time; unheld's does not.
- The game project's map (run at the owner's request) also misses the rule: every pair ties at both speeds. Its worst cell needs 3 of the whole map's 7 lightmap layers, so a window still holds what the camera needs. The 96 MiB floor alone would stop every shrink there.
- The walk runs two drains a frame where the engine runs one, so a pause lasts about twice as many frames in play. That favours held.
- Landing a shrink's layout takes about 0.6 µs a left-out block, 279 µs at worst (485 blocks). It needs a per-drain bound whichever way the gate goes.

## Risks
- **Deadlock to design out:** B's allocation waits for room that A's shrink makes on the upload thread. Nothing of B's may wait inside a job on that thread.
- **A long hold on a huge level.** The longest measured is 42 drains, about 0.7 s at 60 fps, or 10 m of the 16 m lead at 15 m/s; a slower graphics card takes longer. Task 17 measured 30 drains, 506 ms, on the stress pair and 17 drains, 283 ms, on the hallway. The remedy is a resize that installs go on beside. Its model half was built, walked and removed at Task 18, since nothing in the engine called it and every place, free and undo paid for it; `5b8306d3b` is the last commit that holds it (`GrowthHold::WhilePlanning`). Its renderer half was never built.
- **The stress pair may not shrink.** Pool sizes already come from a level's single worst cell, so a window is smaller only when that cell is far from the seam. Each map needs its dense area well away from the door. Two full hallway-sized levels come to about 3,410 MiB, shadows counted once.
- **Slot moves and compose.** A moved SH slot recomposes before it is sampled; P23 and the node-word test cover it.

## For later checkpoints
Task 18's review found these. No production path reaches them yet.
- **Checkpoint 3.** The guard asks for a release once per dispatch of B. The rule that dispatches B again must keep P52's one release and one warning.
- **Checkpoint 4.** A queued swap must end with the load it was queued for, and an open door wait must outlive a release of that load (P17, P57). Both live in `seam_pools`' `Crossing`.

## Overlap with open work
Read on 2026-12-24; recheck before Tasks 2, 10 and 18, merging `origin/main` each time.

| Work | Touches |
|---|---|
| PR #783, scripted run capture | `session/level_streaming/`, `sh_streaming/drain.rs`, `frame_loop/mod.rs`. The biggest overlap |
| PR #782, blocking volumes; PR #785, map groups | Section registry (ids 66, 67), `pack.rs`, `section_plan.rs`, the loader. #785 keeps seam names unique in the whole map, so `level_seam_prefetch`'s `seam` key looks map-wide |
| PRs #781 and #786 | `postretro.fgd` |
| `living-sky` | Landed on `main` first and merged here. Its section 65 and sky images are priced (*Working notes*). Its own warning for a sky face on a seam's cells reads from the compiler's list of a seam's own cells (Task 10), not from id 63 |
| `portal-area-cut-retirement` | More portals, so distances, regions and windows can change: bake the stress pair after it lands |
| `see-through-surfaces` (#792) | The foundation (Scope), merged here. It took section id 64 and left 63 reserved, and added id 64's row to `pack.rs`, `section_plan.rs` and the loader. No claim this plan rests on changed |

## Measured
Task 17, 2026-12-26, on the Mac 5300M: this branch against `main` at a67e16b75, both freshly baked. Scripts, logs and commands: `target/task17/`. "Rig" is the ignored offscreen test with the dev mod loaded, at 1280 × 720 unless named.

| What | Figure |
|---|---|
| Maps with no seamless seam | 6 of 6 files identical: small, campaign-test, water, sky, movers, a classic seam |
| Pictures | 73 of 73 identical, over 19 maps |
| Longest lightmap hold | 30 drains, 506 ms (stress pair, B's masks regrowing); hallway 17 drains, 283 ms |
| A's shrinks, then B's pools | lightmap 183 ms, masks 250 ms, SH 1.75 s; 2.69 s in all. B then settles in 0.12 to 0.15 s |
| Seam policy and guard a frame, median | alone 1.8 µs; held 9.8; resizing 4.6; settling 15.7. Worst 0.102 ms, one frame while settling |
| A held, settled level, CPU a frame | +0.13 ms on 1.24 |
| P75: A's data behind a step of B's | no delay seen: SH lands in 56 ms or 46 against 69 with no step, its last block in 704 ms or 719 against 717. Computed bounds: four lightmap batches 26 to 32 ms, 32 MiB of SH 49 to 86 ms |
| Classic play, windowed, `main` then branch | median frame 10.31 to 10.45 ms, 10.31 to 10.61 (campaign-test); 12.83 and 13.63, 12.87 and 13.39 (mini-glossy). First frame, settle and worst frame overlap too. No late block or cluster |
| 99th-percentile frame, campaign-test | 22.2 to 22.8 ms on `main`, 21.7 to 25.8 here. Two of the branch's four flights are above all of `main`'s and one is below; CPU work in the slow frames is ordinary. Read as noise, though four flights cannot rule out a small cost |

- **605 MiB leaves out models.** On a real window the device holds 604, 604 and 568 MiB without them. With the dev mod they add 195 to 238 on every map, the stress pair included, which places none. The guard counts them, those only a script names too since Task 18's review; the Build Summary's 721.5 MiB a side does not.
- **What that leaves the stress pair.** In the rig at 1920 × 1080 A's first shrink was projected at 1,984.2 and peaked at 1,976.7, and every change started. Computed, not run: a window with a 1080p scene comes to about 2,024, or 2,077 with shadows and staging full, past the 2,048 target. The guard would then hold A's shrink back, so B would get no pools.
- **An eye that jumps from the seam to the hall copies SH twice:** a growth it needs, 1.2 s, then the regrow for the last 7%, 10.3 s of paced copying. On foot the regrow starts as the eye leaves the region, with little to copy. Nothing is held or late meanwhile. Left as is.
- **Windows, before landing** (GTX 1660 Super, 5a57c0508): the release build and the renderer suite pass, and the stress crossing passes at a peak of 1,691.4 MiB, 1,791.4 with shared costs. A classic walk through the stress pair in a window settles in 66 and 41 ms with no miss at the reveal. The workspace suite had four failures: two map-check path tests, a recorded mover run that also fails on `main`, and one settle cancel test that failed once and then passed three times alone.
- **Pictures, before landing:** 42 of 42 match `main`'s, over 11 maps.
- **Not measured:** a seamless crossing in a window, P75 with an oversized cluster, and frame costs with vsync on.

## Working notes
- **Numbers.** Hallway route peak 1,949 MiB: SH 636, shadows 488, lightmap 471, materials 128, staging 116. campaign-test about 1.1 to 1.2 GiB. Streaming has 4 ms of CPU a frame for both levels. Per-drain counts: 256 blocks for a repack, 2 layers for a growth, 256 slots for an SH slice, 8 MiB of SH zeroing a job.
- **Baselines:** `target/baseline-cp2/` holds the starting engine, compiler, walk tests, frozen content tree, `bake.sh` and `walk/`. A bake with no cache takes hours for the hallway at its default 1 m probes, so keep `.build-caches`.
- **Pictures:** `target/baseline-cp2/captures/run.sh <engine> <tree> <out>`, then `compare.sh <A> <B>`; the "before" is `captures/run1`. The engine needs `--features capture`. Never trust a PRL already on disk.
- **The baseline no longer fits the merged tree.** `main` raised the KinematicGeometry and TriggerVolumes versions, so at least seven of the 20 baseline maps no longer load, and its own changes since may alter pictures. Task 17 compares against `main` at `a67e16b75`, both sides freshly baked.
- **`main` merged after Task 14b** (`dad04ed3d`, nine pull requests, #781 and #786 among them). A software graphics adapter may now be granted less than the engine's 2 GiB storage binding; hardware figures still come from `ShPoolLimits::ENGINE`. The new first-person arm models reach the load price through the model sweep. The whole workspace, the engine's feature build and clippy pass, but for one test of `main`'s: `an_install_a_demotion_and_a_rejoin_end_the_owners_action` failed in both full runs and passes alone. Its replaced client ran on the real clock, where a slow run shifts the seeded packet loss. It now keeps the fixture's clock: with 30 copies running at once, 120 of 120 runs pass, against 76 of 120 and then 0 of 120 before.
- **`main` merged after Task 16** (`a67e16b75`: see-through movers, `living-sky`'s first stride). The whole workspace passes: 25,274 tests, clippy clean. Its KinematicGeometry version makes every older bake stale, the stress pair's included.
- **Sky images are priced.** `living-sky` landed first, so its bytes are added here (Decisions, *Window feedback*). `level-format`'s `sky/atlas.rs` sizes the images' textures for the renderer and the price alike, as `LoadTerm::SkyImages`; the build's share, a built file and a loaded level all read it. Five deliberate breaks, all caught, one against what the GPU allocates. A sky's skip maps and records stay in the provisional 4 MiB for small buffers. `living-sky`'s own row, a warning for a sky face on a seamless seam's cells, stays with that brief: the seam-cell list it waited for is now built.
- **The stress pair** (`stress-seam-a`, `stress-seam-b`; layout and sizes in `content/dev/maps/stress-seam.README.md`). Against 2,048 MiB: both whole 2,521.6, both at window size 1,442.7. A map's share falls from about 960 MiB to 419, and each bakes in under two minutes. A whole beside B at window size is 1,985.6, so it fits; B still waits, because A's first shrink holds old and new lightmap and mask pools (1,949.3 beside B's load) and leaves no room for B's 238 MiB of pools. A denser hall that broke the first sum would leave that shrink about 36 MiB, too little to survive a compiler change. Its lightmap and mask windows are the engine's smallest pools. These are priced sizes. **Crossed offscreen (Task 16),** over five runs: the highest peak is A's lightmap shrink, 1,688.7 to 1,705.7 MiB, or 1,788.4 to 1,805.4 with all 605 MiB of shared cost. No peak passed its projection; the closest was 6.6 under. Pools go in the order A's lightmap, masks, SH, then B's first. *Measured* has what a mod's models add.
- **Engine tests run three ways:** default, `--features dev-tools`, `--features capture,observability`; always `--no-fail-fast`.
- **Known failures that are not this work's:** `ui_md_states_the_change_gated_text_contract`, on `main` too since the UI text briefs added planned text to `ui.md` §5; `forced_missing_lightmap_block_…` and `kinematic_receiver_behind_the_static_door_darkens_with_tiles` (ignored capture tests); two in `test_gen_stress_map.py`; two `model_glow` lints under clippy `--all-targets`; `playback_ring_times_marked_drain_and_frame_encoders_on_the_gpu`; `telemetry_run` when the display sleeps, and now and then with it awake.
- **Not tested in checkpoint 1:** two-machine co-op, and Windows.
- **Contract text to update at landing:** `rendering_pipeline.md` §4 (Seam windows, growth and hold) and §12 (Gating); `build_pipeline.md` (`level_seam`, `level_seam_prefetch`, id 63, seam compile checks); `boot_sequence.md` §9; `entity_model.md` §7e.
- **Where things are,** read at 1a7097f87:
  - *SH* (`crates/renderer/src/render/sh_streaming/`): `Phase` and the unheld `Creating { requested: false }` wait in `growth.rs`, where the arbiter's permit goes; the copy in `gpu/growth/spread.rs`, `slice_job.rs`, `swap.rs`; sizing in `pool_size.rs` and `gpu/atlas_shape.rs`. A shrink breaks `growth_plan`, `grown_for_slots` and `clamped_sparse_capacity`, which only go up, and `holds_whole_map`, which must read false while one is open. Words move through `record_word_changes` and `promote_records`. wgpu refuses same-buffer copies, so sparse moves need a scratch buffer.
  - *Lightmap model* (`crates/render-cpu/src/lightmap_pool/policy/`): the hold is `level_held` in `spread.rs`; growth starts in `begin_growth` (`growth_spread.rs`) and `land_chain`. Planning lends the pools to the worker, and a write then panics, so planning must hold. `pack_target` in `compaction.rs` takes the live layer count today and needs a target. A growth's planned layers count at once, so placement must stay within the live ones until the swap.
  - *Lightmap renderer* (`crates/renderer/src/lighting/lightmap/stream/`): `growth.rs`, `landing.rs` (`swap_generation`), `planning.rs`. The block table binds at group 6 in two places and is never rebound today. `LightmapGrowth::units` underflows for a shrink, which must zero every new layer.
  - *B's build:* `submit_geometry` (`level_load/coordinator.rs`) to `BuildShared` in `level_build.rs`, where the parking goes. `cancel_beside_level_load` releases B and logs nothing.
  - *Two loads:* `run_beside_streaming_step` (`session/level_streaming/beside.rs`); shared spend in `render-cpu/src/streaming_ledger.rs`; the policy's inputs reach `run_streaming_step` (`frame_loop/streaming_step.rs`).
  - *Eyes:* `locate_cell` always returns a cell, solid and exterior included, and nothing keeps the last good one. `pawn_eye_position` gives any pawn's eye on the host.
  - *Compiler:* `touched_cells` and `brush_hull` in `cell_residency_bake/teleport_routes.rs`; the two bounds in `pack/sh_mandatory_bound.rs` and `pack/lightmap_pool_bound.rs`, each taking its camera cells as input and both counting pinned clusters; `section_registry.rs` has a test that id 63 is unknown. The lightmap bound of a union is packed afresh, since packing is not monotone.
- **For Tasks 6 to 14, from the model:** `full_layers` is a pool's first size, which for a level loaded beside another is its window, so the policy passes the whole-map size to a regrow itself. A planned regrow must not set off the "pool grew" warning. Keep plan jobs in request order, and keep the old generation until every batch asked for before the swap has landed.
- **Whole-load prices:** campaign-test holds at least 272 MiB outside its window pools, 184 MiB of it animated lightmap data. A level's streaming staging pools (up to 64 MiB each) are in no price: Task 17 measures what they hold. In the small pair's tests the lightmap's reached 72 MiB for the running level and 60 for the one beside it, SH's 5 and 4; the most any grew during a change was 44. On the stress pair a level's reached 111 MiB, and A's grew by up to 20 during a weighed change, against at least 242 MiB spare. Task 17 gives the guard no allowance: each weighing reads what staging holds then, and no weighed change passed its projection in any run.
- **For checkpoints 3 and 4:** an uncapped swap costs 47 ms on the seam pair and 144 ms on the campaign pair, against 16.7, and the first compose is much of it. B's last frame before ready takes 28 to 30 ms of GPU, untraced. The horde and docked-platform pairs come with 4; the airlock and bent-hallway pairs open 3.
- **Disk:** 24 GB free at planning; below 15 GB, only caches and this worktree's old test objects go.

---

# Checkpoint 1 (landed: PR #784, merge 1a7097f87)

approved; read at: caf2a1aa1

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
| 3 | Renderer drains take a set id. SH's drain leaves the frame call. An unpublished set opens its own stream and growth lanes; the growth nets run on it. Test: its growth's bytes land on its own ledger rows | builder | 2 | done: `level_resource_set/drain_tests/` covers each resource on an unpublished set, publish, release with work out, growth on its own ledger rows, and a gone set reading apart from one that does not stream. 73 of 73 pictures match the baseline. Two capture tests that fail do so at the starting commit too: `forced_missing_lightmap_block_…` (fixture lacks id 51, already recorded) and `kinematic_receiver_behind_the_static_door_darkens_with_tiles` (0.141 of its brightness, over its ceiling; not recorded before) |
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
