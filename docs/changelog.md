# Changelog

What changed in each SDK release, newest first. **Upgrading** lists the steps
someone holding the previous version's bundle takes.

## Unreleased

### Upgrading

1. **Rebuild every level that has a `level_seam`.** The engine refuses one built
   by 0.5.0, naming the section and asking for a rebuild. `bin/postretro dist`
   rebuilds every level it ships.
2. **Check your `seamless` seams in play.** One crossed as a classic seam before.
   Now it crosses with no loading screen. See "Seamless seams" in
   `docs/level-seams.md`.
3. **Declare what your weapons spend.** A weapon's `resource` block is gone, and an
   ammo name in quotes with it. Write `const shells = defineResource({ max: 50 })`,
   list it in `defineMod({ resources: [shells] })`, and change each weapon. See "Ammo
   and heat" and "Resources" in `docs/scripting-reference.md`.

   | Before | Now |
   |---|---|
   | `resource: { kind: "ammo", type: "shells", magazine: 8, … }` | `ammo: { resource: shells, magazine: 8, … }` |
   | `resource: { kind: "heat", heatPerShot: 6, … }` | `heat: { perShot: 6, … }` |
   | `resource: { kind: "cell", capacity: 100, costPerShot: 5, regenPerSecond: 25, regenDelayMs: 600 }` | `ammo: { resource: plasma, costPerShot: 5 }`, with `plasma = defineResource({ max: 100, refill: { perSecond: 25, delayMs: 600 } })` |

   A player now carries at most 250 of a resource unless its `max` says otherwise. A
   recharging weapon's charge belongs to the player, so two guns on one resource share
   it: declare one for each gun that should have its own.
4. **Rename what grants and shows ammo.** `grantAmmo` is `grantResource`, in
   impact policies too, and takes the resource itself: `grantResource(shells, 8)`.
   `glow.byCell` is `glow.byAmmo`. In the HUD, `player.weaponResource` is `player.weaponFeed`, whose
   values are `"none"`, `"magazine"`, `"direct"` and `"heat"`. For a recharging
   weapon, `player.cell` is `player.ammoReserve` and `player.cellCapacity` is
   `player.ammoReserveMax`.
5. **Check how far your pickups reach.** `touchable.radius` is 1 metre where you leave
   it out. It was 40.
6. **Move game changes out of your buttons.** A button, or a dialog's `onCommit`,
   that grants, damages, moves a door, changes factions or writes a per-player slot
   now stops a debug engine at boot, with an error naming the button and the step.
   A slot with `network: "shared"` can be set from a menu at the frontend only, no
   longer in a level. See "What a button may run" in `docs/scripting-reference.md`.
7. **Check the menus your triggers open.** In co-op, `openMenu` and `showDialog`
   in a trigger reaction opened on the host's screen. Now they open for the player
   who set it off. Add `audience: "everyone"` for all of them. A level seam also
   closes a menu an event opened. `loadLevel` closes menus as the level ends, not
   when it is asked for.
8. **Set TrenchBroom up again.** Run `bin/postretro trenchbroom install` from your
   project. It adds the seam keys `on_waiting`, `on_ready` and `on_cancelled`, and
   the `item_spawn` point with its keys.
9. **Try a revive.** `assist` is now a `press` by default where it was a `hold`.
   With a teammate in reach, E or gamepad west revives from the moment it goes
   down, so a revive is 0.2 s shorter. Raise `assistable.holdMs` by 200 to keep the
   old length, or bind `assist` as `hold` to keep the old rule. See "Assisting a
   teammate" in `docs/scripting-reference.md`.
10. **Choose what quitting keeps.** A quit mid-level now saves the run beside the
    character, where it saved the character alone before. Set `saves: { onQuit:
    "revert" }` if a quit should lose everything since the last save, gear included.
    See "Quitting" in `docs/scripting-reference.md`.
11. **Check scripts that read a prefab's version.** If a tool of your own named
    groups `prefab:<name>@<number>`, the map tool takes those groups for instances
    of a prefab. `update-prefabs` puts a version it computes from the prefab's
    content, such as `@a49c5fef8`, in place of your number. So a script that reads a
    number there breaks. Let it read the name up to the `@`.

### Added

- **Saves remember items.** After Continue, a taken medkit, weapon or cash stack stays
  gone and a dropped weapon lies where it lay. `keep_taken` on a point and
  `keep: "run"` on a dropped weapon hold through `restartLevel` and a return to the
  level too. Saves from before still load, with nothing taken. See "What a save
  remembers of items" in `docs/scripting-reference.md`.
- **Save at any moment.** `saveRun()` saves the run and the character without moving
  where Continue arrives. See "Characters, runs and checkpoints" in
  `docs/scripting-reference.md`.
- **`saves` without slot counts.** A mod with the automatic character and run can give
  `saves: { onQuit }` alone.
- **Items that come back.** An `item_spawn` has `respawn_ms`, `per_player` and
  `on_taken`, `itemSpawns` in `defineMod` sets them for the whole game, and an item
  placed by its own classname reads them too. A level script reaches the points as
  `getMapEntities("itemSpawn")`, fires them, and hears `on("taken", …)`. See "Items"
  in `docs/level_design.md` and "Item points" in `docs/scripting-reference.md`.
- **Say what becomes of a dropped weapon.** `droppedWieldables` in `defineMod` sets
  how many a level keeps, who sees one, when it despawns and how long a run
  remembers it, and `touchable.dropped` changes that for one weapon. See "Dropped weapons" in
  `docs/scripting-reference.md`.
- **Items sound when taken.** `touchable.sound` plays where the item lay, for every
  player in the session. Before, the field was read and never played.
- **Recipes for items and shops.** `docs/items-and-shops.md` has whole scripts and map
  keys for items that come back, a shelf, a vending machine, a shop menu, paid doors,
  a recharging gun and an upgrade whose price rises. Its last section says what a
  level keeps when a player quits, for anyone placing keys and rewards.
- **Items that give anything.** `touchable.gives` lists health, armor, ammo, cash, a
  skill point or a weapon, and the item stays on the floor for a player it would do
  nothing for. `takeWhen`, `ifOwned`, `credits` and `label` say who may take it, what
  an owner of the weapon gets, who is paid and what a prompt calls it. See "Items" in
  `docs/scripting-reference.md`.
- **Resources.** `defineResource({ max, refill })` declares something a player carries:
  ammo, charge, cash. Its limit can grow with an upgrade, and it can refill itself. The
  handle shows it in a HUD and prices a sale, and `grantResource` and `takeResource`
  change it. See "Resources" in `docs/scripting-reference.md`.
