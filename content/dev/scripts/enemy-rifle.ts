import { activation, defineAttackMode, defineEntity } from "postretro";
import type { ProjectileDescriptor, WeaponDescriptor } from "postretro";
import { ballistic } from "./damage-types";

// DEMO CONTENT — the enemy rifles: projectile weapons enemy attacks and
// projectile traps fire. Their body and trail reuse the established dev
// projectile fixtures so the slow, dodgeable enemy shot remains visible on
// combat-demo without new art assets.

// The single shot: projectile traps volley it.
export const enemyRifleEntity = defineEntity({
  canonicalName: "enemy_rifle",
  components: { weapon: rifleShot(12) },
});

// The burst of the limitator's and rifle squads' aim and panicked strafe:
// three shots 120 ms apart at 0.6 of the long shot's damage and reach (6
// damage, 12 m), then a second's recovery. The squad's turn holds through the
// burst.
const burstShot = activation.shot({ scale: { damage: 0.6 } });
export const rifleBurst = defineAttackMode({
  label: "BURST",
  rangeScale: 0.6,
  primary: {
    trigger: "press",
    recoveryMs: 1000,
    steps: [burstShot, activation.wait(120), burstShot, activation.wait(120), burstShot],
  },
});

// The limitator's careful long shot: the rifle's own primary, one shot
// reaching 20 m. It flies 20 m/s for 2 s, 40 m, so it carries the whole reach.
export const rifleLong = defineAttackMode({ label: "LONG" });

// The squads' one rifle, fired in either mode. Both modes share its one
// recovery: whichever fired last holds the next shot.
export const squadRifleEntity = defineEntity({
  canonicalName: "squad_rifle",
  components: {
    weapon: { ...rifleShot(20), modes: [rifleBurst, rifleLong], defaultMode: rifleBurst },
  },
});

// One shot reaching `range` m, then 750 ms of recovery.
function rifleShot(range: number): WeaponDescriptor {
  return {
    damage: 10,
    damageType: ballistic,
    range,
    primary: { trigger: "hold", recoveryMs: 750, steps: [activation.shot()] },
    resolution: "projectile",
    // The limitator's shot, heard where it fires (sounds/weapons/CREDITS.txt).
    sounds: { fire: "weapons/enemy_rifle_fire" },
    projectile: enemyRifleProjectile(),
    creditSource: "enemy.rifle",
  };
}

// One look for every enemy rifle shot.
export function enemyRifleProjectile(): ProjectileDescriptor {
  return {
    speed: 20,
    radius: 0.15,
    lifetimeMs: 2000,
    visual: {
      body: {
        kind: "sprite",
        sprite: "projectiles/plasma_blue_diamond.png",
        size: 0.55,
        emissive: 2.5,
      },
      light: {
        color: [0.25, 0.7, 1.0],
        intensity: 1.5,
        falloffRange: 4.0,
      },
      trail: {
        sprite: "smoke_puff/smoke_puff_00.png",
        rate: 32,
        lifetime: 0.45,
        spread: 0.06,
        velocity: [0.0, 0.15, 0.0],
        buoyancy: 0.08,
        drag: 0.6,
        sizeOverLifetime: [0.12, 0.3, 0.0],
        opacityOverLifetime: [0.7, 0.2, 0.0],
        color: [0.3, 0.75, 1.0],
      },
    },
  };
}
