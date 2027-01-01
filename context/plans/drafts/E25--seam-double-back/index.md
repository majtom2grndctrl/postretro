# E25--seam-double-back

Brief · resumable · Epic 25 · reads: `context/lib/entity_model.md` §7e, §7f · `context/lib/boot_sequence.md` §3, §4 · `context/lib/rendering_pipeline.md` §4 (Seam windows, Streaming frame bounds) · `context/lib/networking.md` §Slot lifecycle · `context/lib/testing_guide.md` §Resource bounds · `docs/level-seams.md` · builds on `ready/E25--map-state-and-resets`, `done/E25--seamless-seam` · hub: `drafts/E25--map-transitions` (its D-numbers, and units U3 to U5) · read at 8a229970c · evidence: `research.md`

## Problem

Raised by the owner, on the seamless seams U3 shipped. A player who crosses a seamless seam and turns round before leaving it walks into the new map's dead end: the small closed room behind the end they came in by. The cause is the arrival latch (hub D11). It ignores the player until their capsule leaves the seam, so nothing asks for the map behind them. Reproduced on the bent-hallway fixture: with that map ready throughout, the player walks out into the dead end; with the latch cleared, the same walk takes them home. That map is also thrown away at the swap, then loaded and lit again, so a quick turn can find it not ready. That takes up to half a second on the playable dev pairs, and five on the largest. When this is done, both maps stay in memory until every player has been away from the seam for five seconds. A player who turns round inside the seam walks back into the map they came from, as they left it, with no loading screen and no bouncing between maps.

Terms: each end of a seam belongs to one of its two maps. In the running map, the **home end** is its own, and the **far end** is the other map's. A far end often opens on a closed room, the **dead end**. A mapper may wall it off instead. A latched player has **turned back** once they have walked a set distance back towards the far end from the nearest they have been to home. They **head home** again by the same distance the other way.

## Decisions

Marked (owner): decided by the owner in session, 2026-12-31 and 2027-01-01.

**Both maps stay**
- **At a seamless swap the map left stays in memory, ready to go back to** (owner). It becomes the level loaded ahead for the seam the players arrived through. Nothing it still holds is read from disk or lit again. Going back keeps the other map the same way.
- **It goes once every player has been outside the seam's window for five seconds** (owner). The window is the prefetch region and the rooms that open onto it, and anyone coming back in starts the count again. Stepping out for a moment then costs no load. The count decides when a whole map is let go, and nothing else. No size asked for follows it, as the IP constraints ask (`rendering_pipeline.md` §4, Seam windows).
- **In all else it is a level loaded ahead like any other.** Whatever ends such a load ends this one at once, a growth the running map needs included. If players still want it, it loads again from disk, as today. A level loaded ahead that nobody has crossed from still goes with the last eye.
- **The running map's pools grow back while a kept map waits beside it,** where both fit. Today they wait for the map left to go, which a guest who lingers would now put off for good. Their size still follows the local eye's cell and a compiled bound.
- **Keeping a map saves time and never changes what players find.** Its entities, doors and triggers come back from its record through an ordinary commit, as they would after a load from disk (`entity_model.md` §7f). What waits is loaded data, lit as players would find it, and never its entities.
- **Every part of a running level says what becomes of it when that level goes back to waiting:** kept, put back, or made again. One that does not say fails a check. The unload table (`boot_sequence.md` §4) is the nearest thing, but an item missing from it passes. A part nobody thought of would show one visit's state in the next.
- **Going back is a crossing like any other.** It saves, sends `arrive`, runs `onResume` or `onStart` as the map state rules choose, and takes a co-op guest behind a loading screen until U4.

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
- **The run remembers whose end is whose, for every seam it has learned,** and saves it apart from any map's record. It forgets them all on a new run, a start from the frontend, and booting straight into a level, as a mod with no `saves` block has one run that never ends. It forgets a seam when either of its maps has been rebuilt. No reset and no `restartLevel` forgets any. A Continue that forgot could put a player in the dead end, and their next walk in would teach the seam backwards.
- **The far end is a place the crossing hands on, with or without an opening there.** So turning back works where each map walls off the other's end. Where a seam's single way in is also its far end, as in a lift cabin, the way home is the way back, and today's latch stays.
- **A seam that does not know keeps today's latch,** as for a player who begins inside one nobody has learned. On a map that lies wholly inside the window, that player can never teach it, which is accepted.
- **A first crossing goes ahead though its player has turned round.** They arrive latched, and the next steps back turn them back. Holding the swap instead needs a rule for when walking home has stopped, and one that guesses wrong shuts a player in an airlock.
- **Turning back never activates a seam whose load has failed.** A short step back would raise a loading screen. Walking in from the home end still does, as today, and so does a press once turned back: both are deliberate.
- **A short stretch of dead end remains in a seam with no door.** A player meets it who turns round within the set distance of where the maps changed, since they see out before the turn counts.

