# E25--map-state-and-resets

Brief · resumable · Epic 25 · reads: `context/lib/scripting.md` §1, §2, §5, §10.4, §12 · `context/lib/boot_sequence.md` §3, §4 · `context/lib/entity_model.md` §3, §5, §7b, §7e, §7f · `context/lib/networking.md` §Session-state ledger, §Presentation state · `context/lib/items.md` §3, §6 · `context/lib/build_pipeline.md` §Source-format neutrality · builds on `in-progress/E16--item-pickups`, `done/coop--character-and-run-saves`, `done/E25--seamless-seam`, `ready/E25--seam-double-back` · read at 3c738255e · evidence: `research.md`

## Problem

Requested capability (owner): players who return to a map find it as they left it, and the author decides what resets and when. Today every load is fresh. Dead enemies stand again, opened doors are shut, and only seats, gear and mod slots cross a level change. Nothing but reloading the level puts it back to its start, so a mod cannot rest at a campfire and bring back its enemies. Continue always loads fresh at a checkpoint, so a mod cannot choose between save scumming and a resurrection station. `levelLoad` runs on every load and cannot tell why, so a map that remembered would restart its waves and relight its lamps. When done, a map resumes as it was left, a script resets what its author names, each mod chooses what Continue does, and starting a level is a different event from resuming one.

The scenario to get right (owner): a room arms one of three monster closets at random. Players trip it, kill what comes out, cross a seam and come back later. The opened closet is still open, its monsters are still dead, and the other two never opened. In another room they rest at an altar. Resting always restores their health and resets the world, and they may also spend a skill point on a stat. The closets shut, and when players next return, the room has rolled again. Another game may want those monsters back on every return, so the author chooses.

Terms: a map's **record** is what the engine remembers of it. A map **starts** when it loads for the first time in a run or after its record was forgotten, and when a whole reset takes its record away. Any other load **resumes** it. What outlasts a reset or a forgotten record (§Resets, §Item pickups) does not turn a start into a resume. A **reset** throws away the part of the record that it names, or in a **whole reset** all of it, so the map goes back to how its author built it. It never goes back to an earlier save. A **kill count** is a `progress` reaction.

## Decisions

Marked (owner): decided or accepted by the owner in session, 2026-12-31 and 2027-01-01. The owner approved the scripting surface below on 2027-01-01.

**Remembering**
- **The engine remembers every map by default, for the run** (owner). Leaving by a seam or `loadLevel` writes the record, as every run save does. Every route back reads it, Continue included.
- **`restartLevel` forgets its map's record.** A new run, `loadLevel` from the frontend (owner) and booting straight into a level forget every map's, since a mod with no `saves` block has one run that never ends.
- **A frontend backdrop has no record.** A map started by its file path is the catalog's map when the catalog lists that file, and otherwise has no record.
- **A map may opt out with `remember: false` in the catalog** (owner). It then starts at every load, for an arena. Item pickups' own rules still hold there.
- **What only its own map needs stays in the map; what anything else needs is a slot** (owner). A script reads no other map's things. Puzzle progress, such as valves turned, is a slot, since a puzzle can change another map (owner).
- **A record holds end states, and motion the map itself had under way:** enemies, bodies, doors, triggers, lights, kill counts, pending waits (`research.md` §What a record holds). It holds nothing that belongs to a moment: shots in flight, sounds, particles, attack turns, who an enemy was chasing.
- **No time passes in a map nobody is in** (owner). Waits, rearms, statuses and fades go on with the time they had left. A script that wants time to pass does it from a slot in `onResume`.
- **Living enemies keep their place, health, layers, statuses and numbers, and forget their targets** (owner). Enemies a spawner made are remembered too.
- **Restoring is not an event.** No reward, sound, entry event or kill count repeats for what a record puts back.
- **Every kind of component and every level-scoped store says whether the record keeps it,** and one that does not say never ships: whoever adds it later would not know to ask.
- **Placed things are matched by kind, name and authored position,** as item pickups matches its points (`research.md` §Identity). A placed thing with no match starts fresh, an entry whose placement is gone is dropped, and neither is an error.
- **The record is the per-map section of the run's ledger document** that item pickups begins (`networking.md` §Session-state ledger). A host-migration handoff carries it, once one is built.
- **A run that keeps its maps keeps every mod slot too** (owner), or the door that a key's slot opens would stay shut after Continue. `persist: false`, written out, opts a slot out; leaving `persist` off no longer does. A slot with no `persist` is saved under its authored name. Saving it needs no minted identity, so a rename loses the value.
- **A per-player slot with no `persist` saves in the run under the player's character, a guest's too** (owner). A player with no character has theirs only while their seat is held, as item pickups decides. A per-player slot may now say `persist: "run"`, and saves the same way. For these slots only, this reverses the rule that a host never saves a guest's state (`done/coop--character-and-run-saves`).
- **Whatever forgets every map also returns slots with no `persist` to default,** a Continue that resets everything included. Otherwise a fresh map meets a slot that says its key is taken.
- **A seam's doors stand at their start for a seamless swap, then move to where they were left** (owner). That covers the doors that seal it and any inside; one left half-way or moving travels to the stop it was heading for. Otherwise a door left open holds the swap for good (`research.md` §A seam arrived through).
- **Triggers inside a seam start over for whoever arrives in it,** by a swap, a loading screen or Continue, since a used-up one can shut players in. Lights inside start over for a swap only, since both maps must light the seam alike. Enemies, bodies and items inside stay as remembered.

