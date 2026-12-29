-- Luau twin of melee-example.ts.
local slash = defineStrike("slash", {
  arc = 100, swingMs = 400,
  window = { startMs = 120, endMs = 200 },
  chain = { startMs = 260, endMs = 650 },
})
local overhead = defineStrike("overhead", {
  arc = 50, reach = 2.6, damage = 55, swingMs = 600,
  window = { startMs = 250, endMs = 330 },
  knockback = { speed = 9, direction = { forward = 1, up = 0.6 } },
})
local rising = defineStrike("rising", { arc = 60, swingMs = 350, window = { startMs = 90, endMs = 170 } })

local highStance = defineAttackMode("highStance", { label = "High" })
local lowStance = defineAttackMode("lowStance", {
  label = "Low",
  primary = { trigger = "press", recoveryMs = 500, steps = { rising } },
})

local blade = defineEntity({
  canonicalName = "blade",
  components = {
    weapon = {
      resolution = "melee", damage = 30, range = 2.2,
      knockback = { speed = 3 },
      primary = { trigger = "press", recoveryMs = 700, steps = { slash, slash, overhead } },
      secondary = attackMode.cycle(),
      modes = { highStance, lowStance },
      viewmodel = "models/blade/view.gltf",
      clips = {
        view = { idle = { clip = "high_idle" } },
        body = { idle = { state = "blade_high" } },
      },
    },
  },
})

local skills = defineStore("skills", {
  fury = { type = "number", default = 0, range = { 0, 1 }, perOwner = true, network = "ownerPrivate" },
})

local player = defineEntity({
  canonicalName = "player",
  components = {
    movement = MOVEMENT,
    health = HEALTH,
    inventory = { loadout = { blade }, quickMelee = fists },
    weaponSpeed = { attack = read(skills.fury):plus(1) },
  },
})

local jab = defineStrike("jab", { arc = 90, reach = 2, damage = 8 })
local slam = defineStrike("slam", { arc = 140, reach = 3, damage = 14 })

local cock = defineStance("cock", { animation = "punch_windup", holdMs = { 400, 800 } })
local crouch = defineStance("crouch", { animation = "leap_windup", holdMs = 666 })

local jabAttack = defineAttack("jabAttack", {
  strike = jab, cooldownMs = 800,
  beginningStance = cock, release = { animation = "punch_strike" },
})
local leap = defineAttack("leap", {
  strike = slam, cooldownMs = 6000, queueRange = 50, standoffDistance = 1.5,
  beginningStance = crouch, release = { animation = "leap_strike", motion = "leap", speed = 14 },
  recover = { animation = "idle", ms = 600 },
})

local brute = defineEntity({
  canonicalName = "brute",
  components = {
    health = HEALTH,
    behavior = {
      initial = "chase",
      moveSpeed = 3,
      activities = { chase = { animation = "walk", motion = "chaseTarget" } },
      transitions = {
        chase = {
          { to = cock, when = brain.targetDistance:le(2) },
          { to = crouch, when = brain.targetDistance:le(50) },
        },
        cock = { { to = jabAttack }, { to = "chase", when = brain.targetDistance:gt(2) } },
        crouch = { { to = leap }, { to = "chase", when = brain.targetDistance:le(2) } },
      },
    },
  },
})

return defineMod({
  name = "Melee", id = "melee", version = "1", stores = { skills }, entities = { blade, player, brute },
  input = {
    commands = {
      configureCommand("quick_melee", {
        label = "Melee", category = "COMBAT",
        keyboardMouse = { { input = "KeyV", activator = "press" } },
        gamepad = { { input = "right_shoulder", activator = "press" } },
      }),
      configureCommand("cycle_attack_mode_next", { gamepad = {} }),
    },
  },
})
