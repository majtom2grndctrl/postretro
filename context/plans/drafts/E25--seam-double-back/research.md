# E25--seam-double-back — research

Seam behaviour read and run at 56e804290; no seam, load or startup source changed between it and 8a229970c, where the rest was read. Source facts unless a line says run, measured or *inferred*.

## The defect

Run on the bent-hallway fixture, as a temporary test since removed. A host player crosses from the near end, the other map is delivered as the held level at once, and the player walks back over the same path.

| Latch | Walk back | Ends in |
|---|---|---|
| As shipped | Latched until past the near end; no wait opened, no swap queued, though the other map was held at every step | The new map's near-end room |
| Cleared, and the seam told to admit whoever stands in it | Swap queued on the first step | The other map |

The run covers one player and a map that is ready. It says nothing about the reload window or co-op.

- `SeamStage::latch_spawned` latches a spawned pawn to every seam its capsule overlaps. `run_tick` skips touch and use for a latched pawn, and removes the latch only when the capsule stops overlapping.
- Touch fires on an entry edge, so clearing the latch alone is not enough: a player already inside has no edge. `note_newly_armed` is the existing way to admit standing occupants.
- Shipped as known: `docs/level-seams.md`, `content/dev/maps/puzzle-seam.README.md` ("Turning back"), and the walk test `a_seam_pair_walk_that_falls_turns_back_and_dies_goes_on`.

## The way back today

1. The swap frame releases the map left. Its memory goes a few frames later, once the GPU is done with it.
2. The same frame picks the seam the players stand in, and the next one starts its load, usually while the swap's later frames still run.
3. The file is read, prepared and uploaded. Pools wait for the fit guard, which waits for the retiring ones.
4. Once held, the level script's VM builds at 0.75 ms a frame, with none on a swap's frames.
5. A crossing then needs the lighting settled for where the players would arrive.

Keeping the map removes step 3 and the wait on step 1 (*inferred*). Steps 4 and 5 stay.

Measured by U3 (`done/E25--seamless-seam/plan.md`, Mac 5300M), worst time from starting a load to holding it: airlock 0.31 s, horde 0.50 s, stress 2.12 s, oversized 5.27 s. Nearly all of the last is composing probe light, not reading. So keeping the map pays only if its composed light is kept with it. A VM takes 12–18 ms of work in TypeScript and 26–30 ms in Luau, so up to 40 frames at the cap. A swap's later frames number 2 to 5.

## Memory

- Before a swap with the local eye in the region, the running map's pools stand at window size, and so do the held map's. After it, the entered map stays at its window's size while the local eye is in its region (`ResizePolicy`, `entered`). So both maps already fit together at the swap, and keeping the old one asks for no more than that.
- Glossy targets belong to the published set alone. `KeepResident` releases them.
- A guest can set off a swap with the host's eye outside the region. The map left then stands at its full size, which the fit guard allowed beside the held one. The host arrives at a player start, outside the region, and the entered map wants its whole size back. `rendering_pipeline.md` §4 makes that wait for the map left to leave the ledger. Keeping it would put that off for as long as the guest stays, so the rule has to change.
- `LevelLoads` has one active load and `SessionStreaming` two places, running and beside. The kept map takes the one beside. A second seam's load supersedes it, as it does any load ahead.

## What a swap uses up

What a held level needs, and what is left of it once that level has run. Read by an agent, spot-checked: `publish_level_set`, `PreparedModel::parsed`, `ResizePolicy`, `build_held_script_vm`.

| Part | After running | To hold it again |
|---|---|---|
| Parsed world, script source, static collision | Whole; the unload drops it | Keep |
| Geometry, textures, materials, shadow maps | Whole in the GPU set | Keep the set (`KeepResident`) |
| Lightmap, mask, SH and probe pools, with their sessions | Valid, resident for the last view | Keep; the sessions need a way back from running to beside, which does not exist |
| Light buffers, animation descriptors, scripted samples, promoted weights, composed rows | Hold what play wrote | Bring to what the record restores. Any light whose value moves stales its rows (`rendering_pipeline.md` §4, Changing light). No reset to authored was found |
| Fog volumes, sprites, mirror targets | Rewritten each frame, or handed back | Nothing known |
| Mover start poses, entry points, first light, arrival cells | Dropped | Make again from the world. First light also needs the model list |
| Prepared models | Taken by the commit | The shared model cache carries their parse products while an entry lives |
| Decoded sounds | Taken by the commit | Put by, or decode again from disk |
| Script VM | Served its one run | Build again |
| Navigation, registry, light and fog bridges | Cleared | Built by the commit, as ever |

Generation numbers only rise, and a prefetch, a queued swap and stage retirement are all keyed by one. A kept map needs a new one. `reserve_lightmap_generation_floor` argues its safety from the old session ending before the commit, which no longer holds.

