// DEV FIXTURE — the selector rifle: the reference rifle with four attack
// modes, cycled on alt-fire. `semi` fires the rifle's own single shot, `burst`
// three quick shots, `auto` the rifle's held fire, and `bolt` the reference
// rocket's projectile and splash. A selection holds the next shot 250 ms and
// clicks. In the dev player's loadout; map-placeable by canonical name.
// See: context/lib/entity_model.md §Components (Attack modes)

import { activation, attackMode, defineAttackMode, defineEntity } from "postretro";
import { referenceRocketEntity } from "./reference-projectiles";
import { referenceRifleEntity } from "./reference-rifle";

const rifleWeapon = referenceRifleEntity.components.weapon;
const rocketWeapon = referenceRocketEntity.components.weapon;
const shot = activation.shot();

// The rifle's own lanes: one shot a press.
export const semi = defineAttackMode({ label: "SEMI" });
// Three shots 80 ms apart, as the reference rifle's alt-fire burst.
export const burst = defineAttackMode({
  label: "BURST",
  primary: {
    trigger: "press",
    recoveryMs: 300,
    steps: [shot, activation.wait(80), shot, activation.wait(80), shot],
  },
});
// The reference rifle's held fire.
export const auto = defineAttackMode({
  label: "AUTO",
  primary: { trigger: "hold", recoveryMs: 110, steps: [shot] },
});
// One rocket a press, at the rocket launcher's cadence: its shots fly and
// burst instead of hitting at once.
export const bolt = defineAttackMode({
  label: "BOLT",
  projectile: rocketWeapon.projectile,
  splash: rocketWeapon.splash,
  primary: { trigger: "press", recoveryMs: 750, steps: [shot] },
});

export const selectorRifleEntity = defineEntity({
  canonicalName: "selector_rifle",
  components: {
    ...referenceRifleEntity.components,
    weapon: {
      ...rifleWeapon,
      primary: { trigger: "press", recoveryMs: 120, steps: [shot] },
      secondary: attackMode.cycle(),
      modes: [semi, burst, auto, bolt],
      defaultMode: semi,
      modeSwitchMs: 250,
      sounds: { ...rifleWeapon.sounds, modeSelect: "weapons/rifle_bolt_release" },
    },
  },
});
