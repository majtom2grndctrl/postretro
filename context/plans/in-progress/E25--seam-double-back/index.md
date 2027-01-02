# E25--seam-double-back

Brief · resumable · Epic 25 · reads: `context/lib/entity_model.md` §7e · `context/lib/boot_sequence.md` §3, §4 · `context/lib/rendering_pipeline.md` §4 (Seam windows) · `context/lib/networking.md` §Slot lifecycle, §Session-state ledger · `docs/level-seams.md` · builds on `done/E25--seamless-seam`, `done/coop--character-and-run-saves` · hub: `drafts/E25--map-transitions` (its D-numbers, and units U3 to U5) · read at 8a229970c · evidence: `research.md`

## Problem

Raised by the owner, on the seamless seams U3 shipped. A player who crosses a seamless seam and turns round before leaving it walks into the new map's dead end: the small closed room behind the end they came in by. The cause is the arrival latch (hub D11). It ignores the player until their capsule leaves the seam, so nothing asks for the map behind them. Reproduced on the bent-hallway fixture: with that map ready throughout, the player walks out into the dead end; with the latch cleared, the same walk takes them home. When this is done, a player who turns round inside the seam walks back into the map they came from, with no loading screen once that map has loaded, and no bouncing between maps.

Terms: each end of a seam belongs to one of its two maps. In the running map, the **home end** is its own, and the **far end** is the other map's. A far end often opens on a closed room, the **dead end**. A mapper may wall it off instead. A seam's **window** is its prefetch region and the rooms that open onto it. A latched player has **turned back** once they have walked a set distance back towards the far end from the nearest they have been to home. They **head home** again by the same distance the other way.

## Decisions

Marked (owner): decided by the owner in session, 2026-12-31 to 2027-01-02.

**Going back**
- **Going back is a crossing like any other.** It saves, sends `arrive`, and takes a co-op guest behind a loading screen until U4.
- **After a swap the map behind loads first** (owner), ahead of any other seam's in range. It starts once a player's eye is in the region of the seam they arrived by, and keeps its turn while one is. A wait open in another seam still goes ahead of it. Today the first seam in map order wins, so the way back could start loading only at the turn.
- **It finds the map fresh, as every return does today** (owner). Enemies stand again and `levelLoad` runs again. `ready/E25--map-state-and-resets` changes that for every way back at once.

**Turning back**
- **Turning back clears the latch** (owner). In a seamless seam a latch clears when the capsule leaves, or when its player turns back. A touch seam then activates, and a use seam takes the next press. This amends hub D11 and `entity_model.md` §7e (Latch).
- **Heading home again sets it again.** Every arrival starts latched, and a swap turns home round, so each swap costs a fresh, deliberate reversal. That stops a bounce; no timer does.
- **Stepping back towards the home end latches nobody who came in by it,** on any visit, until they cross. They may pace about in an airlock. A script that then arms the seam, or a press, works as today.
- **Only the player's own movement counts as walking,** in the air too, so a jump or a dash back is a turn. Height gained in the air counts only once they have landed, so a jump on the spot never does. Being carried by a mover counts too, until U5. A drop below where they left the ground, a knockback, a push, a respawn or a teleport is no step either way, so being thrown about inside the seam cannot swap maps.
- **Any way in from outside but a spawn or a teleport is a walk in,** a fall or a knockback included. From the home end it activates the seam, as today.
- **The set distance is the engine's, and shrinks in a short seam,** so turning back works in one of any length. Hub D9 pairs a default with an author's override. This ships none: no map needs one yet, and a key added later breaks nothing.
- **Coming in by the far end latches, as an arrival does.** Such a player is walking to the running map's own rooms. Today they are carried to the other map's dead end.
- **A seam entered by a drop is the mapper's to make safe.** A player who walks back in from below can stand in the first map with home overhead, and only its closed room to walk to. The engine cannot cheaply tell that home is out of reach. The docs say to give that map a way up, or keep the seam disarmed in the second.
- **The seam learns whose end is whose from play; authors set nothing.** The first player to walk in from outside marks their end as the running map's, and every other end as the other map's. A player who began inside the seam, or teleported in, marks nothing until they have been outside its window: they may have come from the dead end. A crossing hands on what the seam knows. Walking on after it then leads home, even in maps whose rooms loop round or that are reached only by teleporter.
- **An end that reaches no `player_spawn` is never taken for home where another end reaches one** (owner). Reaching means along open space, doors counted open, without going through the seam. A player who walks in by such an end teaches nothing, and a seam that has learned nothing treats them as today. Otherwise a teleporter into the dead end could teach the seam backwards, and both maps would lead only to dead ends for the rest of the run.
- **Where no end reaches one, or several do, play alone teaches.** A teleporter into the dead end can then still teach it backwards. That breaks hub I7, and is accepted: nothing in the map tells that room from a real one, so the docs warn of it.
- **The run remembers whose end is whose, for every seam it has learned,** and saves it for the run, not for either map. It forgets them all on a new run, a start from the frontend, and booting straight into a level, as a mod with no `saves` block has one run that never ends. It forgets a seam when either of its maps has been rebuilt. No `restartLevel` forgets any, and no Continue forgets what its save held. Continue can start a player inside the seam, and one that forgot would leave them today's latch and the dead end.
- **The far end is a place the crossing hands on, with or without an opening there.** So turning back works where each map walls off the other's end. Where a seam's single way in is also its far end, as in a lift cabin, the way home is the way back, and today's latch stays.
- **A seam that does not know keeps today's latch,** as for a player who begins inside one nobody has learned. On a map that lies wholly inside the window, that player can never teach it, which is accepted.
- **A first crossing goes ahead though its player has turned round.** They arrive latched, and the next steps back turn them back. Holding the swap instead needs a rule for when walking home has stopped, and one that guesses wrong shuts a player in an airlock.
- **Turning back never activates a seam whose load has failed.** A short step back would raise a loading screen. Walking in from the home end still does, as today, and so does a press once turned back: both are deliberate.
- **A short stretch of dead end remains in a seam with no door.** A player meets it who turns round within the set distance of where the maps changed, since they see out before the turn counts.

