# Agent runs: headless runs, frame capture and the live channel

The SDK's authoring engine, `bin/postretro-engine`, has four modes built for scripts and coding agents rather than for a person at the keyboard:

| Mode | Flag | What it does |
|---|---|---|
| Headless run | `--headless <runspec.json>` | Loads a level with no window, plays a fixed number of game ticks with the input you script, prints the world's state as JSON, and exits. It needs no GPU, unless the runspec also asks for pictures or a video of the run; a [software driver](#machines-without-a-gpu) serves for those too. |
| Frame capture | `--capture <scene.json>` | Renders one frame of a level as authored, offscreen from a camera you place, writes it to a PNG, and exits. It can also time repeated frames and write a measurement report. |
| Scripted play | `--play-input <file.json>` | Plays the game in its window with the input you script, across seams and level changes, and exits. It can also write what every frame cost. |
| Live channel | `--observe-live <PORT>` | Opens a local TCP port on an ordinary windowed run, so a script can read the world's state and the engine's event stream while you play. |

Use them to check your own maps: does the player spawn on the floor, does the enemy reach the player, does the new light reach the corridor, did the last rebuild change what the room looks like.

To see a moment of play, such as an enemy mid-attack or a door half open, give a headless run a [`capture` section](#captures). To see how it moves, have that section record a [video](#video) or a contact sheet of one. To see the level itself, use frame capture.

Only the authoring engine has these modes. The release engine, `bin/postretro-engine-release`, which every player payload carries, has none of them.

On Windows, the engine is `bin\postretro-engine.exe`. `bin/postretro-engine --help` lists every flag the engine takes and exits without opening a window.

## Launching from a bundle

Launch all four through `bin/postretro run`, from your project's root: the folder holding `postretro.toml`. `run` starts the authoring engine with your project's folders and passes these flags straight through. The bundle's root is itself a starter project; for a game in its own repository, call the bundle's tool by its path, as in `../postretro-sdk/bin/postretro run …` ([docs/external-projects.md](external-projects.md)).

```bash
bin/postretro run --headless runs/spawn.json
bin/postretro run --capture scenes/hall.json
bin/postretro run content/base/maps/arena.prl --play-input runs/walk.json
bin/postretro run --observe-live 7777 content/base/maps/arena.prl
```

**Paths are relative to the folder you run from,** the project root, never to the JSON file. A runspec's or scene's `map` key and the level you hand `run` name the baked level the same way, mod folder included: `content/base/maps/arena.prl`. A headless run or a capture reads the mod from the map's path: the mod folder is the one two levels above the `.prl`, so keep levels in `<mod>/maps/`.

Bake the level first. `bin/postretro dist` bakes every level your mod declares; for one level, run `bin/prl-build` as [docs/external-projects.md](external-projects.md) shows.

A headless run's player is your mod's `player` entity, so the mod has to define one. With no `player` class the run still succeeds, but the document has no `player` and stderr warns `entity_class player not registered`; only a capture or video of the player's view, or a [`continuous`](#modes) run of stills, whatever it captures, needs one.

`run` prints its own launch line to stderr, so `bin/postretro run --headless spec.json > out.json` leaves `out.json` pure JSON.

## Coordinates and angles

Every position in these files is in engine metres with y up, the frame the engine and scripts use. A TrenchBroom map is in map units with z up. To turn a map-unit point `(x, y, z)` into engine metres: engine x is −y × 0.0254, engine y is z × 0.0254 and engine z is −x × 0.0254.

Yaw 0 faces −z. Positive yaw turns toward −x. Positive pitch looks up.

---

## Headless runs

```bash
bin/postretro run --headless <runspec.json>
```

A headless run opens no window. Without a `capture` section it needs no GPU either, so it runs on a build server or over SSH. It loads the level, runs your mod's start script, spawns the level's entities, then advances the game a fixed number of ticks at 60 ticks a second, feeding the player the movement, aim, fire, weapon-slot and quick-melee input the runspec scripts. When the last tick ends it prints one JSON document to stdout and exits. With a `capture` section it also writes PNGs at the ticks you name, or a video: see [Captures](#captures) and [Video](#video).

The same runspec on the same level and mod prints the same bytes every time. Every object's keys print in sorted order, so you can diff two runs as text.

What a headless run does not do:

- It plays no sound, and it draws nothing unless the runspec has a `capture` section.
- Trigger volumes never fire. Their entities are in the dump, but nothing evaluates them.
- It has no "use" input, so the player cannot press buttons or open doors that need use. [Scripted play](#scripted-play) has one.
- Reactions named for a gameplay event, such as a jump or a weapon firing, never run, though `events` still lists movement, weapon, NPC and death events. It lists no mover events. `levelLoad` reactions, `npcEvents` and impact policies do run.
- Player events, the reactions a mod attaches with `players().on(...)`, never run.
- A reaction with a `wait` stops there: the steps after it never run.
- State crossings never fire, so a reaction that waits for a store value to cross a threshold does nothing.
- Commands that scripts send to the app never run: sounds, screen effects, opening a menu, loading a level, saving. Neither do the steps that change how factions treat each other: `setSentiment`, `adjustSentiment` and `setFriendlyFire`. `impact.target.adjustSentimentToward(...)` in an impact policy does run.
- A script cannot respawn a player, and cannot arm or disarm a teleporter. A teleporter still moves whoever walks into it, but its `on("teleport", …)` reactions never run.
- Level seams do nothing: crossing one leads nowhere, and a script's commands to one have no effect.
- A mover's `auto_close_ms` does nothing. A `once` mover stays open, and so does any mover a script sends to its open end with `goToPathNode`. A `ping_pong` mover running on its own turns back after its `wait_ms`, or at once if that is 0.
- A rotating mover carries the player but does not turn them. In play it turns their view too.
- It never slows down an NPC that is out of every player's sight. In play, such an NPC with no target thinks twice a second; here it thinks on every tick, so it can act at a slightly different time.
- There is no HUD and no menu. To check a number the HUD shows, read it from `slots` (below).

Three more things stand still in a run without a `capture` section, and play in one that has it:

- Animations of lights, fog volumes, emissive volumes and emitters never advance or finish, and a light on a mover does not follow it. The map's lights are entities, as in play: the dump lists them as the map or your scripts last set them.
- Ghost links do nothing: nothing shows through one, and a script's commands to one have no effect.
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
| `capture` | object | none | PNGs to write during the run, or a video of it. See [Captures](#captures) and [Video](#video). |

#### Commands

Each entry takes effect on its `tick` (counted from 0) and holds until the next entry's tick, but for `aim` and `select_slot`, which act on that one tick. Ticks before the first entry get no input. List entries in strictly increasing `tick` order; a repeated or out-of-order tick is an error.

| Key | Type | Default | Meaning |
|---|---|---|---|
| `tick` | integer | required | The tick this entry starts on. |
| `movement` | object | no movement | Movement input, below. Any key left out is off. |
| `aim` | object | the way they face | Turns the player to look and shoot along a direction, below. An entry without `aim` leaves the player facing as they were. |
| `fire` | bool | `false` | Fire held. Going from `false` to `true` is a trigger press. |
| `alt_fire` | bool | `false` | Alt-fire held, as `fire` is. It works the weapon's secondary action, or changes its mode where alt-fire does that. |
| `reload` | bool | `false` | Reload requested on every tick of this entry. |
| `select_slot` | integer | none | Switches to the weapon in this slot, 1–10, as its number key does (the 0 key is slot 10). Below. |
| `quick_melee` | bool | `false` | Quick melee held, as `fire` is. Below. |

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
| `yaw_deg` | number | Heading in degrees, any finite value: 0 faces −z, 90 faces −x. |
| `pitch_deg` | number | Degrees above the horizon, −89 to 89. A swimmer who moves forward follows it up or down. |

Give both. They are the same angles a capture's [`camera`](#capture-scene) takes.

The player starts facing the way their spawn does, looking level, and keeps that facing until an entry sets an `aim`. An aim is absolute, wherever the player faced before. A teleporter that turns the player turns them from the way they face, and they keep the turned facing until the next entry with an `aim`. As in play, a player whose life state sets `look: false` does not turn: an `aim` on such a tick is lost.

Shots start where they do in play: from the player's eye on that tick, wherever the player has moved to, along the way they face. A projectile whose weapon has a `muzzleOffset` starts at the muzzle and meets the crosshair. To hit something, work out the angles from the player's eye to it.

`select_slot` is a key press on the entry's own `tick`, however long the entry holds. The weapon is ready after the lower and raise times it takes in play. An empty slot, or the slot already in hand, changes nothing, and a pickup that fills the slot later is not switched to. In a mod whose number keys only move the selection (`commitOnDirectSelect: false`), it still switches. As in play, the press is lost when the player's life state forbids switching, or during a reload where the mod or the weapon sets `blockDuringReload`.

`fire`, `alt_fire` and `quick_melee` are let go of on the tick of the first later entry that leaves them out. That entry is what lets a [charge](scripting-reference.md#what-interrupts-a-charge) go, and what makes the next one with the key a new press. As in play, one tick takes one press: of keys that first go down together, `quick_melee` before `alt_fire` before `fire`.

`quick_melee` swings what the weapon in hand names as its `quickMelee`, or else what the player's `inventory.quickMelee` names, and needs no binding in the mod's `input` block. As in play, a press that comes while the player may not swing does nothing. See [Quick melee](scripting-reference.md#quick-melee).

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
| `strikes` | bool | `true` | Include the timing of every strike your weapons and enemies swing. |
| `cell_visibility` | bool | `false` | Include the level's baked cell-to-cell visibility. |
| `cpu_timing`, `memory`, `transition` | bool | `false` | Live channel only. A runspec that sets one is refused. |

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
  "strikes": [
    { "action": "primary", "chain_ms": [260, 650], "clip": "slash", "length_ms": 400, "mode": null, "owner": "blade", "source": "clip", "step": 0, "strike": "slash", "window_ms": [120, 200] }
  ],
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
| `player` | The local player at the end of the run: `entity`, `position`, `facing_yaw`, and `health` (`current`, `max`) when the player has health. `facing_yaw` is the way the player faces, in radians: the spawn's facing or the last `aim`, plus any teleporter's turn since, so it can pass a full turn. Absent when no player spawned. |
| `cell_visibility` | With `dump.cell_visibility` on: `component_ids`, one reachability group per cell of the level (cells in different groups can never see each other), and `coupled_pairs`, the pairs of cells that can, each with `cell_a`, `cell_b`, `distance` and `aperture`. |
| `slots` | With `dump.slots` on: every slot in your mod's stores, and every `player.*` slot, by its full name, as it stands after the last tick. `null` means the slot holds no value, such as `player.ammo` with a weapon that uses none, or `player.weaponCooldownMs`, which only a co-op guest has. A slot kept per player shows the local player's value. |
| `strikes` | With `dump.strikes` on: one row per strike of each weapon and each enemy attack the level uses. [Below](#strikes). |
| `capture` | `true` when the run had a `capture` section. Absent otherwise. |
| `out_of_frame` | What this document leaves out, so a missing thing is never mistaken for "there is none". `absent_headless` lists what does not exist in a headless run at all; `present_not_dumped` lists what exists but is not printed or not run. |

The names in `present_not_dumped` that are not self-explanatory: `trigger_evaluation`, `event_reactions`, `player_events`, `state_crossings`, `reaction_waits`, `system_commands`, `player_respawns`, `teleporter_commands`, `level_seams`, `ghost_links` and `mover_auto_close` are the parts of play a headless run skips (above). `effect_animation` is the animation of lights, fog volumes, emissive volumes and emitters, which stands still. A run with a `capture` section plays `ghost_links` and `effect_animation`, so its document leaves those two out of the list; everything else it lists is still skipped. `engine_slots` is every engine slot outside `player.*`, such as `screen.flash`, `options.*` and `session.*`. The engine does not keep those up to date in a headless run, so their values would mislead.

#### Strikes

A clip can decide when a strike hits, so an edit to a clip changes your game's balance. The `strikes` rows show what each strike came out as. Compare them before and after an edit. All times are whole milliseconds from the start of the swing, at an attack speed of 1.

| Key | Meaning |
|---|---|
| `owner` | The weapon's `canonicalName`. For an enemy's own strike, `<archetype>:<attack>`, as `brute:slam`. |
| `mode` | The attack mode whose own action lists the strike, or `null` for the weapon's action. |
| `action` | `primary` or `secondary`. |
| `step` | The strike's place in the action, from 0. For an enemy attack that hits at several clip events, one row for each, counted in the clip's order. |
| `strike` | The strike's name. |
| `length_ms` | How long the swing lasts. |
| `window_ms` | `[start, end]`: when it hits. An enemy attack's next clip event ends both this and the swing. For a release with a `repeat`, these are the last pass's numbers: on an earlier pass, the next pass's first event ends the last event's window too. |
| `chain_ms` | `[start, end]`: when a press goes on to the next strike. `null` on an action's last strike. |
| `clip` | The clip that times the strike, or that its `view` names. `null` when there is none, or when the weapon has no `viewmodel`. |
| `source` | What timed it, below. |

| `source` | Meaning |
|---|---|
| `clip` | A span in a clip: the view clip's `hit` for a weapon, the release clip's event for an enemy. |
| `ms` | The numbers in your script. The strike names no clip, or its weapon has no `viewmodel`. |
| `ms_clip_lacks_hit` | The numbers in your script, because the view clip has no `hit` span. With no numbers, the clip's own length, hitting as it starts. |
| `ms_clip_missing` | The numbers in your script, because the viewmodel has no clip of that name, or no skin for one to move. |

An enemy attack reads `ms` at an event that is a point in the clip. An event the clip lacks has no row. An attack has a single `ms` row when its clip has none of its events, or when the level loads no model for that enemy. To see its clip's timing, run a level the enemy is in. Every mod has the SDK's `fists`, so its row is always there. See [What times a swing](scripting-reference.md#what-times-a-swing).

The document carries no schema name or version field.

An entity id is a packed number, stable for one run of one level. Read ids from one run's output before filtering a later run with `dump.entities`.

### Pool seeds

A trigger pool picks some of its members each time a level loads. A headless run arms every member of every pool unless you add `--pool-seed <n>`, an unsigned integer: then the pools pick as a windowed run would, the same way for the same seed every time. A value that isn't an unsigned integer is ignored with a warning, visible with `RUST_LOG=warn`, and the run arms every member.

### Captures

A runspec with a `capture` section draws the run as it plays and writes a PNG at each tick you name, or records it as a [video](#video). The simulation, the commands and the document work as in any headless run. It needs a GPU or a [software driver](#machines-without-a-gpu), and still opens no window.

```json
{
  "map": "content/base/maps/arena.prl",
  "ticks": 120,
  "commands": [
    { "tick": 0, "movement": { "wish_dir": [0.0, 1.0] } },
    { "tick": 60, "aim": { "yaw_deg": 45.0, "pitch_deg": 0.0 }, "fire": true }
  ],
  "dump": { "component": "health" },
  "capture": {
    "frames": [
      { "tick": 0, "output": "captures/arena-start.png", "resolution": [1280, 720] },
      { "tick": 61, "output": "captures/arena-shot.png", "resolution": [1280, 720], "viewmodel": true },
      {
        "tick": 120,
        "output": "captures/arena-above.png",
        "resolution": [1280, 720],
        "camera": { "position": [0.0, 6.0, 4.0], "yaw_deg": 0.0, "pitch_deg": -45.0 }
      }
    ]
  }
}
```

Save it as `runs/arena-shots.json`, then run it from the project root:

```bash
mkdir captures
bin/postretro run --headless runs/arena-shots.json > arena-shots.out.json
```

It writes three PNGs and the document: the player's view of the level as it starts, the player's view just after turning and firing, with the weapon in it, and the arena from above two seconds in.

`capture` keys:

| Key | Type | Default | Meaning |
|---|---|---|---|
| `frames` | list | required without `video` | The captures, below. At least one, in `tick` order. Several may share a tick. |
| `video` | object | none | One video of the run, in place of `frames`; naming both is an error. See [Video](#video). |
| `mode` | string | `"isolated"`; `"continuous"` with `video` | `"isolated"` or `"continuous"`. See [Modes](#modes). A video can't be isolated. |
| `residency` | string | `"settled"` | `"settled"` or `"streamed"`. Only in a continuous run, which a video always is; naming it in an isolated run is an error. |
| `reflection_quality` | string | `"high"` | Reflection tier for the whole run, as in a [capture scene](#capture-scene). Planar mirrors need `"very_high"` or `"ultra"`. |

`frames` entries:

| Key | Type | Default | Meaning |
|---|---|---|---|
| `tick` | integer | required | How many ticks have run when the picture is taken: 0 to `ticks`. |
| `output` | string | required | Where the PNG goes. Each entry needs its own file. |
| `resolution` | `[width, height]` | required | Image size in pixels. Each side 1–8192. |
| `camera` | object | the player's view | A camera you place, with the same keys, units and limits as a capture scene's [`camera`](#capture-scene). |
| `viewmodel` | bool | `false` | Draw the first-person weapon. Only in the player's view: `true` beside `camera` is an error. |

Frame capture's other scene keys, such as `force_movers` or `measurement`, are errors here. Move things with commands and scripts instead.

#### Which moment a capture shows

A capture at tick N shows the state after N ticks have run. Tick 0 is the level as it starts, before any tick, with no particles yet. Tick `ticks` is the state the document prints. A command on tick N shows from tick N + 1, so to see where the player looks after an `aim` on tick 60, capture tick 61.

#### Where a capture looks from

Without `camera`, a capture looks from the player's eye, the way the player looks, with the game's default field of view. It leaves out view bob, roll, sway and shake.

The view faces the way the spawn does until an `aim` turns the player. A teleporter that turns them turns the view, which stays turned until the next `aim`.

The player's view needs a player: with none, the run fails and tells you to give the capture a `camera`.

With `viewmodel`, the held weapon draws where its author placed it, with the player's `arms` on it if it has grips for them. It plays its `clips` as in play, at the time they have reached on that tick. Where it has no clip, lowering, raising, a reload dip and a quick-melee dip move it as in play; look lag, kicks and idle drift don't. With no weapon in hand, `viewmodel` changes nothing.

#### What a capture run draws and plays

Each picture shows the world as play draws it: dynamic lights, particles, fog, ghosts, movers and animated characters where they are at that tick. The HUD, menus and screen effects never appear.

It uses your mod's `render` look and every player option at its default, whatever options this machine has saved. The flash limiter is on, as it is for players by default.

To draw play, the run also plays the three things listed above that a run without captures leaves still. Everything else on that list stays skipped: trigger volumes, a reaction's steps after a `wait`, state crossings, player events, level seams and the rest.

Because lights, fog and emitters animate and settle, the held weapon hangs on the player's body, and characters' feet follow the movers they ride, a capture run's document can differ from the same runspec's document without `capture`. Compare capture runs with capture runs. Among those, the document never depends on the mode, on what, when and from where you capture, or on how far a video slows the run.

#### Modes

| `mode` | `residency` | Use it to | Same PNG bytes every run |
|---|---|---|---|
| `isolated` | – | Check how one moment looks, or compare it before and after a change. | Yes |
| `continuous` | `settled` | See what builds up from frame to frame in play, such as a shadow fading in as its light comes near. | Yes |
| `continuous` | `streamed` | Look at how a level streams, or capture one too large to settle view by view. | No |

**Isolated** draws nothing between captures. Each picture is the one a run with only that capture would give: lights that cast shadows show them in full, never part-faded, and all the streamed lighting and reflections the view needs are loaded first. Each capture picks its own `resolution`.

**Continuous** draws every tick from the player's view, as play does, so what a picture shows depends on the ticks before it. Three rules follow for `frames`; a [video](#video) has its own:

- The run needs a player for its whole length. Without one it fails and names the mode.
- Every capture has the same `resolution`, and captures of the player's view on one tick agree on `viewmodel`.
- A capture with a `camera` is an extra picture on its tick. It leaves the player's view of that tick alone, but it can affect later ticks, as looking there would.

**Settled** loads what each new view needs before drawing it. **Streamed** loads the first view in full, as play does behind the loading screen, then streams as play does, so a later capture can show the brief fallback a player sees while data arrives. If nothing more arrives for 10 seconds while the first view loads, the run logs a warning, visible with `RUST_LOG=warn`, and goes on, as play does; what is missing draws as that same fallback. Look at streamed captures; don't diff them.

"Same bytes" means on one machine with one GPU. Another GPU rounds differently, so keep reference images per machine. The document is the same every time in every mode.

The runspec alone decides how the level streams. If `POSTRETRO_SH_STREAMING`, `POSTRETRO_LIGHTMAP_STREAMING`, `POSTRETRO_REFLECTION_PROBE_STREAMING` or `POSTRETRO_PLAY_DRAIN_CAP_MIB` is set, the run ignores it and logs one warning for each, visible with `RUST_LOG=warn`.

#### Where the PNGs go

`output` is relative to the folder you run from, like `map`, never to the runspec: `runs/arena-shots.json` above writes to `captures/` in the project root. An existing file is replaced. A video's `output` and `sheet` follow the same rules.

The run checks every output before it loads the level, and refuses to start when:

- an output's folder doesn't exist or can't be written; the engine never creates one
- an output names a folder, or something else that isn't a regular file
- an output is the map or the runspec
- two outputs are one file, however they are spelled; on macOS and Windows, names that differ only in case count as one file

### Video

A `capture` section with `video` in place of `frames` records a span of the run at 60 frames a second, one frame a tick: as an MP4 to watch, as a contact sheet, or as both. The contact sheet is one PNG of labelled stills from the video, for an agent or a report that can read a picture and not a film. One run records one video, without sound. It needs a GPU or a [software driver](#machines-without-a-gpu), like any capture.

```json
{
  "map": "content/base/maps/arena.prl",
  "ticks": 240,
  "commands": [
    { "tick": 0, "select_slot": 5, "aim": { "yaw_deg": 30.0, "pitch_deg": -5.0 } },
    { "tick": 90, "fire": true },
    { "tick": 96 }
  ],
  "capture": {
    "video": {
      "output": "captures/rocket.mp4",
      "sheet": "captures/rocket.png",
      "resolution": [1280, 720],
      "from": 60,
      "to": 200,
      "slow": [{ "from": 88, "to": 120, "factor": 4 }],
      "viewmodel": true
    }
  }
}
```

Save it as `runs/rocket.json`, then run it from the project root, naming your ffmpeg:

```bash
mkdir captures
bin/postretro run --headless runs/rocket.json --ffmpeg /opt/local/bin/ffmpeg > rocket.out.json
```

The player draws the weapon in slot 5, turns, and fires at tick 90. The video starts at tick 60 and slows to a quarter speed around the shot. Leave `--ffmpeg` out if `ffmpeg` is on your `PATH`, and leave `output` out of the runspec if you have [no ffmpeg](#installing-ffmpeg): the contact sheet doesn't use it.

`video` keys:

| Key | Type | Default | Meaning |
|---|---|---|---|
| `output` | string | none | Where the MP4 goes. The name ends in `.mp4`. Needs [ffmpeg](#installing-ffmpeg). Give `output`, `sheet` or both. |
| `sheet` | string | none | Where the [contact sheet](#the-contact-sheet) goes. The name ends in `.png`. |
| `sheet_tiles` | integer | 24 | How many stills the sheet holds, 2–256. Naming it without `sheet` is an error. With all of them the sheet may have up to 200 million pixels, which only very tall, narrow frames exceed. |
| `resolution` | `[width, height]` | required | Frame size in pixels. Each side 1–8192, and both even with `output`. |
| `from` | integer | 0 | The first tick in the video. |
| `to` | integer | `ticks` | The last tick in the video, after `from` and at most `ticks`. |
| `slow` | list | none | Spans to show in [slow motion](#slow-motion). |
| `camera` | object or list | the player's view | [A camera you place](#a-camera-of-its-own), still or flying. |
| `viewmodel` | bool | `false` | Draw the first-person weapon. Only in the player's view: `true` beside `camera` is an error. |

The other [`capture` keys](#captures), `residency` and `reflection_quality`, apply too. The player's view is [the one a capture has](#where-a-capture-looks-from), and the run needs a player for its whole length unless you give it a `camera`.

Ticks count as they do for captures: [a command on tick 90 first shows on tick 91](#which-moment-a-capture-shows). The run draws every tick from the start, so that fades and shadows stand as they would in play, and records from `from`. A late `from` makes a shorter video, not a much shorter run.

In `settled` residency the same runspec gives the same frames and the same sheet, byte for byte, on one machine. The MP4's bytes also depend on your version of ffmpeg, so compare sheets, not MP4s.

#### Slow motion

Each `slow` entry stretches one span of the video. All three keys are required:

| Key | Type | Meaning |
|---|---|---|
| `from`, `to` | integer | The span, in ticks, inside the video's own `from` and `to`. |
| `factor` | integer | How many times slower, 2–60. Each tick after `from`, up to `to`, takes this many frames. |

List spans in tick order. They may meet at a tick but not overlap. The example's 32 slowed ticks take 128 frames in place of 32, so its video has 237 frames, or about four seconds.

The extra frames are drawn between ticks, not repeated: the player, characters, movers, projectiles, particles, lights and fog are each part of the way to where the next tick puts them. The game itself still runs at 60 ticks a second, so the document never changes with the `factor`. In `settled` residency the frame of a whole tick doesn't either, but for two things. A light, shadow or water effect caught part-way through a fade can be up to one tick's step off. And when more lights want shadows than can have them and the camera moves, a different light may cast its shadow for a while.

Because the game only decides things on whole ticks, a frame between ticks shows them this way:

- What a tick starts, spawns, removes or teleports changes on that tick's own frame, never before it. A shot fired on tick 90 appears whole on the frame of tick 91.
- A projectile that hits flies on to the point it hit. A [ghost](ghost-links.md) of it that lingers then steps back, by less than a tick's flight, to where the tick before had it, which is where play leaves it.
- A sprite projectile moves smoothly. Play on a display faster than 60 Hz moves it once a tick, so don't look for that step here.
- A distant character whose animation updates less often keeps that slower animation.
- Where two water levels compete for the one planar mirror, a frame between ticks favours the one the tick before showed.

#### The contact sheet

The sheet's tiles are spread evenly over the video's frames, the first and the last included, so a slowed span gets more of them. A video with fewer frames than `sheet_tiles` gets one tile a frame. Each tile is 320 pixels wide, whatever the `resolution`, and the grid is as near to square as the tiles allow: 24 widescreen tiles stand four across and six down.

Read it left to right, then down. The label below each tile is its tick, counted as a capture's `tick` is. In slow motion, `88 1/4` is a quarter of the way from tick 88 to tick 89.

To look closer at a moment you find, narrow `from` and `to` around it, or [capture](#captures) that tick at full size with `"mode": "continuous"`, which draws it as the video does.

#### A camera of its own

One pose, with the keys, units and limits of a capture scene's [`camera`](#capture-scene), is a camera that stands still. A list of poses, each with a `tick`, is one that flies:

```json
{
  "map": "content/base/maps/arena.prl",
  "ticks": 240,
  "commands": [
    { "tick": 0, "select_slot": 5, "aim": { "yaw_deg": 30.0, "pitch_deg": -5.0 } },
    { "tick": 90, "fire": true },
    { "tick": 96 }
  ],
  "capture": {
    "video": {
      "output": "captures/rocket-fly.mp4",
      "sheet": "captures/rocket-fly.png",
      "resolution": [1280, 720],
      "from": 60,
      "to": 200,
      "slow": [{ "from": 88, "to": 120, "factor": 4 }],
      "camera": [
        { "tick": 60, "position": [4.0, 9.0, 2.0], "yaw_deg": 170.0, "pitch_deg": -35.0 },
        { "tick": 140, "position": [-6.0, 3.0, -10.0], "yaw_deg": -160.0, "pitch_deg": -5.0 }
      ]
    }
  }
}
```

A list has at least two poses, in rising `tick` order, none past `ticks`. The camera moves between them in straight lines at a steady speed, turns the short way round, and stands still before the first and after the last. It moves on every frame of a slowed span too.

Start the path inside a room if reflections matter. A camera above the level or in a wall keeps the reflection probes of the last room it stood in, and one that hasn't stood in any has none.

#### Installing ffmpeg

The engine hands its frames to [ffmpeg](https://ffmpeg.org), which writes the MP4. The SDK doesn't include it, and any build with the `libx264` encoder will do:

| System | Command |
|---|---|
| macOS, with Homebrew | `brew install ffmpeg` |
| macOS, with MacPorts | `sudo port install ffmpeg` |
| Windows | `winget install --id Gyan.FFmpeg -e`, then open a new terminal |
| Debian and Ubuntu | `sudo apt-get install -y ffmpeg` |

Some Linux distributions leave `libx264` out of their own package, as Fedora does in `ffmpeg-free`; RPM Fusion's `ffmpeg` has it. To check a build, run `ffmpeg -hide_banner -encoders` and look for `libx264`.

The engine runs the `ffmpeg` on your `PATH`. `--ffmpeg <path>` names another: a path, relative to the project root unless it is absolute, or a bare name to look up on your `PATH`. The program is a launch flag and never a runspec key, so a runspec someone sends you can't choose a program to run.

#### When a video fails

A video that breaks a rule above fails before any tick, and the message names the key. The run writes both files only once it has finished: if it fails at any point, a file already at `output` or `sheet` stays as it was. A run you interrupt can leave a `.postretro-capture-….tmp` file beside the output, which is safe to delete.

| Message | What to do |
|---|---|
| ``capture.video.output needs ffmpeg, and `ffmpeg` did not start`` | [Install it](#installing-ffmpeg), or name it with `--ffmpeg`. For a sheet alone, leave `output` out. |
| ``… has no H.264 encoder: it does not list `libx264` `` | This ffmpeg was built without it. Install one that has it. |
| `… failed before it listed its encoders (exit status: 127): …` | This ffmpeg can't run on your machine. The message goes on with what it printed: a missing library, for one. Install it again, or name another with `--ffmpeg`. |
| `… gave no list of its encoders within 30 s` | Check that `--ffmpeg` names ffmpeg, and that it runs by hand. |
| ``capture.video.output … failed: … ended before the video was whole`` | ffmpeg stopped during the run. The message ends with what it printed: a full disk, for one. |
| ``there is no local pawn at tick …; give the video a `camera` `` | The level has no player, or the player is gone by then. Place a [`camera`](#a-camera-of-its-own), or end the run sooner. |

### Exit status and errors

- **0** — the run finished. stdout holds the document, and every PNG and video was written.
- **1** — the run failed. stdout is empty, and stderr has one line starting `[Headless]` that names the problem.

The run fails before any tick when the runspec can't be read or parsed (the message names the bad key, or the line and column), `ticks` is over 72000, a `wish_dir` part is outside −1 to 1, an `aim` angle or a `select_slot` is out of range, the command ticks are out of order, `component` names no component kind, the map file doesn't exist or won't load, or the mod's start script is missing or fails.

With a `capture` section, the run also fails before any tick when:

- a key in it is unknown, missing or out of range, or breaks a rule above; the message names it, as in ``capture.frames[1].viewmodel cannot be true beside `camera` ``
- an output fails its check; the message names the entry and the path
- a video names an `output` and its [ffmpeg](#installing-ffmpeg) can't be used; the message names the program it tried
- the machine has no GPU and no [software driver](#machines-without-a-gpu); the message says `frame capture requires a GPU adapter`

A capture that fails during the run ends it at that tick. The message names the entry, counted from 0, its tick and its output, stdout stays empty, and PNGs already written stay, so check the exit status before you trust a picture. A [video](#when-a-video-fails) that fails leaves both of its files as they were.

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

## Machines without a GPU

Captures and videos also draw on Mesa's software Vulkan driver, lavapipe, so a container, a build server or a cloud agent can take them. Install it from your Linux distribution; nothing else needs setting up:

```bash
sudo apt-get install -y mesa-vulkan-drivers
```

That is the package on Debian and Ubuntu. The engine picks the driver by itself, only when the machine has no GPU, and one line on stderr says so. A GPU too small for the engine is an error, not a reason to draw in software; the message names the limit it falls short of.

- **The picture is real.** It holds everything a GPU's would, and the same scene gives the same bytes each time. Colours round slightly differently, so don't compare its files with a GPU's.
- **The times are not.** A frame takes many times longer than on a GPU, and a few seconds of video can take a minute or more. Don't judge performance from a software run.
- **Leave Mesa's `LP_NATIVE_VECTOR_WIDTH` unset.** Changing it can crash the driver, and can leave a bad entry in Mesa's shader cache that spoils later pictures without an error. If you have changed it, unset it and delete `~/.cache/mesa_shader_cache`.

Loading and drawing one picture costs far more than drawing another of the same level. To see several angles, ask one headless run for all of them: `"ticks": 0` draws the level as it starts, and any number of [`capture`](#captures) entries can share a tick, each with its own `camera`.

### Which adapter drew a picture

Every capture PNG, a video's contact sheet included, names what drew it, in four text entries: `postretro.adapter`, `postretro.backend`, `postretro.device_type` (`Cpu` for a software driver) and `postretro.driver`, which is empty where the platform doesn't say, as on macOS. Most image tools can show them; `identify -verbose` and `exiftool` do.

### A level too big for the device

In play, a level that asks for more than the graphics device can hold draws without the part that doesn't fit, and logs an error. A capture or a video fails instead and names what the picture would lack, such as `animated lightmaps`. A software driver holds less than a GPU does, so a very large level can fail there and still capture on a GPU.

---

## Frame capture

```bash
bin/postretro run --capture <scene.json>
```

A capture loads the level, renders one frame offscreen at the resolution you ask for, writes it to a PNG and exits. No window opens, but it needs a GPU or a [software driver](#machines-without-a-gpu).

A capture shows the level as authored, at the instant it loads. It runs no scripts and no game ticks:

- World geometry, baked lighting and probe lighting draw as in play.
- Movers and props draw at their rest pose, unless the scene moves a mover (`force_movers`).
- Animated lights show their state at time zero, unless the scene forces them (`force_active`).
- Dynamic lights, billboards and particles, and anything a script spawns, don't appear.
- The player, the viewmodel and the HUD don't appear.

To see any of those but the HUD, or the level after some play, give a headless run a [`capture` section](#captures).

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
| `adapter` | What drew it, a GPU or a software driver: `name`, `backend`, `device_type`. |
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

## Scripted play

```bash
bin/postretro run content/base/maps/arena.prl --play-input walk.json
```

`--play-input` opens the window and plays the game as usual, but the player's input comes from a file. Everything a headless run leaves out runs here: triggers, `use`, level seams, menus, sound. Use it to walk a player through a door or a seam the same way each time.

```json
{
  "ticks": 600,
  "commands": [
    { "tick": 0, "aim": { "yaw_deg": 90, "pitch_deg": 0 }, "movement": { "wish_dir": [0, 1] } },
    { "tick": 240, "use": true },
    { "tick": 241, "movement": { "wish_dir": [0, 1], "running": true } }
  ]
}
```

| Key | Type | Default | Meaning |
|---|---|---|---|
| `ticks` | integer | required | Game ticks one pass plays, at 60 a second, from 1 to 72000. |
| `commands` | list | required | The input timeline, as in a runspec: see [Commands](#commands). An entry may also hold `use`. |
| `repeat` | integer | `1` | How many passes to play. |
| `hold` | bool | `false` | Leave the window open after the last pass and give the input back to the person at the keyboard. |

`use` is a press of the use key on the entry's own `tick`, however long the entry holds.

The timeline starts with the first tick of the first level you play, not of a level shown behind the menu. Ticks count on across seams and level changes. Until the last pass ends, your own keys and mouse do nothing. The engine then exits, unless `hold` is set.

With `RUST_LOG=info`, lines that start with `[Play]` say when the timeline starts and ends and, once a second, where the player is: the level, their feet in engine metres, and their yaw.

Exit status:

- **0** — every pass played.
- **1** — the run failed. The file can't be read or holds a bad key or value: then no window opens, and stderr has a line starting `[Play]` that names the problem. Or the window closed before the last pass ended, or the [report](#a-line-for-every-frame) is not whole.

`--play-input` cannot run together with `--camera-route`. Keep the window in front and the display awake for the whole run: see [Keep the display awake](camera-routes.md#keep-the-display-awake).

### A line for every frame

```bash
bin/postretro run content/base/maps/arena.prl --play-input walk.json --play-input-report frames.jsonl
```

`--play-input-report` writes one JSON object a line for every frame of the timeline. It needs `--play-input`, and a file that does not exist yet. All times are in milliseconds, and a time that was not measured is `null`.

| Key | Meaning |
|---|---|
| `frame`, `at_ms` | The frame's number, from 0, and when it began, counted from the first. |
| `level` | The running level. |
| `kind` | What the frame was, below. |
| `load` | How far the map loading beside this one is: `queued`, `loading`, `settling`, `held`, or `null` with none. |
| `ticks` | Game ticks the frame ran. |
| `presented`, `interval_ms` | Whether the frame was shown, and the time since the last one that was. |
| `work_ms` | CPU time, without the wait for the display. |
| `wait_ms` | The wait for the display: `acquire_ms` and `present_ms` together. `acquire_at_ms` and `present_at_ms` say when each began. |
| `gpu_ms`, `gpu` | GPU time, and what measured it: `timestamps` or `submit_to_done`. Set `POSTRETRO_GPU_TIMING=1`. With no time, `gpu` says why: `off` without the variable, `not_drawn`, `never_came` or `clock_stopped`. |
| `gpu_late_ms`, `gpu_least_ms`, `gpu_most_ms` | Only where the clock may have read late: by how much at most, and the least and the most the GPU time can be. |
| `rows_composed`, `held_rows_composed` | Rows of probe lighting composed for this map, and for the one held beside it. |
| `lights_promoted` | Baked lights the frame lit live, for something moving near them. |
| `cpu`, `cpu_stages` | Only on a frame with more than 16.7 ms of `work_ms`, below. |

| `kind` | The frame |
|---|---|
| `ordinary` | Play, with nothing loading beside it. |
| `queued`, `loading`, `settling`, `held` | Play, while the next map waits to load, loads, brings in what its first view needs, or is ready and waits for the players. |
| `swap` | Changed the maps. |
| `stepper`, `last_stepper` | Put more of the new map in place, and the last of it. |
| `first_after` | The first with the new map whole. |
| `loading_screen` | A level change behind a loading screen. Its work and waits are not timed. |

**Where a slow frame's time went.** Set `POSTRETRO_CPU_TIMING=1`, and a frame with more than 16.7 ms of `work_ms` lists its stages:

```json
"cpu": "stages",
"cpu_stages": [
  {"stage": "fixed_step", "parent": null, "ms": 14.2},
  {"stage": "sim_tick", "parent": "fixed_step", "ms": 13.8}
]
```

A stage's time includes the stages that name it as `parent`, so add up only those whose `parent` is `null`. With no list, `cpu` says why: `timer_off` without the variable, or `cut_short` for a frame that ended early. This is not the `cpu_stages` of a capture's [measurement](#measurement), which holds averages over many frames.

Two other kinds of line have no `frame`. `call` is a GPU call of 1 ms or more made off the frame's own thread, with `what`, `thread`, `site`, `start_ms` and `end_ms`. `gpu_clock_stopped`, always last, means that the GPU clock failed: `why`, and `last_timed`, the last frame it measured.

The authoring engine is a debug build, so its frames take far longer than a shipped game's. Compare runs of the same engine on the same machine.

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

`spec` is the runspec's `dump` object, with the same keys and defaults; leave it out for the defaults. It also takes three keys a headless run refuses:

| Key | Type | Default | Meaning |
|---|---|---|---|
| `cpu_timing` | bool | `false` | Add `cpu_timing`: the latest complete window of CPU stage times. |
| `memory` | bool | `false` | Fill `memory` with a snapshot of the engine's memory, the same snapshot a camera-route report's memory windows carry. Reading it changes no peak. |
| `transition` | bool | `false` | Fill `transition` with what crossing a seamless seam is doing now. See [Watch a seamless crossing](#watch-a-seamless-crossing). |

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
- `transition` is always present. Without `spec.transition` it reads `{"availability":"not-requested","reason":"dump-transition-unset"}`. With it, `availability` is `available`, and `held`, `wait` and `swap` are each an object, or `null` while there is none.
- `cpu_timing` is present only when asked. Its `availability` is `available` with a `window`, `not-requested` without `POSTRETRO_CPU_TIMING=1` in the engine's environment, or `not-yet-windowed` before the first window closes.

With no level loaded, at a menu, `map` is empty and `entities` is empty, but `memory` and `transition` still answer.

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

Event kinds: `run_start`, `producer_state`, `run_end`, `log`, `boot_phases`, `mod_phases`, `load_phases`, `unload`, `geometry_install`, `transition_prefetch`, `transition_wait`, `transition_fallback`, `transition_swap`, `sh_streaming_window`, `lightmap_streaming_window`, `cpu_timing_window`, `gpu_timing_window`, `bake_stage`, `bake_summary`, `playback_window`, `playback_memory_window`, `texture_surfaces`. Unknown keys in the request are ignored.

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

The buffer holds about 4096 events and 2048 log lines. The run's opening record, the latest state of each producer, and the latest of each loading event (`boot_phases`, `mod_phases`, `load_phases`, `unload`, `geometry_install`, `transition_prefetch`, `transition_wait`, `transition_fallback`, `transition_swap`, `texture_surfaces`) are always kept, so a client that connects late still sees the last load. `log` events carry the engine's log lines at the level `RUST_LOG` lets through.

An error reply names the run and `head`, when it can:

```json
{"status":"error","message":"since 900 is beyond head 214 of run <run id>","run":"<run id>","head":214}
```

It also errors on an unknown kind and on a malformed request.

### Watch a seamless crossing

A [seamless seam](level-seams.md#seamless-seams) loads its next map while you play, waits until nobody can see the change, then swaps the maps. Three questions follow it without looking at the screen:

- **What is it doing now?** Ask a running game for a `dump` with `transition`.
- **What did the last one do?** Ask for the `transition_*` events. The latest of each kind is always kept.
- **How did each one of a whole run go?** Record the run, then sum it up with `tools/telemetry_reduce.py`.

#### What it is doing now

```json
{"verb":"dump","spec":{"transition":true,"cap":0}}
```

The `transition` key of a reply, while a player waits in a seam whose door is open:

```json
{
  "availability": "available",
  "held": {
    "from": "seam-source", "generation": 1, "phase": "ready", "seam": "door",
    "since_dispatch_ms": 2.307946, "to": "seam-destination"
  },
  "swap": null,
  "wait": {
    "from": "seam-source",
    "holders": [
      {"holder": "blocked_arrival", "map": null, "viewer": null},
      {"holder": "eye", "map": "seam-source", "viewer": "local"}
    ],
    "seam": "door", "since_open_ms": 2.072112, "to": "seam-destination"
  }
}
```

With nothing going on, all three parts say so:

```json
{"availability": "available", "held": null, "swap": null, "wait": null}
```

Each part names its `seam`, and the catalog ids of the maps it leaves (`from`) and enters (`to`). `generation` is the number of the load, the same in every event about it.

**`held`** is the next map, loading or loaded beside the running one.

| Key | Meaning |
|---|---|
| `phase` | `queued`: nothing of it is read yet. `loading`: it is being read and uploaded. `ready`: it is loaded. |
| `since_dispatch_ms` | Time since the load began. |

A `ready` map may still hold the door as `not_ready` or `script_vm` for a moment, while the textures and light around the arrival settle and its script is made ready to run.

**`wait`** is there while a player stands in the seam and the maps cannot change yet. `since_open_ms` is how long it has run. `holders` lists everything that holds the door, as of the last game tick:

| `holder` | What holds the door |
|---|---|
| `not_ready` | The next map is not loaded and settled. |
| `script_vm` | The next map is loaded and settled, but what its script runs in is still being set up. It starts once the map is loaded, builds a little each frame, and usually takes under a second. |
| `blocked_arrival` | Something in the next map stands where the player would arrive. |
| `eye` | A player sees past the seam. `viewer` is `local`, or `seat <n>` for a guest. `map` is the map whose opening they would see through. |
| `npc` | A living NPC is in the seam. |

**`swap`** is there once the maps have changed, until all of the new map is in place. `map` in the same reply already names the new map. The new map goes in over several frames:

```json
{
  "from": "seam-source", "generation": 1, "incomplete_entries": 0, "late_spawns": 0,
  "next_stage": "archetype_sweep", "seam": "door", "slowest_frame_ms": 6.0,
  "slowest_stage": {"ms": 6.0, "name": "data_script"}, "stages_left": 32,
  "stepper_frames": 1, "swap_frame_ms": 2.0, "to": "seam-destination"
}
```

| Key | Meaning |
|---|---|
| `swap_frame_ms` | The work on the frame that changed the maps. |
| `stepper_frames` | How many frames after it have put parts of the map in place so far. |
| `slowest_frame_ms`, `slowest_stage` | The most work on one of those frames, and the stage that took longest. The stage `owed_save` is putting together the save the crossing made; the files are written in the background. `slowest_stage` is `null` before the first. |
| `late_spawns` | Things placed where a player could have seen them appear. |
| `incomplete_entries` | Players who came in before their surroundings were whole. |
| `next_stage`, `stages_left` | The stage the next frame starts with, and how many are left with that one. |

A crossing behind a loading screen shows in none of the three: the load is then an ordinary one, and `load_phases` tells how it went. On a co-op guest's machine all three are always `null`, because a guest crosses behind a loading screen.

#### What the last one did

```json
{"verb":"events","since":0,"max":100,"kinds":["transition_prefetch","transition_wait","transition_fallback","transition_swap"]}
```

Every payload has `seam`, `from`, `to` and `generation`. `generation` is `null` where no load belongs to the event.

| Kind | When | Its other keys |
|---|---|---|
| `transition_prefetch` | The load ahead of a seam changed `state`: `started`, `ready`, `released`, `restarted`, `failed`, or `converted` to a load behind a loading screen. | `reason` for the last four, below; `since_dispatch_ms` |
| `transition_wait` | A wait `opened`, its `holders` changed, or it `ended`. | `state`; `reason` for how it ended, below; `holders`; `since_open_ms` |
| `transition_fallback` | A seam gave up and crosses behind a loading screen. | `reason`, below; `holders` |
| `transition_swap` | A swap is whole, or was stopped. | `since_dispatch_ms` when the maps changed, the figures of `swap` above, `swap_frame` with each stage of that frame, and `stopped_by`: `null` for a whole swap, else `unload`, `suspend` or `exit` |

What each `reason` means:

| Event and `state` | `reason` | Meaning |
|---|---|---|
| `transition_prefetch` `released` | `window_empty` | No player is near the seam any more. |
| | `superseded` | The map past another seam loads instead. |
| | `need_growth` | The running map needed the graphics memory. |
| | `level_request` | A script, a menu or another seam changed or ended the level. |
| | `suspend` | The system suspended the game. |
| | `session_end` | This machine left a co-op session. |
| | `level_gone` | The running map ended some other way. |
| `transition_prefetch` `restarted` | `shadow_tier` | The player changed the shadow quality, so the load starts over. |
| `transition_prefetch` `failed` | `no_entry_window` | The next map has no window at the seam: it has no such seam, its side is not `seamless`, or nobody can stand in it. |
| | any other text | What went wrong with the load. |
| `transition_prefetch` `converted` | `loading_screen` | The load goes on behind a loading screen. |
| `transition_wait` `ended` | `ready` | The maps change. |
| | `loading_screen` | The players cross behind a loading screen. |
| | `seam_empty` | Everyone left the seam. |
| | `disarmed` | A script turned the seam off. |
| | `another_seam` | Another seam took over. |
| | `level_request`, `suspend`, `session_end` | As above. |
| `transition_fallback` | `no_window` | This map has no window at the seam. |
| | `load_failed` | The next map could not be loaded beside this one. |
| | `timeout` | The next map was not ready, or the arrival stayed blocked, for ten seconds. A gap between two frames counts as 250 ms at most, so time with the window hidden hardly counts. |

One event of the reply, written as the next map got ready and a player still saw out of the seam. In a game you play, `level` names the running map; this example is from a test that had none to name:

```json
{
  "kind": "transition_wait", "level": null, "run": "fixture-run", "seq": 9, "source": "engine", "t_ms": 9000, "v": 1,
  "payload": {
    "from": "seam-source", "generation": 3,
    "holders": [{"holder": "eye", "map": "seam-source", "viewer": "local"}],
    "reason": null, "seam": "door", "since_open_ms": 1000.0, "state": "holders", "to": "seam-destination"
  }
}
```

A swap writes no `transition_prefetch` of its own: `transition_swap` is how that load ended.

#### Sum up a recorded run

Name a file in `POSTRETRO_TELEMETRY` and play, then hand the file to the reducer. It needs Python 3 and nothing else.

```bash
POSTRETRO_TELEMETRY=run.jsonl bin/postretro run content/base/maps/arena.prl
python3 tools/telemetry_reduce.py run.jsonl
```

After its other sections, it prints one entry for each crossing, by the generation of its load:

```text
Crossings
  fixture-run  gen 1  `door`  seam-source -> seam-destination  released (window_empty)
    load: not seen ready, released (window_empty)
  fixture-run  gen 2  `door`  seam-source -> seam-destination  restarted (shadow_tier)
    load: not seen ready, restarted (shadow_tier)
  fixture-run  gen 3  `door`  seam-source -> seam-destination  swapped
    load: ready 3000.00 ms after dispatch, held 4000.00 ms
    wait: 4000.00 ms, ended ready; held by
      holder     viewer  sees out in  ms
      ---------  ------  -----------  -------
      not_ready                       1000.00
      eye        local   seam-source  3000.00
    swap: swap frame 3.00 ms, then 3 stepper frames, the slowest 5.00 ms (slowest stage data_script 5.00 ms); late spawns 0, incomplete entries 0
  fixture-run  gen 4  `door`  seam-destination -> seam-source  loading screen (timeout)
    load: not seen ready, converted (loading_screen)
    wait: 10000.00 ms, ended loading_screen; held by
      holder     viewer  sees out in  ms
      ---------  ------  -----------  --------
      not_ready                       10000.00
```

- **The first line** ends with how it went: `swapped`, `swap stopped`, `loading screen`, `released`, `restarted`, `failed`, or `unfinished` when the file does not tell.
- **`load`** gives the time from the load's start until it was ready, then how long it was held before the swap, or before it was given up. `the level loaded afresh` means the loading screen could not use what was loaded.
- **`wait`** gives how long the wait ran, how it ended, and how long each holder held the door. Two holders at once both count that time.
- **`swap`** gives the figures of the table above.

A file that begins in the middle of a crossing says which parts came before it. A file without a crossing prints no such section. Add `--json` for the same summary as JSON, under `crossings`.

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
