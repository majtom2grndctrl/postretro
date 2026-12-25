# Agent runs: headless runs, frame capture and the live channel

The SDK's authoring engine, `bin/postretro-engine`, has three modes built for scripts and coding agents rather than for a person at the keyboard:

| Mode | Flag | What it does |
|---|---|---|
| Headless run | `--headless <runspec.json>` | Loads a level with no window and no GPU, plays a fixed number of game ticks with the input you script, prints the world's state as JSON, and exits. |
| Frame capture | `--capture <scene.json>` | Renders one frame of a level offscreen from a camera you place, writes it to a PNG, and exits. It can also time repeated frames and write a measurement report. |
| Live channel | `--observe-live <PORT>` | Opens a local TCP port on an ordinary windowed run, so a script can read the world's state and the engine's event stream while you play. |

Use them to check your own maps: does the player spawn on the floor, does the enemy reach the player, does the new light reach the corridor, did the last rebuild change what the room looks like.

Only the authoring engine has these modes. The release engine, `bin/postretro-engine-release`, which every player payload carries, has none of them.

On Windows, the engine is `bin\postretro-engine.exe`. `bin/postretro-engine --help` lists every flag the engine takes and exits without opening a window.

## Launching from a bundle

Launch all three through `bin/postretro run`, from your project's root: the folder holding `postretro.toml`. `run` starts the authoring engine with your project's folders and passes these flags straight through. The bundle's root is itself a starter project; for a game in its own repository, call the bundle's tool by its path, as in `../postretro-sdk/bin/postretro run …` ([docs/external-projects.md](external-projects.md)).

```bash
bin/postretro run --headless runs/spawn.json
bin/postretro run --capture scenes/hall.json
bin/postretro run --observe-live 7777 content/base/maps/arena.prl
```

**Paths are relative to the folder you run from,** the project root, never to the JSON file. A runspec's or scene's `map` key and the level you hand `run` name the baked level the same way, mod folder included: `content/base/maps/arena.prl`. A headless run or a capture reads the mod from the map's path: the mod folder is the one two levels above the `.prl`, so keep levels in `<mod>/maps/`.

Bake the level first. `bin/postretro dist` bakes every level your mod declares; for one level, run `bin/prl-build` as [docs/external-projects.md](external-projects.md) shows.

A headless run's player is your mod's `player` entity, so the mod has to define one. With no `player` class the run still succeeds, but the document has no `player` and stderr warns `entity_class player not registered`.

`run` prints its own launch line to stderr, so `bin/postretro run --headless spec.json > out.json` leaves `out.json` pure JSON.

## Coordinates and angles

Every position in these files is in engine metres with y up, the frame the engine and scripts use. A TrenchBroom map is in map units with z up. To turn a map-unit point `(x, y, z)` into engine metres: engine x is −y × 0.0254, engine y is z × 0.0254 and engine z is −x × 0.0254.

Yaw 0 faces −z. Positive yaw turns toward −x. Positive pitch looks up.

---

## Headless runs

```bash
bin/postretro run --headless <runspec.json>
```

A headless run needs no window and no GPU, so it runs on a build server or over SSH. It loads the level, runs your mod's start script, spawns the level's entities, then advances the game a fixed number of ticks at 60 ticks a second, feeding the player the movement, aim and fire input the runspec scripts. When the last tick ends it prints one JSON document to stdout and exits.

The same runspec on the same level and mod prints the same bytes every time. Every object's keys print in sorted order, so you can diff two runs as text.

What a headless run does not do:

