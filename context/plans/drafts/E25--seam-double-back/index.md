# E25--seam-double-back

Brief · compact · Epic 25 · reads: `context/lib/entity_model.md` §7e, `context/lib/networking.md` §Slot lifecycle, `docs/level-seams.md` · read at 56e804290

> **Needs rework; do not review or build from this text** (owner, 2026-12-31). Both maps now stay in memory until every player leaves the load region, and a map is as the players left it when they return. That replaces the non-goals on keeping the map just left and on remembering what happened in a map, and the decisions and rows about a previous map still loading. Waits on `Revisited-map state and resets` (roadmap, Epic 25).

## Problem

Raised by the owner, on the seamless seams U3 shipped. A player who crosses a seamless seam and turns round before leaving it walks into the new map's dead end: the small closed room behind the end they came in by. The cause is the arrival latch (hub D11): it ignores the player until their capsule leaves the seam, so nothing asks for the map behind them, though that map is already loading. Reproduced on the bent-hallway fixture: with the map behind them ready throughout, the player walks out into the dead end; with the latch cleared, the same walk takes them home. U3 shipped this knowingly; `docs/level-seams.md` tells authors to dress the dead end as a shut way. When this is done, a player who turns round inside a seamless seam walks back into the map they came from, with no loading screen once it has loaded, and no way of moving inside the seam bounces them between maps.

Terms: a seam's **home end** opens on the running map's own rooms; its **dead end** opens on the closed room. *Turned back* means having walked a set distance towards the dead end since last heading home.

## Decisions

- **Turning back clears the latch.** In a seamless seam a latch now clears two ways: the capsule leaves, or its player turns back. Clearing it by turning back counts as walking in, so a touch seam activates; a use seam takes the next press. This amends D11 and `entity_model.md` §7e (Latch).
- **Heading home again sets it.** A player who turned back and then walks the same distance home is latched again, and a wait only they held ends with **cancelled**. Every arrival starts latched and every swap turns the ends round, so each swap costs a fresh, deliberate reversal. That is what stops a bounce; no timer does.
- **Coming in by the dead end latches, as a spawn does.** Such a player is walking to the running map's rooms, which are the right ones. Today they activate the seam and are carried to the other map's dead end.
- **A player who came in by the home end is never latched for turning round.** Pacing an airlock while its door powers up must not cancel the wait. Instead the swap holds while any player inside is walking home, and goes ahead once they stand still or turn on. Like the blind check's hold it has no timeout (D7); without it, a player who gives up a first crossing is swapped into the same dead end.
- **The engine works out which end is home; authors set nothing.** Home is the end from which a `player_spawn` can be reached without going through the seam. Runtime and prl-build share one derivation from data the PRL already holds. Where both ends or neither qualify, the seam keeps today's latch, and prl-build warns that turning back will not work there. D9 pairs a default with an override; this ships none, because no map needs one yet and a key added later breaks nothing.
- **While the previous map is still loading, the running map plays on.** Turning back opens the ordinary wait: **waiting** fires, the swap comes at the first blind moment after the map is ready, and D8's loading screen covers a wait whose load fails or runs out of time.
- **Turning back never activates a seam whose load has already failed.** Otherwise a short step back would raise a loading screen. Walking in from the running map's rooms still does, as today.
- **A short stretch of dead end remains in a seam with no door.** A player meets it who turns back before the map is ready, or within the set distance of where the maps changed, since they can see out by the time the turn counts. They turn round again and cross on the next try, or walk on.
- **In co-op, turning back takes everyone or no one.** It activates the seam only while every player the session counts as `inPlay` or `loading` (`scripting.md` §5, Session players) is inside it and turned back. Players walking opposite ways therefore stay in the running map, nobody already in its rooms is pulled out, and a guest still loading is not yet inside, so they keep their place. This diverges from D5, which leaves waiting for the party to the mod: a mod cannot see which way a player walks, and arming keeps latches.
- **Walking in from the running map's rooms still takes the party, as today.** It is a deliberate act, and it is the way back for a player whose friends have gone ahead.
- **Host-only simulation state, as latches are.** No wire field, script name, map key or PRL section is added.
- Non-goals. *Classic seams* keep the latch: a loading screen for a short step back is worse than the walk. *Keeping the map just left in memory* is the strongest rival to the wait (`research.md` §Rivals). *Remembering what happened in a map*: going back loads it fresh, as today (roadmap). *Co-op clients crossing without a loading screen*: U4. *Whether being carried by a mover counts as walking*: U5.

