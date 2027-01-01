-- Luau twin of mend-weapon.ts: the allegiance Scripting surface example as a
-- standalone mod manifest, with the same mend-typed hitscan sidearm.
-- `startup::allegiance_content_tests` checks both produce the same manifest,
-- and `sim::allegiance_dev_fixture_tests` drives both through real hits. Every
-- definer is named, because Luau has no binding-name sugar. No mod or map
-- loads this file.
-- See: docs/scripting-reference.md (Friendly fire)

local Postretro = require("postretro")
local Combat = require("postretro/combat")

local drones = Combat.defineFaction("drones")
local raiders = Combat.defineFaction("raiders")
local mend = Postretro.defineDamageType("mend", { health = 1 })
local mendCells = Postretro.defineResource("mendCells")

local mending = Postretro.defineImpactEvent("mending", {}, function(impact)
  -- A protected ally hit by a mend weapon heals by the hit's amount.
  local isMend = impact.type(mend)
  return {
    Postretro.when(isMend["and"](isMend, impact.damageScale:eq(0)), { impact.target:grantHealth(impact.raw) }),
  }
end)

-- The drones turn on the players.
local betrayal = Postretro.defineReaction("allegiance.betrayal", {
  Combat.setFriendlyFire(drones.name, Combat.playerFaction, { damage = 1 }),
  Combat.setSentiment(drones.name, Combat.playerFaction, -1),
})

local mendPistol = Postretro.defineEntity({
  canonicalName = "mend_pistol",
  components = {
    weapon = {
      damage = 12.0,
      damageType = mend,
      range = 64.0,
      primary = { trigger = "press", recoveryMs = 180.0, steps = { Postretro.activation.shot() } },
      resolution = "hitscan",
      bloomPerShotDegrees = 1.6,
      bloomMaxDegrees = 4.5,
      bloomDecayDegreesPerSecond = 20.0,
      bloomDecayDelayMs = 90,
      movementSpreadDegrees = 1.5,
      spreadVerticalBias = 0.0,
      viewmodel = "models/cyberpunk_weapons/pistol/model.gltf",
      placement = Postretro.defineWeaponPlacement({
        positionFromCenter = { right = 0.25, up = -0.3, forward = 0.5 },
      }),
      muzzleOffset = { 0.0, 0.225, -0.574 },
      ammo = {
        resource = mendCells,
        magazine = 12,
        reserve = 48,
        reloadMs = 500,
        reloadStyle = "magazine",
      },
      sounds = {
        fire = "weapons/pistol_fire",
        dryFire = "weapons/dry_fire",
        reloadStart = "weapons/pistol_reload",
        reloadComplete = "weapons/pistol_slide_release",
      },
    },
    mesh = { model = "models/cyberpunk_weapons/pistol/model.gltf" },
    touchable = { mode = "auto", radius = 1.0 },
  },
})

return Postretro.defineMod({
  name = "mend-weapon",
  id = "example.allegiance",
  version = "1",
  factions = { drones, raiders },
  resources = { mendCells },
  damageTypes = { mend },
  events = { mending },
  reactions = { betrayal },
  entities = { mendPistol },
  friendlyFireDefaults = { sameFaction = { damage = 0, shots = "stop" } }, -- Doom-style: bodies block, nothing lands
  sentiment = { Combat.sentiment(drones.name, Combat.playerFaction, { sentiment = 1 }) }, -- no tolerance of its own
  friendlyFire = {
    Combat.friendlyFire(drones.name, Combat.playerFaction, { damage = 0 }), -- nothing lands; shots pass
    Combat.friendlyFire(Combat.playerFaction, drones.name, { damage = 0, dispatch = { mend } }), -- only mend hits register
    Combat.friendlyFire(Combat.playerFaction, Combat.playerFaction, { damage = 0, dispatch = { mend } }),
    Combat.friendlyFire(raiders.name, raiders.name, { damage = 1 }), -- keep infighting
  },
})