**Co-op**
- **Turning back takes everyone or no one** (owner). It activates the seam only while every player with a say is inside it and has turned back. Players walking opposite ways therefore stay in the running map, and nobody in its rooms is pulled out.
- **Whoever may activate the seam has a say,** by their life state's `touch`, or `use` for a use seam. So a mod decides for its downed and its dead; both default to true. A player at zero health with no declared state has none.
- **A guest still loading has a say too, and one due to arrive in the seam counts as inside its window.** They keep their place and the way back. Both last until they are in, or until ten seconds after they began to load this map, the limit a door wait has today. The host cannot tell a slow guest from one who will never load the map, and the second must not hold the party. A disconnected guest, and one held out by different content, has no say.
- **A wait ends with cancelled once nobody inside asks to cross.** A player whose way in may activate the seam asks for as long as they stay inside, armed yet or not, and pressed use or not. Players who turned back ask while the whole party agrees. Dying withdraws nothing. So nobody is carried off by a friend who stepped in and out again. This diverges from hub D5, which leaves waiting for the party to the mod: a mod cannot see which way a player walks.
- **Walking in from the home end still takes the party, as today.** It is a deliberate act, and the way back for a player whose friends have gone ahead.
- **Host-only simulation state, as latches are.** Only the run save gains a field. No wire field, script name, map key or PRL section is added.

**Non-goals**
- Classic seams keep the latch: a loading screen for a short step back is worse than the walk.
- Two maps drawn or simulated at once (`boot_sequence.md` §8). No time passes in the kept map.
- Players in different maps at once: a later brief (roadmap, *Players apart*). Here everyone crosses together.
- Co-op clients crossing with no loading screen: U4.
- Whether being carried by a mover should go on counting: U5.

## Acceptance

### Automated

**Going back**
- [ ] On the bent-hallway fixture, a player crosses, walks on, turns round inside the seam and walks back: they come out in the first map's rooms, at the matching place, with no loading screen and no level file read.
- [ ] The same walk with no turn never swaps again, at walking and at sprint-dash speed. Neither does standing, strafing, or stepping back by less than the set distance, any number of times.
- [ ] Turned back at exactly the set distance: the seam activates once. Going on does not activate it again. Backing off in steps, with shorter steps home between, counts once they are the set distance back from the nearest they had been to home. So does turning after a long walk home.
- [ ] Walking into a side room of the seam and out again is no turn, either way.
- [ ] Knocked back, pushed or dropped further than the set distance towards the far end: no activation. Walking the set distance from there activates. So does jumping, dashing or riding a mover that far. Jumping on the spot never does, any number of times, in a seam whose far end is overhead or below, an air jump higher than the set distance included. Landing on a ledge that much higher does.
- [ ] On the puzzle pair, a player who lands the first jump the set distance or more past where the maps changed, and jumps straight back once the other map is ready, crosses and never sees the dead end. One who lands nearer may see it, and is not stuck. (on demand: a baked pair and a GPU)
- [ ] During the frames that finish a swap a turn counts, a turn home counts, and coming in by the far end latches. (P7)
- [ ] In a seam shorter than twice the set distance, straight and with a door at each end: turning back activates it, and walking on never does. With a single way in, at the same end in both maps: today's latch, and nobody is swapped by walking out. With one in each map at opposite ends: turning back activates it, and walking on never does.
- [ ] A use seam ignores a press while its player is latched, a repeated press right after a crossing included, and takes one once they have turned back.
- [ ] In a classic seam, turning back clears no latch and requests nothing. Leaving and coming back in does, as today.
- [ ] On the puzzle pair, a player who falls after the maps change, climbs out and goes on reaches the second map's rooms, with no loading screen and no dead end. The fall itself counts as no walk. (P8; on demand: a baked pair and a GPU)
- [ ] There and back ten times without leaving the seam: each time the map entered is as it was left, `onResume` and `arrive` fire once, and the save names the map entered.

