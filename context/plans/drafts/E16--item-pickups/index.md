# E16--item-pickups

Brief · resumable · Epic 16 · reads: `context/lib/entity_model.md` §2, §4, §7 · `context/lib/scripting.md` §1, §2, §11, §12 · `context/lib/networking.md` §Current contract, §What gates, and what replicates instead, §Version gates · `context/lib/build_pipeline.md` §Custom FGD · `context/lib/input.md` §2 · builds on `done/E16--wieldable-pickup-drop`, `done/E16--resource-grant-chokepoint`, `done/E16--per-player-currency` · read at dad04ed3 · evidence: `research.md`

## Problem
Requested capability (owner): mappers place items, or points where items appear, and players pick them up. The author of each item chooses whether walking over it or pressing `use` takes it. Weapons already do this. Nothing else can: a touch has one effect, taking a weapon into a slot, so health, ammo, armor, cash and keys need a trigger brush, and no spawner can create an item. The rules around a pickup are also missing. A grant cannot say it changed nothing, ammo has no limit, no prompt reaches the screen, and a taken item never returns. When done, an item is one descriptor saying what it gives and how it is taken. A mapper places it with one stock entity and no FGD work. The engine supplies the rules players expect and an author can override each one. Whether and when a taken item comes back is the author's rule: a timer, a kill count, shots fired, a level reload, or anything else a script can count.

## Decisions
**What an item is**
- **Items extend `components.touchable`; there is no second pickup system.** `done/E16--wieldable-pickup-drop` split a touch into facts, policy and effects so that later effects join it. A weapon in the world still is a weapon instance.
- **`gives` is a closed list of engine grants:** health, ammo, a defense layer, a store slot. Closed, because the engine must know beforehand whether a give would change anything; a reaction body cannot answer that. Anything else hangs off the `pickedUp` event. Amounts are a literal or a Number expression over the taker.
- **An item that would change nothing stays.** It is taken when any give would change the taker, and then every give applies, clamped, and the whole item is used up. A touchable with neither `gives` nor `weapon` (a key, a power-up) is always taken. `takeWhen`, a Bool over the taker read as a player-event condition reads it, replaces the rule. It cannot put a weapon into full slots.
- **One function answers "would this change anything" and applies the change**, for grants from items, reactions and policies alike. Prompt, refusal and grant then cannot disagree.
- **A weapon the player already owns is left, unless `ifOwned` lists what it gives instead.** That list follows the rules for `gives`.
- **`inventory.slots` is authored on the player descriptor: how many weapons a player carries, default 10**, the classic boomer-shooter loadout. An author may set 1 to 64. Number keys reach the first ten and the existing next/previous commands reach the rest. 64 is the engine's fixed ceiling, raised from ten so that no author meets it by accident; `research.md` §Slot ceiling has the cost.
- **`inventory.whenFull` is the author's rule for a `press` weapon when every slot is full:** `"leave"` (default), where `use` does not take it, or `"trade"`, where `use` trades it for the weapon in hand. An `auto` weapon always stays. A held weapon the player could not drop is never traded.
- **`trade_wieldable` is a new input command that trades on its own press, under either rule.** It is unbound by default, as `select_attack_mode_1` is. With a free slot it takes the weapon without giving one up. It takes only weapons. Holding a key to trade is then a binding, not engine behavior: the recipe in Scripting surface puts it on a one-second hold of the `use` key, which the shared-key rule (`input.md` §2) already allows.

**Ammo**
- **An ammo type is a `defineAmmoType` handle, and every type has a carry limit: `max`, default 250 rounds.** There is no unlimited setting; an author who wants more writes a larger number. Handles are registered in `defineMod`. Weapons, grants and items take the handle, and bare strings retire in the same change (`scripting.md` §1, Handles over strings). `max` is a literal or an expression, as a layer's capacity is, so upgrades work. This reverses the grant brief's "no cap", which waited for this authoring home.
- **Nothing puts a reserve above its limit:** no item, reaction, impact grant, starting loadout, restored save or joining player. A loadout, save or joiner above it is lowered to it with a warning, as a joiner's magazines and health already are. A `max` that drops during play takes no rounds away, but none enter until the reserve is below it. Weapons are kinder: a save holding more than `slots` keeps them all.

