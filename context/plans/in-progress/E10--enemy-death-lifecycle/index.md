# E10--enemy-death-lifecycle

Brief · resumable · Epic 10 · reads: `context/lib/entity_model.md` §3, §5, §7c · `context/lib/scripting.md` §2 (Impact-policy evaluation), §5 (Engine State SDK), §12 (Player life states, Player events, Spawned NPCs and `progress`) · `context/lib/movement.md` §6 (Corpses ride, never block) · `context/lib/networking.md` §Current contract, §Combat authority · `done/E18--player-life-states/` · `done/E16--impact-death-lifecycle/` · read at a9b80000; map-budget Path claim read at 138cd5f9

## Problem
Owner-requested capability with an anticipated need: authors decide how an enemy dies and when its body leaves — down and revivable (Quake zombie), a corpse that stays, a corpse that leaves after a delay, a gib — and attach reactions to each stage, such as a wave's kill count on death or XP for the first kill and more for the frag; the engine keeps hordes from growing bodies without bound. Today impact policies express a timed corpse, gib-as-removal and a timed revive, but an enemy has no stage an author can name, set, read or react to. The engine's only death signal is a kill report at removal that feeds `progress`, so a corpse that stays never counts. Nothing bounds bodies, and bodies take hits inconsistently: a down or lingering body stops every ray, a lingering one takes no damage, and projectiles and splash never damage a body (research P4). When done, enemies declare named life states as players do; policies move them between states; entering a state is an event reactions attach to; enemy corpses stay inside a per-level budget, except those a map exempts; a body with no states cannot revive; `progress` counts a death when the body becomes a corpse; each corpse state says how it takes hits, under a mod default; and the dev mod ships each variant.

## Decisions
Owner-settled.

