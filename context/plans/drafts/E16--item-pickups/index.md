# E16--item-pickups

Brief · resumable · Epic 16 · reads: `context/lib/entity_model.md` §2, §4, §7 · `context/lib/scripting.md` §1, §2, §11, §12 · `context/lib/networking.md` §Current contract, §What gates, and what replicates instead, §Version gates · `context/lib/build_pipeline.md` §Custom FGD · `context/lib/input.md` §2 · design intent `context/research/weapon-model.md` §2, §7, `context/research/combat-events.md` §2 · builds on `done/E16--wieldable-pickup-drop`, `done/E16--resource-grant-chokepoint`, `done/E16--per-player-currency`, `done/heat-cell-resources-contract.md` · read at 1d4dc590 · evidence: `research.md`

## Problem
Requested capability (owner): mappers place items, or points where items appear, and players pick them up. The author of each item chooses whether walking over it or pressing `use` takes it. Weapons already do this. Nothing else can: a touch has one effect, taking a weapon into a slot, so health, ammo, armor, cash and keys need a trigger brush, and no spawner can create an item. The rules around a pickup are also missing. A grant cannot say it changed nothing, ammo has no limit, charge that refills is locked inside one gun, nothing can charge a player and refuse one who cannot pay, no prompt reaches the screen, and a taken item never returns. A shop menu cannot sell either: a button press names no player and never leaves the machine it was pressed on. The key that takes a weapon also revives a teammate, but only after a hold, so the two cannot be told apart by what is in front of the player. Pickups also strain what holds them: a player carries ten weapons by a fixed engine constant, and each one picked up resends every weapon's stats to that client. When done, everything carried by count (ammo, charge, cash, scrap) is one kind of thing with a limit, and an item is one descriptor saying what it gives and how it is taken. A button asks, and the host decides, for every player alike. A mapper places it with one stock entity and no FGD work. The engine supplies the rules players expect and an author can override each one. Whether and when a taken item comes back is the author's rule: a timer, a kill count, shots fired, a level reload, or anything else a script can count.

## Decisions
Marked (owner): decided by the owner in session, 2026-12-26 and 27, or a recommendation the owner accepted then. The rest are the drafter's, for the owner's sign-off.

**Scope**
- **Items, resources, the slot ceiling and tuning updates ship as one brief** (owner). Pickups are what fill slots, move counts and cause resends, so they are the consumer that proves each.

**What an item is**
- **Items extend `components.touchable`; there is no second pickup system.** `done/E16--wieldable-pickup-drop` split a touch into facts, policy and effects so that later effects join it. A weapon in the world still is a weapon instance.
- **`gives` is a closed list of engine grants:** health, a resource, a defense layer, a weapon, or a number slot that has a `range`. Closed, because the engine must know beforehand whether a give would change anything; a reaction body cannot answer that. Anything else hangs off the `pickedUp` event. An entry is written `shells.amount(8)`: the thing itself says how much of it, and the list it stands in says whether it is given or paid. `amount` takes a literal or a Number expression over the taker. Resources, layers, number slots and `player.health` have it.
- **An item that would change nothing stays.** It is taken when any give would change the taker, and then every give applies in list order, clamped, and the whole item is used up. A touchable with neither `gives` nor `weapon` (a key, a power-up) is always taken. `takeWhen`, a Bool over the taker read as a player-event condition reads it, replaces the rule. It cannot put a weapon into full slots, but it may let a player take a second copy of one they own when `ifOwned` is absent.
- **One function answers "would this change anything" and applies the change**, for grants from items, reactions and policies alike. Prompt, refusal and grant then cannot disagree.
- **A weapon the player already owns is left, unless `ifOwned` lists what it gives instead.** That list follows the rules for `gives`.
- **A weapon is listed by itself, as in a loadout: `gives: [shotgun]`** gives a fresh one into a free slot, or its `ifOwned` list to a player who has one. It never trades: with slots full, that part changes nothing. **A slot's amount raises it up to the top of its range**, a player's own or a global one, so an item or a purchase can raise a stat and be refused at its ceiling. A shared slot is raised once, whoever is credited. `ifOwned` cannot list a weapon, so none gives itself.
- **`inventory.slots` is authored on the player descriptor: how many weapons a player carries, default 10**, the classic boomer-shooter loadout (owner). An author may set 1 to 64, as a number or an expression over the player, so a backpack upgrade can add slots (owner). Fewer slots later drop nothing. It counts wieldables, and a weapon is the only kind today. Number keys reach the first ten and the existing next/previous commands reach the rest. 64 is the engine's fixed ceiling, raised from ten so that no author meets it by accident; `research.md` §Slot ceiling has the cost.
- **`inventory.whenFull` is the author's rule for a `press` weapon when every slot is full:** `"leave"` (default), where `use` does not take it, or `"trade"`, where `use` trades it for the weapon in hand (owner). An `auto` weapon always stays. A held weapon the player could not drop is never traded.
- **`trade_wieldable` is a new input command that trades on its own press, under either rule.** It is unbound by default, as `select_attack_mode_1` is. With a free slot it takes the weapon without giving one up. It takes only weapons, `auto` ones included when slots are full (owner). It is relevant when any registered weapon has a `touchable`. Holding a key to trade is then a binding, not engine behavior (owner): the recipe in Scripting surface puts it on a one-second hold of the action key.

**Resources**
- **A resource is a limited count that a player or an enemy carries** (owner), declared with `defineResource({ max, refill })` and registered in `defineMod({ resources })`. Ammo, charge, cash and scrap are all resources. Weapons, grants, items and the HUD take the handle, and bare ammo strings retire in the same change (`scripting.md` §1, Handles over strings).
- **Every resource has a limit: `max`, default 250** (owner). There is no unlimited setting; an author who wants more writes a larger number, up to 16,777,216, the most an engine number counts exactly. A mod registers up to 256 resources (owner). `max` is a literal or an expression, as a layer's capacity is, so stats and upgrades move it during play (owner), for each player apart. `refill`'s two values take expressions too. This reverses the grant brief's "no cap", which waited for this authoring home.
- **The engine owns every count, and only granting, taking, spending and refilling change it.** Reactions and policies get `grantResource` and `takeResource`; nothing sets a count outright. Counts are not store slots, where a range is optional and each writer must apply it for itself.
- **Cash is a resource, and this moves a line the project drew** (owner). `combat-events.md` §2 has resources engine-owned and currencies mod-owned, and both earlier grant briefs rest on it. The line becomes the limit: the engine holds any count that has one, whatever a mod calls it. Progress such as XP stays in mod store slots, and one with a `range` can be given and spent too.
- **Nothing puts a count above its limit:** no item, reaction, impact grant, refill, starting loadout, restored save or joining player. A loadout, save or joiner above it is lowered to it with a warning, as a joiner's magazines and health already are. A `max` that drops during play takes nothing away, but nothing enters until the count is below it. Weapons are kinder: a save holding more than `slots` keeps them all.
- **Maximum health may be an expression too** (owner), `health.max`, by the rules a layer's capacity follows, on players and enemies. A rise heals nobody. A drop lowers health to the new maximum, as a layer is lowered to its capacity; that is not damage and never kills, because a maximum is held at 1 or more. Spawn, respawn, restore and join each use the value for that player.
- **`refill: { perSecond, delayMs }` makes a resource refill itself**, once `delayMs` has passed since its carrier last spent any. It refills whatever weapon is in hand, and a player who has never held a count of it starts full. Counts are whole; the engine keeps the fraction.
- **A weapon's `resource` block becomes `ammo` or `heat`, and `cell` retires** (owner). `ammo` names a resource. With a `magazine` it reloads from the count; without one every shot spends the count directly, which with `refill` is what a cell was. Heat stays in the weapon, because nobody carries it. A weapon spends at most one of the two, as today.
- **Charge is therefore the carrier's, not the gun's** (owner). Two weapons on one resource drain one count, and a dropped weapon takes none with it. An author who wants separate batteries declares separate resources. This diverges from the heat and cell contract, which kept charge per weapon, out of pickups and out of saves; it now saves and travels as ammo does.
- **An enemy carries its own count of each resource it spends without a magazine,** full at spawn, refilled by the same rule. A magazine is an enemy's whole supply, as today (owner). Where `max` or `refill` reads a per-player value, an enemy reads that slot's declared default.