**Taking**
- **An `auto` item is checked every tick of overlap, not once on entry.** A player hurt while standing on a medkit gets it. This diverges from the earlier edge rule, whose purpose was to stop a dropped weapon returning at once. That guard stays: whoever overlaps a dropped item must leave before `auto` takes it.
- **`press` picks one item: the one nearest the player's line of sight** among those in reach that the player would take. Nearest-to-body cannot choose from a pile. An item the player would not take never blocks another.
- **One `use` press does one thing, and items come first.** A press with a pickable item goes to that item and does not also fire a use trigger or seam. Today it does all three. Under `whenFull: "trade"`, a `use` press that would only trade yields to a use trigger or seam in reach, so a gun lying at a switch cannot block it. `trade_wieldable` never works triggers or seams. This diverges from the earlier brief, because the prompt must state what the press does.
- **Radius defaults to 1 metre.** The current default of 40 is wrong for a world measured in metres.

**Placing**
- **`item_spawn` is a stock point entity naming an item, and it owns how that place hands the item out:** when it appears, whether it returns, and how many players may take it. It holds the item from level start, or waits empty for the `fire` command triggers already send. A fire while its item is still there does nothing, so one point never piles up items. `entity_spawner` stays for enemies.
- **Placing by classname still works, and behaves as an `item_spawn` that starts filled.** It reads the same keys.
- **`per_player` on the point lets every player take the item once.** It disappears only for those who have. Off by default: the first player to reach it takes it. Each taker of a weapon gets a fresh instance, a named divergence from the earlier brief's rule that an item goes to one player at most; that rule holds for every instance. A rejoining player does not take twice.
- **A dropped weapon belongs to no point.** One player takes it, and it never returns.
- **A point reports a take:** `on_taken` names a reaction in the map, and `getMapEntities("itemSpawn")` members have `on("taken", …)` and `fire()`, as triggers and spawners do. The reaction sees the taker as `on.activators`. Taking a key can spring an ambush.
- **Maps say where and how often; descriptors say what** (`entity_model.md` §4). Amount, radius, mode and `takeWhen` are never map keys, so a large medkit is its own descriptor. Timing and count per placement already are map keys on triggers, traps and spawners. On the descriptor they would make one weapon with two placements into two weapons.
- **Nothing of a taken item stays in the world:** no mesh, light or particles. A dropped weapon gets them back.

**Coming back**
- **A taken item comes back when something fills its point again, and the author picks what.** `fire` is the one primitive, callable from any reaction. The point makes a fresh item each time. A fire during a timer's wait fills it now. A fire on a `per_player` point returns the item to everyone who took it. Without a rule, a taken item stays gone until the level loads again.
- **`respawn_ms` is the timer rule, built in because it is common:** the item returns that long after it is taken, per player on a `per_player` point.
- **`shotFired(weapon?)` joins the player-event sources.** It fires once per shot, however many pellets, on the host. Kills, state thresholds, triggers and takes already have events; shots are the gap. With it, "back after N kills", "after N rounds" and "after a wave" are each a counter slot, a crossing and a `fire`.
- **`keep_taken` on the point makes a take outlast the level load:** the point is still empty when the level loads again. It follows `persist: "run"` slots exactly: whatever keeps, saves, restores or resets a run slot does the same to it. A `respawn_ms` wait starts over at the load. Off by default, because every other part of a map loads fresh and a level replayed from a hub would otherwise be bare.
- **`defineMod({ itemSpawns: { respawnMs, keepTaken } })` sets both for the whole game**, and a point's own key overrides it, as `movers.autoCloseMs` and `auto_close_ms` do. A game's return policy is then one line.
- **The kept record is the first section of the roadmap's per-map record** (`networking.md` §Session-state ledger, Durable ledger), keyed by map, so that "Revisited-map state" adds enemies and doors beside it.

