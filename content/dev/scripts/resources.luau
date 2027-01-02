--!strict
-- Luau twin of `resources.ts`: the dev mod's carried resources.

local Postretro = require("postretro")

return {
  bulletsLight = Postretro.defineResource("bulletsLight", { max = 600 }),
  bulletsRifle = Postretro.defineResource("bulletsRifle"),
  shellsBuck = Postretro.defineResource("shellsBuck"),
  rockets = Postretro.defineResource("rockets", { max = 400 }),
  plasma = Postretro.defineResource("plasma", {
    max = 100,
    refill = { perSecond = 25, delayMs = 600 },
  }),
  coopFixtureBullets = Postretro.defineResource("coopFixtureBullets"),
  fixtureAutoBullets = Postretro.defineResource("fixtureAutoBullets"),
  fixturePressShells = Postretro.defineResource("fixturePressShells"),
  mendCells = Postretro.defineResource("mendCells"),
  cash = Postretro.defineResource("cash", { max = 999999 }),
}