- **Enemies take the player life-state shape.** A brain-bearing non-player descriptor declares `lifeStates` — `initial` and named `states`, each a closed-key profile — from the mod-wide name table players use (`done/E18--player-life-states`). An NPC spawns in `initial`, which names a living state; an `initial` naming a body state rejects load: a placed corpse is a breakable prop. After that only an impact policy's `target.setLifeState(name, { afterMs? })` changes it. Health never changes a state. Reads: `target.inLifeState(name)` in impact policies, as `source.inLifeState` reads a player. What differs, with no seat and no movement replay to gate: no `rejoin` and no player capability keys, both rejected on an NPC; the state is host-only, and nothing replicates but the rays-pass bit below. `lifeStates` on a brainless non-player descriptor rejects load: a training dummy that goes down is an NPC whose brain does nothing, and a breakable stays stateless.
- **The NPC profile is about the body.** `body`: absent for a living state, `"down"` or `"corpse"`. A body state is quiescent at any health: no AI, no steering, rides and never blocks movers (`movement.md` §6). A corpse state may set `shots` (`"pass"` or `"stop"`) and `splash` (`"hit"` or `"pass"`). Living and down states keep no hit keys, because everything hits them: hitscan, pellets, projectiles, splash and crush, each running the target's policies. So does a brain-bearing body at zero health in no body state. The AI attack gate still refuses every body (`entity_model.md` §7c).
- **Mod default, whole-value.** `defaultNpcLifeStates` applies to every brain-bearing descriptor that declares none; a descriptor's own `lifeStates` replaces it whole, as `defaultWeaponPlacement` resolves against a weapon's placement. A corpse state that omits `shots` or `splash` takes the engine default: shots pass, splash hits. A crush always reaches a body.
- **A death settles at the tick's death sweep**, not when health reaches zero. Until the sweep, effects that land before it can cancel it — a last-stand `setHealth(1)` on the killing hit, or a down state — and on a stateless body such a write is not a revive. At the sweep a stateless body at zero health is dead; a body with declared states is dead in a corpse state, at any health, and only there, so one at zero health in a living state is neither counted nor evicted. `progress` and the budget count only dead bodies. A body with states despawned at zero health outside a corpse state adds no count, and warns once per descriptor naming it. These rules and every hit rule in this brief govern brain-bearing bodies; brainless ones, such as breakables, keep today's: `progress` counts them at removal, and their wreckage takes hits as it does today.
- **No states, no revive.** A brain-bearing body that declares no life states, its own or the mod default, cannot be revived once dead. A write that would take it from zero to positive health after its death settles is refused when it lands, with one warning per descriptor naming it: `setHealth`, immediate or deferred, and any health grant that reaches it. Refusal warns and skips, as `setLifeState` on a target lacking the state does (`scripting.md` §12). A body with declared states may be raised from any state; when is author policy.
- **Entering a state is an event.** `npcs({ tag? }).on(entersLifeState(name), fire)`, its `fire` naming reactions as `players().on` does, returned in `npcEvents` from the manifest or `setupLevel`, fires once per NPC per entry, host-only, after the tick, in entry order. It is discrete, like `assistReceived`, not a per-tick condition: two entries inside one tick both fire. Re-entering the current state is a no-op and fires nothing. An entry names no killer, so XP rides the impact row that sets the state.
- **`progress` counts a death when it settles.** A map-placed member counts once: on the sweep that finds it dead, or at its removal if it leaves dead before any sweep sees it. A member raised and killed again does not count twice. Diverges from `done/E16--impact-death-lifecycle` (kill reported at removal): a corpse that stays would never count.
- **Corpse budget is the engine floor.** Per level, the engine counts enemy corpses: dead brain-bearing bodies, stateless ones at zero health included. Past the budget it removes the oldest no player can perceive, else the oldest. The mod sets `corpses.budget`, a map overrides it with worldspawn `corpse_budget`, and both clamp to an engine ceiling, as worldspawn `ai_wake_lead` is capped. Default and ceiling come from the horde stress row. Down states stay outside: a down body is still part of the population.
- **A map key exempts an enemy.** `keep_corpse` (`0` or `1`) on a placed enemy exempts its corpse; on an `entity_spawner` it exempts everything that spawner spawns. An exempt corpse is never counted toward the budget and never evicted, in any state. `prl-build` refuses any other value; a PRL carrying one logs an error and treats the key as absent. A descriptor reload keeps the flag, as it keeps the aggro gate.
- **A gib is a corpse entry plus immediate removal.** The row sets the corpse state and calls `despawn()`. The entry event fires; the body leaves at frame end with no effect, presented when drawn (`ready/coop--remote-presentation-timeline`).
- **A timed corpse follows its hit rule.** A corpse state's `shots` and `splash` hold through a queued `despawn({ afterMs })`. A queued despawn keeps making a non-body immune.
- **Clients learn which bodies shots pass.** The host resolves one bit per entity, carried on its replicated record, so a client casts past the bodies the host does and declares the enemy behind. Splash needs none: the host picks splash receivers (`networking.md` §Combat authority).
- **Placement.** States, events, budget and hit rules are engine mechanism in the sim, host-authoritative and off the compatibility digest, like the attack budget (`entity_model.md` §7c). Stage meaning, rewards and counts are the author's.
- **Level lifetime.** States, the budget's order and queued state changes belong to one level. Unload and `restartLevel` clear them and fire no events. Seams and saves carry none (`entity_model.md` §7e, §9). Hot reload remaps NPC states by name as for players and re-reads budgets and hit rules; a lowered budget evicts down to it at the next tick.
- **First consumer: the dev mod.** Its default table: `alive`, `down` (`body: "down"`) and `dead` (`body: "corpse"`). `enemy-death` sets `dead`, awards XP on that row, and gibs on overkill. The combat zombie sets `down`, awarding first-kill XP, then returns to `alive` after 3 s with full health; gibbed while in `down`, it sets `dead` and awards frag XP. `target_dummy` and `coop_target_dummy` each gain a brain that does nothing and take the default table, and `combatDummyLifecycle` moves `target_dummy` to `down` and back the same way; every dev revive then runs through a down state. Every dev row that despawns an enemy at zero health sets `dead` first (research §Kill counting). Story fixture: a placed character and a spawner, each `keep_corpse 1`, beside non-exempt siblings. Horde fixture: waves counted by an entry reaction. `docs/scripting-reference.md` gains the recipes.
- **Non-goals.**
  - Encounter waves — live wave counts, spawn on a health threshold, recursive spawning — and retiring `progress`. The owner's encounter brief does both in one change and migrates `progress` consumers there; it gates on this brief's entry events.
  - Gore and gib visuals, in a separate future brief.
  - A removal event: no named consumer, and a gib's corpse entry already fires.
  - NPC group `setLifeState`, revive by condition or by another entity (necromancer): no consumer yet.
  - NPC state reads beyond impact policies — time in state, an exit event, AI reads of whether a target is down. The AI read belongs to `drafts/E10--npc-response-to-downed-targets`.
  - Client presentation of NPC states (a downed-enemy marker) would need the state byte and tables on the wire.
  - Finer hit keys. `shots` is one switch for hitscan, pellets and projectiles, and down states take no hit keys, so "a down body ignores splash" or "rockets pass a corpse but pellets stop" cannot be said. Accepted; a later key can split them.