## Acceptance

### Automated

**Going back**
- [ ] On the bent-hallway fixture, a player crosses, walks on, turns round inside the seam and walks back with the previous map ready: they come out in the first map's rooms, at the matching place, with no loading screen.
- [ ] The same walk with no turn never swaps again, at walking and at sprint-dash speed, and neither does standing, strafing, or stepping back by less than the set distance, any number of times.
- [ ] Turned back at exactly the set distance: the seam activates once. Continuing on does not activate it again. Backing off in steps, with shorter steps home between, counts once the net is the set distance.
- [ ] During the frames that finish the swap a turn counts, a turn home counts, and coming in by the dead end latches. (P7)
- [ ] A use seam ignores a press while its player is latched, a repeated press right after a crossing included, and takes one once they have turned back.
- [ ] In a classic seam, turning back clears no latch and requests nothing. Leaving and coming back in does, as today.
- [ ] On the puzzle pair, a player who falls after the maps change, climbs out and goes on reaches the second map's rooms, with no loading screen and no dead end. The fall itself counts as no walk. (P8; on demand: a baked pair and a GPU)

**No bounce**
- [ ] Turned back with a wait open, then home by the set distance: one **cancelled**, no swap. Turning back again opens a new wait.
- [ ] Having gone back, a player who keeps walking comes out in the first map with no further swap.
- [ ] A player who comes in by the dead end reaches the running map's rooms with no swap; if they turn back inside, the seam activates.
- [ ] Respawning in the seam latches; a teleport into it activates as today; arming a seam activates it for a player who has turned back and not for a latched one. A respawn or teleport is no walk, from one place in the seam to another included: turning is measured from where the player then stands. (P6)

**Walking home during a first crossing**
- [ ] A player who came in by the home end walks home as the next map turns ready: no swap while they walk. They stop: the swap goes ahead with one **ready**. They leave: one **cancelled**. Frames with no tick and frames with several read the same. Pressing against a shut door is standing. (P3)
- [ ] Pacing an airlock both ways by more than the set distance, while the wait is open, never ends the wait.

**Previous map not ready**
- [ ] Turned back before it is ready: one **waiting**, then a swap at the first blind evaluation after it is ready.
- [ ] The player reaches the dead end first and steps out of the seam: one **cancelled**, no swap, no loading screen.
- [ ] The load fails during the wait, or stays unready for the timeout: the loading screen, one warning, and arrival in the previous map.
- [ ] The load had failed before they turned back, or this map has no window for the seam: no wait and no loading screen. Walking in from the running map's rooms crosses behind one.
- [ ] They turn at once where the maps changed, with the previous map ready: nobody is stuck and no loading screen. In again, and turning back at least the set distance past that place, they cross at once.

**Co-op, on the host**
- [ ] Two players inside: both turned back swaps; one turned back and one heading home does not, whichever turns first, and on one tick.
- [ ] One turned back, one in the running map's rooms, or one guest still loading: no swap, and nobody is moved.
- [ ] The last player who disagreed turns back, goes down, dies or disconnects: the seam activates though the other stands still. A player the session counts as `down` or `reconnecting` has no say, by a mod's own `occupancy` rule where it declares one; one who is down crosses with the party.
- [ ] One turned back and another not, or a guest still loading: arming the seam, a press on a use seam, a swap dropped and offered again, and the end of the hold after a swap each activate nothing. With all turned back, each does. (P2)
- [ ] Nobody who has a say has turned back, a lone player who dies latched or a party all down: no activation. One who turned back and dies in the open wait crosses, as today. (P5)
- [ ] One player walks in from the running map's rooms: the party crosses as today, held while another inside walks home. In the next map nobody is swapped again without turning back.