**No bounce**
- [ ] Turned back with a wait open, then home by the set distance: one **cancelled**, no swap. Turning back again opens a new wait.
- [ ] Having gone back, a player who keeps walking comes out in the first map with no further swap.
- [ ] A player who comes in by the far end reaches the home rooms with no swap. If they turn back inside, the seam activates.
- [ ] Respawning in the seam latches. A teleport into it activates as today. Arming a seam activates it for a player who has turned back, and not for a latched one. A respawn or teleport is no walk, from one place in the seam to another included. (P6) A whole reset of the running map in place leaves each player in the seam latched or not, as they were. (P14)
- [ ] First approach, seam disarmed: the player steps back further than the set distance, and the seam is then armed. It activates, as does a press on a use seam and a dropped swap offered again. The same for a player who arrived by this seam, left it by the home end, and walked in again.
- [ ] Falling or being knocked into the seam from outside, by the home end: it activates and learns its ends. By the far end: latched.
- [ ] A first crossing that swaps while its player walks home: they arrive latched, and the set distance further on the seam activates.

**Whose end**
- [ ] The ends are learned in a straight, a bent and a many-celled seam, for each of two seams in one map, for two seams of one name that join different pairs of maps, and through a door that starts shut. A crossing hands them on, by a swap and behind a loading screen, a swap that only a guest was inside for included, and where the two landmarks are turned against each other.
- [ ] A pair whose rooms join both ends, and a map reached only by teleporter: walking on after a crossing never swaps, and turning back does.
- [ ] A player who crosses, quits inside the seam and continues, then turns back: the seam activates, and the other map loads ahead as on a first approach. The same from the save the crossing itself made, after a crash or a quit that reverts, into a map never visited: it starts, and turning back activates the seam. (P11) With `remember: false`, and after a whole reset of the map from `onResume`, the same. The same resumed in place, where a later checkpoint has taken the place of the seam's.
- [ ] On a first approach a player walks in, outruns the load, quits in the seam or in the dead end, and the mod resumes them in place. The seam still knows its ends: walking in from the dead end latches, and after a later crossing walking on reaches the other map's rooms. (P15)
- [ ] After a new run, a start from the frontend, and booting straight into a level, a seam knows nothing, with no `saves` block too. After either map is rebuilt with its rooms at the other end, walking in teaches the seam afresh, and seams between other maps keep theirs. After a `restartLevel` and after a Continue that resets every map, it still knows.
- [ ] A player spawned inside on a first visit, or teleported in: today's latch. They step out into the dead end, walk back in and cross: the seam has learned nothing and hands on nothing, and both maps' rooms can be reached. Once they have been outside the window, walking in teaches it.

