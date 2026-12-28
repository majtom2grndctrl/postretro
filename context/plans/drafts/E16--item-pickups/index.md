# E16--item-pickups

Brief · resumable · Epic 16 · reads: `context/lib/entity_model.md` §2, §4, §7 · `context/lib/scripting.md` §1, §2, §5, §10, §11, §12 · `context/lib/ui.md` §3, §4, §6 · `context/lib/networking.md` §Current contract, §What gates, and what replicates instead, §Session-state ledger, §Version gates · `context/lib/build_pipeline.md` §Custom FGD · `context/lib/input.md` §2 · design intent `context/research/weapon-model.md` §2, §7, `context/research/combat-events.md` §2 · builds on `done/E16--wieldable-pickup-drop`, `done/E16--resource-grant-chokepoint`, `done/E16--per-player-currency`, `done/heat-cell-resources-contract.md`, `done/coop--character-and-run-saves` · read at 5e85878f · evidence: `research.md`

## Problem
Requested capability (owner): mappers place items, or points where items appear, and players take them by walking over them or pressing `use`, as the item's author chooses. Only weapons work this way today. Health, ammo, armor, cash and keys need a trigger brush, no spawner creates an item, and a taken item never returns. The rules around a pickup are missing too: a grant cannot say it changed nothing, ammo has no limit, charge that refills is locked inside one gun, nothing can refuse a player who cannot pay, and no prompt reaches the screen. A shop menu cannot sell: a button press names no player, so on a host it reaches everyone and for a guest it does nothing. Quitting saves the character and not the run, so a take can be split from what it did. The key that takes a weapon also revives a teammate, but only after a hold, so the two cannot be told apart by what is in front of the player. A player carries ten weapons by a fixed constant, and each pickup resends every weapon's stats. When done, everything carried by count (ammo, charge, cash, scrap) is one kind of thing with a limit, an item is one descriptor, and a mapper places it with one stock entity and no FGD work. A button asks and the host decides. The author chooses whether and when an item comes back, what becomes of a dropped weapon, and what quitting keeps.

## Decisions
Marked (owner): decided by the owner in session, 2026-12-26 to 28, or a recommendation the owner accepted then. The rest are the drafter's, for the owner's sign-off.

**Scope**
- **Items, resources, transactions, asking from a menu, saving, the slot ceiling and tuning updates ship as one brief** (owner), items first. Items fill slots, move counts, cause resends and must survive a save, and a shop is the first thing a menu asks for, so each part ships with what proves it.

**What an item is**
- **Items extend `components.touchable`; there is no second pickup system.** `done/E16--wieldable-pickup-drop` split a touch into facts, policy and effects so that later effects join it. A weapon in the world still is a weapon instance.
- **`gives` is a closed list of engine grants:** health, a resource, a defense layer, a weapon, or a number slot. Closed, because the engine must know beforehand whether a give would change anything; anything else hangs off `pickedUp`. An entry is `shells.amount(8)`, a literal or a Number expression over the taker, and the list it stands in says whether it is given or paid.
- **An item that would change nothing stays.** When any give would change the taker, every give applies in list order, clamped, and the whole item is used up. A touchable with neither `gives` nor `weapon` is always taken. `takeWhen`, a Bool over the taker, replaces the rule; it cannot put a weapon into full slots, but may allow a second copy of an owned one when `ifOwned` is absent.
- **One function answers "would this change anything" and applies the change**, for grants from items, reactions and policies alike. Prompt, refusal and grant then cannot disagree.
- **A weapon the player already owns is left, unless `ifOwned` lists what it gives instead.** That list follows the rules for `gives`.
- **A weapon is listed by itself, as in a loadout: `gives: [shotgun]`** gives a fresh one into a free slot, or its `ifOwned` list to a player who has one. It never trades: with slots full it changes nothing. **A slot's amount raises it up to the top of its range**; a shared slot is raised once, whoever is credited, by the amount read for the player who took or paid (owner). `ifOwned` cannot list a weapon.
- **`inventory.slots` on the player descriptor is how many weapons a player carries, default 10** (owner). An author may set 1 to 64, as a number or an expression over the player (owner); 64 is the engine's fixed ceiling (`research.md` §Slot ceiling). A quick-melee weapon takes no slot and does not make its player an owner (owner). Fewer slots later drop nothing, nor does a save that holds more. Number keys reach the first ten, next/previous the rest.
- **`inventory.whenFull` is the author's rule for a `press` weapon when every slot is full:** `"leave"` (default), where `use` does not take it, or `"trade"`, where `use` trades it for the weapon in hand (owner). An `auto` weapon always stays. A held weapon the player could not drop is never traded.
- **`trade_wieldable` is a new input command, unbound by default, that trades on its own press under either rule.** With a free slot it takes the weapon without giving one up. It takes only weapons, `auto` ones included when slots are full (owner), and is relevant when any registered weapon has a `touchable`. Holding a key to trade is a binding, not engine behavior (owner).

**Resources**
- **A resource is a limited count that a player or an enemy carries** (owner), declared with `defineResource({ max, refill })` and registered in `defineMod({ resources })`. Ammo, charge, cash and scrap are all resources. Weapons, grants, items and the HUD take the handle, and bare ammo strings retire in the same change (`scripting.md` §1, Handles over strings).
- **Every resource has a limit: `max`, default 250** (owner), at most 16,777,216, the most an engine number counts exactly. There is no unlimited setting, which reverses the grant brief's "no cap". `max` and `refill`'s two values are literals or expressions, for each player apart, so upgrades move them during play (owner). A mod registers up to 256 resources (owner).
- **The engine owns every count, and only granting, taking, spending and refilling change it.** Reactions and policies get `grantResource` and `takeResource`; nothing sets a count outright.
- **Cash is a resource** (owner). This moves the line in `combat-events.md` §2 and both grant briefs, which kept currencies mod-owned: the engine now holds any count a player carries and spends, whatever a mod calls it. Progress such as XP, and facts about the world, stay in mod store slots, which can be given and spent too.
- **Nothing puts a count above its limit:** no item, reaction, impact grant, refill, starting loadout, restored save or joining player. The last three are lowered to it with a warning. When a `max` drops during play the player keeps the extra until a level next starts (owner), and nothing enters until the count is below it.
- **Maximum health may be an expression too** (owner), `health.max`, by the rules a layer's capacity follows, on players and enemies. A rise heals nobody. A drop lowers health to the new maximum, held at 1 or more; that is not damage and never kills.
- **`refill: { perSecond, delayMs }` makes a resource refill itself**, once `delayMs` has passed since its carrier last spent any. It refills whatever weapon is in hand, and a player who has never held a count of it starts full. Counts are whole.
- **A weapon's `resource` block becomes `ammo` or `heat`, at most one, and `cell` retires** (owner). `ammo` names a resource: with a `magazine` it reloads from the count, without one every shot spends the count directly. Heat stays in the weapon.
- **Charge is therefore the carrier's, not the gun's** (owner): two weapons on one resource drain one count, and a dropped weapon takes none with it. It saves and travels as ammo does, which diverges from the heat and cell contract.
- **An enemy carries its own count of each resource it spends without a magazine,** full at spawn, refilled by the same rule. A magazine is an enemy's whole supply, as today (owner). Where `max` or `refill` reads a per-player value, an enemy reads that slot's declared default.

**Transactions**
- **A transaction says what a player pays and what they get** (owner): `defineTransaction({ cost?, gives, when?, credits? })`, registered in `defineMod({ transactions })`, up to 256. It is data, so one definition serves a menu button, a vending machine and a paid door. It covers crafting, upgrades and selling ammo, and no `cost` means free (owner).
- **`cost` lists resources and number slots, in the same amounts.** A player who cannot pay all of it pays none (owner). A slot is never spent below the bottom of its range; a shared one is a team's pool or a limited stock. An amount may be an expression over the payer, and a fraction rounds up for a resource.
- **`gives` is the list items use, by the rule items use.** A sale that would change nothing is refused; one where any part would help goes through, and every part applies as far as it can (owner). A part helps when a credited player ends with more of it than before they paid, so paying 20 shells to get 8 is refused. `credits` works as on an item.
- **A slot in `cost` or `gives` must be a number the script may write, with a `range`, and either per-player or `network: "shared"`.** A global slot that is not shared is a separate copy on each machine, so a guest would see the wrong stock.
- **`when` is a Bool over the payer, read on the host with the cost.** A dead player, as Taking defines one, cannot buy either, so a menu left open sells them no health.
- **`transact(transaction)` on `on.activators` and `on.player` runs it**, for each player apart and at once, so the second player on a paid door's plate finds it sold. A button asks for one, below.
- **What follows a purchase hangs off `transacted(transaction?)`, a player event**, as `pickedUp` does for items. Buying a priced item fires both `pickedUp(item)` and `transacted()` (owner), so one line gives a whole game its sale sound. `gives` cannot be empty: an effect with nothing to hand over raises a slot, and that slot is how the engine knows it is sold. A running tally belongs in `transacted`; in `gives` it would always count as a change.
- **`refused(what?)` is the matching event**, for a transaction or a priced item that sold nothing. Both report on the tick of the attempt (owner). Only a purchase tried from a `transacted` or `refused` reaction reports in the next tick's pass, so a reaction that tries again cannot trap the tick.

**Taking**
- **An `auto` item is checked every tick of overlap, not once on entry**, which diverges from the earlier edge rule. That rule's guard stays: whoever overlaps a dropped item must leave before `auto` takes it.
- **A dead player takes nothing** (owner): one whose life state forbids `touch`, or at zero health in a mod without life states. The second diverges from `done/E16--wieldable-pickup-drop`, which let that corpse pick things up.
- **`press` picks one item: the one nearest the player's line of sight** among those in reach that the player would take. A free item they would not take neither prompts nor blocks another.
- **E is the action key: a press does one thing, the first of these that applies** (owner): revive a teammate; take, buy or trade for an item; work a use trigger or seam. Under `whenFull: "trade"`, a press that would only trade, priced or not, yields to a trigger or seam in reach. `trade_wieldable` never works triggers or seams.
- **Revive is chosen the moment the key goes down, not after a hold**, which replaces the revive brief's hold. `assist` and `use` both default to `press` on E and gamepad west. Where `assist` is a press that shares its key and a teammate is in reach to revive, the key revives until released and its other bindings stay quiet, a hold among them; otherwise they act as if `assist` were not there. The machine with the key decides.
- **`assist` stays its own command**, and may share a key with any command that can share one. On a key of its own it is a held level, as today. Bound as a `hold`, it keeps the shared-key rule (`input.md` §2).
- **Radius defaults to 1 metre.** The current default of 40 is wrong for a world measured in metres.

