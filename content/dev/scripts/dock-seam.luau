-- Dock seam pair script (map dock-seam-b): a platform that rides into a seamless
-- `level_seam`, from docs/level-seams.md. TypeScript twin: dock-seam.ts (map
-- dock-seam-a). Either file runs either map: the doors and the platform are the
-- same in both, and each map's seam names its own reaction for an arriving
-- player in its `on_arrive` key.
local Postretro = require("postretro")
local UI = require("postretro/ui")

-- Mirrors dock-store.ts; the mod manifest registers the store, so this
-- declaration only supplies the slot refs.
local dockStore = Postretro.defineStore("dockSeam", {
  lampStep = { type = "number", default = 0, network = "shared" },
})

-- The shaft door is this far up before the platform sets off under it. At the
-- landing it is the time to step aboard.
local DOOR_CLEAR_MS = 900

-- The lamps' colours, in the order arrivals bring them: red, amber, green, blue,
-- violet, and red again. There are five so that up to four players arriving at once
-- still change them.
local LAMP_COLORS = {
  { x = 1.0, y = 0.05, z = 0.03 },
  { x = 1.0, y = 0.45, z = 0.02 },
  { x = 0.05, y = 1.0, z = 0.1 },
  { x = 0.05, y = 0.15, z = 1.0 },
  { x = 0.7, y = 0.05, z = 1.0 },
}

-- One step per member, from `build(member)`.
local function each(members, build)
  local steps = {}
  for _, member in ipairs(members) do
    table.insert(steps, build(member))
  end
  return steps
end

function setupLevel(_ctx)
  local shaftDoor = Postretro.getMapEntities("mover", { tag = "dock_door_west" })
  local hallDoor = Postretro.getMapEntities("mover", { tag = "dock_door_east" })
  local platform = Postretro.getMapEntities("mover", { tag = "dock_ride" })
  local lamps = Postretro.getMapEntities("light", { tag = "dock_lamp" })

  local function start(mover)
    return mover:start()
  end
  local openShaft = each(shaftDoor, start)
  local toLanding = each(platform, function(p)
    return p:goToPathNode("dock_ride_landing")
  end)

  -- The value both maps share. Each arrival, in either one, moves it on...
  local step = Postretro.read(dockStore.lampStep)
  local nextStep = Postretro.updateState(
    dockStore.lampStep,
    step:ge(#LAMP_COLORS):select(1, step:plus(1))
  )
  -- ...and each map lights its own lamps by it.
  local colors, crossings = {}, {}
  for i, color in ipairs(LAMP_COLORS) do
    colors[i] = Postretro.defineReaction("dock.lamps" .. i, {
      sequence = each(lamps, function(l)
        return l:colorShift({ values = { color }, periodMs = 1000 })
      end),
    })
    crossings[i] = UI.onStateCrossing(step:eq(i), { colors[i] })
  end

  -- Map A's start room: the platform waits at the dock, so call it down.
  local call = Postretro.defineReaction("dock.call", { openShaft, Postretro.wait(DOOR_CLEAR_MS), toLanding })
  -- The landing's console sends the platform to its other end, or back the way
  -- it came if it is under way.
  local ride = Postretro.defineReaction("dock.ride", {
    openShaft,
    Postretro.wait(DOOR_CLEAR_MS),
    each(platform, function(p)
      return p:reverse()
    end),
  })
  -- The platform's `close_event`: it is at the dock, so shut the door behind it.
  local docked = Postretro.defineReaction("dock.docked", {
    sequence = each(shaftDoor, function(d)
      return d:goToPathNode("dock_door_west_low")
    end),
  })
  -- Map B's `on_arrive`: the way ahead.
  local openAhead = Postretro.defineReaction("dock.openAhead", { nextStep, each(hallDoor, start) })
  -- Map A's `on_arrive`: the ride back. A later arrival finds it sent already.
  local rideDown = Postretro.defineReaction("dock.rideDown", {
    nextStep,
    openShaft,
    Postretro.wait(DOOR_CLEAR_MS),
    toLanding,
  })

  local reactions = { call, ride, docked, openAhead, rideDown }
  for _, show in ipairs(colors) do
    table.insert(reactions, show)
  end
  return { reactions = reactions, crossings = crossings }
end
