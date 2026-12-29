--!strict
-- What the fuse of `maps/scripted-run-trigger.map` sets off on the tick a rocket
-- kills it.

local Postretro = require("postretro")
local wire = require("./scripts/scripted-run/stores.luau").wire

local TICK_MS = 1000 / 60

local function animate(tag, animation)
  local out = {}
  for _, light in ipairs(Postretro.getMapEntities("light", { tag = tag })) do
    table.insert(out, { id = light.id, primitive = "setLightAnimation", args = animation })
  end
  return out
end

local function thicken(tag, density)
  local out = {}
  for _, fog in ipairs(Postretro.getMapEntities("fog", { tag = tag })) do
    table.insert(out, { id = fog.id, primitive = "setFogDensity", args = { density = density } })
  end
  return out
end

function setupLevel(_ctx)
  local triggered = Postretro.defineReaction("trigger.fired", {
    Postretro.updateState(wire.beforeWait, 1),
    animate("started", { periodMs = 1000, color = { { 1, 0, 0 }, { 0.5, 0, 0 } } }),
    thicken("fog", 2),
    -- Three quarters of the way from its fifth tick to its sixth, it ends.
    animate("finite", { periodMs = 5.75 * TICK_MS, playCount = 1, color = { { 1, 0, 0 }, { 0, 0, 1 } } }),
  })
  return {
    reactions = { triggered },
    npcEvents = { Postretro.npcs({ tag = "trigger" }):on(Postretro.entersLifeState("dead"), { triggered }) },
  }
end