## Whose end is whose

- Nothing in the PRL names a seam's ends. Portals between a seam cell and an outside cell are its openings; `openings_out` (compiler) and `portals_held_shut` (runtime) each find them.
- The first draft derived home from the map: the end a `player_spawn` can be reached from without going through the seam. It needed a build warning, and failed where both ends or neither qualify. Where home came out as the same end in both maps, walking on read as turning back, and bounced.
- Learning it from play avoids both. Players cross only from a map's own rooms, so the end they came in by is that map's.
- What can still be learned wrong: a player who spawns inside a seam on a first visit, leaves by the far end, and comes back in by it. Taken for home, that end would be handed on at every crossing, and both maps would then lead only to dead ends. So such a player teaches nothing until they have been outside the window.
- The same could come of forgetting. `resumeInPlace` can put a player in a seam, or in its dead end, that the run's one checkpoint does not name. A seam that had forgotten its ends would be taught backwards by the next walk in. So the run remembers, and not the checkpoint.
- Accepted: on a map wholly inside the window, a player who began inside a seam nobody has learned can never teach it. It keeps today's latch.
- Accepted: a teleporter that ends in a dead end, before anyone has walked in from the rooms, lets its player teach the seam backwards. Both maps then lead to dead ends whichever way they walk, which is worse than today. Nothing tells that room from a real one reached by teleporter, and the second must teach. Only a mapper who aims a teleporter at a sealed room meets it, so the docs warn of it.
- A seam with more than two ends counts every end but the one walked in by as the other map's. A third end that is the first map's too is a dead end on the other side, as today.

## Distance to an end

The measure must never change by more than the distance walked, or a straight walk could read as a reversal. Paths stay inside the seam: a way round through the rooms does not count.

- Cell-centre or portal-centroid distances jump as a player crosses a wide portal off its centre. Unfit on their own.
- Distance to the nearest point of each portal polygon, plus that portal's own distance by the same rule, is continuous across a portal and never outruns the walker. It can stand still where portals touch at an edge. That is the safe error: a turn is noticed late, never invented.
- One distance is not enough. From either end alone, a side room reads as walking away and then back. Half the difference between the distances to the far end and to home holds still in a side room off a hallway, moves metre for metre along the hallway, and never outruns the walker either.
- A move that counts as no step shifts the marks by what it changed.
- A jump counts both up and down, or hopping under an opening overhead would add up to a turn. Only the part of a fall below where the player left the ground is a drop. What they travel along the seam meanwhile is still theirs.

## Rivals

| Shape | For | Against |
|---|---|---|
| Heading clears the latch, and the map left is kept (chosen) | No timer; one rule for both directions; the way back does not wait on a disk | The largest change: a running level becomes a held one |
| Heading alone, and the map loads again | Small | A wait of up to five seconds on today's maps, longer on bigger ones |
| Keep the map running as it stands, entities and all | Exact; nothing restored | A second world to hold still, and a second behaviour beside the record, which a reload or a restart must use anyway |
| Swap a first crossing only once the player is the set distance into the blind stretch | An early turn still counts while nobody sees out | Every first crossing comes later, and a player at speed has less room left to swap in. A door-sealed or short stretch needs an exception |
| Swap only past the seam's middle | No heading | Fails where the blind stretch is off centre, and for a fast player whose blind stretch ends before the middle |
| Clear the latch on a timer, or once out of the blind stretch | Smallest | Bounces a player who stands or fights near the bend |
| Hold a first crossing while its player walks home | Spares a swap there and back | Must tell standing from walking. An airlock player who steps back to the shut door and waits would be held for good, or released by a timer |

The turn made at the swap point: a first crossing swaps on its first blind frame, at the edge of the blind stretch nearest the end the player came in by. A turn counts only after the set distance, so one begun closer than that to the edge is past it, and seen out, before the seam activates. A smaller set distance shrinks this and brings back swaps from footwork. Each needless swap costs a guest a loading screen and runs `arrive` and `onResume` again.

## Proposed answers

Cases the third detail review found, none a blocker. Each settles what a Decision says, so none is applied until the owner agrees. Traced from source and the brief's rules, not run.

