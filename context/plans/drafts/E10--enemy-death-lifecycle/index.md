# E10--enemy-death-lifecycle

Brief · resumable · Epic 10 · reads: `context/lib/entity_model.md` §3, §5, §7c · `context/lib/scripting.md` §2 (Impact-policy evaluation), §12 (Spawned NPCs and `progress`) · `context/lib/movement.md` §6 (Corpses ride, never block) · `context/lib/networking.md` §Current contract, §Combat authority · `done/E16--impact-death-lifecycle/` · read at a9b80000

## Problem
Owner-requested capability with an anticipated need: authors decide how an enemy dies and when its body leaves — revivable (Quake zombie), a corpse that stays, a corpse that leaves after a delay, a gib — and what each stage is worth, such as some XP for the first kill and more for the frag; the engine keeps hordes from growing bodies without bound. Today impact policies express a timed corpse (`despawn({ afterMs })`), gib-as-removal and a timed revive (`setHealth(…, { afterMs })`). They cannot keep a corpse that still counts as a kill, because the engine's kill report and `progress` fire only at removal; they cannot tell a down body from a corpse when one policy covers both; and nothing bounds bodies. Bodies also take hits inconsistently: a down or lingering body stops every ray, a lingering one takes no damage, and projectiles and splash never damage a body, so a rocket cannot gib one (research P4). When done, every enemy at zero health is down, a corpse, or removed, by its policy; its final death counts the moment it happens, and a policy can award the down and the frag separately; corpses stay inside a per-level budget the engine enforces; each enemy says how its corpse takes hits, under a mod default; and the dev mod ships each variant.

## Decisions
Recommended; those marked **(owner)** wait on Open questions.

- **Three fates, derived at the death sweep (owner).** A depleted non-player body is *down* while a positive health recovery is queued, a *corpse* otherwise, and *removed* once a despawn lands. A queued `despawn({ afterMs })` makes a timed corpse. The fate is read from health and the deferred-effect queue, which already hold it (research P1); the author gains no fate verb. Rivals: research R1–R3.
- **Death stages are script vocabulary; the engine supplies facts.** Impact policies already read the kill edge, overkill (`healthAfter`) and per-entity state, and award through store writes to `impact.source`. This brief adds one target fact, `down`: whether the body was down at this fire's snapshot. A first-kill award rides the kill-edge row, and a frag award rides a row gated on `down`. Rewards stay mod policy (`combat-lifecycle.ts` "the engine has no concept of a reward").
- **The engine's kill count keys off final death (owner).** A body's kill reports once, at the sweep that finds it latched with no recovery queued, or at its removal at zero health if it was never a corpse; a down body never reports. `progress` reads that report. Diverges from `done/E16--impact-death-lifecycle` (kill at removal): a budgeted corpse may never be removed, so an arena gate would never open, and the dev mod's gate opens 4 s late. A down→revive never inflates kills; a corpse a later policy revives, then kills again, reports again.
- **Corpse budget is the engine floor.** Per level, the engine counts corpses. Past the budget it removes the oldest one no player can currently perceive, else the oldest; an eviction is a removal with no second kill report. The mod declares a default (`corpses.budget`), a map overrides it (worldspawn `corpse_budget`), following `movers.autoCloseMs` and `auto_close_ms`. Both clamp to an engine ceiling, and an absent value takes the engine default; default and ceiling are set from the horde stress row. The floor holds with no death policy: a body nobody gave a fate is a corpse. Down bodies stay outside; their count never exceeds the living population.
- **Corpse hits are per enemy, under a mod default.** A descriptor's `health.corpseHits` overrides the mod's `defaultCorpseHits`, which overrides the engine default: shots pass, splash hits. Resolution is whole-value, as `defaultWeaponPlacement` resolves against a weapon's placement. "Shots" are hitscan, pellets and projectile direct hits; a crush always reaches a corpse. Every corpse follows its resolved rule, timed or not (owner). A corpse hit runs the corpse's policies, so splash gibs it.
- **A down body takes every producer (owner).** Hitscan, pellets, projectiles, splash and crush damage it and run its policies, so a rocket gibs a downed zombie. The AI attack gate still refuses every body (`entity_model.md` §7c).
- **Clients learn which bodies shots pass.** A replicated bit on the entity record says rays pass this entity, so a client casts past the same bodies the host does and declares the enemy behind. The host resolves it; clients never read descriptors for it (`networking.md` §What gates). Splash needs no bit: the host picks splash receivers itself (§Combat authority). Enemy health stays host-only.
- **Placement.** Mechanism (fate, the `down` fact, kill timing, budget, eviction, hit rule) is engine code in the sim, host-authoritative, off the compatibility digest like the attack budget (`entity_model.md` §7c). Stage meaning and rewards are the impact policy's; budget and corpse-hit values are authored. Removal presentation is `ready/coop--remote-presentation-timeline`'s, unchanged.
- **Level lifetime.** Bodies and the budget's order belong to one level. Unload and `restartLevel` clear them with no kill reports. Seams carry none (`entity_model.md` §7e). A hot reload re-reads the budget and corpse-hit rules; a lowered budget evicts down to it at the next tick.
- **First consumer: the dev mod.** `enemy-death` awards XP at final death, keeps its gib, and leaves a budgeted corpse that stays. The combat zombie awards first-kill XP when it goes down and frag XP when gibbed while down. A horde fixture exercises eviction. `docs/scripting-reference.md` death recipes change in the same build.
- **Non-goals.**
  - Respawn and encounter waves (Open questions); `target.respawn` is dropped.
  - Gib presentation — burst, chunks, sound (owner, Open questions). A gib stays an immediate removal, presented when drawn.
  - Ending a down without a hit (cancelling a queued recovery), revive by condition, and revive by another entity: each needs a verb or a cross-entity write path (`scripting.md` §11).
  - NPC reads of a target's fate: `drafts/E10--npc-response-to-downed-targets` owns target-side reads.
  - Bodies persisting across a revisit (roadmap Future, Revisited-map state) or a save (`entity_model.md` §9).

