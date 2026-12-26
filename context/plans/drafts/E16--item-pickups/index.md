# E16--item-pickups

Brief · resumable · Epic 16 · reads: `context/lib/entity_model.md` §2, §4, §7 · `context/lib/scripting.md` §1, §2, §11, §12 · `context/lib/networking.md` §Current contract, §What gates, and what replicates instead, §Version gates · `context/lib/build_pipeline.md` §Custom FGD · `context/lib/input.md` §2 · builds on `done/E16--wieldable-pickup-drop`, `done/E16--resource-grant-chokepoint`, `done/E16--per-player-currency` · read at dad04ed3 · evidence: `research.md`

## Problem
Requested capability (owner): mappers place items, or points where items appear, and players pick them up. The author of each item chooses whether walking over it or pressing `use` takes it. Weapons already do this. Nothing else can: a touch has one effect, taking a weapon into a slot, so health, ammo, armor, cash and keys need a trigger brush, and no spawner can create an item. The rules around a pickup are also missing. A grant cannot say it changed nothing, ammo has no limit, no prompt reaches the screen, and a taken item never returns. When done, an item is one descriptor saying what it gives and how it is taken. A mapper places it with one stock entity and no FGD work. The engine supplies the rules players expect, and an author overrides each one in the descriptor.

## Decisions
**What an item is**
- **Items extend `components.touchable`; there is no second pickup system.** `done/E16--wieldable-pickup-drop` split a touch into facts, policy and effects so that later effects join it. A weapon item still is the weapon instance.
- **`gives` is a closed list of engine grants:** health, ammo, a defense layer, a store slot. Closed, because the engine must know beforehand whether a give would change anything; a reaction body cannot answer that. Anything else hangs off the `pickedUp` event. Amounts are a literal or a Number expression over the taker.
- **An item that would change nothing stays.** It is taken when any give would change the taker, and then every give applies, clamped, and the whole item is used up. A touchable with neither `gives` nor `weapon` (a key, a power-up) is always taken. `takeWhen`, a Bool over the taker read as a player-event condition reads it, replaces the rule. It cannot put a weapon into full slots.
- **One function answers "would this change anything" and applies the change**, for grants from items, reactions and policies alike. Prompt, refusal and grant then cannot disagree.
- **A weapon the player already owns is left, unless `ifOwned` lists what it gives instead.** That list follows the rules for `gives`.
- **`inventory.slots` limits carried weapons, 1 to 10, default 10.** Choosing between weapons needs a limit. With all slots full, a `press` weapon trades places with the weapon in hand, and an `auto` weapon stays. A held weapon the player could not drop is not traded.

**Ammo**
- **An ammo type is a `defineAmmoType` handle with an optional `max`**, registered in `defineMod`. Weapons, grants and items take the handle, and bare strings retire in the same change (`scripting.md` §1, Handles over strings). `max` is a literal or an expression, as a layer's capacity is, so upgrades work. This reverses the grant brief's "no cap", which waited for this authoring home.
- **A cap limits what enters a reserve and removes nothing.** Loadout seeding respects it. Restored saves and a lowered `max` leave the balance alone. `inventory.slots` treats a restored loadout the same way.

**Taking**
- **An `auto` item is checked every tick of overlap, not once on entry.** A player hurt while standing on a medkit gets it. This diverges from the earlier edge rule, whose purpose was to stop a dropped weapon returning at once. That guard stays: whoever overlaps a dropped item must leave before `auto` takes it.
- **`press` picks one item: the one nearest the player's line of sight** among those in reach that the player would take. Nearest-to-body cannot choose from a pile. An item the player would not take never blocks another.
- **One `use` press does one thing.** A press with a pickable item goes to that item and does not also fire a use trigger or seam. Today it fires all three. This diverges from the earlier brief, because the prompt must state what the press does.
- **Radius defaults to 1 metre.** The current default of 40 is wrong for a world measured in metres.

