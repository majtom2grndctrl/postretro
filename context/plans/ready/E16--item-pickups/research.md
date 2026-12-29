# Research — item pickups

Derivation for `index.md`. Resource facts read at 1d4dc590, the rest at dad04ed3. The touch, grant, inventory, tuning and shot-gate files did not change between the two; the wire and snapshot versions did. The branch has since taken `main` at 5e85878f: touch changed only in its tests, and the two versions moved again. Items marked † come from a research agent's report and were not re-read by the drafter.

## What exists

| Fact | Symbol |
|---|---|
| Touch computes facts, runs a policy, applies effects. The only effect is `Acquire`. | `TouchFacts`, `default_touch_policy`, `TouchEffect` (`sim/src/sim/touch.rs`) |
| Acquisition needs a `WeaponComponent`. A touchable without one can be prompted and never taken. | `acquire_wieldable_at` (`wieldable_inventory.rs`) |
| `prompts` is rebuilt each tick and nothing outside the module reads it. | `TouchSystem::prompts` |
| `auto` contests on the entry edge only. | `edge_contests` in `run_authoritative_tick_with_capabilities` |
| A press claims the item nearest the body. The claim skips owned items but not ones the policy refuses, such as when slots are full. | `press_claims` |
| Taking removes the mesh, the touch component and pending effects. Light and emitter stay on the entity. | `remove_world_item_components` |
| Every overlap table is a per-item map built each tick, empty or not. | `overlaps`, `occupants` |
| Grants return `Applied` when nothing changed: full health, full layer, saturated ammo. | `GrantOutcome` (`entities/src/components/grant.rs`) |
| Ammo has no cap. Pools are free-form strings. | `AmmoReserve`, `grant_ammo` |
| A weapon's `resource` is a tagged union: `ammo` (magazine on the weapon, reserve on the pawn), `heat`, `cell` (both on the weapon). At most one. | `WeaponResource`, `WeaponCell`, `resource_kind` |
| One executor gates and debits shots for players and enemies, from the weapon alone. | `shot_resource_verdict`, `debit` (`weapon/execution.rs`) † |
| Heat and cell tick for every weapon in the registry, held or not. Enemy weapons sit outside it and tick with the AI. | `tick_weapon_resources`; `weapon_controller/lifecycle.rs` † |
| Enemies have no reserve and never reload, so an emptied magazine stops them. | `dry_run_start` † |
| Heat and cell are not saved or carried. A join drops reserves no weapon of the mod spends. | `CarriedState`, `loadout_wire.rs` |
| Cell charge reaches only the weapon's holder. | `drafts/E21--observed-weapon-glow` |
| Inventory is a fixed ten slots with no authored limit. Cycling reaches any slot; direct selection has ten commands. | `WIELDABLE_SLOT_CAPACITY`, `InventoryDescriptor`, `CycleWieldableNext`, `SelectWieldable10` |
| Spawners refuse any archetype that is not an AI enemy. | `resolve_spawners_for_level` |
| No other script verb spawns an entity, and nothing drops on death. † | |
| A use edge reaches triggers, then seams, then touch. None consumes it. | `sim/tick.rs` † |
| `touchable.radius` defaults to 40. Every dev item authors 1.0 or 0.6. The value matches the earlier brief's sample, which used Quake units. | `default_touch_radius` |
| A client gets the item's class and transform, never its touch component. | `netcode/src/replication.rs` tests |
| `player.ammoReserve` reads the active weapon's type only. † | `player_slot_value_with` |
| Excluding an entity for one client sends that client no removal. | `ServerReplication::exclude_entity_for_client` |

## Precedent

Sources: Quake `items.qc`, Doom `p_inter.c`, Quake III `g_items.c` and `bg_misc.c`, GZDoom ZScript inventory, Half-Life and Source SDK item code. † Unreal and Lyra were not checked. Borderlands facts come from articles, not source.

| Policy | What shipped games do | Here |
|---|---|---|
| Useless pickup | Refused and left, in all of them | Default |
| Always-take | Doom bonuses; GZDoom `+AlwaysPickup` | `takeWhen` |
| Partial use | Whole item consumed, value clamped | Same |
| Ammo carry limit | Per ammo type; GZDoom adds a backpack maximum | `defineResource({ max })`, always present, expression allowed |
| Owned weapon | Ammo in Doom, Half-Life, Quake III | `ifOwned`, explicit |
| Slots full | HL2's single-primary mode: Use drops and equips | `whenFull`, and `trade_wieldable` for a separate or held key |
| Respawn | None in single player; per-item timers in deathmatch, overridden per entity by Quake III `wait` | `respawn_ms` on the point, absent by default |
| Dropped items | Never respawn | Same |
| Co-op | Weapons stay (Doom, Quake); keys shared; GZDoom local items; Borderlands 3 offers both shared and per-player loot | `per_player` on the point, `credits` on the item |
| Choosing among several | HL2: view trace, then nearest the view line | Nearest the line of sight |
| Fire on pickup | `SUB_UseTargets`, `G_UseTargets`. Half-Life fires even when the pickup failed. | `on_taken`, success only |
| Starts hidden | Quake III `targetname` items | `start_empty` |
| Over-maximum health | Megahealth | Non-goal: a defense layer |

