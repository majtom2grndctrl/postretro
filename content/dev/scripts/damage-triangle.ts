// DEV FIXTURE — the damage-triangle playtest: an elemental rifle with a shock
// mode and a corrosive mode, and a shielded reference-enemy variant, beside
// the armored reference enemy. Shock strips shields (×2) and is halved by
// armor; corrosive eats armor (×2) and is halved by shields. Map-placeable by
// canonical name.
// See: docs/scripting-reference.md (Defense layers and damage types)

import { defineAttackMode, defineEntity, defineReaction, npcs } from "postretro";
import { corrosive, shock } from "./damage-types";
import { shield } from "./defenses";
import { referenceEnemyEntity } from "./reference-enemy";
import { referenceRifleEntity } from "./reference-rifle";

// The reference rifle less its burst: alt-fire does nothing on this gun, and
// the mode commands alone select its element.
const { secondary: _burst, ...rifleWeapon } = referenceRifleEntity.components.weapon;

// Each element types every hit of the rifle's shots; both deal its 12 damage.
export const shockMode = defineAttackMode({ label: "SHOCK", damageType: shock });
export const corrosiveMode = defineAttackMode({ label: "CORROSIVE", damageType: corrosive });

// The weapon names shock, as every dev weapon names its type; each mode sets
// its own.
export const elementalRifleEntity = defineEntity({
  canonicalName: "elemental_rifle",
  components: {
    ...referenceRifleEntity.components,
    weapon: {
      ...rifleWeapon,
      damage: 12,
      damageType: shock,
      modes: [shockMode, corrosiveMode],
      defaultMode: shockMode,
    },
  },
});

// The reference enemy's components, with a recharging shield in place of its
// armor and its flesh resistance.
export const shieldedEnemyEntity = defineEntity({
  canonicalName: "reference_enemy_shielded",
  components: {
    ...referenceEnemyEntity.components,
    health: {
      ...referenceEnemyEntity.components!.health!,
      max: 70,
      layers: [{ layer: shield, capacity: 60, rechargeRate: 15 }],
      resist: {},
    },
  },
});

// Typed script damage: a 40-point shock overload on every turret-tagged NPC.
export const overload = defineReaction("turret.overload", npcs({ tag: "turret" }).damage(40, { type: shock }));
