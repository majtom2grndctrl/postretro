--!strict
-- Luau twin of ../e16-melee.ts: strikes, a melee weapon and attack speed, with
-- the types they are declared as. An engine test loads it as a mod.

local Postretro = require("postretro")
local activation, attackMode, defineStrike = Postretro.activation, Postretro.attackMode, Postretro.defineStrike

local steel = Postretro.defineDamageType("steel", { health = 1 })

-- Luau passes a strike's name. Only `arc` is required.
local plain: Strike = defineStrike("plain", { arc = 100 })
local slash: Strike = defineStrike("slash", {
  arc = 100,
  swingMs = 400,
  window = { startMs = 120, endMs = 200 },
  chain = { startMs = 260, endMs = 650 },
})
local push: KnockbackDescriptor = { speed = 9, direction = { forward = 1, up = 0.6 } }
local overhead: Strike = defineStrike("overhead", {
  arc = 50,
  reach = 2.6,
  damage = 55,
  damageType = steel,
  swingMs = 600,
  window = { startMs = 250, endMs = 330 },
  knockback = push,
  scale = { damage = activation.charge:times(5):plus(1), range = 1.5, knockbackSpeed = 0, resourceCost = 2 },
})

-- One handle stands in many places: twice in a combo, and in two weapons.
local combo: WeaponActivationDescriptor = { trigger = "press", recoveryMs = 700, steps = { slash, slash, overhead } }
local highStance = Postretro.defineAttackMode("highStance", { label = "High", rangeScale = 1.2, damageType = steel })
-- A mode may hold the weapon in a pose of its own, in the shapes `clips` takes.
local lowPose: AttackModeClips = {
  view = { idle = { clip = "low_idle", crossfadeMs = 120 } },
  body = { idle = { state = "blade_low" } },
}
local lowStance = Postretro.defineAttackMode("lowStance", {
  label = "Low",
  primary = { trigger = "press", recoveryMs = 500, steps = { plain } },
  clips = lowPose,
})
local blade = Postretro.defineEntity({
  canonicalName = "blade",
  components = {
    weapon = {
      resolution = "melee",
      damage = 30,
      range = 2.2,
      knockback = { speed = 3 },
      primary = combo,
      secondary = attackMode.cycle(),
      modes = { highStance, lowStance },
    },
  },
})

-- Attack speed sits beside the other weapon speeds.
local skills = Postretro.defineStore("skills", {
  fury = { type = "number", default = 0, range = { 0, 1 }, perOwner = true, network = "ownerPrivate" },
})
local speed: WeaponSpeedDescriptor = { attack = Postretro.read(skills.fury):plus(1) }
local club = Postretro.defineEntity({
  canonicalName = "club",
  components = {
    weapon = {
      resolution = "melee",
      damage = 12,
      range = 1.8,
      primary = { trigger = "hold", recoveryMs = 300, steps = { slash } },
    },
  },
})
-- A weapon names a quick melee of its own, in force while it is in hand. Its
-- wind-up takes the entries that `clips` takes.
local windUp: ActivationCharge = {
  minMs = 100,
  fullMs = 800,
  view = { clip = "windup", crossfadeMs = 60, events = { full = { sound = "sfx/hum", emits = "shiver" } } },
  body = { state = "windup", events = { full = { sound = "sfx/hum" } } },
}
local rifle = Postretro.defineEntity({
  canonicalName = "rifle",
  components = {
    weapon = {
      resolution = "hitscan",
      damage = 10,
      range = 90,
      viewmodel = "models/rifle/view.gltf",
      primary = { trigger = "press", recoveryMs = 900, charge = windUp, steps = { activation.shot() } },
      quickMelee = club,
    },
  },
})
local relic = Postretro.defineEntity({
  canonicalName = "relic",
  components = {
    weapon = { resolution = "melee", damage = 5, range = 1, primary = combo, quickMelee = false },
  },
})
local movement: PlayerMovementDescriptor = {
  capsule = { radius = 0.4, halfHeight = 0.8, eyeHeight = 0.5 },
  ground = { speed = { walk = 7, run = 11, crouch = 3 }, accel = 10, stepHeight = 0.3 },
  air = { forwardSteer = 0, accel = 0.7, maxControlSpeed = 0.5, bunnyHop = false, jumps = 0, jumpVelocity = 5.5, jumpCeiling = 0 },
  fall = { terminalVelocity = 40 },
}
-- Quick melee swings a weapon handle, the SDK's `fists` among them, or nothing.
local clubs: InventoryDescriptor = { loadout = { blade }, quickMelee = club }
local none: InventoryDescriptor = { loadout = { blade }, quickMelee = false }
local punches: InventoryDescriptor = { loadout = { blade }, quickMelee = Postretro.fists }
local player = Postretro.defineEntity({
  canonicalName = "player",
  components = {
    movement = movement,
    inventory = clubs,
    weaponSpeed = speed,
  },
})
-- Two more players differ only in what quick melee swings.
local medic = Postretro.defineEntity({
  canonicalName = "medic",
  components = { movement = movement, inventory = none },
})
local boxer = Postretro.defineEntity({
  canonicalName = "boxer",
  components = { movement = movement, inventory = punches },
})

-- An enemy swings its own strike, or a melee weapon it carries.
local claw: Strike = defineStrike("claw", { arc = 90, reach = 2, damage = 8 })
local jab: Attack = Postretro.defineAttack("jab", { strike = claw, cooldownMs = 0 })
local cut: Attack = Postretro.defineAttack("cut", { weapon = blade, mode = lowStance, queueRange = 4 })
-- `at` names one clip event or a list of them, on a release and on an action.
local ready: Stance = Postretro.defineStance("ready", { animation = "idle" })
local flurry: Attack = Postretro.defineAttack("flurry", {
  strike = claw,
  cooldownMs = 800,
  beginningStance = ready,
  release = { animation = "flurry", at = { "hit", "hit_2" } },
})
local jabs: ActionVerb = { attack = jab, at = { "hit", "hit_2" } }
local brute = Postretro.defineEntity({
  canonicalName = "brute",
  components = {
    mesh = { model = "models/brute.gltf", mounts = { { item = blade, attachments = { hand_r = "models/blade.gltf" } } } },
    behavior = {
      initial = "idle",
      moveSpeed = 3,
      attacks = { jab, cut, flurry },
      activities = {
        idle = { animation = "idle", action = { attack = jab } },
        jabs = { animation = "jabs", action = jabs },
      },
      transitions = { idle = { { to = ready } }, ready = { { to = flurry }, { to = "idle" } } },
    },
  },
})

return Postretro.defineMod({
  name = "Melee",
  id = "melee",
  version = "1",
  damageTypes = { steel },
  stores = { skills },
  entities = { blade, club, rifle, relic, player, medic, boxer, brute },
})
