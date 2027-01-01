# E25--seam-double-back

Brief · resumable · Epic 25 · reads: `context/lib/entity_model.md` §7e, §7f · `context/lib/boot_sequence.md` §3, §4 · `context/lib/rendering_pipeline.md` §4 (Seam windows, Streaming frame bounds) · `context/lib/networking.md` §Slot lifecycle · `context/lib/testing_guide.md` §Resource bounds · `docs/level-seams.md` · builds on `ready/E25--map-state-and-resets`, `done/E25--seamless-seam` · hub: `drafts/E25--map-transitions` (its D-numbers, and units U3 to U5) · read at 8a229970c · evidence: `research.md`

## Problem

Raised by the owner, on the seamless seams U3 shipped. A player who crosses a seamless seam and turns round before leaving it walks into the new map's dead end: the small closed room behind the end they came in by. The cause is the arrival latch (hub D11). It ignores the player until their capsule leaves the seam, so nothing asks for the map behind them. Reproduced on the bent-hallway fixture: with that map ready throughout, the player walks out into the dead end; with the latch cleared, the same walk takes them home. That map is also thrown away at the swap, then loaded and lit again, so a quick turn can find it not ready. That takes up to half a second on the playable dev pairs, and five on the largest. When this is done, both maps stay in memory until every player has left the seam's surroundings. A player who turns round inside the seam walks back into the map they came from, as they left it, with no loading screen and no bouncing between maps.

Terms: each end of a seam belongs to one of its two maps. In the running map, the **home end** is its own, and the **far end** is the other map's. A far end often opens on a closed room, the **dead end**. A player has **turned back** once they have walked a set distance towards the far end since last heading home.

## Decisions

Marked (owner): decided by the owner in session, 2026-12-31.

**Both maps stay**
- **At a seamless swap the map left stays in memory, ready to go back to** (owner). It becomes the level loaded ahead for the seam the players arrived through. Nothing it still holds is read from disk or lit again. Going back keeps the other map the same way.
- **From then on it is a level loaded ahead like any other** (`rendering_pipeline.md` §4, Seam windows). It goes once no player's eye is in the seam's window: the prefetch region and the rooms that open onto it. Whatever else ends such a load ends this one. If players still want it, it loads again from disk, as today.
- **The running map's pools follow the same rule,** and grow back while a kept map waits beside it, where both fit. Today they wait for the map left to go, which a guest who lingers would now put off for good. Their size still follows the local eye's cell and a compiled bound, as §4's IP constraints ask.
- **Keeping a map saves time and never changes what players find.** Its entities, doors and triggers come back from its record through an ordinary commit, as they would after a load from disk (`entity_model.md` §7f). What waits is loaded data, lit as players would find it, and never its entities.
- **Every part of a running level says what becomes of it when that level goes back to waiting:** kept, put back, or made again. One that does not say fails a check. The unload table (`boot_sequence.md` §4) is the nearest thing, but an item missing from it passes. A part nobody thought of would show one visit's state in the next.
- **Going back is a crossing like any other.** It saves, sends `arrive`, runs `onResume` or `onStart` as the map state rules choose, and takes a co-op guest behind a loading screen until U4.

**Turning back**
- **Turning back clears the latch** (owner). In a seamless seam a latch clears when the capsule leaves, or when its player turns back. Turning back counts as walking in, so a touch seam activates, and a use seam takes the next press. This amends hub D11 and `entity_model.md` §7e (Latch).
- **Walking the same distance home sets it again,** and ends a wait that only turning back held open, with **cancelled**. Every arrival starts latched, and a swap turns home round, so each swap costs a fresh, deliberate reversal. That stops a bounce; no timer does.
- **The set distance is the engine's, and shrinks in a short seam,** so turning back works in one of any length. Hub D9 pairs a default with an author's override. This ships none: no map needs one yet, and a key added later breaks nothing.
- **Coming in by the far end latches, as an arrival does.** Such a player is walking to the running map's own rooms. Today they are carried to the other map's dead end.
- **The seam learns whose end is whose from play; authors set nothing.** The first player to walk in from outside marks their end as the running map's, and every other end as the other map's. A crossing hands that to the next map's seam, and replaces what it knew. Walking on after a crossing then always leads home, in maps whose rooms loop round and in maps reached only by teleporter too. The map's record keeps it, so Continue knows it.
- **Where nobody has yet walked in, the seam keeps today's latch,** as for a player who spawns inside on a first visit. The worst case is the old dead end, never a bounce.
- **A first crossing goes ahead though its player has turned round.** They arrive latched, and the next steps back turn them back. Holding the swap instead needs a rule for when walking home has stopped, and one that guesses wrong shuts a player in an airlock.
- **Turning back never activates a seam whose load has failed.** A short step back would raise a loading screen. Walking in from the home end still does, as today.
- **A short stretch of dead end remains in a seam with no door.** A player meets it who turns round within the set distance of where the maps changed, since they see out before the turn counts.