**Starting and resuming**
- **`onStart` and `onResume` replace `levelLoad`** (owner). Each is a list of reactions returned by `setupLevel` or given to `defineMod`, where a reaction's own `levels` still scopes it. Exactly one runs at each load, once the map is whole, where `levelLoad` runs today. A step that belongs to both, such as ambient sound, goes in both lists. The reserved name retires (`scripting.md` §1, Handles over strings).
- **`setupLevel` still runs at every load and only describes the level,** so no script re-arms its listeners. The compiler runs it too, with no live level, so it cannot take over `onStart`'s work.
- **A listener remembers what it last saw.** What came true while players were away fires once after `onResume`; what had already fired does not. A condition is the same one if a hot reload would match it, and otherwise starts as new.
- **What a mod-level listener saw belongs to the run** (owner). It is saved once, and no map's record or reset touches it, so it fires once for the game and not once in each map.
- **`whenTrue(condition, [reactions])` runs reactions when a fact becomes true, or is true already when first seen** (owner). It fires once for the game, on the host, where entry events fire. It fires again only after the condition has been false, or, for a level script's listener, when the map starts over. It reads global slots; a condition over a player's own slots stays with `players().on(becomes(…))`. It goes in `crossings`. A door can then follow a slot without naming players, which `onStateCrossing` cannot do: it never fires on what is already true.
- **A pending `wait` is remembered with its time left, by the map it was running in,** a mod reaction's too. One whose reaction was edited since is dropped with a warning. This reverses the rule that unload drops every wait (`entity_model.md` §7e, What a swap keeps).

**Resets**
- **An event says when, a query says which entities, and `resetEntities` puts them back** (owner). No enemy or door carries a flag about resets. A return (`onResume`), a rest, a story beat and Continue all take the same query.
- **`match` lists queries, each a `kind`, a `tag` or both** (owner). An entity comes back when any of them matches it. Kinds are the ones scripts already use: `"npc"`, and those `getMapEntities` takes. Map-editor names such as classnames stay out of the scripting API, since another map format may have none (owner; `build_pipeline.md` §Source-format neutrality). Queries select and never exclude, so an entity whose tag was forgotten stays as players left it.
- **An entity type may declare `tags`** (owner). Everything of that type carries them beside its own, wherever it was placed or spawned, and every tag query sees them, `npcs({ tag })` included. One tag can then cover several enemy types, and no mapper tags each enemy by hand.
- **`resetMaps` is a whole reset.** The map starts over entirely, with its listeners, its waits and `onStart`. Of the map's own listeners, only one that fired the reset keeps what it saw, or a fact that stays true would reset the map for ever (owner). It is a verb of its own because it resets more than entities.
- **Both reset the running map in place, with no loading screen** (owner). The reaction that fires it runs to its end (owner), so the author can cover it with a fade. So does every other run of that reaction already under way, or a second player's cover would stay up (owner).
- **One tag brings back a whole set piece** (owner): its door, trigger, spawner and lights. Resetting a spawner takes away what it made. Resetting any trigger of a trigger pool resets the whole pool, which rolls again (owner): at once in the running map, and otherwise when the map next loads.
- **A reset enemy is back at its post, and one a spawner made is gone, body included.** A kill count forgets the enemies that are back, and fires again once it is met again. A reset never fires a count, and a count it leaves met stays fired, so no kill pays twice (owner).
- **A reset drops the waits that what it resets had started** (owner). That covers every event of that thing, such as a trigger's `enter`, a door's opening or an enemy's death, and a kill count that a reset enemy was in. Of these, only the reaction that fired the reset goes on. Otherwise a closet left half-way through its delay would open by itself later, and help would come for a guard who is back at its post.
- **A delay that must outlast what set it off goes through a slot** (owner). The event writes the slot, and a `whenTrue` on it starts the wait. That wait belongs to the listener, so `resetEntities` on the thing leaves it running. A long countdown is a slot that counts itself down with `accumulate`, since a `wait` stops when players leave its map.
- **A reset in play touches no slot, player or gear** (owner), but to free a player from a mover that came back onto them. The same reaction may write slots. After a whole reset, a door that follows a slot through `whenTrue` opens again. After `resetEntities` it stays shut, since its listener has already fired (`research.md` §Traps the docs name).
- **A reset fired from `onStart` or `onResume` is done before the first tick and the first frame drawn,** so nobody sees enemies appear. A seamless swap draws frames before that, so there it is done before any door of the seam moves, and only what lies inside the seam can change in view (owner). A whole reset of its own map from `onStart` does nothing and warns once, since the map has just started.
- **Both are host-only, as `restartLevel` is** (`scripting.md` §10.4): mechanism in the engine, policy in the reaction. A guest's own `onStart` and `onResume` pass over them without a warning.
- **Both come from `postretro`, not `postretro/ui`** (owner): they change the world, not a screen. `loadLevel`, `restartLevel` and the other level, session and save verbs stay in `postretro/ui` here. Moving those breaks scripts that exist, and is a change of its own.