**Co-op**
- **`credits` on the item says who receives its gives:** `"taker"` (default), or `"everyone"`, where one take credits every player, for shared cash. `"everyone"` on a weapon fails load. On a `per_player` point it would pay everyone once per player, so the point warns and hands the item out once. The host decides every take.
- **The host sends each player the item their `use` would take and the weapon `trade_wieldable` would take**, owner-private. A client cannot work it out: it lacks its own reserves by type. The prompt trails by about a round trip; the take is never predicted.
- **After the first send, the host resends only the parts of a pawn's tuning that changed:** one weapon's row, movement, environment, life states, or the switch speed. Today any change resends every carried weapon, so a pickup costs more the more a player carries, and pickups and trades make it frequent (`research.md` §Tuning traffic). A client still receives the whole at participation, and still predicts only with the host's numbers.

**Feedback**
- **The prompt is HUD state, not an engine widget:** `player.pickup.available`, `.label` and `.swaps` for `use`, and `player.trade.available` and `.label` for `trade_wieldable`. `.swaps` is true when `use` would trade. Label text comes from the item's `label`, else its canonical name.
- **`pickedUp(item?)` is a player-event source**, beside `assistReceived()`. It fires for the taker after the gives land, and only when something was taken. `sound` plays at the item for everyone in earshot.

**Non-goals**
- Enemies dropping loot: needs its own rules for chance, scatter and cleanup. It reuses the item spawn this brief builds; roadmap entry at promotion.
- Item cards comparing stats, and per-instance rolls: augments own rolled stats. World-anchored prompts wait for those cards.
- Health above maximum: a defense layer already models a second pool.
- Items settling to the floor or riding lifts: an item stays where the mapper put it, as props do.
- Remembering dead enemies, opened doors or dropped weapons across a level load: roadmap "Revisited-map state".
- Generating FGD classes from descriptors: `item_spawn` removes the need.
- Changing when a pickup switches the weapon in hand: only into empty hands, or by trading.
- Mod-defined input commands, and a script deciding a press: a reaction cannot run on a client before the host answers.