| # | Case | As drafted | Proposed |
|---|---|---|---|
| 1 | A mod with no `saves` block has one run that never ends. A mapper walks a seam, then moves or lengthens its hallway | The run keeps the old ends for good. Walking in from the rooms can latch, and the seam never crosses again. A seam taught backwards stays so after its cause is fixed | The run also forgets on a start from the frontend and on booting straight into a level, as it forgets every map's record. It forgets one seam's ends when either of its maps has been rebuilt. A reset at Continue still forgets none |
| 2 | One map enters the seam by a drop. A player walks back up the wrong way from below | They stand in the first map with home overhead and only its closed room to walk to. Today stepping out and in takes them back; latched at the far end, they may never get out | The mapper's to prevent, and the docs say how: give the first map a way up, or keep the seam disarmed in the second. The engine cannot cheaply tell that home is out of reach |
| 3 | The far end is overhead, and a jump on the spot rises more than the set distance: an air jump, low gravity, or a short seam | The Decision calls it a turn, and the row says it never is. As a turn it swaps in mid-air, and the fall back may swap again | Height gained in the air counts only once the player has landed |
| 4 | At a use seam, the player who pressed use steps out while a wait is open. A friend who also came in by the home end has not pressed | No way in activates a use seam, so nobody is said to ask | Everyone inside who came in by the home end asks, pressed or not, as at a touch seam. So does one who stood there when the seam was armed |

## Co-op cases

After A→B a guest has no pawn on the host until it has loaded B and is let in. Until then `viewers_inside` cannot see it, and it has no eye to keep A with. If B→A swapped first, unload would clear the guest's stored arrival and it would arrive at a player start.

| Player 1 | Player 2 | Any one turned back is enough | Everyone turned back (chosen) |
|---|---|---|---|
| Turned back | Inside, heading home | Swaps to A, where player 2 now heads for A's far end and so turns back: swaps to B, and on | Stays in B |
| Turned back | In B's rooms | Player 2 is pulled to A's player start | Stays in B; player 1 meets the dead end, or walks out and in to take the party |
| Turned back | Still loading B | Player 2 loses their place | Stays in B until they are in and agree |
| Turned back | Turned back | Swaps | Swaps |

The first row rules the left column out: it bounces with no one reversing. A middle rule, where only players inside must agree, passes that row and fails the next two.

## What promotion amends

- `entity_model.md` §7e: Latch; Seamless crossing, for a new way a wait ends.
- `boot_sequence.md` §3, §4: what becomes of the map left at a swap; the unload table.
- `rendering_pipeline.md` §4 (Seam windows): *B yields*, *Release*, and *Policy*, where time joins the facts a release is decided from. The IP constraint on dwell time stands: it is about capacity, and the count sets none.
- `networking.md` ("Every player counts"), which turning back narrows for activation only. §Session-state ledger, for what the run knows of its seams.
- Hub D11 and its table, D7's table, and the pinned ordering "Arrival inside the return seam".
- The build rewrites `docs/level-seams.md` in both places that describe the latch, and where it says a map is loaded fresh. It also tells a mod to set `touch` and `use` false for a dead state, and warns against a teleporter into a far end's closed room.

## Pinned orderings

| id | Scenario | Ordering | Expected |
|---|---|---|---|
| P2 | One player turned back, another not or still loading | Turned back → then the seam is armed, or use is pressed, or a queued swap is dropped, or the hold after a swap ends | No activation from any of the four until all agree |
| P5 | Lone player, latched after a crossing | Dies inside before turning back → a tick with nobody who has a say | No activation |
| P6 | Player inside the seam | Walks → respawns, or is teleported, to another place in the same seam → stands | The move adds nothing to either heading |
| P7 | Frames that finish a swap | Leaves by the far end → comes back in by it → the hold ends | Latched; no activation |
| P8 | Puzzle pair, after the maps change | Falls → walks to the steps on the far side → climbs → goes on | Reaches the second map's rooms; no loading screen, no dead end |
| P9 | Swap part-way, the map left just kept | Swap frame → `loadLevel`, or suspend → the commit's last frame never comes | Both maps go; nothing of either stays in memory or in the load list |
| P10 | A light changed by play in the map left | Script recolours it → swap → held frames compose the kept map → swap back → first drawn frame | Lit as the record says in every frame drawn; no picture shows the authored or the stale light |
| P11 | First crossing into a map, then a crash or a quit that reverts | Crossing's save → the run ends before any other save → Continue → turns back | The map starts, as a first visit does; the seam knows whose end is whose, and activates |
| P12 | Two players, a frame of several ticks | All turned back on an early tick → one heads home, or steps out, on a later tick of that frame → the evaluation | No swap, and no wait opens |
| P13 | One player walked in from the home end, another elsewhere or latched | Walked in → the seam is armed, or use is pressed, or a queued swap is dropped and offered again, or the hold after a swap ends | Activates, as today; the other's heading is not asked |
| P14 | Player latched in a seam | Arrives → the running map is reset whole, in place → the seam is armed, or use is pressed | Still latched; no activation until they turn back or leave |
| P15 | First approach, other map not ready | Walks in by the home end → out into the dead end → quits → resumes in place → walks in by the far end | Latched; the seam's ends are as first learned |
| P16 | Two players after a crossing, one in the home rooms and one inside, latched and heading home | First steps in over the home end → a wait opens → steps out before a blind evaluation → the evaluation | One **cancelled**; no swap |
