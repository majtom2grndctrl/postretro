--!strict
-- Pure material-glow builders. Rust validates every value and names its path.
-- See: context/lib/scripting.md §7
local glowShapes = __postretroGlowShapes
local pulseSamples = glowShapes.pulseSamples
local flickerSamples = glowShapes.flickerSamples

--- `glow.pulse` options. The engine rejects unknown keys.
export type PulseGlowOptions = {
  --- Lowest strength, multiplying the material's `extras.emissive`. Finite, at least 0.
  min: number,
  --- Highest strength, multiplying the material's `extras.emissive`. Finite, at least 0.
  max: number,
  --- Milliseconds one full rise and fall takes. Finite, above 0.
  periodMs: number,
  --- Linear `{ r, g, b }` multiplied into the material's own glow colour, each channel in [0, 1]. Defaults to white, which leaves it unchanged.
  color: {number}?,
}

--- `glow.flicker` options. The engine rejects unknown keys.
export type FlickerGlowOptions = {
  --- Lowest strength, multiplying the material's `extras.emissive`. Finite, at least 0.
  min: number,
  --- Highest strength, multiplying the material's `extras.emissive`. Finite, at least 0.
  max: number,
  --- Runs of the 8-step pattern per second. Finite, above 0. On a bright material, a swing from 0 to 1 at `rate` 1 already moves faster than the flash limiter allows, and the instant jump where the pattern restarts can be softened at any `rate`.
  rate: number,
  --- Linear `{ r, g, b }` multiplied into the material's own glow colour, each channel in [0, 1]. Defaults to white, which leaves it unchanged.
  color: {number}?,
}

--- Builders for what a model's glowing materials do.
export type GlowBuilders = {
  --- Hold one strength. Strength 0 keeps the material dark; declaring no glow leaves it as authored. Legal wherever a glow is.
  steady: (options: GlowLevel) -> Glow,
  --- Swell smoothly between `min` and `max`, looping. Legal wherever a glow is.
  pulse: (options: PulseGlowOptions) -> Glow,
  --- Stutter irregularly between `min` and `max`, looping. On a bright material, a swing from 0 to 1 at `rate` 1 already moves faster than the flash limiter allows, and the instant jump where the pattern restarts can be softened at any `rate`. Legal wherever a glow is.
  flicker: (options: FlickerGlowOptions) -> Glow,
  --- Run through authored strengths, blending between neighbours. Legal wherever a glow is.
  curve: (options: CurveGlow) -> Glow,
  --- Follow the weapon's heat from `cold` to `hot`. Legal only on `weapon.glow`, and only with a `heat` resource, or with `visualHeat` on a weapon without one.
  byHeat: (options: HeatGlow) -> UnchargedGlow,
  --- Follow the held charge from `idle`, a level or any other weapon glow, to `full`. Legal only on `weapon.glow`, and only when a lane of the weapon or of one of its modes has `charge`.
  byCharge: (options: ChargeGlow) -> WeaponGlow,
  --- Follow the weapon's magazine, or its carried resource count when magazineless, from `empty` to `full`. Legal only on `weapon.glow`, and only with an `ammo` block.
  byAmmo: (options: AmmoGlow) -> UnchargedGlow,
}

-- The builder writes these fields, so an authored one is refused rather than
-- overwritten. `level` points the error at the author's call.
local function refuseWritten(kind: string, options: any, key: string, level: number)
  if type(options) == "table" and rawget(options, key) ~= nil then
    error(`glow.{kind}: \`{key}\` is not a field; the builder writes it. Copy the options, not a built glow`, level)
  end
end

-- The authored fields pass through untouched, unknown and non-string keys
-- included, so the engine judges them and names their path.
local function build(kind: string, options: any, samples: {number}?): any
  refuseWritten(kind, options, "kind", 4)
  local fields: {[any]: any} = {}
  if type(options) == "table" then
    for key, value in next, options do
      fields[key] = value
    end
  end
  if samples ~= nil then
    fields.samples = samples
  end
  fields.kind = kind
  return table.freeze(fields)
end

-- Bounds that are not numbers leave the samples out; the engine rejects the
-- bound itself first.
local function shaped(kind: string, options: any, sample: (number, number) -> {number}): any
  refuseWritten(kind, options, "kind", 4)
  refuseWritten(kind, options, "samples", 4)
  local samples: {number}? = nil
  if type(options) == "table" then
    local min, max = rawget(options, "min"), rawget(options, "max")
    if type(min) == "number" and type(max) == "number" then
      samples = sample(min, max)
    end
  end
  return build(kind, options, samples)
end

return table.freeze({
  steady = function(options: GlowLevel): Glow
    return build("steady", options)
  end,
  pulse = function(options: PulseGlowOptions): Glow
    return shaped("pulse", options, pulseSamples)
  end,
  flicker = function(options: FlickerGlowOptions): Glow
    return shaped("flicker", options, flickerSamples)
  end,
  curve = function(options: CurveGlow): Glow
    return build("curve", options)
  end,
  byHeat = function(options: HeatGlow): UnchargedGlow
    return build("byHeat", options)
  end,
  byCharge = function(options: ChargeGlow): WeaponGlow
    return build("byCharge", options)
  end,
  byAmmo = function(options: AmmoGlow): UnchargedGlow
    return build("byAmmo", options)
  end,
}) :: GlowBuilders
