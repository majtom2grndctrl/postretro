--!strict
-- Each marked line must be a type error to a Luau checker that has loaded
-- `sdk/types/postretro.d.luau`.
local Sky = require("postretro/sky")

local power = Sky.defineSkyControl("power")

local named = Sky.streak("power", { order = "skies/bolt_a", width = 0.1 }) -- error: a string is not a control
local verb = power.toggle() -- error: a control has no such verb
local noPeriod = power.play({}) -- error: `play` takes a period
local missing = Sky.overheadLayer({ image = "skies/stars", height = 2000 }) -- error: a layer missing its texel
local transition = Sky.blink({ seconds = "long" }) -- error: `seconds` is a number

local controls = { power = power }
local misspelled = Sky.drivenBy(controls.powr, {}) -- error: a misspelled control

local deck = Sky.defineSkyLayer("deck", function(props: { clear: typeof(power) })
  return Sky.overheadLayer({ image = "skies/clouds", height = 300, texel = 4.5, visible = Sky.drivenBy(props.clear, {}) })
end)
local stringProp = deck({ clear = "clouds" }) -- error: a string is not a control, in a layer function's props either
local missingProp = deck({}) -- error: a missing prop
-- An unknown prop passes: a Luau table may hold more than its type names, so
-- this line is not marked.
local unknownProp = deck({ clear = power, heigth = 300 })

return {
  named = named,
  verb = verb,
  noPeriod = noPeriod,
  missing = missing,
  transition = transition,
  misspelled = misspelled,
  stringProp = stringProp,
  missingProp = missingProp,
  unknownProp = unknownProp,
}