### Scripting surface
Normative: owner-approved names. TypeScript shown; the Luau mirror ships too.
```ts
import { defineImpactEvent, defineMod, defineReaction, defineStore, entersLifeState, npcs, read, update, updateState } from "postretro";
import { progression } from "./combat-lifecycle";

const waves = defineStore("waves", { kills: { type: "number", default: 0, network: "shared" } });

const enemyStates = {
  initial: "alive",
  states: {
    alive: {},
    down: { body: "down" },                              // everything hits a down body
    dead: { body: "corpse", shots: "pass", splash: "hit" },
  },
};
const OVERKILL = -3;

export const enemyDeath = defineImpactEvent("enemy-death", { tag: "enemy" }, (impact) => {
  const { target, source } = impact;
  const killed = target.healthBefore.gt(0).and(target.healthAfter.le(0));
  const gibbed = target.healthAfter.le(OVERKILL);
  return [
    { when: killed, do: [target.playAnim("death"), target.setLifeState("dead"), update(progression.xp.byPlayer(source), (xp) => xp.plus(10))] },
    { when: gibbed, do: [target.setLifeState("dead"), target.despawn()] }, // instant removal, no effect
  ];
});

export const zombie = enemyDeath.override({ tag: "zombie" }, (impact) => {
  const { target, source } = impact;
  const killed = target.healthBefore.gt(0).and(target.healthAfter.le(0));
  const fragged = target.inLifeState("down").and(target.healthAfter.le(OVERKILL));
  return [
    { when: killed.and(fragged.not()), do: [
      target.playAnim("down"), target.setLifeState("down"), update(progression.xp.byPlayer(source), (xp) => xp.plus(5)),
      target.setHealth(target.maxHealth, { afterMs: 3_000 }), target.setLifeState("alive", { afterMs: 3_000 }),
    ] },
    { when: fragged, do: [target.setLifeState("dead"), target.despawn(), update(progression.xp.byPlayer(source), (xp) => xp.plus(15))] },
  ];
});

// A wave's kill count: a named reaction on entering the corpse state, writing a store slot.
const countKill = defineReaction("waves.countKill", updateState(waves.kills, read(waves.kills).plus(1)));
export const waveKills = npcs({ tag: "wave" }).on(entersLifeState("dead"), [countKill]);

export default defineMod({
  name: "Example", id: "example", version: "1",
  stores: [progression, waves],
  defaultNpcLifeStates: enemyStates,  // a descriptor's own `lifeStates` replaces it whole
  corpses: { budget: 48 },            // a map's worldspawn `corpse_budget` overrides it
  reactions: [countKill],
  events: [enemyDeath, zombie],
  npcEvents: [waveKills],
});
```