### Scripting surface
```ts
// items.ts
import { defineAmmoType, defineEntity, defineReaction, getGameState, give, pickedUp, players, read } from "postretro";
import type { PlayerEventParams } from "postretro";
import { flashScreen } from "postretro/ui";
import { armor } from "./defenses";
import { wallet } from "./wallet"; // a perOwner number slot, `cash`

const { player } = getGameState();

export const shells = defineAmmoType({ max: 50 });
export const bullets = defineAmmoType(); // carries up to 250

// Walk over it. Stays on the floor at full health.
export const medkit = defineEntity({
  canonicalName: "medkit",
  components: {
    mesh: { model: "models/items/medkit.gltf" },
    touchable: { gives: [give.health(25)], sound: "items/medkit" },
  },
});

export const cash = defineEntity({
  canonicalName: "cash",
  components: {
    mesh: { model: "models/items/cash.gltf" },
    touchable: { gives: [give.slot(wallet.cash, 10)], credits: "everyone" },
  },
});

// Press use. Only offered below half health.
export const fieldKit = defineEntity({
  canonicalName: "field_kit",
  components: {
    mesh: { model: "models/items/field_kit.gltf" },
    touchable: {
      mode: "press", label: "Field kit", radius: 1.2,
      gives: [give.health(100), give.layer(armor, 50)],
      takeWhen: read(player.health).lt(50),
    },
  },
});

// A weapon gives itself. A second one is shells.
export const shotgun = defineEntity({
  canonicalName: "shotgun",
  components: {
    weapon: { /* … */ resource: { kind: "ammo", type: shells, magazine: 8, reserve: 16 } },
    mesh: { model: "models/shotgun.gltf" },
    touchable: { mode: "press", label: "Shotgun", ifOwned: [give.ammo(shells, 8)] },
  },
});

const healed = defineReaction((_on: PlayerEventParams) => flashScreen([0, 1, 0, 0.2], 150));
export const pickupEvents = [players().on(pickedUp(medkit), [healed])];
// defineMod({ ammoTypes: [shells], entities: [medkit, cash, …], reactions: [healed], playerEvents: pickupEvents })

// a level script; the map's item_spawn carries _tags "vault_key"
import { defineReaction, getMapEntities } from "postretro";
import type { ItemTakenParams } from "postretro";
const ambush = defineReaction((on: ItemTakenParams) => on.activators.damage(5));
export function setupLevel() {
  return {
    reactions: [ambush],
    itemEvents: getMapEntities("itemSpawn", { tag: "vault_key" }).map((s) => s.on("taken", [ambush])),
  };
}

// Ways back for the arena's medkits, in a level script. Pick one or combine them.
import { defineStore, entersLifeState, npcs, shotFired, updateState } from "postretro";
import { onStateCrossing } from "postretro/ui";
const hunt = defineStore("hunt", {
  kills: { type: "number", default: 0, network: "shared" },
  shots: { type: "number", default: 0, network: "shared" },
});
const medkits = getMapEntities("itemSpawn", { tag: "arena_health" });
const countKill = defineReaction("hunt.countKill", updateState(hunt.kills, read(hunt.kills).plus(1)));
const countShot = defineReaction("hunt.countShot", updateState(hunt.shots, read(hunt.shots).plus(1)));
const restock = defineReaction("hunt.restock", [
  updateState(hunt.kills, 0), updateState(hunt.shots, 0), medkits.map((m) => m.fire()),
]);
// npcEvents:    [npcs().on(entersLifeState("dead"), [countKill])]
// playerEvents: [players().on(shotFired(), [countShot])]
// crossings:    [onStateCrossing(read(hunt.kills).ge(20), [restock]),
//                onStateCrossing(read(hunt.shots).ge(200), [restock])]
// Or a timer for the whole game: defineMod({ itemSpawns: { respawnMs: 30000 } })
// Or gone for the whole run:     defineMod({ itemSpawns: { keepTaken: true } })

// input.ts. Recipe: tap E to pick up, hold E for a second to trade when full.
import { configureCommand } from "postretro";
// player.ts:  components: { inventory: { loadout: [shotgun], slots: 6, whenFull: "leave" } }
export const holdToTrade = configureCommand("trade_wieldable", {
  label: "Swap weapon",
  keyboardMouse: [{ input: "KeyE", activator: "hold", threshold: 1 }], // seconds
  gamepad: [{ input: "west", activator: "hold", threshold: 1 }],
});

// hud.ts
import { getGameState } from "postretro";
import { Glyph, HStack, Text, stateEquals } from "postretro/ui";
const { pickup, trade } = getGameState().player;
export const pickupPrompt = HStack({ visibleWhen: stateEquals(pickup.available, true) }, [
  Glyph({ command: "use" }), Text({ content: "", bind: pickup.label }),
]);
export const tradePrompt = HStack({ visibleWhen: stateEquals(trade.available, true) }, [
  Text({ content: "HOLD" }), Glyph({ command: "trade_wieldable" }), Text({ content: "", bind: trade.label }),
]);
```
```
item_spawn   item "shotgun"   respawn_ms "30000"   per_player "1"   keep_taken "0"
```
Luau mirrors the scripts: `Postretro.defineAmmoType("shells", { max = 50 })`, `Postretro.give.health(25)`, `Postretro.pickedUp(medkit)`, `Postretro.shotFired()`.

## Acceptance
### Automated
**Surface**
- [ ] The example, completed into a `content/dev` script in TS and Luau, lowers to the same descriptors, and each of its items is taken as its comment says.
- [ ] Each of these fails load naming the key path: a bare-string ammo type, an unregistered handle, `ifOwned` without `weapon`, `gives` beside `weapon`, `credits: "everyone"` beside `weapon`, a negative or non-finite literal amount, a literal `max` that is not a whole number of at least 1, `inventory.slots` outside 1 to 64, an unknown `whenFull`.

**Taking and refusing**
- [ ] A 25-point medkit: at 100/100 it stays; at 99 it is taken and health is 100; at 50 health is 75.
- [ ] A player standing on a medkit at full health takes it on the first touch pass after being hurt, without moving.
- [ ] Two medkits entered on one tick at 90/100: one is taken, one stays.
- [ ] Ammo at its carry limit stays. One round below, it is taken and the reserve equals the limit. A type with no authored `max` stops at 250. Of two gives with only one useful, the item is taken.
- [ ] `takeWhen` false refuses a useful item; true takes a useless one. An item with neither `gives` nor `weapon` is taken once.
- [ ] A carry limit holds for reaction grants, impact grants, loadout seeding, a restored save and a joiner's gear; the last three warn when they lower a reserve. A `max` expression that falls below the reserve takes nothing, and nothing enters until the reserve is under it.
- [ ] A save holding more weapons than `slots` restores them all, and no weapon is acquired until one is gone.
- [ ] A player whose life state forbids touch takes nothing and has no prompt.
- [ ] With `radius` omitted, an item 2 m from the player's capsule is out of reach and one 0.5 m away is in reach.