- **Limits that grow.** `health.max` and `inventory.slots` take an expression over the
  player's own slots. A player can carry up to 64 weapons, and `inventory.whenFull:
  "trade"` swaps the weapon in hand for the one on the floor. See "Weapon slots" in
  `docs/scripting-reference.md`.
- **Sell things.** `defineTransaction({ cost, gives })` says what a player pays and
  gets, and `on.activators.transact(…)` or `on.player.transact(…)` sells it: all of
  it, or nothing at no cost. `transacted` and `refused` are the player events that
  hear of it. See "Transactions" in `docs/scripting-reference.md`.
- **Put a price on an item.** `price` and `price_resource` on an item point sell what
  stands on it, and `player.action.price` lets a HUD show the price. See "Items" in
  `docs/level_design.md`.
- **React to a pickup or a shot.** `players().on(pickedUp(item?), …)` fires for a
  player who took something, and `players().on(shotFired(weapon?), …)` once per shot
  or melee swing. See "Per-player events" in `docs/scripting-reference.md`.
- **Open a menu for the player an event is about.** `openMenu` and `showDialog`
  take an `audience`, and in a trigger or player event they open for the players
  who set it off, on their own screens in co-op too. Using a counter twice opens
  one menu. See "Opening a menu for a player" in `docs/scripting-reference.md`.
- **Ask the host from a menu.** A button's `onPress` or a dialog's `onCommit` takes a
  transaction or a `definePlayerRequest()`, and `players().on(requested(request), …)`
  answers for the player who pressed, guests included. See "Asking the host" in
  `docs/scripting-reference.md`.
- **Ask whether a player is inside a trigger.** `occupancy.tag("shop").inside` is
  true while that player's body is inside a trigger or level seam with the tag, on
  their own screen in co-op too. A player event can open a shop as they come up to
  the counter and close it as they leave. See "Occupancy by tag" in
  `docs/scripting-reference.md`.
- **Expressions in widgets.** `visibleWhen`, `selected`, `checked`, `valueText` and
  `disabled` take a Bool expression over any slots, and a text or a bar can show a
  Number one. A shop button can turn itself off at the limit or short of cash. See
  "Expressions in widgets" in `docs/scripting-reference.md`.
- **A HUD can say what the next press would do.** `player.action` names the item
  `use` would take, or says that it would work a trigger or a seam. `player.trade`
  does the same for `trade_wieldable`, and `player.assistAvailable` is true with a
  teammate in reach to revive. All of them work for co-op guests too. See
  "What the next press would do" in `docs/scripting-reference.md`.
- **One key can take, trade and revive.** `assist` may share a key with a hold, so
  `trade_wieldable` can be a one-second hold on E. See "Input
  commands and the `input` block" in `docs/scripting-reference.md`.
- **Cross into the next map with no loading screen.** Set a `level_seam`'s
  `mode` to `seamless` in both maps. The next map loads beside the running one as
  a player comes near, and takes over while nobody in the seam can see past it:
  in an airlock with both doors shut, or in the middle of a hallway with two
  bends. Until then the players wait in the seam, free to move. If the next map
  cannot be ready within ten seconds of waiting they cross behind a loading
  screen, which waits only for what is left to load. A co-op client always
  crosses behind one for now. See "Seamless seams" in
  `docs/level-seams.md`.
- **What a player is doing goes on across a seamless seam.** A reload, a charge or
  swing, a weapon switch, weapon heat, a dash's cooldown, burning, the numbers your
  impact policies wrote on the player, a view under water, view motion, your mod's
  own HUD and the menus the player opened do not stop or start over. A crossing behind a
  loading screen still starts them over. A player who is dead crosses too, and
  stands up alive on the other side. See "What a seamless seam keeps" in
  `docs/level-seams.md`.
- **A seamless seam tells your script about its wait.** Bind `waiting`, `ready`
  and `cancelled` with `s.on(...)`, or name a reaction in the brush keys
  `on_waiting`, `on_ready` and `on_cancelled`. A lamp can pulse while the door
  waits and settle before the maps change. See "The `waiting`, `ready` and
  `cancelled` events" in `docs/level-seams.md`.
- **How to build three kinds of seamless seam.** An airlock whose button is behind
  a cover until a fight is won, a hallway round a jumping puzzle, and a platform
  that rides into a dock: step by step, with the scripts in TypeScript and Luau.
  See "Three seams to build" in `docs/level-seams.md`.
- **A script can follow a seamless crossing.** The live channel's `dump` takes
  `transition`: whether a next map is loading, how far it is, what holds the
  door, and how much of the map just entered is still to be put in place.
  `tools/telemetry_reduce.py` sums up each crossing of a recorded run. See
  "Watch a seamless crossing" in `docs/agent-runs.md`.
- **Play a level from a script, in its window.** `--play-input <file.json>` moves,
  aims, shoots and presses use for the player, across seams and level changes,
  then quits. `--play-input-report <file>` writes a line for every frame: what the
  frame did, and its CPU and GPU time. See "Scripted play" in
  `docs/agent-runs.md`.
- **A slow frame says where its time went.** With `POSTRETRO_CPU_TIMING=1`, a
  frame that spends over 16.7 ms of CPU carries its time by stage in the file
  `--play-input-report` writes, under `cpu_stages`. The frame that changes maps
  has it too. CPU timing also has a new stage, `sim_ai_weapon_setup`: the time
  spent giving enemies their weapons.
- **Bring your own prefab copies under the map tool.** `bin/postretro map extract
  <map> <instance> --adopt` makes the missing prefab file from a group your own
  tool named `prefab:<name>`, with any number or none. The pivot stays where the
  instance has it, so no other copy moves. `update-prefabs` then brings the others
  to the file, and each keeps its own values for the keys the file protects. See
  "A project's own instances" in `docs/map-agent-guide.md`.
- The Build Summary prints two more lines for each seamless seam: the lighting the
  map composes before a player can enter it there, and the time a player takes to
  cross the seam's prefetch region.
- The build warns about a seamless seam that could never cross: no place in it is
  hidden from the rest of the map, the map is one open space, its brushes end
  below a standing player's eye, or a door that has to hide it cannot start
  closed, one inside the seam included. It also warns about a light outside the
  seam that shines into it, since the room would change brightness as the maps
  change, and about a `classic` seam that sets `on_waiting`, `on_ready` or
  `on_cancelled`, which only a `seamless` seam runs. See "When the build warns"
  in `docs/level-seams.md`.
- **Leave things out of a selection.** `not:` before a filter of `postretro map`
  drops what the filter matches. `class:light 'not:members:prefab:*'` is every
  light but those a prefab holds. A name the map lacks refuses. A wildcard or a
  key's value that matches nothing, as with a misspelled value, still writes, and
  a note says that it left nothing out. See "Selecting" in
  `docs/map-agent-guide.md`.
- **Say that a revert was meant.** After you put a map back to an older version,
  `postretro map accept <map>` prints what the last edit lost and ends the
  warning about it. See "Editing" in `docs/map-agent-guide.md`.
- **Merge two branches that edit one map.** `postretro map merge <map>` joins them
  by what the map holds, so two new groups no longer come out on one id. Commit
  the line `*.map -merge` in your `.gitattributes`, and git stops over each map
  both branches changed; `merge` finishes it. A conflict writes nothing and lists
  both sides, and `--prefer ours` or `--prefer theirs` settles it. While git is
  stopped, each command that reads the map says so. With three files and `-o`,
  `merge` also mends a merge that is committed. See "Merging branches" in
  `docs/map-agent-guide.md`.
- **Pave a region from a script.** The map guide has a short Python script that
  works out a layout from a region's size and writes it as one recipe. Resize the
  region and run it again: the slabs follow. It stops, and lists what it found,
  where someone edited the slabs. A slab you `put` outside the group keeps its
  place. See "A layout a script computes" in
  `docs/map-agent-guide.md`.

### Changed

- **`use` takes the item you look at.** Of the items in reach it takes the one
  nearest the line of sight, where before it took the nearest one, and it skips an
  item that would change nothing. A press that takes an item no longer works a
  trigger or a seam as well. See "The action key" in `docs/scripting-reference.md`.
- **An `auto` item is checked all the time,** not only as a player walks up to it. One
  standing on a medkit gets it the moment they are hurt.
- **An unknown key in `saves` stops the load,** with an error that names it. It was
  ignored, so a misspelt `runSlots` went unseen.
- A crowd that appears all at once costs much less on its first frame. Enemies of
  one kind now share what their weapons compile to.
- **`update-prefabs` keeps every value of an instance your own tool made.** It
  keeps the value of each key the prefab protects, where the instance has no label
  and protects nothing itself. Before, such an instance read as `edited`, and
  `--overwrite` reset its door names to the prefab's.
- **`update-prefabs` leaves an instance alone where it would have to guess.** When
  nothing tells two entities apart and their values differ, the report lists both
  and names the `set … label=` that settles it. `--overwrite` does not get past
  that.
- **`update-prefabs` names every value it drops,** whether or not the prefab
  protects the key.
- A message about a missing prefab file names git first, then `extract --adopt`.
  Before, `check` and `update-prefabs` named an `extract` under a new name, which
  left each script asking for the old one.

### Fixed

- **Characters no longer blink out when only their feet are hidden.** Before, the
  spot under a model's feet decided for the whole body, so an enemy, a player or
  a ghost could vanish in plain view: a shoulder past a doorway, a head above a
  ledge, or a ghost with its feet inside a fallen slab.
- **An auto-closing door opens again.** A door that `auto_close_ms` closed ignored
  its trigger's `start` from then on. A mover sent back to its first waypoint now
  ends unstarted, so `start` opens it each time. See "Block policy" in
  `docs/level_design.md`.
- **An empty list loads in Luau.** `defenseLayers = {}` and `damageTypes = {}` in
  `defineMod` were refused, where `[]` in TypeScript loaded.
- **A co-op guest who sets off a level seam arrives through it.** Before, the
  host read guests a few ticks late, so one who had only just stepped into the
  seam arrived at a player start instead.
- **A camera route on Windows quits when it ends.** The engine could stay open
  after the last pose of `--camera-route`, until something moved the window.
- **The map tool keeps the fraction of a facing it turns.** `rotate`, `mirror`,
  `place`, `update-prefabs` and `extract` turned an `angles` of `0 87.3 0` by 90
  to `0 177 0`, as TrenchBroom rounds it. Now they write `0 177.3 0`. An instance
  that holds the rounded facing, from the tool or from TrenchBroom, updates again
  once its prefab changes, and takes the fraction back. Before, it read as
  `edited` and was left alone. A turn also writes no `-0`, and adds no `angle` to
  an entity whose class has none, such as a `kinematic_waypoint`.
- **A prefab with many plain facings is told from its older self.** The map tool
  named instances of a prefab with four or more whole `angle` values, or as many
  waypoints, `@a00000000`, and they read as `edited` once the prefab changed. Run
  `bin/postretro map update-prefabs --all <map>…` once before you change such a
  prefab, and its instances get a version that works.
- **`face set rotation=90` writes whole axes.** It left noise such as
  `4.37e-08` in a Valve 220 face, and `merge-brushes` then took the face for
  another than its like. So with 180, 270 and `rotation+=90`.
- The note on a rebuilt instance that may read as `edited` names the facing or the
  texture alignment behind it, and speaks of a Standard map only in one.
- **An enemy with no `enabled_on_spawn` key logs no warning.** Leaving the key out
  was always allowed, and a crowd logged one line each. Unknown hit-zone tags are
  now one line for each kind of enemy.
- **Players and enemies climb a step from a ramp.** Walking uphill, a body was
  stopped by a curb or stair that it climbs from level ground, and an enemy by
  even the lowest one. It now climbs up to its full step height, counted from the
  ground at the foot of the step.
- A brush side that leans a couple of degrees off square no longer stops
  `prl-build` with "inverted bounds". Before, the farther such a brush was from
  the map's origin, the more likely the build was to fail, and a build that
  passed could still take the space beside it as smaller than it is.
- A TypeScript level script can import another level script's `setupLevel` under
  an alias and call it from its own. Before, the two became one function that
  called itself, and the level's build crashed.
- A TypeScript or JavaScript script that calls itself without end fails with an
  error naming the script. Before, on Windows, it could crash the build or the
  game.

## 0.5.0 — 2026-12-29

Melee weapons, particle effects, skies, see-through fences and glass, weapon
animations, prefabs and map checks, pictures and video from a scripted run, and
a security fix for mod scripts. Every level needs rebuilding.

### Upgrading

1. **Rebuild every level.** The engine refuses a level built by 0.4.0 or before,
   naming the section that is missing and asking for a rebuild.
   `bin/postretro dist` rebuilds every level it ships. A rebuilt level records
   how steep its ground is, so enemies route by slope, and `nav_max_slope`
   defaults to 70 where it was 45. See "Slopes in enemy routes" in
   `docs/level_design.md`.
2. **Set TrenchBroom up again.** Run `bin/postretro trenchbroom install` from
   your project. It adds `blocking_volume`, `level_seam_prefetch`, the
   `target_scope` key and the new emitter keys, and offers the Valve map format
   first for a new map.
3. **Check which textures now have holes.** The alpha of a world texture's
   diffuse was ignored before. Now one texel with alpha 127 or less makes every
   world or mover brush wearing that texture see-through: it closes no room,
   casts no shadow, and shots and sight pass it. After the rebuild, read the
   see-through textures the Build Summary lists. For one you meant to be solid,
   fill in the PNG's alpha, or set `surface = "opaque"` on it in
   `materials.toml`. Then run `bin/postretro map leaks` on the map, since a
   brush that closes nothing can open a leak. See "Fences, Grates and Glass" in
   `docs/level_design.md`.
4. **Check the switch speed of an NPC that swaps on a clip's event.** A `wield`
   activity whose clip times the swap now plays at the NPC's
   `weaponSpeed.switch`, where before the speed left it alone. At `switch: 2` the
   weapon changes hands in half the time. An NPC with no `weaponSpeed` is
   unchanged. See "components.weaponSpeed" in `docs/scripting-reference.md`.
5. **Look at any skinned viewmodel in first person.** It now draws in the pose
   its joints rest in, where before it drew in the pose its mesh was bound in.
   The two are the same in most exports. If the weapon moved, correct its
   `placement`, or its rest pose in the source file. A rigid viewmodel is
   unchanged.
6. **Package your game again for every co-op player.** This version does not
   connect to a 0.4.0 host or client.
7. **Name unnamed reactions that must each run.** Two unnamed reactions with
   the same body now count as one and run once, where both ran before. Give
   each a name to keep both. See "Named and unnamed reactions" in
   `docs/scripting-reference.md`.
8. **Write `members:` where a `postretro map` script selects a group's
   contents.** `group:`, `layer:` and `link:` now select the groups and layers
   themselves, so `remove group:booth` takes the group whole. Use
   `members:booth` for what it holds. Several descriptors in one command now
   select all they name, where they matched nothing before. See "Selecting"
   in `docs/map-agent-guide.md`.
9. **Replace a player's `ground.maxSlope` with `movement.slopes`.** A leftover
   `maxSlope` fails load. Delete it to take the default: full speed to 50°,
   standing still at 69° and slipping by 70°. To keep a hard limit, say at 45°,
   write `slopes: { climbAngle: 45, falloff: [{ degreesPast: 0, speedScale: 1 }] }`.
   See "Slopes" in `docs/scripting-reference.md`.
10. **Move `knockback` and `spacingRadius` to `movement`.** An enemy's
    `behavior.knockback` and `behavior.spacingRadius` go in a `movement` block
    beside `behavior`, and a player's `movement.capsule.spacingRadius` becomes
    `movement.spacingRadius`. The values stay the same. The old places fail load.
    See "An enemy's `movement` block" in `docs/scripting-reference.md`.
11. **Take player fields out of any descriptor with `behavior`.** One with both
    `behavior` and a player's `movement` used to spawn as a player. It is now an
    enemy, and a player field such as `capsule` in its `movement` fails load.
    Drop `behavior` to keep a player.
12. **Set `air.climbJumpCap` to 0 to keep every jump the height it was.** A jump
    while running uphill now rises higher than one on flat ground. See "Jumping
    uphill" in `docs/scripting-reference.md`.
13. **Check any ledge just taller than a step.** Players and enemies no longer
    step onto a ledge more than 1 cm taller than their step height, where before
    they climbed one up to about 10 cm taller. Lower the ledge, or raise the
    player's `ground.stepHeight` or the map's `nav_step_height`.
14. **Give a runspec's `aim` two angles.** A headless run now refuses
    `aim.origin` and `aim.direction`, naming them as unknown fields. Write
    `aim: { yaw_deg, pitch_deg }`, both in degrees. For an old `direction` of
    `[x, y, z]`, `yaw_deg` is `atan2(-x, -z)` and `pitch_deg` is
    `atan2(y, sqrt(x² + z²))`, from −89 to 89. Drop `origin`: shots start from
    the player's eye, wherever they have moved to. Where `origin` was not at the
    eye, work the angles out again from the eye to the target. For a `direction`
    straight up or down, write the last heading as `yaw_deg` and 89 or −89 as
    `pitch_deg`.

    Two runs that already parse may play out differently. Until its first `aim`,
    a run now faces the way the spawn does, where it faced −z before: to keep
    that, aim at `yaw_deg` 0, `pitch_deg` 0 on tick 0. And a teleporter's turn
    now lasts until the next `aim`: to undo it, repeat the `aim` on the tick
    after the teleport. See "Commands" in `docs/agent-runs.md`.
15. **Move every particle emitter to a named effect.** Declare the look with
    `defineParticles`, list it in `defineMod`'s `particles`, and name it:
    - A `billboard_emitter` names it in `particles`. Its old keys (`rate`,
      `lifetime`, `sprite` and the rest) do nothing, and each warns at level load.
    - `components.emitter` is `{ particles, rateScale? }`, a projectile's
      `visual.trail` is the effect, and a status's `presentation.emitter` is
      `presentation.particles`. The old fields fail load.
    - `emitter()`, `smokeEmitter`, `sparkEmitter` and `dustEmitter` are gone.
    - `setEmitterRate` takes `{ scale }`, a multiple of the authored rate, where it
      took `{ rate }`. An emitter's `setSpinRate` is gone; a mover's stays.
    - `getMapEntities("emitter")` gives each `component` as `{ particles, rateScale }`.
      The old fields are gone from it.
    - A placement's `initial_rate`, `initial_sprite` and other emitter overrides do
      nothing, and each warns. `initial_particles` and `initial_rate_scale` work.

    In the effect, `lifetimeMs` is in milliseconds, `spreadDegrees` and
    `spinDegreesPerSecond` are in degrees, and `gravityScale` is the old `buoyancy`
    with its sign turned round. See "Particle effects" in
    `docs/scripting-reference.md`.
16. **Move `damage`, `maxRange` and `damageType` off every enemy attack.** They
    fail load there now, and the message names the attack. Declare a strike and
    name it on the attack:

    ```ts
    // before
    const slam = defineAttack({ damage: 14, maxRange: 3.5, damageType: shock, cooldownMs: 1800 });
    // after
    const smash = defineStrike({ arc: 140, reach: 3.5, damage: 14, damageType: shock });
    const slam = defineAttack({ strike: smash, cooldownMs: 1800 });
    ```

    `arc` is new and required: how wide the swing is, in degrees. The attack keeps
    its pace and its reach on level ground, with four differences. It hits
    everyone in reach and in the arc, not only the target. It counts height, so an
    enemy no longer swings at someone on a ledge above it. With a clip's `hit`
    event it swings at that moment even when the target has stepped away. And it
    hits what a shot can: give a player whose `health` has no `hitbox` one. See
    "Attacks" in `docs/scripting-reference.md`.
17. **Check the `standoffDistance` of enemies that chase.** An enemy whose
    standoff equals its reach can settle just outside it and never swing. Set
    `standoffDistance` to 0.8 of the strike's `reach` or less. See "Reach,
    `queueRange`, `standoffDistance` and `engagementRadius`" in
    `docs/scripting-reference.md`.
18. **Check behavior that counts on a target switch during an attack.** An enemy
    now keeps its target from the start of a tell until the attack and its
    recovery end. Before, a nearer player or one who hurt it could take over the
    tell or cut a burst short. Your own rows still end an attack where they did.
    See "An enemy keeps its target through an attack" in
    `docs/scripting-reference.md`.
19. **Rename any entity of yours called `fists`, and choose your quick melee.**
    `fists` is now the SDK's own weapon, and every player with an `inventory` can
    swing it once `quick_melee` is bound. The engine binds nothing by itself. For a
    game without it, set `inventory.quickMelee: false` and name none on a weapon. The
    controls panel lists the command until you do. See "Quick melee" in
    `docs/scripting-reference.md`.
20. **Fix misspelled `inventory` fields.** A key the block does not know now fails
    load, where it was ignored.
21. **Add `--core-root` to a `prl-build` command of your own.** Point it at the
    SDK's `core/` folder, so the engine's own sprites bake beside your mod's.
    Without it the build warns, and the engine reads those sprites from their
    PNGs. `bin/postretro dist` passes it already.
22. **To script a sky, add its module to your `tsconfig.json`.** Under
    `compilerOptions.paths`, give `postretro/sky` the same value `postretro` has,
    or your editor will not find the module. `sdk/templates/tsconfig.json` shows
    it.

### Added

- Melee weapons. `resolution: "melee"` makes a weapon that swings: its actions
  list strikes from `defineStrike`, each with its own arc, reach, damage and
  timing. Several strikes make a combo, attack modes make stances with a pose of
  their own, and a clip's `hit` span times the swing. `weaponSpeed.attack` speeds
  it up. Enemies swing strikes too, with their bodies or with a weapon they carry.
  See "Strikes and melee weapons" in `docs/scripting-reference.md`.
- Several hits in one enemy swing. An attack's `at` takes a list of clip events,
  `at: ["hit_right", "hit_front", "hit_left"]`, and the attack hits at each, on
  one turn and one cooldown. See "Several hits in one clip" in
  `docs/scripting-reference.md`.
- Quick melee. `inventory.quickMelee` names a melee weapon the player swings
  without putting the one in hand away, and a weapon's own `quickMelee` replaces it
  while that weapon is in hand. It can swing beside the weapon in hand, which dips by
  `viewmodelMotion.quickMelee`, or move that weapon by a clip or a pose, as a rifle
  butt does. Bind the new `quick_melee` command in your `input` block to use it. A
  runspec's command entry takes `quick_melee` too. See "Quick melee" in
  `docs/scripting-reference.md`.
- Wind-up clips. An action's `charge` takes a `view` and a `body` clip, shown while
  the button is held, on guns and melee weapons alike. See "A wind-up for a charge"
  in `docs/scripting-reference.md`.
- `alt_fire` in a runspec's command entry holds the secondary trigger, so a
  headless run can use a weapon's secondary action or change its mode. See
  "Commands" in `docs/agent-runs.md`.
- A run's document lists every strike's timing under `strikes`, and says whether a
  clip or your numbers set it. See "Strikes" in `docs/agent-runs.md`.
- `knockback.direction` pushes the way you say, relative to the attacker: up, to
  one side, or back toward them. See "Hit and blast knockback" in
  `docs/scripting-reference.md`.
- An attack mode takes `clips`, the pose its weapon rests in while the mode is on.
  See "Stances for a melee weapon" in `docs/scripting-reference.md`.
- Particle effects. `defineParticles` names an effect made of layers, and map
  emitters, entities, projectile trails and statuses throw it. A turned
  `billboard_emitter` turns its particles with it. A hit throws the effect of the
  surface or the body it strikes, by damage type where you say so, and a weapon can
  add its own or replace it. With nothing declared, hits throw sparks, chips, dust or
  blood by surface and body, where each threw the same spark burst before. A
  reaction throws an effect with `spawnParticles`. Put `options.particleQuality` on
  your options menu, and match sprites to your textures with
  `render.particles.pixelsPerMeter`. See `docs/particles.md`, and "Particle effects" in
  `docs/scripting-reference.md` and "Particle Emitters" in `docs/level_design.md`.
- Skies. A texture that `materials.toml` gives a `sky` key shows a sky from
  your mod's `skies.ts` or `skies.luau`: flat layers of your own images, with
  controls a level script moves for a blackout, a falling tower or a storm. A
  `light_sun` shines in through sky faces, and the SDK engine redraws the sky
  when you save its script or an image. See `docs/skies.md`, and "Skies" in
  `docs/scripting-reference.md` and `docs/level_design.md`.
- Climbing ability per character. `movement.slopes` gives each player class and
  each enemy its own `climbAngle`, and a `falloff` curve past it: slowing, then
  standing without climbing, then slipping, then losing its footing. A dash or a
  slide gets no higher up such a slope than a running start. See "Slopes" in
  `docs/scripting-reference.md`.
- Uphill jumps. A jump from the ground adds the speed the player was climbing at,
  up to `movement.air.climbJumpCap`, which defaults to `jumpVelocity`. See
  "Jumping uphill" in `docs/scripting-reference.md`.
- Enemies take a `movement` block beside `behavior`, holding `slopes`,
  `knockback` and `spacingRadius`. See "An enemy's `movement` block" in
  `docs/scripting-reference.md`.
- Copy a group and each copy works on its own. A door, lift or teleporter
  copied in TrenchBroom keeps to its own waypoints, mover and destinations,
  with no key changed: `path`, `next`, `carrier`, `target` and `landmark` take
  the closest match, looking outward from their own group. `target_scope` =
  `group` on a `switch` or `trigger_volume` keeps its `target_tag` inside its
  group. The build warns about a copy wired to another copy, or refuses it. Run
  `bin/postretro trenchbroom install` again for the `target_scope` key in
  TrenchBroom. See "Copying a Group" in `docs/level_design.md`.
- `getMapGroups(name)` gives a level script every map group with that name, and
  each one's `getMapEntities` answers only for what is inside it, so one loop
  wires every copy of a trap. See "getMapGroups" in
  `docs/scripting-reference.md`.
- Fences, grates and glass. A world texture whose diffuse has holes draws with
  them cut away, and shots and sight pass it. One that `materials.toml` declares
  `surface = "translucent"` draws as glass, which stops shots and lets enemies
  see through; they hold their attacks behind it. `shots` and `sight` there
  change either rule for a texture. Light passes both, and bodies stop at both.
  See "Fences, Grates and Glass" in `docs/level_design.md`.
- Gates and glass doors. A mover behaves by its textures too, at rest and in
  motion: a cutout one shows its holes and passes shots and sight, and a glass one
  stops shots and passes sight. Such a mover brush seals no doorway and blocks no
  light. Each brush counts alone, so a glass panel in an opaque frame works. See
  "See-through movers" in `docs/level_design.md`.
- Far grates hold still. A fence or grate with a height map, seen at a slant from
  far off, is drawn with its holes shut in one even shade, but only where its own
  walls would hide what is behind them. Seen square on, its holes stay open at any
  distance. A grate with no height map is never filled. See "Depth in holes and
  cracks" in `docs/level_design.md`.
- Text shadows. UI text that is not inside a filled container draws with a dark
  outline and a soft shadow, so it reads over any scene. `textShadow` in a theme
  sets that `default` and names others. The `textShadow` prop on `Text`,
  `Button`, `Slider` and `Glyph` takes a token, a shadow of its own, or
  `"none"`. See "Text shadows" in `docs/scripting-reference.md`.
- Weapon clips. A weapon's `clips` block names an animation for what it is doing:
  idle, fire, reload, draw and put away. `view` entries play clips of its own
  viewmodel, and `body` entries play states of the player's
  `mesh.animations` over the running legs. An event in a clip can play a sound,
  and in first person can run a reaction. A weapon without `clips` moves and
  sounds as before. See "Weapon clips" in `docs/scripting-reference.md`.
- First-person arms. `components.arms` on a player names one arms model, whose
  hands hold the grips of whatever weapon is up. See "First-person arms" in
  `docs/scripting-reference.md`, and "Weapon viewmodels and arms" in
  `docs/character-animation.md` for what the models must carry.
- Spans in clips. An event in a glTF clip may carry an `end`, in seconds.
  A span named `release_l` or `release_r` takes that hand off the weapon.
- Invisible walls. A `blocking_volume` brush stops players and enemies, or only
  the kind its `blocks` key names, and lets shots, sight, light and sound
  through. Enemies plan their routes round one that stops them. In the
  SDK engine, Alt+Shift+B outlines them. See
  "Invisible Walls: Blocking Volumes" in `docs/level_design.md`.
- A headless run draws pictures. A `capture` section in the runspec writes a PNG
  at each tick you name, from the player's view, with the first-person weapon if
  you ask for it, or from a camera you place. It shows play as it stands then:
  particles, dynamic lights, fog, ghosts and animated characters. Such a run
  needs a GPU; one without the section still needs none. See "Captures" in
  `docs/agent-runs.md`.
- A headless run records a video. `capture.video` in the runspec writes a span
  of the run as an MP4 at 60 frames a second, from the player's view or from a
  camera that stands still or flies through poses you list. The MP4 needs your
  own ffmpeg, from your `PATH` or named with `--ffmpeg`. See "Video" in
  `docs/agent-runs.md`.
- Contact sheets. `sheet` in `capture.video` writes one PNG of stills spread
  over the video, each labelled with its tick, for a coding agent or a report
  that cannot play a video. It needs no ffmpeg. See "The contact sheet" in
  `docs/agent-runs.md`.
- Slow motion. `slow` in `capture.video` shows spans of ticks 2 to 60 times
  slower, with everything that moves drawn between ticks too. The game runs as
  it did, so the document stays the same. See "Slow motion" in
  `docs/agent-runs.md`.
- Captures work on a machine with no GPU. Install Mesa's software Vulkan driver
  (`mesa-vulkan-drivers` on Debian and Ubuntu) and `--capture` and a runspec's
  `capture` section draw on it, with nothing to set up. Every capture PNG now
  names the adapter that drew it. A capture of a level too big for the device
  fails and names what the picture would lack, where it used to leave that out
  with only a logged error. See "Machines without a GPU" in
  `docs/agent-runs.md`.
- A capture scene takes `surface_depth_range`, a number from 0.25 to 10: how
  far off height maps keep their depth, as a multiple of each material's own
  fade distance. Without it a capture renders at 1, as before. See
  `docs/agent-runs.md`.
- A runspec switches weapons. `select_slot` on a command is a press of that
  slot's number key. See "Commands" in `docs/agent-runs.md`.
- An activity can declare `staggered: true`, for a knockdown, a stun or a pose
  held until a reveal. Entering it ends the attack in progress. Until it leaves,
  the enemy attacks nothing, keeps its target, does not turn to it and ignores a
  script's animation switch, while hits still land. Load rejects an attack, a
  stance or an `attackTurn` inside one, and warns when no row leads out. See
  "Staggered activities" and "Recipe: poise and a knockdown" in
  `docs/scripting-reference.md`.
- `postretro map` starts a level and organizes it. `new` writes an empty map
  for your project's TrenchBroom game, in the Valve format unless you ask for
  Standard. `group` and `layer` make groups and layers, `put` moves objects
  between them, and `ungroup` dissolves a group, each as TrenchBroom writes it.
  `clone --linked` makes copies of a group that follow it, and `unlink` lets
  one copy differ. An edit reports each light that starts or stops riding a
  mover because of its group. New selection terms: `members:` for what a group
  or layer holds, and `normal:` for faces on one axis. Options also read as
  `--name=value`. See "Starting a map" and "Groups and layers" in
  `docs/map-agent-guide.md`.
- `postretro map apply <map> <recipe>` runs a text file of edit commands on one
  map as one write. Each line works on what the lines above it left, and
  `<name> = <command>` names what a line adds, for later lines to select as
  `@<name>`. A refusal on any line writes nothing. See "Several edits as one"
  in `docs/map-agent-guide.md`.
- Prefabs: a group kept in a file of its own, `prefabs/<name>.prefab.map`, to
  place in any map of the mod. `postretro map extract` makes one from a group,
  `place` puts an instance in a map, and `update-prefabs` brings instances up
  to date after the prefab changes, leaving any you edited. `protect` lets each
  instance keep its own value for a key, and `unprotect` undoes that. `ls` and
  `check` report each instance that is out of date, edited or missing its
  prefab. A map builds without its prefab files. See "Prefabs" in
  `docs/map-agent-guide.md` and in `docs/level_design.md`.
- `postretro map check <map or folder>` lists what is wrong with a map before
  it is handed on: the tool's own findings beside the compiler's refusal,
  leaks and warnings, each with what mends it. It exits 1 on an error and 0
  on warnings alone. The starter's `AGENTS.md` makes it an agent's last step
  on a map, and says how to use prefabs; copy both into an existing project's.
- `postretro map`'s edit verbs check keys against your project's FGDs as well
  as the engine's, so an entity class of your own takes its own keys without
  `--undeclared`.
- TrenchBroom offers the Valve map format first for a new map. Run
  `postretro trenchbroom install` again to get it.
- `billboard_emitter` and `prop_mesh` declare `_tags` in `postretro.fgd`, which
  the engine already read.
- `prl-build` warns about a closed door that stops just short of its frame.
  When a `kinematic_mover` that fills its doorway leaves a gap of up to 10 cm
  you can see straight through, the room behind it keeps drawing. The warning
  names the mover and says where each gap is. See "Cells and Portals" in
  `docs/level_design.md`.
- The build works out what each seamless `level_seam` will cost. Crossing one
  without a loading screen is not in the game yet, so nothing changes in play.
  The Build Summary prints a line for each with its window and this map's share
  of memory, reading "at least" when scripts may load more. It warns when a
  share is over half of what two maps can have between them, and when a seam
  has no window because none of its space can hold a player.
- `level_seam_prefetch` will mark where the next map starts loading. Draw the
  brush over the space a player crosses on the way to a seamless seam, and set
  its `seam` key to the seam's `name`. Run `bin/postretro trenchbroom install`
  again to get it. The build fails when `seam` names no seam in the map, or when
  two brushes name the same seam. It ignores the brush, with a warning, when the
  seam is classic. See "Seamless seams" in `docs/level-seams.md`.

### Changed

- An enemy's swing is committed. Setting `aggro: false` on an enemy partway
  through a swing lets it finish, and it stands down then. An enemy still in its
  tell, or firing a gun, stands down at once as before. See "A swing is
  committed" in `docs/scripting-reference.md`.
- Players and enemies climb ramps and stairs at their own speed. Before, no climb
  rose faster than about 1.2 m/s, so a run up a 30° ramp fell to a crawl, and
  ordinary stairs could stop one. Landing on a ramp now keeps your speed. Treads
  shallower than the player is wide still cost some.
- Each enemy plans its routes by its own `slopes`: where it chases,
  `brain.targetReachable`, the combat slots it takes and where a leap lands. An
  enemy whose leap has no route to its landing spot stands. See "An enemy's
  `movement` block" in `docs/scripting-reference.md`.
- A script reload updates a live enemy's whole `movement` block on the next tick,
  as it does a live player's. An entry the reload drops goes back to its default.
- Two waypoints, or two `teleport_destination`s, may share a name, where a
  repeated name always failed before. The build fails when a key names two
  equally close ones, or one mover's path reaches two waypoints of one name. A
  `level_seam`'s `name` stays unique in its map.
- Height maps keep their depth ten times as far off as before, wherever the
  player's Surface Depth option is on: ten times each material's own fade
  distance. The holes of a fence keep theirs at any distance, until their texels
  are too small on screen to show it; the entry on far grates says what happens
  then. See "The player's setting" in `docs/level_design.md`.
- Relief from height maps on solid walls, floors and glass flattens sooner where
  its texels get small on screen, so distant fine textures no longer crawl as the
  camera moves. It starts to go at about 1.2 texels to a screen pixel and is gone
  by about 2.8, where it went from 2 to 8 before. The holes of a fence keep their
  old range. See "The player's setting" in `docs/level_design.md`.
- UI text on no filled container now draws with a shadow, in your mod's screens
  and the engine's own. To keep the old look, set `textShadow: "none"` on the
  widget, or give your theme a `default` shadow whose color has zero alpha.
- An impact policy's effects now run in the order you wrote them, first to
  last. This can change an existing mod: a `playAnim` written before a
  `setHealth` that heals a killed enemy now plays on a dead one, and is dropped
  when the enemy recovers. Move it after the heal. See "Impact policies" in
  `docs/scripting-reference.md`.
- A script's animation switch on a living enemy is now a short flinch that
  always ends by itself. `playAnim` and `setAnimationState` stop the enemy and
  its attack until the clip has played through or 600 ms have passed, whichever
  is sooner; then it draws its own animation and carries on. Before, the enemy
  could freeze on the clip's last frame and hold its fire until its activity
  changed. If a script held a living enemy in a pose this way, use a staggered
  activity on a marker status instead. See "Flinches" in
  `docs/scripting-reference.md`.
- An enemy whose own switch to an activity's animation failed holds its fire
  until one succeeds, so one whose model did not load fires nothing. Its
  strikes still land.
- Large UI text, 32 screen pixels high and up, puts its letters on whole pixels,
  so a screen of new text costs less to draw the first time. Text widths can
  differ by up to about 3% between resolutions, and boxes sized to text follow.
  Leave a little room where a long line must fit a fixed width.
- Players see a loading bar only if your loading screen draws one. The engine's
  own `loadingScreen` is now the logo alone, at the size the boot splash draws
  it. The authoring engine draws its own thin progress bar over any loading
  screen, along the bottom of the window; a player payload never does.
  `loading.progress` is unchanged. See "Loading screens" in
  `docs/scripting-reference.md`.
- `levelLoad` reactions run on the frame that first shows the level. Before,
  they ran while the loading screen was still up. A loading tree no longer sees
  what they write, and a load cancelled before that frame never runs them.
- The build now refuses a brush thinner than 1 mm (a twenty-fifth of a map unit)
  in a fluid, gravity or push volume, a teleporter, a level seam or a ghost
  link. The error names the entity and the brush.
- An item a player drops never lands past something that stops the player. It
  lands on the near side of a wall, a closed door or a `blocking_volume` that
  stops players, or stays in hand when there is no room. Before, it could land
  behind a thin wall, a low wall or a closed door, out of the player's reach.
- The first bake after moving to this version redoes some cached work, lightmaps
  among it. It is slower once.
- Niches, vents and slits smaller than 0.1 m² show what is behind them. The
  build used to leave such an opening out, so the player saw the background
  colour through it, light stopped at it, and a `stream_split_volume` across
  one failed the build. Compile a map again to pick this up. The same goes for
  a small gap at a closed door, which now draws the room behind it.
- At most 48 dynamic spot lights cast shadows at once, down from 96, which frees
  192 MiB of video memory at the default shadow quality. The lights that matter
  most from where the player stands keep their shadows. One past the limit still
  lights surfaces, but shines through walls and shows no beam in fog.
- `postretro map` judges a reference by what it reaches, as a build does, not by
  its text. A rename or removal refuses when a reference loses what it reached,
  even if another copy of the group holds the same name, and `--with-refs`
  rewrites those references alone. Any other edit that turns a reference to
  another target says so. See "References" in `docs/map-agent-guide.md`.

### Fixed

- An enemy whose release repeats with a burst weapon fires its burst on every
  pass. Before, it stopped once it had fired as many shots as the release has
  passes.
- A script reload that edits a player's `movement` reaches players at any height.
  Before, one whose new capsule reached below world height 0 kept the old values,
  and one on a higher floor sank into it if the capsule grew. The feet now stay
  where they were.
- Enemies find their way to any place the navmesh joins to where they stand.
  Before, a route round a corner, beside a ramp or through a doorway about as
  wide as the enemy could come back as none, and the enemy stood still.
- A target out of an enemy's reach no longer slows the game down. Each enemy
  searched everywhere it could walk before it gave up.
- A ramp that passes over open floor joins it at its foot. Before, `prl-build`
  could cut such a ramp off, shallow ones most often.
- **Security:** the JavaScript engine that runs mod scripts had memory-safety
  bugs (RUSTSEC-2026-0709) that a hostile mod could use to corrupt the game's
  memory. 0.4.0 and every earlier version are affected. If you ship a game on
  one, rebuild your payload with this version.
- A planar mirror, such as still water at the `"very_high"` reflection tier,
  shows the shadow a character casts from a baked light on the same frame the
  main view does. Before, the reflection took it up a frame late, and a frame
  capture that drew a single frame left it out.

## 0.4.0 — 2026-12-24

### Upgrading

Levels compiled with 0.3.0 still load, with no need to compile them again. A
model may need baking again (step 11).

1. **Set TrenchBroom up with the new command.** If you added classes to a
   copy of `postretro.fgd`, first move them into an FGD of your own and list
   it under `[trenchbroom] definitions` in `postretro.toml`. Then, from your
   project root, run `bin/postretro trenchbroom install` (from your own
   repository, the install's `bin/postretro`), and restart TrenchBroom. If
   you installed the game by hand, the command refuses the hand-made folder:
   run it again with `--force`, which replaces `GameConfig.cfg`,
   `postretro.fgd` and `assets/` and keeps your compilation and engine
   profiles there. Your maps keep opening: the game is still named
   `Postretro` unless you name it.
   See "Setting Up TrenchBroom" in `docs/level_design.md`.
2. **Remove any key `postretro.toml` refuses.** The manifest now refuses a
   table or key it does not know, where it ignored one before, naming it and
   the key it is closest to. Fix the spelling, or remove the key.
   `postretro map`'s edit verbs now read it too, and refuse to edit a map
   below one that does not read.
3. **Give an NPC that fights with two weapons equipment sets.** An archetype
   without `equipment` whose attacks name two weapons not built into its rig
   now fails load, naming the archetype and the weapons, since nothing says
   which one is in hand. Declare its loadouts with `defineEquipment`, then
   switch weapons with a `wield` action or step. See "NPC equipment sets" in
   `docs/scripting-reference.md`.
4. **Give every stance rest a way out its NPC can fire.** A row to an attack
   whose weapon fires no projectile in the attack's mode now counts as no way
   out. A rest left with no other way out fails load, naming the archetype and
   the rest, where before it loaded and the attack fired nothing. So does a
   graph whose initial activity, or an initial it seats from there, is such an
   attack. Give the attack a mode with a `projectile`, or the rest another
   row.
5. **Import the combat verbs from `postretro/combat`.** `defineFaction`,
   `sentiment`, `setSentiment` and `adjustSentiment` moved there from
   `postretro` and `postretro/ui`, and from the Luau bare globals: in Luau,
   `require("postretro/combat")`. An existing project adds a
   `postretro/combat` entry to its tsconfig `paths`, as `sdk/templates/tsconfig.json`
   does. See "Friendly fire" in `docs/scripting-reference.md`.
6. **Declare a same-faction row if your mod relied on infighting.** By
   default a hit between two members of one faction now lands nothing and its
   shot passes the body, where before it landed. Declare the row, e.g.
   `friendlyFire(raiders, raiders, { damage: 1 })`. Players are in the player
   faction, so co-op teammate damage is off by default.
7. **Set `lowerMs` and `raiseMs` to 0 where a switch must be instant.** A
   weapon that sets neither now takes 150 ms to lower and 200 ms to raise,
   where it swapped at once before, and it cannot fire meanwhile. This holds for
   NPCs' weapons too. See "Switching time" in `docs/scripting-reference.md`.
8. **Keep `lowerMs` and `raiseMs` at 60000 or less.** A weapon that authors a
   longer lower or raise now fails load, naming the weapon and the field, where
   it loaded before.
9. **Check any `border` your UI already sets.** It was ignored before and now
   draws. List its `texture` in `uiImages`, or the panel gets a magenta rim, and
   replace any negative `slice` value, which is now refused. Remove a `border`
   you do not want drawn. See "Framed panels" in `docs/scripting-reference.md`.
10. **Rename a top-level `glow` in a TypeScript script.** The SDK now declares
    that name, so a script that declares its own fails to load with
    `redeclaration of 'glow'`.
11. **Bake your models again if any has `_n`, `_s`, `_p`, `_t` or `_e` PNGs
    beside its base-color PNG.** They were ignored before and now are part of
    the model's material, so until you bake, that model draws a placeholder
    texture. Compiling a map bakes the models it places, and
    `bin/postretro dist` bakes every model it ships. For any other model, run
    `bin/postretro bake-model-textures <scene.gltf>`. Each of these maps must
    be the base color's size, and every one but `_e` must be linear, not
    sRGB-tagged. See "Model Materials" in `docs/level_design.md`.
12. **Remove `components.faction` from a player descriptor.** A descriptor
    with `components.movement` that declares a faction now fails load, naming
    it. Every player is in the player faction; name `playerFaction` in your
    sentiment and friendly-fire rows.
13. **Package your game again for every co-op player.** This version does not
    connect to a 0.3.0 host or client.

### Added

- Animated glow on an entity's model. A `glow` on an entity's mesh, on one of its
  animation states, on a weapon or on a projectile's model pulses, flickers or
  follows a curve you write, with an optional tint. A weapon's glow can follow
  its heat, held charge or cell. One with no `heat` resource can still warm as it
  fires, with `visualHeat`. `followGlow` makes a projectile's light follow its
  body. The photosensitivity limiter covers all of it. See "Model
  glow" in `docs/scripting-reference.md`. A capture scene's `model_glow` key
  stands in for a script's glow on placed props; see `docs/agent-runs.md`.
- The first-person weapon moves. It lowers and raises on a switch, lowers while a
  climb blocks fire and dips beside a quick melee, with nothing to author.
  `viewmodelMotion` on a weapon and `defaultViewmodelMotion` in `defineMod`, built with
  `defineViewmodelMotion`, tune that and add look lag, fire and landing kicks,
  a reload dip and an idle drift. See "First-person weapon motion" in
  `docs/scripting-reference.md`. Look lag, the kicks and the idle drift follow
  the player's view-feel scale, and reduce motion removes them.
- Framed UI panels. The `border` on `Panel`, `VStack` and `HStack` now draws its
  texture, where before it was accepted and ignored. `slice` cuts the image in
  its own pixels, corners keep their size as the panel grows, and `tint` colors
  the art. Two new fields are optional: `scale` sets the size the corners draw
  at, and `drawCenter: false` leaves the middle to `fill`. See "Framed panels"
  in `docs/scripting-reference.md`.
- Font weight and italics for UI text. `Text` takes `fontWeight`, a theme
  token or a number, and `fontStyle: "italic"`. Themes gain a `fontWeight`
  group with `regular` and `strong`, and Inter and JetBrains Mono now draw at
  every weight they come in. A family in `fonts` may give one file per weight,
  and its italics, or one variable font file. The family name you write is now
  the one that counts, where a font whose own name differed was skipped before.
  See "Font files" in `docs/scripting-reference.md`.
- Friendly fire. `friendlyFire(from, to, { damage, knockback?, dispatch?,
  shots? })` rows and `friendlyFireDefaults` in `defineMod` decide what a hit
  between factions does, and whether its shot passes the body. The
  `setFriendlyFire` reaction step rewrites a pair's row in play.
  `impact.target.grantHealth` heals a protected ally, and `impact.damageScale`
  reads the row's scale on a hit. A sentiment row's `tolerance` is optional,
  and both sentiment and friendly-fire rows accept `playerFaction` and
  `defaultEnemyFaction`. See "Friendly fire" in `docs/scripting-reference.md`.
- Weapon speed from stats. `components.weaponSpeed` on a player or NPC takes a
  `switch` and a `reload` entry, each a number or an expression over slots or
  the entity's own state, that divides the `lowerMs` and `raiseMs`, and the
  `reloadMs`, of every weapon it carries. A change applies from the next
  switch, reload or shell. See "components.weaponSpeed" in
  `docs/scripting-reference.md`.
- NPC equipment sets. An archetype declares named sets of carried weapons, worn
  gear (`defineGear`) and defense-layer capacities with `defineEquipment`. The
  `equipment` key on an enemy placement or an `entity_spawner` picks a set;
  without one each NPC draws a set by weight. An NPC holds one weapon in hand
  and holsters the rest. It switches on a behavior's `wield` action or on
  `npcs(...).wield(weapon)`, and `npcs(...).equip(set)` changes its set
  mid-level. `carries` and `wields` read what it holds in guards. Co-op
  clients draw each NPC's weapons and gear. Run
  `bin/postretro trenchbroom install` again for the `equipment` key in
  TrenchBroom. See "NPC equipment sets" in `docs/scripting-reference.md` and
  "NPC Equipment" in `docs/level_design.md`.
- Models take the material maps world textures take. Put `_n`, `_s`, `_p`,
  `_t` and `_e` PNGs beside a model's base-color texture and the character,
  weapon or prop shows relief, highlights and glow; a glowing weapon in the
  player's hand blooms. Glow strength is `emissive` in the glTF material's
  `extras`. Only these PNG files count: a glTF's own normal, emissive and
  metallic-roughness textures are still ignored.
  `tools/gen_model_material_maps.py` writes a starting set from a painted base
  color, overwriting or deleting that texture's existing maps. See "Model
  Materials" and "Normal Maps" in `docs/level_design.md`.
- `postretro trenchbroom install` sets TrenchBroom up for the project it runs
  in, on macOS, Windows and Linux: the game, with your mod as its search path
  and your own FGDs' classes beside Postretro's, and its game path. Run it
  again after a newer SDK or a `postretro.toml` change. See "Setting Up
  TrenchBroom" in `docs/level_design.md`.
- `postretro.toml` takes a `[trenchbroom]` table: the game's name, your own
  FGDs, and the scale, offset and rotation a new brush face takes.
- `postretro map` edits faces. `retexture` sets the texture name on the
  selected faces, and `rename-texture` renames a texture in every map under
  the paths you give it, writing none if any map refuses. `face set` sets a
  face's offset, scale and rotation; `face align reset` gives it the
  alignment a new face takes, and `face align fit` scales the texture to
  repeat a number of times across it. `face copy` gives faces another face's
  texture and alignment, wrapped across the edge they share, as TrenchBroom's
  Alt-click and Alt-Shift-click do. A face edit inside a linked group lands
  in every instance, turned and mirrored ones included. `show` on a face
  gives its alignment as numbers: texels per map unit and repeats across the
  face. See "Retexturing and aligning faces" in `docs/map-agent-guide.md`.
- `postretro map` turns, mirrors and copies. `rotate` turns entities, brushes
  and groups by quarter turns about the vertical, `mirror` flips them across
  an axis plane, and `clone` copies them along a step, `--count` times. An
  entity's facing turns with it, textures stay locked, and without `--about`
  the pivot is TrenchBroom's. A copied group takes the ids TrenchBroom's
  Duplicate gives, so a copy of a linked instance stays linked. A copy that
  exactly duplicates another object, or that copies a locked region, refuses.
  See "Turning, mirroring and cloning" in `docs/map-agent-guide.md`.
- `--lightmap-first-generation <lightmap>,<mask>` starts each streamed
  level's lightmap and mask pools at those layer counts, so a camera-route run
  shows what a pool's growth, and the compactions after it, cost. A player
  build warns and ignores it. See "Starting the lightmap pools small for a
  growth test" in `docs/camera-routes.md`.
- `--sh-first-generation <slots>` starts each streamed level's probe lighting
  pool at that many probe slots, so a camera-route run shows what its growth
  costs. The pool now grows across several frames. A player
  build warns and ignores it. See "Starting the probe lighting pool small for
  a growth test" in `docs/camera-routes.md`.
- Camera-route report rows say what each frame's lightmap installs did. For
  the lightmap pool and the mask pool: `_repack`, `_repack_copies`,
  `_compaction_failed`, `_growth_layers_copied` and `_growth_layers_zeroed`.
  For the lightmap pools' hold: `lightmap_held`, `lightmap_post_hold_delta`,
  `lightmap_uncharged_bytes`, `lightmap_plan_in_flight` and
  `lightmap_plan_frames`. The schema stays
  `postretro.camera_route_playback.v2`, and no field is removed. See "The
  report" in `docs/camera-routes.md`.
- Camera-route report rows say what each frame's probe lighting drain did,
  as one group of fields: `sh_phases_ns`, the drain's CPU time per phase;
  the upload facts, such as `sh_stream_batches`, `sh_stream_build_ns` and
  `sh_batch_out`; the budget facts, `sh_budget_ns`, `sh_budget_raised` and
  `sh_landing_bound_bytes`; and the growth facts, such as `sh_growth_asked`,
  `sh_grew` and `sh_growth_slots_copied`. The schema stays
  `postretro.camera_route_playback.v2`, and no field is removed. See "The
  report" in `docs/camera-routes.md`.
- `python3 tools/playback_trace_reduce.py stages --record <report>` reads one
  camera-route report and names each CPU stage's slowest frame, the ten
  slowest frame times, and what those frames' streaming installs did,
  including the probe lighting drain's phases and growths. See "Finding the
  worst frames" in `docs/camera-routes.md`.
- With `POSTRETRO_TELEMETRY`, each `lightmap_streaming_window` event counts
  the lightmap pools' holds: `holds`, `hold_deferrals`, `holds_past_ceiling`
  and `miss_hold` in `delta` and `total`, and `longest_hold_frames` in `now`.
- Camera-route report rows say more of what each frame's streaming did, in
  `drain` unless noted. For the lightmap: `lightmap_installed_pairs` and
  `lightmap_waiter_pairs`, `lightmap_steps_ns`, the time in each step a frame
  limits, and `lightmap_steps_at_ceiling`, whether a count stopped it with
  work left. For the probe lighting: `sh_steps_at_ceiling`. For the
  reflection probes: `probe_admitted_items`, `probe_admitted_bytes`,
  `probe_installed` and `probe_evicted`, and in `cpu_ns` a `probe_drain`
  stage, with `probe_writes_us` in `gpu`. A Metal trace labels a reflection
  probe batch with the `probe` site. The schema stays
  `postretro.camera_route_playback.v2`, and no field is removed. See "The
  report" in `docs/camera-routes.md`.
- Camera-route report rows also carry, in `drain`, what the streaming time
  limits left for later and what waits on the background thread. For the
  lightmap: `lightmap_cut_pairs`, `lightmap_band_cuts`,
  `lightmap_entries_cleared`, `lightmap_table_write_runs`,
  `lightmap_stream_wait` and `lightmap_batches_out`, and the drain's time
  outside its limited steps by phase, `lightmap_phases_ns`, with the changes
  to wanted blocks it applied, `lightmap_target_units`. For the reflection
  probes: `probe_stream_wait`, `probe_batches_out`, `probe_plan_steps_ns`,
  `probe_plan_cut` and `probe_plan_steps_at_ceiling`. The `stages` report
  reads them beside the drain times. The schema stays
  `postretro.camera_route_playback.v2`, and no field is removed. See "The
  report" in `docs/camera-routes.md`.
- With `POSTRETRO_TELEMETRY`, each `lightmap_streaming_window` event counts
  the blocks that waited on the stream as `miss_stream` in `delta` and
  `total`.
- With `POSTRETRO_TELEMETRY`, each `lightmap_streaming_window` event counts
  the blocks the lightmap drain's time limit left for a later frame as
  `miss_frame_budget` in `delta` and `total`.
- With `POSTRETRO_TELEMETRY`, each `sh_streaming_window` event counts the
  probe clusters that waited on the stream as `miss_stream` in `delta` and
  `total`.
- A headless run's document has a `slots` section: the values in your mod's
  stores and the `player.*` values a HUD binds to, after the last tick. Set
  `"slots": false` in the runspec's `dump` to leave it out. See
  `docs/agent-runs.md`.
- The mouse sets sliders. Press anywhere on a `Slider`'s track with the left
  button, or hold and drag, in your menus and the engine's own, with nothing to
  author. Mouse, keyboard and gamepad now land on the same values, `min` plus
  whole steps, so a value off that grid moves onto it at the next step. See
  `slider` in `docs/scripting-reference.md`.

### Changed

- Streaming lighting and reflections hitches less. Uploads are prepared off
  the main thread, each frame spends a limited time on them, and a lighting
  pool grows across several frames. On a slow frame, new lighting or a
  reflection can show a few frames later than before instead of holding the
  frame.
- A character or model very close to the camera dissolves away, between 0.2 m
  and 0.11 m, instead of being cut open by the near plane.
- An impact policy can no longer write an entity's faction with `setState`.
  Change the relationship with `setSentiment` or `setFriendlyFire`.
- In a camera-route report, the `_admitted_` fields count what a frame's
  streaming was handed, which reaches the screen a frame or more later. Read
  what landed from `lightmap_installed_pairs`, `sh_installed_clusters` and
  `probe_installed`.
- Players and living NPCs keep a short distance from each other instead of
  walking through one another. A player pressing into an NPC or a teammate
  pushes them slowly aside, never over a ledge; an NPC stops at a player and
  never pushes them. A character that hunches, leans or is simply bigger sets
  `spacingRadius`, on an enemy's `behavior` or a player's `movement.capsule`, to
  keep cameras out of its face; see "Keeping players out of a model" in
  `docs/scripting-reference.md`. A player life state with `occupancy: false`
  takes up no space, so others walk through it. A downed or dead state normally
  wants that. See "Player life states" in `docs/scripting-reference.md`.
- An NPC's attack that cannot fire is skipped: the behavior takes its next
  row on the same decide, and an NPC already in that attack leaves it on its
  next decide. Before, the NPC entered the attack and fired nothing.
- `postretro.toml` refuses an unknown table or key, naming it and its closest
  match, in every command that reads it. `postretro map refs` refuses a
  project whose `postretro.toml` does not read, where it skipped the project's
  scripts before.
- A face a `postretro map` brush or cut verb makes takes the scale most of
  the map's faces of its texture hold, else the `[trenchbroom.face_defaults]`
  of the `postretro.toml` above the map, where it took scale `1 1` before.
  Offset and rotation come from that table too. The report names each field's
  source. See "New-face alignment" in `docs/map-agent-guide.md`.
- `postretro map`'s `brush --into`, `push`, `clip`, `carve` and `intersect`
  land in every instance of a linked group turned by quarter turns or
  mirrored, where such an instance refused the run before. One at any other
  angle still refuses.
- A `label:` term with a `*` or `?` that no label equals names the form that
  matches many, `key:label=<glob>`, in every `postretro map` command.
- `postretro map move` warns when a moved face's texture is not found, or
  its PNG cannot be read, since its offsets then wrap by 1. A moved Standard
  face's offsets are now the ones TrenchBroom 2026.2 writes; before, about one
  Standard face line in a thousand differed from them in the offset's
  fraction.
- Sprites (smoke, sparks) have one lighting path. A map compiled without
  their baked direct light, which `prl-build` warns about when it withholds
  it, shows them under ambient and dynamic lights only; a second, older path
  stood in before.
- `out_of_frame`, in a headless document and in a live channel's `dump`, names
  more of what is missing. A headless run now says it has no UI, and names
  these parts of play it skips: reactions to gameplay events, player events,
  `wait`s, state crossings, commands to the app, player respawns, teleporter
  commands, level seams, ghost links, a mover's auto-close, and the animation of
  lights, fog volumes, emissive volumes and emitters. A live dump no longer lists
  gaps that only a headless run has.
- A headless run's dump changes on a level with a light or an animated model, or
  whose NPCs use equipment sets or factions, since those now take effect (see
  Fixed, below). Entity ids move up by the number of lights in the map. Record
  any dump you compare against again.

### Fixed

- Loading a level no longer makes a frame wait while its textures and buffers
  go to the graphics card, so the loading screen keeps moving.
- A headless run now follows your mod's entity and faction declarations. NPCs
  with an equipment set fire and switch their weapons, and sentiment and friendly
  fire apply. Before, such an NPC fought as if unarmed, and every NPC treated the
  player as an enemy.
- Models animate in a headless run. An NPC draws, aims and flinches as in play,
  shoots from its weapon's muzzle, and takes hits where its animated body is.
  Before, every model stayed at its rest pose and an NPC shot from its eye.
- A headless run has the map's lights as entities, as play does, so a script can
  find and change them, and `out_of_frame` no longer lists `map_lights`. Before,
  `getMapEntities("light")` found none, and every entity had a different id than
  in play.
- The player's body faces and aims where a headless run's `aim` points. Before,
  it stayed aimed at yaw 0.
- A headless run's `aim` straight up or down keeps the player's heading. Before,
  it turned the player to face +z. A swimming player now dives or rises where
  the `aim` points; before, they swam level.
- An impact policy can change a per-player store value in a headless run, such
  as XP paid for a kill. Before, the engine skipped the write and the value kept
  its default.
- In co-op, a joining player's shots can hit another player. In 0.3.0 they
  passed through every other player whose model carries no hit zones, whatever
  the mod allowed. The shot now meets the player's `health.hitbox`, and friendly
  fire decides whether it stops there.
- The reference `stance_reference_enemy` no longer picks up a corpse as its
  target again after leaving it. If you copied its behavior, add
  `candidateFilter: candidate.died.not()`.
- A packaged Luau mod keeps its shared modules. `postretro dist` left out every
  `.luau` file under `scripts/`, so a level script that required one loaded with
  none of its behavior, and a start script that required one stopped the game
  from starting. All of the mod's `.luau` files now ship, as readable source.
  Package your game again to pick this up.
- `postretro dist` ships the levels named in a file your `start-script.luau`
  requires. Before, only paths written in the start script itself counted, and
  the others were left out with no error.
- An arrow key or gamepad step on a slider shows at once. Before, in a menu with
  nothing else going on, the value, readout and thumb stayed put until something
  else in the menu changed.
- Every menu runs clicks and nav presses in the order they arrive, and each acts
  on the button it landed on. A button that opens or closes a menu ends that
  frame's input, so a second quick press can't fire on the menu being left.
- A weapon whose raise was cut short by a switch or a drop no longer keeps the
  rest of that raise as fire cooldown. Before, it could not fire for that long
  the next time it was raised.

## 0.3.0 — 2026-12-12

### Upgrading

1. **Copy the TrenchBroom game again if you copied it.** `postretro.fgd` gained
   the `label` key and types `period_ms` as a float. If your games folder links
   to `sdk/TrenchBroom/`, there is
   nothing to do. If it holds a copy, replace the copy with the new bundle's
   `sdk/TrenchBroom/`, then redo your `searchpath` change if you made one.
2. **Inherit `MapLabel` in your own FGD classes,** if you add classes, so they
   get the `label` key too. See "Labels and your own entity classes" in
   `docs/level_design.md`.
3. **Accept the v2 camera-route report,** if your own scripts read one. Change
   the schema name they accept from `postretro.camera_route_playback.v1` to
   `postretro.camera_route_playback.v2`. The new report adds `pawn_hold`,
   `telemetry_run` and `memory_windows`, and each life-state entry gains
   `changes`, a list of what changed (`pawn`, `life_state`, `teleport` or
   `life_state_table`). No v1 field is removed.
   `tools/playback_trace_reduce.py` reads only v2, so play each route again to
   make a v2 report.
4. **Rename the streaming byte fields,** if your own scripts read the
   telemetry file. The `sh_streaming_window` and `lightmap_streaming_window`
   events now name each byte field's kind. In `sh_streaming_window`,
   `gap_bytes` is `gap_read_bytes`, `installed_bytes` is
   `installed_decoded_bytes`, `discarded_bytes` is `discarded_read_bytes`,
   `pool_growth_bytes` is `pool_growth_physical_bytes` and
   `largest_drain_bytes` is `largest_drain_decoded_bytes`. In
   `lightmap_streaming_window`, `resident_lightmap_bytes`,
   `resident_shadowmask_bytes`, `mandatory_lightmap_bytes` and
   `mandatory_shadowmask_bytes` each end in `_decoded_bytes` instead.

   The pool figures left their flat fields for `now.pools`, a list of pools
   whose bytes are physical. In `sh_streaming_window`, `pool_occupancy_bytes`
   and `pool_capacity_bytes` are gone. In `lightmap_streaming_window`,
   `pool_layers`, `pool_bytes`, `retiring_pool_bytes`, `headroom_texels`,
   `mask_pool_layers`, `mask_pool_bytes`, `mask_retiring_pool_bytes`,
   `mask_headroom_texels` and `growth_peak_bytes` are gone. The `mask_repacks`,
   `mask_compactions`, `mask_compaction_rollbacks`, `mask_growths` and
   `mask_peak_pool_layers` fields stay where they were. A final `partial`
   window has `pools` null.
5. **Rewrite `input.commands` as a list,** if your mod has an `input` block.
   The object keyed by command ID is retired: the engine warns and applies none
   of its commands. Turn each key into a `configureCommand` call and list the
   results, in the order you want them:
   `commands: { dash: { label: "Dash" } }` becomes
   `commands: [configureCommand("dash", { label: "Dash" })]`. In Luau, call
   `Postretro.configureCommand`. List order now decides conflicts and
   controls-panel ties in Luau too. In TypeScript, replace the
   `ModInputCommands` type with `ModInputCommand[]`. See "Input
   commands and the `input` block" in `docs/scripting-reference.md`.
6. **Pass the weapon's value to `defineAttack`,** if an enemy attack names its
   weapon. `weapon` now takes the weapon's `defineEntity` value, and a name
   string fails load: `defineAttack({ weapon: "rifle" })` becomes
   `defineAttack({ weapon: rifleEntity })`, importing the value from the file
   that defines the weapon. Luau takes the value `Postretro.defineEntity`
   returned the same way. See "Attack modes" in `docs/scripting-reference.md`.
7. **Rebuild levels you built with an earlier `prl-build`.** The engine
   refuses their reflection-probe section, now a newer version, with an error
   that names the section and asks for a rebuild. The rebuild also rebakes the
   texture sidecars (the `.prm` files in `baked/materials/`) a level uses:
   they moved to format 4, and the engine draws a texture whose sidecar is
   older as a placeholder. `bin/postretro dist` rebakes every level and model
   it ships; for a model no level places, run
   `bin/postretro bake-model-textures <scene.gltf>`. The first rebuild takes
   longer than usual, because most cached bakes run again. Deleting
   `baked/materials/` and `.build-caches/` first is optional: it only clears
   files nothing reads any more.
8. **Drop `--glossy-reflections` from scripts and commands that pass it.**
   `prl-build` now refuses it as an unknown flag. Glossy reflections are on by
   default, so delete the flag; to build without them, pass
   `--no-glossy-reflections` instead.
9. **Name the level from your project root when you pass one to `run`.** The
   level argument is now a path from the project root, the same as the
   compiler's paths and a runspec's `map`, so
   `bin/postretro run maps/<name>.prl` becomes
   `bin/postretro run content/base/maps/<name>.prl`, with your mod's folder in
   place of `base`. Your shell can now complete it. Update scripts and aliases
   that pass `maps/<name>.prl`, `measure-memory`'s level among them. The old
   form stops with `map not found`, naming the path to pass when the level is in
   your mod's folder. A level outside your mod's folder is refused.

### Added

- The SDK bundle's root carries an `AGENTS.md`, a short guide that points a
  coding agent at these docs and the commands to run. For a game in its own
  repository, copy `sdk/templates/AGENTS.md` to your project root; see
  `docs/external-projects.md`.
- The SDK's authoring engine, `bin/postretro-engine`, now has headless runs
  (`--headless <runspec.json>`), offscreen frame capture
  (`--capture <scene.json>`) and a live introspection channel
  (`--observe-live <PORT>`), so a script or coding agent can check your maps
  without a window or read a running game's state over a local port. A
  capture loads all the streamed probe lighting its view needs before it
  draws, so every capture shows settled light. The release engine, which player
  payloads carry, has none of them. See `docs/agent-runs.md`.
- Water reflection probes stream. A level may keep more probes than the old
  limit of 256 per level, as long as each room's reachable set of probes fits
  the pool. A reflection that loads during play fades in.
- Glossy world-face reflections, on by default. Floors, walls, ceilings and
  slopes whose material is glossy (some texel with `_s` above 0 and `_p` above
  exponent 8) reflect the room, fading out between 18 and 24 m from the
  camera. Probes are placed for you, or in a `reflection_volume`, and stream
  as water's do. `prl-build --no-glossy-reflections` opts out, and the
  `--glossy-reflections` flag is removed. See "Glossy reflections" in
  `docs/level_design.md`.
- Reflection probes bake faster after an edit: only the probes the edit can
  reach capture again, and the result matches a build from scratch. They keep
  their own part of the build cache, 8 GiB by default, which
  `prl-build --reflection-probe-cache-max-size` changes.
  `--reflection-probe-tile` sets how sharp water and glossy reflections are,
  `128` (the default), `256` or `512` texels per probe; each step costs about
  four times the compile time and video memory. See "The build cache" and
  "Fluid reflections" in `docs/level_design.md`.
- Attack modes: `defineAttackMode` declares a configuration a weapon offers,
  such as semi, burst and auto, or shock and corrosive. A weapon lists its
  modes in `modes` and may set `defaultMode`, `modeSwitchMs` and
  `sounds.modeSelect`. The player switches the weapon in hand with the new
  `cycle_attack_mode_next`, `cycle_attack_mode_previous` and
  `select_attack_mode_1` … `_10` commands, or on alt-fire with
  `attackMode.cycle()` or `attackMode.select(mode)`. An enemy attack fires a
  mode with `defineAttack({ weapon, mode })`, its `weapon` now the weapon's
  `defineEntity` value (Upgrading step 6). Read the mode with
  `attackMode.is(mode)` and the `player.weapon.mode`, `modeIndex` and
  `modeLabel` slots. See "Attack modes" in `docs/scripting-reference.md`.
- `configureCommand(command, settings)` configures one engine command's
  default bindings and controls-panel row, from any file. Both SDKs type the
  command as `CommandId`, so an editor that reads the SDK types flags a
  misspelled ID in Luau too. Listing a command again overrides its earlier
  entry in place, logged at info level.
- `postretro map` reads maps: `ls`, `find`, `show`, `get`, `textures`,
  `stats`, `measure`, `notes`, `refs`, `diff`, `changes` and `render`. Every
  result names its object by a descriptor that survives the next save, and
  every command has `--json`. None writes a map. `postretro map --agent-guide`
  prints `docs/map-agent-guide.md`, the guide for agents and scripts.
  `render --marks` numbers the selected objects on the image, and the output
  maps each number to its descriptor.
- `postretro map` edits maps in place: `set`, `unset`, `add`, `remove` and
  `move`. An edit changes only the lines it must and is replaced atomically.
  It checks keys against the engine's FGD, refuses inside a locked region
  and refuses a rename or removal that would leave a reference behind. It
  moves with texture lock, and lands in every instance of a TrenchBroom
  linked group. The next `postretro map` command warns when a later save
  dropped part of an edit. `merge-brushes` now warns about lost writes and
  about a running TrenchBroom, as the edit verbs do.
  `docs/map-agent-guide.md` covers the edit verbs,
  and `docs/map-friction-report.md` is a template for recording a command
  the tool lacks.
- `postretro map` builds and reshapes brushes in place. `brush box`,
  `convex`, `ramp`, `stairs`, `cylinder` and `room` make new brushes; `push`
  moves faces, and `clip`, `carve` and `intersect` cut brushes by a plane, a
  box or a cutter brush. Coordinates are read and computed exactly, every
  result is a closed convex brush whose new vertices sit on `--grid`, and
  pushed faces keep their texture where it was in the world. They are edit
  verbs: they refuse inside a locked region and land in every instance of a
  TrenchBroom linked group, as the other edit verbs do. See "Building and
  reshaping brushes" in `docs/map-agent-guide.md`.
- `postretro map leaks <map>` finds where the void outside a map reaches
  into it: each point entity the flood reaches, and each `--from x,y,z`
  point, with its regions and its path out. `--pointfile` writes the path to
  `<map>.pts` for TrenchBroom's File > Load Point File. It runs the
  `prl-build` beside it.
- `prl-build` warns for each point entity the void reaches, naming its class
  and origin, and `--fail-on-leak` fails a build that leaks. See "Map
  Sealing" in `docs/level_design.md`.
- `period_ms` is typed `float` in `postretro.fgd`, as the compiler reads it.
  Upgrading step 1 covers copying the new FGD.
- Every entity but `worldspawn` has a `label` key: a stable name for map
  tools, separate from the scripting `name`. The compiler drops it.
- `postretro measure-memory <level>` plays a camera route unattended, samples
  the engine's memory from the operating system, and prints what used GPU and
  host memory. See "Measuring memory" in `docs/camera-routes.md`.
- With `POSTRETRO_TELEMETRY`, a camera-route run also writes a
  `playback_memory_window` event after each `playback_window`, so a run that is
  killed keeps its memory series.
- The Diagnostics panel's Performance tab has a Memory block: what uses GPU
  memory, per family and per streaming pool. The live channel reports the same
  figures in its `memory` section, requested with `dump.memory`.
- A camera-route report is written by staged rename: a run that dies
  mid-write leaves any earlier report whole. If the final rename fails, the
  finished report stays as `<name>.<pid>.partial`, and the error names it.

### Changed

- `bin/postretro run` prints its `Launching …` line to stderr, so everything
  the engine writes to stdout passes through alone: `bin/postretro run
  --headless spec.json > out.json` leaves `out.json` pure JSON.
- A map compiles to the same bytes on every OS. The compiler's trigonometry
  and powers no longer come from the OS's maths library, which rounds some
  results differently on Windows and macOS.
- A manifest field the engine reads leniently (`input`, `uiImages`,
  `loading`, `saves`, and a map entry's `loadingTree`) is ignored, with one
  warning, when it holds more than 65,536 values in all, counting each
  reference to a shared list again. A list in one of them longer than 4096
  items is reported as the wrong shape.

## 0.2.0 — 2026-12-06

### Upgrading

Install the new bundle as "Install a downloaded bundle" in `docs/modding.md`
describes. Beyond that, your TrenchBroom setup needs action: the game's editor
models moved under `sdk/TrenchBroom/assets/`. Take the one of steps 1–3 that
matches your setup, then step 4. If a script calls `updateState`, also take
step 5. Everyone takes step 6, and step 7 if you have built a player payload.
Take step 8 if a map or `materials.toml` names a texture without its
collection, and step 9 if you write TypeScript. Expect one full re-bake of
every map (step 10).
TrenchBroom's games folder is
`~/Library/Application Support/TrenchBroom/games/` on macOS and
`%AppData%\TrenchBroom\games\` on Windows.

1. **If you copied the game there** (a folder such as `Postretro` holding
   `GameConfig.cfg`, `postretro.fgd` and `models/`, or only some of them),
   replace that folder with a copy of the new bundle's whole `sdk/TrenchBroom/`
   folder, named `Postretro`. If your mod folder is not named `base`, set
   `searchpath` in the new `GameConfig.cfg` to its name.
2. **If you linked `Postretro` to the old bundle's `sdk/TrenchBroom/`**, point
   the link at the new bundle's.
3. **If you loaded only `postretro.fgd` under another game**, your maps keep
   working. To get see-through volumes and editor models, install the game as
   "Setting Up TrenchBroom" in `docs/level_design.md` describes. Then close
   each map in TrenchBroom, open it in a text editor, and change its first
   line from `// Game: <other game>` to `// Game: Postretro`.
