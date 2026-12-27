--!nocheck
-- Particle effect and surface declarations: `defineParticles`, `defineSurface`
-- and the engine's own effects, `defaultParticles`; and a reaction's throw,
-- `spawnParticles`. A handle carries its whole declaration; whatever throws an
-- effect refers to it by the handle's name.
-- Part chunk of `data_script.luau`: evaluated before it, its builders merged
-- into the returned table.
-- See: context/lib/entity_model.md §8 · context/lib/scripting.md §2

local ParticlesSdk = {}

local PARTICLES_DIAGNOSTIC =
  "defineParticles takes a name and a list of layers, as defineParticles(name, { { ... } })"
local SURFACE_DIAGNOSTIC =
  "defineSurface takes a name and a declaration, as defineSurface(name, { textures = { ... }, impact = { ... } })"
local SPAWN_DIAGNOSTIC =
  "spawnParticles takes an effect and options, as spawnParticles(effect, { at = on.emitter })"

-- A frozen copy of plain data, so no later write reaches a declared effect or
-- an engine default.
local function frozenCopy(value: any): any
  if type(value) ~= "table" then
    return value
  end
  local copy = {}
  for key, field in pairs(value) do
    copy[key] = frozenCopy(field)
  end
  return table.freeze(copy)
end

--- Declare a particle effect: 1 to 64 layers thrown together. List the handle
--- in `particles` on the returned mod manifest; name it in an `impact` block.
--- A malformed layer drops the whole effect with a warning naming its key
--- path. Copy an effect's `layers` to build another: `table.clone(layer)` is
--- writable.
function ParticlesSdk.defineParticles(name: string, layers: {ParticleLayer}): ParticlesHandle
  if type(name) ~= "string" or type(layers) ~= "table" then
    error(PARTICLES_DIAGNOSTIC, 2)
  end
  return table.freeze({ kind = "particles", name = name, layers = frozenCopy(layers) })
end

--- Declare a surface: the textures it covers and how it answers a hit. List
--- the handle in `surfaces` on the returned mod manifest. A texture belongs to
--- the surface whose entry is the longest start of its name; a mod's beats the
--- engine's at equal length.
function ParticlesSdk.defineSurface(name: string, declaration: SurfaceDeclaration): SurfaceHandle
  if type(name) ~= "string" or type(declaration) ~= "table" then
    error(SURFACE_DIAGNOSTIC, 2)
  end
  local surface = table.clone(declaration)
  surface.kind = "surface"
  surface.name = name
  return table.freeze(surface)
end

-- How a subject token is spelt on the wire. Some handles throw on a field they
-- lack, so such a one reads as no token.
local function wireOf(token: any): any
  if type(token) ~= "table" then
    return token
  end
  local ok, wire = pcall(function() return token.__wire end)
  return if ok then wire else nil
end

--- Throw `effect` once where the reaction's event happened: `at = on.emitter`,
--- which is required. A shot's `impact` event throws at each contact. A system
--- reaction: a body on its own, or a step in a sequence or array body. Without
--- `audience` it reaches whoever `playSound` would. A source that publishes no
--- emitter skips it with a warning.
function ParticlesSdk.spawnParticles(effect: ParticlesHandle, options: SpawnParticlesOptions): SystemReactionStep
  if options ~= nil and type(options) ~= "table" then
    error(SPAWN_DIAGNOSTIC, 2)
  end
  local args: { [string]: any } = { effect = effect }
  -- The engine drops a reaction with any other spelling, or with no `at`, and
  -- logs an error naming it.
  if options ~= nil and options.at ~= nil then
    local anchored = type(options.at) == "table" and wireOf(options.at) == "@emitter"
    args.at = if anchored then "@emitter" else "@invalid"
  end
  if options ~= nil and options.audience ~= nil then
    local wire = wireOf(options.audience)
    args.audience = if wire == "@activators" or wire == "@trigger" or wire == "@player" or wire == "everyone" then wire else "@invalid"
  end
  return { primitive = "spawnParticles", args = args }
end

-- The engine registers these same layers from
-- crates/foundation/src/data_descriptors/types/particles/defaults.rs; a test
-- holds the two equal.

local sparks = {
  blend = "additive", sprite = "impact/spark",
  burst = { 8, 14 }, lifetimeMs = { 140, 320 },
  direction = "reflect", spreadDegrees = 55, speed = { 5, 11 }, gravityScale = 1,
  stretchMs = 30,
  colorOverLifetime = { { 1, 0.9, 0.5 }, { 1, 0.3, 0.05 } }, emissive = 3,
}

local puff = {
  blend = "additive", sprite = "impact/dust",
  burst = { 3, 5 }, lifetimeMs = { 500, 900 },
  spreadDegrees = 50, speed = { 0.3, 1.2 }, gravityScale = -0.05, drag = 2,
  size = { 0.25, 0.4 }, sizeOverLifetime = { 0.5, 1, 1.4 }, rotationDegrees = { 0, 360 },
  color = { { 0.6, 0.57, 0.52 }, { 0.8, 0.77, 0.72 } }, opacityOverLifetime = { 0.7, 0.4, 0 },
}

local chips = {
  blend = "cutout", sprite = "impact/chip",
  burst = { 4, 7 }, lifetimeMs = { 900, 1600 },
  direction = "reflect", spreadDegrees = 45, speed = { 2, 5 }, gravityScale = 1, drag = 0.2,
  collide = { bounce = 0.3 },
  rotationDegrees = { 0, 360 }, spinDegreesPerSecond = { -540, 540 }, frames = "random",
  color = { { 0.45, 0.43, 0.4 }, { 0.75, 0.73, 0.7 } },
}

local drops = {
  blend = "cutout", sprite = "impact/blood",
  burst = { 6, 10 }, lifetimeMs = { 900, 1500 },
  spreadDegrees = 45, speed = { 1.5, 4 }, gravityScale = 1, drag = 0.3,
  collide = "stick",
  rotationDegrees = { 0, 360 }, frames = "random",
  color = { { 0.32, 0.01, 0.01 }, { 0.6, 0.04, 0.03 } },
}

local spray = {
  blend = "cutout", sprite = "impact/blood",
  burst = { 5, 9 }, lifetimeMs = { 250, 450 },
  direction = "shot", spreadDegrees = 25, speed = { 3, 7 }, gravityScale = 1, drag = 1,
  size = { 0.04, 0.08 }, stretchMs = 25, frames = "random",
  color = { { 0.32, 0.01, 0.01 }, { 0.6, 0.04, 0.03 } },
}

--- The engine's own effects, which every mod has and none lists. Refer to one,
--- or copy its `layers` into an effect of your own; the art is grey and takes
--- its hue from `color`.
ParticlesSdk.defaultParticles = table.freeze({
  sparks = ParticlesSdk.defineParticles("@postretro.sparks", { sparks }),
  dust = ParticlesSdk.defineParticles("@postretro.dust", { puff }),
  chips = ParticlesSdk.defineParticles("@postretro.chips", { chips, puff }),
  blood = ParticlesSdk.defineParticles("@postretro.blood", { drops, spray }),
})

return {
  builders = ParticlesSdk,
}
