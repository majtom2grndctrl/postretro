# E20--scripted-run-video — plan of record

mode: resumable
status: done (landed 2026-12-27; owner check 37, the macOS and Windows figures of row 39 and one GPU pass on owner hardware outstanding)
read at: eabf451a

## Corrections
Source re-read at eabf451a, 463 commits past the brief's read. No Decision premise is false, and no Acceptance row needs restating.

### Landed since the read
- "builds after `E20--scripted-run-capture` lands" → landed. The gate is open.
- "`driver.rs` hardcodes `select_slot: None`; its post-movement closure" → both moved to `observability/tick_loop.rs`. `driver.rs` keeps only the dump's facing.
- "every rigged character in `content/dev` resamples on every frame" → `models/scripted-run/actor.gltf`, unmounted, looks like the rig the far-resample row needs. Its lack of zones and masks is read from the glTF; the test asserts it.
- "Whether every teleport path does [collapse the previous pose] is unverified" → traced. The player teleporter, posture shifts, item drops and every spawn do. A respawn does too, but no headless run reaches one. No script writes a transform. So a plain registry blend fails V3, and also draws whatever tick N spawned.

### Commands
- "Every runspec in … scripted-run capture's fixtures moves to the new aim" → true, and larger than it reads. Those tests set events off with *fuses*: one-hit NPCs in sealed closets, shot through walls from an arbitrary `aim.origin`. A player cannot do that. The fixture maps move their fuses into the player's sight, through `tools/scripted_run_maps.py`. The tests keep what they prove.
- Play also turns the camera with a rotating mover that carries the player. Headless runs do not, and the facing row allows only a teleporter's turn. Left as it is, and documented.
- `select_slot` inherits play's refusals: a press is lost while the life state forbids switching, or during a reload in a mod that blocks it. Documented.

### Residency
- "a camera that has never stood in [a room] loads no reflection probe" → in settled residency each view starts with no held cell, so probes drop on every frame the camera spends in a wall or outside the hull. Play holds the last cell's. A video would show a pop that play has not, so continuous settled runs carry the held cell from view to view. The docs sentence then holds as the brief wrote it.
- From a solid or exterior cell every drawable cell in the frustum draws. The settled path loads them all (V8 holds). On a large level that can pass a device limit, which fails the run, by name.

### Between ticks: hazards the brief does not name
- **Preload frames leave history.** Settling a new view submits whole frames with the last draw lists. A moving camera can trigger that on an in-between frame.
- **The pose cache evicts.** An in-between view that culls a body drops its cached pose, so the tick frame resamples where factor 1 would not.
- **Collecting advances the stride.** Every collection bumps the resample counter and replaces the last-state map, though the collector's comment says it moves no clock. An in-between frame does neither.
- **Doors seal portals from the finished tick.** A door that docks on tick N would hide the room behind it while still drawn ajar, and one that starts to open would do the same. A portal seals between ticks only if it is sealed on both.
- **More is overwritten than the research lists:** the upper-body action layer, pose inputs (aim, heading, feet), the crouch origin offset, and weapon mounts.
- **A lingering ghost steps back.** Where a rocket ends, its ghost holds the pose of tick N−1, as in play. In a slow span the ghost has flown on by up to three quarters of a tick, so it jumps back on tick N's frame. Equal tick frames at every factor require it.
- **The mirror choice belongs to the copy.** A frame between ticks chooses its own plane, with tick N−1's as the one to beat. The live choice never sees it.
- **Main gained skies after the build** (`living-sky`, merged at `b97ab383`). The sky's controls joined the copied presentation state, so they copy, and the live preview's thread moved to the app. A capture run now installs the controls as play does, which puts its skies under the flash limiter. Clouds drift on the animation clock, so they slow with a span: `scripted_run_video_sky`. No script reaches a control in a headless run, which drains no script command.
- **A rocket that ends on a sky face reports no contact.** In a slow span it flies its full last stretch, behind the face, which hides it.
- **One of main's tests failed on Linux.** `a_save_reaches_the_frame_of_a_running_level` compared a file's time with a finer clock read just before. The test now stamps its save.
- **The merge with main failed two tests.** The record of `merge-brushes` output had no room for this brief's maps, so it gained their cases, recorded from today's path. Main's new rule keeps the name `materials.toml` out of every crate but the compiler, so the sky fixture copies that file from a fixture folder.