4. **Check it.** Restart TrenchBroom and open a map. The entity browser lists
   `map_note`. If it does not, the map still loads the old `postretro.fgd`:
   under Entity Definitions in the Entity inspector, choose the Postretro
   game's built-in `postretro.fgd`, or under another game browse to the new
   bundle's `sdk/TrenchBroom/postretro.fgd`. Under the Postretro game, the View
   menu also lists the Region and Volume tags, and the game's folder holds
   `assets/`.
5. **If a script calls `updateState`**, import it from `postretro` instead of
   `postretro/ui`. In Luau, replace `UI.updateState` with
   `require("postretro").updateState` or the bare global `updateState`; the
   old name is now nil and fails when called. A TypeScript import from
   `postretro/ui` still runs but fails `tsc`.
6. **The command-line tool is now `bin/postretro`** (`bin\postretro.exe` on
   Windows), formerly `bin/postretro-tool`. Every subcommand and flag is
   unchanged. The authoring engine moved from the bundle root to
   `bin/postretro-engine`, and the optimized engine is now
   `bin/postretro-engine-release`. The bundle root no longer holds a copy of
   `scripts-build`; use `bin/scripts-build`. Update any script, shortcut, editor
   setting or agent instructions that name the old paths. The engine now
   refuses a flag it does not recognize, so check those launch lines for
   stale or misspelled flags too.
