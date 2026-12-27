--!strict
-- The fog and the glow panel of `maps/scripted-run-history.map`: both come up
-- evenly from nothing as the level installs.

local Postretro = require("postretro")

local function comeUp(kind, tag)
  local out = {}
  for _, volume in ipairs(Postretro.getMapEntities(kind, { tag = tag })) do
    table.insert(out, volume:fade({ from = 0, to = 1, periodMs = 800 }))
  end
  return out
end

function setupLevel(_ctx)
  return { reactions = { Postretro.defineReaction("levelLoad", { comeUp("fog", "fog"), comeUp("emissive", "glow") }) } }
end
