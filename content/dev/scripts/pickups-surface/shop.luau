--!strict
-- Luau twin of `shop.ts`.

local Postretro = require("postretro")
local UI = require("postretro/ui")
local Items = require("./scripts/pickups-surface/items.luau")

local read = Postretro.read
local state = Postretro.getGameState()
local player, occupancy = state.player, state.occupancy
local armor, cash, shells, skills = Items.armor, Items.cash, Items.shells, Items.skills

-- Only for a player still at the counter, whose trigger is tagged "shop".
local atShop = read(occupancy:tag("shop").inside)

local shellsPrice = 50
local vigorPrice = read(skills.vigor):plus(1):times(100) -- dearer each level
-- Refused at full shells.
local buyShells = Postretro.defineTransaction("buyShells", {
  cost = { cash:amount(shellsPrice) },
  gives = { shells:amount(8) },
  when = atShop,
})
local sellShells = Postretro.defineTransaction("sellShells", {
  cost = { shells:amount(8) },
  gives = { cash:amount(25) },
  when = atShop,
})
local buyShotgun = Postretro.defineTransaction("buyShotgun", {
  cost = { cash:amount(400) },
  gives = { Items.shotgun },
  when = atShop,
})
-- Sold while either part would help.
local buyFieldKit = Postretro.defineTransaction("buyFieldKit", {
  cost = { cash:amount(120) },
  gives = { player.health:amount(100), armor:amount(50) },
  when = atShop,
})
-- Paid in XP, refused at the top of vigor's range.
local raiseVigor = Postretro.defineTransaction("raiseVigor", {
  cost = { skills.xp:amount(vigorPrice) },
  gives = { skills.vigor:amount(1) },
})
-- One buzzer for every refused purchase in the game.
local buzz = Postretro.defineReaction("shop.buzz", function(_on)
  return UI.playSound("weapons/dry_fire")
end)

-- A vending machine, and a door that costs money.
local vault = Postretro.defineStore("pickups.vault", {
  open = { type = "number", default = 0, range = { 0, 1 }, network = "shared", persist = "run" },
})
local vendShells = Postretro.defineTransaction("vendShells", {
  cost = { cash:amount(50) },
  gives = { shells:amount(8) },
})
local openVault = Postretro.defineTransaction("openVault", {
  cost = { cash:amount(500) },
  gives = { vault.open:amount(1) },
})

-- Not a purchase, so a request. Dying opens the death screen, whose button asks
-- for it and closes the screen: a respawn leaves open menus alone.
local respawnMe = Postretro.definePlayerRequest("respawnMe")
local askRespawn = Postretro.defineReaction("player.askRespawn", { Postretro.fire(respawnMe), UI.closeDialog() })
local died = Postretro.defineReaction("player.died", function(on)
  return UI.openMenu("death", { audience = on.player })
end)
local respawn = Postretro.defineReaction("player.respawn", function(on)
  return on.player:respawn()
end)
local isDead = read(player.health):le(0)

-- What brings the arena's medkits back: enough kills, or enough shots.
local hunt = Postretro.defineStore("pickups.hunt", {
  kills = { type = "number", default = 0, network = "shared" },
  shots = { type = "number", default = 0, network = "shared" },
})
local huntDeath = Postretro.defineImpactEvent("hunt-death", { tag = "enemy" }, function(impact)
  return {
    { when = impact.target.healthAfter:le(0), ["do"] = { impact.target:setLifeState("dead") } },
  }
end)

return {
  shellsPrice = shellsPrice,
  vigorPrice = vigorPrice,
  buyShells = buyShells,
  sellShells = sellShells,
  buyShotgun = buyShotgun,
  buyFieldKit = buyFieldKit,
  raiseVigor = raiseVigor,
  buzz = buzz,
  shopEvents = { Postretro.players():on(Postretro.refused(), { buzz }) },
  vault = vault,
  vendShells = vendShells,
  openVault = openVault,
  respawnMe = respawnMe,
  askRespawn = askRespawn,
  died = died,
  respawn = respawn,
  respawnEvents = {
    Postretro.players():on(Postretro.becomes(isDead), { died }),
    Postretro.players():on(Postretro.requested(respawnMe, { when = isDead }), { respawn }),
  },
  hunt = hunt,
  npcLifeStates = {
    initial = "alive",
    states = { alive = {}, dead = { body = "corpse" } },
  },
  huntDeath = huntDeath,
}
