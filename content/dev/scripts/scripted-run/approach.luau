--!strict
-- The glow panel of `maps/scripted-run-approach.map`: dark from the start, and
-- full from the tick a scripted shot kills the fuse.

local Postretro = require("postretro")

local function brightness(value: number): {SequenceStep}
  local out: {SequenceStep} = {}
  for _, glow in ipairs(Postretro.getMapEntities("emissive", { tag = "glow_entered" })) do
    table.insert(out, { id = glow.id, primitive = "setEmissiveBrightness", args = { brightness = value } })
  end
  return out
end

function setupLevel(_ctx)
  local install = Postretro.defineReaction("levelLoad", brightness(0))
  local lit = Postretro.defineReaction("fuse.glow", brightness(1))
  return {
    reactions = { install, lit },
    npcEvents = { Postretro.npcs({ tag = "fuse_glow" }):on(Postretro.entersLifeState("dead"), { lit }) },
  }
end
