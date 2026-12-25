--!strict
-- What `maps/scripted-run-effects.map` does as it installs, and what each of
-- its fuses sets off on the tick a scripted shot kills it.

local Postretro = require("postretro")
local UI = require("postretro/ui")
local wire = require("./scripts/scripted-run/stores.luau").wire

local function steps<T>(members: {T}, build: (T) -> SequenceStep | ReactionStepList): ReactionStepList
  local out: ReactionStepList = {}
  for _, member in ipairs(members) do table.insert(out, build(member)) end
  return out
end

local function brightness(tag: string, value: number): ReactionStepList
  return steps(Postretro.getMapEntities("emissive", { tag = tag }), function(glow)
    return { id = glow.id, primitive = "setEmissiveBrightness", args = { brightness = value } }
  end)
end

local function spawn(tag: string): ReactionStepList
  return steps(Postretro.getMapEntities("spawner", { tag = tag }), function(spawner) return spawner:fire() end)
end

local function dies(tag: string, reaction: Reaction<{}>): NpcEventDescriptor
  return Postretro.npcs({ tag = tag }):on(Postretro.entersLifeState("dead"), { reaction })
end

function setupLevel(_ctx)
  local install = Postretro.defineReaction("levelLoad", {
    brightness("glow_first", 0),
    brightness("glow_later", 0),
    steps(Postretro.getMapEntities("emissive", { tag = "glow_pulse" }), function(glow)
      return glow:pulse({ min = 0.2, max = 1, periodMs = 1000 })
    end),
    steps(Postretro.getMapEntities("fog", { tag = "fog_animated" }), function(fog)
      return fog:pulse({ min = 0.2, max = 1, periodMs = 1000 })
    end),
    -- Plays once over a quarter of a second and leaves the light blue.
    steps(Postretro.getMapEntities("light", { tag = "one_shot" }), function(light)
      return {
        id = light.id,
        primitive = "setLightAnimation",
        args = { periodMs = 250, playCount = 1, startActive = true, color = { { 1, 0, 0 }, { 0, 0, 1 } } },
      }
    end),
    spawn("lantern_install"),
  })

  local first = Postretro.defineReaction("fuse.first", brightness("glow_first", 1))
  local later = Postretro.defineReaction("fuse.later", {
    brightness("glow_later", 1),
    steps(Postretro.getMapEntities("fog", { tag = "fog_late" }), function(fog)
      return { id = fog.id, primitive = "setFogDensity", args = { density = 2 } }
    end),
    spawn("lantern_late"),
  })

  -- A headless run runs neither what follows a wait nor a store crossing.
  local storeSteps: ReactionStepList = {
    Postretro.updateState(wire.beforeWait, 1),
    Postretro.wait(50),
    Postretro.updateState(wire.afterWait, 1),
  }
  local store = Postretro.defineReaction("fuse.store", storeSteps)
  local crossed = Postretro.defineReaction("wire.crossed", Postretro.updateState(wire.crossed, 1))

  return {
    reactions = { install, first, later, store, crossed },
    npcEvents = { dies("fuse_first", first), dies("fuse_later", later), dies("fuse_store", store) },
    crossings = { UI.onStateCrossing(wire.beforeWait, { above = 0.5 }, { crossed }) },
  }
end