- It draws nothing and plays no sound.
- Trigger volumes never fire. Their entities are in the dump, but nothing evaluates them.
- It has no "use" input, so the player cannot press buttons or open doors that need use.
- Reactions named for a gameplay event, such as a jump or a weapon firing, never run, though `events` still lists movement, weapon, NPC and death events. It lists no mover events. `levelLoad` reactions, `npcEvents` and impact policies do run.
- Player events, the reactions a mod attaches with `players().on(...)`, never run.
- A reaction with a `wait` stops there: the steps after it never run.
- State crossings never fire, so a reaction that waits for a store value to cross a threshold does nothing.
- Commands that scripts send to the app never run: sounds, screen effects, opening a menu, loading a level, saving. Neither do the steps that change how factions treat each other: `setSentiment`, `adjustSentiment` and `setFriendlyFire`. `impact.target.adjustSentimentToward(...)` in an impact policy does run.
- A script cannot respawn a player, and cannot arm or disarm a teleporter. A teleporter still moves whoever walks into it, but its `on("teleport", …)` reactions never run.
- Level seams and ghost links do nothing: crossing a seam leads nowhere, nothing shows through a ghost link, and a script's commands to either have no effect.
- A mover's `auto_close_ms` does nothing. A `once` mover stays open, and so does any mover a script sends to its open end with `goToPathNode`. A `ping_pong` mover running on its own turns back after its `wait_ms`, or at once if that is 0.
- It never slows down an NPC that is out of every player's sight. In play, such an NPC with no target thinks twice a second; here it thinks on every tick, so it can act at a slightly different time.
- There is no HUD and no menu. To check a number the HUD shows, read it from `slots` (below).
- Animations of lights, fog volumes, emissive volumes and emitters never advance or finish, and a light on a mover does not follow it. The map's lights are entities, as in play: the dump lists them as the map or your scripts last set them.
- The player's `mesh` record does not list the weapon the player holds, which play mounts on the body. An NPC's does.

The document names the parts of play it skips, and the missing HUD and menus, under `out_of_frame` (below). The other limits are only listed here.

### Runspec

The runspec is a JSON file. Unknown keys are an error, so a typo fails loudly instead of being ignored.

```json
{
  "map": "content/base/maps/arena.prl",
  "ticks": 180,
  "commands": [
    { "tick": 0, "movement": { "wish_dir": [0.0, 1.0], "running": true } },
    { "tick": 60, "movement": { "jump_pressed": true } },
    { "tick": 61 }
  ],
  "dump": { "component": "health" }
}
```

| Key | Type | Default | Meaning |
|---|---|---|---|
| `map` | string | required | Path to the compiled `.prl`, absolute or relative to the folder the engine runs in. The folder two levels above the file is the mod folder: for `content/base/maps/arena.prl` it is `content/base`, whose start script runs. |
| `ticks` | integer | required | Game ticks to run, at 60 a second. At most 72000 (20 minutes). |
| `commands` | list | `[]` | The input timeline, below. |
| `dump` | object | all defaults | What the output document holds, below. |

#### Commands

Each entry takes effect on its `tick` (counted from 0) and holds until the next entry's tick. Ticks before the first entry get no input. List entries in strictly increasing `tick` order; a repeated or out-of-order tick is an error.

| Key | Type | Default | Meaning |
|---|---|---|---|
| `tick` | integer | required | The tick this entry starts on. |
| `movement` | object | no movement | Movement input, below. Any key left out is off. |
| `aim` | object | the last entry's aim | Where the player looks and shoots from, below. Unlike the other keys, aim carries over: an entry without `aim` keeps the most recent one. |
| `fire` | bool | `false` | Fire held. Going from `false` to `true` is a trigger press. |
| `reload` | bool | `false` | Reload requested on every tick of this entry. |

`movement` keys:

| Key | Type | Meaning |
|---|---|---|
| `wish_dir` | `[right, forward]` | Move direction relative to where the player faces. Each part is between −1 and 1: `[0, 1]` walks forward, `[-1, 0]` strafes left. |
| `jump_pressed` | bool | Jump. |
| `dash_pressed` | bool | Dash, if the mod's movement has one. |
| `running` | bool | Run instead of walk. |
| `crouch_intent` | bool | Crouch. |

`aim` keys:

| Key | Type | Meaning |
|---|---|---|
| `origin` | `[x, y, z]` | The world position shots start from. It is a fixed point, not an offset from the player: the engine does not move it as the player moves, so set it to the player's eye position yourself. |
| `direction` | `[x, y, z]` | The look and shot direction; it need not be unit length. A swimmer who moves forward follows it up or down. The player turns to face its horizontal heading. Straight up or down has none, so the player keeps the heading they had, or yaw 0 if no earlier aim gave one. |

