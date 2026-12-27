--!strict
-- Hand-authored twin of equipment-surface.ts; the same props.
local P = require("postretro")
local ballistic = require("./scripts/damage-types.luau").ballistic
local Defenses = require("./scripts/defenses.luau")
local M = {}

M.equipmentBurst = P.defineAttackMode("equipmentBurst", {
  label = "BURST",
  rangeScale = 0.6,
  primary = {
    trigger = "press", recoveryMs = 1000,
    steps = { P.activation.shot(), P.activation.wait(120), P.activation.shot(), P.activation.wait(120), P.activation.shot() },
  },
})
M.equipmentLong = P.defineAttackMode("equipmentLong", { label = "LONG" })

M.equipmentSurfaceRifle = P.defineEntity({
  canonicalName = "equipment_surface_rifle",
  components = {
    weapon = {
      damage = 10, damageType = ballistic, range = 20, resolution = "projectile", lowerMs = 350, raiseMs = 180,
      primary = { trigger = "press", recoveryMs = 750, steps = { P.activation.shot() } },
      projectile = {
        speed = 20, radius = 0.15, lifetimeMs = 2000,
        visual = { body = { kind = "sprite", sprite = "projectiles/plasma_blue_diamond.png", size = 0.55, emissive = 2.5 } },
      },
      modes = { M.equipmentBurst, M.equipmentLong }, defaultMode = M.equipmentBurst,
    },
  },
})
M.equipmentSurfacePlasma = P.defineEntity({
  canonicalName = "equipment_surface_plasma",
  components = {
    weapon = {
      damage = 14, damageType = ballistic, range = 30, resolution = "projectile", lowerMs = 350, raiseMs = 180,
      primary = { trigger = "press", recoveryMs = 500, steps = { P.activation.shot() } },
      projectile = {
        speed = 25, radius = 0.15, lifetimeMs = 2000,
        visual = { body = { kind = "sprite", sprite = "projectiles/plasma_blue_diamond.png", size = 0.75, emissive = 3 } },
      },
    },
  },
})

M.visor = P.defineGear("visor")
M.rifleKit = P.defineEquipment("rifleKit", { weapons = { M.equipmentSurfaceRifle } })
M.plasmaKit = P.defineEquipment("plasmaKit", {
  weapons = { M.equipmentSurfacePlasma, M.equipmentSurfaceRifle },
  wield = M.equipmentSurfacePlasma,
  gear = { M.visor },
  layers = { { layer = Defenses.armor, capacity = 40 } },
})
-- Explicitly selectable but never randomly drawn by this archetype.
M.disarmedKit = P.defineEquipment("disarmedKit", { weapons = {} })

local equipmentShoot = P.defineAttack("equipmentShoot", {
  weapon = M.equipmentSurfaceRifle, mode = M.equipmentBurst,
})
local equipmentSnipe = P.defineAttack("equipmentSnipe", {
  weapon = M.equipmentSurfaceRifle, mode = M.equipmentLong,
})
local equipmentBolt = P.defineAttack("equipmentBolt", {
  weapon = M.equipmentSurfacePlasma,
})
local equipmentJabStrike = P.defineStrike("equipmentJabStrike", { arc = 90, reach = 2, damage = 5 })
local equipmentJab = P.defineAttack("equipmentJab", {
  strike = equipmentJabStrike, standoffDistance = 1.5, cooldownMs = 700,
})

local noTarget = P.brain.hasTarget["not"](P.brain.hasTarget)
local carriesPlasma = P.carries(M.equipmentSurfacePlasma)
local carriesRifle = P.carries(M.equipmentSurfaceRifle)
local wieldsRifle = P.wields(M.equipmentSurfaceRifle)
local closePlasma = carriesPlasma["and"](carriesPlasma, P.brain.hasTarget)
closePlasma = closePlasma["and"](closePlasma, P.brain.targetDistance:lt(6))
local drawRifle = P.brain.hasTarget["and"](P.brain.hasTarget, carriesRifle)
drawRifle = drawRifle["and"](drawRifle, wieldsRifle["not"](wieldsRifle))
drawRifle = drawRifle["and"](drawRifle, P.brain.targetDistance:gt(12))
local farTarget = P.brain.hasTarget["and"](P.brain.hasTarget, P.brain.targetDistance:gt(12))

