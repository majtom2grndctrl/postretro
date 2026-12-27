-- skies/controls.luau
local Sky = require("postretro/sky")

return {
  power = Sky.defineSkyControl("power"), -- starts at 1
  clouds = Sky.defineSkyControl("clouds"),
  tower = Sky.defineSkyControl("tower"),
  dust = Sky.defineSkyControl("dust", { start = 0 }),
  strike = Sky.defineSkyControl("strike", { start = 0 }),
  storm = Sky.defineSkyControl("storm", { start = 0 }),
}
