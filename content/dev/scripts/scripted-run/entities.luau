--!strict
local Postretro = require("postretro")
local Variant = require("./scripts/scripted-run/variant.luau")
local Weapons = require("./scripts/scripted-run/weapons.luau")

local M = {}

local MODELS = "models/scripted-run/"
local LIFE_STATES = { initial = "alive", states = { alive = {}, dead = { body = "corpse" } } }

local function hold(animation)
  return {
    initial = "wait",
    moveSpeed = 1,
    activities = { wait = { animation = animation, motion = "hold" } },
    transitions = {},
  }
end

local MOVEMENT = {
  capsule = { radius = 0.2, halfHeight = 0.8, eyeHeight = 0.5 },
  ground = { speed = { walk = 3.0, run = 3.0, crouch = 1.0 }, accel = 30.0, stepHeight = 0.3 },
  air = { forwardSteer = 0.5, accel = 10, maxControlSpeed = 2, bunnyHop = true, jumps = 0, jumpVelocity = 5, jumpCeiling = 0.0 },
  fall = { terminalVelocity = 40.0 },
}
local PLAYER_HEALTH = { max = 100, hitbox = { halfExtents = { 0.2, 1.0, 0.2 } } }

local player = Postretro.defineEntity({
  canonicalName = "player",
  components = { movement = MOVEMENT, health = PLAYER_HEALTH, inventory = { loadout = { Weapons.rifle } } },
})

-- For captures of the player's own view.
local viewer = Postretro.defineEntity({
  canonicalName = "viewer",
  components = {
    movement = MOVEMENT,
    health = PLAYER_HEALTH,
    inventory = if Variant.playerArmed
      then { loadout = { if Variant.weaponClips then Weapons.clipGun else Weapons.heldGun } }
      else nil,
    arms = if Variant.weaponClips then { model = MODELS .. "arms.gltf" } else nil,
  },
})

local rocketeer = Postretro.defineEntity({
  canonicalName = "rocketeer",
  components = { movement = MOVEMENT, health = PLAYER_HEALTH, inventory = { loadout = { Weapons.launcher } } },
})

local croucher = Postretro.defineEntity({
  canonicalName = "croucher",
  components = {
    movement = {
      capsule = MOVEMENT.capsule,
      ground = MOVEMENT.ground,
      air = MOVEMENT.air,
      fall = MOVEMENT.fall,
      crouch = { halfHeight = 0.4, eyeHeight = 0.3, transitionRate = 8 },
    },
    health = PLAYER_HEALTH,
  },
})

-- Crosses 32 m, the most a level streams ahead of a player, in under a second.
local runner = Postretro.defineEntity({
  canonicalName = "runner",
  components = {
    movement = {
      capsule = MOVEMENT.capsule,
      ground = { speed = { walk = 50.0, run = 50.0, crouch = 1.0 }, accel = 600.0, stepHeight = 0.3 },
      air = MOVEMENT.air,
      fall = MOVEMENT.fall,
    },
    health = PLAYER_HEALTH,
    inventory = { loadout = { Weapons.rifle } },
  },
})

-- Its own view never draws this body; its lights do.
local shadowPlayer = Postretro.defineEntity({
  canonicalName = "shadow_player",
  components = {
    movement = MOVEMENT,
    health = PLAYER_HEALTH,
    inventory = if Variant.playerArmed then { loadout = { Weapons.slab } } else nil,
    mesh = {
      model = MODELS .. "player-body.gltf",
      shadowOnly = true,
      animations = { idle = { clip = "stand", loop = true } },
      defaultState = "idle",
      mounts = { { item = Weapons.slab, attachments = { hand = MODELS .. "slab.gltf" } } },
    },
  },
})

-- A light only a spawner can add to a running level.
local lantern = Postretro.defineEntity({
  canonicalName = "lantern",
  components = {
    light = { color = { 0, 1, 0 }, intensity = 4, range = 2, is_dynamic = true },
    health = { max = 1, hitbox = { halfExtents = { 0.1, 0.1, 0.1 } } },
    behavior = hold("hold"),
    lifeStates = LIFE_STATES,
  },
})