### Scripting surface
Proposed, pending the owner. Normative once settled. TypeScript shown; the Luau mirror ships too.
```ts
import { defineEntity, defineImpactEvent, defineMod, update } from "postretro";
import { progression } from "./combat-lifecycle";

const OVERKILL = -3;

export const enemyDeath = defineImpactEvent("enemy-death", { tag: "enemy" }, (impact) => {
  const { target, source } = impact;
  const killed = target.healthBefore.gt(0).and(target.healthAfter.le(0));
  const gibbed = target.healthAfter.le(OVERKILL); // a level: a later blast gibs the corpse
  return [
    { when: gibbed, do: [target.despawn()] },
    // Nothing queued: a corpse. Its kill counts now; the budget owns its removal.
    { when: killed.and(gibbed.not()), do: [target.playAnim("death")] },
    { when: killed, do: [update(progression.xp.byPlayer(source), (xp) => xp.plus(10))] },
  ];
});

// A queued recovery keeps the body down: no engine kill, outside the budget.
export const zombie = enemyDeath.override({ tag: "zombie" }, (impact) => {
  const { target, source } = impact;
  const killed = target.healthBefore.gt(0).and(target.healthAfter.le(0));
  const gibbed = target.healthAfter.le(OVERKILL);
  return [
    { when: gibbed, do: [target.despawn()] },
    { when: killed.and(gibbed.not()), do: [target.playAnim("down"), target.setHealth(target.maxHealth, { afterMs: 3_000 })] },
    { when: killed, do: [update(progression.xp.byPlayer(source), (xp) => xp.plus(5))] }, // first kill
    { when: target.down.and(gibbed), do: [update(progression.xp.byPlayer(source), (xp) => xp.plus(15))] }, // frag
  ];
});

const brute = defineEntity({
  canonicalName: "brute",
  components: { health: { max: 300, corpseHits: { shots: "stop", splash: "hit" } } /* mesh, behavior … */ },
});

export default defineMod({
  name: "Example", id: "example", version: "1",
  corpses: { budget: 48 },                          // a map's worldspawn `corpse_budget` overrides it
  defaultCorpseHits: { shots: "pass", splash: "hit" }, // the engine default, spelled out
  entities: [brute],
  events: [enemyDeath, zombie],
});
```

