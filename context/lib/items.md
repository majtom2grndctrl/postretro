# Items, Resources and Transactions

> **Read this when:** working on what a player picks up, carries, spends, buys or drops: item descriptors, item points, limited counts, weapon slots, shops, menus that ask for something, or what a save keeps of a level.
> **Key invariant:** the engine owns every count and every take; authors declare them and choose the policy. A player or a button asks, and the host decides.
> **Status:** decided, not yet built, except where a line says otherwise. Built so far: resources, `gives` on items, item points and their events, transactions and priced items, what guests see of counts, limits and prices, the action key and its prompts (§5), who sees an item that is gone for some (§3), the sound of a take, weapon slots with `whenFull` and `trade_wieldable`, `droppedWieldables`, what a save keeps (§6, but for its paragraph on remembered maps), what a button may run or write, whether a player is inside a tagged trigger, menus opened for a player, and player requests and asking from a menu (§5, `ui.md` §1, §4).
> **Related:** [Entity Model](./entity_model.md) §2 (weapons, components) · [Scripting](./scripting.md) §5 (state, saves), §11 (expressions), §12 (events) · [Networking](./networking.md) (tuning, ledger) · [UI](./ui.md) §4 · [Input](./input.md) §2 · [Build Pipeline](./build_pipeline.md) §Custom FGD

---

## 1. Resources

A **resource** is a limited count that a player or an enemy carries: ammo, charge, cash, scrap. `defineResource({ max, refill })` declares it.

- **Always limited.** `max` defaults to 250. There is no unlimited setting. Nothing puts a count above it: no item, grant, refill, loadout, restored save or join.
- **Limits move by derivation.** `max`, `refill`, `health.max`, `inventory.slots` and amounts are literals or expressions under the rules a layer's capacity follows (`scripting.md` §11). When a `max` drops, the player keeps the extra until a level next starts. A sale reads each limit as the sale before it in the tick left it, and so does a player-event reaction.
- **The engine owns the count.** Only granting, taking, spending and refilling change it. No verb sets it.
- **Refill belongs to the count,** not to a gun: it runs whatever weapon is in hand, a delay after its carrier last spent. A new pawn has spent nothing, so a count that a save, a join or a loading screen gives it refills at once.
- **A weapon has `ammo` or `heat`, at most one.** `ammo` draws on a resource, through a magazine or directly. Heat stays in the weapon. Two weapons on one resource drain one count, and a dropped weapon takes none with it. `cell` retires into this.
- **An enemy has its own count** of each resource it spends without a magazine. Where a limit reads a per-player value, an enemy reads that slot's default.
- **A maximum-health change never heals and never kills.**

Where a count belongs: `scripting.md` §5, Where state belongs.

## 2. Items

An item is a descriptor with `touchable`. There is no second pickup system, and a weapon in the world is still a weapon instance.

- **`gives` is a closed list** of engine grants: health, a resource, a layer, a weapon, a number slot. Closed, because the engine must know beforehand whether a give would change anything. Everything else hangs off `pickedUp`.
- **One function answers "would this change anything" and applies the change,** for items, reactions, policies and sales. Prompt, refusal and grant cannot disagree.
- **An item that would change nothing stays.** When any part would help, every part applies, clamped, and the item is used up. `takeWhen` replaces that rule.
- **An owned weapon stays,** unless `ifOwned` lists what it gives instead.
- **Automatic or by button is the item's choice** (`mode`). An automatic item is checked every tick of overlap, not on entry alone.
- **A dead player takes nothing.** No item or sale gives health to a player at zero health.
- **`credits`** says whether one take pays the taker or everyone.

**Weapon slots.** `inventory.slots` is how many weapons a player carries: 10 by default, 1 to 64 by the author, 64 the engine's ceiling. `whenFull` says whether `use` leaves a weapon or trades for it. `trade_wieldable` trades under either rule. A trade puts the weapon in hand without raising it, and lets go of the old one as a drop does. It takes only weapons that would fill a slot, never an owned one for its `ifOwned`. A lower limit later drops nothing. A quick-melee weapon takes no slot and does not make its player an owner.

**Enemies are never items.** One that can be picked up is still an enemy, dead or alive. No rule of an item point or a dropped weapon reaches it.

## 3. Item points

`item_spawn` names an item. Placing an item by classname is the same point, filled at level start. Maps say where and how often; descriptors say what. Every item a point makes carries its tags, so what addresses items by tag reaches them. The build reads no mod, so it knows an item placed by classname only as a prop: the build's run of a level script sees no such point, and the placement joins no map group.