**Co-op**
- **Turning back takes everyone or no one** (owner). It activates the seam only while every player with a say is inside it and has turned back. Players walking opposite ways therefore stay in the running map, and nobody in its rooms is pulled out.
- **Whoever may activate the seam has a say,** by their life state's `touch`, or `use` for a use seam. So a mod decides for its downed and its dead; both default to true. A player at zero health with no declared state has none.
- **A guest still loading has a say too,** so they keep their place. It lasts until they are in, or until ten seconds after they began to load this map, the limit a door wait has today. The host cannot tell a slow guest from one who will never load the map, and the second must not hold the party. A disconnected guest, and one held out by different content, has no say.
- **A wait ends with cancelled once nobody inside asks to cross.** A player whose way in may activate the seam asks for as long as they stay inside, armed yet or not, and pressed use or not. Players who turned back ask while the whole party agrees. Dying withdraws nothing. So nobody is carried off by a friend who stepped in and out again. This diverges from hub D5, which leaves waiting for the party to the mod: a mod cannot see which way a player walks.
- **Walking in from the home end still takes the party, as today.** It is a deliberate act, and the way back for a player whose friends have gone ahead.
- **Host-only simulation state, as latches are.** Only the run save gains a field. No wire field, script name, map key or PRL section is added.

**Non-goals**
- Classic seams keep the latch: a loading screen for a short step back is worse than the walk.
- Remembering the map left: `ready/E25--map-state-and-resets`, which also holds the rows where the two meet.
- Keeping the map left in memory, and players in different maps at once: `drafts/E25--players-apart`. Here everyone crosses together, and a player who outruns the load waits or meets the dead end (**Not ready**, below).
- Co-op clients crossing with no loading screen: U4.
- Whether being carried by a mover should go on counting: U5.

## Acceptance

### Automated

**Going back**
- [ ] On the bent-hallway fixture, a player crosses, walks on, turns round inside the seam once the first map is ready again, and walks back: they come out in that map's rooms, at the matching place, with no loading screen.
- [ ] The same walk with no turn never swaps again, at walking and at sprint-dash speed. Neither does standing, strafing, or stepping back by less than the set distance, any number of times.
- [ ] Turned back at exactly the set distance: the seam activates once. Going on does not activate it again. Backing off in steps, with shorter steps home between, counts once they are the set distance back from the nearest they had been to home. So does turning after a long walk home.
- [ ] Walking into a side room of the seam and out again is no turn, either way.
- [ ] Knocked back, pushed or dropped further than the set distance towards the far end: no activation. Walking the set distance from there activates. So does jumping, dashing or riding a mover that far. Jumping on the spot never does, any number of times, in a seam whose far end is overhead or below, an air jump higher than the set distance included. Landing on a ledge that much higher does.
- [ ] On the puzzle pair, a player who lands the first jump the set distance or more past where the maps changed, and jumps straight back once the other map is ready, crosses and never sees the dead end. One who lands nearer may see it, and is not stuck. (on demand: a baked pair and a GPU)
- [ ] During the frames that finish a swap a turn counts, a turn home counts, and coming in by the far end latches. A turn made then activates the seam once the swap is whole, and the load ahead is not given up. (P7)
- [ ] In a seam shorter than twice the set distance, straight and with a door at each end: turning back activates it, and walking on never does. With a single way in, at the same end in both maps: today's latch, and nobody is swapped by walking out. With one in each map at opposite ends: turning back activates it, and walking on never does.
- [ ] A use seam ignores a press while its player is latched, a repeated press right after a crossing included, and takes one once they have turned back.
- [ ] In a classic seam, turning back clears no latch and requests nothing. Leaving and coming back in does, as today.
- [ ] On the puzzle pair, a player who falls after the maps change, climbs out and goes on reaches the second map's rooms, with no loading screen and no dead end. The fall itself counts as no walk. (P8; on demand: a baked pair and a GPU)
- [ ] There and back ten times without leaving the seam: each time `levelLoad` and `arrive` fire once, and the save names the map entered.

