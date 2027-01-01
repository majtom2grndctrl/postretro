--!strict
-- Apart from the archetypes, so a level script that names a kit can require it
-- while the map bakes, where a behaviour graph cannot be built.

local Postretro = require("postretro")
local Variant = require("./scripts/scripted-run/variant.luau")

local M = {}

local MODELS = "models/scripted-run/"
M.cell = Postretro.defineResource("cell")

local function gun(name, components, tuning)
  local weapon = {
    damage = 100,
    range = 50,
    primary = { trigger = "press", recoveryMs = 1, steps = { Postretro.activation.shot() } },
    resolution = "hitscan",
  }
  for key, value in pairs(tuning or {}) do weapon[key] = value end
  local all = { weapon = weapon }
  for key, value in pairs(components or {}) do all[key] = value end
  return Postretro.defineEntity({ canonicalName = name, components = all })
end

M.rifle = gun("probe_rifle")
-- Casts a shadow no body here can be mistaken for.
M.slab = gun("slab", { touchable = { mode = "auto", radius = 0.6 }, mesh = { model = MODELS .. "slab.gltf" } })
M.redGun = gun("red_gun")
M.blueGun = gun("blue_gun")

-- Seen in its wielder's own view, low and to the right; a reload takes it to
-- the left. The rest of its motion is view feel, large enough to see at once.
local dip = { positionFromCenter = { right = -0.9 }, easeIn = 0.2, easeOut = 0.2 }
local lurch = { positionFromCenter = { up = 0.3 }, rotation = { roll = 45 }, tension = 2 }
M.heldGun = gun("held_gun", nil, {
  viewmodel = MODELS .. "blue-weapon.gltf",
  placement = { positionFromCenter = { right = 0.45, up = -0.3, forward = 1.2 } },
  ammo = { resource = M.cell, magazine = 4, reserve = 8, reloadMs = 1000 },
  viewmodelMotion = Postretro.defineViewmodelMotion(if Variant.weaponFeel
    then {
      reloadDip = dip,
      lookLag = { yaw = 40, pitch = 40, settleRate = 2 },
      fireKick = lurch,
      landingKick = lurch,
      idleDrift = { positionFromCenter = { up = 0.3 }, frequency = 2 },
    }
    else { reloadDip = dip, lookLag = false, fireKick = false, landingKick = false, idleDrift = false }),
})

-- Seen where `heldGun` is: its cube sits 0.3 m right of its origin. Its reload
-- clip alone takes it to the left.
M.clipGun = gun("clip_gun", nil, {
  viewmodel = MODELS .. "clip-weapon.gltf",
  placement = { positionFromCenter = { right = 0.15, up = -0.3, forward = 1.2 } },
  ammo = { resource = M.cell, magazine = 4, reserve = 8, reloadMs = 1000 },
  clips = { view = { reload = { clip = "reload", crossfadeMs = 0 } } },
  viewmodelMotion = Postretro.defineViewmodelMotion({
    reloadDip = false, lookLag = false, fireKick = false, landingKick = false, idleDrift = false,
  }),
})

-- Every part of a shot has its own hue: a green body, a blue light and a red
-- flash where it lands.
local rocket = {
  speed = 12,
  radius = 0.1,
  lifetimeMs = 5000,
  ghost = true,
  visual = {
    body = { kind = "sprite", sprite = "scripted_run_green", size = 0.5, emissive = 1 },
    light = { color = { 0, 0, 1 }, intensity = 2, falloffRange = 4 },
    impactLight = { color = { 1, 0, 0 }, intensity = 4, radius = 8, fadeMs = 250 },
  },
}
-- Its rocket leaves a muzzle low and to the right, in view.
M.launcher = gun("launcher", nil, {
  placement = { positionFromCenter = { right = 0.3, up = -0.2, forward = 0.6 } },
  muzzleOffset = { 0, 0, -0.4 },
  resolution = "projectile",
  projectile = rocket,
})
-- What a trap fires. No player's rocket has a ghost on their own machine.
M.trapLauncher = gun("trap_launcher", nil, { range = 3, resolution = "projectile", projectile = rocket })

-- Its flash widens as it fades, for longer than any test looks.
M.flareLauncher = gun("flare_launcher", nil, {
  resolution = "projectile",
  projectile = {
    speed = 12,
    radius = 0.1,
    lifetimeMs = 5000,
    visual = {
      body = { kind = "sprite", sprite = "scripted_run_green", size = 0.1 },
      impactLight = { color = { 1, 1, 1 }, intensity = 1, radius = 0.3, peakRadius = 1.5, fadeMs = 1500 },
    },
  },
})

M.redKit = Postretro.defineEquipment("red_kit", { weapons = { M.redGun } })
M.blueKit = Postretro.defineEquipment("blue_kit", { weapons = { M.blueGun } })

return M