**Transactions**
- **A transaction says what a player pays and what they get** (owner): `defineTransaction({ cost?, gives, when?, credits? })`, registered in `defineMod({ transactions })`, up to 256. It is data, so one definition serves a menu button, a vending machine and a paid door. It covers crafting, upgrades and selling back, and no `cost` means free (owner).
- **`cost` lists what is paid, in the same amounts:** resources and number slots with a `range`. A player who cannot pay all of it pays none (owner). A slot is never spent below the bottom of its range. A shared slot is a team's pool or a limited stock. An amount may be an expression over the payer, so a price can follow a stat; a fraction rounds up for a resource.
- **`gives` is the list items use, by the rule items use.** A sale that would change nothing is refused; one where any part would help goes through, and every part applies as far as it can (owner). A part helps when a credited player ends with more of it than before they paid, so paying 20 shells to get 8 is refused. Full shells cannot be bought on their own, and a player desperate for the armor in a bundle can have it at full health. `credits: "everyone"` supplies the team on one player's money, as on an item.
- **A slot in `cost` or `gives` must be a number the script may write, with a `range`, and either per-player or `network: "shared"`.** A global slot that is not shared is a separate copy on each machine, so a guest would see the wrong stock.
- **`when` is a Bool over the payer, read on the host with the cost.** A player who could not take an item cannot buy: one whose life state forbids touch, or at zero health with no life states, so a menu left open sells no health to the dead.
- **`transact(transaction)` on `on.activators` and `on.player` runs it**, for each player apart and at once, so the second player on a paid door's plate finds it sold. A button asks for one, below.
- **What follows a purchase hangs off `transacted(transaction?)`, a player event**, as `pickedUp` does for items, so a level script can open its own door. `gives` cannot be empty: an effect with nothing to hand over raises a slot, and that slot is how the engine knows it is sold. A running tally, such as one that raises a price, belongs in `transacted`; in `gives` it would always count as a change, and a full player would pay for nothing.
- **`refused(what?)` is the matching event**, for a transaction or a priced item that sold nothing, so one line gives a whole game its buzzer. A purchase tried from a player-event reaction reports in the next tick's pass, so a reaction that tries again cannot trap the tick.

**Taking**
- **An `auto` item is checked every tick of overlap, not once on entry.** A player hurt while standing on a medkit gets it. This diverges from the earlier edge rule, whose purpose was to stop a dropped weapon returning at once. That guard stays: whoever overlaps a dropped item must leave before `auto` takes it.
- **`press` picks one item: the one nearest the player's line of sight** among those in reach that the player would take. Nearest-to-body cannot choose from a pile. A free item the player would not take never blocks another.
- **E is the action key: what a press does depends on what is in front of the player** (owner), and it does one thing. The first that applies wins: revive a teammate; take, buy or swap for an item; work a use trigger or seam. Today one press takes an item and works the trigger and the seam. Under `whenFull: "trade"`, a press that would only trade, priced or not, yields to a trigger or seam in reach, so a gun lying at a switch cannot block it. `trade_wieldable` never works triggers or seams.
- **Revive is chosen the moment the key goes down, not after a hold.** `assist` and `use` both default to `press` on E and gamepad west. Where `assist` is a press that shares its key and a teammate is in reach to revive, the key revives until released and its other bindings stay quiet, a hold among them. With nobody to revive, those bindings act as if `assist` were not there. The machine with the key decides, because it already predicts who can be revived. This replaces the revive brief's hold, as that brief planned.
- **`assist` stays its own command.** On a key of its own it is a held level, as today: holding it while running to a teammate starts the revive on arrival. An author who binds it as a `hold` keeps the shared-key rule (`input.md` §2). It may share a key with any command that can share one, so a game with `reload` on gamepad west keeps its revive there.
- **Radius defaults to 1 metre.** The current default of 40 is wrong for a world measured in metres.

**Placing**
- **`item_spawn` is a stock point entity naming an item, and it owns how that place hands the item out** (owner): when it appears, whether it returns, and how many players may take it. It holds the item from level start, or waits empty for the `fire` command triggers already send. A fire while its item is still there does nothing, so one point never piles up items. `entity_spawner` stays for enemies.
- **Placing by classname still works, and behaves as an `item_spawn` that starts filled.** It reads the same keys.
- **`per_player` on the point lets every player take the item once.** It disappears only for those who have. Off by default: the first player to reach it takes it (owner). Each taker of a weapon gets a fresh instance, a named divergence from the earlier brief's rule that an item goes to one player at most; that rule holds for every instance. Takers are remembered by character, so leaving and rejoining does not earn a second (owner). A player who joined with no character is remembered only while their seat is held.
- **`price` and `price_resource` on the point sell the item**, settled by the same function as a transaction. There `takeWhen` only narrows the rule, as `when` does, so it never sells what would change nothing. An item with no gives, such as a key, always sells, and its author guards it with `takeWhen`. Taking it pays, all or nothing. A price belongs to the place, so one shotgun can be free in one level and sold in the next, and a bought gun that is dropped costs nothing to pick up. A priced item is always taken by a press, whatever its `mode`.
- **An item for sale prompts even when the player cannot have it, so the UI can show that** (owner). It counts only while the player looks at it, meaning the line of sight passes within its radius, so a shelf behind them never takes the press from a switch. It is chosen by look alone: a player looking at a gun they cannot afford is never sold the medkit beside it. A press on it then does nothing and costs nothing. A free item the player would not take stays unprompted.
- **A dropped weapon belongs to no point.** One player takes it, and it never returns.
- **A level holds at most 64 dropped weapons; one more removes the one dropped longest ago** (owner). `defineMod({ droppedWieldables: { max } })` sets 1 to 1,024, named for the layer it governs (`weapon-model.md` §7). Without a limit, a returning weapon could be taken and dropped until the floor is full. Weapons still at their point do not count, and neither does a living enemy that was put down.
- **A point reports a take:** `on_taken` names a reaction in the map, and `getMapEntities("itemSpawn")` members have `on("taken", …)` and `fire()`, as triggers and spawners do. The reaction sees the taker as `on.activators` and the point as `on.itemSpawn`, whose `fire()` fills it again (owner). Taking a key can spring an ambush.
- **Maps say where and how often; descriptors say what** (`entity_model.md` §4). Amount, radius, mode and `takeWhen` are never map keys, so a large medkit is its own descriptor. Timing and count per placement already are map keys on triggers, traps and spawners. On the descriptor they would make one weapon with two placements into two weapons.
- **Nothing of a taken item stays in the world:** no mesh, light or particles. A dropped weapon gets them back.