**Placing**
- **`item_spawn` is a stock point entity naming an item, and it owns how that place hands the item out** (owner): when it appears, whether it returns, and how many players may take it. It holds the item from level start, or waits empty for the `fire` command triggers already send. A fire while its item is there does nothing. `entity_spawner` stays for enemies.
- **Placing by classname still works, and behaves as an `item_spawn` that starts filled.** It reads the same keys, except on an enemy.
- **`per_player` on the point lets every player take the item once**; off by default, so the first to reach it takes it (owner). It disappears only for those who have. Each taker of a weapon gets a fresh instance; the earlier brief's one-player rule holds for every instance.
- **Who took an item, and who may see one, is recorded by taker, never by connection or screen** (owner, so that a co-op bot can be a taker later). Every taker today is a player, known by character, so rejoining does not earn a second item (owner); one with no character is remembered only while their seat is held. When a seat is released, a take whose item lists only per-player slots with no `persist` is forgotten with those slots (owner), unless `keep_taken`.
- **`price` and `price_resource` on the point sell the item by the transaction rule:** all or nothing, and never when it would change nothing. On a priced item `takeWhen` only narrows, as `when` does; an item with neither `gives` nor `weapon` always sells unless `takeWhen` says no. The price belongs to the place, so a bought gun that is dropped costs nothing to pick up. A priced item is always taken by a press, whatever its `mode`.
- **An item for sale prompts even when the player cannot have it, so the UI can show that** (owner). It counts only while its centre is within 20 degrees of the line of sight (owner, that it be near the centre of view), and is chosen by look alone: a player looking at a gun they cannot afford is never sold the medkit beside it. A press on it then sells nothing and works nothing behind it, unless it would only trade, which yields to a trigger or seam at any price (owner).
- **A dropped weapon, a traded one included, belongs to no point, and the author decides what becomes of it** (owner). `defineMod({ droppedWieldables })` sets the rule for the game, and `touchable.dropped` on a weapon overrides any key but `max`. It keeps its magazine and mode, and one taker has it.
- **`visibleTo` is `"everyone"` (default) or `"dropper"`.** Whoever cannot see it cannot take it and gets no prompt. A `"dropper"` weapon waits for its dropper's character to come back; a player with no character loses theirs when their seat is released.
- **`despawnMs` removes it that long after the drop;** `0` (default) never does. A wait starts over at a load.
- **`keep` says how long it is remembered:** `"level"` (default), so that Continue finds it where it lay; `"run"`, so that a return to the level and `restartLevel` find it too; or `"never"`, so that any load removes it.
- **A level holds at most 64 dropped weapons; one more removes the one dropped longest ago** (owner). `droppedWieldables.max` sets 1 to 1,024. Weapons still at their point do not count.
- **An enemy that a player can pick up is still an enemy, never an item** (owner). Dead or alive, at its place or put down, no key of a point, `itemSpawns` default or dropped-weapon rule reaches it: everyone sees it, one player has it, and a body goes only as other bodies do. An `item_spawn` that names one warns and stays empty; `entity_spawner` makes enemies.
- **A save records neither an enemy that was put down nor its emptied place,** so after Continue it is back where the map put it, and one carried in from another level is gone. One in hand at the save stays in hand, and its place stays empty.
- **A point reports a take:** `on_taken` names a reaction in the map, and `getMapEntities("itemSpawn")` members have `on("taken", …)` and `fire()`, as triggers and spawners do. The reaction sees the taker as `on.activators` and the point as `on.itemSpawn` (owner).
- **Maps say where and how often; descriptors say what** (`entity_model.md` §4). Amount, radius, mode and `takeWhen` are never map keys, so a large medkit is its own descriptor.
- **Nothing of a taken item stays in the world:** no mesh, light or particles. A dropped weapon gets them back.
- **Nothing is taken or sold in a level behind the frontend menu** (owner). Its pawn carries the real character, whose slots would save and whose gear would not.

**Coming back**
- **A taken item comes back when something fills its point again, and the author picks what** (owner). `fire` is the one primitive, callable from any reaction: it makes a fresh item, during a timer's wait too, and on a `per_player` point returns it to everyone who took it. Without a rule, a taken item stays gone until its level next loads, and past a Continue where the save remembers the take.
- **`respawn_ms` is the timer rule, built in because it is common:** the item returns that long after it is taken, per player on a `per_player` point. Blank takes the game's default and `0` means never (owner).
- **`shotFired(weapon?)` joins the player-event sources.** It fires on the host once per shot, however many pellets, and once per melee swing, hit or miss (owner).
- **`keep_taken` on the point makes a take outlast the level**, for the run, as a `persist: "run"` slot does. Off by default. A `respawn_ms` wait starts over at the load.
- **Every run save also remembers what was taken since the level began, where the item lists something a save holds or had a price** (owner, that quitting must not repeat a take): health, a layer, a resource, a weapon or a slot with `persist`, `keep_taken` or not. What it lists counts, not what the taker had room for. Continue leaves those points empty until a timer or a `fire` fills them, whether the save was a checkpoint, `saveRun()` or a quit. The level's next fresh start, `restartLevel` included, forgets them, and the point's own rule decides.
- **An item that lists nothing a save holds comes back with its level** (owner), unless `keep_taken` says otherwise. So after Continue a key is back, whether it opened its door by a reaction or raised a slot with no `persist`, and the door is shut or the slot at its default. A reward only a reaction gives can be repeated by quitting; one in `gives` cannot.
- **A trigger is fresh after Continue, so a point it fires fills again** (owner), as its enemies return.
- **A take or a sale is saved or lost together with every step it runs before a `wait`, as far as a save holds them** (owner). Continue undoes the rest: a moved door, a slot with no `persist`. Load warns where a take's or a sale's reaction writes a persisted slot or grants after a `wait`, naming the reaction, because a quit can drop that step.
- **Whether a take or a sale changes its level for good is the author's call** (owner). The engine warns of nothing here, and the docs say how: a slot with `persist: "run"`, and a `becomes` that opens the door from it, as in the vault example.
- **What quitting does to a run is the author's choice** (owner): `defineMod({ saves: { onQuit } })`. `"keep"` (default) saves the run as it stands beside the character; `"revert"` saves neither, and Continue finds both as they were at the last save. Quitting means the menu, joining another game and a clean exit. `characterSlots` and `runSlots` become optional; a block that gives neither keeps the one automatic character and run. This ends the shipped rule that a run saves only at a level start or a checkpoint (`done/coop--character-and-run-saves`).
- **Under either rule**, Continue arrives at the level and checkpoint last reached, a crash goes back to the last save, a guest's own character saves as today, and world slots (`persist: true`) save as today. So under `"revert"` quitting can still split a take or a purchase that touches a world slot. Under either, it can split a guest's take, purchase or drop, because their character is on their own machine. The docs warn of both (owner).
- **`saveRun()` saves the run and character at any moment an author picks.** It is `checkpoint(name)` without moving where the player returns, and like it a host consequence.
- **`defineMod({ itemSpawns: { respawnMs, perPlayer, keepTaken } })` sets the rules for the whole game**, and a point's own key overrides it, as `movers.autoCloseMs` and `auto_close_ms` do.
- **The record of takes and drops is the first section of the roadmap's per-map record** (`networking.md` §Session-state ledger, Durable ledger), keyed by map, so that "Revisited-map state" adds enemies and doors beside it.

**Co-op**
- **`credits` on the item says who receives its gives:** `"taker"` (default), or `"everyone"`, where one take credits every player. The item is taken when it would change any player it credits (owner), and amount expressions read each credited player, but for a shared slot's, which reads the taker. No item or transaction gives health to a player at zero health; everything else reaches them. `"everyone"` fails load on an item that is itself a weapon; on a point whose own `per_player` is `1`, the point warns and hands the item out once; where the game's rule set it, the item is handed out once with no warning.
- **The host sends each player what their `use` and their `trade_wieldable` would do**, owner-private: which item and its price, or that a trigger or seam would answer. The take is never predicted, so the prompt trails by about a round trip.
- **After the first send, the host resends only the parts of a pawn's tuning that changed** (owner). A client still receives the whole at participation, and still predicts only with the host's numbers.

**Feedback**
- **The prompt is HUD state, not an engine widget.** `player.action.kind` says what `use` would do now: `"none"`, `"item"`, or `"use"` for a trigger or seam. For an item, `.item` is its canonical name, `.label` its `label` or else that name, `.trades` true when it would cost the weapon in hand, and `.price` and `.priceResource` what it costs, 0 when free. The prompts, `player.assistAvailable` and `player.weaponFeed` are for display: each machine holds its own player's, so no player-event condition or `when` can read them.
- **`player.assistAvailable` says a teammate is in reach to revive.** While it is true and the two share a key, `player.action.kind` reads `"none"`. A player who gave revive its own key sees both prompts.
- **The engine never tells the UI "cannot buy"; it gives the UI the numbers to work that out** (owner): counts, limits and the price, readable on every machine. The host still refuses a take or purchase that fails, whatever the UI showed.
- **A UI condition can be an expression, as a crossing's can:** `read(shells.current).ge(read(shells.max))`. A per-player slot in it gives the local player's value. It works wherever a `Predicate` does, and in `disabled` on a button or slider. `bind` on a `Text`, and `bind` and `max` on a `Bar`, take a Number expression.
- **`player.weaponSlots.current` and `.max` read as a resource does**, so a UI can show that there is no room.
- **`player.trade` is the prompt for `trade_wieldable`**, shown only when it would give a weapon up (owner): `.available`, `.label`, `.price`, `.priceResource`. The command chooses among weapons as `use` chooses among items; looking at one the player cannot afford, it trades nothing.
- **A HUD or a condition reads any resource from its handle, `shells.current` and `shells.max`**, as it reads a defense layer. Today it sees only the held weapon's reserve.
- **For the weapon in hand, `player.weaponFeed` says which readout to show:** `"none"`, `"magazine"`, `"direct"` or `"heat"`. It replaces `player.weaponResource`. `player.ammoReserve` stays the count that weapon draws on and gains `player.ammoReserveMax`; `player.cell` and `player.cellCapacity` go.
- **`glow.byAmmo` replaces `glow.byCell`.** It follows the magazine, or the count when there is none.
- **`pickedUp(item?)` is a player-event source**, beside `assistReceived()`. It fires for the taker after the gives land, and only when something was taken. `sound` plays at the item for everyone in earshot.

**Asking from a menu**
- **A button never does the thing; it asks for it, and the host decides** (owner). The press raises an event, and the action hangs off the event.
- **A button asks for one of two things, and `onPress` takes either handle.** A transaction, for a purchase; or `definePlayerRequest()`, for anything else a player can ask for: a respawn, a vote, a ready-up. Requests are registered in `defineMod({ playerRequests })`, up to 256.
- **`fire(handle)` asks as a step**, for a button that also plays a click or closes its menu. For these two handles it is refused in anything but what a button or text entry runs: a trigger or a player event already knows its player and can act.
- **`requested(request, { when? })` is a player-event source** beside `pickedUp`, so what follows has `on.player` and every verb on it. `when` is a Bool over that player. Every `when` on a request is read before any of its reactions runs.
- **A guest can ask only for what some button or text entry names.** A door's transaction, run only by its trigger, cannot be bought from across the level.
- **`occupancy.tag(tag).inside` says whether this player is inside a trigger or seam with that tag, at the moment it is read**, beside the two counts already there. It follows the body, so a downed or dead player lying there is inside though the counts leave them out (owner). The player's own machine can read it too. A shop tests it in `when`, so a player who walked off with the menu open buys nothing.
- **Asks are handled one at a time, in the next tick's player-event pass**, after that tick's triggers. Each player's keep their order, and each sees what the one before it changed, its reactions included. A dead or downed player's request is handled, so a death screen can ask to respawn; `when` refuses it where that is wrong.
- **A button whose reaction would change the game is refused** (owner), with an error naming the button and the step, `fire` targets and a text entry's `onCommit` included. It may present, lights and fog included, change its own screen, write a slot that is this machine's own or, where the rule below allows, a shared one, run game-flow, session and save verbs, and ask. It may not write a per-player slot, nor move the sky or the Ghost sound, which the host does for everyone (owner).
- **The author hears about it at boot or hot reload, before any press** (owner). In a debug engine, which the SDK runs, one error names every bad button and misplaced `fire`; boot stops, or the reload is rejected and the last good version runs on. A level script's bad button is an error as its level loads, and does nothing when pressed. A release engine logs either case and leaves the button dead.
- **A shared slot is the host's.** A button, a slider or a text field (owner) may set one at the frontend, where it is a game option, unless this machine has joined a host; in a level that is refused on every machine, the host's included. A level script's own button is caught as its level loads. Boot cannot tell where a mod's menu will open, so there the press reports the mistake.
- **`openMenu` and `showDialog` take an `audience`, so a menu opens for the player an event is about.** In a trigger or player event the default is the players who set it off, as `flashScreen`'s is. The open is never lost on the way, and never opens a menu twice for one player.
- **A level seam closes the menus an event opened, with anything opened on top of them, and leaves the rest up, a pause menu among them** (owner). A level script's own menus still go with their level. Every other level change closes all menus, a guest's as the host's.

