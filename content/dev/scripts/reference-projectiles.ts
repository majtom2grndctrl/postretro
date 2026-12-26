import { activation, defineEntity, defineWeaponPlacement, glow } from "postretro";
import { explosive, plasma } from "./damage-types";

const PLASMA_RIFLE_MODEL = "models/cyberpunk_weapons/rpg/model.gltf";
const ROCKET_MODEL = "models/projectiles/rocket/model.gltf";
const ROCKET_LAUNCHER_MODEL = "models/cyberpunk_weapons/sci_fi_weapon/model.gltf";

const plasmaRiflePlacement = defineWeaponPlacement({
  positionFromCenter: { right: 0.42, up: -0.6, forward: 0.98 },
  rotation: { yaw: -8, pitch: 1, roll: -5 },
});

const rocketLauncherPlacement = defineWeaponPlacement({
  positionFromCenter: { right: 0.4, up: -0.45, forward: 0.75 },
  rotation: { yaw: -4, pitch: 1, roll: -2 },
});

// The exhaust's uneven throb: 3 and 7 swells a second over a one-second loop.
// The last sample repeats the first, so the loop has no seam.
const ROCKET_EXHAUST_INTERVALS = 95;
const rocketExhaust = glow.curve({
  periodMs: 1000,
  strength: Array.from({ length: ROCKET_EXHAUST_INTERVALS + 1 }, (_, i) => {
    const t = (i % ROCKET_EXHAUST_INTERVALS) / ROCKET_EXHAUST_INTERVALS;
    const turn = Math.PI * 2 * t;
    return 0.55 + 0.33 * Math.sin(3 * turn) + 0.12 * Math.sin(7 * turn + 0.8);
  }),
});

// Reference projectile weapons use their matching Cyberpunk Guns models for
// pickups and stay in the default dev loadout so every map can exercise both
// body variants.
// Their body and trail values are presentation only; collision and damage use
// the descriptor's speed, radius, lifetime, and range.
export const referencePlasmaBoltEntity = defineEntity({
  canonicalName: "reference_plasma_bolt",
  components: {
    weapon: {
      damage: 10.0,
      damageType: plasma,
      knockback: { speed: 3.0, upwardBias: 0.1 },
      range: 96.0,
      primary: { trigger: "hold", recoveryMs: 130.0, steps: [activation.shot()] },
      secondary: {
        trigger: "press",
        recoveryMs: 400,
        // Add `interruptedBy: { vault: false }` to keep charging through a vault.
        charge: { minMs: 200, fullMs: 2000 },
        steps: [activation.shot({
          scale: {
            damage: activation.charge.times(9).plus(1),
            resourceCost: activation.charge.times(9).plus(1),
            projectileSize: activation.charge.times(2).plus(1),
          },
        })],
      },
      resolution: "projectile",
      viewmodel: PLASMA_RIFLE_MODEL,
      placement: plasmaRiflePlacement,
      // The top vents. Bolts warm them slowly at first: a fifth of the way after
      // eight, full at fourteen of the cell's twenty. They hold for half a
      // second, then fade over three. A held charge brings them from wherever
      // they stand to brighter than firing can.
      glow: glow.byCharge({
        idle: glow.byHeat({
          cold: { strength: 0 },
          hot: { strength: 1.0 },
          visualHeat: { heatPerShot: 7.5, hotAt: 100, coolPerSecond: 33, coolDelayMs: 500, easing: "easeIn" },
        }),
        full: { strength: 1.33 },
      }),
      muzzleOffset: [0.0, 0.372, -0.984],
      // The reference cell weapon: twenty bolts from a full cell, then a dry
      // fire. Charge refills after a brief pause in fire, and keeps refilling
      // while the rifle is holstered. There is no reserve and no reload.
      resource: {
        kind: "cell",
        capacity: 100,
        costPerShot: 5,
        regenPerSecond: 25,
        regenDelayMs: 600,
      },
      projectile: {
        speed: 40.0,
        radius: 0.5,
        lifetimeMs: 5000.0,
        visual: {
          body: {
            kind: "sprite",
            sprite: "plasma_bolt",
            size: 1.5,
            // tint: [0.2, 0.7, 1.0],
            emissive: 0.85,
            frameDurationMs: 60.0,
          },
          light: {
            color: [0.2, 0.7, 1.0],
            intensity: 0.5,
            falloffRange: 7.0,
          },
          // A brief static blue-white contact pop.
          impactLight: {
            color: [0.55, 0.85, 1.0],
            intensity: 0.85,
            radius: 20.0,
            fadeMs: 180.0,
          },
        },
      },
      creditSource: "player.reference-plasma:primary",
    },
    mesh: { model: PLASMA_RIFLE_MODEL },
    touchable: { mode: "auto", radius: 1.0 },
  },
});

export const referenceRocketEntity = defineEntity({
  canonicalName: "reference_rocket",
  components: {
    weapon: {
      damage: 36.0,
      damageType: explosive,
      range: 128.0,
      primary: { trigger: "press", recoveryMs: 750.0, steps: [activation.shot()] },
      resolution: "projectile",
      viewmodel: ROCKET_LAUNCHER_MODEL,
      placement: rocketLauncherPlacement,
      muzzleOffset: [0.0, -0.05, -0.834],
      clips: { body: { reload: { state: "rifle_reload" } } },
      resource: {
        kind: "ammo",
        type: "rockets",
        magazine: 4,
        reserve: 400,
        reloadMs: 2500,
        reloadStyle: "magazine",
      },
      projectile: {
        speed: 30.0,
        radius: 0.25,
        lifetimeMs: 4000.0,
        // Rockets ghost through an armed ghost link, whoever fires them
        // (maps/ghost-links.map). The plasma bolt does not.
        ghost: true,
        visual: {
          body: { kind: "model", model: ROCKET_MODEL, glow: rocketExhaust },
          light: {
            color: [0.94386, 0.79851, 0.47873],
            intensity: 1.5,
            falloffRange: 12.0,
            // Throbs with the exhaust.
            followGlow: true,
          },
          // A larger warm shockwave expands as it fades.
          impactLight: {
            color: [1.0, 0.5, 0.18],
            intensity: 3.0,
            radius: 30.0,
            fadeMs: 340.0,
          },
          trail: {
            sprite: "smoke_puff/smoke_puff_00.png",
            rate: 60.0,
            lifetime: 1.75,
            spread: 1.75,
            velocity: [0.8, 0.4, 0.2],
            buoyancy: 0.03,
            drag: 1.0,
            // Small as it leaves the rocket, most of the way to full size a
            // quarter of a second later, then a slow swell as it fades.
            sizeOverLifetime: [0.33, 1.6, 2.0, 2.2, 2.3, 2.4, 2.45, 2.5],
            opacityOverLifetime: [0.9, 0.3, 0.0],
            color: [0.9, 0.9, 0.9],
            spinRate: -1.5,
          },
        },
      },
      // A five-metre blast reaches the clustered targets in
      // splash-damage-demo while still leaving a meaningful falloff ramp.
      // This is a peer of `projectile`: the projectile finds the detonation
      // point; splash applies the impact-composed radial damage there.
      splash: {
        radius: 5.0,
        minFraction: 0.2,
        selfDamage: false,
        knockback: {
          speed: 16.0,
          upwardBias: 0.2,
          minFraction: 0.1,
          selfScale: 1.0,
        },
      },
      creditSource: "player.reference-rocket:primary",
    },
    mesh: { model: ROCKET_LAUNCHER_MODEL },
    touchable: { mode: "press", radius: 1.0 },
  },
});
