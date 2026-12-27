-- skies/layers.luau
local Sky = require("postretro/sky")

local cloudDeck = Sky.defineSkyLayer("cloudDeck", function(props: {
  clear: SkyControl,
  height: number?,
  texel: number?,
  speed: (number | SkyDrivenNumber)?,
  glow: SkyGlow?,
})
  return Sky.overheadLayer({
    image = "skies/clouds",
    height = props.height or 300,
    texel = props.texel or 4.5,
    speed = props.speed or 8,
    glow = props.glow,
    visible = Sky.drivenBy(props.clear, { order = "skies/opening", span = 4000, facing = 343 }),
  })
end)

local downtown = Sky.defineSkyLayer("downtown", function(props: { power: SkyControl, tower: SkyControl })
  return {
    Sky.horizonLayer({
      image = "skies/far_city",
      distance = 900,
      glow = Sky.drivenBy(props.power, { order = "skies/far_power" }),
    }),
    Sky.horizonLayer({
      image = "skies/near_city",
      distance = 240,
      emissive = 2.4,
      glow = {
        Sky.drivenBy(props.power, { order = "skies/near_power", transition = "stutter" }),
        Sky.blink({ order = "skies/near_life", seconds = 280 }),
      },
      visible = Sky.drivenBy(props.tower, { order = "skies/near_fall" }),
    }),
  }
end)

return { cloudDeck = cloudDeck, downtown = downtown }
