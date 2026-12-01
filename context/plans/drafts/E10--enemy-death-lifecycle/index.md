# E10--enemy-death-lifecycle

Brief · resumable · Epic 10 · reads: `context/lib/entity_model.md` §3, §5, §7c · `context/lib/scripting.md` §2 (Impact-policy evaluation), §12 (Player life states, Player events, Spawned NPCs and `progress`) · `context/lib/movement.md` §6 (Corpses ride, never block) · `context/lib/networking.md` §Current contract, §Combat authority · `done/E18--player-life-states/` · `done/E16--impact-death-lifecycle/` · read at a9b80000

## Problem
Owner-requested capability with an anticipated need: authors decide how an enemy dies and when its body leaves — down and revivable (Quake zombie), a corpse that stays, a corpse that leaves after a delay, a gib — and attach reactions to each stage, such as a wave's kill count on death or XP for the first kill and more for the frag; the engine keeps hordes from growing bodies without bound. Today impact policies express a timed corpse, gib-as-removal and a timed revive, but an enemy has no stage an author can name, set, read or react to. The engine's only death signal is a kill report at removal that feeds `progress`, so a corpse that stays never counts. Nothing bounds bodies, and bodies take hits inconsistently: a down or lingering body stops every ray, a lingering one takes no damage, and projectiles and splash never damage a body (research P4). When done, enemies declare named life states as players do; policies move them between states; entering a state is an event reactions attach to; corpses stay inside a per-level budget, except bodies a map exempts; a body with no states cannot revive; `progress` counts a death when the body becomes a corpse; each corpse state says how it takes hits, under a mod default; and the dev mod ships each variant.

## Decisions
Owner-settled.

