--!strict
-- A fuse is a one-hit NPC in a sealed closet. The shot that kills it on tick k
-- puts it in the `dead` state, and the level's `npcEvents` entry for its tag
-- runs a reaction on that same tick.

local Postretro = require("postretro")

local M = {}

M.blow = Postretro.defineImpactEvent("fuse.blow", { tag = "fuse" }, function(impact)
  local target = impact.target
  return { { when = target.healthAfter:le(0), ["do"] = { target:setLifeState("dead") } } }
end)

M.vanish = Postretro.defineImpactEvent("fuse.vanish", { tag = "vanishes" }, function(impact)
  local target = impact.target
  return { { when = target.healthAfter:le(0), ["do"] = { target:setLifeState("dead"), target:despawn() } } }
end)

return M
