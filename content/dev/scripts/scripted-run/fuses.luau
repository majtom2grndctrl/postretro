--!strict
-- A fuse is a one-hit NPC only the player sees. On the tick a shot lands and
-- kills it, it enters the `dead` state, and the level's `npcEvents` entry for
-- its tag runs a reaction.

local Postretro = require("postretro")

local M = {}

M.blow = Postretro.defineImpactEvent("fuse.blow", { tag = "fuse" }, function(impact)
  local target = impact.target
  return { { when = target.healthAfter:le(0), ["do"] = { target:setLifeState("dead") } } }
end)

-- Whatever kills one of these removes it on the same tick.
M.vanish = Postretro.defineImpactEvent("fuse.vanish", { tag = "vanishes" }, function(impact)
  local target = impact.target
  return { { when = target.healthAfter:le(0), ["do"] = { target:setLifeState("dead"), target:despawn() } } }
end)

return M