## Acceptance
### Automated
States and events:
- [ ] `setLifeState("dead")` on an NPC enters `dead` and fires its entry reaction once that tick; set again while in `dead`, it fires nothing. Two NPCs entering on one tick fire twice, in entry order. An entry event returned in `npcEvents` from `setupLevel` fires as one from the manifest does, and unload drops it.
- [ ] An NPC entering `down` then `alive` within one tick fires both entries. A revived zombie that goes down again fires `down`'s entry again.
- [ ] An NPC placed in the map or spawned by a spawner starts in `initial` and fires no entry; `setLifeState` naming `initial` on it then fires nothing (research P-R23).
- [ ] Deferred: `setLifeState("alive", { afterMs: 3000 })` lands 3 s later, on the tick health recovery queued at the same delay lands; a gib in between clears both, and `alive` never fires.
- [ ] `target.inLifeState("down")` reads true for an NPC in `down`; false on the hit that sets `down`, which reads the snapshot before effects; false in `alive` and `dead`. Naming a state no descriptor declares drops the policy at bind with a warning; one another descriptor declares reads false.
- [ ] A `setLifeState("alive", { afterMs: 3000 })` queued before a hot reload that adds a state name lands in `alive`; one naming a state the reload removed warns and skips when it lands (research P-R1).
- [ ] A hot reload that changes the name table fires no entry; an NPC in `dead` stays in `dead`, and `setLifeState("dead")` on it afterwards fires nothing. An NPC whose state the reload removed enters `initial` with a warning and fires nothing (research P-R2). A reload that removes `dead` or makes it a living state takes its corpses out of the budget at the next sweep, keeping their counts; one that makes a living state a corpse state counts its holders at the next sweep as the newest corpses, with no entry (research P-R29).
- [ ] A zombie downed with its revive queued, then set to `dead` without `despawn`, stands up in `alive` when the queue lands, leaves the budget and is not counted again; evicted before then, it never rises (research P-R3).
- [ ] An enemy with states zeroed by a row that queues `setLifeState("dead", { afterMs: 500 })` then `despawn({ afterMs: 500 })` fires the `dead` entry, counts once and is removed; in the reverse order, or with the despawn sooner, no entry fires, the member leaves the `progress` set uncounted, and the undeclared-death warning logs (research P-R4).
- [ ] An NPC that frame-end script damage sets to `dead` and despawns fires its `dead` entry once on the next frame, matched to `npcs({ tag })` by the tags it held at entry, though the body is gone; `progress` counts it once (research P-R5).
- [ ] A brain-bearing descriptor declaring `lifeStates` ignores `defaultNpcLifeStates` entirely; one declaring none takes it; a brainless one never takes it. A state named only in `defaultNpcLifeStates` binds: `target.inLifeState` and `entersLifeState` on it raise no unknown-name warning, and it counts toward the mod-wide name limit.
- [ ] Health alone never changes a state: an NPC at zero health with no policy stays in `alive`, fires nothing, is neither counted nor evicted, and is quiescent as today; a body state at full health stops AI and steering, rides a mover and never blocks one. `setLifeState` naming a state the target lacks warns and skips.
- [ ] Load rejects `rejoin` or a player capability key on an NPC descriptor or in `defaultNpcLifeStates`, a body key on a player descriptor, and `lifeStates` on a brainless non-player descriptor. An `initial` naming a `down` or `corpse` state, in a descriptor or in `defaultNpcLifeStates`, rejects load; one naming a living state loads.
- [ ] Removal fires no event. Unload and `restartLevel`, with a body with states at zero health in `alive`, one in `down` with its revive queued, and a corpse lying, fire no event, log no undeclared-death warning, clear queued state changes and empty the budget's age order.
Settling and revive:
- [ ] An enemy with states zeroed by a row that queues `setLifeState("down", { afterMs: 500 })` is neither counted by `progress` nor in the budget, before the write lands or after, is never evicted at any budget, enters `down` when the write lands, and its queued revive lands (research P-R6). Breakable wreckage never takes a budget slot; a breakable in a `progress` tag zeroed with a queued 2 s despawn counts at its removal, not at the sweep, and one left lying at zero health never counts, as today; a `setHealth` landing on wreckage after a sweep has seen it at zero health heals it, with no warning; and a player pawn is never counted.
- [ ] Undeclared death: an enemy with states whose killing row sets `dead` and calls `despawn()`, in either order, in one row or across two matching rows, fires `dead`'s entry, counts once and logs no warning (research P-R24). One only despawned at zero health, in `alive` or in `down`, counts nothing, leaves the `progress` set, and logs the undeclared-death warning once for its descriptor however many die that way; so does one whose `setLifeState("dead", { afterMs: 0 })` was queued after an immediate `despawn()`, which enters nothing. One that settled in `dead`, was set to `alive` at zero health and then despawned logs the warning too, and its one count stands (research P-R27). A stateless enemy despawned at zero health counts once and logs none (research P-R6). Each warning case runs on a descriptor that has not yet warned.
- [ ] State alone decides death: an NPC set to `dead` at full health is dead at the sweep, so `progress` counts it, the budget counts it and can evict it, and the default corpse passes a hitscan and a projectile, a `splash: "pass"` corpse takes no rocket splash, and an NPC whose target it is never attacks it. A corpse in `dead` healed by `setHealth(max)` stays in `dead`, counted and in the budget with its age, and logs no warning (research P-R22).
- [ ] An NPC set to `dead` above zero health and despawned at once, by an in-tick hit and by a frame-end script impact, fires `dead`'s entry, counts once in `progress`, takes no budget slot and logs no undeclared-death warning (research P-R28).
- [ ] A death cancelled before the sweep does not settle, though its entries fired: at budget 0, an NPC set to `dead` and then, later that tick, to `alive` and healed fires both entries but is neither counted nor evicted, so a wave count on `dead`'s entry reads one while `progress` counts none (research P-R7). A stateless enemy whose killing-hit row runs `setHealth(1)` (research P-R8), or one zeroed by splash whose later pellet that tick runs a last-stand `setHealth(1)` row (research P-R7), is alive at 1 after the sweep, logs no warning, and is not counted. A stateless enemy zeroed by frame-end script damage whose row queues `setHealth(max, { afterMs: 0 })` stands at full health after the next tick's sweep, uncounted and with no warning (research P-R26).
- [ ] A stateless enemy with `setHealth(max, { afterMs: 3000 })` queued on its killing hit, or queued above zero before it dies (research P-R9), stays at zero: the write is refused when it lands, warns once for its descriptor, and the body counts once in `progress` and the budget at its death's sweep. An immediate `setHealth(max)` from a hit on a later tick, `source.grantHealth` (its rocket landing after its death), and a reaction or trigger-bound `grantHealth` addressing NPCs are each refused with the same warning (research P-R10, P-R20). A grant reaching it earlier in its zeroing tick, before the sweep, heals it with no warning, and it is not counted (research P-R25). A `setHealth` on a live stateless enemy heals it.
- [ ] A `progress` at 1.0 over enemies that enter `dead` fires on the tick the last one enters it, not at its removal; one over zombies fires only when the last is fragged, never on an entry into `down`. A member raised from `dead` and killed again counts once (research P-R11). A stateless member counts, in `progress` and the budget, at the sweep of the tick it reaches zero health; one gibbed by a frame-end drain before any sweep counts at removal; one despawned above zero health leaves the set. The teleporter closet gate opens on its last enemy's death in both runtimes, logging no undeclared-death warning.
Dev rewards:
- [ ] The combat zombie and `target_dummy` each go down, enter `down`, and stand back up in `alive` on the combat demo map, logging neither the stateless-revive nor the undeclared-death warning. A grep gate over both runtimes' scripts finds a positive `setHealth` only in the `dummy` and `combat-zombie` policies, and a test over every dev map's placements finds every entity those two policies resolve to on a descriptor that declares states, its own or the default.
- [ ] Zombie: going down pays 5 XP to the killer; a frag while down pays 15 to the fragger, also when another player; an overkill on the downing hit downs it and pays 5, never 15. A non-reviving dev enemy pays 10 once.
- [ ] One shotgun shell whose earlier pellet downs the zombie and a later pellet overkills it pays 5 then 15, fires `down` then `dead` in that order, and clears the queued revive (research P-R12).
Budget:
- [ ] At budget B, with no player perceiving any corpse, the corpse count never exceeds B; the (B+1)th evicts the oldest; two bodies becoming dead on one tick with one slot free evict the oldest corpse already lying; with none lying, the one that became dead earlier in that tick, a stateless enemy zeroed by a projectile before a pellet's corpse entry included (research P-R30).
- [ ] An old perceived corpse and a newer unperceived one: the unperceived goes first. With every corpse perceived, or with no perception sample — no id-51 set, no player pawn, or every player outside camera cells — the oldest goes (research P-R13).
- [ ] Three ticks in one frame at budget B: a corpse evicted in the first stops counting and intercepting rays at once, later ticks evict no extra corpse, and it is removed at that frame's end (research P-R14).
- [ ] At budget B with B corpses lying, a gib (a corpse entry plus `despawn()`) counts once in `progress`, evicts no other corpse, and leaves the count at B (research P-R21).
- [ ] A corpse that moves to another corpse state, or leaves corpse status and returns within one tick, keeps its age; one that a sweep finds out of corpse status and a later sweep finds back is the newest (research P-R15).
- [ ] The budget's age order holds only live counted corpses: after corpses leave by gib, timed despawn, revive and eviction, its length equals the live counted-corpse count (a test-only accessor).
- [ ] Exemption, at budget B with B non-exempt corpses lying: a placed `keep_corpse 1` enemy's corpse stays, the count stays B, and a new non-exempt corpse evicts a non-exempt one. A spawner with `keep_corpse 1` gives every spawn the same, through repeated fires; a sibling spawner without it, and a placed sibling without it or with `0`, are counted and evicted as usual. The spawner's own `_tags` do not exempt anything.
- [ ] A `progress` gate whose last member is a placed `keep_corpse 1` boss fires on the boss's death.
- [ ] `sdk/TrenchBroom/postretro.fgd` offers `keep_corpse` with choices `0` and `1` on the `AiEnemy` base and on `entity_spawner`, and on no other class (a grep gate).
- [ ] A `keep_corpse` value other than `0` or `1` fails `prl-build`; a PRL whose placement carries `keep_corpse 2` anyway logs an error at load, and that body's corpse is counted and evicted as unmarked.
- [ ] After a descriptor hot reload, a placed `keep_corpse 1` enemy's corpse and a `keep_corpse 1` spawner's spawn stay exempt, and the spawner's later spawns are exempt too.
- [ ] Budget 0 evicts each corpse on the tick it became one and removes it at that frame's end; its entry still fires once and `progress` counts it once. A map value overrides the mod's; either clamps to the ceiling with one warning; absent takes the engine default. A PRL at the prior EnvironmentVolumes version loads with no map budget and takes the mod's. A hot reload lowering B evicts at the next tick; raising it evicts nothing; changing `corpses.budget` under a map `corpse_budget` leaves the level's budget and its corpses unchanged.
Hit rules:
- [ ] A down body, an NPC with states at zero health in `alive`, and a stateless enemy at zero health during a queued 4 s despawn each take damage and run their policy from a pellet, a projectile, splash and a crush, and stop the shot; an overkill pellet gibs the last (research P-R16). An NPC whose target is a body never attacks it.
- [ ] Breakable wreckage keeps today's hit rules: at zero health, splash skips it, a projectile striking it is spent without damage or policy, and a queued despawn makes it immune to every hit. A stateless enemy at zero health with no despawn queued takes a projectile and splash, running its policy on each.
- [ ] Engine default corpse: a hitscan or projectile through it hits the live enemy behind; a rocket's splash on it runs its policy. `shots: "stop"` stops that shot at the corpse and runs its policy; `splash: "pass"` keeps the splash off; a crush reaches either. Each keeps its rule through a queued 4 s despawn. A live target with a queued despawn stays immune, as today.
Co-op and scale:
- [ ] Loopback co-op: a client's hitscan through a shots-pass corpse lands on the enemy behind; through a shots-stop corpse, idle or during a queued 4 s despawn, or through a down body, it lands on the body and runs its policy.
- [ ] Loopback co-op at budget 0: a client hit applied in the post-tick flush that zeros a stateless enemy, and one that sets `dead`, each count in `progress` and are removed at that frame's end, as a host hit on the same tick would be (research P-R17).
- [ ] A late joiner's hitscan through a shots-pass corpse that settled before it joined hits the enemy behind. A hot reload switching `dead` to `shots: "stop"` on a still corpse reaches an acked loopback client, whose next hitscan stops at the corpse (research P-R18). A corpse whose bit does not change sends no delta after its client acks it.
- [ ] Loopback co-op: a client hitscan record naming a body that, on the host when it applies, passes shots is refused with no damage or policy; one naming an enemy behind a body that has just begun to stop shots lands on that enemy (research P-R19).
- [ ] Loopback co-op: an NPC entering `dead` runs its entry reaction once on the host and never on the client; the wave count reads one on both.
- [ ] A late joiner's baseline holds at most B counted corpses plus the exempt ones.
- [ ] Peers whose mods differ only in `corpses.budget` or in NPC life states, the mod default included, compute the same compatibility digest and are admitted together.
- [ ] Horde stress fixture: waves far past B, counted by entry reactions; corpses stay at or under B and the registry's live count stays bounded.
Surface:
- [ ] The Scripting surface example, as a `content/dev` fixture with `waves.kills` minted in `content/dev/identity.json`, runs in both runtimes and lowers identically.
### Manual
- [ ] Single player, dev horde map: corpses stay until the budget fills, then leave out of view; the exempt corpses stay; the zombie gets up unless fragged, and the XP HUD shows both awards; a rocket gibs a corpse; shots pass through corpses.
- [ ] Each dev map with enemies, played to its last kill, logs neither the undeclared-death nor the stateless-revive warning.
- [ ] Two-client co-op at 150 ms (`POSTRETRO_NET_LAG`): a client sees the same corpses leave and shoots through them; a frag by the second player pays that player.
- [ ] Horde stress run, B at the ceiling: pin fixture, inputs, machine class, worker count and baseline; measure frame time and AI tick; the ceiling is that cost plus 25% (`testing_guide.md` §Resource bounds).