7. **Delete each payload folder an earlier bundle built** under your
   project's `dist/` before running `dist` again. A payload's engine is now
   `postretro-engine[.exe]`, so the new `dist` does not recognize the old
   folder as one it built and refuses to replace it.
8. **Name every texture `collection/name`**, as TrenchBroom's texture browser
   shows it: `signs/bar_sign`, not `bar_sign`. 0.1.0 accepted a bare name
   that one collection alone held. The new compiler resolves nothing from it:
   the map still compiles, but those faces draw a placeholder texture. Open
   each `.map` in a text editor; a face's texture is the name after its third
   `)`, and a name with no `/` is bare. Replace each with its qualified name,
   and check that the collection holds that texture: a name whose collection
   lacks it no longer falls back to another collection. Rename bare keys in
   `materials.toml` the same way, `["bar_sign"]` to `["signs/bar_sign"]`. A
   bare key matches no texture, and the compiler warns, naming the file and
   line.
9. **Copy `sdk/templates/tsconfig.json` over each mod root's `tsconfig.json`**,
   or change its three `paths` entries to
   `../../.postretro/types/postretro.d.ts`. Then run `bin/postretro types`
   from your project and restart your editor's TypeScript server. The old
   entries pointed into the install, and in your own repository you had edited
   them by hand. A CI job that runs `tsc` runs `bin/postretro types` first.