**Non-goals**
- Enemies dropping loot: needs its own rules for chance, scatter and cleanup. It reuses the item spawn this brief builds, and the rule for who sees an item, so that each player can have their own; roadmap entry at promotion.
- Item cards comparing stats, and per-instance rolls: augments own rolled stats. World-anchored prompts wait for those cards.
- Health above maximum: a defense layer already models a second pool.
- One weapon that both spends ammo and heats up. Separate blocks leave room for it; the shot gate, HUD and client prediction each assume one today.
- Enemies that reload, or enemies and co-op bots that collect items: nothing in an NPC's behavior looks for either. The function that says what a player would take needs only a taker, a place and a direction, so a bot's behavior can ask it later. Roadmap "Party ownership and co-op presentation" owns bots.
- Saving a level mid-fight, with enemies and doors where they stood: `saveRun()` keeps progress, and the level loads fresh but for what was taken and dropped. Roadmap "Revisited-map state" owns the rest.
- Telling the UI which weapons a player owns: one with `ifOwned` sells its ammo instead, which the UI can already judge. The host refuses the rest.
- A shelf price that changes with the player: a map key is a plain number. A transaction's cost can.
- Holding a price between the look and the press: the host charges what it is when the ask arrives, and only the author's own numbers move it.
- Names for doors and switches in the prompt: `.label` is empty for `"use"`. A map key can add one later.
- Which of a mod's combat commands may share the action key, and author-set priorities: `drafts/input-contextual-priority` owns them. This brief takes only its revive-before-use default.
- Items settling to the floor or riding lifts: an item stays where the mapper put it, as props do.
- Generating FGD classes from descriptors: `item_spawn` removes the need.
- Changing when a pickup switches the weapon in hand: only into empty hands, or by trading.
- A key bound to a request or a transaction, with where the player is aiming: roadmap "Mod-declared player commands", which takes the same handles. A script deciding what a press does is out too: a reaction cannot run on a client before the host answers.
- Refusing a crossing or a movement event that changes the game: each runs on its own player's machine, so it has a button's fault, and its cure is a player event. Existing content uses them more widely than buttons, so they share a roadmap entry of their own, added at promotion.
- Selling a weapon back: `cost` takes counts. Which copy goes, with what magazine and mode, needs rules of its own.
- An ask that carries a value, such as a quantity: a shop declares one transaction per choice.
- Closing a guest's menu from the host: a crossing over `inside` can close it on their own machine.

### Scripting surface
```ts
// items.ts
import { defineEntity, defineReaction, defineResource, getGameState, glow, pickedUp, players, read } from "postretro";
import type { PlayerEventParams } from "postretro";
import { flashScreen } from "postretro/ui";
import { armor } from "./defenses";
import { skills } from "./skills"; // a store with perOwner number slots `xp`, `belt` and `vigor`, each `persist: true`, `network: "ownerPrivate"`, with a range

const { player } = getGameState();

// 50, plus 10 for each level of the belt upgrade.
export const shells = defineResource({ max: read(skills.belt).times(10).plus(50) });
export const bullets = defineResource(); // carries up to 250
export const cash = defineResource({ max: 999999 });
// Refills itself, and pickups can still top it up.
export const plasma = defineResource({ max: 100, refill: { perSecond: 25, delayMs: 600 } });

// Walk over it. Stays on the floor at full health.
export const medkit = defineEntity({
  canonicalName: "medkit",
  components: {
    mesh: { model: "models/items/medkit.gltf" },
    touchable: { gives: [player.health.amount(25)], sound: "items/medkit" },
  },
});

// One player walks over it and everyone is paid.
export const cashStack = defineEntity({
  canonicalName: "cash_stack",
  components: {
    mesh: { model: "models/items/cash.gltf" },
    touchable: { gives: [cash.amount(10)], credits: "everyone" },
  },
});

// Press use. Only offered below half health.
export const fieldKit = defineEntity({
  canonicalName: "field_kit",
  components: {
    mesh: { model: "models/items/field_kit.gltf" },
    touchable: {
      mode: "press", label: "Field kit", radius: 1.2,
      gives: [player.health.amount(100), armor.amount(50)],
      takeWhen: read(player.health).lt(50),
    },
  },
});

// A weapon gives itself. A second one is shells.
export const shotgun = defineEntity({
  canonicalName: "shotgun",
  components: {
    weapon: { /* … */ ammo: { resource: shells, magazine: 8, reserve: 16 } },
    mesh: { model: "models/shotgun.gltf" },
    touchable: { mode: "press", label: "Shotgun", ifOwned: [shells.amount(8)] },
  },
});

// No magazine: every shot spends 5 plasma. A weapon that overheats has
// `heat: { perShot: 6, overheatAt: 100, coolPerSecond: 40 }` instead of `ammo`.
export const plasmaRifle = defineEntity({
  canonicalName: "plasma_rifle",
  components: {
    weapon: {
      /* … */ ammo: { resource: plasma, costPerShot: 5 },
      glow: glow.byAmmo({ empty: { strength: 0.1 }, full: { strength: 1 } }),
    },
    mesh: { model: "models/plasma_rifle.gltf" },
    touchable: { mode: "press", label: "Plasma rifle" },
  },
});

const healed = defineReaction((_on: PlayerEventParams) => flashScreen([0, 1, 0, 0.2], 150));
const learned = defineReaction((on: PlayerEventParams) => on.player.addSlot(skills.xp, 10));
export const pickupEvents = [
  players().on(pickedUp(medkit), [healed]),
  players().on(pickedUp(), [learned]),
];
// defineMod({ resources: [shells, bullets, cash, plasma], entities: [medkit, cashStack, …],
//             reactions: [healed, learned], playerEvents: pickupEvents, droppedWieldables: { max: 64 } })

// a level script; the map's item_spawn carries _tags "vault_key"
import { defineReaction, getMapEntities } from "postretro";
import type { ItemTakenParams } from "postretro";
const ambush = defineReaction((on: ItemTakenParams) => on.activators.damage(5));
// a crate that never runs out: on_taken "refill"
const refill = defineReaction("refill", (on: ItemTakenParams) => on.itemSpawn.fire());
export function setupLevel() {
  return {
    reactions: [ambush, refill],
    itemEvents: getMapEntities("itemSpawn", { tag: "vault_key" }).map((s) => s.on("taken", [ambush])),
  };
}

// shop.ts. What is for sale. A gun on a shop shelf needs none of this: see `price` below.
import {
  defineReaction, defineTransaction, getGameState, players, read, refused,
} from "postretro";
import type { PlayerEventParams } from "postretro";
import { playSound } from "postretro/ui";
import { armor } from "./defenses";
import { cash, shells, shotgun } from "./items";
import { skills } from "./skills";
// Only for a player still at the counter, whose trigger is tagged "shop".
const { occupancy, player } = getGameState();
const atShop = read(occupancy.tag("shop").inside);
export const shellsPrice = 50;
export const vigorPrice = read(skills.vigor).plus(1).times(100); // dearer each level
// Refused at full shells.
export const buyShells = defineTransaction({ cost: [cash.amount(shellsPrice)], gives: [shells.amount(8)], when: atShop });
export const sellShells = defineTransaction({ cost: [shells.amount(8)], gives: [cash.amount(25)], when: atShop });
export const buyShotgun = defineTransaction({ cost: [cash.amount(400)], gives: [shotgun], when: atShop });
// Sold while either part would help.
export const buyFieldKit = defineTransaction({
  cost: [cash.amount(120)], gives: [player.health.amount(100), armor.amount(50)], when: atShop,
});
// Paid in XP, refused at the top of vigor's range.
export const raiseVigor = defineTransaction({ cost: [skills.xp.amount(vigorPrice)], gives: [skills.vigor.amount(1)] });
// One buzzer for every refused purchase in the game.
const buzz = defineReaction((_on: PlayerEventParams) => playSound("ui/denied"));
export const shopEvents = [players().on(refused(), [buzz])];
// defineMod({ transactions: [buyShells, sellShells, buyShotgun, buyFieldKit, raiseVigor, vendShells, openVault],
//             playerRequests: [respawnMe], stores: [vault], playerEvents: shopEvents, reactions: [buzz], … })

// vault.ts. A vending machine, and a door that costs money. The slot needs `postretro mint-identity`.
import { defineStore, defineTransaction } from "postretro";
import { cash, shells } from "./items";
export const vault = defineStore("vault", { open: { type: "number", default: 0, range: [0, 1], network: "shared", persist: "run" } });
export const vendShells = defineTransaction({ cost: [cash.amount(50)], gives: [shells.amount(8)] });
export const openVault = defineTransaction({ cost: [cash.amount(500)], gives: [vault.open.amount(1)] });

// the shop's level script. The counter, the machine and the door's plate are triggers.
import { becomes, defineReaction, getMapEntities, players, read } from "postretro";
import type { TriggerEventParams } from "postretro";
import { openMenu } from "postretro/ui";
import { openVault, vault, vendShells } from "./vault";
// The menu opens for whoever used the counter.
const openShop = defineReaction((on: TriggerEventParams) => openMenu("shop", { audience: on.activators }));
const vend = defineReaction((on: TriggerEventParams) => on.activators.transact(vendShells));
const payForVault = defineReaction((on: TriggerEventParams) => on.activators.transact(openVault));
// The plate goes quiet once the door is paid for, or every step on it would buzz.
const raiseDoor = defineReaction([
  getMapEntities("mover", { tag: "vault_door" }).map((m) => m.start()),
  getMapEntities("trigger", { tag: "vault_plate" }).map((t) => t.disarm()),
]);
const onEnter = (tag: string, reaction: typeof vend) =>
  getMapEntities("trigger", { tag }).map((t) => t.on("enter", [reaction]));
export function setupLevel() {
  return {
    reactions: [openShop, vend, payForVault, raiseDoor],
    triggerEvents: [...onEnter("shop", openShop), ...onEnter("vending", vend), ...onEnter("vault_plate", payForVault)],
    // Not `transacted`: this also opens the door when a level loads with it already paid for.
    playerEvents: [players().on(becomes(read(vault.open).ge(1)), [raiseDoor])],
  };
}

// respawn.ts. Not a purchase, so a request: a death screen's button has `onPress: respawnMe`.
import { definePlayerRequest, defineReaction, getGameState, players, read, requested } from "postretro";
import type { PlayerEventParams } from "postretro";
export const respawnMe = definePlayerRequest();
const respawn = defineReaction((on: PlayerEventParams) => on.player.respawn());
const isDead = read(getGameState().player.health).le(0);
export const respawnEvents = [players().on(requested(respawnMe, { when: isDead }), [respawn])];

// hunt.ts. List it in defineMod({ stores: [hunt] }); shared slots need `postretro mint-identity`.
import { defineStore } from "postretro";
export const hunt = defineStore("hunt", {
  kills: { type: "number", default: 0, network: "shared" },
  shots: { type: "number", default: 0, network: "shared" },
});

// Ways back for the arena's medkits, in a level script. Pick one or combine them.
import {
  defineReaction, entersLifeState, getMapEntities, npcs, players, read, shotFired, updateState,
} from "postretro";
import { onStateCrossing } from "postretro/ui";
import { hunt } from "./hunt";
const medkits = getMapEntities("itemSpawn", { tag: "arena_health" });
const countKill = defineReaction("hunt.countKill", updateState(hunt.kills, read(hunt.kills).plus(1)));
const countShot = defineReaction("hunt.countShot", updateState(hunt.shots, read(hunt.shots).plus(1)));
const restock = defineReaction("hunt.restock", [
  updateState(hunt.kills, 0), updateState(hunt.shots, 0), medkits.map((m) => m.fire()),
]);
// npcEvents:    [npcs().on(entersLifeState("dead"), [countKill])]
//               (needs an impact policy that sets the "dead" life state)
// playerEvents: [players().on(shotFired(), [countShot])]
// crossings:    [onStateCrossing(read(hunt.kills).ge(20), [restock]),
//                onStateCrossing(read(hunt.shots).ge(200), [restock])]
// Or a timer for the whole game: defineMod({ itemSpawns: { respawnMs: 30000 } })
// Or gone for the whole run:     defineMod({ itemSpawns: { keepTaken: true } })
// Weapons that restock, with the floor swept behind them:
//   defineMod({ itemSpawns: { respawnMs: 30000 }, droppedWieldables: { despawnMs: 30000, keep: "never" } })
// One of everything for each player, once a run, and what they drop is theirs to come back for:
//   defineMod({ itemSpawns: { perPlayer: true, keepTaken: true }, droppedWieldables: { visibleTo: "dropper", keep: "run" } })
// One weapon that breaks the rule: touchable: { …, dropped: { despawnMs: 0 } }

// input.ts. Recipe: tap E to pick up, hold E for a second to trade when full.
// Beside a downed teammate, E revives and never trades.
import { configureCommand } from "postretro";
// player.ts:  components: { health: { max: read(skills.vigor).times(5).plus(100) }, inventory: { loadout: [shotgun], slots: 6, whenFull: "leave" } }
export const holdToTrade = configureCommand("trade_wieldable", {
  label: "Trade weapon",
  keyboardMouse: [{ input: "KeyE", activator: "hold", threshold: 1 }], // seconds
  gamepad: [{ input: "west", activator: "hold", threshold: 1 }],
});

// hud.ts
import { getGameState, read } from "postretro";
import { Bar, Button, Glyph, HStack, Text, stateCompare, stateEquals } from "postretro/ui";
import { cash, shells } from "./items";
import { buyShells, raiseVigor, shellsPrice, vigorPrice } from "./shop";
const { player } = getGameState();
const { action, trade } = player;
export const cashCounter = Text({ content: "", bind: cash.current });
export const chargeBar = Bar({
  bind: player.ammoReserve, max: player.ammoReserveMax, fill: [0.3, 0.6, 1, 1], background: [0.1, 0.1, 0.1, 1],
  visibleWhen: stateEquals(player.weaponFeed, "direct"),
});
export const itemPrompt = HStack({ visibleWhen: stateEquals(action.kind, "item") }, [
  Glyph({ command: "use" }),
  Text({ content: "", bind: action.label }),
  HStack({ visibleWhen: stateCompare(action.price, "greaterThan", 0) }, [
    Text({ content: "", bind: action.price }),
    // This shop only takes cash. With more currencies, test `action.priceResource` too.
    Text({ content: "CAN'T AFFORD", color: [1, 0.3, 0.3, 1], visibleWhen: read(action.price).gt(read(cash.current)) }),
  ]),
]);
// The shop menu's button, off at full shells, whatever the belt allows today.
export const buyShellsButton = Button({
  id: "buyShells", label: `8 shells, ${shellsPrice} cash`, onPress: buyShells,
  disabled: read(shells.current).ge(read(shells.max)).or(read(cash.current).lt(shellsPrice)),
});
export const raiseVigorRow = HStack({}, [
  Button({ id: "raiseVigor", label: "Raise vigor", onPress: raiseVigor }), Text({ content: "", bind: vigorPrice }),
]);
export const revivePrompt = HStack({ visibleWhen: stateEquals(player.assistAvailable, true) }, [
  Glyph({ command: "assist" }), Text({ content: "REVIVE" }),
]);
// Hidden beside a downed teammate, where E revives.
export const tradePrompt = HStack({ visibleWhen: stateEquals(player.assistAvailable, false) }, [
  HStack({ visibleWhen: stateEquals(trade.available, true) }, [
    Text({ content: "HOLD" }), Glyph({ command: "trade_wieldable" }), Text({ content: "", bind: trade.label }),
    Text({ content: "", bind: trade.price, visibleWhen: stateCompare(trade.price, "greaterThan", 0) }),
  ]),
]);
```
```
item_spawn   item "shotgun"   respawn_ms "30000"   per_player "1"   keep_taken "0"
item_spawn   item "shotgun"   price "400"   price_resource "cash"   respawn_ms "1000"
```
Luau mirrors the scripts: `Postretro.defineResource("shells", { max = 50 })`, `shells:amount(8)`, `player.health:amount(25)`, `Postretro.defineTransaction("buyShells", { cost = { … }, gives = { … } })`, `on.activators:transact(vendShells)`, `Postretro.transacted(openVault)`, `Postretro.refused()`, `Postretro.pickedUp(medkit)`, `Postretro.shotFired()`, `Postretro.definePlayerRequest("respawnMe")`, `Postretro.requested(respawnMe)`, `Postretro.fire(buyShells)`.