## Path
- Assumes `updateState` is exported from `postretro`: its own change (`claude/updatestate-core`) lands first, and the example and the recipes import it from there.
- Player life states to mirror: `LifeStatesDescriptor` (`entities/data_descriptors/types/life_states.rs`), the mod-wide `life_state_names` table and `life_state_inputs::resolve_life_state_id`, `life_state_commands::set_life_state` (today it skips non-player targets), `startup/life_state_validation.rs`, `rebuild_life_state_table` for reload, which collects names from descriptor blocks only, so `defaultNpcLifeStates` names must join it. The player's state lives on `PlayerMovementComponent`; the NPC's needs a host-only home such as health, never a new wire discriminant.
- Events: player events (`players().on`, discrete `assistReceived`) are the shape; `npcs()` resolves Brain holders (`group_resolution::resolve_group`); the drain order beside the death sweep is the executor's.
- Settling: `scripting_systems::health::sweep_deaths` is where a death settles; it collects only depleted bodies today, so a body in a corpse state above zero health must reach it too. Hits flushed after the tick run their own sweep (`host_run_remote_hit_death_sweep`), which settles by the same rule.
- Body rule: `is_damage_target_eligible` serves the AI attack gate (`targeting::selected_target_alive`) and spatial damage (`splash`, `projectile_stage`, netcode `apply_valid_hit_record`, `splash_march::declared_target_live`); split them. Rays: `hit_zones::for_each_hittable_candidate`, `nearest_entity_hit_ignoring`. Quiescence: `is_quiescent`.
- `progress` retiming: `ProgressTracker::on_entity_killed`, today fed only by `FrameEndRemoval::report_to_progress` at removal; the settling sweep feeds it instead, and the removal path keeps only a body removed dead before any sweep; one removed outside a corpse state takes `on_entity_removed` and, at zero health, the undeclared-death warning. Whether `PendingKillCredit` survives is the executor's call.
- Exemption: FGD `sdk/TrenchBroom/postretro.fgd`, placed as the Boundary inventory says. Placement reader beside `data_archetype::always_active_on_spawn`, which keeps reload-surviving state on `BrainComponent`. `SpawnerComponent` gains the flag beside `spawned_tags` (`entity_spawner::spawned_tags_from_entity`, stamped in `spawner.rs`), which, unlike `_tags`, reaches every spawn. The build-time value check sits with `always_active`'s.
- Map budget: read beside worldspawn `ai_wake_lead` in `level-compiler` `parse.rs`. That key reaches the runtime through `MapData` and `pipeline.rs` into the EnvironmentVolumes PRL section (`SectionId::EnvironmentVolumes`, id 52); `ENVIRONMENT_VOLUMES_VERSION` went to 2 to carry it, and `VERSION_WITHOUT_AI_LEAD` still decodes older files (`level-format` `environment_volumes.rs`). Eviction perception: `npc_perception`, `npc_tiers`. Wire: the rays-pass bit joins `EntitySnapshot` metadata and the tracker's equality as `projectile_presentation` does; bump `WIRE_VERSION`.
- Digest: `mod_digest::mod_compatibility_digest_from_registry` names its skips; `compatibility_digest_ignores_attack_budget_fields` is the precedent test.
- Revive refusal: the immediate write in `impact_effects::set_health_inner`, the deferred `SetHealth` landing in `tick_deferred_effects`, and `grant::grant_health` where it reaches a non-player: `source.grantHealth`, reaction `grantHealth` through `grant::dispatch_health`, and trigger-bound `TriggerCommand::GrantHealth` in `trigger_commands`, which calls `grant_health` directly. Not `set_health_absolute`, which player respawn shares.
- Shape chosen: player life states extended to NPCs with body profiles. Strongest rival: engine facts `down` and `corpse` with a `becameCorpse` event and no author-named stages (research R1).
- First slice: an NPC entering `dead` by an impact policy, its entry event bumping a store slot, and a budget of 1 evicting the older of two, in a `crates/sim` test.
- `impact_effects.rs`, `health.rs`, `weapon_stage.rs`, `projectile_stage.rs` and `netcode/src/lib.rs` run long: split before extending where the build adds more than a seam.

