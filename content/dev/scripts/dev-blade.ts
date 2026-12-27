// DEV FIXTURE — the dev blade: a three-strike combo in its high stance, a rising
// cut in its low one, and alt-fire to change stance. In the dev player's loadout;
// map-placeable by canonical name.
// See: context/lib/entity_model.md §Components (Weapon vocabulary)

import { attackMode, defineAttackMode, defineEntity, defineStrike, defineWeaponPlacement } from "postretro";
import { ballistic } from "./damage-types";

// Each clip's `hit` span says when its swing hits, and its length how long the
// swing is. Both live in models/blade/view.gltf.
export const slash = defineStrike({
  arc: 100,
  chain: { startMs: 260, endMs: 650 },
  view: { clip: "slash" },
});
export const overhead = defineStrike({
  arc: 50,
  reach: 2.6,
  damage: 55,
  knockback: { speed: 9, direction: { forward: 1, up: 0.6 } },
  view: { clip: "overhead" },
});
export const rising = defineStrike({
  arc: 60,
  damage: 35,
  knockback: { speed: 7, direction: { forward: 0.4, up: 1 } },
  view: { clip: "rising" },
});

export const highStance = defineAttackMode({ label: "HIGH" });
export const lowStance = defineAttackMode({
  label: "LOW",
  primary: { trigger: "press", recoveryMs: 500, steps: [rising] },
  clips: { view: { idle: { clip: "low_idle", crossfadeMs: 120 } } },
});

export const devBladeEntity = defineEntity({
  canonicalName: "dev_blade",
  components: {
    weapon: {
      resolution: "melee",
      damage: 30,
      damageType: ballistic,
      range: 2.2,
      knockback: { speed: 3 },
      primary: { trigger: "press", recoveryMs: 700, steps: [slash, slash, overhead] },
      secondary: attackMode.cycle(),
      modes: [highStance, lowStance],
      defaultMode: highStance,
      modeSwitchMs: 200,
      viewmodel: "models/blade/view.gltf",
      clips: { view: { idle: { clip: "high_idle", crossfadeMs: 120 } } },
      placement: defineWeaponPlacement({
        positionFromCenter: { right: 0.25, up: -0.3, forward: 0.5 },
      }),
      // Stand-ins: the dev mod ships no swing sound.
      sounds: {
        fire: "weapons/shotgun_pump_forward",
        impact: "fixtures/pellet_hit",
        modeSelect: "weapons/rifle_bolt_release",
      },
    },
    mesh: { model: "models/blade/view.gltf" },
    touchable: { mode: "auto", radius: 1.0 },
  },
});