## Acceptance
P-numbers cite the orderings pinned in `research.md` §Orderings.

### Automated
**Surface**
- [ ] The example, completed into a `content/dev` script in TS and Luau, lowers to the same descriptors, and each of its items is taken as its comment says.
- [ ] Each of these fails load naming the key path: a weapon's `resource` key, `ammo` beside `heat`, a bare-string or unregistered resource, two resources with one name, a 257th resource, `reloadMs` or `reloadStyle` without `magazine`, a literal `max` that is not a whole number from 1 to 16,777,216, a literal `refill` rate at or below zero or delay below zero, a slot in `gives` or `cost` that is not a number, has no `range`, is readonly, or is global and not shared, a weapon inside `ifOwned`, an entity in `gives` that is not a weapon, a weapon, a layer or `player.health` in `cost`, `ifOwned` without `weapon`, `gives` beside `weapon`, `credits: "everyone"` beside `weapon`, a negative or non-finite literal amount, a literal `inventory.slots` outside 1 to 64, an unknown `saves.onQuit`, a literal `health.max` below 1, two transactions or two player requests with one name, a 257th of either, a transaction with no `gives`, one count twice in a `cost`, an `onPress`, `fire`, `transact`, `transacted`, `refused` or `requested` naming one that is not registered, a `when` that is not a Bool, an unknown `whenFull`, a player-event condition, `when`, `takeWhen`, amount, `max` or `refill` that reads `player.action`, `player.trade`, `player.assistAvailable` or `player.weaponFeed`, `droppedWieldables.max` outside 1 to 1,024, a negative `despawnMs`, an unknown `visibleTo` or `keep`, `dropped` on an item that is not a weapon. So does a literal amount in `cost` that is not above zero, or not whole for a resource. A `price` that is not a whole number of at least 1, or names no registered resource, warns once naming the point, and the point stays empty: it never gives its item away.

**Taking and refusing**
- [ ] A 25-point medkit: at 100/100 it stays; at 99 it is taken and health is 100; at 50 health is 75.
- [ ] A player standing on a medkit at full health takes it on the first touch pass after being hurt, without moving.
- [ ] Two medkits entered on one tick at 90/100: one is taken, one stays.
- [ ] Shells at their limit stay. One round below, they are taken and the count equals the limit. Of two gives with only one useful, the item is taken.
- [ ] `takeWhen` false refuses a useful item; true takes a useless one, and takes a second copy of an owned weapon into a free slot. An item with neither `gives` nor `weapon` is taken once.
- [ ] A save holding more weapons than `slots` restores them all, and no weapon is acquired until one is gone.
- [ ] A player whose life state forbids touch, or at zero health with no life states, takes nothing and has no prompt, a weapon returning on top of them included.
- [ ] With `radius` omitted, an item 2 m from the player's capsule is out of reach and one 0.5 m away is in reach.

**Resources**
- [ ] A count stops at its limit whether it grows by an item, a reaction grant, an impact grant, refill, the starting loadout, a restored save or a joiner's gear; the last three warn when they lower it. A count left above a `max` that fell during play stays through that level, and is at the limit in the next with no warning. With no authored `max` it stops at 250. At 16,777,215 of 16,777,216, granting 1 fills it and granting 1 more changes nothing. Where `max` reads a per-player value, a joiner's and a restored save's count is checked against that player's own value (P7).
- [ ] A `max` expression that falls below the count takes nothing, and neither grants nor refill add until the count is under it. One that rises adds nothing by itself.
- [ ] With the example's belt upgrade raised for one of two players mid-level, that player's shell limit rises on the next tick, on the host and on their own screen, their count does not move, and the other's limit is unchanged. A pickup refused a moment before is then taken. The upgrade and its limit survive a save.
- [ ] Raising the example's `vigor` raises that player's maximum health on the next tick, on the host and on their own screen, and heals nothing; a medkit then heals up to it. Lowering it below current health lowers health to it, fires no damage or death event, and at an expression of zero or less leaves 1. They respawn, load a save and join at their own maximum (P7), and health above the maximum the level started with reads true on every screen (P17). An enemy's maximum may read its own state.
- [ ] Taking more than is held leaves zero. A build with an engine write to a count outside the named ones fails a test, as one does for defense layers.
- [ ] Hot-reloading a mod that reorders its resources leaves every player's, enemy's and carried count under its own name (P33).
- [ ] Plasma spent to zero holds at zero for 600 ms, then reaches 25 a second later and stops at 100. A shot during the refill starts the delay again; a grant does not. It refills with its weapon holstered, dropped, or never held. A rate of one per second adds one each second. A reload from the count and a purchase restart the delay as a shot does; `takeResource` does not (P10), and neither does a purchase that is refused or charges none of it (P32). Times hold to within one tick.
- [ ] A new player starts full of a resource with `refill`, and with the loadout's `reserve` of any other. Cash, which no weapon spends, survives a save, a level change and a join with the rest.
- [ ] A weapon without a magazine fires from the count, dry-fires once when the count is below the cost, and ignores reload. A second weapon on the same resource finds what the first left. Dropping and retaking either changes no count.
- [ ] Two enemies with one weapon without a magazine run dry apart from each other and from the player, then fire again after refilling. An enemy's magazine weapon stops when empty, as today. An enemy held from firing by a blocked line, tick after tick, spends nothing and refills as if it had not tried (P9). With `max` and `refill` reading a per-player slot, an enemy uses the slot's declared default and does not move when a player's value does.
- [ ] Held alone, the dev plasma rifle fires as many shots before running dry, and takes as long to refill, as it did as a cell weapon. A heat weapon overheats and cools as before.
- [ ] On a connected client, every resource's count and limit, and the held weapon's readings, match the host after a spend, a refill, a switch and a pickup, and no other peer receives them. A pull the count cannot pay for dry-fires without waiting for the host.
- [ ] A give whose amount is an expression over the taker gives each taker their own amount. A resource amount of 3.9 gives 3. One that comes to less than 1, or is not finite, changes nothing, so an item with only that give stays.
- [ ] `player.weaponFeed` reads `"magazine"` with the shotgun in hand, `"direct"` with the plasma rifle, `"heat"` with a heat weapon, and `"none"` with a weapon that spends nothing or with empty hands. `cash.current` reads the same whichever is held, in a HUD and in a player-event condition.
- [ ] `glow.byAmmo` is at `full` with a full magazine and `empty` with none, and follows the count for a weapon without one.

