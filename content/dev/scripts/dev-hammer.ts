// DEV FIXTURE — the dev hammer: a slow slam that throws what it hits, with a wide
// sweep after it, and a crushing blow wound up on alt-fire. In the dev player's
// loadout; map-placeable by canonical name.
// See: context/lib/entity_model.md §Components (Weapon vocabulary)

import { activation, defineEntity, defineStrike, defineWeaponPlacement } from "postretro";
import { ballistic } from "./damage-types";

// Timed by the clip's `hit` span in models/hammer/view.gltf.
export const slam = defineStrike({
  arc: 60,
  damage: 90,
  knockback: { speed: 11, direction: { forward: 1, up: 0.8 } },
  chain: { startMs: 560, endMs: 1100 },
  view: { clip: "slam" },
});
// The `sweep` clip has no `hit` span, on purpose: these numbers time the swing,
// and the level says so in a warning when it loads.
export const sweep = defineStrike({
  arc: 170,
  damage: 50,
  swingMs: 700,
  window: { startMs: 220, endMs: 400 },
  view: { clip: "sweep" },
});
// Let go as soon as it swings at all, it lands about half as hard. It starts where `windup` ends.
export const crush = defineStrike({
  arc: 80,
  reach: 2.8,
  damage: 160,
  knockback: { speed: 18, direction: { forward: 1, up: 1 } },
  scale: {
    damage: activation.charge.times(0.75).plus(0.25),
    knockbackSpeed: activation.charge.times(0.75).plus(0.25),
  },
  view: { clip: "crush" },
});

export const devHammerEntity = defineEntity({
  canonicalName: "dev_hammer",
  components: {
    weapon: {
      resolution: "melee",
      damage: 50,
      damageType: ballistic,
      range: 2.6,
      knockback: { speed: 6 },
      primary: { trigger: "press", recoveryMs: 1100, steps: [slam, sweep] },
      secondary: {
        trigger: "press",
        recoveryMs: 1200,
        charge: { minMs: 250, fullMs: 900, view: { clip: "windup" } },
        steps: [crush],
      },
      viewmodel: "models/hammer/view.gltf",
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
    mesh: { model: "models/hammer/view.gltf" },
    touchable: { mode: "auto", radius: 1.0 },
  },
});