## Acceptance
### Automated
Stages and kill reports:
- [ ] A body whose kill-edge policy queues a positive recovery reports no kill and is not counted; when it recovers it resumes AI and never reports that down. Gibbed while down, it reports one kill at removal.
- [ ] A body whose policy queues nothing reports exactly one kill, on the tick its death latches; later hits, its eviction, a gib and a timed despawn report nothing more.
- [ ] A timed corpse (`despawn({ afterMs: 4000 })`) reports its kill at death, not 4 s later, and counts against the budget until removed.
- [ ] An immediate gib at the kill edge reports one kill at removal and is never counted.
- [ ] A corpse a later policy revives leaves the count; killed again, it reports a second kill.
- [ ] A `progress` at 1.0 over corpse-leaving enemies fires on the tick the last one dies; over revivers, only when the last one is gibbed, never while one is down.
- [ ] `down` reads true on a hit to a body with a recovery queued; false on the kill-edge hit that queues the recovery, on a corpse, on a live target and after the recovery lands.
- [ ] Dev zombie: going down awards 5 XP to its killer; gibbing it while down awards 15 XP to the gibber, also when that is another player; a gib on the kill-edge hit awards 5 and never 15. A dev enemy that does not revive awards 10 XP on the hit that kills it, once.
- [ ] A body with no policy at all is a corpse, counted and evictable, brainless health-bearing entities included; a player pawn at zero health is never counted.
Budget:
- [ ] At budget B, the corpse count never exceeds B. The (B+1)th corpse evicts the oldest; two deaths on one tick with one slot free evict in a fixed order.
- [ ] With an old corpse a player perceives and a newer one none perceives, the unperceived one goes first; with every corpse perceived, the oldest goes.
- [ ] Budget 0 keeps no corpse: each is removed at the end of the tick it became one, its kill reported once.
- [ ] A map value overrides the mod's; either above the ceiling clamps to it with one warning; an absent value takes the engine default.
- [ ] A hot reload lowering the budget evicts down to it at the next tick; one raising it evicts nothing. One changing a descriptor's `corpseHits` applies to its existing corpses from the next tick, on host and client.
- [ ] Level unload and `restartLevel` clear bodies with no kill report.
Hit rules:
- [ ] A down body takes damage and runs its policy from a pellet, a projectile, splash and a crush; an NPC whose target is a body never attacks it.
- [ ] Engine default: a hitscan or projectile aimed through a corpse hits the live enemy behind it, and a rocket's splash on the corpse runs its policy and gibs it under the dev policy.
- [ ] A descriptor `shots: "stop"` stops the same shot at the corpse and runs its policy; `splash: "pass"` keeps the rocket's splash off it; a crush still reaches it.
- [ ] A mod `defaultCorpseHits` applies to a descriptor that omits `corpseHits`; a descriptor that sets it wins whole, so a descriptor naming only `shots` takes the engine default for `splash`, not the mod's.
- [ ] Under the engine default, a shot through a timed corpse during its delay passes and a rocket's splash on it runs its policy and gibs it.
Co-op and scale:
- [ ] Loopback co-op: a client's hitscan through a shots-pass corpse declares and lands on the live enemy behind it; through a shots-stop one, on the corpse. A down body stops the client's shot on both peers.
- [ ] A late joiner's baseline holds at most B corpses.
- [ ] Horde stress fixture: kills far past B across spawner waves; the corpse count stays at or under B and the registry's live count stays bounded. Frame time and AI tick with B at the ceiling: measure and report (`testing_guide.md` §Resource bounds); the ceiling is that measured cost plus margin.
- [ ] The Scripting surface example, as a `content/dev` fixture, runs in both runtimes and lowers identically.
### Manual
- [ ] Single player, dev horde map: corpses stay until the budget fills, then leave out of view; the zombie gets up unless gibbed and the XP HUD shows both awards; a rocket gibs a corpse; shots pass through corpses.
- [ ] Two-client co-op at 150 ms (`POSTRETRO_NET_LAG`): a client sees the same corpses leave and shoots through them; a frag by the second player credits that player.