**No bounce**
- [ ] Turned back with a wait open, then home by the set distance: one **cancelled**, no swap. Turning back again opens a new wait.
- [ ] Having gone back, a player who keeps walking comes out in the first map with no further swap.
- [ ] A player who comes in by the far end reaches the home rooms with no swap. If they turn back inside, the seam activates.
- [ ] Respawning in the seam latches. A teleport into it activates as today. Arming a seam activates it for a player who has turned back, and not for a latched one. A respawn or teleport is no walk, from one place in the seam to another included. (P6)
- [ ] First approach, seam disarmed: the player steps back further than the set distance, and the seam is then armed. It activates, as does a press on a use seam and a dropped swap offered again. The same for a player who arrived by this seam, left it by the home end, and walked in again.
- [ ] Falling or being knocked into the seam from outside, by the home end: it activates and learns its ends. By the far end: latched.
- [ ] A first crossing that swaps while its player walks home: they arrive latched, and the set distance further on the seam activates.

**Whose end**
- [ ] The ends are learned in a straight, a bent and a many-celled seam, for each of two seams in one map, for two seams of one name that join different pairs of maps, and through a door that starts shut. A crossing hands them on, by a swap and behind a loading screen, a swap that only a guest was inside for included, and where the two landmarks are turned against each other.
- [ ] A pair whose rooms join both ends, and a map reached only by teleporter: walking on after a crossing never swaps, and turning back does.
- [ ] A player who crosses, quits or crashes inside the seam before any other save, and continues, then turns back: the seam activates, and the other map loads ahead as on a first approach. (P9)
- [ ] After a new run, a start from the frontend, and booting straight into a level, a seam knows nothing, with no `saves` block too. After either map is rebuilt with its rooms at the other end, walking in teaches the seam afresh, and seams between other maps keep theirs. After a `restartLevel` it still knows, and after a Continue it knows what that save held, whichever checkpoint it names.
- [ ] A player spawned inside on a first visit, or teleported in: today's latch. They step out into the dead end, walk back in and cross: the seam has learned nothing and hands on nothing, and both maps' rooms can be reached. Once they have been outside the window, walking in from the rooms teaches it.
- [ ] A teleporter drops a player into the closed room behind the far end, outside the window, before anyone has walked in, and they walk in. With a `player_spawn` in the map's own rooms, past a shut door included: the seam activates as today, has learned nothing and hands on nothing, and the next walk in from the rooms teaches it right. With a start reached from both ends, or from neither: walking in teaches it. (P13)

**Not ready**
- [ ] Turned back before the other map is ready: one **waiting**, then a swap at the first blind evaluation after it is.
- [ ] The player reaches the dead end first and steps out of the seam: one **cancelled**, no swap, no loading screen.
- [ ] A reload fails during the wait, or stays unready for the timeout: the loading screen, one warning, and arrival in the other map.
- [ ] The load had failed before they turned back, or this map has no window for the seam: no wait and no loading screen. Walking in from the home end crosses behind one, and so does a press on a use seam once turned back.
- [ ] In a map with two seams in range, whichever comes first in map order: after a swap the map behind the seam they arrived by loads first. Once no eye is in that seam's region, or while a wait is open in the other, the other's loads. So it does on a first approach to the other. The same after a swap that only a guest was inside for, from when the guest is in.
- [ ] They turn at once where the maps changed: nobody is stuck and no loading screen. In again, and turning back at least the set distance past that place, they cross at once.

