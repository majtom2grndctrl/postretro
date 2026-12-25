// DEMO CONTENT — rifle squads on the shared Mixamo clip library.
//
// Two enemies that reuse the limitator's statechart and modal rifle, each with
// a faction of its own, so a dev map can stage groups that hold separate ground
// and then meet. A squad on one target takes turns on the `ranged` token: two
// fire while the rest strafe. Their models ship with no clips; the animations
// they inherit from the limitator, the directional walks included, bind from
// `models/clip_libraries/mixamo_rifle/library.gltf` at load.
//
// Each carries its own AR_4 bake, mounted through `mesh.mounts` for the one
// rifle its attacks fire: a rigid mount is solved against one character's
// `hand_r` frame, and these rigs differ from the limitator's.
//
// Map-placeable via `"classname" "rifle_trooper"` / `"rifle_warrior"`.

import { defineEntity, glow } from "postretro";
import type { EntityTypeDescriptor } from "postretro";
import { squadRifleEntity } from "./enemy-rifle";
import { limitatorEntity } from "./limitator";

export const RIFLE_TROOPERS_FACTION = "rifle.troopers";
export const RIFLE_WARRIORS_FACTION = "rifle.warriors";
// Matches the limitator's own tolerance, which both squads inherit.
export const RIFLE_TOLERANCE = 4;

const limitator = limitatorEntity.components;
const limitatorHealth = limitator.health;
const limitatorMesh = limitator.mesh;
if (
  limitatorHealth === undefined ||
  limitatorHealth === null ||
  limitatorMesh === undefined ||
  limitatorMesh === null
) {
  throw new Error("limitator must retain its health and mesh for the rifle squads");
}
const limitatorBehavior = limitator.behavior;
if (limitatorBehavior === undefined || limitatorBehavior === null) {
  throw new Error("limitator must retain its behavior for the rifle squads");
}

function rifleEnemy(
  canonicalName: string,
  faction: string,
  model: string,
  rifle: string,
  height: number,
  spacingRadius: number,
): EntityTypeDescriptor {
  return defineEntity({
    canonicalName,
    components: {
      ...limitator,
      faction,
      behavior: { ...limitatorBehavior, spacingRadius },
      health: {
        ...limitatorHealth,
        // Feet to head, centered on the torso.
        hitbox: {
          halfExtents: [0.27, height / 2, 0.27],
          offset: [0, height / 2, 0],
        },
      },
      mesh: {
        ...limitatorMesh,
        model,
        mounts: [{ item: squadRifleEntity, attachments: { hand_r: rifle } }],
      },
    },
  });
}

export const rifleTrooperEntity = rifleEnemy(
  "rifle_trooper",
  RIFLE_TROOPERS_FACTION,
  "models/rodin_sci-fi_trooper_m/model.gltf",
  "models/ar_4/rodin_sci-fi_trooper_m.gltf",
  2.0,
  // Its chest plate stands well out from its body.
  0.55,
);

const warrior = rifleEnemy(
  "rifle_warrior",
  RIFLE_WARRIORS_FACTION,
  "models/cyberpunk_warrior_f/model.gltf",
  "models/ar_4/cyberpunk_warrior_f.gltf",
  1.9,
  0.5,
);

// The warrior's suit lights breathe slowly, each warrior out of step with the
// next, and burn steady red from the moment one aims until its burst ends.
const animations = limitatorMesh.animations;
if (animations === undefined || animations === null) {
  throw new Error("limitator must retain its animations for the rifle warrior");
}
const threat = glow.steady({ strength: 1, color: [1, 0.15, 0.05] });
export const rifleWarriorEntity = defineEntity({
  ...warrior,
  components: {
    ...warrior.components,
    mesh: {
      ...warrior.components!.mesh!,
      glow: glow.pulse({ min: 0.1, max: 1, periodMs: 2000 }),
      animations: {
        ...animations,
        idle_aiming: { ...animations.idle_aiming, glow: threat },
        shoot: { ...animations.shoot, glow: threat },
      },
    },
  },
});
