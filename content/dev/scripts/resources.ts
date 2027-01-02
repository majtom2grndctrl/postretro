// The dev mod's carried resources (`defineResource({ max, refill })`).
// Every ammo pool, refilling charge, and carried count is declared here and
// registered in `start-script.ts`.

import { defineResource } from "postretro";

export const bulletsLight = defineResource({ max: 600 });
export const bulletsRifle = defineResource();
export const shellsBuck = defineResource();
export const rockets = defineResource({ max: 400 });
export const plasma = defineResource({
  max: 100,
  refill: { perSecond: 25, delayMs: 600 },
});
export const coopFixtureBullets = defineResource();
export const fixtureAutoBullets = defineResource();
export const fixturePressShells = defineResource();
export const mendCells = defineResource();
export const cash = defineResource({ max: 999999 });

export const devResources = [
  bulletsLight,
  bulletsRifle,
  shellsBuck,
  rockets,
  plasma,
  coopFixtureBullets,
  fixtureAutoBullets,
  fixturePressShells,
  mendCells,
  cash,
];
