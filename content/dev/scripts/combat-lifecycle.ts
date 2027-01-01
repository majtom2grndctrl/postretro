// DEMO CONTENT — mod-global impact lifecycle for the combat demo.
//
// Dummies and the combat zombie recover from a downing hit. A finishing hit
// while down gibs them. Ordinary enemies become corpses on the killing hit.

import {
  defineImpactEvent,
  defineReaction,
  defineStore,
  defineTriggerEvent,
  update,
  when,
  type NpcLifeStatesDescriptor,
  type TriggerEventParams,
} from "postretro";
import { armor, shield } from "./defenses";
import { shock } from "./damage-types";
import { shellsBuck } from "./resources";
import { damageNumberRows } from "./combat-presentation";

export const defaultNpcLifeStates = {
  initial: "alive",
  states: {
    alive: {},
    down: { body: "down" },
    dead: { body: "corpse" },
  },
} satisfies NpcLifeStatesDescriptor;

// REFERENCE CONTENT — XP belongs to its earning player, while teamKills is one
// session-wide counter. The two slots share a policy below so the cardinality
// decision is visible in the authoring surface rather than hidden in engine code.
export const progression = defineStore("progression", {
  xp: {
    type: "number",
    default: 0,
    perOwner: true,
    persist: true,
    network: "ownerPrivate",
  },
  teamKills: {
    type: "number",
    default: 0,
    network: "shared",
  },
  // The player's shield progression, each shaped like `xp`: the shield's
  // capacity bonus, its recharge tech, and the gear level of its shock ward.
  shieldCapacity: {
    type: "number",
    default: 0,
    perOwner: true,
    persist: true,
    network: "ownerPrivate",
  },
  shieldTech: {
    type: "number",
    default: 0,
    perOwner: true,
    persist: true,
    network: "ownerPrivate",
  },
  shockWard: {
    type: "number",
    default: 0,
    perOwner: true,
    persist: true,
    network: "ownerPrivate",
  },
});

const RESURRECT_DELAY_MS = 3_000;
// Each hit checks its raw overkill. Stored health floors at zero, so a
// 3-damage pellet on a downed target reads `healthAfter = -3`.
const FINISHER_OVERSHOOT = -3;

export const combatDummyLifecycle = defineImpactEvent(
  "combat-dummy-lifecycle",
  // Scope this lifecycle to combat-demo's `dummy` tag, not the reusable
  // `target_dummy` descriptor: splash-damage-demo gives its dummies distinct
  // `splash_*` tags. Do not use a catalog-level filter here, because direct CLI
  // map loads intentionally have no catalog tags and must still run this policy.
  { tag: "dummy" },
  (impact) => {
    const target = impact.target;
    const downed = target.healthBefore.gt(0).and(target.healthAfter.le(0));
    const fragged = target.inLifeState("down").and(target.healthAfter.le(FINISHER_OVERSHOOT));

    return [
      ...damageNumberRows(impact),
      {
        when: downed,
        do: [
          target.setLifeState("down"),
          target.setHealth(target.maxHealth, { afterMs: RESURRECT_DELAY_MS }),
          target.setLifeState("alive", { afterMs: RESURRECT_DELAY_MS }),
        ],
      },
      { when: fragged, do: [target.setLifeState("dead"), target.despawn()] },
    ];
  },
);