**Weapons**
- [ ] An owned shotgun with `ifOwned` gives shells and is gone. At the shell limit it stays. Without `ifOwned` it stays.
- [ ] With `slots` omitted, a player carries ten weapons and an eleventh stays. With `slots: 64`, a client's sixty-fourth weapon is reached by cycling, fires, charges through a vault if authored to, and survives a save, a level change and a reconnect.
- [ ] With `slots: 2` and both full, under `whenFull: "trade"`, pressing `use` on a shotgun puts it in hand and leaves the old weapon in the world with its magazine and mode. A second press trades back. Under `"leave"`, and with `whenFull` omitted, the press takes nothing and only the trade prompt shows. With a slot free, the trade prompt does not show. An `auto` weapon stays under both, and `trade_wieldable` takes it. A held weapon with no `touchable` is not traded and no prompt shows.
- [ ] `trade_wieldable` trades under both rules, takes a weapon into a free slot without giving one up, ignores items that are not weapons, and works no trigger or seam. Unbound, it changes nothing. A game with no weapon to pick up does not list it in the controls.
- [ ] `use` and `trade_wieldable` pressed on one tick with slots full make one exchange, and the weapon given up stays on the floor (P2).
- [ ] With `slots` an expression, raising it lets a full player take one more weapon, and lowering it below what they carry removes none. A fraction rounds down, and a value outside 1 to 64 is held to that range with one warning.
- [ ] A player's quick-melee weapon fills no slot, is never dropped or traded, and does not make them an owner: a blade on the floor is taken by a player whose `quickMelee` is that blade.
- [ ] A `quickMelee` weapon whose `ammo` has no `magazine` loads, and each swing spends the carrier's count, on the host and on a connected client, with any weapon in hand. Below the cost the press dry-fires. One whose `ammo` has a `magazine` fails load naming the key path.
- [ ] A loadout longer than `slots` gives its first `slots` weapons and warns once.
- [ ] The recipe: a tap of E takes a medkit or a weapon that fits; a hold of one second trades when full, once, and never also taps; a release at 0.9 s taps. Beside a downed teammate the same key revives from the moment it goes down, and holding it past a second neither trades nor taps. A connected client sees the same.
- [ ] With `droppedWieldables: { max: 2 }`, a third drop removes the first weapon dropped and clears a prompt on it. A trade counts as a drop. A weapon taken and dropped again counts from the later drop. Weapons at their points are never removed. With the block omitted, the 65th drop removes the first. With the floor at its limit, trading for the oldest dropped weapon puts it in hand and removes no other (P1).
- [ ] With `droppedWieldables` omitted, a dropped weapon is seen by all, never despawns, and after Continue lies where it lay, with its magazine and mode, once, its point empty. `restartLevel`, or leaving and returning, removes it. With `keep: "run"` those keep it too, but one saved on the floor and picked up before leaving is not there on return. A saved floor holding more than `max` loses the ones dropped longest ago. With `"never"` every load removes it. The same holds for one given up in a trade, a weapon from the loadout, and a drop made before a checkpoint and a crash (P43).
- [ ] With `despawnMs: 30000`, a dropped weapon is there one tick before and gone at it; taken and dropped again, it waits the whole time again. Taken on the tick it would go, it is taken (P44).
- [ ] With `visibleTo: "dropper"`, no other player sees, is prompted for or takes it, the host included, by `use`, `trade_wieldable` or `auto`, and it blocks none of them from an item beside it. The dropper finds it after rejoining and, with it kept, after Continue. One dropped by a player with no character goes when their seat is released.
- [ ] `touchable.dropped` on one weapon changes only the keys it names, for that weapon alone.
- [ ] With `droppedWieldables: { max: 1, visibleTo: "dropper", despawnMs: 1000 }` and `itemSpawns: { respawnMs: 1000, perPlayer: true, keepTaken: true }`, an enemy taken and put down is seen by all, stays while it lives, and pushes no weapon off the floor, and so does a body until bodies are cleared; none appears at its place. A point's key on an enemy warns once and does nothing, `price` included. After Continue it stands once where the map put it; one in hand at the save is in hand, and its place is empty. Put down after that Continue and saved again, it is back at its place, once. One put down in a level it was carried into is gone after Continue there (P46).
- [ ] A dropped `auto` weapon is not retaken while the dropper, or anyone else already there, stands on it. After leaving and returning, it is. The same holds for a player who arrives on one as a level loads (P45).

**Choosing**
- [ ] Of two `press` items in reach, the one nearer the line of sight is prompted and taken, even when the other is closer to the body. A useless item nearer the line of sight does not block a useful one.
- [ ] One press takes one item. With an item prompted inside a use trigger and a use seam, the press takes the item and fires neither. With no item prompted, both act as today. With slots full under `"trade"`, a weapon beside a switch shows no `use` prompt and the press works the switch, while the trade prompt still shows; away from the switch, `use` prompts with `.trades` true and trades. With a slot free, `.trades` is false. Of two players pressing for one item on one tick, neither works the trigger or seam (P11).
- [ ] With revive and `use` on their default keys, a press of E beside a downed teammate revives at once, even on top of an item and inside a use trigger, and neither of those acts. With no teammate to revive, `use` acts on key-down. A teammate downed or revived while E is held changes nothing until the next press (P12). A player who moved `assist` to its own key revives only with that, sees both prompts on top of an item, and starts the revive on arrival when they hold it on the way. With `reload` authored on gamepad west, west revives beside a downed teammate and reloads elsewhere.
- [ ] `player.action.kind` reads `"item"`, `"use"` and `"none"` for what a `use` press would do, on the host and on a client, and `"none"` while the shared key would revive. With nobody to revive, a press while the host's reading is `"none"` changes nothing.

**Transactions**
- [ ] The example's vending machine: at 50 cash the player has 0 and 8 more shells; at 49, or with full shells, nothing changes and only that player hears the buzzer. One shell below the limit, the sale goes through. Of two players on it together, one with cash and one without, only the first pays and only the first gets shells. A client's purchase shows in its counts.
- [ ] The field kit sells at full health with armor low, and at full armor with health low, for the full price. With both full it is refused and costs nothing.
- [ ] With two resources in `cost`, a player short of either pays neither.
- [ ] `raiseVigor` costs 100, then 200, and at the top of the range is refused with XP unchanged. The price in the menu follows.
- [ ] `buyShotgun` puts a fresh one in a free slot and in hand only when hands are empty. With slots full, under `"trade"` too, it is refused; to an owner it gives the `ifOwned` shells, or is refused at full shells. Bundled with shells, it sells the shells at full slots.
- [ ] Of two players on the vault's plate on one tick, each with 500, one pays and the door opens once; whoever steps on it later pays nothing (P21). After Continue, `restartLevel`, and leaving and returning, the door opens by itself and nobody pays again; in a new run it is shut and for sale.
- [ ] A sale paid from a shared slot charges the pool once, on every screen, and is refused when the pool is short. With `credits: "everyone"`, one player pays and each player is supplied: their own amount where it is an expression, a fresh weapon each, and one raise in all for a shared slot, by the payer's amount. It sells when any of them would gain. A team heal is refused when it would help only a player at zero health. A stock slot at the bottom of its range sells nothing.
- [ ] `gives` apply in order, each under the limits the parts before it left: a belt upgrade before shells makes room for them at the old limit, a vigor level before health heals into the new maximum, and a slot upgrade before a weapon makes room for it. A cost that lowers a limit is paid first: paying a belt level for shells, at the shell limit, is refused.
- [ ] Every amount is read before anything is paid. A transaction that costs all of a player's shells and gives three cash for each pays for every shell they held. Of two costs, the second reading what the first pays, both charge what they read before the sale. An item whose second give reads what its first raises gives the amount from before the take (P25).
- [ ] Paying 20 shells for a shotgun already owned, whose `ifOwned` gives 8, is refused, from a button and from a shelf.
- [ ] A `transacted()` reaction that buys again, and a `refused()` reaction that tries again, each run once per tick (P22). A request whose reaction sells and then loads a level runs its `transacted` reaction first (P42). On 60 cash, a machine's sale and a button's ask on one tick sell once, the machine's (P23).
- [ ] A `cost` expression of 49.2 cash charges 50, and of 0 charges nothing. A negative or non-finite one refuses the sale and warns once.
- [ ] A player at zero health with no life states, or in one that forbids touch, buys nothing, by button, trigger or shelf.
- [ ] Each attempt fires one of `transacted` and `refused`, once, for the payer, after the counts have moved. With an argument they ignore other transactions. Buying from a shelf fires `pickedUp(item)` and `transacted()` once each, and `transacted(openVault)` not at all. A press on a priced item it cannot sell fires `refused()` and `refused(item)`; a free item left lying fires neither.
- [ ] After a hot reload that removes `vendShells`, the loaded level's vending trigger sells nothing and warns once naming it. After one that only reorders the list, it still sells shells (P34).

**Selling**
- [ ] A shotgun at 400 cash: with 400 it is bought and 0 remain; with 399 it is still prompted, the example shows CAN'T AFFORD, and the press takes nothing, costs nothing and works no trigger behind it. The same press does as little for a priced medkit at full health, one whose `takeWhen` is false, and a weapon already held. With slots full under `"leave"`, `use` buys no weapon, the trade prompt shows the price, and `trade_wieldable` pays and trades, or changes nothing when short of cash, firing the events a `use` press would.
- [ ] A priced medkit whose `takeWhen` is true is refused at full health. A priced key sells each time unless its `takeWhen` says no.
- [ ] With 400 cash, stepping onto the 50-cash vending plate on the tick of pressing for a 400-cash gun buys the shells and leaves the gun, with 350 cash. A medkit pressed for on the tick a trigger heals the player to full stays (P27).
- [ ] With a shelf item behind the player, at eye height and half a metre away, and a switch in reach, a press works the switch and buys nothing, whether or not they could pay. Under `"trade"` with slots full, a priced weapon beside a switch yields to it whether or not the player could pay. Under `"leave"` it does not: the press sells nothing and the switch stays quiet.
- [ ] A shelf item 15 degrees off the line of sight is prompted, and a press on it works no switch. At 25 degrees it is neither prompted nor sold, and the press works the switch. A free item has no such limit: with the shelf item at 25 degrees and a useful medkit in reach at 60, the press takes the medkit; with the shelf item at 15, it is chosen over the medkit, affordable or not.
- [ ] The example's shop button is disabled at the shell limit and below 50 cash, and enabled one shell under the limit with 50 cash. Raising the belt upgrade at the limit enables it while the menu is open. A disabled button cannot be pressed by mouse, key or pad, and assistive technology hears it as disabled. The same holds on a connected client.
- [ ] A UI expression that reads an unknown slot, or is not a Bool where a condition is wanted or a Number where a value is, fails the tree's load naming the widget, which is stricter than a plain bind because it has no value to show. One that reads a per-player slot reads the local player's. One that reads a value not there yet is false, as a `Predicate` is, so a `disabled` leaves its button enabled and the host refuses what it asks; a value then shows as an unset bind does.
- [ ] Of a gun the player cannot afford and a medkit they can, side by side, looking at the gun and pressing buys neither. A free item the player would not take still never blocks another.
- [ ] Two players pressing for one priced item on one tick: one pays and has it, the other keeps their cash and fires `refused(item)`. Where only one of the two could have it, that one does, whoever is nearer (P13). A bought weapon that is dropped is free to anyone. On a `per_player` point each buyer pays once.
- [ ] A priced item whose `mode` is `auto` is not bought by walking over it.