**Co-op, on the host**
- [ ] Two players inside: both turned back swaps. One turned back and one heading home does not, whichever turns first, and on one tick.
- [ ] One turned back, one in the home rooms, or one guest still loading: no swap, and nobody is moved.
- [ ] The last player who disagreed turns back, dies with no declared states, disconnects, or enters a life state that may not touch the seam: the seam activates though the other stands still. A declared dead state that leaves `touch` unsaid has a say. A downed player crosses with the party, and one whose state may touch the seam has a say. At a use seam the state's `use` decides in place of its `touch`, where the two differ either way. A guest held out by different content stops nobody, nor does one who began to load this map more than ten seconds ago. One who joins long after the swap, or loads after a Continue or a loading screen, has those ten seconds too.
- [ ] One turned back and another not, or a guest still loading: arming the seam, a press on a use seam, a swap dropped and offered again, and the end of the hold after a swap each activate nothing. With all turned back, each does. (P2)
- [ ] A wait that only turning back asked for, then one player turns home, a guest starts to load, or a dead or downed one is in play again and has not turned back: one **cancelled**.
- [ ] One player heads home inside the seam, latched. Another steps in over the home end and out again while the wait is open: one **cancelled**, nobody is moved. The same at a use seam, where they pressed use before stepping out. If the one who stepped in dies inside instead, the wait goes on. (P12)
- [ ] At a use seam two players walk in from the home end, and one presses use and steps out while the wait is open: the wait goes on, and the party crosses. So too at a touch seam armed while both stood inside.
- [ ] All turned back on an early tick of a frame, and one heading home or out of the seam on its last: no swap and no wait. (P10)
- [ ] Nobody who has a say has turned back, a lone player who dies latched or a party who may none of them touch the seam: no activation. One who turned back and dies in the open wait crosses, as today. (P5)
- [ ] One player walks in from the home end: the party crosses as today. So it does where that player stands inside already when the seam is armed, when they press use, and when a dropped swap is offered again. (P11) In the next map nobody is swapped again without turning back.
- [ ] No new wire field, script name, map key or PRL section: the wire version, the FGD, the generated script types and the section ids are unchanged. (a grep gate)

### Manual

- [ ] Playtest turning back on the puzzle, horde, airlock and dock pairs, both directions. Watch for a swap nobody asked for, above all while fighting in the horde hallway, idling in the airlock and falling in the puzzle pit.
- [ ] Measure and report, on the Mac and the PC, for every dev pair: time from a swap until the map just left can be crossed to, split into loading, lighting and the script VM. Hypothesis: under 1.5 s on the airlock, puzzle, dock and horde pairs, 2 to 3 s on the stress pair, over 5 s on the oversized one, and none near the ten seconds at which a door wait falls back.
- [ ] On the doorless pairs, for turns made at several distances past the swap: whether the player sees the dead end. Hypothesis: with the map behind ready, never past the set distance.
- [ ] Two-machine co-op playtest with injected latency, early in the build: walk opposite ways after a crossing, turn back together, and turn back while the guest is still loading.
- [ ] `docs/level-seams.md` and the dev pairs' READMEs describe the new behaviour, and a reader can follow them. The first says what to do about a seam entered by a drop, a teleporter into a far end's closed room where the map's own rooms hold no start, a declared dead state, and a first map that starts with its airlock shut and its seam disarmed. Going back finds both as they started, so its `on_arrive` must open the way out. It also says that what `levelLoad` or a kill pays into a saved slot is paid again at each return.

## Path

- Touch activation, latches and the per-tick capsule test live in `SeamStage::run_tick`; the wait table in `door_outcome`; who is inside in `viewers_inside`. A wait that leads to no crossing ends today when nobody is inside or the seam is disarmed.
- `SeamStage::clear_left_latches` is the only stage work done while the level is held after a swap. Heading has to be tracked there too.
- Heading: `HubGraph::meters_from` already runs over each seam at load. `research.md` §Distance to an end says why centroid distances alone would read a straight walk as a turn, and gives a measure that does not. `PlayerMovementComponent` keeps knockback and push velocity apart from the player's own, but for a vertical push out of water, which joins it. A shove by another body is in neither, and is known only inside the movement tick. An airborne flag cannot tell a jump from a drop.
- An end crosses as a place in the landmark's frame, beside `SeamCrossing`'s arrivals. The next map takes the opening there, or measures to the place itself where it has none. `arrive` and `SeamCrossing::empty` show crossings with nobody in the seam; those hand on nothing.
- `DivergenceReason` tells a guest still loading from one held out by different content, and not from one that cannot load the map. What the run knows of its seams can be a named section of its ledger document, and the level content digest that co-op compares can tell a rebuilt map.
- Which ends reach a start: `arrival_cells.rs` already builds the portal graph at load, and portals ignore doors. The reachability walk is new and unproven, so try it on every dev seam map first.
- The load order is `pick_target`, which a swap starts afresh, with no seam current.
- `commit_queued_swap` treats any refusal as a failed load, and that bars the seam until the next level change. A swap back asked for too early must not end there.
- Strongest rival: work out the home end from the map, as the end whose rooms reach a `player_spawn` (`research.md` §Rivals). It fails where both ends or neither do, so here it only refuses a wrong end.
- First slice: the bent-hallway fixture with one player, heading read from its own geometry.
- `a_seam_pair_walk_that_falls_turns_back_and_dies_goes_on` walks today's behaviour and changes with it.

## Open questions

- The set distance, and how it shrinks: above combat footwork, and no more than a third of the way through the seam. 1.5 m is the starting value. — **delegated**
