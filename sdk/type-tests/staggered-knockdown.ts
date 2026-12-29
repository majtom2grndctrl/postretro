// A poise break: hits build up a total, and at the limit the enemy falls, sits
// until the marker runs out, gets up and fights on. The mod and a level script
// share one file here; a real level script imports `broken`.
// Luau twin: luau/staggered-knockdown.luau.

import {
  brain,
  defineAttack,
  defineEntity,
  defineImpactEvent,
  defineMod,
  defineReaction,
  defineStatus,
  defineStrike,
  hasStatus,
  npcs,
  type BehaviorActivities,
  type BehaviorTransitions,
} from "postretro";

const POISE_LIMIT = 60;
// A marker: no damage, and its duration is the window for free hits.
// Longer than the fall clip. Registered in `defineMod`'s `statuses`.
export const broken = defineStatus({ damage: 0, tickMs: 100, durationMs: 2000 });

const blastStrike = defineStrike({ arc: 90, reach: 50, damage: 8 });
const blast = defineAttack({ strike: blastStrike, cooldownMs: 500 });

const activities: BehaviorActivities = {
  idle: { animation: "idle", motion: "hold" },
  engage: { animation: "aim", motion: "hold", action: { attack: blast } },
  knockdown: {
    staggered: true,
    layers: {
      stages: {
        initial: "fall",
        activities: {
          fall: { animation: "knocked_back", motion: "hold" },
          sit: { animation: "sit_dazed", motion: "hold" }, // loops
          rise: { animation: "get_up", motion: "hold" },
        },
        transitions: {
          fall: [{ to: "sit", when: brain.animationDone }],
          sit: [{ to: "rise", when: hasStatus(broken).not() }],
          rise: [{ to: "fall", when: hasStatus(broken) }], // broken again
        },
      },
    },
  },
};
const transitions: BehaviorTransitions = {
  "*": [{ to: "knockdown", when: hasStatus(broken) }],
  idle: [{ to: "engage", when: brain.hasTarget }],
  // Not under "*": it would trade the enemy back and forth with the marker's
  // row while the marker lives.
  engage: [{ to: "idle", when: brain.hasTarget.not() }],
  knockdown: [{ to: "engage", when: hasStatus(broken).not().and(brain.animationDone) }],
};

const champion = defineEntity({
  canonicalName: "champion",
  components: {
    health: { max: 1000 },
    behavior: { initial: "idle", moveSpeed: 3.5, activities, transitions },
  },
});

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

export default defineMod({
  name: "Staggered knockdown",
  id: "staggered-knockdown",
  version: "1",
  statuses: [broken],
  entities: [champion],
  events: [poise],
});

// A level script pulls the same trigger:
const bringDown = defineReaction("boss.bringDown", npcs({ tag: "boss" }).applyStatus(broken));

export function setupLevel() {
  return { reactions: [bringDown] };
}

// @ts-expect-error `staggered` is a boolean.
const wrongType: BehaviorActivities = { down: { animation: "fall", staggered: 1 } };
void wrongType;