local function actor(name, ghost, animations, behavior, model)
  return Postretro.defineEntity({
    canonicalName = name,
    ghost = ghost,
    components = {
      health = { max = 1, hitbox = { halfExtents = { 0.3, 0.5, 0.3 }, offset = { 0, 0.5, 0 } } },
      behavior = behavior,
      lifeStates = LIFE_STATES,
      mesh = { model = MODELS .. (model or "actor.gltf"), animations = animations, defaultState = "hold" },
    },
  })
end

local HOLD = { clip = "hold", loop = true }
local SWING = { clip = "swing", loop = true, crossfadeMs = 0 }

local fuse = actor("fuse", false, { hold = HOLD }, hold("hold"))
local statue = actor("statue", true, { hold = HOLD }, hold("hold"))
local swinger = actor("swinger", false, { hold = SWING }, hold("hold"))
local mast = actor("mast", false, { hold = SWING }, hold("hold"), "mast.gltf")
-- Half a second at rest in one state, then on to the other for good.
local changer = actor("changer", false, { hold = HOLD, swing = SWING }, {
  initial = "wait",
  moveSpeed = 1,
  activities = {
    wait = { animation = "hold", motion = "hold" },
    act = { animation = "swing", motion = "hold" },
  },
  transitions = { wait = { { to = "act", when = Postretro.brain.timeInActivityMs:ge(500) } } },
})

-- Walks to and fro across 5 m, its paddle held up, whether or not a player sees it.
local walker = actor("walker", false, { hold = HOLD }, {
  initial = "walk",
  moveSpeed = 4,
  alwaysActive = true,
  activities = { walk = { animation = "hold", motion = "patrol" } },
  transitions = {},
  patrol = { points = { { 5, 0 }, { 0, 0 } }, mode = "pingPong" },
})

-- The next two swing the mast's great paddle, seen by a player or not.
local pacer = actor("pacer", false, { hold = SWING }, {
  initial = "walk",
  moveSpeed = 4,
  alwaysActive = true,
  activities = { walk = { animation = "hold", motion = "patrol" } },
  transitions = {},
  patrol = { points = { { 5, 0 }, { 0, 0 } }, mode = "pingPong" },
}, "mast.gltf")
-- At rest for 0.3 s, then swinging, at first at once and 0.15 s later from the
-- clip's start again. That second change fades, and ends between two ticks.
local switcher = actor("switcher", false, {
  hold = HOLD,
  swing = SWING,
  again = { clip = "swing", loop = true, crossfadeMs = 90 },
}, {
  initial = "wait",
  moveSpeed = 1,
  alwaysActive = true,
  activities = {
    wait = { animation = "hold", motion = "hold" },
    act = { animation = "swing", motion = "hold" },
    again = { animation = "again", motion = "hold" },
  },
  transitions = {
    wait = { { to = "act", when = Postretro.brain.timeInActivityMs:ge(300) } },
    act = { { to = "again", when = Postretro.brain.timeInActivityMs:ge(150) } },
  },
}, "mast.gltf")

-- Only reactions turn its paddle, from state to state, each fade a second long.
local function turned(clip)
  return { clip = clip, loop = true, crossfadeMs = 1000, interrupt = "smooth" }
end
local turner = Postretro.defineEntity({
  canonicalName = "turner",
  components = {
    mesh = {
      model = MODELS .. "actor.gltf",
      animations = { hold = HOLD, near = turned("right"), across = turned("left"), up = turned("hold") },
      defaultState = "hold",
    },
  },
})

local guard = Postretro.defineEntity({
  canonicalName = "guard",
  components = {
    health = { max = 1, hitbox = { halfExtents = { 0.3, 0.5, 0.3 }, offset = { 0, 0.5, 0 } } },
    behavior = hold("hold"),
    lifeStates = LIFE_STATES,
    equipment = { { set = Weapons.redKit }, { set = Weapons.blueKit, weight = 0 } },
    mesh = {
      model = MODELS .. "actor.gltf",
      animations = { hold = HOLD },
      defaultState = "hold",
      mounts = {
        { item = Weapons.redGun, attachments = { hand = MODELS .. "red-weapon.gltf" } },
        { item = Weapons.blueGun, attachments = { hand = MODELS .. "blue-weapon.gltf" } },
      },
    },
  },
})

