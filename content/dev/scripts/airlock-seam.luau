-- Airlock seam pair script (map airlock-seam-b): a worked seamless `level_seam`
-- from docs/level-seams.md. TypeScript twin: airlock-seam.ts (map airlock-seam-a).
-- Either file runs either map: each map's seam names its own reaction for an
-- arriving player in its `on_arrive` key.
local Postretro = require("postretro")

-- One step per member, from `build(member)`.
local function each(members, build)
  local steps = {}
  for _, member in ipairs(members) do
    table.insert(steps, build(member))
  end
  return steps
end

local function start(mover)
  return mover:start()
end

function setupLevel(_ctx)
  local airlock = Postretro.getMapEntities("seam", { tag = "airlock" })
  local lamps = Postretro.getMapEntities("light", { tag = "airlock_lamp" })
  local westDoor = Postretro.getMapEntities("mover", { tag = "airlock_door_west" })
  local eastDoor = Postretro.getMapEntities("mover", { tag = "airlock_door_east" })
  local cover = Postretro.getMapEntities("mover", { tag = "airlock_cover" }) -- map A only

  -- The lamps pulse while the door waits for the next map.
  local powering = Postretro.defineReaction("airlock.powering", {
    sequence = each(lamps, function(l)
      return l:pulse({ min = 0.2, max = 1.0, periodMs = 600 })
    end),
  })
  -- A fade that plays once leaves its last value in place, so this returns each
  -- lamp to its authored brightness at once, before the maps change.
  local idle = Postretro.defineReaction("airlock.idle", {
    sequence = each(lamps, function(l)
      return l:fade({ from = 1.0, to = 1.0, periodMs = 1 })
    end),
  })

  -- Map B's `on_arrive`: the way ahead.
  local openAhead = Postretro.defineReaction("airlock.openAhead", { sequence = each(eastDoor, start) })
  -- Map A's `on_arrive`. A is loaded fresh for a player who comes back, guards
  -- and all, so the plate goes too: the button must work from the room again.
  local letOut = Postretro.defineReaction("airlock.letOut", {
    sequence = { each(westDoor, start), each(cover, start) },
  })
  local reactions = { powering, idle, openAhead, letOut }

  if #cover > 0 then
    -- The last guard's death slides the plate off the button.
    local uncover = Postretro.defineReaction("airlock.uncover", { sequence = each(cover, start) })
    local guardsDown = Postretro.defineReaction("airlock.guardsDown", {
      progress = { tag = "airlock_guard", at = 1, fire = "airlock.uncover" },
    })
    table.insert(reactions, uncover)
    table.insert(reactions, guardsDown)
  end

  local seamEvents = {}
  for _, s in ipairs(airlock) do
    table.insert(seamEvents, s:on("waiting", { powering }))
    table.insert(seamEvents, s:on("ready", { idle }))
    table.insert(seamEvents, s:on("cancelled", { idle }))
  end
  return { reactions = reactions, seamEvents = seamEvents }
end
