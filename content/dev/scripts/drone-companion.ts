// DEV FIXTURE — the drone companion of the allegiance co-op playtest
// (maps/allegiance-companion.map). A rifle trooper in the allegiance example's
// `drones` faction (scripts/mend-weapon.ts). The dev manifest carries the
// example's rows, so the drone fights the horde beside the players, their
// bullets pass it, a mend hit heals it, and the `allegiance.betrayal`
// reaction turns it on them.
//
// Map-placeable via `"classname" "drone_companion"`.

import { brain, candidate, defineEntity } from "postretro";
import { drones } from "./mend-weapon";
import { rifleTrooperEntity } from "./rifle-squads";

const trooper = rifleTrooperEntity.components;
const trooperBehavior = trooper?.behavior;
if (trooperBehavior === undefined || trooperBehavior === null) {
  throw new Error("the rifle trooper must keep its behavior for the drone companion");
}

export const droneCompanionEntity = defineEntity({
  canonicalName: "drone_companion",
  components: {
    ...trooper,
    faction: drones.name,
    behavior: {
      ...trooperBehavior,
      // The horde shell's lanes are narrower than the trooper's 6 m strafe
      // ring, which mostly falls in the walls.
      engagementRadius: 3,
      // It fights one monster after another. The engine leaves a dead target
      // to the graph: without these it aims at the corpse and never fires.
      candidateFilter: candidate.died.not(),
      transitions: {
        ...trooperBehavior.transitions,
        "*": [
          { to: "idle", when: brain.targetDied },
          ...(trooperBehavior.transitions?.["*"] ?? []),
        ],
      },
    },
  },
});
