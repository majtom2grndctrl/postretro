# E16--combat-allegiance

Brief · resumable · Epic 16 · reads: `context/lib/entity_model.md` §Components (Defense layers and damage types, Status effects, Splash, Knockback), §7c · `context/lib/scripting.md` §2 (Impact-policy evaluation), §5 (Durable State Store), §10.8, §12 · `context/lib/networking.md` §Combat authority, §Admission and content parity · `context/research/companion-ai.md` · read at c7811675

**Sequence:** builds after `E10--npc-equipment-sets` lands, which reworks the same AI attack, wire and digest code. Builds before Epic 16 `melee`, whose sweep hits every body in reach and reads this brief's gate. Companion AI candidates (`context/research/companion-ai.md` §5) assume it.

## Problem
Owner-requested foundation for an anticipated need: NPCs scripted as enemies or as combat and puzzle partners, and a melee that sweeps everything in reach. No hit consults allegiance. The damage chokepoint and the knockback step ahead of it never read faction, so player shots, projectiles and splash hurt allied NPCs and co-op teammates, and an NPC's shots hurt its own allies. An NPC cannot be a player's ally at all: the player faction has no name a sentiment row or script can use. `context/research/enemy-aggro-model.md` deferred a per-faction-pair damage policy until something could hit a bystander; a sweeping melee is that trigger. When this is done, an author declares per directed faction pair what one side's hits do to the other, and scripts change it at runtime. Players are a nameable faction, so a companion is an NPC in, or allied to, the player faction. A weapon can heal allies while it damages foes.

## Decisions
- **Built-in factions get names.** The player faction is `@postretro.player` and the default enemy faction `@postretro.default-enemy`: the reserved keys run saves already use (`scripting.md` §5, Durable State Store). Every faction-name argument accepts them. A player pawn always carries the player faction, written at pawn spawn, so impact sentiment adjustments reach players; load refuses `components.faction` on a player descriptor, naming it (owner). An NPC archetype may join the player faction; nothing keys player-ness on faction.
- **No faction is unaligned** (owner). Any descriptor's authored `components.faction` is written at spawn, brain or not, so an escort or objective prop can be protected. A staged reload that changes the authored faction of any descriptor with a live instance is rejected, naming it, as it already is for a live brain (owner). An entity with none is unaligned: a hit to or from it skips the table and lands in full, so props break as today.
- **Friendly fire is a per-pair table, separate from sentiment** (owner). Sentiment decides whom an NPC targets; this table decides what a landed hit does. A directed row (attacker faction → victim faction) authors:
  - `damage` scale (required).
  - `knockback` scale; defaults to `damage`.
  - `dispatch`: whether the hit registers — impact policies, awareness fill, damage recency, retaliation and credit. `true`, `false`, or a list of damage types (only hits of those types register). Defaults to `damage > 0`. A registered hit whose row damage scale is 0 runs impact policies only: it leaves awareness, damage recency, bearing, last-known position and layer recharge alone, so a heal never turns an ally toward its healer (owner).
  - `shots`: `pass` or `stop` (owner). Omitted: a hit the row reduces to nothing (no damage, no knockback, no dispatch for its type) passes; any other stops (owner). A hit reduced to nothing is a non-event.
