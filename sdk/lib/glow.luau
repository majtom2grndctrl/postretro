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
  --- Runs of the 8-step pattern per second. Finite, above 0. Each run dips several times, so a rate of 1 or more can already meet the flash limiter's cap of three flashes a second.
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
  --- Stutter irregularly between `min` and `max`, looping. It dips several times per cycle, so a fast `rate` meets the flash limiter's cap of three flashes a second. Legal wherever a glow is.
  flicker: (options: FlickerGlowOptions) -> Glow,
  --- Run through authored strengths, blending between neighbours. Legal wherever a glow is.
  curve: (options: CurveGlow) -> Glow,
  --- Follow the weapon's heat from `cold` to `hot`. Legal only on `weapon.glow`, and only with a `heat` resource.
  byHeat: (options: HeatGlow) -> WeaponGlow,
  --- Follow the held charge from `idle` to `full`. Legal only on `weapon.glow`, and only when a lane of the weapon or of one of its modes has `charge`.
  byCharge: (options: ChargeGlow) -> WeaponGlow,
  --- Follow the weapon's cell from `empty` to `full`. Legal only on `weapon.glow`, and only with a `cell` resource.
  byCell: (options: CellGlow) -> WeaponGlow,
}

-- The authored fields pass through untouched, unknown ones included, so the
-- engine judges them and names their path; `kind` comes last so none can
-- replace it.
local function build(kind: string, options: any, samples: {number}?): any
  local fields: {[string]: any} = {}
  if type(options) == "table" then
    for key, value in next, options do
      if type(key) == "string" then
        fields[key] = value
      end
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
  byHeat = function(options: HeatGlow): WeaponGlow
    return build("byHeat", options)
  end,
  byCharge = function(options: ChargeGlow): WeaponGlow
    return build("byCharge", options)
  end,
  byCell = function(options: CellGlow): WeaponGlow
    return build("byCell", options)
  end,
}) :: GlowBuilders