## Between ticks: a third candidate
The prototype weighs the brief's two against one more, which is the expected winner:

- Copy the registry and the presentation state at the end of tick N−1. Simulate tick N as usual.
- For each fraction, lend the copy to the shared step in place of the live state. Its `previous` poses are tick N−1's and its current ones tick N's. Advance lights, fog, glow and particles on the copy by the fraction, draw, and drop it.
- What tick N spawned is absent, and what it removed is still there. A state, light or fog volume it changed still runs its old course. A teleported entity keeps its old pose. A rocket that hit flies to its reported contact point; one that ran out of range flies to the end of its last flight line.

No `advance` runs twice on live state, so the dump and later ticks cannot see the factor. The cost is one copy per tick inside a slow span. The registry and pool gain `Clone`; nothing in them resists it. What the renderer keeps is handled apart: the pose cache, the light and fog uploads, and the mirror choice.

## Delegated answers
- **Blend or scratch copy** — the scratch copy. Tick frames keep their bytes at factors 1, 4 and 7 over an emitter, a burst, an animated fog volume, a carried light and a sliding block, and the dump does not change. One copy is kept per slowed tick and one made per frame between. On a level with 17 or 21 entities each costs 0.5 to 1.2 ms in a development build; the runs that measured it drew 71 frames in 9 to 12 s on the software adapter.
- **Queue and readback** — four frames queue; the drawing then waits. Readback starts as the stills' blocking one. The measurement row reports its share, and the owner decides on a pipeline.
- **Sheet layout** — columns are chosen to make the sheet nearest to square, four at the default 24 widescreen tiles. The label sits in a strip below each picture.

## Proof environment
- The container has Mesa's software Vulkan driver, which the engine now accepts without a clamp, and ffmpeg 6.1.1 with `libx264`. GPU rows (**G**) are same-adapter comparisons, so it proves them. One pass on the owner's hardware stays outstanding at landing.
- Baseline: the 44 existing `scripted_*` GPU tests pass here, run once with task 1's change in the tree rather than before it. The whole set takes about 16 minutes on 4 cores.
- **S** rows read frames through a stand-in encoder: a small program built only for tests, passed through `--ffmpeg`.

## AC-to-proof
Rows are numbered in the brief's order. A renamed test updates its row. Results are from `f3e81bbd` and `695cf6fa`, main's skies merged in, on the container's software adapter: the full gate ran on the first, and its two failures and everything after them ran on the second (see *Corrections*). Main's later sky shader change (`c8bcf313`) had the sky tests alone. One pass on the owner's hardware is outstanding.

