import { activation, defineEntity, defineWeaponPlacement, glow } from "postretro";
import { ballistic } from "./damage-types";

const pistolPlacement =  defineWeaponPlacement({
  positionFromCenter: { right: 0.25, up: -0.3, forward: 0.5 },
})

export const referencePistolEntity = defineEntity({
  canonicalName: "reference_pistol",
  components: {
    weapon: {
      damage: 12.0,
      damageType: ballistic,
      range: 64.0,
      primary: { trigger: "press", recoveryMs: 180.0, steps: [activation.shot()] },
      // Hold alt-fire for one shot of up to triple damage.
      secondary: {
        trigger: "press",
        recoveryMs: 300,
        charge: { minMs: 150, fullMs: 1000 },
        steps: [activation.shot({
          scale: { damage: activation.charge.times(2).plus(1) },
        })],
      },
      // Its lights brighten from dim to full blue-white as that shot charges.
      glow: glow.byCharge({
        idle: { strength: 0.05 },
        full: { strength: 1, color: [0.6, 0.85, 1] },
      }),
      resolution: "hitscan",
      // Rapid trigger pulls briefly widen the cone, but this sidearm recovers
      // faster and caps lower than the rifle.
      bloomPerShotDegrees: 1.6,
      bloomMaxDegrees: 4.5,
      bloomDecayDegreesPerSecond: 20.0,
      bloomDecayDelayMs: 90,
      movementSpreadDegrees: 1.5,
      spreadVerticalBias: 0.0,
      viewmodel: "models/cyberpunk_weapons/pistol/model.gltf",
      placement: pistolPlacement,
      // Authored from the viewmodel's rigid `muzzle` socket. Hitscan ignores
      // it today; retaining it keeps this model ready for projectile tuning.
      muzzleOffset: [0.0, 0.225, -0.574],
      resource: {
        kind: "ammo",
        type: "bullets.light",
        magazine: 12,
        reserve: 48,
        reloadMs: 500,
        reloadStyle: "magazine",
      },
      // Curated from Snake's Authentic Gun Sounds packs (sounds/weapons/CREDITS.txt).
      sounds: {
        fire: "weapons/pistol_fire",
        dryFire: "weapons/dry_fire",
        reloadStart: "weapons/pistol_reload",
        reloadComplete: "weapons/pistol_slide_release",
      },
    },
    // The dev pistol doubles as a visible world item for the E16 fixture and
    // gives the default player loadout a recoverable drop path.
    mesh: { model: "models/cyberpunk_weapons/pistol/model.gltf" },
    touchable: { mode: "auto", radius: 1.0 },
  },
});