- **Enemies take the player life-state shape.** A non-player descriptor declares `lifeStates` — `initial` and named `states`, each a closed-key profile — from the mod-wide name table players use (`done/E18--player-life-states`). An NPC spawns in `initial`; after that only an impact policy's `target.setLifeState(name, { afterMs? })` changes it. Health never changes a state. Reads: `target.inLifeState(name)` in impact policies, as `source.inLifeState` reads a player. What differs, with no seat and no movement replay to gate: no `rejoin` and no player capability keys, both rejected on an NPC; the state lives in a host-only field, not on player movement; nothing replicates but the rays-pass bit below.
- **The NPC profile is about the body.** `body`: absent for a living state, `"down"` or `"corpse"`. A body state is quiescent at any health: no AI, no steering, rides and never blocks movers (`movement.md` §6). A corpse state may set `shots` (`"pass"` or `"stop"`) and `splash` (`"hit"` or `"pass"`). Living and down states keep no hit keys, because everything hits them: hitscan, pellets, projectiles, splash and crush, each running the target's policies. So does a zero-health body in no body state. The AI attack gate still refuses every body (`entity_model.md` §7c).
- **Mod default, whole-value.** `defaultNpcLifeStates` applies to every brain-bearing descriptor that declares none; a descriptor's own `lifeStates` replaces it whole, as `defaultWeaponPlacement` resolves against a weapon's placement. A corpse state that omits `shots` or `splash` takes the engine default: shots pass, splash hits. A crush always reaches a body.
- **No states, no revive.** A non-player body that declares no life states, its own or the mod default, cannot be revived. A health write that would take such a body from zero to positive health is refused when it lands, immediate or deferred, with one warning per descriptor naming it; a write while it is alive heals as today. Not checkable at load: a policy's tag filter can match stateless and stateful descriptors, and tags are map data. Refusal warns and skips, as `setLifeState` on a target lacking the state does (`scripting.md` §12). Reviving takes a declared down state. So a stateless body's death is final at zero health, which is what lets it count there.
- **Entering a state is an event.** `npcs({ tag? }).on(entersLifeState(name), fire)`, returned in `npcEvents` from the manifest or `setupLevel`, fires once per NPC per entry, host-only, after the tick, in entry order. It is discrete, like `assistReceived`, not a per-tick condition: hordes evaluate nothing between entries, and an entry and exit inside one tick still fire. Re-entering the current state is a no-op and fires nothing. A kill count is a reaction on the corpse state's entry that updates a store slot; XP rides the impact row that sets the state, where `impact.source` names the killer. Reactions own every stage's meaning (`combat-lifecycle.ts`: "the engine has no concept of a reward").
- **`progress` counts a death when the body becomes a corpse.** A map-placed member counts once, on the tick it becomes a corpse in the budget's sense below, or at its removal at zero health if it never was one; entering a down state never counts, and a revived member that becomes a corpse again does not count twice. Diverges from `done/E16--impact-death-lifecycle` (kill reported at removal): a corpse that stays would never count. Its guarantee that a revive never inflates kills holds: down states never count, and a stateless body cannot revive. Install-time membership, runtime spawns never counting and removal above zero health leaving the set are unchanged (`scripting.md` §12). Authored counts — waves, XP — are entry reactions.
- **Corpse budget is the engine floor.** Per level, the engine counts corpses: NPCs in a corpse state, and non-player bodies at zero health in no body state, which includes bodies with no states. Past the budget it removes the oldest no player can perceive, else the oldest. The mod sets `corpses.budget`, a map overrides it with worldspawn `corpse_budget` (as `movers.autoCloseMs` and `auto_close_ms` do), and both clamp to an engine ceiling. Default and ceiling come from the horde stress row. Down states stay outside: a down body is still part of the population.
- **A map key exempts a body.** `keep_corpse` (`0` or `1`) on any placed entity with health — an enemy, a breakable, any body the budget could evict — exempts its corpse; on an `entity_spawner` it exempts everything that spawner spawns. An exempt corpse is never counted and never evicted, in any state. The FGD carries it on a new `Damageable` base class that `AiEnemy` inherits and a mod's health-bearing classes extend, and directly on `entity_spawner`. Reading follows the placement keys `enabled_on_spawn` and `always_active` (`data_archetype::always_active_on_spawn`), and the spawner hand-down follows `spawned_tags` (`entity_spawner::spawned_tags_from_entity`, stamped in `spawner.rs`), which, unlike `_tags`, reaches every spawn. `prl-build` refuses any other value; a PRL carrying one logs an error and treats the key as absent. The flag is placement-seeded host state that a descriptor reload keeps, as the aggro gate is.
- **A gib is a corpse entry plus immediate removal.** The row sets the corpse state and calls `despawn()`. The entry event fires; the body leaves at frame end with no effect, presented when drawn (`ready/coop--remote-presentation-timeline`).
- **A timed corpse follows its hit rule.** A corpse state's `shots` and `splash` hold through a queued `despawn({ afterMs })`. A queued despawn keeps making a non-body immune.
- **Clients learn which bodies shots pass.** The host resolves one bit per entity, carried on its replicated record, so a client casts past the bodies the host does and declares the enemy behind. Splash needs none: the host picks splash receivers (`networking.md` §Combat authority). NPC state names stay host-only, unlike a player's state byte, which client gates need.
- **Placement.** States, events, budget and hit rules are engine mechanism in the sim, host-authoritative and off the compatibility digest, like the attack budget (`entity_model.md` §7c). Stage meaning, rewards and counts are the author's.
- **Level lifetime.** States, the budget's order and queued state changes belong to one level. Unload and `restartLevel` clear them and fire no events. Seams carry none (`entity_model.md` §7e). Hot reload remaps NPC states by name as for players and re-reads budgets and hit rules; a lowered budget evicts down to it at the next tick.
- **First consumer: the dev mod.** Its default table: `alive`, `down` (`body: "down"`) and `dead` (`body: "corpse"`). `enemy-death` sets `dead`, awards XP on that row, and gibs on overkill. The combat zombie sets `down`, awarding first-kill XP, then returns to `alive` after 3 s with full health; gibbed while in `down`, it sets `dead` and awards frag XP. `target_dummy` has no brain, so it declares its own `alive` / `down` / `dead` table, and `combatDummyLifecycle` moves to `down` and back the same way; every dev revive then runs through a down state. Story fixture: a placed character, a breakable and a spawner, each `keep_corpse 1`, beside non-exempt siblings. Horde fixture: waves counted by an entry reaction. `docs/scripting-reference.md` gains the recipes.
- **Non-goals.**
  - Encounter waves — live wave counts, spawn on a health threshold, recursive spawning — and retiring `progress`. The owner's encounter brief does both in one change and migrates `progress` consumers there; it gates on this brief's entry events.
  - Gore and gib visuals, in a separate future brief.
  - A removal event: no named consumer, and a gib's corpse entry already fires.
  - NPC group `setLifeState`, revive by condition or by another entity (necromancer): no consumer yet.
  - Client presentation of NPC states (a downed-enemy marker) would need the state byte and tables on the wire.
  - Bodies persisting across a revisit or a save (`entity_model.md` §9).
  - Finer hit keys. `shots` is one switch for hitscan, pellets and projectiles, and down states take no hit keys, so "a down body ignores splash" or "rockets pass a corpse but pellets stop" cannot be said. Accepted; a later key can split them.