## Surface

**Chosen: declared gives.** The engine reads the list, so refusal, prompt and grant come from one place. `scripting.md` §1 asks that references carry their obvious rules, and "do not take a medkit at full health" is the obvious rule here.

**Rival A: policy rows, as impact events have.**
```ts
export const medkitPolicy = definePickup({ item: medkit }, (touch) => [
  { when: read(player.health).lt(read(player.maxHealth)), do: [touch.player.grantHealth(25), touch.item.despawn()] },
]);
```
It can express any rule, and the earlier brief's seam was charted for it. Every item restates its refusal, and forgetting that or the despawn gives a medkit that wastes itself or never leaves. `takeWhen` and `pickedUp` cover the cases it adds. Nothing chosen here closes the door: rows could later replace the derived rule for one item.

**Rival B: a reaction handle on the descriptor.**
```ts
touchable: { onTake: [healReaction] }
```
Least new vocabulary. The engine cannot tell whether a reaction would help, so the item is always consumed. Reactions also accept only literal amounts.

**Rival C: widen `entity_spawner` instead of adding `item_spawn`.** One entity for both. It is stateless and creates `count` per fire, so repeated fires pile items up, and respawn needs something that remembers its item. Its keys (`equipment`, `keep_corpse`) mean nothing for items.

**One resource type, rivals.** All need a declared handle, as `defineDamageType` and `defineDefenseLayer` are: named by its binding, registered in `defineMod`. The two earlier ammo briefs left the registry out, and the grant brief said a limit waits for one.

| Rival | Why not |
|---|---|
| `defineAmmoType`, ammo only | Cash and scrap need a second mechanism, and a cell a third |
| A per-owner store slot, items giving to it | `range` is optional, so a slot can be unlimited. `set_per_seat_value` stores what it is given and each caller applies the range. They differ: `restored_value` lowers a save's excess, and the join seed discards it. |
| A `"supply"` slot type in the store | The type forces a limit, but each new writer must still remember it |
| `max` as a map on the player descriptor | The name stays a string repeated across weapon, grant and limit, where a typo makes a silent second pool |
| Keep `cell` per weapon beside the shared type | Two ways to author a refilling charge, and plasma could not be picked up |

- **The ceiling.** Every reading crosses as `f32`, which counts whole numbers exactly to 16,777,216. Past it, adding 1 changes nothing. Today's reserve is a `u32` and saturates near four billion.
- **Naming.** "Resource" today means the block that says what a weapon spends, heat included. With cells folded in, the block splits into `ammo` and `heat` and the word is free. The per-shot multiplier `resourceCost` keeps its name: it scales the ammo cost or the heat of a shot, and in-progress melee strikes author it.
- **`refill: { perSecond, delayMs }`** or the layer's `rechargeRate` and `rechargeDelayMs`. A layer waits on the last hit taken, a resource on the last spend. Different words mark different clocks.
- **What sharing gives up.** Two copies of one gun with separate charge, and one gun with a bigger battery. By default a player cannot hold two of one gun. A later augment can scale `magazine` or shot cost.
- **What whole counts give up.** A cell held fractions, and a scaled cost was fractional. An ammo cost rounds up. An author who wants finer steps picks a larger `max`.
- **`weaponFeed`, rival: keep `"ammo"` and `"heat"`.** A HUD must then tell a magazine from a bar by a missing value.

**Respawn and once-per-player, rival: on the descriptor.** One place to look. A weapon's name is its identity: ownership (`owned_count`) and `mesh.mounts` key on it. A shotgun that returns in an arena and one that does not in a campaign would be two weapons, both carryable, each needing mounts, with `ifOwned` and `pickedUp(shotgun)` missing the twin. The point already owns the timer, and per-placement timing has precedent: `rearm_ms`, `interval_ms`, `auto_close_ms`.