**Which end is home**
- [ ] The end is found for a straight, a bent and a many-celled seam, for each of two seams in one map, and through a door that starts shut. The game and prl-build name the same end.
- [ ] Both ends or neither reach a `player_spawn`: the seam behaves as it does today and prl-build warns once, naming it. Every dev seam pair builds without that warning.
- [ ] No new wire field, script name, map key or PRL section: the wire version, the FGD, the generated script types and the section ids are unchanged. (a grep gate)

### Manual

- [ ] Playtest turning back on the puzzle, horde, airlock and dock pairs, both directions. Watch for a swap nobody asked for, above all while fighting in the horde hallway, idling in the airlock and falling in the puzzle pit.
- [ ] Measure and report, on the Mac and the PC: time from a swap until the map just left is ready again, and on the doorless pairs, for turns made at several distances past the swap, whether the player sees the dead end and which held the swap: not ready, or not blind. Hypothesis: past the set distance only readiness holds it, and for under about two seconds.
- [ ] Two-machine co-op playtest with injected latency, early in the build: walk opposite ways after a crossing, turn back together, and turn back while the guest is still loading.
- [ ] `docs/level-seams.md` and the dev pairs' READMEs describe the new behaviour, and a reader can follow them.

## Path

- Touch activation, latches and the per-tick capsule test live in `SeamStage::run_tick`; the wait table in `door_outcome`; the reasons a swap holds in `Holder`; who is inside in `viewers_inside`. A wait that leads to no crossing ends today when nobody is inside or the seam is disarmed; it now also ends when only latched players remain.
- `SeamStage::clear_left_latches` runs while the level is held after a swap, and is the only stage work that does. Heading has to be tracked there too.
- Distance home: `HubGraph::meters_from` already runs over each seam at load. `research.md` §Distance home says why centroid distances alone would read a straight walk as a turn, and gives a measure that does not.
- Shape chosen: heading decides. Strongest rival: keep the level just left resident, so there is no wait.
- First slice: the bent-hallway fixture, one player, heading read from the fixture's own geometry. It proves that clearing the latch is enough to bring the player home.
- `a_seam_pair_walk_that_falls_turns_back_and_dies_goes_on` walks today's behaviour and changes with it.

## Open questions

- The decision against bouncing says every swap turns the ends round. That holds for the dev pairs and is not guaranteed: where home is the same end in both maps, walking straight on after a crossing reads as turning back, and bounces. Proposed: each swap compares the two maps' home ends, and where they do not lie opposite the arriving player keeps today's latch, with one warning. — owner: Dan — **blocks build**
- Does a wait opened by turning back end when the party stops agreeing? Proposed: yes, with **cancelled**. — owner: Dan — **blocks build**
- While a player walks home from a first crossing, how long a stop lets the swap go ahead, and is the loading screen held too? Proposed: a moment longer than a strafe or a jump, its length delegated; and yes. — owner: Dan — **blocks build**
- A guest held out for different content counts as `loading` for as long as they stay connected, so nobody can turn back until they leave. Proposed: accept, and say so. — owner: Dan — **blocks build**
- Should prl-build stay silent where both ends reach a `player_spawn`, since neither is then a dead end? Proposed: yes; warn only where neither does, and name the remedy. — owner: Dan — **blocks build**
- Until U5 decides, does being carried by a mover count as walking? Proposed: yes, and U5 takes the question. — owner: Dan — **blocks build**
- In co-op, should a player who turns back be able to take the party with them? Drafted as no: everyone turns back or nobody goes. — owner: Dan — **blocks build**
- In a hallway with no door, may a player who turns round almost at once still meet the dead end? Drafted as yes, and measured. Keeping the map just left in memory would cure only the part that waits on loading. — owner: Dan — **blocks build**
- The set distance: above combat jitter, under half the length of the shortest dev airlock; 1.5 m is the starting value. — **delegated**
- How "walking home" is told from standing for the hold. — **delegated**