| AC | Row | Proof | Result |
|---|---|---|---|
| 1 | Frame counts, first and last frames (V7) | G S `video_sends_one_frame_per_tick_and_factor_per_slow_tick`; unit test of the schedule | pass |
| 2 | Factor-1 frame equals the still | G S `video_frame_equals_the_continuous_still` | pass |
| 3 | Two processes, equal frames and sheets | G S `video_repeats_byte_identically` | pass |
| 4 | Dump equal at 1, 4, 7 and beside stills | G S `dump_ignores_video_and_factor` | pass |
| 5 | Slow drawing changes nothing | G S `slowed_drawing_sends_the_same_frames` | pass: the engine waited 5.6 s for a slow encoder, and the frames are the same |
| 6 | Camera path midway, short turn, holds, moves in a slow span | unit tests of the path; G S `camera_path_draws_its_poses` | pass |
| 7 | Path through a wall; nothing missing (V8) | G S `camera_path_through_a_wall_misses_nothing` | pass |
| 8 | Fixed camera with no pawn; player's eye fails by name | G S `fixed_camera_needs_no_pawn` | pass |
| 9 | Fades run before the span (V6) | G S `ticks_before_the_span_are_drawn` | pass |
| 10 | Tick frames equal at 1, 4, 7 (V1, V2, V14) | G S `tick_frames_ignore_the_factor`, on its own fixture map | pass |
| 11 | Sprite rocket's equal steps, light and ghost with it | G S `rocket_body_light_and_ghost_step_evenly` | pass |
| 12 | Rocket flies to contact, or to its range's end (V11, V18) | G S `ending_rocket_flies_until_its_last_tick` | pass |
| 13 | A fade within one tick's step (V12) | G S `slow_fade_stays_within_a_tick_step` | pass |
| 14 | Mover, enemy, particle, eye, crouch, turn in order | G S `moving_things_take_poses_between_ticks`; unit tests of the eye | pass |
| 15 | Light radius, fog density, glow within their tick values | `cpu_animated_values_move_within_their_ticks` on the step's output; G S `clocked_flash_fog_and_glow_show_on_every_frame` | pass |
| 16 | No early light or fog; a finite animation runs on (V4, V17) | G S `scripted_starts_wait_for_their_tick` | pass |
| 17 | Viewmodel steady; the dip moves each frame (V5) | G S `viewmodel_holds_still_and_dips_by_quarters` | pass |
| 18 | Burst particles equal on ticks; birth and death | G S `burst_is_the_same_burst_at_any_factor`; pool unit tests | pass |
| 19 | Hard clip switch and removal wait for their tick | G S `switched_and_removed_enemies_wait_for_their_tick` | pass |
| 20 | Teleport stays a cut (V3) | G S `teleport_is_never_smeared` | pass |
| 21 | Windowed play keeps the sprite's tick pose | unit test on the shared collectors, as play calls them | pass |
| 22 | Streamed slow take; one step per tick (V10) | G `streaming_steps_once_per_tick_at_any_factor` | pass |
| 23 | Real ffmpeg: H.264, 60 fps, count, colour within 3 | G `encoded_file_holds_the_take`, read back with `ffprobe` and `ffmpeg` | pass |
| 24 | Sheet without ffmpeg: tiles, spacing, labels, width | unit tests of spacing, labels and layout; G `sheet_needs_no_ffmpeg` | pass |
| 25 | Unusable ffmpeg fails before the map loads | `unusable_encoder_fails_before_the_map_loads`, three cases; no adapter | pass |
| 26 | Bad output paths fail before tick 0 | `video_outputs_are_checked_before_the_first_tick` | pass |
| 27 | Encoder or sheet failure leaves both names as they were (V9) | G S `failed_take_leaves_its_outputs_alone`, three cases; publish unit tests, a failed second rename included | pass |
| 28 | A stalled encoder bounds the queue | unit test with a reader that stops | pass, by unit test alone: no GPU run stalls an encoder |
| 29 | Every inventory rule fails by field name | `runspec` and `section` unit tests, one per rule | pass |
| 30 | `select_slot` | `select_slot_*` headless tests, no adapter: switch, empty, same, held entry, move-only mod | pass |
| 31 | Shots from the running player's eye and muzzle | `scripted_shot_leaves_the_eye`, `scripted_rocket_leaves_the_muzzle`; no adapter | pass |
| 32 | Spawn facing, teleporter's turn, dump facing (V15) | `facing_*` headless tests; G S for the view | pass |
| 33 | Command on c shows at c+1, spread in a slow span (V16) | G S `command_shows_on_the_next_frame` | pass |
| 34 | The Scripting surface runspec runs as written, both cameras | G `documented_video_runspec_runs`, map path replaced | pass |
| 35 | From a bundle, sheet without ffmpeg and MP4 with it | G `xtask sdk-check` video step | pass |
| 36 | No `capture` build rejects it | `capture_section_without_feature_fails_before_map_load`, video case; needs a build with `observability` alone | pass |
| 37 | Owner watches the takes | owner, macOS and Windows; executor supplies the runspecs and container takes | outstanding: owner. The container's takes, recorded on the final code, were sent on 2026-12-27 |
| 38 | An agent reads a sheet it did not script | executor hands a fresh agent the sheet alone; its answer is recorded here | pass: launch, hit and fade each within one tile |
| 39 | Wall time, file size, memory, readback and encoding share | reported, not judged; one script for both owner machines, container figures beside them | container 190 s, 1.7 MiB, 2.4 GiB, readback under 1 %, no wait for ffmpeg; macOS and Windows outstanding |

