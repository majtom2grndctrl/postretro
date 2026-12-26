// DEMO CONTENT — `cannon_champion`: the cannon brute with poise.
//
// It fights exactly as `cannon_brute` does (scripts/arm-cannon.ts), with three
// times its health. Hits add up to a poise total, and at the limit the `poise`
// policy applies the `broken` marker. The graph answers with a knockdown: it
// falls, sits open to free hits until the marker runs out, gets up and fights
// on. A second marker, `posed`, holds an idle one in its guard until a level
// script clears it.
//
// Map-placeable via `"classname" "cannon_champion"`, or `closet_champion` among
// enemies of no declared faction. The policy reads the placement's tag, so give
// it `"_tags" "enemy champion"`.
// See: docs/scripting-reference.md (Recipe: poise and a knockdown)

import { brain, defineEntity, defineImpactEvent, hasStatus } from "postretro";
import type { BehaviorActivities, BehaviorTransitions, EntityTypeDescriptor } from "postretro";
import { defaultEnemyFaction } from "postretro/combat";
import { cannonBruteEntity } from "./arm-cannon";
import { broken, posed } from "./statuses";

const CHAMPION_HEALTH = 300;
const POISE_LIMIT = 60;

const { health, mesh, behavior } = cannonBruteEntity.components!;
if (!health || !mesh || !behavior) {
  throw new Error("cannon_brute must keep its health, mesh and behavior for the champion");
}
const { "*": bruteExits = [], ...bruteTransitions } = behavior.transitions;

const activities: BehaviorActivities = {
  ...behavior.activities,
  knockdown: {
    staggered: true,
    layers: {
      stages: {
        initial: "fall",
        activities: {
          fall: { animation: "knocked_back", motion: "hold" },
          sit: { animation: "sit_dazed", motion: "hold" },
          rise: { animation: "get_up", motion: "hold" },
        },
        transitions: {
          fall: [{ to: "sit", when: brain.animationDone }],
          sit: [{ to: "rise", when: hasStatus(broken).not() }],
          rise: [{ to: "fall", when: hasStatus(broken) }],
        },
      },
    },
  },
  pose: { animation: "reveal_hold", motion: "hold", staggered: true },
};

// The brute's `"*"` exits, keyed by the activities they leave. Under `"*"`
// they would also be true in a knockdown whose target is gone, and trade the
// champion back and forth with the marker's row until the marker ran out.
const transitions: BehaviorTransitions = {
  ...bruteTransitions,
  "*": [{ to: "knockdown", when: hasStatus(broken) }],
  // Only an idle champion takes the pose, so one knocked out of it fights on.
  idle: [{ to: "pose", when: hasStatus(posed) }, ...(bruteTransitions.idle ?? [])],
  engage: [...bruteExits, ...(bruteTransitions.engage ?? [])],
  retreat: [...bruteExits, ...(bruteTransitions.retreat ?? [])],
  knockdown: [{ to: "engage", when: hasStatus(broken).not().and(brain.animationDone) }],
  pose: [
    { to: "engage", when: hasStatus(posed).not().and(brain.hasTarget) },
    { to: "idle", when: hasStatus(posed).not() },
  ],
};

export const cannonChampionEntity: EntityTypeDescriptor = defineEntity({
  canonicalName: "cannon_champion",
  components: {
    ...cannonBruteEntity.components,
    health: { ...health, max: CHAMPION_HEALTH },
    mesh: {
      ...mesh,
      animations: {
        ...mesh.animations,
        // Each stage's clip starts on the pose the one before it ends on.
        knocked_back: { clip: "knocked_back", loop: false, crossfadeMs: 80, interrupt: "snap" },
        sit_dazed: { clip: "sit_dazed", loop: true, crossfadeMs: 80 },
        get_up: { clip: "get_up", loop: false, crossfadeMs: 120 },
        reveal_hold: { clip: "reveal_hold", loop: true, crossfadeMs: 200 },
      },
    },
    behavior: { ...behavior, activities, transitions },
  },
});

// The closet's residents have no declared faction, so they would brawl with a
// rifle trooper shut in with them. This one is on their side.
export const closetChampionEntity: EntityTypeDescriptor = defineEntity({
  canonicalName: "closet_champion",
  components: { ...cannonChampionEntity.components, faction: defaultEnemyFaction },
});

// Hits on a standing champion add up; the one that reaches the limit empties
// the total and breaks it. Hits while the marker lives count for nothing here,
// though their damage lands.
export const poise = defineImpactEvent({ tag: "champion" }, (impact) => {
  const target = impact.target;
  const standing = target.healthAfter.gt(0).and(target.hasStatus(broken).not());
  const total = target.state("poise").plus(impact.amount);
  return [
    { when: standing.and(total.lt(POISE_LIMIT)), do: [target.setState("poise", total)] },
    {
      when: standing.and(total.ge(POISE_LIMIT)),
      do: [target.setState("poise", 0), target.applyStatus(broken)],
    },
  ];
});
