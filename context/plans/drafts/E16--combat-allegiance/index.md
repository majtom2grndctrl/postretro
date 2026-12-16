# E16--combat-allegiance

Brief · resumable · Epic 16 · reads: `context/lib/entity_model.md` §Components (Defense layers and damage types, Status effects, Splash, Knockback), §7c · `context/lib/scripting.md` §2 (Impact-policy evaluation), §5 (Durable State Store), §10.8, §12 · `context/lib/networking.md` §Combat authority, §Admission and content parity · `context/research/companion-ai.md` · read at c7811675

**Sequence:** builds after `E10--npc-equipment-sets` lands, which reworks the same AI attack, wire and digest code and sets per-instance layer capacities this brief's target grants clamp to. Builds before Epic 16 `melee`, whose sweep hits every body in reach and reads this brief's gate. Companion AI candidates (`context/research/companion-ai.md` §5) assume it.

## Problem
Owner-requested foundation for an anticipated need: NPCs scripted as enemies or as combat and puzzle partners, and a melee that sweeps everything in reach. No hit consults allegiance. The damage chokepoint and the knockback step ahead of it never read faction, so player shots, projectiles and splash hurt allied NPCs and co-op teammates, and an NPC's shots hurt its own allies. An NPC cannot be a player's ally at all: the player faction has no name a sentiment row or script can use. `context/research/enemy-aggro-model.md` deferred a per-faction-pair damage policy until something could hit a bystander; a sweeping melee is that trigger. When this is done, an author declares per directed faction pair what one side's hits do to the other — damage, knockback, whether the hit registers, whether shots pass — and scripts change it at runtime. Players are a nameable faction, so a companion is an NPC in, or allied to, the player faction. A weapon can heal allies while it damages foes.

## Decisions
- **Built-in factions get names.** The player faction is `@postretro.player` and the default enemy faction `@postretro.default-enemy`: the reserved keys run saves already use (`scripting.md` §5, Durable State Store). Every place that takes a faction name accepts them: `components.faction`, sentiment and friendly-fire rows, `setSentiment`, `adjustSentiment`, `setFriendlyFire`. A player pawn reads as the player faction everywhere, impact sentiment adjustments included. An NPC archetype may join the player faction; nothing keys player-ness on faction.
- **Friendly fire is a per-pair table, separate from sentiment** (owner). Sentiment decides whom an NPC targets; this table decides what a landed hit does. A directed row (attacker faction → victim faction) authors:
  - `damage` scale (required).
  - `knockback` scale; defaults to `damage`.
  - `dispatch`: whether the hit registers — impact policies, awareness fill, damage recency, retaliation and credit. `true`, `false`, or a list of damage types (only hits of those types register). Defaults to `damage > 0`.
  - `shots`: `pass` or `stop` (owner). Omitted: a hit the row reduces to nothing (no damage, no knockback, no dispatch for its type) passes; any other stops (owner).