**Continue**
- **`saves.onContinue` declares what Continue does, as data and conditions over global slots** (owner). No script is alive at Continue, so a function cannot run there. Conditions are read once, after the saved slots are back and before the level loads.
- **`resetMaps` and `resetEntities` act on every map of the run first** (owner). The first is a boolean or a condition. The second is `{ match, when? }`, where `match` reads as it does on the verb. When both apply, the maps are reset whole.
- **`resumeInPlace`, a boolean or a condition, puts the host where they stood when the run was saved,** at rest and facing the same way (owner).
- **With none of these set,** maps are as they were and the host is at the last checkpoint, so quitting is no free reset (owner). This replaces `items.md` §6, *Continue loads the level fresh*.
- **Resuming in place falls back to the checkpoint** where the spot is blocked, nothing is underfoot, or the run was saved while the host was dead or down (owner). Guests arrive as joiners do.

**Item pickups**
- **Where the two briefs differ, this one wins** (owner). Taken items and dropped weapons are as they were on return and after Continue, unless the weapon says `keep: "never"`. `research.md` §Item pickups' rules lists each.
- **What the run itself holds outlasts everything but a new run:** a `persist: "run"` slot, a weapon with `keep: "run"` (owner), a take with `keep_taken`, what a mod-level listener saw, and whose end of a seam is whose, which `ready/E25--seam-double-back` also forgets when a map is rebuilt.

**Co-op**
- **The host's record is the map's state for everyone.** A guest entering a resumed map runs `onResume`, never `onStart`, and sees the map as the host does.

**Non-goals**
- Loading a save during play, and resuming a fight exactly: roadmap *Live-state saves*.
- Keeping both maps of a seam in memory: `drafts/E25--players-apart`, which would read this record.
- Slots that only one map can read (owner). `onStart` puts a map's own slots back when it starts over.
- Merging `triggerEvents`, `npcEvents`, `crossings` and their siblings into one list, and shortening how each is written: a brief of its own.
- Enemies that follow players between maps: only players cross a seam (`entity_model.md` §7e, Not supported).

### Scripting surface

