-- Life-state entry counts for runtime waves and a progress gate for placed story enemies.
-- TypeScript twin: e10-enemy-death-horde.ts.
local Postretro = require("postretro")
local corrosive = require("./scripts/damage-types.luau").corrosive

local progression = Postretro.defineStore("progression", {
  xp = { type = "number", default = 0, perOwner = true },
})
local waves = Postretro.defineStore("waves", {
  kills = { type = "number", default = 0, network = "shared" },
})
local wave = Postretro.npcs({ tag = "e10-wave" })
local countKill = Postretro.defineReaction("waves.countKill",
  Postretro.updateState(waves.kills, Postretro.read(waves.kills):plus(1)))
local reset = Postretro.defineReaction("levelLoad", Postretro.updateState(waves.kills, 0))

local function both(left, right)
  return left["and"](left, right)
end

-- The dev manifest registers this base; this level contributes its override.
local enemyDeath = Postretro.defineImpactEvent("enemy-death", { tag = "enemy" }, function() return {} end)
local waveDeath = enemyDeath:override({ tag = "e10-wave" }, function(impact)
  local target, source = impact.target, impact.source
  local alreadyDead = target:inLifeState("dead")
  local killed = both(both(target.healthBefore:gt(0), target.healthAfter:le(0)), alreadyDead["not"](alreadyDead))
  local benchmarkRetest = both(alreadyDead, impact.type(corrosive))
  local gibbed = both(target.healthAfter:le(-3), benchmarkRetest["not"](benchmarkRetest))
  return {
    { when = both(killed, gibbed["not"](gibbed)), ["do"] = { target:playAnim("death") } },
    { when = killed, ["do"] = {
      target:setLifeState("dead"),
      Postretro.update(progression.xp:byPlayer(source), function(xp) return xp:plus(10) end),
    } },
    { when = gibbed, ["do"] = { target:setLifeState("dead"), target:despawn() } },
  }
end)

local function spawnSteps(tag: string): {SequenceStep}
  local steps: {SequenceStep} = {}
  for _, spawner in ipairs(Postretro.getMapEntities("spawner", { tag = tag })) do
    for _, step in ipairs(spawner:fire()) do table.insert(steps, step) end
  end
  return steps
end

function setupLevel(_ctx)
  local spawnWave = Postretro.defineReaction("e10.spawnWave", { sequence = spawnSteps("e10-wave-spawner") })
  local benchmark: ReactionStepList = {
    spawnSteps("e10-wave-spawner"),
    Postretro.wait(1000),
    wave:damage(36, { type = corrosive }),
  }
  local benchmarkWave = Postretro.defineReaction("e10.benchmarkWave", benchmark)
  local spawnStory = Postretro.defineReaction("e10.spawnStory", { sequence = spawnSteps("e10-story-spawner") })
  local storyClear = Postretro.defineReaction("e10.storyClear", {
    progress = { tag = "e10-story-placed", at = 1, fire = "e10.spawnStory" },
  })
  local reactions = { reset, countKill, spawnWave, benchmarkWave, spawnStory, storyClear }
  if #Postretro.getMapEntities("spawner", { tag = "e10-benchmark-auto" }) > 0 then
    local cadence = {}
    for _ = 1, 32 do
      table.insert(cadence, Postretro.wait(2000))
      for _, step in ipairs(Postretro.fire(benchmarkWave)) do table.insert(cadence, step) end
    end
    table.insert(reactions, Postretro.defineReaction("levelLoad", cadence))
  end
  return {
    events = { waveDeath },
    reactions = reactions,
    npcEvents = { wave:on(Postretro.entersLifeState("dead"), { countKill }) },
  }
end
