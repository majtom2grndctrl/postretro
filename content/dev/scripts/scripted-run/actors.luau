--!strict
-- What each fuse of `maps/scripted-run-actors.map` sets off on the tick a
-- scripted shot kills it.

local Postretro = require("postretro")
local Weapons = require("./scripts/scripted-run/weapons.luau")

local function steps<T>(members: {T}, build: (T) -> SequenceStep | ReactionStepList): ReactionStepList
  local out: ReactionStepList = {}
  for _, member in ipairs(members) do table.insert(out, build(member)) end
  return out
end

local function spawn(tag: string): ReactionStepList
  return steps(Postretro.getMapEntities("spawner", { tag = tag }), function(spawner) return spawner:fire() end)
end

local function turn(name: string, state: string)
  return Postretro.defineReaction(name, { primitive = "setAnimationState", tag = "turner", args = { state = state } })
end

local function dies(tag: string, reaction: Reaction<{}>): NpcEventDescriptor
  return Postretro.npcs({ tag = tag }):on(Postretro.entersLifeState("dead"), { reaction })
end

function setupLevel(_ctx)
  local late = Postretro.defineReaction("fuse.spawn", spawn("swinger_late"))
  local equip = Postretro.defineReaction("fuse.equip", Postretro.npcs({ tag = "guard" }):equip(Weapons.blueKit))
  local ramped = Postretro.getMapEntities("ghostLink", { tag = "ramped" })
  -- The ghost of a magenta paddle loses its blue over one second, so its red is
  -- the ghost's opacity and its blue against its red is the ramp.
  local arm = Postretro.defineReaction("fuse.arm", {
    steps(ramped, function(link) return link:arm() end),
    steps(ramped, function(link)
      return link:setColorFilter({ tint = { 0.8, 0.8, 0 }, periodMs = 1000 })
    end),
  })
  local ghost = Postretro.defineReaction("fuse.ghost", spawn("ghosted_late"))
  local fade = turn("fuse.fade", "near")
  local cut = turn("fuse.cut", "across")
  local recut = turn("fuse.recut", "up")

  return {
    reactions = { late, equip, arm, ghost, fade, cut, recut },
    npcEvents = {
      dies("fuse_spawn", late), dies("fuse_equip", equip), dies("fuse_arm", arm), dies("fuse_ghost", ghost),
      dies("fuse_fade", fade), dies("fuse_cut", cut), dies("fuse_recut", recut),
    },
  }
end
