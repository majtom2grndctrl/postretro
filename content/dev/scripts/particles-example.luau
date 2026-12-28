-- Luau twin of particles-example.ts: the worked example of docs/particles.md as
-- one standalone mod manifest. `startup::particles_surface_tests` checks both
-- produce the same manifest and throws every effect. The impact event is named,
-- because Luau has no binding-name sugar. No mod or map loads this file.

local Postretro = require("postretro")
local activation = Postretro.activation
local defaultParticles = Postretro.defaultParticles

local robotHit = Postretro.defineParticles("robotHit", {
  {
    blend = "cutout", sprite = "bolt_scrap",
    burst = { 4, 7 }, lifetimeMs = { 900, 1600 },
    speed = { 3, 7 }, direction = "reflect", spreadDegrees = 35, -- half-angle, as a weapon's; 180 is every way
    gravityScale = 1, drag = 0.2,
    collide = { bounce = 0.4 }, -- or "die" | "stick"
    rotationDegrees = { 0, 360 }, spinDegreesPerSecond = { -540, 540 }, frames = "random",
  },
  {
    blend = "additive", sprite = "spark",
    burst = 12, lifetimeMs = { 120, 260 },
    speed = { 6, 12 }, spreadDegrees = 60, gravityScale = 1,
    stretchMs = 30, -- drawn this much travel long
    colorOverLifetime = { { 1, 0.9, 0.5 }, { 1, 0.3, 0.05 } }, emissive = 3,
  },
})

local ventSmoke = Postretro.defineParticles("ventSmoke", {
  {
    blend = "additive", sprite = "smoke_puff",
    rate = 6, lifetimeMs = 3000,
    spawnArea = { box = { 1.2, 0, 0.4 } }, -- metres, side to side; or { radius = 0.5 }
    speed = 0.5, spreadDegrees = 12, gravityScale = -0.2, drag = 0.5,
    rotationDegrees = { 0, 360 },
    size = 1, sizeOverLifetime = { 0.3, 1.5 }, -- metres, then multiples of it; no size keeps the art's own
    opacityOverLifetime = { 0, 0.8, 0.6, 0 },
    scatterBias = 70,
  },
})

local rocketSmoke = Postretro.defineParticles("rocketSmoke", {
  { -- leaves by the back of the rocket
    blend = "additive", sprite = "smoke_puff", rate = 60, lifetimeMs = 1750,
    speed = 0.9, spreadDegrees = 100, drag = 1, rotationDegrees = { 0, 360 },
    size = 2.5, sizeOverLifetime = { 0.13, 0.64, 0.8, 0.9, 1 }, opacityOverLifetime = { 0.9, 0.3, 0 },
    inheritVelocity = 0, -- the default; 0.5 passes on half the source's speed
  },
})

local rocketBlast = Postretro.defineParticles("rocketBlast", {
  {
    blend = "additive", sprite = "fire_puff", burst = 14, lifetimeMs = { 180, 320 },
    spawnArea = { radius = 0.6 }, speed = { 2, 6 }, spreadDegrees = 180, size = { 0.8, 1.6 },
    emissive = 4, emissiveOverLifetime = { 1, 0.4, 0 },
    frames = "overLifetime", -- the default, once through; or "random", or { fps = 12 }
  },
  { -- smoke follows the fire, for half a second
    blend = "additive", sprite = "smoke_puff", delayMs = 120, rate = 40, durationMs = 500,
    lifetimeMs = { 1200, 2200 }, spawnArea = { radius = 1 }, speed = { 0.5, 1.5 },
    direction = "up", spreadDegrees = 50, size = { 1, 2 }, color = { { 0.5, 0.5, 0.5 }, { 0.9, 0.85, 0.8 } },
  },
  {
    blend = "cutout", sprite = "molten_drop", burst = { 10, 16 }, lifetimeMs = { 900, 1800 },
    speed = { 5, 11 }, spreadDegrees = 70, gravityScale = 1, collide = "stick",
    emissive = 2, emissiveOverLifetime = { 1, 0 }, -- cools and stays in view
  },
})

-- Anyone's layers can be copied and changed. They are frozen, and a clone is not.
local alienLayers = {}
for index, layer in defaultParticles.blood.layers do
  local copy = table.clone(layer)
  copy.color = { 0.3, 1, 0.2 }
  alienLayers[index] = copy
end
local alienBlood = Postretro.defineParticles("alienBlood", alienLayers)

local plasma = Postretro.defineDamageType("plasma", { health = 1.5 })

local metal = Postretro.defineSurface("metal", {
  textures = { "metal", "Metal-Panel" }, -- how a texture's name starts; the longest match wins
  impact = {
    particles = defaultParticles.sparks, -- any hit; `false` throws nothing
    byDamageType = { plasma = { particles = robotHit } }, -- keyed as `resist` is
  },
})

local robot = Postretro.defineEntity({
  canonicalName = "robot",
  components = {
    health = { max = 60, impact = { particles = robotHit } },
    emitter = { particles = ventSmoke },
  },
})

local alien = Postretro.defineEntity({
  canonicalName = "alien",
  components = { health = { max = 40, impact = { particles = alienBlood } } },
})

local plasmaRocket = Postretro.defineEntity({
  canonicalName = "plasma_rocket",
  components = {
    weapon = {
      resolution = "projectile", damage = 36, damageType = plasma, range = 128,
      primary = { trigger = "press", recoveryMs = 750, steps = { activation.shot() } },
      projectile = {
        speed = 30, radius = 0.25, lifetimeMs = 4000,
        visual = { body = { kind = "model", model = "models/rocket.gltf" }, trail = rocketSmoke },
      },
      splash = { radius = 5 },
      impact = { particles = { add = rocketBlast } }, -- or { replace = rocketBlast }
    },
  },
})

-- Overkill bursts the body.
local overkill = Postretro.defineImpactEvent("overkill", { tag = "robot" }, function(impact)
  local target = impact.target
  return {
    { when = target.healthAfter:le(-40), ["do"] = { target:spawnParticles(robotHit), target:despawn() } },
  }
end)

return Postretro.defineMod({
  id = "example", name = "Example", version = "1.0.0",
  entities = { robot, alien, plasmaRocket },
  events = { overkill },
  damageTypes = { plasma },
  particles = { robotHit, ventSmoke, rocketSmoke, rocketBlast, alienBlood },
  surfaces = { metal },
  impact = { -- each key is optional; an omitted one keeps the engine's
    surface = { particles = defaultParticles.dust }, -- a texture no surface claims
    body = { particles = defaultParticles.blood }, -- a body that names none
  },
  render = { particles = { pixelsPerMeter = 32 } },
})