```ts
// stores.ts: facts any map can read. Saved and shared slots need `postretro mint-identity`.
import { defineStore } from "postretro";
export const story = defineStore("story", {
  wardenDead: { type: "boolean", default: false, network: "shared", persist: "run" },
});
export const docks = defineStore("docks", {
  valves: { type: "number", default: 0, range: [0, 3], network: "shared" },
});
export const skills = defineStore("skills", {
  points: { type: "number", default: 0, range: [0, 99], perOwner: true, network: "ownerPrivate", persist: true },
  vigor: { type: "number", default: 0, range: [0, 10], perOwner: true, network: "ownerPrivate", persist: true },
  attack: { type: "number", default: 0, range: [0, 10], perOwner: true, network: "ownerPrivate", persist: true },
});
export const options = defineStore("options", {
  ironman: { type: "boolean", default: false, persist: true },
});

// resets.ts
import { defineReaction, resetEntities, resetMaps, updateState } from "postretro";
import type { EntityQuery, TriggerEventParams } from "postretro";
import { openMenu } from "postretro/ui";
import { docks, story } from "./stores";
// What a rest brings back: regular enemies, and whatever the mapper tagged "world". All else stays as it was left.
export const restored: EntityQuery[] = [{ kind: "npc", tag: "regular" }, { tag: "world" }];
// A rest heals whoever rests, resets those entities in every map of the run, and offers to level up.
export const rest = defineReaction((on: TriggerEventParams) => [
  on.activators.grantHealth(9999), // stops at full
  resetEntities({ maps: "all", match: restored }),
  openMenu("altar", { audience: on.activators }),
]);
// For a game whose regular enemies return at every visit: defineMod({ onResume: [regularsReturn] }).
export const regularsReturn = defineReaction(
  resetEntities({ maps: "current", match: [{ kind: "npc", tag: "regular" }] }),
);
// A story beat: one map starts over. Its slot goes back now, for maps that read it before players return.
export const flood = defineReaction([resetMaps({ maps: ["docks"] }), updateState(docks.valves, 0)]);
// Every map starts over, bosses too.
export const newGamePlus = defineReaction([
  resetMaps({ maps: "all" }), updateState(docks.valves, 0), updateState(story.wardenDead, false),
]);

// altar.ts: the level-up menu. Each stat costs one skill point, and buying one resets nothing.
import { defineTransaction } from "postretro";
import { Button, CLOSE_DIALOG_ACTION, Text, Tree, VStack, defineUiTree } from "postretro/ui";
import { skills } from "./stores";
export const raiseVigor = defineTransaction({ cost: [skills.points.amount(1)], gives: [skills.vigor.amount(1)] });
export const raiseAttack = defineTransaction({ cost: [skills.points.amount(1)], gives: [skills.attack.amount(1)] });
export const altarMenu = defineUiTree({
  name: "altar",
  tree: Tree({ anchor: "center", offset: [0, 0], captureMode: "capture", initialFocus: "vigor" }, VStack({ gap: 8 }, [
    Text({ content: "", bind: skills.points }),
    Button({ id: "vigor", label: "Vigor", onPress: raiseVigor }),
    Button({ id: "attack", label: "Attack", onPress: raiseAttack }),
    Button({ id: "leave", label: "Leave", onPress: CLOSE_DIALOG_ACTION }),
  ])),
});

// start-script.ts
import { defineEntity, defineMapCatalog, defineMod, defineTriggerEvent, read } from "postretro";
import { altarMenu, raiseAttack, raiseVigor } from "./altar";
import { flood, newGamePlus, regularsReturn, rest, restored } from "./resets";
import { docks, options, skills, story } from "./stores";
// Every grunt carries "regular", placed or spawned. So can any other enemy type.
const grunt = defineEntity({ canonicalName: "grunt", tags: ["regular"], components: { /* … */ } });
export default defineMod({
  name: "Example", id: "example", version: "1.0.0",
  stores: [story, docks, skills, options],
  entities: [grunt],
  transactions: [raiseVigor, raiseAttack],
  uiTrees: [altarMenu],
  reactions: [rest, regularsReturn, flood, newGamePlus],
  // Every altar in every map: a trigger that players use, tagged "altar".
  triggerEvents: [defineTriggerEvent({ tag: "altar", event: "enter", fire: [rest] })],
  maps: defineMapCatalog([
    { id: "crypt", path: "maps/crypt.prl", name: "Crypt" },
    { id: "docks", path: "maps/docks.prl", name: "Docks" },
    { id: "tunnels", path: "maps/tunnels.prl", name: "Tunnels" },
    { id: "pit", path: "maps/pit.prl", name: "The Pit", remember: false }, // starts over at every load
  ]),
  saves: {
    characterSlots: 4, runSlots: 4, onQuit: "keep",
    // In ironman, quitting brings back what a rest does.
    onContinue: { resetEntities: { when: read(options.ironman), match: restored }, resumeInPlace: false },
  },
});

// crypt.ts, a level script: the closets and a boss.
import {
  defineReaction, defineTriggerPool, entersLifeState, getMapEntities, getMapGroups, npcs, players, read, updateState,
  whenTrue,
} from "postretro";
import { playSound } from "postretro/ui";
import { posed } from "./statuses";
import { story } from "./stores";
// Three copies of one map group. Each copy holds a door, a spawner, and a trigger that covers the room,
// fires once and is tagged "closet_trap". Door, spawner and trigger are each tagged "world" as well.
const closets = getMapGroups("closet").map((closet) => ({
  triggers: closet.getMapEntities("trigger"),
  open: defineReaction([
    closet.getMapEntities("mover").map((door) => door.start()),
    closet.getMapEntities("spawner").map((spawner) => spawner.fire()),
  ]),
}));
const poseStatues = defineReaction(npcs({ tag: "statue" }).applyStatus(posed));
const welcomeBack = defineReaction(playSound("ambience/distant_bell"));
// The kill happens once. It pays, and passes on the fact that the warden is dead.
const wardenFell = defineReaction([players().grantHealth(50), updateState(story.wardenDead, true)]);
const openExit = defineReaction(getMapEntities("mover", { tag: "exit" }).map((m) => m.start()));
export function setupLevel() {
  return {
    reactions: [...closets.map((c) => c.open), poseStatues, welcomeBack, wardenFell, openExit],
    onStart: [poseStatues],  // a first visit, `restartLevel`, or `resetMaps`
    onResume: [welcomeBack], // every return
    triggerPools: [defineTriggerPool({ tag: "closet_trap", arm: 1 })],
    triggerEvents: closets.flatMap((c) => c.triggers.map((t) => t.on("enter", [c.open]))),
    // The warden is tagged neither "regular" nor "world", so a rest leaves it dead. An impact policy sets "dead".
    npcEvents: [npcs({ tag: "warden" }).on(entersLifeState("dead"), [wardenFell])],
    crossings: [whenTrue(read(story.wardenDead), [openExit])],
  };
}

// docks.ts, a level script
import { defineReaction, getMapEntities, read, updateState } from "postretro";
import { docks } from "./stores";
const closeValves = defineReaction(updateState(docks.valves, 0));
const turnValve = defineReaction(updateState(docks.valves, read(docks.valves).plus(1)));
export function setupLevel() {
  return {
    reactions: [closeValves, turnValve],
    onStart: [closeValves], // the docks started over, so their slot does too
    triggerEvents: getMapEntities("trigger", { tag: "valve" }).map((t) => t.on("enter", [turnValve])),
  };
}

// tunnels.ts, a level script in another map. It drains on arrival if the valves were turned before.
import { defineReaction, getMapEntities, read, whenTrue } from "postretro";
import { docks } from "./stores";
const drain = defineReaction(getMapEntities("mover", { tag: "sluice" }).map((m) => m.start()));
export function setupLevel() {
  return { reactions: [drain], crossings: [whenTrue(read(docks.valves).ge(3), [drain])] };
}
```