**Placing**
- **`item_spawn` is a stock point entity naming an item.** It holds the item from level start, or waits empty for the `fire` command triggers already send. A fire while its item is still there does nothing, so one point never piles up items. `entity_spawner` stays for enemies.
- **Placing by classname still works, and behaves as an `item_spawn` that starts filled.**
- **`respawnMs` returns an item to its point that long after it is taken.** Absent, it never returns. Dropped weapons never respawn.
- **`on_taken` on the point names a reaction**, run as a trigger's `on_fire` is, with the taker as `on.activators`. Taking a key can spring an ambush.
- **Maps place and select; descriptors tune** (`entity_model.md` §4). Amount, radius, mode and respawn are never map keys. A large medkit is its own descriptor.
- **Nothing of a taken item stays in the world:** no mesh, light or particles. A dropped weapon gets them back.

**Co-op**
- **`coop` says who benefits:** `"one"` (default), the taker; `"everyone"`, one take credits every player; `"each"`, every player may take it once, and it disappears only for those who have. The host decides every take, and a rejoining player does not take twice. A weapon taken as `"each"` gives that player its own instance, and `respawnMs` then runs per player. A dropped weapon is always `"one"`, or dropping would copy it. `"everyone"` on a weapon fails load.
- **The host sends each player the one item their press would take**, owner-private. A client cannot work it out: it lacks its own reserves by type. The prompt trails by about a round trip; the take is never predicted.

**Feedback**
- **The prompt is HUD state, not an engine widget:** `player.pickup.available`, `.label` and `.swaps`. Label text comes from the item's `label`, else its canonical name.
- **`pickedUp(item?)` is a player-event source**, beside `assistReceived()`. It fires for the taker after the gives land, and only when something was taken. `sound` plays at the item for everyone in earshot.

**Non-goals**
- Enemies dropping loot: needs its own rules for chance, scatter and cleanup. It reuses the item spawn this brief builds; roadmap entry at promotion.
- Item cards comparing stats, and per-instance rolls: augments own rolled stats. World-anchored prompts wait for those cards.
- Health above maximum: a defense layer already models a second pool.
- Items settling to the floor or riding lifts: an item stays where the mapper put it, as props do.
- Remembering taken items across a level reload: roadmap "Revisited-map state".
- Generating FGD classes from descriptors: `item_spawn` removes the need.
- Changing when a pickup switches the weapon in hand: only into empty hands, or by trading.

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

// Walk over it. Stays on the floor at full health.
export const medkit = defineEntity({
  canonicalName: "medkit",
  components: {
    mesh: { model: "models/items/medkit.gltf" },
    touchable: { gives: [give.health(25)], sound: "items/medkit", respawnMs: 30000 },
  },
});

export const cash = defineEntity({
  canonicalName: "cash",
  components: {
    mesh: { model: "models/items/cash.gltf" },
    touchable: { gives: [give.slot(wallet.cash, 10)], coop: "everyone" },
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
    touchable: { mode: "press", label: "Shotgun", ifOwned: [give.ammo(shells, 8)], coop: "each" },
  },
});

const healed = defineReaction((_on: PlayerEventParams) => flashScreen([0, 1, 0, 0.2], 150));
export const itemEvents = [players().on(pickedUp(medkit), [healed])];
// defineMod({ ammoTypes: [shells], entities: [medkit, cash, …], reactions: [healed], playerEvents: itemEvents })