// The default for the dev mod's `enemy` tag. Corpses stay until the level
// evicts them or a high-damage hit gibs them.
//
// This is the base of a base/override pair. Selection evicts an earlier matching
// policy with the same `id`, and an override matches only where BOTH its own tag
// and its base's tag are present — so a specialization is always a strict subset
// of this policy's reach, and where it applies this one does not run at all.
export const enemyDeath = defineImpactEvent(
  "enemy-death",
  // Deliberately mod-global with no `levels`: a level-gated base never lands its
  // filter, and its overrides are then dropped as targeting an unknown event.
  { tag: "enemy" },
  (impact) => {
    const target = impact.target;
    const killed = target.healthBefore.gt(0).and(target.healthAfter.le(0)).and(target.inLifeState("dead").not());
    const gibbed = target.healthAfter.le(FINISHER_OVERSHOOT);

    return [
      ...damageNumberRows(impact),
      { when: killed.and(gibbed.not()), do: [target.playAnim("death")] },
      {
        when: killed,
        do: [target.setLifeState("dead"), update(progression.xp.byPlayer(impact.source), (xp) => xp.plus(10))],
      },
      { when: gibbed, do: [target.setLifeState("dead"), target.despawn()] },
    ];
  },
);

// REFERENCE CONTENT — this mod-global kill payout grants 8 `shells.buck` per
// dummy kill, plus per-player XP and one shared team-kill count. It is one
// possible economy policy, not engine behavior; a real mod replaces it whole.
export const ammoOnKill = defineImpactEvent(
  "ammo-on-kill",
  { tag: "dummy" },
  (impact) => {
    const killed = impact.target.healthBefore.gt(0).and(impact.target.healthAfter.le(0));

    return [
      {
        when: killed,
        do: [
          impact.source.grantResource(shellsBuck, 8),
          // Same reward and policy; only the slot and this owner address decide
          // that XP is one per-player pot rather than one shared session pot.
          update(progression.xp.byPlayer(impact.source), (cur) => cur.plus(10)),
          update(progression.teamKills, (cur) => cur.plus(1)),
        ],
      },
    ];
  },
);

// The combat-demo zombie keeps getting back up, which is the point of that
// walkthrough. Authored as an override of `enemy-death` rather than as its
// own event: a separate id would not evict the base, so the zombie would be
// despawned by the default policy AND resurrected by this one on the same hit.
//
// The map tags it `enemy combat-zombie`, which is what makes the override match.
export const combatZombieLifecycle = enemyDeath.override(
  // This map-local tag makes the policy work for direct CLI loads without
  // changing the reference enemy's behavior in other dev maps.
  { tag: "combat-zombie" },
  (impact) => {
    const target = impact.target;
    const downed = target.healthBefore.gt(0).and(target.healthAfter.le(0));
    const fragged = target.inLifeState("down").and(target.healthAfter.le(FINISHER_OVERSHOOT));

    return [
      ...damageNumberRows(impact),
      {
        when: downed,
        do: [
          target.playAnim("death"),
          target.setLifeState("down"),
          update(progression.xp.byPlayer(impact.source), (xp) => xp.plus(5)),
          target.setHealth(target.maxHealth, { afterMs: RESURRECT_DELAY_MS }),
          target.setLifeState("alive", { afterMs: RESURRECT_DELAY_MS }),
        ],
      },
      {
        when: fragged,
        do: [
          target.setLifeState("dead"),
          target.despawn(),
          update(progression.xp.byPlayer(impact.source), (xp) => xp.plus(15)),
        ],
      },
    ];
  },
);

// A booster pad adds 25 shield: a mod-global rule over every volume tagged
// `shield_booster`.
export const booster = defineReaction("combat.shieldBooster", (on: TriggerEventParams) =>
  on.activators.grantLayer(shield, 25),
);
export const boosterPads = defineTriggerEvent({ tag: "shield_booster", event: "enter", fire: [booster] });

// Refund the attacker a quarter of a shock hit that breaks a layer and leaves
// a live target's shield empty; mark a target whose armor is gone.
export const shieldBreak = defineImpactEvent("shield-break", { tag: "enemy" }, (impact) => [
  when(
    impact.broke
      .and(impact.type(shock))
      .and(impact.target.defense(shield).current.le(0))
      .and(impact.target.healthBefore.gt(0)),
    [impact.source.grantLayer(shield, impact.absorbed.times(0.25))],
  ),
  when(impact.target.defense(armor).current.le(0), [impact.target.setState("exposed", 1)]),
]);