**Co-op**
- **Turning back takes everyone or no one.** It activates the seam only while every player with a say is inside it and has turned back. Players in play have a say, and so do guests still loading the map. The dead, the down, the disconnected and a guest held out by different content have none. Players walking opposite ways therefore stay in the running map, nobody in its rooms is pulled out, and a loading guest keeps their place. When the party stops agreeing, the wait ends with **cancelled**. This diverges from hub D5, which leaves waiting for the party to the mod: a mod cannot see which way a player walks.
- **Walking in from the home end still takes the party, as today.** It is a deliberate act, and the way back for a player whose friends have gone ahead.
- **Host-only simulation state, as latches are.** No wire field, script name, map key or PRL section is added.

**Non-goals**
- Classic seams keep the latch: a loading screen for a short step back is worse than the walk.
- Two maps drawn or simulated at once (`boot_sequence.md` §8). No time passes in the kept map.
- Co-op clients crossing with no loading screen: U4.
- Whether being carried by a mover should count as walking: U5. Until then it does.

## Acceptance

### Automated

**Going back**
- [ ] On the bent-hallway fixture, a player crosses, walks on, turns round inside the seam and walks back: they come out in the first map's rooms, at the matching place, with no loading screen and no level file read.
- [ ] The same walk with no turn never swaps again, at walking and at sprint-dash speed. Neither does standing, strafing, or stepping back by less than the set distance, any number of times.
- [ ] Turned back at exactly the set distance: the seam activates once. Going on does not activate it again. Backing off in steps, with shorter steps home between, counts once the net is the set distance.
- [ ] During the frames that finish a swap a turn counts, a turn home counts, and coming in by the far end latches. (P7)
- [ ] In a seam shorter than twice the set distance, straight and with a door at each end: turning back activates it, and walking on never does.
- [ ] A use seam ignores a press while its player is latched, a repeated press right after a crossing included, and takes one once they have turned back.
- [ ] In a classic seam, turning back clears no latch and requests nothing. Leaving and coming back in does, as today.
- [ ] On the puzzle pair, a player who falls after the maps change, climbs out and goes on reaches the second map's rooms, with no loading screen and no dead end. The fall itself counts as no walk. (P8; on demand: a baked pair and a GPU)
- [ ] There and back ten times without leaving the seam: each time the map entered is as it was left, `onResume` and `arrive` fire once, and the save names the map entered.

**No bounce**
- [ ] Turned back with a wait open, then home by the set distance: one **cancelled**, no swap. Turning back again opens a new wait.
- [ ] Having gone back, a player who keeps walking comes out in the first map with no further swap.
- [ ] A player who comes in by the far end reaches the home rooms with no swap. If they turn back inside, the seam activates.
- [ ] Respawning in the seam latches. A teleport into it activates as today. Arming a seam activates it for a player who has turned back, and not for a latched one. A respawn or teleport is no walk, from one place in the seam to another included. (P6) A whole reset of the running map in place leaves each player in the seam latched or not, as they were. (P14)
- [ ] A first crossing that swaps while its player walks home: they arrive latched, and the set distance further on the seam activates.