A query's `kind` is `"npc"` or a kind `getMapEntities` takes. Luau spells every name the same (§Boundary inventory).

## Acceptance

### Automated

**The scenario, end to end**
- [ ] The example's crypt: one closet of three is armed. Trip it, kill what comes out, cross a seam, return. That closet is open and its monsters are dead where they fell. The other two are shut with nothing spawned inside, and walking the room opens neither. Rest at an altar in another map and return, then rest at one here: each time whoever rested has full health, every closet is shut, nothing that came out of them is left, alive or dead, and the pool has rolled once more. Any of the three may be the armed one, and it works. The warden stays dead and the exit stays open.
- [ ] Resting opens the altar's menu for whoever rested. Each stat bought costs one point and raises that stat by one. With no points it is refused and changes nothing. Buying resets nothing. Leaving without buying is still a rest. All of it holds when a guest rests.
- [ ] The same crypt with `onResume: [regularsReturn]` and no altar: placed grunts stand at their posts before anyone can see them after every return, what the closet let out is gone, and the closets are as they were left. With `onResume` resetting `restored` instead, every return finds all three closets shut and nothing left of what came out. The pool has rolled once more, and the closet it armed springs again.

**A map resumes as it was left**
- [ ] Leave by a seam, a seamless swap and `loadLevel`, stay away ten minutes, and return by each. A dead enemy is dead where it lay, a removed one is gone, and a spawner's enemies are there once. A living one stands where it stood, hunting nobody, with its health, layers and numbers, and its statuses with the time they had left.
- [ ] A door left open, half-way, and waiting to close itself: open, goes on from there, closes after the time it had left. What a player walks into, sees past and is lit by agrees on the first drawn frame.
- [ ] A disarmed, a used-up and a rearming trigger; a stopped trap and attack pool; a disarmed seam, teleporter and ghost link; a light, fog, emissive and emitter a reaction changed: each as left, the rearm with the time it had left. A light left half-way through a fade finishes it. A trigger pool does not roll again.
- [ ] Nobody gets a reward, and no death sound, entry event or finished `progress` repeats. Two of three kills, leave, return, one more: it fires once. The same when what it fires has no name and starts a door or a spawner. The last of three killed on the frame players leave, by a swap and by `loadLevel`: its `progress` and its entry event each fire once, before they leave or on return. (P10)
- [ ] Every component kind and level-scoped store is classified: adding one without a rule fails the build or a test naming it. (P1)
- [ ] These start the map: `restartLevel`, a new run, booting straight into a level, and `loadLevel` from the frontend, which does so with no `saves` block and after an engine restart too. `loadLevel` of the running map resumes it. A backdrop level leaves no record.
- [ ] A checkpoint, a quit and a second level change, each while a swap is part-way: the map being entered keeps the record it had. Nothing that had not spawned yet is remembered as gone. A first visit cut short starts at the next load. (P8)
- [ ] A map in the catalog, booted by its file path, left by a seam and returned to by one: it resumes. One the catalog does not list starts.
- [ ] A key raises a slot with no `persist`. Quit, relaunch, and start the level from the frontend: the key is there, the slot is at its default, and the door works. Booting straight into a level does the same, and its neighbours start too. In a mod with no `saves` block, a `persist: "run"` slot is kept. In a mod with one, the saved run's file is byte-identical.
- [ ] A map with `remember: false` starts on return and after Continue, and its neighbours resume. A weapon dropped there with `keep: "run"` is still found.
- [ ] B's door of a seam is open when players leave B by another exit. Back through that seam, the swap happens as at a first visit, with the door shut. Then it opens by itself, though its slot has not changed, and a used-up trigger inside works again. It fires no `open_event` and no reward, and one that was waiting to close does so after the time it had left. A door left shut stays shut. By a loading screen or another seam, the door is open at once. One left half-way goes on to the stop it was heading for. A body or an enemy in its doorway traps nobody. A player who arrives inside that seam by a loading screen or Continue, its door shut and its trigger used up, can walk out.

**Turning back in a seam** (`ready/E25--seam-double-back`)
- [ ] There and back ten times without leaving the seam: each time the map entered is as it was left, `onResume` and `arrive` fire once, and the save names the map entered.
- [ ] A whole reset of the running map in place leaves each player in a seam latched or not, as they were. (P12)
- [ ] A player who continues inside the seam and turns back still activates it: in a map with `remember: false`, after a Continue that resets every map, after a whole reset from `onResume`, and resumed in place where a later checkpoint has taken the place of the seam's.
- [ ] On a first approach a player walks in, outruns the load, quits in the seam or in the closed room behind its far end, and the mod resumes them in place. The seam still knows its ends: walking in from that room latches, and after a later crossing walking on reaches the other map's rooms. (P13)

