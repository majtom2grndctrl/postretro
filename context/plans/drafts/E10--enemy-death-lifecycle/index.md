# E10--enemy-death-lifecycle

Brief · resumable · Epic 10 · reads: `context/lib/entity_model.md` §3, §5, §7c · `context/lib/scripting.md` §2 (Impact-policy evaluation), §12 (Spawned NPCs and `progress`) · `context/lib/movement.md` §6 (Corpses ride, never block) · `context/lib/networking.md` §Current contract · `done/E16--impact-death-lifecycle/` · read at a9b80000

## Problem
Owner-requested capability with an anticipated need: authors decide how an enemy dies and when its body leaves — revivable (Quake zombie), a corpse that stays, a corpse that leaves after a delay, a gib, an enemy that respawns after a delay — and the engine keeps hordes from growing bodies without bound. Today impact policies express a timed corpse (`despawn({ afterMs })`), gib-as-removal and a timed revive (`setHealth(…, { afterMs })`). They cannot express a corpse that stays and still counts as a kill (kills report only at removal), a respawn, or any bound on bodies. Bodies also take hits inconsistently: a down or lingering body stops every ray, a lingering one takes no damage, and projectiles and splash never damage a body, so a rocket cannot gib one (research P4). When done, every enemy that reaches zero health is down, a corpse, or removed, by the author's policy; a corpse counts its kill when it dies and stays inside a per-level corpse budget the engine enforces; an author can respawn an enemy after a delay; every damage producer treats bodies by one rule, on host and client alike; and the dev mod ships each variant.

## Decisions
Recommended; those marked **(owner)** wait on Open questions.

- **Three fates, derived at the death sweep (owner).** A depleted non-player body is *down* while a positive health recovery is queued, a *corpse* otherwise, and *removed* once a despawn lands. A queued `despawn({ afterMs })` makes a timed corpse. The fate is read from health and the deferred-effect queue, which already hold it (research P1); the author gains no fate verb. Rivals (NPC life states, a descriptor `death` block, an explicit corpse verb): research R1–R3.
- **A kill reports when the body becomes a corpse (owner).** The report fires at the sweep that finds a latched body with no recovery queued, or at its removal if it was removed first; a down body never reports. Diverges from `done/E16--impact-death-lifecycle` (kill at removal): a body inside a budget may never be removed, so an arena `progress` gate would never open. Down→revive still never inflates kills. A corpse a later policy revives, then kills again, reports again.
- **Corpse budget is the engine floor (owner).** Per level, the engine counts corpses. Past the budget it removes the oldest, preferring one no player can currently perceive; an eviction is a removal with no second kill report. The mod declares a default, a map may override it, and both clamp to an engine ceiling. The floor holds with no death policy at all: a body nobody gave a fate is a corpse. Down bodies stay outside: their count never exceeds the living population.
- **Respawn is an impact effect (owner).** `respawn({ afterMs })` queues a fresh entity of the target's descriptor, with its tags, at the pose it first spawned at. The queue is level-scoped, so the body's own fate (evicted, gibbed, revived) never cancels it. A queued respawn waits while a live pawn or agent overlaps the pose, as player respawn does (`scripting.md` §12). It is a runtime spawn: it never joins a `progress` total (`scripting.md` §12). It gets a new network identity and emerges on clients like any runtime spawn. Rivals: research R4, R5.
- **One body hit rule across producers (owner).** A down body takes damage and runs its policies from hitscan, pellets, projectiles, splash and crush alike. A corpse lets rays and projectiles pass by default; splash and crush still reach it, so a blast gibs it. A descriptor may make its corpses shootable. A timed corpse keeps today's rule: once its despawn is queued, nothing damages it. The AI attack gate still refuses every body (`entity_model.md` §7c).
- **Clients learn corpse fate from the host.** A corpse flag rides the replicated entity record, so a client's ray passes the same bodies the host's does and declares the enemy behind. Down and live bodies need no flag; both stop rays. Enemy health stays host-only (`networking.md`). Needed only under the pass-through default above.
- **Placement.** Mechanism (fate, budget, eviction, respawn queue, hit rule) is engine code in the sim, host-authoritative, off the compatibility digest like the attack budget (`entity_model.md` §7c). Policy is the impact policy's. Values are authored. Removal presentation is `ready/coop--remote-presentation-timeline`'s, unchanged.
- **Level lifetime.** Bodies, the budget's order and queued respawns belong to one level. Unload and `restartLevel` clear them with no kill reports. Seams carry none (`entity_model.md` §7e). A hot reload re-reads the budget and evicts down to a lowered one at the next tick.
- **First consumer: the dev mod.** `enemy-death` keeps its gib and leaves a budgeted corpse that stays; the combat zombie stays revivable; a respawn fixture and a horde fixture exercise respawn and eviction. `docs/scripting-reference.md` death recipes change in the same build.
- **Non-goals.**
  - Gib presentation — burst, chunks, sound (owner, Open questions). A gib stays an immediate removal, presented when drawn.
  - Revive by condition or by another entity (necromancer). Both need a cross-entity write path (`scripting.md` §11).
  - Named NPC life states and capability profiles (research R1), and NPC reads of a target's fate: `drafts/E10--npc-response-to-downed-targets` owns target-side reads.
  - Bodies persisting across a revisit (roadmap Future, Revisited-map state) or a save (`entity_model.md` §9).

