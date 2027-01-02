# Research: E25--map-state-and-resets

Read at 550e1a54a; no engine source, SDK or content changed between it and 3c738255e. Source reading only; nothing was run. *Inferred* marks a claim no one read in source.

## What a record holds

| Level state | Where it lives | Kept |
|---|---|---|
| Enemy: place, facing, health, layers, statuses, EntityState numbers, equipment | components | yes; a status forgets an applier that is gone |
| Enemy: life state, body and its age | `NpcLifecycle.declared` in the registry, not a component; corpse order | yes; restoring queues no entry |
| Enemy: target, awareness, attack turn, path, leap | `Brain`, `Agent` | no; it takes up its first activity |
| Enemy: script aggro | `Brain` | yes |
| Removed enemy or breakable | nothing is left of it | yes, as gone |
| Spawner-made enemy | no `MapOrdinal` | yes, whole, with its tags and its spawner: it has no placement to match |
| Health change waiting on `afterMs` | `DeferredEffectComponent`, already `Serialize` | yes; the registry's active list must be refilled |
| Mover: place, motion under way, waits, spin, block policy | `KinematicMoverComponent` | yes |
| Mover: auto-close countdown | `MoverAutoCloseTimers`, a map outside the registry | yes |
| Trigger: armed, used up, rearm left | `TriggerVolumeComponent` | yes |
| Trigger and seam occupants | `TriggerSystem`, `SeamStage` | no; after a reset in place or `resumeInPlace`, whoever stands there counts as inside (P9) |
| Trigger pool roll | `trigger_pools` stage | the armed result is kept, so no second roll until a reset |
| Teleporter, seam, ghost link: armed and settings | components | yes |
| Trap and attack pool: running | `ProjectileTrap`, `AttackPool` | running yes; turns no |
| Light, fog, emissive, emitter: last value or curve | components | yes, with the time a change under way had left |
| Mesh animation set by a reaction | components | yes |
| Sky controls | `SkyControls.record` | yes; they ride snapshots, so guests learn them. Living-sky's third stride adds which reflection picture each sky shows. That is kept too, or a blacked-out map returns with lit puddles; whichever lands second adds it |
| Gravity | `ScriptCtx.gravity` | no; only `setupLevel` can set it, and that runs again |
| Kill progress: who counted, what fired | `ProgressTracker`, keyed by `EntityId` | yes, by placement |
| Crossing and player-event memory | `CrossingDetector`, `PlayerEventTable` | yes, by condition; players by character, not seat; a mod-level listener's with the run, not the map |
| Parked waits | `ReactionScheduler` | yes, as reaction name, body, offset, ticks left, whose it was, where it sounds, and what started it: a placed thing, an enemy, a kill count or a listener |
| Items and dropped weapons | item pickups' section | yes; §Item pickups' rules |
| Shots, particles, stuck pieces, sounds | pools, audio | no |

Component data is not enough: life state, progress, listener memory, waits, auto-close and corpse order sit outside the registry. That is why the classification covers stores as well as components.

## Identity

Every placement id is a position in a compiled table. `MapOrdinal` indexes `map_entities`, which all point classes share, so deleting a pickup renumbers enemies. Movers, triggers and lights number within their own tables. `name` and `_tags` are not unique, since copied groups repeat them. `level_content_digest` covers movers and collision and leaves out placements and triggers, so it cannot tell that a record is stale.

Item pickups keys its points by item name and authored position. The record does the same: kind, class or name, authored position, and map order between two that share all three. A brush entity uses its authored bounds centre.

## Which event runs

| Load | Record | Runs |
|---|---|---|
| First visit, `restartLevel`, new run, `loadLevel` from the frontend, boot into a level | none | `onStart` |
| Any load of a map with `remember: false` | none | `onStart` |
| Seam, `loadLevel`, Continue with maps kept | found | `onResume` |
| Continue with maps reset | dropped first, but for what outlasts a reset | `onStart` |
| `resetMaps`, running map | dropped, but for what outlasts a reset | `onStart`, in place |
| The same, fired from `onResume` | the same | `onResume`, then `onStart` |
| `resetEntities` | edited | neither |
| Guest joining a started map | the host's | `onStart`, as today |
| Guest joining a resumed map | the host's | `onResume` |

