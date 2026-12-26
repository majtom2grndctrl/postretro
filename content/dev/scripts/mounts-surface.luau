--!strict
-- The dev mod's hand-authored Luau twin of `mounts-surface.ts`: the
-- `mesh.mounts` Scripting surface example as dev content.
-- Luau names each declaration explicitly.

local M = {}

local AttackTokens = require("./scripts/attack-tokens.luau")

-- The modal weapons the real dev content defines, `enemy-rifle.ts` and
-- `arm-cannon.ts`, with the modes they list: the mount entries and the
-- attacks name them by value.
local burstShot = activation.shot({ scale = { damage = 0.6 } })
local rifleBurst = defineAttackMode("rifleBurst", {
  label = "BURST",
  rangeScale = 0.6,
  primary = {
    trigger = "press",
    recoveryMs = 1000,
    steps = { burstShot, activation.wait(120), burstShot, activation.wait(120), burstShot },
  },
})
local rifleLong = defineAttackMode("rifleLong", { label = "LONG" })
-- The shot of the shipped enemy weapons, less its light and trail. The weapons
-- here also leave out damage type, sounds and credit source: this fixture is
-- about mounts.
local enemyShot: ProjectileDescriptor = {
  speed = 20,
  radius = 0.15,
  lifetimeMs = 2000,
  visual = {
    body = { kind = "sprite", sprite = "projectiles/plasma_blue_diamond.png", size = 0.55, emissive = 2.5 },
  },
}
local rifle = defineEntity({
  canonicalName = "squad_rifle",
  components = {
    weapon = {
      damage = 10,
      range = 20,
      primary = { trigger = "hold", recoveryMs = 750, steps = { activation.shot() } },
      resolution = "projectile",
      projectile = enemyShot,
      modes = { rifleBurst, rifleLong },
      defaultMode = rifleBurst,
    },
  },
})
local cannonBurstShot = activation.shot({ scale = { damage = 8 / 14 } })
local cannonBurst = defineAttackMode("cannonBurst", {
  label = "BURST",
  rangeScale = 0.7,
  primary = {
    trigger = "press",
    recoveryMs = 1200,
    steps = {
      cannonBurstShot, activation.wait(150),
      cannonBurstShot, activation.wait(150),
      cannonBurstShot,
    },
  },
})
local cannonShotMode = defineAttackMode("cannonShot", { label = "SHOT" })
local armCannon = defineEntity({
  canonicalName = "arm_cannon",
  components = {
    weapon = {
      damage = 14,
      range = 20,
      primary = { trigger = "press", recoveryMs = 1500, steps = { activation.shot() } },
      resolution = "projectile",
      projectile = enemyShot,
      modes = { cannonBurst, cannonShotMode },
      defaultMode = cannonBurst,
    },
  },
})

local aim = defineStance("aim", { animation = "idle_aiming", holdMs = 500 })
local settle = defineStance("settle", { animation = "idle_aiming" })
local burst = defineAttack("burst", {
  draws = { AttackTokens.ranged },
  weapon = rifle,
  mode = rifleBurst,
  standoffDistance = 6,
  beginningStance = aim,
  endingStance = settle,
  release = { animation = "shoot", at = false },
})
local longshot = defineAttack("longshot", {
  draws = { AttackTokens.ranged },
  weapon = rifle,
  mode = rifleLong,
  standoffDistance = 6,
  beginningStance = aim,
  endingStance = settle,
  release = { animation = "shoot", at = false },
})

-- Guard receivers named once: Luau's method-call sugar would otherwise build
-- each twice.
local targetVisible = brain.targetVisible
local fired = brain.attacksFiredInActivity:ge(1)

M.surfaceLimitatorEntity = defineEntity({
  canonicalName = "surface_limitator",
  components = {
    mesh = {
      model = "models/limitator/model.gltf",
      mounts = { { item = rifle, attachments = { hand_r = "models/ar_4/limitator.gltf" } } },
      animations = {
        idle = { clip = "idle", loop = true },
        idle_aiming = { clip = "idle_aiming", loop = true },
        shoot = { clip = "firing_rifle", loop = true, crossfadeMs = 80 },
      },
      defaultState = "idle",
    },
    behavior = {
      initial = "close",
      moveSpeed = 4,
      activities = {
        close = { animation = "idle", motion = "chaseTarget" },
      },
      transitions = {
        close = { { to = aim, when = targetVisible["and"](targetVisible, attackTurnFree(burst)) } },
        aim = { { to = burst }, { to = longshot, when = brain.targetDistance:gt(8) } },
        settle = {
          {
            to = "close",
            when = fired["or"](fired, brain.attacksHeldInActivity:ge(1)),
          },
        },
      },
    },
  },
})

local cannonShot = defineAttack("cannonShot", {
  draws = { AttackTokens.ranged },
  weapon = armCannon,
  mode = cannonShotMode,
  standoffDistance = 8,
  beginningStance = aim,
  endingStance = settle,
  release = { animation = "shoot", at = false },
})

M.surfaceCannonBruteEntity = defineEntity({
  canonicalName = "surface_cannon_brute",
  components = {
    mesh = {
      model = "models/mutant_arm_cannon/model.gltf",
      mounts = { { item = armCannon, muzzleSocket = "cannon_tip" } },
      animations = {
        idle = { clip = "idle", loop = true },
        idle_aiming = { clip = "idle", loop = true },
        shoot = { clip = "smash_strike", loop = false, interrupt = "snap" },
      },
      defaultState = "idle",
    },
    behavior = {
      initial = "close",
      moveSpeed = 3,
      activities = {
        close = { animation = "idle", motion = "chaseTarget" },
      },
      transitions = {
        close = { { to = aim, when = brain.targetVisible } },
        aim = { { to = cannonShot } },
        settle = { { to = "close", when = brain.timeInActivityMs:ge(400) } },
      },
    },
  },
})

return M
