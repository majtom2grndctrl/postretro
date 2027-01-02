import { activation, defineEntity, defineReaction, defineStrike, defineWeaponPlacement, glow } from "postretro";
import { rumble } from "postretro/ui";
import { ballistic } from "./damage-types";
import { bulletsRifle } from "./resources";

const riflePlacement = defineWeaponPlacement({
  // Sit the rifle low in view, in line with the rocket launcher and plasma gun
  // rather than riding high near the crosshair.
  positionFromCenter: { right: 0.3, up: -0.45, forward: 0.6 },
});

// Runs on the reloading player's machine alone, as the magazine seats.
export const magSeated = defineReaction("magSeated", rumble(0.3, 60));

// Body entries name states of the player's own (`animations` in player.ts), so
// every long gun can share them.
export const rifleBody = {
  idle: { state: "rifle_hold" },
  fire: { state: "rifle_fire" },
  reload: { state: "rifle_reload", events: { swap: { sound: "weapons/rifle_mag_in" } } },
};

// Timed by the `hit` span of the rifle's own `butt` clip.
export const butt = defineStrike({ arc: 70, view: { clip: "butt" } });

// The quick melee of any gun on the rifle's viewmodel: it swings the gun in hand.
export const rifleButtEntity = defineEntity({
  canonicalName: "rifle_butt",
  components: {
    weapon: {
      resolution: "melee",
      damage: 30,
      damageType: ballistic,
      range: 1.8,
      knockback: { speed: 7 },
      primary: { trigger: "press", recoveryMs: 650, steps: [butt] },
      viewmodel: "models/cyberpunk_weapons/rifle/view.gltf",
      placement: riflePlacement,
      // Stand-ins: the dev mod ships no swing sound.
      sounds: {
        fire: "weapons/shotgun_pump_forward",
        impact: "fixtures/pellet_hit",
      },
    },
  },
});

export const referenceRifleEntity = defineEntity({
  canonicalName: "reference_rifle",
  components: {
    weapon: {
      damage: 9.0,
      damageType: ballistic,
      range: 80.0,
      primary: { trigger: "hold", recoveryMs: 110.0, steps: [activation.shot()] },
      secondary: {
        trigger: "press",
        recoveryMs: 300,
        steps: [
          activation.shot(), activation.wait(80),
          activation.shot(), activation.wait(80),
          activation.shot(),
        ],
      },
      resolution: "hitscan",
      // Sustained fire opens the cone quickly, while the upward bias makes its
      // recoil-like accuracy loss legible without moving the camera.
      bloomPerShotDegrees: 1.3,
      bloomMaxDegrees: 8.0,
      bloomDecayDegreesPerSecond: 14.0,
      bloomDecayDelayMs: 120,
      movementSpreadDegrees: 3.0,
      spreadVerticalBias: 0.3,
      viewmodel: "models/cyberpunk_weapons/rifle/view.gltf",
      placement: riflePlacement,
      quickMelee: rifleButtEntity,
      // Eight shots in a row light it fully; it holds between them, since the
      // delay outlasts the recovery, then dims over a second and a half.
      glow: glow.byHeat({
        cold: { strength: 0.05 },
        hot: { strength: 1 },
        visualHeat: { heatPerShot: 12.5, hotAt: 100, coolPerSecond: 67, coolDelayMs: 250 },
      }),
      // Authored from `model.gltf`, which has the viewmodel's origin and scale: a
      // skinned model's `muzzle` moves with its clips, so it gives no one offset.
      muzzleOffset: [0.0, 0.3, -0.9],
      clips: {
        view: {
          idle: { clip: "idle" },
          fire: { clip: "fire", crossfadeMs: 0 },
          reload: {
            clip: "reload",
            events: {
              mag_out: { sound: "weapons/rifle_mag_out" },
              mag_in: { sound: "weapons/rifle_mag_in", emits: "magSeated" },
            },
          },
          draw: { clip: "draw" },
          // No putAway: the motion layer's lower plays.
        },
        body: {
          ...rifleBody,
          draw: { state: "rifle_draw" },
          putAway: { state: "rifle_put_away" },
        },
      },
      ammo: {
        resource: bulletsRifle,
        magazine: 30,
        reserve: 120,
        reloadMs: 1500,
        reloadStyle: "magazine",
      },
      // Curated from Snake's Authentic Gun Sounds packs (sounds/weapons/CREDITS.txt).
      sounds: {
        fire: "weapons/rifle_fire",
        dryFire: "weapons/dry_fire",
        // Silent while the view's reload clip has marks that sound.
        reloadStart: "weapons/rifle_mag_out",
        reloadComplete: "weapons/rifle_bolt_release",
      },
    },
    mesh: { model: "models/cyberpunk_weapons/rifle/model.gltf" },
    touchable: { mode: "auto", label: "Rifle", radius: 1.0 },
  },
});