**Full slots, rival: a hold duration on the item or inventory** (`tradeHoldMs: 1000`). The engine would then time a key that input already times, and a player who rebinds or changes hold timing would find two answers. A command leaves the gesture to the binding: hold, tap, or its own key.

**Coming back, rival: a condition on the point** (`returnsWhen: read(hunt.kills).ge(20)`). Reads well for one point. The counter still needs its own events and reset, and a condition that stays true refills forever. `fire` with a crossing has an edge and a place to put the reset.

| Rule | Built from |
|---|---|
| After a time | `respawn_ms`, or `itemSpawns.respawnMs` |
| After N kills | `npcs().on(entersLifeState("dead"))`, counter, crossing, `fire` |
| After N shots | `players().on(shotFired(weapon))`, counter, crossing, `fire` |
| When a wave starts or a door opens | that reaction calls `fire` |
| When another item is taken | `on("taken")` on that point calls `fire` |
| When a player is out of shells | `players().on(becomes(read(shells.current).lt(1)))` calls `fire` |
| When a player is low | `players().on(becomes(read(player.health).lt(20)))` calls `fire` |
| Every load of its level, but for what Continue remembers | default |
| Once per run | `keep_taken`, or `itemSpawns.keepTaken` |

## Dropped weapons
Take a returning weapon, drop it, wait, repeat: each round leaves one more weapon in the level. Nothing removes them today, and the only bound is the entity registry's 65,535. The rule that an owned weapon stays does not help, because the player has just dropped theirs. Rivals for the default bound: a lifetime, which removes a weapon a player left on purpose even when the floor is nearly empty (an author can still set one, `despawnMs`); refusing the drop, which breaks trading. Oldest first can still remove a weapon someone meant to return for, after 64 later drops.

**What becomes of one is the author's** (owner). Games differ: an arena restocks and sweeps the floor, a campaign leaves a weapon where it fell, a looter gives each player their own. The point already says whether its weapon returns; `droppedWieldables` says the rest, for the weapon itself.

| Shape | For | Against |
|---|---|---|
| A mod-wide block, overridden on the weapon (chosen) | One line gives a game its rule; a rare weapon can break it | Two places to look |
| Keys on the `item_spawn` | Beside the other return rules | A weapon from a loadout or a shop has no point, and a dropped one has left its own |
| A named policy, `"arena"` or `"loot"` | Shortest | Fixes the combinations; a game wants one that is not listed |

**Names, rivals.** `persist` for `keep`, since `"run"` means there what it means on a slot; but a slot has no `"level"`, and `keepTaken` sits beside it. `owner` for `"dropper"`; but a bought or given weapon may have an owner who never dropped it. `lifetimeMs` for `despawnMs`; but the clock starts at the drop, not when the weapon appears.

`keep: "run"` belongs with `keepTaken`. Alone, a player who drops a weapon and restarts the level finds it on the floor beside a full point, again and again up to the limit. The docs pair the two.

`keep: "level"` is the default because it loses nothing: the save holds the weapon and its emptied point together, so it is neither eaten nor repeated.

## Slot ceiling
What 32 and 64 cost, measured by a throwaway crate at serde 1.0.230 except where marked †.

| Per player | 10 today | 32 | 64 |
|---|---|---|---|
| `Inventory` component | 104 B | 280 B | 536 B |
| Host recovery table (`activation_cadence`) | 240 B | 768 B | 1,536 B |
| Carried loadout arrays, before string text † | 560 B | 1,792 B | 3,584 B |

- Memory does not separate them: a few kilobytes per player. An empty slot is a few bytes on the wire; §Tuning traffic covers full ones.
- **serde implements arrays only up to 32.** `[Option<_>; 33]` does not compile under `derive(Serialize)`. `Inventory` and `TuningPayload` derive it, so 64 needs a small array adapter or a `Vec` at those two seams. Rust derives `Default` for arrays only up to 32 too: `ActivationCadence` and `SlotSamples` need it written out.
- `VaultSparedCharges` packs two bits per slot into a `u32`, enough for 16 slots. `E16--melee` adds a third lane and a slot past the wieldables, and packs three bits per slot into a `u64`. At 64 that is 195 bits, past a `u128`: use one integer per lane, since the quick lane belongs to one slot, or a small array. Its `const` assertion fails the build until this is done.
- **Do not go past 64 without boxing.** `EntityRegistry` gives every entity a cell per component kind, each sized by the largest unboxed `ComponentValue`: 800 B as reported in `drafts/registry-column-storage`, unverified. `Inventory` at 64 fits under that. Near 100 slots it would become the largest and grow every cell of every entity.
- `TuningPayload` holds the full tuning row per slot inline and moves by value, so at 64 its slot array should be heap-allocated.