**Asking from a menu** (single player, the host, and a guest)
- [ ] The example's shop: using the counter opens the menu on that player's screen and no other. The button at 50 cash leaves 0 and 8 more shells. At 49, or at full shells, an ask sent anyway changes nothing, and only that player hears the buzzer.
- [ ] The host never sells to itself for a guest: with the host and a guest both at the counter, each press charges and supplies the one who pressed.
- [ ] Two presses on 60 cash in one tick sell once. A held button that repeats asks once per repeat (P15).
- [ ] Two players press on one tick for the last of a stock slot, each also paying cash: one is supplied and charged, the stock reaches the bottom of its range, and the other's cash is unchanged (P26).
- [ ] A button whose reaction plays a click, fires `buyShells` and closes the menu sells once to the one who pressed, on the host and for a guest. So does one that waits before the `fire`. A mod with a shop button and no player event of any kind still sells.
- [ ] A guest who presses to buy a shared unlock and leaves in the same moment has paid for it in their saved character, or it is still for sale (P35).
- [ ] Of 100 asks from one guest reaching the host before one tick, 64 are handled in order and the rest are dropped with one warning. Another player's ask on that tick is unaffected.
- [ ] A player whose last shell is spent on the tick their purchase of eight is handled fires no `becomes(read(shells.current).lt(1))` (P31).
- [ ] A press after leaving the shop's trigger with the menu still open sells nothing, also after using the counter several times. `inside` is true only for the players inside, on the host and on their own screens, and false after a level change. A downed player lying on the plate is inside it, though `occupants` does not count them. It is true inside a level seam carrying the tag, armed or not, as `occupants` counts it. A press as the level changes does nothing in the next level (P16).
- [ ] A transaction whose `when` is `inside` the plate that runs it sells on the tick a player steps on, and nothing on the tick they step off (P24). A plate inside a volume tagged `shop`, both entered on one tick, sells, and both left on one tick sells nothing, with the two brushes in either order in the map (P28).
- [ ] Two subscriptions to one request with opposite `when`s change a toggle once per press (P20).
- [ ] A dead player's `respawnMe` respawns them and nobody else; a living player's does nothing. A downed player's request is handled, and is refused where `when` tests their life state. A request nothing listens for warns once naming it. One raised with no level loaded, or with only a level behind the frontend menu, does the same. A transaction asked for there sells nothing, and that level's pawn takes no item it stands on (P39). `fire` of a request or a transaction in a trigger, a player event, a crossing or `levelLoad` is refused with an error naming the step. A guest's ask for a transaction no button names, `openVault` for one, is dropped with a warning on the host.
- [ ] A mod with two buttons whose reactions grant, damage, move a door, change a faction's sentiment, friendly fire, the sky or the Ghost sound, write a per-player slot, or reach one of those through `fire`, through `onComplete` or after a `wait`: a debug engine stops at boot with one error naming both buttons and their steps. A headless run does too. Hot-reloading that mistake is rejected with the same error, and the old menu still works; reloading the fix commits. A release engine boots, logs it, and those buttons do nothing. In a level script the mistake is an error as the level loads. Its button does nothing, and the same reaction still runs from a trigger. A button that plays a sound, flickers a light, starts a level, saves the run or leaves the session passes.
- [ ] A mod button is checked again as each level loads, over every reaction its press would run there: a name only the level script answers, a name both answer, and a mod reaction that fires a name only the level answers. Each is an error naming the button and the step, and that button does nothing in that level. A hot reload with the level loaded checks the same, and is rejected.
- [ ] An `onCommit` whose reaction changes the game is an error as a button's is, whether a button, a trigger or a player event opened its dialog. One naming a request or a transaction asks the host, for a guest too.
- [ ] A button that sets a shared slot does so at the frontend, except on a guest connected to a host, and is refused in a level, on the host too; one that sets a slot with no `network` works everywhere. A slider bound to a shared slot, and a text field that targets one, do the same, and in a level the slot keeps its value. The frontend counts with a backdrop level behind it. Each refusal in a level logs an error naming the widget and the slot. A request, a transaction and a reaction with one name do not answer for each other. Every button in the dev frontend and pause menus still works.
- [ ] `openMenu` from a trigger with no `audience` opens for each player who set it off; `"everyone"` opens it for all. On a guest's connection that loses packets it still opens, once. A guest who left first sees nothing. From a player event it opens for that player alone, and after a `wait` for whoever it would have opened for before it. From a button it opens on that machine, as today. `showDialog` does the same, and its `onCommit` runs on the machine it opened on.
- [ ] A guest who uses the counter twice before the menu arrives gets one menu (P18). A level change, a seam included, closes it on every machine with any menu its buttons opened, and one still on its way does not open (P19). A pause menu stays up through a seam, on the host and on a guest, and closes on `loadLevel` and `restartLevel`. A shop that an event opened over a pause menu closes at a seam and leaves the pause menu.
- [ ] `openMenu` and `loadLevel` on one tick, in either order, leave no menu up in the next level, on the host and in single player too. A menu opened by that level's `levelLoad`, or by a seam's `arrive`, stays up (P40).

**Placement and return**
- [ ] A map with one `item_spawn` and no project FGD compiles, loads and yields its item. An empty point yields nothing until fired, one item per fire, and nothing on a fire while its item remains. An unknown or non-touchable name warns once and yields nothing.
- [ ] With `respawn_ms`, the item is absent one tick before the delay and present at it. A player standing on the point takes it on that tick if useful. A traded or dropped weapon never respawns; its point refills once. Two points naming one shotgun, one returning and one not, hand out the same weapon: a player who took either owns both. A blank `respawn_ms` takes the mod default, and `0` turns the timer off (P3).
- [ ] A fire during a `respawn_ms` wait fills the point at once, and a second take starts a full wait of its own (P4).
- [ ] The example's crate that refills itself holds an item again after each take, and gives a player standing on it at most one per tick (P30).
- [ ] A medkit placed by its classname is there at level start and, with `respawn_ms`, `per_player`, `keep_taken` or `on_taken` set, behaves as an `item_spawn` naming it does. With `itemSpawns: { perPlayer: true }` every point that leaves the key blank is per player, and an explicit `0` turns it off.
- [ ] The kill, shot and mod-wide timer rules in the example each refill the taken medkits and do nothing to one still there. A shotgun blast counts one shot, a three-round burst three, a melee swing one whether or not it hits, a dry fire none. `shotFired(shotgun)` ignores every other weapon. Two fires on one tick give one item. A fire on a `per_player` point returns the item to each taker.
- [ ] A taken `keep_taken` point is empty after a seam crossing and return, `restartLevel`, and Continue from a later save; full after a new run. After quitting and Continue, each of these, on such a point, is taken with everything it did kept under `"keep"`, and not taken with none of it kept under `"revert"`: a cash stack, a key whose reaction sets a run slot, an item with a give and such a reaction, a priced key, and an item whose reaction raises a persisted per-player slot (P14). One refilled before leaving is full. With `respawn_ms`, it fills that long after the load. The mod default applies where the key is absent, and an explicit `0` turns it off.
- [ ] The same quit and Continue holds for a point without `keep_taken` whose item lists something a save holds, or had a price. Its cash, taken before a checkpoint, is held and its point empty after Continue under both rules, after a crash too, and after a second crash straight after that Continue. Taken after the checkpoint and lost to a crash, both are as they were at the checkpoint (P36). `restartLevel`, or leaving and returning, fills it. A `per_player` point remembers each taker the same way. A key whose reaction opens a door, with no `gives` and no price, is back after Continue with the door shut, and opens it again. So is one whose only give is a slot with no `persist`, with the slot at its default. A key that also gives cash is remembered when taken at the cash limit, and so is a cash stack that credits everyone and paid only a guest. A point refilled before the save is full after Continue, and a `per_player` one is there for each taker it had returned to. After Continue, a trigger that fires an emptied point fills it, `keep_taken` or not.
- [ ] Quitting to the menu and then exiting to the desktop leaves what the one quit left, with and without a backdrop level: Continue finds the cash held, its point empty, and a weapon they had dropped where it lay, once. So does joining another game from the menu and coming back, and exiting while Continue's level is still loading. Each holds in a mod with no `saves` block (P38).
- [ ] When the run cannot be written at a quit, the character is not written either, and Continue finds both as they were at the last save (P41).
- [ ] The same quit, checkpoint and crash after `buyShells` and after `raiseVigor`: the payment and what it bought are both there or both not.
- [ ] `saveRun()` on a host sends each guest their loadout to save, as `checkpoint` does: a guest who took a `per_player` weapon before it, and whose machine then dies, rejoins with the weapon.
- [ ] A pickup reaction that waits and then writes a persisted slot or grants, a heal included, warns at load naming the reaction, as does one reached through `fire`, and one on `transacted`. Quitting during the wait loses that step and keeps the take and every step before it (P37). The same step before the `wait` does not warn, nor does a moved door, an armed trigger or a write to a slot with no `persist`, before it or after. The example loads with no warning.
- [ ] Under `"revert"`, gear, skills and run slots changed since the last save are gone after the menu and Continue, after a clean exit and restart, and after joining another game; the menu itself shows none of them. A `persist: true` world slot keeps its change. `saveRun()` first, and all of them stay, with Continue still at the level's last checkpoint. In a level reached through a seam with no checkpoint since, a quit under `"keep"`, and a `saveRun()` under either rule, leave Continue arriving through that seam with the pose the player crossed with. Outside a played level and on a client, `saveRun()` changes nothing and warns once. With `onQuit` omitted, `"keep"` holds. In a mod whose block gives only `onQuit`, the automatic run follows the same rule: under `"revert"` the menu and the next level have the values of the last save.
- [ ] A save written before this change, and one whose map has since moved or lost a kept point, both load; the lost point's record is dropped.
- [ ] `on_taken`, `on("taken")` and `pickedUp` each fire once per take, after the gives, with the taker as subject, and never on a refusal. `pickedUp(medkit)` ignores other items; `pickedUp()` hears all.
- [ ] A weapon carrying a light and an emitter leaves neither behind when taken, and shows both again when dropped.

**Co-op** (host and two clients)
- [ ] Two players contending on one tick for an ordinary point give one take. A `credits: "everyone"` item credits each player once, with one of them already at the limit, whether that is the player who touches it or another. At the limit for all, it stays. A teammate at zero health gets the cash and shells and no health.
- [ ] A `per_player` point: each player takes once; the item disappears for the taker, host included, and stays for the others; a later joiner may take it; a player who disconnects and rejoins may not, nor one who takes from a `keep_taken` point and returns to the level. The item is not drawn for a taker who rejoins, nor for the host after Continue. With `respawn_ms`, it returns to each taker on their own timer. The same character may not take again after its seat hold has expired (P6), and neither may the host's after Continue. The exception is a key whose only give is a per-player slot with no `persist`: once the hold expires, the slot reads its default and the key can be taken again; within the hold neither is so. A player with no character may not take again while their seat is held, and may once it is released. Two players pressing for one `per_player` item on one tick each take it, and with a price each pays (P29). A weapon taken there and dropped goes to one player. With a `credits: "everyone"` item, the point gives one take, to nobody else after Continue or on return to a `keep_taken` point, and warns once if its own key asked for more.
- [ ] A `per_player` item that returns to its taker is drawn there, when the removal was never acknowledged and when an acknowledgement of the item's earlier state arrives after the removal (P5).
- [ ] A client's prompt names the item the host would give that press, with its price, reaches no other peer, and clears when the item is taken by someone else. The example's CAN'T AFFORD goes when the player earns the price while looking at it. An item with no `label` shows its canonical name.
- [ ] On the host and on a client, `player.weaponSlots` reads the weapons carried and the limit in force, before and after a pickup and a slot upgrade. `player.ammoReserveMax` is the held weapon's limit, and the example's charge bar fills against it. For a priced item, `player.action` and `player.trade` give its name, price and resource.
- [ ] A pickup, a drop, a trade and a mode change each send the rows of the slots they touch and no other. A switch-speed, attack-speed or level-gravity change sends no weapon row, and a changed quick-melee weapon sends only its own. Carrying 63 other weapons adds nothing to a pickup's update.
- [ ] After each of those, after a pickup and a mode change on one tick, and after a pickup while a switch-speed change waits its turn (P8), a lost and resent update, a same-name weapon replacing another in its slot, and a demotion and return, the client's installed tuning equals the host's. An update to one weapon neither cancels nor retimes a switch or shot on another.
- [ ] An update that fails to decode, or arrives with nothing installed, leaves the client predicting nothing, as a malformed payload does today.
- [ ] Peers on the previous wire or snapshot version are refused, as today, and a tuning message from the previous epoch is rejected on decode.