### Scripting surface
Proposed, pending the owner. Normative once settled. TypeScript shown; the Luau mirror ships too.
```ts
import { defineImpactEvent, defineMod } from "postretro";

const OVERKILL = -3;

export const enemyDeath = defineImpactEvent("enemy-death", { tag: "enemy" }, (impact) => {
  const target = impact.target;
  const killed = target.healthBefore.gt(0).and(target.healthAfter.le(0));
  const gibbed = target.healthAfter.le(OVERKILL); // a level: a later blast gibs the corpse
  return [
    { when: gibbed, do: [target.despawn()] },
    // Nothing queued: the body is a corpse, its kill counts now, the budget owns its removal.
    { when: killed.and(gibbed.not()), do: [target.playAnim("death")] },
  ];
});

// A queued recovery keeps the body down: no kill, outside the budget.
export const zombie = enemyDeath.override({ tag: "zombie" }, (impact) => {
  const target = impact.target;
  const killed = target.healthBefore.gt(0).and(target.healthAfter.le(0));
  const gibbed = target.healthAfter.le(OVERKILL);
  return [
    { when: gibbed, do: [target.despawn()] },
    { when: killed.and(gibbed.not()), do: [target.playAnim("down"), target.setHealth(target.maxHealth, { afterMs: 3_000 })] },
  ];
});

// A fresh grunt arrives at this one's spawn pose 10 s after it dies, whatever becomes of the body.
export const respawningGrunt = enemyDeath.override({ tag: "respawns" }, (impact) => {
  const target = impact.target;
  const killed = target.healthBefore.gt(0).and(target.healthAfter.le(0));
  return [{ when: killed, do: [target.playAnim("death"), target.respawn({ afterMs: 10_000 })] }];
});

export default defineMod({
  name: "Example", id: "example", version: "1",
  corpses: { budget: 48 }, // a map's worldspawn `corpse_budget` overrides it
  events: [enemyDeath, zombie, respawningGrunt],
  // descriptor opt-in: components.health.corpse = { shootable: true }
});
```

## Acceptance
### Automated
Fates and kill reports:
- [ ] A body whose kill-edge policy queues a positive recovery reports no kill and is not counted; when it recovers it resumes AI and never reports that down. Gibbed while down, it reports one kill at removal.
- [ ] A body whose policy queues nothing reports exactly one kill, on the tick its death latches; later hits, its eviction, a gib and a timed despawn report nothing more.
- [ ] A timed corpse (`despawn({ afterMs: 4000 })`) reports its kill at death, not 4 s later, and counts against the budget until removed.
- [ ] An immediate gib at the kill edge reports one kill at removal and is never counted.
- [ ] A corpse a later policy revives leaves the count; killed again, it reports a second kill.
- [ ] An arena `progress` at 1.0 over corpse-leaving enemies fires on the tick the last one dies.
- [ ] A body with no policy at all is a corpse: counted and evictable.
Budget:
- [ ] At budget B, the corpse count never exceeds B. The (B+1)th corpse evicts the oldest; two deaths on one tick with one slot free evict in a fixed order.
- [ ] With one old corpse a player perceives and a newer one no player perceives, the unperceived one goes first; with every corpse perceived, the oldest goes.
- [ ] Budget 0 keeps no corpse: each is removed at the end of the tick it became one, its kill reported once.
- [ ] A map value overrides the mod's; either above the ceiling clamps to it with one warning; an absent value takes the engine default.
- [ ] A hot reload lowering the budget evicts down to it at the next tick; one raising it evicts nothing.
- [ ] Level unload and `restartLevel` clear bodies and queued respawns with no kill report.
Respawn:
- [ ] `respawn({ afterMs: 10000 })` spawns one fresh entity of the same descriptor and tags at the original's spawn pose 10 s after the effect, whether the body was meanwhile evicted, gibbed, revived or kept. `afterMs: 0` spawns on the next tick.
- [ ] A respawn whose pose a live pawn or agent overlaps waits and spawns on the first clear tick; one queued at unload never spawns.
- [ ] A respawned enemy neither raises nor counts toward a tag `progress` total.
Hit rule:
- [ ] A down body takes damage and runs its policy from a pellet, a projectile, splash and a crush.
- [ ] A rocket's splash gibs a corpse under the dev policy; a hitscan or projectile aimed through a non-shootable corpse hits the live enemy behind it; with `shootable: true` the same shot stops at the corpse and runs its policy.
- [ ] A timed corpse takes no damage from any producer.
- [ ] An NPC whose target is a body never attacks it.
Co-op and scale:
- [ ] Loopback co-op: a client's hitscan through a non-shootable corpse declares and lands on the live enemy behind it; through a shootable one, the corpse.
- [ ] A late joiner's baseline holds at most B corpses.
- [ ] Horde stress fixture: many more kills than B (spawner waves plus respawn); the corpse count stays at or under B and the registry's live count stays bounded. Frame time and AI tick at B equal to the ceiling: measure and report (`testing_guide.md` §Resource bounds); the ceiling is that measured cost plus margin.
- [ ] The Scripting surface example, as a `content/dev` fixture, runs its three variants and the budget in both runtimes, lowering identically.
### Manual
- [ ] Single player, dev horde map: corpses stay until the budget fills, then leave out of view; the zombie gets up unless gibbed; a rocket gibs a corpse; shots pass through corpses.
- [ ] Two-client co-op at 150 ms (`POSTRETRO_NET_LAG`): a client sees the same corpses leave, shoots through them, and sees a respawned grunt emerge.