## Tuning traffic
The host sends each client its pawn's tuning as one JSON message holding a full row per carried weapon. `SentTuning` compares the whole struct, so any difference resends all of it. A row includes the weapon's host instance and applied mode, so a pickup, drop, trade or mode change is a difference. A changing switch speed resends at most four times a second. Counts and health are not in it.

Measured from the real row type with synthetic weapons, without movement tuning: a plain hitscan weapon is 972 bytes and one with two modes 1,294. Projectile weapons and longer mode lists cost more.

| Weapons carried | One send | At four a second |
|---|---|---|
| 10 | 10 to 13 KB | 39 to 52 KB/s |
| 32 | 31 to 41 KB | 125 to 166 KB/s |
| 64 | 62 to 83 KB | 249 to 332 KB/s |

- The transport allows 60,000 bytes per send (`connection_config`), so a full 64-weapon message needs at least two. A lost piece waits 100 ms or more for its resend.
- The cost follows weapons carried, not the ceiling, so it does not separate 32 from 64.
- Rival: a more compact encoding. It shrinks every figure by a constant and leaves the growth.

## Checking every tick
The entry edge existed so that a dropped weapon would not jump back into the hand. For weapons an edge costs little. For a medkit it fails visibly: a player at full health steps on it, is shot, and gets nothing until they step off. Doom and Quake re-check every tick. The dropped-item guard needs only the seeded occupants, so it survives without the edge.

A consequence to accept: a player with full slots standing on an `auto` weapon who drops one takes the other at once. That is one exchange, not a loop, because the dropped weapon is guarded.

## Lifecycle of a point
```
start_empty=0 --level start--> holds item --taken--> waiting (respawn_ms) --> holds item
start_empty=1 --level start--> empty --fire--> holds item --taken--> waiting or empty
```
- `fire` while holding: nothing. `fire` while waiting: spawns now and cancels the wait.
- A weapon item leaves as its own instance, so the point must create a fresh one. The point owns the timer; the item cannot.
- `per_player`: the item stays for the level, because a later joiner may still take it. A return clears one taker's record. A seat cannot key it for long: a disconnected seat is held 30 seconds (`HOLD_WINDOW`), after which the same character gets a new one. Seat 0 asserts no claim, though the host's selected character has an id (`selected_character_id`).

## Cost
Work per tick is items × players sphere tests. A thousand items and four players is four thousand cheap tests. The allocation per item is the real cost, so only overlapped items get table entries. Spatial partitioning stays a non-goal (`entity_model.md` §9) unless the stress row says otherwise. Expressions run only for overlapped pairs.

## Selling
| Shape | For | Against |
|---|---|---|
| `price` on the `item_spawn` (chosen) | The prompt can show price and refusal; one gun is free here and sold there; a dropped gun is free | A plain number, no discounts |
| `price` on the descriptor | One place to tune it, and it could be an expression | A bought gun, dropped, would charge its owner to pick it up; a second descriptor for each place that gives it free |
| A use trigger that runs a transaction | One definition, takes any cost | The prompt cannot see through a trigger to its price |

The trigger form stays for vending machines and doors that cost money. Its HUD can compare `cash.current` with the price the author wrote.

## Transactions
| Shape | For | Against |
|---|---|---|
| `defineTransaction`, data only (chosen) | One definition for a button, a machine and a door. The engine can judge it before anyone pays | A closed list of goods; an effect such as an airstrike needs a slot to sell |
| `spendResource(resource, amount, steps, refused?)` | Takes any steps | The steps are opaque: raising a stat at its ceiling charges for nothing, and both players on a paid door's plate pay. One resource only. Each place repeats the price |
| A request whose body is that spend | One declaration per button | The same faults, and a trigger cannot share it, because its token is `on.activators` |
| A transaction with a `then` list | An effect sits beside its price | Opaque again, `then` is a Luau keyword, and a mod-wide body cannot reach map members |

`takeResource` followed by `grantResource` is no purchase: a take stops at zero and the grant still runs.

**How an entry is written: `shells.amount(8)`.** Rivals: `give(shells, 8)` with `spend(cash, 50)`, two imports that repeat what the list's name says and allow a spend among the gives; and `shells.give(8)`, which reads as a step that acts, as `door.start()` does. Reactions keep `on.player.grantResource(shells, 8)`, where the target comes first.

**When to refuse.** Refusing unless every part helps would cover a tally in `gives`, and would keep a player at full health from the armor in a bundle. Items already sell on any part. One rule for both, with tallies in `transacted`, is less to learn and leaves the choice to the player.