**Coming back**
- **A taken item comes back when something fills its point again, and the author picks what** (owner). `fire` is the one primitive, callable from any reaction. The point makes a fresh item each time. A fire during a timer's wait fills it now. A fire on a `per_player` point returns the item to everyone who took it. Without a rule, a taken item stays gone until the level loads again.
- **`respawn_ms` is the timer rule, built in because it is common:** the item returns that long after it is taken, per player on a `per_player` point. Blank takes the game's default and `0` means never (owner).
- **`shotFired(weapon?)` joins the player-event sources.** It fires once per shot, however many pellets, on the host. Kills, state thresholds, triggers and takes already have events; shots are the gap. With it, "back after N kills", "after N rounds" and "after a wave" are each a counter slot, a crossing and a `fire`.
- **`keep_taken` on the point makes a take outlast the level load:** the point is still empty when the level loads again. It lives in the run, as a `persist: "run"` slot does. **A take and everything it did are saved or lost together** (owner, that quitting must not repeat a take), whether it gave cash, set a run slot or raised a skill. A kept weapon that is then dropped or traded is gone at the next load, because dropped weapons are not remembered. A `respawn_ms` wait starts over at the load. Off by default, because every other part of a map loads fresh and a level replayed from a hub would otherwise be bare.
- **What quitting does to a run is the author's choice** (owner): `defineMod({ saves: { onQuit } })`. `"keep"` (default) saves the run as it stands beside the character, so nothing can be undone by quitting, as a souls-like wants. `"revert"` saves neither: Continue finds both as they were at the last save, so a player may retry freely, as in Quake. `characterSlots` and `runSlots` become optional, and a block that gives neither keeps the one automatic character and run. Quitting means the menu, joining another game and a clean exit. Either way Continue arrives at the level and checkpoint last reached, a crash or killed process goes back to the last save, and a guest's own character saves as today. Today the character saves and the run does not, which is the one mix that can split a take from its effects. A purchase whose cost and gives are saved in different places, such as a price paid from a `persist: true` world slot, can still be split by quitting; the docs say to keep both in one.
- **`saveRun()` saves the run and character at any moment an author picks:** a pause-menu button, a pickup, a death. It is `checkpoint(name)` without moving where the player returns, and like it a host consequence. World slots (`persist: true`) save as today under both rules, because they are declared to outlive any run.
- **`defineMod({ itemSpawns: { respawnMs, keepTaken } })` sets both for the whole game**, and a point's own key overrides it, as `movers.autoCloseMs` and `auto_close_ms` do. A game's return policy is then one line.
- **The kept record is the first section of the roadmap's per-map record** (`networking.md` §Session-state ledger, Durable ledger), keyed by map, so that "Revisited-map state" adds enemies and doors beside it.

**Co-op**
- **`credits` on the item says who receives its gives:** `"taker"` (default), or `"everyone"`, where one take credits every player, for shared cash. Such an item is taken when it would change any player it credits, so a healthy player can pick up the team's medkit (owner). Amount expressions read each credited player. No item or transaction gives health to a player at zero health; everything else reaches them. `"everyone"` on a weapon fails load. On a `per_player` point it would pay everyone once per player, so the point warns and hands the item out once. The host decides every take.
- **The host sends each player what their `use` and their `trade_wieldable` would do**, owner-private: which item, its price and whether they can have it, or that a trigger or seam would answer. A client cannot work it out: only the host evaluates `takeWhen`, a `max` expression, trigger state and who got there first. The prompt trails by about a round trip; the take is never predicted. Revive needs nothing sent.
- **After the first send, the host resends only the parts of a pawn's tuning that changed** (owner): one weapon's row, movement, environment, life states, or the switch speed. The cost today is in `research.md` §Tuning traffic. A client still receives the whole at participation, and still predicts only with the host's numbers.

**Feedback**
- **The prompt is HUD state, not an engine widget.** `player.action.kind` says what `use` would do now: `"none"`, `"item"` or `"use"` for a trigger or seam. For an item, `.label` is its `label`, else its canonical name; `.swaps` is true when it would cost the weapon in hand; `.price` and `.priceResource` are what it costs, 0 when free. `.item` is its canonical name, so a HUD can draw one item its own way. The prompts and `player.weaponFeed` are for display: each machine holds its own player's, as with `player.weapon.current`, so no player-event condition or `when` can read them.
- **`player.assistAvailable` says a teammate is in reach to revive.** While it is true and the two share a key, `player.action.kind` reads `"none"`. A player who gave revive its own key sees both prompts.
- **The engine never tells the UI "cannot buy"; it gives the UI the numbers to work that out** (owner). `shells.current`, `shells.max`, `cash.current` and the price are all readable on every machine. A price is a constant or expression the script shares between `cost` and the UI. The host still refuses a take or purchase that fails, whatever the UI showed.
- **A UI condition can be an expression, as a crossing's can:** `read(shells.current).ge(read(shells.max))`. It may also read a per-player slot, which gives the local player's value. It works wherever a `Predicate` does, and `disabled` on a button or slider takes one too. `bind` on a `Text`, and `bind` and `max` on a `Bar`, take a Number expression, so a menu can show a price that moves. Today a UI condition compares a value only with a written number, and `disabled` is fixed when the tree is built, so no shop could grey out a full resource.
- **`player.weaponSlots.current` and `.max` read as a resource does**, so a UI can show that there is no room.
- **`player.trade` is the prompt for `trade_wieldable`**, shown only when it would give a weapon up (owner). It carries `.available`, `.label`, `.price` and `.priceResource`, so a hold never takes money unannounced. The command chooses among weapons as `use` chooses among items: looking at one the player cannot afford swaps for nothing.
- **A HUD or a condition reads any resource from its handle, `shells.current` and `shells.max`**, as it reads a defense layer. Today it sees only the held weapon's reserve.
- **For the weapon in hand, `player.weaponFeed` says which readout to show:** `"none"`, `"magazine"`, `"direct"` or `"heat"`. It replaces `player.weaponResource`. `player.ammoReserve` stays the count that weapon draws on and gains `player.ammoReserveMax`; `player.cell` and `player.cellCapacity` go.
- **`glow.byAmmo` replaces `glow.byCell`.** It follows the magazine, or the count when there is none.
- **`pickedUp(item?)` is a player-event source**, beside `assistReceived()`. It fires for the taker after the gives land, and only when something was taken. `sound` plays at the item for everyone in earshot.

