--!strict
-- The mod of the scripted-run capture maps (`content/dev/maps/scripted-run-*.map`):
-- archetypes that make a chosen thing happen on a chosen tick of a headless run.
-- A test copies this file into a temporary mod root, beside it from `content/dev`
-- the `scripted-run` folders of scripts, models and textures, the two
-- `scripted_run_*` sprite folders and the one map it bakes. It may replace
-- `scripts/scripted-run/variant.luau` in that copy.

local Postretro = require("postretro")
local Entities = require("./scripts/scripted-run/entities.luau")
local Fuses = require("./scripts/scripted-run/fuses.luau")
local Stores = require("./scripts/scripted-run/stores.luau")
local Variant = require("./scripts/scripted-run/variant.luau")
local Weapons = require("./scripts/scripted-run/weapons.luau")

return Postretro.defineMod({
  name = "scripted-run-mod",
  id = "postretro.scripted-run-fixture",
  version = "1",
  stores = { Stores.wire },
  resources = { Weapons.cell },
  entities = Entities.all,
  particles = Entities.particles,
  events = { Fuses.blow, Fuses.vanish },
  ghostStyles = { Entities.plainGhost, Entities.halfGhost },
  fluids = { Entities.mirror, Entities.murk },
  render = Variant.render,
})