**The kept map**
- [ ] Right after a swap the map left is the level loaded ahead, its file is not opened again, and no light is composed again but for what a turn of the view or a changed light asks. It goes five seconds after the last eye leaves the window, a guest's and a dead player's included. Back in just before that, it stays, and the count starts over. An open wait or a queued swap keeps it. A level loaded ahead on a first approach goes at once, as today.
- [ ] A guest sets off the swap alone, the host far away: the kept map waits for the guest to arrive. If they disconnect, or are not in ten seconds after they began to load, the five seconds begin. Time with the host's window hidden hardly counts towards the ten, as for a door wait.
- [ ] Every part of a level's renderer set, streaming sessions and load products says what becomes of it. Adding one that does not say fails the build or a test naming it.
- [ ] Each thing that ends a level loaded ahead ends a kept one: a level request, a second seam's turn, a new shadow tier, suspend, and a growth the running map needs. While a player's eye is still in the region, the seam loads the map again and the crossing works. A `loadLevel` or suspend while the swap is part-way leaves neither map behind. (P9)
- [ ] The same walk back, once with the map kept and once with it loaded from disk: the same entities, doors, lights, sounds and navigation, and the same first picture. A light that a script recoloured and one caught mid-fade are as the record says on the first frame drawn. (P10)
- [ ] A whole reset of the kept map, and `resetEntities` on it, fired from the running map: players go back to it reset.
- [ ] Video memory and system memory: after the swap no more than before it, apart from what the running map spawned. After ten round trips, the same as after one. Once it goes, the same as if the map had never been kept. A swap a guest set off while the host stood far away is included.
- [ ] With a guest lingering in the window and the host outside it, the running map's pools reach whole-map size where both fit. Where they do not, the kept map goes as soon as the running map needs the room. The size asked for changes only with the local eye's cell, with a map coming to wait or going, and with a growth the running map needs: never with what the kept map holds or asks for. When the five seconds run out and the kept map goes, the size asked for is the one the local eye's cell already gave.
- [ ] A texture, reflection or window-size setting changed while a map is kept: it comes back at the new setting.

**Not ready**
- [ ] Turned back before the other map is ready: one **waiting**, then a swap at the first blind evaluation after it is.
- [ ] The player reaches the dead end first and steps out of the seam: one **cancelled**, no swap, no loading screen.
- [ ] A reload fails during the wait, or stays unready for the timeout: the loading screen, one warning, and arrival in the other map.
- [ ] The load had failed before they turned back, or this map has no window for the seam: no wait and no loading screen. Walking in from the home end crosses behind one, and so does a press on a use seam once turned back.
- [ ] They turn at once where the maps changed: nobody is stuck and no loading screen. In again, and turning back at least the set distance past that place, they cross at once.

**Co-op, on the host**
- [ ] Two players inside: both turned back swaps. One turned back and one heading home does not, whichever turns first, and on one tick.
- [ ] One turned back, one in the home rooms, or one guest still loading: no swap, and nobody is moved.
- [ ] The last player who disagreed turns back, dies with no declared states, disconnects, or enters a life state that may not touch the seam: the seam activates though the other stands still. A declared dead state that leaves `touch` unsaid has a say. A downed player crosses with the party, and one whose state may touch the seam has a say. At a use seam the state's `use` decides in place of its `touch`, where the two differ either way. A guest held out by different content stops nobody, nor does one who began to load this map more than ten seconds ago. One who joins long after the swap, or loads after a Continue or a loading screen, has those ten seconds too.
- [ ] One turned back and another not, or a guest still loading: arming the seam, a press on a use seam, a swap dropped and offered again, and the end of the hold after a swap each activate nothing. With all turned back, each does. (P2)
- [ ] A wait that only turning back asked for, then one player turns home, a guest starts to load, or a dead or downed one is in play again and has not turned back: one **cancelled**.
- [ ] One player heads home inside the seam, latched. Another steps in over the home end and out again while the wait is open: one **cancelled**, nobody is moved. The same at a use seam, where they pressed use before stepping out. If the one who stepped in dies inside instead, the wait goes on. (P16)
- [ ] At a use seam two players walk in from the home end, and one presses use and steps out while the wait is open: the wait goes on, and the party crosses. So too at a touch seam armed while both stood inside.
- [ ] All turned back on an early tick of a frame, and one heading home or out of the seam on its last: no swap and no wait. (P12)
- [ ] Nobody who has a say has turned back, a lone player who dies latched or a party who may none of them touch the seam: no activation. One who turned back and dies in the open wait crosses, as today. (P5)
- [ ] One player walks in from the home end: the party crosses as today. So it does where that player stands inside already when the seam is armed, when they press use, and when a dropped swap is offered again. (P13) In the next map nobody is swapped again without turning back.
- [ ] No new wire field, script name, map key or PRL section: the wire version, the FGD, the generated script types and the section ids are unchanged. (a grep gate)