- **Default rows** (owner). A pair without its own row takes the mod's `friendlyFireDefaults.sameFaction` or `.crossFaction` row, written with a row's keys. Omitted, the engine's are same faction `{ damage: 0 }` and cross faction `{ damage: 1 }`. Pass is the default because most authors expect it; Doom-style crossfire, where bodies block but nothing lands, is supported through `sameFaction` (owner). There is no compatibility default: content, docs and tests that rely on same-faction damage migrate in the same change.
- **Rows are content; the live table is state.** Authored rows and default rows join the faction digest (`networking.md` §Admission and content parity). `setFriendlyFire` writes a host-only sparse overlay at the frame-end drain, replicated, saved with the run and reset by a new run, exactly as live sentiment is; the first hit to read a write lands on the next tick (owner). Saved and live rows hold `dispatch` damage types by name; a type the mod no longer declares drops the whole row with a warning, as an unknown faction does (owner). There is no decay and no reset verb: restoring a baseline is a set with the authored values.
- **One check per victim per hit.** Every hit whose producer names an attacker is checked once per victim, before knockback and the damage chokepoint: hitscan, pellets, projectiles, splash, NPC attacks and status ticks (the applier). The attacker's faction is stamped when the shot, projectile or status instance is created, and the row is read when the hit lands (owner). Hits with no attacker — mover crush, script damage, trap shots — skip the check. So does attacker == victim, which `selfDamage` already governs.
- **Shots pass identically on every machine.** `shots` applies identically on the host, in client prediction and in host validation of declared hits. A passed body draws no impact. Splash and status ticks have no `shots`; each victim takes the row.
- **Healing is a grant, never signed damage** (owner). Damage's readers — layer drain, type multipliers, retaliation, credit, the death latch — have no meaning for a negative amount. Impact policies gain `target.grantHealth`, so every heal adds through the one grant chokepoint pickups use (`scripting.md` §10.8), and a fact `impact.damageScale`: the row's damage scale on that hit, 1 with no row. `impact.raw` stays the hit's amount before the row. This lifts §2's deliberate refusal of target-addressed grants for health only (owner).
- **`tolerance` becomes optional on sentiment rows** (owner). A row without one adds no tolerance of its own: the archetype's tolerance still applies, and with none the pair never feeds retaliation, as an unlisted pair today. A present tolerance must still be finite. This retires Epic 10's "Optional faction-row tolerance".
- **Allegiance authoring lives in `postretro/combat`** (owner). `defineFaction`, `sentiment`, `friendlyFire`, `playerFaction`, `defaultEnemyFaction`, `setSentiment`, `adjustSentiment` and `setFriendlyFire` export from it, a subsystem module beside `postretro/audio` (`scripting.md` §7, SDK Type Definitions). The moved names leave `postretro`, `postretro/ui` and Luau's bare globals with no alias (owner); dev content, docs and the template migrate in the same change. Damage types and impact policies stay in `postretro`.
- **Non-goals.**
  - Melee and lunge: Epic 16 `melee` builds on the check. It also retires NPC contact attacks into melee weapons and adds authored knockback direction (owner).
  - NPC fire-gate avoidance of an ally in its lane: a companion brief (`context/research/companion-ai.md` §5, partner combat floor). With shots passing, a protected ally no longer soaks fire; an NPC still shoots through one.
  - Changing how sentiment drives targeting: a player-faction NPC targets through existing sentiment rows once the faction has a name.
  - Target-side `grantLayer` and target ammo grants: no consumer yet; a support-companion or shield brief adds them (owner).
  - Per-weapon rows: a weapon reaches friends through `dispatch` damage types.