**Capacity**
- [ ] A stress fixture with 1,000 placed items and four players: the touch pass allocates nothing for items no player overlaps. Its time per tick is reported.
- [ ] Reported: time per tick to refill with four players and 200 enemies carrying a refilling resource, spending every tick.
- [ ] Reported, for a client carrying 10 and 64 weapons: bytes of the first tuning send, of a pickup's update, and per second under a switch speed that changes every tick; and the host's time per frame to find changed tuning.

### Manual
- [ ] Dev map with a medkit, shells, plasma, armor, cash, a key that opens an ambush, a shelf with one item the player can afford and one they cannot, a vending machine, a paid door, a shop counter with a menu, a triggered `item_spawn` and three weapons in a pile: automatic items feel immediate, and the prompt follows the look between the three weapons.
- [ ] Two machines at 150 ms RTT, at the first playable co-op slice: prompts match what presses take, a guest buys from the shop menu, `per_player` weapons vanish only for their taker, and pickup sounds are heard by both. Settings and observations recorded.
- [ ] `docs/` carries recipes for hold-to-trade, for each way back in the example, for a weapon with a battery of its own, for a shop shelf, for a vending machine, for a paid door that stays open for the run and one that sells again at each level load, for weapons that restock and weapons each player finds once, for a shop menu, for an upgrade whose price rises, and for both ways to save: retry freely, and no way back.
- [ ] `docs/` has a section on what quitting keeps, for an author designing a level:
  - Continue loads the level fresh. Doors, triggers, enemies and slots with no `persist` start over. What the player held at the save does not, nor do the points a save remembers.
  - Make a key its own item. Let it raise a slot with no `persist`, or run a reaction. One that also gives cash or XP, has a price, or sits on a `keep_taken` point is remembered as taken while its slot goes back, so a level that needs it cannot be finished. `itemSpawns.keepTaken` reaches every key, and there a restart is enough: put `keep_taken "0"` on key points.
  - `restartLevel` and a level seam put doors, triggers and enemies back, but no slot. A key whose slot is already at its top stays on the floor, and its reaction does not run. Let the door follow the slot through `becomes`, or reset the slot in `levelLoad`.
  - Do not hang progress on the reaction to a remembered item or to a sale: opening the only way on, arming an exit, filling another point or starting a wave. Do not sell a slot with no `persist` unless it is meant to sell again. Raise a slot with `persist: "run"` and let `becomes` do the rest, as the vault does. A door it opens needs `auto_close_ms "0"`.
  - A trigger pays again after Continue. A once-a-run reward starts filled, with `keep_taken`, behind the door the trigger opens.
  - A reward only a reaction gives repeats after a quit, unless its item is remembered. List it in `gives`, on an item that is not a key. XP from a `pickedUp()` that names no item repeats on plain keys.
  - `keep: "run"` for dropped weapons belongs with `keepTaken`; alone, each restart can add a weapon.
  - Quitting can split a take or a sale that touches a `persist: true` world slot under `"revert"`, and a guest's under either rule.
- [ ] `docs/scripting-reference.md` describes the action key: what E does in which order, that a revive starts at key-down, and how to give `assist` its own key.
- [ ] `docs/level_design.md` and `docs/scripting-reference.md` take a reader holding only a bundle from no item to a placed one.

## Path
- Touch: `TouchSystem`, `touch_facts`, `default_touch_policy`, `press_claims`, `apply_effects`, `remove_world_item_components`, `acquire_wieldable_at` in `crates/sim`. Item choice must run before the trigger stage in `sim/tick.rs` to route the press. `permits_touch` lets an undeclared pawn touch at any health; `permits_seam_touch` beside it is the refusal to copy.
- Grants: `crates/entities/src/components/grant.rs`; `GrantOutcome` gains a no-change result. `seed_weapon_reserve` is the seeding path, `restore_carried_reserve` the restore path, for a level change and a loaded save alike, so the warning belongs to the caller.
- Counts: `AmmoReserve` grows into them. It is a string map cloned on each write; with refill each tick and a count per enemy, index by registration order, and move counts by name when a reload changes that order. `defense_layer_write_gate_tests.rs` is the source gate to copy, and `player.defense.<name>` the slot pair.
- Transactions: one function reads `when` and every amount, pays on a scratch copy, applies `gives` there, compares the result with the counts before paying, then commits both or neither. Items and shelf prices call it too. `transact` is an in-tick command: `TriggerFireContext` carries one activator, so two players on a plate are two fires on one tick, and player events run too late to stop the second. `validate_slot_value` clamps and reports success, so the give must compare for itself. `grant_health` refuses a revive only for enemies.
- Spending: `shot_resource_verdict`, `debit` and `WeaponActivationCheckpoint` (`sim/src/weapon/execution.rs`) see only the weapon. A shot without a magazine needs the carrier's count there, and a rolled-back shot must restore it and the time since the last spend. Enemies share that executor, but their weapons live outside the registry (`ai/src/weapon_controller`, `dry_run_start`). `tick_weapon_resources` keeps heat; traps already strip the resource.
- Saves and joins: `CarriedState`, `save_files/loadout.rs`, `loadout_wire.rs`. The join path drops any pool no weapon spends; it must keep every registered resource. Old saves' ammo names match no handle and are dropped with a warning.
- Reading: `ResourceHud`, `WeaponSlotProjection`, `ResourceSlotProjection`, `timed_slot_targets.rs` and `client_pull_presentation` each have a cell branch to retire. `player.weaponResource` is also listed in `script-compiler/src/light_membership.rs`.
- `in-progress/E16--melee` refuses `quickMelee` on a weapon with an `ammo` resource. Only a reload cannot run on that slot, so that becomes `ammo` with a `magazine`, and a weapon that used a `cell` still loads. Its quick-melee weapon sits outside the wieldable slots, but `Inventory::carries` and `carried` include it, so the slot limit, `ifOwned`, `weaponSlots`, trades and drops read `wieldables`. Its volume index serves splash and sweeps, not pickups. A drop also cuts a quick swing in flight (`cut_quick_melee`), and a trade must do the same. Melee is due to land first: re-read this brief's touch, drop and spending seams against it. `in-progress/E25--seamless-seam` saves a seam from what it reads at harvest, where takes and drops must be read too, and `TouchSystem` skips a level held still for the swap. `drafts/E21--observed-weapon-glow` plans to send cell charge to observers; that becomes the count's fraction. Whichever lands second adapts.
- Expressions over the taker: `PlayerConditionScope`. Handles and binding names: `defineDefenseLayer`. Builder namespace: `activation`.
- Slots: raise `WIELDABLE_SLOT_CAPACITY` to 64 and keep the fixed arrays; the authored limit is a check at acquisition. Three things stop the build, in `research.md` §Slot ceiling: serde's array support, derived `Default` on two slot arrays, and `VaultSparedCharges`. The runspec's `SELECTABLE_SLOTS` follows the constant and must stay at ten. The constant's comment ties it to the number row, and that tie ends here.
- `defineReaction` needs an overload pair for `ItemTakenParams`, as each other event source has.
- Tuning: `SentTuning`, `tuning_payload_for_pawn` and `host_resend_changed_tuning` on the host, `replace_client_tuning` on the client. Control is reliable and ordered, so an update always follows its whole. The host now clones and compares every row for every client each frame; at 64 rows, detect changes without building the payload.
- Trading: `trade_wieldable` follows `drop` through input, the wire command and the tick.
- Action key: `ActivatorResolver::input_down` is where the choice commits; `HeldInput` already stops a hold partner firing. `binding_table::conflicts` gains one exemption, a press `assist` with any command that is not press-only. `Command::default_activator` gives `assist` its hold today. The resolver needs one fact each frame, whether `assist_candidate` finds someone, which hosts and predicting clients both have; `set_hold_timing_scale` is the precedent for pushing it in.
- `drafts/ui-timed-reactions` has a row where the host's button writes a shared slot in a level; it becomes a player request.
- `drafts/input-contextual-priority` shares that commit point and plans the same default. At promotion it keeps its engine priorities, drops the change of default to `press`, which lands here, and reconciles `input.resolves` with `player.action.kind`.
- Takes and drops: the run save in `coop--character-and-run-saves`; the ledger document already allows named sections and readers skip unknown ones. `save_on_frontend_entry`, a join and a clean exit call `save_world_and_character`, which already collects the run's live state and does not write it. `end_run_at_frontend` leaves seat 0 what it carries; under `"revert"` it must reload the character's file instead, or the next save writes the reverted gear back. `saveRun()` and a quit must keep the level record already written, its seam mark and pose included; no form of `RunCheckpoint` does that yet. Continue saves the run before its level is installed, as `drain_level_requests` unloads, saves, then loads. That save must write the loaded record back, not read the level, and the points and weapons are placed from the record at install. Dropped weapons join `harvest_bound_pawns`, which reads gear before an unload and at a mid-level save. A malformed section fails the whole run file, so drop bad entries after it parses. A mod with no `saves` block keeps its run active at the menu, where an exit and a join save again with no level of the run to read. A checkpoint writes the run first and skips the character if that fails (`save_points.rs`); the quit routes need the same order.
- UI expressions: crossings already evaluate a Bool expression over live slots on every machine, clients included. The UI crate resolves predicates from a snapshot, so evaluate beside that snapshot, once a frame, and hand the tree the result, a number for a `bind` included. A crossing's scope refuses per-player store slots and reads an absent number as 0, so this needs a scope of its own.
- Asks: `App::fire_focused_button_activation` is where a press becomes a reaction, and `ui_dispatch_context` gives it no subject. On the host and in single player the ask joins the same queue a guest's arrives in, so there is one path. `ClientMessage` on the Input channel is reliable, ordered, and framed with the participation epoch, which already drops one from an earlier level. The player-event pass returns early when a mod has no player events. A leaving guest's character is harvested before the frame's ticks (`answer_final_character_requests`).
- What a button may run: `SystemReactionKind::class` sorts every system step, and entity steps are the rest; of those, only light, fog and emitter writes present. `player_events/validate.rs` already walks `fire` and `on_complete` targets for the same kind of check. `HostConsequence` holds the allowed level and save verbs beside sentiment and friendly fire, so the class alone cannot decide. `onCommit` is an argument of `showDialog`, not of a button. `apply_pending_slider_writes` and `commit_text_entry_field` write their slot with no reaction, so the shared-slot refusal belongs beside each write. Run the check on the manifest before anything commits, over every mod reaction whatever its `levels`: `run_mod_init` already stops boot, a staged reload already rejects whole, and the headless driver shares that path.
- A guest's menu: `PresentationCommand` rides an unreliable channel, so `openMenu` needs `ServerMessage`. `player_events/validate.rs` refuses it today as machine-local. `ModalStack::push_named` always pushes, and `clear_frontend_menu_for_host_level` clears a following client's menus only when the frontend menu is up. `seam_level_change.rs` leaves pushed trees alone, and `seam_activation_clears_no_pushed_tree` pins it for the pause menu, so a pushed tree must know that an event opened it.
- Maximum health: `sim/defense_parameters.rs` is the evaluator to join. `respawn.rs`, `check_join_loadout` and `HealthComponent::from_descriptor` each read the descriptor's number today, before any per-player value is at hand. `install_descriptor_player_health_range` also fixes the reading's range from it, and that range is in the replicated schema, so the range must stop depending on it.
- `inside`: `session/occupancy_families.rs` writes the two counts after the trigger stage, too late for a trigger's own `transact`. Read it live from `TriggerOccupants`, through the one pawn-to-value lookup that conditions, `byPlayer` and owner-private replication share (`scripting.md` §5, Per-player engine slots), and store no copy. Seams keep a set of their own (`seam_stage.rs`), and triggers are counted and fired one by one, so settle every membership before any fires. A family exists only for a tag its collectors see, and `mod_scope_references` and the level's collector must learn to read transactions and player-event conditions.
- Dev weapons with starting reserves of 400 and 600 need a `max`. `amount` is a hidden method, as `byPlayer` is on a state ref and `current` on a layer handle, in both prelude files. A weapon handle is a plain descriptor and takes none.
- Points: `SpawnerComponent`, `resolve_spawners_for_level`, `resolved_spawner_mesh_models` (models must preload), `TriggerCommand::Fire`.
- Events: `PlayerEventTrigger` and `player_events/assist_sources.rs`, for `pickedUp` and `shotFired`.
- Per-player disappearance: `exclude_entity_for_client` sends no removal, so a client that already has the item keeps drawing it. Per-player points need a removal record. The host's own view needs its own hiding.
- Dropped weapons: every drop and trade passes one place that can count them; the order is by drop, not by entity age. `"dropper"` uses the per-player removal above. Restoring one places it at its saved spot, not through `resolve_drop_position`, whose search starts from a carrier. The guard against retaking is the occupant set seeded at the drop, which a level load clears.
- Shape chosen: declared gives with a derived refusal. Strongest rival for items: `definePickup` with `when`/`do` rows, as impact policies have; more general, but every medkit would restate the full-health check. For purchases: a spend step around a list of steps, which cannot tell whether they would help.
- The slot ceiling and tuning updates touch no item code, so they can be built alongside.
- `research.md` §What the docs must say lists each `context/lib/` section promotion changes. The roadmap's "Mod-declared player commands" binds keys to the same handles.
- First slice: single player, a medkit and shells through `item_spawn`, refused when useless. It falsifies the one-function grant seam everything else rests on. Second: the plasma rifle in a player's and an enemy's hands, which falsifies spending the carrier's count through the shared executor.
- Split first, own commit: `sim/touch.rs` (mostly tests) and `sim/tick.rs`.

