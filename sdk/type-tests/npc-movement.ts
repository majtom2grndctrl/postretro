import { defineEntity } from "postretro";
import type { BehaviorGraphDescriptor, EntityTypeDescriptor, NpcMovementDescriptor, PlayerMovementDescriptor, SlopesDescriptor } from "postretro";

// The default slopes, written out.
const slopes = {
  climbAngle: 50,
  falloff: [
    { degreesPast: 0, speedScale: 1 },
    { degreesPast: 19, speedScale: 0 },
    { degreesPast: 20, speedScale: -0.1 },
  ],
} satisfies SlopesDescriptor;

const capsule = { radius: 0.2, halfHeight: 0.8, eyeHeight: 0.5 };
const ground = { speed: { walk: 7, run: 11, crouch: 3 }, accel: 15, stepHeight: 0.5 };
const air = {
  forwardSteer: 0.5,
  accel: 10,
  maxControlSpeed: 2,
  bunnyHop: true,
  jumps: 0,
  jumpVelocity: 6.86,
  climbJumpCap: 6.86,
  jumpCeiling: 0,
};
const fall = { terminalVelocity: 40 };

const player = defineEntity({
  components: { movement: { capsule, ground, air, fall, slopes, spacingRadius: 0.6 } },
});

const brute: BehaviorGraphDescriptor = {
  initial: "idle",
  moveSpeed: 3,
  activities: { idle: { animation: "idle", motion: "hold" } },
  transitions: {},
};
const npc = defineEntity({
  components: {
    behavior: brute,
    movement: { slopes: { climbAngle: 35 }, knockback: { scale: 0.5 }, spacingRadius: 0.8 },
  },
});
const plainNpc: EntityTypeDescriptor = { components: { behavior: brute } };
const annotatedNpc: EntityTypeDescriptor = { components: { behavior: brute, movement: { slopes } } };
const prop: EntityTypeDescriptor = { components: { health: { max: 10 } } };

// @ts-expect-error A player needs its `ground`, which only an NPC goes without.
const groundless: EntityTypeDescriptor = { components: { movement: { capsule, air, fall } } };
// @ts-expect-error The same, through the factory.
defineEntity({ components: { movement: { capsule, air, fall } } });
// @ts-expect-error Without `behavior` this is a player, so shared entries alone are not a block.
const slopesOnly: EntityTypeDescriptor = { components: { movement: { slopes } } };
// @ts-expect-error A player's `ground` is no part of an NPC's block.
const groundedNpc: NpcMovementDescriptor = { slopes, ground };
// @ts-expect-error `behavior` makes this an NPC, and `capsule` is a player's.
const capsuledNpc: EntityTypeDescriptor = { components: { behavior: brute, movement: { slopes, capsule } } };
// @ts-expect-error `slopes` replaced it.
const oldSlope: PlayerMovementDescriptor = { capsule, ground: { ...ground, maxSlope: 45 }, air, fall };
// @ts-expect-error A point needs both fields.
const halfPoint: SlopesDescriptor = { falloff: [{ degreesPast: 0 }] };
void [player, npc, plainNpc, annotatedNpc, prop, groundless, slopesOnly, groundedNpc, capsuledNpc, oldSlope, halfPoint];