// hud.ts
import { getGameState } from "postretro";
import { Glyph, HStack, Text, stateEquals } from "postretro/ui";
const { pickup } = getGameState().player;
export const pickupPrompt = HStack({ visibleWhen: stateEquals(pickup.available, true) }, [
  Glyph({ command: "use" }), Text({ content: "", bind: pickup.label }),
]);
```
Luau mirrors it: `Postretro.defineAmmoType("shells", { max = 50 })`, `Postretro.give.health(25)`, `Postretro.pickedUp(medkit)`.

## Acceptance
### Automated
**Surface**
- [ ] The example, completed into a `content/dev` script in TS and Luau, lowers to the same descriptors, and each of its items is taken as its comment says.
- [ ] Each of these fails load naming the key path: a bare-string ammo type, an unregistered handle, `ifOwned` without `weapon`, `gives` beside `weapon`, `coop: "everyone"` beside `weapon`, a negative or non-finite literal amount, `max` or `respawnMs`, `inventory.slots` outside 1 to 10.

**Taking and refusing**
- [ ] A 25-point medkit: at 100/100 it stays; at 99 it is taken and health is 100; at 50 health is 75.
- [ ] A player standing on a medkit at full health takes it on the first touch pass after being hurt, without moving.
- [ ] Two medkits entered on one tick at 90/100: one is taken, one stays.
- [ ] Ammo at its cap stays. One round below, it is taken and the reserve equals the cap. An uncapped type is always taken. Of two gives with only one useful, the item is taken.
- [ ] `takeWhen` false refuses a useful item; true takes a useless one. An item with neither `gives` nor `weapon` is taken once.
- [ ] A cap holds for reaction grants, impact grants and loadout seeding. A save above the cap restores in full, and nothing more enters until it falls below. A save holding more weapons than `slots` restores them all, and no weapon is acquired until one is gone.
- [ ] A player whose life state forbids touch takes nothing and has no prompt.
- [ ] With `radius` omitted, an item 2 m from the player's capsule is out of reach and one 0.5 m away is in reach.

**Weapons**
- [ ] An owned shotgun with `ifOwned` gives shells and is gone. At the shell cap it stays. Without `ifOwned` it stays.
- [ ] With `slots: 2` and both full, pressing on a shotgun puts it in hand and leaves the old weapon in the world with its magazine and mode. A second press trades back. An `auto` weapon stays. A held weapon with no `touchable` is not traded and no prompt shows.
- [ ] A dropped `auto` weapon is not retaken while the dropper, or anyone else already there, stands on it. After leaving and returning, it is.

**Choosing**
- [ ] Of two `press` items in reach, the one nearer the line of sight is prompted and taken, even when the other is closer to the body. A useless item nearer the line of sight does not block a useful one.
- [ ] One press takes one item. With an item prompted inside a use trigger and a use seam, the press takes the item and fires neither. With no item prompted, both act as today.

**Placement and return**
- [ ] A map with one `item_spawn` and no project FGD compiles, loads and yields its item. An empty point yields nothing until fired, one item per fire, and nothing on a fire while its item remains. An unknown or non-touchable name warns once and yields nothing.
- [ ] With `respawnMs`, the item is absent one tick before the delay and present at it. A player standing on the point takes it on that tick if useful. A traded or dropped weapon never respawns; its point refills once. A pending return does not cross a level restart.
- [ ] `on_taken` and `pickedUp` each fire once per take, after the gives, with the taker as subject, and never on a refusal. `pickedUp(medkit)` ignores other items; `pickedUp()` hears all.
- [ ] A weapon carrying a light and an emitter leaves neither behind when taken, and shows both again when dropped.

**Co-op** (host and two clients)
- [ ] `"one"`: two players contending on one tick give one take. `"everyone"`: each player is credited once, one of them at a cap included. `"each"`: each takes it once; it disappears for the taker, host included, and stays for the others; a later joiner may take it; a player who disconnects and rejoins may not. With `respawnMs`, it returns to each taker on their own timer. An `"each"` weapon that is dropped goes to one player.
- [ ] A client's prompt names the item the host would give that press, reaches no other peer, and clears when the item is taken by someone else. An item with no `label` shows its canonical name.
- [ ] Peers on the previous wire version are refused at join.

**Capacity**
- [ ] A stress fixture with 1,000 placed items and four players: the touch pass allocates nothing for items no player overlaps. Its time per tick is reported.

### Manual
- [ ] Dev map with a medkit, shells, armor, cash, a key that opens an ambush, a triggered `item_spawn` and three weapons in a pile: automatic items feel immediate, and the prompt follows the look between the three weapons.
- [ ] Two machines at 150 ms RTT, at the first playable co-op slice: prompts match what presses take, `"each"` weapons vanish only for their taker, and pickup sounds are heard by both. Settings and observations recorded.
- [ ] `docs/level_design.md` and `docs/scripting-reference.md` take a reader holding only a bundle from no item to a placed one.

## Path
- Touch: `TouchSystem`, `touch_facts`, `default_touch_policy`, `press_claims`, `apply_effects`, `remove_world_item_components`, `acquire_wieldable_at` in `crates/sim`. Item choice must run before the trigger stage in `sim/tick.rs` to route the press.
- Grants: `crates/entities/src/components/grant.rs`; `GrantOutcome` gains a no-change result. `seed_weapon_reserve` is the seeding path, `restore_carried_reserve` the restore path.
- Expressions over the taker: `PlayerConditionScope`. Handles and binding names: `defineDefenseLayer`. Builder namespace: `activation`.
- Points: `SpawnerComponent`, `resolve_spawners_for_level`, `resolved_spawner_mesh_models` (models must preload), `TriggerCommand::Fire`.
- Events: `PlayerEventTrigger` and `player_events/assist_sources.rs`.
- Per-player disappearance: `exclude_entity_for_client` sends no removal, so a client that already has the item keeps drawing it. This needs a removal record. The host's own view needs its own hiding.
- `drafts/input-contextual-priority` asks where a client's `use` availability comes from. The prompted item answers its item part.
- Shape chosen: declared gives with a derived refusal. Strongest rival: `definePickup` with `when`/`do` rows, as impact policies have; more general, but every medkit would restate the full-health check.
- First slice: single player, a medkit and shells through `item_spawn`, refused when useless. It falsifies the one-function grant seam everything else rests on.
- Split first, own commit: `sim/touch.rs` (mostly tests) and `sim/tick.rs`.

## Boundary inventory
| Name | Rust | Wire | TS / Luau | FGD KVP |
|---|---|---|---|---|
| Item block | `TouchableDescriptor` | descriptor data | `touchable`: `mode`, `radius`, `label`, `gives`, `takeWhen`, `ifOwned`, `respawnMs`, `coop`, `sound` | n/a |
| Gives | closed enum | `kind`: `"health"`, `"ammo"`, `"layer"`, `"slot"` | `give.health`, `.ammo`, `.layer`, `.slot` | n/a |
| Recipients | closed enum | `"one"`, `"everyone"`, `"each"` | same | n/a |
| Ammo type | registered name and `max` | name string, as today | `defineAmmoType`; `ammoTypes` in `defineMod` | n/a |
| Slot limit | field on the inventory descriptor | per the tuning payload if a client needs it | `inventory.slots` | n/a |
| Pickup event | `PlayerEventTrigger` variant | `"pickedUp"` | `pickedUp(item?)` | n/a |
| Prompted item | optional facts on the recipient's own pawn record | §Wire format | `player.pickup.available`, `.label`, `.swaps` | n/a |
| Item point | point component | not replicated | n/a | `item_spawn`: `item`, `start_empty` (0/1), `on_taken` |

## Wire format
Every message is bitcode, which fixes integer width, lengths and byte order. Two layouts change, so `SNAPSHOT_VERSION` and `WIRE_VERSION` both advance.
- **Prompted item:** an optional struct on the recipient's own pawn record, in both `FullBaseline` and `Delta`, as `WireAssistFacts` is. Fields in order: `item: NetworkId`, `trades: bool`. Absent means no prompt. On any other record it is invalid.
- **Per-player removal:** the existing `Despawn` record, sent to one recipient and resent until acked. The entity stays live for everyone else.

## Open questions
- The modder-facing names and shape in Scripting surface, `item_spawn` and its keys included. Recommendation: as written; rivals in `research.md` §Surface. — owner — **blocks build**
- Whether ammo types become handles with caps in this brief, breaking every weapon that names a string. Recommendation: yes. Without a cap, ammo never refuses, and the migration only grows. — owner — **blocks build**
- Whether one `use` press does one thing, items first. Recommendation: yes. — owner — **blocks build**
- Whether `"each"` ships now, and which `coop` value is the default. Recommendation: ship it, default `"one"`. One shotgun for four players is the oldest co-op complaint, but a single default keeps ammo scarce unless the author says otherwise. — owner — **blocks build**
- Whether `inventory.slots` and trading ship here. Recommendation: yes; without a limit there is no choice to make at a weapon. — owner — **blocks build**
- How `sound` reaches other peers: an observer cue or the despawn record — **delegated**.