10. **Expect one full re-bake per map.** The first build of each map after
    upgrading re-bakes everything, because the face layout changed. Builds
    after it use the cache as before.

### Added

- `postretro map merge-brushes <map>` joins brushes into fewer convex
  brushes in the `.map` file without changing how the level looks. See
  "Merging Brushes" in `docs/level_design.md`.
- `map_region` (a named, optionally locked space) and `map_note` (a text note)
  mark up a map for tools. The compiler ignores both. See "Regions and notes"
  in `docs/level_design.md`.
- See-through volumes in TrenchBroom: fog, fluid, trigger and other region
  brush entities draw see-through, and each kind gets a View-menu toggle that
  hides it so clicks reach what is inside. See "See-Through Volumes" in
  `docs/level_design.md`.
- Enemies can have named life states, as players do: down and revivable, a
  corpse that stays, a corpse that leaves after a delay, or a gib. An impact
  policy moves an enemy between them, a reaction can fire on entering one, and
  each corpse state chooses whether shots and splash hit it. See "NPC life
  states" in `docs/scripting-reference.md`.
- `bin/postretro-engine --help` lists every engine flag and opens no window.

### Changed

- Warm builds after a light or brush edit are much faster.
- On surfaces lit by more than four static lights, which lights draw static
  highlights can change, because faces are now cut per brush side and interior
  pocket. Four lights per face is still the limit.