## Pinned orderings

- **P1.** A new component or store with no rule: caught before it ships, never by a player.
- **P2.** Restore, then `onStart` or `onResume`, then any reset that list asked for, then listeners, then the first tick. On a seamless swap the same order across frames, all of it before a door of that seam moves. So `onStart` can put a slot back before a listener reads it.
- **P3.** Condition false when left, true on return: fires. True when left, true on return: silent. True, then false, then true while away: silent, since nobody saw it change. False when left, and the record's own door state makes it true: silent, since restoring is no event.
- **P4.** A wait lands on the tick its time runs out, counted from the first tick after the return. One due on the leaving tick runs there, before the record is written. Leaving the map counts as leaving the trigger, for a wait that cancels on exit.
- **P5.** Resets gather over a tick and apply once at its end, each trigger pool rolling once. A seam swap on that frame writes the record first, and the reset then edits it, for the map left and the map entered alike. A run save asked for on that tick is written after the reset. A reset asked for while a swap is part-way lands on the swap's last frame, before the map's list runs. A trigger in two pools brings both back, and they roll in the order declared, as at a load.
- **P6.** A guest admitted while the host is resuming is told start or resume with the map's name, before its own level commits. A whole reset before that guest enters changes the answer to start.
- **P7.** The compiler runs `setupLevel` and reads a light's start state from the reactions in `onStart`. Those in `onResume` never set a baked start state, since a resumed light shows its remembered value.
- **P8.** A swap's map has no new record until its last frame. A save, exit or level change before that leaves the old record, or none, so a map that never ran its list starts.
- **P9.** After a reset in place, and after `resumeInPlace`, a player already inside a trigger counts as inside: no `enter` until they leave. A player who arrives by a seam or a spawn enters as today.
- **P10.** What an enemy's death set off but no reaction has heard yet is not lost at the leave. It runs before the record is written, or the record holds it and it runs once after `onResume`. A reset of that enemy in between drops it with the count.
- **P11.** An enemy dies on the frame of a reset, with its entry event or its kill count not yet heard. If the reset matches it, that news is dropped with the count. If not, it is heard as it would have been without the reset.
- **P12.** A player latched in a seam, then the running map is reset whole in place, then the seam is armed or use is pressed. They are still latched. Nothing activates until they turn back or leave.
- **P13.** First approach, the other map not ready. A player walks in by the home end, goes out into the dead end, quits, resumes in place, and walks in by the far end. They are latched, and the seam's ends are as first learned.

## Slots and the record

Continue resets every mod slot to its default, then lays the world file, the character and the run over it (`scripting.md` §5, Saves). A remembered map beside defaulted slots can trap a player: the key is gone, its slot is at its default, and its door is shut. A counter fed by used-up triggers fails the same way. So the run keeps every slot the map may depend on.

- `persist` today is absent, `false`, `true` or `"run"`, and absent means `false`. The two come apart: absent is kept with the maps, `false` never.
- Persisted and replicated slots need a minted identity so that a rename keeps the value. Slots kept with the maps skip it. Losing one on a rename costs what every Continue costs today.
- A menu start and a boot into a level forget the maps, so they return these slots to default too. In a mod with a `saves` block, a level started from the frontend runs with no run active, so nothing of a saved run is at stake.
- A guest's slots are the one reversal: run saves hold no seat records today, and declaring `persist: "run"` on a per-player slot is refused, both because a host never saves a guest's state. Here the host saves the slots its own map depends on, and nothing else of the guest's.
- A machine's own slots, such as a menu page, are kept too. Whoever minds writes `persist: false`.
- Rejected: tell authors to mark map progress `persist: "run"`. Each would have to find the trap, and it shows only after a quit.

## A seam arrived through