M.equipmentSurfaceGrunt = P.defineEntity({
  canonicalName = "equipment_surface_grunt",
  components = {
    faction = "rifle.troopers",
    health = {
      max = 100, layers = { { layer = Defenses.armor, capacity = 0 } },
      hitbox = { halfExtents = { 0.27, 0.91, 0.27 }, offset = { 0, 0.91, 0 } },
    },
    mesh = {
      model = "models/limitator/model.gltf",
      mounts = {
        {
          item = M.equipmentSurfaceRifle,
          attachments = { hand_r = "models/ar_4/limitator.gltf" },
          holstered = { spine_upper = "models/ar_4/limitator_back.gltf" },
        },
        { item = M.equipmentSurfacePlasma, attachments = { hand_r = "models/ar_4/limitator.gltf" } },
        { item = M.visor, attachments = { head = "models/visor/limitator.gltf" } },
      },
      animations = {
        idle = { clip = "idle", loop = true },
        walk = { clip = "walk_forward", loop = true, travelSpeed = 1.5 },
        shoot = { clip = "firing_rifle", loop = true, crossfadeMs = 80 },
        draw_rifle = { clip = "reloading", loop = false, crossfadeMs = 150 },
      },
      defaultState = "idle",
    },
    equipment = { { set = M.rifleKit, weight = 3 }, { set = M.plasmaKit }, { set = M.disarmedKit, weight = 0 } },
    behavior = {
      initial = "idle", moveSpeed = 3, engagementRadius = 1.5,
      candidateFilter = P.candidate.died["not"](P.candidate.died),
      activities = {
        idle = { animation = "idle", motion = "hold" },
        kite = { animation = "walk", motion = "strafe" },
        shoot = { animation = "shoot", motion = "chaseTarget", action = { attack = equipmentShoot } },
        snipe = { animation = "shoot", motion = "hold", action = { attack = equipmentSnipe } },
        bolt = { animation = "shoot", motion = "hold", action = { attack = equipmentBolt } },
        drawRifle = { animation = "draw_rifle", motion = "hold", action = { wield = M.equipmentSurfaceRifle, at = "swap" } },
        unarmed = { animation = "walk", motion = "chaseTarget" },
        jab = { animation = "shoot", motion = "hold", action = { attack = equipmentJab } },
      },
      transitions = {
        ["*"] = { { to = "idle", when = noTarget }, { to = "idle", when = P.brain.targetDied } },
        idle = {
          { to = "kite", when = closePlasma },
          { to = "drawRifle", when = drawRifle },
          { to = "snipe", when = farTarget },
          { to = "shoot", when = P.brain.hasTarget },
          { to = "bolt", when = P.brain.hasTarget },
          { to = "unarmed", when = P.brain.hasTarget },
        },
        kite = {
          { to = "idle", when = carriesPlasma["not"](carriesPlasma) },
          { to = "bolt", when = P.brain.timeInActivityMs:gt(1500) },
          { to = "idle", when = P.brain.timeInActivityMs:gt(1500) },
        },
        drawRifle = { { to = "snipe", when = wieldsRifle } },
        shoot = { { to = "idle", when = P.brain.timeInActivityMs:ge(1200) } },
        snipe = { { to = "idle", when = P.brain.timeInActivityMs:ge(900) } },
        bolt = { { to = "idle", when = P.brain.timeInActivityMs:ge(500) } },
        unarmed = {
          { to = "jab", when = P.brain.targetDistance:le(2) },
          { to = "idle", when = P.brain.timeInActivityMs:ge(1000) },
        },
        jab = { { to = "idle", when = P.brain.timeInActivityMs:ge(700) } },
      },
    },
  },
})

-- The same grunt with quicker hands: `switch` speeds the draw clip and its `swap`
-- mark together, so the rifle is in hand in half the time.
local quickdrawComponents = table.clone(M.equipmentSurfaceGrunt.components)
quickdrawComponents.weaponSpeed = { switch = 2 }
local quickdraw = table.clone(M.equipmentSurfaceGrunt)
quickdraw.canonicalName = "equipment_surface_quickdraw"
quickdraw.components = quickdrawComponents
M.equipmentSurfaceQuickdraw = P.defineEntity(quickdraw)

-- Every NPC that spawns with the plasma kit.
M.equipmentSurfaceReactions = {
  P.defineReaction("equipment.disarm", P.npcs({ tag = "plasma_squad" }):equip(M.disarmedKit)),
  P.defineReaction("equipment.rearm", P.npcs({ tag = "plasma_squad" }):equip(M.plasmaKit)),
  -- `wield` skips an NPC that does not carry the weapon, so equip the kit first:
  -- the switch then draws the rifle for a disarmed squad too. An armed one keeps
  -- the gun in hand through the equip.
  P.defineReaction("equipment.sling", {
    P.npcs({ tag = "plasma_squad" }):equip(M.plasmaKit),
    P.npcs({ tag = "plasma_squad" }):wield(M.equipmentSurfaceRifle),
  }),
}
M.equipmentSurfaceEntities = {
  M.equipmentSurfaceRifle, M.equipmentSurfacePlasma, M.equipmentSurfaceGrunt, M.equipmentSurfaceQuickdraw,
}
return M