## Path
- Stages and kill: `scripting_systems::health::sweep_deaths` (latch, `PendingKillCredit`), `impact_effects::run_end_of_frame_removal_pass` and `FrameEndRemoval::report_to_progress` (today's only kill sink), the deferred queue in `impact_effects`. The `down` fact joins the impact target's pre-effect snapshot beside `healthBefore`. The budget needs one level-scoped ordered set beside the sweep.
- Hit rule: `is_damage_target_eligible` serves the AI attack gate (`targeting::selected_target_alive`) and spatial damage (`splash`, `projectile_stage`, netcode `apply_valid_hit_record`, `splash_march::declared_target_live`); split the body rule from the attack gate. Ray candidates: `hit_zones::for_each_hittable_candidate`, `nearest_entity_hit_ignoring`. Default resolution precedent: `defaultWeaponPlacement`, `defaultDamageType`.
- Perception for eviction: the NPC tiers' per-player id-51 step (`npc_perception`, `npc_tiers`).
- Wire: the rays-pass bit joins `EntitySnapshot` metadata and the tracker's equality as `projectile_presentation` does; bump `WIRE_VERSION` (`networking.md` §Version gates).
- Shape chosen: stages derived from existing state plus one fact. Strongest rival: NPC author-named life states (research R1).
- First slice: the sweep classifying a no-recovery body as a corpse and reporting its kill, with a budget of 1 evicting the older of two, in a `crates/sim` test.
- `impact_effects.rs`, `health.rs`, `weapon_stage.rs`, `projectile_stage.rs` and `netcode/src/lib.rs` run long: split before extending where the build adds more than a seam.

## Open questions
- Fate model: derived fates plus a `down` fact (recommended), NPC author-named life states with closed profiles as players have, or a descriptor `death` block. The owner's stage-vocabulary answer keeps the recommendation: the policy row that queues or withholds a recovery already names the stage, and one fact makes it readable. It narrows the gap to R1, which wins if authors want stages of their own beyond down and dead — owner — **blocks build**
- `progress` stage: fixed at final death (recommended; a script wanting another stage counts through a store slot and a crossing), or a per-`progress` choice of stage — owner — **blocks build**
- `down` and corpse-hit names: `target.down`; `defaultCorpseHits` and `health.corpseHits` as `{ shots: "pass" | "stop", splash: "hit" | "pass" }`, or booleans — owner — **blocks build**
- Down bodies take every producer, rockets included (recommended), or keep today's hitscan-only reach — owner — **blocks build**
- A timed corpse follows its corpse-hit rule during its delay (recommended, one rule), or stays immune as today — owner — **blocks build**
- Budget scope: every non-player body, breakables included (recommended, keeps the floor whole), or only brain-bearing enemies — owner — **blocks build**
- Encounter waves: keep wave vocabulary out of this brief and draft it separately beside E18's playable encounter (recommended; research §Encounter waves). This brief supplies final-death timing and the `down` fact the wave gates read — owner — **blocks build**
- Gibs: keep gib presentation out (recommended; a separate gibs brief attaches to the drawn removal), or add a minimal authored removal presentation here — owner — **blocks build**

## Boundary inventory
Proposed names, pending the owner.

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| Down fact | impact target snapshot input | `@impact.target.down` | `target.down` | `target.down` | n/a |
| Mod corpse budget | manifest field | `corpses.budget` | `corpses: { budget }` | `corpses = { budget = … }` | n/a |
| Map corpse budget | level setting | n/a | n/a | n/a | worldspawn `corpse_budget` |
| Mod corpse hits | manifest field | `defaultCorpseHits` | `defaultCorpseHits` | `defaultCorpseHits` | n/a |
| Enemy corpse hits | health descriptor field | `corpseHits` with `shots`, `splash` | `health.corpseHits` | `health.corpseHits` | n/a |
| Rays-pass bit | entity record metadata | `rays_pass`, bitcode positional | n/a | n/a | n/a |

## Wire format
The replicated entity record gains `rays_pass: bool` metadata, appended after its existing fields under the bitcode derive. It is true only for a corpse whose resolved rule lets shots pass, and absent on despawn records, as all metadata is. It changes only when a body enters or leaves corpse fate or a hot reload changes its rule, so an unchanged corpse sends no delta (`net::replication` equality).
