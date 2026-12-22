# Camera routes: repeatable flights for streaming measurement

A camera route is a file of camera poses that the SDK engine flies through, one pose per frame. The same route makes the same streaming demand every time it plays. Use it to see how your level streams lightmaps and probe lighting as the camera moves, to compare two settings on the same path, or to let an agent replay a flight you made by hand.

Routes are a measurement tool. Player builds made with `dist` do not include them, and no player setting names them.

Every command below runs from an SDK bundle root. On Windows, use `bin\postretro.exe`.

The commands below keep routes in a `routes` folder. Make it first with `mkdir routes`. Neither the tool nor the engine creates a missing folder. Each stops with an error naming it before doing anything else, so a recording or a report never fails to save at the end of a run.

## Making a route

### Generate one from a level

`postretro generate-camera-route` reads a compiled level and writes a route. It needs no GPU and doesn't start the engine.

```bash
bin/postretro generate-camera-route content/<mod>/maps/<name>.prl --kind far-point -o routes/far-point.txt
```

`-o` must name a file in an existing folder. If that file exists, it must be an earlier route: the tool refuses to overwrite the level it reads or any other file.

`<mod>` is your mod's folder under `content/`. Every command on this page takes the level's path from the folder you run it in, so from your project's folder it is `content/<mod>/maps/<name>.prl`.

The level needs at least two rooms joined by a portal. On a level without one, the command stops and says so.

| `--kind` | What it flies |
|---|---|
| `far-point` | Repeatedly heads for the farthest unvisited room. It reaches new areas quickly and makes the heaviest streaming demand. |
| `random` | Wanders from room to room at random. |
| `smoothed` | The same rooms in the same order as a `far-point` or `random` walk (`--walk`), flown at run speed with a capped turn rate. Use it to watch a route on screen or to measure stutter. |

`far-point` and `random` jump to a new spot inside the room and turn a quarter turn every frame. That gives the heaviest streaming load, but it flickers on screen. To watch a route, generate `smoothed`.

| Option | Default | Meaning |
|---|---|---|
| `--steps <n>` | 2000 | Rooms the walk visits |
| `--seed <n>` | the built-in seed | Picks a different walk; decimal or `0x` hex |
| `--pitch <degrees>` | 0 | Camera pitch, between −89 and 89 |
| `--hfov <degrees>` | 100 | Horizontal field of view, 60–130 |
| `--walk far-point\|random` | `far-point` | `smoothed` only: the walk whose rooms it follows |
| `--speed <m/s>` | 8 | `smoothed` only: flight speed |
| `--turn-cap <deg/s>` | 270 | `smoothed` only: the fastest the camera turns |

The same level and options always write the same route. The file records the options it was made with and which bake of the level it belongs to.

### Record one by flying it

Launch the engine with `--record-camera-route` and play normally:

```bash
bin/postretro run content/<mod>/maps/<name>.prl --record-camera-route routes/my-flight.txt
```

The recording starts on the first frame of the first level you play. It does not start on a menu backdrop, and it skips the loading hold. It stops when that level ends or you quit, and it is written once, then. It keeps where you stood and looked, not head bob, camera roll or field-of-view kicks. It is saved at 60 poses per second, whatever frame rate you played at.

A recording follows the camera only. When it plays back, the world starts as the level starts: doors you opened while recording are closed again.

A recording takes the same stall timeout as playback, `--camera-route-stall-timeout <seconds>` (300 by default). If the level you record never shows on screen in time, the engine exits with an error and writes no file. A menu or a loading screen does not count.

## Playing a route

```bash
bin/postretro run content/<mod>/maps/<name>.prl --camera-route routes/far-point.txt
```

The engine loads the level, waits until what the first pose sees is ready, holds that first pose, flies the route, writes a report, and exits. Your player stays at the spawn, and movement keys do nothing during the run. The diagnostic chords and the Diagnostics panel still work.

| Option | Default | Meaning |
|---|---|---|
| `--camera-route <file>` | — | The route to play |
| `--camera-route-pacing frame-locked\|wall-clock` | `frame-locked` | `frame-locked` draws pose N on frame N, so every run makes the same demand at any frame rate. `wall-clock` keeps the route's own speed and skips poses when frames are slow, as a player would see it. |
| `--camera-route-hold <frames>` | 600 | Frames to hold the first pose before flying, for example to attach a profiler; at most 100000 |
| `--camera-route-report <file>` | `<route name>.playback.json` in the bundle root | Where the report goes. `postretro run` starts the engine in the bundle root, so a relative path is relative to it. |
| `--camera-route-stall-timeout <seconds>` | 300 | Give up if no frame of the run (a hold or route frame) has shown in time, even while the window shows a menu or a loading screen; at most 86400 (a day) |
| `--present-mode vsync\|no-vsync` | `vsync` | `vsync` shows the stutter a player sees. `no-vsync` shows how long each frame takes to make. |

`bin/postretro-engine --help` (`bin\postretro-engine.exe --help` on Windows), run from the bundle root, lists these options with every other engine launch flag. It opens no window.

