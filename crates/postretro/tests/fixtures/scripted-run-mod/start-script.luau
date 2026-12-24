--!strict
-- The mod of the scripted-run capture maps (`content/dev/maps/scripted-run-*.map`):
-- archetypes that make a chosen thing happen on a chosen tick of a headless run.
-- Tests copy this directory into a temporary mod root and add the maps, the
-- models and, where a test needs one, another `scripts/variant.luau`.

local Postretro = require("postretro")
local Entities = require("./scripts/scripted-run/entities.luau")
local Fuses = require("./scripts/scripted-run/fuses.luau")
local Stores = require("./scripts/scripted-run/stores.luau")
local Variant = require("./scripts/scripted-run/variant.luau")

return Postretro.defineMod({
  name = "scripted-run-mod",
  id = "postretro.scripted-run-fixture",
  version = "1",
  stores = { Stores.wire },
  entities = Entities.all,
  events = { Fuses.blow, Fuses.vanish },
  ghostStyles = { Entities.plainGhost, Entities.halfGhost },
  fluids = { Entities.mirror, Entities.murk },
  render = Variant.render,
})