### Manual

- [ ] Playtest turning back on the puzzle, horde, airlock and dock pairs, both directions. Watch for a swap nobody asked for, above all while fighting in the horde hallway, idling in the airlock and falling in the puzzle pit.
- [ ] Measure and report, on the Mac and the PC, for every dev pair: time from a swap until the map just left can be crossed to, and the longest frame around the swap, with the map kept and with it reloaded. Split the time into loading, lighting and the script VM. Hypothesis: kept, it is ready within half a second of the swap's last frame on every pair, where the oversized pair takes about five seconds today, nearly all of it lighting, and no frame grows.
- [ ] On the doorless pairs, for turns made at several distances past the swap: whether the player sees the dead end. Hypothesis: never past the set distance.
- [ ] Two-machine co-op playtest with injected latency, early in the build: walk opposite ways after a crossing, turn back together, and turn back while the guest is still loading.
- [ ] `docs/level-seams.md` and the dev pairs' READMEs describe the new behaviour, and a reader can follow them. The first says what to do about a seam entered by a drop, a teleporter into a far end's closed room, and a declared dead state.

## Path

- Two strides. Turning back first, over today's reload; it cures the defect whenever the map is ready. Then keeping the map.
- Touch activation, latches and the per-tick capsule test live in `SeamStage::run_tick`; the wait table in `door_outcome`; who is inside in `viewers_inside`. A wait that leads to no crossing ends today when nobody is inside or the seam is disarmed.
- `SeamStage::clear_left_latches` is the only stage work done while the level is held after a swap. Heading has to be tracked there too.
- Heading: `HubGraph::meters_from` already runs over each seam at load. `research.md` §Distance to an end says why centroid distances alone would read a straight walk as a turn, and gives a measure that does not. `PlayerMovementComponent` keeps knockback and push velocity apart from the player's own, but for a vertical push out of water, which joins it. A shove by another body is in neither, and is known only inside the movement tick. An airborne flag cannot tell a jump from a drop.
- An end crosses as a place in the landmark's frame, beside `SeamCrossing`'s arrivals. The next map takes the opening there, or measures to the place itself where it has none. `arrive` and `SeamCrossing::empty` show crossings with nobody in the seam; those hand on nothing.
- `DivergenceReason` tells a guest still loading from one held out by different content, and not from one that cannot load the map. What the run knows of its seams can sit in the ledger document beside what mod-level listeners saw, and the level content digest that co-op compares can tell a rebuilt map. `seam_pools::policy`'s `releases` decides from eye cells alone today.
- `Renderer::publish_level_set` already takes `PreviousLevelSet::KeepResident`, which only tests use. Production unloads the old set before it publishes, so that order changes.
- What a running level has used up must be made again or put by: `research.md` §What a swap uses up. `SessionStreaming::promote` has no way back, and `check_level_bundle` would open second sessions on a set that has some.
- Riskiest: the light. What play left composed is mostly what the record will restore, so keep it: putting lights back to authored first would stale those rows and compose them twice. What differs is a light in the seam, which starts over on a swap, and one a reset matched. `ShResidencyState::hold_compose` already speaks of a set that "left play".
- The way back also waits for the level script's VM. Build the next one before the swap, while the map still runs: at the capped share of each frame it is the longest wait left.
- `commit_queued_swap` treats any refusal as a failed load, and that bars the seam until the next level change. A swap back asked for too early must not end there.
- Strongest rival: load the map again and accept the wait (`research.md` §Rivals).
- First slice of each stride: the bent-hallway fixture with one player, heading read from its own geometry; then the horde and oversized pairs, one light changed by a script, there and back with the file moved away.
- `a_seam_pair_walk_that_falls_turns_back_and_dies_goes_on` walks today's behaviour and changes with it.

## Open questions

- The set distance, and how it shrinks: above combat footwork, and no more than a third of the way through the seam. 1.5 m is the starting value. — **delegated**
- Which used-up parts of a kept map are put by and which are made again. — **delegated**
