-- A level script moves controls, and needs only their file.
local Postretro = require("postretro")
local Ui = require("postretro/ui")
local controls = require("skies/controls")

local clouds, dust, power, strike, tower =
  controls.clouds, controls.dust, controls.power, controls.strike, controls.tower
local defineReaction, wait = Postretro.defineReaction, Postretro.wait

function setupLevel(_ctx)
  return {
    reactions = {
      defineReaction("transformerDestroyed", power.set(0, { periodMs = 6000 })),
      defineReaction("towerFalls", { sequence = {
        tower.set(0, { periodMs = 4000 }),
        Ui.playSound("collapse"),
        Ui.screenShake(8, 1500),
        wait(900),
        dust.set(1, { periodMs = 4000 }),
        wait(1600),
        clouds.set(0, { periodMs = 10000 }),
        wait(3500),
        dust.set(0, { periodMs = 8000 }),
      } }),
      defineReaction("lightning", strike.play({ periodMs = 400 })),
    },
  }
end