**Whose end**
- [ ] The ends are learned in a straight, a bent and a many-celled seam, for each of two seams in one map, and through a door that starts shut. A crossing hands them on, by a swap and behind a loading screen, a swap that only a guest was inside for included, and where the two landmarks are turned against each other.
- [ ] A pair whose rooms join both ends, and a map reached only by teleporter: walking on after a crossing never swaps, and turning back does.
- [ ] A player who crosses, quits inside the seam and continues, then turns back: the seam activates, and the other map loads ahead as on a first approach. The same from the save the crossing itself made, after a crash or a quit that reverts, into a map never visited: it starts, and turning back activates the seam. (P11) With `remember: false`, and for a player spawned inside on a first visit: today's latch, until someone walks in.

**The kept map**
- [ ] Right after a swap the map left is the level loaded ahead, its file is not opened again, and no light is composed again but for what a turn of the view or a changed light asks. It goes on the frame the last eye leaves the window, a guest's and a dead player's included. An open wait or a queued swap keeps it.
- [ ] Every part of a level's renderer set, streaming sessions and load products says what becomes of it. Adding one that does not say fails the build or a test naming it.
- [ ] Each thing that ends a level loaded ahead ends a kept one: a level request, a second seam's turn, a new shadow tier, suspend, and a growth the running map needs. While a player's eye is still in the region, the seam loads the map again and the crossing works. A `loadLevel` or suspend while the swap is part-way leaves neither map behind. (P9)
- [ ] The same walk back, once with the map kept and once with it loaded from disk: the same entities, doors, lights, sounds and navigation, and the same first picture. A light that a script recoloured and one caught mid-fade are as the record says on the first frame drawn. (P10)
- [ ] A whole reset of the kept map, and `resetEntities` on it, fired from the running map: players go back to it reset.
- [ ] Video memory and system memory: after the swap no more than before it, apart from what the running map spawned. After ten round trips, the same as after one. After everyone leaves the window, the same as if the map had never been kept. A swap a guest set off while the host stood far away is included.
- [ ] With a guest lingering in the window and the host outside it, the running map's pools reach whole-map size where both fit. Where they do not, the kept map goes as soon as the running map needs the room. The size asked for changes only with the local eye's cell, with a map coming to wait or going, and with a growth the running map needs: never with what the kept map holds or asks for.
- [ ] A texture, reflection or window-size setting changed while a map is kept: it comes back at the new setting.

**Not ready**
- [ ] Turned back before the other map is ready: one **waiting**, then a swap at the first blind evaluation after it is.
- [ ] The player reaches the dead end first and steps out of the seam: one **cancelled**, no swap, no loading screen.
- [ ] A reload fails during the wait, or stays unready for the timeout: the loading screen, one warning, and arrival in the other map.
- [ ] The load had failed before they turned back, or this map has no window for the seam: no wait and no loading screen. Walking in from the home end crosses behind one.
- [ ] They turn at once where the maps changed: nobody is stuck and no loading screen. In again, and turning back at least the set distance past that place, they cross at once.

**Co-op, on the host**
- [ ] Two players inside: both turned back swaps. One turned back and one heading home does not, whichever turns first, and on one tick.
- [ ] One turned back, one in the home rooms, or one guest still loading: no swap, and nobody is moved.
- [ ] The last player who disagreed turns back, goes down, dies or disconnects: the seam activates though the other stands still. One who is down crosses with the party. A guest held out by different content stops nobody.
- [ ] One turned back and another not, or a guest still loading: arming the seam, a press on a use seam, a swap dropped and offered again, and the end of the hold after a swap each activate nothing. With all turned back, each does. (P2)
- [ ] An open wait, then one player turns home, a guest starts to load, or a dead or downed one is in play again and has not turned back: one **cancelled**.
- [ ] All turned back on an early tick of a frame, and one heading home or out of the seam on its last: no swap and no wait. (P12)
- [ ] Nobody who has a say has turned back, a lone player who dies latched or a party all down: no activation. One who turned back and dies in the open wait crosses, as today. (P5)
- [ ] One player walks in from the home end: the party crosses as today. So it does where that player stands inside already when the seam is armed, when they press use, and when a dropped swap is offered again. (P13) In the next map nobody is swapped again without turning back.
- [ ] No new wire field, script name, map key or PRL section: the wire version, the FGD, the generated script types and the section ids are unchanged. (a grep gate)