- The message that a light `lost its specular mask channel` is now info-level:
  it shows only with `-v`, and no longer counts in the warning tally.
- `--working-set-max-size` no longer stops the build at the lightmap stage or
  at atlas preparation. They warn about an overrun and the build completes; the
  SH gates still refuse.
- Editing an area light's brightness within its reach step is cheap.
- The Build Summary gains rows, and nests `SH bound` and `Lightmap bound`
  under Packing.
- A map names each texture `collection/name`, as TrenchBroom does. 0.1.0
  also accepted a bare name such as `bar_sign` when one collection alone held
  it, and let a name whose collection lacked the texture fall back to another
  collection's. Such names resolve nothing now: those faces draw a placeholder
  texture. A bare `materials.toml` key reaches no texture and warns, naming the
  file and line. See step 8 under Upgrading.
- Most levels with wide open spaces compile to fewer cells, so each view tests
  fewer portals. The compiler cuts wide open space on a 1024-unit grid first,
  cuts at a wall built from many brushes much as it does at one, and undoes
  cuts whose two sides see each other. A `stream_split_volume` keeps every cut
  it crosses, so draw it thin across one opening. See "Cells and Portals" in
  `docs/level_design.md`.
- The command-line tool is `postretro`, and the engine is `postretro-engine`.
  The SDK bundle keeps every binary in `bin/`, and a player payload's engine
  is `postretro-engine[.exe]`. See steps 6 and 7 under Upgrading.