Until an entry sets `aim`, the player faces yaw 0 and shoots from the world origin toward −z.

A command whose `tick` is at or past `ticks` never runs. The engine logs a warning for it, which you see only with `RUST_LOG=warn`.

#### Dump

| Key | Type | Default | Meaning |
|---|---|---|---|
| `component` | string | every component | Keep only this component kind. Names below. |
| `tag` | string | every entity | Keep only entities carrying this tag. |
| `entities` | list of integers | every entity | Keep only these entity ids, as the document prints them. |
| `cap` | integer | 1000 | Most records to print. The rest are counted in `truncated`. `0` prints none and counts them all. |
| `events` | bool | `true` | Include the per-tick event lists. |
| `slots` | bool | `true` | Include the state slots: your stores' values and the `player.*` values a HUD binds to. |
| `cell_visibility` | bool | `false` | Include the level's baked cell-to-cell visibility. |
| `cpu_timing`, `memory` | bool | `false` | Live channel only. A runspec that sets either is refused. |

The filters combine: `component` with `tag` keeps that component on entities with that tag.

Component names: `transform`, `light`, `billboard_emitter`, `sprite_visual`, `fog_volume`, `player_movement`, `weapon`, `descriptor_provenance`, `mesh`, `health`, `agent`, `brain`, `kinematic_mover`, `trigger_volume`, `ammo_reserve`, `spawner`, `entity_state`, `deferred_effect`, `inventory`, `touchable`, `projectile`, `hit_volume`, `map_ordinal`, `immersion`, `teleporter`, `projectile_trap`, `ghost_link`, `defense_layers`, `attack_pool`, `seam`, `status_presence`, `emissive_volume`.

### Output document

A successful run prints one JSON document to stdout and nothing else. An abridged example:

```json
{
  "entities": [
    {
      "component": { "kind": "health", "current": 100.0, "max": 100.0 },
      "entity": 3,
      "tags": ["boss"]
    }
  ],
  "events": [
    { "ai": [], "death": [], "movement": [], "tick": 0, "weapon": [] }
  ],
  "map": "content/base/maps/arena.prl",
  "out_of_frame": {
    "absent_headless": ["ui"],
    "present_not_dumped": ["collision_geometry", "mover_geometry", "hit_zones", "trigger_evaluation", "event_reactions", "player_events", "state_crossings", "reaction_waits", "system_commands", "player_respawns", "teleporter_commands", "level_seams", "ghost_links", "mover_auto_close", "effect_animation", "engine_slots"]
  },
  "player": { "entity": 1, "facing_yaw": 0.0, "health": { "current": 100.0, "max": 100.0 }, "position": [0.0, 0.9, 0.0] },
  "slots": { "player.ammo": null, "player.health": 100.0, "progression.xp": 25.0 },
  "ticks_run": 180,
  "truncated": 0
}
```

| Key | Meaning |
|---|---|
| `map` | The runspec's `map`, as written. |
| `ticks_run` | The runspec's `ticks`. |
| `entities` | One record per component, not per entity: with no `component` filter, an entity with five components gives five records. Records are grouped by component kind, in the order of the name list above, then by entity. Each has `entity` (the id), `tags`, and `component`, whose `kind` is the component name and whose other keys are that component's state. |
| `truncated` | Records left out by `cap`. Check it: a non-zero value means the list is short. |
| `events` | With `dump.events` on, one entry per tick, empty lists included: `tick`, then `movement`, `ai`, `weapon` and `death`, each a list of the event names that fired that tick. |
| `player` | The local player at the end of the run: `entity`, `position`, `facing_yaw` in radians, and `health` (`current`, `max`) when the player has health. Absent when no player spawned. |
| `cell_visibility` | With `dump.cell_visibility` on: `component_ids`, one reachability group per cell of the level (cells in different groups can never see each other), and `coupled_pairs`, the pairs of cells that can, each with `cell_a`, `cell_b`, `distance` and `aperture`. |
| `slots` | With `dump.slots` on: every slot in your mod's stores, and every `player.*` slot, by its full name, as it stands after the last tick. `null` means the slot holds no value, such as `player.ammo` with a weapon that uses none, or `player.weaponCooldownMs`, which only a co-op guest has. A slot kept per player shows the local player's value. |
| `out_of_frame` | What this document leaves out, so a missing thing is never mistaken for "there is none". `absent_headless` lists what does not exist in a headless run at all; `present_not_dumped` lists what exists but is not printed or not run. |

