// Co-op fixture descriptors. Registered by the dev mod; map data scripts
// cannot declare entities. All models and sprites are already shipped in dev.
import { activation, defineEntity, defineImpactEvent, defineParticles, glow } from "postretro";
import { ballistic } from "./damage-types";
import { combatDummyLifecycle } from "./combat-lifecycle";
import { coopFixtureBullets } from "./resources";

const BRUTE = "models/mutant/model.gltf";
const SMG = "models/cyberpunk_weapons/smg/model.gltf";
// Its glow faces the player who carries it; none of the SMG's does.
const RIFLE = "models/cyberpunk_weapons/rifle/model.gltf";
const light = { color: [0.2, 0.8, 1] as [number, number, number], intensity: 8, range: 6, is_dynamic: true };
const animatedMesh = {
  model: BRUTE,
  animations: {
    idle: { clip: "idle", loop: true },
    alert: { clip: "walk", loop: true, crossfadeMs: 200 },
    death: { clip: "death", loop: false, crossfadeMs: 120, interrupt: "snap" as const },
  },
  defaultState: "idle",
};

// Wieldable co-op fixtures, exported so player descriptors can name them in
// `mesh.mounts` (scripts/player.ts).
export const coopHealthWeaponEntity = defineEntity({ canonicalName: "coop_health_weapon", components: {
  health: { max: 48, hitbox: { halfExtents: [0.3, 0.2, 0.5], offset: [0, 0.2, 0] } },
  mesh: { model: SMG }, touchable: { mode: "press", radius: 1 },
  weapon: {
    damage: 8, range: 48, resolution: "hitscan", viewmodel: SMG,
    damageType: ballistic,
    muzzleOffset: [0, 0.274, -0.567],
    clips: { body: { reload: { state: "rifle_reload" } } },
    primary: { trigger: "press", recoveryMs: 240, steps: [activation.shot()] },
    ammo: { resource: coopFixtureBullets, magazine: 9, reserve: 27, reloadMs: 450, reloadStyle: "magazine" },
    sounds: { fire: "weapons/pistol_fire", dryFire: "weapons/dry_fire" },
  },
} });

export const coopHeatTestEntity = defineEntity({ canonicalName: "coop_heat_test", components: {
  mesh: { model: RIFLE }, touchable: { mode: "press", radius: 1 },
  weapon: {
    damage: 1, range: 48, resolution: "hitscan", viewmodel: RIFLE,
    damageType: ballistic,
    muzzleOffset: [0, 0.3, -0.9],
    primary: { trigger: "hold", recoveryMs: 150, steps: [activation.shot()] },
    heat: { perShot: 25, overheatAt: 100, coolPerSecond: 20, coolDelayMs: 500 },
    // Dim when cold, bright purple when hot, and a slow red pulse while
    // locked out. A tint only darkens, so a red one leaves the purple map's red.
    glow: glow.byHeat({
      cold: { strength: 0.05 },
      hot: { strength: 1 },
      overheated: glow.pulse({ min: 0.1, max: 1, periodMs: 2000, color: [1, 0.1, 0.05] }),
    }),
    sounds: { fire: "weapons/pistol_fire" },
  },
} });

export const coopPropSmoke = defineParticles("coop_prop_smoke", [{
  blend: "additive", sprite: "smoke_puff",
  rate: 14, lifetimeMs: 4000,
  spreadDegrees: 11.5, speed: 0.8, gravityScale: -0.5, drag: 0.5, spinDegreesPerSecond: 29,
  size: 1, opacityOverLifetime: [1, 0],
}]);

export const coopPresentationEntities = [
  defineEntity({ canonicalName: "coop_light_only", components: { light } }),
  defineEntity({ canonicalName: "coop_lit_prop", components: { light, mesh: animatedMesh } }),
  defineEntity({ canonicalName: "coop_mesh_prop", components: { mesh: animatedMesh } }),
  defineEntity({ canonicalName: "coop_emitter_only", components: {
    emitter: { particles: coopPropSmoke },
  } }),
  defineEntity({ canonicalName: "coop_target_dummy", components: {
    mesh: animatedMesh,
    health: { max: 48, hitbox: { halfExtents: [0.4, 0.9, 0.4], offset: [0, 0.9, 0] } },
    movement: { spacingRadius: 0.8 },
    behavior: {
      initial: "idle",
      activities: { idle: { animation: "idle", motion: "hold" } },
      transitions: {},
      moveSpeed: 1,
    },
  } }),
  defineEntity({ canonicalName: "coop_invisible_target", components: {
    health: { max: 48, hitbox: { halfExtents: [0.4, 0.9, 0.4], offset: [0, 0.9, 0] } },
  } }),
  coopHealthWeaponEntity,
  coopHeatTestEntity,
];

// Preserve the existing dummy XP payout, while this map's dummy specialization
// plays a real death clip and leaves a short, observable corpse on both peers.
export const coopDummyLifecycle = combatDummyLifecycle.override({ tag: "coop_dummy" }, (impact) => {
  const target = impact.target;
  const killed = target.healthBefore.gt(0).and(target.healthAfter.le(0));
  return [{
    when: killed,
    do: [target.playAnim("death"), target.setLifeState("dead"), target.despawn({ afterMs: 4_000 })],
  }];
});

// A retained-Health check with a visible endpoint: after the one-use 12-damage
// pad, three 12-damage pistol hits after pickup/holster/drop remove the item.
export const coopWeaponLifecycle = defineImpactEvent("coop-weapon-retained", { tag: "coop_health_weapon" }, (impact) => [{
  when: impact.target.healthBefore.gt(0).and(impact.target.healthAfter.le(0)),
  do: [impact.target.despawn()],
}]);