- `postretro run` copies the install's script type declarations into your
  project's `.postretro/types/` before every launch, and the `tsconfig.json`
  template points there. The same template works in the bundle and in your own
  repository, with no paths to edit. `postretro types` fills the folder without
  launching, for CI. See step 9 under Upgrading.
- The engine keeps at most eight counted corpses per level by default and
  removes the oldest one no player can see. In 0.1.0 a corpse stayed until a
  script removed it. Set `corpses: { budget }` in `defineMod`, or `corpse_budget`
  on worldspawn, up to sixteen; `keep_corpse 1` exempts a placed enemy or every
  enemy a spawner creates. See "NPC life states" in
  `docs/scripting-reference.md`.
- `progress` counts a kill when the enemy's death settles, in the tick it
  dies, not when its body is removed. A corpse that stays now counts.
- A dead enemy with no life states takes hits from every weapon and runs its
  impact policy, so a rocket can gib it. In 0.1.0 projectiles and splash never
  damaged a body, and one waiting on a queued `despawn` took no damage at all.
- `postretro-engine` refuses a flag it does not recognize: it names the flag
  and exits with code 2. 0.1.0 ignored it. See step 6 under Upgrading.
- `updateState` is a core `postretro` export, no longer a `postretro/ui` one;
  it writes game store slots, not UI state. See step 5 under Upgrading.