The names in `present_not_dumped` that are not self-explanatory: `trigger_evaluation`, `event_reactions`, `player_events`, `state_crossings`, `reaction_waits`, `system_commands`, `player_respawns`, `teleporter_commands`, `level_seams`, `ghost_links` and `mover_auto_close` are the parts of play a headless run skips (above). `effect_animation` is the animation of lights, fog volumes, emissive volumes and emitters, which stands still. `engine_slots` is every engine slot outside `player.*`, such as `screen.flash`, `options.*` and `session.*`. The engine does not keep those up to date in a headless run, so their values would mislead.

The document carries no schema name or version field.

An entity id is a packed number, stable for one run of one level. Read ids from one run's output before filtering a later run with `dump.entities`.

### Pool seeds

A trigger pool picks some of its members each time a level loads. A headless run arms every member of every pool unless you add `--pool-seed <n>`, an unsigned integer: then the pools pick as a windowed run would, the same way for the same seed every time. A value that isn't an unsigned integer is ignored with a warning, visible with `RUST_LOG=warn`, and the run arms every member.

### Exit status and errors

- **0** — the run finished. stdout holds the document.
- **1** — the run failed. stdout is empty, and stderr has one line starting `[Headless]` that names the problem.

The run fails before any tick when the runspec can't be read or parsed (the message names the bad key, or the line and column), `ticks` is over 72000, a `wish_dir` part is outside −1 to 1, an `aim.origin` is not a finite number, the command ticks are out of order, `component` names no component kind, the map file doesn't exist or won't load, or the mod's start script is missing or fails.

When the start script or `scripts-build` is missing, the message says where it belongs: the map must sit in a mod folder that has a start script, and `bin/scripts-build` must be beside the engine.

The engine's log goes to stderr, never stdout. It shows only errors unless you set `RUST_LOG`, for example `RUST_LOG=warn`.

### Example: does the player land on the floor?

`check-spawn.json`:

```json
{
  "map": "content/base/maps/arena.prl",
  "ticks": 120,
  "dump": { "component": "transform", "cap": 0, "events": false, "slots": false }
}
```

```bash
bin/postretro run --headless check-spawn.json > spawn.json
```

`cap: 0`, `events: false` and `slots: false` keep the document small: `spawn.json` holds just the player summary, so `player.position` is where the player stood after two seconds of doing nothing. Run it again after a rebuild and diff the two files.

---

## Frame capture

```bash
bin/postretro run --capture <scene.json>
```

A capture loads the level, renders one frame offscreen at the resolution you ask for, writes it to a PNG and exits. No window opens, but it needs a GPU.

A capture shows the level as authored, at the instant it loads. It runs no scripts and no game ticks:

- World geometry, baked lighting and probe lighting draw as in play.
- Movers and props draw at their rest pose, unless the scene moves a mover (`force_movers`).
- Animated lights show their state at time zero, unless the scene forces them (`force_active`).
- Dynamic lights, billboards and particles, and anything a script spawns, don't appear.
- The player, the viewmodel and the HUD don't appear.

On one machine the same scene gives the same PNG bytes every time, so you can compare a capture before and after a change. Another GPU rounds differently, so keep reference images per machine.

**A capture shows lighting once streaming has caught up.** Levels from the current `prl-build` stream their probe lighting as the player moves. A capture picks the same lighting the player's streaming would for that camera, but reads all of it before it draws, so it never shows the brief fallback a player can see while data arrives, and the same scene gives the same image every time. To see how streaming keeps up during play, fly a camera route ([camera-routes.md](camera-routes.md)). Leave `POSTRETRO_SH_STREAMING` unset; a capture refuses `async`.

### Capture scene

The scene is a JSON file. Unknown keys are an error.