- **Default rows** (owner). A pair without its own row takes the mod's `friendlyFireDefaults.sameFaction` or `.crossFaction` row, written with a row's keys. Omitted, the engine's are same faction `{ damage: 0 }` — nothing lands and shots pass — and cross faction `{ damage: 1 }`. Pass is the default because most authors expect it; Doom-style crossfire, where bodies block but nothing lands, is `sameFaction: { damage: 0, shots: "stop" }` (owner). The engine default breaks same-faction damage, co-op team damage and default-faction infighting. Content, docs and tests that rely on it declare rows in the same change; there is no compatibility default.
- **Rows are content; the live table is state.** Authored rows and default rows join the faction digest (`networking.md` §Admission and content parity). `setFriendlyFire` writes a host-only sparse overlay, replicated, saved with the run and reset by a new run, exactly as live sentiment is. There is no decay and no reset verb: restoring a baseline is a set with the authored values.
- **One gate, before knockback and the chokepoint.** Every hit whose producer names an attacker passes the gate once per victim: hitscan, pellets, projectiles, splash, NPC attacks and status ticks (the applier). The attacker's faction is stamped when the shot, projectile or status instance is created, and the row is read when the hit lands (owner). So a departed player's rocket still takes its row, and a row changed in flight applies. Hits with no attacker — mover crush, script damage, trap shots — bypass the gate. So does attacker == victim, which `selfDamage` already governs. A hit the row reduces to nothing is a non-event: no awareness, recency, retaliation, credit, dispatch or knockback.
- **Shots pass identically on every machine.** The shot candidate filter applies `shots` the way a corpse's `shots: pass` does (`entity_model.md` §7c, Life states and corpses), on the host, in client prediction and in host validation of declared hits. Clients read the table from digest plus overlay. A passed body draws no impact. Splash and status ticks have no `shots`; each victim takes the row.
- **Healing is a grant, never signed damage** (owner). Damage's readers — layer drain, type multipliers, retaliation, credit, the death latch — have no meaning for a negative amount; grants already add, clamp and refuse revival (`scripting.md` §10.8). Impact policies gain `target.grantHealth` and `target.grantLayer`, and a fact `impact.damageScale`, the row's damage scale on that hit (1 with no row). `impact.raw` stays the producer's amount before the row. This lifts §2's deliberate refusal of target-addressed grants for health and layers: `setHealth` is absolute and re-arms a settled body, and no target write refills a layer. Target ammo grants stay refused.
- **`tolerance` becomes optional on sentiment rows** (owner). Absent: the pair never feeds retaliation, as an unlisted pair does today. A present tolerance must still be finite. This retires Epic 10's "Optional faction-row tolerance".
- **Placement.** Engine owns the gate, its order and its client parity (mechanism); mods own every row (policy). Rows are load-time content; the overlay is runtime state.
- **Non-goals.**
  - Melee and lunge: Epic 16 `melee` builds on the gate.
  - NPC fire-gate avoidance of an ally in its lane: a companion brief (`context/research/companion-ai.md` §5, partner combat floor). With shots passing, a protected ally no longer soaks fire; an NPC still shoots through one.
  - Changing how sentiment drives targeting.
  - PvP, and per-weapon rows: a weapon reaches friends through `dispatch` damage types.

### Scripting surface
```typescript
// Proposed design
import {
  defineMod, defineFaction, defineDamageType, defineImpactEvent, when,
  sentiment, setSentiment, friendlyFire, setFriendlyFire, playerFaction,
} from "postretro";

export const drones = defineFaction("drones");
export const mend = defineDamageType({ health: 1 });

export const mending = defineImpactEvent("mending", {}, (impact) => [
  // A protected ally hit by the mending knife heals by the knife's damage.
  when(impact.type(mend).and(impact.damageScale.eq(0)), [impact.target.grantHealth(impact.raw)]),
]);

// Steps for any reaction list: the drones turn on the players.
const betrayal = [
  setFriendlyFire(drones.name, playerFaction, { damage: 1 }),
  setSentiment(drones.name, playerFaction, -1),
];

export default defineMod({
  name: "Example", id: "example", version: "1",
  factions: [drones],
  friendlyFireDefaults: { sameFaction: { damage: 0, shots: "stop" } }, // Doom-style: bodies block, nothing lands
  sentiment: [sentiment(drones.name, playerFaction, { sentiment: 1 })], // no tolerance: never retaliates
  friendlyFire: [
    friendlyFire(drones.name, playerFaction, { damage: 0 }),                  // nothing lands; shots pass
    friendlyFire(playerFaction, drones.name, { damage: 0, dispatch: [mend] }), // only the knife registers
    friendlyFire(playerFaction, playerFaction, { damage: 0, dispatch: [mend] }),
    friendlyFire("raiders", "raiders", { damage: 1 }),                         // keep infighting
  ],
});
```
Luau mirrors it: `Postretro.friendlyFire`, `Postretro.setFriendlyFire`, `Postretro.playerFaction`, `Postretro.defaultEnemyFaction`, `impact.damageScale`, `target:grantHealth`. A `setFriendlyFire` with an unknown name warns and does nothing, as `setSentiment` does.

