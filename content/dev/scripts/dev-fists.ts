// DEV FIXTURE — the dev fists. In the loadout, both hands: a jab and a cross, and a
// haymaker drawn back on alt-fire. As the dev player's quick melee, the left hand
// alone, from off screen past whatever is held.
// See: context/lib/entity_model.md §Components (Weapon vocabulary)

import { activation, defineEntity, defineStrike, defineWeaponPlacement } from "postretro";
import { ballistic } from "./damage-types";

const placement = defineWeaponPlacement({
  positionFromCenter: { right: 0.25, up: -0.3, forward: 0.5 },
});

// Stand-ins: the dev mod ships no swing sound.
const sounds = {
  fire: "weapons/shotgun_pump_forward",
  impact: "fixtures/pellet_hit",
};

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
// Let go as soon as it swings at all, it lands about half as hard.
export const haymaker = defineStrike({
  arc: 110,
  damage: 75,
  knockback: { speed: 12, direction: { forward: 1, up: 0.4 } },
  scale: {
    damage: activation.charge.times(0.67).plus(0.33),
    knockbackSpeed: activation.charge.times(0.67).plus(0.33),
  },
  view: { clip: "haymaker" },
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
      secondary: {
        trigger: "press",
        recoveryMs: 600,
        charge: { minMs: 150, fullMs: 700, view: { clip: "cock" } },
        steps: [haymaker],
      },
      // Both hands are busy already.
      quickMelee: false,
      viewmodel: "models/fists/view.gltf",
      clips: { view: { idle: { clip: "idle" } } },
      placement,
      sounds,
    },
    mesh: { model: "models/fists/view.gltf" },
    touchable: { mode: "auto", radius: 1.0 },
  },
});

// Its clip starts and ends with the whole arm out of view.
export const punch = defineStrike({ arc: 90, view: { clip: "punch" } });

export const devPunchEntity = defineEntity({
  canonicalName: "dev_punch",
  components: {
    weapon: {
      resolution: "melee",
      damage: 20,
      damageType: ballistic,
      range: 2.0,
      knockback: { speed: 4 },
      primary: { trigger: "press", recoveryMs: 500, steps: [punch] },
      viewmodel: "models/fists/view.gltf",
      placement,
      sounds,
    },
  },
});