### Scripting surface
Normative: owner-approved names. TypeScript shown; the Luau mirror ships too.
```ts
import { defineImpactEvent, defineMod, entersLifeState, npcs, update, updateState, read } from "postretro";
import { progression, waves } from "./stores";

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

// A wave's kill count: a reaction on entering the corpse state.
const countKill = updateState(waves.kills, read(waves.kills).plus(1));
export const waveKills = npcs({ tag: "wave" }).on(entersLifeState("dead"), [countKill]);

export default defineMod({
  name: "Example", id: "example", version: "1",
  defaultNpcLifeStates: enemyStates,  // a descriptor's own `lifeStates` replaces it whole
  corpses: { budget: 48 },            // a map's worldspawn `corpse_budget` overrides it
  events: [enemyDeath, zombie],
  npcEvents: [waveKills],
});
```

## Acceptance
### Automated
States and events:
- [ ] `setLifeState("dead")` on an NPC enters `dead` and fires its entry reaction once that tick; set again while in `dead`, it fires nothing. Two NPCs entering on one tick fire twice, in entry order.
- [ ] An NPC entering `down` then `alive` within one tick fires both entries. A revived zombie that goes down again fires `down`'s entry again.
- [ ] Deferred: `setLifeState("alive", { afterMs: 3000 })` lands 3 s later, on the tick health recovery queued at the same delay lands; a gib in between clears both, and `alive` never fires.
- [ ] `target.inLifeState("down")` reads true for an NPC in `down`; false on the hit that sets `down`, which reads the snapshot before effects; false in `alive` and `dead`. Naming a state no descriptor declares drops the policy at bind with a warning; one another descriptor declares reads false.
- [ ] A stateless enemy queued `setHealth(max, { afterMs: 3000 })` on its killing hit stays at zero: the write is refused when it lands, warns once for its descriptor, and the body counts once in `progress` and the budget on its zero-health tick. An immediate `setHealth(max)` on it is refused the same way. A `setHealth` on a live stateless enemy heals it.
- [ ] A declared enemy in `down` with a queued revive is neither counted by `progress` nor in the budget, and is never evicted at any budget; its revive lands.
- [ ] Health alone never changes a state: an NPC at zero health with no policy stays in `alive` and fires nothing. `setLifeState` naming a state the target lacks warns and skips. `rejoin` or a player capability key on an NPC descriptor rejects load; a body key on a player descriptor rejects load.
- [ ] A descriptor declaring `lifeStates` ignores `defaultNpcLifeStates` entirely; one declaring none takes it.
- [ ] A body state stops AI and steering at full health; a living state at zero health is quiescent as today.
- [ ] Removal fires no event. Unload and `restartLevel` fire none and clear queued state changes.
- [ ] A `progress` at 1.0 over enemies that enter `dead` fires on the tick the last one enters it, not at its removal; one over zombies fires only when the last is fragged, never on an entry into `down`. A member revived from `dead` and killed again counts once. A stateless member counts on the tick it reaches zero health; one gibbed by a frame-end drain before any sweep counts at removal; one despawned above zero health leaves the set. The teleporter closet gate opens on the last death, not 4 s later.
Dev rewards:
- [ ] The combat zombie and `target_dummy` each go down, enter `down`, and stand back up in `alive` on the combat demo map; no dev map run logs the stateless-revive warning.
- [ ] Zombie: going down pays 5 XP to the killer; a frag while down pays 15 to the fragger, also when another player; an overkill on the downing hit downs it and pays 5, never 15. A non-reviving dev enemy pays 10 once.
Budget:
- [ ] At budget B the corpse count never exceeds B; the (B+1)th evicts the oldest; two entries on one tick with one slot free evict in a fixed order.
- [ ] An old perceived corpse and a newer unperceived one: the unperceived goes first. All perceived: the oldest goes.
- [ ] Exemption, at budget B with B non-exempt corpses lying: a placed `keep_corpse 1` character's corpse stays, the count stays B, and a new non-exempt corpse evicts a non-exempt one. A spawner with `keep_corpse 1` gives every spawn the same, through repeated fires; a sibling spawner without it, and a placed sibling without it or with `0`, are counted and evicted as usual. The spawner's own `_tags` do not exempt anything. A breakable's wreckage at zero health with `keep_corpse 1` stays; an unmarked breakable's is evicted. A `keep_corpse` value other than `0` or `1` fails `prl-build`.
- [ ] A down body is never counted. A body at zero health in no body state, stateless ones and brainless breakables included, is counted. A player pawn never is.
- [ ] Budget 0 removes each corpse at the end of the tick it became one. A map value overrides the mod's; either clamps to the ceiling with one warning; absent takes the engine default. A hot reload lowering B evicts at the next tick; raising it evicts nothing.
Hit rules:
- [ ] A down body, and a zero-health body in no body state, each take damage and run their policy from a pellet, a projectile, splash and a crush, and stop the shot. An NPC whose target is a body never attacks it.
- [ ] Engine default corpse: a hitscan or projectile through it hits the live enemy behind; a rocket's splash on it runs its policy. `shots: "stop"` stops that shot at the corpse and runs its policy; `splash: "pass"` keeps the splash off; a crush reaches either.
- [ ] A corpse with a queued 4 s despawn passes the shot and takes the splash during the delay. A live target with a queued despawn stays immune, as today.
Co-op and scale:
- [ ] Loopback co-op: a client's hitscan through a shots-pass corpse lands on the enemy behind; through a shots-stop corpse or a down body, on the body.
- [ ] A late joiner's baseline holds at most B counted corpses plus the exempt ones.
- [ ] Horde stress fixture: waves far past B, counted by entry reactions; corpses stay at or under B and the registry's live count stays bounded. Frame time and AI tick with B at the ceiling: measure and report (`testing_guide.md` §Resource bounds); the ceiling is that cost plus margin.
- [ ] The Scripting surface example, as a `content/dev` fixture, runs in both runtimes and lowers identically.
### Manual
- [ ] Single player, dev horde map: corpses stay until the budget fills, then leave out of view; the exempt corpses stay; the zombie gets up unless fragged, and the XP HUD shows both awards; a rocket gibs a corpse; shots pass through corpses.
- [ ] Two-client co-op at 150 ms (`POSTRETRO_NET_LAG`): a client sees the same corpses leave and shoots through them; a frag by the second player pays that player.