```json
{
  "map": "content/base/maps/arena.prl",
  "camera": { "position": [0.0, 1.6, 4.0], "yaw_deg": 0.0, "pitch_deg": -10.0 },
  "resolution": [1280, 720],
  "output": "captures/arena-entry.png"
}
```

| Key | Type | Default | Meaning |
|---|---|---|---|
| `map` | string | required | Path to the compiled `.prl`, absolute or relative to the folder the engine runs in. |
| `camera` | object | required | Where the camera stands and looks, below. |
| `resolution` | `[width, height]` | required | Image size in pixels. Each side 1–8192. |
| `output` | string | required | Where the PNG goes. |
| `measurement` | object | none | Time repeated frames and write a report. See [Measurement](#measurement). |
| `force_active` | list | none | Animated lights to show lit. Each entry is `{ "tag": <string>, "radiance": [r, g, b] }`: every animated light carrying that `_tags` tag shows that linear radiance. Each channel 0–64. |
| `force_movers` | list | none | Movers to show partway along their path. Each entry is `{ "name": <string>, "t": <0–1> }`: the mover with that `name` rests at fraction `t` of its path's length, 0 at its first stop and 1 at its last. The pose moves its geometry, its shadows and, at 0, the seal it makes in the level, as in play. A name may appear once. |
| `reflection_quality` | string | `"high"` | Reflection tier, by the reflection quality option's names: `"off"`, `"low"`, `"medium"`, `"high"`, `"very_high"` or `"ultra"`. A capture reads no player options. |
| `surface_depth_range` | number | `1.0` | How far off [height maps](level_design.md#surface-depth-height-maps) keep their depth, as a multiple of each material's own fade distance: 0.25 to 10. With the player's Surface Depth on, it is 10. It changes nothing on textures with holes, which have no fade distance. Leaving it out renders at 1, not at the player's 10, so an image taken without the key still matches one taken before the key existed. |
| `reflection_style` | string | `"pixel"` | `"pixel"` or `"smooth"`. A capture reads no mod manifest, so this stands in for the mod's `render.reflections.style`. |
| `specular_style` | string | `"pixel"` | `"pixel"` or `"smooth"`, standing in for the mod's `render.specular.style`. |
| `ghost_styles` | list | none | Stands in for the mod's ghost styles: entries of `{ "name", "tint": [r, g, b], "opacity", "saturation" }`, every key but `name` optional. Without it, every ghost link shows the default style. A link naming a style the list lacks shows the default and logs a warning. |
| `model_glow` | object | none | Stands in for a script's [`glow`](scripting-reference.md#model-glow), on every placed prop: `{ "strength": [..], "period_ms", "color": [r, g, b], "time_ms" }`. `strength` lists samples spread over a looping period, and one sample holds steady. `period_ms` defaults to 1000, `color` to white and `time_ms`, how long the glow has run, to 0. Each prop runs out of step with the next, as in play. The photosensitivity limiter doesn't apply. |
| `ghost_transparency` | string | `"blend"` | `"blend"` or `"dither"`, standing in for the mod's `render.ghosts`. |

`camera` keys:

| Key | Type | Default | Meaning |
|---|---|---|---|
| `position` | `[x, y, z]` | required | Eye position in engine metres. |
| `yaw_deg` | number | required | Yaw in degrees. |
| `pitch_deg` | number | required | Pitch in degrees, −89 to 89. |
| `fov_deg` | number | 100 | Horizontal field of view in degrees, 60–130. |

The capture renders at the requested size with no render-resolution scaling, so captures from different machines match in size and framing. The image is RGBA8 sRGB after tonemapping and bloom; screen effects that come from play, such as damage flashes, are absent.

#### Engine-diagnostic keys

The scene also takes keys the engine's developers use to test lighting and streaming. They change what the capture measures in ways that don't match play, so leave them out unless you are chasing a specific rendering question:

| Key | What it does |
|---|---|
| `light_term_mask` | An integer bit mask of the lighting terms to keep: 1 ambient floor, 2 static probe lighting, 4 animated probe lighting, 8 static baked direct, 16 animated baked direct, 32 dynamic direct, 64 specular, 256 surface depth ambient occlusion. Other bits are an error. Leave it out to keep every term. |
| `force_promotion` | Entries of `{ "tag", "weight": <0–1> }` that pin how far a tagged shadow-casting light has faded into its shadowed form. Fails when a tagged light holds no shadow slot. |
| `force_full_resident_sh_compose` | `true` composes probe lighting as if the whole level were loaded at once. |
| `force_missing_lightmap_blocks` | Lightmap block numbers to hold unloaded, to see what a streaming miss looks like. |
| `lightmap_pool_layers`, `mask_pool_layers` | The starting size, in layers, of the streamed lightmap and shadow-mask pools. At least 1. |
| `reflection_march` | Overrides on the screen-space reflection preset: `fraction` (0–1, above 0), `steps` (1–4096), `divisor` (at least 1), `thickness` (metres, at least 0). Ignored, with a warning, at `off` and `low`. |
| `planar_reflection` | Overrides on the planar mirror preset: `scale` (0.25, 0.5 or 1), `d` and `r` (metres 1–100, or `null` for unlimited), `band_d` and `band_r` (metres 0.1–16), `crop` (default `true`). Planar reflections run only at `very_high` and `ultra`; below that it is ignored with a warning. |

The three lightmap keys need a level whose lightmap streams; on one that doesn't, the capture fails and says so.

### Output files

The PNG is written only after the frame renders, so a failed capture never leaves a partial or stale-looking image. If the file exists it is replaced.

The capture refuses to start when:

- the output's folder doesn't exist or can't be written; neither the engine nor anything else creates it
- the output path names something that isn't a regular file
- the output path is the map or the scene file itself
- with `measurement`, the report path is the map, the scene file or the PNG

### Measurement

```json
"measurement": { "report": "captures/arena-entry.measure.json", "warmup_frames": 60, "sample_frames": 600 }
```

| Key | Type | Meaning |
|---|---|---|
| `report` | string | Where the report goes. The same folder rules as `output` apply. |
| `warmup_frames` | integer | Frames to render first and discard, 1–10000. |
| `sample_frames` | integer | Frames to time, 1–100000. |

Each frame advances the level's animation by 1/60 second, still with no scripts or game ticks, so animated lights move. The PNG shows the level at the animation time after the last sample. The PNG is written first and the report after it, so a run that fails never leaves a new report beside an old image.

The report is JSON with the schema `postretro.capture.measurement.v3`. Its keys:

| Key | Meaning |
|---|---|
| `schema` | `postretro.capture.measurement.v3`. |
| `revision` | The commit of the git repository the command ran in, or `null` outside one. It names your repository's commit, not the engine's. |
| `map` | `path` as the scene gave it, and the file's size in `bytes`. |
| `capture` | `output`, `resolution`, `camera` (with `fov_deg` filled in), `force_full_resident_sh_compose`, and `animation_time_seconds`, the animation time the PNG shows. |
| `workload` | `warmup_frames` and `sample_frames`. |
| `adapter` | The GPU: `name`, `backend`, `device_type`. |
| `cpu_completion` | Wall time per sample frame, from start to the GPU finishing it: `samples_ms` (every sample), `median_ms`, `p95_ms`, plus the fixed `unit`, `strategy` and `cadence` that say how it was measured. |
| `gpu_timing` | Per-pass GPU times. `availability` is `available` with `windows` of per-pass averages, or says why there are none: `not-requested` (set `POSTRETRO_GPU_TIMING=1`), `unsupported` (the GPU has no timestamp queries), or `not-yet-windowed` (too few sample frames to close a window). |
| `cpu_stages` | The renderer's CPU stage times over complete 120-frame windows, in the same `availability` form. Set `POSTRETRO_CPU_TIMING=1` to fill it. |
| `renderer_accounted_sh`, `renderer_accounted_lightmap`, `renderer_accounted_reflection_probes`, `lightmap_streaming`, `planar_reflection`, `memory` | What the renderer held for this view: probe lighting, lightmaps and reflection probes it loaded, the planar mirror (only at `very_high` and `ultra`), and the device's memory after the samples. A section the run has nothing for is left out. |

A report never shows a missing time as zero: absent figures are named absent, and a pass that was never sampled has `average_ms` `null`.

The authoring engine is a debug build, so its times run far slower than a shipped game's. Use measurement to compare two captures on the same machine with the same engine, not to judge real frame cost. See "Timing figures need a measurement build" in [docs/camera-routes.md](camera-routes.md).

### Exit status and errors

- **0** — the PNG (and the report, with `measurement`) was written.
- **1** — the capture failed. stderr has one line starting `[Capture]` that names the problem. A capture that fails while checking its scene, loading or rendering writes nothing.

A capture prints nothing to stdout. Scene errors name the key and the allowed range, for example `invalid capture scene: pitch_deg must be between -89 and 89, got 95`. A capture also fails when a mover named in `force_movers` doesn't exist, a tag in `force_promotion` matches no suitable light, or a prop's model can't load.

### Example: a before-and-after still

`hall.json`:

```json
{
  "map": "content/base/maps/arena.prl",
  "camera": { "position": [2.5, 1.6, -8.0], "yaw_deg": 90.0, "pitch_deg": 0.0, "fov_deg": 90.0 },
  "resolution": [960, 540],
  "output": "captures/hall-before.png",
  "force_movers": [{ "name": "hall_door", "t": 1.0 }]
}
```

```bash
mkdir captures
bin/postretro run --capture hall.json
```

This shows the hall with its door fully open. Change the light, rebuild the level, set `output` to `captures/hall-after.png` and capture again.

---

## Live channel

```bash
bin/postretro run --observe-live <PORT> <other launch flags>
```

`--observe-live` adds a read-only TCP port to an ordinary windowed run. You play, or a camera route plays, while a script reads the world's state and the engine's event stream. It changes nothing in the game.

The port listens on `127.0.0.1` only, so only programs on the same machine can connect. `PORT` is 1–65535. If the port is missing or invalid, the engine runs without the channel and logs a warning, visible only with `RUST_LOG=warn`. If the port is taken, it logs an error and runs without the channel.

### Framing

Every message in either direction is one frame: a 4-byte length, an unsigned little-endian integer, then that many bytes of UTF-8 JSON. A request body may be at most 64 KiB; a larger one closes the connection. Replies have no size limit.

### Connecting

On connect, before you send anything, the engine sends a hello frame:

```json
{"protocol":2,"map":"path:maps/arena.prl","engine":"<engine version>","run":"<run id>"}
```

| Key | Meaning |
|---|---|
| `protocol` | The channel's protocol version, currently 2. |
| `map` | The level the engine was launched with, as `path:` and its path in the mod folder, or empty when it started at the frontend. It is not updated when the level changes; read the current level from a `dump`. |
| `engine` | The engine's version. |
| `run` | The id of this engine run. `events` replies name it too, so a client can tell a restarted engine from its own mistake. |

Then send a request frame and read its reply frame, one at a time. The engine serves one connection at a time: while you stay connected, another client waits. Connect, ask, and disconnect between polls.

If the game doesn't reach its next frame within 5 seconds of a `dump` request, the engine closes the connection with no reply. Reconnect and ask again.

### `dump`

```json
{"verb":"dump","spec":{"component":"health","tag":"boss"}}
```

`spec` is the runspec's `dump` object, with the same keys and defaults; leave it out for the defaults. It also takes two keys a headless run refuses:

| Key | Type | Default | Meaning |
|---|---|---|---|
| `cpu_timing` | bool | `false` | Add `cpu_timing`: the latest complete window of CPU stage times. |
| `memory` | bool | `false` | Fill `memory` with a snapshot of the engine's memory, the same snapshot a camera-route report's memory windows carry. Reading it changes no peak. |

The engine answers at the start of its next frame, before game logic runs. The reply's keys print in sorted order:

```json
{"dump":{ ... },"status":"ok"}
```

`dump` is the headless output document, with these differences:

- `map` names the running level: `path:` and the map's path inside the mod folder, such as `path:maps/arena.prl`, or the level's catalog id.
- `ticks_run` is always 0, and `events` is always empty; read events with the `events` verb.
- `slots` is never present, whatever `spec.slots` says.
- `out_of_frame` describes the live game: `absent_headless` is empty, and `present_not_dumped` lists `collision_geometry`, `mover_geometry`, `hit_zones`, `events`, `slots` and `ui`.
- `player.facing_yaw` is the camera's yaw, in radians.
- `memory` is always present. Without `spec.memory` it reads `{"availability":"not-requested","reason":"dump-memory-unset"}`. With it, `availability` is `available`, `level` is `installed` or `no-level`, and `snapshot` holds the figures. `unavailable` means there was no renderer to read.
- `cpu_timing` is present only when asked. Its `availability` is `available` with a `window`, `not-requested` without `POSTRETRO_CPU_TIMING=1` in the engine's environment, or `not-yet-windowed` before the first window closes.

With no level loaded, at a menu, `map` is empty and `entities` is empty, but `memory` still answers.

A bad request returns `{"message":"<what was wrong>","status":"error"}`: malformed JSON, an unknown verb, an unknown key in `spec`, or an unknown component name.

### `events`

```json
{"verb":"events","since":0,"max":200,"kinds":["load_phases","log"]}
```

`events` pages through the engine's telemetry: the same events `POSTRETRO_TELEMETRY` writes to a file, kept in a bounded buffer in memory when the engine runs with `--observe-live`. It answers even while the game's frame loop is stalled.

| Key | Type | Meaning |
|---|---|---|
| `since` | integer | Return events from this sequence number on. Start at 0. |
| `max` | integer | Most events to return. |
| `kinds` | list of strings | Optional. Only these kinds. Leave it out for every kind. |

Event kinds: `run_start`, `producer_state`, `run_end`, `log`, `boot_phases`, `mod_phases`, `load_phases`, `unload`, `geometry_install`, `sh_streaming_window`, `lightmap_streaming_window`, `cpu_timing_window`, `gpu_timing_window`, `bake_stage`, `bake_summary`, `playback_window`, `playback_memory_window`. Unknown keys in the request are ignored.

The reply:

```json
{"status":"ok","events":[ ... ],"next":214,"head":214,"oldest":0,"dropped":0,"run":"<run id>"}
```

| Key | Meaning |
|---|---|
| `events` | The events, oldest first. Each is one telemetry record: `v`, `run`, `seq`, `t_ms`, `source`, `level`, `kind` and `payload`. |
| `next` | Send this as `since` next time. Events of kinds you filtered out still advance it. |
| `head` | The sequence number the next event will take. |
| `oldest` | The oldest sequence number from which nothing has been dropped. If your `since` is below it, you missed events. |
| `dropped` | How many events the buffer has dropped to stay within its size. |
| `run` | The engine run these events belong to. |

The buffer holds about 4096 events and 2048 log lines. The run's opening record, the latest state of each producer, and the latest of each loading event (`boot_phases`, `mod_phases`, `load_phases`, `unload`, `geometry_install`) are always kept, so a client that connects late still sees the last load. `log` events carry the engine's log lines at the level `RUST_LOG` lets through.

An error reply names the run and `head`, when it can:

```json
{"status":"error","message":"since 900 is beyond head 214 of run <run id>","run":"<run id>","head":214}
```

It also errors on an unknown kind and on a malformed request.

### Example: poll the player's health

A short Python client:

```python
import json, socket, struct

def read_exact(sock, size):
    data = b""
    while len(data) < size:
        chunk = sock.recv(size - len(data))
        if not chunk:
            raise ConnectionError("engine closed the connection")
        data += chunk
    return data

def frame(sock):
    (length,) = struct.unpack("<I", read_exact(sock, 4))
    return json.loads(read_exact(sock, length))

def ask(port, request):
    with socket.create_connection(("127.0.0.1", port)) as sock:
        hello = frame(sock)
        body = json.dumps(request).encode()
        sock.sendall(struct.pack("<I", len(body)) + body)
        return hello, frame(sock)

hello, reply = ask(7777, {"verb": "dump", "spec": {"cap": 0, "events": False}})
print(reply["dump"]["map"], reply["dump"].get("player"))
```

Launch the engine with `--observe-live 7777` and a level, then run the script. It connects, reads the hello, sends one `dump`, prints the level and the player summary, and disconnects.