## Open questions
None.

## Boundary inventory
Owner-approved names. Every scripting name ships in both runtimes.

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| NPC life states | `LifeStatesDescriptor`, NPC profile | `lifeStates` with `body`, `shots`, `splash` | `components.lifeStates` | `components.lifeStates` | n/a |
| Mod default states | manifest field | `defaultNpcLifeStates` | `defaultNpcLifeStates` | `defaultNpcLifeStates` | n/a |
| Set state | `ImpactEffect` variant, deferred kind | `setLifeState` with `after_ms` | `target.setLifeState(name, { afterMs })` | `target:setLifeState(name, { afterMs = … })` | n/a |
| Read state | impact target input | `@impact.target.inLifeState:<name>` | `target.inLifeState(name)` | `target:inLifeState(name)` | n/a |
| Entry event | NPC event descriptor | `npcEvents`, discrete `entersLifeState` | `npcs({ tag }).on(entersLifeState(name), fire)` | `npcs({ tag = … }):on(entersLifeState(name), fire)` | n/a |
| Mod corpse budget | manifest field | `corpses.budget` | `corpses: { budget }` | `corpses = { budget = … }` | n/a |
| Map corpse budget | level setting | EnvironmentVolumes PRL section, appended after `ai_wake_lead` | n/a | n/a | worldspawn `corpse_budget` |
| Corpse exemption | placement-seeded host flag | n/a | n/a | n/a | `keep_corpse` on `AiEnemy` placements and `entity_spawner` |
| Rays-pass bit | entity record metadata | `rays_pass`, bitcode positional | n/a | n/a | n/a |

## Wire format
The replicated entity record gains `rays_pass: bool` metadata, appended after its existing fields under the bitcode derive. It is true only for a corpse whose state lets shots pass, and absent on despawn records, as all metadata is. It changes only when a body enters or leaves such a state or a reload changes its rule, so an unchanged corpse sends no delta (`net::replication` equality).

A worldspawn `corpse_budget` travels in the EnvironmentVolumes PRL section (id 52), appended after `ai_wake_lead` in that section's existing encoding as a presence flag and a `u32` value; absent means the map sets none. `ENVIRONMENT_VOLUMES_VERSION` advances, and a file at the prior version decodes with the map budget absent, as `VERSION_WITHOUT_AI_LEAD` files decode without the wake lead.