A seamless swap waits until no arriving eye sees past the seam, and reads the next map's doors at their start. Read from the record, a door left open never shuts: no time passes in that map, so `auto_close_ms` cannot run, and nobody in this map can reach it. Players who cross and come straight back are safe, because the door behind them shut before the first swap. The trap needs another way round.

Triggers inside start over, because an airlock's own trigger may open the door ahead. One meant to fire once in a run reads a slot. `arrive` fires at every arrival, so a door it opens always opens. A listener on a slot does not fire twice, and item pickups' docs teach doors to follow a slot through `becomes`, so a start-over alone would shut players in. Moving each door to where it was left, once the swap is done, needs nothing of the author. A warning at load would have to prove that no other event opens the door. Lights inside start over because both maps light the seam alike at their start, and a changed one would show at the swap.

## Traps the docs name

- **A locked arena.** A player who quits inside Continues at the checkpoint outside, with the door shut and its trigger used up. Ways out: a checkpoint inside, `resumeInPlace`, or a reset whose tag covers the door and the trigger.
- **A machine's own slot,** one with no `network`, set only in `onStart`. A guest who first enters a resumed map never sets it. Put the step in both lists.
- **An arena's counter** outlives its `remember: false` map, as any slot does. Set it in `onStart`.
- **A half-tagged set piece.** A closet whose door has the reset's tag and whose trigger does not shuts for good. Tag the door, the trigger and the spawner alike. The docs show a whole closet.
- **A door that a slot opened** stays shut after a reset that matches it while the slot is still true, as a door players paid for: its listener has fired, and is kept. Leave its tag off, or change the slot in the same reaction. After a whole reset a level script's `whenTrue` sees the slot afresh and opens the door. `onStateCrossing` does not, since it never fires on what is already true.
- **A boss brought back beside its slot.** A whole reset or `restartLevel` returns the boss and leaves its slot true, so its exit opens at once and killing it pays again. Put the slot back in the same reaction.
- **A slot of a map reset from elsewhere.** That map's `onStart` puts it back only when players next enter. Other maps read the old value until then. Write the slot in the reaction that resets.
- **What `onStart` did to a thing** is not done again by `resetEntities`: statues posed there come back unposed. Use `resetMaps`, keep them out of the query, or in the running map pose them again after a `wait`, since a reset lands at the end of its tick.
- **Death that restarts the level.** `restartLevel` forgets its map, so one death brings back that map's bosses and shuts its doors, while other maps and all slots stay. To keep the map, have the death reaction call `on.player.respawn()`, with `resetEntities` beside it if enemies should return.
- **A teammate inside a closet** is shut in when a reset closes its door. Give it a way out from inside, or rest only when nobody is near.

## A countdown that outlasts its map

The owner asked (2027-01-01) what becomes of a boss whose death starts a 20-minute bomb. A rest does not bring the boss back, so it would not drop a `wait`. Leaving the map would stop it, though, and nothing could show it or defuse it. A number slot already counts itself down:

```ts
const bomb = defineStore("bomb", {
  armed: { type: "boolean", default: false, network: "shared", persist: "run" },
});
const timer = defineStore("timer", {
  seconds: {
    type: "number", default: 1200, range: [0, 1200], network: "shared", persist: "run",
    accumulate: (t) => runtime.select(runtime.read(bomb.armed), runtime.mul(t.dt, -1), 0),
  },
});
const armBomb = defineReaction(updateState(bomb.armed, true)); // the boss's death fires this
const defuse = defineReaction(updateState(bomb.armed, false));
// In defineMod, so that it is watched in every map:
// crossings: [whenTrue(read(timer.seconds).le(0), [explode])]
```

It type-checks against the SDK with this brief's `whenTrue` added. It was not run. The docs use it as their example.

| | `wait` | Slot with `accumulate` |
|---|---|---|
| Players leave the map | stops until they return | goes on |
| On the HUD | no | yes, by binding the slot |
| Stopped early | no | write the slot that arms it |
| The thing that set it off is reset | dropped | goes on |
| The map starts over | dropped | goes on |
| Quit, then Continue | goes on | goes on with `persist: "run"`, or with none and the maps kept |