**Asking from a menu**
- **A button never does the thing; it asks for it, and the host decides** (owner). The press raises an event, and the action hangs off the event. A shop menu then sells the same way in single player, on the host and for a guest.
- **A button asks for one of two things, and `onPress` takes either handle.** A transaction, for a purchase; or `definePlayerRequest()`, for anything else a player can ask for: a respawn, a vote, a ready-up. Requests are registered in `defineMod({ playerRequests })`, up to 256.
- **`fire(handle)` asks as a step**, for a button that also plays a click or closes its menu. For these two handles it is refused in anything but what a button or text entry runs: a trigger or a player event already knows its player and can act.
- **`requested(request, { when? })` is a player-event source** beside `pickedUp`, so what follows has `on.player` and every verb on it. `when` is a Bool over that player. Every `when` on a request is read before any of its reactions runs.
- **A guest can ask only for what some button or text entry names.** A door's transaction, run only by its trigger, cannot be bought from across the level.
- **`occupancy.tag(tag).inside` says whether this player is inside a trigger or seam with that tag**, beside the two counts already there. A shop's transactions test it in `when`, so a player who walked off with the menu open buys nothing. The player's own machine can read it too. It answers for the moment it is read, so a plate tagged "shop" sells on the very tick a player steps on it.
- **Asks are handled one at a time, in the next tick's player-event pass**, after that tick's triggers. Each player's keep their order, and each sees what the one before it changed, its reactions included. A dead or downed player's request is handled, so a death screen can ask to respawn; `when` refuses it where that is wrong.
- **A button whose reaction would change the game is refused** (owner), with an error naming the button and the step, `fire` targets included. It may present, lights and fog included, change its own screen, write a slot that is not shared, run game-flow, session and save verbs, and ask. Today any other step runs. A press names no player, so on a host "give 8 shells" reaches everyone; for a guest it does nothing, or moves a door on their screen alone. An author testing alone sees neither. This covers a text entry's `onCommit` too.
- **The author hears about it at boot or hot reload, before anyone presses the button** (owner). In a debug engine, which is what the SDK runs, the start script fails: boot stops, as for any bad start script, and a hot reload is rejected while the last good version keeps running. One run names every bad button. A level script's buttons are checked as its level loads, with an error, and do nothing when pressed. A release engine logs the error and leaves that button dead, so a player's game goes on. `fire` of a transaction or request where it is not allowed is reported the same way.
- **A shared slot is the host's.** A button may set one at the frontend, where it is a game option. In a level that press is refused on every machine, the host's included, and the button asks instead. Boot cannot tell where a mod's menu will be shown, so there the press is what reports it; a level script's own menu is caught as the level loads.
- **`openMenu` and `showDialog` take an `audience`, so a menu opens for the player an event is about.** In a trigger or player event the default is the players who set it off, as `flashScreen`'s is. Today it opens on the host's screen whoever pressed, so a guest could never open a shop. Unlike a flash, it is never lost on the way. A menu already open for that player is not opened twice, and a level change closes every menu a guest has open, as it does the host's.

**Non-goals**
- Enemies dropping loot: needs its own rules for chance, scatter and cleanup. It reuses the item spawn this brief builds; roadmap entry at promotion.
- Item cards comparing stats, and per-instance rolls: augments own rolled stats. World-anchored prompts wait for those cards.
- Health above maximum: a defense layer already models a second pool.
- One weapon that both spends ammo and heats up. Separate blocks leave room for it; the shot gate, HUD and client prediction each assume one today.
- Enemies that reload, or collect items: nothing in an enemy's behavior looks for either.
- Saving a level mid-fight, with enemies and doors where they stood: `saveRun()` keeps progress, and the level loads fresh. Roadmap "Revisited-map state" owns the rest.
- Telling the UI which weapons a player owns: one with `ifOwned` sells its ammo instead, which the UI can already judge. The host refuses the rest.
- A shelf price that changes with the player: a map key is a plain number. A transaction's cost can.
- Holding a price between the look and the press: the host charges what it is when the ask arrives, and only the author's own numbers move it.
- A ready-made "unavailable" reading of a transaction: the UI compares the numbers (owner).
- Names for doors and switches in the prompt: `.label` is empty for `"use"`. A map key can add one later.
- Which of a mod's combat commands may share the action key, and author-set priorities: `drafts/input-contextual-priority` owns them. This brief takes only its revive-before-use default.
- Items settling to the floor or riding lifts: an item stays where the mapper put it, as props do.
- Remembering dead enemies, opened doors or dropped weapons across a level load: roadmap "Revisited-map state".
- Generating FGD classes from descriptors: `item_spawn` removes the need.
- Changing when a pickup switches the weapon in hand: only into empty hands, or by trading.
- A key bound to a request or a transaction, with where the player is aiming: roadmap "Mod-declared player commands", which takes the same handles. A script deciding what a press does is out too: a reaction cannot run on a client before the host answers.
- Refusing a crossing that changes the game: one over a player's own values has a button's fault, and its cure is a player event. Existing content uses crossings more widely than buttons, so it gets its own roadmap entry.
- An ask that carries a value, such as a quantity: a shop declares one transaction per choice.
- Closing a guest's menu from the host: a crossing over `inside` can close it on their own machine.

