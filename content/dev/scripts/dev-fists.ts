// DEV FIXTURE — the dev fists: what the dev player's quick melee swings, whatever
// is in hand. A jab, and a cross on a second press.
// See: context/lib/entity_model.md §Components (Weapon vocabulary)

import { defineEntity, defineStrike, defineWeaponPlacement } from "postretro";
import { ballistic } from "./damage-types";

// Timed by each clip's `hit` span in models/fists/view.gltf.
export const jab = defineStrike({
  arc: 90,
  chain: { startMs: 180, endMs: 500 },
  view: { clip: "jab" },
});
export const cross = defineStrike({
  arc: 90,
  damage: 25,
  knockback: { speed: 5 },
  view: { clip: "cross" },
});

export const devFistsEntity = defineEntity({
  canonicalName: "dev_fists",
  components: {
    weapon: {
      resolution: "melee",
      damage: 15,
      damageType: ballistic,
      range: 2.0,
      knockback: { speed: 2 },
      primary: { trigger: "press", recoveryMs: 450, steps: [jab, cross] },
      viewmodel: "models/fists/view.gltf",
      clips: { view: { idle: { clip: "idle" } } },
      placement: defineWeaponPlacement({
        positionFromCenter: { right: 0.25, up: -0.3, forward: 0.5 },
      }),
      // Stand-ins: the dev mod ships no swing sound.
      sounds: {
        fire: "weapons/shotgun_pump_forward",
        impact: "fixtures/pellet_hit",
      },
    },
  },
});