## Path
- Fate and kill: `scripting_systems::health::sweep_deaths` (latch, `PendingKillCredit`), `impact_effects::run_end_of_frame_removal_pass` and `FrameEndRemoval::report_to_progress` (today's only kill sink), the deferred queue in `impact_effects`. A body's fate is a read of `HealthComponent` plus `DeferredEffectComponent`; the budget needs one level-scoped ordered set beside the sweep.
- Hit rule: `is_damage_target_eligible` serves both the AI attack gate (`targeting::selected_target_alive`) and spatial damage (`splash`, `projectile_stage`, netcode `apply_valid_hit_record`, `splash_march::declared_target_live`); split the body rule from the attack gate. Ray candidates: `hit_zones::for_each_hittable_candidate`, `nearest_entity_hit_ignoring`.
- Perception for eviction: the NPC tiers' per-player id-51 step (`npc_perception`, `npc_tiers`).
- Respawn: spawner spawn and tagging (`crates/sim/src/spawner.rs`); spawn pose from placement or spawner provenance (`DescriptorProvenance`); occupancy from `placement_occupancy`.
- Wire: the corpse flag rides the entity record (`EntitySnapshot` metadata, as `projectile_presentation` does); bump `WIRE_VERSION` (`networking.md` §Version gates).
- Shape chosen: fates derived from existing state, one level-scoped budget. Strongest rival: NPC author-named life states (research R1).
- First slice: the sweep classifying a no-recovery body as a corpse and reporting its kill, with a budget of 1 evicting the older of two, in a `crates/sim` test.
- `impact_effects.rs`, `health.rs`, `weapon_stage.rs`, `projectile_stage.rs` and `netcode/src/lib.rs` run long: split before extending where the build adds more than a seam.

## Open questions
- Fate model: derived fates over today's effects (recommended), NPC author-named life states with closed profiles as players have, or a descriptor `death` block — owner — **blocks build**
- Kill timing: report when the body becomes a corpse (recommended), or keep removal and accept that kept corpses never count — owner — **blocks build**
- Budget surface and values: mod `corpses.budget` plus worldspawn `corpse_budget` (recommended) or mod-only; eviction prefers unperceived then oldest (recommended) or oldest only; default and ceiling set from the horde stress row (prior: 64 and 256); scope covers every non-player body (recommended) or only brain-bearing enemies — owner — **blocks build**
- Body hit rule: corpses pass rays by default with a `health.corpse.shootable` opt-in (recommended, brings the wire flag), corpses stop rays as today but take damage from every producer, or per-descriptor with no default; and whether a timed corpse stays immune (recommended) — owner — **blocks build**
- Respawn surface: `target.respawn({ afterMs })` impact effect (recommended), a descriptor `respawn` field, or a spawner-side setting — owner — **blocks build**
- Gibs: keep gib presentation out (recommended; a separate gibs brief attaches to the drawn removal), or add a minimal authored removal presentation here — owner — **blocks build**
- Respawn pose for a spawner's output: its own spawn pose (recommended) or the spawner's current pose — **delegated**

## Boundary inventory
Proposed names, pending the owner.

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| Mod corpse budget | manifest field | `corpses.budget` | `corpses: { budget }` | `corpses = { budget = … }` | n/a |
| Map corpse budget | level setting | n/a | n/a | n/a | worldspawn `corpse_budget` |
| Respawn effect | `ImpactEffect` variant | `respawn` effect, `after_ms` | `target.respawn({ afterMs })` | `target:respawn({ afterMs = … })` | n/a |
| Shootable corpse | health descriptor field | `corpse.shootable` | `health.corpse.shootable` | `health.corpse.shootable` | n/a |
| Corpse flag | entity record metadata | `corpse`, bitcode positional | n/a | n/a | n/a |

## Wire format
Only under the pass-through default. The replicated entity record gains `corpse: bool` metadata, appended after its existing fields under the bitcode derive, false for every non-body; absent on despawn records, as all metadata is. It changes only when the host's body enters or leaves corpse fate, so an unchanged corpse sends no delta (`net::replication` equality).
