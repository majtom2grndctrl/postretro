// Level script for maps/allegiance-companion.map: the green switch releases a
// horde wave from both spawners. The drone companion, the mend sidearm and the
// `allegiance.betrayal` reaction the blue switch fires are mod-wide content.
import { defineReaction, getMapEntities } from "postretro";

export function setupLevel() {
  const spawns = getMapEntities("spawner", { tag: "allegiance-wave-spawner" }).flatMap((s) => s.fire());
  return { reactions: [defineReaction("allegiance.wave", { sequence: spawns })] };
}
