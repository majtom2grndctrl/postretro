-- skies/rooftop.luau
local Sky = require("postretro/sky")
local controls = require("skies/controls")
local layers = require("skies/layers")
local night = require("skies/tokens")

local clouds, dust, power, storm, strike, tower =
  controls.clouds, controls.dust, controls.power, controls.storm, controls.strike, controls.tower

return Sky.defineSky("rooftop", {
  zenith = night.zenith,
  horizon = night.haze,
  wind = 90,
  moon = { angles = { -40, 200, 0 }, color = night.moon },
  cityGlow = { color = night.sodium, strength = Sky.drivenBy(power, { from = 0.14, to = 1 }) },
  layers = {
    Sky.overheadLayer({ image = "skies/stars", height = 2000, texel = 23 }),
    layers.cloudDeck({ clear = clouds, height = 780, texel = 8, speed = 3 }),
    layers.cloudDeck({
      clear = clouds,
      speed = Sky.drivenBy(storm, { from = 8, to = 60 }),
      glow = Sky.streak(strike, { order = { "skies/bolt_a", "skies/bolt_b" }, width = 0.1, color = night.bolt }),
    }),
    layers.downtown({ power = power, tower = tower }),
    Sky.horizonLayer({
      image = "skies/dust",
      distance = 200,
      arc = 90,
      facing = 343,
      visible = Sky.drivenBy(dust, { order = "skies/dust_rise" }),
    }),
  },
})
