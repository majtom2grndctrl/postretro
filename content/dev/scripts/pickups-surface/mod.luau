--!strict
-- Luau twin of `mod.ts`.

local Postretro = require("postretro")
local Hud = require("./scripts/pickups-surface/hud.luau")
local Items = require("./scripts/pickups-surface/items.luau")
local Shop = require("./scripts/pickups-surface/shop.luau")

local playerEvents = {}
for _, events in { Items.pickupEvents, Shop.shopEvents, Shop.respawnEvents } do
  for _, event in events do
    table.insert(playerEvents, event)
  end
end

return Postretro.defineMod({
  name = "pickups-surface-fixture",
  id = "postretro.dev-pickups-surface",
  version = "dev",
  defenseLayers = { Items.armor },
  resources = { Items.shells, Items.bullets, Items.cash, Items.plasma },
  stores = { Items.skills, Shop.vault, Shop.hunt },
  entities = { Items.medkit, Items.cashStack, Items.fieldKit, Items.shotgun, Items.plasmaRifle, Items.hero },
  transactions = {
    Shop.buyShells, Shop.sellShells, Shop.buyShotgun, Shop.buyFieldKit, Shop.raiseVigor, Shop.vendShells, Shop.openVault,
  },
  playerRequests = { Shop.respawnMe },
  reactions = { Items.healed, Items.learned, Shop.buzz, Shop.askRespawn, Shop.died, Shop.respawn },
  playerEvents = playerEvents,
  events = { Shop.huntDeath },
  defaultNpcLifeStates = Shop.npcLifeStates,
  droppedWieldables = { max = 64 },
  input = { commands = { Hud.holdToTrade } },
  uiTrees = { Hud.hud, Hud.shopMenu, Hud.deathScreen },
})