- **The point owns how it hands the item out:** when it appears, whether it returns, how many may take it, and its price. `itemSpawns` in `defineMod` sets the rule for a whole game, and a point's own key wins.
- **`fire` is the one way an item comes back.** A timer, a kill count or a shot count are reactions that fire the point. `respawn_ms` is built in only because it is common.
- **First player takes it,** unless `per_player` lets each take it once. Then nobody contests, and the item stays for the others: a weapon's taker carries it off and a fresh one stands in its place. What `credits` everyone is handed out once all the same.
- **A point is empty by its takes.** Each take names its taker and counts its own wait, and a timer or a fire undoes takes. Whatever remembers a level reads and restores a point's takes, and finds the point by item name and authored position.
- **A fresh item is judged when it is there.** One whose wait ends is there before that tick's takes. A press that tick is not for it: the press chose before it was there (§5). One that a take's own reaction puts back waits for the next tick, so a point gives a player at most one a tick.
- **Takers are recorded by character, never by connection or screen,** so rejoining earns no second item, and a bot can be a taker later. A seat's release undoes only takes whose slots went with it, such as a key's: the item is there again, for its taker alone at a `per_player` point and otherwise for whoever comes first. `keep_taken` keeps it gone. A character plays one seat at a time: a second player who joins as the same one is known by their seat, until the first one's connection ends. Then the second is the character: most likely they crashed, and were back before their old connection timed out. They play on with what they brought; the old seat is released at once with all it carried, and what they took and dropped since they came back is the character's, on every level of the run and in every save a Continue in this process would read back. The same holds if they have left again by then: the newer seat is the one they come back to. A player without a character is known by their seat too, so its release forgets all they took, and removes what they dropped for themselves alone. After a reconnect they sit in a new seat, so the host cannot tell they were the same player and treats them as a new one.
- **Gone for a player is gone from their screen,** host and guest alike, while the others still see it and may take it. What an item does for a player follows from the same facts: nobody is prompted for, or kept from a neighbour by, an item they cannot see (`networking.md` §Per-recipient removal).
- **A take plays the item's `sound` where it lay, for everyone.**

**Dropped weapons** belong to no point. `droppedWieldables` says who sees one, when it despawns and how long it is remembered. A level holds at most 64 by default and removes the oldest first. `touchable.dropped` overrides it for one weapon. A weapon keeps the rule it was dropped under; `max` is always the mod's latest.

Whoever a dropped `auto` weapon lies under when it lands, when they arrive, or when the level loads must step off it before they get it. A player who stands on another `auto` weapon as they drop one gets that other at once.

## 4. Transactions

`defineTransaction({ cost, gives, when, credits })` says what a player pays and gets. One definition serves a button, a vending machine and a paid door.

- **All or nothing on the cost.** A player who cannot pay all of it pays none.
- **Never sold when nothing would help.** When any part would, the sale goes through and every part applies as far as it can.
- **A priced item follows the same rule.** Its price belongs to the place, so a bought gun that is dropped is free. It is never taken by overlap, `auto` or not.
- **A `price` no player could pay leaves the point empty.** It never gives its item away, at load or after a hot reload that drops the resource.
- **One entry on the host sells,** whoever asks: a trigger, a player event, a button's ask. It settles one player's whole sale before the next, so stock that runs out is sold once.
- **A sale is looked up by name when it is made.** One that a hot reload removed is refused, with one warning.
- **Each attempt is reported once,** sold or refused, after every count moved. A player who loses a contest for a priced item is refused. A free item left lying is no attempt.
- **What follows a purchase hangs off `transacted`,** and a refusal off `refused`.
- **A save never holds a payment without what it fired.** A sale that a reaction to another sale made waits a tick to be heard. Equal ones that reactions make in one tick are all sold and heard once. Every save and every level's end hears it first. Until all that it leads to has run, nothing is sold: a reaction that buys again, or fires one that does, is asked again on the next tick.
- **The engine never tells a UI "cannot buy".** It exposes counts, limits and prices, and the UI works it out. The host still refuses.

## 5. Asking

A button never does the thing. It asks for a transaction or a `definePlayerRequest()`, and the host acts on the event.