**Starting and resuming**
- [ ] `onStart` runs once at a first visit, `restartLevel` and after a whole reset, and never when a map resumes. `onResume` is the reverse. Both find the map whole, and its first tick comes after them. Lists from `defineMod` and `setupLevel` both run, and a mod's reaction with `levels` runs only in those. (P2)
- [ ] A slot changed in another map fires its listener once on return. A door it had opened before does not open again. A listener whose condition the script changed, past what a hot reload would match, starts as new. All of this holds for slot crossings, `whenTrue` and player events. (P3)
- [ ] `whenTrue` over a fact that is true at the first load fires once, with one player and with two. It fires again only after the fact has been false, and after a whole reset. Two valves turned before entering the tunnels and the third after: the sluice opens then. All three before: it opens on arrival, and not again at the next return. A condition that reads a player's own slot fails load, pointing to `players().on(becomes(…))`.
- [ ] A mod-level `whenTrue` that fired in one map does not fire again on entering another, on returning, after a whole reset of a map, or after Continue with maps kept or reset. A new run starts it afresh.
- [ ] A `persist: "run"` slot that counts down with `accumulate`, started in one map: a level change by a seam, a seamless swap and `loadLevel`, a rest, a whole reset and a Continue each leave it going on from the value it had. A mod-level `whenTrue` at zero then fires once, in whichever map players are in. (Ticking, stopping at zero and obeying another slot have tests: `research.md` §A countdown that outlasts its map.)
- [ ] A `wait` with five seconds left fires five seconds after the return, once. The same for a reaction with no name whose next step starts a door. One whose reaction was edited drops with one warning. One that leaving its trigger cancels is cancelled by leaving the map. Two players' waits from one trigger both come back. (P4)
- [ ] A reaction named `levelLoad` fails load, naming both lists. A light that `onStart` pulses or switches off bakes as it does from `levelLoad` today. (P7)

**Resets**
- [ ] `resetEntities` with `match: [{ kind: "npc" }]` on the running map, in a fight: every enemy is at its post with full health, no body or spawned enemy is left, kill counts start over, and doors, items and lights do not change. No loading screen, no reward. A wait that the old count or an enemy's own entry event started never fires, for an enemy a spawner made too, unless it is the rest of the reaction that fired the reset. Any other goes on, and so does one that a `whenTrue` started over a slot which a dead guard had raised. The same when the wait was left in a map and the reset was fired elsewhere.
- [ ] Queries by kind, by tag, by both, and two at once: what matches comes back and nothing else does, but for a matched spawner's enemies and a matched trigger's pool. So a living boss that no query matches keeps its wounds. A count over a tagged guard and an untagged boss, both dead, needs only the guard again. One over the boss alone does not fire again. A door that a slot opened, matched while the slot is still true, shuts and stays shut.
- [ ] A tag from the placement, one from `spawned_tags` and one from the entity type all match, here and in `npcs({ tag })`, for an enemy a spawner made too. A `progress` over the type's tag counts the placed ones. A player, and a weapon held or dropped, are left alone though their type has the tag.
- [ ] A gibbed enemy, a broken crate and a taken item that a query matches come back, though nothing was left of them, but for an item with `keep_taken`. An enemy a script had removed is counted again. An item's point is matched by `"itemSpawn"` or by its tag.
- [ ] A spawner reset by its own tag takes away what it made, dead or alive, whatever tags those carry. A closet left half-way through a `wait` before its door opens never opens by itself after the reset, and a wait that the door's `open_event` started never lands. A door on its way, one waiting to close itself, a rearming trigger and a light part-way through a fade, all reset by one tag: each is as built, and nothing of the old motion runs on.
- [ ] Reset one trigger of a pool: every trigger of that pool is as built, and then it rolls once. A map already left rolls at its next load, and only once, however many resets there were. With a pinned pool seed, the same run of rolls repeats, and a later roll can differ from the first. A trigger in two pools brings both back. (P5)
- [ ] The same enemies, doors and triggers in a map already left, found on return, and for one a seam has loaded ahead when the reset fires: players cross into it reset, and the seam judges its doors as reset. A map never visited is untouched.
- [ ] `resetMaps`: the running map starts over, listeners and waits included, with players, gear and slots as they were. The reaction that fired the reset runs to its end, and so does one that reached it through `fire`: one that raises a cover, waits, resets, waits, opens a door and drops the cover leaves none up, and the fresh map's door opens. Two players who set it off a moment apart are both left with no cover. An exit that follows a slot still true opens again, and nobody is paid. A `whenTrue` or a `becomes` that fires the reset over a fact that stays true does so once.
- [ ] Each verb on the running map from `onResume`: done before the first tick and the first frame drawn, by a seam and by a loading screen; by a seamless swap, before the map's first tick and before any door of that seam moves. The whole one then runs `onStart`. A whole reset of its own map in `onStart` does nothing, with one warning.
- [ ] With a guest present, a whole reset of the running map: both machines show the same fresh map, `onStart` runs once on each, its steps after a `wait` land at the same time on both, counted from the reset, nothing the old map had waiting lands on either, and neither player is moved, unless a mover came back onto them. A guest still loading the map enters the fresh one, and runs `onStart` once and never `onResume`.
- [ ] A touch trigger that resets its own map whole, and one that resets only itself by its tag, with the player still inside: one reset. It fires again only after they leave and come back. Continue with `resumeInPlace` inside a trigger fires no `enter` either. (P9)
- [ ] Two resets on one tick: each map gets everything either one's queries match, and starts over if either asked for that. A reset fired by the death of an enemy it brings back acts once, and so does one fired on the tick a seam swaps, on the map it named. One fired while a swap is part-way resets all of the map being entered, and a whole one runs `onStart` there, not `onResume`. A reaction that resets and saves, in either order: a crash right after it, then Continue, finds the maps reset. (P5)
- [ ] An enemy killed on the frame of a reset that matches it is back, and its death sets nothing off later. One that no query matches still pays and sets its slot. (P11)
- [ ] An enemy whose post a player stands on returns without trapping either. A player in an open doorway, and one under a raised lift, can walk away after a reset that puts the mover back. So can a guest.
- [ ] A map id the catalog lacks, an unknown kind, a query with neither kind nor tag, and an empty list fail load naming them. Fired on a guest's machine, each verb does nothing and warns once, but for a guest's own `onStart` and `onResume`, where it is silent.