## Path
- Player life states to mirror: `LifeStatesDescriptor` (`entities/data_descriptors/types/life_states.rs`), the mod-wide `life_state_names` table and `life_state_inputs::resolve_life_state_id`, `life_state_commands::set_life_state` (today it skips non-player targets), `startup/life_state_validation.rs`, `rebuild_life_state_table` for reload. The player's state lives on `PlayerMovementComponent`; the NPC's needs a host-only home such as health, never a new wire discriminant.
- Events: player events (`players().on`, discrete `assistReceived`) are the shape; the drain order beside the death sweep is the executor's.
- Body rule: `is_damage_target_eligible` serves the AI attack gate (`targeting::selected_target_alive`) and spatial damage (`splash`, `projectile_stage`, netcode `apply_valid_hit_record`, `splash_march::declared_target_live`); split them. Rays: `hit_zones::for_each_hittable_candidate`, `nearest_entity_hit_ignoring`. Quiescence: `is_quiescent`.
- `progress` retiming: `ProgressTracker::on_entity_killed`, today fed only by `FrameEndRemoval::report_to_progress` at removal; the corpse transition feeds it instead, and the removal path keeps only the never-a-corpse case. Whether `PendingKillCredit` survives is the executor's call.
- Exemption: a `Damageable` base under `AiEnemy` in `sdk/TrenchBroom/postretro.fgd`, and `entity_spawner` there; `data_archetype.rs` placement readers; `SpawnerComponent` gains the flag beside `spawned_tags`; the build-time value check sits with `always_active`'s.
- Eviction perception: `npc_perception`, `npc_tiers`. Wire: the rays-pass bit joins `EntitySnapshot` metadata and the tracker's equality as `projectile_presentation` does; bump `WIRE_VERSION`.
- Revive refusal: the immediate write in `impact_effects::set_health_inner` and the deferred `SetHealth` landing in `tick_deferred_effects`, not `set_health_absolute`, which player respawn and grants share.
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
| Entry event | NPC event descriptor | `npcEvents`, discrete `entersLifeState` | `npcs({ tag }).on(entersLifeState(name), fire)` | same | n/a |
| Mod corpse budget | manifest field | `corpses.budget` | `corpses: { budget }` | `corpses = { budget = … }` | n/a |
| Map corpse budget | level setting | n/a | n/a | n/a | worldspawn `corpse_budget` |
| Corpse exemption | placement-seeded host flag; `SpawnerComponent` field | n/a | n/a | n/a | `keep_corpse` on `Damageable` placements (`AiEnemy` inherits it) and `entity_spawner` |
| Rays-pass bit | entity record metadata | `rays_pass`, bitcode positional | n/a | n/a | n/a |

## Wire format
The replicated entity record gains `rays_pass: bool` metadata, appended after its existing fields under the bitcode derive. It is true only for a corpse whose state lets shots pass, and absent on despawn records, as all metadata is. It changes only when a body enters or leaves such a state or a reload changes its rule, so an unchanged corpse sends no delta (`net::replication` equality).