Tests that exist: `slot_accumulators.rs` covers a 60-second countdown that stops at zero and fires a crossing once, and a rate read from another slot. `unload_level_preserves_slot_table_and_entity_type_registry` covers a slot kept through an unload. No test carries a running countdown into another level or through a save, so the brief adds one row for that alone.

- **A later option.** `wait` already takes an options object, so a key that keeps a wait through a reset can be added without breaking a game. Changing what a plain `wait` does could not. None is added now, since a slot does it.
- **A countdown for each player** cannot be built: `defineStore` refuses `perOwner` with `accumulate`, and the docs say so. Nothing here needs it.

## Events carry data

The owner prefers events that set off functions, which pass data to where it is needed (2026-12-31). Here that means:

- An event pays once and passes on a fact. Whatever depends on the fact follows its slot, in this map or any other.
- `onStart` and `onResume` are plain lists. `level().on("start", …)` was offered and declined as object-oriented.
- No thing carries a flag that says what a reset does to it. The event passes a query to the verb. A flag answers one question about one moment. When a designer asks for a second moment, it grows into a list of modes, which breaks the games that set it.
- A reset fires no event of its own. A map that must answer a rest follows a slot that the rest writes, such as a count of rests. This works for a map nobody was in, since a listener remembers what it last saw.

| A design wants ordinary enemies | It writes |
|---|---|
| to stay dead | nothing |
| back at every return | `onResume: [regularsReturn]` |
| back after a rest | `resetEntities` in the reaction that the altar's trigger fires |
| back after quitting | `onContinue: { resetEntities: { match: [...] } }` |

What stays hard to change later: that maps are remembered by default, and what a reset restores.

## Item pickups' rules

| Item pickups | Here |
|---|---|
| A taken item returns when its level next loads | stays gone until a reset, `restartLevel` or a refill |
| `keep_taken`: a take outlasts the level, for the run | a take outlasts `restartLevel` and resets |
| `keep: "level"`: Continue finds the weapon, a return does not | both find it |
| `keep: "run"`: a return and `restartLevel` find it | the same, and resets leave it |
| `keep: "never"`: any load removes it | the same |
| `respawn_ms` and `despawnMs` waits start over at a load | go on with the time they had left |
| A trigger is fresh after Continue, so its point fills again | as it was left |
| A save leaves out an enemy that was put down | recorded with the others |
| An item that lists nothing a save holds comes back with its level | stays gone, since its slot and its door are kept |
| A released seat forgets its slots with no `persist`, and the takes that gave them | both are kept under the character |
| Load warns of a saved write after a `wait`, which a quit can drop | the warning goes, since the wait is kept |

In a map with `remember: false` the left column holds, but slots are kept as everywhere else.

## Dev scripts

