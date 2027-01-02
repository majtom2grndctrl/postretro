--!strict
-- Luau twin of `items.ts`. Luau names each declaration explicitly.
-- Requiring this module again only returns the handles; `defineMod` registers
-- the declarations in force.

local Postretro = require("postretro")
local UI = require("postretro/ui")
local armor = require("./scripts/defenses.luau").armor

local read = Postretro.read
local player = Postretro.getGameState().player

-- What each character keeps: XP to spend, and the two upgrades it buys.
local skills = Postretro.defineStore("pickups.skills", {
  xp = { type = "number", default = 0, range = { 0, 9999 }, perOwner = true, persist = true, network = "ownerPrivate" },
  belt = { type = "number", default = 0, range = { 0, 5 }, perOwner = true, persist = true, network = "ownerPrivate" },
  vigor = { type = "number", default = 0, range = { 0, 10 }, perOwner = true, persist = true, network = "ownerPrivate" },
})

-- 50, plus 10 for each level of the belt upgrade.
local shells = Postretro.defineResource("shells", { max = read(skills.belt):times(10):plus(50) })
local bullets = Postretro.defineResource("bullets") -- carries up to 250
local cash = Postretro.defineResource("cash", { max = 999999 })
-- Refills itself, and pickups can still top it up.
local plasma = Postretro.defineResource("plasma", { max = 100, refill = { perSecond = 25, delayMs = 600 } })

-- Walk over it. Stays on the floor at full health.
local medkit = Postretro.defineEntity({
  canonicalName = "medkit",
  components = {
    mesh = { model = "models/scripted-run/red-weapon.gltf" },
    touchable = { gives = { player.health:amount(25) }, sound = "sfx/test_tone" },
  },
})

-- One player walks over it and everyone is paid.
local cashStack = Postretro.defineEntity({
  canonicalName = "cash_stack",
  components = {
    mesh = { model = "models/cyberpunk_weapons/c4/model.gltf" },
    touchable = { gives = { cash:amount(10) }, credits = "everyone" },
  },
})

-- Press use. Only offered below half health.
local fieldKit = Postretro.defineEntity({
  canonicalName = "field_kit",
  components = {
    mesh = { model = "models/scripted-run/slab.gltf" },
    touchable = {
      mode = "press",
      label = "Field kit",
      radius = 1.2,
      gives = { player.health:amount(100), armor:amount(50) },
      takeWhen = read(player.health):lt(50),
    },
  },
})

local shot = { trigger = "press", recoveryMs = 100, steps = { Postretro.activation.shot() } }

-- A weapon gives itself. A second one is shells.
local shotgun = Postretro.defineEntity({
  canonicalName = "shotgun",
  components = {
    weapon = {
      damage = 3,
      pelletCount = 8,
      spreadDegrees = 5,
      range = 64,
      resolution = "hitscan",
      primary = shot,
      ammo = { resource = shells, magazine = 8, reserve = 16 },
    },
    mesh = { model = "models/cyberpunk_weapons/shotgun/model.gltf" },
    touchable = { mode = "press", label = "Shotgun", ifOwned = { shells:amount(8) } },
  },
})

-- No magazine: every shot spends 5 plasma. A weapon that overheats has
-- `heat = { perShot = 6, overheatAt = 100, coolPerSecond = 40 }` instead of `ammo`.
local plasmaRifle = Postretro.defineEntity({
  canonicalName = "plasma_rifle",
  components = {
    weapon = {
      damage = 8,
      range = 64,
      resolution = "hitscan",
      primary = shot,
      ammo = { resource = plasma, costPerShot = 5 },
      glow = Postretro.glow.byAmmo({ empty = { strength = 0.1 }, full = { strength = 1 } }),
    },
    mesh = { model = "models/cyberpunk_weapons/rifle/model.gltf" },
    touchable = { mode = "press", label = "Plasma rifle" },
  },
})

-- Vigor raises the health limit. Full slots leave a weapon where it is, and
-- `trade_wieldable` puts down the one in hand for it.
local hero = Postretro.defineEntity({
  canonicalName = "player",
  components = {
    health = { max = read(skills.vigor):times(5):plus(100), layers = { { layer = armor, capacity = 100 } } },
    inventory = { loadout = { shotgun }, slots = 6, whenFull = "leave" },
    movement = {
      capsule = { radius = 0.4, halfHeight = 0.8, eyeHeight = 0.5 },
      ground = { speed = { walk = 7, run = 11, crouch = 3 }, accel = 10, stepHeight = 0.3 },
      air = {
        forwardSteer = 0, accel = 0.7, maxControlSpeed = 0.5, bunnyHop = false,
        jumps = 0, jumpVelocity = 5.5, jumpCeiling = 0,
      },
      fall = { terminalVelocity = 40 },
    },
  },
})

local healed = Postretro.defineReaction("pickups.healed", function(_on)
  return UI.flashScreen({ 0, 1, 0, 0.2 }, 150)
end)
local learned = Postretro.defineReaction("pickups.learned", function(on)
  return on.player:addSlot(skills.xp, 10)
end)

return {
  armor = armor,
  skills = skills,
  shells = shells,
  bullets = bullets,
  cash = cash,
  plasma = plasma,
  medkit = medkit,
  cashStack = cashStack,
  fieldKit = fieldKit,
  shotgun = shotgun,
  plasmaRifle = plasmaRifle,
  hero = hero,
  healed = healed,
  learned = learned,
  pickupEvents = {
    Postretro.players():on(Postretro.pickedUp(medkit), { healed }),
    Postretro.players():on(Postretro.pickedUp(), { learned }),
  },
}
