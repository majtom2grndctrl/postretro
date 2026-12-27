-- Luau twin of ../staggered-knockdown.ts: a poise break. Hits build up a total,
-- and at the limit the enemy falls, sits until the marker runs out, gets up and
-- fights on. The mod and a level script share one file here.

local Postretro = require("postretro")
local brain, hasStatus = Postretro.brain, Postretro.hasStatus

local POISE_LIMIT = 60
-- A marker: no damage, and its duration is the window for free hits.
-- Longer than the fall clip. Registered in `defineMod`'s `statuses`.
local broken = Postretro.defineStatus("broken", { damage = 0, tickMs = 100, durationMs = 2000 })
local isBroken = hasStatus(broken)
local notBroken = isBroken["not"](isBroken)

local blastStrike = Postretro.defineStrike("blastStrike", { arc = 90, reach = 50, damage = 8 })
local blast = Postretro.defineAttack("blast", { strike = blastStrike, cooldownMs = 500 })

local activities = {
  idle = { animation = "idle", motion = "hold" },
  engage = { animation = "aim", motion = "hold", action = { attack = blast } },
  knockdown = {
    staggered = true,
    layers = {
      stages = {
        initial = "fall",
        activities = {
          fall = { animation = "knocked_back", motion = "hold" },
          sit = { animation = "sit_dazed", motion = "hold" }, -- loops
          rise = { animation = "get_up", motion = "hold" },
        },
        transitions = {
          fall = { { to = "sit", when = brain.animationDone } },
          sit = { { to = "rise", when = notBroken } },
          rise = { { to = "fall", when = isBroken } }, -- broken again
        },
      },
    },
  },
}
local transitions = {
  ["*"] = { { to = "knockdown", when = isBroken } },
  idle = { { to = "engage", when = brain.hasTarget } },
  -- Not under "*": it would trade the enemy back and forth with the marker's
  -- row while the marker lives.
  engage = { { to = "idle", when = brain.hasTarget["not"](brain.hasTarget) } },
  knockdown = { { to = "engage", when = notBroken["and"](notBroken, brain.animationDone) } },
}

local champion = Postretro.defineEntity({
  canonicalName = "champion",
  components = {
    health = { max = 1000 },
    behavior = { initial = "idle", moveSpeed = 3.5, activities = activities, transitions = transitions },
  },
})

local poise = Postretro.defineImpactEvent("poise", { tag = "champion" }, function(impact)
  local target = impact.target
  local down = target:hasStatus(broken)
  local alive = target.healthAfter:gt(0)
  local standing = alive["and"](alive, down["not"](down))
  local total = target:state("poise"):plus(impact.amount)
  return {
    {
      when = standing["and"](standing, total:lt(POISE_LIMIT)),
      ["do"] = { target:setState("poise", total) },
    },
    {
      when = standing["and"](standing, total:ge(POISE_LIMIT)),
      ["do"] = { target:setState("poise", 0), target:applyStatus(broken) },
    },
  }
end)

-- A level script pulls the same trigger:
local bringDown =
  Postretro.defineReaction("boss.bringDown", Postretro.npcs({ tag = "boss" }):applyStatus(broken))

function setupLevel(_ctx)
  return { reactions = { bringDown } }
end

return Postretro.defineMod({
  name = "Staggered knockdown",
  id = "staggered-knockdown",
  version = "1",
  statuses = { broken },
  entities = { champion },
  events = { poise },
})
