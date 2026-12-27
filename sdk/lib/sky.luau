--!strict
-- Sky vocabulary for `require("postretro/sky")`: the sky, layer and control
-- declarations a mod's sky module builds from. Everything here is plain data.
-- `crates/sky` checks it and supplies the defaults, and no builder throws: a
-- throw would cost every script that imports the file.
-- See: context/lib/scripting.md §2 (Sky declarations).

local SkySdk = {}

local NAME_DIAGNOSTIC = " takes its name first: "

-- A shallow copy. Anything that is not a table yields an empty one, and the
-- build says what is missing from it.
local function copy(fields: any): { [any]: any }
  local out = {}
  if type(fields) == "table" then
    for key, value in fields do
      out[key] = value
    end
  end
  return out
end

--- Declare a control: a number from 0 to 1 that level scripts move, 1 whole
--- and 0 gone. `start` (default 1) is its value when a level loads.
--- `control.set(value, { periodMs = 0 })` ramps from the current value;
--- `control.play({ periodMs = 400 })` runs from 0 to 1 once and rests at 0.
function SkySdk.defineSkyControl(name: string, options: { start: number? }?): SkyControl
  if type(name) ~= "string" then
    error("defineSkyControl" .. NAME_DIAGNOSTIC .. "defineSkyControl(\"power\")", 2)
  end
  local start: any = 1
  if type(options) == "table" and options.start ~= nil then
    start = options.start
  end
  local methods = table.freeze({
    set = function(value: number, setOptions: { periodMs: number? }?): { SequenceStep }
      local args: { [string]: any } = { control = name, value = value }
      if type(setOptions) == "table" then
        args.periodMs = setOptions.periodMs
      end
      return { { primitive = "setSkyControl", args = args } }
    end,
    play = function(playOptions: { periodMs: number }): { SequenceStep }
      local args: { [string]: any } = { control = name }
      if type(playOptions) == "table" then
        args.periodMs = playOptions.periodMs
      end
      return { { primitive = "playSkyControl", args = args } }
    end,
  })
  -- Behind a metatable, so the sky document carries a control's data alone.
  local control = setmetatable({ kind = "skyControl", name = name, start = start }, { __index = methods })
  return table.freeze(control) :: any
end

--- Declare a sky. `materials.toml` names it.
function SkySdk.defineSky(name: string, sky: SkyDeclaration): Sky
  if type(name) ~= "string" then
    error("defineSky" .. NAME_DIAGNOSTIC .. "defineSky(\"rooftop\", { ... })", 2)
  end
  local out = copy(sky)
  out.kind = "sky"
  out.name = name
  return out :: any
end

-- Marks each layer a function made with the function's name, keeping an inner
-- function's. `false` stands for a function with no name, which a table cannot
-- hold as nil.
local function markLayers(made: any, from: string | boolean): any
  if type(made) ~= "table" then
    return { kind = "failed", from = from, reason = "it returned no layer" }
  end
  local first = next(made)
  if made.kind == nil and (first == nil or type(first) == "number") then
    local list = {}
    for key, layer in made do
      list[key] = markLayers(layer, from)
    end
    return list
  end
  if made.from ~= nil then
    return made
  end
  local layer = copy(made)
  layer.from = from
  return layer
end

--- Wrap a function that builds one layer or a list of them, naming it:
--- `defineSkyLayer("cloudDeck", function(props) ... end)`. The name may be left
--- out. An error inside it costs that layer alone: the sky builds without it,
--- and every script that requires the sky still runs.
function SkySdk.defineSkyLayer(...: any): (any) -> SkyLayers
  local first, second = ...
  local from: string | boolean = false
  local build: any = first
  if type(first) == "string" then
    from, build = first, second
  end
  return function(props: any): SkyLayers
    local given: any = props
    if given == nil then
      given = {}
    end
    local ok, made = pcall(build, given)
    if not ok then
      -- A raised table would print as its address, which no two reads share.
      local reason = if type(made) == "string" then made else "it raised a value that is not a message"
      return { kind = "failed", from = from, reason = reason } :: any
    end
    return markLayers(made, from)
  end
end

--- A flat sheet of the image overhead.
function SkySdk.overheadLayer(layer: OverheadLayer): SkyLayer
  local out = copy(layer)
  out.kind = "overhead"
  return out :: any
end

--- The image standing round the horizon.
function SkySdk.horizonLayer(layer: HorizonLayer): SkyLayer
  local out = copy(layer)
  out.kind = "horizon"
  return out :: any
end

--- With `{ from, to }`, on `speed` and light `strength`: a number that is
--- `from` with the control at 0 and `to` at 1. Otherwise, on `glow` and
--- `visible`: a texel is on while the control has not fallen past its place in
--- the `order` map, switching as `transition` says (default `"cut"`).
function SkySdk.drivenBy(control: SkyControl, options: any): any
  local out = copy(options)
  out.control = control
  out.bind = if out.from ~= nil or out.to ~= nil then "drivenNumber" else "drivenBy"
  return out
end

--- On `glow`: only the texels `control` is passing are lit, in `color`.
function SkySdk.streak(control: SkyControl, options: StreakOptions): StreakHelper
  local out = copy(options)
  out.control = control
  out.bind = "streak"
  return out :: any
end

--- On `glow` and `visible`: a texel is on for `share` of each loop of
--- `seconds`, starting at its place in the `order` map.
function SkySdk.blink(options: BlinkOptions): BlinkHelper
  local out = copy(options)
  out.bind = "blink"
  return out :: any
end

return SkySdk