### Manual

- [ ] Playtest turning back on the puzzle, horde, airlock and dock pairs, both directions. Watch for a swap nobody asked for, above all while fighting in the horde hallway, idling in the airlock and falling in the puzzle pit.
- [ ] Measure and report, on the Mac and the PC, for every dev pair: time from a swap until the map just left can be crossed to, and the longest frame around the swap, with the map kept and with it reloaded. Split the time into loading, lighting and the script VM. Hypothesis: kept, it is ready within half a second of the swap's last frame on every pair, where the oversized pair takes about five seconds today, nearly all of it lighting, and no frame grows.
- [ ] On the doorless pairs, for turns made at several distances past the swap: whether the player sees the dead end. Hypothesis: never past the set distance.
- [ ] Two-machine co-op playtest with injected latency, early in the build: walk opposite ways after a crossing, turn back together, and turn back while the guest is still loading.
- [ ] `docs/level-seams.md` and the dev pairs' READMEs describe the new behaviour, and a reader can follow them.

## Path

- Two strides. Turning back first, over today's reload; it cures the defect whenever the map is ready. Then keeping the map.
- Touch activation, latches and the per-tick capsule test live in `SeamStage::run_tick`; the wait table in `door_outcome`; who is inside in `viewers_inside`. A wait that leads to no crossing ends today when nobody is inside or the seam is disarmed.
- `SeamStage::clear_left_latches` is the only stage work done while the level is held after a swap. Heading has to be tracked there too.
- Distance to an end: `HubGraph::meters_from` already runs over each seam at load. `research.md` §Distance to an end says why centroid distances alone would read a straight walk as a turn, and gives a measure that does not.
- An end crosses as a place in the landmark's frame, beside `SeamCrossing`'s arrivals, and the next map takes the opening nearest it. `arrive` and `SeamCrossing::empty` show crossings with nobody in the seam; those hand on nothing.
- `DivergenceReason` tells a guest still loading from one held out by different content.
- `Renderer::publish_level_set` already takes `PreviousLevelSet::KeepResident`, which only tests use. Production unloads the old set before it publishes, so that order changes.
- What a running level has used up must be made again or put by: `research.md` §What a swap uses up. `SessionStreaming::promote` has no way back, and `check_level_bundle` would open second sessions on a set that has some.
- Riskiest: the light. What play left composed is mostly what the record will restore, so keep it: putting lights back to authored first would stale those rows and compose them twice. What differs is a light in the seam, which starts over on a swap, and one a reset matched. `ShResidencyState::hold_compose` already speaks of a set that "left play".
- The way back also waits for the level script's VM. Build the next one before the swap, while the map still runs: at the capped share of each frame it is the longest wait left.
- `commit_queued_swap` treats any refusal as a failed load, and that bars the seam until the next level change. A swap back asked for too early must not end there.
- Strongest rival: load the map again and accept the wait (`research.md` §Rivals).
- First slice of each stride: the bent-hallway fixture with one player, heading read from its own geometry; then the horde and oversized pairs, one light changed by a script, there and back with the file moved away.
- `a_seam_pair_walk_that_falls_turns_back_and_dies_goes_on` walks today's behaviour and changes with it.

## Open questions

- In co-op, should one player who turns back be able to take the party with them? Drafted as no: everyone turns back, or nobody goes. — owner: Dan — **blocks build**
- In a hallway with no door, may a player who turns round almost at once still meet the dead end? Drafted as yes, and measured. The alternative swaps only once the player is the set distance past the bend, so an early turn still counts; every first crossing then comes later, and a short blind stretch needs an exception. — owner: Dan — **blocks build**
- Review found cases these Decisions get wrong or leave open. Each has a proposed answer in `research.md` §Proposed answers. — owner: Dan — **blocks build**
- The set distance, and how it shrinks: above combat footwork, and no more than a third of the way through the seam. 1.5 m is the starting value. — **delegated**
- Which used-up parts of a kept map are put by and which are made again. — **delegated**