**Limited stock** is a cost in a shared slot. **A one-time unlock** is a give in a slot of range `[0, 1]`. Neither needs a field of its own. A slot with `persist: "run"` keeps the door open for the run, through a `becomes` that raises it at each load. A door that sells again at each load resets its slot in `levelLoad` instead.

## Asking from a menu
A press dispatches as `MachineSource::OwnState`: each machine runs the reaction for its own player, with no subject. A client then drops every step that changes the game. `companion-ai.md` §3.4 already recommends, for keys, that "a press is a player event on the host with `on.player`"; a request is that event without the key.

| Shape | For | Against |
|---|---|---|
| A declared handle: a transaction, or a request with its player event (chosen) | One path for the host and guests. Keys, a death screen and a vote reuse it | A declaration per choice; two kinds of handle |
| `onPress` runs a reaction with `on.player`, sent to the host by name | Nothing new to declare | The button still names the action. One body would run half on the presser's machine and half on the host, and any reaction in the mod could be fired by a client |
| Client buys, then tells the host | No wait | Two answers to "can they afford it"; every other take is the host's |

A client can name only what the author put on a button, and `when` says when the answer may be yes. `definePlayerRequest` and not `definePlayerCommand`: `CommandId` and `configureCommand` already mean input with a key.

A menu that opens for a guest is the other half. An author could also count players in and out of a shop's trigger with a per-player slot, but a use trigger enters on every press and exits once, and a level change fires no exit. `occupancy` already knows who is inside, so `inside` reads it.

### What a button does today
The natural way to write a sale now, with cash as a per-player slot:

```ts
const sellShells = defineReaction("sellShells", [
  players().addSlot(wallet.cash, -50),
  players().grantAmmo("shells", 8),
]);
Button({ id: "buyShells", label: "8 shells, 50 cash", onPress: "sellShells" });
```

| Who presses | What happens |
|---|---|
| Single player | They pay and get shells. They also get them with no cash, and pay at full shells |
| The host, in co-op | Every player pays and every player gets shells: the press names nobody, so `players()` is the only subject to write |
| A guest | Nothing. The group command logs at debug and stops (`dispatch_group`) |

With the rule, boot or the hot reload stops with an error that names the button, the reaction and `addSlot`, so the author meets it before the first press. The fix is `onPress: buyShells`, the transaction. A button may still do its own work around the ask: `[playSound("ui/click"), fire(buyShells), closeDialog()]`.

## Saving a take
Quitting to the menu, joining another game and a clean exit save the character and world, not the run. A take can write to all three: a weapon or a resource goes to the character, a `persist: "run"` slot to the run.

| Rule | What still breaks |
|---|---|
| Takes save with the run only | Kept cash can be taken again after each quit |
| Every take saves at quit | A key's point stays empty while its "has key" slot rolls back; the level cannot be finished |
| Takes with a give or weapon save at quit, others with the run | A keycard that also gives cash hits the second row; a priced key is paid for and lost; a skill point from a key repeats. The engine cannot see what a reaction writes, so no sorting rule is right |
| The run saves at quit too (`"keep"`) | Nothing above. Run state raised mid-level survives a quit |
| Neither saves at quit (`"revert"`) | Nothing above. The player loses what they did since the last save, which is the point |

The last two are both sound and suit different games, so the author picks. Either also needs the points emptied since the level began: Continue loads the level afresh, so without that list an ordinary point is full again beside the cash it gave. A checkpoint has the same gap.

Which of those points to remember:

| Rule | What breaks |
|---|---|
| All of them | A key whose reaction opens a door stays gone while the door is shut again. The plainest key-and-door map cannot be finished |
| Those whose item lists something a save holds, or had a price (chosen) | A reward paid only by a reaction repeats, until it is listed in `gives`. An item that both gives cash and opens a door still splits, so the docs say to keep them apart |
| Those whose item gave anything | A key that raises a slot with no `persist` stays gone while the slot goes back. The engine reads the slot's declaration, so it can tell |
| Those whose reactions touch nothing unsaved | The engine would sort items by reading their reactions, and an edit to a reaction would change whether an item comes back |

**Engine or guidance.** The engine acts on what it can know. The rest is the author's design, and the docs carry it.