- **One path.** The host's own press joins the queue a guest's arrives in. Asks run one at a time in the next tick's player-event pass, in each player's order and after that tick's triggers. Each settles whole before the next is read, so two presses on the price of one sell one.
- **A request has every `when` read before any of its reactions runs,** so two that exclude each other, such as lamp on and lamp off, answer one press once.
- **A dead or downed player's request is heard,** since asking to respawn is one. Its `when` says who may. One that nothing subscribes to warns once.
- **A guest can ask only for what some button or text entry names.** Anything else is dropped with one warning a player.
- **The host keeps 64 asks a player** that no tick has answered and drops the rest with one warning. One player's flood costs the others nothing.
- **A guest who leaves is heard no further** once the host has sent their final character: a sale after it would be lost to their save.
- **Nothing is taken, sold or heard in a level behind the frontend menu.** With no level either, an ask warns once. A level's end drops what it had not answered.
- **A button whose reaction would change the game is refused,** at boot or hot reload in a debug engine, before any press. It may present, change its own machine's state, run game-flow, session and save verbs, and ask.
- **A shared slot is the host's.** A control may write one at the frontend, never in a level.
- **`openMenu` and `showDialog` open for the players an event is about,** and travel reliably. A level seam closes menus an event opened and leaves a player's own pause menu.

**Prompts are state, not a widget.** The host sends each player what their `use` and their trade press would do. A take is never predicted. Prompt and press read one choice, so a press never does what the prompt did not say. Prompts are for display only: no condition, policy or amount may read one.

**The action key.** One press of E does the first of these that applies: revive a teammate; take, buy or trade for an item; work a trigger or seam. A press that would only trade yields to a trigger or seam. The machine with the key decides on revive, at key-down, and the press keeps that choice until release (`input.md` §2, Shared keys).

- **One item per press:** of those in reach that the player would take, the one nearest their line of sight, by angle. Ties go to the lower entity id. A useless item is never chosen and never blocks.
- **A priced item comes first within 20 degrees of the line of sight,** payable or not, and a press for it reaches nothing else. Beyond that it is not for sale to this press.
- **The choice comes before triggers and seams in the tick,** and a press that an item takes reaches neither. This holds too for the loser when two players press for one item. `trade_wieldable` never reaches them.
- **The take judges the chosen item again.** If something in between made it useless, it stays, and nothing else is taken in its place.
- **A player whose view the host does not know yet reaches for nothing.**

## 6. What a save keeps

A run save records which points were emptied and which weapons were dropped, in a section of the ledger document keyed by map. Doors, triggers and enemies are not in it: Continue loads the level fresh.

**Once maps are remembered** (owner; `entity_model.md` §7f), a return and Continue both find the level as it was left. Every taken item stays gone until something fills its point, a reset matches it or its map starts over. Dropped weapons lie where they fell, unless `keep: "never"`. `keep_taken` and `keep: "run"` then mean that a take or a weapon also outlasts resets and `restartLevel`. Where the rules below differ, these win. They hold unchanged in a map with `remember: false`.

- **Quitting must not repeat a take.** A save remembers each take since the level began whose item lists something a save holds (health, a layer, a resource, a weapon, a slot with `persist`) or had a price. What the item lists counts, not what the taker had room for.
- **Any other item returns with its level,** so a plain key is there again beside its shut door. `keep_taken` holds a take for the whole run.
- **A take is kept or lost together with every step it ran before a `wait`,** as far as a save holds them. Load warns where a persisted write or a grant comes after one.
- **What quitting does is the author's choice.** `saves.onQuit` is `"keep"` (default), which saves the run with the character, or `"revert"`, which saves neither. `saveRun()` saves at any moment without moving where the player returns (`scripting.md` §5).
- **Two ways back into a level.** Continue finds all that its save remembered. A fresh start (`restartLevel`, or leaving and returning) finds only takes from a `keep_taken` point and weapons with `keep: "run"`. Each such start strips the rest from the run before it saves, so a crash while the level loads cannot bring it back.
- **A player without a character is remembered for as long as their seat is kept,** in memory and never in the file. Their seat's release forgets them on every level of the run, and in every save a Continue in this process would read back.
- **The level is read whole or not at all.** A save reads a level's takes and drops once the load has put back what the run remembers. Until then the run's record stands. Past a seam swap players act before that, so a save adds to the record what they dropped since. Nothing there can be taken yet.
- **One record, one place.** A record matches by item name and authored position, and one that matches nothing is dropped. So is a dropped weapon whose descriptor is gone. `respawn_ms` starts over on load, and `max` and the keep rules are the mod's latest.
- **An enemy in a player's hands empties its place** (`entity_model.md` §2). That is remembered as a take is, so Continue never makes a second one.
- **A quit can still split** a take that touches a `persist: true` world slot under `"revert"`, and a guest's under either rule, because a guest's character is on their own machine.

**Engine or guidance.** The engine acts on what it can know for certain. What depends on an author's intent, such as whether a door should sell again after Continue, is guidance in `docs/`, never a load warning.

## 7. Non-Goals

- Enemy loot tables, and enemies or bots that collect items.
- Health above maximum: a defense layer models a second pool.
- One weapon that both spends ammo and heats up.
- Saving a level mid-fight.