**Weapons**
- [ ] An owned shotgun with `ifOwned` gives shells and is gone. At the shell limit it stays. Without `ifOwned` it stays.
- [ ] With `slots` omitted, a player carries ten weapons and an eleventh stays. With `slots: 64`, a client's sixty-fourth weapon is reached by cycling, fires, charges through a vault if authored to, and survives a save, a level change and a reconnect.
- [ ] With `slots: 2` and both full, under `whenFull: "trade"`, pressing `use` on a shotgun puts it in hand and leaves the old weapon in the world with its magazine and mode. A second press trades back. Under `"leave"`, and with `whenFull` omitted, the press takes nothing and only the trade prompt shows. An `auto` weapon stays under both. A held weapon with no `touchable` is not traded and no prompt shows.
- [ ] `trade_wieldable` trades under both rules, takes a weapon into a free slot without giving one up, ignores items that are not weapons, and works no trigger or seam. Unbound, it changes nothing.
- [ ] The recipe: a tap of E takes a medkit or a weapon that fits; a hold of one second trades when full, once, and never also taps; a release at 0.9 s taps. A connected client sees the same.
- [ ] A dropped `auto` weapon is not retaken while the dropper, or anyone else already there, stands on it. After leaving and returning, it is.

**Choosing**
- [ ] Of two `press` items in reach, the one nearer the line of sight is prompted and taken, even when the other is closer to the body. A useless item nearer the line of sight does not block a useful one.
- [ ] One press takes one item. With an item prompted inside a use trigger and a use seam, the press takes the item and fires neither. With no item prompted, both act as today. With slots full under `"trade"`, a weapon beside a switch shows no prompt and the press works the switch; away from the switch, it prompts and trades.

**Placement and return**
- [ ] A map with one `item_spawn` and no project FGD compiles, loads and yields its item. An empty point yields nothing until fired, one item per fire, and nothing on a fire while its item remains. An unknown or non-touchable name warns once and yields nothing.
- [ ] With `respawn_ms`, the item is absent one tick before the delay and present at it. A player standing on the point takes it on that tick if useful. A traded or dropped weapon never respawns; its point refills once. Two points naming one shotgun, one returning and one not, hand out the same weapon: a player who took either owns both.
- [ ] The kill, shot and mod-wide timer rules in the example each refill the taken medkits and do nothing to one still there. A shotgun blast counts one shot, a three-round burst three, a dry fire none. Two fires on one tick give one item. A fire on a `per_player` point returns the item to each taker.
- [ ] A taken `keep_taken` point is empty after a seam crossing and return, `restartLevel`, and Continue from a later save; full after Continue from an earlier save and after a new run. One refilled before leaving is full. With `respawn_ms`, it fills that long after the load. A point without it is full on every load. The mod default applies where the key is absent, and an explicit `0` turns it off.
- [ ] A save written before this change, and one whose map has since moved or lost a kept point, both load; the lost point's record is dropped.
- [ ] `on_taken`, `on("taken")` and `pickedUp` each fire once per take, after the gives, with the taker as subject, and never on a refusal. `pickedUp(medkit)` ignores other items; `pickedUp()` hears all.
- [ ] A weapon carrying a light and an emitter leaves neither behind when taken, and shows both again when dropped.