| Case | Where | Why |
|---|---|---|
| Which takes, priced ones included, and which drops a save remembers | engine | Read from what the item lists. Going by what the taker had room for would forget a stack that paid only a teammate, and an author could not predict it |
| A key alone comes back with its level | engine | The same reading; an author does nothing |
| An enemy follows no item rule | engine | No game wants one deleted by a cleanup timer, copied by a respawn timer, or hidden from a player it is attacking |
| A step after a `wait` that a quit can drop | load warning | Always true of that step, and no author means it |
| A pickup or sale that changes its level in a way Continue undoes | docs | An intended undo looks the same as a mistake. A warning would also fire on a door meant to sell again, and the test for the cure is a guess: any mod that gives XP on pickup writes a saved slot |
| A key that also gives cash, has a price or `keep_taken` | docs | Harmless where the key is optional |
| `keep: "run"` without `keepTaken` | docs | A game may want weapons to pile up |
| `keepTaken` for a whole game that has keys | docs | A game may keep its doors open by a run slot |
| A reward only a reaction gives, repeated by quitting | docs | The engine cannot tell a reward from a step meant to happen again |
| A trigger that pays again after Continue | docs | Its enemies return too, so a second reward may be meant |
| A world slot under `"revert"`, or a guest's own save, split by quitting | docs | No rule mends it without giving up a save |

A crossing cannot reopen a door after Continue, because it re-arms on the restored value without firing. `becomes` can: it fires at first sight when its condition already holds, once for each player, and starting an open door again does nothing. A crash or a killed process always reverts, so a game that must not allow it calls `saveRun()` when something matters.

A purchase can be split where its two halves are saved apart: a price from a world slot under `"revert"`, or a guest's cash on their own machine against the host's run slot. No rule here mends that without giving up one of the saves.

In co-op the run is the host's. Under `"revert"` a guest's own character still saves on their machine, so a guest can keep what they took from a point that reverted for the host.

## Action key
Today `assist` is a `hold` beside `use`'s `press` on E, so `use` waits for key-up even with no teammate near, and a one-second hold for trading cannot join them: a key carries one hold. Choosing at key-down from who is in reach frees the hold slot. Cost: a player standing on a downed teammate cannot loot until they step away. Reading the hold first (trade past one second, revive otherwise) would make every revive start on release.

## What the docs must say
The state docs and this brief agree on ownership: the engine owns nouns, an author owns policy, a limit moves by derivation and not by a write, per-player values read through one lookup, and only the host decides. What the docs lack is one place that says where a new piece of state belongs. `scripting.md` §5 describes each store apart, and the line between an engine count and a mod slot is only in `context/research/combat-events.md` §2. `scripting.md` §5 now holds this table, Where state belongs:

| State | Home | Changed by | Seen by | Saved with |
|---|---|---|---|---|
| Anything the engine simulates, and any count a player carries and spends: health, layers, weapons, resources | the engine, on the pawn or enemy | the host, by an engine verb, never above its limit | its own player | the character; an enemy's not at all |
| A player's progress: XP, upgrades, skill levels | per-player store slot | the host | its own player, when `network: "ownerPrivate"` | the character, when `persist: true` |
| A fact about the world everyone shares: a door paid for, a wave count | store slot, `network: "shared"` | the host | everyone | the run or the world, by `persist` |
| One machine's own: a menu page, a filter | store slot with no `network` | that machine | that machine | the world file, when `persist: true` |

Sections to change at landing. Promotion put the contract in `context/lib/items.md` and pointed these sections to it, marked "Decided, not yet built":

| Doc | Change |
|---|---|
| `scripting.md` §5 | The table above. The resource pair, `weaponSlots`, `ammoReserveMax` and `inside` join the per-player readings; the prompts and `weaponFeed` join the local ones; `weaponResource` and the cell pair go. `.amount` on a ref. In Saves: `onQuit`, optional counts, `saveRun()`, the takes and drops section, and that quitting can now save the run |
| `scripting.md` §10.4, §10.8 | `saveRun()`; `openMenu` and `showDialog` for a player; grants and takes of a resource, refused at the limit |
| `scripting.md` §11, Adopters | `max`, `refill`, `health.max`, `inventory.slots` and amounts, under the rules a layer's capacity follows |
| `scripting.md` §12 | The new player events, `itemSpawn` members and `transact` in the tables. A button's reaction leaves the class whose steps the host may land: it presents, changes its own machine, runs game-flow, session and save verbs, or asks |
| `ui.md` §3, §4, §6 | Expressions in conditions and values; what `onPress` takes; a button asks and the host decides. §6 says event-time writes go through `setState`; for a shared slot in a level that ends |
| `entity_model.md` §2 | Weapon resources without `cell`, charge on the carrier, what a level change keeps, the slot limit, items, what becomes of a dropped weapon |
| `networking.md` | §What gates: partial tuning updates, meters without `cell`. §Presentation events: menus travel reliably. §Session-state ledger: the takes and drops section. §Combat authority: the cell readings |
| `input.md` §2, `audio.md` §4, `index.md` | The action key; dry fire from the count; routes |
| `entity_model.md` §7e | A seam closes the menus an event opened, with what was opened on top, and a level script's own; a player's pause menu stays |
| `combat-events.md` §2 | The line is what a count is for: carried and spent is a resource, progress and world facts are slots |

