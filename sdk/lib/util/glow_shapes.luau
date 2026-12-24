--!strict
-- Sampled strength shapes shared by emissive volumes and material glow. The
-- Luau prelude evaluator installs this table as a temporary bridge for both,
-- and hides it before author code runs.
-- See: context/lib/scripting.md §7

-- Same 8-step irregular pattern fog_volumes.luau and lights.luau flicker with.
local FLICKER_PATTERN: {number} = {
  0.95, 0.40, 1.00, 0.72, 0.15, 0.88, 0.30, 0.65,
}

local GlowShapes = {}

-- 17 samples (16 + 1 wrap): the engine samples linearly, treating N samples
-- as N-1 intervals on [0, 1]; the wrap sample closes the last interval.
function GlowShapes.pulseSamples(min: number, max: number): {number}
  local SAMPLES = 16
  local lo = math.min(min, max)
  local hi = math.max(min, max)
  local mid = (lo + hi) * 0.5
  local amp = (hi - lo) * 0.5
  local out: {number} = {}
  for i = 1, SAMPLES + 1 do
    local theta = ((i - 1) / SAMPLES) * math.pi * 2
    out[i] = mid + amp * math.sin(theta)
  end
  return out
end

function GlowShapes.flickerSamples(min: number, max: number): {number}
  local lo = math.min(min, max)
  local hi = math.max(min, max)
  local span = hi - lo
  local out: {number} = {}
  for i, t in ipairs(FLICKER_PATTERN) do
    out[i] = lo + t * span
  end
  return out
end

return GlowShapes