**Co-op** (host and two clients)
- [ ] Two players contending on one tick for an ordinary point give one take. A `credits: "everyone"` item credits each player once, with one of them already at the limit.
- [ ] A `per_player` point: each player takes once; the item disappears for the taker, host included, and stays for the others; a later joiner may take it; a player who disconnects and rejoins may not, nor one who takes from a `keep_taken` point and returns to the level. With `respawn_ms`, it returns to each taker on their own timer. A weapon taken there and dropped goes to one player. With a `credits: "everyone"` item, the point warns once and gives one take.
- [ ] A client's prompt names the item the host would give that press, reaches no other peer, and clears when the item is taken by someone else. An item with no `label` shows its canonical name.
- [ ] A pickup, a drop, a trade and a mode change each send the rows of the slots they touch and no other. A switch-speed change and a level-gravity change send no weapon row. Carrying 63 other weapons adds nothing to a pickup's update.
- [ ] After each of those, and after a pickup and a mode change on one tick, a lost and resent update, a same-name weapon replacing another in its slot, and a demotion and return, the client's installed tuning equals the host's. An update to one weapon neither cancels nor retimes a switch or shot on another.
- [ ] An update that fails to decode, or arrives with nothing installed, leaves the client predicting nothing, as a malformed payload does today.
- [ ] Peers on the previous wire version or tuning epoch are refused, as today.

**Capacity**
- [ ] A stress fixture with 1,000 placed items and four players: the touch pass allocates nothing for items no player overlaps. Its time per tick is reported.
- [ ] Reported, for a client carrying 10 and 64 weapons: bytes of the first tuning send, of a pickup's update, and per second under a switch speed that changes every tick; and the host's time per frame to find changed tuning.

### Manual
- [ ] Dev map with a medkit, shells, armor, cash, a key that opens an ambush, a triggered `item_spawn` and three weapons in a pile: automatic items feel immediate, and the prompt follows the look between the three weapons.
- [ ] Two machines at 150 ms RTT, at the first playable co-op slice: prompts match what presses take, `per_player` weapons vanish only for their taker, and pickup sounds are heard by both. Settings and observations recorded.
- [ ] `docs/` carries recipes for hold-to-trade and for each way back in the example.
- [ ] `docs/level_design.md` and `docs/scripting-reference.md` take a reader holding only a bundle from no item to a placed one.

## Path
- Touch: `TouchSystem`, `touch_facts`, `default_touch_policy`, `press_claims`, `apply_effects`, `remove_world_item_components`, `acquire_wieldable_at` in `crates/sim`. Item choice must run before the trigger stage in `sim/tick.rs` to route the press.
- Grants: `crates/entities/src/components/grant.rs`; `GrantOutcome` gains a no-change result. `seed_weapon_reserve` is the seeding path, `restore_carried_reserve` the restore path.
- Expressions over the taker: `PlayerConditionScope`. Handles and binding names: `defineDefenseLayer`. Builder namespace: `activation`.
- Slots: raise `WIELDABLE_SLOT_CAPACITY` to 64 and keep the fixed arrays; the authored limit is a check at acquisition. Two things break past 32, both in `research.md` §Slot ceiling: serde's array support and `VaultSparedCharges`. The constant's comment ties it to the number row, and that tie ends here.
- Tuning: `SentTuning`, `tuning_payload_for_pawn` and `host_resend_changed_tuning` on the host, `replace_client_tuning` on the client. Control is reliable and ordered, so an update always follows its whole. The host now clones and compares every row for every client each frame; at 64 rows, detect changes without building the payload.
- Trading: `trade_wieldable` follows `drop` through input, the wire command and the tick. `assist` defaults to a hold on the same key, and a key carries one hold, so in a game with revives the recipe needs another key until `drafts/input-contextual-priority` makes `assist` a press.
- Kept takes: the run save in `coop--character-and-run-saves`; the ledger document already allows named sections and readers skip unknown ones.
- Dev weapons with starting reserves of 400 and 600 need a `max`.
- Points: `SpawnerComponent`, `resolve_spawners_for_level`, `resolved_spawner_mesh_models` (models must preload), `TriggerCommand::Fire`.
- Events: `PlayerEventTrigger` and `player_events/assist_sources.rs`, for `pickedUp` and `shotFired`.
- Per-player disappearance: `exclude_entity_for_client` sends no removal, so a client that already has the item keeps drawing it. Per-player points need a removal record. The host's own view needs its own hiding.
- `drafts/input-contextual-priority` asks where a client's `use` availability comes from. The prompted item answers its item part.
- Shape chosen: declared gives with a derived refusal. Strongest rival: `definePickup` with `when`/`do` rows, as impact policies have; more general, but every medkit would restate the full-health check.
- First slice: single player, a medkit and shells through `item_spawn`, refused when useless. It falsifies the one-function grant seam everything else rests on.
- Split first, own commit: `sim/touch.rs` (mostly tests) and `sim/tick.rs`.

