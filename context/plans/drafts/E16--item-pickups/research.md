# Research — item pickups

Derivation for `index.md`. Read at dad04ed3. Items marked † come from a research agent's report and were not re-read by the drafter.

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
| Ammo carry limit | Per ammo type; GZDoom adds a backpack maximum | `defineAmmoType({ max })`, expression allowed |
| Owned weapon | Ammo in Doom, Half-Life, Quake III | `ifOwned`, explicit |
| Slots full | HL2's single-primary mode: Use drops and equips | Trade on `press` |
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

**Ammo carry limits, rival: a map on the player descriptor**, `ammo: { max: { "bullets.light": 200 } }`. No migration. The type name stays a string repeated across weapon, grant and limit, where a typo makes a silent second pool.

**Respawn and once-per-player, rival: on the descriptor.** One place to look. A weapon's name is its identity: ownership (`owned_count`) and `mesh.mounts` key on it. A shotgun that returns in an arena and one that does not in a campaign would be two weapons, both carryable, each needing mounts, with `ifOwned` and `pickedUp(shotgun)` missing the twin. The point already owns the timer, and per-placement timing has precedent: `rearm_ms`, `interval_ms`, `auto_close_ms`.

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
- `per_player`: the item stays for the level, because a later joiner may still take it. Takers are recorded by seat, which survives a disconnect. A return clears one seat's record.

## Cost
Work per tick is items × players sphere tests. A thousand items and four players is four thousand cheap tests. The allocation per item is the real cost, so only overlapped items get table entries. Spatial partitioning stays a non-goal (`entity_model.md` §9) unless the stress row says otherwise. Expressions run only for overlapped pairs.