-- Both look alike on every machine: no pixel grid, no turning.
local green = Postretro.defineParticles("scripted_run_green", { {
  blend = "additive", sprite = "scripted_run_green", pixelLook = false,
  rate = 30, lifetimeMs = 1000,
  spreadDegrees = 17, speed = 1, gravityScale = -0.2, drag = 0.8,
  size = 0.3, sizeOverLifetime = { 1, 5 }, opacityOverLifetime = { 0, 0.8, 0.6, 0 },
} })
-- Forty particles at once, gone after twelve ticks. They are fast enough that
-- some pixel changes in a seventh of a tick.
local blue = Postretro.defineParticles("scripted_run_blue", { {
  blend = "additive", sprite = "scripted_run_blue", pixelLook = false,
  burst = 40, lifetimeMs = 200,
  spreadDegrees = 172, speed = 2,
  size = 0.3,
} })
local rising = Postretro.defineParticles("scripted_run_rising", { {
  blend = "additive", sprite = "scripted_run_blue", pixelLook = false,
  burst = 1, lifetimeMs = 2000, speed = 3, size = 0.3,
} })
local parting = Postretro.defineParticles("scripted_run_parting", { {
  blend = "additive", sprite = "scripted_run_blue", pixelLook = false,
  burst = 12, lifetimeMs = 2000, spreadDegrees = 57, speed = 1.5, size = 0.15,
} })
-- More at once than one tick has casts for. Those that keep their collision stay
-- on the walls, and the rest go through them.
local crowding = Postretro.defineParticles("scripted_run_crowding", { {
  blend = "additive", sprite = "scripted_run_blue", pixelLook = false,
  burst = 1000, lifetimeMs = 4000, spreadDegrees = 180, speed = { 3, 5 },
  size = 0.06, emissive = 1, collide = "stick",
} })
M.particles = { green, blue, rising, parting, crowding }

local burst = Postretro.defineEntity({
  canonicalName = "burst",
  components = { emitter = { particles = blue } },
})

-- One particle, rising evenly.
local riser = Postretro.defineEntity({
  canonicalName = "riser",
  components = { emitter = { particles = rising } },
})

local crowd = Postretro.defineEntity({
  canonicalName = "crowd",
  components = { emitter = { particles = crowding } },
})

-- A few particles at once, rising and drawing apart.
local sparks = Postretro.defineEntity({
  canonicalName = "sparks",
  components = { emitter = { particles = parting } },
})

-- A full ghost is opaque and shows its member's own colour at 0.8, under the
-- capture's highlight knee, so a pixel's linear value is the ghost's opacity.
M.plainGhost = Postretro.defineGhostStyle({ name = "plain", opacity = 1, saturation = 1, tint = { 0.8, 0.8, 0.8 } })

M.halfGhost = Postretro.defineGhostStyle({ name = "half", opacity = 0.5, saturation = 1 })

-- Reflects at every angle and hides its bed.
M.mirror = Postretro.defineFluid({
  name = "mirror", viscosity = 2, viewTint = { 0, 0, 0, 0.5 }, muffle = 0, surfaceOpacity = 1, surfaceReflectivity = 50,
})

-- Clear but for its depth fog, which is red. Its surface reflects nothing.
M.murk = Postretro.defineFluid({
  name = "murk", viscosity = 2, viewTint = { 0, 0, 0, 0.5 }, muffle = 0, surfaceOpacity = 0, fogDistance = 1, fogColor = { 1, 0, 0 },
})

M.all = {
  Weapons.rifle, Weapons.slab, Weapons.redGun, Weapons.blueGun, Weapons.heldGun, Weapons.clipGun,
  Weapons.launcher, Weapons.trapLauncher, Weapons.flareLauncher,
  player, shadowPlayer, viewer, rocketeer, croucher, runner, fuse, lantern, statue, swinger, mast, changer, turner, walker,
  guard, burst, riser, pacer, switcher, sparks,
  crowd,
}

return M