## Boundary inventory
| Name | Rust | Wire | TS / Luau | FGD KVP |
|---|---|---|---|---|
| Item block | `TouchableDescriptor` | descriptor data | `touchable`: `mode`, `radius`, `label`, `gives`, `takeWhen`, `ifOwned`, `credits`, `sound` | n/a |
| Gives | closed enum | `kind`: `"health"`, `"ammo"`, `"layer"`, `"slot"` | `give.health`, `.ammo`, `.layer`, `.slot` | n/a |
| Who is credited | closed enum | `"taker"`, `"everyone"` | same | n/a |
| Ammo type | registered name and `max` | name string, as today; the host applies `max` | `defineAmmoType`; `ammoTypes` in `defineMod` | n/a |
| Weapon slots | fields on the inventory descriptor | tuning rows by slot, §Wire format | `inventory.slots`, `inventory.whenFull`: `"leave"`, `"trade"` | n/a |
| Trade command | `Command`, `Action` variants | §Wire format | `"trade_wieldable"` | n/a |
| Shot event | `PlayerEventTrigger` variant | `"shotFired"` | `shotFired(weapon?)` | n/a |
| Item point defaults | mod defaults struct | n/a | `itemSpawns: { respawnMs, keepTaken }` in `defineMod` | n/a |
| Pickup event | `PlayerEventTrigger` variant | `"pickedUp"` | `pickedUp(item?)` | n/a |
| Prompted item | optional facts on the recipient's own pawn record | §Wire format | `player.pickup.available`, `.label`, `.swaps`; `player.trade.available`, `.label` | n/a |
| Item taken event | taker as activators, and the point | not replicated | `ItemTakenParams`; `itemEvents` on `LevelManifest` | n/a |
| Item point | point component | not replicated | `getMapEntities("itemSpawn")`: `fire()`, `on("taken", fire)` | `item_spawn`: `item`, `start_empty` (0/1), `respawn_ms`, `per_player` (0/1), `keep_taken` (blank inherits, 0/1), `on_taken` |

## Wire format
Every message is bitcode, which fixes integer width, lengths and byte order. Tuning is the exception: JSON the net crate carries as opaque bytes. Snapshot, command and tuning layouts change, so `SNAPSHOT_VERSION`, `WIRE_VERSION` and the tuning epoch all advance.
- **Prompted item:** an optional struct on the recipient's own pawn record, in both `FullBaseline` and `Delta`, as `WireAssistFacts` is. Fields in order: `use_item: Option<NetworkId>`, `use_trades: bool`, `trade_item: Option<NetworkId>`. Absent means no prompt of either kind. On any other record it is invalid.
- **Trade press:** `trade_pressed: bool` on the movement command, directly after the drop press.
- **Tuning:** the existing `Tuning` Control message, so no message is added. Its JSON leads with `epoch`, then is either the whole payload or an update. An update holds only changed parts: `movement`, `environment`, life-state names, profiles and revision together, `weapon_switch_speed`, and `rows`, a list of slot index and row, where a null row empties the slot. An absent part is unchanged. The spawn slot travels only in the whole.
- **Per-player removal:** the existing `Despawn` record, sent to one recipient and resent until acked. The entity stays live for everyone else.
- **Kept takes (save, not wire):** a named section of the run's ledger document, a list of maps by catalog id. Each map lists its emptied points by item name and authored position, so an edit elsewhere in the map disturbs no record. A `per_player` entry lists its takers' seat claims; an ordinary entry has none. A missing section means nothing was taken. An entry matching no point is dropped.

## Open questions
- The modder-facing names and shape in Scripting surface, `item_spawn` and its keys included. The owner is reviewing them. Rivals in `research.md` §Surface. — owner — **blocks build**
- How `sound` reaches other peers: an observer cue or the despawn record — **delegated**.