The roadmap holds loot drops, crossings and movement events that change the game, and weapon groups. "Party ownership and co-op presentation" says a bot can be a taker.

## Orderings
| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| P1 | Trade for the oldest dropped weapon while the floor is at its limit | The take is counted before the drop | The player holds that weapon, the one given up is on the floor, nothing is removed |
| P2 | `use`, `trade_wieldable` or `drop` pressed by one player on one tick | Each acts on the items present when the tick began | At most one weapon is taken by trading, and a weapon given up on a tick is not taken back on it |
| P3 | `respawn_ms` 0 at a point, with and without a mod default | Take, then any later tick | The timer is off for that point; a fire or a fresh start of the level returns the item, and Continue only one it does not remember |
| P4 | Take, fire during the wait, take again before the first wait would have ended | The fire cancels the first wait | The item returns one full delay after the second take |
| P5 | A per-player item returns to a taker while its removal is unacked, or after a late ack of its earlier baseline | Removal, late ack or return, in either order | The return sends a full baseline, no later removal hides it, and the client draws it |
| P6 | Take from a `per_player` point, disconnect, rejoin as the same character | The seat hold expires before the rejoin | The character may not take again, but for an item that lists only per-player slots with no `persist`; a different one may |
| P7 | A joiner or a restored save holds a count or health above the default limit and within its own upgraded one | The player's own slot values are read before either is checked | Both are kept, with no warning |
| P8 | The switch speed changes and is held back, a pickup is sent during the wait, and the speed then stays put | Row update before the speed's turn | The client's installed speed equals the host's, with the pickup or when the wait ends |
| P9 | An enemy asks to fire on many ticks with its line blocked, or its shot fails to launch | Start, debit, restore | Its count is unchanged and its refill delay is not restarted |
| P10 | A reload, a purchase or a take draws on a refilling count | Draw, then the delay | A reload and a purchase restart the delay; `takeResource` does not |
| P11 | Two players in one use trigger press for one item on one tick | Both presses are routed to the item before the contest | One takes it; neither press works the trigger or seam |
| P12 | A teammate is downed, revived or walked away from while E is held | The choice is made at key-down | The press keeps what it chose until release |
| P13 | Two players press for one priced item on one tick | Only a player who could have it contests; the contest settles before anyone pays | The winner pays; the other's count is unchanged |
| P14 | Take cash and a key from kept points, quit to the menu, Continue | All of a take is saved, or none of it | No item is both gone and undone, or both kept and there again |
| P15 | Two asks from one player reach one tick | Handled in order; the second sees the first's payment | 60 cash buys one 50-cash item |
| P16 | An ask is sent as its player leaves the shop, or as the level changes | The host reads `when` as it handles the ask; one from an earlier level is dropped on arrival | Nothing is sold |
| P17 | A maximum rises past what it was at level start, and the player heals past the old one | The reading's range is set at install, the maximum moves later | Health reads true on the host and that client, with no clamp and no refused state |
| P18 | A guest presses twice at the counter within one round trip | Both presses reach the host before the first menu opens | One menu; closing it once clears the screen |
| P19 | The level changes with a menu open on a guest's screen, or on its way there | Open then change, or change then arrive | The guest enters the next level without that menu; at a seam, a pause menu of their own stays |
| P20 | Two subscriptions to one request have opposite conditions, and the first changes what both read | Every condition is read before any reaction runs | Exactly one runs |
| P21 | Two players are on a paid door's plate on one tick, each able to pay | The first fire settles whole before the second is judged | One pays; the second changes nothing |
| P22 | A `transacted` reaction buys again, or a `refused` reaction retries | The second sale's event waits for the next tick's pass | One run per tick, and the tick ends |
| P23 | A trigger's sale and a button's ask by one player reach one tick, with cash for one | Triggers settle first, then asks | The trigger's sale goes through; the ask is refused |
| P24 | A plate's transaction asks whether the player is `inside` that plate, as they step on or off | The plate counts them in or out, then fires, then the tick's counts are published | Stepping on sells on that tick; stepping off sells nothing |
| P25 | A transaction's give, or a later cost, is an expression over something the same transaction pays or gives | Every amount is read before anything is paid; only limits are read as each part applies | The amounts are those the player saw; selling every shell pays for every shell |
| P26 | Two players ask on one tick for a transaction whose cost is a shared slot that covers one sale | One ask settles whole before the next is judged, across players too | One sale; the other player keeps everything they would have paid and hears the refusal |
| P27 | A player's press is routed to an item, and a trigger they enter on that tick spends their cash or fills their health | Choice, triggers, then the take, which judges the item again | An item they can no longer have stays and costs nothing; the press still works no trigger |
| P28 | A plate's transaction asks whether the player is inside another trigger, and they enter or leave both on one tick | Every trigger's members are settled for the tick before any fires | The answer does not depend on which trigger the map lists first |
| P29 | Two players press for one `per_player` item on one tick | No contest: each is judged alone | Both take it, and each pays when it has a price |
| P30 | A take's reaction fires its own point while the taker still stands on it | The take settles, the point fills, the fresh item is judged from the next tick | One take per tick, and the tick ends |
| P31 | A take, a shot, a sale or an ask lands on a tick where an edge condition reads what it changes | Discrete events and asks apply first, as assists do, then edge conditions read the tick | An edge condition sees the count after the sale |
| P32 | A purchase drawing on a refilling count is refused, or its cost comes to zero | Judge, then nothing | The count and its refill delay are as if nobody had asked |
| P33 | A hot reload reorders, adds and removes resources, and lowers a `max`, in a running level | Commit, then the next tick | Every count follows its name; a lowered limit takes nothing away; an added refilling resource starts full; a removed one is gone |
| P34 | A hot reload removes or reorders transactions while an ask waits, or while the loaded level's trigger names one | Names resolve when the sale is judged | A surviving name sells what it now says; a removed one sells nothing and warns, naming it; no ask buys a different transaction |
| P35 | A guest presses to buy and leaves before the next tick | Once a player's final character is sent, their waiting asks are dropped | The sale is in the character they leave with, or it did not happen |
| P36 | Cash is taken from an ordinary point, a checkpoint saves, and the game ends by a quit or a crash, once or twice in a row | The save records the emptied point with the cash; Continue's level-start save, made before the level exists, writes the loaded record back, and the point is emptied from it at install | The cash is held once and the point is empty, until a timer, a `fire` or a fresh start fills it |
| P37 | A take's reaction waits, and the level ends or the player quits during the wait | Steps before the `wait` land on the take's tick, a `fire` target's by the end of that frame, and both before any save; the rest are dropped with the level | The take and the steps before the `wait` are kept or lost as one; the later ones never land |
| P38 | A player takes cash, quits to the menu, then exits, joins another game and returns, or exits while Continue's level is loading | One save with the level, then others with no level of this run under way | Only a level start of the run itself clears its emptied points and dropped weapons. A backdrop or a host's level neither clears nor adds to them, and a later save writes the level, checkpoint, points and weapons it already had |
| P39 | A button asks, or the pawn overlaps an item, while a level runs behind the frontend menu | That level ticks, but no level of a session is under way | Nothing is sold or taken, no player event fires for it, and nothing is recorded; the ask warns as it does with no level |
| P40 | One reaction opens a menu and another changes the level on one tick, in either order; the new level then opens one itself | The old level's menus close as it ends, not as the change is asked for; then the new level's events run | Nothing the old level opened is up in the new one, and what the new level opens is |
| P41 | The run file cannot be written as a player quits under `"keep"`, or the process dies between the two writes | Run first, then the character, as at a checkpoint | A failed run write leaves the character as it was; no take is held twice |
| P42 | A player-event reaction sells and then changes level, saves or ends the session | The sale's event runs in the same pass, before the level request or the save is acted on | The payment and what `transacted` does are saved together |
| P43 | A weapon is taken from a point, dropped, and the game saved, then Continue, once or twice in a row | The save records the emptied point and the weapon on the floor together; read as gear is read, before an unload or at a mid-level save. Continue's level-start save, made before the level exists, writes the loaded record back, and both are placed from it at install | One weapon exists: on the floor, not at its point or in hand |
| P44 | A dropped weapon is taken on the tick its `despawnMs` ends | Takes settle before the timer | The taker has it |
| P45 | A level loads with a dropped `auto` weapon where a player arrives | Restore the weapon, place the player, then the first touch pass | Whoever arrives on it counts as already there, and must leave before it is taken |
| P46 | An enemy is in hand at a save, then Continue, then put down, then saved and Continued again; or it is put down in a level it was carried into | Its place is recorded as emptied only while a save finds it in hand | In its own level it stands once where the map put it; in another level it is gone, as at any leaving |