**Continue**
- [ ] `resetMaps` absent, `false`, `true` and a condition over a slot that loads with the run: each gives its maps. So does `resetEntities` absent, without `when`, and with one true and false. With both in force, every map starts over. `resumeInPlace` likewise gives its place, and neither reset affects it.
- [ ] A key raises a slot with no `persist` and is taken; quit before its door, then Continue: the door opens. With `persist: false` the slot is at its default. After `resetMaps` it is at its default and the key is back. After `resetEntities` it is kept. A guest's own slot with no `persist`, and one with `"run"`, is there when they rejoin, in the same session after their seat was given up and in the continued run; one with `persist: false` is not. A guest with no character finds theirs only while their seat is held. After a Continue that resets everything, the one with no `persist` is at its default when they rejoin. Neither is in a character file: another host, or a new run, starts both at their defaults.
- [ ] Quit inside an arena whose door shut behind the player, its trigger used up: Continue at the checkpoint finds the door shut, and with `resumeInPlace` the player is inside.
- [ ] After `onQuit: "revert"`, and after a crash, map and place are those of the last save, and so are player and slots. When that save is the one a level change made, `resumeInPlace` puts the host where that level's start did, never at the spot they held in the map before.
- [ ] `resumeInPlace` at a spot now blocked, over a lift that has gone, and in a map rebuilt without that floor: the checkpoint, with one warning. So does a run saved while the host was dead or down, with no warning.
- [ ] The engine restarts between leaving and returning: same result as without. So it is with a reset in between, which still rolls the pool once.
- [ ] A map rebuilt with one enemy added first in the file: every other record still finds its own. A moved enemy starts fresh. A malformed entry is dropped, and the rest of the run loads.
- [ ] A taken item stays gone, and a dropped weapon stays where it lies, on return and after Continue. With `keep_taken` and `keep: "run"` they outlast `restartLevel` and a whole reset; without, neither does. A respawn timer goes on with the time it had left.

**Co-op and scale**
- [ ] A guest who crosses with the host, and one who joins later, see the resumed map: doors, bodies, lights and fog. Their `onResume` runs once and their `onStart` never. (P6)
- [ ] A remembered `wait` that plays a sound and opens a door does each once on every machine.
- [ ] The example above loads and runs, in both languages.
- [ ] No dev script, doc or type names `levelLoad`. (a grep gate)

### Manual

- [ ] Playtest the scenario on a dev pair: trip a closet, cross, return, rest at the altar, return. Watch for a door, body or light that differs from how it was left.
- [ ] Measure and report on the Mac and the PC, on the horde pair and the stress map: time to write a record on the swap frame, to restore one, to reset every enemy in place, and the run file's size after every dev map. Hypothesis: none adds a frame over 16.7 ms to a seamless swap, and the file stays under 1 MB.
- [ ] Two-machine co-op playtest with injected latency, early: cross, return, rest, a guest joining after each.
- [ ] `docs/` explains what a map remembers, which state should be a slot, `setupLevel` beside `onStart` and `onResume`, both styles of Continue, and each trap in `research.md` §Traps the docs name, with its way out. It shows when a delay is a `wait` and when it goes through a slot, by a boss whose death starts a 20-minute bomb. A reader can follow it.

## Path

