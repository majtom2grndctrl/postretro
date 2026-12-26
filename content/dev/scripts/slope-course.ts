// DEV FIXTURE — the slope course's own characters (maps/slope-course.map): a
// second player class and an enemy, each with its own `slopes`, beside the
// default `player` and `reference_enemy`. Each differs from its original in
// `slopes` alone, so what changes on a ramp is the ramp's doing.
// See: docs/scripting-reference.md (Slopes)

import { defineEntity } from "postretro";
import { playerEntity } from "./player";
import { referenceEnemyEntity } from "./reference-enemy";

// Climbs where the default player stops: full speed to 60°, half at 70°,
// standing still at 74° and slipping by 75°, the course's steepest ramp. A
// player class: a `player_spawn` picks it with `entity_class player_climber`.
export const climberPlayerEntity = defineEntity({
  canonicalName: "player_climber",
  ghost: true,
  components: {
    ...playerEntity.components,
    movement: {
      ...playerEntity.components.movement,
      slopes: {
        climbAngle: 60,
        falloff: [
          { degreesPast: 0, speedScale: 1 },
          { degreesPast: 10, speedScale: 0.5 },
          { degreesPast: 14, speedScale: 0 },
          { degreesPast: 15, speedScale: -0.1 },
        ],
      },
    },
  },
});

// The brute that climbs less: `climbAngle` alone moves the default falloff, so
// it stands still at 54° and slides past 55°, and goes round a 60° ramp.
// Map-placeable via `"classname" "slope_brute"`.
const { behavior, movement, ...brute } = referenceEnemyEntity.components!;
export const slopeBruteEntity = defineEntity({
  canonicalName: "slope_brute",
  components: {
    ...brute,
    behavior: behavior!,
    movement: {
      spacingRadius: movement!.spacingRadius,
      slopes: { climbAngle: 35 },
    },
  },
});
