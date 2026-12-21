// DEV FIXTURE — the drone companion of the allegiance co-op playtest
// (maps/allegiance-companion.map). A rifle trooper in the allegiance example's
// `drones` faction (scripts/mend-weapon.ts). The dev manifest carries the
// example's rows, so the drone fights the horde beside the players, their
// bullets pass it, a mend hit heals it, and the `allegiance.betrayal`
// reaction turns it on them.
//
// Map-placeable via `"classname" "drone_companion"`.

import { defineEntity } from "postretro";
import { drones } from "./mend-weapon";
import { rifleTrooperEntity } from "./rifle-squads";

export const droneCompanionEntity = defineEntity({
  canonicalName: "drone_companion",
  components: {
    ...rifleTrooperEntity.components,
    faction: drones.name,
  },
});