- Fog volumes cost less to draw: the fog pass reads ambient light at wider
  intervals farther from the camera, about a quarter faster on a fog-heavy
  level with no visible change.
- The TrenchBroom game installs as the whole `sdk/TrenchBroom/` folder. Its
  editor models moved from `models/` to `assets/models/`, where TrenchBroom
  looks for them, so `fog_lamp` and `fog_tube` draw as models instead of boxes.
  See "Setting Up TrenchBroom" in `docs/level_design.md`.
- `dist` leaves `Thumbs.db`, `__pycache__`, `node_modules`, `.venv`, `*.pyc`
  and editor or merge backups (`*~`, `*.swp`, `*.orig`) out of player
  payloads, as it already did `.DS_Store`.

### Fixed

- In co-op, a player standing on a moving or turning platform stays planted on
  it, on every screen. In 0.1.0 riders slid on their platforms, and on a
  connected client every mover jittered.
- `prl-build` compiles a map whose `data_script` is TypeScript or JavaScript.
  In 0.1.0, `scripts-build` looked for the SDK's `sdk/lib/prelude.ts` at a
  path on the machine that built the bundle, so these maps failed with
  `failed to locate prelude entry`. It now reads the `sdk/lib/` in your
  bundle. Luau data scripts were not affected.
- The authoring engine no longer writes type definitions at launch. In 0.1.0
  it tried to write `sdk/types/` at a path on the machine that built the
  bundle: it logged `failed to emit SDK type definitions` where that path
  could not be created, and on Windows it could create it, under `D:\a\`.
  You can delete such a folder. Your bundle's `sdk/types/` already matches its
  engine.
- `dist` no longer fails when it cannot finish deleting the payload it
  replaces. It warns and leaves the old tree beside the new payload as
  `.<package>.deleting-<number>`; the next run removes it. See
  `docs/distribution.md`.

## 0.1.0 — 2026-11-25

First SDK release.