Each starts from `levelLoad` today. Light, fog and emissive setup moves to `onStart` and needs nothing on return, since its values are remembered. Sound goes in both lists. These would be wrong if they ran on a return, and are the cases to walk: `e10-enemy-death-horde` (zeroes its kill count, restarts waves), `ghost-links` (opens closets after 15 s), `closet-reveal` (poses a champion already roused), `switch-demo` (darkens a switch's lamp), `teleporters` (dims the lamp of an armed gate), `scripted-run/approach` and `effects` (set brightness to 0), `emissive-volumes-demo`, `arena-lights` and `fog-pulse-demo` (rewrite later changes), `anim-demo-reaction` (sets a clip on a body).

## Rivals

**`levelLoad` on every load, with a new first-visit event.** Existing names stay. Every script above would then need an edit to be right, and a new author gets the wrong one by default.

**A reason passed to one event.**
```ts
defineReaction((on: LevelLoadParams) => on.resumed.then([...]).otherwise([...]));
```
Reaction bodies have no branches today, and two lists say the same.

**Resets with defaults by kind,** where enemies return and the rest stays:
```ts
resetMaps({ maps: "all" }); // enemies only, by a rule written elsewhere
```
Shorter for the campfire. The line no longer says what it does.

**One verb for both resets,** `resetMaps({ maps, only: [...] })`. Dropped (owner): it resets entities, and its name says maps.

**One query per call,** `resetEntities({ maps, kind?, tag? })`. Two calls on one tick already add up (P5), so the verb alone needs no list. Continue is data and does, and one list shared by both cannot drift.

**Queries by classname,** `{ classname: "grunt" }`. Dropped (owner): a classname is Quake's word, and a later map format may have none. A `switch` also loses its own when the map compiles. Kinds are the engine's word for the same families, and a type's own tags tell a grunt from a boss.

**Classnames turned into tags by the compiler.** Scripts would depend on the editor's names again. A spawned enemy never passes through the compiler, so it would go without. A mapper's own tag `light` would match by accident.

**Resets on handles:** `npcs({ tag: "undead" }).reset()`. Reads well for the running map, and cannot name a map that is not loaded.

**A flag on the thing,** `staysOnReset: true`. Drafted first, then dropped (owner). It applies to every reset, so a campfire cannot leave a boss dead while another event brings it back, and the line that resets does not say what it skips.

**A list of what to skip,** `except: ["boss"]`. Dropped (owner): the designer's tags let a query select instead. A forgotten tag then leaves an enemy dead, where a forgotten exception revives a boss.

**A boss that follows a slot,** placed only while its slot is false. Every one-time enemy would need a slot and a death event. It can be added later.

**A slot private to its map,** `persist: "map"`, which starts over with the map. Dropped (owner): a puzzle can change another map, and `onStart` already puts a slot back.

**`remember: false` spelled as a whole reset in `onResume`.** It works, and runs two lists for what one key says. The key stays.

**A smaller record first:** dead, used up, open, place and health, with no waits or listener memory. It is much less to build. It breaks the locked rule that waits go on with the time they had left, and a `becomes` would fire again at every return.

**Continue as an event:** `continued()` with reactions that reset. The level would load, then reset. A condition read before the load avoids showing the wrong map.

**A function at Continue.** No VM outlives the script that declared it (`scripting.md` §2).

## How other games do it

- **Source** keeps each map's state across level changes, shares state by named globals, and gives scripts separate events for a new game, a loaded game and a map transition. Its `OnMapSpawn` fires on every load. (Valve Developer Community: `env_global`, `logic_auto`; read through search summaries, since the pages refused a fetch.)
- **Quake II** keeps maps within a unit and forgets them when the unit ends. Hexen keeps a hub.
- **Souls games** bring ordinary enemies back at a rest and leave bosses dead. Players use quitting to shed pursuit.
- **Borderlands** brings enemies and chests back on Continue and puts players at a station. Players farm bosses with it.

Two lessons shape the brief. Setup that runs again over a remembered map is the common bug. Quitting is a reset whether or not the designer meant it to be, so the default must be chosen.

## What the library holds

Promotion recorded the decisions, marked not yet built:

- `entity_model.md` §7f: what a map remembers, resets, entity type `tags`.
- `scripting.md` §1: events pass data to verbs; names come from the engine. §2: a pool's roll. §5: map or slot, saves, `saves.onContinue`. §12: `onStart`, `onResume`, `whenTrue`, waits.
- `boot_sequence.md` §3: restore order. `items.md` §6: what a return and Continue find. `networking.md` §Session-state ledger: the record, a guest's slots, `resumed`. `build_pipeline.md` §Source-format neutrality: the scripting API.

The build clears those marks and rewrites what still describes today:

- `levelLoad` wherever it stands, in `scripting.md`, `boot_sequence.md`, `entity_model.md` and `networking.md`.
- `scripting.md` §5: the save table. §10.4: `resetEntities` and `resetMaps` among the system reactions. §12: First sight, Teardown, the dispatch source table.
- `boot_sequence.md` §1 Presented pose, *Movers at spawn state*. §4: the clear-on-unload table.
- `entity_model.md` §7e: What a swap keeps, where every parked `wait` ends; Not supported. §9: Entity serialization.
- `items.md` §3, §6: what a return and Continue refill, and `keep_taken`.
- `networking.md` §Session-state ledger, *A run or world save is a document with no seat records*; §Presentation state.