## Acceptance
### Automated
**The gate**
- [ ] A rocket blast holding a drone (player → drones `{ damage: 0 }`) and a hostile: the hostile is damaged and pushed; the drone's health, velocity, awareness meter, damage recency, retaliation record, impact dispatch and defense-layer recharge stamp are unchanged (research.md pin P8). With `{ damage: 0, knockback: 1 }` the drone is pushed and not damaged, once by the direct hit and once by the blast (pin P7).
- [ ] A row `{ damage: 0.5 }` halves damage and knockback, and the hit registers; zone and type multipliers still compose.
- [ ] `{ damage: 1, dispatch: false }` damages the drone. Its awareness meter, damage recency, retaliation record, contributor ledger and impact dispatch are unchanged. Under `{ damage: 1, dispatch: [mend] }`, a bullet damages the drone without registering, and a mend hit registers.
- [ ] A monster whose sentiment toward the drones is hostile, but whose row toward them is `{ damage: 0 }`, lands a contact strike on a drone. The drone's health, awareness meter, damage recency and impact dispatch are unchanged.
- [ ] A teammate's rocket whose blast holds only protected bodies runs no impact-policy drain, and its verdict reports no accepted hit (pin P6).
- [ ] A burn applied while its pair was hostile, then protected by `setFriendlyFire(…, { damage: 0 })`: its later ticks deal nothing and run no impact policy, before and after the applier leaves.
- [ ] A co-op player disconnects with a rocket in flight: it deals nothing to their former teammates and full damage to hostiles. A row changed while a projectile flies applies when it lands (pin P3).
- [ ] Under player → player `{ damage: 0.5 }`, a rocket that lands after its player disconnected applies a burn to a teammate. The burn's ticks deal half (pin P5).
- [ ] Mover crush, script damage and trap shots damage a protected drone and a player.
- [ ] Your own rocket damages and lifts you under `selfDamage` while player → player is `{ damage: 0 }`.
**Shots**
- [ ] A hitscan and a projectile through a protected drone hit the hostile behind it, on the host and in a loopback client's prediction, and the drone draws no impact. The host refuses a declaration naming the drone, with no damage or policy, and accepts one naming the hostile.
- [ ] The host changes a row while a loopback client still holds the old table (pin P4). A declaration naming a body the host's live table now passes is refused, with no damage or policy. A declaration naming a target behind a body that now stops lands.
- [ ] With `shots: "stop"`, or with a row that lets knockback or dispatch through, the drone stops both shots.
- [ ] With `dispatch: [mend]`, a bullet passes the drone while a mend hit stops on it.
**Defaults and migration**
- [ ] Two default-faction monsters: one's projectile passes the other, drawing no impact, dealing no damage and starting no retaliation, and hits the player behind it. With a declared same-faction row of 1, the dev crossfire content and its tests behave as before.
- [ ] Co-op: a teammate's hitscan, pellets, projectile and splash deal nothing by default; with a player → player row of 1 they deal full.
- [ ] Cross-faction allied-by-sentiment content still damages across the pair.
- [ ] With `friendlyFireDefaults.sameFaction` `{ damage: 0, shots: "stop" }`, a default-faction monster's shot stops on a peer and deals nothing; a listed pair keeps its own row. With `crossFaction` `{ damage: 0.5 }`, unlisted cross-faction hits deal half.
**Factions and live state**
- [ ] An NPC in `@postretro.player`, and one in a faction with sentiment +1 toward it, is never offered a player as a candidate, acquires hostile monsters, and is acquired by them; an impact sentiment adjustment from a player hit changes the pair.
- [ ] `setFriendlyFire` on tick T: a hit landing on T uses the new row (pin P1, owner item). A loopback client sees it; a run save and load restores it; a new run resets it; two writes on one tick keep the later.
- [ ] Authored tables or default rows that differ hold a joining slot below participating. Peers differing only in encoding (`{ damage: 0.5 }` against `{ damage: 0.5, knockback: 0.5 }`, or an omitted default row against the engine's written out) participate, and so do peers differing only in live rows.
- [ ] `setSentiment`, `adjustSentiment` and `setFriendlyFire` with `playerFaction` and `defaultEnemyFaction` change their pairs. After the scripting-surface betrayal steps drain, a drone acquires a player as a candidate and its shot damages them.
- [ ] A `setFriendlyFire` back to a pair's authored values leaves no overlay row for that pair: the snapshot record and the run save carry none. A content refresh that changes an authored row to equal a live row drops that overlay row and keeps diverged ones (pin P9).
- [ ] A `setFriendlyFire` run by a connected client's reaction changes nothing on that client until the host's record arrives. A client joining after a write receives it in its first baseline. A client whose session ends returns to its authored table (pin P10).
- [ ] An NPC in `@postretro.player` is still an NPC: `npcs()` resolves it, and its death fires no `playerDied`.
- [ ] The scripting-surface example, run as a `content/dev` script with a mend-typed hitscan weapon. A hit on a drone heals it by the weapon's damage (`impact.raw`) and clamps at max health. A hit on a hostile damages it, and `impact.damageScale` reads 0 and 1 for the two. A hit on a settled stateless drone does not revive it. A `grantLayer` from a policy clamps to the target's per-instance layer capacity from its equipment set.
**Load refusals**
- [ ] Refused at load, naming the row: an unknown faction or damage type, an unknown key in a row or in the default rows, a row or default row without `damage`, a `dispatch` that is neither a boolean nor a list of damage types, a negative or non-finite scale, an unknown `shots` value, an authored faction under `@postretro.`, a duplicate directed row, a non-finite tolerance. A sentiment row without tolerance loads. A policy granting ammo to its target is still refused when it binds.
### Manual
- [ ] Loopback co-op horde fight with a drone companion at 150 ms: shots pass the drone, no impact plays on it, and the betrayal reaction turns it on both players.

## Path
- Gate: one entry point over (attacker faction, victim, damage type) returning scales, dispatch and shots; every producer in `research.md` §Producers calls it. Knockback precedes the chokepoint (`apply_weapon_impact_damage_with_source`), so the gate sits ahead of both, not inside `apply_damage_with_context`. NPC contact and status ticks do not share the weapon impact path today; route them through the one entry rather than copying it, since melee becomes its next caller.
- Faction stamp: projectiles already carry their owner and shot identity; status instances key by applier. The stamp rides beside each.
- A dispatch-only hit (scale 0, dispatch on) must reach the chokepoint, which today returns early on raw ≤ 0; pass the producer's amount as raw and scale it inside, as the type matrix does.
- Overlay: mirror `FactionSentimentState`, its snapshot record and its run-save keys. Rival: one overlay holding both sentiment and friendly fire; rejected because the two change for different reasons and sentiment carries decay.
- Pass-through rival: a host-resolved per-entity bit, as corpses replicate `rays_pass`. Rejected: passing depends on the attacker's faction and the hit's damage type, which one bit per entity cannot carry.
- Other rivals: a pre-hit filter written as an impact-policy expression (policies run after a hit, host only, per candidate); splitting client pass-through into its own brief (changes the omitted-`shots` behavior twice and reopens the wire record, while melee already waits on equipment sets).
- First slice: the gate on host hitscan and splash with a same-faction default, run against the crossfire tests. It proves the default break and the migration before any wire work.
- Faction names: resolution goes through `FactionRegistry::index_for_name`; the reserved names map to indices 0 and 1 there.

## Open questions
- Does each NPC's faction field reach clients today? If not, replicate it with this brief. — **delegated**
- Overlay transport cap: reuse sentiment's pair limit or set its own. — **delegated**

## Boundary inventory
| Name | Rust | Wire / serde | JS / TS | Luau |
|---|---|---|---|---|
| player faction | reserved name → index 0 | index | `playerFaction` = `"@postretro.player"` | `Postretro.playerFaction` |
| default enemy faction | reserved name → index 1 | index | `defaultEnemyFaction` = `"@postretro.default-enemy"` | `Postretro.defaultEnemyFaction` |
| manifest table | friendly-fire rows on the faction registry | digest only | `friendlyFire` field, `friendlyFire(from, to, values)` | `friendlyFire` field, `Postretro.friendlyFire` |
| row keys | — | — | `damage`, `knockback`, `dispatch`, `shots` (`"pass"` / `"stop"`) | same keys and strings |
| default rows | default rows on the faction registry | digest only | `friendlyFireDefaults: { sameFaction?, crossFaction? }` | same field and keys |
| live write | system reaction step | overlay record | `setFriendlyFire(from, to, values)` | `Postretro.setFriendlyFire` |
| policy fact | impact dispatch input | — | `impact.damageScale` | `impact.damageScale` |
| target grants | grant chokepoint on the impact target | — | `impact.target.grantHealth`, `impact.target.grantLayer` | `target:grantHealth`, `target:grantLayer` |
| run-save key | persisted overlay | ledger document | — | — |

## Wire format
The live overlay rides the snapshot as a sparse record beside the faction-sentiment record, mirroring its layout, endianness, length-prefix width and empty-list encoding. Per entry, in order: attacker faction index (u16), victim faction index (u16), damage scale (f32), knockback scale (f32), dispatch (tag: none, all, or a u16-counted list of damage-type indices), shots (u8: pass, stop, derived). Only rows that diverge from the authored baseline are sent; a content refresh rebases the overlay as sentiment's does. `WIRE_VERSION` advances.