The engine refuses to start, and names the file and the reason, when:
- the route is empty, malformed or unreadable
- its field of view is outside 60–130°, or a pose's pitch is past ±89° (the error names the pose's line)
- the report's folder doesn't exist, the report path ends in `/`, `\`, `.` or `..`, the report would overwrite the route itself, or it names an existing file that isn't an earlier report
- the launch also has `--connect` or `--record-camera-route`
- an option is given twice, or a value is outside its range

`--record-camera-route` refuses to start the same way when its file's folder doesn't exist, its path ends in `/`, `\`, `.` or `..`, or it names an existing file that isn't an earlier route.

A route made for a different bake of the level is caught when the level loads, not before launch: the window opens and the level loads, then the engine exits with an error naming the route and the level. No report is written.

Rebuilding a level that changes its rooms invalidates the routes made for it. Generate them again.

Only the bundle's authoring engine, `bin/postretro-engine`, which `bin/postretro run` starts, plays and records routes. The release engine, `bin/postretro-engine-release`, is a player build: it logs a warning for `--camera-route`, `--record-camera-route`, `--present-mode`, `--lightmap-first-generation` and `--sh-first-generation` and runs as if they were not there.

A run that can't finish exits with an error and still writes its report, marked aborted with the reason. That happens when the level changes, unloads or reloads mid-run, when you join a game from the menu before or during the run, or when no frame of the run shows before the stall timeout. Closing the window or quitting before the route ends also writes the report marked aborted, and the engine exits with an error. If the engine stops on an error of its own mid-run, the report names that error.

### Keep the display awake

A locked screen or a sleeping display stops the window from drawing. Until the run's first hold or route frame shows (for a recording, its first recorded frame), the run gives up when the stall timeout runs out, even if the window is showing a menu or a loading screen. After that frame, the run waits until the window shows again, with no deadline, so an unattended run can sit there with no report. Keep the window in front, and keep the display awake for the whole run:

- **macOS:** start the run under `caffeinate`, which holds the display and the machine awake until the command exits:

  ```bash
  caffeinate -di bin/postretro run content/<mod>/maps/<name>.prl --camera-route routes/far-point.txt
  ```

- **Windows:** turn on PowerToys Awake with "Keep screen on", or set **Settings → System → Power → Screen and sleep** to *Never* for the run.

Neither stops a lock you make yourself.

The first time the bundle's engine starts, it shows the accessibility panel before any level loads. A route or a recording waits behind it until the stall timeout runs out and then fails, naming the panel. Start the engine once and close the panel before you hand routes to an agent. It stays closed after that.

### Changing the streaming budget for a run

`POSTRETRO_PLAY_DRAIN_CAP_MIB` sets how many MiB of streamed lighting the engine may install per frame during play. The default is 8. Use a value from 1 to 32 in steps of 0.5 (1, 1.5, 2, and so on up to 32), the slider's own range. It sets the starting value of the Play drain cap slider in the Diagnostics panel's Streaming tab:

```bash
POSTRETRO_PLAY_DRAIN_CAP_MIB=4 bin/postretro run content/<mod>/maps/<name>.prl --camera-route routes/far-point.txt
```

On Windows PowerShell, set the variable first with `$env:POSTRETRO_PLAY_DRAIN_CAP_MIB = "4"`, then run the command without the prefix. It stays set for the rest of that PowerShell window; clear it with `Remove-Item Env:POSTRETRO_PLAY_DRAIN_CAP_MIB`. The same goes for the other variables on this page.

A value the engine can't read, or one outside that range or between its steps, logs a warning and keeps the default. The loading hold uses its own budget of 32 MiB, larger than the default, either way.

### Starting the lightmap pools small for a growth test

`--lightmap-first-generation <lightmap>,<mask>` starts each streamed level's lightmap pool and mask pool at those layer counts, in place of the size the level asks for. It is for growth tests: a pool started small has to grow, and later compact, as a route walks the level, so the report shows what those frames cost. Both figures are whole numbers from 1. A level with no mask pool ignores the second figure, and the graphics card's limit on texture layers still caps both. It works with or without `--camera-route`:

```bash
bin/postretro run content/<mod>/maps/<name>.prl --camera-route routes/far-point.txt --lightmap-first-generation 2,2
```

Leave it off for any run that measures what a player sees.

### Starting the probe lighting pool small for a growth test

`--sh-first-generation <slots>` starts each streamed level's probe lighting pool, the one that holds the ambient light probes, at that many probe slots in place of the size the level asks for. It is for growth tests: a pool started small has to grow as a route walks the level, and the pool grows across several frames while the walk goes on, so the report shows what those frames cost. The figure is a whole number from 1. The pool is made of whole layers whose size the level sets, so it starts at that many slots rounded up to at least one whole layer. The pool never starts larger than the level would start it, and the graphics card's limits still apply. It works with or without `--camera-route`:

```bash
bin/postretro run content/<mod>/maps/<name>.prl --camera-route routes/far-point.txt --sh-first-generation 64
```

While the pool grows, lighting the route reaches late can show a few frames after it would have. Leave it off for any run that measures what a player sees.

## The report

The report is a JSON file. Its header records:
- how the run was set up: route, pacing, hold, present mode, drain cap
- the machine: GPU, window and render sizes
- whether the level finished loading or timed out
- whether CPU and GPU timing were on
- `pawn_hold`: where the pawn was held while the camera flew. `held_at` is `spawn`, or `start_pose` when `--start-pose` moved the pawn.
- `telemetry_run`: the telemetry run id the report belongs to, or `null` when the run wrote no telemetry

The schema is `postretro.camera_route_playback.v2`. The report also lists every change to the pawn's life state during the run, each with a `changes` list that names what changed (`pawn`, `life_state`, `teleport` or `life_state_table`). Scripts, movers and damage still act on the held pawn, so a death or a teleport shows up here. A change before the route's first frame, while the level settled, has `frame` `null`. `memory_windows` copies each memory window event the run wrote (described below).

It then holds one row per held or flown frame. Each row has:
- the frame time (`interval_us`). It runs from the previous frame's start to this frame's start, so it is the time the previous frame took.
- the bytes and items of lightmap, probe lighting and reflection probes admitted that frame (`lightmap_admitted_*`, `sh_admitted_*` and `probe_admitted_*`). They are what the frame's drain was handed, and they reach the GPU and become drawable a frame or more later. What landed is counted on the frame it landed, whichever frame asked: `lightmap_installed_pairs`, `probe_installed` and `probe_evicted`, and the repack copies and growth layers below.
- whether the frame's drains had to create a new upload buffer (`cold`, true when either did; `cold_lightmap` and `cold_sh` say which) or grow a lightmap pool. `cold_lightmap` is true when the lightmap drain's upload staging pool created a buffer during the frame's interval. `cold_sh` is true when the probe lighting's upload thread did; texels for moving surfaces' depth tiles use a different pool, which never counts.
- for each of the lightmap pool and the shadow-mask pool (`lightmap_pool_…` and `mask_pool_…` in the row's `drain`):
  - `_repack`: how the frame's install rearranged the pool to make room. `none`; `downward`, which moved blocks only to the same or a lower layer; or `compaction`, which packed the pool again from scratch, the costly kind. A rearrangement is worked out in the background, and this names it on the frame it takes effect.
  - `_compaction_failed`: whether a compaction that found no order to copy the blocks in took effect that frame. Its search ran in the background over the frames before, not in this one. The pool kept its layout and fell back to `downward` or grew, so `_repack` alone doesn't show it.
  - `_repack_copies`: how many block copies a rearrangement made on the frame whose batch landed, not how many it planned. A large rearrangement copies a bounded number a frame over several frames: its first frame shows `_repack`, and the frames after show `none` with their copies.
  - `_grew`: whether the pool grew that frame. A growth is spread over several frames: the bigger pool is made and cleared in the background while its layers are copied across a few a frame, and `_grew` is true on the frame the bigger pool takes over.
  - `_growth_layers_copied`: how many full layers were copied into the bigger pool on the frame whose batch landed them, at most two
  - `_growth_layers_zeroed`: how many of the bigger pool's new layers the background cleared, counted on the frame that learned of it
- `lightmap_held`: whether the lightmap pools were left holding still at the end of that frame: a rearrangement was being worked out in the background or was copying its blocks over several frames, or a pool was growing and the bigger pool had not taken over yet. While they hold, no new lightmap block is sent to them. The frame that starts a hold can still install and free blocks before it does, and the frame a rearrangement takes effect can drop optional blocks it no longer has room for.
- `lightmap_post_hold_delta`: on the first frame after a hold, how many lightmap block changes had waited for it to end
- `lightmap_uncharged_bytes`: bytes of lightmap blocks that waited out a hold and were sent to the pools that frame without counting against the drain cap. They count when they are sent, whether or not they all fit.
- `lightmap_plan_in_flight`: whether a lightmap rearrangement was still being worked out in the background at the end of that frame. The pools hold still meanwhile.
- `lightmap_plan_frames`: on the frame a background rearrangement took effect, how many lightmap drains it took from being asked for; 0 on every other frame. A drain is one pass in which the engine updates the lightmap pools, held frames included. It counts drains, not frames, so a frame with no lightmap drain adds nothing.
- `lightmap_installed_pairs`: how many lightmap blocks, each with its shadow mask, became ready to draw that frame, whichever frame asked for them. `lightmap_waiter_pairs` counts the blocks that had waited out a hold and were sent that frame outside the drain cap, whether or not they all fit.
- `lightmap_steps_ns`: the lightmap drain's time, in nanoseconds, in the steps whose work a frame limits: `waiters` gives room to blocks that waited out a hold, `placement` gives room to the frame's other blocks, `room_holding` sets room aside for blocks newly wanted, and `reset_clearing` clears old entries after streaming restarts on a level already in play. The rest of `lightmap_drain` is work no limit covers. These are timed whether or not CPU timing is on.
- `lightmap_phases_ns`: the time, in nanoseconds, in the rest of the lightmap drain, the work no limit covers, by phase: `submit` hands finished uploads to the GPU, `stream_land` marks their blocks ready, `pool_growth` covers handing pool growth and rearrangement to background threads and taking them back, `targets` applies the frame's changes to which blocks are wanted, `plan` is the planning around the limited steps, `stream_send` hands new uploads to the background thread, `outcome` reports back, and `other` is the checks between them. A small part of the drain, before and after these, belongs to no phase. `null` when the lightmap doesn't stream. `lightmap_target_units` counts the changes `targets` applied.
- `lightmap_steps_at_ceiling`: for each of those steps, whether a fixed count stopped it that frame with work left for a later one; of the lightmap's steps only `reset_clearing` has such a count. `sh_steps_at_ceiling` says the same of the probe lighting's limited steps (`promotion`, `eviction`, `placement` and `clear`). Each is set only when the count stopped the step before its time ran out: a fast machine can reach a count first. Each is `null` when that lighting doesn't stream.
- `lightmap_cut_pairs` and `lightmap_band_cuts`: lightmap blocks the drain's time limit left for a later frame that frame. A block the camera needs or can see is kept and tried again first, and counts each time it is left; a block only near the camera is let go and read again later.
- `lightmap_entries_cleared`: after streaming restarts on a level already in play, the old block entries the frame cleared. `lightmap_table_write_runs` is separate and counts every write the block table took that frame, installs included, a run of neighbouring entries counting as one.
- `lightmap_stream_wait` and `lightmap_batches_out`: when the frame's drain ended, the lightmap blocks given room whose data the background thread had not yet handed to the GPU, and how many uploads that data was in, one per frame that asked. Each is `null` when the lightmap doesn't stream.
- `probe_admitted_items`, `probe_admitted_bytes`, `probe_installed` and `probe_evicted`: the reflection probes handed to the frame's drain, with their bytes, and how many were made ready and removed on that frame. The first two count what the frame asked, which lands a frame or more later; the last two count what landed, whichever frame asked. A probe that both water and world surfaces use counts once for each.
- `probe_stream_wait` and `probe_batches_out`: when the frame's drain ended, the reflection probes given a slot whose data had not yet reached the GPU, and how many uploads that data was in. They count what the renderer still has on its way, never what the probe bookkeeping believes has arrived. Each is `null` when reflection probes don't stream.
- `probe_plan_steps_ns`, `probe_plan_cut` and `probe_plan_steps_at_ceiling`: the part of `probe_drain` spent choosing which probes to add and remove, in nanoseconds; the probes that choice's time limit left for a later frame; and, for its two steps (`departures` and `installs`), whether a fixed count stopped the step with work left before its time ran out. Neither probe count can stop a step yet, so both flags read false until the per-frame install count is set below the number of probe reads in flight; an all-false column is not evidence. Each is `null` when reflection probes don't stream.
- for the probe lighting's install (its drain), in the row's `drain`:
  - `sh_placed_clusters` and `sh_placed_bytes`: the probe clusters the frame gave room, and their bytes. A cluster the frame admitted can still go unplaced: it was no longer wanted, had to wait, or didn't fit. A placed cluster's data is prepared in the background and reaches the GPU a frame or more later.
  - `sh_installed_clusters` and `sh_installed_bytes`: the placed clusters whose data reached the GPU that frame, and their bytes, whichever frame placed them. A cluster is lit a frame or more after it is installed.
  - `sh_evicted_clusters`: probe clusters the frame finished removing, whether they had left the camera's reach or made room for one the camera needed. A large cluster can take several frames to remove; it counts in the last.
  - `sh_released_words` and `sh_released_rows`: the probe entries and light rows the frame's removals freed, counted in the frame that frees them. Storage another installed cluster still uses stays, and isn't counted.
  - `sh_staged_bytes` and `sh_copy_commands`: the bytes of probe-lighting uploads the frame handed to the GPU, and their copy commands. A pass that clears many ranges at once counts as the copies its GPU time equals. A background thread prepares them, and each piece counts in the frame it reaches the GPU, not the frame that asked for it, so a large upload's bytes spread over the frames that hand it over. The movers' lighting depth-tile updates go with the frame's other small uploads and are not counted.
  - `sh_slices_landed`: how many pieces of prepared upload the frame handed to the GPU. The background thread cuts a large upload into pieces, and each frame hands over a limited amount, so one upload can take several frames.
  - `sh_batch_out`: whether an upload the probe lighting asked for, that frame or earlier, had not fully reached the GPU when the frame's drain ended. It may still be being prepared, waiting to be prepared, or prepared with pieces still to hand over.
  - `sh_stream_batches`, `sh_stream_build_ns` and `sh_stream_batch_bytes`: the uploads that finished reaching the GPU that frame, how long the background thread spent preparing them, in nanoseconds, and their whole bytes. All three count in the frame an upload's last piece reaches the GPU, so the report divides preparation time by the bytes it prepared.
  - `sh_stream_busy_ns`: how long the background thread spent preparing probe-lighting uploads while the frame ran, in nanoseconds, counting a preparation still under way when the frame ended. Above 0 means the background thread was busy during that frame; 0 means it was idle.
  - `sh_stream_staging_created`: how many upload buffers the background thread created while the frame ran. Creating one is slower than reusing one, but it costs the background thread time, not the frame.
  - `sh_growth_asked`: whether the frame's drain asked for a bigger probe-lighting pool: a cluster the camera can see or is about to reach found no room, even after removing others, and no growth was under way.
  - `sh_grew`: whether a bigger probe-lighting pool took over that frame. A growth is spread over several frames: its size is worked out and the bigger pool is made and cleared in the background, its contents are copied across a piece at a time, each piece about as much as one frame hands to the GPU and the next once the last has reached it, and `sh_grew` is true on the frame it takes over. The clusters that waited for it can be placed from the next frame, and the old pool is let go once every upload asked for before the takeover has reached the GPU.
  - `sh_growth_slots_copied` and `sh_growth_rows_copied`: how many probe slots and light rows the growth's copies moved into the bigger pool that frame. Like other uploads, they count in the frame they reach the GPU.
  - `sh_growth_zeroed_bytes`: how many bytes of the bigger pool the background cleared, counted on the frame that learned of it. Clearing has no GPU time of its own in the report.
  - `sh_carried_clusters`: probe clusters the frame's drain was asked to remove but not yet removed: still in place because the drain's limit for removals ran out or a pool growth held everything still, or part-removed, a large cluster finishing over several frames. A removal still in place is asked for again next frame; a part-removed one finishes without being asked.
  - `sh_waiting_clusters`: probe clusters waiting on the background uploads after the frame's drain: given room, with their data still on its way to the GPU; ready but held back because too much data was already on its way, counting what other waiting clusters bring (for a cluster the camera can see or is about to reach, only those it can see or reach too, or one already being placed); waiting for its own placement, for another cluster's placement to finish first, or for room the drain's limits stopped part-way; waiting while the clear that empties the probe lighting lands; held back while a pool growth works out its size, or waiting for its bigger pool to take over; or wanted again while still leaving, its removal finishing first. A waiting cluster the frame draws counts as late.
  - `sh_longest_wait_drains` and `sh_longest_mandatory_wait_drains`: how long the longest of those waits has lasted so far, in drains (one a frame), the drain it began in included; the second counts only clusters the camera can see or is about to reach, but counts each one's whole wait, the drains before it was in view included. 0 when nothing waits. A wait that pauses while its cluster stays one the camera can see or is about to reach (its removal finishing, its data read again, or a frame that leaves it out) carries on from where it began when the cluster waits again, the drains between included; `sh_longest_wait_while_mandatory_drains` counts it the same way.
  - `sh_longest_wait_while_mandatory_drains`: the longest wait of a cluster the camera can see or is about to reach, counted only from the drain it came into view or reach: how late its lighting is as a player sees it. A cluster that leaves view and comes back starts again. 0 when no such cluster waits.
  - `sh_in_hand_bytes`: the bytes of probe clusters given room whose data had not yet reached the GPU after the frame's drain.
  - `sh_largest_landed_bytes` and `sh_largest_landed_drains`: the largest probe cluster whose data reached the GPU that frame, its bytes, and how many drains that took after the drain that gave it room. Both 0 on a frame that installed none.
  - `sh_budget_ns`, `sh_budget_raised` and `sh_landing_bound_bytes`: what the frame's drain ran under. The first is the time, in nanoseconds, it could spend making room for clusters, removing them and making them visible. The second says whether that time was raised above its usual 0.6 ms. The third is how many bytes of prepared upload the drain could hand to the GPU. The time is raised while a cluster the camera can see or is about to reach has waited more than a few drains: it rises a step each frame up to a cap, never past what the lightmap and reflection-probe drains left of the three drains' shared 4 ms that frame, and the upload amount rises with it up to a cap of its own. Once no such cluster waits that long, both fall back a step a frame. All three are `null` while the level loads, which runs without these limits.

    The fields from `sh_carried_clusters` on are `null` on a level whose probe lighting doesn't stream; the rest read 0 or false there.
  - `sh_phases_ns`: with `POSTRETRO_CPU_TIMING=1`, the drain's CPU time per phase, in nanoseconds; `null` with CPU timing off, on a frame whose drain didn't run, and on a level whose probe lighting doesn't stream. A phase the drain never reached reads 0. The phases take turns, so they add up to a little less than the frame's `render_sh_drain` time.

    | Phase | Time spent |
    |---|---|
    | `targets` | checking the drain's request and updating which clusters are wanted; when streaming restarts on a level already in play, building the next part of the clear that empties the probe lighting, a little each frame (handing each part to the background thread counts in `stream_send`) |
    | `promotion` | making installed clusters visible once their lighting is ready |
    | `eviction_bookkeeping` | freeing a removed cluster's storage |
    | `eviction_packing` | writing that cleared storage into the upload; when the same drain also makes clusters visible, their entries are written here too |
    | `install_placement` | finding room for a cluster and recording where it went; and undoing a cluster's half-finished placement when it is no longer wanted, a little each drain |
    | `stream_send` | handing an upload, a placed cluster's data, or a part of the clear that empties the probe lighting to the background thread that prepares it |
    | `staging_acquire` | 0: a background thread now takes the upload buffers |
    | `staging_copy` | 0: the background thread copies the upload |
    | `copy_recording` | 0: the background thread records the copy commands |
    | `encoder_finish` | 0: the background thread finishes the command buffers |
    | `submit` | handing the uploads the background thread has ready to the GPU, in order, with any other uploads waiting for the frame |
    | `stream_land` | once uploads reach the GPU, recording what they finished: a cluster whose data arrived is installed, and one made visible becomes visible |
    | `release` | freeing the data of each cluster the frame didn't place; a placed cluster's data is freed in the background |
    | `pool_growth` | a probe-lighting pool's growth: asking for it, taking the bigger pool once the background has made it, choosing each frame's part to copy, letting the bigger pool take over, and letting go of the old one. Working out the size, making the pool and copying happen in the background. |
    | `mover_depth_tiles` | updating the movers' lighting depth tiles |
    | `diagnostics` | preparing the developer log lines that break placement and removal down, and checking the lighting probes' readback against what the engine expects; writing the lines happens off the frame |
    | `other` | everything else in the drain |
- how many lightmap blocks and probe clusters the frame drew before they were ready

Some rows are marked, and they stay in the report:
- **Hold rows** are the frames before the route starts flying.
- **No-draw rows** streamed but did not reach the screen.
- **Change marks** start on the frame where you toggled vsync; resized the window, moved it to a display with a different scaling or changed the render resolution; changed window mode; moved the drain cap slider or pressed its production button; or hot-reloaded scripts. The mark stays on every row after it.
- **Gap marks** sit on the rows whose frame time spans a stretch when the window was hidden, a frame that didn't reach the screen, or the engine making room for more report rows.

Leave marked rows out of frame-time figures.

To add per-stage CPU times to each row, set `POSTRETRO_CPU_TIMING=1`. On GPUs that support timestamp queries, `POSTRETRO_GPU_TIMING=1` adds each frame's GPU time and the time its streaming installs took on the GPU: `lightmap_drain_us`, `sh_upload_us` for the probe lighting, and `probe_writes_us` for the reflection probes.

With `POSTRETRO_TELEMETRY=<file>`, the run also writes one `playback_window` event per 120 rows to the telemetry file, and a final partial one for the rows left when the run ends: frame-time p99, frames over 33 ms, the lightmap drain's and the probe lighting drain's CPU maximum, and late block and cluster counts. After each, a `playback_memory_window` event carries the memory snapshot for the same window, and the engine also writes one for the span before the first row (loading and settling). It names the pawn life-state changes and teleports since the previous event and carries `unix_ms`, when the window closed. A run that is killed keeps its memory series to its last window. The report copies these events as `memory_windows`.

The report is written by staged rename: the engine writes the whole file beside the path and then renames it, so a killed run leaves no partial report and an earlier report stays whole. If the rename fails, the finished report stays as `<report name>.<pid>.partial`, and the error names that file.

### Finding the worst frames

The reducer's `stages` mode reads one report on its own and says which frames were slowest and what their streaming installs were doing. Run the route with `POSTRETRO_CPU_TIMING=1` so the rows carry per-stage CPU times, then:

```bash
python3 tools/playback_trace_reduce.py stages --record far-point.playback.json
```

It prints:
- the run's median, 99th-percentile and worst frame time
- for each CPU stage the rows carry, `lightmap_drain`, `lightmap_residency`, `probe_drain` (the reflection probes') and `render_sh_drain` among them: the flown frame that spent longest in it, that time, the row holding the frame's own frame time, and what the frame's installs did. That means the bytes and items of lightmap and probe lighting installed, each pool's repack kind and copies (a later frame of a spread rearrangement reads `slice` with its copies), whether a compaction failed to find a copy order, whether a pool grew and how many layers it copied and cleared, and whether an install created an upload buffer. For the lightmap it also shows whether the pools were holding, whether a rearrangement was still being worked out, how many block changes waited for a hold to end, and the bytes of blocks that waited out a hold and installed outside the drain cap. For the probe lighting it shows the clusters placed and installed with their bytes, the clusters removed with the entries and rows they freed, the bytes and copy commands uploaded, the upload pieces handed over, the uploads finished with their preparation time, the removals carried over, the clusters waiting with their longest wait, the bytes on their way, whether an upload was still out, and a pool growth: whether one was asked for, the slots and rows it copied and the bytes cleared that frame, and `grew` on the frame it took over.
- for `render_sh_drain`'s slowest frame, and its slowest without window-close rows when that is another frame: the frame's time in each probe-lighting phase, and `unattributed`, the drain's time outside every phase.
- the frames where the lightmap, reflection-probe and probe-lighting drains took longest together: by CPU time, `lightmap_drain` plus `probe_drain` plus `render_sh_drain`; and with `POSTRETRO_GPU_TIMING=1`, by the three drains' GPU time. A drain that didn't run on a frame, or that the report was written too early to time, adds nothing to its sum. Beside each sum, `zeroing landed` names the growth clearing the frame learned of: the lightmap and shadow-mask layers and the probe-lighting bytes. Clearing has no GPU time of its own in the report, so it's listed rather than added.
- the streaming steps over the run: the time in each of the lightmap drain's limited steps, in all of them together and in the rest of the drain, with `probe_drain`, its probe-choosing steps and the rest of it beside them, each as a median, a 99th percentile and a worst with its frame; the rest of the lightmap drain by phase, and the five frames with the most of it, each with its largest phases, `unphased` (what no phase timed) and the changes it applied to which blocks are wanted; how many of those changes a drain applied, over the drains that applied any; how many frames spent more than 1.7 ms in `lightmap_drain`; how many drains a count stopped each step in, for the lightmap, the reflection probes' choosing and the probe lighting; the lightmap blocks and reflection probes the time limits left for later, the old entries a restart cleared, and separately the block-table writes, installs included; for the lightmap, the reflection probes and the probe lighting, the most items waiting on the background thread at once, the most uploads out, and how many frames ended with one out (the lightmap's and the reflection probes' count only items given room and not yet on the GPU; the probe lighting's also counts clusters held back by its in-hand cap or a growth's sizing, returned to wait, or awaiting their own eviction); and the lightmap blocks and reflection probes made ready and the lightmap blocks drawn late, in all and in the worst frame.
- the probe-lighting phases over the run: each phase's median and worst over the drains that ran it, its time per MiB over the drains that placed clusters, and which phase took the most time on drains that placed and on drains that only removed clusters. A report from before clusters were placed apart from installed reads its installs as placed.
- the probe lighting's background uploads over the run: the most bytes on their way to the GPU at once; the longest wait in drains, overall and for clusters the camera can see or is about to reach; the most removals carried to the next frame; how many drains the slowest and the largest cluster took to reach the GPU, and the same for every cluster of 4 MiB or more; the background thread's preparation time per MiB, with the upload buffers it created; how many frames spent more than 1 ms in `render_sh_drain`, with the worst; the worst `render_sh_drain` on a frame that admitted no probe cluster; and the frame's CPU time outside the streaming drains (`work` less `lightmap_drain`, `probe_drain` and `render_sh_drain`, and each stage) on frames the background thread was busy against frames it was idle, median and 99th percentile, with window-close rows left out.
- the probe lighting's raised drain time over the run: lateness as a player sees it, which is the longest wait of a cluster counted from when the camera could see or was about to reach it, with the time the drain had then, the late cluster-frames in all (each frame adds the clusters it drew before they were ready), and the longest unbroken stretch of frames that drew a late cluster, with its first frame; then the longest wait of such a cluster counted whole, with the time the drain had then; the highest that time and the upload amount went; how many frames it stayed raised, in all and in the longest unbroken stretch; the frames where `lightmap_drain`, `probe_drain` and `render_sh_drain` together passed 4 ms, with how far over and the worst ten; and, with `POSTRETRO_GPU_TIMING=1`, the frames where the probe lighting's GPU upload passed 0.5 ms, with the worst. A frame whose drain time was raised says so among its install facts.
- the probe-lighting pool's growths over the run: each from the frame it was asked for to the frame the bigger pool took over, with how many drains that took, the slots and rows copied and the bytes cleared, the worst `render_sh_drain` and the late cluster-frames meanwhile, and with `POSTRETRO_GPU_TIMING=1` the probe lighting's GPU upload time on the frames that copied and the whole frame's GPU time on the frames the clearing landed in. A growth that never took over, because it was no longer needed, was given up or the run ended, says `not swapped`. Then the most slots and rows one frame copied.
- the ten slowest frame times, each beside the frame that took it, with that frame's main CPU stages and the same install facts

Every figure covers flown rows only. Hold, no-draw, change-marked and gap-marked rows are left out.

A row's frame time belongs to the frame before it, while the row's CPU times and install facts belong to its own frame. The reducer pairs them for you: a slow stage on frame 41 is shown with row 42's frame time, and a slow frame time on row 42 is shown with frame 41's stages and installs.

The engine writes its 120-row telemetry window and memory snapshot at the end of a frame, so every row whose frame is a multiple of 120 carries that work in its frame time. Those rows are marked `close`. The run's frame-time figures, each stage's slowest frame, the drains' slowest frames together and the slowest frame times are also given with those rows left out.

The bundle's engine runs slower than a shipped game, so read its times for which frames stand out, not for how long they take (see *Timing figures need a measurement build*).

A stage that didn't run on any flown frame says so rather than reading zero. With CPU timing off, the stage list reads unavailable. A report from before the repack, growth, hold and probe-lighting fields existed shows them as `?`. Add `--json` for everything the reducer computed.

### GPU time on a Mac

Some Mac GPUs have no timestamp queries. There, GPU time comes from an Instruments Metal System Trace instead. During playback, each frame's GPU work is labelled `pr-frame <N> <site>`. N is the `frame` of that frame's report row, and the site says which work it is: `lightmap` and `sh` for the two streaming installs, `probe` for a batch of reflection probes, `frame` for the frame's rendering. The `sh` time also includes the updates to movers' lighting depth tiles, and any growth of its pools, made during that install. On a machine without GPU timestamp queries, the reflection probes' GPU time is not reported.

When you trace, start `caffeinate -di` in its own terminal before the first run and stop it after the last export. Don't wrap each run in `caffeinate` the way *Keep the display awake* shows: a trace keeps saving for many minutes after the engine exits, and if the screen locks then, the next run stalls.

1. In another terminal, start logging the GPU clock, and leave it running until the trace is saved:

   ```bash
   while true; do python3 -c 'import time; print(f"{time.time():.3f}")'; ioreg -r -c IOAccelerator -d 1 | grep -o '"Core Clock(MHz)"=[0-9]*\|"Device Utilization %"=[0-9]*'; sleep 0.5; done > ioreg.log
   ```

2. Play the route with a long hold, for example `--camera-route-hold 900`. Find the engine's process id with `pgrep -x postretro-engine`.
3. Once the level shows, attach a trace during the hold, for 20 seconds or less. Longer traces write gigabytes, and even a 20-second trace takes many minutes to save.

   ```bash
   xcrun xctrace record --template 'Metal System Trace' --attach <pid> --time-limit 20s --no-prompt --output run.trace
   ```

4. When the trace has saved, stop the clock log and export the trace's table of contents and its two interval tables into one folder:

   ```bash
   mkdir trace
   xcrun xctrace export --input run.trace --toc > trace/toc.xml
   xcrun xctrace export --input run.trace --xpath '/trace-toc/run[@number="1"]/data/table[@schema="metal-application-intervals"]' > trace/app-intervals.xml
   xcrun xctrace export --input run.trace --xpath '/trace-toc/run[@number="1"]/data/table[@schema="metal-gpu-intervals"]' > trace/gpu-intervals.xml
   ```

5. Run the reducer:

   ```bash
   python3 tools/playback_trace_reduce.py --record far-point.playback.json --trace-dir trace --ioreg ioreg.log
   ```

It reports each frame's streaming GPU time and the run's frame-time figures, and names the GPU clock the figures ran at. Without `--ioreg`, the clock reads unrecorded. The table of contents lines the clock log up with the trace. If it is somewhere else, name it with `--toc <file>`. Without it, the clock is reported over the whole log, and the reducer says so. A GPU running at a low idle clock makes every figure an upper bound.

A frame counts as over budget when its frame time is above 16.667 ms, one frame at 60 Hz. Change that with `--budget-ms <ms>`. The telemetry `playback_window` event counts frames over 33 ms instead, so the two counts differ. By default the per-frame tables list only frames that installed something, or that ran over budget while an earlier install may still have been on the GPU. Add `--all-frames` to list every frame, or `--json` for everything the reducer computed.

A figure the trace can't settle reads `missing`, never a guess. A trace from a build older than the site labels has `pr-frame <N>` alone, and some of its streaming work can't be assigned to either install. Those frames' install times read `missing`, and the reducer reports that work on its own line. A label naming a site this reducer doesn't know is counted on its own line and never added to either install.

## Measuring memory

`postretro measure-memory` plays a route and reports what used GPU and host memory over the whole run, with no one watching. It needs Python 3 on your PATH as `python3`, because the report is written by `tools/playback_trace_reduce.py`, which the bundle ships.

```bash
<install>/bin/postretro measure-memory content/<mod>/maps/<name>.prl
```

Run it from your project's folder, the one holding `postretro.toml`, where `<install>` is the SDK bundle's folder. From the bundle root it finds only the starter, which has no level. Compile the level first, as `external-projects.md` shows. The level path is taken from the folder you run it in and must lie inside your mod folder, as for `postretro run`. Each launch makes its own run folder, `memory-<name>-<number>`, inside the folder you name with `--out` (the folder you run it in, by default; it must already exist). Two launches never share a folder, so an earlier run's files stay where they are.

| Option | Default | Meaning |
|---|---|---|
| `--route <file>` | generate one | A route to play. It is used as it is. With no route, the command generates the `far-point` route, as `generate-camera-route --kind far-point` with its defaults, into the run folder, and the report names it. |
| `--route-steps <n>` | 2000 | Walk steps for the generated route, at least 1. The default walk can run to 100,000 frames or more; fewer steps make a shorter run that reaches less of the level. Not with `--route`. |
| `--out <folder>` | the current folder | Where each run folder is made |
| `--sample-every <seconds>` | 1 | How often the engine's process memory is read, 0.1–60 |
| `--install-root <folder>` | the bundle | The install that holds `core/` and `tools/` |
| `--project <folder>` | found by walking up from the current folder | The project to measure: the folder that holds `postretro.toml`. Not with `--manifest`. |
| `--manifest <file>` | found by walking up from the current folder | The project's `postretro.toml`, named directly. Not with `--project`. |
| `--engine <file>` | beside `postretro` | The authoring engine to launch, in place of `postretro-engine` |

Before the engine starts, the command stops and names the cause when:
- the level, your project's `baked/materials` folder, or the route you named is missing
- the engine, the reducer or `python3` is missing. On Windows, a `python3` that opens the Microsoft Store instead of running is the Store's alias, not Python: install Python, for example with `uv python install --default`.
- the engine has never been started and its accessibility panel closed. A route would wait behind that panel. Start it once with `bin/postretro run`, close the panel, then measure.
- on macOS, the screen is locked or the screen saver is running. The command holds the display and the machine awake with `caffeinate` for the whole run. On Windows and Linux these checks report unavailable and the run goes ahead, so keep the display awake as *Keep the display awake* shows.

If the engine shows the accessibility panel anyway, or can't play routes, the command stops it and says why.

While the engine runs, the command prints its process id (`engine pid`) as soon as it starts, so a run that hangs can be found and stopped. It reads the engine's memory from the operating system on its own schedule: working set and private bytes on Windows; resident size, physical footprint and the whole machine's video memory in use (`ioreg`) on macOS; resident size on Linux. A slow reading only leaves gaps in its own figures. It never holds up the engine.

Three of those figures do not count toward what no row accounts for. Windows private bytes include the graphics driver's commit for GPU allocations, macOS physical footprint includes graphics memory the system charges to the process, and `ioreg` covers every process on the machine. On macOS, what no row accounts for reads against resident size alone. The summary prints what each figure includes.

When the engine exits, the command prints the memory summary and keeps it in the run folder as `memory-summary.txt` and `memory-summary.json`, beside the report (`playback.json`), the telemetry file (`telemetry.jsonl`, which also holds the engine's log lines) and the samples. If the engine printed anything to its console, such as an error or a crash, that is kept as `engine.log`; a clean run prints nothing and leaves no `engine.log`. The summary gives the largest memory users at their typical and peak sizes, how much of each streaming pool is unused, what no row accounts for, and the run's peak beside the 2 GB target. The unused figure leaves out a pool's spare layer, which is never free, and the room the pool holds for demand that has not yet been placed. A route's peaks are lower bounds: a camera spot the route never visits can need more. If the run ends early, the summary is marked partial and covers what the run reached. A run that crashes or panics before it publishes its report still gets a summary from its telemetry, and that summary adds the span after the last memory window, covered by the command's own samples and labelled as outside the ledger's accounting.

The command exits non-zero when the engine fails, when the summary can't be made, or when the summary's JSON form fails. In the last case only the text summary is written.

The bundle's engine is a debug build, and the summary says so: its host memory is not a release engine's.

## Timing figures need a measurement build

The SDK bundle's engine is its authoring engine, a debug build. Use it to check that a route plays and what it streams, not how long frames take. Frame and GPU times from it run far slower than a shipped game.