### Scripting surface
```typescript
// Proposed design
import { defineMod, defineDamageType, defineImpactEvent, when } from "postretro";
import {
  defineFaction, sentiment, friendlyFire, playerFaction, setSentiment, setFriendlyFire,
} from "postretro/combat";

export const drones = defineFaction("drones");
export const raiders = defineFaction("raiders");
export const mend = defineDamageType({ health: 1 });

export const mending = defineImpactEvent("mending", {}, (impact) => [
  // A protected ally hit by a mend weapon heals by the hit's amount.
  when(impact.type(mend).and(impact.damageScale.eq(0)), [impact.target.grantHealth(impact.raw)]),
]);

// Steps for any reaction list: the drones turn on the players.
const betrayal = [
  setFriendlyFire(drones.name, playerFaction, { damage: 1 }),
  setSentiment(drones.name, playerFaction, -1),
];

export default defineMod({
  name: "Example", id: "example", version: "1",
  factions: [drones, raiders],
  damageTypes: [mend],
  events: [mending],
  friendlyFireDefaults: { sameFaction: { damage: 0, shots: "stop" } }, // Doom-style: bodies block, nothing lands
  sentiment: [sentiment(drones.name, playerFaction, { sentiment: 1 })], // no tolerance of its own
  friendlyFire: [
    friendlyFire(drones.name, playerFaction, { damage: 0 }),                  // nothing lands; shots pass
    friendlyFire(playerFaction, drones.name, { damage: 0, dispatch: [mend] }), // only mend hits register
    friendlyFire(playerFaction, playerFaction, { damage: 0, dispatch: [mend] }),
    friendlyFire(raiders.name, raiders.name, { damage: 1 }),                   // keep infighting
  ],
});
```
Luau mirrors it: `require("postretro/combat")` returns the allegiance names; `impact.damageScale` and `target:grantHealth` sit on the impact handles. A `setFriendlyFire` with an unknown name warns and does nothing, as `setSentiment` does.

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
- [ ] Under every default, a player's shot, a teammate's rocket and a monster's projectile break a breakable prop that carries no faction, at full damage; a hit whose attacker carries no faction (a test projectile owned by a breakable; no content producer names one today) lands in full on a drone and on a player.
- [ ] Your own rocket damages and lifts you under `selfDamage` while player → player is `{ damage: 0 }`.
**Shots**
- [ ] A hitscan and a projectile through a protected drone hit the hostile behind it, on the host and in a loopback client's prediction, and the drone draws no impact. The host refuses a declaration naming the drone, with no damage or policy, and accepts one naming the hostile.
- [ ] The host changes a row while a loopback client still holds the old table (pin P4). A declaration naming a body the host's live table now passes is refused, with no damage or policy. A declaration naming a target behind a body that now stops lands.
- [ ] Co-op loopback under the default same-faction row: a client's hitscan and projectile through its teammate's pawn hit the hostile behind it in prediction, draw no impact on the teammate, and the host accepts the declaration naming the hostile. A client's shot at a breakable behind no body still stops on it.
- [ ] With `shots: "stop"`, or with a row that lets knockback or dispatch through, the drone stops both shots.
- [ ] With `dispatch: [mend]`, a bullet passes the drone while a mend hit stops on it.
**Defaults and migration**
- [ ] Two default-faction monsters: one's projectile passes the other, drawing no impact, dealing no damage and starting no retaliation, and hits the player behind it. With a declared same-faction row of 1, the dev crossfire content and its tests behave as before.
- [ ] Cross-faction allied-by-sentiment content still damages across the pair.
- [ ] With `friendlyFireDefaults.sameFaction` `{ damage: 0, shots: "stop" }`, a default-faction monster's shot stops on a peer and deals nothing; a listed pair keeps its own row. With `crossFaction` `{ damage: 0.5 }`, unlisted cross-faction hits deal half.
**Factions and live state**
- [ ] An NPC in `@postretro.player`, and one in a faction with sentiment +1 toward it, is never offered a player as a candidate, acquires hostile monsters, and is acquired by them.
- [ ] `setFriendlyFire` from a reaction on tick T: a hit landing later in that frame keeps the old row; the first tick after the frame's drain uses the new one (pin P1). A loopback client sees it; a run save and load restores it; a new run resets it; two writes on one tick keep the later.
- [ ] Authored tables or default rows that differ hold a joining slot below participating. Peers differing only in encoding (`{ damage: 0.5 }` against `{ damage: 0.5, knockback: 0.5 }`, or an omitted default row against the engine's written out, `dispatch: []` against `dispatch: false`) participate, and so do peers differing only in live rows.
- [ ] `setSentiment`, `adjustSentiment` and `setFriendlyFire` with `playerFaction` and `defaultEnemyFaction` change their pairs. After the scripting-surface betrayal steps drain, a drone acquires a player as a candidate and its shot damages them.
- [ ] A `setFriendlyFire` back to a pair's authored values leaves no overlay row for that pair: the snapshot record and the run save carry none. A pair without its own row restored to its default row's values (the mod's, or the engine's when omitted) leaves none either. A content refresh that changes an authored row to equal a live row drops that overlay row and keeps diverged ones (pin P9).
- [ ] A `setFriendlyFire` run by a connected client's reaction changes nothing on that client until the host's record arrives. A client joining after a write receives it in its first baseline. A client whose session ends returns to its authored table (pin P10).
- [ ] A staged reload that drops a damage type a live row's `dispatch` names removes that live row with one warning; one that reorders the mod's damage types keeps the row on the same type, on the host and on a loopback client (pin P11).
- [ ] A `setFriendlyFire` naming an undeclared faction, or a `dispatch` type the mod does not declare, warns and changes no row on the host or in the snapshot record.
- [ ] An NPC in `@postretro.player` is still an NPC: `npcs()` resolves it, and its death fires no `playerDied`.
- [ ] The host's own pawn, a joining client's net-slot pawn, each pawn after a level change, and a pawn after a scripted respawn carry `@postretro.player`, including a pawn whose descriptor has a `behavior`. Under the default same-faction row, a teammate's hitscan, pellets, projectile and splash deal nothing to each; with a player → player row of 1 they deal full. An impact `adjustSentimentToward` on each changes its pair.
- [ ] A mend hit on a dead teammate without life states revives them through health, as `players().grantHealth` does; one with declared life states changes no state.
- [ ] A registered mend hit on a drone holding a target leaves its awareness meter, damage recency, bearing and last-known target position unchanged. A registered mend hit on a drone holding no target leaves its awareness meter unchanged.
- [ ] A brainless prop authored with `components.faction` of `drones` takes nothing from a player's shot under player → drones `{ damage: 0 }`; one with no faction breaks. On a loopback client under that row, a hitscan and a projectile through the protected prop hit the hostile behind it in prediction, draw no impact on the prop, and the host accepts the declaration naming the hostile.
- [ ] The allegiance names resolve from `postretro/combat` in TypeScript and Luau and no longer resolve from `postretro` or `postretro/ui`; `defineFaction` and `sentiment` are no longer bare Luau globals. `start-script.ts`, `faction-sentiment.ts` and `faction-crossfire.ts` load from their new imports, and `faction-sentiment.luau` takes its sentiment verbs from `require("postretro/combat")`. The template's and `content/dev`'s `tsconfig.json` map `postretro/combat`, and `postretro.d.luau` declares its `require` overload.
- [ ] The scripting-surface example, run as a `content/dev` script with a mend-typed hitscan weapon. A hit on a drone heals it by the weapon's damage (`impact.raw`) and clamps at max health. A hit on a hostile damages it, and `impact.damageScale` reads 0 and 1 for the two. A hit on a settled stateless drone does not revive it. A stream of mend hits on a shielded drone leaves its layer recharge running (pin P8). In co-op, one player's mend hit heals a wounded teammate the same way, and the teammate's client shows it on the next snapshot; a bullet from the same player passes the teammate and deals nothing.
**Load refusals**
- [ ] Refused at load, naming the row: an unknown faction or damage type, an unknown key in a row or in the default rows, a row or default row without `damage`, a `dispatch` that is neither a boolean nor a list of damage types, a negative or non-finite scale, an unknown `shots` value, an authored faction under `@postretro.`, a duplicate directed row, a non-finite tolerance. A sentiment row without tolerance loads. `components.faction` on a player descriptor is refused, naming it.
- [ ] A staged reload changing the authored faction of a brainless descriptor with a live instance is rejected, naming it, as for a live brain.
- [ ] A pair without tolerance, hit at `{ damage: 1 }`, never retaliates on an archetype without tolerance, and retaliates past an archetype's own tolerance.
- [ ] A run saved with a live row whose `dispatch` names a damage type the mod later drops restores without that row, with one warning; the pair reads its authored row. A policy granting ammo to its target is still refused when it binds.
### Manual
- [ ] Loopback co-op horde fight with a drone companion at 150 ms: shots pass the drone, no impact plays on it, and the betrayal reaction turns it on both players.

## Path
- Gate: one entry point over (attacker faction, victim, damage type) returning scales, dispatch and shots; every producer in `research.md` §Producers calls it. Knockback precedes the chokepoint (`apply_weapon_impact_damage_with_source`), so the gate sits ahead of both, not inside `apply_damage_with_context`. NPC contact and status ticks do not share the weapon impact path today; route them through the one entry rather than copying it, since melee becomes its next caller.
- Faction stamp: projectiles already carry their owner and shot identity; status instances key by applier. The stamp rides beside each. A status applied by a hit takes that hit's stamp, not its applier entity's, which may have left (pin P5).
- Unaligned: the spawn faction write sits inside the brain branch of descriptor spawn; lift it for any authored faction, write the player faction at pawn spawn, and read an unset field (`get_opt`) as unaligned.
- New module: joins the script compiler's specifier allowlist, build-side Luau `require` and its drift test, the runtime virtual module, the TS prelude, `tsconfig` paths in the template, `content/dev` and the type tests, and a `require` overload in `postretro.d.luau`, as `postretro/audio` did.
- Pass-through: the shot candidate filter applies `shots`, reading the table from digest plus overlay. The corpse filter (`shot_damage_eligible`) already runs on the host, in client prediction and in hit validation; `shots` joins it there.
- A dispatch-only hit (scale 0, dispatch on) must reach the chokepoint, which today returns early on raw ≤ 0; pass the producer's amount as raw and scale it inside, as the type matrix does.
- Overlay: mirror `FactionSentimentState`, its snapshot record and its run-save keys. Rival: one overlay holding both sentiment and friendly fire; rejected because the two change for different reasons and sentiment carries decay.
- Pass-through rival: a host-resolved per-entity bit, as corpses replicate `rays_pass`. Rejected: passing depends on the attacker's faction and the hit's damage type, which one bit per entity cannot carry.
- Other rivals: a pre-hit filter written as an impact-policy expression (policies run after a hit, host only, per candidate); splitting client pass-through into its own brief (changes the omitted-`shots` behavior twice and reopens the wire record, while melee already waits on equipment sets).
- First slice: the gate on host hitscan and splash with a same-faction default, run against the crossfire tests. It proves the default break and the migration before any wire work.

## Open questions
- Does each descriptor entity's and each remote pawn's faction reach clients today? If not, replicate it with this brief. — **delegated**
- Overlay transport cap: reuse sentiment's pair limit or set its own. — **delegated**

## Boundary inventory
| Name | Rust | Wire / serde | JS / TS | Luau |
|---|---|---|---|---|
| module | — | — | `"postretro/combat"` | `require("postretro/combat")` |
| moved names | — | — | `defineFaction`, `sentiment`, `setSentiment`, `adjustSentiment` from `"postretro/combat"`; gone from `"postretro"` and `"postretro/ui"` | from `require("postretro/combat")`; gone from bare globals, `require("postretro")` and `require("postretro/ui")` |
| player faction | reserved name → index 0 | index | `playerFaction` = `"@postretro.player"` | `playerFaction` from the combat module |
| default enemy faction | reserved name → index 1 | index | `defaultEnemyFaction` = `"@postretro.default-enemy"` | `defaultEnemyFaction` from the combat module |
| manifest table | friendly-fire rows on the faction registry | digest only | `friendlyFire` field, `friendlyFire(from, to, values)` | `friendlyFire` field, `friendlyFire` from the combat module |
| row keys | — | — | `damage`, `knockback`, `dispatch`, `shots` (`"pass"` / `"stop"`) | same keys and strings |
| default rows | default rows on the faction registry | digest only | `friendlyFireDefaults: { sameFaction?, crossFaction? }` | same field and keys |
| live write | system reaction step | overlay record | `setFriendlyFire(from, to, values)` | `setFriendlyFire` from the combat module |
| policy fact | impact dispatch input | — | `impact.damageScale` | `impact.damageScale` |
| target grant | grant chokepoint on the impact target | — | `impact.target.grantHealth` | `target:grantHealth` |
| run-save key | persisted overlay | ledger document | — | — |

## Wire format
The live overlay rides the snapshot as a sparse record beside the faction-sentiment record, mirroring its layout, endianness, length-prefix width and empty-list encoding. Per entry, in order: attacker faction index (u16), victim faction index (u16), damage scale (f32), knockback scale (f32), dispatch (tag: none, all, or a u16-counted list of damage-type indices, valid because peers share the digest-gated type order; saves hold names), shots (u8: pass, stop, derived). Only rows that diverge from the authored baseline are sent; a content refresh rebases the overlay as sentiment's does. `WIRE_VERSION` advances.
