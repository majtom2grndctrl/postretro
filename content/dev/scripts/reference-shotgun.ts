import { activation, defineEntity, defineWeaponPlacement, glow } from "postretro";
import { ballistic } from "./damage-types";
import { rifleBody } from "./reference-rifle";
import { shellsBuck } from "./resources";

const shotgunPlacement =  defineWeaponPlacement({
  positionFromCenter: { right: 0.3, up: -0.45, forward: 0.5 },
})


export const referenceShotgunEntity = defineEntity({
  canonicalName: "reference_shotgun",
  components: {
    weapon: {
      // Damage is per pellet; an eight-pellet full connect deals 8 × 3 = 24.
      damage: 3.0,
      damageType: ballistic,
      pelletCount: 8,
      spreadDegrees: 5,
      range: 64.0,
      primary: { trigger: "press", recoveryMs: 700.0, steps: [activation.shot()] },
      // Hold alt-fire for one blast of up to triple damage.
      secondary: {
        trigger: "press",
        recoveryMs: 700,
        charge: { minMs: 150, fullMs: 1000 },
        steps: [activation.shot({
          scale: { damage: activation.charge.times(2).plus(1) },
        })],
      },
      // Its green lamp and blue panels face the player, so they show that blast
      // charging: dim at rest, and at full charge as bright as authored.
      glow: glow.byCharge({
        idle: { strength: 0.05 },
        full: { strength: 1 },
      }),
      resolution: "hitscan",
      viewmodel: "models/cyberpunk_weapons/shotgun/model.gltf",
      placement: shotgunPlacement,
      // Authored from the viewmodel's rigid `muzzle` socket.
      muzzleOffset: [0.0, 0.34, -1.137],
      // Its rigid viewmodel has no clips to play. The body reloads once per shell.
      clips: {
        body: {
          ...rifleBody,
          reload: { state: "rifle_reload", events: { swap: { sound: "weapons/shotgun_shell_load" } } },
        },
      },
      ammo: {
        resource: shellsBuck,
        magazine: 8,
        reserve: 32,
        reloadMs: 450,
        reloadStyle: "perShell",
      },
      // Curated from Snake's Authentic Gun Sounds packs (sounds/weapons/CREDITS.txt).
      sounds: {
        fire: "weapons/shotgun_fire",
        dryFire: "weapons/dry_fire",
        reloadStart: "weapons/shotgun_pump_back",
        reloadShell: "weapons/shotgun_shell_load",
        reloadComplete: "weapons/shotgun_pump_forward",
      },
    },
    // A press-mode drop makes the fixture exercise deliberate re-acquisition
    // as well as the pistol's automatic enter-edge path.
    mesh: { model: "models/cyberpunk_weapons/shotgun/model.gltf" },
    touchable: { mode: "press", label: "Shotgun", radius: 1.0 },
  },
});