### Scripting surface
```ts
// items.ts
import { defineEntity, defineReaction, defineResource, getGameState, glow, pickedUp, players, read } from "postretro";
import type { PlayerEventParams } from "postretro";
import { flashScreen } from "postretro/ui";
import { armor } from "./defenses";
import { skills } from "./skills"; // a store with perOwner number slots `xp`, `belt` and `vigor`, each `network: "ownerPrivate"` with a range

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

// vault.ts. A vending machine, and a door that costs money. The shared slot needs `postretro mint-identity`.
import { defineStore, defineTransaction } from "postretro";
import { cash, shells } from "./items";
export const vault = defineStore("vault", { open: { type: "number", default: 0, range: [0, 1], network: "shared" } });
export const vendShells = defineTransaction({ cost: [cash.amount(50)], gives: [shells.amount(8)] });
export const openVault = defineTransaction({ cost: [cash.amount(500)], gives: [vault.open.amount(1)] });

// the shop's level script. The counter, the machine and the door's plate are triggers.
import { defineReaction, getMapEntities, players, transacted, updateState } from "postretro";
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
const forSaleAgain = defineReaction("levelLoad", updateState(vault.open, 0)); // the door is shut again too
const onEnter = (tag: string, reaction: typeof vend) =>
  getMapEntities("trigger", { tag }).map((t) => t.on("enter", [reaction]));
export function setupLevel() {
  return {
    reactions: [openShop, vend, payForVault, raiseDoor, forSaleAgain],
    triggerEvents: [...onEnter("shop", openShop), ...onEnter("vending", vend), ...onEnter("vault_plate", payForVault)],
    playerEvents: [players().on(transacted(openVault), [raiseDoor])],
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

// input.ts. Recipe: tap E to pick up, hold E for a second to trade when full.
// Beside a downed teammate, E revives and never trades.
import { configureCommand } from "postretro";
// player.ts:  components: { health: { max: read(skills.vigor).times(5).plus(100) }, inventory: { loadout: [shotgun], slots: 6, whenFull: "leave" } }
export const holdToTrade = configureCommand("trade_wieldable", {
  label: "Swap weapon",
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
- [ ] Each of these fails load naming the key path: a weapon's `resource` key, `ammo` beside `heat`, a bare-string or unregistered resource, two resources with one name, a 257th resource, `reloadMs` or `reloadStyle` without `magazine`, a literal `max` that is not a whole number from 1 to 16,777,216, a literal `refill` rate at or below zero or delay below zero, a slot in `gives` or `cost` that is not a number, has no `range`, is readonly, or is global and not shared, a weapon inside `ifOwned`, an entity in `gives` that is not a weapon, a weapon, a layer or `player.health` in `cost`, `ifOwned` without `weapon`, `gives` beside `weapon`, `credits: "everyone"` beside `weapon`, a negative or non-finite literal amount, a literal `inventory.slots` outside 1 to 64, an unknown `saves.onQuit`, a literal `health.max` below 1, two transactions or two player requests with one name, a 257th of either, a transaction with no `gives`, one count twice in a `cost`, an `onPress`, `fire`, `transact`, `transacted`, `refused` or `requested` naming one that is not registered, a `when` that is not a Bool, an unknown `whenFull`, `droppedWieldables.max` outside 1 to 1,024. So does a literal amount in `cost` that is not above zero, or not whole for a resource. A `price` that is not a whole number of at least 1, or names no registered resource, warns once naming the point, and the point stays empty: it never gives its item away.

**Taking and refusing**
- [ ] A 25-point medkit: at 100/100 it stays; at 99 it is taken and health is 100; at 50 health is 75.
- [ ] A player standing on a medkit at full health takes it on the first touch pass after being hurt, without moving.
- [ ] Two medkits entered on one tick at 90/100: one is taken, one stays.
- [ ] Shells at their limit stay. One round below, they are taken and the count equals the limit. Of two gives with only one useful, the item is taken.
- [ ] `takeWhen` false refuses a useful item; true takes a useless one, and takes a second copy of an owned weapon into a free slot. An item with neither `gives` nor `weapon` is taken once.
- [ ] A save holding more weapons than `slots` restores them all, and no weapon is acquired until one is gone.
- [ ] A player whose life state forbids touch takes nothing and has no prompt.
- [ ] With `radius` omitted, an item 2 m from the player's capsule is out of reach and one 0.5 m away is in reach.

**Resources**
- [ ] A count stops at its limit whether it grows by an item, a reaction grant, an impact grant, refill, the starting loadout, a restored save or a joiner's gear; the last three warn when they lower it. With no authored `max` it stops at 250. At 16,777,215 of 16,777,216, granting 1 fills it and granting 1 more changes nothing. Where `max` reads a per-player value, a joiner's and a restored save's count is checked against that player's own value (P7).
- [ ] A `max` expression that falls below the count takes nothing, and neither grants nor refill add until the count is under it. One that rises adds nothing by itself.
- [ ] With the example's belt upgrade raised for one of two players mid-level, that player's shell limit rises on the next tick, on the host and on their own screen, their count does not move, and the other's limit is unchanged. A pickup refused a moment before is then taken. The upgrade and its limit survive a save.
- [ ] Raising the example's `vigor` raises that player's maximum health on the next tick, on the host and on their own screen, and heals nothing; a medkit then heals up to it. Lowering it below current health lowers health to it, fires no damage or death event, and at an expression of zero or less leaves 1. They respawn, load a save and join at their own maximum (P7), and health above the maximum the level started with reads true on every screen (P17). An enemy's maximum may read its own state.
- [ ] Taking more than is held leaves zero. A build with an engine write to a count outside the named ones fails a test, as one does for defense layers.
- [ ] Plasma spent to zero holds at zero for 600 ms, then reaches 25 a second later and stops at 100. A shot during the refill starts the delay again; a grant does not. It refills with its weapon holstered, dropped, or never held. A rate of one per second adds one each second. A reload from the count and a purchase restart the delay as a shot does; `takeResource` does not (P10). Times hold to within one tick.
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
- [ ] A loadout longer than `slots` gives its first `slots` weapons and warns once.
- [ ] The recipe: a tap of E takes a medkit or a weapon that fits; a hold of one second trades when full, once, and never also taps; a release at 0.9 s taps. Beside a downed teammate the same key revives from the moment it goes down, and holding it past a second neither trades nor taps. A connected client sees the same.
- [ ] With `droppedWieldables: { max: 2 }`, a third drop removes the first weapon dropped and clears a prompt on it. A trade counts as a drop. A weapon taken and dropped again counts from the later drop. Weapons at their points are never removed, nor is a living enemy put down. With the block omitted, the 65th drop removes the first. With the floor at its limit, trading for the oldest dropped weapon puts it in hand and removes no other (P1).
- [ ] A dropped `auto` weapon is not retaken while the dropper, or anyone else already there, stands on it. After leaving and returning, it is.

**Choosing**
- [ ] Of two `press` items in reach, the one nearer the line of sight is prompted and taken, even when the other is closer to the body. A useless item nearer the line of sight does not block a useful one.
- [ ] One press takes one item. With an item prompted inside a use trigger and a use seam, the press takes the item and fires neither. With no item prompted, both act as today. With slots full under `"trade"`, a weapon beside a switch shows no `use` prompt and the press works the switch, while the trade prompt still shows; away from the switch, `use` prompts with `.swaps` true and trades. With a slot free, `.swaps` is false. Of two players pressing for one item on one tick, neither works the trigger or seam (P11).
- [ ] With revive and `use` on their default keys, a press of E beside a downed teammate revives at once, even on top of an item and inside a use trigger, and neither of those acts. With no teammate to revive, `use` acts on key-down. A teammate downed or revived while E is held changes nothing until the next press (P12). A player who moved `assist` to its own key revives only with that, sees both prompts on top of an item, and starts the revive on arrival when they hold it on the way. With `reload` authored on gamepad west, west revives beside a downed teammate and reloads elsewhere.
- [ ] `player.action.kind` reads `"item"`, `"use"` and `"none"` for what a `use` press would do, on the host and on a client, and `"none"` while the shared key would revive. A press where it reads `"none"` changes nothing.

**Transactions**
- [ ] The example's vending machine: at 50 cash the player has 0 and 8 more shells; at 49, or with full shells, nothing changes and only that player hears the buzzer. One shell below the limit, the sale goes through. Of two players on it together, one with cash and one without, only the first pays and only the first gets shells. A client's purchase shows in its counts.
- [ ] The field kit sells at full health with armor low, and at full armor with health low, for the full price. With both full it is refused and costs nothing.
- [ ] With two resources in `cost`, a player short of either pays neither.
- [ ] `raiseVigor` costs 100, then 200, and at the top of the range is refused with XP unchanged. The price in the menu follows.
- [ ] `buyShotgun` puts a fresh one in a free slot and in hand only when hands are empty. With slots full, under `"trade"` too, it is refused; to an owner it gives the `ifOwned` shells, or is refused at full shells. Bundled with shells, it sells the shells at full slots.
- [ ] Of two players on the vault's plate on one tick, each with 500, one pays and the door opens once; whoever steps on it later pays nothing (P21). After a level load the door is shut and for sale again.
- [ ] A sale paid from a shared slot charges the pool once, on every screen, and is refused when the pool is short. With `credits: "everyone"`, one player pays and each player is supplied: their own amount where it is an expression, a fresh weapon each, and one raise in all for a shared slot. It sells when any of them would gain. A team heal is refused when it would help only a player at zero health. A stock slot at the bottom of its range sells nothing.
- [ ] `gives` apply in order: a belt upgrade before shells makes room for them at the old limit.
- [ ] Paying 20 shells for a shotgun already owned, whose `ifOwned` gives 8, is refused, from a button and from a shelf.
- [ ] A `transacted()` reaction that buys again, and a `refused()` reaction that tries again, each run once per tick (P22). On 60 cash, a machine's sale and a button's ask on one tick sell once, the machine's (P23).
- [ ] A `cost` expression of 49.2 cash charges 50, and of 0 charges nothing. A negative or non-finite one refuses the sale and warns once.
- [ ] A player at zero health with no life states, or in one that forbids touch, buys nothing, by button or trigger, and takes no item.
- [ ] Each attempt fires one of `transacted` and `refused`, once, for the payer, after the counts have moved. With an argument they ignore other transactions. A press on a priced item it cannot sell fires `refused()` and `refused(item)`; a free item left lying fires neither.

**Selling**
- [ ] A shotgun at 400 cash: with 400 it is bought and 0 remain; with 399 it is still prompted, the example shows CAN'T AFFORD, and the press takes nothing, costs nothing and works no trigger behind it. The same press does as little for a priced medkit at full health, one whose `takeWhen` is false, and a weapon already held. With slots full under `"leave"`, `use` buys no weapon, the trade prompt shows the price, and `trade_wieldable` pays and swaps, or changes nothing when short of cash.
- [ ] A priced medkit whose `takeWhen` is true is refused at full health. A priced key sells each time unless its `takeWhen` says no.
- [ ] With a shelf behind the player and a switch in reach, a press works the switch and buys nothing, whether or not they could pay. Under `"trade"` with slots full, a priced weapon beside a switch yields to it.
- [ ] The example's shop button is disabled at the shell limit and below 50 cash, and enabled one shell under the limit with 50 cash. Raising the belt upgrade at the limit enables it while the menu is open. A disabled button cannot be pressed by mouse, key or pad, and assistive technology hears it as disabled. The same holds on a connected client.
- [ ] A UI expression that reads an unknown slot, or is not a Bool where a condition is wanted or a Number where a value is, fails the tree's load naming the widget, which is stricter than a plain bind because it has no value to show. One that reads a per-player slot reads the local player's. One that reads a value not there yet is false, as a `Predicate` is, so a `disabled` leaves its button enabled and the host refuses what it asks; a value then shows as an unset bind does.
- [ ] Of a gun the player cannot afford and a medkit they can, side by side, looking at the gun and pressing buys neither. A free item the player would not take still never blocks another.
- [ ] Two players pressing for one priced item on one tick: one pays and has it, the other keeps their cash. Where only one of the two could have it, that one does, whoever is nearer (P13). A bought weapon that is dropped is free to anyone. On a `per_player` point each buyer pays once.
- [ ] A priced item whose `mode` is `auto` is not bought by walking over it.

**Asking from a menu** (single player, the host, and a guest)
- [ ] The example's shop: using the counter opens the menu on that player's screen and no other. The button at 50 cash leaves 0 and 8 more shells. At 49, or at full shells, an ask sent anyway changes nothing, and only that player hears the buzzer.
- [ ] The host never sells to itself for a guest: with the host and a guest both at the counter, each press charges and supplies the one who pressed.
- [ ] Two presses on 60 cash in one tick sell once. A held button that repeats asks once per repeat (P15).
- [ ] A press after leaving the shop's trigger with the menu still open sells nothing, also after using the counter several times. `inside` is true only for the players inside, on the host and on their own screens, and false after a level change. A press as the level changes does nothing in the next level (P16).
- [ ] A transaction whose `when` is `inside` the plate that runs it sells on the tick a player steps on, and nothing on the tick they step off (P24).
- [ ] Two subscriptions to one request with opposite `when`s change a toggle once per press (P20).
- [ ] A dead player's `respawnMe` respawns them and nobody else; a living player's does nothing. A downed player's request is handled, and is refused where `when` tests their life state. A request nothing listens for warns once naming it. One raised with no level loaded does the same. `fire` of a request or a transaction in a trigger, a player event, a crossing or `levelLoad` is refused with an error naming the step. A guest's ask for a transaction no button names, `openVault` for one, is dropped with a warning on the host.
- [ ] A mod with two buttons whose reactions grant, damage, move a door, or reach one of those through `fire`: a debug engine stops at boot, with one error naming both buttons and their steps, and so does a headless run, which draws no menu. Saving that mistake into a running game is rejected with the same error, and the old menu still works; saving the fix commits. A release engine boots, logs it, and those buttons do nothing. The same mistake in a level script is an error as the level loads, before any press; the button does nothing and the same reaction still runs from a trigger. A mod button whose name only a level script's reaction answers is checked at that load.
- [ ] A button that sets a shared slot does so at the frontend and is refused in a level, on the host too; one that sets a slot with no `network` works everywhere. A request, a transaction and a reaction with one name do not answer for each other. Every button in the dev frontend and pause menus still works.
- [ ] `openMenu` from a trigger with no `audience` opens for each player who set it off; `"everyone"` opens it for all. On a guest's connection that loses packets it still opens, once. A guest who left first sees nothing. From a button it opens on that machine, as today. `showDialog` does the same, and its `onCommit` runs on the machine it opened on.
- [ ] A guest who uses the counter twice before the menu arrives gets one menu (P18). A level change closes it on every machine, and one still on its way does not open (P19).

**Placement and return**
- [ ] A map with one `item_spawn` and no project FGD compiles, loads and yields its item. An empty point yields nothing until fired, one item per fire, and nothing on a fire while its item remains. An unknown or non-touchable name warns once and yields nothing.
- [ ] With `respawn_ms`, the item is absent one tick before the delay and present at it. A player standing on the point takes it on that tick if useful. A traded or dropped weapon never respawns; its point refills once. Two points naming one shotgun, one returning and one not, hand out the same weapon: a player who took either owns both. A blank `respawn_ms` takes the mod default, and `0` turns the timer off (P3).
- [ ] A fire during a `respawn_ms` wait fills the point at once, and a second take starts a full wait of its own (P4).
- [ ] A medkit placed by its classname is there at level start and, with `respawn_ms`, `per_player`, `keep_taken` or `on_taken` set, behaves as an `item_spawn` naming it does.
- [ ] The kill, shot and mod-wide timer rules in the example each refill the taken medkits and do nothing to one still there. A shotgun blast counts one shot, a three-round burst three, a dry fire none. `shotFired(shotgun)` ignores every other weapon. Two fires on one tick give one item. A fire on a `per_player` point returns the item to each taker.
- [ ] A taken `keep_taken` point is empty after a seam crossing and return, `restartLevel`, and Continue from a later save; full after a new run. After quitting and Continue, each of these is taken with everything it did kept under `"keep"`, and not taken with none of it kept under `"revert"`: a cash stack, a key whose reaction sets a run slot, an item with a give and such a reaction, a priced key, and an item whose reaction raises a persisted per-player slot (P14). One refilled before leaving is full. With `respawn_ms`, it fills that long after the load. A point without it is full on every load. The mod default applies where the key is absent, and an explicit `0` turns it off.
- [ ] Under `"revert"`, gear, skills and run slots changed since the last save are gone after the menu and Continue, after a clean exit and restart, and after joining another game; the menu itself shows none of them. A `persist: true` world slot keeps its change. `saveRun()` first, and all of them stay, with Continue still at the level's last checkpoint. Outside a played level and on a client, `saveRun()` changes nothing and warns once. With `onQuit` omitted, `"keep"` holds. In a mod whose block gives only `onQuit`, the automatic run follows the same rule: under `"revert"` the menu and the next level have the values of the last save.
- [ ] A save written before this change, and one whose map has since moved or lost a kept point, both load; the lost point's record is dropped.
- [ ] `on_taken`, `on("taken")` and `pickedUp` each fire once per take, after the gives, with the taker as subject, and never on a refusal. `pickedUp(medkit)` ignores other items; `pickedUp()` hears all.
- [ ] A weapon carrying a light and an emitter leaves neither behind when taken, and shows both again when dropped.

**Co-op** (host and two clients)
- [ ] Two players contending on one tick for an ordinary point give one take. A `credits: "everyone"` item credits each player once, with one of them already at the limit, whether that is the player who touches it or another. At the limit for all, it stays.
- [ ] A `per_player` point: each player takes once; the item disappears for the taker, host included, and stays for the others; a later joiner may take it; a player who disconnects and rejoins may not, nor one who takes from a `keep_taken` point and returns to the level. With `respawn_ms`, it returns to each taker on their own timer. The same character may not take again after its seat hold has expired (P6), and neither may the host's after Continue. A weapon taken there and dropped goes to one player. With a `credits: "everyone"` item, the point warns once and gives one take.
- [ ] A `per_player` item that returns to its taker is drawn there, when the removal was never acknowledged and when an acknowledgement of the item's earlier state arrives after the removal (P5).
- [ ] A client's prompt names the item the host would give that press, with its price, reaches no other peer, and clears when the item is taken by someone else. The example's CAN'T AFFORD goes when the player earns the price while looking at it. An item with no `label` shows its canonical name.
- [ ] A pickup, a drop, a trade and a mode change each send the rows of the slots they touch and no other. A switch-speed change and a level-gravity change send no weapon row. Carrying 63 other weapons adds nothing to a pickup's update.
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
- [ ] `docs/` carries recipes for hold-to-trade, for each way back in the example, for a weapon with a battery of its own, for a shop shelf, for a vending machine, for a paid door that sells again after a level load, for a shop menu, for an upgrade whose price rises, and for both ways to save: retry freely, and no way back.
- [ ] `docs/scripting-reference.md` describes the action key: what E does in which order, that a revive starts at key-down, and how to give `assist` its own key.
- [ ] `docs/level_design.md` and `docs/scripting-reference.md` take a reader holding only a bundle from no item to a placed one.

## Path
- Touch: `TouchSystem`, `touch_facts`, `default_touch_policy`, `press_claims`, `apply_effects`, `remove_world_item_components`, `acquire_wieldable_at` in `crates/sim`. Item choice must run before the trigger stage in `sim/tick.rs` to route the press.
- Grants: `crates/entities/src/components/grant.rs`; `GrantOutcome` gains a no-change result. `seed_weapon_reserve` is the seeding path, `restore_carried_reserve` the restore path.
- Counts: `AmmoReserve` grows into them. It is a string map cloned on each write; with refill each tick and a count per enemy, index by registration order. `defense_layer_write_gate_tests.rs` is the source gate to copy, and `player.defense.<name>` the slot pair.
- Transactions: one function reads `when` and every cost, pays on a scratch copy, applies `gives` there, compares the result with the counts before paying, then commits both or neither. Items and shelf prices call it too. `transact` is an in-tick command: `TriggerFireContext` carries one activator, so two players on a plate are two fires on one tick, and player events run too late to stop the second. `validate_slot_value` clamps and reports success, so the give must compare for itself. `grant_health` refuses a revive only for enemies.
- Spending: `shot_resource_verdict`, `debit` and `WeaponActivationCheckpoint` (`sim/src/weapon/execution.rs`) see only the weapon. A shot without a magazine needs the carrier's count there, and a rolled-back shot must restore it and the time since the last spend. Enemies share that executor, but their weapons live outside the registry (`ai/src/weapon_controller`, `dry_run_start`). `tick_weapon_resources` keeps heat; traps already strip the resource.
- Saves and joins: `CarriedState`, `save_files/loadout.rs`, `loadout_wire.rs`. The join path drops any pool no weapon spends; it must keep every registered resource. Old saves' ammo names match no handle and are dropped with a warning.
- Reading: `ResourceHud`, `WeaponSlotProjection`, `ResourceSlotProjection`, `timed_slot_targets.rs` and `client_pull_presentation` each have a cell branch to retire. `player.weaponResource` is also listed in `script-compiler/src/light_membership.rs`.
- `in-progress/E16--melee` refuses `quickMelee` on a weapon with an `ammo` resource. The reason is reloading, so that becomes `ammo` with a `magazine`. `drafts/E21--observed-weapon-glow` plans to send cell charge to observers; that becomes the count's fraction. Whichever lands second adapts.
- Expressions over the taker: `PlayerConditionScope`. Handles and binding names: `defineDefenseLayer`. Builder namespace: `activation`.
- Slots: raise `WIELDABLE_SLOT_CAPACITY` to 64 and keep the fixed arrays; the authored limit is a check at acquisition. Two things break past 32, both in `research.md` §Slot ceiling: serde's array support and `VaultSparedCharges`. The constant's comment ties it to the number row, and that tie ends here.
- `defineReaction` needs an overload pair for `ItemTakenParams`, as each other event source has.
- Tuning: `SentTuning`, `tuning_payload_for_pawn` and `host_resend_changed_tuning` on the host, `replace_client_tuning` on the client. Control is reliable and ordered, so an update always follows its whole. The host now clones and compares every row for every client each frame; at 64 rows, detect changes without building the payload.
- Trading: `trade_wieldable` follows `drop` through input, the wire command and the tick.
- Action key: `ActivatorResolver::input_down` is where the choice commits; `HeldInput` already stops a hold partner firing. `binding_table::conflicts` gains one exemption, a press `assist` with any command that is not press-only. `Command::default_activator` gives `assist` its hold today. The resolver needs one fact each frame, whether `assist_candidate` finds someone, which hosts and predicting clients both have; `set_hold_timing_scale` is the precedent for pushing it in.
- `drafts/ui-timed-reactions` has a row where the host's button writes a shared slot in a level; it becomes a player request.
- `drafts/input-contextual-priority` shares that commit point and plans the same default. At promotion it keeps its engine priorities, drops the change of default to `press`, which lands here, and reconciles `input.resolves` with `player.action.kind`.
- Kept takes: the run save in `coop--character-and-run-saves`; the ledger document already allows named sections and readers skip unknown ones. `save_on_frontend_entry`, a join and a clean exit call `save_world_and_character`, which already collects the run's live state and does not write it. `end_run_at_frontend` leaves seat 0 what it carries; under `"revert"` it must reload the character's file instead, or the next save writes the reverted gear back. `save_run_progress` takes the level and checkpoint, so `saveRun()` passes the ones last reached.
- UI expressions: crossings already evaluate a Bool expression over live slots on every machine, clients included. The UI crate resolves predicates from a snapshot, so evaluate beside that snapshot, once a frame, and hand the tree the result, a number for a `bind` included. A crossing's scope refuses per-player store slots and reads an absent number as 0, so this needs a scope of its own.
- Asks: `App::fire_focused_button_activation` is where a press becomes a reaction, and `ui_dispatch_context` gives it no subject. On the host and in single player the ask joins the same queue a guest's arrives in, so there is one path. `ClientMessage` on the Input channel is reliable, ordered, and framed with the participation epoch, which already drops one from an earlier level.
- What a button may run: `SystemReactionKind::class` sorts every system step, and entity steps are the rest; of those, only light, fog and emitter writes present. `player_events/validate.rs` already walks `fire` targets for the same kind of check. Run it on the manifest before anything commits, over every mod reaction whatever its `levels`: `run_mod_init` already stops boot, a staged reload already rejects whole, and the headless driver shares that path.
- A guest's menu: `PresentationCommand` rides an unreliable channel, so `openMenu` needs `ServerMessage`. `player_events/validate.rs` refuses it today as machine-local. `ModalStack::push_named` always pushes, and `clear_frontend_menu_for_host_level` clears a following client's menus only when the frontend menu is up.
- Maximum health: `sim/defense_parameters.rs` is the evaluator to join. `respawn.rs`, `check_join_loadout` and `HealthComponent::from_descriptor` each read the descriptor's number today, before any per-player value is at hand. `install_descriptor_player_health_range` also fixes the reading's range from it, and that range is in the replicated schema, so the range must stop depending on it.
- `inside`: `session/occupancy_families.rs` writes the two counts after the trigger stage, too late for a trigger's own `transact`. Read it live from `TriggerOccupants`, through the one pawn-to-value lookup that conditions, `byPlayer` and owner-private replication share (`scripting.md` §5, Per-player engine slots), and store no copy. A family exists only for a tag its collectors see, and `mod_scope_references` and the level's collector must learn to read transactions and player-event conditions.
- Dev weapons with starting reserves of 400 and 600 need a `max`. `amount` is a hidden method, as `byPlayer` is on a state ref and `current` on a layer handle, in both prelude files. A weapon handle is a plain descriptor and takes none.
- Points: `SpawnerComponent`, `resolve_spawners_for_level`, `resolved_spawner_mesh_models` (models must preload), `TriggerCommand::Fire`.
- Events: `PlayerEventTrigger` and `player_events/assist_sources.rs`, for `pickedUp` and `shotFired`.
- Per-player disappearance: `exclude_entity_for_client` sends no removal, so a client that already has the item keeps drawing it. Per-player points need a removal record. The host's own view needs its own hiding.
- Dropped weapons: every drop and trade passes one place that can count them; the order is by drop, not by entity age.
- Shape chosen: declared gives with a derived refusal. Strongest rival for items: `definePickup` with `when`/`do` rows, as impact policies have; more general, but every medkit would restate the full-health check. For purchases: a spend step around a list of steps, which cannot tell whether they would help.
- The slot ceiling and tuning updates touch no item code, so they can be built alongside.
- `research.md` §What the docs must say lists each `context/lib/` section promotion changes. The roadmap's "Mod-declared player commands" binds keys to the same handles.
- First slice: single player, a medkit and shells through `item_spawn`, refused when useless. It falsifies the one-function grant seam everything else rests on. Second: the plasma rifle in a player's and an enemy's hands, which falsifies spending the carrier's count through the shared executor.
- Split first, own commit: `sim/touch.rs` (mostly tests) and `sim/tick.rs`.

## Boundary inventory
| Name | Rust | Wire | TS / Luau | FGD KVP |
|---|---|---|---|---|
| Item block | `TouchableDescriptor` | descriptor data | `touchable`: `mode`, `radius`, `label`, `gives`, `takeWhen`, `ifOwned`, `credits`, `sound` | n/a |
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
| Dropped-weapon limit | mod defaults struct | n/a | `droppedWieldables: { max }` in `defineMod` | n/a |
| Weapon slots | fields on the inventory descriptor | tuning rows by slot, §Wire format | `inventory.slots`, `inventory.whenFull`: `"leave"`, `"trade"` | n/a |
| Trade command | `Command`, `Action` variants | §Wire format | `"trade_wieldable"` | n/a |
| Shot event | `PlayerEventTrigger` variant | `"shotFired"` | `shotFired(weapon?)` | n/a |
| Item point defaults | mod defaults struct | n/a | `itemSpawns: { respawnMs, keepTaken }` in `defineMod` | n/a |
| Pickup event | `PlayerEventTrigger` variant | `"pickedUp"` | `pickedUp(item?)` | n/a |
| Action prompt | optional facts on the recipient's own pawn record | §Wire format | `player.action.kind`: `"none"`, `"item"`, `"use"`; `.item`, `.label`, `.swaps`, `.price`, `.priceResource` | n/a |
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
| Item point | point component | not replicated | `getMapEntities("itemSpawn")`: `fire()`, `on("taken", fire)` | `item_spawn`: `item`, `start_empty` (0/1), `respawn_ms` (blank inherits, 0 never), `per_player` (0/1), `keep_taken` (blank inherits, 0/1), `price` (blank is free), `price_resource`, `on_taken` |

## Wire format
Every message is bitcode, which fixes integer width, lengths and byte order. Tuning is the exception: JSON the net crate carries as opaque bytes. Snapshot, command and tuning layouts change, so `SNAPSHOT_VERSION`, `WIRE_VERSION` and the tuning epoch all advance.
- **Action prompt:** an optional struct on the recipient's own pawn record, in both `FullBaseline` and `Delta`, as `WireAssistFacts` is. Fields in order: `use_item: Option<NetworkId>`, `use_trades: bool`, `price: Option<(resource index u16, amount u32)>`, `world_use: bool`, `trade_item: Option<NetworkId>`, `trade_price` as `price`. Resource indices follow registration order. Absent means no prompt of any kind. On any other record, or with a resource index out of range, it is invalid.
- **Trade press:** `trade_pressed: bool` on the movement command, directly after the drop press.
- **Ask:** a new last variant of `ClientMessage`, holding a kind, an enum of `Transaction` then `Request`, and a name as a string. A name the host does not know, or that no button or text entry names, is dropped with a warning, so the two machines need not agree on order and the mod digest is untouched. The host keeps 64 unhandled asks per player and drops the rest with one warning.
- **Open menu:** a new last variant of `ServerMessage`, holding the tree's name as a string and `on_commit: Option<String>`. It is framed with the participation epoch, so one from an earlier level is dropped. A name the client does not have warns and opens nothing.
- **Resource counts:** owner-private state slots, two per registered resource, sent as the defense layer pairs are. The cell slots leave the list.
- **Tuning:** the existing `Tuning` Control message, so no message is added. Its JSON leads with `epoch`, then is either the whole payload or an update. An update holds only changed parts: `movement`, `environment`, life-state names, profiles and revision together, `weapon_switch_speed`, and `rows`, a list of slot index and row, where a null row empties the slot. An absent part is unchanged. A weapon row's `resource` union becomes optional `ammo` and `heat`, at most one present. The spawn slot travels only in the whole.
- **Per-player removal:** the existing `Despawn` record, sent to one recipient and resent until acked. The entity stays live for everyone else.
- **Kept takes (save, not wire):** a named section of the run's ledger document, a list of maps by catalog id. Each map lists its emptied points by item name and authored position, so an edit elsewhere in the map disturbs no record. A `per_player` entry lists its takers' character ids, the host's selected one included; an ordinary entry has none. A missing section means nothing was taken. An entry matching no point is dropped.

## Open questions
- Names and shapes, tentatively approved by the owner, to confirm at sign-off. Purchases: `defineTransaction` with `cost`, `gives`, `when`, `credits`; `.amount(n)`, and a weapon listed by itself; `transact`; `transacted`, `refused`; `transactions`. Asking: `definePlayerRequest`, `playerRequests`, `requested`, either handle in `onPress` and `fire`. Menus: `audience`, `occupancy.tag(tag).inside`, a Number expression in `bind`. Rivals in `research.md` §Transactions and §Asking from a menu. — owner — **blocks build**
- How `sound` reaches other peers: an observer cue or the despawn record — **delegated**.
