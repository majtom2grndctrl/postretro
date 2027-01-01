# E25--seam-double-back — research

Read at 56e804290. Source facts unless a line says run or measured.

## The defect

Run at 56e804290 on the bent-hallway fixture, as a temporary test since removed. A host player crosses from the near end, the previous map is delivered as the held level at once, and the player walks back over the same path.

| Latch | Walk back | Ends in |
|---|---|---|
| As shipped | Latched until past the near end; no wait opened, no swap queued, though the previous map was held at every step | The new map's near-end room |
| Cleared, and the seam told to admit whoever stands in it | Swap queued on the first step | The previous map |

The run covers one player and a previous map that is ready. It says nothing about the reload window or co-op.

- `SeamStage::latch_spawned` latches a spawned pawn to every seam its capsule overlaps. `run_tick` skips touch and use for a latched pawn, and removes the latch only when the capsule stops overlapping.
- Touch fires on an entry edge, so clearing the latch alone is not enough: a player already inside has no edge. `note_newly_armed` is the existing way to admit standing occupants.
- The return prefetch does start at once: the arrival is inside the return seam's prefetch region. The previous map is loading, then held, while nothing asks for it.
- Shipped as known: `docs/level-seams.md` ("A player may turn round after the maps have changed"), `content/dev/maps/puzzle-seam.README.md` ("Turning back"), and the walk test `a_seam_pair_walk_that_falls_turns_back_and_dies_goes_on`.

## The same dead end on a first crossing

A player walks in from A, B is not ready, they turn round and walk back. The wait stands while anyone is inside (`door_outcome`), so if B turns ready while they pass the bend, they swap into B walking towards B's dead end. A's reload has only just begun, so they reach the dead end first. The hold on a player walking home closes this.

Cancelling the wait instead would break the airlock: a player who steps in and turns to watch the door shut would end the wait and then stand in a closed room with nothing loading.

## Which end is home

- Nothing in the PRL names a seam's ends. `SeamWindowRecord` holds cells, windows and light layers only.
- Portals between a seam cell and an outside cell are the seam's openings; `seam_sight.rs::openings_out` (compiler) and `doors_held_shut_at` (runtime) each find them.
- `HubGraph` and `portal_graph_from_sections` are in `postretro-level-format`, so runtime and prl-build can share the derivation. Portals ignore doors, so a shut door does not hide a room.
- Read in the `.map` files: the airlock, dock and horde maps each keep their one `player_spawn` on their own rooms' side of the seam. `tools/tests` assert the same of the airlock, dock and puzzle pairs ("each map starts the player in its first room").
- A map whose start reaches the seam only through a teleporter has neither end qualify. It gets the warning and today's latch.

## Distance home

The measure must never change by more than the distance walked, or a straight walk could read as a reversal. Paths stay inside the seam: a way round through the rooms is no way home.

- Cell-centre or portal-centroid distances jump as a player crosses a wide portal off its centre. Unfit on their own.
- Distance to the nearest point of each portal polygon, plus that portal's own distance home by the same rule, is continuous across a portal and never outruns the walker. It can stand still where portals touch at an edge. That is the safe error: a turn is noticed late, never invented.

## Rivals

| Shape | For | Against |
|---|---|---|
| Heading clears the latch (chosen) | Small; no timer; one rule for both directions | Leaves the reload window |
| Keep the level just left resident | Going back is instant; peak stays at two levels, since the return prefetch is held anyway | The commit consumes the loaded bundle and the pools are keyed per load, so the released level would have to be turned back into a held one, entities fresh. A large change for a window measured in seconds, and it does nothing for the turn made at the swap point |
| Remember the end each player came in by, and carry it across | Needs no `player_spawn`; works on looped and teleporter-only maps | Says nothing for a player who spawns in the seam; prl-build cannot check it. A later fallback where neither end qualifies |
| Swap only past the seam's middle | Positional hysteresis, no heading | Fails where the blind stretch is off centre, and for a fast player whose blind stretch ends before the middle |
| Clear the latch on a timer, or once out of the blind stretch | Smallest | Bounces a player who stands or fights near the bend |

The turn made at the swap point: a first crossing swaps on its first blind frame, at the edge of the blind stretch nearest the end the player came in by. A turn counts only after the set distance, so one begun closer than that to the edge is past it, and seen out, before the seam activates. A smaller set distance shrinks this and brings back swaps from jitter.

Measured by U3 (`done/E25--seamless-seam/plan.md`, Manual 4, Mac 5300M): dispatch until held, at worst 0.50 s on the horde pair and 2.12 s on the stress pair. The return load also waits for the left level's pools to be released, which those figures do not include. Hence the measured row.

## What promotion amends

Hub D11 and its table, hub D7's table (a new hold, and a new way for a wait to end), `entity_model.md` §7e (Seamless crossing) for the same two, and the hub's pinned ordering "Arrival inside the return seam"; `entity_model.md` §7e (Latch); `networking.md` ("Every player counts"), which turning back narrows for activation only. The build rewrites `docs/level-seams.md` in both places that describe the latch.

## Co-op cases

After A→B a guest has no pawn on the host until it has loaded B and is let in; until then `viewers_inside` cannot see it. If B→A swapped first, unload would clear the guest's stored arrival and it would arrive at a player start.

| Player 1 | Player 2 | Any one turned back is enough | Everyone turned back (chosen) |
|---|---|---|---|
| Turned back | Inside, heading home | Swaps to A, where player 2 now heads for A's dead end and so has turned back: swaps to B, and on | Stays in B |
| Turned back | In B's rooms | Player 2 is pulled to A's player start | Stays in B; player 1 meets the dead end, or walks out and in to take the party |
| Turned back | Still loading B | Player 2 loses their place | Stays in B until they are in and agree |
| Turned back | Turned back | Swaps | Swaps |

The first row rules the left column out: it bounces with no one reversing. A middle rule, where only players inside must agree, passes that row and fails the next two.

## Pinned orderings

P1 and P4 wait on open questions in the brief.

| id | Scenario | Ordering | Expected |
|---|---|---|---|
| P2 | One player turned back, another not or still loading | Turned back → then the seam is armed, or use is pressed, or a queued swap is dropped, or the hold after a swap ends | No activation from any of the four until all agree |
| P3 | First crossing given up, next map ready, eye in the blind stretch | Walking home → a frame with no tick → walking home | Held throughout |
| P5 | Lone player, latched after a crossing | Dies inside before turning back → a tick with nobody `inPlay` or `loading` | No activation |
| P6 | Player inside the seam | Walks → respawns, or is teleported, to another place in the same seam → stands | The move adds nothing to either heading |
| P7 | Frames that finish a swap | Leaves by the dead end → comes back in by it → the hold ends | Latched; no activation |
| P8 | Puzzle pair, after the maps change | Falls → walks to the steps on the dead-end side → climbs → goes on | Reaches the second map's rooms; no loading screen, no dead end |