## Boundary inventory
| Name | Rust | Wire | TS / Luau | FGD KVP |
|---|---|---|---|---|
| Item block | `TouchableDescriptor` | descriptor data | `touchable`: `mode`, `radius`, `label`, `gives`, `takeWhen`, `ifOwned`, `credits`, `sound`, `dropped` | n/a |
| Gives | closed enum | `kind`: `"health"`, `"resource"`, `"layer"`, `"weapon"`, `"slot"` | `.amount(n)` on a resource, a layer, a number slot and `player.health`; a weapon handle by itself | n/a |
| Who is credited | closed enum | `"taker"`, `"everyone"` | same | n/a |
| Resource, up to 256 | registered name, `max`, `refill` | name string | `defineResource`; `resources` in `defineMod`; `refill`: `perSecond`, `delayMs` | n/a |
| Resource readings | owner-private slot pair | `player.resource.<name>`, `player.resource.<name>.max` | `handle.current`, `handle.max` | n/a |
| Resource verbs | grant and take on the count | `"grantResource"`, `"takeResource"` | `grantResource(resource, amount)`, `takeResource(resource, amount)`, wherever `grantAmmo` was | n/a |
| Transaction, up to 256 | registered name, `TransactionDescriptor` | name string, §Wire format | `defineTransaction`: `cost`, `gives`, `when`, `credits`; `transactions` in `defineMod` | n/a |
| Cost | closed enum | `kind`: `"resource"`, `"slot"` | `.amount(n)` on a resource or a number slot | n/a |
| Transaction verb | in-tick command | `"transact"` | `transact(transaction)` on `on.activators`, `on.player` | n/a |
| Transaction events | `PlayerEventTrigger` variants | `"transacted"`, `"refused"` | `transacted(transaction?)`, `refused(transaction or item?)` | n/a |
| Weapon ammo | optional block on the weapon descriptor | tuning row | `ammo`: `resource`, `magazine`, `costPerShot`, `reserve`, `reloadMs`, `reloadStyle` | n/a |
| Weapon heat | optional block on the weapon descriptor | tuning row | `heat`: `perShot`, `overheatAt`, `coolPerSecond`, `coolDelayMs`, `overheatBehavior` | n/a |
| Held weapon's feed | enum slot | published locally, as `player.weaponResource` was | `player.weaponFeed`: `"none"`, `"magazine"`, `"direct"`, `"heat"` | n/a |
| Held weapon's limit | owner-private slot | `player.ammoReserveMax` | same | n/a |
| Ammo glow | glow driver | descriptor data | `glow.byAmmo({ empty, full })` | n/a |
| Dropped weapons | mod defaults struct, and an optional block on the item | n/a | `droppedWieldables: { max, visibleTo, despawnMs, keep }` in `defineMod`; `touchable.dropped`: the same but `max`. `visibleTo`: `"everyone"`, `"dropper"`; `keep`: `"never"`, `"level"`, `"run"` | n/a |
| Weapon slots | fields on the inventory descriptor | tuning rows by slot, §Wire format | `inventory.slots`, `inventory.whenFull`: `"leave"`, `"trade"` | n/a |
| Trade command | `Command`, `Action` variants | §Wire format | `"trade_wieldable"` | n/a |
| Shot event | `PlayerEventTrigger` variant | `"shotFired"` | `shotFired(weapon?)` | n/a |
| Item point defaults | mod defaults struct | n/a | `itemSpawns: { respawnMs, perPlayer, keepTaken }` in `defineMod` | n/a |
| Pickup event | `PlayerEventTrigger` variant | `"pickedUp"` | `pickedUp(item?)` | n/a |
| Action prompt | optional facts on the recipient's own pawn record | §Wire format | `player.action.kind`: `"none"`, `"item"`, `"use"`; `.item`, `.label`, `.trades`, `.price`, `.priceResource` | n/a |
| Trade prompt | same facts | §Wire format | `player.trade.available`, `.label`, `.price`, `.priceResource` | n/a |
| Slot readings | owner-private slot pair | `player.weaponSlots.current`, `.max` | same | n/a |
| UI value | Number expression beside a slot bind | descriptor data | a `RuntimeValue` in `Text` `bind`, `Bar` `bind` and `max` | n/a |
| UI condition | Bool expression beside `Predicate` | descriptor data | a `BoolRef` in `visibleWhen`, `selected`, `checked`, `valueText[].when`, a `Predicate` `bind`, and `disabled` | n/a |
| Quit rule | field on the saves block | n/a | `saves`: `onQuit` (`"keep"`, `"revert"`), `characterSlots`, `runSlots`, all optional | n/a |
| Save verb | host consequence | `"saveRun"` | `saveRun()` in `postretro/ui`, beside `checkpoint` | n/a |
| Player request, up to 256 | registered name | name string, §Wire format | `definePlayerRequest`; `playerRequests` in `defineMod` | n/a |
| Asking | marked with its kind | §Wire format | a transaction or request handle in `onPress`, and in `fire(handle)`; a bare string still names a reaction | n/a |
| Request event | `PlayerEventTrigger` variant | `"requested"` | `requested(request, { when? })` | n/a |
| Menu for a player | `openMenu`, `showDialog` with an audience | §Wire format | `openMenu(tree, { audience? })`, `showDialog(tree, onCommit?, { audience? })`: a subject token or `"everyone"` | n/a |
| Player in a trigger | owner-private Bool beside the occupancy family | `occupancy.<tag>.inside` | `occupancy.tag(tag).inside` | n/a |
| Maximum health | literal or expression on the health descriptor | `player.maxHealth`, as today | `health.max` | n/a |
| Revive prompt | the machine's own assist candidate | not sent | `player.assistAvailable` | n/a |
| Item taken event | taker as activators, and the point | not replicated | `ItemTakenParams`: `on.activators`, `on.itemSpawn` with `fire()`; `itemEvents` on `LevelManifest` | n/a |
| Item point | point component | not replicated | `getMapEntities("itemSpawn")`: `fire()`, `on("taken", fire)` | `item_spawn`: `item`, `start_empty` (0/1), `respawn_ms` (blank inherits, 0 never), `per_player` (blank inherits, 0/1), `keep_taken` (blank inherits, 0/1), `price` (blank is free), `price_resource`, `on_taken` |

## Wire format
Every message is bitcode, which fixes integer width, lengths and byte order. Tuning is the exception: JSON the net crate carries as opaque bytes. Snapshot, command and tuning layouts change, so `SNAPSHOT_VERSION`, `WIRE_VERSION` and the tuning epoch all advance.
- **Action prompt:** an optional struct on the recipient's own pawn record, in both `FullBaseline` and `Delta`, as `WireAssistFacts` is. Fields in order: `use_item: Option<NetworkId>`, `use_trades: bool`, `price: Option<(resource index u16, amount u32)>`, `world_use: bool`, `trade_item: Option<NetworkId>`, `trade_price` as `price`. Resource indices follow registration order. Absent means no prompt of any kind. On any other record, or with a resource index out of range, it is invalid.
- **Trade press:** `trade_pressed: bool` on the movement command, directly after the drop press.
- **Ask:** a new last variant of `ClientMessage`, holding a kind, an enum of `Transaction` then `Request`, and a name as a string. A name the host does not know, or that no button or text entry names, is dropped with a warning, so the two machines need not agree on order and the mod digest is untouched. The host keeps 64 unhandled asks per player and drops the rest with one warning.
- **Open menu:** a new last variant of `ServerMessage`, holding the tree's name as a string and `on_commit: Option<String>`. It is framed with the participation epoch, so one from an earlier level is dropped. A name the client does not have warns and opens nothing.
- **Level change:** `Relevel` gains `through_seam: bool`, last, so a guest knows which menus to close. The one a joiner gets first says false.
- **Resource counts:** owner-private state slots, two per registered resource, sent as the defense layer pairs are. The cell slots leave the list, and `WireQuickMelee` loses its `cell`: a quick-melee weapon that spends a count reads its player's own.
- **Tuning:** the existing `Tuning` Control message, so no message is added. Its JSON leads with `epoch`, then is either the whole payload or an update. An update holds only changed parts: `movement`, `environment`, life-state names, profiles and revision together, `weapon_switch_speed`, `weapon_attack_speed` on the switch speed's clock, `quick_melee`, one row, where null means none, and `rows`, a list of slot index and row, where a null row empties the slot. An absent part is unchanged. A weapon row's `resource` union becomes optional `ammo` and `heat`, at most one present. The spawn slot travels only in the whole.
- **Per-player removal:** the existing `Despawn` record, sent to one recipient and resent until acked. The entity stays live for everyone else.
- **Takes and drops (save, not wire):** a named section of the run's ledger document, a list of maps by catalog id. Each map lists the emptied points a save remembers, but for one whose enemy has been put down, by item name and authored position, so an edit elsewhere in the map disturbs no record. An entry holds its takers when the point hands out one each, and none otherwise. A taker is an enum with one variant today, a character id, the host's selected one included. Each map also lists its dropped weapons, oldest first, but for those with `keep: "never"`: item name, position, facing, magazine, mode, and the dropper when only they may see it. A weapon only its dropper may see is not saved when that player has no character. A level start of the run, other than Continue's first, removes that map's points that are not `keep_taken` and its weapons that are not `keep: "run"`. A missing section means nothing was taken or dropped. An entry matching no point, or naming no registered weapon, is dropped.

## Open questions
- The purchase, asking, menu and dropped-weapon names in Boundary inventory, the first three tentatively approved by the owner, to confirm at sign-off. Rivals in `research.md` §Transactions, §Asking from a menu and §Dropped weapons. — owner — **blocks build**
- How `sound` reaches other peers: an observer cue or the despawn record — **delegated**.
