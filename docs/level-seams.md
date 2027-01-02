# Level Seams

A level seam joins two maps. A player who walks into it crosses into the next
map, at the same place relative to the seam, facing and moving the same way,
carrying their gear. Build the same doorway or hallway in both maps, put a seam
over it in each with one shared name, and the two maps play as one walk.

A `classic` seam crosses behind a loading screen. A `seamless` one shows none:
the next map loads as the player comes near, and takes over while nobody can see
the difference (see [Seamless seams](#seamless-seams)).

Players outside the seam when it fires arrive at the next map's player starts.
A crossing is also a checkpoint: Continue on that run starts the player where
they crossed.

Only players cross. Monsters, items and projectiles inside the seam stay
behind. Crossing back loads the earlier map fresh: "where they left off" means
the player's place, not the map's state.

---

## Placing a seam

In each of the two maps:

1. Draw one or more convex brushes over the crossing (a doorway, a hallway, an
   airlock). Select them and use **Entity > Tie to Entity** (or press `T`) to
   make them a `level_seam`. Several brushes make one seam, so a bent hallway
   is fine: a player counts as inside only where the brushes are, never in the
   rooms beside the bend.
2. Give the seam a `name`, the same in both maps, and set `target` to the other
   map's catalog id (its `id` in your mod's `defineMapCatalog`).
3. Optionally place a `teleport_destination` inside it, give it a `name`, and
   set the seam's `landmark` to that name. Do the same in the other map.

The player's place is measured from the landmark: their offset from it, up and
down included, and their view and motion turned by the difference between the
two landmarks' yaws. Build the second map's copy of the crossing around its
landmark exactly as the first map's sits around its own. Turn the landmark, and
the copy, to change which way the second map's crossing faces.

Without a `landmark`, the seam's landmark is the centre of its brushes' bounding
box at yaw 0. That works when both maps build the crossing at the same
coordinates and facing.

The seam is never solid and draws nothing. Build the walls of the crossing
yourself, in both maps, so the player cannot see that the two maps differ
beyond it.

### `level_seam` keys

| Key | Type | Default | What it does |
|-----|------|---------|--------------|
| `name` | string | **required** | The seam's name, shared by both maps. Unique among the seams of one map. |
| `target` | string | **required** | The catalog id of the map this seam leads to. |
| `activation` | `touch` or `use` | `touch` | `touch` crosses when a player walks in; `use` when a player inside presses use. |
| `mode` | `classic` or `seamless` | `classic` | `classic` crosses behind a loading screen. `seamless` crosses with none. |
| `landmark` | string | — | The `name` of a `teleport_destination` the crossing is measured from: the closest one with that name, looking outward from the seam's own map group (see [Copying a Group](level_design.md#copying-a-group)). Blank uses the seam's bounds centre at yaw 0. |
| `enabled_on_spawn` | `0` or `1` | `1` | Whether the seam is on when the level starts. `0` leaves it off until a script arms it. |
| `on_arrive` | string | blank | The name of a reaction to run for each player who arrives through this seam. |
| `on_waiting` | string | blank | `seamless` only. The name of a reaction to run when a player has to wait in this seam for the next map. |
| `on_ready` | string | blank | `seamless` only. The name of a reaction to run when that wait is over and the players are about to cross. |
| `on_cancelled` | string | blank | `seamless` only. The name of a reaction to run when that wait is given up and this map plays on. |
| `_tags` | string | blank | Space-delimited tags that scripts find the seam by, and that `occupancy.tag(tag)` counts it under. |

The build fails, naming the entity, on a missing `name` or `target`, two seams
with one `name` in a map, grouped or not, or a `landmark` that names no
`teleport_destination`, names two equally close ones, or is found only in
another copy of the seam's map group. A map with a seam but no `player_spawn`
builds with a warning: players outside a seam need a start to arrive at. So does
a map whose `classic` seam names a reaction for a `seamless`-only event, which
never runs.

The compiler sees one map at a time, so it cannot check the other side. At run
time:

- A `target` the catalog does not know warns once when the seam fires, and
  nothing happens: the level keeps running.
- A destination map with no seam of the same name places every crossing player
  at a player start, with one warning.

---

## Seamless seams

Set a seam's `mode` to `seamless` in both maps, and players cross it with no
loading screen. When a player comes near, the next map starts to load beside the
one they are playing. When they are in the seam, the next map is ready, and no
player there can see past the seam, the next map takes the place of this one
between two frames.

In a co-op game the host sees no loading screen, and each guest sees one. Every
player counts alike: a guest near the seam starts the next map loading, a guest
in it can take the party through, and one who sees past it holds the door.

With only one side `seamless`, players always cross behind a loading screen. When
it is the side they leave, the log warns that the next map has no window at the
seam.

### What to build

The maps change around the player, so the player must be somewhere that looks
the same in both. Two shapes do it:

- **An airlock.** A small room with a door at each end, built the same in both
  maps. The seam is the room. The player walks in, the door shuts behind them,
  the maps change, and the door ahead opens.
- **A hallway with two bends,** and no doors. The seam is the whole hallway.
  From its middle a player sees neither end, and the maps change there without
  the player stopping.

[Three seams to build](#three-seams-to-build) takes each further: an airlock
behind a fight, a hallway round a jumping puzzle, and a platform into a dock.

For an airlock:

1. Make each door a `kinematic_mover` that fills its doorway when shut, with two
   waypoints: shut first, then open.
2. Set `start_on_spawn` to `0` on both doors in both maps. Players arrive as the
   map begins, and a door that sets off by itself is not shut for them.
3. Shut the door behind the player: give it `auto_close_ms`, or have a trigger
   `reverse` it.
4. Open the door ahead in the next map, from its seam's
   [`arrive`](#the-arrive-event) event. Do not start it from `levelLoad`: parts
   of the map may still be loading in then, and the log warns.
5. Open neither door while the player waits in the room. An open door lets them
   see out, and the wait goes on until it shuts.

Things a player can move or break do not cross. An item dropped in the airlock
is gone after the change, and everything the next map places stands where it
starts. Put anything that changes before the seam, not in it.

### What a seamless seam keeps

Crossing with no loading screen, a player should not notice that anything
started over. These go on as if the map had not changed:

- a reload, a charge, a combo, a swing or a weapon switch under way, weapon heat,
  a recharging cell, and the wait before the next shot
- the wait before the next dash, the dashes and jumps left in the air, and a swim
  or a vault under way
- burns, poisons and other statuses, with the time they had left
- the numbers your impact policies wrote on the player with
  `impact.target.setState(...)`, and any shield size or weapon speed that reads
  them
- the wait before a shield recharges
- the sway, bob and tilt of the view, and any flash, vignette or shake
- the tint and muffled sound of a view under water, where both maps have water
  there; with water on one side only, they fade from where they stood
- your mod's HUD, the menus the player opened, their animations, and the
  presentation cells they use; an open menu keeps its cursor and goes on holding
  input
- your mod's own reactions, crossings and player events: a condition that was
  already met does not fire again. A crossing that reads a
  `session.playerCounts` value starts over instead, without firing: guests are
  still loading.
- sounds from the player, and sounds inside the seam; others fade out
- sky controls that both maps' skies use, with a change under way

The next map's own crossings start watching once all of that map is in, a moment
after the players arrive. One whose condition was met in that moment fires then;
one that was met before it does not.

These end with the map, as at any level change:

- menus that an event opened, such as a shop's, with anything opened on top of them
- UI trees registered by the map's own script (`setupLevel`), and an open menu's
  hold on input with them. Register a HUD that should stay up from your mod's
  script. The log warns when the next map's trees differ from this one's.
- every `wait` that has not finished, your mod's included, with a warning
- a change to a player's health that an impact policy put off with `afterMs`
- a vault onto a moving platform, which stays behind
- particles, dropped items, and everything else the map placed

A player who is dead or down in the seam crosses with the party. They stand up
alive on the other side, as at any level change: in the life state their class
starts in, with full health if they had none left. Nothing they were in the
middle of comes with them: no statuses, no reload or swing, no flash or vignette,
and none of the numbers your impact policies wrote on them. That goes for any life
state but the starting one. There is no spectator mode.

When the players cross behind a loading screen, at a classic seam, as a guest,
or because the wait gave up, only gear, ammo and health come along. Reloads,
heat, statuses and the numbers your impact policies wrote on a player start over,
and so do your mod's presentation cells. After a wait that gave up, sky controls
still carry.

### What holds the door

A player in the seam waits, free to move, for as long as one of these is so:

- The next map is not ready: it is loading, or its lighting is.
- A player in the seam can see past it, in this map or in the next one.
- A living enemy or other NPC is in the seam.
- Something in the next map stands where the host would arrive.

A player who leaves the seam gives the wait up, and this map plays on. The next
map stays loaded while they are near.

If the next map cannot be loaded, or is not ready after ten seconds of waiting,
the players cross behind a loading screen, as at a classic seam. So does a
crossing whose arrival stays blocked that long. A map that was on its way is not
loaded again: the bar starts part-way, and the players wait only for what is
left. The log says once why the seam gave up. Time with the game's window hidden
hardly counts toward the ten seconds. A wait for a player who sees past the seam,
or for an NPC, has no limit.

Two maps are in memory at once while the next one loads. To make room, each keeps
only the lighting near the seam, its **window**. The build works out the window
and prints what it costs. A classic seam has no window and prints nothing.

Draw a seamless seam's brushes flush with the walls and doors around them. The
crossing waits until no player in the seam can see past it. A side drawn more
than 1 metre short of a wall or door leaves the space between outside the seam
and in plain view, so the crossing happens in fewer places, or never.

Draw the brushes from the floor to the ceiling too. A player who touches a low
brush is in the seam, but looks out from above it, and the space up there can
belong to the room outside. The seam then never crosses.

### `level_seam_prefetch`

This brush marks where the next map starts loading. Draw it over the space a
player walks through on the way to the seam, and make it a
`level_seam_prefetch` with **Entity > Tie to Entity**. Set its `seam` key to the
`name` of the seam it serves: the brush belongs to that seam by the key, not by
where it sits. It is never solid and draws nothing.

| Key | Type | Default | What it does |
|-----|------|---------|--------------|
| `seam` | string | **required** | The `name` of a seamless `level_seam` in the same map. |

The brush is optional. Without one, the region is everywhere within 61.5 metres
of the seam, measured along the openings between rooms, not through walls. That
distance may change in a later release. With one, the region is the space your
brushes reach into. The seam's own space always counts. Ending either brush flush
with a doorway does not by itself take in the room past it.

A larger region gives the next map more time to load. It also keeps more
lighting in memory, because the window covers the region and the rooms that open
onto it. The build fails if `seam` names no seam in the map, or if two regions
name the same one. A region naming a classic seam is ignored, with a warning.

### What the build prints

The Build Summary prints three lines for each seamless seam that has a window:

```text
Seam window "airlock": 96.0 MiB of lighting; this map's share while the seam holds two maps: at least 512.3 MiB of 817.5 MiB
  entering this map here: 325 rows of probe lighting for the whole seam, 975 row-passes, 10 frames; composing takes at least 0.2 s at 60 frames a second
  leaving it here: a player at 15 m/s reaches the seam 3.8 s after entering its prefetch region
  share at least: counts the models this map places and the build can read; scripts may load more
```

**Memory.** The first line:

- **The first figure** is the window: the lighting kept while both maps are
  loaded. On a small map it can be the whole map's lighting.
- **The second figure** is this map's share: the window plus everything the map
  always loads, such as geometry, textures and models.
- **The last figure** is the most a share can be. The engine aims for 2 GiB of
  graphics memory. Shadow maps, screen buffers and other parts that both maps
  use come off first, and each map gets half of the rest.

"At least" in a share is normal, and needs no action. The build counts the
models your map places as `prop_mesh`. It does not count models that scripts
load, such as enemies, so the real share can be a little or a lot higher. The
models of the player, their weapons and projectiles load on every map, and the
limit is not reduced for them. The build does not count them either. Leave room
for all of these.

**Time.** The other two lines are there to inform you, and never warn.

- **Entering this map here** is the lighting the engine composes before a player
  can cross into this map. It does a little each frame, so the map they are
  leaving stays smooth. It counts everything seen from anywhere in the seam. A
  bigger seam, or one that sees a large space, has more rows. The time is for
  composing alone, and is the least that can take. Loading the map and streaming
  its lighting in add to it, often by more than composing takes.
- **Leaving it here** is the time a fast player has from the edge of the
  prefetch region to the seam, by the shortest way in. A way that opens straight
  into the seam is not counted, since it crosses no region. If no other way leads
  in, the time is from the region's far end instead. The line then says which it
  is: the region takes in every way to the seam, or `a way opens straight into the
  seam`, where the next map gets no time to load. Draw the region over that way
  too. `no way leads from the prefetch region to the seam` means that no
  opening joins the two: draw the region over a way in.

The two are about different maps. The next map loads during the leaving time,
and its composing time is in its own build. A composing time leaves out much of
the wait, so it cannot tell you that a region is large enough. Give the region a
good margin, then play the crossing and watch whether the door waits.

### When the build warns

The build warns when a share is above the limit. The level still builds. The
compiler sees one map at a time, so it cannot add the two shares
together: a map under the limit can still be too large beside a bigger one.
Check the lines in both maps.

A seamless seam none of whose space, and none of whose `level_seam_prefetch`
region's, is somewhere a player can stand has no window. The build warns,
naming the seam, and prints no line for it. Move the seam, or its region, over
floor.

A seamless crossing happens only when no player in the seam can see out of
it, so nobody watches the map change. The build warns when that can never be:

| The warning says | What to do |
|------------------|------------|
| the seam can never cross with no loading screen | Every place in the seam sees out of it, even with its doors closed. The warning gives the place that sees out through the fewest openings, and where those are, in map units. Put a door at each that fills it when shut, or end the seam's brushes at doors that do. A hallway with two bends needs no door: its middle sees neither end. |
| a player who touches the seam's brushes looks out from outside its space | The brushes are too low, so a standing player's eye is above the seam. Draw them from the floor to the ceiling. |
| no space in this map opens into another | The map is one open space, so the game takes a player in the seam to see all of it. Make the seam a room of its own, with a door that fills each doorway when shut. |
| a mover is already moving when the map begins | The mover closes one of the seam's openings, or is a door inside the seam that hides the rest of the map, and it has `start_on_spawn` on, the default. Players arrive as the map begins, so it cannot be shut for them. Set `start_on_spawn` to 0 and start the mover from a trigger. |
| a mover has only one waypoint | The mover closes one of the seam's openings, or is a door inside the seam that hides the rest of the map, but it only turns in place, so the game never counts it as closed. Give it a second waypoint to open to, or put another mover in its place. |

When a share is above the limit, the warning says which part is larger. If most
of it is the window, tighten the seam:

- Put a wall, a bend or a short hallway between the seam and any large open
  area, so less can be seen from near it.
- Move the seam away from big rooms.
- Draw a smaller `level_seam_prefetch`, or add one if the seam has none.

If most of it is what the map always loads, the seam cannot help. The warning
names the largest part. What to cut depends on which it is:

| The warning names | What to cut |
|-------------------|-------------|
| world geometry | Fewer or simpler brushes, or split the map in two. |
| world textures | Fewer distinct textures, or smaller ones. |
| sky images | Fewer or smaller sky images. |
| models | Fewer or smaller models placed as `prop_mesh`. |
| reflection probes | Fewer water pools and glossy faces, or a smaller `--reflection-probe-tile`. |
| SH volumes | A larger `--sh-probe-spacing`, or a smaller map. |
| lightmap | A larger `--lightmap-density`, or a smaller map. |
| shadowmask | A larger `--lightmap-density`, or a smaller map. |
| animated lightmap | Fewer animated lights, or a larger `--lightmap-density`. |
| SDF atlas | A smaller map. |

If none of that is enough, split the map in two.

### Lights that shine in from outside

A light outside a seamless seam that shines into it is in one map only. When the
maps change, its light goes or another takes its place, and the players see the
room change brightness around them. The build warns for each seam that a light
shines straight into, and names up to four of those lights, strongest reach
first, with how many faces and light probes in the seam each one reaches.
Probes light the players, the weapons and other things that move. The build cuts
walls into pieces, so a large wall can count as several faces.

Do one of these:

- **Move the light into the seam,** and build it the same in both maps.
- **Block it** with a wall or a bend, or lower its `_falloff_range` so it ends
  before the seam.
- **Leave it,** if the other map has the same light in the same place and the
  same way for it to shine in. The build sees one map at a time, so it warns
  all the same.

**A shut door does not block it on walls and floors.** Their light is baked as if
no door were there, so a lamp behind a shut door still lights the floor past it.
At the probes a shut door does block, and the count leaves those out.

If a seam brush covers a doorway, the doorway's own floor and sides and the probes
inside the door count too, even though the shut door hides them. The build cannot
tell you that a light reaches only those, so look before you move it.

What counts as outside:

- A light on the seam's edge, or right on a wall of it, is in the seam.
- An open doorway that the seam ends at can count as part of the seam, because
  the build joins it to a room beside it. A light or a wall in it then counts as
  inside. A doorway with a door in it is outside, unless a seam brush covers it.
- A `light_sun` is always outside. If the sun comes into a seam, give both maps
  the same sun and the same openings.
- A `light_area` is in the seam when every face that shines is.
- A `light_dynamic` never warns, since nothing of it is baked. A light that
  flickers or that a script animates is baked, and warns as any other.
- A light inside a solid wall lights nothing and has a warning of its own.

The build does not check light that bounces in off a wall outside the seam, or
the probes just past the seam's edge, whose light blends into it. Both can still
change the room a little, so play the crossing and watch the walls.

### Reading the log

The log tells what each seamless seam did. It goes to the terminal you launch
from, and shows only errors unless you set `RUST_LOG`: `info` for every line
here but `still waits`, `warn` for the warnings alone.

```bash
RUST_LOG=info bin/postretro run content/base/maps/arena.prl
```

Lines about loading and waiting start with `[Loader]`, and the change itself with
`[Swap]`:

```text
[Loader] load 2 ahead of seam `airlock`, `lab` to `reactor`, started at 0.0ms
[Loader] seam `airlock`, `lab` to `reactor`, waits: `reactor` is not ready
[Loader] load 2 ahead of seam `airlock`, `lab` to `reactor`, ready at 3120.4ms
[Loader] seam `airlock` still waits: the local player sees past the seam in `lab`
[Loader] seam `airlock` waited 1450.2ms: ready
[Swap] `lab` to `reactor` through seam `airlock`, load 2: swap_frame=6.1ms, …
```

- **`load … ahead of seam`** says how far the next map is: `started`, then
  `ready`, with the time since it started. A load that ends any other way says
  why: `released`, `restarted`, `failed`, or `converted` when it goes on behind a
  loading screen. `docs/agent-runs.md` lists the reasons under "What the last one
  did".
- **`waits` and `still waits`** say what holds the door, as the wait begins and
  each time that changes. `still waits` can come on every frame, so it shows only
  with `RUST_LOG=info,postretro_engine::seam_transition=debug`. If the holder
  `is not ready`, the player came faster than the map loaded: start the load
  sooner with a larger prefetch region, or give the player more to do on the way.
  If someone `sees past the seam in` a map, that map has the opening: find which
  door is not shut there.
- **`waited …`** says how long, and how the wait ended: `ready`, `seam empty`,
  `disarmed`, `another seam`, `level request`, `loading screen`, `suspend` or
  `session end`.
- **`crosses behind a loading screen`** is a warning, and says why the seam could
  not cross without one.
- **`[Swap]`** times the change. `swap_frame` is the work on the frame that
  changed the maps, and `slowest_frame` the most on any frame after it that
  placed the rest of the next map. `owed_save` is what the crossing's save took of
  those frames, and 0 when it made none. The files themselves are written in the
  background. A frame has
  16.7 ms at 60 frames a second. `late_spawns` counts things that a player could
  have seen appear. A door that stays shut a moment longer brings it to 0.
- **`a frame spent … on the swap`** is a warning: putting the next map in place
  took more than 16.7 ms of one frame. It names the stage that took longest, such
  as `data_script`, running the next map's own script, or `owed_save`, putting the
  save together.
- **`starts a door of seam`** is a warning: the next map's `levelLoad` opened a
  door the crossing counted shut. Open it from `arrive`, or from a trigger.

A script can ask the running game the same things, or read them from a recorded
file. See "Watch a seamless crossing" in `docs/agent-runs.md`.

---

## Three seams to build

Each of these gives the next map time to load while the player does something
they came to do. That is the best speed bump: a fight, a puzzle or a ride, before
a seam that then opens at once.

Four things are the same for all three:

1. Build the seam's space first, in one map: its walls, floor, lamps, doors and
   seam brushes. Copy all of it into the second map at the same coordinates, then
   change only the seam's `target` and `on_arrive`. After any later edit, copy it
   again.
2. In each map, put that map's own rooms behind one end. Behind the other end
   leave a small closed room. A player who goes straight across never sees it.
3. Set `mode` to `seamless` on both seams.
4. Build both maps and read the Build Summary. The time under "leaving it here"
   must be longer than the next map takes to load. Play the crossing with
   `RUST_LOG=info`, and the log prints that time on its `ready` line (see
   [Reading the log](#reading-the-log)). No line of the summary should warn that
   the seam can never cross.

### An airlock behind a fight

A room full of enemies stands before the airlock. The button that opens it is
behind a cover plate until they are dead, and the next map loads while they fight.

Both maps have the airlock: a room with a door at each end, and a seam that fills
it (see [What to build](#what-to-build)). Tag the doors `airlock_door_west` and
`airlock_door_east`, and give each `start_on_spawn` `0`, `block_policy` `reverse`
and an `auto_close_ms` of about `1500`.

In the first map only:

1. **The fight.** Give every enemy in the room the tag `airlock_guard`. Keep them
   out of the airlock's doorway with a `blocking_volume` whose `blocks` is `npcs`:
   a living enemy in the seam holds the door.
2. **The load.** Draw a `level_seam_prefetch` over the room and its way in, so the
   next map starts to load as the player joins the fight.
3. **The button.** Make a `switch` in a niche beside the door, with `target_tag`
   `airlock_door_west`, `command` `start` and `fire_mode` `multiple`.
4. **The plate.** Make a `kinematic_mover` that shuts the niche, tagged
   `airlock_cover`, with `start_on_spawn` `0`, `auto_close_ms` `0` and a second
   waypoint that lifts it clear. Stand it as far in front of the button as the
   button's `use_reach`, so nobody can press the button past it.
5. **The way out.** Draw a `trigger_volume` inside the airlock, by its west door,
   that starts the same door at a touch, with `fire_mode` `multiple`. A player who
   turns round is then never shut in. End it at the door's inner face: if it
   reached the room, it would open the door without the button.
6. **The script.** Set the seam's `on_arrive` to `fight.letOut`.

```typescript
import { defineReaction, getMapEntities } from "postretro";

export function setupLevel() {
  const door = getMapEntities("mover", { tag: "airlock_door_west" });
  const cover = getMapEntities("mover", { tag: "airlock_cover" });
  const uncover = defineReaction("fight.uncover", {
    sequence: cover.flatMap((c) => c.start()),
  });
  // Runs once every entity tagged `airlock_guard` is dead.
  const won = defineReaction("fight.won", {
    progress: { tag: "airlock_guard", at: 1, fire: "fight.uncover" },
  });
  // The seam's `on_arrive`: the way back.
  const letOut = defineReaction("fight.letOut", {
    sequence: [...door, ...cover].flatMap((m) => m.start()),
  });
  return { reactions: [uncover, won, letOut] };
}
```

```luau
function setupLevel()
  local uncovers, opens = {}, {}
  for _, door in ipairs(getMapEntities("mover", { tag = "airlock_door_west" })) do
    table.insert(opens, door:start())
  end
  for _, cover in ipairs(getMapEntities("mover", { tag = "airlock_cover" })) do
    table.insert(uncovers, cover:start())
    table.insert(opens, cover:start())
  end
  local uncover = defineReaction("fight.uncover", { sequence = uncovers })
  -- Runs once every entity tagged `airlock_guard` is dead.
  local won = defineReaction("fight.won", {
    progress = { tag = "airlock_guard", at = 1, fire = "fight.uncover" },
  })
  -- The seam's `on_arrive`: the way back.
  local letOut = defineReaction("fight.letOut", { sequence = opens })
  return { reactions = { uncover, won, letOut } }
end
```

A player who comes back finds this map loaded fresh, enemies and all. That is why
`fight.letOut` lifts the plate too: without it, the button would be shut behind a
fight they have already won.

In the second map, have `on_arrive` start `airlock_door_east`, and draw a
`trigger_volume` across that door that starts it from either side.

Add the lamps from
[The `waiting`, `ready` and `cancelled` events](#the-waiting-ready-and-cancelled-events)
to the same script to show a player who has to wait that the door is working.

### A hallway round a jumping puzzle

No doors: the seam is a hallway, a bend, a room of ledges over a pit, a bend, and
a hallway. The maps change while the player jumps.

1. Put the two hallways at opposite corners of the room, and stand walls in the
   room so that a player on the middle ledges sees into neither. Two walls that
   split the room into an S do it. Leave a gap in each to jump through.
2. Cover all of it with the seam's brushes, the pit and both hallways included,
   out to the mouths. Leave none of it out: the space beside a brush is outside
   the seam.
3. Keep the ledges still, and make them of plain brushes. A `kinematic_mover`
   starts over when the maps change, so a moving ledge would jump, and drop its
   rider.
4. Make the pit too deep to jump out of, and harmless. Build steps up from its
   floor to the first ledge. Check that a player can walk to them from every part
   of the pit. A fall then costs time, and nobody is stuck.
5. Light the room from inside the seam, the same in both maps.
6. Give each map a slow way in to its mouth: a low wall to hop, or a platform to
   climb over. A straight run at the mouth gives the next map the least time.

It needs no script. The maps can change in the middle of a jump, and the jump goes
on.

A player may turn round after the maps have changed. The hallway they came in by
then leads to the second map's small closed room, not to where they came from. Let
it look like a way that is shut, with a closed door on its wall. Nobody is stuck
there: once they have stepped out of the seam, going in again takes them back.

The seam crosses only when **no** player in it sees out. In a co-op game, one who
waits in a hallway holds the crossing for the rest.

### A platform into a dock

A platform carries the player from a large space, in the first map only, up into a
small dock. The dock is the seam. The door behind shuts, the maps change, and the
door ahead opens.

Both maps have the dock: a closed room with a door at each end, tagged
`dock_door_west` and `dock_door_east`, and a platform on its floor tagged
`dock_ride`. Give all three `start_on_spawn` `0`.

1. **The platform** is a `kinematic_mover` whose first waypoint is **at the dock**,
   in both maps. Every map starts its movers at their first waypoint, so the
   platform is under the player when the maps change. Name the last waypoint
   `dock_ride_landing`. Set `move_mode` to `once` and `auto_close_ms` to `0`. Set
   its `close_event` to `dock.docked`: that reaction runs each time it gets back to
   its first waypoint.
2. **In the second map** the platform goes nowhere. It still needs a second
   waypoint, so put one a little way off, in open space.
3. **The west door** waits for the script: `auto_close_ms` `0`. Name its first
   waypoint `dock_door_west_low`. The east door shuts itself, with an
   `auto_close_ms` of about `1500`. In the second map, draw a `trigger_volume`
   across it that opens it from either side: `target_tag` `dock_door_east`,
   `command` `start` and `fire_mode` `multiple`. Without it, a player still in the
   dock when the door shuts is stuck there.
4. **The large space.** Make it tall or winding, with walls and pipes between, and
   not one bare hall. The engine draws and loads less when less is in view.
5. **The call.** The platform starts at the dock, so the player who starts the
   first map must call it. Draw a `trigger_volume` where they set out, with
   `on_fire` `dock.call` and `fire_mode` `once`, and it comes down as they walk.
6. **The console.** Make a `switch` at the landing, within reach from the
   platform, with `on_fire` `dock.ride` and `fire_mode` `multiple`. It works from
   beside the platform too, so a player left behind can call it back.
7. **The seams' `on_arrive`:** `dock.rideDown` in the first map, `dock.openAhead`
   in the second.

One script does for both maps:

```typescript
import { defineReaction, getMapEntities, wait } from "postretro";

// Time for the door to clear the platform, and for a player to step aboard.
const DOOR_CLEAR_MS = 900;

export function setupLevel() {
  const westDoor = getMapEntities("mover", { tag: "dock_door_west" });
  const eastDoor = getMapEntities("mover", { tag: "dock_door_east" });
  const platform = getMapEntities("mover", { tag: "dock_ride" });
  const open = westDoor.flatMap((d) => d.start());
  const toLanding = platform.flatMap((p) => p.goToPathNode("dock_ride_landing"));
  return {
    reactions: [
      defineReaction("dock.call", [...open, wait(DOOR_CLEAR_MS), ...toLanding]),
      // To the other end, or back the way it came if it is under way.
      defineReaction("dock.ride", [
        ...open,
        wait(DOOR_CLEAR_MS),
        ...platform.flatMap((p) => p.reverse()),
      ]),
      defineReaction("dock.docked", {
        sequence: westDoor.flatMap((d) => d.goToPathNode("dock_door_west_low")),
      }),
      defineReaction("dock.openAhead", { sequence: eastDoor.flatMap((d) => d.start()) }),
      defineReaction("dock.rideDown", [...open, wait(DOOR_CLEAR_MS), ...toLanding]),
    ],
  };
}
```

```luau
-- Time for the door to clear the platform, and for a player to step aboard.
local DOOR_CLEAR_MS = 900

-- One step per member, from `build(member)`.
local function each(members, build)
  local steps = {}
  for _, member in ipairs(members) do
    table.insert(steps, build(member))
  end
  return steps
end

function setupLevel()
  local westDoor = getMapEntities("mover", { tag = "dock_door_west" })
  local eastDoor = getMapEntities("mover", { tag = "dock_door_east" })
  local platform = getMapEntities("mover", { tag = "dock_ride" })
  local function start(mover) return mover:start() end
  local open = each(westDoor, start)
  local toLanding = each(platform, function(p) return p:goToPathNode("dock_ride_landing") end)
  local away = each(platform, function(p) return p:reverse() end)
  local shut = each(westDoor, function(d) return d:goToPathNode("dock_door_west_low") end)
  return {
    reactions = {
      defineReaction("dock.call", { open, wait(DOOR_CLEAR_MS), toLanding }),
      -- To the other end, or back the way it came if it is under way.
      defineReaction("dock.ride", { open, wait(DOOR_CLEAR_MS), away }),
      defineReaction("dock.docked", { sequence = shut }),
      defineReaction("dock.openAhead", { sequence = each(eastDoor, start) }),
      defineReaction("dock.rideDown", { open, wait(DOOR_CLEAR_MS), toLanding }),
    },
  }
end
```

A `wait` that has not finished ends when the maps change, so nothing of the ride
may still be waiting by then. Here the last thing the first map does is shut a
door.

---

## What crosses, and how

When a classic seam fires, or a seamless one is ready, the level change waits
for the end of the frame. Then every player inside the seam, by the seam's own
shape, is read before the map unloads: where they stand relative to the
landmark, which way they look, and every part of their motion, dash and slide
included. In the next map each of them arrives at the same place relative to
that map's seam, turned by the landmark difference, looking the same way
relative to it and moving the same way. A dash or slide continues. A vault in
progress ends, unless the crossing had no loading screen. Looking up or down
carries over unchanged.

- **Who arrives at the seam.** Only players inside the seam when the map
  unloads. One who triggered it and stepped back out before the load began
  arrives at a player start.
- **Gear and health.** As for any level change: the seam changes where a player
  arrives, never what they carry or their health. A dead or downed player inside
  the seam crosses too, and stands up alive on the other side. What players were
  in the middle of depends on the seam: see
  [What a seamless seam keeps](#what-a-seamless-seam-keeps).
- **Blocked arrivals.** If a player's arrival would put them inside a wall, a
  [`blocking_volume`](level_design.md#invisible-walls-blocking-volumes) that
  stops players, a moving platform or another player, they arrive at a player
  start instead, with one warning. A seamless seam waits first, if it is the
  host's arrival that is blocked.
- **Only the first spawn.** The arrival is used once, by the player's first
  spawn in the next map. A respawn uses the player starts, and so does the map
  after that one unless it too is reached by a seam.
- **Which start.** A player who arrives at a seam spawns as the player class of
  the start they would otherwise have taken.

A seam never bounces a player straight back. A player who arrives inside a
seam, or respawns inside one, does not set it off until they step fully out
and back in. Arming a seam does not change that.

### What fires it

- A seam that is off never fires.
- A player at zero health cannot set a seam off, as they cannot teleport. If
  your mod declares player life states, each state's `touch` and `use`
  capabilities decide instead, so a downed player can be allowed to take the
  exit.
- A script `loadLevel`, `restartLevel` or `returnToFrontend` in the same frame
  wins over any seam.
- If several seams fire in one frame, the first in map order wins. A classic
  seam wins over a seamless one.
- A seamless seam that fires crosses at once if nothing holds it, and otherwise
  waits (see [What holds the door](#what-holds-the-door)).
- A seam in a map shown behind the frontend menu never fires.

---

## Seam checkpoints

A crossing during a run saves the run at the destination seam: the seam's name,
and the host's (or single player's) place there if they crossed inside it.
Continue then starts that player at the seam, at rest, as if they had just
arrived.

The seam's name also names a spawn set (see
[Checkpoint spawns](level_design.md#checkpoint-spawns)): after a crossing, and
after Continue from one, respawns, late joiners and players who were outside
the seam use the `player_spawn`s keyed `checkpoint <seam name>`. Most seams key
none, and then the level-start spawns apply with no warning. A later
`checkpoint(name)` replaces the seam's set and its saved place, and the next
level start clears both. `saveRun()` and quitting save the run without moving either.

---

## Waiting for everyone

A seam carrying a tag counts towards that tag's occupancy, by its own shape,
whether it is on or off (see
[Occupancy by tag](scripting-reference.md#occupancy-by-tag)). Leave the seam off
(`enabled_on_spawn 0`) and arm it once every player is inside it, and the whole
party crosses together.

---

## Scripting

`getMapEntities("seam", { tag })` returns each seam carrying the tag. A seam
member arms and disarms the seam and binds its events: `arrive`, and for a
seamless seam `waiting`, `ready` and `cancelled`:

```typescript
import { defineReaction, getMapEntities } from "postretro";
import type { SeamEventParams } from "postretro";

export function setupLevel() {
  const airlock = getMapEntities("seam", { tag: "airlock" });
  const cycle = defineReaction("airlock.cycle", { sequence: airlock.flatMap((s) => s.arm()) });
  const sealed = defineReaction("airlock.sealed", (on: SeamEventParams) => on.seam.disarm());
  return {
    reactions: [cycle, sealed],
    triggerEvents: getMapEntities("trigger", { tag: "airlock_button" }).map((t) => t.on("enter", [cycle])),
    seamEvents: airlock.map((s) => s.on("arrive", [sealed])),
  };
}
```

Luau mirrors it: `s:arm()`, `s:disarm()`, `s:on("arrive", { reaction })` under
`seamEvents`, and `on.seam:disarm()`.

### The `arrive` event

The destination seam fires `arrive` once for each player who arrives through it
(Continue at a saved seam place included), on the host, in the first game tick
after that player appears. It fires whether the seam is on or off, and never for
a player of the same crossing who arrived at a player start. After a seamless
crossing it comes after the map's `levelLoad`, once the whole map is in place.
Its reaction receives `on.activators` (the arriving player) and `on.seam` (the
seam, which can `arm` and `disarm`). A brush `on_arrive` and a script binding
both run.

Arming and disarming take effect at the start of the next game tick, as they do
for teleporters.

### The `waiting`, `ready` and `cancelled` events

A seamless seam tells the map being left what becomes of a wait:

| Event | When it fires | Use it to |
|-------|---------------|-----------|
| `waiting` | Once, when a player in the seam has to wait. | Show that the door is working: lamps that pulse, a hum, a sign. |
| `ready` | Once, when the wait is over. The maps change on the next frame. | Put back what `waiting` changed, so both maps look the same. |
| `cancelled` | Once, when the wait is given up and this map plays on: the seam emptied, a script disarmed it, or another seam took over. | Put back what `waiting` changed. |

A crossing that never has to wait fires none of them. A wait that ends in a
loading screen, a level change or a return to the frontend fires no `cancelled`,
since this map is gone.

Here an airlock's lamps pulse while the door waits:

```typescript
import { defineReaction, getMapEntities } from "postretro";

export function setupLevel() {
  const airlock = getMapEntities("seam", { tag: "airlock" });
  const lamps = getMapEntities("light", { tag: "airlock_lamp" });
  const powering = defineReaction("airlock.powering", {
    sequence: lamps.flatMap((l) => l.pulse({ min: 0.2, max: 1.0, periodMs: 600 })),
  });
  // A fade that plays once leaves its last value in place, so this returns each
  // lamp to its authored brightness at once.
  const idle = defineReaction("airlock.idle", {
    sequence: lamps.flatMap((l) => l.fade({ from: 1.0, to: 1.0, periodMs: 1 })),
  });
  return {
    reactions: [powering, idle],
    seamEvents: airlock.flatMap((s) => [
      s.on("waiting", [powering]),
      s.on("ready", [idle]),
      s.on("cancelled", [idle]),
    ]),
  };
}
```

```luau
function setupLevel()
  local pulses, steady = {}, {}
  for i, lamp in ipairs(getMapEntities("light", { tag = "airlock_lamp" })) do
    pulses[i] = lamp:pulse({ min = 0.2, max = 1.0, periodMs = 600 })
    steady[i] = lamp:fade({ from = 1.0, to = 1.0, periodMs = 1 })
  end
  local powering = defineReaction("airlock.powering", { sequence = pulses })
  local idle = defineReaction("airlock.idle", { sequence = steady })
  local seamEvents = {}
  for _, s in ipairs(getMapEntities("seam", { tag = "airlock" })) do
    table.insert(seamEvents, s:on("waiting", { powering }))
    table.insert(seamEvents, s:on("ready", { idle }))
    table.insert(seamEvents, s:on("cancelled", { idle }))
  end
  return { reactions = { powering, idle }, seamEvents = seamEvents }
end
```

`ready` has one frame to be seen in. Use it for things that happen at once, not
for a slow fade or a `wait`: those are cut off when the maps change.

Each reaction receives `on.seam`, and `on.activators`: every player inside the
seam at that moment. When a wait is given up because the seam emptied, that is
nobody. A sound still plays then, but a screen effect such as a flash has no
player to show it to.

Brush `on_waiting`, `on_ready` and `on_cancelled` name reactions the same way as
`on_arrive`, and run beside any script binding.

### Share a value between the two maps

Declare a store in your mod, and both maps can read and change its value. Here
each arrival moves one number on, and the number picks the colour of the lamps
tagged `dock_lamp`. Come back to the first map, and its lamps show what the second
one counted.

1. List the store in your mod's `stores`. A `shared` value reaches every player,
   and needs an identity: run `bin/postretro mint-identity <mod>`.
2. Give both maps the script below, and set `on_arrive` to `trips.arrive` on both
   seams.
3. Tag a few lamps `dock_lamp` in each map, outside the seam, so the seam still
   looks the same as the maps change. Leave `_bake_only` off them: a script cannot
   find a bake-only light. Then build both maps.

A store value simply stays as the maps change, and a level's own crossing on it
starts with its level: what is already true by then fires nothing, so let each
arrival change the value.

```typescript
import { defineReaction, defineStore, getMapEntities, read, updateState } from "postretro";
import { onStateCrossing } from "postretro/ui";

// A real mod keeps this in a file of its own, which its start script imports too.
const trips = defineStore("trips", {
  step: { type: "number", default: 0, network: "shared" },
});

const COLORS = [
  { x: 1.0, y: 0.1, z: 0.1 },
  { x: 0.1, y: 1.0, z: 0.1 },
  { x: 0.1, y: 0.2, z: 1.0 },
];

export function setupLevel() {
  const lamps = getMapEntities("light", { tag: "dock_lamp" });
  const step = read(trips.step);
  // One colour on, and round again after the last.
  const arrive = defineReaction("trips.arrive", [
    updateState(trips.step, step.ge(COLORS.length).select(1, step.plus(1))),
  ]);
  const shows = COLORS.map((color, i) =>
    defineReaction(`trips.color${i + 1}`, {
      sequence: lamps.flatMap((l) => l.colorShift({ values: [color], periodMs: 1000 })),
    }));
  return {
    reactions: [arrive, ...shows],
    crossings: shows.map((show, i) => onStateCrossing(step.eq(i + 1), [show])),
  };
}
```

```luau
local UI = require("postretro/ui")

-- The same as in the mod's start script, which registers it.
local trips = defineStore("trips", {
  step = { type = "number", default = 0, network = "shared" },
})

local COLORS = {
  { x = 1.0, y = 0.1, z = 0.1 },
  { x = 0.1, y = 1.0, z = 0.1 },
  { x = 0.1, y = 0.2, z = 1.0 },
}

function setupLevel()
  local lamps = getMapEntities("light", { tag = "dock_lamp" })
  local step = read(trips.step)
  -- One colour on, and round again after the last.
  local arrive = defineReaction("trips.arrive", {
    updateState(trips.step, step:ge(#COLORS):select(1, step:plus(1))),
  })
  local reactions, crossings = { arrive }, {}
  for i, color in ipairs(COLORS) do
    local steps = {}
    for _, lamp in ipairs(lamps) do
      table.insert(steps, lamp:colorShift({ values = { color }, periodMs = 1000 }))
    end
    local show = defineReaction("trips.color" .. i, { sequence = steps })
    table.insert(reactions, show)
    table.insert(crossings, UI.onStateCrossing(step:eq(i), { show }))
  end
  return { reactions = reactions, crossings = crossings }
end
```

Every player's arrival counts, so a party moves the number on by its size. Use
more colours than players who may arrive together: with as many or fewer, the
number can come back to where it stood, and the lamps stay as the map lit them.