## Tasks
Task 1 is the brief's named first slice, with nothing added. Tasks 1–4 are the first stride and are useful alone. Every worker reviews and fixes its own diff once before it reports.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | First slice: a rocket take at factor 1, on a fixture map, through ffmpeg | integrating executor | — | done: `rocket_take_reaches_the_file_through_ffmpeg`; H.264, BT.709, 60 fps, 81 frames for 80 ticks |
| 2 | Commands: aim from the eye, the teleporter's turn, spawn facing, `select_slot`, the dump's facing; every runspec and fuse moves. Rows 30–32, 33 at factor 1; the stills suite stays green | worker | 1 | done: 12 `scripted_*` binaries (47 tests), headless suites and unit tests pass; row 33's slow half left to task 6 |
| 3 | The take: the `video` vocabulary but `slow`, `from`/`to`, fixed and flying cameras, no-pawn runs, held reflection probes. Rows 1–2, 4–9 at factor 1, 29 but its slow rules, 36 | worker | 2 | done: `scripted_run_video{,_camera,_frames}` (10 tests), every other `scripted_*` binary, unit tests with and without `capture` |
| 4 | Outputs: `--ffmpeg` and its probe, path checks, the bounded queue, colour tags, the sheet, two-phase publishing. Rows 3 at factor 1, 23–28 | worker | 3 | done: `scripted_run_video_outputs` (4 tests), `video_repeats_byte_identically`, queue, publish, probe and sheet unit tests; every other `scripted_*` binary passes. Row 28 is proven by unit test alone |
| 5 | Between-ticks prototype on particles and one animated fog volume. Pick the method and record its cost | integrating executor | 3 | done: `slow_frames_move_and_leave_the_ticks_as_they_were`; the scratch copy. The engine half of tasks 6 and 7 came with it, still to be proven there |
| 6 | `slow`, and everything that has a pose: entities, clips, movers and doors, rockets and removals, eye, viewmodel, cuts. Rows 1, 6, 11, 12, 14, 17–21, 29's slow rules, 33 | integrating executor; worker for fixtures | 4, 5 | done: `scripted_run_video_{rocket,poses,cuts}` (7 tests) on a new map, `scripted-run-slow`; slow halves in `scripted_run_video{,_frames,_camera}`; row 21 is `a_sprite_projectile_its_light_and_its_ghost_hold_the_tick_pose_at_any_alpha`. All 19 `scripted_*` binaries pass |
| 7 | Slow motion of light and history: lights, fog, glow, ghosts, fades, pose cache, mirror, streaming. Rows 3–4, 10, 13, 15, 16, 22 | integrating executor; renderer worker | 6 | done: `scripted_run_video_{history,light}` (4 tests) on two new maps, `scripted-run-history` and `scripted-run-trigger`; `clocks_tests.rs`; slow halves in `scripted_run_video_frames` and `scripted_run_residency`. Nine deliberate breaks of the engine each fail a test. All 21 `scripted_*` binaries pass |
| 8 | Bundle and docs: `sdk-check` video step, `docs/agent-runs.md`, fixture README, `docs/changelog.md` (0.4.0 shipped the old aim, so it needs an upgrade step). Rows 34, 35 | worker | 7 | done: `documented_video_runspec_runs`, both runspecs at 1280x720; `sdk-check` passes in 14 min with its new step 6, sheet without ffmpeg and MP4 with it |
| 9 | Evidence for rows 37–39 | integrating executor | 8 | done: *Evidence* below. The owner's viewing and the owner's figures are outstanding |