- Restoring fits no single stage of `COMMIT_STAGES`. Movers and placements read the record before they spawn; triggers after `trigger_pools`; `ProgressTracker` before `finish_capture`. Listener memory goes in before the first evaluation.
- A swap spreads those stages over frames and draws between them, so the share in the arrival cells must be restored on the swap frame.
- `SpawnStateMovers::of_level` gives the door poses that arrival fits, seam sight and the held view are judged by, all at their start. It must read the record instead. The exception is the seam being arrived through: the doors that seal it and any inside are read at their start, by `portals_held_shut` too. A bundle loaded ahead has read the record already, so a later reset must reach it.
- A kill's events wait in `pending_death_events` for the next frame's ticks, and an unload clears them, so a leave on that frame loses them today (P10).
- Nothing frees a player who starts a tick inside something solid (`movement.md`, Not covered), so a mover that a reset puts back needs its own answer.
- A reaction with no name is named by a hash of its body, and a door or spawner step holds an entity id. Both differ at every load, so a finished `progress`, a wait and the tail of a reset must be matched without them.
- `FireSubject` names a trigger, a teleporter and a seam, and no kill count, door or enemy. Those have to be added. `follow_up` drops the subject at a `fire`, so what started a wait must be carried past it, and kept with the wait.
- A query reaches maps that are not loaded, where no placement is at hand to read a tag from. Either the record keeps the query until the map loads, or it keeps each entry's tags. What a spawner made must remember its spawner; nothing found does for every such enemy.
- `install_trigger_pools` rolls every pool of a level, at install, from one seed. A reset needs one pool rolled on its own, and a pinned seed must move on between rolls or each would pick the same triggers.
- Crossings are watched on every machine, and `whenTrue` only on the host. The player-event evaluator already has its first-sight rule.
- A per-player slot with any `persist` counts as a character slot today, and rides the join seed.
- `light_membership.rs` in `script-compiler` finds a light's baked start state by the name `levelLoad`. It must read `onStart` instead.
- Placed things: `Placements::lay_out`. Doors: `set_mover_phase_at_path_fraction` is the only existing way to pose one. Enemies in place: `spawn_descriptor_instance`.
- Resetting the running map has two shapes: put its things back live, or edit the record and install the level again from memory in a swap's parts. The second shares one path with restoring, and would make a reset a resume from an edited record. Nobody has checked that it fits without a stall, so the second slice times it before either is chosen.
- Classification precedent: `SystemReactionKind::class`. The unload table (`UNLOAD`) is the list for stores outside the registry, and nothing checks it is complete.
- Lights, fog and emissive are read from their components: `presentation_overrides` holds only some writes.
- Shape chosen: one record of chosen facts per component. Strongest rival: set the whole level aside while both maps are resident; it does not survive leaving memory or a restart, so it would be a second mechanism.
- First slice: one door, one dead enemy and one `onStart` light across the horde pair and back. It proves the order of restoring against a swap's parts.
- Second slice, before any other work on resets: a rough whole reset that installs the running map again from memory, timed on the Mac and the PC. Use `horde-seam-b` for its crowd, and one map each of the stress and oversized pairs for their light, with a light in view that a script has changed. Hypothesis: it adds no frame over 16.7 ms. If that holds, build resets that way. If not, try putting things back live and time it the same way. If neither fits, ask the owner: a fade drawn over a reset must keep moving, so a stall shows even behind one. `plan.md` records the times and the choice.
- `content/dev` scripts that start from `levelLoad`: `research.md` §Dev scripts.

## Open questions

- How a guest receives a remembered wait's remaining steps. — **delegated**
- How a guest, in play or still loading, learns of a whole reset in place. `resumed` rides a level change, and nothing loads. — **delegated**: it follows from which of Path's shapes for resetting the running map is built.

## Boundary inventory

| Name | Rust | Wire | TS / Luau | FGD KVP |
|---|---|---|---|---|
| Map opt-out | field on the catalog entry, default true | n/a | `remember` | n/a |
| Start and resume lists | fields on the level and mod manifests | n/a | `onStart`, `onResume`: lists of reactions | n/a |
| Entity reset | host-only system reaction | n/a | `resetEntities({ maps, match })`, from `postretro`; `maps`: `"all"`, `"current"` or a list of catalog ids; `match`: a list of `EntityQuery`; neither list may be empty | n/a |
| Entity query | shared by the verb and Continue | n/a | type `EntityQuery`, from `postretro`: `{ kind?, tag? }`, with at least one; `kind`: `"npc"` or a `MapEntityKind` | the existing `_tags` and `spawned_tags` |
| Entity type tags | descriptor field, joined to the entity's own tags | n/a | `tags`: a list of strings on `defineEntity` | n/a |
| Whole reset | host-only system reaction | n/a | `resetMaps({ maps })`, from `postretro`; `maps` as above | n/a |
| Fact listener | host-only crossing form | n/a | `whenTrue(condition, reactions, { levels? })`, from `postretro`, in `crossings` | n/a |
| Run-scoped slot | the existing persist scope, now allowed per player | n/a | `persist: "run"` with `perOwner: true` | n/a |
| Continue | fields on the saves manifest | n/a | `saves.onContinue`: `resetMaps` and `resumeInPlace`, each a boolean or a condition; `resetEntities`, `{ match, when? }`, where `when` is one too | n/a |
| Start or resume, for a guest | bool on the level change | `resumed` | n/a | n/a |

## Wire format

- **Map record (save, not wire):** JSON, in the per-map section item pickups adds to the run's ledger document: a list of maps by catalog id. To its takes and drops, each map adds entries by kind, name and authored position, then the enemies that have no placement, then the stores. What mod-level listeners saw sits beside that list, once for the run. An absent field means as the map starts it. An unknown field or kind is kept and ignored. Field layout is the executor's, recorded in `plan.md`.
- **Level change:** `Relevel` gains `resumed: bool`, last, after item pickups' `through_seam`. `WIRE_VERSION` advances. Restored values reach a guest as they would had a reaction just set them.
