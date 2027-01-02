--!strict
-- Luau twin of `level.ts`.

local Postretro = require("postretro")
local UI = require("postretro/ui")
local Shop = require("./scripts/pickups-surface/shop.luau")

local read, getMapEntities = Postretro.read, Postretro.getMapEntities
local hunt = Shop.hunt

local function map(members, build)
  local out = {}
  for _, member in ipairs(members) do table.insert(out, build(member)) end
  return out
end

local ambush = Postretro.defineReaction("vault.ambush", function(on)
  return on.activators:damage(5)
end)
-- A crate that never runs out: on_taken "refill".
local refill = Postretro.defineReaction("refill", function(on)
  return on.itemSpawn:fire()
end)

-- The menu opens for whoever used the counter.
local openShop = Postretro.defineReaction("shop.open", function(on)
  return UI.openMenu("shop", { audience = on.activators })
end)
local vend = Postretro.defineReaction("shop.vend", function(on)
  return on.activators:transact(Shop.vendShells)
end)
local payForVault = Postretro.defineReaction("vault.pay", function(on)
  return on.activators:transact(Shop.openVault)
end)
-- The plate goes quiet once the door is paid for, or every step on it would buzz.
local raiseDoor = Postretro.defineReaction("vault.raiseDoor", {
  map(getMapEntities("mover", { tag = "vault_door" }), function(m) return m:start() end),
  map(getMapEntities("trigger", { tag = "vault_plate" }), function(t) return t:disarm() end),
})

-- Three ways back for the arena's medkits: kills, shots, or any the map gives a `respawn_ms`.
local medkits = getMapEntities("itemSpawn", { tag = "arena_health" })
local countKill = Postretro.defineReaction(
  "hunt.countKill",
  Postretro.updateState(hunt.kills, read(hunt.kills):plus(1))
)
local countShot = Postretro.defineReaction(
  "hunt.countShot",
  Postretro.updateState(hunt.shots, read(hunt.shots):plus(1))
)
local restock = Postretro.defineReaction("hunt.restock", {
  Postretro.updateState(hunt.kills, 0),
  Postretro.updateState(hunt.shots, 0),
  map(medkits, function(m) return m:fire() end),
})

function setupLevel(_ctx)
  local triggerEvents = {}
  for _, entry in { { "shop", openShop }, { "vending", vend }, { "vault_plate", payForVault } } do
    for _, t in ipairs(getMapEntities("trigger", { tag = entry[1] })) do
      table.insert(triggerEvents, t:on("enter", { entry[2] }))
    end
  end
  return {
    reactions = { ambush, refill, openShop, vend, payForVault, raiseDoor, countKill, countShot, restock },
    -- The map's item_spawn carries _tags "vault_key".
    itemEvents = map(getMapEntities("itemSpawn", { tag = "vault_key" }), function(s)
      return s:on("taken", { ambush })
    end),
    triggerEvents = triggerEvents,
    npcEvents = { Postretro.npcs():on(Postretro.entersLifeState("dead"), { countKill }) },
    playerEvents = {
      -- Not `transacted`: this also opens the door when a level loads with it already paid for.
      Postretro.players():on(Postretro.becomes(read(Shop.vault.open):ge(1)), { raiseDoor }),
      Postretro.players():on(Postretro.shotFired(), { countShot }),
    },
    crossings = {
      UI.onStateCrossing(read(hunt.kills):ge(20), { restock }),
      UI.onStateCrossing(read(hunt.shots):ge(200), { restock }),
    },
  }
end