Highest-risk points, in order: byte-equal tick frames in task 7, the copied state in task 5, and the moved fuses in task 2, which touch most of the stills suite.

Merge risk: `in-progress/living-sky` and `ready/E16--particle-effects` both reach the presentation step, and `ready/movement--eye-easing` changes the pawn eye that aim and camera read. Main merges in after task 4 and again before the review.

## Evidence

### Row 37: takes to watch
`takes/rocket-normal.json`, `takes/rocket-slow.json` (4x from tick 88 to 136) and `takes/rocket-fly.json` (4x, a camera beside the rocket's path), on `campaign-test`. The rocket leaves at tick 90, hits at 114, and its light is gone at 135. From the workspace root, with the level baked and the model textures of `sci_fi_weapon`, `rocket` and `exo_red` baked:

```bash
cargo run --profile profiling -p postretro-engine --features capture,observability -- --headless context/plans/done/E20--scripted-run-video/takes/rocket-slow.json
```

Each writes an MP4 and a sheet to `target/captures/`. The container's takes went to the owner on 2026-12-26, and again on 2026-12-27 from the final code. The slow take's sheet is the same byte for byte in both sets; the other five files match in size.

### Row 38: a sheet read by an agent that did not script it
A fresh agent got the sheet of `rocket-slow` and nothing else. Its answers, against the run:

| Moment | Between the tiles | The run |
|---|---|---|
| Launch | 90 1/4 and 93 1/4 | 90 |
| Hit | 111 3/4 and 114 3/4 | 114 |
| Light gone | 133 1/4 and 138 | 135 |

It also said that it could not see the rocket or what it hit: from behind, smoke hides both. The sheet of `rocket-fly` shows the rocket, its trail and the hit.

### Row 39: what a take costs
`tools/measure_scripted_run_video.py`, ten seconds at 1280x720 on `campaign-test`, settled residency, 601 frames:

| Machine | Take | Wall time | Drawing | Readback | Waiting for ffmpeg | Peak memory | Files |
|---|---|---|---|---|---|---|---|
| Container: 4 cores, software driver, debug build | MP4 and sheet | 190 s | 176 s | 0.8 s | 0.0 s | 2.4 GiB | 1.7 MiB, 2.1 MiB |
| | sheet alone | 186 s | 173 s | 0.9 s | 0.0 s | 2.4 GiB | 2.1 MiB |
| macOS | | outstanding | | | | | |
| Windows | | outstanding | | | | | |

The rest of the wall time, 13 s, is mostly loading. A software driver draws so slowly that its shares say nothing about a GPU's. Its memory includes what a GPU would hold itself.

## Review
Ten reviewers read the whole change, and one more read the fixes. None found a critical fault, and nothing changed a Decision or an Acceptance row.

- **Fixed in the engine:** a frame between ticks moved the reflection probes later ticks keep; slow motion swept a player's legs round where play turns them in one tick; an `aim` turned a player whose life state forbids looking.
- **Fixed in the outputs:** folder names ffmpeg misreads, a broken ffmpeg reported as one without H.264, a launcher that leaves its program running, a temporary name too long to create, a wrong type that named no key, a valueless `--ffmpeg`.
- **New limit:** a contact sheet over 200 million pixels is refused at parse. Such a run used to abort for want of memory.
- **Tests:** eight assert more than they did. The streamed one no longer compares pixels, which depend on when the disk answers.
- **Left:** no test fails if a video run stops keeping its reflection probes across a frame between ticks, or if it stops sending the live lights and fog again after one. Both are covered in parts. Nor does one fail if a capture run stops installing the sky's controls.
